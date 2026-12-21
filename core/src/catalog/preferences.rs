//! Detached transfer values. Only the catalog manages live choices.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{ApplicationId, Catalog, Entry, Identity};
use crate::{Criteria, IdentityId, Inheritance, Protection};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preferences {
    pub suspended: bool,
    pub applications: Vec<ApplicationPreference>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApplicationPreference {
    pub key: String,
    /// None follows the first member's label, even after a move.
    pub label: Option<String>,
    pub favorite: bool,
    pub protection: Protection,
    pub members: Vec<MemberPreference>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberPreference {
    pub label: String,
    pub criteria: Criteria,
    pub inheritance: Inheritance,
}

/// Positions are zero-based within the snapshot. Missing criteria can
/// only occur on export, where the caller also knows the local identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreferenceError {
    EmptyKey {
        application: usize,
    },
    DuplicateKey {
        application: usize,
        first: usize,
    },
    EmptyGroup {
        application: usize,
    },
    InvalidGain {
        application: usize,
    },
    MissingCriteria {
        key: String,
        identity: IdentityId,
    },
    ProfileOnly {
        application: usize,
        member: usize,
    },
    DuplicateCriteria {
        application: usize,
        member: usize,
        first_application: usize,
        first_member: usize,
    },
}

impl Preferences {
    /// Validate the complete snapshot without constructing a catalog.
    pub fn validate(&self) -> Result<(), PreferenceError> {
        self.validation_errors()
            .into_iter()
            .next()
            .map_or(Ok(()), Err)
    }

    /// Report independent problems in snapshot order, with both locations
    /// for duplicates. A format adapter can map these positions to its input.
    pub fn validation_errors(&self) -> Vec<PreferenceError> {
        let mut errors = Vec::new();
        let mut keys = BTreeMap::new();
        let mut identities = BTreeMap::new();
        for (application, app) in self.applications.iter().enumerate() {
            if app.key.trim().is_empty() {
                errors.push(PreferenceError::EmptyKey { application });
            }
            let first = *keys.entry(&app.key).or_insert(application);
            if first != application {
                errors.push(PreferenceError::DuplicateKey { application, first });
            }
            if app.members.is_empty() {
                errors.push(PreferenceError::EmptyGroup { application });
            }
            if app
                .protection
                .custom_gain
                .is_some_and(|gain| !(0.0..=1.0).contains(&gain))
            {
                errors.push(PreferenceError::InvalidGain { application });
            }
            for (member, source) in app.members.iter().enumerate() {
                let properties = source.criteria.properties();
                if properties.is_codex_profile_only() {
                    errors.push(PreferenceError::ProfileOnly {
                        application,
                        member,
                    });
                }
                let position = (application, member);
                let first = *identities.entry(properties.canonical()).or_insert(position);
                if first != position {
                    let (first_application, first_member) = first;
                    errors.push(PreferenceError::DuplicateCriteria {
                        application,
                        member,
                        first_application,
                        first_member,
                    });
                }
            }
        }
        errors
    }
}

impl Catalog {
    /// Allocate once, independently of later label and membership edits.
    pub(super) fn customize(&mut self, id: ApplicationId) {
        let entry = &self.known[&id];
        if entry.key.is_some() {
            return;
        }
        let label = entry.label.as_ref().unwrap_or(&entry.identities[0].label);
        let mut base = label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .to_ascii_lowercase();
        if base.is_empty() {
            base.push_str("app");
        }
        let mut key = base.clone();
        let mut suffix = 2;
        while self.known.values().any(|a| a.key.as_ref() == Some(&key)) {
            key = format!("{base}-{suffix}");
            suffix += 1;
        }
        self.known.get_mut(&id).unwrap().key = Some(key);
    }

    /// Exclude untouched discoveries. Never skip an unrepresentable choice.
    pub fn export_preferences(&self) -> Result<Preferences, PreferenceError> {
        let mut applications = Vec::new();
        for entry in self.known.values() {
            let Some(key) = &entry.key else { continue };
            let mut members = Vec::new();
            for source in &entry.identities {
                let criteria =
                    self.criteria(source.id)
                        .ok_or_else(|| PreferenceError::MissingCriteria {
                            key: key.clone(),
                            identity: source.id,
                        })?;
                members.push(MemberPreference {
                    label: source.label.clone(),
                    criteria: criteria.clone(),
                    inheritance: source.inheritance,
                });
            }
            applications.push(ApplicationPreference {
                key: key.clone(),
                label: entry.label.clone(),
                favorite: entry.favorite,
                protection: entry.protection,
                members,
            });
        }
        let snapshot = Preferences {
            suspended: self.suspended,
            applications,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }

    /// Restore all choices together. Activity starts unknown, even for favorites.
    pub fn from_preferences(snapshot: Preferences) -> Result<Self, PreferenceError> {
        snapshot.validate()?;
        let mut known = BTreeMap::new();
        let mut criteria = BTreeMap::new();
        for app in snapshot.applications {
            let mut identities = Vec::new();
            for member in app.members {
                let id = restored_identity();
                criteria.insert(id, member.criteria);
                identities.push(Identity {
                    id,
                    label: member.label,
                    inheritance: member.inheritance,
                });
            }
            known.insert(
                ApplicationId::new(),
                Entry {
                    key: Some(app.key),
                    label: app.label,
                    identities,
                    revision: 0,
                    protection: app.protection,
                    favorite: app.favorite,
                    playbacks: vec![],
                },
            );
        }
        Ok(Self {
            known,
            criteria,
            suspended: snapshot.suspended,
            unattributed: None,
        })
    }
}

// Use the upper half for generated handles. Caller-assigned numbers in
// other catalogs are unrestricted and have no meaning here.
fn restored_identity() -> IdentityId {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 63);
    IdentityId(
        NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("restored identity IDs exhausted"),
    )
}
