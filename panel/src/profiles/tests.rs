use super::*;
use crate::i18n::{EN, FR};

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
        attribution(FR, &profile, Some(IdentityId(1)), &[]),
        "Partagé · Origine inconnue"
    );
    assert_eq!(EN.saved_levels(&profile), "Saved gain 0   ·   Mute unknown");
    assert_eq!(FR.channels(profile.channels.as_deref()), "Canaux  0,25 · 1");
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
    assert_eq!(attribution(EN, &profile, None, &[]), "Unattributed");
    assert_eq!(
        attribution(EN, &profile, Some(IdentityId(1)), &[]),
        "Linked"
    );
    let catalog = volume_scout_core::Catalog::new([(IdentityId(3), "Station".into())]).unwrap();
    let snapshot = crate::model::Snapshot::from(&catalog);
    assert_eq!(
        attribution(FR, &profile, Some(IdentityId(3)), &snapshot.apps),
        "Associé · Station"
    );
    assert_eq!(
        attribution(FR, &profile, Some(IdentityId(1)), &snapshot.apps),
        "Associé"
    );
    assert_eq!(
        FR.saved_levels(&profile),
        "Gain mémorisé inconnu   ·   Sourdine désactivée"
    );
}

use crate::model::Snapshot;
use volume_scout_core::{AudioProperties, Catalog, Criteria, Playback, ProfileScan};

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
    catalog.group(preview).unwrap();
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
    let origin = Origin::resolve(FR, &data, app, opening);
    assert_eq!(origin.title, "Depuis Player · #11");
    assert_eq!(origin.keys, [name.clone(), id.clone()]);
    let group = Origin::resolve(EN, &data, app, None);
    assert_eq!(
        group.keys,
        [ProfileKey::AppName("Player".into()), id, name.clone()]
    );
    assert_eq!(group.initial_query(&[(saved(name), None)]), "");
    let unattributed = Origin::resolve(EN, &data, None, Some(PlaybackId(111)));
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
    assert!(Origin::resolve(EN, &data, app, opening).keys.is_empty());
    data.apps[0].label = "Radio\0Plus".into();
    data.apps[0].members[1].criteria = Some(
        Criteria::new(AudioProperties {
            name: Some("Radio\0Plus"),
            app_id: Some("valid.id"),
            ..Default::default()
        })
        .unwrap(),
    );
    let safe = Origin::resolve(FR, &data, app, opening);
    assert_eq!(safe.title, "Depuis Radio�Plus · #11");
    assert_eq!(safe.keys, [ProfileKey::AppId("valid.id".into())]);
    assert_eq!(
        attribution(
            FR,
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
        assert!(Origin::resolve(EN, &data, app, missing).keys.is_empty());
    }
    assert!(!Origin::resolve(EN, &data, app, opening).keys.is_empty());
    data.apps[0].open = None;
    assert!(Origin::resolve(EN, &data, app, opening).keys.is_empty());
    data.apps.clear();
    assert!(Origin::resolve(EN, &data, app, None).keys.is_empty());
}

#[test]
fn exact_criteria_and_free_search_stay_distinct() {
    let mut data = grouped();
    let app = Some(data.apps[0].id);
    let opening = Some(PlaybackId(11));
    let query = "application.name:Télé";
    data.freshness = ProfileStatus::Current;
    data.profiles = [
        ProfileKey::AppName("Télé 2".into()),
        ProfileKey::AppName("télé".into()),
        ProfileKey::AppName("Tele".into()),
        ProfileKey::MediaName("Télé".into()),
        ProfileKey::AppId("Télé".into()),
    ]
    .into_iter()
    .map(|key| (saved(key), None))
    .collect();
    let context = origin(EN, &data, false, app, opening);
    let reasons = &context["exact_reasons"];
    assert!(
        reasons[query]
            .as_str()
            .unwrap()
            .contains("No visible setting")
    );
    for other in [
        "application.name:télé",
        "application.name:Télé ",
        "media.name:Télé",
    ] {
        assert!(reasons.get(other).is_none());
    }
    for row in profiles(FR, &data, false).as_array().unwrap() {
        assert_ne!(row["key"], query);
        assert!(
            row["search"]
                .as_str()
                .unwrap()
                .contains(&normalized(" TELE "))
        );
    }
    data.profiles
        .push((saved(ProfileKey::AppName("Télé".into())), None));
    let context = origin(FR, &data, false, app, opening);
    assert_eq!(context["initial_query"], query);
    assert!(
        context["exact_reasons"][query]
            .as_str()
            .unwrap()
            .contains("On ignore")
    );
    assert!(
        context["reason"]
            .as_str()
            .unwrap()
            .contains("Recherche libre")
    );
}

#[test]
fn masked_or_incomplete_scans_never_supply_matches() {
    let data = grouped();
    let origin = Origin::resolve(EN, &data, Some(data.apps[0].id), Some(PlaybackId(11)));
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
        scan_status(EN, &complete, false, false),
        "Last complete scan"
    );
    assert_eq!(
        scan_status(FR, &complete, false, false),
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
    assert!(scan_status(FR, &stale, false, true).contains("Actualisation… · Données périmées"));
    assert!(scan_status(EN, &complete, true, false).contains("hidden"));
    assert!(scan_status(EN, &unknown, false, false).contains("No complete scan"));
    catalog.update_profiles(ProfileScan::Complete(vec![]));
    let empty = Snapshot::from(&catalog);
    assert_eq!(empty.freshness, ProfileStatus::Current);
    assert!(visible(&empty, false).is_empty());
    assert!(scan_status(FR, &empty, false, false).contains("Aucun réglage visible"));
    assert!(!scan_status(FR, &empty, true, false).contains("Aucun réglage visible"));
}

#[test]
fn saved_values_keep_zero_and_missing_fields_separate() {
    let mut profile = saved(ProfileKey::SharedNotification);
    profile.mute = Some(true);
    profile.channels = Some(vec![0., 1.00001, 0.5]);
    assert_eq!(
        values(FR, &profile),
        ["inconnu", "Activée", "0 · 1,00001 · 0,5"]
    );
    profile.channels = None;
    profile.gain = Some(0.);
    profile.mute = None;
    assert_eq!(values(EN, &profile), ["0×", "Unknown", "Unknown"]);
    profile.gain = Some(1.25);
    profile.mute = Some(false);
    assert_eq!(values(FR, &profile), ["1,25×", "Désactivée", "Inconnus"]);
}

#[test]
fn projection_filters_hidden_keys_and_preserves_exact_and_free_search() {
    let mut data = grouped();
    let app = Some(data.apps[0].id);
    let opening = Some(PlaybackId(11));
    let mut notification = saved(ProfileKey::SharedNotification);
    notification.scope = Some(ProfileScope::Shared);
    notification.gain = Some(0.);
    notification.mute = Some(false);
    notification.channels = Some(vec![0.25, 0.]);
    data.profiles = vec![
        (notification, None),
        (saved(ProfileKey::AppName("Tele".into())), None),
        (saved(ProfileKey::AppId("shared.id".into())), None),
    ];
    data.freshness = ProfileStatus::Stale;
    let rows = profiles(FR, &data, false);
    assert_eq!(rows[0]["kind"], "shared_notification");
    assert_eq!(rows[0]["key"], "media.role:Notification");
    assert_eq!(rows[0]["source"], "Partagé · Origine inconnue");
    assert_eq!(rows[0]["shared"], true);
    assert_eq!(rows[0]["linked"], false);
    assert_eq!(rows[0]["identity"], Value::Null);
    assert_eq!(rows[0]["gain"], 0.0);
    assert_eq!(rows[0]["mute"], false);
    assert_eq!(rows[0]["channels"], json!([0.25, 0.0]));
    assert_eq!(rows[1]["gain"], Value::Null);
    assert_eq!(rows[1]["key"], "application.name:Tele");
    assert!(
        rows[1]["search"]
            .as_str()
            .unwrap()
            .contains(&normalized(" TÉLÉ "))
    );
    let context = origin(FR, &data, false, app, opening);
    assert_eq!(
        context["keys"],
        json!(["application.name:Télé", "application.id:shared.id"])
    );
    assert_eq!(context["initial_query"], "application.id:shared.id");
    let english = origin(EN, &data, false, app, opening);
    assert_ne!(context["title"], english["title"]);
    assert_eq!(context["keys"], english["keys"]);
    assert_eq!(context["initial_query"], english["initial_query"]);
    let reasons = &context["exact_reasons"];
    assert!(
        reasons["application.name:Télé"]
            .as_str()
            .unwrap()
            .contains("Aucun réglage")
    );
    assert!(
        reasons["application.id:shared.id"]
            .as_str()
            .unwrap()
            .contains("On ignore")
    );
    assert_eq!(profiles(FR, &data, true), json!([]));
    let hidden = origin(FR, &data, true, app, opening);
    assert_eq!(hidden["initial_query"], "application.name:Télé");
    assert_eq!(
        hidden["exact_reasons"]["application.id:shared.id"],
        "Aucun réglage visible à comparer."
    );
}

#[test]
fn source_report_uses_only_visible_linked_profiles_in_file_order() {
    let mut data = grouped();
    let mut profile = saved(ProfileKey::AppId("precise".into()));
    profile.gain = Some(0.99999);
    profile.channels = Some(vec![1.00001, 0.]);
    profile.mute = Some(false);
    let owner = Some(IdentityId(2));
    data.profiles = vec![
        (profile, owner),
        (saved(ProfileKey::AppName("Second".into())), owner),
        (saved(ProfileKey::MediaName("Unrelated".into())), None),
    ];
    data.freshness = ProfileStatus::Stale;
    let app = &data.apps[0];
    let report = FR.details(app, &data, false);
    let second = report.rsplit_once("Identité #2").unwrap().1;
    assert!(second.contains("application.id:precise\nGain mémorisé 0,99999   ·   Sourdine désactivée\nCanaux  1,00001 · 0\napplication.name:Second"));
    assert_eq!(second.matches("Données périmées").count(), 1);
    assert!(!report.contains("Unrelated"));
    for (status, failed) in [
        (ProfileStatus::Current, true),
        (ProfileStatus::Unknown, false),
    ] {
        data.freshness = status;
        let hidden = EN.details(app, &data, failed);
        assert!(!hidden.contains("precise") && !hidden.contains("0.99999"));
        assert!(!hidden.contains("application.name:Second"));
        assert!(hidden.contains(if failed {
            "Settings hidden"
        } else {
            "No complete scan"
        }));
    }
}
