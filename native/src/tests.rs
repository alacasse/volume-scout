use super::*;
use audio_engine::{Identity, Inventory, StreamId};
use std::time::Instant;
use volume_scout_core::{Activity, ProfileKey, ProfileStatus};
use volume_scout_observer::{ProfileEntry, Scan};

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
    assert!(session.transition().is_none());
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
    assert_eq!(session.transition().unwrap().event, Event::Lost);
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
fn ready_includes_unmeasured_openings_before_removal() {
    let mut session = session();
    let s = stream(1, 55);
    let send = enqueue(session.send.clone());
    for event in [Event::Added(s), Event::Ready, Event::Removed(s)] {
        send(Message::Audio(s.epoch, event));
    }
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
}

#[test]
fn gap_or_duplicate_opening_blocks_ready_until_reconnection() {
    let mut session = session();
    let s = stream(1, 9);
    assert_eq!(session.state.audio(s.epoch, Event::Gap), Some(Change::Gap));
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
    assert_eq!(session.transition().unwrap().event, Event::Gap);
    assert_eq!(session.engine().inventory(), Inventory::Lost);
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
    let send = enqueue(session.send.clone());
    let enqueue = |epoch, event| send(Message::Audio(epoch, event));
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
    assert_eq!(session.transition().unwrap().event, Event::Lost);
    session.state.reconnect(new.epoch);
    assert!(session.transition().is_none());
    assert_eq!(session.engine().inventory(), Inventory::Discovering);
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
    assert!(session.transition().is_none());
    assert_eq!(session.engine().inventory(), Inventory::Ready);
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

#[test]
fn unavailable_props_preserve_opening_and_last_live() {
    let mut state = session().state;
    let s = stream(1, 43);
    state.audio(s.epoch, Event::Added(s));
    state.audio(s.epoch, identify(s));
    let error = || Event::Props(s, Levels::default());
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
fn registry_and_connection_errors_still_invalidate_inventory() {
    for (error, expected) in [(Event::Gap, Change::Gap), (Event::Lost, Change::Lost)] {
        let mut state = session().state;
        state.audio(Epoch(1), Event::Added(stream(1, 7)));
        state.audio(Epoch(1), Event::Ready);
        assert_eq!(state.audio(Epoch(1), error), Some(expected));
        assert!(state.catalog.unattributed().is_none());
        assert_eq!(state.audio(Epoch(1), Event::Ready), None);
    }
}

#[test]
fn removing_a_pending_opening_preserves_other_playbacks() {
    let mut state = session().state;
    let open = stream(1, 90);
    let brief = stream(1, 91);
    state.audio(open.epoch, Event::Added(open));
    state.audio(open.epoch, Event::Ready);
    state.audio(brief.epoch, Event::Added(brief));
    state.audio(brief.epoch, Event::Removed(brief));
    let [remaining] = state.catalog.unattributed().unwrap() else {
        panic!()
    };
    assert_eq!(Some(remaining.id), state.live.playback_id(open));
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

#[test]
fn session_hides_discarded_props_until_a_new_measurement() {
    let mut session = session();
    let s = stream(1, 45);
    let send = enqueue(session.send.clone());
    let map = Levels {
        map: Some(vec!["MONO".into()]),
        ..Levels::default()
    };
    for event in [
        Event::Added(s),
        Event::Props(s, map.clone()),
        identify(s),
        Event::Ready,
        Event::Identified(
            s,
            Identity::new(Some("game"), Some("Game"), Some("other"), None),
        ),
        measure(s, 0.0),
        Event::Removed(s),
    ] {
        send(Message::Audio(s.epoch, event));
    }
    let Some(Change::Added(_, id)) = session.poll() else {
        panic!()
    };
    assert_eq!(session.poll(), Some(Change::Props(s.serial, id)));
    assert_eq!(session.measurement(id), Some((2, &map)));
    assert_eq!(session.poll(), Some(Change::Identified(s.serial, id)));
    assert_eq!(session.poll(), Some(Change::Ready));
    assert_eq!(session.measurement(id), Some((2, &map)));
    assert_eq!(session.poll(), Some(Change::Identified(s.serial, id)));
    assert_eq!(session.measurement(id), None);
    assert_eq!(session.poll(), Some(Change::Props(s.serial, id)));
    let (received, levels) = session.measurement(id).unwrap();
    assert_eq!((received, levels.gain), (6, Some(0.0)));
    assert_eq!(session.poll(), Some(Change::Removed(s.serial, id)));
    assert_eq!(session.measurement(id), None);
}

#[test]
fn two_readers_see_the_same_short_opening_before_ready() {
    let mut session = session();
    let s = stream(1, 44);
    let send = enqueue(session.send.clone());
    for event in [
        Event::Added(s),
        measure(s, 0.25),
        Event::Removed(s),
        Event::Ready,
    ] {
        send(Message::Audio(s.epoch, event));
    }
    let Some(Change::Added(_, id)) = session.poll() else {
        panic!()
    };
    let opening = session.transition().unwrap().opening.unwrap();
    assert_eq!(session.poll(), Some(Change::Props(s.serial, id)));
    let reading = |session: &Session| {
        let change = session.transition().unwrap();
        let current = session.engine().opening(s).unwrap();
        let sample = current.measurement.as_ref().unwrap();
        assert_eq!(change.opening, Some(current.id));
        assert_eq!(change.event, measure(s, 0.25));
        assert_eq!(change.received, sample.received);
        (current.id, sample.received, sample.levels.gain)
    };
    assert_eq!(reading(&session), (opening, 2, Some(0.25)));
    assert_eq!(session.engine().inventory(), Inventory::Discovering);
    assert!(session.catalog().unattributed().is_none());
    assert_eq!(reading(&session), (opening, 2, Some(0.25)));
    assert_eq!(session.poll(), Some(Change::Removed(s.serial, id)));
    assert_eq!(session.transition().unwrap().opening, Some(opening));
    assert!(session.engine().opening(s).is_none());
    assert_eq!(session.poll(), Some(Change::Ready));
    assert_eq!(session.engine().inventory(), Inventory::Ready);
    assert_eq!(session.catalog().unattributed(), Some([].as_slice()));
    assert_eq!(session.poll(), None);
    assert!(session.transition().is_none());
}

#[test]
fn profile_reply_between_audio_callbacks_does_not_replay_a_transition() {
    let mut session = session();
    let s = stream(1, 56);
    let send = enqueue(session.send.clone());
    let ticket = session.state.reserve().unwrap();
    send(Message::Audio(s.epoch, Event::Added(s)));
    session
        .send
        .send(Input::Profiles(ticket, profile(0.5)))
        .unwrap();
    let identity = Identity::new(Some("game"), Some("Game"), Some("game"), Some("OtherRole"));
    send(Message::Audio(
        s.epoch,
        Event::Identified(s, identity.clone()),
    ));
    let Some(Change::Added(_, id)) = session.poll() else {
        panic!()
    };
    assert_eq!(session.catalog().profile_status(), ProfileStatus::Unknown);
    assert_eq!(session.transition().unwrap().received, 1);
    assert_eq!(
        session.poll(),
        Some(Change::Profiles {
            number: ticket.number,
            complete: true
        })
    );
    assert!(session.transition().is_none());
    assert_eq!(session.engine().received(), 1);
    assert_eq!(session.catalog().profile_status(), ProfileStatus::Current);
    assert_eq!(session.poll(), Some(Change::Identified(s.serial, id)));
    assert_eq!(session.transition().unwrap().received, 2);
    assert_eq!(
        session.engine().opening(s).unwrap().identity.as_ref(),
        Some(&identity)
    );
    assert_eq!(session.catalog().applications().count(), 1);
}

#[test]
fn node_state_is_ordered_without_replacing_or_repeating_measurements() {
    use audio_engine::NodeState;
    let mut session = session();
    let s = stream(1, 64);
    let send = enqueue(session.send.clone());
    let levels = Levels {
        gain: Some(1.),
        channels: Some(vec![1., 1.]),
        ceiling: Some(0.5),
        floor: Some(0.),
        locked: Some(false),
        soft_mute: Some(true),
        soft_channels: Some(vec![0., 0.25]),
        ..Default::default()
    };
    for event in [
        Event::Added(s),
        identify(s),
        Event::State(s, NodeState::Suspended),
        Event::Props(s, levels.clone()),
        Event::Ready,
        Event::State(s, NodeState::Running),
        Event::State(s, NodeState::Error),
        Event::Lost,
        Event::State(s, NodeState::Idle),
    ] {
        send(Message::Audio(s.epoch, event));
    }
    let Some(Change::Added(_, id)) = session.poll() else {
        panic!()
    };
    assert_eq!(session.poll(), Some(Change::Identified(s.serial, id)));
    assert_eq!(session.poll(), Some(Change::State(s.serial, id)));
    assert!(session.engine().opening(s).unwrap().measurement.is_none());
    assert_eq!(session.poll(), Some(Change::Props(s.serial, id)));
    assert_eq!(session.poll(), Some(Change::Ready));
    let member = session.catalog().applications().next().unwrap().identities[0].id;
    for state in [NodeState::Running, NodeState::Error] {
        assert_eq!(session.poll(), Some(Change::State(s.serial, id)));
        assert_eq!(session.transition().unwrap().event, Event::State(s, state));
        let open = session.engine().opening(s).unwrap();
        assert_eq!(open.state, Some(state));
        let sample = open.measurement.as_ref().unwrap();
        assert_eq!(sample.received, 4);
        assert_eq!(sample.levels, levels);
        assert_eq!(session.catalog().last_ceiling(member), Some((id, 0.5)));
        assert_eq!(session.catalog().last_live(member).unwrap().gain, Some(1.));
    }
    assert_eq!(session.poll(), Some(Change::Lost));
    let new = stream(2, 64);
    session.state.reconnect(new.epoch);
    send(Message::Audio(new.epoch, Event::Added(new)));
    assert_eq!(session.poll(), None);
    assert!(matches!(session.poll(),Some(Change::Added(_, new_id)) if new_id!=id));
    let current = session.engine().opening(new).unwrap();
    assert!(current.state.is_none() && current.measurement.is_none());
}

#[test]
fn graph_facts_share_the_poll_order_without_changing_playback_or_profiles() {
    use audio_engine::{Coverage, GraphEvent, GraphId, Node, NodeKind};

    let mut session = session();
    let send = enqueue(session.send.clone());
    let s = stream(1, 55);
    let node = Node {
        id: GraphId {
            epoch: s.epoch,
            serial: s.serial,
            generation: 1,
        },
        stream: Some(s),
        kind: NodeKind::Playback,
        name: None,
    };
    let ticket = session.state.reserve().unwrap();
    for event in [
        Event::Added(s),
        identify(s),
        measure(s, 0.5),
        Event::Graph(GraphEvent::Node(node)),
        Event::Ready,
        Event::Graph(GraphEvent::Ready),
    ] {
        send(Message::Audio(s.epoch, event));
    }
    session
        .send
        .send(Input::Profiles(ticket, profile(0.3)))
        .unwrap();
    for event in [
        Event::Graph(GraphEvent::Partial),
        Event::Graph(GraphEvent::Gap),
        measure(s, 0.4),
        Event::Lost,
    ] {
        send(Message::Audio(s.epoch, event));
    }
    let Some(Change::Added(_, id)) = session.poll() else {
        panic!()
    };
    assert_eq!(session.poll(), Some(Change::Identified(s.serial, id)));
    assert_eq!(session.poll(), Some(Change::Props(s.serial, id)));
    let original = session.engine().opening(s).unwrap().clone();
    assert_eq!(session.poll(), Some(Change::Graph));
    assert_eq!(session.transition().unwrap().opening, None);
    assert_eq!(session.transition().unwrap().received, 4);
    assert_eq!(session.poll(), Some(Change::Ready));
    assert_eq!(
        session.connections(id).unwrap().coverage,
        Coverage::Discovering
    );
    assert_eq!(session.poll(), Some(Change::Graph));
    assert_eq!(session.connections(id).unwrap().coverage, Coverage::Ready);
    assert_eq!(session.transition().unwrap().received, 6);
    assert!(matches!(
        session.poll(),
        Some(Change::Profiles { number: 1, .. })
    ));
    assert!(session.transition().is_none());
    for coverage in [Coverage::Partial, Coverage::Lost] {
        assert_eq!(session.poll(), Some(Change::Graph));
        assert_eq!(session.connections(id).unwrap().coverage, coverage);
        assert_eq!(session.engine().opening(s), Some(&original));
        assert_eq!(session.engine().inventory(), Inventory::Ready);
    }
    assert_eq!(session.poll(), Some(Change::Props(s.serial, id)));
    assert_eq!(session.transition().unwrap().received, 9);
    assert_eq!(session.poll(), Some(Change::Lost));
    assert!(session.connections(id).is_none());
    session.state.reconnect(Epoch(2));
    send(Message::Audio(s.epoch, Event::Graph(GraphEvent::Ready)));
    assert_eq!(session.poll(), None);
    assert!(session.transition().is_none());
}
