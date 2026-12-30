use volume_scout_core::{
    Activity, Application, AudioProperties, Catalog, Criteria, IdentityId, Playback, PlaybackId,
    Recognition, RestorationScope,
};

const GAME: IdentityId = IdentityId(80);
const LAUNCHER: IdentityId = IdentityId(90);

fn properties(binary: &str) -> AudioProperties<'_> {
    AudioProperties {
        binary: Some(binary),
        ..AudioProperties::default()
    }
}

fn owner(c: &Catalog, identity: IdentityId) -> Application<'_> {
    c.applications()
        .find(|a| a.identities.iter().any(|i| i.id == identity))
        .unwrap()
}

fn known(c: &Catalog, binary: &str) -> IdentityId {
    c.recognize(properties(binary))
        .attributed_identity()
        .unwrap()
}

fn catalog() -> Catalog {
    Catalog::with_criteria([
        (
            GAME,
            "Skyrim".into(),
            Criteria::new(properties("Skyrim.exe")).unwrap(),
        ),
        (
            LAUNCHER,
            "Launcher".into(),
            Criteria::new(properties("Launcher.exe")).unwrap(),
        ),
        (
            IdentityId(100),
            "Unedited discovery".into(),
            Criteria::new(properties("other")).unwrap(),
        ),
    ])
    .unwrap()
}

#[test]
fn skyrim_group_and_favorite_round_trip_without_observations() {
    let mut c = catalog();
    c.set_favorite(owner(&c, GAME).id, true).unwrap();
    c.rename(owner(&c, LAUNCHER).id, "Old launcher title".into())
        .unwrap();
    let join = c
        .preview_group(
            LAUNCHER,
            owner(&c, LAUNCHER).membership,
            owner(&c, GAME).membership,
        )
        .unwrap();
    c.group(join).unwrap();
    let observed = Playback {
        id: PlaybackId(700),
        identity: Some(GAME),
        gain: Some(1.25),
        ceiling: None,
        mute: Some(true),
        channels: Some(vec![0.2, 0.7]),
        scope: Some(RestorationScope::Dedicated("game-profile".into())),
    };
    c.replace_playbacks(Some(vec![observed.clone()])).unwrap();
    let old_id = owner(&c, GAME).id;
    let old_membership = owner(&c, GAME).membership;
    let snapshot = c.export_preferences().unwrap();
    assert_eq!(snapshot.applications.len(), 1);
    assert_eq!(
        snapshot.applications[0]
            .members
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        ["Skyrim", "Launcher"]
    );
    assert_eq!(c.playback(observed.id), Some(&observed));

    let mut restored = Catalog::from_preferences(snapshot.clone()).unwrap();
    assert_eq!(restored.export_preferences().unwrap(), snapshot);
    let game = known(&restored, "Skyrim.exe");
    let launcher = known(&restored, "Launcher.exe");
    let app = owner(&restored, game);
    assert_ne!(game, GAME);
    assert_ne!(launcher, LAUNCHER);
    assert_ne!(app.id, old_id);
    assert_ne!(app.membership, old_membership);
    assert_eq!(app.activity, Activity::Unknown);
    assert!(app.favorite);
    assert_eq!(app.label, "Skyrim");
    assert_eq!(restored.playback(observed.id), None);
    assert_eq!(restored.unattributed(), None);
    let mut unstarred = snapshot.clone();
    unstarred.applications[0].favorite = false;
    assert_eq!(
        restored.preview_favorite(app.id, false),
        Ok(Some(unstarred.clone()))
    );
    restored.set_favorite(app.id, false).unwrap();
    let saved = restored.export_preferences().unwrap();
    assert_eq!(saved, unstarred);
    let mut restored = Catalog::from_preferences(saved).unwrap();
    assert_eq!(restored.active_or_favorite().count(), 0);
    let game = known(&restored, "Skyrim.exe");
    let launcher = known(&restored, "Launcher.exe");
    assert_eq!(owner(&restored, game).id, owner(&restored, launcher).id);
    let homonym = AudioProperties {
        name: Some("Skyrim"),
        binary: Some("unrelated.exe"),
        app_id: None,
    };
    assert_eq!(restored.recognize(homonym).attributed_identity(), None);
    let anonymous = Playback {
        identity: restored.recognize(homonym).attributed_identity(),
        ..observed.clone()
    };
    restored
        .replace_playbacks(Some(vec![anonymous.clone()]))
        .unwrap();
    assert_eq!(owner(&restored, game).activity, Activity::Inactive);
    assert_eq!(
        restored.unattributed(),
        Some(std::slice::from_ref(&anonymous))
    );
    let returned = Playback {
        id: PlaybackId(701),
        identity: Some(launcher),
        gain: Some(1.3),
        ..observed
    };
    restored
        .replace_playbacks(Some(vec![returned.clone()]))
        .unwrap();
    assert_eq!(
        owner(&restored, game).activity,
        Activity::Active(std::slice::from_ref(&returned))
    );
    let split = restored
        .preview_separation(launcher, owner(&restored, game).membership)
        .unwrap();
    let detached = restored.separate(split, false).unwrap();
    assert!(!detached.favorite);
    assert_eq!(detached.label, "Launcher");
    assert_eq!(detached.identities[0].id, launcher);
    assert_eq!(
        detached.activity,
        Activity::Active(std::slice::from_ref(&returned))
    );
    assert_eq!(restored.playback(PlaybackId(700)), None);
    let again = Catalog::from_preferences(restored.export_preferences().unwrap()).unwrap();
    assert!(
        again
            .applications()
            .all(|a| a.activity == Activity::Unknown)
    );
    assert_eq!(again.playback(returned.id), None);
}

#[test]
fn persistent_keys_are_unique_and_survive_rename_group_split_and_restore() {
    let mut c = Catalog::with_criteria([
        (
            GAME,
            "Skyrim".into(),
            Criteria::new(properties("a")).unwrap(),
        ),
        (
            LAUNCHER,
            "Skyrim".into(),
            Criteria::new(properties("b")).unwrap(),
        ),
    ])
    .unwrap();
    for identity in [GAME, LAUNCHER] {
        c.set_favorite(owner(&c, identity).id, true).unwrap();
    }
    assert_eq!(owner(&c, GAME).key, Some("skyrim"));
    assert_eq!(owner(&c, LAUNCHER).key, Some("skyrim-2"));
    c.rename(owner(&c, GAME).id, "My game".into()).unwrap();
    let join = c
        .preview_group(
            LAUNCHER,
            owner(&c, LAUNCHER).membership,
            owner(&c, GAME).membership,
        )
        .unwrap();
    c.group(join).unwrap();
    assert_eq!(owner(&c, GAME).key, Some("skyrim"));
    let split = c
        .preview_separation(LAUNCHER, owner(&c, GAME).membership)
        .unwrap();
    c.separate(split, false).unwrap();
    assert_eq!(owner(&c, GAME).key, Some("skyrim"));
    let saved = c.export_preferences().unwrap();
    let restored = Catalog::from_preferences(saved.clone()).unwrap();
    assert_eq!(restored.export_preferences().unwrap(), saved);
    let app = owner(&restored, known(&restored, "a"));
    assert_eq!(app.label, "My game");
    assert_eq!(app.key, Some("skyrim"));
}

#[test]
fn favoriting_one_of_two_overlapping_applications_does_not_resolve_ambiguity() {
    let mut c = Catalog::with_criteria([
        (
            GAME,
            "Broad".into(),
            Criteria::new(properties("game")).unwrap(),
        ),
        (
            LAUNCHER,
            "Specific".into(),
            Criteria::new(AudioProperties {
                app_id: Some("game.id"),
                ..properties("game")
            })
            .unwrap(),
        ),
    ])
    .unwrap();
    c.rename(owner(&c, GAME).id, "Game".into()).unwrap();
    c.set_favorite(owner(&c, LAUNCHER).id, true).unwrap();
    let saved = c.export_preferences().unwrap();
    let restored = Catalog::from_preferences(saved.clone()).unwrap();
    assert_eq!(restored.export_preferences().unwrap(), saved);
    assert_eq!(
        restored.active_or_favorite().next().unwrap().label,
        "Specific"
    );
    assert_eq!(
        restored.recognize(AudioProperties {
            app_id: Some("game.id"),
            ..properties("game")
        }),
        Recognition::Ambiguous
    );
}

#[test]
fn previewing_a_favorite_does_not_reserve_a_key_or_mutate_choices() {
    let mut c = catalog();
    let game = owner(&c, GAME).id;
    c.rename(owner(&c, LAUNCHER).id, "Skyrim".into()).unwrap();
    let initial = c.export_preferences().unwrap();
    let foreign = owner(&catalog(), GAME).id;
    assert_eq!(c.preview_favorite(foreign, true), Ok(None));
    assert_eq!(c.preview_favorite(game, false), Ok(Some(initial.clone())));

    let preview = c.preview_favorite(game, true).unwrap().unwrap();
    assert_eq!(c.export_preferences().unwrap(), initial);
    assert_eq!(owner(&c, GAME).key, None);
    assert!(!owner(&c, GAME).favorite);
    c.set_favorite(game, true).unwrap();
    assert_eq!(owner(&c, GAME).key, Some("skyrim-2"));
    assert_eq!(c.export_preferences().unwrap(), preview);

    let removal = c.preview_favorite(game, false).unwrap().unwrap();
    assert!(owner(&c, GAME).favorite);
    c.set_favorite(game, false).unwrap();
    assert_eq!(c.export_preferences().unwrap(), removal);
    assert_eq!(owner(&c, GAME).key, Some("skyrim-2"));
}
