use super::*;
use std::time::Duration;

fn id(n: u64) -> StreamId {
    StreamId {
        epoch: Epoch(3),
        serial: Serial(n),
    }
}
fn saved() -> Scan {
    crate::storage::parse_profiles(
        r#"Output/Audio:application.name:Bell={"volume":0.375,"mute":false,"channelMap":["FL","FR"],"channelVolumes":[0.25,0.75],"extra":4}"#,
    )
}
fn ready(now: Instant) -> (Model, Target) {
    let mut m = Model::new(Epoch(3), History::default(), saved());
    m.step(Event::Ready, now);
    let t = m.view().rows[0].target.clone().unwrap();
    (m, t)
}
fn play(m: &mut Model, n: u64, now: Instant) {
    m.step(Event::Added(id(n)), now);
    m.step(
        Event::Identified(id(n), Identity::new(None, Some("Bell"), None, None)),
        now,
    );
}
#[test]
fn version_and_fleeting_arrivals_invalidate_click() {
    let now = Instant::now();
    for disk in [true, false] {
        let (mut m, t) = ready(now);
        assert!(m.current(&t));
        if disk {
            let mut scan = saved();
            scan.entries[0].raw = Some("only unknown field changed".into());
            m.step(Event::Profiles(scan), now);
            m.step(Event::Profiles(saved()), now);
        } else {
            play(&mut m, 2, now);
            assert!(m.view().rows[0].target.is_none());
            m.step(Event::Props(id(2), t.before.clone()), now);
            m.step(Event::Removed(id(2)), now);
        }
        assert!(!m.current(&t));
        assert!(m.view().rows[0].target.is_some());
    }
}
#[test]
fn strict_profile_and_veto() {
    let now = Instant::now();
    let (_, t) = ready(now);
    for change in 0..9 {
        let mut scan = saved();
        let e = &mut scan.entries[0];
        match change {
            0 => e.key = Key::SharedNotification,
            1 => e.key = Key::AppId("Bell".into()),
            2 => e.levels.mute = None,
            3 => e.levels.map = None,
            4 => e.levels.channels = Some(vec![1.]),
            5 => e.levels.gain = Some(1.),
            6 => scan.incomplete = true,
            7 => scan.entries.extend(saved().entries),
            _ => e.levels.gain = Some(1e-80),
        }
        assert!(!t.disk(&scan));
        let mut m = Model::new(Epoch(3), History::default(), scan);
        m.step(Event::Ready, now);
        assert_eq!(
            m.view().rows.iter().any(|r| r.target.is_some()),
            matches!(change, 2 | 3)
        );
    }
    assert!(Veto::Clear(now).allows(now));
    for v in [
        Veto::Active,
        Veto::Unknown,
        Veto::Clear(now - Duration::from_secs(1)),
        Veto::Clear(now + Duration::from_secs(1)),
    ] {
        assert!(!v.allows(now));
    }
}
#[test]
fn stale_replies_deadline_and_single_terminal() {
    let now = Instant::now();
    for phase in 0..3 {
        let (_, t) = ready(now);
        let mut e = Evidence::new(9, &t, now);
        assert!(!e.expired(now));
        if phase > 0 {
            e.sent = Some(id(2));
        }
        let expected = e.expected.clone();
        assert!(!e.accept(id(4), expected.clone(), now));
        assert!(!e.accept(
            StreamId {
                epoch: Epoch(4),
                ..id(2)
            },
            expected.clone(),
            now
        ));
        if phase == 2 {
            assert!(e.accept(id(2), expected.clone(), now));
        }
        let late = now + Duration::from_secs(30);
        assert!(e.expired(late));
        assert!(!e.accept(id(2), expected.clone(), late));
        assert_eq!(
            e.finish(now),
            Some([Outcome::NotSent, Outcome::Unconfirmed, Outcome::ReadBack][phase])
        );
        assert_eq!(e.finish(now), None);
        assert!(!e.accept(id(2), expected, now));
        assert_eq!(e.read.is_some(), phase == 2);
    }
}
#[test]
fn late_save_real_playback_and_missed_alert() {
    let now = Instant::now();
    for missed in [true, false] {
        let (mut m, t) = ready(now);
        let mut e = Evidence::new(1, &t, now);
        e.sent = Some(id(1));
        assert!(e.accept(id(1), e.expected.clone(), now));
        e.finish(now);
        m.evidence = Some(e);
        play(&mut m, 3, now);
        if !missed {
            let mut l = t.before.clone();
            l.gain = Some(1.);
            m.step(Event::Props(id(3), l), now);
            m.step(Event::Props(id(3), t.before.clone()), now);
        }
        m.step(Event::Removed(id(3)), now);
        let e = m.evidence.as_mut().unwrap();
        e.scan(&saved(), now + Duration::from_secs(8));
        assert!(e.late);
        assert_eq!(e.saved, Some(t.before.clone()));
        let mut disk = saved();
        disk.entries[0].levels = e.expected.clone();
        e.scan(&disk, now + Duration::from_secs(9));
        assert_eq!(e.saved, Some(e.expected.clone()));
        assert_eq!(e.missed, missed);
        assert_eq!(e.changed, !missed);
        assert_eq!(e.next, (!missed).then_some((id(3), t.before.clone())));
        m.step(Event::Lost, now);
        m.reconnect(Epoch(4), saved());
        m.step(Event::Props(id(3), Levels::default()), now);
        assert!(m.evidence.as_ref().unwrap().read.is_some());
        m.step(Event::Ready, now);
        assert!(!m.current(&t));
    }
}

#[test]
fn first_real_stream_after_removal_before_terminal() {
    let now = Instant::now();
    for overlap in [false, true] {
        let (mut m, t) = ready(now);
        let mut e = Evidence::new(4, &t, now);
        e.sent = Some(id(2));
        assert!(e.accept(id(2), t.before.clone(), now));
        if !overlap {
            e.retired();
        }
        m.evidence = Some(e);
        play(&mut m, 4, now);
        m.step(Event::Props(id(4), t.before.clone()), now);
        let evidence = m.evidence.as_mut().unwrap();
        assert_eq!(evidence.finish(now), Some(Outcome::ReadBack));
        assert_eq!(evidence.read, Some(t.before));
        assert_eq!(evidence.next.is_some(), !overlap);
        assert_eq!(evidence.missed, overlap);
    }
}

#[test]
fn slow_preparation_immediate_save() {
    let now = Instant::now();
    let (_, t) = ready(now);
    let mut e = Evidence::new(1, &t, now);
    let cleanup = now + Duration::from_secs(7);
    e.sent = Some(id(1));
    assert!(e.accept(id(1), e.expected.clone(), cleanup));
    assert_eq!(e.finish(cleanup), Some(Outcome::ReadBack));
    let mut disk = saved();
    disk.entries[0].levels = e.expected.clone();
    e.scan(&disk, cleanup);
    assert_eq!(e.saved, Some(e.expected.clone()));
    assert!(!e.late, "first valid observation immediately after cleanup");
}

#[test]
fn save_threshold_and_cleanup_are_independent_of_request_expiry() {
    let start = Instant::now();
    let (_, t) = ready(start);
    let cleanup = start + Duration::from_secs(18);
    let mut e = Evidence::new(1, &t, start);
    e.sent = Some(id(1));
    assert!(e.accept(id(1), e.expected.clone(), cleanup));
    let mut disk = saved();
    disk.entries[0].levels = e.expected.clone();
    e.scan(&disk, cleanup - Duration::from_secs(1));
    assert!(e.saved.is_none() && !e.late);
    let mut failed = e.clone();
    failed.cleanup_failed = true;
    failed.finish(cleanup);
    failed.scan(&disk, cleanup + Duration::from_secs(6));
    assert!(failed.saved.is_none() && !failed.late);

    e.finish(cleanup);
    assert!(!e.expired(start + Duration::from_secs(19)));
    assert!(e.expired(start + Duration::from_secs(20)));
    let threshold = cleanup + Duration::from_secs(5);
    let tick = Duration::from_nanos(1);
    for (when, late) in [
        (threshold - tick, false),
        (threshold, true),
        (threshold + tick, true),
    ] {
        let mut observation = e.clone();
        observation.scan(&disk, when);
        assert_eq!(observation.saved, Some(e.expected.clone()));
        observation.scan(&saved(), threshold + Duration::from_secs(1));
        assert_eq!(observation.late, late);
        assert_eq!(observation.saved, Some(e.expected.clone()));
    }
    e.scan(&Scan::default(), threshold);
    assert!(e.saved.is_none() && e.late);
    assert_eq!(e.finish(threshold), None);
    e.scan(&saved(), threshold + tick);
    assert_eq!(e.saved, Some(t.before));
    e.scan(&disk, threshold + Duration::from_secs(1));
    assert_eq!(e.saved, Some(e.expected.clone()));
    assert!(e.late);
    assert_eq!(e.outcome, Some(Outcome::ReadBack));
}

#[test]
fn reused_serial_cannot_complete_old_request_after_reconnect() {
    let now = Instant::now();
    for read_back in [false, true] {
        let (mut m, target) = ready(now);
        let mut e = Evidence::new(9, &target, now);
        let old = id(2);
        e.sent = Some(old);
        if read_back {
            assert!(e.accept(old, e.expected.clone(), now));
        }
        e.finish(now);
        m.evidence = Some(e);
        m.step(Event::Lost, now);
        let retained = m.evidence.clone();
        let new = StreamId {
            epoch: Epoch(4),
            ..old
        };
        m.reconnect(new.epoch, saved());
        m.step(Event::Ready, now);
        m.step(Event::Added(new), now);
        m.step(
            Event::Identified(new, Identity::new(None, Some("Bell"), None, None)),
            now,
        );
        m.step(Event::Props(new, target.before.clone()), now);
        let late = retained.as_ref().unwrap().expected.clone();
        assert!(!m.evidence.as_mut().unwrap().accept(old, late.clone(), now));
        m.step(Event::Props(old, late), now);
        m.step(Event::Removed(old), now);
        let view = m.view();
        assert_eq!(view.evidence, retained);
        assert_eq!(view.rows[0].origin, Origin::Live(new));
        assert_eq!(view.rows[0].levels, target.before);
        assert!(!m.current(&target));
    }
}

#[test]
fn reference_profiles_and_homonyms() {
    let now = Instant::now();
    let scan = crate::storage::parse_profiles(include_str!("../tests/profiles.txt"));
    let mut m = Model::new(Epoch(3), History::default(), scan);
    let (_, t) = ready(now);
    for (n, gain) in [(88, 0.5), (99, 0.125)] {
        play(&mut m, n, now);
        m.step(
            Event::Props(
                id(n),
                Levels {
                    gain: Some(gain),
                    ..t.before.clone()
                },
            ),
            now,
        );
    }
    m.step(Event::Ready, now);
    let v = m.view();
    assert_eq!(
        v.rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
        [
            "Codex / ChatGPT",
            "Zen",
            "Chromium",
            "Bell",
            "Bell",
            "Other",
            "Surround"
        ]
    );
    assert_eq!(
        v.rows
            .iter()
            .map(|r| r.target.is_some())
            .collect::<Vec<_>>(),
        [true, true, true, true, true, false, false]
    );
    assert_eq!(m.history().known[3].levels.gain, Some(0.5));
    for (row, n, gain) in [(&v.rows[3], 88, 0.5), (&v.rows[4], 99, 0.125)] {
        assert_eq!(row.app, Some(Key::AppName("Bell".into())));
        assert_eq!(row.origin, Origin::Live(id(n)));
        assert_eq!(row.levels.gain, Some(gain));
        let target = row.target.as_ref().unwrap();
        assert_eq!(target.live.as_ref().unwrap().0, id(n));
        assert_eq!(target.before, row.levels);
        assert!(m.current(target));
    }
    let selected = v.rows[4].target.as_ref().unwrap();
    m.step(Event::Removed(selected.live.as_ref().unwrap().0), now);
    assert!(!m.current(selected));
    assert!(m.current(v.rows[3].target.as_ref().unwrap()));
    assert_eq!(m.view().rows[3].levels, v.rows[3].levels);
    m.step(Event::Removed(id(88)), now);
    assert!(!m.current(selected));
    assert!(m.view().rows[3].target.as_ref().unwrap().live.is_none());
}

#[test]
fn notification_homonyms_keep_their_ids_even_without_a_target() {
    let now = Instant::now();
    let scan =
        crate::storage::parse_profiles(r#"Output/Audio:media.role:Notification={"volume":0.25}"#);
    let mut m = Model::new(Epoch(3), History::default(), scan);
    m.step(Event::Ready, now);
    let levels = saved().entries[0].levels.clone();
    let senders = [(id(7), "org.test.A"), (id(8), "org.test.B")];
    for (stream, app) in senders {
        let identity = Identity::new(Some(app), Some("Bell"), None, Some("Notification"));
        m.step(Event::Added(stream), now);
        m.step(Event::Identified(stream, identity), now);
        let pending = m.view();
        let row = pending.rows.last().unwrap();
        assert_eq!(row.origin, Origin::Pending(stream));
        assert_eq!(row.app, Some(Key::AppId(app.into())));
        assert!(row.target.is_none());
        m.step(Event::Props(stream, levels.clone()), now);
    }
    let live = m.view();
    assert_eq!(live.rows.len(), 2);
    for (row, (stream, app)) in live.rows.iter().zip(senders) {
        assert_eq!(row.title, "Bell");
        assert_eq!(row.app, Some(Key::AppId(app.into())));
        assert_eq!(row.scope, Some(Key::SharedNotification));
        assert_eq!(row.origin, Origin::Live(stream));
        let target = row.target.as_ref().unwrap();
        assert_eq!(target.live.as_ref().unwrap().0, stream);
        assert!(!m.current(target));
        m.step(Event::Removed(stream), now);
    }
    let inactive = m.view();
    assert_eq!(inactive.rows.len(), 3);
    let shared = &inactive.rows[0];
    assert_eq!(shared.origin, Origin::Saved);
    assert_eq!(shared.scope, Some(Key::SharedNotification));
    assert_eq!(shared.app, None);
    assert!(shared.target.is_none());
    for (row, (_, app)) in inactive.rows[1..].iter().zip(senders) {
        assert_eq!(row.origin, Origin::LastObserved);
        assert_eq!(row.app, Some(Key::AppId(app.into())));
        assert_eq!(row.scope, None);
        assert!(row.target.is_none());
    }
}

#[test]
fn unknown_or_role_only_stream_has_no_display_app() {
    let now = Instant::now();
    for role in [None, Some("Notification")] {
        let (mut m, t) = ready(now);
        m.step(Event::Added(id(1)), now);
        m.step(
            Event::Identified(id(1), Identity::new(None, None, None, role)),
            now,
        );
        m.step(Event::Props(id(1), t.before), now);
        let view = m.view();
        let row = &view.rows[1];
        assert_eq!(row.origin, Origin::Live(id(1)));
        assert_eq!(row.scope, role.map(|_| Key::SharedNotification));
        assert_eq!(row.app, None);
        assert!(row.target.is_none());
    }
}

#[test]
fn live_aba_and_notification_consent() {
    let now = Instant::now();
    let (mut m, t) = ready(now);
    play(&mut m, 1, now);
    let props = || Event::Props(id(1), t.before.clone());
    m.step(props(), now);
    let target = |m: &Model| m.view().rows[0].target.clone().unwrap();
    let old = target(&m);
    m.step(props(), now);
    assert!(m.current(&old));
    m.step(
        Event::Props(
            id(1),
            Levels {
                mute: Some(true),
                ..t.before.clone()
            },
        ),
        now,
    );
    m.step(props(), now);
    assert!(!m.current(&old));
    let role = |role| Event::Identified(id(1), Identity::new(None, Some("Bell"), None, role));
    m.step(role(Some("Notification")), now);
    m.step(props(), now);
    let alert = target(&m);
    assert!(!m.current(&alert));
    assert!(!m.current(&alert.clone().confirm(now - Duration::from_secs(31))));
    let approved = alert.confirm(now);
    assert!(m.current(&approved));
    m.step(role(None), now);
    m.step(props(), now);
    m.step(role(Some("Notification")), now);
    m.step(props(), now);
    assert!(!m.current(&approved));
}

#[test]
fn forget_requires_fresh_inactivity() {
    let now = Instant::now();
    let (mut m, t) = ready(now);
    let gesture = m.view().rows[0].forget.clone().unwrap();
    play(&mut m, 2, now);
    m.step(Event::Props(id(2), t.before.clone()), now);
    assert!(!m.forget(&gesture));
    m.step(Event::Removed(id(2)), now);
    assert!(!m.forget(&gesture));
    let gesture = m.view().rows[0].forget.clone().unwrap();
    m.step(Event::Lost, now);
    assert!(m.view().rows[0].forget.is_none());
    m.reconnect(Epoch(4), saved());
    assert!(m.view().rows[0].forget.is_none());
    m.step(Event::Ready, now);
    assert!(!m.forget(&gesture));
    assert!(m.forget(&m.view().rows[0].forget.clone().unwrap()));
    assert!(m.view().rows.is_empty());
    let mut restarted = Model::new(Epoch(3), m.history(), saved());
    restarted.step(Event::Ready, now);
    assert!(restarted.view().rows.is_empty());
    play(&mut restarted, 5, now);
    restarted.step(Event::Props(id(5), t.before), now);
    assert!(restarted.history().forgotten.is_empty());
}

#[test]
fn omitted_fields_require_actual_stereo_and_match_every_known_value() {
    let now = Instant::now();
    let (_, t) = ready(now);
    for mask in 0..8 {
        let mut before = t.before.clone();
        if mask & 1 == 0 {
            before.mute = None;
        }
        if mask & 2 == 0 {
            before.map = None;
        }
        if mask & 4 == 0 {
            before.channels = None;
        }
        assert!(before.restored_by(&t.before));
        let mut actual = t.before.clone();
        actual.mute = None;
        assert!(!before.restored_by(&actual));
        actual.mute = Some(true);
        assert_eq!(before.restored_by(&actual), mask & 1 == 0);
        actual.mute = t.before.mute;
        actual.channels = Some(vec![0.5, 0.125]);
        assert_eq!(before.restored_by(&actual), mask & 4 == 0);
        actual.map = Some(vec!["FR".into(), "FL".into()]);
        assert!(!before.restored_by(&actual));
        actual.map = None;
        assert!(!before.restored_by(&actual));
    }
    let mut m = Model::new(
        Epoch(3),
        History::default(),
        crate::storage::parse_profiles(include_str!("../tests/profiles.txt")),
    );
    m.step(Event::Ready, now);
    let saved = m.view();
    assert_eq!(saved.rows[0].origin, Origin::Saved);
    assert_eq!(saved.rows[0].app, Some(Key::AppId(CODEX.into())));
    let codex = saved.rows[0].target.clone().unwrap();
    for ev in [
        Event::Added(id(44)),
        Event::Identified(
            id(44),
            Identity::new(None, Some("Chromium"), Some("ChatGPT"), None),
        ),
        Event::Props(id(44), t.before),
    ] {
        m.step(ev, now);
    }
    let live = m.view();
    assert_eq!(live.rows[0].origin, Origin::Live(id(44)));
    assert_eq!(live.rows[0].app, saved.rows[0].app);
    assert_eq!(live.rows[0].scope, Some(Key::AppName("Chromium".into())));
    let mut restored = live.rows[0].levels.clone();
    restored.gain = Some(1.);
    m.step(Event::Props(id(44), restored), now);
    let at_unity = m.view();
    assert_eq!(at_unity.rows[0].app, saved.rows[0].app);
    assert!(at_unity.rows[0].target.is_none());
    m.step(Event::Removed(id(44)), now);
    assert!(!m.current(&codex));
    assert!(m.view().rows[0].target.is_some());
}

#[test]
fn identity_and_next_playback_follow_raw_scope() {
    let now = Instant::now();
    let (mut m, t) = ready(now);
    let stream = id(22);
    for event in [
        Event::Added(stream),
        Event::Identified(
            stream,
            Identity::new(None, Some("Chromium"), Some("ChatGPT (deleted)"), None),
        ),
        Event::Props(stream, t.before.clone()),
    ] {
        m.step(event, now);
    }
    let target = m.view().rows[1].target.clone().unwrap();
    assert_eq!(target.key, Key::AppName("Chromium".into()));
    assert_eq!(target.name, "Codex / ChatGPT");
    let mut e = Evidence::new(8, &target, now);
    e.sent = Some(stream);
    assert!(e.accept(stream, e.expected.clone(), now));
    e.finish(now);
    assert!(!e.ready_for_scan());
    m.evidence = Some(e);
    m.step(Event::Removed(stream), now);
    assert!(m.evidence.as_ref().unwrap().ready_for_scan());
    for event in [
        Event::Added(id(23)),
        Event::Identified(id(23), Identity::new(None, Some("Chromium"), None, None)),
        Event::Props(id(23), t.before.clone()),
    ] {
        m.step(event, now);
    }
    let e = m.evidence.as_ref().unwrap();
    assert_eq!(e.next, Some((id(23), t.before)));
    assert!(e.changed);
}

#[test]
fn removal_and_rebinding_same_serial_never_reauthorizes_live_click() {
    let now = Instant::now();
    let (mut m, t) = ready(now);
    play(&mut m, 55, now);
    m.step(Event::Props(id(55), t.before.clone()), now);
    let selected = m.view().rows[0].target.clone().unwrap();
    m.step(Event::Removed(id(55)), now);
    play(&mut m, 55, now);
    m.step(Event::Props(id(55), t.before), now);
    assert!(!m.current(&selected));
    assert!(!m.still_bound(&selected));
}
