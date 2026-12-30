mod common;
use common::Temp;
use std::fs;
use volume_scout_config::{Cause, Config, Diagnostic, Expected};
use volume_scout_core::{
    AudioProperties, Catalog, Criteria, IdentityId, PreferenceError, Preferences,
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
    let errors = Config::load(dir.path()).unwrap_err();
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
    let preview = catalog
        .preview_group(
            launcher,
            membership(&catalog, launcher),
            membership(&catalog, game),
        )
        .unwrap();
    catalog.group(preview).unwrap();
    catalog.rename(id, "The Elder Scrolls V".into()).unwrap();
    let prefs = catalog.export_preferences().unwrap();
    let dir = Temp::new();
    Config::load(dir.path()).unwrap().save(&prefs).unwrap();
    let file = fs::read_to_string(dir.path()).unwrap();
    assert!(file.contains("[applications.skyrim]"));
    assert!(!file.contains("false"));
    let loaded = Config::load(dir.path()).unwrap();
    let restored = Catalog::from_preferences(loaded.preferences().clone()).unwrap();
    assert_eq!(restored.export_preferences().unwrap(), prefs);
    let app = restored.applications().next().unwrap();
    assert!(app.favorite);
    assert_eq!(app.label, "The Elder Scrolls V");
    assert_eq!(app.identities[1].label, "Préférences #1");
    for (index, name) in ["SkyrimSE.exe", "SkyrimSELauncher.exe"].iter().enumerate() {
        assert_eq!(
            restored.recognize(binary(name)).attributed_identity(),
            Some(app.identities[index].id)
        );
    }
}

#[test]
fn documented_example_loads_and_in_place_edits_preserve_comments() {
    let dir = fixture(EXAMPLE);
    let mut config = Config::load(dir.path()).unwrap();
    let mut prefs = config.preferences().clone();
    let [game, codex] = prefs.applications.as_mut_slice() else {
        panic!()
    };
    assert!(game.favorite && codex.favorite);
    assert_eq!(game.key, "skyrim");
    assert_eq!(game.label.as_deref(), Some("Skyrim"));
    assert_eq!(game.members.len(), 2);
    for (member, name) in game
        .members
        .iter()
        .zip(["SkyrimSE.exe", "SkyrimSELauncher.exe"])
    {
        assert_eq!(member.label, name);
        assert_eq!(member.criteria.properties(), binary(name));
    }
    assert_eq!(codex.key, "codex");
    assert_eq!(codex.label.as_deref(), Some("Codex"));
    assert_eq!(codex.members.len(), 1);
    assert_eq!(codex.members[0].label, "Chromium");
    assert_eq!(
        codex.members[0].criteria.properties(),
        AudioProperties {
            name: Some("Chromium"),
            ..binary("ChatGPT")
        }
    );
    for favorite in [false, true] {
        prefs.applications[0].favorite = favorite;
        config.save(&prefs).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path()).unwrap(),
            EXAMPLE.replacen("favorite = true", &format!("favorite = {favorite}"), 1)
        );
        config = Config::load(dir.path()).unwrap();
        assert_eq!(config.preferences(), &prefs);
    }
    prefs.applications[1].members[0].label = "Desktop".into();
    config.save(&prefs).unwrap();
    let text = fs::read_to_string(dir.path()).unwrap();
    assert!(text.contains("binary = \"ChatGPT\"\nlabel = \"Desktop\""));
    for comment in EXAMPLE.lines().filter_map(|l| l.split_once('#')) {
        assert!(text.contains(comment.1));
    }
    assert_eq!(Config::load(dir.path()).unwrap().preferences(), &prefs);
}

#[test]
fn unknown_keys_at_each_level_require_a_corrected_file() {
    let typo = r#"version = 1
extra = false
[applications.game]
favourite = true
[[applications.game.identities]]
binary = "Game"
[[applications.game.identities]]
binary = "Launcher"
lable = "Menu"
"#;
    let dir = fixture(typo);
    let errors = Config::load(dir.path()).unwrap_err();
    assert_eq!(errors.len(), 3);
    for (property, line, known) in [
        ("extra", 2, &["version", "applications"][..]),
        (
            "applications.game.favourite",
            4,
            &["name", "favorite", "identities"],
        ),
        (
            "applications.game.identities[1].lable",
            9,
            &["app_id", "name", "binary", "label"],
        ),
    ] {
        let error = errors.iter().find(|e| e.property == property).unwrap();
        assert_eq!(error.cause, Cause::UnknownKey);
        assert_eq!(error.position, Some((line, 1)));
        assert_eq!(error.expected, Expected::KnownKeys(known));
    }
    assert_eq!(fs::read_to_string(dir.path()).unwrap(), typo);
    let fixed = typo
        .replace("extra = false", "")
        .replace("favourite", "favorite")
        .replace("lable", "label");
    fs::write(dir.path(), fixed).unwrap();
    let valid = Config::load(dir.path()).unwrap();
    let game = &valid.preferences().applications[0];
    assert!(game.favorite);
    assert_eq!(game.members[1].label, "Menu");
}

#[test]
fn independent_format_and_core_errors_point_to_original_members() {
    let errors=rejected(br#"version = 2
typo = false
[applications]
broken = 0
[applications.game]
favorite = 1
favourite = true
identities = [{ name = "", app_id=false }, {binary="app"}, {label="no criteria"}, {binary="app"}, {app_id="local.codex.playback"}]
[applications.empty]
"#);
    for field in [
        "version",
        "typo",
        "applications.broken",
        "applications.game.favorite",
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
            .any(|e| e.position == Some((6, 12)) && e.expected == Expected::Boolean)
    );
}

#[test]
fn invalid_documents_never_produce_a_partial_configuration() {
    for invalid in [
        "",
        "version=1.0",
        "version=true",
        "version=1\napplications=[]",
        "version=1\napplications.a=3",
        "version=1\n[applications.a]\nidentities=[]",
        "version=1\n[applications.a]\nidentities=[1]",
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
fn invalid_snapshot_cannot_create_or_overwrite_a_file() {
    let dir = fixture(EXAMPLE);
    let mut config = Config::load(dir.path()).unwrap();
    let original = config.preferences().clone();
    let mut invalid = original.clone();
    invalid.applications[0].key.clear();
    invalid.applications[1].members.clear();
    assert_eq!(config.save(&invalid).unwrap_err().len(), 2);
    assert_eq!(config.preferences(), &original);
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
