//! A measurement can arrive before its source is identified. Neither row
//! order nor the order in which identities resolve conveys reception order.

use super::Catalog;
use crate::{IdentityId, Playback};

impl Catalog {
    /// Record a translated live gain for a resolved member. Supply the original
    /// reception number, strictly increasing across openings and connections.
    /// A delayed attribution may still be older than this member's last gain.
    /// This never changes the current inventory, history or preferences.
    pub fn record_live(&mut self, received: u64, sample: &Playback) {
        let Some(id) = sample.identity else { return };
        if !sample.gain.is_some_and(|g| g.is_finite() && g >= 0.0)
            || self
                .last_live
                .get(&id)
                .is_some_and(|(last, _)| received <= *last)
            || !self.known.values().any(|app| app.member(id).is_ok())
        {
            return;
        }
        self.last_live.insert(id, (received, sample.clone()));
    }

    /// Last live gain and accompanying fields from that same reading, even
    /// after closure or loss of visibility. Its playback ID may have retired.
    pub fn last_live(&self, id: IdentityId) -> Option<&Playback> {
        self.last_live.get(&id).map(|(_, sample)| sample)
    }
}
