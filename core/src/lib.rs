//! In-memory application catalog. Callers supply recognized identities and
//! complete observations. No audio backend or persistent storage is involved.

mod catalog;
mod protection;

pub use catalog::{
    Activity, Application, ApplicationId, Catalog, CatalogError, Identity, Membership,
};

pub use protection::{GroupPreview, Inheritance, Protection, SeparationChoice, SeparationPreview};

/// A source recognized by the caller, independent of its display label.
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
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
    pub scope: Option<RestorationScope>,
}
