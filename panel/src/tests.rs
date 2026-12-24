use crate::{
    i18n::Lang::{En, Fr},
    model::{Filter, Snapshot},
};
use volume_scout_core::{
    AppIdScope, AudioProperties, Catalog, HistoryEntry, HistoryKey, IdentityId, Playback,
    PlaybackId, ProfileKey, ProfileScan, ProfileScope, SavedProfile,
};
use volume_scout_observer::{Epoch, Event, Identity, Levels, LivePlaybacks, Serial, StreamId};

#[test]
fn two_playbacks_removal_loss_and_reconnection() {
    let mut catalog = Catalog::new([]).unwrap();
    let epoch = Epoch(1);
    let mut live = LivePlaybacks::new(&mut catalog, epoch);
    let stream = |serial| StreamId {
        epoch,
        serial: Serial(serial),
    };
    let (a, b) = (stream(9), stream(2));
    let identify =
        |s| Event::Identified(s, Identity::new(None, Some("Radio"), Some("radio"), None));
    let measure = |s, gain, mute| {
        Event::Props(
            s,
            Levels {
                gain,
                mute: Some(mute),
                channels: Some(vec![0.625, 0.875]),
                ..Default::default()
            },
        )
    };
    for event in [
        Event::Added(a),
        identify(a),
        measure(a, Some(0.125), false),
        Event::Added(b),
        identify(b),
        measure(b, Some(0.), true),
        Event::Added(stream(7)),
        Event::Ready,
    ] {
        live.audio_event(&mut catalog, epoch, &event);
    }
    let id = catalog.applications().next().unwrap().id;
    catalog.set_favorite(id, true).unwrap();
    let frame = Snapshot::from(&catalog);
    assert_eq!(frame.apps.len(), 1);
    assert_eq!(frame.unattributed.unwrap().len(), 1);
    let app = &frame.apps[0];
    assert!(Filter::Main.includes(app));
    let open = app.open.as_deref().unwrap();
    assert_eq!(open.len(), 2);
    let (first, second) = (&open[0], &open[1]);
    assert_ne!(first.id, second.id);
    let summary = Fr.summary(Some(open));
    assert!(summary.contains("2 lectures"));
    assert!(summary.contains("Gain 0,125   ·   Sourdine désactivée"));
    assert!(summary.contains("Gain 0   ·   Sourdine activée"));

    live.audio_event(&mut catalog, epoch, &Event::Removed(b));
    let one = Snapshot::from(&catalog);
    let app = &one.apps[0];
    assert_eq!(app.id, id);
    assert_eq!(app.open.as_deref(), Some(std::slice::from_ref(first)));
    assert_eq!(app.members[0].last.as_ref(), Some(second));
    let details = Fr.details(app, &one);
    assert!(details.contains("Canaux  0,625 · 0,875"));
    assert!(details.contains("Dernière mesure en direct"));

    live.audio_event(&mut catalog, epoch, &measure(a, None, false));
    let missing = Snapshot::from(&catalog);
    assert!(
        En.app_summary(&missing.apps[0], &missing)
            .contains("Gain unknown")
    );
    live.audio_event(&mut catalog, epoch, &Event::Lost);
    let lost = Snapshot::from(&catalog);
    assert_eq!(lost.unattributed, None);
    assert_eq!(lost.apps[0].open, None);
    assert_eq!(lost.apps[0].members[0].last.as_ref(), Some(second));
    assert_eq!(Fr.app_summary(&lost.apps[0], &lost), "Activité inconnue");
    live.reconnect(&mut catalog, Epoch(2));
    live.audio_event(&mut catalog, Epoch(2), &Event::Ready);
    let empty = Snapshot::from(&catalog);
    assert_eq!(empty.apps[0].id, id);
    assert_eq!(empty.apps[0].open, Some(vec![]));
    assert_eq!(empty.apps[0].members[0].last.as_ref(), Some(second));
}

#[test]
fn inactive_gain_requires_a_visible_dedicated_link() {
    let mut c = Catalog::new([]).unwrap();
    let id = c
        .discover(
            "Radio",
            AudioProperties {
                app_id: Some("radio"),
                ..Default::default()
            },
            AppIdScope::Distinct,
        )
        .unwrap();
    let key = ProfileKey::AppId("radio".into());
    let scan = |scope| {
        ProfileScan::Complete(vec![SavedProfile {
            key: key.clone(),
            gain: Some(0.),
            mute: None,
            channels: None,
            scope,
        }])
    };
    let summary = |c: &Catalog| {
        let frame = Snapshot::from(c);
        Fr.app_summary(&frame.apps[0], &frame)
    };
    c.replace_playbacks(Some(vec![])).unwrap();
    for scope in [None, Some(ProfileScope::Shared)] {
        c.update_profiles(scan(scope));
        assert_eq!(summary(&c), "Inactive");
        assert!(Fr.profiles(&Snapshot::from(&c)).contains("Gain mémorisé 0"));
    }
    c.update_profiles(scan(Some(ProfileScope::Dedicated)));
    assert!(summary(&c).contains("Gain mémorisé 0"));
    assert!(summary(&c).contains("Dernière lecture complète"));
    c.update_profiles(ProfileScan::Partial(vec![]));
    assert!(summary(&c).contains("Données périmées"));
    c.replace_playbacks(None).unwrap();
    assert_eq!(summary(&c), "Activité inconnue");
    c.replace_playbacks(Some(vec![Playback {
        id: PlaybackId(4),
        identity: Some(id),
        gain: None,
        mute: None,
        channels: None,
        scope: None,
    }]))
    .unwrap();
    assert!(!summary(&c).contains("mémorisé"));
    c.replace_playbacks(Some(vec![])).unwrap();
    c.restrict_profiles(Some(vec![key]));
    assert_eq!(summary(&c), "Inactive");
    assert!(!Fr.profiles(&Snapshot::from(&c)).contains("radio"));
}

#[test]
fn filters_are_independent_and_history_never_creates_apps() {
    let mut c = Catalog::new([
        (IdentityId(1), "Radio".into()),
        (IdentityId(2), "Music".into()),
    ])
    .unwrap();
    let membership = c.applications().next().unwrap().membership;
    c.set_protection(membership, true).unwrap();
    c.set_suspended(true);
    c.replace_history(&[HistoryEntry {
        key: HistoryKey::AppName("Radio".into()),
        title: "Old radio".into(),
        gain: Some(0.35),
        mute: None,
    }])
    .unwrap();
    c.replace_playbacks(Some(vec![])).unwrap();
    let frame = Snapshot::from(&c);
    let count = |filter: Filter| frame.apps.iter().filter(|a| filter.includes(a)).count();
    assert_eq!(count(Filter::Main), 0);
    assert_eq!(count(Filter::All), 2);
    assert_eq!(count(Filter::Protection), 1);
    assert!(En.history(&frame).contains("Historical gain 0.35"));
    let details = En.details(&frame.apps[0], &frame);
    assert!(!details.contains("0.35"));
    assert!(details.contains("Requested gain 1"));
    assert!(details.contains("suspension"));
}

#[test]
fn same_label_retains_distinguishing_criteria() {
    let mut c = Catalog::new([]).unwrap();
    for binary in ["player-a", "player-b"] {
        c.discover(
            "Radio",
            AudioProperties {
                name: Some("Radio"),
                binary: Some(binary),
                ..Default::default()
            },
            AppIdScope::SharedOrUnknown,
        )
        .unwrap();
    }
    let snapshot = Snapshot::from(&c);
    assert_eq!(snapshot.apps.len(), 2);
    for (app, binary) in snapshot.apps.iter().zip(["player-a", "player-b"]) {
        assert_eq!(app.label, "Radio");
        assert!(Fr.details(app, &snapshot).contains(binary));
    }
}
