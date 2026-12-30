use volume_scout_core::{
    Activity, Application, Catalog, IdentityId, Playback, ProfileScan, ProfileStatus,
};
use volume_scout_observer::{
    Epoch, Event, Identity, Levels, LivePlaybacks, NodeState, Serial, StreamId, load_catalog,
};

const FIRST: Epoch = Epoch(1);
const GAME: &str = "SkyrimSE.exe";
const LAUNCHER: &str = "SkyrimSELauncher.exe";

fn stream(serial: u64) -> StreamId {
    StreamId {
        epoch: FIRST,
        serial: Serial(serial),
    }
}

fn identify(id: StreamId, binary: Option<&str>) -> Event {
    Event::Identified(
        id,
        Identity::new(Some("shared"), Some("Skyrim"), binary, None),
    )
}

fn gain(id: StreamId, value: f64) -> Event {
    Event::Props(
        id,
        Levels {
            gain: Some(value),
            mute: Some(true),
            channels: Some(vec![0.3, 0.7]),
            ..Default::default()
        },
    )
}

fn mixing(stream: StreamId, gain: Option<f64>, ceiling: Option<f64>) -> Event {
    Event::Props(
        stream,
        Levels {
            gain,
            ceiling,
            ..Levels::default()
        },
    )
}

fn send(live: &mut LivePlaybacks, catalog: &mut Catalog, events: impl IntoIterator<Item = Event>) {
    for event in events {
        live.audio_event(catalog, FIRST, &event);
    }
}

fn start(config: &str) -> Catalog {
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "scout-live-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let choices = dir.join("choices.toml");
    let history = dir.join("history.json");
    fs::write(&choices, config).unwrap();
    fs::write(&history, r#"{"known":{"application.name:Skyrim":{"title":"Skyrim","volume":0.9,"mute":false}},"forgotten":[]}"#).unwrap();
    let startup = load_catalog(&choices, &history);
    fs::remove_file(choices).unwrap();
    fs::remove_file(history).unwrap();
    fs::remove_dir(dir).unwrap();
    startup.config.unwrap();
    startup.history.unwrap();
    startup.catalog
}

fn skyrim() -> Catalog {
    start(include_str!("../../docs/config.example.toml"))
}

fn game(catalog: &Catalog) -> Application<'_> {
    catalog
        .applications()
        .find(|a| a.key == Some("skyrim"))
        .unwrap()
}

fn active(catalog: &Catalog) -> &[Playback] {
    let Activity::Active(open) = game(catalog).activity else {
        panic!("expected active game")
    };
    open
}

fn last(catalog: &Catalog, id: IdentityId) -> f64 {
    catalog.last_live(id).unwrap().gain.unwrap()
}

#[test]
fn skyrim_tracks_two_openings_and_keeps_the_latest_gain_after_both_close() {
    let mut catalog = skyrim();
    let choices = catalog.export_preferences().unwrap();
    let history = catalog.history().to_vec();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    assert_eq!(catalog.last_live(member), None);
    let (a, b) = (stream(9), stream(2));
    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(a),
            identify(a, Some(GAME)),
            gain(a, 0.5),
            Event::Added(b),
            identify(b, Some(GAME)),
            gain(b, 0.25),
        ],
    );
    assert_eq!(game(&catalog).activity, Activity::Unknown);
    assert_eq!(catalog.unattributed(), None);
    send(&mut live, &mut catalog, [Event::Ready]);
    let [first, second] = active(&catalog) else {
        panic!("two openings")
    };
    assert_eq!((first.gain, second.gain), (Some(0.5), Some(0.25)));
    let (x, y) = (first.id, second.id);
    assert_ne!(x, y);
    assert_eq!(last(&catalog, member), 0.25);
    send(
        &mut live,
        &mut catalog,
        [gain(b, 0.75), gain(a, 0.125), identify(b, Some(GAME))],
    );
    assert_eq!(catalog.playback(x).unwrap().gain, Some(0.125));
    assert_eq!(catalog.playback(y).unwrap().gain, Some(0.75));
    let measured = catalog.playback(x).unwrap().clone();
    assert_eq!(measured.channels, Some(vec![0.3, 0.7]));
    assert_eq!(measured.mute, Some(true));
    assert_eq!(catalog.last_live(member), Some(&measured));
    send(&mut live, &mut catalog, [Event::Removed(a), gain(a, 1.0)]);
    assert_eq!(active(&catalog), &[catalog.playback(y).unwrap().clone()]);
    assert_eq!(catalog.last_live(member), Some(&measured));
    send(&mut live, &mut catalog, [Event::Removed(b)]);
    assert_eq!(game(&catalog).activity, Activity::Inactive);
    assert_eq!(catalog.last_live(member), Some(&measured));
    assert!(game(&catalog).favorite);
    assert_eq!(catalog.export_preferences().unwrap(), choices);
    assert_eq!(catalog.history(), history);
    let restored = Catalog::from_preferences(choices).unwrap();
    assert_eq!(restored.last_live(game(&restored).identities[0].id), None);
}

#[test]
fn late_identification_and_identical_props_use_measurement_reception_order() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let (a, b) = (stream(1), stream(2));
    send(
        &mut live,
        &mut catalog,
        [
            Event::Ready,
            Event::Added(a),
            gain(a, 0.25),
            identify(a, None),
            Event::Added(b),
            identify(b, Some(GAME)),
            gain(b, 0.5),
        ],
    );
    let pending = &catalog.unattributed().unwrap()[0];
    assert_eq!(pending.gain, Some(0.25));
    let id = pending.id;
    send(
        &mut live,
        &mut catalog,
        [Event::Removed(b), identify(a, Some(GAME))],
    );
    assert_eq!(active(&catalog)[0].id, id);
    assert_eq!(active(&catalog)[0].gain, Some(0.25));
    assert_eq!(last(&catalog, member), 0.5);
    send(&mut live, &mut catalog, [gain(a, 0.25)]);
    assert_eq!(last(&catalog, member), 0.25);
}

#[test]
fn launcher_and_namesake_keep_separate_measurements_from_the_game() {
    let mut catalog = skyrim();
    let choices = catalog.export_preferences().unwrap();
    let app = game(&catalog);
    let (game_id, launcher) = (app.identities[0].id, app.identities[1].id);
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let (a, b) = (stream(1), stream(2));
    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(a),
            identify(a, Some(GAME)),
            gain(a, 0.5),
            Event::Ready,
            identify(a, Some(LAUNCHER)),
            Event::Added(b),
            identify(b, Some("other")),
            gain(b, 0.25),
        ],
    );
    assert_eq!(active(&catalog)[0].identity, Some(launcher));
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(catalog.last_live(launcher), None);
    let other = catalog
        .applications()
        .find(|a| a.key.is_none() && a.label == "Skyrim")
        .unwrap()
        .identities[0]
        .id;
    send(&mut live, &mut catalog, [gain(a, 0.125)]);
    assert_eq!(last(&catalog, launcher), 0.125);
    assert_eq!(last(&catalog, game_id), 0.5);
    assert_eq!(last(&catalog, other), 0.25);
    assert_eq!(catalog.export_preferences().unwrap(), choices);
}

#[test]
fn partial_and_ambiguous_evidence_leaves_group_members_unattributed() {
    let mut catalog = start(
        r#"
version = 1
[applications.skyrim]
[[applications.skyrim.identities]]
app_id = "shared"
[[applications.skyrim.identities]]
binary = "SkyrimSELauncher.exe"
"#,
    );
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    send(
        &mut live,
        &mut catalog,
        [Event::Ready, Event::Added(s), gain(s, 0.25)],
    );
    for binary in [None, Some(LAUNCHER)] {
        send(&mut live, &mut catalog, [identify(s, binary)]);
        assert_eq!(catalog.unattributed().unwrap()[0].identity, None);
        assert_eq!(catalog.applications().count(), 1);
        for member in game(&catalog).identities {
            assert_eq!(catalog.last_live(member.id), None);
        }
    }
    send(&mut live, &mut catalog, [identify(s, Some(GAME))]);
    assert_eq!(active(&catalog)[0].gain, None);
}

#[test]
fn missing_levels_and_incomplete_profiles_leave_the_inventory_visible() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    send(&mut live, &mut catalog, [Event::Ready, Event::Added(s)]);
    let id = catalog.unattributed().unwrap()[0].id;
    send(&mut live, &mut catalog, [identify(s, Some(GAME))]);
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(catalog.last_live(member), None);
    send(&mut live, &mut catalog, [gain(s, 0.0)]);
    assert_eq!(active(&catalog)[0].gain, Some(0.0));
    send(
        &mut live,
        &mut catalog,
        [Event::Props(
            s,
            Levels {
                invalid: true,
                gain: Some(f64::NAN),
                mute: Some(false),
                ..Default::default()
            },
        )],
    );
    catalog.update_profiles(ProfileScan::Complete(Vec::new()));
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
    catalog.update_profiles(ProfileScan::Partial(Vec::new()));
    assert_eq!(catalog.profile_status(), ProfileStatus::Stale);
    let current = &active(&catalog)[0];
    assert_eq!(current.id, id);
    assert_eq!(current.gain, None);
    assert_eq!(current.mute, Some(false));
    assert_eq!(last(&catalog, member), 0.0);
    assert_eq!(catalog.last_live(member).unwrap().mute, Some(true));
}

#[test]
fn inventory_loss_requires_a_new_epoch_and_rejects_stale_events() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    send(
        &mut live,
        &mut catalog,
        [
            Event::Ready,
            Event::Added(s),
            identify(s, Some(GAME)),
            gain(s, 0.125),
        ],
    );
    let old = active(&catalog)[0].id;
    assert_eq!(live.measurement(old).unwrap().1.gain, Some(0.125));
    send(
        &mut live,
        &mut catalog,
        [Event::Gap, Event::Removed(s), Event::Ready],
    );
    assert_eq!(live.measurement(old), None);
    assert_eq!(catalog.unattributed(), None);
    assert_eq!(game(&catalog).activity, Activity::Unknown);
    let next = Epoch(2);
    live.reconnect(&mut catalog, next);
    send(&mut live, &mut catalog, [Event::Ready]);
    assert_eq!(catalog.unattributed(), None);
    let new = StreamId { epoch: next, ..s };
    for event in [Event::Added(new), identify(new, Some(GAME)), Event::Ready] {
        live.audio_event(&mut catalog, next, &event);
    }
    live.reconnect(&mut catalog, FIRST);
    send(
        &mut live,
        &mut catalog,
        [Event::Lost, Event::Gap, Event::Removed(new)],
    );
    for event in [Event::Added(s), gain(s, 1.0), Event::Removed(s)] {
        live.audio_event(&mut catalog, next, &event);
    }
    let current = active(&catalog)[0].id;
    assert_ne!(current, old);
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(last(&catalog, member), 0.125);
    for event in [
        Event::Removed(new),
        Event::Added(new),
        gain(new, 0.5),
        identify(new, Some(GAME)),
    ] {
        live.audio_event(&mut catalog, next, &event);
    }
    assert_ne!(active(&catalog)[0].id, current);
    assert_eq!(last(&catalog, member), 0.5);
    live.audio_event(&mut catalog, next, &Event::Lost);
    live.audio_event(&mut catalog, next, &Event::Ready);
    assert_eq!(game(&catalog).activity, Activity::Unknown);
    live.reconnect(&mut catalog, Epoch(3));
    assert_eq!(catalog.unattributed(), None);
    live.audio_event(&mut catalog, Epoch(3), &Event::Ready);
    assert_eq!(game(&catalog).activity, Activity::Inactive);
    assert_eq!(last(&catalog, member), 0.5);
}

#[test]
fn conflicting_app_id_invalidates_gain_for_the_same_member() {
    let mut catalog = Catalog::new([]).unwrap();
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    let music =
        |app_id| Event::Identified(s, Identity::new(app_id, Some("Music"), Some("music"), None));
    send(
        &mut live,
        &mut catalog,
        [Event::Added(s), music(None), Event::Ready, gain(s, 0.125)],
    );
    let id = live.playback_id(s).unwrap();
    let member = catalog.playback(id).unwrap().identity.unwrap();

    // Supplying the missing ID keeps the reading. Replacing it contradicts it.
    send(&mut live, &mut catalog, [music(Some("a"))]);
    let current = catalog.playback(id).unwrap();
    assert_eq!(current.identity, Some(member));
    assert_eq!(current.gain, Some(0.125));
    assert_eq!(live.measurement(id).unwrap().1.gain, Some(0.125));

    send(&mut live, &mut catalog, [music(Some("b"))]);
    assert_eq!(live.playback_id(s), Some(id));
    let current = catalog.playback(id).unwrap();
    assert_eq!(current.identity, Some(member));
    assert_eq!(current.gain, None);
    assert_eq!(live.measurement(id), None);
    assert_eq!(last(&catalog, member), 0.125);

    send(&mut live, &mut catalog, [gain(s, 0.5)]);
    assert_eq!(live.playback_id(s), Some(id));
    let current = catalog.playback(id).unwrap();
    assert_eq!(current.identity, Some(member));
    assert_eq!(current.gain, Some(0.5));
    assert_eq!(live.measurement(id).unwrap().1.gain, Some(0.5));
    assert_eq!(last(&catalog, member), 0.5);
}

#[test]
fn map_only_measurement_expires_on_conflicting_binary_for_the_same_member() {
    let mut catalog = start(
        r#"
version = 1
[applications.skyrim]
[[applications.skyrim.identities]]
app_id = "shared"
"#,
    );
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    let positions = Levels {
        map: Some(vec!["FR".into(), "FL".into()]),
        ..Levels::default()
    };
    send(&mut live, &mut catalog, [Event::Added(s)]);
    let id = live.playback_id(s).unwrap();
    assert_eq!(live.measurement(id), None);
    send(
        &mut live,
        &mut catalog,
        [Event::Props(s, positions.clone())],
    );
    assert_eq!(live.measurement(id), Some((2, &positions)));
    assert_eq!(catalog.unattributed(), None);
    send(
        &mut live,
        &mut catalog,
        [
            identify(s, Some(GAME)),
            Event::Ready,
            identify(s, Some(GAME)),
        ],
    );
    assert_eq!(active(&catalog)[0].identity, Some(member));
    assert_eq!(live.measurement(id), Some((2, &positions)));

    for _ in 0..2 {
        send(&mut live, &mut catalog, [identify(s, Some(LAUNCHER))]);
        assert_eq!(active(&catalog)[0].id, id);
        assert_eq!(active(&catalog)[0].identity, Some(member));
        assert_eq!(live.measurement(id), None);
    }
    let raw = live
        .engine()
        .opening(s)
        .unwrap()
        .measurement
        .as_ref()
        .unwrap();
    assert_eq!((raw.received, &raw.levels), (2, &positions));

    let next = Levels {
        gain: Some(f64::NAN),
        ..positions.clone()
    };
    send(&mut live, &mut catalog, [Event::Props(s, next)]);
    let validated = Levels {
        invalid: true,
        ..positions
    };
    assert_eq!(live.measurement(id), Some((8, &validated)));
    assert_eq!(catalog.last_live(member), None);
    send(
        &mut live,
        &mut catalog,
        [Event::Removed(s), Event::Added(s)],
    );
    assert_eq!(live.measurement(id), None);
    assert_eq!(live.measurement(live.playback_id(s).unwrap()), None);
}

#[test]
fn raw_transitions_keep_roles_and_positions_across_product_reattribution() {
    use audio_engine::{Event as Raw, Identity as RawIdentity};
    let mut catalog = skyrim();
    let launcher = game(&catalog).identities[1].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(3);
    let source = RawIdentity::new(Some("shared"), Some("Skyrim"), Some(GAME), Some("Movie"));
    let role = Raw::Identified(s, source);
    let levels = Raw::Props(
        s,
        Levels {
            gain: Some(0.25),
            ceiling: Some(10.0),
            mute: Some(false),
            map: Some(vec!["FR".into(), "FL".into()]),
            channels: Some(vec![0.8, 0.2]),
            invalid: false,
            ..Levels::default()
        },
    );
    for raw in [Raw::Added(s), role, Raw::Ready, levels] {
        let converted = Event::from(raw.clone());
        let change = live.apply(&mut catalog, FIRST, &converted).unwrap();
        assert_eq!(change.event, raw);
        assert_eq!(change.received, live.engine().received());
        if let Event::Identified(_, source) = converted {
            assert_eq!(source.role(), Some("Movie"));
        }
    }
    let measured = live.engine().received();
    assert_eq!(active(&catalog)[0].channels, Some(vec![0.8, 0.2]));
    let change = live
        .apply(&mut catalog, FIRST, &identify(s, Some(LAUNCHER)))
        .unwrap();
    let current = live.engine().opening(s).unwrap();
    assert_eq!(change.opening, Some(current.id));
    assert_eq!(active(&catalog)[0].id.0, current.id.number());
    let reading = current.measurement.as_ref().unwrap();
    assert_eq!(reading.received, measured);
    assert_eq!(reading.levels.gain, Some(0.25));
    assert_eq!(reading.levels.ceiling, Some(10.0));
    assert_eq!(active(&catalog)[0].ceiling, None);
    assert_eq!(catalog.last_ceiling(launcher), None);
    assert_eq!(active(&catalog)[0].identity, Some(launcher));
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(active(&catalog)[0].channels, None);
    assert_eq!(catalog.last_live(launcher), None);
}

#[test]
fn reserved_is_sticky_only_in_the_product_and_only_for_one_opening() {
    use volume_scout_core::ProfileKey;
    let mut catalog = skyrim();
    let history = catalog.history().to_vec();
    let key = ProfileKey::AppId("shared".into());
    catalog.restrict_profiles(Some(vec![key.clone()]));
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    send(
        &mut live,
        &mut catalog,
        [
            Event::Ready,
            Event::Added(s),
            mixing(s, Some(0.25), Some(10.0)),
        ],
    );
    let id = live.playback_id(s).unwrap();
    assert_eq!(live.measurement(id).unwrap().1.ceiling, Some(10.0));
    let reserved = Identity::new(
        Some("shared"),
        Some("Skyrim"),
        Some(GAME),
        Some("Notification"),
    )
    .reserved_player();
    send(
        &mut live,
        &mut catalog,
        [
            Event::Identified(s, reserved),
            identify(s, Some(GAME)),
            mixing(s, Some(0.125), Some(0.0)),
            Event::State(s, NodeState::Running),
        ],
    );
    let opening = live.engine().opening(s).unwrap();
    assert_eq!(opening.id.number(), id.0);
    assert_eq!(
        opening.measurement.as_ref().unwrap().levels.gain,
        Some(0.125)
    );
    assert_eq!(opening.state, Some(NodeState::Running));
    assert_eq!(
        opening.measurement.as_ref().unwrap().levels.ceiling,
        Some(0.0)
    );
    assert_eq!(live.playback_id(s), None);
    assert_eq!(live.measurement(id), None);
    assert_eq!(game(&catalog).activity, Activity::Inactive);
    assert_eq!(catalog.unattributed(), Some([].as_slice()));
    assert_eq!(catalog.last_live(member), None);
    assert_eq!(catalog.last_ceiling(member), None);
    assert!(catalog.profile_masks().unwrap().contains(&key));
    assert_eq!(catalog.history(), history);
    send(
        &mut live,
        &mut catalog,
        [Event::Removed(s), Event::Added(s), identify(s, Some(GAME))],
    );
    assert_ne!(active(&catalog)[0].id, id);
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(catalog.last_live(member), None);
    assert_eq!(catalog.last_ceiling(member), None);
    assert!(!catalog.profile_masks().unwrap().contains(&key));
}

#[test]
fn delayed_attribution_keeps_a_past_gain_separate_from_missing_current_levels() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    let source = Identity::new(
        Some("shared"),
        Some("Skyrim"),
        Some(GAME),
        Some("Notification"),
    );
    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(s),
            gain(s, 0.0),
            Event::Props(s, Levels::default()),
            Event::Identified(s, source),
            Event::Ready,
        ],
    );
    let previous = catalog.last_live(member).unwrap();
    assert_eq!(previous.gain, Some(0.0));
    assert_eq!(previous.mute, Some(true));
    assert_eq!(previous.channels, Some(vec![0.3, 0.7]));
    assert_eq!(
        previous.scope,
        Some(volume_scout_core::RestorationScope::Shared(
            "Notification".into()
        ))
    );
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(active(&catalog)[0].mute, None);
    assert_eq!(active(&catalog)[0].channels, None);
}

#[test]
fn state_only_and_ceiling_only_do_not_refresh_the_last_gain() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    send(
        &mut live,
        &mut catalog,
        [Event::Ready, Event::Added(s), identify(s, Some(GAME))],
    );
    let id = live.playback_id(s).unwrap();
    let raw = audio_engine::Event::State(s, NodeState::Running);
    let update = live
        .apply(&mut catalog, FIRST, &Event::from(raw.clone()))
        .unwrap();
    assert_eq!(update.event, raw);
    assert_eq!(update.opening.unwrap().number(), id.0);
    assert_eq!(live.engine().opening(s).unwrap().measurement, None);
    assert_eq!(catalog.last_live(member), None);
    assert_eq!(catalog.last_ceiling(member), None);

    send(&mut live, &mut catalog, [mixing(s, None, Some(0.0))]);
    assert_eq!(catalog.last_ceiling(member), Some((id, 0.0)));
    assert_eq!(active(&catalog)[0].ceiling, Some(0.0));
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(catalog.last_live(member), None);

    send(&mut live, &mut catalog, [mixing(s, Some(1.0), Some(10.0))]);
    let last_gain = catalog.last_live(member).unwrap().clone();
    assert_eq!(last_gain.ceiling, Some(10.0));
    send(
        &mut live,
        &mut catalog,
        [
            mixing(s, Some(f64::NAN), Some(0.5)),
            Event::State(s, NodeState::Error),
        ],
    );
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(active(&catalog)[0].ceiling, Some(0.5));
    assert_eq!(catalog.last_live(member), Some(&last_gain));
    assert_eq!(catalog.last_ceiling(member), Some((id, 0.5)));
    send(&mut live, &mut catalog, [mixing(s, None, Some(-1.0))]);
    assert_eq!(active(&catalog)[0].ceiling, None);
    assert_eq!(catalog.last_ceiling(member), Some((id, 0.5)));
    send(&mut live, &mut catalog, [Event::Lost]);
    assert_eq!(game(&catalog).activity, Activity::Unknown);
    assert_eq!(catalog.last_live(member), Some(&last_gain));
    assert_eq!(catalog.last_ceiling(member), Some((id, 0.5)));
    let restored = Catalog::from_preferences(catalog.export_preferences().unwrap()).unwrap();
    assert_eq!(
        restored.last_ceiling(game(&restored).identities[0].id),
        None
    );
}

#[test]
fn late_identity_records_gain_and_ceiling_from_their_own_openings_and_receptions() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let (a, b) = (stream(1), stream(2));
    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(a),
            Event::Added(b),
            Event::Ready,
            mixing(a, Some(0.25), Some(10.0)),
            identify(b, Some(GAME)),
            mixing(b, Some(0.5), Some(2.0)),
            mixing(a, None, Some(1.5)),
            mixing(a, None, Some(1.0)),
            Event::Props(a, Levels::default()),
        ],
    );
    let a_id = live.playback_id(a).unwrap();
    let b_id = live.playback_id(b).unwrap();
    assert_eq!(catalog.last_ceiling(member), Some((b_id, 2.0)));
    send(
        &mut live,
        &mut catalog,
        [Event::Removed(b), identify(a, Some(GAME))],
    );
    assert_eq!(catalog.last_ceiling(member), Some((a_id, 1.0)));
    let latest = catalog.last_live(member).unwrap();
    assert_eq!(
        (latest.id, latest.gain, latest.ceiling),
        (b_id, Some(0.5), Some(2.0))
    );
    assert_eq!(active(&catalog)[0].gain, None);
    assert_eq!(active(&catalog)[0].ceiling, None);

    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(b),
            mixing(b, Some(0.125), Some(0.5)),
            mixing(a, None, Some(0.0)),
            mixing(b, Some(0.75), None),
            identify(b, Some(GAME)),
        ],
    );
    let new_id = live.playback_id(b).unwrap();
    assert_ne!(b_id, new_id);
    assert_eq!(catalog.last_ceiling(member), Some((a_id, 0.0)));
    let latest = catalog.last_live(member).unwrap();
    assert_eq!(
        (latest.id, latest.gain, latest.ceiling),
        (new_id, Some(0.75), None)
    );
    send(&mut live, &mut catalog, [mixing(b, None, Some(0.5))]);
    assert_eq!(catalog.last_ceiling(member), Some((new_id, 0.5)));
}

#[test]
fn delayed_attribution_preserves_both_readings_without_combining_their_fields() {
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let s = stream(1);
    send(
        &mut live,
        &mut catalog,
        [
            Event::Ready,
            Event::Added(s),
            mixing(s, Some(0.5), Some(10.0)),
            mixing(s, None, Some(0.5)),
            Event::State(s, NodeState::Idle),
            identify(s, Some(GAME)),
        ],
    );
    let current = &active(&catalog)[0];
    assert_eq!((current.gain, current.ceiling), (None, Some(0.5)));
    let reading = catalog.last_live(member).unwrap();
    assert_eq!((reading.gain, reading.ceiling), (Some(0.5), Some(10.0)));
    assert_eq!(catalog.last_ceiling(member), Some((current.id, 0.5)));

    let other = stream(2);
    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(other),
            mixing(other, None, Some(2.0)),
            gain(other, 0.0),
            identify(other, Some(GAME)),
        ],
    );
    let other_id = live.playback_id(other).unwrap();
    assert_eq!(catalog.last_ceiling(member), Some((other_id, 2.0)));
    let latest = catalog.last_live(member).unwrap();
    assert_eq!(
        (latest.id, latest.gain, latest.ceiling),
        (other_id, Some(0.0), None)
    );
}

#[test]
fn graph_projection_excludes_reserved_players_and_does_not_republish_playbacks() {
    use volume_scout_observer::{
        Coverage, Direction, Endpoint, GraphEvent as G, GraphId, Link, LinkState, Node, NodeKind,
        Port,
    };
    let mut catalog = skyrim();
    let member = game(&catalog).identities[0].id;
    let mut live = LivePlaybacks::new(&mut catalog, FIRST);
    let (a, b) = (stream(1), stream(2));
    send(
        &mut live,
        &mut catalog,
        [
            Event::Added(a),
            Event::Added(b),
            Event::Ready,
            identify(a, Some(GAME)),
            mixing(a, Some(0.5), Some(10.0)),
        ],
    );
    let player = live.playback_id(a).unwrap();
    let technical = live.playback_id(b).unwrap();
    let raw = live.engine().opening(b).unwrap().id;
    let id = |serial| GraphId {
        epoch: FIRST,
        serial: Serial(serial),
        generation: 1,
    };
    let node = |stream: StreamId| {
        G::Node(Node {
            id: id(stream.serial.0),
            stream: Some(stream),
            kind: NodeKind::Playback,
            name: None,
        })
    };
    let port = |n, parent, direction| {
        G::Port(Port {
            id: id(n),
            node: id(parent),
            direction,
            channel: None,
        })
    };
    let link = |n, source, output, target, input| {
        G::Link(Link {
            id: id(n),
            output: Endpoint {
                node: id(source),
                port: id(output),
            },
            input: Endpoint {
                node: id(target),
                port: id(input),
            },
        })
    };
    let history = catalog.history().to_vec();
    let preferences = catalog.export_preferences().unwrap();
    let sample = catalog.playback(player).unwrap().clone();
    for event in [
        node(a),
        node(b),
        port(10, 1, Direction::Output),
        port(20, 2, Direction::Input),
        port(21, 2, Direction::Output),
        port(30, 3, Direction::Input),
        G::Node(Node {
            id: id(3),
            kind: NodeKind::Sink,
            name: Some("Speaker".into()),
            stream: None,
        }),
        link(101, 1, 10, 2, 20),
        link(102, 2, 21, 3, 30),
        link(103, 1, 10, 3, 30),
        G::Ready,
    ] {
        let input = audio_engine::Event::Graph(event);
        let transition = live
            .apply(&mut catalog, FIRST, &Event::from(input.clone()))
            .unwrap();
        assert_eq!(transition.event, input);
        assert_eq!(transition.opening, None);
    }
    assert_eq!(live.connections(player).unwrap().destinations.len(), 2);
    assert_eq!(live.connections(technical).unwrap().destinations.len(), 1);
    let internal = Identity::new(None, Some("Player"), None, None).reserved_player();
    live.audio_event(&mut catalog, FIRST, &Event::Identified(b, internal));
    assert_eq!(live.connections(technical), None);
    assert_eq!(
        live.engine().connections(raw).unwrap().destinations.len(),
        1
    );
    let filtered = live.connections(player).unwrap();
    assert_eq!(filtered.coverage, Coverage::Partial);
    assert_eq!(filtered.destinations.len(), 1);
    assert_eq!(filtered.destinations[0].node.id, id(3));
    send(
        &mut live,
        &mut catalog,
        [
            Event::Graph(G::Removed(id(101))),
            Event::Graph(G::State(id(103), LinkState::Active)),
        ],
    );
    let visible = live.connections(player).unwrap();
    assert_eq!(visible.coverage, Coverage::Ready);
    assert_eq!(visible.destinations[0].links[0].state, LinkState::Active);
    assert_eq!(catalog.playback(player), Some(&sample));
    assert_eq!(catalog.last_live(member), Some(&sample));
    assert_eq!(catalog.last_ceiling(member), Some((player, 10.0)));
    assert_eq!(catalog.history(), history);
    assert_eq!(catalog.export_preferences().unwrap(), preferences);
    // Clear the product projection independently. A graph event must not
    // reconstruct it, even when the engine still sees this opening.
    catalog.replace_playbacks(None).unwrap();
    live.audio_event(&mut catalog, FIRST, &Event::Graph(G::Gap));
    assert_eq!(game(&catalog).activity, Activity::Unknown);
    assert!(!live.disconnected());
    assert_eq!(live.connections(player).unwrap().coverage, Coverage::Lost);
    live.audio_event(&mut catalog, FIRST, &Event::Removed(a));
    assert_eq!(live.connections(player), None);
}
