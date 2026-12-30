use volume_scout_core::{
    Activity, Application, Catalog, CatalogError, IdentityId, Membership, Playback, PlaybackId,
    RestorationScope,
};

const GAME: IdentityId = IdentityId(2);
const LAUNCHER: IdentityId = IdentityId(1);
const OTHER: IdentityId = IdentityId(3);

fn game_catalog() -> Catalog {
    Catalog::new([(GAME, "Skyrim".into()), (LAUNCHER, "Launcher".into())]).unwrap()
}

fn three_apps() -> Catalog {
    Catalog::new([
        (GAME, "Skyrim".into()),
        (LAUNCHER, "Launcher".into()),
        (OTHER, "Other".into()),
    ])
    .unwrap()
}

fn owner(catalog: &Catalog, id: IdentityId) -> Application<'_> {
    let mut matches = catalog
        .applications()
        .filter(|app| app.identities.iter().any(|m| m.id == id));
    let app = matches.next().unwrap();
    assert!(matches.next().is_none());
    app
}

fn group_into(
    catalog: &mut Catalog,
    identity: IdentityId,
    source: Membership,
    destination: Membership,
) -> Result<Application<'_>, CatalogError> {
    let preview = catalog.preview_group(identity, source, destination)?;
    catalog.group(preview)
}

fn detach(
    catalog: &mut Catalog,
    identity: IdentityId,
    source: Membership,
    favorite: bool,
) -> Result<Application<'_>, CatalogError> {
    let preview = catalog.preview_separation(identity, source)?;
    catalog.separate(preview, favorite)
}

fn playback(id: u64, identity: IdentityId) -> Playback {
    Playback {
        id: PlaybackId(id),
        identity: Some(identity),
        gain: Some(0.25),
        ceiling: None,
        mute: Some(true),
        channels: Some(vec![0.5, 0.75]),
        scope: Some(RestorationScope::Shared("Notification".into())),
    }
}

#[test]
fn launcher_activity_follows_the_group_across_snapshots() {
    let mut catalog = game_catalog();
    let game = owner(&catalog, GAME);
    let (id, destination) = (game.id, game.membership);
    let source = owner(&catalog, LAUNCHER).membership;
    let launcher = playback(1, LAUNCHER);
    catalog
        .replace_playbacks(Some(vec![launcher.clone()]))
        .unwrap();

    let group = group_into(&mut catalog, LAUNCHER, source, destination).unwrap();
    assert_eq!((group.id, group.label), (id, "Skyrim"));
    assert_eq!(group.identities.len(), 2);
    assert!(!group.favorite);
    assert_eq!(group.activity, Activity::Active(&[launcher]));
    let membership = group.membership;
    assert_eq!(catalog.applications().count(), 1);
    assert_eq!(catalog.active_or_favorite().count(), 1);

    catalog.replace_playbacks(None).unwrap();
    assert_eq!(owner(&catalog, GAME).activity, Activity::Unknown);
    assert_eq!(catalog.active_or_favorite().count(), 0);
    let reopened = playback(2, LAUNCHER);
    catalog
        .replace_playbacks(Some(vec![reopened.clone()]))
        .unwrap();
    let current = owner(&catalog, LAUNCHER);
    assert_eq!(current.membership, membership);
    assert_eq!(current.id, id);
    assert_eq!(current.activity, Activity::Active(&[reopened]));
    catalog.replace_playbacks(Some(vec![])).unwrap();
    assert_eq!(owner(&catalog, GAME).activity, Activity::Inactive);
    assert_eq!(catalog.applications().count(), 1);
}

#[test]
fn separation_preserves_each_playback_and_the_game_favorite() {
    let mut catalog = game_catalog();
    let game = owner(&catalog, GAME).id;
    catalog.set_favorite(game, true).unwrap();
    let a = playback(1, LAUNCHER);
    let b = Playback {
        gain: Some(0.125),
        mute: Some(false),
        channels: Some(vec![1.0, 1.0]),
        scope: Some(RestorationScope::Dedicated("game".into())),
        ..playback(2, GAME)
    };
    let c = Playback {
        scope: None,
        gain: None,
        ..playback(3, LAUNCHER)
    };
    let unknown = playback(4, OTHER);
    catalog
        .replace_playbacks(Some(vec![a.clone(), b.clone(), c.clone(), unknown.clone()]))
        .unwrap();
    let source = owner(&catalog, LAUNCHER).membership;
    let destination = owner(&catalog, GAME).membership;
    let group = group_into(&mut catalog, LAUNCHER, source, destination).unwrap();
    assert!(group.favorite);
    let Activity::Active(open) = group.activity else {
        panic!("expected active group")
    };
    assert_eq!(open.len(), 3);
    for p in [&a, &b, &c] {
        assert!(open.contains(p));
    }

    let membership = group.membership;
    assert_eq!(
        detach(&mut catalog, OTHER, membership, true),
        Err(CatalogError::UnknownIdentity(OTHER))
    );
    let detached = detach(&mut catalog, LAUNCHER, membership, false).unwrap();
    assert!(!detached.favorite);
    assert_ne!(detached.id, game);
    assert_eq!(detached.label, "Launcher");
    assert_eq!(detached.activity, Activity::Active(&[a.clone(), c.clone()]));
    assert_eq!(catalog.applications().count(), 2);
    assert_eq!(owner(&catalog, LAUNCHER).identities.len(), 1);
    let remaining = owner(&catalog, GAME);
    assert_eq!(remaining.id, game);
    assert!(remaining.favorite);
    assert_eq!(
        remaining.activity,
        Activity::Active(std::slice::from_ref(&b))
    );
    assert_eq!(catalog.unattributed(), Some(std::slice::from_ref(&unknown)));
    for p in [&a, &b, &c, &unknown] {
        assert_eq!(catalog.playback(p.id), Some(p));
    }
}

#[test]
fn launcher_star_is_retained_and_detached_choice_is_independent() {
    let mut catalog = game_catalog();
    let launcher = owner(&catalog, LAUNCHER);
    let (old_id, source) = (launcher.id, launcher.membership);
    let destination = owner(&catalog, GAME).membership;
    let join = catalog
        .preview_group(LAUNCHER, source, destination)
        .unwrap();
    assert_eq!(join.identity(), LAUNCHER);
    catalog.set_favorite(old_id, true).unwrap();
    let group = catalog.group(join).unwrap();
    assert!(group.favorite);
    let (id, membership) = (group.id, group.membership);
    let split = catalog.preview_separation(LAUNCHER, membership).unwrap();
    assert_eq!(split.identity(), LAUNCHER);
    catalog.set_favorite(id, false).unwrap();
    let detached = catalog.separate(split, true).unwrap();
    assert!(detached.favorite);
    assert_ne!(detached.id, old_id);
    assert_eq!(detached.activity, Activity::Unknown);
    assert_eq!(
        catalog.set_favorite(old_id, false),
        Err(CatalogError::UnknownApplication(old_id))
    );
    assert!(!owner(&catalog, GAME).favorite);
    assert!(owner(&catalog, LAUNCHER).favorite);
    assert_eq!(catalog.active_or_favorite().count(), 1);
}

#[test]
fn moving_the_first_member_keeps_both_surviving_applications() {
    let mut catalog = three_apps();
    let a = playback(1, GAME);
    let b = playback(2, LAUNCHER);
    catalog
        .replace_playbacks(Some(vec![a.clone(), b.clone()]))
        .unwrap();
    let source = owner(&catalog, LAUNCHER).membership;
    let destination = owner(&catalog, GAME).membership;
    let group = group_into(&mut catalog, LAUNCHER, source, destination).unwrap();
    let (id, source) = (group.id, group.membership);
    let other = owner(&catalog, OTHER);
    let (other_id, destination) = (other.id, other.membership);
    group_into(&mut catalog, GAME, source, destination).unwrap();
    assert_eq!(catalog.applications().count(), 2);
    let remaining = owner(&catalog, LAUNCHER);
    assert_eq!((remaining.id, remaining.label), (id, "Launcher"));
    assert_eq!(remaining.activity, Activity::Active(&[b]));
    assert_eq!(owner(&catalog, GAME).id, other_id);
    assert_eq!(owner(&catalog, OTHER).activity, Activity::Active(&[a]));
}

#[test]
fn invalid_choices_leave_memberships_favorites_and_activity_untouched() {
    let mut catalog = game_catalog();
    let game = owner(&catalog, GAME);
    let (game_id, destination) = (game.id, game.membership);
    catalog.set_favorite(game_id, true).unwrap();
    let source = owner(&catalog, LAUNCHER).membership;
    let a = playback(1, LAUNCHER);
    catalog.replace_playbacks(Some(vec![a.clone()])).unwrap();
    let foreign = game_catalog();
    let unknown = owner(&foreign, GAME);
    let error = CatalogError::UnknownApplication(unknown.id);

    assert_eq!(
        group_into(&mut catalog, LAUNCHER, source, unknown.membership),
        Err(error)
    );
    assert_eq!(
        group_into(&mut catalog, GAME, unknown.membership, source),
        Err(error)
    );
    assert_eq!(
        detach(&mut catalog, GAME, unknown.membership, true),
        Err(error)
    );
    assert_eq!(
        group_into(&mut catalog, OTHER, source, destination),
        Err(CatalogError::UnknownIdentity(OTHER))
    );
    assert!(group_into(&mut catalog, GAME, source, destination).is_err());
    assert_eq!(
        group_into(&mut catalog, GAME, destination, destination),
        Err(CatalogError::SameApplication)
    );
    assert_eq!(
        detach(&mut catalog, GAME, destination, false),
        Err(CatalogError::OnlyIdentity)
    );

    assert_eq!(catalog.applications().count(), 2);
    let game = owner(&catalog, GAME);
    assert_eq!(game.membership, destination);
    assert!(game.favorite);
    assert_eq!(game.activity, Activity::Inactive);
    let launcher = owner(&catalog, LAUNCHER);
    assert_eq!(launcher.membership, source);
    assert!(!launcher.favorite);
    assert_eq!(launcher.activity, Activity::Active(&[a]));
}

#[test]
fn membership_round_trip_invalidates_source_destination_and_split() {
    let mut catalog = three_apps();
    let source = owner(&catalog, LAUNCHER).membership;
    let game = owner(&catalog, GAME).membership;
    let group = group_into(&mut catalog, LAUNCHER, source, game).unwrap();
    let (id, old) = (group.id, group.membership);
    let extra = owner(&catalog, OTHER).membership;
    let expanded = group_into(&mut catalog, OTHER, extra, old)
        .unwrap()
        .membership;
    assert_eq!(
        detach(&mut catalog, LAUNCHER, old, true),
        Err(CatalogError::StaleMembership(id))
    );
    let other = detach(&mut catalog, OTHER, expanded, true)
        .unwrap()
        .membership;
    let current = owner(&catalog, GAME).membership;
    let a = playback(1, LAUNCHER);
    catalog.replace_playbacks(Some(vec![a.clone()])).unwrap();

    let stale = CatalogError::StaleMembership(id);
    assert_eq!(group_into(&mut catalog, OTHER, other, old), Err(stale));
    assert_eq!(group_into(&mut catalog, LAUNCHER, old, other), Err(stale));
    assert_eq!(detach(&mut catalog, LAUNCHER, old, true), Err(stale));
    assert_eq!(catalog.applications().count(), 2);
    let unchanged = owner(&catalog, LAUNCHER);
    assert_eq!(unchanged.membership, current);
    assert!(!unchanged.favorite);
    assert_eq!(unchanged.activity, Activity::Active(&[a]));
    assert_eq!(owner(&catalog, OTHER).membership, other);
    assert!(owner(&catalog, OTHER).favorite);
    detach(&mut catalog, LAUNCHER, current, false).unwrap();
}

#[test]
fn returning_the_same_identity_does_not_revive_a_previous_selection() {
    let mut catalog = three_apps();
    let launcher = owner(&catalog, LAUNCHER).membership;
    let game = owner(&catalog, GAME).membership;
    let other = owner(&catalog, OTHER).membership;
    let group = group_into(&mut catalog, LAUNCHER, launcher, game).unwrap();
    let (id, old) = (group.id, group.membership);
    let split = catalog.preview_separation(LAUNCHER, old).unwrap();
    let move_out = catalog.preview_group(LAUNCHER, old, other).unwrap();
    let move_in = catalog.preview_group(OTHER, other, old).unwrap();
    // Leave the other application untouched so each preview has just one stale side.
    let away = catalog.separate(split, false).unwrap().membership;
    let remaining = owner(&catalog, GAME).membership;
    let back = group_into(&mut catalog, LAUNCHER, away, remaining)
        .unwrap()
        .membership;

    let stale = CatalogError::StaleMembership(id);
    assert_eq!(catalog.separate(split, true), Err(stale));
    assert_eq!(catalog.group(move_in), Err(stale));
    assert_eq!(catalog.group(move_out), Err(stale));
    assert_eq!(owner(&catalog, OTHER).membership, other);
    assert_eq!(owner(&catalog, LAUNCHER).membership, back);
    assert_eq!(owner(&catalog, GAME).id, id);
    assert_eq!(catalog.active_or_favorite().count(), 0);
    detach(&mut catalog, LAUNCHER, back, false).unwrap();
}
