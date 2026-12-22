use std::{
    fs,
    os::unix::fs::MetadataExt,
    sync::atomic::{AtomicU64, Ordering},
};
use volume_scout_config::{Cause, LoadError};
use volume_scout_core::{
    Activity, AppIdScope, AudioProperties, CatalogEntry, Inheritance, Preferences,
};
use volume_scout_observer::{LoadHistoryError, Startup, load_catalog};

const GAME: &str = r#"
version = 1
[applications.skyrim]
favorite = true
protected = true
gain = 0.8

[[applications.skyrim.identities]]
app_id = "shared.game"
binary = "SkyrimSE.exe"

[[applications.skyrim.identities]]
app_id = "shared.game"
binary = "SkyrimSELauncher.exe"
excluded = true
"#;

const HISTORY: &str = r#"{
    "known": {"application.id:shared.game": {"title":"Game or launcher","volume":0.25,"mute":true}},
    "forgotten": []
}"#;

fn start(config: Option<&str>, history: Option<&str>) -> Startup {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "volume-scout-startup-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let toml = dir.join("choices.toml");
    let json = dir.join("observations.json");
    let files = [(&toml, config), (&json, history)];
    let before = files.map(|(path, input)| {
        input.map(|text| {
            fs::write(path, text).unwrap();
            fs::metadata(path).unwrap().ino()
        })
    });

    let startup = load_catalog(&toml, &json);
    for ((path, input), inode) in files.into_iter().zip(before) {
        if let Some(text) = input {
            assert_eq!(fs::read_to_string(path).unwrap(), text);
            assert_eq!(Some(fs::metadata(path).unwrap().ino()), inode);
            fs::remove_file(path).unwrap();
        }
    }
    fs::remove_dir(dir).unwrap(); // No missing file created or extra files left.
    assert_eq!(startup.catalog.unattributed(), None);
    startup
}

fn check_game(startup: &Startup) {
    let catalog = &startup.catalog;
    let config = startup.config.as_ref().unwrap();
    assert_eq!(&catalog.export_preferences().unwrap(), config.preferences());
    assert_eq!(catalog.applications().count(), 1);
    let game = catalog.applications().next().unwrap();
    assert_eq!(game.key, Some("skyrim"));
    assert!(game.favorite);
    assert_eq!(game.activity, Activity::Unknown);
    assert_eq!(game.identities[1].inheritance, Inheritance::Exclude);
    assert_eq!(
        catalog.targets().collect::<Vec<_>>(),
        [(game.identities[0].id, 0.8)]
    );
}

#[test]
fn startup_restores_choices_and_keeps_ambiguous_history_separate() {
    let startup = start(Some(GAME), Some(HISTORY));
    check_game(&startup);
    startup.history.unwrap();
    let catalog = startup.catalog;
    let history = catalog.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].gain, Some(0.25));
    assert_eq!(history[0].mute, Some(true));
    assert_eq!(catalog.entries()[1], CatalogEntry::HistoryOnly(&history[0]));
}

#[test]
fn startup_keeps_preferences_when_history_fails() {
    let startup = start(Some(GAME), Some("{"));
    check_game(&startup);
    assert_eq!(startup.history, Err(LoadHistoryError::IncompleteHistory));
    assert!(startup.catalog.history().is_empty());
}

#[test]
fn startup_blocks_managed_corrections_but_keeps_history_and_discovery() {
    let invalid = format!(
        "{GAME}\n[applications.other]\nfavorite = 1\ntypo = true\nidentities = [{{ binary = 'Other.exe' }}]"
    );
    let mut startup = start(Some(&invalid), Some(HISTORY));
    let LoadError::BlockManagedCorrections(errors) = startup.config.unwrap_err();
    assert_eq!(errors.len(), 2);
    assert!(
        errors
            .iter()
            .any(|e| e.property == "applications.other.typo" && e.cause == Cause::UnknownKey)
    );
    assert!(
        errors
            .iter()
            .any(|e| e.property == "applications.other.favorite")
    );
    startup.history.unwrap();
    let catalog = &mut startup.catalog;
    assert_eq!(catalog.applications().count(), 0);
    assert!(!catalog.suspended());
    assert_eq!(catalog.targets().count(), 0);
    assert_eq!(catalog.history()[0].title, "Game or launcher");
    catalog
        .discover(
            "New game",
            AudioProperties {
                binary: Some("New.exe"),
                ..Default::default()
            },
            AppIdScope::SharedOrUnknown,
        )
        .unwrap();
    assert_eq!(
        catalog.applications().next().unwrap().activity,
        Activity::Unknown
    );
}

#[test]
fn startup_reports_both_invalid_files() {
    let startup = start(Some("["), Some("{"));
    let LoadError::BlockManagedCorrections(errors) = startup.config.unwrap_err();
    assert!(matches!(errors[0].cause, Cause::Syntax(_)));
    assert_eq!(startup.history, Err(LoadHistoryError::IncompleteHistory));
    assert!(startup.catalog.entries().is_empty());
    assert!(!startup.catalog.suspended());
}

#[test]
fn startup_defaults_missing_files_independently_without_creating_them() {
    for history in [None, Some(HISTORY)] {
        let startup = start(None, history);
        assert_eq!(
            startup.config.unwrap().preferences(),
            &Preferences::default()
        );
        assert_eq!(
            startup.catalog.export_preferences().unwrap(),
            Preferences::default()
        );
        startup.history.unwrap();
        assert_eq!(
            startup.catalog.history().len(),
            usize::from(history.is_some())
        );
    }
    let startup = start(Some(GAME), None);
    check_game(&startup);
    startup.history.unwrap();
    assert!(startup.catalog.history().is_empty());
}
