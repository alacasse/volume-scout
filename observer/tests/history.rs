use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use volume_scout_core::{
    Activity, AppIdScope, ApplicationPreference, AudioProperties, Catalog, CatalogEntry, Criteria,
    HistoryEntry, HistoryKey, Inheritance, MemberPreference, Playback, PlaybackId, Preferences,
    Protection,
};
use volume_scout_observer::load_history;

const SHARED: AppIdScope = AppIdScope::SharedOrUnknown;
const GAME: AudioProperties<'static> = AudioProperties {
    app_id: Some("shared.game"),
    name: Some("Skyrim"),
    binary: Some("SkyrimSE.exe"),
};

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "volume-scout-history-api-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> PathBuf {
        self.0.join("history.json")
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn preferences() -> Preferences {
    Preferences {
        suspended: true,
        applications: vec![ApplicationPreference {
            key: "skyrim".into(),
            label: None,
            favorite: true,
            protection: Protection {
                enabled: true,
                custom_gain: Some(0.8),
            },
            members: [
                (GAME, Inheritance::Inherit),
                (
                    AudioProperties {
                        binary: Some("Launcher.exe"),
                        ..GAME
                    },
                    Inheritance::Exclude,
                ),
            ]
            .into_iter()
            .map(|(properties, inheritance)| MemberPreference {
                label: "Skyrim".into(),
                criteria: Criteria::suggest(properties, SHARED).unwrap(),
                inheritance,
            })
            .collect(),
        }],
    }
}

#[test]
fn history_load_preserves_choices_and_keeps_ambiguous_records_separate() {
    let temporary = Temporary::new();
    let path = temporary.file();
    let source = r#"{"known":{"application.id:shared.game":{"title":"Past game or launcher","volume":0.25,"mute":true},"application.name:Skyrim":{"title":"Past homonym","volume":0.4,"mute":false}},"forgotten":[]}"#;
    fs::write(&path, source).unwrap();
    let prefs = preferences();
    let mut catalog = Catalog::from_preferences(prefs.clone()).unwrap();
    let game = catalog.recognize(GAME).attributed_identity().unwrap();
    let twin = catalog
        .discover(
            "Skyrim",
            AudioProperties {
                binary: Some("Other.exe"),
                ..GAME
            },
            SHARED,
        )
        .unwrap();
    assert_ne!(game, twin);
    let before = catalog
        .applications()
        .map(|a| (a.id, a.membership))
        .collect::<Vec<_>>();
    load_history(&path, &mut catalog).unwrap();
    assert_eq!(
        catalog
            .applications()
            .map(|a| (a.id, a.membership))
            .collect::<Vec<_>>(),
        before
    );
    assert_eq!(catalog.applications().count(), 2);
    assert!(
        catalog
            .applications()
            .all(|a| a.activity == Activity::Unknown)
    );
    assert_eq!(catalog.unattributed(), None);
    assert_eq!(catalog.targets().count(), 0);
    assert_eq!(catalog.export_preferences().unwrap(), prefs);
    assert_eq!(catalog.history().len(), 2);
    assert_eq!(catalog.history()[0].title, "Past game or launcher");
    assert_eq!(catalog.history()[0].gain, Some(0.25));
    assert_eq!(catalog.history()[0].mute, Some(true));
    assert_eq!(
        &catalog.entries()[2..],
        &[
            CatalogEntry::HistoryOnly(&catalog.history()[0]),
            CatalogEntry::HistoryOnly(&catalog.history()[1]),
        ]
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    catalog.set_suspended(false);
    assert_eq!(catalog.targets().collect::<Vec<_>>(), [(game, 0.8)]);
}

#[test]
fn history_load_preserves_order_hidden_keys_unknown_mute_and_unbounded_gain() {
    let temporary = Temporary::new();
    let path = temporary.file();
    let source = r#"{"extra":{"keep":true},"known":{"application.name:Z":{"title":"Été","volume":1.75,"mute":null,"extra":[1,2]},"application.name:hidden":{"title":"Hidden","volume":0.2,"mute":false},"application.id:A":{"title":"Last","volume":0.6,"mute":false}},"forgotten":["application.name:hidden"]}"#;
    fs::write(&path, source).unwrap();
    let mut catalog = Catalog::new([]).unwrap();
    load_history(&path, &mut catalog).unwrap();
    assert_eq!(
        catalog.history(),
        [
            HistoryEntry {
                key: HistoryKey::AppName("Z".into()),
                title: "Été".into(),
                gain: Some(1.75),
                mute: None,
            },
            HistoryEntry {
                key: HistoryKey::AppId("A".into(), SHARED),
                title: "Last".into(),
                gain: Some(0.6),
                mute: Some(false),
            },
        ]
    );
    assert_eq!(catalog.applications().count(), 0);
    assert_eq!(
        catalog.export_preferences().unwrap(),
        Preferences::default()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
}

#[test]
fn history_load_never_attests_a_unique_application_id_and_absent_means_empty() {
    let temporary = Temporary::new();
    let path = temporary.file();
    fs::write(&path, r#"{"known":{"application.id:radio":{"title":"Radio","volume":0.7,"mute":false}},"forgotten":[]}"#).unwrap();
    let mut catalog = Catalog::new([]).unwrap();
    let properties = AudioProperties {
        app_id: Some("radio"),
        ..Default::default()
    };
    let id = catalog
        .discover("Radio", properties, AppIdScope::Distinct)
        .unwrap();
    let playback = Playback {
        id: PlaybackId(1),
        identity: Some(id),
        gain: Some(0.35),
        ceiling: None,
        mute: Some(true),
        channels: Some(vec![0.5, 0.6]),
        scope: None,
    };
    catalog
        .replace_playbacks(Some(vec![playback.clone()]))
        .unwrap();
    load_history(&path, &mut catalog).unwrap();
    assert_eq!(
        catalog.applications().next().unwrap().activity,
        Activity::Active(std::slice::from_ref(&playback))
    );
    assert_eq!(
        catalog.history()[0].key,
        HistoryKey::AppId("radio".into(), SHARED)
    );
    assert_eq!(
        catalog.entries()[1],
        CatalogEntry::HistoryOnly(&catalog.history()[0])
    );
    fs::remove_file(&path).unwrap();
    load_history(&path, &mut catalog).unwrap();
    assert!(catalog.history().is_empty());
    assert_eq!(
        catalog.applications().next().unwrap().activity,
        Activity::Active(&[playback])
    );
    assert_eq!(
        catalog.recognize(properties).attributed_identity(),
        Some(id)
    );
    assert!(!path.exists());
}

#[test]
fn history_load_rejects_incomplete_or_invalid_files_without_partial_replacement() {
    let temporary = Temporary::new();
    let path = temporary.file();
    let mut catalog = Catalog::from_preferences(preferences()).unwrap();
    let previous = [HistoryEntry {
        key: HistoryKey::AppName("previous".into()),
        title: "Previous".into(),
        gain: None,
        mute: None,
    }];
    catalog.replace_history(&previous).unwrap();
    let prefs = catalog.export_preferences().unwrap();
    let invalid = [
        "{",
        r#"{"known":{}}"#,
        r#"{"known":{},"forgotten":[],"extra":{"a":1,"a":2}}"#,
        r#"{"known":{"application.name:A":{"title":"A","volume":-1,"mute":null}},"forgotten":["application.name:A"]}"#,
        r#"{"known":{},"forgotten":[],"version":1}"#,
        r#"{"known":{"application.name:new":{"title":"New","volume":0.5,"mute":false},"application.name:bad":{"title":"Bad","volume":null,"mute":null}},"forgotten":[]}"#,
        r#"{"known":{"application.name:bad":{"title":"Bad","mute":false}},"forgotten":[]}"#,
        r#"{"known":{"application.name:bad":{"title":"Bad","volume":"0.5","mute":false}},"forgotten":[]}"#,
        r#"{"known":{"application.name:bad":{"title":"Bad","volume":0.5}},"forgotten":[]}"#,
        r#"{"known":{"media.role:Notification":{"title":"Alert","volume":0.5,"mute":false}},"forgotten":[]}"#,
        r#"{"known":{"media.role:Music":{"title":"Music","volume":0.5,"mute":false}},"forgotten":[]}"#,
        r#"{"known":{"node.name:X":{"title":"X","volume":0.5,"mute":false}},"forgotten":[]}"#,
        r#"{"known":{"media.name:X":{"title":"X","volume":0.5,"mute":false}},"forgotten":["media.name:X"]}"#,
        r#"{"known":{"application.name:A":{"title":"A","volume":0.5,"mute":false},"application.name:A":{"title":"B","volume":0.8,"mute":true}},"forgotten":[]}"#,
        r#"{"known":{},"forgotten":["application.name:A","application.name:A"]}"#,
        r#"{"known":{"application.name:A":{"title":"A","volume":0.5,"mute":"no"}},"forgotten":[]}"#,
    ];
    for source in invalid {
        fs::write(&path, source).unwrap();
        assert!(load_history(&path, &mut catalog).is_err(), "{source}");
        assert_eq!(catalog.history(), previous, "{source}");
        assert_eq!(catalog.export_preferences().unwrap(), prefs);
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }
    // A valid document with excess padding must still fail the byte limit.
    let mut large = br#"{"known":{},"forgotten":[]}"#.to_vec();
    large.resize(1024 * 1024 + 1, b' ');
    fs::write(&path, &large).unwrap();
    assert!(load_history(&path, &mut catalog).is_err());
    assert_eq!(catalog.history(), previous);
    fs::write(&path, r#"{"known":{},"forgotten":[]}"#).unwrap();
    let link = temporary.0.join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(load_history(&link, &mut catalog).is_err());
    assert_eq!(catalog.history(), previous);
    assert!(load_history(&temporary.0, &mut catalog).is_err());
    assert_eq!(catalog.history(), previous);
}
