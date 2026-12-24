//! Translate a single backend observation without changing the catalog.
use crate::{Identity, Levels, StreamId};
use audio_engine::OpeningIds;
use volume_scout_core::{AppIdScope, AudioProperties, Playback, PlaybackId};

/// Use one allocator for the lifetime of a catalog, including reconnects.
#[derive(Default)]
pub struct PlaybackIds {
    ids: OpeningIds,
}

impl PlaybackIds {
    /// Returns None only for a new opening after the ID space is exhausted.
    pub fn id_for(&mut self, stream: StreamId) -> Option<PlaybackId> {
        self.ids.id_for(stream).map(|id| PlaybackId(id.number()))
    }

    /// End one opening, even if its backend identifiers might return.
    pub fn release(&mut self, stream: StreamId) {
        self.ids.release(stream);
    }

    /// Forget all open streams on disconnect without recycling their IDs.
    pub fn clear(&mut self) {
        self.ids.clear();
    }
}

/// Raw evidence for Core discovery or recognition and an unattributed playback.
/// The original Levels retains the channel map for backend operations.
#[derive(Debug)]
pub struct PlaybackObservation<'a> {
    /// Evidence for catalog discovery or recognition.
    pub properties: AudioProperties<'a>,
    /// Validated measurements with no catalog member assigned.
    pub playback: Playback,
    /// Backend error or malformed measurements. Missing fields alone are valid.
    pub invalid_levels: bool,
}

impl<'a> PlaybackObservation<'a> {
    /// A backend observation cannot establish exclusive ownership of an ID.
    pub const APP_ID_SCOPE: AppIdScope = AppIdScope::SharedOrUnknown;

    /// Keep valid measurements independent even when another field is malformed.
    pub fn new(id: PlaybackId, identity: Option<&'a Identity>, levels: &Levels) -> Self {
        Self::from_validated(id, identity, &levels.validated())
    }

    pub(crate) fn from_validated(
        id: PlaybackId,
        identity: Option<&'a Identity>,
        levels: &Levels,
    ) -> Self {
        let properties = identity.map_or_else(AudioProperties::default, Identity::properties);
        let scope = identity.and_then(Identity::scope);

        Self {
            properties,
            playback: Playback {
                id,
                identity: None,
                gain: levels.gain,
                ceiling: levels.ceiling,
                mute: levels.mute,
                channels: levels.channels.clone(),
                scope,
            },
            invalid_levels: levels.invalid,
        }
    }
}
