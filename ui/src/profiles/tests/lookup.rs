use super::fixtures::{ID, NAME, sample, setting};
use crate::Lookup;
use crate::i18n::Lang;
use crate::profiles::lookup::{exact, indicator, matches, normalized, resolve, visible};
use crate::wire::{AppId, Freshness, OpeningId};

fn player() -> Lookup {
    Lookup {
        app_id: Some(AppId(3)),
        opening: Some(OpeningId(11)),
    }
}

#[test]
fn translated_missing_origin() {
    let frame = sample();
    let french = Lang::new("fr").unwrap();
    let mut request = Lookup {
        app_id: Some(AppId(12)),
        opening: Some(OpeningId(44)),
    };
    let lost = resolve(&frame, &request, french);
    assert_eq!(lost.title, "Depuis une source indisponible · #44");
    assert!(lost.keys.is_empty());
    request.opening = None;
    assert_eq!(
        resolve(&frame, &request, french).title,
        "Depuis une source indisponible"
    );
}

#[test]
fn only_the_current_opening_can_supply_its_criteria() {
    let mut frame = sample();
    let english = Lang::new("en").unwrap();
    let request = player();
    let group = resolve(
        &frame,
        &Lookup {
            opening: None,
            ..player()
        },
        english,
    );
    assert_eq!(group.initial_query, "");
    assert_eq!(group.keys, [NAME, ID, "application.name:Other"]);
    let source = resolve(&frame, &request, english);
    assert_eq!(source.keys, [NAME, ID]);
    assert_eq!(source.title, "From Player · #11");

    let mut playback = frame.snapshot.apps[0].open.take().unwrap().pop().unwrap();
    playback.origin = None;
    let mut sibling = playback.clone();
    sibling.id = OpeningId(1);
    sibling.origin = Some(group);
    for inventory in [
        None,
        Some(vec![]),
        Some(vec![sibling]),
        Some(vec![playback.clone()]),
    ] {
        frame.snapshot.apps[0].open = inventory;
        let lost = resolve(&frame, &request, english);
        assert!(lost.keys.is_empty());
        assert!(lost.initial_query.is_empty());
        assert_eq!(lost.title, source.title);
        assert_eq!(
            lost.reason,
            "No name or ID available for this source. Search all visible settings."
        );
    }

    frame.snapshot.apps[0].label = "Play\0er".into();
    assert_eq!(
        resolve(&frame, &request, english).title,
        "From Play�er · #11"
    );
    frame.snapshot.apps.clear();
    let mut lost = resolve(&frame, &request, english);
    assert_eq!(lost.title, "From unavailable source · #11");
    assert!(lost.keys.is_empty());
    frame.history_failed = true;
    assert_eq!(
        resolve(&frame, &request, english).reason,
        "No visible settings to compare."
    );
    frame.history_failed = false;
    lost.title = "From unattributed playback · #11".into();
    playback.origin = Some(lost.clone());
    frame.snapshot.unattributed = Some(vec![playback]);
    assert_eq!(resolve(&frame, &request, english), lost);
}

#[test]
fn exact_keys_are_distinct_from_free_search() {
    let frame = sample();
    let source = resolve(&frame, &player(), Lang::new("en").unwrap());
    let key = exact(Some(&source), NAME);
    assert_eq!(key, Some(NAME));
    assert_eq!(exact(Some(&source), ID), Some(ID));
    assert_eq!(exact(None, NAME), None);
    assert!(matches(&setting(NAME), key, "ignored"));
    let text = normalized(" TELe\u{301} ");
    assert_eq!(text, "tele");
    for other in [
        "application.name:télé",
        "application.name:Tele",
        "application.name:Télé ",
        "media.name:Télé",
    ] {
        assert_eq!(exact(Some(&source), other), None);
        let profile = setting(other);
        assert!(!matches(&profile, key, ""));
        assert!(matches(&profile, None, &text));
    }
    assert!(!matches(&setting(ID), None, &text));
}

#[test]
fn unknown_or_masked_scans_never_supply_rows() {
    let mut frame = sample();
    let scanning = ("vs-muted", "view-refresh-symbolic");
    let warning = ("vs-amber", "dialog-warning-symbolic");
    assert_eq!(indicator(&frame), ("vs-accent", "object-select-symbolic"));
    frame.scanning = true;
    assert_eq!(indicator(&frame), scanning);
    frame.snapshot.freshness = Freshness::Unknown;
    assert_eq!(indicator(&frame), scanning);
    assert!(visible(&frame).is_empty());
    frame.scanning = false;
    assert_eq!(indicator(&frame), warning);
    frame.snapshot.freshness = Freshness::Stale;
    assert_eq!(indicator(&frame), warning);
    assert_eq!(visible(&frame), frame.snapshot.profiles);
    frame.snapshot.freshness = Freshness::Current;
    frame.profile_diagnostic = Some("Unsupported type".into());
    assert_eq!(indicator(&frame), warning);
    assert_eq!(visible(&frame), frame.snapshot.profiles);
    frame.scanning = true;
    assert_eq!(indicator(&frame), warning);
    frame.profile_diagnostic = None;
    frame.history_failed = true;
    assert_eq!(indicator(&frame), warning);
    assert!(visible(&frame).is_empty());
    frame.scanning = false;
    assert_eq!(indicator(&frame), warning);
    assert!(visible(&frame).is_empty());
}
