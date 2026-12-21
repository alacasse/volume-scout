//! GTK owns the window, localized strings and one cancellable receive task.
use crate::{domain::*, session};
use gettext::Catalog;
use gtk4::{self as gtk, glib};
use libadwaita::{self as adw, prelude::*};
use std::{
    cell::RefCell,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

fn french<'a>(languages: impl Iterator<Item = &'a str>) -> bool {
    languages
        .map(|s| s.split(['_', '.', '@', '-']).next().unwrap_or(s))
        .take_while(|s| !matches!(*s, "en" | "C" | "POSIX"))
        .any(|s| s == "fr")
}
fn consent_fresh(opened: Instant, now: Instant) -> bool {
    now.checked_duration_since(opened)
        .is_some_and(|age| age < Duration::from_secs(30))
}

struct Locale {
    catalog: Catalog,
    decimal: String,
}
impl Locale {
    fn load() -> Self {
        let names = glib::language_names();
        let catalog = if french(names.iter().map(|s| s.as_str())) {
            std::fs::File::open("build/locale/fr/LC_MESSAGES/volume-scout.mo")
                .ok()
                .and_then(|file| Catalog::parse(file).ok())
        } else {
            None
        };
        let decimal = num_format::SystemLocale::default()
            .map(|l| l.decimal().to_owned())
            .unwrap_or_else(|_| ".".into());
        Self {
            catalog: catalog.unwrap_or_else(Catalog::empty),
            decimal,
        }
    }
    fn number(&self, n: f64) -> String {
        format!("{n:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .replace('.', &self.decimal)
    }
    fn text(&self, row: &Row) -> (String, String) {
        let tr = |s| self.catalog.gettext(s);
        let title = match (row.shared, row.anonymous) {
            (true, true) => tr("Shared notification"),
            (false, true) => tr("Unknown application"),
            _ => &row.title,
        };
        let mut parts = vec![match row.origin {
            Origin::Live(id) | Origin::Pending(id) => {
                tr("Live #{serial}").replace("{serial}", &id.serial.0.to_string())
            }
            Origin::Saved => tr("Saved profile").into(),
            Origin::LastObserved => tr("Last observation").into(),
        }];
        if row.shared && !row.anonymous {
            parts.push(tr("Shared notification").into())
        }
        parts.push(self.values(&row.levels));
        (
            title.replace('\0', "�"),
            parts.join(" · ").replace('\0', "�"),
        )
    }
    fn values(&self, levels: &Levels) -> String {
        let tr = |s| self.catalog.gettext(s);
        let mut parts = Vec::new();
        parts.push(match levels.gain {
            Some(n) => tr("gain {value}").replace("{value}", &self.number(n)),
            None => tr("gain unknown").into(),
        });
        parts.push(
            match levels.mute {
                Some(true) => tr("muted"),
                Some(false) => tr("unmuted"),
                None => tr("mute unknown"),
            }
            .into(),
        );
        if let Some(channels) = &levels.channels {
            for (index, n) in channels.iter().enumerate() {
                let channel = levels
                    .map
                    .as_ref()
                    .and_then(|m| m.get(index))
                    .cloned()
                    .unwrap_or_else(|| format!("#{}", index + 1));
                parts.push(format!("{} {}", channel, self.number(*n)));
            }
        }
        parts.join(" · ")
    }
    fn evidence(&self, evidence: &Evidence) -> Vec<String> {
        let tr = |s| self.catalog.gettext(s);
        let values = |levels| self.values(levels);
        let mut lines = vec![tr("Request for {name}: gain 1").replace("{name}", &evidence.name)];
        lines.push(tr("Profile key: {key}").replace("{key}", &scope_text(&evidence.key)));
        if let Some(id) = evidence.sent {
            lines.push(
                if evidence.live {
                    tr("Gain 1 requested on live stream #{serial}")
                } else {
                    tr("Gain 1 requested on temporary stream #{serial}")
                }
                .replace("{serial}", &id.serial.0.to_string()),
            );
        }
        lines.push(match evidence.outcome {
            Some(Outcome::NotSent) => tr("Correction not sent").into(),
            Some(Outcome::Unconfirmed) => tr("Correction not confirmed").into(),
            Some(Outcome::ReadBack) => if evidence.live {
                tr("Fresh live-stream read acquired")
            } else {
                tr("Fresh temporary-stream read acquired")
            }
            .into(),
            None if evidence.sent.is_some() => tr("Gain 1 requested · awaiting fresh read").into(),
            None => tr("Checking profile and dictation veto…").into(),
        });
        if evidence.vetoed {
            lines.push(tr("Dictation veto unavailable or active · no correction").into());
        }
        if let Some(levels) = &evidence.read {
            let serial = evidence
                .sent
                .map(|id| id.serial.0.to_string())
                .unwrap_or_else(|| "?".into());
            lines.push(
                if evidence.live {
                    tr("Live-stream read #{serial}: {values}")
                } else {
                    tr("Temporary-stream read #{serial}: {values}")
                }
                .replace("{serial}", &serial)
                .replace("{values}", &values(levels)),
            );
            if !evidence.expected.matches(levels) {
                lines.push(tr("Read-back values differ from the request").into());
            }
        }
        lines.push(match &evidence.saved {
            Some(levels) => {
                tr("Saved profile after closure: {values}").replace("{values}", &values(levels))
            }
            None => tr("Saved profile after closure: not yet observed").into(),
        });
        if evidence
            .saved
            .as_ref()
            .is_some_and(|levels| !evidence.expected.matches(levels))
        {
            lines.push(tr("Saved profile differs from the request · no further correction").into());
        }
        if evidence.late {
            lines.push(
                tr("Profile save deadline missed · observing without further correction").into(),
            );
        }
        lines.push(match &evidence.next {
            Some((id, levels)) => tr("Next real playback #{serial}: {values}")
                .replace("{serial}", &id.serial.0.to_string())
                .replace("{values}", &values(levels)),
            None => tr("Next real playback: not yet observed").into(),
        });
        if evidence.changed {
            lines.push(tr("Next playback differs from the request · no further correction").into());
        }
        if evidence.cleanup_failed {
            lines.push(tr("Temporary-player cleanup not confirmed").into());
        }
        if evidence.missed {
            lines.push(tr("Playback observation missed or interrupted").into());
        }
        lines
    }
    fn status(&self, view: &View) -> String {
        let tr = |s| self.catalog.gettext(s);
        let mut text = match view.connection {
            Connection::Discovering => tr("Discovering streams…"),
            Connection::Ready => tr("Connected"),
            Connection::Disconnected => tr("Disconnected · live state unknown"),
        }
        .to_owned();
        if view.history_error {
            text.push_str(" · ");
            text.push_str(tr("Could not save the list. Changes are temporary."));
        }
        if view.gap {
            text.push_str(tr(" · observation gap"))
        }
        text
    }
}

fn scope_text(key: &Key) -> String {
    match key {
        Key::AppId(s) => format!("application.id:{s}"),
        Key::AppName(s) => format!("application.name:{s}"),
        Key::SharedNotification => "media.role:Notification".into(),
    }
}

fn label(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .wrap(true)
        .xalign(0.)
        .selectable(true)
        .build()
}
// The close path cancels a queued delivery as well as future publications.
struct Subscription {
    receiver: async_channel::Receiver<View>,
    task: glib::JoinHandle<()>,
}
impl Subscription {
    fn start(
        receiver: async_channel::Receiver<View>,
        mut render: impl FnMut(View) -> bool + 'static,
    ) -> Self {
        let input = receiver.clone();
        let task = glib::spawn_future_local(async move {
            let mut last = None;
            while let Ok(view) = input.recv().await {
                if last.is_some_and(|revision| revision >= view.revision) {
                    continue;
                }
                last = Some(view.revision);
                if !render(view) {
                    break;
                }
                glib::timeout_future(std::time::Duration::from_millis(16)).await;
            }
        });
        Self { receiver, task }
    }
    fn stop(&self) {
        self.receiver.close();
        self.task.abort();
    }
}

fn panel(app: &adw::Application, locale: Rc<Locale>) -> (Rc<Subscription>, thread::JoinHandle<()>) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Volume Scout")
        .default_width(670)
        .default_height(610)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&adw::HeaderBar::new());
    let tr = |s| locale.catalog.gettext(s);
    let status = label(tr("Discovering streams…"));
    status.set_margin_start(24);
    status.set_margin_end(24);
    body.append(&status);
    let correction = label("");
    correction.set_margin_start(24);
    correction.set_margin_end(24);
    body.append(&correction);
    let (controls, input) = session::commands();
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_margin_start(24);
    let cancel = gtk::Button::with_label(tr("Cancel correction"));
    cancel.set_sensitive(false);
    let cancel_controls = controls.clone();
    cancel.connect_clicked(move |_| cancel_controls.cancel());
    actions.append(&cancel);
    let reconnect = gtk::Button::with_label(tr("Reconnect"));
    reconnect.set_sensitive(false);
    let reconnect_controls = controls.clone();
    reconnect.connect_clicked(move |_| reconnect_controls.reconnect());
    actions.append(&reconnect);
    let retry = gtk::Button::with_label(tr("Retry saving the list"));
    retry.set_visible(false);
    let retry_controls = controls.clone();
    retry.connect_clicked(move |_| retry_controls.retry_history());
    actions.append(&retry);
    body.append(&actions);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .margin_start(24)
        .margin_end(24)
        .margin_bottom(24)
        .build();
    list.add_css_class("boxed-list");
    list.set_placeholder(Some(&label(tr(
        "Applications will appear when they open a playback stream.",
    ))));
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&list)
        .build();
    body.append(&scroll);
    window.set_content(Some(&body));
    window.present();
    let dialog: Rc<RefCell<Option<gtk::MessageDialog>>> = Rc::new(RefCell::new(None));
    #[cfg(feature = "bench")]
    crate::bench::attach(&window, &list, &cancel, &reconnect, &retry, dialog.clone());
    let weak_window = window.downgrade();
    let (tx, rx) = session::views();

    let weak_list = list.downgrade();
    let weak_status = status.downgrade();
    let weak_correction = correction.downgrade();
    let render_controls = controls.clone();
    let weak_cancel = cancel.downgrade();
    let weak_reconnect = reconnect.downgrade();
    let weak_retry = retry.downgrade();
    let subscription = Subscription::start(rx, move |view| {
        let (Some(list), Some(status)) = (weak_list.upgrade(), weak_status.upgrade()) else {
            return false;
        };
        let tr = |s| locale.catalog.gettext(s);
        status.set_text(&locale.status(&view));
        if let Some(retry) = weak_retry.upgrade() {
            retry.set_visible(view.history_error);
        }
        if let Some(cancel) = weak_cancel.upgrade() {
            cancel.set_sensitive(
                view.evidence
                    .as_ref()
                    .is_some_and(|e| e.sent.is_none() && e.outcome.is_none()),
            );
        }
        if let Some(reconnect) = weak_reconnect.upgrade() {
            reconnect.set_sensitive(view.connection == Connection::Disconnected);
        }
        if let Some(correction) = weak_correction.upgrade() {
            correction.set_text(
                &view
                    .evidence
                    .as_ref()
                    .map(|e| locale.evidence(e).join("\n"))
                    .unwrap_or_default(),
            );
        }
        if let Some(e) = &view.evidence
            && e.outcome.is_some()
        {
            render_controls.ack(e.request);
        }
        while let Some(child) = list.row_at_index(0) {
            list.remove(&child)
        }
        for row in &view.rows {
            let (title, detail) = locale.text(row);
            let group = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .margin_start(16)
                .margin_end(16)
                .margin_top(10)
                .margin_bottom(10)
                .build();
            let name = label(&title);
            name.add_css_class("heading");
            group.append(&name);
            let subtitle = label(&detail);
            subtitle.add_css_class("dim-label");
            group.append(&subtitle);
            if let Some(scope) = &row.scope {
                group.append(&label(
                    &tr("Profile key: {key}").replace("{key}", &scope_text(scope)),
                ));
            }
            if let Some(target) = &row.target {
                if row.shared {
                    group.append(&label(tr("This stream uses the shared Notification profile. The next notification from another application may change.")));
                } else {
                    group.append(&label(&tr("The profile {key} may be shared by other applications. Resetting it can change their next playback.").replace("{key}", &scope_text(&target.key))));
                }
                let button = gtk::Button::with_label(tr("Reset to 1"));
                button.set_sensitive(!render_controls.busy());
                button.set_widget_name("reset");
                let target = target.clone();
                let parent = weak_window.clone();
                let dialog_slot = dialog.clone();
                let confirm_title = tr("Reset the shared Notification profile?").to_owned();
                let confirm_detail = tr("Only {name}, live stream #{serial}, will be changed now. The next notification from another application may also change. Confirm within 30 seconds.")
                    .replace("{name}", &row.title).replace("{serial}", &target.live.as_ref().map(|(id, _)| id.serial.0.to_string()).unwrap_or_else(|| "?".into()));
                let confirm_label = tr("Reset to 1").to_owned();
                let expired_text = tr("Confirmation expired. No correction sent.").to_owned();
                let cancel_label = tr("Cancel").to_owned();
                let commands = render_controls.clone();
                let weak_feedback = weak_correction.clone();
                let busy_text = tr("Busy or disconnected · no correction admitted").to_owned();
                button.connect_clicked(move |button| {
                    button.set_sensitive(false);
                    if target.key == Key::SharedNotification {
                        if dialog_slot.borrow().is_some() {
                            return;
                        }
                        let Some(parent) = parent.upgrade() else {
                            return;
                        };
                        let opened = Instant::now();
                        let prompt = gtk::MessageDialog::builder()
                            .transient_for(&parent)
                            .destroy_with_parent(true)
                            .modal(true)
                            .text(&confirm_title)
                            .secondary_text(&confirm_detail)
                            .build();
                        prompt.add_button(&cancel_label, gtk::ResponseType::Cancel);
                        prompt.add_button(&confirm_label, gtk::ResponseType::Accept);
                        prompt.set_default_response(gtk::ResponseType::Cancel);
                        let commands = commands.clone();
                        let target = target.clone();
                        let slot = Rc::downgrade(&dialog_slot);
                        let weak_feedback = weak_feedback.clone();
                        let busy_text = busy_text.clone();
                        let expired_text = expired_text.clone();
                        let reset = button.downgrade();
                        prompt.connect_response(move |prompt, response| {
                            if let Some(reset) = reset.upgrade() {
                                reset.set_sensitive(true);
                            }
                            if response == gtk::ResponseType::Accept
                                && let Some(feedback) = weak_feedback.upgrade()
                            {
                                if !consent_fresh(opened, Instant::now()) {
                                    feedback.set_text(&expired_text);
                                } else if commands.submit(target.clone().confirm(opened)).is_none()
                                {
                                    feedback.set_text(&busy_text);
                                }
                            }
                            if let Some(slot) = slot.upgrade() {
                                slot.borrow_mut().take();
                            }
                            prompt.destroy();
                        });
                        *dialog_slot.borrow_mut() = Some(prompt.clone());
                        prompt.present();
                        return;
                    }
                    if commands.submit(target.clone()).is_none()
                        && let Some(feedback) = weak_feedback.upgrade()
                    {
                        feedback.set_text(&busy_text);
                    }
                });
                group.append(&button);
            }
            if matches!(row.origin, Origin::Saved | Origin::LastObserved) {
                let button = gtk::Button::with_label(tr("Forget"));
                button.set_widget_name("forget");
                button.set_tooltip_text(Some(tr("Hide until the next audio stream")));
                button.set_sensitive(row.forget.is_some() && !render_controls.busy());
                if let Some(forget) = &row.forget {
                    let forget = forget.clone();
                    let commands = render_controls.clone();
                    button.connect_clicked(move |button| {
                        button.set_sensitive(false);
                        commands.forget(forget.clone());
                    });
                }
                group.append(&button);
            }
            list.append(&group);
        }
        #[cfg(feature = "bench")]
        crate::bench::report(&status, &list, weak_correction.upgrade().as_ref());
        true
    });
    let subscription = Rc::new(subscription);
    let stop = subscription.clone();
    window.connect_close_request(move |_| {
        controls.cancel();
        stop.stop();
        glib::Propagation::Proceed
    });
    (subscription, thread::spawn(move || session::run(tx, input)))
}

pub fn run() -> glib::ExitCode {
    let locale = Rc::new(Locale::load());
    let app = adw::Application::builder()
        .application_id("local.GainsAudio")
        .build();
    let worker = Rc::new(RefCell::new(None));
    let started = worker.clone();
    #[cfg(feature = "bench")]
    let writer = crate::bench::start();
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present()
        } else if started.borrow().is_none() {
            *started.borrow_mut() = Some(panel(app, locale.clone()))
        }
    });
    let result = app.run();
    let failed = worker
        .borrow_mut()
        .take()
        .is_some_and(|(subscription, worker)| {
            subscription.stop();
            worker.join().is_err()
        });
    #[cfg(feature = "bench")]
    crate::bench::finish(writer);
    if failed {
        glib::ExitCode::FAILURE
    } else {
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notification_consent_expires_at_thirty_seconds() {
        let opened = Instant::now();
        assert!(consent_fresh(opened, opened + Duration::from_secs(29)));
        assert!(!consent_fresh(opened, opened + Duration::from_secs(30)));
        assert!(!consent_fresh(opened, opened - Duration::from_nanos(1)));
    }
    #[test]
    fn closing_with_queued_view_detaches_renderer() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (tx, rx) = session::views();
                let rendered = Rc::new(std::cell::Cell::new(0));
                let callbacks = rendered.clone();
                let sub = Subscription::start(rx, move |_| {
                    callbacks.set(callbacks.get() + 1);
                    true
                });
                context.iteration(false); // Register an idle receiver before waking it.
                let model = Model::new(Epoch(1), History::default(), Scan::default());
                tx.force_send(model.view()).unwrap();
                sub.stop();
                while context.iteration(false) {}
                assert_eq!(rendered.get(), 0);
                assert!(tx.force_send(model.view()).is_err());
            })
            .unwrap();
    }
    #[test]
    fn language_order_and_small_gain() {
        assert!(!french(["en_CA", "fr"].into_iter()));
        assert!(french(["fr_CA.UTF-8", "en"].into_iter()));
        assert!(!french(["POSIX", "fr"].into_iter()));
        assert!(!french(["de", "C", "fr"].into_iter()));
        assert!(french(["de", "fr_CA", "fr", "C"].into_iter()));
        let locale = Locale {
            catalog: Catalog::empty(),
            decimal: ",".into(),
        };
        assert_eq!(locale.number(0.000061), "0,000061");
        assert_eq!(locale.number(1.25), "1,25");
        assert_eq!(locale.number(0.), "0");
        let english = Locale {
            catalog: Catalog::empty(),
            decimal: ".".into(),
        };
        assert_eq!(english.number(0.000061), "0.000061");
        assert_eq!(english.number(1.25), "1.25");
    }
}
