//! Read-only adapters for the Volume Scout catalog.
//!
//! Start with [`load_catalog`] and check both results. Pass the same catalog
//! to [`load_profiles`] and one [`LivePlaybacks`] across connections.
//! All paths and ordered events come from the caller. No audio connection
//! is opened, no settings are applied and no files are written.

mod comparison;
mod input;
mod live;
mod observation;
mod profiles;
mod startup;
mod storage;

pub use audio_engine::{
    Connection, Connections, Coverage, Destination, Direction, Endpoint, GraphEvent, GraphId, Link,
    LinkState, Node, NodeKind, Port,
};
pub use comparison::{Comparison, FieldChange, Reading, ReadingSeries};
pub use input::{Epoch, Event, Identity, Levels, NodeState, Serial, StreamId};
pub use live::LivePlaybacks;
pub use observation::{PlaybackIds, PlaybackObservation};
pub use profiles::{
    ProfileEntry, ProfileProblem, ProfileReport, Scan, apply_profiles, load_profiles, read_profiles,
};
pub use startup::{Startup, load_catalog};
pub use storage::{LoadHistoryError, load_history};
