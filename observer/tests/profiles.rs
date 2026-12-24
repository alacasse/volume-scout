use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use volume_scout_core::{Activity, Catalog, Inheritance, ProfileKey, ProfileScope, ProfileStatus};
use volume_scout_observer::{
    Epoch, Event, Identity, Levels, LivePlaybacks, ProfileProblem, ProfileReport, Serial, Startup,
    StreamId, load_catalog, load_history, load_profiles,
};

const GAME: &str = r#"
version = 1
[applications.skyrim]
favorite = true
protected = true
gain = 0.8
identities = [
    { app_id = "shared.game", binary = "SkyrimSE.exe" },
    { app_id = "shared.game", binary = "Launcher.exe", excluded = true },
]
"#;
const SAVED: &str = r#"Output/Audio:application.id:shared.game={"volume":0.25}"#;
const EMPTY: &str = r#"{"known":{},"forgotten":[]}"#;

struct Files(PathBuf);
impl Files {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "volume-scout-profiles-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn start(&self, history: Option<&str>) -> Startup {
        let config = self.0.join("preferences");
        let json = self.0.join("history");
        fs::write(&config, GAME).unwrap();
        if let Some(text) = history {
            fs::write(&json, text).unwrap();
        }
        let startup = load_catalog(&config, &json);
        assert_eq!(fs::read_to_string(&json).ok().as_deref(), history);
        startup
    }

    fn scan(&self, catalog: &mut Catalog, contents: &str) -> ProfileReport {
        let path = self.0.join("profiles");
        fs::write(&path, contents).unwrap();
        let before = fs::metadata(&path).unwrap();
        let report = load_profiles(&path, catalog).unwrap();
        let after = fs::metadata(&path).unwrap();
        assert_eq!(before.ino(), after.ino());
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
        report
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn identify(stream: StreamId, binary: &str) -> Event {
    Event::Identified(
        stream,
        Identity::new(Some("shared.game"), Some("Skyrim"), Some(binary), None),
    )
}

fn measure(stream: StreamId, gain: f64) -> Event {
    Event::Props(
        stream,
        Levels {
            gain: Some(gain),
            mute: Some(stream.serial == Serial(2)),
            channels: Some(vec![0.25, 0.75]),
            ..Default::default()
        },
    )
}

fn send(
    live: &mut LivePlaybacks,
    catalog: &mut Catalog,
    epoch: Epoch,
    events: impl IntoIterator<Item = Event>,
) {
    for event in events {
        live.audio_event(catalog, epoch, &event);
    }
}

#[test]
fn skyrim_profiles_change_independently_of_two_playbacks_history_and_preferences() {
    let files = Files::new();
    let startup = files.start(Some(r#"{"known":{"application.id:shared.game":{"title":"Skyrim","volume":0.4,"mute":true}},"forgotten":[]}"#));
    startup.history.unwrap();
    let prefs = startup.config.unwrap();
    let mut catalog = startup.catalog;
    let app = catalog.applications().next().unwrap();
    let game = app.identities[0].id;
    let launcher = app.identities[1].id;
    let epoch = Epoch(1);
    let a = StreamId {
        epoch,
        serial: Serial(1),
    };
    let b = StreamId {
        epoch,
        serial: Serial(2),
    };
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    send(
        &mut live,
        &mut catalog,
        epoch,
        [
            Event::Added(a),
            identify(a, "SkyrimSE.exe"),
            measure(a, 0.5),
            Event::Added(b),
            identify(b, "Launcher.exe"),
            measure(b, 0.125),
            Event::Ready,
        ],
    );
    let first = catalog.last_live(game).unwrap().clone();
    let second = catalog.last_live(launcher).unwrap().clone();
    assert_eq!((first.gain, second.gain), (Some(0.5), Some(0.125)));
    assert_ne!(first.id, second.id);
    let readings = [first.clone(), second.clone()];
    let history = catalog.history().to_vec();
    assert_eq!(history[0].gain, Some(0.4));
    for gain in [0.25, 1.0] {
        let report = files.scan(&mut catalog, &SAVED.replace("0.25", &gain.to_string()));
        assert!(!report.scan.incomplete);
        let (profile, owner) = catalog.profiles().next().unwrap();
        assert_eq!(
            (profile.gain, profile.mute, profile.scope, owner),
            (Some(gain), None, None, None)
        );
        // Graph visibility changes independently of the profile scan.
        live.audio_event(
            &mut catalog,
            epoch,
            &Event::Graph(volume_scout_observer::GraphEvent::Partial),
        );
        assert_eq!(catalog.profile_status(), ProfileStatus::Current);
        assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(gain));
        assert_eq!(catalog.applications().count(), 1);
        let app = catalog.applications().next().unwrap();
        assert!(app.favorite);
        assert_eq!(app.activity, Activity::Active(&readings));
        assert_eq!(catalog.last_live(game), Some(&first));
        assert_eq!(catalog.last_live(launcher), Some(&second));
        assert_eq!(app.identities[1].inheritance, Inheritance::Exclude);
        assert_eq!(catalog.targets().collect::<Vec<_>>(), [(game, 0.8)]);
        assert_eq!(catalog.history(), history);
        assert_eq!(&catalog.export_preferences().unwrap(), prefs.preferences());
    }

    fn activity(catalog: &Catalog) -> Activity<'_> {
        catalog.applications().next().unwrap().activity
    }
    live.audio_event(&mut catalog, epoch, &Event::Removed(a));
    assert_eq!(activity(&catalog), Activity::Active(&readings[1..]));
    live.audio_event(&mut catalog, epoch, &Event::Removed(b));
    assert_eq!(activity(&catalog), Activity::Inactive);
    assert_eq!(catalog.unattributed(), Some([].as_slice()));
    live.audio_event(&mut catalog, epoch, &Event::Lost);
    assert_eq!(activity(&catalog), Activity::Unknown);
    assert_eq!(catalog.unattributed(), None);
    let next = Epoch(2);
    live.reconnect(&mut catalog, next);
    assert!(
        files
            .scan(&mut catalog, &format!("{SAVED}\nOutput/Audio:broken"))
            .scan
            .incomplete
    );
    assert_eq!(activity(&catalog), Activity::Unknown);
    assert_eq!(catalog.profile_status(), ProfileStatus::Stale);
    assert_eq!(catalog.partial_profiles()[0].gain, Some(0.25));
    assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(1.0));
    assert_eq!(catalog.last_live(game), Some(&first));
    assert_eq!(catalog.last_live(launcher), Some(&second));
    live.audio_event(&mut catalog, next, &Event::Ready);
    assert_eq!(activity(&catalog), Activity::Inactive);
    let reopened = StreamId { epoch: next, ..a };
    send(
        &mut live,
        &mut catalog,
        next,
        [
            Event::Added(reopened),
            identify(reopened, "SkyrimSE.exe"),
            measure(reopened, 0.625),
        ],
    );
    let latest = catalog.last_live(game).unwrap();
    assert_ne!(latest.id, first.id);
    assert_eq!(latest.gain, Some(0.625));
    assert_eq!(
        activity(&catalog),
        Activity::Active(std::slice::from_ref(latest))
    );
    assert_eq!(catalog.last_live(launcher), Some(&second));
    assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(1.0));
    assert_eq!(catalog.profile_status(), ProfileStatus::Stale);
    assert_eq!(catalog.history(), history);
    assert_eq!(catalog.targets().collect::<Vec<_>>(), [(game, 0.8)]);
    assert_eq!(&catalog.export_preferences().unwrap(), prefs.preferences());
}

#[test]
fn startup_masks_are_typed_and_survive_disk_changes_and_history_only_loads() {
    let files = Files::new();
    let startup = files.start(Some(
        r#"{"known":{
        "application.id:shared.game":{"title":"Hidden","volume":0.4,"mute":false},
        "application.name:Visible":{"title":"Visible","volume":0.5,"mute":null}
    },"forgotten":["application.id:shared.game", "application.name:Hidden"]}"#,
    ));
    startup.history.unwrap();
    let mut catalog = startup.catalog;
    assert_eq!(catalog.history().len(), 1);
    assert_eq!(catalog.history()[0].title, "Visible");
    assert_eq!(catalog.profile_masks().unwrap().len(), 2);
    let contents = format!(
        "{SAVED}\nOutput/Audio:application.name:shared.game={{\"volume\":1}}\nOutput/Audio:application.name:Hidden={{\"volume\":1}}"
    );
    fs::write(files.0.join("history"), EMPTY).unwrap();
    for _ in 0..2 {
        assert_eq!(files.scan(&mut catalog, &contents).scan.entries.len(), 3);
        assert_eq!(catalog.profiles().count(), 1);
        assert_eq!(
            catalog.profiles().next().unwrap().0.key,
            ProfileKey::AppName("shared.game".into())
        );
        load_history(&files.0.join("history"), &mut catalog).unwrap();
    }
    assert!(catalog.applications().next().unwrap().favorite);
}

#[test]
fn unreadable_history_suppresses_profiles_but_not_favorites_or_live_activity() {
    let files = Files::new();
    let startup = files.start(Some(r#"{"known":{},"forgotten":[false]}"#));
    assert!(startup.history.is_err());
    let mut catalog = startup.catalog;
    assert!(catalog.profile_masks().is_none());
    let epoch = Epoch(1);
    let stream = StreamId {
        epoch,
        serial: Serial(1),
    };
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    send(
        &mut live,
        &mut catalog,
        epoch,
        [
            Event::Ready,
            Event::Added(stream),
            identify(stream, "SkyrimSE.exe"),
        ],
    );
    assert!(catalog.profile_masks().is_none());
    assert!(!files.scan(&mut catalog, SAVED).scan.incomplete);
    assert_eq!(catalog.profiles().count(), 0);
    let app = catalog.applications().next().unwrap();
    assert!(app.favorite);
    assert!(
        matches!(app.activity, Activity::Active([p]) if p.identity == Some(app.identities[0].id))
    );
}

#[test]
fn missing_and_empty_history_allow_ordered_profiles_with_optional_levels() {
    for history in [None, Some(EMPTY)] {
        let files = Files::new();
        let mut catalog = files.start(history).catalog;
        assert!(catalog.profile_masks().unwrap().is_empty());
        let report = files.scan(
            &mut catalog,
            r#"[stream-properties]
Output/Audio:application.name:Player={"mute":true}
Output/Audio:media.role:Notification={"channelVolumes":[0.2,1.5]}
Output/Audio:application.id:Player={"volume":1.25,"extra":{"custom":42}}"#,
        );
        assert!(report.problems.is_empty());
        assert!(!report.scan.incomplete);
        let profiles = catalog
            .profiles()
            .map(|(p, owner)| {
                assert!(owner.is_none());
                p
            })
            .collect::<Vec<_>>();
        assert_eq!(profiles.len(), 3);
        assert_eq!(profiles[0].key, ProfileKey::AppName("Player".into()));
        assert_eq!((profiles[0].gain, profiles[0].mute), (None, Some(true)));
        assert_eq!(profiles[1].key, ProfileKey::SharedNotification);
        assert_eq!(profiles[1].scope, Some(ProfileScope::Shared));
        assert_eq!(profiles[1].channels.as_deref(), Some([0.2, 1.5].as_slice()));
        assert_eq!(profiles[2].key, ProfileKey::AppId("Player".into()));
        assert_eq!((profiles[2].gain, profiles[2].mute), (Some(1.25), None));
        assert!(
            report.scan.entries[2]
                .raw
                .contains(r#""extra":{"custom":42}"#)
        );
    }
}

#[test]
fn partial_diagnostics_keep_decoded_duplicates_without_promoting_any_line() {
    let files = Files::new();
    let mut catalog = Catalog::new([]).unwrap();
    let invalid = r#"Output/Audio:application.name:My\sApp={"volume":1,"custom":true}
Output/Audio:application.name:My App={"volume":0.2}
Output/Audio:application.id:A={"volume":null,"mute":false}
Output/Audio:application.id:B={"volume":1,"volume":2}
Output/Audio:application.id:C={"channelMap":["FL"],"channelVolumes":[1,0.2]}"#;
    for status in [ProfileStatus::Unknown, ProfileStatus::Stale] {
        let report = files.scan(&mut catalog, invalid);
        assert!(report.scan.incomplete);
        assert_eq!(
            report.problems,
            [
                (2, ProfileProblem::DuplicateKey),
                (3, ProfileProblem::InvalidLevels),
                (4, ProfileProblem::InvalidJson),
                (5, ProfileProblem::ChannelLayout)
            ]
        );
        assert_eq!(report.scan.entries[0].raw, invalid.lines().next().unwrap());
        let partial = catalog.partial_profiles();
        assert_eq!(partial.len(), 4);
        assert_eq!(partial[0].key, partial[1].key);
        assert_eq!((partial[0].gain, partial[1].gain), (Some(1.0), Some(0.2)));
        assert_eq!((partial[2].gain, partial[2].mute), (None, Some(false)));
        assert_eq!(catalog.profile_status(), status);
        let expected = if status == ProfileStatus::Unknown {
            vec![]
        } else {
            vec![Some(0.25)]
        };
        assert_eq!(
            catalog.profiles().map(|(p, _)| p.gain).collect::<Vec<_>>(),
            expected
        );
        assert!(!files.scan(&mut catalog, SAVED).scan.incomplete);
        assert!(catalog.partial_profiles().is_empty());
    }
}

#[test]
fn read_errors_and_limits_keep_last_complete_until_empty_or_missing_file() {
    let files = Files::new();
    let mut catalog = Catalog::new([]).unwrap();
    assert_eq!(
        load_profiles(&files.0, &mut catalog).err().unwrap().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert_eq!(catalog.profile_status(), ProfileStatus::Unknown);
    assert!(!files.scan(&mut catalog, SAVED).scan.incomplete);
    let too_many = (0..257)
        .map(|i| format!("Output/Audio:application.id:{i}={{\"volume\":1}}\n"))
        .collect::<String>();
    let report = files.scan(&mut catalog, &too_many);
    assert_eq!(report.problems, [(257, ProfileProblem::TooManyEntries)]);
    assert_eq!(catalog.partial_profiles().len(), 256);
    fs::write(files.0.join("large"), vec![0; 1024 * 1024 + 1]).unwrap();
    assert_eq!(
        load_profiles(&files.0.join("large"), &mut catalog)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::FileTooLarge
    );
    assert_eq!(catalog.profile_status(), ProfileStatus::Stale);
    assert!(catalog.partial_profiles().is_empty());
    assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(0.25));
    assert!(
        !files
            .scan(&mut catalog, "[stream-properties]\n")
            .scan
            .incomplete
    );
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
    assert_eq!(catalog.profiles().count(), 0);
    assert!(!files.scan(&mut catalog, SAVED).scan.incomplete);
    let missing = files.0.join("missing");
    assert!(
        !load_profiles(&missing, &mut catalog)
            .unwrap()
            .scan
            .incomplete
    );
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
    assert_eq!(catalog.profiles().count(), 0);
    assert!(!missing.exists());
}

#[test]
fn only_an_open_current_stream_unmasks_its_exact_application_key() {
    let files = Files::new();
    let history = r#"{"known":{},"forgotten":["application.id:shared.game","application.name:shared.game","application.name:Skyrim","media.role:Notification"]}"#;
    let mut catalog = files.start(Some(history)).catalog;
    let prefs = catalog.export_preferences().unwrap();
    let epoch = Epoch(2);
    let stream = StreamId {
        epoch,
        serial: Serial(1),
    };
    let stale = StreamId {
        epoch: Epoch(1),
        ..stream
    };
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    let contents = format!(
        "{SAVED}\nOutput/Audio:application.name:shared.game={{\"volume\":1}}\nOutput/Audio:media.role:Notification={{\"volume\":0.5}}"
    );
    assert!(!files.scan(&mut catalog, &contents).scan.incomplete);
    let masks = catalog.profile_masks().unwrap().clone();
    send(
        &mut live,
        &mut catalog,
        epoch,
        [
            Event::Ready,
            identify(stream, "SkyrimSE.exe"),
            Event::Added(stale),
            identify(stale, "SkyrimSE.exe"),
            Event::Added(stream),
            measure(stream, 0.4),
            Event::Identified(
                stream,
                Identity::new(None, None, None, Some("Notification")),
            ),
            Event::Removed(stream),
            identify(stream, "SkyrimSE.exe"),
        ],
    );
    let other = StreamId {
        epoch,
        serial: Serial(2),
    };
    live.audio_event(&mut catalog, epoch, &Event::Added(other));
    live.audio_event(&mut catalog, Epoch(1), &identify(other, "SkyrimSE.exe"));
    assert_eq!(catalog.profile_masks(), Some(&masks));
    assert_eq!(catalog.profiles().count(), 0);
    // The shared ID cannot distinguish the two members. The application key
    // still exists independently of the notification scope or a gain reading.
    live.audio_event(
        &mut catalog,
        epoch,
        &Event::Identified(
            other,
            Identity::new(
                Some("shared.game"),
                Some("Skyrim"),
                None,
                Some("Notification"),
            ),
        ),
    );
    let mut expected = masks;
    let key = ProfileKey::AppId("shared.game".into());
    assert!(expected.remove(&key));
    assert_eq!(catalog.profile_masks(), Some(&expected));
    assert_eq!(
        catalog
            .profiles()
            .map(|(p, owner)| (&p.key, owner))
            .collect::<Vec<_>>(),
        [(&key, None)]
    );
    assert!(matches!(catalog.unattributed(), Some([p]) if p.identity.is_none()));
    assert!(catalog.history().is_empty());
    assert_eq!(catalog.export_preferences().unwrap(), prefs);
    assert_eq!(
        fs::read_to_string(files.0.join("history")).unwrap(),
        history
    );
}

#[test]
fn live_display_key_wins_over_restoration_scope_and_name_only_needs_no_member() {
    let files = Files::new();
    let mut catalog = files.start(Some(r#"{"known":{},"forgotten":["application.id:local.codex.playback","application.id:browser","application.name:Chromium"]}"#)).catalog;
    let epoch = Epoch(1);
    let stream = StreamId {
        epoch,
        serial: Serial(1),
    };
    let other = StreamId {
        epoch,
        serial: Serial(2),
    };
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    send(
        &mut live,
        &mut catalog,
        epoch,
        [
            Event::Ready,
            Event::Added(stream),
            Event::Identified(
                stream,
                Identity::new(Some("browser"), Some("Chromium"), Some("ChatGPT"), None),
            ),
        ],
    );
    let raw = ProfileKey::AppId("browser".into());
    let name = ProfileKey::AppName("Chromium".into());
    let masks = catalog.profile_masks().unwrap();
    assert_eq!(masks.len(), 2);
    assert!(masks.contains(&raw) && masks.contains(&name));
    send(
        &mut live,
        &mut catalog,
        epoch,
        [
            Event::Added(other),
            Event::Identified(other, Identity::new(None, Some("Chromium"), None, None)),
        ],
    );
    assert_eq!(
        catalog.profile_masks().unwrap().iter().collect::<Vec<_>>(),
        [&raw]
    );
    assert!(matches!(catalog.unattributed(), Some([p]) if p.identity.is_none()));
}

#[test]
fn one_opening_can_lift_two_exact_masks_as_evidence_arrives() {
    let epoch = Epoch(1);
    let stream = StreamId {
        epoch,
        serial: Serial(1),
    };
    let identify = |binary| {
        Event::Identified(
            stream,
            Identity::new(Some("browser"), Some("Chromium"), binary, None),
        )
    };
    for binary in ["ChatGPT", "ChatGPT (deleted)"] {
        let mut catalog = Catalog::new([]).unwrap();
        let browser = ProfileKey::AppId("browser".into());
        let historical = ProfileKey::AppId("local.codex.playback".into());
        let name = ProfileKey::AppName("Chromium".into());
        catalog.restrict_profiles(Some(vec![
            browser.clone(),
            historical.clone(),
            name.clone(),
        ]));
        let mut live = LivePlaybacks::new(&mut catalog, epoch);
        send(
            &mut live,
            &mut catalog,
            epoch,
            [Event::Ready, Event::Added(stream)],
        );
        let opening = live.playback_id(stream).unwrap();
        assert!(catalog.profile_masks().unwrap().contains(&browser));

        live.audio_event(&mut catalog, epoch, &identify(None));
        assert_eq!(
            catalog.profile_masks().unwrap(),
            &[historical, name.clone()].into()
        );
        assert_eq!(live.playback_id(stream), Some(opening));

        live.audio_event(&mut catalog, epoch, &identify(Some(binary)));
        assert_eq!(catalog.profile_masks().unwrap(), &[name].into());
        assert_eq!(live.playback_id(stream), Some(opening));
        let raw = live
            .engine()
            .opening(stream)
            .unwrap()
            .identity
            .as_ref()
            .unwrap();
        assert_eq!(raw.id.as_deref(), Some("browser"));
        assert_eq!(raw.binary.as_deref(), Some(binary));
    }
}

#[test]
fn non_application_profiles_keep_typed_masks_and_never_identify_senders() {
    let files = Files::new();
    let contents = r#"Output/Audio:media.name:shared.game={"volume":0}
Output/Audio:node.name:shared.game={"mute":true}
Output/Audio:media.role:Music={"volume":0.5}
Output/Audio:application.id:shared.game={"volume":1}"#;
    let mut catalog = files.start(None).catalog;
    let report = files.scan(&mut catalog, contents);
    assert_eq!(report.problems, []);
    assert_eq!(catalog.applications().count(), 1);
    assert!(catalog.history().is_empty());
    assert!(
        catalog
            .profiles()
            .all(|(p, owner)| p.scope.is_none() && owner.is_none())
    );
    assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(0.0));

    let startup = files.start(Some(r#"{"known":{},"forgotten":["media.name:shared.game","node.name:shared.game","media.role:Music"]}"#));
    startup.history.unwrap();
    let mut catalog = startup.catalog;
    assert!(!files.scan(&mut catalog, contents).scan.incomplete);
    for key in [
        ProfileKey::MediaName("shared.game".into()),
        ProfileKey::NodeName("shared.game".into()),
        ProfileKey::MediaRole("Music".into()),
    ] {
        catalog.unmask_live_application(&key);
        assert!(catalog.profile_masks().unwrap().contains(&key));
    }
    assert_eq!(
        catalog.profiles().map(|(p, _)| &p.key).collect::<Vec<_>>(),
        [&ProfileKey::AppId("shared.game".into())]
    );
    for mask in ["vendor.unknown:X", "media.name:", "node.name:"] {
        let startup = files.start(Some(&format!(r#"{{"known":{{}},"forgotten":["{mask}"]}}"#)));
        assert!(startup.history.is_err());
        assert!(startup.catalog.profile_masks().is_none());
    }
}

#[test]
fn unsupported_types_warn_only_for_well_formed_entries() {
    use ProfileProblem::*;
    let files = Files::new();
    let mut catalog = Catalog::new([]).unwrap();
    let future = r#"Output/Audio:vendor.future:A\sB={"volume":1}"#;
    let report = files.scan(&mut catalog, &format!("{future}\n{SAVED}"));
    assert_eq!(report.problems, [(1, UnsupportedType)]);
    assert!(UnsupportedType.is_warning());
    assert!(!report.scan.incomplete);
    assert_eq!(report.scan.entries.len(), 1);
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
    for (input, error) in [
        ("bad type:A={}", InvalidKey),
        ("vendor..future:A={}", InvalidKey),
        (":A={}", InvalidKey),
        ("media.name:={}", InvalidKey),
        ("vendor.future:={}", InvalidKey),
        ("vendor.future:Q={", InvalidJson),
        (r#"vendor.future:Q={"mute":null}"#, InvalidLevels),
        (r#"vendor.future:Q={"channelVolumes":[]}"#, ChannelLayout),
        ("vendor.future:A B={}", DuplicateKey),
    ] {
        let report = files.scan(&mut catalog, &format!("{future}\nOutput/Audio:{input}"));
        assert_eq!(report.problems, [(1, UnsupportedType), (2, error)]);
        assert!(report.scan.incomplete);
        assert_eq!(catalog.profile_status(), ProfileStatus::Stale);
        assert_eq!(catalog.profiles().next().unwrap().0.gain, Some(0.25));
    }
    let report = files.scan(&mut catalog, future);
    assert!(!report.scan.incomplete);
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
    assert_eq!(catalog.profiles().count(), 0);
}

#[test]
fn unsupported_types_count_toward_the_profile_limit() {
    let files = Files::new();
    let mut catalog = Catalog::new([]).unwrap();
    let mut input = (0..255)
        .map(|i| format!("Output/Audio:vendor.future:{i}={{}}\n"))
        .collect::<String>();
    input.push_str(SAVED);
    assert!(!files.scan(&mut catalog, &input).scan.incomplete);
    input.push_str("\nOutput/Audio:vendor.future:last={}");
    let report = files.scan(&mut catalog, &input);
    assert_eq!(
        report.problems.last(),
        Some(&(257, ProfileProblem::TooManyEntries))
    );
    assert_eq!(catalog.profile_status(), ProfileStatus::Stale);
}
