use super::{Compatibility, Signature, codex};
use crate::{
    AppIdScope, ApplicationPreference, AudioProperties, Catalog, Criteria, DiscoveryError,
    Inheritance, MemberPreference, PreferenceError, Preferences, ProfileKey, Recognition,
};

const STUDIO: Signature = Signature {
    id: "studio",
    name: "Player",
    binary: "alpha",
    alias: "beta",
    prefer_signature: false,
    insufficient_id: None,
    visibility_id: None,
};
const PLAYER: AudioProperties<'static> = AudioProperties {
    app_id: Some("player.id"),
    name: Some("Player"),
    binary: Some("beta"),
};
const DELETED: AudioProperties<'static> = AudioProperties {
    app_id: Some("browser"),
    name: Some("Chromium"),
    binary: Some("ChatGPT (deleted)"),
};
const SHARED: AppIdScope = AppIdScope::SharedOrUnknown;

fn group(members: &[(AudioProperties<'_>, Inheritance)]) -> Preferences {
    Preferences {
        suspended: false,
        applications: vec![ApplicationPreference {
            key: "group".into(),
            favorite: true,
            label: None,
            protection: Default::default(),
            members: members
                .iter()
                .map(|&(properties, inheritance)| MemberPreference {
                    label: "Member".into(),
                    criteria: Criteria::new(properties).unwrap(),
                    inheritance,
                })
                .collect(),
        }],
    }
}

#[test]
fn removing_aliases_would_bypass_an_exclusion_even_with_a_missing_name() {
    let binary = AudioProperties {
        binary: DELETED.binary,
        ..Default::default()
    };
    let canonical = AudioProperties {
        app_id: None,
        binary: Some("ChatGPT"),
        ..DELETED
    };
    let preferences = group(&[
        (binary, Inheritance::Inherit),
        (canonical, Inheritance::Exclude),
    ]);
    let generic = Compatibility::GENERIC.restore(preferences.clone()).unwrap();
    let mut catalog = Catalog::from_preferences(preferences.clone()).unwrap();
    let members = catalog.applications().next().unwrap().identities;
    let direct = members[0].id;
    let excluded = members[1].id;
    assert!(catalog.matching_identities(DELETED).eq([direct, excluded]));
    assert!(catalog.matching_identities(binary).eq([direct]));
    assert_eq!(catalog.recognize(binary), Recognition::Unconfirmed(direct));
    for (properties, error) in [
        (DELETED, DiscoveryError::Ambiguous),
        (binary, DiscoveryError::InsufficientProperties),
    ] {
        assert_eq!(catalog.resolve(properties), Err(error));
        assert_eq!(catalog.discover("App", properties, SHARED), Err(error));
        assert_eq!(
            generic.resolve(properties),
            Ok(Some(
                generic.applications().next().unwrap().identities[0].id
            ))
        );
    }
    assert_eq!(catalog.export_preferences().unwrap(), preferences);
}

#[test]
fn independent_additions_compose_in_either_order_and_leave_other_apps_alone() {
    let studio = Compatibility::compose(&[STUDIO]).unwrap();
    let both = Compatibility::compose(&[STUDIO, codex::SIGNATURE]).unwrap();
    let reversed = Compatibility::compose(&[codex::SIGNATURE, STUDIO]).unwrap();
    for (selection, supports_studio, supports_codex) in [
        (Compatibility::GENERIC, false, false),
        (studio, true, false),
        (Compatibility::product(), false, true),
        (both, true, true),
        (reversed, true, true),
    ] {
        let mut catalog = selection.with_criteria([]).unwrap();
        for (observed, other, alias) in [
            (PLAYER, "alpha", supports_studio),
            (DELETED, "ChatGPT", supports_codex),
            (
                AudioProperties {
                    name: Some("Unrelated"),
                    ..DELETED
                },
                "ChatGPT",
                false,
            ),
        ] {
            let id = catalog.discover("Player", observed, SHARED).unwrap();
            let alternate = AudioProperties {
                binary: Some(other),
                ..observed
            };
            assert_eq!(catalog.resolve(alternate), Ok(alias.then_some(id)));
        }
        let suggested = selection.suggest(DELETED, AppIdScope::Distinct).unwrap();
        assert_eq!(
            suggested.properties().app_id,
            (!supports_codex).then_some("browser")
        );
        assert_eq!(
            suggested.properties().binary,
            supports_codex.then_some("ChatGPT")
        );
        assert_eq!(
            selection.application_key(PLAYER),
            Some(ProfileKey::AppId("player.id".into()))
        );
        let key = if supports_codex {
            "local.codex.playback"
        } else {
            "browser"
        };
        assert_eq!(
            selection.application_key(DELETED),
            Some(ProfileKey::AppId(key.into()))
        );
    }
}

#[test]
fn the_same_selection_checks_duplicates_on_restore_preview_and_export() {
    let first = AudioProperties {
        binary: Some("alpha"),
        ..PLAYER
    };
    let prefs = group(&[
        (first, Inheritance::Inherit),
        (PLAYER, Inheritance::Exclude),
    ]);
    let studio = Compatibility::compose(&[STUDIO]).unwrap();
    let duplicate = PreferenceError::DuplicateCriteria {
        application: 0,
        member: 1,
        first_application: 0,
        first_member: 0,
    };
    assert_eq!(
        studio.validation_errors(&prefs),
        std::slice::from_ref(&duplicate)
    );
    assert_eq!(studio.restore(prefs.clone()).err(), Some(duplicate));
    let catalog = Catalog::from_preferences(prefs.clone()).unwrap();
    assert_eq!(catalog.export_preferences().unwrap(), prefs);

    let mut separate = studio
        .with_criteria([first, PLAYER].into_iter().enumerate().map(|(i, p)| {
            (
                crate::IdentityId(i as u64),
                "App".into(),
                Criteria::new(p).unwrap(),
            )
        }))
        .unwrap();
    let ids: Vec<_> = separate.applications().map(|app| app.id).collect();
    separate.set_favorite(ids[0], true).unwrap();
    let error = PreferenceError::DuplicateCriteria {
        application: 1,
        member: 0,
        first_application: 0,
        first_member: 0,
    };
    assert_eq!(separate.preview_favorite(ids[1], true), Err(error.clone()));
    separate.set_favorite(ids[1], true).unwrap();
    assert_eq!(separate.export_preferences(), Err(error));
}

#[test]
fn an_alias_can_block_both_discovery_suggestions_without_a_direct_match() {
    let binary = AudioProperties {
        binary: Some("alpha"),
        ..Default::default()
    };
    let prefs = group(&[(binary, Inheritance::Exclude)]);
    let mut generic = Compatibility::GENERIC.restore(prefs.clone()).unwrap();
    assert!(generic.discover("Player", PLAYER, SHARED).is_ok());

    let studio = Compatibility::compose(&[STUDIO]).unwrap();
    let mut catalog = studio.restore(prefs.clone()).unwrap();
    assert_eq!(catalog.resolve(PLAYER), Ok(None));
    assert_eq!(
        catalog.discover("Player", PLAYER, SHARED),
        Err(DiscoveryError::Ambiguous)
    );
    assert_eq!(catalog.applications().count(), 1);
    assert_eq!(catalog.export_preferences().unwrap(), prefs);
}

#[test]
fn missing_duplicate_and_conflicting_registrations_never_select_a_subset() {
    const DUPLICATE_ID: Signature = Signature {
        name: "Unrelated",
        ..STUDIO
    };
    const CONFLICT: Signature = Signature {
        id: "other",
        binary: "beta",
        alias: "gamma",
        visibility_id: Some("other.id"),
        ..STUDIO
    };
    assert!(Compatibility::compose(&[]).is_err());
    assert!(Compatibility::compose(&[STUDIO, DUPLICATE_ID]).is_err());
    assert!(Compatibility::compose(&[STUDIO, CONFLICT]).is_err());
    assert!(Compatibility::compose(&[CONFLICT, STUDIO]).is_err());
    assert!(Compatibility::GENERIC.with_criteria([]).is_ok());
}
