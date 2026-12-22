use volume_scout_core::{
    Activity, Application, Catalog, IdentityId, Inheritance, Playback, ProfileScan, ProfileStatus,
};
use volume_scout_observer::{
    Epoch, Event, Identity, Levels, LivePlaybacks, Serial, StreamId, load_catalog,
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
    let mut catalog = start(include_str!("../../docs/config.example.toml"));
    catalog.set_suspended(false);
    catalog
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
    assert!(catalog.targets().any(|pair| pair == (member, 0.8)));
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
fn launcher_and_namesake_never_inherit_the_game_measurement_or_request() {
    let mut catalog = skyrim();
    let choices = catalog.export_preferences().unwrap();
    let app = game(&catalog);
    let (game_id, launcher) = (app.identities[0].id, app.identities[1].id);
    assert_eq!(app.identities[1].inheritance, Inheritance::Exclude);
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
    assert!(
        !catalog
            .targets()
            .any(|(id, _)| id == launcher || id == other)
    );
    assert_eq!(catalog.export_preferences().unwrap(), choices);
}

#[test]
fn partial_and_ambiguous_evidence_cannot_bypass_an_excluded_sibling() {
    let mut catalog = start(
        r#"
version = 1
[applications.skyrim]
protected = true
[[applications.skyrim.identities]]
app_id = "shared"
[[applications.skyrim.identities]]
binary = "SkyrimSELauncher.exe"
excluded = true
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
    send(
        &mut live,
        &mut catalog,
        [Event::Gap, Event::Removed(s), Event::Ready],
    );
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
