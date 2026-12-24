//! Detached transfer values. Only the catalog manages live choices.
use std::collections::BTreeMap;

use super::{ApplicationId, Catalog, Entry, Identity};
use crate::{Compatibility, Criteria, IdentityId, Inheritance, Protection};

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
        self.validate_with(Compatibility::product())
    }

    fn validate_with(&self, compatibility: Compatibility) -> Result<(), PreferenceError> {
        compatibility
            .validation_errors(self)
            .into_iter()
            .next()
            .map_or(Ok(()), Err)
    }

    /// Report independent problems in snapshot order, with both locations
    /// for duplicates. A format adapter can map these positions to its input.
    pub fn validation_errors(&self) -> Vec<PreferenceError> {
        Compatibility::product().validation_errors(self)
    }
}

impl Compatibility {
    /// Check a detached snapshot against this selection.
    pub(crate) fn validation_errors(self, snapshot: &Preferences) -> Vec<PreferenceError> {
        let mut errors = Vec::new();
        let mut keys = BTreeMap::new();
        let mut identities = BTreeMap::new();
        for (application, app) in snapshot.applications.iter().enumerate() {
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
                if self.profile_only(properties) {
                    errors.push(PreferenceError::ProfileOnly {
                        application,
                        member,
                    });
                }
                let position = (application, member);
                let first = *identities
                    .entry(self.canonical(properties))
                    .or_insert(position);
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
        if entry.key.is_none() {
            let key = self.new_key(entry);
            self.known.get_mut(&id).unwrap().key = Some(key);
        }
    }

    fn new_key(&self, entry: &Entry) -> String {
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
        key
    }

    /// Exclude untouched discoveries. Never skip an unrepresentable choice.
    pub fn export_preferences(&self) -> Result<Preferences, PreferenceError> {
        self.snapshot(None)
    }

    /// Preview the export after `set_favorite`, or None for an unknown handle.
    /// No key is reserved. Apply the edit before any other catalog mutation
    /// to get the same persistent key.
    pub fn preview_favorite(
        &self,
        id: ApplicationId,
        favorite: bool,
    ) -> Result<Option<Preferences>, PreferenceError> {
        if !self.known.contains_key(&id) {
            return Ok(None);
        }
        self.snapshot(Some((id, favorite))).map(Some)
    }

    fn snapshot(
        &self,
        edit: Option<(ApplicationId, bool)>,
    ) -> Result<Preferences, PreferenceError> {
        let mut applications = Vec::new();
        for (&id, entry) in &self.known {
            let favorite = match edit {
                Some((target, value)) if target == id => value,
                _ => entry.favorite,
            };
            let key = match &entry.key {
                Some(key) => key.clone(),
                None if favorite != entry.favorite => self.new_key(entry),
                None => continue,
            };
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
                key,
                label: entry.label.clone(),
                favorite,
                protection: entry.protection,
                members,
            });
        }
        let snapshot = Preferences {
            suspended: self.suspended,
            applications,
        };
        snapshot.validate_with(self.compatibility)?;
        Ok(snapshot)
    }

    /// Restore all choices together. Activity starts unknown, even for favorites.
    pub fn from_preferences(snapshot: Preferences) -> Result<Self, PreferenceError> {
        Compatibility::product().restore(snapshot)
    }
}

impl Compatibility {
    /// Validate and restore with one selection, retained through export.
    pub(crate) fn restore(self, snapshot: Preferences) -> Result<Catalog, PreferenceError> {
        snapshot.validate_with(self)?;
        let mut known = BTreeMap::new();
        let mut criteria = BTreeMap::new();
        for app in snapshot.applications {
            let mut identities = Vec::new();
            for member in app.members {
                let id = IdentityId::generated();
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
        Ok(Catalog {
            compatibility: self,
            known,
            criteria,
            history: Vec::new(),
            profiles: Default::default(),
            suspended: snapshot.suspended,
            unattributed: None,
            last_live: BTreeMap::new(),
            last_ceiling: BTreeMap::new(),
        })
    }
}
