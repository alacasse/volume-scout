use volume_scout_core::{
    AppIdScope, ApplicationPreference, AudioProperties, Catalog, Criteria, DiscoveryError,
    IdentityId, MemberPreference, PreferenceError, Preferences, Recognition,
};

fn application(key: &str, properties: AudioProperties<'_>) -> ApplicationPreference {
    ApplicationPreference {
        key: key.into(),
        label: None,
        favorite: false,
        members: vec![MemberPreference {
            label: "Same title".into(),
            criteria: Criteria::new(properties).unwrap(),
        }],
    }
}

fn pair() -> Preferences {
    Preferences {
        applications: ["one", "two"]
            .map(|key| {
                application(
                    key,
                    AudioProperties {
                        app_id: Some(key),
                        ..Default::default()
                    },
                )
            })
            .into(),
    }
}

fn rejects(snapshot: Preferences, expected: PreferenceError) {
    assert_eq!(snapshot.validate(), Err(expected.clone()));
    assert_eq!(Catalog::from_preferences(snapshot).err(), Some(expected));
}

#[test]
fn invalid_application_rejects_the_whole_snapshot_with_its_position() {
    let mut duplicate = pair();
    duplicate.applications[1].key = "one".into();
    rejects(
        duplicate,
        PreferenceError::DuplicateKey {
            application: 1,
            first: 0,
        },
    );
    let mut blank = pair();
    blank.applications[1].key = " ".into();
    rejects(blank, PreferenceError::EmptyKey { application: 1 });
    let mut empty = pair();
    empty.applications[1].members.clear();
    rejects(empty, PreferenceError::EmptyGroup { application: 1 });
}

#[test]
fn duplicated_requirements_include_codex_aliases_but_preserve_distinct_constraints() {
    let codex = AudioProperties {
        name: Some("Chromium"),
        binary: Some("ChatGPT"),
        app_id: None,
    };
    let deleted = AudioProperties {
        binary: Some("ChatGPT (deleted)"),
        ..codex
    };
    let mut snapshot = Preferences {
        applications: vec![application("first", codex), application("second", deleted)],
    };
    rejects(
        snapshot.clone(),
        PreferenceError::DuplicateCriteria {
            application: 1,
            member: 0,
            first_application: 0,
            first_member: 0,
        },
    );
    let same = snapshot.applications[0].members[0].clone();
    snapshot.applications[0].members.push(same);
    rejects(
        snapshot.clone(),
        PreferenceError::DuplicateCriteria {
            application: 0,
            member: 1,
            first_application: 0,
            first_member: 0,
        },
    );
    snapshot.applications[0].members.pop();
    let with_id = AudioProperties {
        app_id: Some("another.id"),
        ..deleted
    };
    snapshot.applications[1].members[0].criteria = Criteria::new(with_id).unwrap();
    let catalog = Catalog::from_preferences(snapshot.clone()).unwrap();
    assert_eq!(catalog.export_preferences().unwrap(), snapshot);
    assert_eq!(catalog.recognize(with_id), Recognition::Ambiguous);
    // The second member's explicit ID is missing. There is exactly
    // one direct match, but no safe attribution until the ID is known.
    let first = catalog.applications().next().unwrap().identities[0].id;
    assert!(catalog.matching_identities(deleted).eq([first]));
    assert_eq!(catalog.recognize(deleted), Recognition::Unconfirmed(first));
    assert_eq!(
        catalog.resolve(deleted),
        Err(DiscoveryError::InsufficientProperties)
    );
    assert_eq!(
        catalog.resolve(AudioProperties {
            app_id: Some("other"),
            ..deleted
        }),
        Ok(Some(first))
    );
}

#[test]
fn a_dedicated_profile_alone_cannot_enter_or_leave_as_preferences() {
    let profile = AudioProperties {
        app_id: Some("local.codex.playback"),
        ..Default::default()
    };
    let invalid = Preferences {
        applications: vec![application("codex", profile)],
    };
    let error = PreferenceError::ProfileOnly {
        application: 0,
        member: 0,
    };
    rejects(invalid, error.clone());
    let mut c = Catalog::with_criteria([(
        IdentityId(1),
        "Codex".into(),
        Criteria::new(profile).unwrap(),
    )])
    .unwrap();
    let id = c.applications().next().unwrap().id;
    assert_eq!(c.preview_favorite(id, true), Err(error.clone()));
    c.set_favorite(id, true).unwrap();
    assert_eq!(c.export_preferences(), Err(error));
    assert_eq!(
        c.discover("Codex", profile, AppIdScope::Distinct),
        Err(DiscoveryError::InsufficientProperties)
    );
    assert_eq!(c.recognize(profile).attributed_identity(), None);
}

#[test]
fn export_reports_missing_criteria_for_customized_applications() {
    let mut c = Catalog::new([(IdentityId(7), "Guest".into())]).unwrap();
    let id = c.applications().next().unwrap().id;
    c.set_favorite(id, false).unwrap();
    assert_eq!(c.export_preferences().unwrap(), Preferences::default());
    c.set_favorite(id, true).unwrap();
    assert_eq!(
        c.export_preferences(),
        Err(PreferenceError::MissingCriteria {
            key: "guest".into(),
            identity: IdentityId(7),
        })
    );
    assert!(c.applications().next().unwrap().favorite);
}

#[test]
fn all_independent_preference_errors_are_reported_together() {
    let mut snapshot = pair();
    snapshot.applications[0].key.clear();
    snapshot.applications[1].key.clear();
    snapshot.applications[1].members = snapshot.applications[0].members.clone();
    assert_eq!(
        snapshot.validation_errors(),
        [
            PreferenceError::EmptyKey { application: 0 },
            PreferenceError::EmptyKey { application: 1 },
            PreferenceError::DuplicateKey {
                application: 1,
                first: 0
            },
            PreferenceError::DuplicateCriteria {
                application: 1,
                member: 0,
                first_application: 0,
                first_member: 0,
            },
        ]
    );
    rejects(snapshot, PreferenceError::EmptyKey { application: 0 });
}
