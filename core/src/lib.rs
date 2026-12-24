//! In-memory application catalog. Callers can supply recognized identities
//! or match audio properties before submitting a complete observation.
//! No audio backend or persistent storage is involved.

mod catalog;
mod compatibility;
mod protection;
mod recognition;

/// Pure simulation of hypothetical outcomes for synthetic incidents.
pub mod simulation;

pub use catalog::discovery::{
    CatalogEntry, DiscoveryError, HistoryEntry, HistoryError, HistoryKey,
};
pub use catalog::preferences::{
    ApplicationPreference, MemberPreference, PreferenceError, Preferences,
};
pub use catalog::profiles::{ProfileKey, ProfileScan, ProfileScope, ProfileStatus, SavedProfile};
pub use catalog::{
    Activity, Application, ApplicationId, Catalog, CatalogError, Identity, Membership,
};

use compatibility::Compatibility;
pub use compatibility::application_key;
pub use protection::{GroupPreview, Inheritance, Protection, SeparationChoice, SeparationPreview};
pub use recognition::{AppIdScope, AudioProperties, Criteria, CriteriaError, Recognition};

/// A source handle local to a catalog. Assigned by the caller for supplied
/// sources, or by the catalog on restoration or discovery.
/// Never carry it between catalogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IdentityId(pub u64);

/// The caller must distinguish separate openings, including across reconnects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaybackId(pub u64);

/// The supplied profile key describes potential reuse, never attribution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestorationScope {
    Dedicated(String),
    Shared(String),
}

/// Missing measurements are independent. A muted or unmeasured playback
/// still counts as open.
#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    pub id: PlaybackId,
    pub identity: Option<IdentityId>,
    pub gain: Option<f64>,
    /// Upper mixing limit from this same reading, if reported.
    pub ceiling: Option<f64>,
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
    pub scope: Option<RestorationScope>,
}
