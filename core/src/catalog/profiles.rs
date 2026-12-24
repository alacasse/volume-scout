//! Remembered restoration settings are neither live readings nor history.
use super::Catalog;
use crate::{AudioProperties, IdentityId};
use std::collections::BTreeSet;

/// The key namespace is significant, including for forgotten entries.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProfileKey {
    AppId(String),
    AppName(String),
    SharedNotification,
    MediaName(String),
    NodeName(String),
    /// Notification uses its existing SharedNotification key.
    MediaRole(String),
}

/// Supply Dedicated only with independent evidence of exclusive scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileScope {
    Dedicated,
    Shared,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedProfile {
    pub key: ProfileKey,
    pub scope: Option<ProfileScope>,
    pub gain: Option<f64>,
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProfileStatus {
    /// No complete observation yet.
    #[default]
    Unknown,
    Current,
    /// The most recent attempt failed. The last complete snapshot is retained.
    Stale,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProfileScan {
    Complete(Vec<SavedProfile>),
    Partial(Vec<SavedProfile>),
}

#[derive(Default)]
pub(super) struct Profiles {
    status: ProfileStatus,
    complete: Vec<SavedProfile>,
    partial: Vec<SavedProfile>,
    forgotten: BTreeSet<ProfileKey>,
    masks_unknown: bool,
}

fn valid(profiles: &[SavedProfile]) -> bool {
    let mut seen = BTreeSet::new();
    let level = |v: &f64| v.is_finite() && *v >= 0.0;
    profiles.iter().all(|profile| {
        let valid_value = |s: &str| !s.is_empty() && !s.contains('\0');
        let dedicated = profile.scope == Some(ProfileScope::Dedicated);
        let valid_key = match &profile.key {
            ProfileKey::AppId(s) | ProfileKey::AppName(s) => valid_value(s),
            ProfileKey::SharedNotification => !dedicated,
            ProfileKey::MediaName(s) | ProfileKey::NodeName(s) => !dedicated && valid_value(s),
            ProfileKey::MediaRole(s) => !dedicated && valid_value(s) && s != "Notification",
        };
        valid_key
            && seen.insert(&profile.key)
            && profile.gain.as_ref().is_none_or(level)
            && profile
                .channels
                .as_ref()
                .is_none_or(|v| !v.is_empty() && v.iter().all(level))
    })
}

impl Catalog {
    /// Apply startup exclusions. None means the forgotten list could not be
    /// read. Neither subsequent restrictions nor scans can undo a mask.
    pub fn restrict_profiles(&mut self, forgotten: Option<Vec<ProfileKey>>) {
        match forgotten {
            Some(keys) => self.profiles.forgotten.extend(keys),
            None => self.profiles.masks_unknown = true,
        }
    }

    /// Supply only the application key of an identified, nontechnical live
    /// opening. This changes visibility only. A role cannot identify a sender.
    pub fn unmask_live_application(&mut self, key: &ProfileKey) {
        if !self.profiles.masks_unknown
            && matches!(key, ProfileKey::AppId(_) | ProfileKey::AppName(_))
        {
            self.profiles.forgotten.remove(key);
        }
    }

    /// None signals uncertain visibility, distinct from a known empty set.
    pub fn profile_masks(&self) -> Option<&BTreeSet<ProfileKey>> {
        (!self.profiles.masks_unknown).then_some(&self.profiles.forgotten)
    }

    /// Reject a malformed or repeated key even in a purported complete scan.
    /// An empty complete scan is authoritative. A read error is an empty partial.
    pub fn update_profiles(&mut self, scan: ProfileScan) -> ProfileStatus {
        let state = &mut self.profiles;
        match scan {
            ProfileScan::Complete(entries) if valid(&entries) => {
                state.complete = entries;
                state.partial.clear();
                state.status = ProfileStatus::Current;
            }
            ProfileScan::Complete(entries) | ProfileScan::Partial(entries) => {
                state.partial = entries;
                if state.status == ProfileStatus::Current {
                    state.status = ProfileStatus::Stale;
                }
            }
        }
        state.status
    }

    pub fn profile_status(&self) -> ProfileStatus {
        self.profiles.status
    }

    /// Unfiltered diagnostics only, including duplicates and masked keys.
    pub fn partial_profiles(&self) -> &[SavedProfile] {
        &self.profiles.partial
    }

    /// Visible profiles in last complete scan order, including stale data.
    /// Recompute links after membership changes. No link creates
    /// a source, supplies a measurement or changes a protection request.
    pub fn profiles(&self) -> impl Iterator<Item = (&SavedProfile, Option<IdentityId>)> {
        self.profiles
            .complete
            .iter()
            .filter(|p| {
                self.profile_masks()
                    .is_some_and(|keys| !keys.contains(&p.key))
            })
            .map(|p| (p, self.profile_identity(p)))
    }

    fn profile_identity(&self, profile: &SavedProfile) -> Option<IdentityId> {
        let (ProfileKey::AppId(id), Some(ProfileScope::Dedicated)) = (&profile.key, profile.scope)
        else {
            return None;
        };
        self.resolve(AudioProperties {
            app_id: Some(id),
            ..Default::default()
        })
        .ok()
        .flatten()
    }
}
