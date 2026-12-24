use volume_scout_core::{
    Activity, Application, Catalog, CatalogError, GroupPreview, IdentityId,
    Inheritance::{Exclude, Inherit},
    Membership, Playback, PlaybackId, Protection, RestorationScope,
    SeparationChoice::{Disable, KeepRequest},
};

const GAME: IdentityId = IdentityId(1);
const LAUNCHER: IdentityId = IdentityId(2);
const ZEN: IdentityId = IdentityId(3);

fn catalog() -> Catalog {
    Catalog::new([
        (GAME, "Skyrim".into()),
        (LAUNCHER, "Launcher".into()),
        (ZEN, "Zen".into()),
    ])
    .unwrap()
}

fn owner(c: &Catalog, id: IdentityId) -> Application<'_> {
    c.applications()
        .find(|app| app.identities.iter().any(|m| m.id == id))
        .unwrap()
}

fn membership(c: &Catalog, id: IdentityId) -> Membership {
    owner(c, id).membership
}

fn request(c: &Catalog, id: IdentityId) -> Option<f64> {
    let app = owner(c, id);
    let member = app.identities.iter().find(|m| m.id == id).unwrap();
    app.protection.requested_gain(member.inheritance)
}

fn preview(c: &Catalog) -> GroupPreview {
    c.preview_group(LAUNCHER, membership(c, LAUNCHER), membership(c, GAME))
        .unwrap()
}

#[test]
fn choosing_a_gain_neither_checks_an_application_nor_changes_measurements() {
    let mut c = catalog();
    let playback = Playback {
        id: PlaybackId(1),
        identity: Some(GAME),
        gain: Some(0.25),
        ceiling: None,
        mute: Some(true),
        channels: Some(vec![0.125, 0.5]),
        scope: Some(RestorationScope::Shared("Notification".into())),
    };
    c.replace_playbacks(Some(vec![playback.clone()])).unwrap();
    assert!(!c.suspended());
    assert_eq!(c.targets().next(), None);
    assert_eq!(owner(&c, GAME).protection.desired_gain(), 1.0);
    c.set_custom_gain(membership(&c, GAME), Some(0.8)).unwrap();
    assert_eq!(c.checked_applications().count(), 0);
    assert_eq!(request(&c, GAME), None);
    assert_eq!(owner(&c, GAME).protection.desired_gain(), 0.8);
    c.set_protection(membership(&c, GAME), true).unwrap();
    assert_eq!(request(&c, GAME), Some(0.8));
    assert_eq!(c.playback(playback.id), Some(&playback));
    c.set_custom_gain(membership(&c, GAME), None).unwrap();
    assert_eq!(owner(&c, GAME).protection.custom_gain, None);
    assert_eq!(c.targets().collect::<Vec<_>>(), [(GAME, 1.0)]);
    assert_eq!(c.playback(playback.id), Some(&playback));
}

#[test]
fn only_finite_nonnegative_preferences_are_accepted() {
    let mut c = catalog();
    c.set_protection(membership(&c, GAME), true).unwrap();
    for gain in [0.0, 1.0, 1.25] {
        c.set_custom_gain(membership(&c, GAME), Some(gain)).unwrap();
        assert_eq!(owner(&c, GAME).protection.custom_gain, Some(gain));
        assert_eq!(request(&c, GAME), Some(gain));
    }
    let current = membership(&c, GAME);
    for gain in [-0.01, f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
        assert_eq!(
            c.set_custom_gain(current, Some(gain)),
            Err(CatalogError::InvalidGain)
        );
        assert_eq!(membership(&c, GAME), current);
        assert_eq!(c.targets().collect::<Vec<_>>(), [(GAME, 1.25)]);
    }
}

#[test]
fn exclusions_survive_toggles_and_can_return_to_inheritance() {
    let mut c = catalog();
    c.group(preview(&c), Inherit).unwrap();
    c.set_custom_gain(membership(&c, GAME), Some(0.8)).unwrap();
    c.set_inheritance(membership(&c, GAME), LAUNCHER, Exclude)
        .unwrap();
    for enabled in [true, false, true] {
        c.set_protection(membership(&c, GAME), enabled).unwrap();
        assert_eq!(request(&c, GAME), enabled.then_some(0.8));
        assert_eq!(request(&c, LAUNCHER), None);
        assert_eq!(owner(&c, GAME).identities.len(), 2);
    }
    c.set_inheritance(membership(&c, GAME), GAME, Exclude)
        .unwrap();
    assert_eq!(c.checked_applications().count(), 1);
    assert_eq!(c.targets().next(), None);
    c.set_inheritance(membership(&c, GAME), LAUNCHER, Inherit)
        .unwrap();
    assert_eq!(c.targets().collect::<Vec<_>>(), [(LAUNCHER, 0.8)]);
}

#[test]
fn suspended_requests_remain_visible_and_resume_uses_current_choices() {
    let mut c = catalog();
    for id in [GAME, ZEN] {
        c.set_protection(membership(&c, id), true).unwrap();
    }
    c.replace_playbacks(Some(vec![])).unwrap();
    assert_eq!(c.active_or_favorite().count(), 0);
    assert_eq!(c.targets().count(), 2);
    c.set_suspended(true);
    assert!(c.suspended());
    assert_eq!(c.targets().next(), None);
    assert_eq!(
        c.checked_applications()
            .map(|a| a.label)
            .collect::<Vec<_>>(),
        ["Skyrim", "Zen"]
    );
    assert!(
        c.checked_applications()
            .all(|a| !a.favorite && a.activity == Activity::Inactive)
    );
    assert_eq!(request(&c, ZEN), Some(1.0));
    c.set_protection(membership(&c, ZEN), false).unwrap();
    c.set_custom_gain(membership(&c, GAME), Some(0.8)).unwrap();
    c.replace_playbacks(None).unwrap();
    assert_eq!(request(&c, GAME), Some(0.8));
    assert_eq!(c.targets().next(), None);
    c.set_suspended(false);
    assert!(!c.suspended());
    assert_eq!(c.targets().collect::<Vec<_>>(), [(GAME, 0.8)]);
}

#[test]
fn grouping_previews_both_choices_even_while_suspended() {
    for suspended in [false, true] {
        for choice in [Exclude, Inherit] {
            let mut c = catalog();
            c.set_custom_gain(membership(&c, GAME), Some(0.8)).unwrap();
            c.set_protection(membership(&c, GAME), true).unwrap();
            c.set_suspended(suspended);
            let plan = preview(&c);
            assert_eq!(plan.identity(), LAUNCHER);
            assert_eq!(plan.current_request(), None);
            assert_eq!(plan.request_after(Inherit), Some(0.8));
            assert_eq!(plan.request_after(Exclude), None);
            assert_eq!(c.applications().count(), 3);
            c.group(plan, choice).unwrap();
            assert_eq!(owner(&c, LAUNCHER).id, owner(&c, GAME).id);
            assert_eq!(request(&c, LAUNCHER), plan.request_after(choice));
            if suspended {
                assert_eq!(c.targets().next(), None);
                c.set_suspended(false);
            }
            let mut expected = vec![(GAME, 0.8)];
            if choice == Inherit {
                expected.push((LAUNCHER, 0.8));
            }
            assert_eq!(c.targets().collect::<Vec<_>>(), expected);
        }
    }
}

#[test]
fn separation_offers_the_current_request_without_reviving_old_preferences() {
    for (inheritance, choice, enabled) in [
        (Inherit, KeepRequest, true),
        (Exclude, KeepRequest, false),
        (Inherit, Disable, false),
    ] {
        let mut c = catalog();
        for (id, gain) in [(LAUNCHER, 0.5), (GAME, 0.8)] {
            c.set_custom_gain(membership(&c, id), Some(gain)).unwrap();
            c.set_protection(membership(&c, id), true).unwrap();
        }
        let join = preview(&c);
        assert_eq!(join.current_request(), Some(0.5));
        c.group(join, inheritance).unwrap();
        c.set_suspended(true);
        let split = c
            .preview_separation(LAUNCHER, membership(&c, GAME))
            .unwrap();
        assert_eq!(split.identity(), LAUNCHER);
        assert_eq!(
            split.suggested_protection(),
            Protection {
                enabled: inheritance == Inherit,
                custom_gain: Some(0.8)
            }
        );
        let app = c.separate(split, false, choice).unwrap();
        assert_eq!(app.protection.enabled, enabled);
        assert_eq!(app.protection.custom_gain, Some(0.8));
        assert_eq!(app.identities[0].inheritance, Inherit);
        assert_eq!(request(&c, LAUNCHER), enabled.then_some(0.8));
        assert_eq!(c.targets().next(), None);
        c.set_suspended(false);
        assert_eq!(request(&c, GAME), Some(0.8));
        assert_eq!(c.targets().any(|(id, _)| id == LAUNCHER), enabled);
    }
}

#[test]
fn choice_round_trips_invalidate_grouping_without_partial_changes() {
    let mut c = catalog();
    c.set_protection(membership(&c, GAME), true).unwrap();
    c.set_favorite(owner(&c, LAUNCHER).id, true).unwrap();
    let game = owner(&c, GAME).id;
    let launcher = owner(&c, LAUNCHER).id;
    let stale = preview(&c);
    for gain in [Some(0.8), None] {
        c.set_custom_gain(membership(&c, GAME), gain).unwrap();
    }
    assert_eq!(
        c.group(stale, Inherit),
        Err(CatalogError::StaleMembership(game))
    );
    let stale = preview(&c);
    for enabled in [false, true] {
        c.set_protection(membership(&c, GAME), enabled).unwrap();
    }
    assert_eq!(
        c.group(stale, Exclude),
        Err(CatalogError::StaleMembership(game))
    );
    let stale = preview(&c);
    for choice in [Exclude, Inherit] {
        c.set_inheritance(membership(&c, LAUNCHER), LAUNCHER, choice)
            .unwrap();
    }
    assert_eq!(
        c.group(stale, Inherit),
        Err(CatalogError::StaleMembership(launcher))
    );
    let stale = preview(&c);
    c.set_suspended(true);
    c.set_suspended(false);
    assert!(c.group(stale, Inherit).is_err());
    assert_eq!(c.applications().count(), 3);
    assert_eq!(owner(&c, LAUNCHER).id, launcher);
    assert!(owner(&c, LAUNCHER).favorite);
    assert!(!owner(&c, GAME).favorite);
    assert_eq!(c.targets().collect::<Vec<_>>(), [(GAME, 1.0)]);
}

#[test]
fn membership_round_trips_invalidate_previews_and_preference_edits() {
    let mut c = catalog();
    let old = membership(&c, GAME);
    let join = preview(&c);
    let other = c.preview_group(ZEN, membership(&c, ZEN), old).unwrap();
    c.group(other, Inherit).unwrap();
    let split = c.preview_separation(ZEN, membership(&c, GAME)).unwrap();
    c.separate(split, false, KeepRequest).unwrap();
    let stale = CatalogError::StaleMembership(owner(&c, GAME).id);
    assert_eq!(c.group(join, Inherit), Err(stale));
    assert_eq!(c.set_protection(old, true), Err(stale));
    assert_eq!(c.set_custom_gain(old, Some(0.8)), Err(stale));
    assert_eq!(c.set_inheritance(old, GAME, Exclude), Err(stale));
    assert_eq!(
        c.set_inheritance(membership(&c, GAME), LAUNCHER, Exclude),
        Err(CatalogError::UnknownIdentity(LAUNCHER))
    );
    assert_eq!(c.applications().count(), 3);
    assert_eq!(owner(&c, GAME).protection, Protection::default());
}

#[test]
fn separation_and_moving_out_recheck_the_source_before_changing_either_group() {
    let mut c = catalog();
    c.group(preview(&c), Inherit).unwrap();
    c.set_protection(membership(&c, GAME), true).unwrap();
    let group = membership(&c, GAME);
    let split = c.preview_separation(LAUNCHER, group).unwrap();
    let join = c
        .preview_group(LAUNCHER, group, membership(&c, ZEN))
        .unwrap();
    for choice in [Exclude, Inherit] {
        c.set_inheritance(membership(&c, GAME), LAUNCHER, choice)
            .unwrap();
    }
    let stale = CatalogError::StaleMembership(owner(&c, GAME).id);
    assert_eq!(c.separate(split, true, KeepRequest), Err(stale));
    assert_eq!(c.group(join, Exclude), Err(stale));
    assert_eq!(owner(&c, GAME).identities.len(), 2);
    assert_eq!(owner(&c, ZEN).identities.len(), 1);
    assert_eq!(
        c.targets().collect::<Vec<_>>(),
        [(GAME, 1.0), (LAUNCHER, 1.0)]
    );
}
