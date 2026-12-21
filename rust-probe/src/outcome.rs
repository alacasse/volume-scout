//! One inactive operation on the loop thread. A readback only records
//! the verified temporary stream. Neither disk nor future playback is known.
use serde_json::{Value as Json, json};

#[derive(Default)]
pub enum Outcome {
    #[default]
    Open,
    Requested(u64),
    ReadBack(u64),
    Finished,
}

impl Outcome {
    pub fn attempt(&mut self, serial: u64, write: impl FnOnce()) {
        if matches!(self, Self::Open) {
            *self = Self::Requested(serial);
            write();
        }
    }

    pub fn read_back(&mut self, serial: u64) {
        if matches!(self, Self::Requested(expected) if *expected == serial) {
            *self = Self::ReadBack(serial);
        }
    }

    pub fn finish(&mut self, error: Option<&'static str>) -> Option<Json> {
        let reason = error.unwrap_or("missing readback");
        match std::mem::replace(self, Self::Finished) {
            Self::Open => Some(json!({"event":"rejected","reason":reason})),
            Self::Requested(serial) => {
                Some(json!({"event":"unconfirmed","serial":serial,"reason":reason}))
            }
            // The driver already received the levels in the state event.
            Self::ReadBack(serial) if reason == "reap" => {
                Some(json!({"event":"read-back","serial":serial,"reason":reason}))
            }
            Self::ReadBack(serial) => Some(json!({"event":"closed","serial":serial})),
            Self::Finished => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requested() -> Outcome {
        let mut operation = Outcome::default();
        let mut writes = 0;
        operation.attempt(42, || writes += 1);
        operation.attempt(42, || writes += 1);
        assert_eq!(writes, 1);
        operation
    }

    fn uncertain(reason: &'static str) -> Json {
        json!({"event":"unconfirmed","serial":42,"reason":reason})
    }

    #[test]
    fn loss_before_call_prevents_write() {
        let mut op = Outcome::default();
        assert_eq!(
            op.finish(Some("disconnected")),
            Some(json!({"event":"rejected","reason":"disconnected"}))
        );
        op.attempt(42, || panic!("late write"));
        assert_eq!(op.finish(None), None);
    }

    #[test]
    fn loss_after_call_without_readback() {
        let mut op = requested();
        op.read_back(43);
        assert_eq!(
            op.finish(Some("disconnected")),
            Some(uncertain("disconnected"))
        );
    }

    #[test]
    fn loss_after_readback_keeps_only_live_evidence() {
        let mut op = requested();
        op.read_back(42);
        assert_eq!(
            op.finish(Some("disconnected")),
            Some(json!({"event":"closed","serial":42}))
        );
        assert_eq!(op.finish(None), None);
    }

    #[test]
    fn timeout_does_not_retry() {
        let mut op = requested();
        assert_eq!(op.finish(Some("timeout")), Some(uncertain("timeout")));
        op.attempt(42, || panic!("retry"));
        assert_eq!(op.finish(Some("disconnected")), None);
    }

    #[test]
    fn duplicate_loss_has_one_terminal() {
        let mut op = requested();
        assert_eq!(
            op.finish(Some("disconnected")),
            Some(uncertain("disconnected"))
        );
        assert_eq!(op.finish(Some("disconnected")), None);
    }

    #[test]
    fn late_response_cannot_reopen_operation() {
        let mut op = requested();
        assert_eq!(
            op.finish(Some("disconnected")),
            Some(uncertain("disconnected"))
        );
        op.read_back(42);
        op.attempt(42, || panic!("retry"));
        assert_eq!(op.finish(None), None);
    }
}
