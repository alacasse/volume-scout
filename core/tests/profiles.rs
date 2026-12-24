use volume_scout_core::{
    AppIdScope, AudioProperties, Catalog, Criteria, IdentityId, Inheritance, ProfileKey,
    ProfileScan, ProfileScope, ProfileStatus, SavedProfile,
};

fn saved(key: ProfileKey) -> SavedProfile {
    SavedProfile {
        key,
        scope: None,
        gain: None,
        mute: Some(false),
        channels: Some(vec![1.2, 0.25]),
    }
}

fn id() -> ProfileKey {
    ProfileKey::AppId("Player".into())
}

fn rule(binary: Option<&str>) -> Criteria {
    Criteria::new(AudioProperties {
        app_id: Some("Player"),
        binary,
        ..Default::default()
    })
    .unwrap()
}

#[test]
fn dedicated_scope_and_unique_resolution_are_both_required_and_rechecked() {
    let mut catalog = Catalog::new([]).unwrap();
    let mut profile = saved(id());
    profile.scope = Some(ProfileScope::Dedicated);
    let mut name = saved(ProfileKey::AppName("Player".into()));
    name.scope = Some(ProfileScope::Dedicated);
    let mut notification = saved(ProfileKey::SharedNotification);
    notification.scope = Some(ProfileScope::Shared);
    catalog.update_profiles(ProfileScan::Complete(vec![
        profile.clone(),
        name,
        notification,
    ]));
    assert_eq!(catalog.applications().count(), 0);
    assert!(catalog.profiles().all(|(_, owner)| owner.is_none()));
    let owner = catalog
        .discover("Player", rule(None).properties(), AppIdScope::Distinct)
        .unwrap();
    assert_eq!(
        catalog
            .profiles()
            .map(|(_, owner)| owner)
            .collect::<Vec<_>>(),
        [Some(owner), None, None]
    );
    let selection = catalog.applications().next().unwrap().membership;
    catalog
        .set_inheritance(selection, owner, Inheritance::Exclude)
        .unwrap();
    assert_eq!(catalog.profiles().next().unwrap().1, Some(owner));
    for scope in [None, Some(ProfileScope::Shared)] {
        profile.scope = scope;
        catalog.update_profiles(ProfileScan::Complete(vec![profile.clone()]));
        assert_eq!(catalog.profiles().next(), Some((&profile, None)));
    }
}

#[test]
fn dedicated_profile_cannot_bypass_missing_or_competing_requirements() {
    for rules in [
        vec![rule(Some("Game"))],
        vec![rule(None), rule(Some("Launcher"))],
        vec![rule(None), rule(None)],
    ] {
        let mut catalog = Catalog::with_criteria(
            rules
                .into_iter()
                .enumerate()
                .map(|(i, rule)| (IdentityId(i as u64), "Player".into(), rule)),
        )
        .unwrap();
        let last = catalog.applications().last().unwrap();
        catalog
            .set_inheritance(last.membership, last.identities[0].id, Inheritance::Exclude)
            .unwrap();
        let mut profile = saved(id());
        profile.scope = Some(ProfileScope::Dedicated);
        catalog.update_profiles(ProfileScan::Complete(vec![profile.clone()]));
        assert_eq!(catalog.profiles().next(), Some((&profile, None)));
    }
}

#[test]
fn invalid_and_partial_scans_never_merge_into_complete_profiles() {
    let mut catalog = Catalog::new([]).unwrap();
    let first = saved(id());
    let mut other = saved(ProfileKey::AppName("Player".into()));
    other.gain = Some(1.5);
    other.mute = None;
    other.channels = None;
    assert_eq!(
        catalog.update_profiles(ProfileScan::Partial(vec![first.clone()])),
        ProfileStatus::Unknown
    );
    assert_eq!(catalog.profiles().count(), 0);
    assert_eq!(catalog.partial_profiles(), std::slice::from_ref(&first));
    let complete = vec![other.clone(), first.clone()];
    assert_eq!(
        catalog.update_profiles(ProfileScan::Complete(complete.clone())),
        ProfileStatus::Current
    );
    assert!(catalog.partial_profiles().is_empty());
    let mut bad = first.clone();
    bad.channels = Some(vec![f64::INFINITY]);
    let mut dedicated_role = saved(ProfileKey::MediaRole("Music".into()));
    dedicated_role.scope = Some(ProfileScope::Dedicated);
    for invalid in [
        vec![first.clone(), first],
        vec![saved(ProfileKey::AppId(String::new()))],
        vec![saved(ProfileKey::MediaRole("Notification".into()))],
        vec![saved(ProfileKey::NodeName("invalid\0name".into()))],
        vec![saved(ProfileKey::MediaName(String::new()))],
        vec![dedicated_role],
        vec![bad],
    ] {
        assert_eq!(
            catalog.update_profiles(ProfileScan::Complete(invalid.clone())),
            ProfileStatus::Stale
        );
        assert_eq!(catalog.partial_profiles(), invalid);
        assert_eq!(
            catalog
                .profiles()
                .map(|(p, _)| p.clone())
                .collect::<Vec<_>>(),
            complete
        );
    }
    catalog.update_profiles(ProfileScan::Complete(vec![]));
    assert_eq!(
        catalog.update_profiles(ProfileScan::Partial(vec![other])),
        ProfileStatus::Stale
    );
    assert_eq!(catalog.profiles().count(), 0);
}

#[test]
fn typed_masks_survive_history_replacement_and_profile_refreshes() {
    let mut catalog = Catalog::new([]).unwrap();
    let name = saved(ProfileKey::AppName("Player".into()));
    let scan = ProfileScan::Complete(vec![saved(id()), name.clone()]);
    catalog.update_profiles(scan.clone());
    catalog.restrict_profiles(Some(vec![id()]));
    catalog.replace_history(&[]).unwrap();
    catalog.restrict_profiles(Some(vec![]));
    catalog.update_profiles(scan.clone());
    assert_eq!(catalog.profiles().collect::<Vec<_>>(), [(&name, None)]);
    catalog.restrict_profiles(None);
    catalog.update_profiles(scan);
    assert!(catalog.profile_masks().is_none());
    assert_eq!(catalog.profiles().count(), 0);
    assert_eq!(catalog.profile_status(), ProfileStatus::Current);
}

#[test]
fn application_keys_follow_each_event_and_never_identify_a_profile_owner() {
    use volume_scout_core::{CatalogEntry, HistoryEntry, HistoryKey, application_key};

    let browser = ProfileKey::AppId("browser".into());
    let historical = ProfileKey::AppId("local.codex.playback".into());
    let partial = AudioProperties {
        app_id: Some("browser"),
        name: Some("Chromium"),
        binary: None,
    };
    let profile_only = AudioProperties {
        app_id: Some("local.codex.playback"),
        ..Default::default()
    };
    let history = HistoryEntry {
        key: HistoryKey::AppId("local.codex.playback".into(), AppIdScope::Distinct),
        title: "Previous".into(),
        gain: Some(0.5),
        mute: None,
    };
    let mut profile = saved(historical.clone());
    profile.scope = Some(ProfileScope::Dedicated);
    for binary in ["ChatGPT", "ChatGPT (deleted)"] {
        let mut catalog = Catalog::with_criteria([(
            IdentityId(1),
            "Candidate".into(),
            Criteria::new(profile_only).unwrap(),
        )])
        .unwrap();
        catalog
            .replace_history(std::slice::from_ref(&history))
            .unwrap();
        catalog.restrict_profiles(Some(vec![browser.clone(), historical.clone()]));
        catalog.update_profiles(ProfileScan::Complete(vec![profile.clone()]));
        let first = application_key(partial).unwrap();
        assert_eq!(first, browser);
        catalog.unmask_live_application(&first);
        assert_eq!(catalog.profiles().count(), 0);
        let complete = AudioProperties {
            binary: Some(binary),
            ..partial
        };
        let next = application_key(complete).unwrap();
        assert_eq!(next, historical);
        assert_eq!(catalog.resolve(complete), Ok(None));
        catalog.unmask_live_application(&next);
        assert!(catalog.profile_masks().unwrap().is_empty());
        assert_eq!(catalog.profiles().next(), Some((&profile, None)));
        assert_eq!(catalog.entries()[1], CatalogEntry::HistoryOnly(&history));
    }
}

#[test]
fn application_keys_ignore_empty_fields_and_require_an_exact_signature() {
    use volume_scout_core::application_key;

    let empty = AudioProperties {
        app_id: Some(""),
        name: Some(""),
        binary: Some("ChatGPT"),
    };
    assert_eq!(application_key(empty), None);
    let other = AudioProperties {
        name: Some("chromium"),
        ..empty
    };
    assert_eq!(
        application_key(other),
        Some(ProfileKey::AppName("chromium".into()))
    );
    let browser = AudioProperties {
        app_id: Some("browser"),
        name: Some("Chromium"),
        binary: Some("ChatGPT (deleted) "),
    };
    assert_eq!(
        application_key(browser),
        Some(ProfileKey::AppId("browser".into()))
    );
}
