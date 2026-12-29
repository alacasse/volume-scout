use super::*;
use Lang::{En, Fr};

#[test]
fn typed_keys_preserve_scope_and_do_not_infer_ownership() {
    let mut profile = SavedProfile {
        key: ProfileKey::SharedNotification,
        scope: Some(ProfileScope::Shared),
        gain: Some(0.0),
        mute: None,
        channels: Some(vec![0.25, 1.0]),
    };
    assert_eq!(typed_key(&profile.key), "media.role:Notification");
    assert_eq!(
        attribution(Fr, &profile, Some(IdentityId(1)), &[]),
        "Partagé · Origine inconnue"
    );
    assert_eq!(En.saved_levels(&profile), "Saved gain 0   ·   Mute unknown");
    assert_eq!(Fr.channels(profile.channels.as_deref()), "Canaux  0,25 · 1");
    assert_eq!(
        typed_key(&ProfileKey::MediaRole("Music".into())),
        "media.role:Music"
    );
    profile.key = ProfileKey::MediaName("Radio".into());
    profile.scope = None;
    profile.gain = None;
    profile.mute = Some(false);
    assert_eq!(typed_key(&profile.key), "media.name:Radio");
    assert_eq!(
        typed_key(&ProfileKey::NodeName("Radio".into())),
        "node.name:Radio"
    );
    assert_eq!(attribution(En, &profile, None, &[]), "Unattributed");
    assert_eq!(
        attribution(En, &profile, Some(IdentityId(1)), &[]),
        "Linked"
    );
    let catalog = volume_scout_core::Catalog::new([(IdentityId(3), "Station".into())]).unwrap();
    let snapshot = crate::model::Snapshot::from(&catalog);
    assert_eq!(
        attribution(Fr, &profile, Some(IdentityId(3)), &snapshot.apps),
        "Associé · Station"
    );
    assert_eq!(
        attribution(Fr, &profile, Some(IdentityId(1)), &snapshot.apps),
        "Associé"
    );
    assert_eq!(
        Fr.saved_levels(&profile),
        "Gain mémorisé inconnu   ·   Sourdine désactivée"
    );
}

use crate::model::Snapshot;
use volume_scout_core::{AudioProperties, Catalog, Criteria, Inheritance, Playback, ProfileScan};

fn grouped() -> Snapshot {
    let member = |n, name| {
        (
            IdentityId(n),
            "Player".into(),
            Criteria::new(AudioProperties {
                app_id: Some("shared.id"),
                name: Some(name),
                binary: Some("binary-only"),
            })
            .unwrap(),
        )
    };
    let mut catalog = Catalog::with_criteria([member(1, "Player"), member(2, "Télé")]).unwrap();
    let membership = |id| {
        catalog
            .applications()
            .find(|a| a.identities[0].id == IdentityId(id))
            .unwrap()
            .membership
    };
    let preview = catalog
        .preview_group(IdentityId(2), membership(2), membership(1))
        .unwrap();
    catalog.group(preview, Inheritance::Inherit).unwrap();
    let opening = |id, identity| Playback {
        id: PlaybackId(id),
        identity,
        gain: None,
        ceiling: None,
        mute: None,
        channels: None,
        scope: None,
    };
    catalog
        .replace_playbacks(Some(vec![
            opening(1, Some(IdentityId(1))),
            opening(11, Some(IdentityId(2))),
            opening(111, None),
        ]))
        .unwrap();
    Snapshot::from(&catalog)
}

fn saved(key: ProfileKey) -> SavedProfile {
    SavedProfile {
        key,
        scope: None,
        gain: None,
        mute: None,
        channels: None,
    }
}

#[test]
fn opening_uses_only_its_current_member() {
    let mut data = grouped();
    let app = Some(data.apps[0].id);
    let opening = Some(PlaybackId(11));
    let name = ProfileKey::AppName("Télé".into());
    let id = ProfileKey::AppId("shared.id".into());
    let origin = Origin::resolve(Fr, &data, app, opening);
    assert_eq!(origin.title, "Depuis Player · #11");
    assert_eq!(origin.keys, [name.clone(), id.clone()]);
    let group = Origin::resolve(En, &data, app, None);
    assert_eq!(
        group.keys,
        [ProfileKey::AppName("Player".into()), id, name.clone()]
    );
    assert_eq!(group.initial_query(&[(saved(name), None)]), "");
    let unattributed = Origin::resolve(En, &data, None, Some(PlaybackId(111)));
    assert!(unattributed.title.contains("unattributed"));
    assert!(unattributed.keys.is_empty());
    let original = data.apps[0].members[1].criteria.take();
    data.apps[0].members[1].criteria = Some(
        Criteria::new(AudioProperties {
            binary: Some("binary-only"),
            ..Default::default()
        })
        .unwrap(),
    );
    assert!(Origin::resolve(En, &data, app, opening).keys.is_empty());
    data.apps[0].label = "Radio\0Plus".into();
    data.apps[0].members[1].criteria = Some(
        Criteria::new(AudioProperties {
            name: Some("Radio\0Plus"),
            app_id: Some("valid.id"),
            ..Default::default()
        })
        .unwrap(),
    );
    let safe = Origin::resolve(Fr, &data, app, opening);
    assert_eq!(safe.title, "Depuis Radio�Plus · #11");
    assert_eq!(safe.keys, [ProfileKey::AppId("valid.id".into())]);
    assert_eq!(
        attribution(
            Fr,
            &saved(safe.keys[0].clone()),
            Some(IdentityId(2)),
            &data.apps
        ),
        "Associé · Radio�Plus"
    );
    data.apps[0].members[1].criteria = original;
    data.apps[0]
        .open
        .as_mut()
        .unwrap()
        .retain(|p| p.id == PlaybackId(11));
    data.apps[0].members.remove(0);
    for missing in [Some(PlaybackId(1)), Some(PlaybackId(111))] {
        assert!(Origin::resolve(En, &data, app, missing).keys.is_empty());
    }
    assert!(!Origin::resolve(En, &data, app, opening).keys.is_empty());
    data.apps[0].open = None;
    assert!(Origin::resolve(En, &data, app, opening).keys.is_empty());
    data.apps.clear();
    assert!(Origin::resolve(En, &data, app, None).keys.is_empty());
}

#[test]
fn exact_criteria_and_free_search_stay_distinct() {
    let data = grouped();
    let origin = Origin::resolve(Fr, &data, Some(data.apps[0].id), Some(PlaybackId(11)));
    let wanted = ProfileKey::AppName("Télé".into());
    let query = "application.name:Télé";
    let exact = origin.exact(query);
    assert_eq!(exact, Some(&wanted));
    assert!(matches_query(&wanted, "", exact, query));
    assert!(origin.exact("application.name:télé").is_none());
    assert!(origin.exact("application.name:Télé ").is_none());
    assert!(origin.exact("media.name:Télé").is_none());
    for different in [
        ProfileKey::AppName("Télé 2".into()),
        ProfileKey::AppName("télé".into()),
        ProfileKey::AppName("Tele".into()),
        ProfileKey::MediaName("Télé".into()),
        ProfileKey::AppId("Télé".into()),
    ] {
        let text = normalized(&typed_key(&different));
        assert!(!matches_query(&different, &text, exact, ""));
        assert!(matches_query(
            &different,
            &text,
            None,
            &normalized(" TELE ")
        ));
    }
    assert!(
        origin
            .explanation(Fr, exact, true, true)
            .contains("On ignore")
    );
    assert!(
        origin
            .explanation(En, exact, true, false)
            .contains("No visible setting")
    );
    assert!(
        origin
            .explanation(Fr, None, true, true)
            .contains("Recherche libre")
    );
}

#[test]
fn masked_or_incomplete_scans_never_supply_matches() {
    let data = grouped();
    let origin = Origin::resolve(En, &data, Some(data.apps[0].id), Some(PlaybackId(11)));
    let name = ProfileKey::AppName("Télé".into());
    let id = ProfileKey::AppId("shared.id".into());
    let mut catalog = Catalog::new([]).unwrap();
    catalog.update_profiles(ProfileScan::Partial(vec![saved(name.clone())]));
    let unknown = Snapshot::from(&catalog);
    assert!(visible(&unknown, false).is_empty());
    catalog.update_profiles(ProfileScan::Complete(vec![
        saved(id.clone()),
        saved(name.clone()),
    ]));
    let complete = Snapshot::from(&catalog);
    assert_eq!(
        scan_status(En, &complete, false, false),
        "Last complete scan"
    );
    assert_eq!(
        scan_status(Fr, &complete, false, false),
        "Dernier relevé complet"
    );
    assert_eq!(
        origin.initial_query(visible(&complete, false)),
        "application.name:Télé"
    );
    assert!(visible(&complete, true).is_empty());
    catalog.restrict_profiles(Some(vec![name.clone()]));
    catalog.update_profiles(ProfileScan::Partial(vec![saved(name)]));
    let stale = Snapshot::from(&catalog);
    assert_eq!(stale.freshness, ProfileStatus::Stale);
    assert_eq!(visible(&stale, false), [(saved(id), None)]);
    assert_eq!(
        origin.initial_query(visible(&stale, false)),
        "application.id:shared.id"
    );
    assert!(scan_status(Fr, &stale, false, true).contains("Actualisation… · Données périmées"));
    assert!(scan_status(En, &complete, true, false).contains("hidden"));
    assert!(scan_status(En, &unknown, false, false).contains("No complete scan"));
    catalog.update_profiles(ProfileScan::Complete(vec![]));
    let empty = Snapshot::from(&catalog);
    assert_eq!(empty.freshness, ProfileStatus::Current);
    assert!(visible(&empty, false).is_empty());
    assert!(scan_status(Fr, &empty, false, false).contains("Aucun réglage visible"));
    assert!(!scan_status(Fr, &empty, true, false).contains("Aucun réglage visible"));
}

#[test]
fn saved_values_keep_zero_and_missing_fields_separate() {
    let mut profile = saved(ProfileKey::SharedNotification);
    profile.mute = Some(true);
    profile.channels = Some(vec![0., 1.00001, 0.5]);
    assert_eq!(
        values(Fr, &profile),
        ["inconnu", "Activée", "0 · 1,00001 · 0,5"]
    );
    profile.channels = None;
    profile.gain = Some(0.);
    profile.mute = None;
    assert_eq!(values(En, &profile), ["0×", "Unknown", "Unknown"]);
    profile.gain = Some(1.25);
    profile.mute = Some(false);
    assert_eq!(values(Fr, &profile), ["1,25×", "Désactivée", "Inconnus"]);
}
