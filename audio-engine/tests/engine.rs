use audio_engine::{
    Engine, Epoch, Event, Identity, Inventory, Levels, Serial, StreamId, Transition,
};

const FIRST: Epoch = Epoch(1);
const A: StreamId = StreamId {
    epoch: FIRST,
    serial: Serial(1),
};
const B: StreamId = StreamId {
    epoch: FIRST,
    serial: Serial(2),
};

fn apply(engine: &mut Engine, event: Event) -> Transition {
    let change = engine.apply(engine.epoch(), &event).unwrap();
    assert_eq!(change.received, engine.received());
    assert_eq!(change.epoch, engine.epoch());
    change
}

fn gain(stream: StreamId, value: f64) -> Event {
    Event::Props(
        stream,
        Levels {
            gain: Some(value),
            ..Levels::default()
        },
    )
}

#[test]
fn ordered_facts_survive_a_brief_opening_during_discovery() {
    let mut engine = Engine::new(FIRST);
    let added = apply(&mut engine, Event::Added(A));
    let measured = apply(&mut engine, gain(A, 0.25));
    let removed = apply(&mut engine, Event::Removed(A));
    assert_eq!(engine.inventory(), Inventory::Discovering);
    let ready = apply(&mut engine, Event::Ready);
    assert_eq!(engine.inventory(), Inventory::Ready);
    assert!(engine.openings().is_empty());
    assert_eq!(measured.event, gain(A, 0.25));
    assert_eq!(measured.opening, Some(added.opening.unwrap()));
    assert_eq!(removed.opening, measured.opening);
    assert_eq!(ready.opening, None);
    assert_eq!(
        [added, measured, removed, ready].map(|t| t.received),
        [1, 2, 3, 4]
    );
}

#[test]
fn identification_preserves_measurement_order_and_repetitions_advance_it() {
    let mut engine = Engine::new(FIRST);
    apply(&mut engine, Event::Added(A));
    let first = apply(&mut engine, gain(A, 0.25));
    apply(&mut engine, Event::Added(B));
    let second = apply(&mut engine, gain(B, 0.5));
    apply(&mut engine, Event::Removed(B));
    for binary in [None, Some("player"), Some("other")] {
        let source = Identity::new(Some("shared"), Some("Game"), binary, Some("Custom role"));
        let update = apply(&mut engine, Event::Identified(A, source.clone()));
        let current = engine.opening(A).unwrap();
        assert_eq!(current.identity.as_ref(), Some(&source));
        assert_eq!(update.opening, Some(current.id));
        let measurement = current.measurement.as_ref().unwrap();
        assert_eq!(measurement.received, first.received);
        assert_eq!(measurement.levels.gain, Some(0.25));
    }
    let repeat = apply(&mut engine, gain(A, 0.25));
    assert!(first.received < second.received && second.received < repeat.received);
    assert_eq!(repeat.event, first.event);
    assert_eq!(
        engine
            .opening(A)
            .unwrap()
            .measurement
            .as_ref()
            .unwrap()
            .received,
        repeat.received
    );
}

#[test]
fn two_consumers_read_the_same_openings_and_transition_without_draining() {
    let mut engine = Engine::new(FIRST);
    for (stream, value) in [(B, 0.0), (A, 0.5)] {
        apply(&mut engine, Event::Added(stream));
        apply(
            &mut engine,
            Event::Identified(stream, Identity::new(None, Some("Chromium"), None, None)),
        );
        apply(&mut engine, gain(stream, value));
    }
    apply(&mut engine, Event::Ready);
    let update = apply(&mut engine, gain(A, 0.25));
    let mixer = |state: &Engine, change: &Transition| {
        assert_eq!(state.inventory(), Inventory::Ready);
        assert_eq!(change.received, state.received());
        state
            .openings()
            .iter()
            .map(|o| (o.id, o.measurement.as_ref().unwrap().levels.gain))
            .collect::<Vec<_>>()
    };
    let meter = |state: &Engine, change: &Transition| {
        let current = state
            .openings()
            .iter()
            .find(|o| Some(o.id) == change.opening)
            .unwrap();
        assert_eq!(
            current.identity.as_ref().unwrap().name.as_deref(),
            Some("Chromium")
        );
        assert_eq!(
            current.measurement.as_ref().unwrap().received,
            change.received
        );
        current.id
    };
    let rows = mixer(&engine, &update);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].0, rows[1].0);
    assert_eq!(rows[0].1, Some(0.0));
    assert_eq!(rows[1], (meter(&engine, &update), Some(0.25)));
    assert_eq!(mixer(&engine, &update), rows);
}

#[test]
fn invalid_fields_are_independent_and_unknowns_replace_prior_values() {
    let mut engine = Engine::new(FIRST);
    apply(&mut engine, Event::Added(A));
    let labels = vec!["FR".to_owned(), "FL".to_owned(), "#99".to_owned()];
    let levels = Levels {
        gain: Some(f64::NAN),
        mute: Some(true),
        map: Some(labels.clone()),
        channels: Some(vec![0.0, 0.75, 1.5]),
        invalid: false,
        ..Levels::default()
    };
    let update = apply(&mut engine, Event::Props(A, levels));
    let expected = Levels {
        gain: None,
        mute: Some(true),
        map: Some(labels.clone()),
        channels: Some(vec![0.0, 0.75, 1.5]),
        invalid: true,
        ..Levels::default()
    };
    assert_eq!(update.event, Event::Props(A, expected.clone()));
    assert_eq!(
        engine
            .opening(A)
            .unwrap()
            .measurement
            .as_ref()
            .unwrap()
            .levels,
        expected
    );
    for channels in [vec![], vec![0.25], vec![0.5, -0.5, 1.0], vec![0.5; 65]] {
        let partial = Levels {
            gain: Some(0.0),
            mute: Some(false),
            map: Some(labels.clone()),
            channels: Some(channels),
            invalid: false,
            ..Levels::default()
        };
        let update = apply(&mut engine, Event::Props(A, partial));
        assert_eq!(
            update.event,
            Event::Props(
                A,
                Levels {
                    gain: Some(0.0),
                    mute: Some(false),
                    map: Some(labels.clone()),
                    channels: None,
                    invalid: true,
                    ..Levels::default()
                }
            )
        );
    }
    for invalid in [true, false] {
        let missing = Levels {
            invalid,
            ..Levels::default()
        };
        apply(&mut engine, Event::Props(A, missing.clone()));
        assert_eq!(
            engine
                .opening(A)
                .unwrap()
                .measurement
                .as_ref()
                .unwrap()
                .levels,
            missing
        );
    }
}

#[test]
fn losses_require_new_epochs_and_retire_even_reused_addresses() {
    for loss in [Event::Gap, Event::Lost, Event::Added(A)] {
        let mut engine = Engine::new(FIRST);
        let first = apply(&mut engine, Event::Added(A)).opening.unwrap();
        apply(&mut engine, Event::Removed(A));
        assert_eq!(engine.apply(FIRST, &gain(A, 1.0)), None);
        let second = apply(&mut engine, Event::Added(A)).opening.unwrap();
        assert_ne!(first, second);
        apply(&mut engine, Event::Ready);
        let lost = apply(&mut engine, loss.clone());
        assert_eq!(
            lost.event,
            if loss == Event::Lost {
                Event::Lost
            } else {
                Event::Gap
            }
        );
        assert_eq!(engine.inventory(), Inventory::Lost);
        assert!(engine.openings().is_empty());
        assert_eq!(engine.apply(FIRST, &Event::Ready), None);
        assert!(!engine.reconnect(FIRST));
        assert!(engine.reconnect(Epoch(2)));
        assert_eq!(engine.inventory(), Inventory::Discovering);
        assert_eq!(engine.apply(FIRST, &Event::Ready), None);
        assert_eq!(engine.apply(Epoch(2), &Event::Added(A)), None);
        let new = StreamId {
            epoch: Epoch(2),
            ..A
        };
        let added = apply(&mut engine, Event::Added(new));
        assert_eq!(added.received, lost.received + 1);
        assert!(![first, second].contains(&added.opening.unwrap()));
        assert_eq!(engine.apply(FIRST, &Event::Lost), None);
        assert_eq!(engine.apply(Epoch(2), &Event::Removed(A)), None);
        assert!(!engine.reconnect(FIRST));
        assert_eq!(engine.opening(new).unwrap().measurement, None);
        assert!(engine.reconnect(Epoch(3)));
        assert!(engine.openings().is_empty());
    }
}

#[test]
fn exceeding_capacity_invalidates_the_inventory() {
    let mut engine = Engine::new(FIRST);
    apply(&mut engine, Event::Ready);
    for serial in 1..=256 {
        apply(
            &mut engine,
            Event::Added(StreamId {
                serial: Serial(serial),
                ..A
            }),
        );
    }
    assert_eq!(engine.openings().len(), 256);
    let overflow = apply(
        &mut engine,
        Event::Added(StreamId {
            serial: Serial(257),
            ..A
        }),
    );
    assert_eq!(overflow.event, Event::Gap);
    assert_eq!(engine.inventory(), Inventory::Lost);
    assert!(engine.openings().is_empty());
}

#[test]
fn processing_state_has_its_own_transitions_without_replacing_props() {
    use audio_engine::NodeState::*;
    let mut engine = Engine::new(FIRST);
    let added = apply(&mut engine, Event::Added(A));
    assert_eq!(engine.opening(A).unwrap().state, None);
    let first = apply(&mut engine, Event::State(A, Creating));
    assert_eq!(first.opening, added.opening);
    assert_eq!(engine.opening(A).unwrap().measurement, None);
    apply(&mut engine, Event::Added(B));
    apply(&mut engine, Event::Ready);
    let measured = apply(&mut engine, gain(A, 0.5));
    assert_eq!(engine.opening(A).unwrap().state, Some(Creating));
    let mut previous = measured.received;
    for state in [Suspended, Idle, Running, Running, Error, Unknown] {
        let change = apply(&mut engine, Event::State(A, state));
        assert_eq!(change.event, Event::State(A, state));
        assert_eq!(change.opening, added.opening);
        assert_eq!(change.received, previous + 1);
        previous = change.received;
        let current = engine.opening(A).unwrap();
        assert_eq!(current.state, Some(state));
        let reading = current.measurement.as_ref().unwrap();
        assert_eq!(reading.received, measured.received);
        assert_eq!(reading.levels.gain, Some(0.5));
        assert_eq!(engine.opening(B).unwrap().state, None);
        assert_eq!(engine.inventory(), Inventory::Ready);
    }
    apply(&mut engine, Event::Removed(A));
    assert_eq!(engine.apply(FIRST, &Event::State(A, Idle)), None);
    apply(&mut engine, Event::Added(A));
    assert_eq!(engine.opening(A).unwrap().state, None);
    apply(&mut engine, Event::State(A, Running));
    apply(&mut engine, Event::Gap);
    assert_eq!(engine.apply(FIRST, &Event::State(A, Suspended)), None);
    assert!(engine.reconnect(Epoch(2)));
    let next = StreamId {
        epoch: Epoch(2),
        ..A
    };
    apply(&mut engine, Event::Added(next));
    assert_eq!(engine.apply(Epoch(2), &Event::State(A, Error)), None);
    assert_eq!(engine.opening(next).unwrap().state, None);
}

#[test]
fn two_consumers_see_mixing_limits_with_constant_gain_and_no_invented_defaults() {
    let mut engine = Engine::new(FIRST);
    apply(&mut engine, Event::Added(A));
    apply(&mut engine, Event::Added(B));
    apply(&mut engine, gain(B, 0.25));
    apply(&mut engine, Event::Ready);
    let mut changes = Vec::new();
    for ceiling in [10.0, 0.5, 0.5, 10.0] {
        let levels = Levels {
            gain: Some(1.0),
            mute: Some(false),
            channels: Some(vec![1.0, 1.0]),
            map: Some(vec!["FR".into(), "FL".into()]),
            ceiling: Some(ceiling),
            floor: Some(0.0),
            locked: Some(false),
            soft_mute: Some(true),
            soft_channels: Some(vec![0.0, 1.5]),
            invalid: false,
        };
        let update = apply(&mut engine, Event::Props(A, levels.clone()));
        // A live view reads the state. An ordered consumer retains each event.
        let current = engine.opening(A).unwrap().measurement.as_ref().unwrap();
        assert_eq!(current.received, update.received);
        assert_eq!(current.levels, levels);
        changes.push(update);
    }
    apply(&mut engine, Event::Props(A, Levels::default()));
    let current = engine.opening(A).unwrap().measurement.as_ref().unwrap();
    assert_eq!(current.levels, Levels::default());
    let other = engine.opening(B).unwrap().measurement.as_ref().unwrap();
    assert_eq!(other.levels.gain, Some(0.25));
    assert_eq!(other.levels.ceiling, None);
    for (index, event) in changes.iter().enumerate() {
        let Event::Props(A, levels) = &event.event else {
            panic!("expected a mixing update")
        };
        assert_eq!(event.received, changes[0].received + index as u64);
        assert_eq!(levels.ceiling, Some([10.0, 0.5, 0.5, 10.0][index]));
        assert_eq!(levels.gain, Some(1.0));
        assert_eq!(levels.soft_channels, Some(vec![0.0, 1.5]));
    }
}

#[test]
fn malformed_mixing_fields_do_not_discard_independent_controls() {
    let valid = Levels {
        floor: Some(0.0),
        ceiling: Some(10.0),
        locked: Some(true),
        mute: Some(true),
        soft_mute: Some(false),
        gain: Some(0.5),
        channels: Some(vec![1.0, 0.0]),
        soft_channels: Some(vec![0.0, 1.0]),
        map: Some(vec!["FR".into(), "FL".into()]),
        invalid: false,
    };
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        let input = Levels {
            floor: Some(bad),
            channels: Some(vec![0.0, bad]),
            ..valid.clone()
        };
        assert_eq!(
            input.validated(),
            Levels {
                floor: None,
                channels: None,
                invalid: true,
                ..valid.clone()
            }
        );
        let input = Levels {
            ceiling: Some(bad),
            soft_channels: Some(vec![bad, 0.0]),
            ..valid.clone()
        };
        assert_eq!(
            input.validated(),
            Levels {
                ceiling: None,
                soft_channels: None,
                invalid: true,
                ..valid.clone()
            }
        );
    }
    for values in [vec![], vec![0.5], vec![0.0; 65]] {
        let input = Levels {
            soft_channels: Some(values),
            ..valid.clone()
        };
        assert_eq!(
            input.validated(),
            Levels {
                soft_channels: None,
                invalid: true,
                ..valid.clone()
            }
        );
    }
    let no_map = Levels {
        soft_channels: Some(vec![0.0; 64]),
        ..Levels::default()
    };
    assert_eq!(no_map.validated(), no_map);
    assert!(
        Levels {
            soft_channels: Some(vec![1.0; 65]),
            ..Levels::default()
        }
        .validated()
        .invalid
    );
}
