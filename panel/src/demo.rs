//! In-memory source for the real panel. No worker, socket, file paths or timers.
use crate::{
    backend::{Command, ConnectionStatus, Update},
    i18n::Lang,
    model::Snapshot,
    recent::{self, Entry, Recent},
    ui,
};
use gtk4::{EventControllerKey, PropagationPhase, gdk, glib, prelude::*};
use libadwaita as adw;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
use volume_scout_core::{
    ApplicationPreference, AudioProperties, Catalog, Criteria, HistoryEntry, HistoryKey,
    Inheritance, MemberPreference, Preferences, ProfileKey, ProfileScan, ProfileScope, Protection,
    SavedProfile,
};
use volume_scout_native::Change;
use volume_scout_observer::{Epoch, Event, Identity, Levels, LivePlaybacks, Serial, StreamId};

const CHROMIUM: &str = "org.chromium.Chromium";
const FIREFOX: &str = "org.mozilla.firefox";
const MUSIC: &str = "com.github.th_ch.youtube_music";
const ARDOUR: &str = "org.ardour.Ardour";
const GAINS: [Option<f64>; 4] = [Some(0.5), Some(0.125), Some(0.), None];

pub fn attach(window: &adw::Window, panel: &ui::Panel, lang: Lang, state: Rc<RefCell<Demo>>) {
    let banner = adw::Banner::new(lang.tr(
        "Demo · Fictional data    Ctrl+G\u{a0}Gain    Ctrl+P\u{a0}Ceiling    Ctrl+O\u{a0}Connection",
        "Démo · Données fictives    Ctrl+G\u{a0}Gain    Ctrl+P\u{a0}Plafond    Ctrl+O\u{a0}Connexion",
    ));
    banner.set_revealed(true);
    panel.root.add_top_bar(&banner);

    let keys = EventControllerKey::new();
    keys.set_propagation_phase(PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if modifiers & gtk4::accelerator_get_default_mod_mask() != gdk::ModifierType::CONTROL_MASK {
            return glib::Propagation::Proceed;
        }
        match key.to_lower() {
            gdk::Key::g => state.borrow_mut().cycle_gain(),
            gdk::Key::p => state.borrow_mut().toggle_ceiling(),
            gdk::Key::o => state.borrow_mut().toggle_connection(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

fn catalog(lang: Lang) -> Catalog {
    let applications = [
        (CHROMIUM, "Chromium", true, None),
        (MUSIC, "YouTube Music Desktop App", false, None),
        (ARDOUR, "Ardour", true, None),
        (FIREFOX, "Firefox", false, Some(1.)),
        ("org.videolan.VLC", "VLC", false, Some(0.75)),
        ("org.audacityteam.Audacity", "Audacity", false, None),
        ("org.kde.kdenlive", "Kdenlive", false, None),
        ("org.gnome.Podcasts", "Podcasts", false, None),
    ]
    .into_iter()
    .map(|(id, name, favorite, target)| ApplicationPreference {
        key: id.into(),
        label: None,
        favorite,
        protection: Protection {
            enabled: target.is_some(),
            custom_gain: target,
        },
        members: vec![MemberPreference {
            label: name.into(),
            criteria: Criteria::new(AudioProperties {
                app_id: Some(id),
                ..Default::default()
            })
            .unwrap(),
            inheritance: Inheritance::Inherit,
        }],
    })
    .collect();
    let mut catalog = Catalog::from_preferences(Preferences {
        suspended: true,
        applications,
    })
    .unwrap();
    catalog
        .replace_history(&[
            HistoryEntry {
                key: HistoryKey::AppName("Player".into()),
                title: lang.tr("Media player", "Lecteur multimédia").into(),
                gain: Some(0.65),
                mute: Some(false),
            },
            HistoryEntry {
                key: HistoryKey::AppName("Browser".into()),
                title: lang.tr("Browser", "Navigateur").into(),
                gain: Some(0.9),
                mute: None,
            },
        ])
        .unwrap();
    catalog.update_profiles(profiles(false));
    catalog
}

fn profiles(refreshed: bool) -> ProfileScan {
    let profile = |key, scope, gain, mute| SavedProfile {
        key,
        scope,
        gain: Some(gain),
        mute,
        channels: None,
    };
    ProfileScan::Complete(vec![
        // Exclusive ownership is part of this fixture only.
        profile(
            ProfileKey::AppId(ARDOUR.into()),
            Some(ProfileScope::Dedicated),
            1.25,
            Some(false),
        ),
        profile(
            ProfileKey::MediaRole("Music".into()),
            None,
            if refreshed { 0.85 } else { 0.7 },
            Some(false),
        ),
        profile(
            ProfileKey::SharedNotification,
            Some(ProfileScope::Shared),
            0.4,
            None,
        ),
        profile(
            ProfileKey::MediaName("Trailer".into()),
            None,
            1.,
            Some(true),
        ),
    ])
}

pub struct Demo {
    catalog: Catalog,
    live: LivePlaybacks,
    seed: Vec<Entry>,
    recent: Recent,
    gain: usize,
    ceiling: f64,
    saves: u64,
    scanning: bool,
    refreshed: bool,
    dirty: bool,
}

impl Demo {
    pub fn new(lang: Lang) -> Self {
        let mut catalog = catalog(lang);
        let epoch = Epoch(1);
        let mut live = LivePlaybacks::new(&mut catalog, epoch);
        // Allocate the earlier, closed openings from the same sequence as
        // the interactive ones, so even repeated reconnects cannot reuse them.
        let mut seed = recent::demo_entries();
        let configured = |key| {
            catalog
                .applications()
                .find(|app| app.key == Some(key))
                .unwrap()
                .id
        };
        let chromium = configured(CHROMIUM);
        let firefox = configured(FIREFOX);
        let mut retired = BTreeMap::new();
        for entry in seed.iter_mut().rev() {
            // These opening numbers belong only to recent::demo_entries.
            // Never infer a recorded application's identity from its label.
            entry.app = match entry.opening.0 {
                101 | 102 => Some(chromium),
                103 => Some(firefox),
                _ => None,
            };
            entry.opening = *retired.entry(entry.opening).or_insert_with(|| {
                let stream = StreamId {
                    epoch,
                    serial: Serial(entry.opening.0),
                };
                live.audio_event(&mut catalog, epoch, &Event::Added(stream));
                let id = live.playback_id(stream).unwrap();
                live.audio_event(&mut catalog, epoch, &Event::Removed(stream));
                id
            });
        }
        let mut demo = Self {
            catalog,
            live,
            seed,
            recent: Recent::default(),
            gain: 0,
            ceiling: 10.,
            saves: 0,
            scanning: false,
            refreshed: false,
            dirty: true,
        };
        demo.inventory();
        demo
    }

    fn stream(&self, serial: u64) -> StreamId {
        StreamId {
            epoch: self.live.engine().epoch(),
            serial: Serial(serial),
        }
    }

    fn event(&mut self, event: Event) {
        let epoch = self.live.engine().epoch();
        let fact = self.live.apply(&mut self.catalog, epoch, &event).unwrap();
        self.dirty = true;
        // Only mixer readings occur between Ready and Lost in this scenario.
        let change = match event {
            Event::Ready => Change::Ready,
            Event::Lost => Change::Lost,
            Event::Props(stream, _) => {
                Change::Props(stream.serial, self.live.playback_id(stream).unwrap())
            }
            _ => return,
        };
        let offset = self.seed.first().map_or(0, |entry| entry.received);
        self.recent
            .observe(&change, &self.catalog, offset + fact.received);
    }

    fn measure(
        &mut self,
        stream: StreamId,
        gain: Option<f64>,
        ceiling: Option<f64>,
        mute: bool,
        channels: [f64; 2],
    ) {
        self.event(Event::Props(
            stream,
            Levels {
                gain,
                ceiling,
                mute: Some(mute),
                channels: Some(channels.into()),
                ..Default::default()
            },
        ));
    }

    fn measure_first(&mut self) {
        self.measure(
            self.stream(1),
            GAINS[self.gain],
            Some(self.ceiling),
            false,
            [1., 1.],
        );
    }

    fn inventory(&mut self) {
        for (serial, id) in [(1, CHROMIUM), (2, CHROMIUM), (3, MUSIC)] {
            let stream = self.stream(serial);
            self.event(Event::Added(stream));
            self.event(Event::Identified(
                stream,
                Identity::new(Some(id), None, None, None),
            ));
        }
        self.measure_first();
        self.measure(self.stream(2), Some(0.5), None, true, [0.8, 0.8]);
        self.measure(self.stream(3), Some(0.25), Some(10.), false, [1., 0.6]);
        self.event(Event::Added(self.stream(4))); // Identity and gain unknown.
        self.event(Event::Props(
            self.stream(4),
            Levels {
                ceiling: Some(0.),
                ..Default::default()
            },
        ));
        // The last reading can belong to a playback that already closed.
        let closed = self.stream(5);
        self.event(Event::Added(closed));
        self.event(Event::Identified(
            closed,
            Identity::new(Some(CHROMIUM), None, None, None),
        ));
        self.measure(closed, Some(0.75), None, false, [1., 1.]);
        self.event(Event::Removed(closed));
        self.event(Event::Ready);
    }

    fn cycle_gain(&mut self) {
        if !self.live.disconnected() {
            self.gain = (self.gain + 1) % GAINS.len();
            self.measure_first();
        }
    }

    fn toggle_ceiling(&mut self) {
        if !self.live.disconnected() {
            self.ceiling = if self.ceiling == 10. { 0.5 } else { 10. };
            self.measure_first();
        }
    }

    fn toggle_connection(&mut self) {
        if self.live.disconnected() {
            let next = Epoch(self.live.engine().epoch().0 + 1);
            self.live.reconnect(&mut self.catalog, next);
            self.inventory();
        } else {
            self.event(Event::Lost);
        }
    }

    pub fn send(&mut self, command: Command) {
        match command {
            Command::Favorite(id, value) => {
                self.catalog
                    .set_favorite(id, value)
                    .expect("stable demo application");
                self.saves += 1;
            }
            Command::Refresh => self.scanning = true,
        }
        self.dirty = true;
    }

    pub fn take(&mut self) -> Option<Update> {
        if !self.dirty {
            return None;
        }
        let update = Update {
            snapshot: Snapshot::from(&self.catalog),
            recent: self.recent.entries_with_seed(&self.seed),
            status: if self.live.disconnected() {
                ConnectionStatus::Offline
            } else {
                ConnectionStatus::Ready
            },
            startup_errors: Default::default(),
            history_failed: false,
            save_error: None,
            profile_diagnostic: None,
            editable: true,
            saves: self.saves,
            scanning: self.scanning,
        };
        // Publish one busy frame, then the completed scan on the next GTK tick.
        self.dirty = self.scanning;
        if self.scanning {
            self.refreshed = !self.refreshed;
            self.catalog.update_profiles(profiles(self.refreshed));
            self.scanning = false;
        }
        Some(update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::App;

    fn chromium(frame: &Update) -> &App {
        frame
            .snapshot
            .apps
            .iter()
            .find(|a| a.label == "Chromium")
            .unwrap()
    }

    #[test]
    fn stable_frame_keeps_openings_last_reading_and_stored_values_separate() {
        let mut demo = Demo::new(Lang::Fr);
        let frame = demo.take().unwrap();
        assert!(demo.take().is_none());
        assert_eq!(frame.status, ConnectionStatus::Ready);
        let app = chromium(&frame);
        let open = app.open.as_ref().unwrap();
        assert_eq!(open.len(), 2);
        assert_eq!(open[0].mute, Some(false));
        assert_eq!(open[1].mute, Some(true));
        let last = app.members[0].last.as_ref().unwrap();
        assert_eq!(last.gain, Some(0.75));
        assert!(open.iter().all(|p| p.id != last.id && p.gain == Some(0.5)));
        let data = &frame.snapshot;
        let unknown = &data.unattributed.as_ref().unwrap()[0];
        assert_eq!((unknown.identity, unknown.gain), (None, None));
        let inactive = data.apps.iter().find(|a| a.label == "Ardour").unwrap();
        assert!(inactive.favorite && inactive.open.as_ref().unwrap().is_empty());
        assert!(data.profiles.iter().any(|(profile, owner)| *owner
            == Some(inactive.members[0].identity.id)
            && profile.gain == Some(1.25)));
        assert!(data.suspended && data.apps.iter().any(|a| a.protection.enabled));
        assert_eq!(data.history[0].title, "Lecteur multimédia");
    }

    #[test]
    fn favorite_and_profile_refresh_are_independent_and_session_local() {
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        let app = chromium(&initial);
        demo.send(Command::Favorite(app.id, false));
        demo.send(Command::Refresh);
        let busy = demo.take().unwrap();
        assert!(busy.scanning && !chromium(&busy).favorite);
        assert_eq!(busy.saves, 1);
        assert_eq!(busy.snapshot.profiles, initial.snapshot.profiles);
        let done = demo.take().unwrap();
        assert!(!done.scanning);
        assert_ne!(done.snapshot.profiles, initial.snapshot.profiles);
        assert_eq!(done.snapshot.apps, busy.snapshot.apps);
        assert_eq!(done.snapshot.history, initial.snapshot.history);
        assert_eq!(done.recent, initial.recent);
        assert!(demo.take().is_none());
        assert!(chromium(&Demo::new(Lang::En).take().unwrap()).favorite);
    }

    #[test]
    fn ceiling_round_trip_preserves_gain_history_between_frames() {
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        let open = chromium(&initial).open.as_ref().unwrap();
        assert_eq!(open[0].ceiling, Some(10.));
        assert_eq!(open[1].ceiling, None);
        assert_eq!(
            chromium(&initial).members[0].last_ceiling,
            Some((open[0].id, 10.))
        );
        let unassigned = &initial.snapshot.unattributed.as_ref().unwrap()[0];
        assert_eq!((unassigned.gain, unassigned.ceiling), (None, Some(0.)));

        demo.toggle_ceiling();
        demo.toggle_ceiling();
        let restored = demo.take().unwrap();
        assert_eq!(chromium(&restored).open.as_ref().unwrap(), open);
        assert_eq!(restored.recent[2..], initial.recent);
        for (entry, values) in restored.recent.iter().zip([(0.5, 10.), (10., 0.5)]) {
            assert_eq!(entry.opening, open[0].id);
            assert_eq!(entry.gain, None);
            assert_eq!(entry.ceiling, Some(values));
        }

        demo.toggle_ceiling();
        let lowered = demo.take().unwrap();
        let mut expected = open.clone();
        expected[0].ceiling = Some(0.5);
        assert_eq!(chromium(&lowered).open.as_ref().unwrap(), &expected);
        demo.cycle_gain();
        let next = demo.take().unwrap();
        assert_eq!(next.recent[0].ceiling, None);
        assert_eq!(next.recent[0].gain, Some((0.5, 0.125)));
        assert_eq!(chromium(&next).open.as_ref().unwrap()[0].ceiling, Some(0.5));
        for _ in 0..210 {
            demo.toggle_ceiling();
        }
        let full = demo.take().unwrap();
        assert_eq!(full.recent.iter().filter(|e| e.gain.is_some()).count(), 200);
        assert_eq!(
            full.recent.iter().filter(|e| e.ceiling.is_some()).count(),
            200
        );
        demo.toggle_connection();
        let offline = demo.take().unwrap();
        demo.toggle_ceiling();
        assert!(demo.take().is_none());
        demo.toggle_connection();
        let back = demo.take().unwrap();
        assert_eq!(back.recent, offline.recent);
        assert_ne!(chromium(&back).open.as_ref().unwrap()[0].id, open[0].id);
    }

    #[test]
    fn gain_history_stays_bounded_and_never_bridges_unknown_or_reconnected_openings() {
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        assert_eq!(initial.recent.len(), 200);
        let firefox = initial
            .snapshot
            .apps
            .iter()
            .find(|app| app.label == "Firefox")
            .unwrap();
        for entry in &initial.recent {
            let owner = match entry.label.as_ref() {
                "Chromium" => chromium(&initial),
                "Firefox" => firefox,
                name => panic!("unexpected demo application {name}"),
            };
            assert_eq!(entry.app, Some(owner.id));
        }
        let open = chromium(&initial).open.as_ref().unwrap();
        demo.cycle_gain();
        let quiet = demo.take().unwrap();
        let changed = &quiet.recent[0];
        assert_eq!(changed.app, Some(chromium(&initial).id));
        assert_eq!(changed.opening, open[0].id);
        assert_eq!(changed.gain, Some((0.5, 0.125)));
        assert_eq!(changed.ceiling, None);
        assert!(
            initial
                .recent
                .iter()
                .all(|e| e.received < changed.received && e.opening != changed.opening)
        );
        assert_eq!(quiet.recent[1..], initial.recent[..199]);
        assert_eq!(chromium(&quiet).open.as_ref().unwrap()[1], open[1]);
        demo.cycle_gain();
        let zero = demo.take().unwrap();
        assert_eq!(zero.recent[0].gain, Some((0.125, 0.)));
        demo.cycle_gain();
        let unknown = demo.take().unwrap();
        assert_eq!(chromium(&unknown).open.as_ref().unwrap()[0].gain, None);
        assert_eq!(unknown.recent, zero.recent);
        demo.cycle_gain();
        assert_eq!(demo.take().unwrap().recent, zero.recent);

        demo.toggle_connection();
        let offline = demo.take().unwrap();
        assert_eq!(offline.status, ConnectionStatus::Offline);
        assert!(offline.snapshot.apps.iter().all(|app| app.open.is_none()));
        demo.cycle_gain();
        assert!(demo.take().is_none());
        demo.toggle_connection();
        let back = demo.take().unwrap();
        assert_eq!(back.status, ConnectionStatus::Ready);
        assert_eq!(back.recent, zero.recent);
        let id = chromium(&back).open.as_ref().unwrap()[0].id;
        assert_ne!(id, open[0].id);
        demo.cycle_gain();
        assert_eq!(demo.take().unwrap().recent[0].opening, id);
        for _ in 0..410 {
            demo.cycle_gain();
        }
        let full = demo.take().unwrap();
        assert_eq!(full.recent.len(), 200);
        assert!(
            full.recent
                .windows(2)
                .all(|w| w[0].received > w[1].received)
        );
        assert!(full.recent.iter().all(|e| e.opening == id));
    }
}
