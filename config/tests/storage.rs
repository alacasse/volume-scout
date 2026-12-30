#![forbid(unsafe_code)]

mod common;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use volume_scout_config::{Cause, Config, Expected, config_path};
use volume_scout_core::Preferences;

const FAVORITE: &str =
    "version = 1\n[applications.game]\nfavorite = true\nidentities = [{binary='Game'}]\n";

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn assert_conflict(config: &mut Config) {
    let preferences = config.preferences().clone();
    let diagnostics = config.save(&preferences).unwrap_err();
    assert!(diagnostics.iter().any(|d| d.cause == Cause::Conflict));
}

#[test]
fn injected_paths_follow_xdg_and_home_without_relative_paths() {
    assert_eq!(
        config_path(Some(Path::new("/config")), Some(Path::new("/home/test"))),
        Some("/config/volume-scout/config.toml".into())
    );
    assert_eq!(
        config_path(Some(Path::new("relative")), Some(Path::new("/home/test"))),
        Some("/home/test/.config/volume-scout/config.toml".into())
    );
    assert_eq!(config_path(None, Some(Path::new("relative"))), None);
    assert_eq!(config_path(None, None), None);
}

#[test]
fn absent_file_stays_absent_until_private_first_save() {
    let dir = common::Temp::new();
    let path = dir.path();
    let mut config = Config::load(&path).unwrap();
    assert_eq!(config.preferences(), &Preferences::default());
    assert!(!path.exists());
    assert!(!path.parent().unwrap().exists());
    config.save(&Preferences::default()).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777,
        0o700
    );
    assert_eq!(
        Config::load(&path).unwrap().preferences(),
        &Preferences::default()
    );
}

#[test]
fn unchanged_private_file_preserves_bytes_comments_and_inode() {
    let dir = common::Temp::new();
    let path = dir.path();
    let original = "# Keep this comment\nversion = 1 # format\n\n[applications.game]\nidentities = [{binary='Game'}]\n";
    write(&path, original);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let inode = fs::metadata(&path).unwrap().ino();
    let mut config = Config::load(&path).unwrap();
    let preferences = config.preferences().clone();
    config.save(&preferences).unwrap();
    config.save(&preferences).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
}

#[test]
fn saving_existing_insecure_file_makes_it_private() {
    let dir = common::Temp::new();
    let path = dir.path();
    write(&path, "version = 1\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let mut config = Config::load(&path).unwrap();
    config.save(&Preferences::default()).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
}

#[test]
fn external_edit_blocks_even_noop_save_and_reload_recovers() {
    let dir = common::Temp::new();
    let path = dir.path();
    write(&path, "version = 1\n");
    let mut config = Config::load(&path).unwrap();
    fs::write(&path, FAVORITE).unwrap();
    assert_conflict(&mut config);
    assert_eq!(fs::read_to_string(&path).unwrap(), FAVORITE);
    let mut reloaded = Config::load(&path).unwrap();
    assert!(reloaded.preferences().applications[0].favorite);
    let preferences = reloaded.preferences().clone();
    reloaded.save(&preferences).unwrap();
}

#[test]
fn external_removal_and_appearance_are_conflicts() {
    let dir = common::Temp::new();
    let path = dir.path();
    let mut missing = Config::load(&path).unwrap();
    write(&path, "version = 1\n");
    assert_conflict(&mut missing);
    let mut loaded = Config::load(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert_conflict(&mut loaded);
    assert!(!path.exists());
}

#[test]
fn identical_replacement_is_detected_by_file_identity() {
    let dir = common::Temp::new();
    let path = dir.path();
    write(&path, "version = 1\n");
    let mut config = Config::load(&path).unwrap();
    let held = fs::File::open(&path).unwrap();
    let replacement = path.with_extension("replacement");
    fs::write(&replacement, fs::read(&path).unwrap()).unwrap();
    fs::rename(&replacement, &path).unwrap();
    assert_ne!(
        held.metadata().unwrap().ino(),
        fs::metadata(&path).unwrap().ino()
    );
    assert_conflict(&mut config);
    assert_eq!(fs::read_to_string(&path).unwrap(), "version = 1\n");
}

#[test]
fn stale_writer_cannot_overwrite_another_adapter_save() {
    let dir = common::Temp::new();
    let path = dir.path();
    write(&path, FAVORITE);
    let mut first = Config::load(&path).unwrap();
    let mut stale = Config::load(&path).unwrap();
    let mut preferences = first.preferences().clone();
    preferences.applications[0].favorite = false;
    first.save(&preferences).unwrap();
    assert_conflict(&mut stale);
    assert_eq!(Config::load(&path).unwrap().preferences(), &preferences);
}

#[test]
fn symlink_destination_never_overwrites_its_target() {
    let dir = common::Temp::new();
    let path = dir.path();
    let mut config = Config::load(&path).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let target = path.with_extension("target");
    fs::write(&target, "private unrelated content").unwrap();
    symlink(&target, &path).unwrap();
    assert!(config.save(&Preferences::default()).is_err());
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "private unrelated content"
    );
    assert!(Config::load(&path).is_err());
}

#[test]
fn unusable_parent_fails_without_replacing_existing_data() {
    let dir = common::Temp::new();
    let path = dir.path();
    let mut config = Config::load(&path).unwrap();
    fs::write(path.parent().unwrap(), "not a directory").unwrap();
    assert!(config.save(&Preferences::default()).is_err());
    assert_eq!(
        fs::read_to_string(path.parent().unwrap()).unwrap(),
        "not a directory"
    );
}

#[test]
fn oversized_input_and_output_are_rejected_without_truncation() {
    let dir = common::Temp::new();
    let path = dir.path();
    const LIMIT: usize = 1024 * 1024;
    let prefix = format!("{FAVORITE}#");
    let at_limit = format!("{prefix}{}", "x".repeat(LIMIT - prefix.len()));
    write(&path, &at_limit);
    let mut config = Config::load(&path).unwrap();
    let mut next = config.preferences().clone();
    next.applications[0].favorite = false;
    assert_eq!(
        config.save(&next).unwrap_err()[0].expected,
        Expected::MaximumBytes(LIMIT)
    );
    assert!(config.preferences().applications[0].favorite);
    assert_eq!(fs::read_to_string(&path).unwrap(), at_limit);
    let oversized = at_limit + "x";
    write(&path, &oversized);
    let errors = Config::load(&path).unwrap_err();
    assert_eq!(errors[0].expected, Expected::MaximumBytes(LIMIT));
    assert_eq!(fs::read_to_string(&path).unwrap(), oversized);
}
