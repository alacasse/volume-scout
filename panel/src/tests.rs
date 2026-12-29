use crate::{
    i18n::Lang::{En, Fr},
    model::{Filter, Snapshot},
};
use volume_scout_core::{
    AppIdScope, AudioProperties, Catalog, HistoryEntry, HistoryKey, IdentityId, Playback,
    PlaybackId, ProfileKey, ProfileScan, ProfileScope, SavedProfile,
};
use volume_scout_observer::{Epoch, Event, Identity, Levels, LivePlaybacks, Serial, StreamId};

#[test]
fn two_playbacks_removal_loss_and_reconnection() {
    let mut catalog = Catalog::new([]).unwrap();
    let epoch = Epoch(1);
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    let stream = |serial| StreamId {
        epoch,
        serial: Serial(serial),
    };
    let (a, b) = (stream(9), stream(2));
    let identify =
        |s| Event::Identified(s, Identity::new(None, Some("Radio"), Some("radio"), None));
    let measure = |s, gain, mute| {
        Event::Props(
            s,
            Levels {
                gain,
                mute: Some(mute),
                channels: Some(vec![0.625, 0.875]),
                ..Default::default()
            },
        )
    };
    for event in [
        Event::Added(a),
        identify(a),
        measure(a, Some(0.125), false),
        Event::Added(b),
        identify(b),
        measure(b, Some(0.), true),
        Event::Added(stream(7)),
        Event::Ready,
    ] {
        live.audio_event(&mut catalog, epoch, &event);
    }
    let id = catalog.applications().next().unwrap().id;
    catalog.set_favorite(id, true).unwrap();
    let frame = Snapshot::from(&catalog);
    assert_eq!(frame.apps.len(), 1);
    assert_eq!(frame.unattributed.as_ref().unwrap().len(), 1);
    let app = &frame.apps[0];
    assert!(Filter::Main.includes(app));
    let open = app.open.as_deref().unwrap();
    assert_eq!(open.len(), 2);
    let (first, second) = (&open[0], &open[1]);
    assert_ne!(first.id, second.id);
    assert_eq!(Fr.app_summary(app, &frame), "2 lectures");
    let current = Fr.playbacks(open, Some(app));
    assert!(current.contains(&format!(
        "#{}   Gain 0,125   ·   Sourdine désactivée",
        first.id.0
    )));
    assert!(current.contains(&format!("#{}   Gain 0   ·   Sourdine activée", second.id.0)));
    assert!(Fr.details(app, &frame).starts_with(&current));

    live.audio_event(&mut catalog, epoch, &Event::Removed(b));
    let one = Snapshot::from(&catalog);
    let app = &one.apps[0];
    assert_eq!(app.id, id);
    assert_eq!(app.open.as_deref(), Some(std::slice::from_ref(first)));
    assert_eq!(app.members[0].last.as_ref(), Some(second));
    let details = Fr.details(app, &one);
    assert!(details.contains("Canaux  0,625 · 0,875"));
    assert!(details.contains("Dernière mesure en direct"));

    live.audio_event(&mut catalog, epoch, &measure(a, None, false));
    let missing = Snapshot::from(&catalog);
    assert!(
        En.details(&missing.apps[0], &missing)
            .contains("Gain unknown")
    );
    live.audio_event(&mut catalog, epoch, &Event::Lost);
    let lost = Snapshot::from(&catalog);
    assert_eq!(lost.unattributed, None);
    assert_eq!(lost.apps[0].open, None);
    assert_eq!(lost.apps[0].members[0].last.as_ref(), Some(second));
    assert_eq!(Fr.app_summary(&lost.apps[0], &lost), "Activité inconnue");
    live.reconnect(&mut catalog, Epoch(2));
    live.audio_event(&mut catalog, Epoch(2), &Event::Ready);
    let empty = Snapshot::from(&catalog);
    assert_eq!(empty.apps[0].id, id);
    assert_eq!(empty.apps[0].open, Some(vec![]));
    assert_eq!(empty.apps[0].members[0].last.as_ref(), Some(second));
}

#[test]
fn inactive_gain_requires_a_visible_dedicated_link() {
    let mut c = Catalog::new([]).unwrap();
    let id = c
        .discover(
            "Radio",
            AudioProperties {
                app_id: Some("radio"),
                ..Default::default()
            },
            AppIdScope::Distinct,
        )
        .unwrap();
    let key = ProfileKey::AppId("radio".into());
    let scan = |scope| {
        ProfileScan::Complete(vec![SavedProfile {
            key: key.clone(),
            gain: Some(0.),
            mute: None,
            channels: None,
            scope,
        }])
    };
    let summary = |c: &Catalog| {
        let frame = Snapshot::from(c);
        Fr.app_summary(&frame.apps[0], &frame)
    };
    c.replace_playbacks(Some(vec![])).unwrap();
    for scope in [None, Some(ProfileScope::Shared)] {
        c.update_profiles(scan(scope));
        assert_eq!(summary(&c), "Inactive");
        let visible = Snapshot::from(&c).profiles;
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].1, None);
        assert!(Fr.saved_levels(&visible[0].0).contains("Gain mémorisé 0"));
    }
    c.update_profiles(scan(Some(ProfileScope::Dedicated)));
    assert!(summary(&c).contains("Gain mémorisé 0"));
    assert!(summary(&c).contains("Dernière lecture complète"));
    c.update_profiles(ProfileScan::Partial(vec![]));
    assert!(summary(&c).contains("Données périmées"));
    c.replace_playbacks(None).unwrap();
    assert_eq!(summary(&c), "Activité inconnue");
    c.replace_playbacks(Some(vec![Playback {
        id: PlaybackId(4),
        identity: Some(id),
        gain: None,
        ceiling: None,
        mute: None,
        channels: None,
        scope: None,
    }]))
    .unwrap();
    assert!(!summary(&c).contains("mémorisé"));
    c.replace_playbacks(Some(vec![])).unwrap();
    c.restrict_profiles(Some(vec![key]));
    assert_eq!(summary(&c), "Inactive");
    assert!(Snapshot::from(&c).profiles.is_empty());
}

#[test]
fn filters_are_independent_and_history_never_creates_apps() {
    let mut c = Catalog::new([
        (IdentityId(1), "Radio".into()),
        (IdentityId(2), "Music".into()),
    ])
    .unwrap();
    let membership = c.applications().next().unwrap().membership;
    c.set_protection(membership, true).unwrap();
    c.set_suspended(true);
    c.replace_history(&[HistoryEntry {
        key: HistoryKey::AppName("Radio".into()),
        title: "Old radio".into(),
        gain: Some(0.35),
        mute: None,
    }])
    .unwrap();
    c.replace_playbacks(Some(vec![])).unwrap();
    let frame = Snapshot::from(&c);
    let count = |filter: Filter| frame.apps.iter().filter(|a| filter.includes(a)).count();
    assert_eq!(count(Filter::Main), 0);
    assert_eq!(count(Filter::All), 2);
    assert!(frame.suspended);
    assert_eq!(
        frame.apps.iter().filter(|a| a.protection.enabled).count(),
        1
    );
    assert_eq!(frame.history.len(), 1);
    assert_eq!(frame.history[0].title, "Old radio");
    assert_eq!(En.level(frame.history[0].gain), "0.35");
    let details = En.details(&frame.apps[0], &frame);
    assert!(!details.contains("0.35"));
    assert!(details.contains("Identity #1"));
    assert!(!details.contains("Requested gain"));
    assert!(!details.contains("suspension"));
}

#[test]
fn saved_choices_never_change_the_visible_readings_or_filters() {
    use volume_scout_core::Inheritance;
    let id = IdentityId(1);
    let mut catalog = Catalog::new([(id, "Radio".into())]).unwrap();
    catalog.replace_playbacks(Some(vec![])).unwrap();
    let mut frame = Snapshot::from(&catalog);
    for lang in [Fr, En] {
        let baseline = Snapshot::from(&catalog);
        let details = lang.details(&baseline.apps[0], &baseline);
        assert!(details.contains("Radio"));
        assert!(!details.to_lowercase().contains("protection"));
        for enabled in [false, true] {
            for suspended in [false, true] {
                for inheritance in [Inheritance::Inherit, Inheritance::Exclude] {
                    frame.suspended = suspended;
                    let app = &mut frame.apps[0];
                    app.protection.enabled = enabled;
                    app.protection.custom_gain = Some(0.875);
                    app.members[0].identity.inheritance = inheritance;
                    let app = &frame.apps[0];
                    assert_eq!(lang.details(app, &frame), details);
                    assert_eq!(lang.app_summary(app, &frame), "Inactive");
                    assert!(!Filter::Main.includes(app));
                    assert!(Filter::All.includes(app));
                }
            }
        }
    }
}

#[test]
fn same_label_retains_distinguishing_criteria() {
    let mut c = Catalog::new([]).unwrap();
    for binary in ["player-a", "player-b"] {
        c.discover(
            "Radio",
            AudioProperties {
                name: Some("Radio"),
                binary: Some(binary),
                ..Default::default()
            },
            AppIdScope::SharedOrUnknown,
        )
        .unwrap();
    }
    let snapshot = Snapshot::from(&c);
    assert_eq!(snapshot.apps.len(), 2);
    for (app, binary) in snapshot.apps.iter().zip(["player-a", "player-b"]) {
        assert_eq!(app.label, "Radio");
        assert!(Fr.details(app, &snapshot).contains(binary));
    }
}

#[test]
fn independent_ceiling_survives_missing_gain_without_replacing_it() {
    use volume_scout_observer::NodeState;

    let mut catalog = Catalog::new([]).unwrap();
    let epoch = Epoch(1);
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    let stream = |serial| StreamId {
        epoch,
        serial: Serial(serial),
    };
    let (a, b) = (stream(1), stream(2));
    let identify =
        |s| Event::Identified(s, Identity::new(None, Some("Radio"), Some("radio"), None));
    let measure = |s, gain, ceiling| {
        Event::Props(
            s,
            Levels {
                gain,
                ceiling,
                ..Default::default()
            },
        )
    };
    for event in [
        Event::Added(a),
        identify(a),
        measure(a, Some(0.25), Some(10.)),
        Event::Added(b),
        identify(b),
        measure(b, None, Some(0.)),
        Event::Ready,
    ] {
        live.audio_event(&mut catalog, epoch, &event);
    }
    let first = Snapshot::from(&catalog);
    let app = &first.apps[0];
    let open = app.open.as_ref().unwrap();
    let (gain_source, ceiling_source) = (open[0].id, open[1].id);
    assert_eq!((open[0].gain, open[0].ceiling), (Some(0.25), Some(10.)));
    assert_eq!((open[1].gain, open[1].ceiling), (None, Some(0.)));
    let member = &app.members[0];
    assert_eq!(member.last.as_ref(), Some(&open[0]));
    assert_eq!(member.last_ceiling, Some((ceiling_source, 0.)));
    let details = Fr.details(app, &first);
    assert!(details.contains("Plafond de mixage 10"));
    assert!(details.contains("Gain inconnu   ·   Sourdine inconnue   ·   Plafond de mixage 0"));
    assert!(details.contains(&format!(
        "Dernier plafond de mixage   ·   Lecture #{}   ·   0×",
        ceiling_source.0
    )));

    live.audio_event(&mut catalog, epoch, &Event::State(b, NodeState::Suspended));
    assert_eq!(Snapshot::from(&catalog), first);
    live.audio_event(&mut catalog, epoch, &Event::Removed(b));
    live.audio_event(&mut catalog, epoch, &measure(a, Some(0.75), None));
    let second = Snapshot::from(&catalog);
    let app = &second.apps[0];
    let p = &app.open.as_ref().unwrap()[0];
    assert_eq!((p.id, p.gain, p.ceiling), (gain_source, Some(0.75), None));
    assert_eq!(app.members[0].last.as_ref(), Some(p));
    assert_eq!(app.members[0].last_ceiling, member.last_ceiling);
    let details = En.details(app, &second);
    assert!(details.contains("Mixing ceiling unknown"));
    assert!(details.contains(&format!(
        "Last mixing ceiling   ·   Playback #{}   ·   0×",
        ceiling_source.0
    )));
    live.audio_event(&mut catalog, epoch, &Event::Lost);
    let offline = Snapshot::from(&catalog);
    assert_eq!(offline.apps[0].open, None);
    assert_eq!(offline.apps[0].members[0].last_ceiling, member.last_ceiling);
}

#[test]
fn ceiling_details_retain_precision_on_both_sides_of_unity() {
    let id = IdentityId(1);
    let mut catalog = Catalog::new([(id, "Radio".into())]).unwrap();
    let sample = |ceiling| Playback {
        id: PlaybackId(1),
        identity: Some(id),
        gain: None,
        ceiling: Some(ceiling),
        mute: None,
        channels: None,
        scope: None,
    };
    for (iteration, (value, en, fr)) in [
        (0.99999, "0.99999×", "0,99999×"),
        (1.00001, "1.00001×", "1,00001×"),
    ]
    .into_iter()
    .enumerate()
    {
        let p = sample(value);
        catalog.record_live(iteration as u64 + 1, &p);
        catalog.replace_playbacks(Some(vec![p])).unwrap();
        let snapshot = Snapshot::from(&catalog);
        for (lang, expected) in [(En, en), (Fr, fr)] {
            let details = lang.details(&snapshot.apps[0], &snapshot);
            // Current playback and the independent last ceiling.
            assert_eq!(details.matches(expected).count(), 2);
        }
    }
}

use crate::recent::Recent;
use volume_scout_native::Change;
use volume_scout_observer::{
    Connections, Coverage, Direction, Endpoint, GraphEvent, GraphId, Link, LinkState, Node,
    NodeKind, Port,
};

const A: u64 = 10;
const B: u64 = 20;
const SPEAKERS: u64 = 30;
const HEADSET: u64 = 40;

fn id(serial: u64) -> GraphId {
    GraphId {
        epoch: Epoch(1),
        serial: Serial(serial),
        generation: 1,
    }
}

fn stream(serial: u64) -> StreamId {
    StreamId {
        epoch: Epoch(1),
        serial: Serial(serial),
    }
}

fn endpoint(node: u64, offset: u64) -> Endpoint {
    Endpoint {
        node: id(node),
        port: id(node + offset),
    }
}

fn link(serial: u64, source: u64, target: u64, offset: u64) -> GraphEvent {
    GraphEvent::Link(Link {
        id: id(serial),
        output: endpoint(source, offset),
        input: endpoint(target, offset),
    })
}

fn stereo_history() -> (Catalog, LivePlaybacks, Recent) {
    let epoch = Epoch(1);
    let mut catalog = Catalog::new([]).unwrap();
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    // Each node owns the next two serials for its left and right ports.
    let mut setup = Vec::new();
    for (source, gain) in [(A, 0.25), (B, 0.75)] {
        let s = stream(source);
        setup.extend([
            Event::Added(s),
            Event::Identified(s, Identity::new(None, Some("Radio"), Some("radio"), None)),
            Event::Props(
                s,
                Levels {
                    gain: Some(gain),
                    ceiling: Some(10.),
                    ..Default::default()
                },
            ),
        ]);
    }
    for (node, kind, direction) in [
        (A, NodeKind::Playback, Direction::Output),
        (B, NodeKind::Playback, Direction::Output),
        (SPEAKERS, NodeKind::Sink, Direction::Input),
        (HEADSET, NodeKind::Sink, Direction::Input),
    ] {
        setup.push(Event::Graph(GraphEvent::Node(Node {
            id: id(node),
            kind,
            stream: (kind == NodeKind::Playback).then_some(stream(node)),
            name: None,
        })));
        for (offset, channel) in [(1, "FL"), (2, "FR")] {
            setup.push(Event::Graph(GraphEvent::Port(Port {
                id: id(node + offset),
                node: id(node),
                direction,
                channel: Some(channel.into()),
            })));
        }
    }
    for graph in [
        link(51, A, SPEAKERS, 1),
        link(52, A, SPEAKERS, 2),
        link(53, B, SPEAKERS, 1),
        link(54, B, SPEAKERS, 2),
        GraphEvent::Ready,
    ] {
        setup.push(Event::Graph(graph));
    }
    for event in setup {
        live.apply(&mut catalog, epoch, &event).unwrap();
    }
    let mut recent = Recent::default();
    let ready = live.apply(&mut catalog, epoch, &Event::Ready).unwrap();
    recent.observe_with_connections(&Change::Ready, &catalog, ready.received, |p| {
        live.connections(p)
    });
    (catalog, live, recent)
}

#[test]
fn identical_evidence_keeps_map_only_baseline_but_conflicting_binary_revokes_it() {
    let mut catalog = Catalog::new([]).unwrap();
    let member = catalog
        .discover(
            "Radio",
            AudioProperties {
                app_id: Some("radio"),
                ..Default::default()
            },
            AppIdScope::Distinct,
        )
        .unwrap();
    let epoch = Epoch(1);
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    let s = stream(A);
    let identify = |binary| {
        Event::Identified(
            s,
            Identity::new(Some("radio"), Some("Radio"), Some(binary), None),
        )
    };
    let positions = |labels: [&str; 2]| {
        Event::Props(
            s,
            Levels {
                map: Some(labels.map(str::to_owned).to_vec()),
                ..Default::default()
            },
        )
    };
    live.apply(&mut catalog, epoch, &Event::Added(s)).unwrap();
    let opening = live.playback_id(s).unwrap();
    let mut recent = Recent::default();
    for event in [
        positions(["FL", "FR"]),
        identify("player"),
        Event::Ready,
        identify("player"),
        positions(["FR", "FL"]),
        identify("other"),
        identify("other"),
        positions(["FL", "FR"]),
        positions(["FR", "FL"]),
    ] {
        let fact = live.apply(&mut catalog, epoch, &event).unwrap();
        let change = match event {
            Event::Ready => Change::Ready,
            Event::Identified(..) => Change::Identified(s.serial, opening),
            Event::Props(..) => Change::Props(s.serial, opening),
            _ => unreachable!(),
        };
        if fact.received >= 4 {
            let frame = Snapshot::from(&catalog);
            assert_eq!(frame.apps.len(), 1);
            assert_eq!(
                frame.apps[0].open.as_ref().unwrap()[0].identity,
                Some(member)
            );
        }
        if matches!(fact.received, 7 | 8) {
            assert!(live.measurement(opening).is_none());
            assert!(live.engine().opening(s).unwrap().measurement.is_some());
        }
        recent.observe_event(
            &change,
            &catalog,
            epoch,
            fact.received,
            |id| live.measurement(id),
            |id| live.connections(id),
        );
    }
    let rows = recent.entries();
    assert_eq!(rows.len(), 2);
    for (row, pair) in rows.iter().zip([(9, 10), (2, 6)]) {
        assert!(row.settings.map && !row.settings.channels && !row.settings.tracking);
        let c = row.comparison.as_ref().unwrap();
        assert_eq!(
            (c.before.as_ref().unwrap().received, c.after.received),
            pair
        );
    }
}

#[test]
fn closing_before_graph_removal_preserves_only_actual_interruptions() {
    use crate::recent::Marker;
    for partial in [false, true] {
        let (mut catalog, mut live, mut recent) = stereo_history();
        let opening = live.playback_id(stream(A)).unwrap();
        let other = live.playback_id(stream(B)).unwrap();
        let unaffected = live.connections(other);
        if partial {
            let gap = Event::Graph(GraphEvent::SourcePartial(id(A)));
            let fact = live.apply(&mut catalog, Epoch(1), &gap).unwrap();
            recent.observe_with_connections(&Change::Graph, &catalog, fact.received, |p| {
                live.connections(p)
            });
        }
        let before = recent.entries();
        if partial {
            assert_eq!(before.len(), 1);
            assert_eq!(before[0].opening, opening);
            assert_eq!(before[0].marker, Some(Marker::Interrupted));
        } else {
            assert!(before.is_empty());
        }
        let closed = live
            .apply(&mut catalog, Epoch(1), &Event::Removed(stream(A)))
            .unwrap();
        recent.observe_with_connections(
            &Change::Removed(Serial(A), opening),
            &catalog,
            closed.received,
            |p| live.connections(p),
        );
        assert!(live.connections(opening).is_none());
        assert_eq!(recent.entries(), before);
        let removed = Event::Graph(GraphEvent::Removed(id(A)));
        let fact = live.apply(&mut catalog, Epoch(1), &removed).unwrap();
        assert_eq!(fact.received, closed.received + 1);
        recent.observe_with_connections(&Change::Graph, &catalog, fact.received, |p| {
            live.connections(p)
        });
        assert_eq!(recent.entries(), before);
        assert_eq!(live.connections(other), unaffected);
    }
}

#[test]
fn history_retains_stereo_link_steps_between_identical_frames() {
    let epoch = Epoch(1);
    let (mut catalog, mut live, mut recent) = stereo_history();
    let first = Snapshot::from(&catalog).with_connections(|p| live.connections(p));
    let opening = live.playback_id(stream(A)).unwrap();
    let other = live.playback_id(stream(B)).unwrap();
    assert_eq!(first.apps.len(), 1);
    assert_eq!(first.apps[0].open.as_ref().unwrap().len(), 2);

    // A briefly has two destinations. Negotiation alone is not a new path.
    let mut receptions = Vec::new();
    for graph in [
        link(61, A, HEADSET, 1),
        GraphEvent::State(id(61), LinkState::Negotiating),
        link(62, A, HEADSET, 2),
        GraphEvent::Removed(id(61)),
        GraphEvent::Removed(id(62)),
    ] {
        let topology = !matches!(graph, GraphEvent::State(..));
        let fact = live
            .apply(&mut catalog, epoch, &Event::Graph(graph))
            .unwrap();
        recent.observe_with_connections(&Change::Graph, &catalog, fact.received, |p| {
            live.connections(p)
        });
        if topology {
            receptions.push(fact.received);
        }
        assert_eq!(
            live.connections(other).as_ref(),
            first.connections.get(&other)
        );
    }
    assert_eq!(
        Snapshot::from(&catalog).with_connections(|p| live.connections(p)),
        first
    );

    let ports = |path: &Connections| {
        assert_eq!(path.coverage, Coverage::Ready);
        let mut inputs = Vec::new();
        for destination in &path.destinations {
            for connection in &destination.links {
                assert_eq!(connection.output.node, id(A));
                assert_eq!(connection.input.node, destination.node.id);
                inputs.push(connection.input.id.serial.0);
            }
        }
        inputs.sort_unstable();
        inputs
    };
    let steps = [
        vec![31, 32],
        vec![31, 32, 41],
        vec![31, 32, 41, 42],
        vec![31, 32, 42],
        vec![31, 32],
    ];
    let entries = recent.entries();
    assert_eq!(entries.len(), steps.len() - 1);
    for (i, entry) in entries.iter().rev().enumerate() {
        assert_eq!((entry.received, entry.opening), (receptions[i], opening));
        assert_eq!(entry.app, Some(first.apps[0].id));
        assert_eq!((entry.gain, entry.ceiling), (None, None));
        let (before, after) = entry.path.as_ref().unwrap();
        assert_eq!(ports(before), steps[i]);
        assert_eq!(ports(after), steps[i + 1]);
    }

    // Removing a shared destination is one reception with two facts,
    // both still attributable even though the display label is identical.
    let removed = live
        .apply(
            &mut catalog,
            epoch,
            &Event::Graph(GraphEvent::Removed(id(SPEAKERS))),
        )
        .unwrap();
    recent.observe_with_connections(&Change::Graph, &catalog, removed.received, |p| {
        live.connections(p)
    });
    let entries = recent.entries();
    assert_eq!(entries.len(), 6);
    let mut affected = Vec::new();
    for entry in &entries[..2] {
        assert_eq!(entry.received, removed.received);
        affected.push(entry.opening);
        let (before, after) = entry.path.as_ref().unwrap();
        assert_eq!(Some(before), first.connections.get(&entry.opening));
        assert_eq!(after.coverage, Coverage::Ready);
        assert!(after.destinations.is_empty());
        let (_, text) = En.history_links(before, after);
        assert!(text.contains("FL") && text.contains("FR"));
        assert!(text.contains("No visible links"));
        assert!(!text.contains("GraphId"));
    }
    affected.sort();
    assert_eq!(affected, [opening, other]);
    recent.withdraw(other, None);
    assert_eq!(recent.entries().len(), 5);
    assert!(recent.entries().iter().all(|e| e.opening == opening));
}

fn replay_stereo(events: impl IntoIterator<Item = GraphEvent>) -> (Snapshot, Recent) {
    let (mut catalog, mut live, mut recent) = stereo_history();
    let first = Snapshot::from(&catalog).with_connections(|p| live.connections(p));
    let other = live.playback_id(stream(B)).unwrap();
    for graph in events {
        let fact = live
            .apply(&mut catalog, Epoch(1), &Event::Graph(graph))
            .unwrap();
        recent.observe_with_connections(&Change::Graph, &catalog, fact.received, |p| {
            live.connections(p)
        });
        assert_eq!(
            live.connections(other).as_ref(),
            first.connections.get(&other)
        );
    }
    let last = Snapshot::from(&catalog).with_connections(|p| live.connections(p));
    assert_eq!(first.apps, last.apps);
    let opening = live.playback_id(stream(A)).unwrap();
    assert!(
        recent.entries().iter().all(|entry| entry.opening == opening
            && entry.gain.is_none()
            && entry.ceiling.is_none())
    );
    (last, recent)
}

#[test]
fn stereo_round_trip_records_split_and_duplicated_channels_between_frames() {
    let (last, recent) = replay_stereo([
        GraphEvent::Removed(id(52)),
        link(61, A, HEADSET, 2), // Split left and right.
        link(62, A, HEADSET, 1),
        link(63, A, SPEAKERS, 2), // Duplicate stereo.
        GraphEvent::Removed(id(51)),
        GraphEvent::Removed(id(63)), // Headset only.
        GraphEvent::Removed(id(61)),
        GraphEvent::Removed(id(62)),
        link(64, A, SPEAKERS, 1),
        link(65, A, SPEAKERS, 2),
    ]);
    let pairs = |view: &Connections| {
        assert_eq!(view.coverage, Coverage::Ready);
        let mut ports = Vec::new();
        for dest in &view.destinations {
            assert_eq!(dest.node.kind, NodeKind::Sink);
            for edge in &dest.links {
                assert_eq!(edge.input.node, dest.node.id);
                ports.push((edge.output.id.serial.0, edge.input.id.serial.0));
            }
        }
        ports.sort_unstable();
        ports
    };
    let sl = (11, 31);
    let sr = (12, 32);
    let hl = (11, 41);
    let hr = (12, 42);
    let steps: &[&[(u64, u64)]] = &[
        &[sl, sr],
        &[sl],
        &[sl, hr],
        &[sl, hl, hr],
        &[sl, hl, sr, hr],
        &[hl, sr, hr],
        &[hl, hr],
        &[hl],
        &[],
        &[sl],
        &[sl, sr],
    ];
    let entries = recent.entries();
    assert_eq!(entries.len(), steps.len() - 1);
    for (i, entry) in entries.iter().rev().enumerate() {
        let (before, after) = entry.path.as_ref().unwrap();
        assert_eq!(pairs(before), steps[i]);
        assert_eq!(pairs(after), steps[i + 1]);
        if matches!(i, 1 | 3) {
            assert_eq!(after.destinations.len(), 2);
        }
    }
    assert_eq!(pairs(&last.connections[&entries[0].opening]), steps[0]);
}

#[test]
fn history_stops_at_the_direct_intermediate_even_with_a_downstream_sink() {
    let filter = 70;
    let (_, recent) = replay_stereo([
        GraphEvent::Removed(id(51)),
        GraphEvent::Removed(id(52)),
        GraphEvent::Node(Node {
            id: id(filter),
            kind: NodeKind::Intermediate,
            stream: None,
            name: Some("Filter".into()),
        }),
        GraphEvent::Port(Port {
            id: id(71),
            node: id(filter),
            direction: Direction::Input,
            channel: Some("FL".into()),
        }),
        GraphEvent::Port(Port {
            id: id(72),
            node: id(filter),
            direction: Direction::Output,
            channel: Some("FL".into()),
        }),
        GraphEvent::Link(Link {
            id: id(73),
            output: endpoint(filter, 2),
            input: endpoint(HEADSET, 1),
        }),
        link(74, A, filter, 1),
        GraphEvent::Removed(id(73)),
    ]);
    let entries = recent.entries();
    assert_eq!(entries.len(), 3);
    let (before, after) = entries[0].path.as_ref().unwrap();
    assert!(before.destinations.is_empty());
    assert_eq!(after.destinations.len(), 1);
    assert_eq!(after.destinations[0].node.id, id(filter));
    for (lang, kind, sink) in [
        (En, "Intermediate", "Logical output"),
        (Fr, "Intermédiaire", "Sortie logique"),
    ] {
        let (_, details) = lang.history_links(before, after);
        assert!(details.contains(kind));
        assert!(!details.contains(sink));
    }
}
