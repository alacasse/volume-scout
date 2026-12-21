//! Preferences only. A request says nothing about a loaded rule or a playback.

use crate::{IdentityId, Membership};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inheritance {
    Inherit,
    Exclude,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Protection {
    pub enabled: bool,
    pub custom_gain: Option<f64>,
}

impl Protection {
    pub fn desired_gain(self) -> f64 {
        self.custom_gain.unwrap_or(1.0)
    }

    /// The identity's request, even while globally suspended.
    pub fn requested_gain(self, inheritance: Inheritance) -> Option<f64> {
        (self.enabled && inheritance == Inheritance::Inherit).then(|| self.desired_gain())
    }
}

/// Only the catalog can issue a preview. Both options concern the same
/// identity and the same destination, including while suspended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupPreview {
    pub(crate) identity: IdentityId,
    pub(crate) source: Membership,
    pub(crate) destination: Membership,
    pub(crate) before: Option<f64>,
    pub(crate) protection: Protection,
}

impl GroupPreview {
    pub fn identity(self) -> IdentityId {
        self.identity
    }

    pub fn current_request(self) -> Option<f64> {
        self.before
    }

    pub fn request_after(self, choice: Inheritance) -> Option<f64> {
        self.protection.requested_gain(choice)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeparationChoice {
    KeepRequest,
    Disable,
}

/// The detached identity starts with the current group's gain preference.
/// Its new application can keep the identity's request or start unchecked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeparationPreview {
    pub(crate) identity: IdentityId,
    pub(crate) source: Membership,
    pub(crate) suggested: Protection,
}

impl SeparationPreview {
    pub fn identity(self) -> IdentityId {
        self.identity
    }

    pub fn suggested_protection(self) -> Protection {
        self.suggested
    }
}
