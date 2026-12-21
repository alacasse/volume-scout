use std::time::{Duration, Instant};
use volume_scout::domain::*;

fn stream(serial: u64) -> StreamId {
    StreamId {
        epoch: Epoch(7),
        serial: Serial(serial),
    }
}
fn levels(gain: f64) -> Levels {
    Levels {
        gain: Some(gain),
        mute: Some(true),
        channels: Some(vec![0.125, 0.5]),
        map: Some(vec!["FL".into(), "FR".into()]),
        invalid: false,
    }
}
fn identity(name: &str) -> Identity {
    Identity::new(None, Some(name), None, None)
}
fn saved() -> Scan {
    Scan {
        entries: vec![Entry {
            raw: None,
            key: Key::AppName("ScoutBench".into()),
            title: "ScoutBench".into(),
            levels: levels(0.25),
        }],
        incomplete: false,
    }
}

#[test]
fn closed_alert_then_homonyms_then_loss() {
    let start = Instant::now();
    let mut model = Model::new(Epoch(7), History::default(), saved());
    model.step(Event::Ready, start);
    let row = &model.view().rows[0];
    assert_eq!(row.origin, Origin::Saved);
    assert_eq!(row.levels, levels(0.25));
    for (s, g) in [(88, 0.5), (99, 0.125)] {
        let id = stream(s);
        model.step(Event::Added(id), start);
        model.step(Event::Identified(id, identity("ScoutBench")), start);
        let pending = model.view();
        assert_eq!(pending.rows.last().unwrap().origin, Origin::Pending(id));
        assert_eq!(pending.rows.last().unwrap().levels.gain, None);
        model.step(
            Event::Props(id, levels(g)),
            start + Duration::from_millis(1),
        );
    }
    let view = model.view();
    assert_eq!(view.rows.len(), 2);
    for (row, (s, g)) in view.rows.iter().zip([(88, 0.5), (99, 0.125)]) {
        assert_eq!(row.origin, Origin::Live(stream(s)));
        assert_eq!(row.levels, levels(g));
    }
    model.step(Event::Removed(stream(88)), start + Duration::from_millis(2));
    assert_eq!(model.view().rows.len(), 1);
    model.step(Event::Removed(stream(99)), start + Duration::from_millis(3));
    assert_eq!(model.view().rows[0].origin, Origin::Saved);
    model.step(Event::Lost, start + Duration::from_millis(4));
    model.step(
        Event::Props(stream(99), levels(1.)),
        start + Duration::from_millis(5),
    );
    assert_eq!(model.view().connection, Connection::Disconnected);
    assert_eq!(model.view().rows[0].origin, Origin::Saved);
}
#[test]
fn stalled_consumer_keeps_final_observation_and_wakeup() {
    let start = Instant::now();
    let mut model = Model::new(Epoch(7), History::default(), Scan::default());
    let (tx, rx) = volume_scout::session::views();
    for serial in 1..=1024 {
        let id = stream(serial);
        let now = start + Duration::from_millis(serial);
        for event in [
            Event::Added(id),
            Event::Identified(id, identity("Brief")),
            Event::Props(id, levels(serial as f64 / 1024.)),
            Event::Removed(id),
        ] {
            model.step(event, now);
            tx.force_send(model.view()).unwrap();
            assert_eq!(rx.len(), 1);
        }
    }
    let view = rx.recv_blocking().unwrap();
    assert_eq!(view.rows.len(), 1);
    assert_eq!(view.rows[0].origin, Origin::LastObserved);
    assert_eq!(view.rows[0].levels.gain, Some(1.));
    assert_eq!(
        view.rows[0].observed,
        Some(start + Duration::from_millis(1024))
    );
    model.step(Event::Lost, start + Duration::from_secs(2));
    tx.force_send(model.view()).unwrap();
    assert_eq!(
        rx.recv_blocking().unwrap().connection,
        Connection::Disconnected
    );
    drop(rx);
    assert!(tx.force_send(model.view()).is_err());
}

#[test]
fn scope_is_separate_from_display_identity() {
    let c = Identity::new(None, Some("Chromium"), Some("ChatGPT (deleted)"), None);
    assert_eq!(c.app, Key::parse("application.id:local.codex.playback"));
    assert_eq!(c.scope, Key::parse("application.name:Chromium"));
    let mut model = Model::new(
        Epoch(7),
        History::default(),
        Scan {
            entries: vec![Entry {
                raw: None,
                key: Key::SharedNotification,
                title: "Notification".into(),
                levels: levels(0.25),
            }],
            incomplete: false,
        },
    );
    let now = Instant::now();
    model.step(Event::Ready, now);
    let id = stream(42);
    model.step(Event::Added(id), now);
    model.step(Event::Props(id, levels(0.5)), now);
    model.step(
        Event::Identified(
            id,
            Identity::new(
                Some("org.test.A"),
                Some("Alert A"),
                None,
                Some("Notification"),
            ),
        ),
        now,
    );
    let view = model.view();
    assert_eq!(view.rows.len(), 1);
    assert!(view.rows[0].shared);
    assert_eq!(view.rows[0].origin, Origin::Live(id));
    model.step(Event::Removed(id), now);
    let view = model.view();
    assert!(view.rows[0].shared && view.rows[0].anonymous);
    assert_eq!(view.rows[0].origin, Origin::Saved);
    assert_eq!(view.rows[1].origin, Origin::LastObserved);
    assert_eq!(view.rows[1].levels.gain, Some(0.5));
}

#[test]
fn forgotten_profile_requires_new_stream_and_stale_events_do_nothing() {
    let mut model = Model::new(
        Epoch(7),
        History {
            forgotten: vec![Key::AppName("ScoutBench".into())],
            ..History::default()
        },
        saved(),
    );
    let now = Instant::now();
    model.step(Event::Ready, now);
    let id = stream(1);
    let old = StreamId {
        epoch: Epoch(6),
        ..id
    };
    model.step(Event::Added(old), now);
    model.step(Event::Identified(old, identity("ScoutBench")), now);
    assert!(model.view().rows.is_empty());
    model.step(Event::Added(id), now);
    model.step(Event::Identified(id, identity("ScoutBench")), now);
    model.step(Event::Props(old, levels(1.)), now);
    assert_eq!(model.view().rows[0].origin, Origin::Pending(id));
    model.step(Event::Removed(id), now);
    assert_eq!(model.view().rows[0].origin, Origin::Saved);
    assert!(model.view().gap);
}

#[test]
fn overflow_marks_gap_and_keeps_other_rows() {
    let mut model = Model::new(Epoch(7), History::default(), Scan::default());
    let now = Instant::now();
    model.step(Event::Ready, now);
    for n in 0..=LIMIT {
        let id = stream(n as u64);
        model.step(Event::Added(id), now);
        model.step(Event::Identified(id, identity(&format!("name-{n}"))), now);
        model.step(Event::Props(id, levels(0.000061)), now);
        model.step(Event::Removed(id), now);
    }
    let view = model.view();
    assert!(view.gap);
    assert_eq!(view.rows.len(), LIMIT);
    assert_eq!(view.rows[0].title, "name-0");
}

#[test]
fn anonymous_notification_cannot_vanish_silently() {
    let mut model = Model::new(Epoch(7), History::default(), Scan::default());
    let now = Instant::now();
    let id = stream(1);
    for event in [
        Event::Ready,
        Event::Added(id),
        Event::Identified(id, Identity::new(None, None, None, Some("Notification"))),
        Event::Props(id, levels(0.5)),
        Event::Removed(id),
    ] {
        model.step(event, now);
    }
    assert!(model.view().gap);
    assert!(model.view().rows.is_empty());
}
