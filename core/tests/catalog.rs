use volume_scout_core::{
    Activity, Catalog, CatalogError, IdentityId, Playback, PlaybackId, RestorationScope,
};

const BELL: IdentityId = IdentityId(10);
const OTHER: IdentityId = IdentityId(20);

fn bell_catalog() -> Catalog {
    Catalog::new([(BELL, "Bell".into())]).unwrap()
}

fn playback(id: u64, identity: Option<IdentityId>, gain: Option<f64>) -> Playback {
    Playback {
        id: PlaybackId(id),
        identity,
        gain,
        ceiling: None,
        mute: None,
        channels: None,
        scope: None,
    }
}

#[test]
fn closing_one_playback_preserves_the_other() {
    let mut catalog = bell_catalog();
    let a = Playback {
        mute: Some(true),
        channels: Some(vec![0.75, 0.25]),
        scope: Some(RestorationScope::Dedicated("bell".into())),
        ..playback(1, Some(BELL), Some(0.5))
    };
    let b = playback(2, Some(BELL), Some(0.125));
    let both = vec![a.clone(), b.clone()];
    catalog.replace_playbacks(Some(both.clone())).unwrap();

    let apps: Vec<_> = catalog.applications().collect();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].identities[0].id, BELL);
    assert_eq!(apps[0].activity, Activity::Active(&both));
    assert_eq!(catalog.playback(a.id), Some(&a));
    assert_eq!(catalog.playback(b.id), Some(&b));
    let id = apps[0].id;

    catalog.replace_playbacks(Some(vec![a.clone()])).unwrap();
    let remaining = catalog.active_or_favorite().next().unwrap();
    assert_eq!(remaining.id, id);
    assert_eq!(
        remaining.activity,
        Activity::Active(std::slice::from_ref(&a))
    );
    assert_eq!(catalog.playback(a.id), Some(&a));
    assert_eq!(catalog.playback(b.id), None);
}

#[test]
fn shared_scope_and_label_do_not_identify_a_sender() {
    let mut catalog = Catalog::new([(BELL, "Bell".into()), (OTHER, "Bell".into())]).unwrap();
    let notification = |id, identity| Playback {
        scope: Some(RestorationScope::Shared("Notification".into())),
        ..playback(id, identity, None)
    };
    let a = notification(1, Some(BELL));
    let b = notification(2, Some(OTHER));
    let anonymous = notification(3, None);
    let unknown = notification(4, Some(IdentityId(30)));
    catalog
        .replace_playbacks(Some(vec![
            b.clone(),
            anonymous.clone(),
            a.clone(),
            unknown.clone(),
        ]))
        .unwrap();

    let apps: Vec<_> = catalog.active_or_favorite().collect();
    assert_eq!(apps.len(), 2);
    let bell = apps
        .iter()
        .find(|app| app.identities[0].id == BELL)
        .unwrap();
    let other = apps
        .iter()
        .find(|app| app.identities[0].id == OTHER)
        .unwrap();
    assert_eq!((bell.label, other.label), ("Bell", "Bell"));
    assert_ne!(bell.id, other.id);
    assert_eq!(bell.activity, Activity::Active(&[a]));
    assert_eq!(other.activity, Activity::Active(&[b]));
    assert_eq!(catalog.playback(anonymous.id), Some(&anonymous));
    assert_eq!(
        catalog.unattributed(),
        Some([anonymous, unknown].as_slice())
    );

    catalog.set_favorite(other.id, true).unwrap();
    catalog.replace_playbacks(Some(vec![])).unwrap();
    assert_eq!(catalog.applications().count(), 2);
    assert_eq!(
        catalog
            .active_or_favorite()
            .map(|app| app.identities[0].id)
            .collect::<Vec<_>>(),
        [OTHER]
    );
    assert_eq!(catalog.unattributed(), Some([].as_slice()));
}

#[test]
fn favorite_survives_last_close_without_duplication() {
    let mut catalog = bell_catalog();
    let id = catalog.applications().next().unwrap().id;
    catalog
        .replace_playbacks(Some(vec![playback(1, Some(BELL), None)]))
        .unwrap();
    assert_eq!(catalog.active_or_favorite().count(), 1);
    catalog.set_favorite(id, true).unwrap();
    assert_eq!(catalog.active_or_favorite().count(), 1);

    catalog.replace_playbacks(Some(vec![])).unwrap();
    let favorite = catalog.active_or_favorite().next().unwrap();
    assert_eq!(favorite.id, id);
    assert!(favorite.favorite);
    assert_eq!(favorite.activity, Activity::Inactive);

    catalog.set_favorite(id, false).unwrap();
    assert_eq!(catalog.active_or_favorite().count(), 0);
    let known = catalog.applications().next().unwrap();
    assert_eq!(known.id, id);
    assert!(!known.favorite);
}

#[test]
fn losing_visibility_does_not_confirm_closure() {
    let mut catalog = Catalog::new([(BELL, "Bell".into()), (OTHER, "Other".into())]).unwrap();
    assert!(
        catalog
            .applications()
            .all(|app| app.activity == Activity::Unknown)
    );
    let a = playback(1, Some(BELL), Some(0.5));
    catalog
        .replace_playbacks(Some(vec![a.clone(), playback(2, Some(OTHER), None)]))
        .unwrap();
    let id = catalog
        .applications()
        .find(|app| app.identities[0].id == BELL)
        .unwrap()
        .id;
    catalog.set_favorite(id, true).unwrap();
    assert_eq!(catalog.active_or_favorite().count(), 2);

    catalog.replace_playbacks(None).unwrap();
    assert_eq!(catalog.playback(a.id), None);
    assert_eq!(catalog.unattributed(), None);
    assert!(
        catalog
            .applications()
            .all(|app| app.activity == Activity::Unknown)
    );
    assert_eq!(
        catalog
            .active_or_favorite()
            .map(|app| app.id)
            .collect::<Vec<_>>(),
        [id]
    );

    catalog.replace_playbacks(Some(vec![])).unwrap();
    assert!(
        catalog
            .applications()
            .all(|app| app.activity == Activity::Inactive)
    );
    assert_eq!(catalog.active_or_favorite().next().unwrap().id, id);
}

#[test]
fn unknown_application_is_refused_without_mutation() {
    let mut catalog = bell_catalog();
    let other = Catalog::new([(OTHER, "Bell".into())]).unwrap();
    let unknown = other.applications().next().unwrap().id;
    let id = catalog.applications().next().unwrap().id;
    catalog.set_favorite(id, true).unwrap();
    let a = playback(1, Some(BELL), Some(0.125));
    catalog.replace_playbacks(Some(vec![a.clone()])).unwrap();

    assert_eq!(
        catalog.set_favorite(unknown, false),
        Err(CatalogError::UnknownApplication(unknown))
    );
    assert_eq!(catalog.applications().count(), 1);
    let app = catalog.applications().next().unwrap();
    assert_eq!(app.id, id);
    assert!(app.favorite);
    assert_eq!(app.activity, Activity::Active(&[a]));
}

#[test]
fn duplicate_references_are_refused_atomically() {
    assert!(matches!(
        Catalog::new([(BELL, "Bell".into()), (BELL, "Other".into())]),
        Err(CatalogError::DuplicateIdentity(BELL))
    ));
    let mut catalog = bell_catalog();
    let a = playback(1, Some(BELL), Some(0.5));
    catalog.replace_playbacks(Some(vec![a.clone()])).unwrap();
    let duplicate = vec![
        playback(2, None, None),
        playback(2, Some(BELL), Some(0.125)),
    ];
    assert_eq!(
        catalog.replace_playbacks(Some(duplicate)),
        Err(CatalogError::DuplicatePlayback(PlaybackId(2)))
    );
    assert_eq!(catalog.playback(a.id), Some(&a));
    assert_eq!(catalog.playback(PlaybackId(2)), None);
    assert_eq!(catalog.unattributed(), Some([].as_slice()));
}
