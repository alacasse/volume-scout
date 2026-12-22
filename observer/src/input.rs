//! Evidence supplied by the caller in connection order.
use volume_scout_core::{AudioProperties, ProfileKey};

/// Monotonically increasing connection number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Epoch(pub u64);

/// Backend object serial, scoped to one connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Serial(pub u64);

/// A backend stream address. Each opening gets a separate playback ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StreamId {
    /// Connection that owns the stream.
    pub epoch: Epoch,
    /// Object serial within that connection.
    pub serial: Serial,
}

/// Unverified application evidence from a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    id: Option<String>,
    name: Option<String>,
    binary: Option<String>,
    pub(crate) notification: bool,
    pub(crate) reserved: bool,
}

impl Identity {
    /// Capture application properties separately from the media role.
    pub fn new(
        id: Option<&str>,
        name: Option<&str>,
        binary: Option<&str>,
        role: Option<&str>,
    ) -> Self {
        Self {
            id: id.map(str::to_owned),
            name: name.filter(|s| !s.is_empty()).map(str::to_owned),
            binary: binary.map(str::to_owned),
            notification: role == Some("Notification"),
            reserved: false,
        }
    }

    /// Mark an internal player so the tracker withdraws its opening without
    /// discovering an application, recording measurements or lifting masks.
    pub fn reserved_player(mut self) -> Self {
        self.reserved = true;
        self
    }

    pub(crate) fn properties(&self) -> AudioProperties<'_> {
        AudioProperties {
            app_id: self.id.as_deref(),
            name: self.name.as_deref(),
            binary: self.binary.as_deref(),
        }
    }

    /// Exact application key for lifting a history mask, independent of role.
    /// The historical Codex key never substitutes for raw recognition evidence.
    pub fn application_key(&self) -> Option<ProfileKey> {
        if self.name.as_deref() == Some("Chromium")
            && matches!(
                self.binary.as_deref(),
                Some("ChatGPT" | "ChatGPT (deleted)")
            )
        {
            return Some(ProfileKey::AppId("local.codex.playback".into()));
        }
        self.id
            .as_ref()
            .filter(|s| !s.is_empty())
            .cloned()
            .map(ProfileKey::AppId)
            .or_else(|| self.name.clone().map(ProfileKey::AppName))
    }
}

/// Independently optional measurements in backend channel order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    /// Scalar playback gain, independent of mute and channel levels.
    pub gain: Option<f64>,
    /// Explicit mute state, if supplied.
    pub mute: Option<bool>,
    /// Channel labels in the same order as the channel levels.
    pub map: Option<Vec<String>>,
    /// Per-channel levels without gain or mute applied.
    pub channels: Option<Vec<f64>>,
    /// An input error can coexist with usable individual fields.
    pub invalid: bool,
}

/// Ordered input to [`crate::LivePlaybacks::audio_event`].
#[derive(Debug)]
pub enum Event {
    /// Open a stream, possibly before its properties are known.
    Added(StreamId),
    /// Supply or revise the application's evidence.
    Identified(StreamId, Identity),
    /// Replace the current measurements for an opening.
    Props(StreamId, Levels),
    /// Close one opening.
    Removed(StreamId),
    /// The initial inventory is complete, even if empty.
    Ready,
    /// The connection ended.
    Lost,
    /// The audio inventory may have missed events.
    Gap,
}
