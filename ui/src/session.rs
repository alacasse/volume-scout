//! Per-window UI state. Only the backend can confirm a save or a restart.
mod transport;

use crate::i18n::Lang;
use std::{
    io::{self, BufRead, BufReader, Write},
    rc::Rc,
    sync::mpsc::TryRecvError,
};
use transport::Channel;
use volume_scout_panel_contract::{Action, AppId, Reply, Request, Startup, Update, VERSION};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Updated,
    Preferences,
    Notice(String),
    OfferRestart,
    Restarting,
    Failed,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refresh {
    Idle,
    AwaitingReply,
    AwaitingFrame,
}

pub(crate) struct Session {
    pub startup: Startup,
    pub demo: bool,
    pub frame: Option<Rc<Update>>,
    pub failed: Option<String>,
    pub appearance: String,
    pub language: String,
    pub next_lang: String,
    pub error: Option<String>,
    pub saving: bool,
    pub restarting: bool,

    channel: Channel,
    outstanding: usize,
    awaiting_favorite: bool,
    awaiting_studio: bool,
    refresh: Refresh,
    preferences_pending: bool,
    confirmed: (String, String),
    last_language: String,
    save_failed: bool,
    close_after_save: bool,
    quitting: bool,
}

fn appearance_valid(value: &str) -> bool {
    matches!(value, "system" | "dark" | "light")
}

fn available(startup: &Startup, id: &str) -> bool {
    startup.languages.iter().any(|item| item.id == id)
}

fn validate(startup: &Startup) -> io::Result<()> {
    // The saved preference may outlive its translation. The effective
    // language and every selectable catalog must exist in this binary.
    if !appearance_valid(&startup.appearance)
        || !available(startup, &startup.lang)
        || startup.languages.iter().enumerate().any(|(i, item)| {
            Lang::new(&item.id).is_none()
                || item.name.trim().is_empty()
                || startup.languages[..i].iter().any(|prev| prev.id == item.id)
        })
        || startup.language.is_empty()
        || (available(startup, &startup.language) && startup.lang != startup.language)
    {
        return Err(io::Error::other("Invalid panel startup preferences"));
    }
    Ok(())
}

impl Session {
    pub fn start() -> io::Result<Self> {
        let (startup, demo) =
            transport::arguments(&std::env::args_os().skip(1).collect::<Vec<_>>())?;
        Self::stdio(startup, demo)
    }

    pub fn stdio(startup: Startup, demo: bool) -> io::Result<Self> {
        Self::connect(
            startup,
            demo,
            BufReader::new(io::stdin()),
            transport::requests()?,
        )
    }

    pub fn connect(
        startup: Startup,
        demo: bool,
        reader: impl BufRead + Send + 'static,
        writer: impl Write + Send + 'static,
    ) -> io::Result<Self> {
        validate(&startup)?;
        let channel = Channel::open(startup.lang.clone(), demo, reader, writer)?;
        Ok(Self::new(startup, demo, channel))
    }

    fn new(startup: Startup, demo: bool, channel: Channel) -> Self {
        Self {
            appearance: startup.appearance.clone(),
            language: startup.language.clone(),
            confirmed: (startup.appearance.clone(), startup.language.clone()),
            error: startup.error.clone(),
            next_lang: startup.lang.clone(),
            last_language: startup.lang.clone(),
            startup,
            demo,
            frame: None,
            failed: None,
            saving: false,
            restarting: false,
            channel,
            outstanding: 0,
            awaiting_favorite: false,
            awaiting_studio: false,
            refresh: Refresh::Idle,
            preferences_pending: false,
            save_failed: false,
            close_after_save: false,
            quitting: false,
        }
    }

    fn active(&self) -> bool {
        self.failed.is_none() && !self.quitting && !self.restarting
    }

    fn send(&mut self, request: Request) {
        self.outstanding += 1;
        // A stopped worker disconnects the reply channel. Consume all
        // earlier replies first, then surface the failure in receive().
        let _ = self.channel.send.send(request);
    }

    pub fn poll_due(&self) -> bool {
        self.active() && self.outstanding == 0
    }

    pub fn poll(&mut self) {
        if self.poll_due() {
            self.send(Request::Poll { v: VERSION });
        }
    }

    pub fn favorite(&mut self, app: AppId, value: bool) -> bool {
        if !self.active() || self.saving || !self.frame.as_ref().is_some_and(|f| f.editable) {
            return false;
        }
        self.saving = true;
        self.awaiting_favorite = true;
        self.send(Request::Favorite {
            v: VERSION,
            app,
            value,
        });
        true
    }

    pub fn refresh_pending(&self) -> bool {
        self.refresh != Refresh::Idle
    }

    pub fn refresh(&mut self) -> bool {
        if !self.active()
            || self.refresh_pending()
            || !self.frame.as_ref().is_some_and(|f| !f.scanning)
        {
            return false;
        }
        self.refresh = Refresh::AwaitingReply;
        self.send(Request::Refresh { v: VERSION });
        true
    }

    pub fn can_add_studio(&self) -> bool {
        self.demo
            && self.active()
            && !self.awaiting_studio
            && self.frame.as_ref().is_some_and(|f| f.can_add_studio)
    }

    pub fn demo(&mut self, action: Action) -> bool {
        if !self.demo || !self.active() || (action == Action::Studio && !self.can_add_studio()) {
            return false;
        }
        if action == Action::Studio {
            self.awaiting_studio = true;
        }
        self.send(Request::Demo { v: VERSION, action });
        true
    }

    pub fn pending(&self) -> bool {
        self.preferences_pending
    }

    pub fn choose(&mut self, appearance: &str, language: &str) -> bool {
        if !self.active()
            || !self.startup.editable
            || !appearance_valid(appearance)
            || (language != "system"
                && language != self.confirmed.1
                && !available(&self.startup, language))
            || (appearance == self.appearance && language == self.language)
        {
            return false;
        }
        self.appearance = appearance.into();
        self.language = language.into();
        if self.demo {
            self.confirmed = (self.appearance.clone(), self.language.clone());
        } else {
            self.submit();
        }
        true
    }

    fn submit(&mut self) {
        if self.pending()
            || (self.appearance == self.confirmed.0 && self.language == self.confirmed.1)
        {
            return;
        }
        self.preferences_pending = true;
        self.send(Request::Preferences {
            v: VERSION,
            appearance: self.appearance.clone(),
            language: self.language.clone(),
        });
    }

    pub fn restart(&mut self, warned: bool) -> bool {
        if !self.active()
            || self.demo
            || self.saving
            || self.pending()
            || self.next_lang == self.startup.lang
        {
            return false;
        }
        self.restarting = true;
        self.send(Request::Restart { v: VERSION, warned });
        true
    }

    pub fn close(&mut self) {
        if self.saving || self.pending() {
            self.close_after_save = true;
        } else if !self.quitting && !self.restarting {
            self.quitting = true;
            if self.failed.is_none() {
                self.send(Request::Quit { v: VERSION });
            }
        }
    }

    pub fn receive(&mut self) -> Vec<Event> {
        if self.failed.is_some() && self.quitting {
            return vec![Event::Quit];
        }
        let mut events = Vec::new();
        // Let every view consume each frame before replacing it, even when
        // several demo actions completed in one timer interval.
        while self.outstanding > 0 && self.failed.is_none() && events.is_empty() {
            match self.channel.replies.try_recv() {
                Ok((request, reply)) => {
                    self.outstanding -= 1;
                    self.apply(request, reply, &mut events);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.lost(&mut events),
            }
        }
        events
    }

    fn lost(&mut self, events: &mut Vec<Event>) {
        let lang = Lang::new(&self.startup.lang).expect("validated session language");
        self.fail(lang.tr("Lost or incompatible panel session").into(), events);
    }

    fn fail(&mut self, message: String, events: &mut Vec<Event>) {
        self.failed = Some(message);
        self.quitting = false;
        self.restarting = false;
        self.saving = false;
        self.preferences_pending = false;
        events.clear();
        events.push(Event::Failed);
    }

    fn apply(&mut self, request: Request, reply: Reply, events: &mut Vec<Event>) {
        if reply.quit {
            events.push(Event::Quit);
            return;
        }

        match request {
            Request::Preferences {
                appearance,
                language,
                ..
            } => {
                self.preferences_pending = false;
                let success = reply.ok;
                if let Some(error) = reply.error {
                    (self.appearance, self.language) = self.confirmed.clone();
                    self.error = Some(error);
                } else {
                    let Some(next) = reply.next_lang.filter(|id| available(&self.startup, id))
                    else {
                        return self.lost(events);
                    };
                    self.error = if language != "system" && !available(&self.startup, &language) {
                        self.startup.error.clone()
                    } else {
                        None
                    };
                    self.confirmed = (appearance, language);
                    self.next_lang = next;
                    self.submit();
                }
                events.push(Event::Preferences);
                return self.settle(success, events);
            }
            Request::Restart { .. } => {
                self.restarting = false;
                events.push(Event::Restarting);
                self.update(reply.update, events);
                if let Some(error) = reply.error {
                    self.error = Some(error);
                    events.push(Event::Preferences);
                } else {
                    // The backend observed a first event before handover.
                    events.push(Event::OfferRestart);
                }
                return;
            }
            Request::Favorite { .. } => self.awaiting_favorite = false,
            Request::Refresh { .. } => {
                self.refresh = if reply.ok {
                    Refresh::AwaitingFrame
                } else {
                    Refresh::Idle
                };
            }
            Request::Demo {
                action: Action::Studio,
                ..
            } => self.awaiting_studio = false,
            Request::Quit { .. } => self.quitting = false,
            _ => {}
        }

        if let Some(error) = reply.error {
            if matches!(request, Request::Poll { .. }) {
                return self.fail(error, events);
            }
            if matches!(request, Request::Favorite { .. }) {
                self.saving = false;
                self.settle(false, events);
                events.push(Event::Updated);
            }
            events.push(Event::Notice(error));
            return;
        }

        // A poll queued before the click cannot acknowledge this favorite.
        // After acceptance, any observation reply may carry its result.
        if self.saving && !self.awaiting_favorite && !reply.pending {
            let Some(frame) = reply.update else {
                return self.lost(events);
            };
            if self
                .frame
                .as_ref()
                .is_none_or(|prev| prev.saves == frame.saves)
            {
                return self.lost(events);
            }
            self.saving = false;
            let success = frame.save_error.is_none();
            self.update(Some(frame), events);
            self.settle(success, events);
        } else {
            self.update(reply.update, events);
        }
    }

    fn update(&mut self, frame: Option<Update>, events: &mut Vec<Event>) {
        if let Some(frame) = frame {
            // An older poll cannot satisfy a queued refresh. Once accepted,
            // the first real frame (possibly in the reply itself) takes over.
            // A fast scan may already be complete when that frame arrives.
            if self.refresh == Refresh::AwaitingFrame {
                self.refresh = Refresh::Idle;
            }
            self.frame = Some(Rc::new(frame));
            events.push(Event::Updated);
        }
    }

    fn settle(&mut self, success: bool, events: &mut Vec<Event>) {
        if !success {
            self.save_failed = true;
            self.close_after_save = false;
        }
        if self.saving || self.pending() {
            return;
        }
        let failed = std::mem::take(&mut self.save_failed);
        let previous = std::mem::replace(&mut self.last_language, self.next_lang.clone());
        if std::mem::take(&mut self.close_after_save) {
            self.close();
        } else if !failed
            && !self.demo
            && self.next_lang != previous
            && self.next_lang != self.startup.lang
        {
            events.push(Event::OfferRestart);
        }
    }
}

#[cfg(test)]
mod tests;
