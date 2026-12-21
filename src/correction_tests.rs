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
        assert!(m.view().rows.iter().all(|r| r.target.is_none()));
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
