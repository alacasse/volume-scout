//! The engine supplies ordered facts. Only the fixture supplies incident
//! evidence. The intervention is a local collection of hypothetical outcomes.

use audio_engine::Transition;
use volume_scout_core::simulation::{
    GainChange, GainTrial, MixingControls, SimulatedCodexDictation, SimulatedConditions, Step,
    WouldRestore,
};
use volume_scout_core::{Catalog, PlaybackId};
use volume_scout_observer::{Epoch, Event, Identity, Levels, LivePlaybacks, Serial, StreamId};

const EPOCH: Epoch = Epoch(1);
const MUSIC: StreamId = StreamId {
    epoch: EPOCH,
    serial: Serial(70),
};
const OTHER: StreamId = StreamId {
    epoch: EPOCH,
    serial: Serial(71),
};

fn reading(gain: f64) -> Levels {
    Levels {
        gain: Some(gain),
        mute: Some(false),
        channels: Some(vec![0.6, 0.9]),
        map: Some(vec!["FL".into(), "FR".into()]),
        invalid: false,
        ..Levels::default()
    }
}

fn step(t: &Transition) -> Step<'_> {
    let mut step = Step {
        epoch: t.epoch.0,
        received: t.received,
        props: None,
        channel_map: None,
        controls: MixingControls::default(),
    };
    if let audio_engine::Event::Props(_, levels) = &t.event {
        step.props = t.opening.map(|id| PlaybackId(id.number()));
        if !levels.invalid {
            step.channel_map = levels.map.as_deref();
            step.controls = MixingControls {
                floor: levels.floor,
                locked: levels.locked,
                soft_mute: levels.soft_mute,
                soft_channels: levels.soft_channels.clone(),
            };
        }
    }
    step
}

struct Scenario {
    catalog: Catalog,
    live: LivePlaybacks,
    trial: Option<GainTrial>,
    music: PlaybackId,
    dictation: SimulatedCodexDictation,
    conditions: SimulatedConditions,
}

impl Scenario {
    fn new(before: Levels, after: Levels, role: Option<&str>) -> Self {
        let mut catalog = Catalog::new([]).unwrap();
        let mut live = LivePlaybacks::new(&mut catalog, EPOCH);
        let player = Identity::new(None, Some("Music"), Some("music"), role);
        for event in [
            Event::Added(OTHER),
            Event::Added(MUSIC),
            Event::Identified(MUSIC, player),
            Event::Ready,
        ] {
            live.apply(&mut catalog, EPOCH, &event).unwrap();
        }
        let music = live.playback_id(MUSIC).unwrap();
        let base = live
            .apply(&mut catalog, EPOCH, &Event::Props(MUSIC, before))
            .unwrap();
        let mut trial = GainTrial::start(&catalog, step(&base));
        let drop = live
            .apply(&mut catalog, EPOCH, &Event::Props(MUSIC, after))
            .unwrap();
        if let Some(t) = &mut trial {
            t.observe(&catalog, step(&drop));
        }

        // Invented for this test. No event establishes that Codex dictation
        // caused this particular scalar gain change, ended, or was isolated.
        let change = GainChange {
            playback: music,
            received: drop.received,
        };
        Self {
            catalog,
            live,
            trial,
            music,
            dictation: SimulatedCodexDictation {
                affected_build_confirmed: true,
                applied: Some((7, change)),
                clean_end: Some(7),
            },
            conditions: SimulatedConditions {
                opted_in: true,
                continuous: true,
                isolated_to_opening: true,
                no_user_gesture: true,
                no_competing_episode: true,
            },
        }
    }

    fn typical() -> Self {
        Self::new(reading(0.5), reading(0.125), None)
    }

    fn send(&mut self, event: Event) {
        let t = self.live.apply(&mut self.catalog, EPOCH, &event).unwrap();
        self.trial
            .as_mut()
            .unwrap()
            .observe(&self.catalog, step(&t));
    }

    fn collect(self) -> Vec<WouldRestore> {
        let mut outcomes = Vec::new();
        if let Some(mut trial) = self.trial {
            let effect = self.dictation.confirmed_effect();
            // Duplicate notification of the same end must be harmless.
            for _ in 0..2 {
                outcomes.extend(trial.finish(
                    &self.catalog,
                    self.live.engine().received(),
                    effect,
                    &self.conditions,
                ));
            }
        }
        outcomes
    }
}

#[test]
fn confirmed_end_would_restore_only_the_live_reference_once() {
    for (base, low) in [(0.5, 0.125), (0.3, 0.0)] {
        let mut s = Scenario::new(reading(base), reading(low), None);
        s.send(Event::Props(OTHER, reading(0.8)));
        let music = s.music;
        assert_eq!(
            s.collect(),
            [WouldRestore {
                playback: music,
                gain: base
            }]
        );
    }
}

#[test]
fn identical_trace_requires_independent_evidence_and_opt_in() {
    let control = Scenario::typical();
    let playback = control.music;
    assert_eq!(
        control.collect(),
        [WouldRestore {
            playback,
            gain: 0.5
        }]
    );

    let variants: &[fn(&mut Scenario)] = &[
        |s: &mut Scenario| s.dictation.affected_build_confirmed = false,
        |s| s.dictation.applied = None,
        |s| s.dictation.applied.as_mut().unwrap().1.playback = s.live.playback_id(OTHER).unwrap(),
        |s| s.dictation.applied.as_mut().unwrap().1.received -= 1,
        |s| s.dictation.clean_end = None,
        |s| s.dictation.clean_end = Some(8),
        |s| s.conditions.opted_in = false,
        |s| s.conditions.continuous = false,
        |s| s.conditions.isolated_to_opening = false,
        // A user chose exactly 0.125. There need not be a second Props.
        |s| s.conditions.no_user_gesture = false,
        |s| s.conditions.no_competing_episode = false,
    ];
    for withhold in variants {
        let mut s = Scenario::typical();
        withhold(&mut s);
        assert!(s.collect().is_empty());
    }
}

#[test]
fn shared_profile_unknown_fields_or_other_changes_prevent_restoration() {
    assert!(
        Scenario::new(reading(0.5), reading(0.125), Some("Notification"))
            .collect()
            .is_empty()
    );
    let variants: &[fn(&mut Levels)] = &[
        |l: &mut Levels| l.gain = None,
        |l| l.gain = Some(f64::NAN),
        |l| l.mute = None,
        |l| l.mute = Some(true),
        |l| l.channels = None,
        |l| l.channels = Some(vec![0.9, 0.6]),
        |l| l.map = None,
        |l| l.map.as_mut().unwrap().reverse(),
        |l| l.invalid = true,
    ];
    for change in variants {
        let mut before = reading(0.5);
        let mut after = reading(0.125);
        change(&mut before);
        change(&mut after);
        assert!(
            Scenario::new(before, reading(0.125), None)
                .collect()
                .is_empty()
        );
        assert!(
            Scenario::new(reading(0.5), after, None)
                .collect()
                .is_empty()
        );
    }
}

#[test]
fn intervening_events_revoke_the_trial_even_if_the_value_returns() {
    for gain in [0.125, 0.3, 0.5] {
        let mut s = Scenario::typical();
        s.send(Event::Props(MUSIC, reading(gain)));
        s.send(Event::Props(MUSIC, reading(0.125)));
        assert!(s.collect().is_empty());
    }
    // Contradictory identifiers can invalidate the live measurement even
    // when name and binary still resolve to the same catalog member.
    let mut s = Scenario::typical();
    let member = s.catalog.playback(s.music).unwrap().identity.unwrap();
    for id in ["a", "b"] {
        let source = Identity::new(Some(id), Some("Music"), Some("music"), None);
        s.send(Event::Identified(MUSIC, source));
    }
    let current = s.catalog.playback(s.music).unwrap();
    assert_eq!(current.identity, Some(member));
    assert_eq!(current.gain, None);
    assert!(s.collect().is_empty());

    // A missed transition, even immediately before the decision.
    for subsequent in [false, true] {
        let mut s = Scenario::typical();
        s.live
            .apply(&mut s.catalog, EPOCH, &Event::Props(MUSIC, reading(0.125)))
            .unwrap();
        if subsequent {
            s.send(Event::Props(OTHER, reading(0.8)));
        }
        assert!(s.collect().is_empty());
    }
    // Direct reconnection invalidates the projection without a new event.
    let mut s = Scenario::typical();
    s.live.reconnect(&mut s.catalog, Epoch(2));
    assert!(s.collect().is_empty());

    for event in [Event::Gap, Event::Lost, Event::Added(MUSIC)] {
        let mut s = Scenario::typical();
        s.send(event);
        assert!(s.live.disconnected());
        assert!(s.collect().is_empty());
    }
    let mut s = Scenario::typical();
    s.send(Event::Removed(MUSIC));
    s.send(Event::Added(MUSIC));
    s.send(Event::Props(MUSIC, reading(0.125)));
    assert_ne!(s.live.playback_id(MUSIC), Some(s.music));
    assert!(s.collect().is_empty());
}

#[test]
fn mixing_changes_and_locked_volumes_prevent_a_gain_only_trial() {
    let full = |gain| Levels {
        floor: Some(0.0),
        ceiling: Some(10.0),
        locked: Some(false),
        soft_mute: Some(false),
        soft_channels: Some(vec![1.0, 0.5]),
        ..reading(gain)
    };
    let control = Scenario::new(full(0.5), full(0.125), None);
    assert_eq!(control.collect().len(), 1);
    let variants: &[fn(&mut Levels)] = &[
        |l| l.ceiling = Some(0.5),
        |l| l.ceiling = None,
        |l| l.floor = Some(0.1),
        |l| l.locked = None,
        |l| l.soft_mute = Some(true),
        |l| l.soft_channels = Some(vec![0.5, 1.0]),
    ];
    for change in variants {
        let mut low = full(0.125);
        change(&mut low);
        assert!(Scenario::new(full(0.5), low, None).collect().is_empty());
    }
    let locked = |gain| Levels {
        locked: Some(true),
        ..full(gain)
    };
    assert!(
        Scenario::new(locked(0.5), locked(0.125), None)
            .collect()
            .is_empty()
    );
    for gain in [Some(0.5), None] {
        let ceiling_only = Levels {
            gain,
            ceiling: Some(0.5),
            ..full(0.5)
        };
        let mut scenario = Scenario::new(full(0.5), ceiling_only, None);
        scenario.send(Event::State(MUSIC, audio_engine::NodeState::Running));
        assert!(scenario.collect().is_empty());
    }
}
