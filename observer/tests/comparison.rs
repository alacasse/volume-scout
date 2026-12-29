//! Independent expectations from docs/observation-example.md.
use std::sync::Arc;
use volume_scout_core::{Catalog, PlaybackId};
use volume_scout_observer::{
    Comparison, Epoch, Event,
    FieldChange::{self, *},
    GraphEvent, Identity, Levels, LivePlaybacks, ReadingSeries, Serial, StreamId,
};

const EPOCH: Epoch = Epoch(1);
const THIRD: PlaybackId = PlaybackId(3);

fn stereo(gain: f64, muted: bool) -> Levels {
    Levels {
        gain: Some(gain),
        ceiling: Some(10.0),
        mute: Some(muted),
        channels: Some(vec![1.0, 1.0]),
        map: Some(vec!["FL".into(), "FR".into()]),
        ..Levels::default()
    }
}

fn read(series: &mut ReadingSeries, received: u64, levels: &Levels) -> Comparison {
    series.observe(EPOCH, THIRD, received, levels).unwrap()
}

fn fields(c: &Comparison) -> [FieldChange; 5] {
    [c.gain, c.ceiling, c.mute, c.channels, c.map]
}

#[test]
fn zen_receptions_41_to_45_keep_the_ceiling_continuous_across_other_gaps() {
    let inputs = [
        stereo(1.0, false),
        stereo(0.25, false),
        stereo(0.25, true),
        Levels {
            ceiling: Some(0.5),
            ..Levels::default()
        },
        stereo(1.0, false),
    ];
    let expected = [
        [Baseline; 5],
        [Changed, Unchanged, Unchanged, Unchanged, Unchanged],
        [Unchanged, Unchanged, Changed, Unchanged, Unchanged],
        [Interrupted, Changed, Interrupted, Interrupted, Interrupted],
        [Resumed, Changed, Resumed, Resumed, Resumed],
    ];
    let mut series = ReadingSeries::default();
    // Retain all comparisons before inspecting any of them. A slow consumer
    // still sees both ceiling changes and both sides of the mute change.
    let steps: Vec<_> = (41..)
        .zip(&inputs)
        .map(|(n, l)| read(&mut series, n, l))
        .collect();
    assert!(steps[0].before.is_none());
    for (i, step) in steps.iter().enumerate() {
        assert_eq!(fields(step), expected[i]);
        assert_eq!(step.after.epoch, EPOCH);
        assert_eq!(step.after.opening, THIRD);
        assert_eq!(step.after.received, 41 + i as u64);
        assert_eq!(step.after.levels, inputs[i]);
        if i > 0 {
            let before = step.before.as_ref().unwrap();
            assert_eq!(before.received, 40 + i as u64);
            assert_eq!(before.levels, inputs[i - 1]);
            assert!(Arc::ptr_eq(before, &steps[i - 1].after));
        }
    }
}

#[test]
fn ordered_vectors_and_position_changes_are_separate_even_on_permutation() {
    let mut series = ReadingSeries::default();
    let mut levels = stereo(1.0, false);
    read(&mut series, 45, &levels);
    levels.channels = Some(vec![0.0, 0.5]);
    let first = read(&mut series, 46, &levels);
    assert_eq!(
        fields(&first),
        [Unchanged, Unchanged, Unchanged, Changed, Unchanged]
    );

    levels.map = Some(vec!["FR".into(), "FL".into()]);
    levels.channels = Some(vec![0.5, 0.0]);
    let permuted = read(&mut series, 47, &levels);
    assert_eq!((permuted.channels, permuted.map), (Changed, Changed));
    let before = &permuted.before.unwrap().levels;
    let after = &permuted.after.levels;
    assert_eq!(before.map.as_ref().unwrap(), &["FL", "FR"]);
    assert_eq!(before.channels.as_ref().unwrap(), &[0.0, 0.5]);
    assert_eq!(after.map.as_ref().unwrap(), &["FR", "FL"]);
    assert_eq!(after.channels.as_ref().unwrap(), &[0.5, 0.0]);

    levels.map = Some(vec!["FL".into(), "FR".into()]);
    let positions_only = read(&mut series, 48, &levels);
    assert_eq!(
        (positions_only.channels, positions_only.map),
        (Unchanged, Changed)
    );
    levels.map = None;
    levels.channels = Some(vec![0.0, 0.0]);
    let no_map = read(&mut series, 49, &levels);
    assert_eq!((no_map.channels, no_map.map), (Changed, Interrupted));
    levels.channels = Some(vec![0.0, 1.0]);
    let ordered = read(&mut series, 50, &levels);
    assert_eq!((ordered.channels, ordered.map), (Changed, Unknown));
    assert_eq!(ordered.before.unwrap().levels.map, None);
    assert_eq!(ordered.after.levels.map, None);
    levels.map = Some(vec!["FL".into(), "FR".into()]);
    let mapped = read(&mut series, 51, &levels);
    assert_eq!((mapped.channels, mapped.map), (Unchanged, Resumed));

    levels.gain = Some(0.0);
    levels.ceiling = Some(0.0);
    levels.mute = Some(true);
    levels.channels = Some(vec![1.0, 0.0]);
    assert_eq!(
        fields(&read(&mut series, 52, &levels)),
        [Changed, Changed, Changed, Changed, Unchanged]
    );
    assert_eq!(fields(&read(&mut series, 53, &levels)), [Unchanged; 5]);
    levels.gain = Some(1.0);
    let final_step = read(&mut series, 54, &levels);
    assert_eq!(
        fields(&final_step),
        [Changed, Unchanged, Unchanged, Unchanged, Unchanged]
    );
    assert_eq!(final_step.before.unwrap().received, 53);
}

#[test]
fn first_known_is_a_baseline_and_each_field_can_resume_independently() {
    let mut series = ReadingSeries::default();
    let missing = Levels::default();
    let full = stereo(0.0, false);
    assert_eq!(fields(&read(&mut series, 1, &missing)), [Unknown; 5]);
    assert_eq!(fields(&read(&mut series, 2, &full)), [Baseline; 5]);
    let partial = Levels {
        ceiling: Some(f64::NAN),
        channels: Some(vec![0.5]),
        mute: Some(true),
        ..full.clone()
    };
    let invalid = read(&mut series, 3, &partial);
    assert!(invalid.after.levels.invalid);
    assert_eq!(invalid.after.levels.ceiling, None);
    assert_eq!(invalid.after.levels.channels, None);
    assert_eq!(
        fields(&invalid),
        [Unchanged, Interrupted, Changed, Interrupted, Unchanged]
    );
    assert_eq!(
        fields(&read(&mut series, 4, &missing)),
        [Interrupted, Unknown, Interrupted, Unknown, Interrupted]
    );
    assert_eq!(fields(&read(&mut series, 5, &missing)), [Unknown; 5]);
    let resumed = read(&mut series, 6, &full);
    assert_eq!(fields(&resumed), [Resumed; 5]);
    assert_eq!(resumed.before.unwrap().levels, missing);
    assert_eq!(fields(&read(&mut series, 7, &full)), [Unchanged; 5]);
}

#[test]
fn rejects_unrelated_or_stale_readings_without_replacing_the_reference() {
    let mut series = ReadingSeries::default();
    read(&mut series, 41, &stereo(1.0, false));
    for (epoch, opening, n) in [
        (EPOCH, THIRD, 41),
        (EPOCH, THIRD, 40),
        (Epoch(2), THIRD, 42),
        (EPOCH, PlaybackId(4), 43),
    ] {
        assert_eq!(series.observe(epoch, opening, n, &Levels::default()), None);
    }
    let next = read(&mut series, 51, &stereo(0.0, false));
    assert_eq!(next.before.unwrap().received, 41);
    assert_eq!(next.gain, Changed);
    // A separate session can reuse every number without sharing a baseline.
    let fresh = read(&mut ReadingSeries::default(), 51, &stereo(0.0, false));
    assert!(fresh.before.is_none());
    assert_eq!(fresh.gain, Baseline);
}

#[test]
fn four_same_label_playbacks_stay_separate_through_closure_reuse_and_loss() {
    let mut catalog = Catalog::new([]).unwrap();
    let mut live = LivePlaybacks::new(&mut catalog, EPOCH);
    let streams = [1, 2, 3, 4].map(|n| StreamId {
        epoch: EPOCH,
        serial: Serial(n),
    });
    let mut series = streams.map(|_| ReadingSeries::default());
    let identify = |s| Event::Identified(s, Identity::new(None, Some("Zen"), Some("zen"), None));
    for s in streams {
        live.audio_event(&mut catalog, EPOCH, &Event::Added(s));
        live.audio_event(&mut catalog, EPOCH, &identify(s));
    }
    live.audio_event(&mut catalog, EPOCH, &Event::Ready);
    let mut observe = |i: usize, gain| {
        let s = streams[i];
        let fact = live
            .apply(&mut catalog, EPOCH, &Event::Props(s, stereo(gain, false)))
            .unwrap();
        let audio_engine::Event::Props(_, levels) = fact.event else {
            panic!("expected a reading")
        };
        let id = live.playback_id(s).unwrap();
        assert_eq!(id.0, fact.opening.unwrap().number());
        series[i]
            .observe(fact.epoch, id, fact.received, &levels)
            .unwrap()
    };
    for i in 0..4 {
        assert_eq!(observe(i, 1.0).gain, Baseline);
    }
    for i in 0..4 {
        let step = observe(i, if i == 2 { 0.25 } else { 1.0 });
        assert_eq!(step.gain, if i == 2 { Changed } else { Unchanged });
    }
    let s = streams[2];
    let old = live.playback_id(s).unwrap();
    live.audio_event(&mut catalog, EPOCH, &Event::Graph(GraphEvent::Gap));
    let t = live
        .apply(&mut catalog, EPOCH, &Event::Props(s, stereo(0.5, false)))
        .unwrap();
    let audio_engine::Event::Props(_, levels) = t.event else {
        panic!("expected a reading")
    };
    assert_eq!(
        series[2]
            .observe(EPOCH, old, t.received, &levels)
            .unwrap()
            .gain,
        Changed
    );
    for event in [Event::Removed(s), Event::Added(s), identify(s)] {
        live.audio_event(&mut catalog, EPOCH, &event);
    }
    let new = live.playback_id(s).unwrap();
    assert_ne!(old, new);
    let t = live
        .apply(&mut catalog, EPOCH, &Event::Props(s, stereo(1.0, false)))
        .unwrap();
    assert!(
        series[2]
            .observe(EPOCH, new, t.received, &stereo(1.0, false))
            .is_none()
    );
    series[2] = ReadingSeries::default();
    let step = series[2]
        .observe(EPOCH, new, t.received, &stereo(1.0, false))
        .unwrap();
    assert!(step.before.is_none());
    assert_eq!(step.gain, Baseline);
    live.audio_event(&mut catalog, EPOCH, &Event::Lost);
    assert!(live.disconnected());
    assert_eq!(live.playback_id(s), None);
    live.reconnect(&mut catalog, Epoch(2));
    let again = StreamId {
        epoch: Epoch(2),
        ..s
    };
    live.audio_event(&mut catalog, Epoch(2), &Event::Added(again));
    assert_ne!(live.playback_id(again).unwrap(), new);
}
