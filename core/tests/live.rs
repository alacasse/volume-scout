use volume_scout_core::{Catalog, IdentityId, Playback, PlaybackId, RestorationScope};

fn sample(identity: u64, gain: f64) -> Playback {
    Playback {
        id: PlaybackId(20),
        identity: Some(IdentityId(identity)),
        gain: Some(gain),
        mute: Some(true),
        channels: Some(vec![0.5, 0.75]),
        scope: Some(RestorationScope::Shared("Notification".into())),
    }
}

#[test]
fn last_live_uses_original_reception_per_identity_across_inventory_changes() {
    let mut catalog = Catalog::new([
        (IdentityId(1), "Game".into()),
        (IdentityId(2), "Game".into()),
    ])
    .unwrap();
    let latest = sample(1, 0.125);
    let earlier = sample(2, 0.25);
    catalog.record_live(8, &latest);
    catalog.record_live(3, &earlier);
    assert_eq!(catalog.unattributed(), None);
    for snapshot in [Some(vec![sample(1, 1.0)]), Some(vec![]), None] {
        catalog.replace_playbacks(snapshot).unwrap();
        catalog.record_live(7, &sample(1, 0.25));
        catalog.record_live(8, &sample(1, 0.5));
        assert_eq!(catalog.last_live(IdentityId(1)), Some(&latest));
        assert_eq!(catalog.last_live(IdentityId(2)), Some(&earlier));
    }
}

#[test]
fn last_live_requires_a_known_member_and_a_measured_gain() {
    let mut catalog = Catalog::new([(IdentityId(1), "Game".into())]).unwrap();
    let silent = sample(1, 0.0);
    catalog.record_live(1, &silent);
    for gain in [None, Some(-1.0), Some(f64::INFINITY), Some(f64::NAN)] {
        catalog.record_live(
            2,
            &Playback {
                gain,
                ..sample(1, 0.5)
            },
        );
    }
    catalog.record_live(
        3,
        &Playback {
            identity: None,
            ..sample(1, 0.5)
        },
    );
    catalog.record_live(4, &sample(2, 0.25));
    assert_eq!(catalog.last_live(IdentityId(1)), Some(&silent));
    assert_eq!(catalog.last_live(IdentityId(2)), None);
}
