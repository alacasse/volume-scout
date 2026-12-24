use super::*;
use crate::connection::{Discovery, Target, Targets, classify};
use std::time::Instant;
use volume_scout_core::{Activity, ProfileKey, ProfileStatus};
use volume_scout_observer::{Identity, Levels, ProfileEntry, Scan, StreamId};

fn session() -> Session {
    let (send, receive) = mpsc::channel();
    Session {
        state: State::new(Catalog::new([]).unwrap()),
        connection: None,
        send,
        receive,
    }
}

#[test]
fn offline_start_and_discovery_timeout_keep_catalog_and_reject_late_events() {
    let mut session = Session::disconnected(Catalog::new([]).unwrap());
    assert!(session.catalog().unattributed().is_none());
    assert_eq!(
        session.state.reserve().err().unwrap().kind(),
        io::ErrorKind::NotConnected
    );
    let a = stream(2, 30);
    session.state.reconnect(a.epoch);
    for event in [Event::Added(a), identify(a), measure(a, 0.0)] {
        session.state.audio(a.epoch, event).unwrap();
    }
    let app = session.catalog().applications().next().unwrap();
    let id = app.id;
    let identity = app.identities[0].id;
    session.set_favorite(id, true).unwrap();
    session.disconnect();
    assert_eq!(session.state.audio(a.epoch, Event::Ready), None);
    let app = session.catalog().applications().next().unwrap();
    assert!(app.favorite);
    assert_eq!(app.activity, Activity::Unknown);
    assert_eq!(
        session.catalog().last_live(identity).unwrap().gain,
        Some(0.0)
    );
}

fn stream(epoch: u64, serial: u64) -> StreamId {
    StreamId {
        epoch: Epoch(epoch),
        serial: Serial(serial),
    }
}

fn identify(s: StreamId) -> Event {
    Event::Identified(
        s,
        Identity::new(Some("game"), Some("Game"), Some("game"), None),
    )
}

fn measure(s: StreamId, gain: f64) -> Event {
    Event::Props(
        s,
        Levels {
            gain: Some(gain),
            ..Default::default()
        },
    )
}

fn profile(gain: f64) -> io::Result<ProfileReport> {
    Ok(ProfileReport {
        scan: Scan {
            entries: vec![ProfileEntry {
                raw: String::new(),
                key: ProfileKey::AppId("game".into()),
                levels: Levels {
                    gain: Some(gain),
                    ..Default::default()
                },
            }],
            incomplete: false,
        },
        problems: vec![],
    })
}

#[test]
fn two_correlated_barriers_include_unmeasured_openings_between_them() {
    let mut phase = Discovery::Registry(15);
    assert!(phase.done(15, || Ok(42)).is_none());
    assert!(matches!(phase, Discovery::Bindings(42)));
    // The two remaining barriers cover initial bindings and subscriptions.
    let mut session = session();
    let s = stream(1, 55);
    assert!(phase.done(7, || panic!()).is_none());
    assert!(phase.done(42, || Ok(81)).is_none());
    session
        .send
        .send(Input::Audio(s.epoch, Event::Added(s)))
        .unwrap();
    assert!(phase.done(42, || panic!()).is_none());
    let ready = phase.done(81, || panic!()).unwrap();
    session.send.send(Input::Audio(s.epoch, ready)).unwrap();
    session
        .send
        .send(Input::Audio(s.epoch, Event::Removed(s)))
        .unwrap();
    let Some(Change::Added(serial, id)) = session.poll() else {
        panic!()
    };
    assert_eq!(serial, s.serial);
    assert!(session.catalog().unattributed().is_none());
    assert_eq!(session.poll(), Some(Change::Ready));
    let [open] = session.catalog().unattributed().unwrap() else {
        panic!()
    };
    assert_eq!(open.id, id);
    assert_eq!((open.identity, open.gain), (None, None));
    assert_eq!(session.poll(), Some(Change::Removed(s.serial, id)));
    assert_eq!(session.catalog().unattributed(), Some([].as_slice()));
    assert!(phase.done(81, || panic!()).is_none());
}

#[test]
fn failed_sync_or_duplicate_opening_blocks_ready_until_reconnection() {
    let mut session = session();
    let s = stream(1, 9);
    let gap = Discovery::Registry(55)
        .done(55, || Err(pipewire::Error::CreationFailed))
        .unwrap();
    assert_eq!(session.state.audio(s.epoch, gap), Some(Change::Gap));
    assert_eq!(session.state.audio(s.epoch, Event::Ready), None);
    assert!(session.catalog().unattributed().is_none());

    let s = stream(2, 9);
    session.state.reconnect(s.epoch);
    session.state.audio(s.epoch, Event::Added(s));
    session.state.audio(s.epoch, Event::Ready);
    assert_eq!(session.catalog().unattributed().unwrap().len(), 1);
    assert_eq!(
        session.state.audio(s.epoch, Event::Added(s)),
        Some(Change::Gap)
    );
    assert!(session.catalog().unattributed().is_none());
    assert_eq!(session.state.audio(s.epoch, Event::Ready), None);
}

#[test]
fn closing_two_playbacks_preserves_last_sample_and_mapping_in_reception_order() {
    let mut state = session().state;
    let a = stream(1, 30);
    let b = stream(1, 31);
    let mut apply = |event| state.audio(a.epoch, event).unwrap();
    let Change::Added(_, id_a) = apply(Event::Added(a)) else {
        panic!()
    };
    let Change::Added(_, id_b) = apply(Event::Added(b)) else {
        panic!()
    };
    assert_ne!(id_a, id_b);
    apply(Event::Ready);
    assert_eq!(apply(measure(b, 0.5)), Change::Props(b.serial, id_b));
    apply(measure(a, 0.125));
    assert_eq!(apply(identify(a)), Change::Identified(a.serial, id_a));
    apply(identify(b));
    assert_eq!(apply(Event::Removed(a)), Change::Removed(a.serial, id_a));
    assert_eq!(apply(Event::Removed(b)), Change::Removed(b.serial, id_b));
    let game = state.catalog.applications().next().unwrap();
    assert_eq!(game.activity, Activity::Inactive);
    let last = state.catalog.last_live(game.identities[0].id).unwrap();
    assert_eq!((last.id, last.gain), (id_a, Some(0.125)));
}

fn reconnect_during_read(reply: io::Result<ProfileReport>) {
    let mut session = session();
    let first = session.state.reserve().unwrap();
    session.state.profiles(first, profile(0.25));
    let (release, wait) = mpsc::channel();
    let (started, entered) = mpsc::channel();
    let timeout = Duration::from_secs(5);
    session
        .start_scan(move || {
            started.send(()).unwrap();
            wait.recv_timeout(timeout).unwrap();
            reply
        })
        .unwrap();
    entered.recv_timeout(timeout).unwrap();
    let old = stream(1, 91);
    let new = stream(2, 91);
    let send = session.send.clone();
    let enqueue = |epoch, event| send.send(Input::Audio(epoch, event)).unwrap();
    enqueue(old.epoch, Event::Added(old));
    enqueue(old.epoch, identify(old));
    enqueue(old.epoch, measure(old, 0.0));
    enqueue(old.epoch, Event::Ready);
    enqueue(old.epoch, Event::Lost);
    let Some(Change::Added(_, previous)) = session.poll() else {
        panic!()
    };
    session.poll();
    session.poll();
    assert_eq!(session.poll(), Some(Change::Ready));
    let member = session.catalog().applications().next().unwrap().identities[0].id;
    assert_eq!(session.poll(), Some(Change::Lost));
    assert!(session.catalog().unattributed().is_none());
    assert_eq!(
        session
            .scan_offline(std::path::Path::new(""))
            .unwrap_err()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    session.state.reconnect(new.epoch);
    enqueue(old.epoch, Event::Ready);
    assert_eq!(session.poll(), None);
    assert!(session.catalog().unattributed().is_none());
    enqueue(new.epoch, Event::Added(new));
    enqueue(new.epoch, identify(new));
    enqueue(new.epoch, Event::Ready);
    enqueue(old.epoch, Event::Removed(old));
    enqueue(old.epoch, Event::Lost);
    let Some(Change::Added(_, current)) = session.poll() else {
        panic!()
    };
    assert_ne!(current, previous);
    session.poll();
    assert_eq!(session.poll(), Some(Change::Ready));
    assert_eq!(session.poll(), None);
    assert_eq!(session.poll(), None);
    assert_eq!(
        session.start_scan(|| panic!()).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + timeout;
    while session.state.in_flight.is_some() {
        assert!(Instant::now() < deadline);
        assert_eq!(session.poll(), None);
    }
    assert_eq!(session.profile_diagnostic(), None);
    let catalog = session.catalog();
    let last = catalog.last_live(member).unwrap();
    assert_eq!((last.id, last.gain), (previous, Some(0.0)));
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
    assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(0.25));
    let Activity::Active([open]) = catalog.applications().next().unwrap().activity else {
        panic!()
    };
    assert_eq!((open.id, open.gain), (current, None));
    let next = session.state.reserve().unwrap();
    assert_eq!(
        session.state.profiles(next, profile(1.0)),
        Some(Change::Profiles {
            number: next.number,
            complete: true
        })
    );
    assert_eq!(
        session.catalog().profiles().next().unwrap().0.gain,
        Some(1.0)
    );
}

#[test]
fn successful_scan_returning_after_reconnect_cannot_replace_profiles() {
    reconnect_during_read(profile(0.875));
}

#[test]
fn failed_scan_returning_after_reconnect_cannot_invalidate_freshness() {
    reconnect_during_read(Err(io::ErrorKind::PermissionDenied.into()));
}

#[test]
fn wrong_scan_number_is_ignored_and_current_failure_preserves_activity() {
    let mut state = session().state;
    let s = stream(1, 40);
    state.audio(s.epoch, Event::Added(s));
    state.audio(s.epoch, Event::Ready);
    let first = state.reserve().unwrap();
    state.profiles(first, profile(0.25));
    let second = state.reserve().unwrap();
    assert_eq!(state.profiles(first, profile(0.75)), None);
    assert_eq!(
        state.profiles(first, Err(io::ErrorKind::Other.into())),
        None
    );
    assert_eq!(state.catalog.profile_status(), ProfileStatus::Current);
    assert_eq!(
        state.profiles(second, Err(io::ErrorKind::Other.into())),
        Some(Change::Profiles {
            number: second.number,
            complete: false
        })
    );
    assert_eq!(state.catalog.profile_status(), ProfileStatus::Stale);
    assert_eq!(state.catalog.profiles().next().unwrap().0.gain, Some(0.25));
    assert_eq!(state.catalog.unattributed().unwrap().len(), 1);
}

// Negative Linux errno values as delivered by the native core listener.
const NO_ENTRY: i32 = -2;
const STALE: i32 = -116;

#[test]
fn unavailable_props_preserve_opening_and_last_live() {
    let mut state = session().state;
    let s = stream(1, 43);
    let mut targets = Targets::<()>::from([(
        7,
        Target::Measuring {
            stream: s,
            awaiting_reply: true,
        },
    )]);
    state.audio(s.epoch, Event::Added(s));
    state.audio(s.epoch, identify(s));
    let mut error = || classify(&mut targets, 7, NO_ENTRY, "").unwrap();
    state.audio(s.epoch, error());
    assert_eq!(state.audio(s.epoch, Event::Ready), Some(Change::Ready));
    let app = state.catalog.applications().next().unwrap();
    let Activity::Active([open]) = app.activity else {
        panic!()
    };
    assert_eq!(open.gain, None);
    let id = open.id;
    let member = app.identities[0].id;
    assert_eq!(state.catalog.last_live(member), None);

    state.audio(s.epoch, measure(s, 0.125));
    assert_eq!(
        state.audio(s.epoch, error()),
        Some(Change::Props(s.serial, id))
    );
    let Activity::Active([open]) = state.catalog.applications().next().unwrap().activity else {
        panic!()
    };
    assert_eq!((open.id, open.gain), (id, None));
    assert_eq!(state.catalog.last_live(member).unwrap().gain, Some(0.125));
}

#[test]
fn late_bind_error_only_ignored_for_removed_proxy() {
    for reason in [NO_ENTRY, STALE] {
        let mut targets = Targets::from([(8, Target::Binding)]);
        assert!(matches!(
            classify(&mut targets, 8, reason, ""),
            Some(Event::Gap)
        ));
        targets.get_mut(&8).unwrap().retire(23, ());
        assert!(classify(&mut targets, 8, reason, "").is_none());
        assert!(matches!(
            classify(&mut targets, 8, -5, ""),
            Some(Event::Gap)
        ));
        targets.clear();
        assert!(matches!(
            classify(&mut targets, 8, reason, ""),
            Some(Event::Gap)
        ));
    }
}

#[test]
fn registry_and_connection_errors_still_invalidate_inventory() {
    for (id, expected) in [(7, Change::Gap), (pipewire::core::PW_ID_CORE, Change::Lost)] {
        let mut state = session().state;
        state.audio(Epoch(1), Event::Added(stream(1, 7)));
        state.audio(Epoch(1), Event::Ready);
        let error = classify(&mut Targets::<()>::new(), id, NO_ENTRY, "").unwrap();
        assert_eq!(state.audio(Epoch(1), error), Some(expected));
        assert!(state.catalog.unattributed().is_none());
        assert_eq!(state.audio(Epoch(1), Event::Ready), None);
    }
}

#[test]
fn removed_pending_subscription_can_fail_once_without_losing_other_playbacks() {
    let mut state = session().state;
    let open = stream(1, 90);
    let brief = stream(1, 91);
    state.audio(open.epoch, Event::Added(open));
    state.audio(open.epoch, Event::Ready);
    state.audio(brief.epoch, Event::Added(brief));
    let mut targets = Targets::from([(
        8,
        Target::Measuring {
            stream: brief,
            awaiting_reply: true,
        },
    )]);
    let core = pipewire::core::PW_ID_CORE;
    let diagnostic = "unknown resource 8 op:1";
    assert!(matches!(
        classify(&mut targets, core, NO_ENTRY, diagnostic),
        Some(Event::Lost)
    ));

    state.audio(brief.epoch, Event::Removed(brief));
    targets.get_mut(&8).unwrap().retire(23, ());
    if let Some(event) = classify(&mut targets, core, NO_ENTRY, diagnostic) {
        state.audio(brief.epoch, event);
    }
    let [remaining] = state.catalog.unattributed().unwrap() else {
        panic!()
    };
    assert_eq!(Some(remaining.id), state.live.playback_id(open));
    assert!(matches!(
        classify(&mut targets, core, NO_ENTRY, diagnostic),
        Some(Event::Lost)
    ));
}

#[test]
fn core_error_requires_exact_diagnostic_and_retired_unanswered_subscription() {
    let core = pipewire::core::PW_ID_CORE;
    let diagnostic = "unknown resource 8 op:1";
    let mut targets = Targets::from([
        (
            8,
            Target::Measuring {
                stream: stream(1, 91),
                awaiting_reply: true,
            },
        ),
        (9, Target::Binding),
        (
            10,
            Target::Measuring {
                stream: stream(1, 92),
                awaiting_reply: false,
            },
        ),
    ]);
    for target in targets.values_mut() {
        target.retire(23, ());
    }
    for (result, message) in [
        (STALE, diagnostic),
        (NO_ENTRY, "unknown resource 9 op:1"),
        (NO_ENTRY, "unknown resource 10 op:1"),
        (NO_ENTRY, "unknown resource 91 op:1"),
        (NO_ENTRY, "unknown resource 8 op:2"),
        (NO_ENTRY, "unknown resource 8 op:1 extra"),
        (NO_ENTRY, "unknown resource 08 op:1"),
        (NO_ENTRY, "prefix unknown resource 8 op:1"),
        (NO_ENTRY, ""),
    ] {
        assert!(
            matches!(
                classify(&mut targets, core, result, message),
                Some(Event::Lost)
            ),
            "{message}"
        );
    }
    targets.remove(&8);
    assert!(matches!(
        classify(&mut targets, core, NO_ENTRY, diagnostic),
        Some(Event::Lost)
    ));
}

#[test]
fn accepted_scan_prioritizes_errors_and_clears_diagnostics_on_recovery() {
    use ProfileDiagnostic::{Line, Read};
    use ProfileProblem::{InvalidLevels, UnsupportedType};
    let mut s = session();
    let mut report = profile(0.5).unwrap();
    report.problems.push((2, UnsupportedType));
    let ticket = s.state.reserve().unwrap();
    s.send.send(Input::Profiles(ticket, Ok(report))).unwrap();
    assert!(matches!(
        s.poll(),
        Some(Change::Profiles { complete: true, .. })
    ));
    assert_eq!(s.profile_diagnostic(), Some(Line(2, UnsupportedType)));
    let mut report = profile(0.).unwrap();
    report.scan.incomplete = true;
    report.problems = vec![(2, UnsupportedType), (4, InvalidLevels)];
    let ticket = s.state.reserve().unwrap();
    s.send.send(Input::Profiles(ticket, Ok(report))).unwrap();
    assert!(matches!(
        s.poll(),
        Some(Change::Profiles {
            complete: false,
            ..
        })
    ));
    assert_eq!(s.profile_diagnostic(), Some(Line(4, InvalidLevels)));
    assert_eq!(s.catalog().profile_status(), ProfileStatus::Stale);
    let ticket = s.state.reserve().unwrap();
    s.state
        .profiles(ticket, Err(io::ErrorKind::PermissionDenied.into()));
    assert_eq!(
        s.profile_diagnostic(),
        Some(Read(io::ErrorKind::PermissionDenied))
    );
    assert_eq!(s.catalog().profiles().next().unwrap().0.gain, Some(0.5));
    let ticket = s.state.reserve().unwrap();
    s.state.profiles(ticket, profile(0.));
    assert_eq!(s.profile_diagnostic(), None);
    assert_eq!(s.catalog().profile_status(), ProfileStatus::Current);
}
