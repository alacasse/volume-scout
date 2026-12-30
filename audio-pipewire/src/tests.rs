use super::*;
use crate::connection::{Discovery, Target, Targets, classify, iteration_event};
use audio_engine::{Levels, Serial, StreamId};
use pipewire::core::PW_ID_CORE;

fn stream(epoch: u64, serial: u64) -> StreamId {
    StreamId {
        epoch: Epoch(epoch),
        serial: Serial(serial),
    }
}

// Negative Linux errno values as delivered by the native core listener.
const NO_ENTRY: i32 = -2;
const STALE: i32 = -116;

#[test]
fn only_interrupted_waits_preserve_the_connection_on_iteration_error() {
    const INTERRUPTED: i32 = -4;
    for result in [0, 1, 4, INTERRUPTED] {
        assert!(iteration_event(result).is_none());
    }
    for result in [-1, -5, -9, -11, -32, i32::MIN] {
        assert!(matches!(iteration_event(result), Some(Event::Lost)));
    }
    // A server-reported core error is not an interrupted local wait.
    assert!(matches!(
        classify(&mut Targets::<()>::new(), PW_ID_CORE, INTERRUPTED, ""),
        Some(Event::Lost)
    ));
}

#[test]
fn discovery_waits_for_registry_bindings_and_subscriptions_in_order() {
    let mut phase = Discovery::Registry(Epoch(2), 15);
    // A reply left in the queue by the previous connection can carry
    // the exact sequence number awaited by the new one.
    assert!(phase.done(Epoch(1), 15, || panic!()).is_none());
    assert!(phase.done(Epoch(2), 15, || Ok(42)).is_none());
    assert!(matches!(phase, Discovery::Bindings(Epoch(2), 42)));
    assert!(phase.done(Epoch(2), 7, || panic!()).is_none());
    assert!(phase.done(Epoch(1), 42, || panic!()).is_none());
    assert!(phase.done(Epoch(2), 42, || Ok(81)).is_none());
    assert!(matches!(phase, Discovery::Subscriptions(Epoch(2), 81)));
    assert!(phase.done(Epoch(2), 42, || panic!()).is_none());
    assert!(phase.done(Epoch(1), 81, || panic!()).is_none());
    assert!(matches!(
        phase.done(Epoch(2), 81, || panic!()),
        Some(Event::Ready)
    ));
    assert!(phase.done(Epoch(2), 81, || panic!()).is_none());
}

#[test]
fn failed_sync_invalidates_discovery() {
    for mut phase in [
        Discovery::Registry(Epoch(2), 55),
        Discovery::Bindings(Epoch(2), 55),
    ] {
        assert!(matches!(
            phase.done(Epoch(2), 55, || Err(Error::CreationFailed)),
            Some(Event::Gap)
        ));
    }
}

#[test]
fn unavailable_props_clear_measurements_without_closing_the_node() {
    let s = stream(1, 43);
    let mut targets = Targets::<()>::from([(
        7,
        Target::Measuring {
            stream: s,
            awaiting_reply: true,
        },
    )]);
    // Missing, unsupported and denied Props all invalidate the reading.
    for reason in [NO_ENTRY, -95, -13] {
        let Some(Event::Props(id, levels)) = classify(&mut targets, 7, reason, "") else {
            panic!()
        };
        assert_eq!(id, s);
        assert_eq!(levels, Levels::default());
        assert!(matches!(
            targets[&7],
            Target::Measuring {
                awaiting_reply: false,
                ..
            }
        ));
    }
}

#[test]
fn late_bind_error_only_ignored_for_removed_proxy() {
    for reason in [NO_ENTRY, STALE] {
        let mut targets = Targets::from([(8, Target::Binding)]);
        assert!(matches!(
            classify(&mut targets, 8, reason, ""),
            Some(Event::Gap)
        ));
        targets.get_mut(&8).unwrap().retire(23, ());
        assert!(classify(&mut targets, 8, reason, "").is_none());
        assert!(matches!(
            classify(&mut targets, 8, -5, ""),
            Some(Event::Gap)
        ));
        targets.clear();
        assert!(matches!(
            classify(&mut targets, 8, reason, ""),
            Some(Event::Gap)
        ));
    }
}

#[test]
fn registry_and_connection_errors_report_gap_and_loss() {
    let mut targets = Targets::<()>::new();
    assert!(matches!(
        classify(&mut targets, 7, NO_ENTRY, ""),
        Some(Event::Gap)
    ));
    assert!(matches!(
        classify(&mut targets, PW_ID_CORE, NO_ENTRY, ""),
        Some(Event::Lost)
    ));
}

#[test]
fn removed_pending_subscription_can_fail_once_without_losing_other_playbacks() {
    let brief = stream(1, 91);
    let mut targets = Targets::from([(
        8,
        Target::Measuring {
            stream: brief,
            awaiting_reply: true,
        },
    )]);
    let core = PW_ID_CORE;
    let diagnostic = "unknown resource 8 op:1";
    assert!(matches!(
        classify(&mut targets, core, NO_ENTRY, diagnostic),
        Some(Event::Lost)
    ));

    targets.get_mut(&8).unwrap().retire(23, ());
    assert!(classify(&mut targets, core, NO_ENTRY, diagnostic).is_none());
    assert!(matches!(
        classify(&mut targets, core, NO_ENTRY, diagnostic),
        Some(Event::Lost)
    ));
}

#[test]
fn core_error_requires_exact_diagnostic_and_retired_unanswered_subscription() {
    let core = PW_ID_CORE;
    let diagnostic = "unknown resource 8 op:1";
    let mut targets = Targets::from([
        (
            8,
            Target::Measuring {
                stream: stream(1, 91),
                awaiting_reply: true,
            },
        ),
        (9, Target::Binding),
        (
            10,
            Target::Measuring {
                stream: stream(1, 92),
                awaiting_reply: false,
            },
        ),
    ]);
    for target in targets.values_mut() {
        target.retire(23, ());
    }
    for (result, message) in [
        (STALE, diagnostic),
        (NO_ENTRY, "unknown resource 9 op:1"),
        (NO_ENTRY, "unknown resource 10 op:1"),
        (NO_ENTRY, "unknown resource 91 op:1"),
        (NO_ENTRY, "unknown resource 8 op:2"),
        (NO_ENTRY, "unknown resource 8 op:1 extra"),
        (NO_ENTRY, "unknown resource 08 op:1"),
        (NO_ENTRY, "prefix unknown resource 8 op:1"),
        (NO_ENTRY, ""),
    ] {
        assert!(
            matches!(
                classify(&mut targets, core, result, message),
                Some(Event::Lost)
            ),
            "{message}"
        );
    }
    targets.remove(&8);
    assert!(matches!(
        classify(&mut targets, core, NO_ENTRY, diagnostic),
        Some(Event::Lost)
    ));
}

#[test]
fn state_codes_include_error_and_unknown_without_reading_error_text() {
    use audio_engine::NodeState;
    for (code, state) in [
        (-1, NodeState::Error),
        (0, NodeState::Creating),
        (1, NodeState::Suspended),
        (2, NodeState::Idle),
        (3, NodeState::Running),
        (4, NodeState::Unknown),
    ] {
        assert_eq!(connection::node_state(code), state);
    }
}
