//! In-memory source for the real panel. No worker, socket, file paths or timers.
use crate::{
    backend::{Command, ConnectionStatus, Update},
    i18n::Lang,
    model::Snapshot,
    recent::{self, Entry, Recent},
    ui,
};
use gtk4::{self as gtk, EventControllerKey, PropagationPhase, gdk, glib, prelude::*};
use libadwaita as adw;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
use volume_scout_core::{
    ApplicationPreference, AudioProperties, Catalog, Criteria, HistoryEntry, HistoryKey,
    Inheritance, MemberPreference, Preferences, ProfileKey, ProfileScan, ProfileScope, Protection,
    SavedProfile,
};
use volume_scout_native::Change;
use volume_scout_observer::{
    Direction, Endpoint, Epoch, Event, GraphEvent, GraphId, Identity, Levels, Link, LinkState,
    LivePlaybacks, Node, NodeKind, Port, Serial, StreamId,
};

const CHROMIUM: &str = "org.chromium.Chromium";
const FIREFOX: &str = "org.mozilla.firefox";
const MUSIC: &str = "com.github.th_ch.youtube_music";
const ARDOUR: &str = "org.ardour.Ardour";
const ZEN: &str = "app.zen_browser.zen";
const ZEN_NAME: &str = "Zen";
const STUDIO: &str = "app.studio";
const ZEN_STREAMS: [u64; 4] = [6, 7, 8, 9];
const GAINS: [Option<f64>; 4] = [Some(0.5), Some(0.125), Some(0.), None];

// Step numbers follow docs/observation-example.md. The engine assigns
// independent reception numbers in this interactive session.
fn zen_levels(step: u8) -> Levels {
    if step == 44 {
        return Levels {
            ceiling: Some(0.5),
            ..Default::default()
        };
    }
    Levels {
        gain: Some(match step {
            42 | 43 => 0.25,
            52 | 53 => 0.,
            _ => 1.,
        }),
        ceiling: Some(if step >= 52 { 0. } else { 10. }),
        mute: Some(step == 43 || step >= 52),
        channels: Some(match step {
            41..=45 => vec![1., 1.],
            46 => vec![0., 0.5],
            47 | 48 => vec![0.5, 0.],
            49 => vec![0., 0.],
            50 | 51 => vec![0., 1.],
            52..=54 => vec![1., 0.],
            _ => unreachable!(),
        }),
        map: match step {
            47 => Some(vec!["FR".into(), "FL".into()]),
            49 | 50 => None,
            _ => Some(vec!["FL".into(), "FR".into()]),
        },
        ..Default::default()
    }
}

pub fn attach(window: &adw::Window, panel: &ui::Panel, lang: Lang, state: Rc<RefCell<Demo>>) {
    let shortcuts = gtk::Grid::builder()
        .row_spacing(8)
        .column_spacing(16)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    let heading = gtk::Label::new(Some(
        lang.tr("Demo · Fictional data", "Démo · Données fictives"),
    ));
    heading.add_css_class("heading");
    shortcuts.attach(&heading, 0, 0, 2, 1);
    for (row, (keys, action)) in [
        ("Ctrl+E", lang.tr("Advance Zen", "Faire avancer Zen")),
        ("Ctrl+G", "Gain"),
        ("Ctrl+P", lang.tr("Mixing ceiling", "Plafond de mixage")),
        ("Ctrl+L", lang.tr("Links", "Liaisons")),
        ("Ctrl+I", lang.tr("Link tracking", "Suivi des liaisons")),
        ("Ctrl+O", lang.tr("Connection", "Connexion")),
    ]
    .into_iter()
    .enumerate()
    {
        let key = gtk::Label::new(Some(keys));
        key.add_css_class("monospace");
        let label = gtk::Label::new(Some(action));
        label.set_xalign(0.);
        shortcuts.attach(&key, 0, row as i32 + 1, 1, 1);
        shortcuts.attach(&label, 1, row as i32 + 1, 1, 1);
    }
    let studio = gtk::Button::with_label(lang.tr(
        "Add Studio · 22 playbacks (Ctrl+S)",
        "Ajouter Studio · 22 flux (Ctrl+S)",
    ));
    studio.add_css_class("suggested-action");
    studio.set_visible(state.borrow().can_add_studio());
    shortcuts.attach(&studio, 0, 7, 2, 1);
    let popover = gtk::Popover::builder().child(&shortcuts).build();
    let menu = gtk::MenuButton::builder()
        .label(lang.tr("Demo", "Démo"))
        .has_frame(false)
        .tooltip_text(lang.tr("Demo shortcuts", "Raccourcis de démo"))
        .popover(&popover)
        .build();
    menu.add_css_class("vs-header-action");
    panel.add_demo_menu(&menu);

    let add_studio = {
        let state = state.clone();
        let popover = popover.downgrade();
        move |studio: &gtk::Button| {
            if state.borrow_mut().add_studio() {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                studio.set_visible(false);
            }
        }
    };
    studio.connect_clicked(add_studio.clone());

    let keys = EventControllerKey::new();
    keys.set_propagation_phase(PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if modifiers & gtk4::accelerator_get_default_mod_mask() != gdk::ModifierType::CONTROL_MASK {
            return glib::Propagation::Proceed;
        }
        match key.to_lower() {
            gdk::Key::e => state.borrow_mut().advance_example(),
            gdk::Key::s => add_studio(&studio),
            gdk::Key::g => state.borrow_mut().cycle_gain(),
            gdk::Key::p => state.borrow_mut().toggle_ceiling(),
            gdk::Key::l => state.borrow_mut().cycle_links(),
            gdk::Key::i => state.borrow_mut().toggle_link_tracking(),
            gdk::Key::o => {
                state.borrow_mut().toggle_connection();
                let available = state.borrow().can_add_studio();
                studio.set_visible(available);
            }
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
        (ZEN, ZEN_NAME, false, None),
        (STUDIO, "Studio", false, None),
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
                name: (id == ZEN).then_some(ZEN_NAME),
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
        SavedProfile {
            key: ProfileKey::AppName(ZEN_NAME.into()),
            scope: None,
            gain: Some(if refreshed { 0.75 } else { 0.25 }),
            mute: Some(false),
            channels: Some(vec![1., 0.5]),
        },
        profile(
            ProfileKey::AppId(ZEN.into()),
            None,
            if refreshed { 0. } else { 0.5 },
            None,
        ),
        // The same text in a different namespace is only a free search hit.
        SavedProfile {
            key: ProfileKey::MediaName(ZEN_NAME.into()),
            scope: None,
            gain: None,
            mute: None,
            channels: Some(vec![0., 1.]),
        },
    ])
}

/// Step in the fictional event sequence. Displayed links always come from the engine.
#[derive(Clone, Copy)]
enum Step {
    Speakers,
    Headphones,
    Unplugged,
}

pub struct Demo {
    lang: Lang,
    step: Step,
    generation: u64,
    catalog: Catalog,
    live: LivePlaybacks,
    seed: Vec<Entry>,
    recent: Recent,
    gain: usize,
    example: u8,
    studio: bool,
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
            entry.path = None;
            // These opening numbers belong only to recent::demo_entries.
            // Never infer a recorded application's identity from its label.
            entry.app = match entry.opening.0 {
                101 | 102 => Some(chromium),
                103 => Some(firefox),
                _ => None,
            };
            let opening = *retired.entry(entry.opening).or_insert_with(|| {
                let stream = StreamId {
                    epoch,
                    serial: Serial(entry.opening.0),
                };
                live.audio_event(&mut catalog, epoch, &Event::Added(stream));
                let id = live.playback_id(stream).unwrap();
                live.audio_event(&mut catalog, epoch, &Event::Removed(stream));
                id
            });
            entry.remap_demo_opening(opening);
        }
        let mut demo = Self {
            lang,
            step: Step::Speakers,
            generation: 1,
            catalog,
            live,
            seed,
            recent: Recent::default(),
            gain: 0,
            example: 41,
            studio: false,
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
        let change = match event {
            Event::Graph(_) => Change::Graph,
            Event::Ready => Change::Ready,
            Event::Lost => Change::Lost,
            Event::Props(stream, _) => {
                Change::Props(stream.serial, self.live.playback_id(stream).unwrap())
            }
            _ => return,
        };
        let offset = self.seed.first().map_or(0, |entry| entry.received);
        self.recent.observe_event(
            &change,
            &self.catalog,
            fact.epoch,
            offset + fact.received,
            |id| {
                self.live
                    .measurement(id)
                    .map(|(n, levels)| (offset + n, levels))
            },
            |id| self.live.connections(id),
        );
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
        self.example = 41;
        for serial in ZEN_STREAMS {
            let stream = self.stream(serial);
            self.event(Event::Added(stream));
            self.event(Event::Identified(
                stream,
                Identity::new(Some(ZEN), Some(ZEN_NAME), None, None),
            ));
            self.event(Event::Props(stream, zen_levels(self.example)));
        }
        self.initial_links();
        if self.studio {
            self.studio_inventory();
        }
        self.event(Event::Ready);
    }

    fn advance_example(&mut self) {
        if !self.live.disconnected() {
            self.example = if self.example == 54 {
                41
            } else {
                self.example + 1
            };
            self.event(Event::Props(
                self.stream(ZEN_STREAMS[2]),
                zen_levels(self.example),
            ));
        }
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

    fn toggle_link_tracking(&mut self) {
        if let Some(id) = self.live.playback_id(self.stream(1))
            && let Some(view) = self.live.connections(id)
        {
            let event = if view.coverage == volume_scout_observer::Coverage::Ready {
                GraphEvent::SourcePartial(self.object(1))
            } else {
                GraphEvent::SourceReady(self.object(1))
            };
            self.event(Event::Graph(event));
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
            snapshot: Snapshot::from(&self.catalog)
                .with_positions(|id| self.live.measurement(id)?.1.map.as_deref())
                .with_connections(|id| self.live.connections(id)),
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

// Synthetic serials: playbacks 1–9 and 13–34, destinations 10–12 and 35, ports
// starting at 100 and one distinct pair of link serials per stereo route.
const SPEAKERS: u64 = 10;
const HEADPHONES: u64 = 11;
const FILTER: u64 = 12;
const STUDIO_STREAMS: std::ops::RangeInclusive<u64> = 13..=34;
const USB_HEADPHONES: u64 = 35;
const FIRST_SPEAKERS: u64 = 200;
const SECOND_SPEAKERS: u64 = 202;
const MUSIC_FILTER: u64 = 204;
const FIRST_HEADPHONES: u64 = 206;
const FIRST_STUDIO_LINK: u64 = 208;

fn endpoint(node: GraphId, side: u64) -> Endpoint {
    let port = GraphId {
        serial: Serial(100 + 2 * node.serial.0 + side),
        ..node
    };
    Endpoint { node, port }
}

impl Demo {
    fn object(&self, serial: u64) -> GraphId {
        let generation = match serial {
            HEADPHONES | FIRST_SPEAKERS | FIRST_HEADPHONES => self.generation,
            _ => 1,
        };
        GraphId {
            epoch: self.live.engine().epoch(),
            serial: Serial(serial),
            generation,
        }
    }

    fn stereo_node(&mut self, serial: u64, kind: NodeKind, name: Option<&str>) {
        let id = self.object(serial);
        let stream = (kind == NodeKind::Playback).then(|| self.stream(serial));
        self.event(Event::Graph(GraphEvent::Node(Node {
            id,
            kind,
            stream,
            name: name.map(String::from),
        })));
        let direction = if stream.is_some() {
            Direction::Output
        } else {
            Direction::Input
        };
        for (side, channel) in [(0, "FL"), (1, "FR")] {
            self.event(Event::Graph(GraphEvent::Port(Port {
                id: endpoint(id, side).port,
                node: id,
                direction,
                channel: Some(channel.into()),
            })));
        }
    }

    fn stereo_links(&mut self, first: u64, from: u64, to: u64, state: LinkState) {
        for side in 0..2 {
            let id = GraphId {
                serial: Serial(first + side),
                ..self.object(first)
            };
            self.event(Event::Graph(GraphEvent::Link(Link {
                id,
                output: endpoint(self.object(from), side),
                input: endpoint(self.object(to), side),
            })));
            self.event(Event::Graph(GraphEvent::State(id, state)));
        }
    }

    fn unlink(&mut self, first: u64) {
        for side in 0..2 {
            let id = GraphId {
                serial: Serial(first + side),
                ..self.object(first)
            };
            self.event(Event::Graph(GraphEvent::Removed(id)));
        }
    }

    fn initial_links(&mut self) {
        self.step = Step::Speakers;
        self.generation = 1;
        for serial in (1..=4).chain(ZEN_STREAMS) {
            self.stereo_node(serial, NodeKind::Playback, None);
        }
        self.stereo_node(
            SPEAKERS,
            NodeKind::Sink,
            Some(self.lang.tr("Speakers", "Haut-parleurs")),
        );
        self.stereo_node(
            FILTER,
            NodeKind::Intermediate,
            Some(self.lang.tr("Equalizer", "Égaliseur")),
        );
        self.stereo_links(FIRST_SPEAKERS, 1, SPEAKERS, LinkState::Active);
        self.stereo_links(SECOND_SPEAKERS, 2, SPEAKERS, LinkState::Active);
        self.stereo_links(MUSIC_FILTER, 3, FILTER, LinkState::Paused);
        self.event(Event::Graph(GraphEvent::Ready));
    }

    fn can_add_studio(&self) -> bool {
        !self.studio && !self.live.disconnected()
    }

    // Keep the initial example's reception and opening numbers unchanged.
    fn add_studio(&mut self) -> bool {
        if !self.can_add_studio() {
            return false;
        }
        self.studio = true;
        self.studio_inventory();
        true
    }

    fn studio_inventory(&mut self) {
        self.stereo_node(
            USB_HEADPHONES,
            NodeKind::Sink,
            Some(self.lang.tr("USB headphones", "Casque USB")),
        );
        for serial in STUDIO_STREAMS {
            let stream = self.stream(serial);
            self.event(Event::Added(stream));
            // Establish the route before attribution, so adding Studio does
            // not fill the journal with link changes during construction.
            self.stereo_node(serial, NodeKind::Playback, None);
            if serial == 33 {
                self.event(Event::Graph(GraphEvent::SourcePartial(self.object(serial))));
            } else {
                let destination = match serial {
                    22..=24 => USB_HEADPHONES,
                    _ => SPEAKERS,
                };
                let state = if serial == 30 {
                    LinkState::Paused
                } else {
                    LinkState::Active
                };
                let first = FIRST_STUDIO_LINK + 2 * (serial - STUDIO_STREAMS.start());
                self.stereo_links(first, serial, destination, state);
            }
            self.event(Event::Identified(
                stream,
                Identity::new(Some(STUDIO), None, None, None),
            ));
            let mut levels = Levels {
                gain: Some(1.),
                ceiling: Some(10.),
                mute: Some(false),
                channels: Some(vec![1., 1.]),
                map: Some(vec!["FL".into(), "FR".into()]),
                ..Default::default()
            };
            match serial {
                19..=21 => levels.gain = Some(0.5),
                25 => levels.gain = Some(0.),
                26 => levels.mute = Some(true),
                27 => levels.ceiling = Some(2.),
                28 => levels.map = Some(vec!["FR".into(), "FL".into()]),
                29 => levels.channels = Some(vec![0.5, 1.]),
                31 | 32 => levels.gain = None,
                34 => levels.map = None,
                _ => {}
            }
            self.event(Event::Props(stream, levels));
        }
    }

    fn cycle_links(&mut self) {
        if self.live.disconnected() {
            return;
        }
        self.step = match self.step {
            Step::Speakers => {
                self.stereo_node(
                    HEADPHONES,
                    NodeKind::Sink,
                    Some(self.lang.tr("Headphones", "Casque")),
                );
                // Alternate both observed orders. History sees every transition
                // even when the two destinations overlap for less than a frame.
                let remove_first = self.generation.is_multiple_of(2);
                if remove_first {
                    self.unlink(FIRST_SPEAKERS);
                }
                self.stereo_links(FIRST_HEADPHONES, 1, HEADPHONES, LinkState::Active);
                if !remove_first {
                    self.unlink(FIRST_SPEAKERS);
                }
                Step::Headphones
            }
            Step::Headphones => {
                self.unlink(FIRST_HEADPHONES);
                let node = self.object(HEADPHONES);
                for side in 0..2 {
                    self.event(Event::Graph(GraphEvent::Removed(endpoint(node, side).port)));
                }
                self.event(Event::Graph(GraphEvent::Removed(node)));
                Step::Unplugged
            }
            Step::Unplugged => {
                self.generation += 1;
                self.stereo_links(FIRST_SPEAKERS, 1, SPEAKERS, LinkState::Active);
                Step::Speakers
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::App;
    use volume_scout_observer::{Coverage, FieldChange};

    fn chromium(frame: &Update) -> &App {
        frame
            .snapshot
            .apps
            .iter()
            .find(|a| a.label == "Chromium")
            .unwrap()
    }

    fn zen(frame: &Update) -> &App {
        frame
            .snapshot
            .apps
            .iter()
            .find(|a| a.label == "Zen")
            .unwrap()
    }

    #[test]
    fn studio_adds_22_comparable_openings_without_changing_zen() {
        let mut demo = Demo::new(Lang::Fr);
        let before = demo.take().unwrap();
        assert!(demo.can_add_studio());
        assert!(demo.add_studio());
        let frame = demo.take().unwrap();
        assert!(!demo.add_studio());
        assert!(demo.take().is_none());
        assert_eq!(frame.recent, before.recent);
        assert_eq!(zen(&frame), zen(&before));
        let studio = frame
            .snapshot
            .apps
            .iter()
            .find(|a| a.label == "Studio")
            .unwrap();
        let open = studio.open.as_ref().unwrap();
        assert_eq!(open.len(), 22);
        let paths = &frame.snapshot.connections;
        let positions = &frame.snapshot.positions;
        let speakers = &paths[&open[0].id].destinations[0].node;
        assert_eq!(speakers.name.as_deref(), Some("Haut-parleurs"));
        for (i, p) in open.iter().enumerate() {
            assert_eq!(p.id.0, 13 + i as u64);
            assert_eq!(p.identity, Some(studio.members[0].identity.id));
            if i < 6 {
                assert_eq!(
                    (p.gain, p.ceiling, p.mute),
                    (Some(1.), Some(10.), Some(false))
                );
                assert_eq!(p.channels.as_deref(), Some([1., 1.].as_slice()));
                assert_eq!(positions[&p.id], ["FL", "FR"]);
                let route = &paths[&p.id];
                assert_eq!(route.coverage, Coverage::Ready);
                assert_eq!(route.destinations.len(), 1);
                let dest = &route.destinations[0];
                assert_eq!(&dest.node, speakers);
                assert_eq!(dest.links.len(), 2);
                assert!(
                    dest.links
                        .iter()
                        .all(|link| link.state == LinkState::Active)
                );
            }
        }
        assert!(open[6..9].iter().all(|p| p.gain == Some(0.5)));
        for p in &open[9..12] {
            let dest = &paths[&p.id].destinations[0].node;
            assert_eq!(dest.name.as_deref(), Some("Casque USB"));
            assert_ne!(dest.id, speakers.id);
        }
        assert_eq!(open[12].gain, Some(0.));
        assert_eq!(open[13].mute, Some(true));
        assert_eq!(open[14].ceiling, Some(2.));
        assert_eq!(positions[&open[15].id], ["FR", "FL"]);
        assert_eq!(open[16].channels.as_deref(), Some([0.5, 1.].as_slice()));
        assert_eq!(
            paths[&open[17].id].destinations[0].links[0].state,
            LinkState::Paused
        );
        assert!(open[18..20].iter().all(|p| p.gain.is_none()));
        assert_eq!(paths[&open[20].id].coverage, Coverage::Partial);
        assert!(!positions.contains_key(&open[21].id));

        demo.advance_example();
        let changed = demo.take().unwrap();
        assert_eq!(changed.recent[0].opening.0, 11);
        assert_eq!(changed.recent[0].gain, Some((1., 0.25)));
        demo.toggle_connection();
        let offline = demo.take().unwrap();
        assert!(offline.snapshot.connections.is_empty());
        demo.toggle_connection();
        let back = demo.take().unwrap();
        let reopened = back
            .snapshot
            .apps
            .iter()
            .find(|a| a.id == studio.id)
            .unwrap();
        let next = reopened.open.as_ref().unwrap();
        assert_eq!(next.len(), 22);
        assert!(next.iter().all(|p| p.id > open[21].id));
        assert_eq!(back.recent, changed.recent);
        assert!(!demo.can_add_studio());

        let mut offline_first = Demo::new(Lang::En);
        offline_first.toggle_connection();
        assert!(!offline_first.can_add_studio());
        assert!(!offline_first.add_studio());
        offline_first.toggle_connection();
        assert!(offline_first.can_add_studio());
    }

    #[test]
    fn zen_profiles_match_both_supplied_criteria_without_claiming_ownership() {
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        let member = &zen(&initial).members[0];
        let criteria = member.criteria.as_ref().unwrap().properties();
        assert_eq!(criteria.name, Some("Zen"));
        assert_eq!(criteria.app_id, Some("app.zen_browser.zen"));
        assert!(
            zen(&initial)
                .open
                .as_ref()
                .unwrap()
                .iter()
                .all(|p| p.identity == Some(member.identity.id))
        );

        demo.send(Command::Refresh);
        assert!(demo.take().unwrap().scanning);
        let refreshed = demo.take().unwrap();
        assert_eq!(zen(&refreshed), zen(&initial));
        for (frame, by_name, by_id) in [(&initial, 0.25, 0.5), (&refreshed, 0.75, 0.)] {
            let find = |key| {
                let (profile, owner) = frame
                    .snapshot
                    .profiles
                    .iter()
                    .find(|(p, _)| p.key == key)
                    .unwrap();
                assert_eq!(*owner, None);
                profile
            };
            let name = find(ProfileKey::AppName(criteria.name.unwrap().into()));
            assert_eq!(name.gain, Some(by_name));
            assert_eq!(name.channels, Some(vec![1., 0.5]));
            let id = find(ProfileKey::AppId(criteria.app_id.unwrap().into()));
            assert_eq!(id.gain, Some(by_id));
            assert_eq!(id.mute, None);
            let media = find(ProfileKey::MediaName("Zen".into()));
            assert_eq!(media.gain, None);
            assert_eq!(media.channels, Some(vec![0., 1.]));
            assert_eq!(
                find(ProfileKey::SharedNotification).scope,
                Some(ProfileScope::Shared)
            );
        }
    }

    #[test]
    fn zen_example_keeps_every_reading_of_the_third_playback_between_frames() {
        use FieldChange::{Changed, Interrupted, Resumed, Unchanged};
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        let open = zen(&initial).open.as_ref().unwrap();
        assert_eq!(open.len(), 4);
        let third = open[2].id;
        assert_eq!(
            Some(third),
            demo.live.playback_id(demo.stream(ZEN_STREAMS[2]))
        );
        assert!(
            open.iter()
                .all(|p| p.gain == Some(1.) && p.mute == Some(false))
        );
        assert!(
            initial
                .recent
                .iter()
                .all(|e| e.app != Some(zen(&initial).id))
        );

        demo.advance_example(); // 42
        demo.advance_example(); // 43
        let muted = demo.take().unwrap();
        let observed = zen(&muted).open.as_ref().unwrap();
        assert_eq!(
            (observed[2].gain, observed[2].mute),
            (Some(0.25), Some(true))
        );
        assert_eq!(observed[..2], open[..2]);
        assert_eq!(observed[3], open[3]);
        assert_eq!(chromium(&muted), chromium(&initial));

        demo.advance_example(); // 44
        demo.advance_example(); // 45
        let back = demo.take().unwrap();
        assert_eq!(zen(&back).open.as_ref().unwrap(), open);
        assert_eq!(back.snapshot.connections, initial.snapshot.connections);
        let changes: Vec<_> = back
            .recent
            .iter()
            .rev()
            .filter(|e| e.app == Some(zen(&initial).id))
            .map(|entry| {
                let comparison = entry.comparison.as_ref().unwrap();
                assert_eq!(entry.opening, third);
                assert_eq!(comparison.after.opening, third);
                assert_eq!(comparison.after.received, entry.received);
                comparison
            })
            .collect();
        assert_eq!(changes.len(), 4);
        for pair in changes.windows(2) {
            assert_eq!(pair[1].before.as_ref(), Some(&pair[0].after));
        }
        let first = changes[0].before.as_ref().unwrap();
        assert!(first.received < changes[0].after.received);
        assert_eq!(first.opening, third);
        assert_eq!(first.levels.gain, Some(1.));
        assert_eq!(first.levels.channels, Some(vec![1., 1.]));
        assert_eq!(first.levels.map, Some(vec!["FL".into(), "FR".into()]));
        assert_eq!(changes[0].gain, Changed);
        assert_eq!(changes[0].channels, Unchanged);
        assert_eq!(changes[1].gain, Unchanged);
        assert_eq!(changes[1].mute, Changed);
        assert_eq!(
            changes[2].after.levels,
            Levels {
                ceiling: Some(0.5),
                ..Default::default()
            }
        );
        assert_eq!(changes[3].after.levels, first.levels);
        for (c, expected) in [(changes[2], Interrupted), (changes[3], Resumed)] {
            assert_eq!(c.ceiling, Changed);
            assert_eq!([c.gain, c.mute, c.channels, c.map], [expected; 4]);
        }
    }

    #[test]
    fn current_positions_follow_the_opening_and_disappear_on_gaps() {
        let mut demo = Demo::new(Lang::En);
        let frame = demo.take().unwrap();
        let ids: Vec<_> = zen(&frame).open.iter().flatten().map(|p| p.id).collect();
        for step in 42..=51 {
            demo.advance_example();
            let frame = demo.take().unwrap();
            for (index, id) in ids.iter().enumerate() {
                let expected = zen_levels(if index == 2 { step } else { 41 });
                assert_eq!(frame.snapshot.positions.get(id), expected.map.as_ref());
            }
        }
        demo.toggle_connection();
        assert!(demo.take().unwrap().snapshot.positions.is_empty());
        demo.toggle_connection();
        let reconnected = demo.take().unwrap();
        assert!(
            ids.iter()
                .all(|id| !reconnected.snapshot.positions.contains_key(id))
        );
    }

    #[test]
    fn zen_vectors_and_maps_change_independently_and_repeats_update_the_reference() {
        use FieldChange::{Changed, Interrupted, Resumed, Unchanged, Unknown};
        let mut demo = Demo::new(Lang::Fr);
        for _ in 42..=45 {
            demo.advance_example();
        }
        for (channels, map) in [
            (Changed, Unchanged), // 46
            (Changed, Changed),
            (Unchanged, Changed),
            (Changed, Interrupted),
            (Changed, Unknown),
            (Unchanged, Resumed),
            (Changed, Unchanged), // 52
        ] {
            demo.advance_example();
            let frame = demo.take().unwrap();
            let c = frame.recent[0].comparison.as_ref().unwrap();
            assert_eq!((c.channels, c.map), (channels, map));
        }
        demo.advance_example(); // 53
        let repeat = demo.take().unwrap();
        let previous = repeat.recent[0].received;
        demo.advance_example(); // 54
        let last = demo.take().unwrap();
        let c = last.recent[0].comparison.as_ref().unwrap();
        assert_eq!(last.recent[0].gain, Some((0., 1.)));
        assert_eq!(c.before.as_ref().unwrap().received, previous + 1);
        assert_eq!(c.after.received, previous + 2);
        demo.toggle_connection();
        let offline = demo.take().unwrap();
        demo.advance_example();
        assert!(demo.take().is_none());
        demo.toggle_connection();
        let connected = demo.take().unwrap();
        assert_eq!(connected.recent, offline.recent);
        demo.advance_example();
        let restarted = demo.take().unwrap();
        assert_ne!(restarted.recent[0].opening, last.recent[0].opening);
        assert_eq!(restarted.recent[0].gain, Some((1., 0.25)));
    }

    #[test]
    fn partial_first_opening_keeps_second_opening_changes_and_resumes_without_a_delta() {
        use crate::recent::Marker;
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        let open = chromium(&initial).open.as_ref().unwrap();
        let (a, b) = (open[0].id, open[1].id);
        demo.toggle_link_tracking();
        demo.cycle_links(); // Change A during the gap.
        demo.unlink(SECOND_SPEAKERS); // B remains fully observable.
        let during = demo.take().unwrap();
        assert_eq!(during.snapshot.connections[&a].coverage, Coverage::Partial);
        assert_eq!(during.snapshot.connections[&b].coverage, Coverage::Ready);
        assert!(during.snapshot.connections[&b].destinations.is_empty());
        demo.toggle_link_tracking();
        let after = demo.take().unwrap();
        assert_eq!(after.snapshot.apps, initial.snapshot.apps);
        let resumed = &after.snapshot.connections[&a];
        assert_eq!(
            resumed.destinations[0].node.name.as_deref(),
            Some("Headphones")
        );
        assert_eq!(after.recent.len(), initial.recent.len() + 4);
        let facts = &after.recent[..4];
        assert_eq!(facts[3].opening, a);
        assert_eq!(facts[3].marker, Some(Marker::Interrupted));
        assert_eq!(facts[0].opening, a);
        assert_eq!(facts[0].marker, Some(Marker::Resumed(resumed.clone())));
        assert_eq!(facts[0].interrupted_at, Some(facts[3].received));
        assert!(facts[0].path.is_none() && facts[3].path.is_none());
        for entry in &facts[1..3] {
            assert_eq!(entry.opening, b);
            assert!(entry.path.is_some() && entry.interrupted_at.is_none());
        }
        assert!(
            facts
                .windows(2)
                .all(|pair| pair[0].received > pair[1].received)
        );
        assert!(
            facts
                .iter()
                .all(|entry| entry.gain.is_none() && entry.ceiling.is_none())
        );
    }

    #[test]
    fn one_opening_moves_in_both_orders_without_touching_mixer_readings() {
        let mut demo = Demo::new(Lang::Fr);
        let initial = demo.take().unwrap();
        let open = chromium(&initial).open.as_ref().unwrap();
        let (a, b) = (open[0].id, open[1].id);
        let paths = &initial.snapshot.connections;
        assert_eq!((a.0, b.0), (4, 5));
        for id in [a, b] {
            let dest = &paths[&id].destinations[0];
            assert_eq!(dest.node.name.as_deref(), Some("Haut-parleurs"));
            assert_eq!(dest.links.len(), 2);
            assert!(
                dest.links
                    .iter()
                    .all(|link| link.state == LinkState::Active)
            );
        }
        let mut last = initial.recent[0].received;
        let mut speakers = paths[&a].clone();
        for overlap in [true, false] {
            demo.cycle_links();
            let moved = demo.take().unwrap();
            let headphones = &moved.snapshot.connections[&a];
            assert_eq!(headphones.destinations.len(), 1);
            assert_eq!(
                headphones.destinations[0].node.name.as_deref(),
                Some("Casque")
            );
            assert_eq!(headphones.destinations[0].links.len(), 2);
            let changes = moved
                .recent
                .iter()
                .take_while(|e| e.received > last)
                .map(|entry| entry.path.as_ref().unwrap().1.destinations.len())
                .collect::<Vec<_>>();
            assert!(changes.contains(&if overlap { 2 } else { 0 }));
            assert!(!changes.contains(&if overlap { 0 } else { 2 }));

            demo.cycle_links();
            let unplugged = demo.take().unwrap();
            let empty = &unplugged.snapshot.connections[&a];
            assert_eq!(empty.coverage, Coverage::Ready);
            assert!(empty.destinations.is_empty());
            demo.cycle_links();
            let restored = demo.take().unwrap();
            let next = &restored.snapshot.connections[&a];
            assert_eq!(next.destinations[0].node, speakers.destinations[0].node);
            assert_ne!(
                next.destinations[0].links[0].link.id,
                speakers.destinations[0].links[0].link.id
            );
            speakers = next.clone();
            last = restored.recent[0].received;
            for frame in [&moved, &unplugged, &restored] {
                assert_eq!(frame.snapshot.apps, initial.snapshot.apps);
                assert_eq!(frame.snapshot.connections[&b], paths[&b]);
                assert!(
                    frame
                        .recent
                        .iter()
                        .filter(|e| e.path.is_some())
                        .all(|e| e.opening == a && e.gain.is_none() && e.ceiling.is_none())
                );
                assert_eq!(
                    frame.recent.iter().filter(|e| e.gain.is_some()).count(),
                    200
                );
            }
        }
        demo.toggle_connection();
        let offline = demo.take().unwrap();
        assert!(offline.snapshot.connections.is_empty());
        demo.cycle_links();
        assert!(demo.take().is_none());
        demo.toggle_connection();
        let back = demo.take().unwrap();
        assert!(!back.snapshot.connections.contains_key(&a));
        assert_eq!(back.recent, offline.recent);
    }

    #[test]
    fn direct_links_distinguish_coverage_states_channels_and_namesakes() {
        let lang = Lang::En;
        let mut demo = Demo::new(lang);
        let initial = demo.take().unwrap();
        let paths = &initial.snapshot.connections;
        let unknown = &initial.snapshot.unattributed.as_ref().unwrap()[0];
        assert_eq!(lang.connections(paths.get(&unknown.id)), "No visible links");
        assert_eq!(lang.connections(None), "Links unknown");
        let music = demo.live.playback_id(demo.stream(3)).unwrap();
        let summary = lang.connections(paths.get(&music));
        assert!(summary.contains("Intermediate") && summary.contains("Paused"));

        let id = chromium(&initial).open.as_ref().unwrap()[0].id;
        let mut view = paths[&id].clone();
        let mut second = view.destinations[0].clone();
        second.node.id.generation += 1;
        second.links[0].state = LinkState::Negotiating;
        second.links[1].state = LinkState::Error;
        second.links[1].input.channel = None;
        view.destinations.push(second);
        let summary = lang.connections(Some(&view));
        assert!(summary.starts_with("Mixed states · 2 destinations"));
        assert_eq!(summary.matches("Speakers").count(), 2);
        let details = lang.connection_details(id.0, Some(&view));
        assert!(details.contains("FL → FL   ·   Negotiating"));
        assert!(details.contains("FR → ?   ·   Error"));
        view.destinations[0].node.name = None;
        view.destinations[1].node.name = Some("  ".into());
        view.coverage = Coverage::Partial;
        let french = Lang::Fr.connections(Some(&view));
        assert!(french.contains("Vue partielle"));
        assert_eq!(french.matches("Sans nom").count(), 2);
        view.destinations.clear();
        for coverage in [Coverage::Partial, Coverage::Discovering, Coverage::Lost] {
            view.coverage = coverage;
            assert_ne!(lang.connections(Some(&view)), "No visible links");
        }
    }

    #[test]
    fn compact_link_state_precedes_long_names_in_both_languages() {
        let mut demo = Demo::new(Lang::En);
        let initial = demo.take().unwrap();
        let id = chromium(&initial).open.as_ref().unwrap()[0].id;
        let mut view = initial.snapshot.connections[&id].clone();
        view.destinations[0].node.name = Some("Long destination ".repeat(30));
        for (state, en, fr) in [
            (LinkState::Paused, "Paused", "En pause"),
            (LinkState::Error, "Error", "Erreur"),
        ] {
            for link in &mut view.destinations[0].links {
                link.state = state;
            }
            assert!(Lang::En.connections(Some(&view)).starts_with(en));
            assert!(Lang::Fr.connections(Some(&view)).starts_with(fr));
            view.destinations[0].links[0].state = LinkState::Active;
            assert!(
                Lang::En
                    .connections(Some(&view))
                    .starts_with("Mixed states")
            );
            assert!(
                Lang::Fr
                    .connections(Some(&view))
                    .starts_with("États différents")
            );
        }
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
            let c = entry.comparison.as_ref().unwrap();
            assert_eq!(c.after.opening, entry.opening);
            assert_eq!(c.before.as_ref().unwrap().opening, entry.opening);
            assert_eq!(c.after.received, entry.received);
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
        assert_eq!(unknown.recent[0].gain, None);
        assert_eq!(
            unknown.recent[0].comparison.as_ref().unwrap().gain,
            FieldChange::Interrupted
        );
        assert_eq!(unknown.recent[1..], zero.recent);
        demo.cycle_gain();
        let resumed = demo.take().unwrap();
        assert_eq!(resumed.recent[0].gain, None);
        assert_eq!(
            resumed.recent[0].comparison.as_ref().unwrap().gain,
            FieldChange::Resumed
        );
        assert_eq!(resumed.recent[1..], unknown.recent);

        demo.toggle_connection();
        let offline = demo.take().unwrap();
        assert_eq!(offline.status, ConnectionStatus::Offline);
        assert!(offline.snapshot.apps.iter().all(|app| app.open.is_none()));
        demo.cycle_gain();
        assert!(demo.take().is_none());
        demo.toggle_connection();
        let back = demo.take().unwrap();
        assert_eq!(back.status, ConnectionStatus::Ready);
        assert_eq!(back.recent, resumed.recent);
        let id = chromium(&back).open.as_ref().unwrap()[0].id;
        assert_ne!(id, open[0].id);
        demo.cycle_gain();
        assert_eq!(demo.take().unwrap().recent[0].opening, id);
        for _ in 0..410 {
            demo.cycle_gain();
        }
        let full = demo.take().unwrap();
        assert_eq!(full.recent.len(), 400);
        assert_eq!(full.recent.iter().filter(|e| e.gain.is_some()).count(), 200);
        assert!(
            full.recent
                .windows(2)
                .all(|w| w[0].received > w[1].received)
        );
        assert!(full.recent.iter().all(|e| e.opening == id));
    }
}
