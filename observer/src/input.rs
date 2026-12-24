//! Evidence supplied by the caller in connection order.
use audio_engine::GraphEvent;
pub use audio_engine::{Epoch, Levels, NodeState, Serial, StreamId};
use volume_scout_core::{AudioProperties, ProfileKey, RestorationScope};

/// Unverified application evidence from a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub(crate) raw: audio_engine::Identity,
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
        audio_engine::Identity::new(id, name, binary, role).into()
    }

    /// Mark an internal player so the tracker withdraws its opening without
    /// discovering an application, recording measurements or lifting masks.
    pub fn reserved_player(mut self) -> Self {
        self.reserved = true;
        self
    }

    /// Original media role, independent of the product's restoration scope.
    pub fn role(&self) -> Option<&str> {
        self.raw.role.as_deref()
    }

    pub(crate) fn scope(&self) -> Option<RestorationScope> {
        self.role()
            .filter(|role| *role == "Notification")
            .map(|role| RestorationScope::Shared(role.to_owned()))
    }

    pub(crate) fn properties(&self) -> AudioProperties<'_> {
        AudioProperties {
            app_id: self.raw.id.as_deref(),
            name: self.raw.name.as_deref().filter(|s| !s.is_empty()),
            binary: self.raw.binary.as_deref(),
        }
    }

    /// Exact application key for lifting a history mask, independent of role.
    pub fn application_key(&self) -> Option<ProfileKey> {
        volume_scout_core::application_key(self.properties())
    }
}

impl From<audio_engine::Identity> for Identity {
    fn from(raw: audio_engine::Identity) -> Self {
        Self {
            raw,
            reserved: false,
        }
    }
}

/// Ordered input to [`crate::LivePlaybacks::audio_event`].
#[derive(Debug)]
pub enum Event {
    /// A direct graph observation independent of playback visibility.
    Graph(GraphEvent),
    /// Open a stream, possibly before its properties are known.
    Added(StreamId),
    /// Supply or revise the application's evidence.
    Identified(StreamId, Identity),
    /// Replace the current measurements for an opening.
    Props(StreamId, Levels),
    /// Report the node's processing state independently of any measurements.
    State(StreamId, NodeState),
    /// Close one opening.
    Removed(StreamId),
    /// The initial inventory is complete, even if empty.
    Ready,
    /// The connection ended.
    Lost,
    /// The audio inventory may have missed events.
    Gap,
}

impl From<audio_engine::Event> for Event {
    fn from(event: audio_engine::Event) -> Self {
        use audio_engine::Event as Raw;
        match event {
            Raw::Graph(event) => Self::Graph(event),
            Raw::Added(s) => Self::Added(s),
            Raw::Identified(s, source) => Self::Identified(s, source.into()),
            Raw::Props(s, levels) => Self::Props(s, levels),
            Raw::State(s, state) => Self::State(s, state),
            Raw::Removed(s) => Self::Removed(s),
            Raw::Ready => Self::Ready,
            Raw::Lost => Self::Lost,
            Raw::Gap => Self::Gap,
        }
    }
}

impl Event {
    pub(crate) fn raw(&self) -> audio_engine::Event {
        use audio_engine::Event as Raw;
        match self {
            Self::Graph(event) => Raw::Graph(event.clone()),
            Self::Added(s) => Raw::Added(*s),
            Self::Identified(s, source) => Raw::Identified(*s, source.raw.clone()),
            Self::Props(s, levels) => Raw::Props(*s, levels.clone()),
            Self::State(s, state) => Raw::State(*s, *state),
            Self::Removed(s) => Raw::Removed(*s),
            Self::Ready => Raw::Ready,
            Self::Lost => Raw::Lost,
            Self::Gap => Raw::Gap,
        }
    }
}
