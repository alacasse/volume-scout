//! A measurement can arrive before its source is identified. Neither row
//! order nor the order in which identities resolve conveys reception order.

use super::Catalog;
use crate::{IdentityId, Playback, PlaybackId};

impl Catalog {
    /// Record gain and ceiling independently for a resolved member. Supply
    /// the original reception number across openings and connections.
    /// This never changes the current inventory, history or preferences.
    pub fn record_live(&mut self, received: u64, sample: &Playback) {
        let Some(id) = sample.identity else { return };
        if !self.known.values().any(|app| app.member(id).is_ok()) {
            return;
        }
        let valid = |value: &f64| value.is_finite() && *value >= 0.0;
        let ceiling = sample.ceiling.filter(valid);
        if let Some(value) = ceiling
            && self
                .last_ceiling
                .get(&id)
                .is_none_or(|(last, ..)| received > *last)
        {
            self.last_ceiling.insert(id, (received, sample.id, value));
        }
        if sample.gain.filter(valid).is_some()
            && self
                .last_live
                .get(&id)
                .is_none_or(|(last, _)| received > *last)
        {
            let mut reading = sample.clone();
            reading.ceiling = ceiling;
            self.last_live.insert(id, (received, reading));
        }
    }

    /// Last live gain and accompanying fields from that same reading, even
    /// after closure or loss of visibility. Its playback ID may have retired.
    pub fn last_live(&self, id: IdentityId) -> Option<&Playback> {
        self.last_live.get(&id).map(|(_, sample)| sample)
    }

    /// Last valid ceiling and its opening, even when the gain was unknown.
    /// This reading may predate or follow the member's last gain.
    pub fn last_ceiling(&self, id: IdentityId) -> Option<(PlaybackId, f64)> {
        self.last_ceiling
            .get(&id)
            .map(|&(_, opening, value)| (opening, value))
    }
}
