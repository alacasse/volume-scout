mod common;
use common::Temp;
use std::fs;
use volume_scout_config::{Cause, Config, Diagnostic, Expected, LoadError};
use volume_scout_core::{
    AudioProperties, Catalog, Criteria, IdentityId, Inheritance, PreferenceError, Preferences,
};

const EXAMPLE: &str = include_str!("../../docs/config.example.toml");

fn fixture(text: &str) -> Temp {
    let dir = Temp::new();
    fs::create_dir(dir.path().parent().unwrap()).unwrap();
    fs::write(dir.path(), text).unwrap();
    dir
}

fn rejected(bytes: &[u8]) -> Vec<Diagnostic> {
    let dir = fixture("");
    fs::write(dir.path(), bytes).unwrap();
    let LoadError::BlockManagedCorrections(errors) = Config::load(dir.path()).unwrap_err();
    assert!(errors.iter().all(|e| e.file == dir.path()));
    assert_eq!(fs::read(dir.path()).unwrap(), bytes);
    errors
}

fn binary(value: &str) -> AudioProperties<'_> {
    AudioProperties {
        binary: Some(value),
        ..Default::default()
    }
}

#[test]
fn skyrim_catalog_survives_disk_and_restoration_into_a_new_catalog() {
    let game = IdentityId(1);
    let launcher = IdentityId(2);
    let mut catalog = Catalog::with_criteria([
        (
            game,
            "Skyrim".into(),
            Criteria::new(binary("SkyrimSE.exe")).unwrap(),
        ),
        (
            launcher,
            "Préférences #1".into(),
            Criteria::new(binary("SkyrimSELauncher.exe")).unwrap(),
        ),
    ])
    .unwrap();
    let id = catalog.applications().next().unwrap().id;
    let membership = |c: &Catalog, id| {
        c.applications()
            .find(|a| a.identities[0].id == id)
            .unwrap()
            .membership
    };
    catalog.set_favorite(id, true).unwrap();
    catalog
        .set_protection(membership(&catalog, game), true)
        .unwrap();
    catalog
        .set_custom_gain(membership(&catalog, game), Some(0.8))
        .unwrap();
    let preview = catalog
        .preview_group(
            launcher,
            membership(&catalog, launcher),
            membership(&catalog, game),
        )
        .unwrap();
    catalog.group(preview, Inheritance::Exclude).unwrap();
    catalog.rename(id, "The Elder Scrolls V".into()).unwrap();
    catalog.set_suspended(true);
    let prefs = catalog.export_preferences().unwrap();
    let dir = Temp::new();
    Config::load(dir.path()).unwrap().save(&prefs).unwrap();
    let file = fs::read_to_string(dir.path()).unwrap();
    assert!(file.contains("[applications.skyrim]"));
    assert!(!file.contains("false"));
    let loaded = Config::load(dir.path()).unwrap();
    let mut restored = Catalog::from_preferences(loaded.preferences().clone()).unwrap();
    assert_eq!(restored.export_preferences().unwrap(), prefs);
    assert_eq!(restored.targets().count(), 0);
    restored.set_suspended(false);
    let identified = restored
        .recognize(binary("SkyrimSE.exe"))
        .attributed_identity()
        .unwrap();
    assert_eq!(restored.targets().collect::<Vec<_>>(), [(identified, 0.8)]);
    assert!(
        restored
            .recognize(binary("SkyrimSELauncher.exe"))
            .attributed_identity()
            .is_some()
    );
}

#[test]
fn documented_example_loads_and_in_place_edits_preserve_comments() {
    let dir = fixture(EXAMPLE);
    let mut config = Config::load(dir.path()).unwrap();
    let mut prefs = config.preferences().clone();
    assert!(prefs.suspended);
    let [game, codex] = prefs.applications.as_mut_slice() else {
        panic!()
    };
    assert_eq!(game.label.as_deref(), Some("Skyrim"));
    assert!(game.favorite && game.protection.enabled);
    assert_eq!(game.protection.custom_gain, Some(0.8));
    assert_eq!(game.members[0].label, "SkyrimSE.exe");
    assert_eq!(game.members[1].inheritance, Inheritance::Exclude);
    assert_eq!(codex.members[0].label, "Chromium");
    assert_eq!(codex.protection.custom_gain, None);
    assert_eq!(codex.protection.desired_gain(), 1.);
    game.members[1].inheritance = Inheritance::Inherit;
    game.protection.custom_gain = Some(0.5);
    prefs.suspended = false;
    config.save(&prefs).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path()).unwrap(),
        EXAMPLE
            .replace("excluded = true", "excluded = false")
            .replace("gain = 0.8", "gain = 0.5")
            .replace("suspended = true", "suspended = false")
    );
    prefs.applications[1].protection.custom_gain = Some(1.);
    prefs.applications[1].members[0].inheritance = Inheritance::Exclude;
    config.save(&prefs).unwrap();
    let text = fs::read_to_string(dir.path()).unwrap();
    assert!(text.contains("gain = 1.0\n"));
    assert!(text.contains("binary = \"ChatGPT\"\nexcluded = true"));
    for comment in EXAMPLE.lines().filter_map(|l| l.split_once('#')) {
        assert!(text.contains(comment.1));
    }
    assert_eq!(Config::load(dir.path()).unwrap().preferences(), &prefs);
}

#[test]
fn invalid_exclusion_blocks_all_targets_until_a_successful_reload() {
    let typo = EXAMPLE
        .replace("excluded", "exlcuded")
        .replace("suspended = true", "suspended = false");
    let dir = fixture(&typo);
    let LoadError::BlockManagedCorrections(errors) = Config::load(dir.path()).unwrap_err();
    assert_eq!(errors.len(), 1);
    let error = &errors[0];
    assert_eq!(error.cause, Cause::UnknownKey);
    assert_eq!(error.property, "applications.skyrim.identities[1].exlcuded");
    assert_eq!(error.position, Some((18, 1)));
    assert!(matches!(error.expected,Expected::KnownKeys(keys) if keys.contains(&"excluded")));
    assert_eq!(fs::read_to_string(dir.path()).unwrap(), typo);
    fs::write(dir.path(), typo.replace("exlcuded", "excluded")).unwrap();
    let valid = Config::load(dir.path()).unwrap();
    let catalog = Catalog::from_preferences(valid.preferences().clone()).unwrap();
    assert_eq!(catalog.targets().count(), 2);
}

#[test]
fn independent_format_and_core_errors_point_to_original_members() {
    let errors=rejected(br#"version = 2
typo = false
[protection]
suspended = 1
other = true
[applications]
broken = 0
[applications.game]
gain = 1.1
favourite = true
identities = [{ name = "", app_id=false }, {binary="app"}, {excluded=true}, {binary="app"}, {app_id="local.codex.playback"}]
[applications.empty]
"#);
    for field in [
        "version",
        "typo",
        "protection.suspended",
        "protection.other",
        "applications.broken",
        "applications.game.gain",
        "applications.game.favourite",
        "applications.game.identities[0].name",
        "applications.game.identities[0].app_id",
        "applications.game.identities[2]",
        "applications.game.identities[3]",
        "applications.game.identities[4]",
        "applications.empty.identities",
    ] {
        assert!(
            errors
                .iter()
                .any(|e| e.property == field && e.position.is_some()),
            "{field} in {errors:#?}"
        );
    }
    assert!(errors.iter().any(|e| matches!(
        e.cause,
        Cause::Preference(PreferenceError::DuplicateCriteria {
            first_application: 1,
            first_member: 1,
            member: 3,
            ..
        })
    )));
    assert!(
        errors
            .iter()
            .any(|e| e.position == Some((9, 8)) && e.expected == Expected::Gain)
    );
}

#[test]
fn invalid_documents_never_produce_a_partial_configuration() {
    for invalid in [
        "",
        "version=1.0",
        "version=true",
        "version=1\napplications=[]",
        "version=1\nprotection=1",
        "version=1\napplications.a=3",
        "version=1\n[applications.a]\nidentities=[]",
        "version=1\n[applications.a]\nidentities=[1]",
        "version=1\n[applications.a]\nidentities=[{binary='x',excluded=0}]",
        "version=1\n[applications.a]\nidentities=[{binary='x',label=true}]",
    ] {
        assert!(!rejected(invalid.as_bytes()).is_empty());
    }
    let duplicate = rejected(b"version=1\nversion=1");
    assert_eq!(duplicate[0].cause, Cause::DuplicateKey);
    assert_eq!(duplicate[0].position, Some((2, 1)));
    let syntax = rejected(b"version=1\n[bad");
    assert!(matches!(syntax[0].cause, Cause::Syntax(_)));
    assert!(syntax[0].position.is_some());
    let encoding = rejected(b"version=1\n#\xff");
    assert_eq!(encoding[0].cause, Cause::Encoding);
    assert_eq!(encoding[0].position, Some((2, 2)));
}

#[test]
fn gain_requires_a_finite_number_in_range_and_preserves_explicit_unity() {
    let example = "version=1\n[applications.a]\nidentities=[{app_id='test'}]\n";
    for invalid in [
        "-1", "2", "-0.1", "1.0001", "nan", "inf", "-inf", "'1'", "true",
    ] {
        let errors = rejected(format!("{example}gain={invalid}").as_bytes());
        assert!(errors.iter().any(|d| d.expected == Expected::Gain));
    }
    for number in ["0", "1", "1.0", "1e-4"] {
        let dir = fixture(&format!("{example}gain={number}"));
        let mut config = Config::load(dir.path()).unwrap();
        let mut prefs = config.preferences().clone();
        assert_eq!(
            prefs.applications[0].protection.custom_gain,
            Some(number.parse().unwrap())
        );
        prefs.suspended = true;
        config.save(&prefs).unwrap();
        assert!(
            fs::read_to_string(dir.path())
                .unwrap()
                .contains(&format!("gain={number}"))
        );
        prefs.applications[0].protection.custom_gain = None;
        config.save(&prefs).unwrap();
        assert!(!fs::read_to_string(dir.path()).unwrap().contains("gain"));
        assert_eq!(Config::load(dir.path()).unwrap().preferences(), &prefs);
    }
}

#[test]
fn invalid_snapshot_cannot_create_or_overwrite_a_file() {
    let dir = fixture(EXAMPLE);
    let mut config = Config::load(dir.path()).unwrap();
    let mut invalid = config.preferences().clone();
    invalid.applications[0].protection.custom_gain = Some(f64::NAN);
    invalid.applications[1].members.clear();
    assert_eq!(config.save(&invalid).unwrap_err().len(), 2);
    assert_eq!(fs::read_to_string(dir.path()).unwrap(), EXAMPLE);
    let new = Temp::new();
    assert!(Config::load(new.path()).unwrap().save(&invalid).is_err());
    assert!(!new.path().parent().unwrap().exists());
}

#[test]
fn structural_edits_keep_orphan_comments_and_quoted_keys() {
    let dir = fixture(
        "version=1\n[applications.'a.b'] # keep\nname='a#b' # keep\nidentities=[{binary='a'},{binary='b'}] # members\n",
    );
    let mut config = Config::load(dir.path()).unwrap();
    let mut prefs = config.preferences().clone();
    prefs.applications[0].label = None;
    prefs.applications[0].members.reverse();
    config.save(&prefs).unwrap();
    assert_eq!(Config::load(dir.path()).unwrap().preferences(), &prefs);
    config.save(&Preferences::default()).unwrap();
    let text = fs::read_to_string(dir.path()).unwrap();
    assert_eq!(text.matches("# keep").count(), 2);
    assert!(text.contains("# members"));
    assert!(!text.contains("#b"));
}
