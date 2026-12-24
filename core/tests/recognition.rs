use volume_scout_core::{
    Activity, AppIdScope, AudioProperties, Catalog, CatalogError, Criteria, CriteriaError,
    DiscoveryError, IdentityId, Inheritance, Playback, PlaybackId, Recognition, RestorationScope,
};

const GAME: IdentityId = IdentityId(1);
const LAUNCHER: IdentityId = IdentityId(2);
const SKYRIM: AudioProperties<'static> = AudioProperties {
    app_id: Some("shared.game"),
    name: Some("Skyrim"),
    binary: Some("SkyrimSE.exe"),
};
const START: AudioProperties<'static> = AudioProperties {
    binary: Some("SkyrimSELauncher.exe"),
    ..SKYRIM
};
const CODEX: AudioProperties<'static> = AudioProperties {
    app_id: Some("local.codex.playback"),
    name: Some("Chromium"),
    binary: Some("ChatGPT"),
};

fn single(criteria: Criteria) -> Catalog {
    Catalog::with_criteria([(GAME, "Display title".into(), criteria)]).unwrap()
}

fn pair(game: Criteria, launcher: Criteria) -> Catalog {
    Catalog::with_criteria([
        (GAME, "Skyrim".into(), game),
        (LAUNCHER, "Skyrim".into(), launcher),
    ])
    .unwrap()
}

fn exclude_launcher(catalog: &mut Catalog) {
    let membership = |id| {
        catalog
            .applications()
            .find(|a| a.identities[0].id == id)
            .unwrap()
            .membership
    };
    let preview = catalog
        .preview_group(LAUNCHER, membership(LAUNCHER), membership(GAME))
        .unwrap();
    let joined = catalog
        .group(preview, Inheritance::Exclude)
        .unwrap()
        .membership;
    catalog.set_protection(joined, true).unwrap();
    assert_eq!(catalog.targets().collect::<Vec<_>>(), [(GAME, 1.0)]);
}

#[test]
fn criteria_require_at_least_one_property_and_reject_empty_fields() {
    assert_eq!(
        Criteria::new(AudioProperties::default()),
        Err(CriteriaError::MissingProperties)
    );
    for (properties, error) in [
        (
            AudioProperties {
                app_id: Some(""),
                ..SKYRIM
            },
            CriteriaError::EmptyAppId,
        ),
        (
            AudioProperties {
                name: Some(""),
                ..SKYRIM
            },
            CriteriaError::EmptyName,
        ),
        (
            AudioProperties {
                binary: Some(""),
                ..SKYRIM
            },
            CriteriaError::EmptyBinary,
        ),
    ] {
        assert_eq!(Criteria::new(properties), Err(error));
    }
    let criteria = Criteria::new(SKYRIM).unwrap();
    assert_eq!(criteria.properties(), SKYRIM);
    assert!(matches!(
        Catalog::with_criteria([
            (GAME, "A".into(), criteria.clone()),
            (GAME, "B".into(), criteria)
        ]),
        Err(CatalogError::DuplicateIdentity(GAME))
    ));
}

#[test]
fn every_required_property_must_match_exactly() {
    let catalog = single(Criteria::new(SKYRIM).unwrap());
    assert_eq!(catalog.recognize(SKYRIM), Recognition::Unique(GAME));
    for observed in [
        AudioProperties {
            app_id: None,
            ..SKYRIM
        },
        AudioProperties {
            name: None,
            ..SKYRIM
        },
        AudioProperties {
            binary: None,
            ..SKYRIM
        },
        AudioProperties {
            app_id: Some("Shared.game"),
            ..SKYRIM
        },
        AudioProperties {
            name: Some("skyrim"),
            ..SKYRIM
        },
        AudioProperties {
            binary: Some("skyrimse.exe"),
            ..SKYRIM
        },
        AudioProperties {
            binary: Some("SkyrimSE.exe (deleted)"),
            ..SKYRIM
        },
        START,
    ] {
        assert_eq!(catalog.recognize(observed), Recognition::NoMatch);
    }
    let literal = AudioProperties {
        binary: Some("*"),
        ..Default::default()
    };
    let catalog = single(Criteria::new(literal).unwrap());
    assert_eq!(catalog.recognize(SKYRIM), Recognition::NoMatch);
    assert_eq!(catalog.recognize(literal), Recognition::Unique(GAME));
}

#[test]
fn suggestions_prefer_a_known_distinct_id_and_ignore_empty_observations() {
    let observed = AudioProperties {
        app_id: Some("game.only"),
        ..SKYRIM
    };
    let id = AudioProperties {
        app_id: observed.app_id,
        ..Default::default()
    };
    let criteria = Criteria::suggest(observed, AppIdScope::Distinct).unwrap();
    assert_eq!(criteria.properties(), id);
    let catalog = single(criteria);
    assert_eq!(catalog.recognize(id), Recognition::Unique(GAME));
    assert_eq!(catalog.recognize(observed), Recognition::Unique(GAME));
    assert_eq!(catalog.recognize(SKYRIM), Recognition::NoMatch);
    assert_eq!(Criteria::suggest(id, AppIdScope::SharedOrUnknown), None);
    let empty = AudioProperties {
        app_id: Some(""),
        name: Some(""),
        binary: None,
    };
    assert_eq!(Criteria::suggest(empty, AppIdScope::Distinct), None);
    let binary = AudioProperties {
        binary: SKYRIM.binary,
        ..empty
    };
    let catalog = single(Criteria::suggest(binary, AppIdScope::Distinct).unwrap());
    assert_eq!(catalog.recognize(SKYRIM), Recognition::Unique(GAME));
    assert_eq!(catalog.recognize(START), Recognition::NoMatch);
}

#[test]
fn skyrim_and_excluded_launcher_remain_distinct_despite_shared_id_and_name() {
    let suggest = |p| Criteria::suggest(p, AppIdScope::SharedOrUnknown).unwrap();
    let mut catalog = pair(suggest(SKYRIM), suggest(START));
    exclude_launcher(&mut catalog);
    let game = AudioProperties {
        app_id: None,
        ..SKYRIM
    };
    assert_eq!(catalog.criteria(GAME).unwrap().properties(), game);
    assert_eq!(catalog.recognize(game), Recognition::Unique(GAME));
    assert_eq!(catalog.recognize(START), Recognition::Unique(LAUNCHER));
    let homonym = AudioProperties {
        binary: Some("Other.exe"),
        ..SKYRIM
    };
    assert_eq!(catalog.recognize(homonym), Recognition::NoMatch);
    assert_eq!(
        catalog.recognize(AudioProperties {
            binary: None,
            ..SKYRIM
        }),
        Recognition::NoMatch
    );
}

#[test]
fn an_inactive_or_excluded_match_blocks_even_a_more_specific_match() {
    let broad = Criteria::new(AudioProperties {
        app_id: SKYRIM.app_id,
        ..Default::default()
    })
    .unwrap();
    let exact = Criteria::new(START).unwrap();
    for mut catalog in [
        pair(broad.clone(), exact.clone()),
        pair(exact.clone(), broad),
        pair(exact.clone(), exact),
    ] {
        catalog.replace_playbacks(Some(vec![])).unwrap();
        assert_eq!(catalog.recognize(START), Recognition::Ambiguous);
        exclude_launcher(&mut catalog);
        assert_eq!(catalog.recognize(START), Recognition::Ambiguous);
        assert_eq!(catalog.recognize(START).attributed_identity(), None);
        catalog.set_suspended(true);
        assert_eq!(catalog.recognize(START), Recognition::Ambiguous);
    }
}

#[test]
fn a_name_only_candidate_cannot_supply_an_identity_but_counts_in_collisions() {
    let name = AudioProperties {
        name: SKYRIM.name,
        ..Default::default()
    };
    let weak = Criteria::suggest(name, AppIdScope::SharedOrUnknown).unwrap();
    let catalog = single(weak.clone());
    let result = catalog.recognize(SKYRIM);
    assert_eq!(result, Recognition::NameOnly(GAME));
    assert_eq!(result.attributed_identity(), None);
    assert_eq!(
        catalog.recognize(AudioProperties {
            name: Some("Display title"),
            ..name
        }),
        Recognition::NoMatch
    );
    let catalog = pair(weak, Criteria::new(START).unwrap());
    assert_eq!(catalog.recognize(START), Recognition::Ambiguous);
    assert_eq!(catalog.recognize(SKYRIM), Recognition::NameOnly(GAME));
}

#[test]
fn separate_openings_can_share_an_identity_but_a_profile_cannot_supply_it() {
    let mut catalog = single(Criteria::new(SKYRIM).unwrap());
    let playback = |id, properties| Playback {
        id: PlaybackId(id),
        identity: catalog.recognize(properties).attributed_identity(),
        scope: Some(RestorationScope::Shared("Notification".into())),
        gain: Some(0.25),
        ceiling: None,
        mute: None,
        channels: None,
    };
    let first = playback(1, SKYRIM);
    let second = playback(2, SKYRIM);
    let unknown = playback(3, AudioProperties::default());
    assert_eq!(
        (first.identity, second.identity, unknown.identity),
        (Some(GAME), Some(GAME), None)
    );
    catalog
        .replace_playbacks(Some(vec![first.clone(), second.clone(), unknown.clone()]))
        .unwrap();
    assert_eq!(
        catalog.applications().next().unwrap().activity,
        Activity::Active(&[first, second])
    );
    assert_eq!(catalog.unattributed().unwrap(), &[unknown]);
    assert_eq!(catalog.recognize(SKYRIM), Recognition::Unique(GAME));
}

#[test]
fn a_profile_only_match_is_a_candidate_even_with_more_observed_fields() {
    let profile = AudioProperties {
        app_id: CODEX.app_id,
        ..Default::default()
    };
    let catalog = single(Criteria::new(profile).unwrap());
    for observed in [profile, CODEX] {
        assert!(catalog.matching_identities(observed).eq([GAME]));
        assert_eq!(catalog.recognize(observed), Recognition::Unconfirmed(GAME));
        assert_eq!(catalog.recognize(observed).attributed_identity(), None);
        assert_eq!(
            catalog.resolve(observed),
            Err(DiscoveryError::InsufficientProperties)
        );
    }
}

#[test]
fn codex_requires_chromium_and_one_of_the_two_known_binaries() {
    let deleted = AudioProperties {
        app_id: None,
        binary: Some("ChatGPT (deleted)"),
        ..CODEX
    };
    let rule = Criteria::suggest(CODEX, AppIdScope::Distinct).unwrap();
    assert_eq!(
        Criteria::suggest(deleted, AppIdScope::SharedOrUnknown),
        Some(rule.clone())
    );
    let catalog = single(rule);
    assert_eq!(catalog.recognize(CODEX), Recognition::Unique(GAME));
    assert_eq!(catalog.recognize(deleted), Recognition::Unique(GAME));
    let dedicated = AudioProperties {
        app_id: CODEX.app_id,
        ..Default::default()
    };
    assert_eq!(Criteria::suggest(dedicated, AppIdScope::Distinct), None);
    for other in [
        dedicated,
        AudioProperties {
            name: None,
            ..CODEX
        },
        AudioProperties {
            name: Some("Other"),
            ..CODEX
        },
        AudioProperties {
            binary: None,
            ..CODEX
        },
        AudioProperties {
            binary: Some("chromium"),
            ..CODEX
        },
        AudioProperties {
            binary: Some("chatgpt"),
            ..CODEX
        },
        AudioProperties {
            binary: Some("ChatGPT (deleted) "),
            ..CODEX
        },
    ] {
        assert_eq!(catalog.recognize(other), Recognition::NoMatch);
    }
}

#[test]
fn codex_exception_preserves_explicit_id_and_never_applies_to_binary_alone() {
    let deleted = AudioProperties {
        binary: Some("ChatGPT (deleted)"),
        ..CODEX
    };
    let catalog = single(Criteria::new(CODEX).unwrap());
    assert_eq!(catalog.recognize(deleted), Recognition::Unique(GAME));
    assert_eq!(
        catalog.recognize(AudioProperties {
            app_id: None,
            ..deleted
        }),
        Recognition::NoMatch
    );
    let binary = AudioProperties {
        binary: CODEX.binary,
        ..Default::default()
    };
    let catalog = single(Criteria::new(binary).unwrap());
    assert_eq!(catalog.recognize(deleted), Recognition::NoMatch);
    let other = AudioProperties {
        name: Some("Other"),
        ..CODEX
    };
    let catalog = single(Criteria::new(other).unwrap());
    assert_eq!(
        catalog.recognize(AudioProperties {
            name: other.name,
            ..deleted
        }),
        Recognition::NoMatch
    );
}
