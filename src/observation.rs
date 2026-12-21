//! Translate a single backend observation without changing the catalog.
use crate::domain::{Identity, Key, Levels, StreamId};
use std::collections::{HashMap, hash_map::Entry};
use volume_scout_core::{AppIdScope, AudioProperties, Playback, PlaybackId, RestorationScope};

/// Use one allocator for the lifetime of a catalog, including reconnects.
#[derive(Default)]
pub struct PlaybackIds {
    open: HashMap<StreamId, PlaybackId>,
    last: u64,
}

impl PlaybackIds {
    /// Returns None only for a new opening after the ID space is exhausted.
    pub fn id_for(&mut self, stream: StreamId) -> Option<PlaybackId> {
        match self.open.entry(stream) {
            Entry::Occupied(entry) => Some(*entry.get()),
            Entry::Vacant(entry) => {
                self.last = self.last.checked_add(1)?;
                Some(*entry.insert(PlaybackId(self.last)))
            }
        }
    }

    /// End one opening, even if its backend identifiers might return.
    pub fn release(&mut self, stream: StreamId) {
        self.open.remove(&stream);
    }

    /// Forget all open streams on disconnect without recycling their IDs.
    pub fn clear(&mut self) {
        self.open.clear();
    }
}

/// Raw evidence for Core discovery or recognition and an unattributed playback.
/// The original Levels retains the channel map for backend operations.
#[derive(Debug)]
pub struct PlaybackObservation<'a> {
    pub properties: AudioProperties<'a>,
    pub playback: Playback,
    /// Backend error or malformed measurements. Missing fields alone are valid.
    pub invalid_levels: bool,
}

impl<'a> PlaybackObservation<'a> {
    /// A backend observation cannot establish exclusive ownership of an ID.
    pub const APP_ID_SCOPE: AppIdScope = AppIdScope::SharedOrUnknown;

    pub fn new(id: PlaybackId, identity: Option<&'a Identity>, levels: &Levels) -> Self {
        let properties = identity.map_or_else(AudioProperties::default, |source| AudioProperties {
            app_id: source.raw_app_id(),
            name: source.name.as_deref(),
            binary: source.binary(),
        });
        let scope = match identity.and_then(|source| source.scope.as_ref()) {
            Some(Key::SharedNotification) => Some(RestorationScope::Shared("Notification".into())),
            _ => None,
        };

        let valid = |value: &f64| value.is_finite() && *value >= 0.0;
        let gain = levels.gain.filter(valid);
        let channel_count = 1..=64;
        let map_len = levels.map.as_ref().map(Vec::len);
        let channels = levels.channels.as_ref().filter(|values| {
            channel_count.contains(&values.len())
                && values.iter().all(valid)
                && map_len.is_none_or(|count| count == values.len())
        });
        let invalid_levels = levels.invalid
            || map_len.is_some_and(|count| !channel_count.contains(&count))
            || levels.gain.is_some() != gain.is_some()
            || levels.channels.is_some() != channels.is_some();

        Self {
            properties,
            playback: Playback {
                id,
                identity: None,
                gain,
                mute: levels.mute,
                channels: channels.cloned(),
                scope,
            },
            invalid_levels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Epoch, Serial};

    #[test]
    fn exhausted_ids_preserve_openings_and_never_wrap() {
        let mut ids = PlaybackIds {
            last: u64::MAX - 1,
            ..Default::default()
        };
        let stream = StreamId {
            epoch: Epoch(1),
            serial: Serial(1),
        };
        assert_eq!(ids.id_for(stream), Some(PlaybackId(u64::MAX)));
        assert_eq!(
            ids.id_for(StreamId {
                serial: Serial(2),
                ..stream
            }),
            None
        );
        assert_eq!(ids.id_for(stream), Some(PlaybackId(u64::MAX)));
        ids.clear();
        assert_eq!(ids.id_for(stream), None);
    }
}
