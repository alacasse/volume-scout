#![forbid(unsafe_code)]

mod common;
use common::Temp;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use volume_scout_config::{PanelConfig, PanelError, panel_path, valid_language_id};

#[test]
fn panel_paths_follow_xdg_and_home() {
    let home = Some(Path::new("/test"));
    assert_eq!(
        panel_path(Some(Path::new("/xdg")), home),
        Some("/xdg/volume-scout/panel.toml".into())
    );
    for xdg in [None, Some(Path::new("relative"))] {
        assert_eq!(
            panel_path(xdg, home),
            Some("/test/.config/volume-scout/panel.toml".into())
        );
        assert_eq!(panel_path(xdg, Some(Path::new("relative"))), None);
    }
}

#[test]
fn first_change_creates_private_panel_preferences_only() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    let mut prefs = PanelConfig::load(&path).unwrap();
    assert_eq!((prefs.appearance(), prefs.language()), ("system", "system"));
    prefs.save("system", "system").unwrap();
    let parent = path.parent().unwrap();
    assert!(!parent.exists());
    prefs.save("dark", "system").unwrap();
    assert_eq!(fs::metadata(parent).unwrap().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert!(!dir.path().exists());
    let old = fs::File::open(&path).unwrap();
    fs::write(dir.path(), "unrelated favorites").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    prefs.save("dark", "fr").unwrap();
    let new = fs::metadata(&path).unwrap();
    assert_ne!(old.metadata().unwrap().ino(), new.ino());
    assert_eq!(new.mode() & 0o777, 0o600);
    let reloaded = PanelConfig::load(&path).unwrap();
    assert_eq!((reloaded.appearance(), reloaded.language()), ("dark", "fr"));
    assert_eq!(
        fs::read_to_string(dir.path()).unwrap(),
        "unrelated favorites"
    );
}

#[test]
fn optional_fields_and_unavailable_locales_round_trip() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    fs::create_dir(path.parent().unwrap()).unwrap();
    fs::write(&path, "version = 1\nappearance = 'light' # keep\n").unwrap();
    let mut prefs = PanelConfig::load(&path).unwrap();
    assert_eq!(prefs.language(), "system");
    let original = fs::read(&path).unwrap();
    prefs.save("light", "system").unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    prefs.save("system", "system").unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("# keep"));
    for code in ["fr_CA", "pt-BR", "zh_Hant_TW", "zz", "es-419", "fil"] {
        fs::write(&path, format!("version = 1\nlanguage = '{code}'\n")).unwrap();
        let mut prefs = PanelConfig::load(&path).unwrap();
        assert_eq!(prefs.appearance(), "system");
        let unavailable = prefs.language().to_owned();
        prefs.save("light", &unavailable).unwrap();
        let prefs = PanelConfig::load(&path).unwrap();
        assert_eq!((prefs.appearance(), prefs.language()), ("light", code));
    }
}

#[test]
fn malformed_input_never_provides_a_writable_handle() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    fs::create_dir(path.parent().unwrap()).unwrap();
    for bytes in [
        b"".as_slice(),
        b"\xff",
        b"appearance='dark'",
        b"version=2",
        b"version='1'",
        b"version=1\nversion=1",
        b"version=1\nfoo=0",
        b"version=1\n[language]",
        b"version=1\nlanguage='../../fr'",
        b"version=1\nappearance='Dark'",
        b"version=1\nlanguage=false",
        b"version=1\nappearance=0",
        b"version=1\n[",
    ] {
        fs::write(&path, bytes).unwrap();
        assert_eq!(PanelConfig::load(&path).unwrap_err(), PanelError::Invalid);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn invalid_changes_leave_memory_and_disk_untouched() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    let mut prefs = PanelConfig::load(&path).unwrap();
    prefs.save("light", "en").unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(prefs.save("auto", "fr"), Err(PanelError::Invalid));
    for code in [
        "",
        "a",
        "12",
        "fr/",
        "fr_CA.UTF-8",
        "éé",
        "en--US",
        "pt_",
        "en\0",
        "fr_123456789",
        &format!("en{}", "-abc".repeat(16)),
    ] {
        assert_eq!(
            prefs.save("dark", code),
            Err(PanelError::Invalid),
            "{code:?}"
        );
    }
    assert_eq!((prefs.appearance(), prefs.language()), ("light", "en"));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn stale_windows_cannot_replace_external_changes() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    let mut first = PanelConfig::load(&path).unwrap();
    let mut stale = PanelConfig::load(&path).unwrap();
    first.save("dark", "fr").unwrap();
    assert_eq!(stale.save("light", "en"), Err(PanelError::Conflict));
    assert_eq!(stale.appearance(), "system");
    let mut second = PanelConfig::load(&path).unwrap();
    first.save("dark", "en").unwrap();
    assert_eq!(second.save("dark", "fr"), Err(PanelError::Conflict));
    assert_eq!(second.language(), "fr");
    assert_eq!(PanelConfig::load(&path).unwrap().language(), "en");
    fs::write(&path, "invalid external edit").unwrap();
    assert_eq!(first.save("light", "fr"), Err(PanelError::Conflict));
    assert_eq!(fs::read_to_string(&path).unwrap(), "invalid external edit");
}

#[test]
fn read_and_write_errors_preserve_existing_data() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    let mut prefs = PanelConfig::load(&path).unwrap();
    fs::create_dir(path.parent().unwrap()).unwrap();
    fs::write(dir.path(), "unrelated").unwrap();
    symlink(dir.path(), &path).unwrap();
    assert_eq!(PanelConfig::load(&path).unwrap_err(), PanelError::Read);
    assert_eq!(prefs.save("light", "fr"), Err(PanelError::Write));
    assert_eq!(fs::read_to_string(dir.path()).unwrap(), "unrelated");
    assert_eq!((prefs.appearance(), prefs.language()), ("system", "system"));
}

#[test]
fn unchanged_choices_leave_other_windows_current() {
    let dir = Temp::new();
    let path = dir.path().with_file_name("panel.toml");
    fs::create_dir(path.parent().unwrap()).unwrap();
    let text = "version = 1\nlanguage = 'pt-BR'\n";
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let inode = fs::metadata(&path).unwrap().ino();
    let mut first = PanelConfig::load(&path).unwrap();
    let mut second = PanelConfig::load(&path).unwrap();
    first.save("system", "pt-BR").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o644);
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    second.save("dark", "pt-BR").unwrap();
    assert_eq!(first.save("system", "pt-BR"), Err(PanelError::Conflict));
    assert_eq!(PanelConfig::load(&path).unwrap().appearance(), "dark");
}

#[test]
fn catalog_ids_exclude_the_system_choice() {
    for code in ["fr_CA", "pt-BR", "zh_Hant_TW", "zz"] {
        assert!(valid_language_id(code));
    }
    for code in ["system", "en/GB", "..", "", "fr--CA"] {
        assert!(!valid_language_id(code));
    }
}
