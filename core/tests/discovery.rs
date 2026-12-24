use volume_scout_core::{
    Activity, AppIdScope, Application, ApplicationPreference, AudioProperties, Catalog,
    CatalogEntry, Criteria, DiscoveryError, HistoryEntry, HistoryError, HistoryKey, IdentityId,
    Inheritance, MemberPreference, Playback, PlaybackId, Preferences, Protection, Recognition,
    RestorationScope,
};

const SHARED: AppIdScope = AppIdScope::SharedOrUnknown;
const GAME: AudioProperties<'static> = AudioProperties {
    app_id: Some("shared.game"),
    name: Some("Skyrim"),
    binary: Some("SkyrimSE.exe"),
};
const LAUNCHER: AudioProperties<'static> = AudioProperties {
    binary: Some("Launcher.exe"),
    ..GAME
};

fn skyrim() -> Preferences {
    let member = |observed, inheritance| MemberPreference {
        label: "Skyrim".into(),
        criteria: Criteria::suggest(observed, SHARED).unwrap(),
        inheritance,
    };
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
            members: vec![
                member(GAME, Inheritance::Inherit),
                member(LAUNCHER, Inheritance::Exclude),
            ],
        }],
    }
}

fn owner(c: &Catalog, id: IdentityId) -> Application<'_> {
    c.applications()
        .find(|a| a.identities.iter().any(|m| m.id == id))
        .unwrap()
}

fn past(key: HistoryKey) -> HistoryEntry {
    HistoryEntry {
        key,
        title: "Skyrim".into(),
        gain: Some(0.25),
        mute: Some(true),
    }
}

fn playback(id: u64, identity: IdentityId, gain: f64) -> Playback {
    Playback {
        id: PlaybackId(id),
        identity: Some(identity),
        gain: Some(gain),
        ceiling: None,
        mute: Some(false),
        channels: Some(vec![0.3, 0.5]),
        scope: Some(RestorationScope::Shared("Notification".into())),
    }
}

#[test]
fn restored_game_keeps_its_exclusion_and_request_across_history_and_new_openings() {
    let mut c = Catalog::from_preferences(skyrim()).unwrap();
    let original = c.applications().next().unwrap();
    let (app, selection) = (original.id, original.membership);
    let game = original.identities[0].id;
    let launcher = original.identities[1].id;
    let history = [
        past(HistoryKey::AppId("shared.game".into(), SHARED)),
        past(HistoryKey::AppName("Skyrim".into())),
    ];
    c.replace_history(&history).unwrap();
    let music = c
        .discover(
            "Music",
            AudioProperties {
                name: Some("Music"),
                binary: Some("player"),
                ..Default::default()
            },
            SHARED,
        )
        .unwrap();
    assert!(c.applications().all(|a| a.activity == Activity::Unknown));
    assert_eq!(c.active_or_favorite().count(), 1);
    let song = playback(1, music, 0.7);
    c.replace_playbacks(Some(vec![song.clone()])).unwrap();

    let other = AudioProperties {
        binary: Some("Other.exe"),
        ..GAME
    };
    let twin = c.discover("Skyrim", other, SHARED).unwrap();
    assert_ne!(owner(&c, twin).id, app);
    assert_eq!(owner(&c, twin).activity, Activity::Inactive);
    assert_eq!(c.playback(song.id), Some(&song));
    assert_eq!(c.discover("Different title", GAME, SHARED), Ok(game));
    assert_eq!(c.recognize(LAUNCHER), Recognition::Unique(launcher));
    assert_eq!(c.discover("Other", other, SHARED), Ok(twin));
    let first = playback(2, game, 0.4);
    let second = playback(3, game, 0.9);
    let unrelated = playback(4, twin, 0.1);
    c.replace_playbacks(Some(vec![
        first.clone(),
        unrelated.clone(),
        song.clone(),
        second.clone(),
    ]))
    .unwrap();
    assert_eq!(c.discover("Skyrim", GAME, SHARED), Ok(game));
    c.replace_history(&history).unwrap();
    assert_eq!(c.applications().count(), 3);
    assert_eq!(c.active_or_favorite().count(), 3);
    assert_eq!(c.applications().filter(|a| a.favorite).count(), 1);
    let restored = owner(&c, game);
    assert_eq!((restored.id, restored.membership), (app, selection));
    assert!(restored.favorite);
    assert_eq!(restored.identities[1].inheritance, Inheritance::Exclude);
    assert_eq!(restored.activity, Activity::Active(&[first, second]));
    assert_eq!(owner(&c, twin).activity, Activity::Active(&[unrelated]));
    assert_eq!(owner(&c, music).activity, Activity::Active(&[song]));
    assert_eq!(c.history(), history);
    assert_eq!(c.export_preferences().unwrap(), skyrim());
    assert_eq!(c.targets().count(), 0);
    c.set_suspended(false);
    assert_eq!(c.targets().collect::<Vec<_>>(), [(game, 0.8)]);
}

#[test]
fn historical_keys_keep_order_and_unknown_values_without_creating_identities() {
    let mut c = Catalog::new([]).unwrap();
    let mut visible = [
        past(HistoryKey::AppName("Skyrim".into())),
        past(HistoryKey::AppId("Skyrim".into(), SHARED)),
        past(HistoryKey::AppId("local.codex.playback".into(), SHARED)),
    ];
    visible[0].gain = None;
    visible[1].mute = None;
    c.replace_history(&visible).unwrap();
    c.replace_history(&visible).unwrap();
    assert_eq!(c.history(), visible);
    assert_eq!(c.applications().count(), 0);
    assert_eq!(c.unattributed(), None);
    assert_eq!(c.recognize(GAME), Recognition::NoMatch);
    assert_eq!(c.targets().count(), 0);
    assert_eq!(c.export_preferences().unwrap(), Preferences::default());

    let id = c.discover("Skyrim", GAME, SHARED).unwrap();
    c.replace_history(&visible[1..]).unwrap();
    assert_eq!(c.history(), &visible[1..]);
    assert_eq!(c.recognize(GAME), Recognition::Unique(id));
    assert_eq!(owner(&c, id).activity, Activity::Unknown);
}

#[test]
fn invalid_or_repeated_history_keys_reject_the_whole_replacement() {
    let mut c = Catalog::from_preferences(skyrim()).unwrap();
    let previous = [past(HistoryKey::AppId("old".into(), SHARED))];
    c.replace_history(&previous).unwrap();
    let new = past(HistoryKey::AppName("new".into()));
    let mut duplicate = new.clone();
    duplicate.gain = None;
    assert_eq!(
        c.replace_history(&[new.clone(), duplicate]),
        Err(HistoryError::DuplicateKey(1))
    );
    for bad in [
        HistoryKey::AppId(String::new(), SHARED),
        HistoryKey::AppName("a\0b".into()),
    ] {
        assert_eq!(
            c.replace_history(&[new.clone(), past(bad)]),
            Err(HistoryError::InvalidKey(1))
        );
    }
    assert_eq!(c.history(), previous);
    assert_eq!(c.export_preferences().unwrap(), skyrim());
}

#[test]
fn weak_observations_never_shadow_a_more_precise_identity() {
    let mut c = Catalog::from_preferences(skyrim()).unwrap();
    let game = c.recognize(GAME);
    for observed in [
        AudioProperties::default(),
        AudioProperties {
            app_id: GAME.app_id,
            ..Default::default()
        },
        AudioProperties {
            binary: Some(""),
            ..GAME
        },
        AudioProperties {
            name: Some("Unrelated"),
            ..Default::default()
        },
    ] {
        assert_eq!(
            c.discover("Skyrim", observed, SHARED),
            Err(DiscoveryError::InsufficientProperties)
        );
    }
    for partial in [
        AudioProperties { name: None, ..GAME },
        AudioProperties {
            name: Some(""),
            ..LAUNCHER
        },
        AudioProperties {
            binary: None,
            ..GAME
        },
    ] {
        assert_eq!(
            c.discover("Skyrim", partial, AppIdScope::Distinct),
            Err(DiscoveryError::InsufficientProperties)
        );
    }
    assert_eq!(c.recognize(GAME), game);
    assert_eq!(c.applications().count(), 1);
    assert_eq!(c.export_preferences().unwrap(), skyrim());
}

#[test]
fn missing_or_ambiguous_launcher_evidence_leaves_the_previous_snapshot_intact() {
    let mut prefs = skyrim();
    let broad = AudioProperties {
        app_id: GAME.app_id,
        ..Default::default()
    };
    let members = &mut prefs.applications[0].members;
    members[0].criteria = Criteria::new(broad).unwrap();
    members[1].criteria = Criteria::new(LAUNCHER).unwrap();
    let mut c = Catalog::from_preferences(prefs.clone()).unwrap();
    let game = c.discover("Skyrim", GAME, SHARED).unwrap();
    let active = playback(1, game, 0.3);
    c.replace_playbacks(Some(vec![active.clone()])).unwrap();
    let selection = owner(&c, game).membership;
    assert_eq!(
        c.discover("Launcher", LAUNCHER, SHARED),
        Err(DiscoveryError::Ambiguous)
    );
    assert_eq!(
        c.discover("Game?", broad, SHARED),
        Err(DiscoveryError::InsufficientProperties)
    );
    assert_eq!(owner(&c, game).membership, selection);
    assert_eq!(c.playback(active.id), Some(&active));
    assert_eq!(c.applications().count(), 1);
    assert_eq!(c.export_preferences().unwrap(), prefs);
}

#[test]
fn a_favorited_discovery_returns_once_after_export_and_restoration() {
    let mut c = Catalog::new([]).unwrap();
    let id = c.discover("Game", GAME, AppIdScope::Distinct).unwrap();
    assert_eq!(c.discover("Other title", GAME, SHARED), Ok(id));
    assert!(c.export_preferences().unwrap().applications.is_empty());
    c.set_favorite(owner(&c, id).id, true).unwrap();
    let prefs = c.export_preferences().unwrap();
    assert_eq!(prefs.applications.len(), 1);
    let mut restored = Catalog::from_preferences(prefs.clone()).unwrap();
    let changed = AudioProperties {
        binary: None,
        name: Some("New name"),
        ..GAME
    };
    let fresh = restored
        .discover("New title", changed, AppIdScope::Distinct)
        .unwrap();
    assert_ne!(fresh, id);
    assert_eq!(restored.recognize(GAME), Recognition::Unique(fresh));
    assert_eq!(restored.applications().count(), 1);
    assert_eq!(owner(&restored, fresh).label, "Game");
    assert!(owner(&restored, fresh).favorite);
    assert_eq!(restored.export_preferences().unwrap(), prefs);
}

#[test]
fn discovery_preserves_suggestions_and_reuses_an_excluded_member() {
    let mut c = Catalog::from_preferences(skyrim()).unwrap();
    let music = AudioProperties {
        app_id: Some("music"),
        name: Some("Player"),
        binary: Some("player"),
    };
    let id = c.discover("Music", music, AppIdScope::Distinct).unwrap();
    assert_eq!(
        c.criteria(id),
        Criteria::suggest(music, AppIdScope::Distinct).as_ref()
    );
    let launcher = c.discover("New label", LAUNCHER, SHARED).unwrap();
    assert_eq!(owner(&c, launcher).identities[1].id, launcher);
    c.set_suspended(false);
    assert_eq!(c.targets().count(), 1);
    assert_eq!(c.applications().count(), 2);
}

#[test]
fn codex_aliases_reuse_one_discovery_and_the_profile_alone_is_insufficient() {
    let mut c = Catalog::new([]).unwrap();
    let profile = AudioProperties {
        app_id: Some("local.codex.playback"),
        ..Default::default()
    };
    assert_eq!(
        c.discover("Codex", profile, AppIdScope::Distinct),
        Err(DiscoveryError::InsufficientProperties)
    );
    let codex = AudioProperties {
        name: Some("Chromium"),
        binary: Some("ChatGPT"),
        ..profile
    };
    let deleted = AudioProperties {
        binary: Some("ChatGPT (deleted)"),
        app_id: None,
        ..codex
    };
    let id = c.discover("Codex", deleted, SHARED).unwrap();
    assert_eq!(c.discover("Codex", codex, AppIdScope::Distinct), Ok(id));
    assert_eq!(
        c.discover(
            "Unknown",
            AudioProperties {
                name: None,
                ..deleted
            },
            SHARED
        ),
        Err(DiscoveryError::InsufficientProperties)
    );
    assert_eq!(c.applications().count(), 1);
}

#[test]
fn generated_handles_respect_caller_sources_and_unattributed_playbacks() {
    // Reserve a range because other tests allocate from the same sequence.
    let base = 1_u64 << 63;
    let supplied = (0..64).map(|i| (IdentityId(base + i), "Existing".into()));
    let mut c = Catalog::new(supplied).unwrap();
    let unknown: Vec<_> = (64..128)
        .map(|i| playback(i, IdentityId(base + i), 0.5))
        .collect();
    c.replace_playbacks(Some(unknown.clone())).unwrap();
    let id = c.discover("Skyrim", GAME, SHARED).unwrap();
    assert!(!(base..base + 128).contains(&id.0));
    assert_eq!(c.unattributed().unwrap(), unknown);
    c.replace_playbacks(Some(unknown.clone())).unwrap();
    assert_eq!(c.unattributed().unwrap(), unknown);
    assert_eq!(owner(&c, id).activity, Activity::Inactive);
    c.replace_playbacks(None).unwrap();
    assert_eq!(owner(&c, id).activity, Activity::Unknown);
}

const RADIO: AudioProperties<'static> = AudioProperties {
    app_id: Some("org.example.Radio"),
    name: None,
    binary: None,
};

#[test]
fn consolidated_history_links_only_attested_ids_after_discovery_and_restoration() {
    let distinct = AppIdScope::Distinct;
    let mut c = Catalog::new([]).unwrap();
    let radio = past(HistoryKey::AppId("org.example.Radio".into(), distinct));
    let weak = past(HistoryKey::AppName("Radio".into()));
    let unknown = past(HistoryKey::AppId("org.example.Radio".into(), SHARED));
    c.replace_history(&[radio.clone(), weak.clone()]).unwrap();
    assert_eq!(
        c.entries(),
        [
            CatalogEntry::HistoryOnly(&radio),
            CatalogEntry::HistoryOnly(&weak)
        ]
    );
    assert_eq!(c.recognize(RADIO), Recognition::NoMatch);

    let id = c.discover("Radio", RADIO, distinct).unwrap();
    let app = owner(&c, id);
    assert_eq!(app.activity, Activity::Unknown);
    assert_eq!(app.protection, Protection::default());
    assert_eq!(
        c.entries(),
        [
            CatalogEntry::Application {
                application: app,
                history: vec![(id, &radio)]
            },
            CatalogEntry::HistoryOnly(&weak),
        ]
    );
    assert_eq!(c.export_preferences().unwrap(), Preferences::default());
    c.set_favorite(app.id, true).unwrap();

    let prefs = c.export_preferences().unwrap();
    let mut restored = Catalog::from_preferences(prefs.clone()).unwrap();
    assert!(restored.history().is_empty());
    restored
        .replace_history(std::slice::from_ref(&unknown))
        .unwrap();
    assert_eq!(restored.entries()[1], CatalogEntry::HistoryOnly(&unknown));
    assert_eq!(
        restored.replace_history(&[unknown.clone(), radio.clone()]),
        Err(HistoryError::DuplicateKey(1))
    );
    assert_eq!(restored.history(), &[unknown]);
    restored
        .replace_history(std::slice::from_ref(&radio))
        .unwrap();
    let fresh = restored.recognize(RADIO).attributed_identity().unwrap();
    let app = owner(&restored, fresh);
    assert_eq!(
        restored.entries(),
        [CatalogEntry::Application {
            application: app,
            history: vec![(fresh, &radio)]
        }]
    );
    assert_eq!(restored.targets().count(), 0);
    assert_eq!(restored.export_preferences().unwrap(), prefs);
}

#[test]
fn distinct_history_stays_unlinked_with_missing_or_competing_requirements() {
    let mut prefs = skyrim();
    let entry = past(HistoryKey::AppId(
        "shared.game".into(),
        AppIdScope::Distinct,
    ));
    let members = &mut prefs.applications[0].members;
    members[0].criteria = Criteria::new(GAME).unwrap();
    members[1].criteria = Criteria::new(LAUNCHER).unwrap();
    for exact in [false, true] {
        if exact {
            prefs.applications[0].members[0].criteria = Criteria::new(AudioProperties {
                app_id: GAME.app_id,
                ..Default::default()
            })
            .unwrap();
        }
        let mut c = Catalog::from_preferences(prefs.clone()).unwrap();
        c.replace_history(std::slice::from_ref(&entry)).unwrap();
        assert_eq!(c.entries()[1], CatalogEntry::HistoryOnly(&entry));
        assert_eq!(c.export_preferences().unwrap(), prefs);
    }
}

#[test]
fn independent_id_and_binary_coexist_in_either_order_until_an_actual_collision() {
    let binary = AudioProperties {
        binary: GAME.binary,
        ..Default::default()
    };
    let both = AudioProperties {
        binary: GAME.binary,
        ..RADIO
    };
    let game = ("Skyrim", binary, SHARED);
    let radio = ("Radio", RADIO, AppIdScope::Distinct);
    for order in [[game, radio], [radio, game]] {
        let mut c = Catalog::new([]).unwrap();
        for (label, observed, scope) in order {
            let id = c.discover(label, observed, scope).unwrap();
            c.set_protection(owner(&c, id).membership, true).unwrap();
        }
        let first = c.discover("Game", binary, SHARED).unwrap();
        let second = c.discover("Player", RADIO, AppIdScope::Distinct).unwrap();
        assert_ne!(first, second);
        let before = c.export_preferences().unwrap();
        assert_eq!(c.recognize(both), Recognition::Ambiguous);
        assert_eq!(
            c.discover("Collision", both, AppIdScope::Distinct),
            Err(DiscoveryError::Ambiguous)
        );
        assert_eq!(c.applications().count(), 2);
        assert_eq!(c.export_preferences().unwrap(), before);
        assert_eq!(c.recognize(binary), Recognition::Unique(first));
        assert_eq!(c.recognize(RADIO), Recognition::Unique(second));
    }
}

#[test]
fn missing_binary_cannot_bypass_an_excluded_sibling_with_independent_criteria() {
    let mut prefs = skyrim();
    let shared = AudioProperties {
        app_id: GAME.app_id,
        ..Default::default()
    };
    let members = &mut prefs.applications[0].members;
    members[0].criteria = Criteria::new(shared).unwrap();
    members[1].criteria = Criteria::new(AudioProperties {
        binary: LAUNCHER.binary,
        ..Default::default()
    })
    .unwrap();
    let mut c = Catalog::from_preferences(prefs.clone()).unwrap();
    assert_eq!(
        c.discover("Unknown", shared, SHARED),
        Err(DiscoveryError::InsufficientProperties)
    );
    assert_eq!(
        c.discover("Launcher", LAUNCHER, SHARED),
        Err(DiscoveryError::Ambiguous)
    );
    let id = c.applications().next().unwrap().identities[0].id;
    for observed in [
        shared,
        AudioProperties {
            binary: Some(""),
            ..shared
        },
    ] {
        assert!(c.matching_identities(observed).eq([id]));
        assert_eq!(c.recognize(observed), Recognition::Unconfirmed(id));
        assert_eq!(c.recognize(observed).attributed_identity(), None);
        assert_eq!(
            c.resolve(observed),
            Err(DiscoveryError::InsufficientProperties)
        );
    }
    assert_eq!(c.resolve(LAUNCHER), Err(DiscoveryError::Ambiguous));
    assert_eq!(c.resolve(RADIO), Ok(None));
    assert_eq!(c.resolve(GAME), Ok(Some(id)));
    assert_eq!(c.discover("Game", GAME, SHARED), Ok(id));
    assert_eq!(c.export_preferences().unwrap(), prefs);
}

#[test]
fn a_suggestion_cannot_drop_the_property_that_distinguishes_two_sources() {
    let mut c =
        Catalog::with_criteria([(IdentityId(1), "Game".into(), Criteria::new(GAME).unwrap())])
            .unwrap();
    let other = AudioProperties {
        app_id: Some("another.game"),
        ..GAME
    };
    let id = c.discover("Game", other, SHARED).unwrap();
    assert_eq!(c.criteria(id).unwrap().properties(), other);
    assert_eq!(c.recognize(GAME), Recognition::Unique(IdentityId(1)));
    assert_eq!(c.recognize(other), Recognition::Unique(id));
    assert_eq!(c.applications().count(), 2);
}
