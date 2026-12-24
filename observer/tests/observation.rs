use volume_scout_core::{
    AudioProperties, Catalog, DiscoveryError, Playback, PlaybackId, Recognition, RestorationScope,
};
use volume_scout_observer::{
    Epoch, Identity, Levels, PlaybackIds, PlaybackObservation, Serial, StreamId,
};

fn observe(identity: &Identity) -> PlaybackObservation<'_> {
    PlaybackObservation::new(PlaybackId(1), Some(identity), &Levels::default())
}

#[test]
fn codex_display_key_never_replaces_raw_properties() {
    let mut catalog = Catalog::new([]).unwrap();
    let source = Identity::new(
        Some("browser"),
        Some("Chromium"),
        Some("ChatGPT (deleted)"),
        None,
    );
    assert_eq!(
        source.application_key(),
        Some(volume_scout_core::ProfileKey::AppId(
            "local.codex.playback".into()
        ))
    );
    let observed = observe(&source);
    assert_eq!(
        observed.properties,
        AudioProperties {
            app_id: Some("browser"),
            name: Some("Chromium"),
            binary: Some("ChatGPT (deleted)"),
        }
    );
    assert_eq!(observed.playback.scope, None);
    let member = catalog
        .discover(
            "Codex",
            observed.properties,
            PlaybackObservation::APP_ID_SCOPE,
        )
        .unwrap();
    let reopened = Identity::new(None, Some("Chromium"), Some("ChatGPT"), None);
    let next = observe(&reopened);
    assert_eq!(next.properties.app_id, None);
    assert_eq!(
        catalog.recognize(next.properties),
        Recognition::Unique(member)
    );
    assert_eq!(next.playback.identity, None);
}

#[test]
fn homonyms_with_one_app_id_remain_distinguishable_by_binary() {
    let mut catalog = Catalog::new([]).unwrap();
    let [game, launcher] = ["game", "launcher"].map(|binary| {
        let source = Identity::new(Some("shared"), Some("Game"), Some(binary), None);
        let observed = observe(&source);
        assert_eq!(observed.playback.scope, None);
        catalog
            .discover(
                "Game",
                observed.properties,
                PlaybackObservation::APP_ID_SCOPE,
            )
            .unwrap()
    });
    assert_ne!(game, launcher);
    let incomplete = Identity::new(Some("shared"), Some("Game"), None, None);
    assert_eq!(
        catalog.recognize(observe(&incomplete).properties),
        Recognition::NoMatch
    );
}

#[test]
fn notification_scope_is_independent_of_sender() {
    let anonymous = Identity::new(None, None, None, Some("Notification"));
    let sender = Identity::new(
        Some("chat"),
        Some("Chat"),
        Some("chat-bin"),
        Some("Notification"),
    );
    for identity in [&anonymous, &sender] {
        let observed = observe(identity);
        assert_eq!(
            observed.playback.scope,
            Some(RestorationScope::Shared("Notification".into()))
        );
        assert_eq!(observed.playback.identity, None);
    }
    assert_eq!(observe(&anonymous).properties, AudioProperties::default());
    let regular = Identity::new(Some("chat"), Some("Chat"), Some("chat-bin"), None);
    assert_eq!(observe(&sender).properties, observe(&regular).properties);
    assert_eq!(observe(&regular).playback.scope, None);
}

#[test]
fn pending_and_partial_observations_supply_no_defaults_or_exclusivity() {
    let pending = PlaybackObservation::new(PlaybackId(9), None, &Levels::default());
    assert_eq!(pending.properties, AudioProperties::default());
    assert!(!pending.invalid_levels);
    assert_eq!(
        pending.playback,
        Playback {
            id: PlaybackId(9),
            identity: None,
            gain: None,
            ceiling: None,
            mute: None,
            channels: None,
            scope: None,
        }
    );
    let mut catalog = Catalog::new([]).unwrap();
    for source in [
        Identity::new(Some("single"), None, None, None),
        Identity::new(None, Some("Player"), None, None),
    ] {
        let observed = observe(&source);
        assert_eq!(observed.playback.scope, None);
        assert_eq!(
            catalog.discover(
                "Player",
                observed.properties,
                PlaybackObservation::APP_ID_SCOPE
            ),
            Err(DiscoveryError::InsufficientProperties)
        );
    }
}

#[test]
fn playback_ids_follow_openings_through_release_and_reconnect() {
    let mut ids = PlaybackIds::default();
    let stream = StreamId {
        epoch: Epoch(1),
        serial: Serial(7),
    };
    let other = StreamId {
        serial: Serial(7 + (1 << 32)),
        ..stream
    };
    let reconnect = StreamId {
        epoch: Epoch(1 + (1 << 32)),
        ..stream
    };
    let first = ids.id_for(stream).unwrap();
    let second = ids.id_for(other).unwrap();
    assert_ne!(first, second);
    assert_eq!(ids.id_for(stream), Some(first));
    ids.release(stream);
    assert_eq!(ids.id_for(other), Some(second));
    let reopened = ids.id_for(stream).unwrap();
    assert!(![first, second].contains(&reopened));
    let next = ids.id_for(reconnect).unwrap();
    assert!(![first, second, reopened].contains(&next));
    ids.clear();
    assert!(![first, second, reopened, next].contains(&ids.id_for(reconnect).unwrap()));
}

#[test]
fn independent_levels_keep_channel_order_and_backend_map() {
    let mut levels = Levels {
        mute: Some(true),
        channels: Some(vec![1.25, 0.0, 0.4]),
        map: Some(vec!["FR".into(), "FL".into(), "#5".into()]),
        ..Levels::default()
    };
    let original = levels.clone();
    let observed = PlaybackObservation::new(PlaybackId(1), None, &levels);
    assert!(!observed.invalid_levels);
    assert_eq!(observed.playback.gain, None);
    assert_eq!(observed.playback.mute, Some(true));
    assert_eq!(observed.playback.channels, original.channels);
    assert_eq!(levels, original);

    levels = Levels {
        gain: Some(1.5),
        ..Levels::default()
    };
    let playback = PlaybackObservation::new(PlaybackId(1), None, &levels).playback;
    assert_eq!(playback.gain, Some(1.5));
    assert_eq!(playback.mute, None);
    assert_eq!(playback.channels, None);
}

#[test]
fn invalid_measurements_are_flagged_without_losing_independent_fields() {
    let mut levels = Levels {
        gain: Some(0.25),
        mute: Some(false),
        channels: Some(vec![0.5]),
        invalid: true,
        ..Levels::default()
    };
    assert!(PlaybackObservation::new(PlaybackId(1), None, &levels).invalid_levels);
    levels.invalid = false;
    for bad in [f64::NAN, f64::INFINITY, -0.25] {
        levels.gain = Some(bad);
        let observed = PlaybackObservation::new(PlaybackId(1), None, &levels);
        assert!(observed.invalid_levels);
        assert_eq!(observed.playback.gain, None);
        assert_eq!(observed.playback.channels, Some(vec![0.5]));
        assert_eq!(observed.playback.mute, Some(false));
    }
    levels.gain = Some(0.25);
    for (channels, map) in [
        (Some(vec![0.25, f64::NAN]), None),
        (Some(vec![-1.0]), None),
        (Some(vec![]), None),
        (Some(vec![0.5; 65]), None),
        (Some(vec![0.5]), Some(vec!["FL".into(), "FR".into()])),
        (None, Some(vec![])),
    ] {
        levels.map = map;
        levels.channels = channels;
        let observed = PlaybackObservation::new(PlaybackId(1), None, &levels);
        assert!(observed.invalid_levels);
        assert_eq!(observed.playback.gain, Some(0.25));
        assert_eq!(observed.playback.channels, None);
        assert_eq!(observed.playback.mute, Some(false));
    }
}
