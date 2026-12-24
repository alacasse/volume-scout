//! Visible history is an ordered collection of past facts. Only a new
//! observation can supply evidence for recognizing a playback.

use std::collections::{BTreeMap, BTreeSet};

use super::{Application, ApplicationId, Catalog, Entry, Identity};
use crate::{
    AppIdScope, AudioProperties, Criteria, IdentityId, Inheritance, Protection, Recognition,
};

/// The two application keys in panel history. A shared role has no sender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryKey {
    AppId(String, AppIdScope),
    AppName(String),
}

/// The stored gain and mute may have come from a saved profile or playback.
/// The key alone says nothing about the distinctness of an application ID.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub key: HistoryKey,
    pub title: String,
    pub gain: Option<f64>,
    pub mute: Option<bool>,
}

/// One row per application, followed by historical facts without a reliable
/// owner. Grouped members keep their own historical records.
#[derive(Clone, Debug, PartialEq)]
pub enum CatalogEntry<'a> {
    Application {
        application: Application<'a>,
        history: Vec<(IdentityId, &'a HistoryEntry)>,
    },
    HistoryOnly(&'a HistoryEntry),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryError {
    InvalidKey(usize),
    DuplicateKey(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryError {
    InsufficientProperties,
    Ambiguous,
}

impl Catalog {
    /// Supply the complete visible history in display order, after filtering
    /// forgotten keys. Reject invalid or repeated keys at their zero-based
    /// position before replacing anything.
    pub fn replace_history(&mut self, visible: &[HistoryEntry]) -> Result<(), HistoryError> {
        let mut seen = BTreeSet::new();
        for (index, entry) in visible.iter().enumerate() {
            // Scope describes evidence about a key, not a second storage key.
            let (is_id, value) = match &entry.key {
                HistoryKey::AppId(value, _) => (true, value),
                HistoryKey::AppName(value) => (false, value),
            };
            if value.is_empty() || value.contains('\0') {
                return Err(HistoryError::InvalidKey(index));
            }
            if !seen.insert((is_id, value)) {
                return Err(HistoryError::DuplicateKey(index));
            }
        }
        self.history = visible.to_vec();
        Ok(())
    }

    /// Historical keys never participate in recognition or preference export.
    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }

    /// Recompute links after discovery or manual moves. Only an explicitly
    /// distinct ID can satisfy an exact ID requirement using history alone.
    pub fn entries(&self) -> Vec<CatalogEntry<'_>> {
        let mut owners = BTreeMap::new();
        let mut rows = Vec::new();
        for application in self.applications() {
            for member in application.identities {
                owners.insert(member.id, rows.len());
            }
            rows.push(CatalogEntry::Application {
                application,
                history: Vec::new(),
            });
        }
        for entry in self.history() {
            if let HistoryKey::AppId(value, AppIdScope::Distinct) = &entry.key
                && let Ok(Some(id)) = self.resolve(AudioProperties {
                    app_id: Some(value),
                    ..Default::default()
                })
                && let CatalogEntry::Application { history, .. } = &mut rows[owners[&id]]
            {
                history.push((id, entry));
            } else {
                rows.push(CatalogEntry::HistoryOnly(entry));
            }
        }
        rows
    }

    /// Resolve one opening before building the next playback snapshot.
    /// A new identity starts in its own uncustomized application. Reuse
    /// preserves all choices, including exclusions and display labels.
    pub fn discover(
        &mut self,
        label: &str,
        observed: AudioProperties<'_>,
        scope: AppIdScope,
    ) -> Result<IdentityId, DiscoveryError> {
        let observed = observed.nonempty();
        if let Some(id) = self.resolve(observed)? {
            return Ok(id);
        }

        let mut criteria = self
            .compatibility
            .suggest(observed, scope)
            .ok_or(DiscoveryError::InsufficientProperties)?;
        let required = criteria.properties();
        if required.app_id.is_none() && required.binary.is_none() {
            return Err(DiscoveryError::InsufficientProperties);
        }

        // A suggestion may drop a discriminator. Keep the additional facts
        // when the rules share a field. Independent fields can coexist
        // until a real opening supplies both and recognition is ambiguous.
        let overlaps = |new: &Criteria| {
            self.criteria.values().any(|old| {
                old.shares_field(new.properties()) && old.overlaps(self.compatibility, new)
            })
        };
        if overlaps(&criteria) {
            criteria = Criteria::new(observed).expect("a suggestion requires nonempty properties");
            if overlaps(&criteria) {
                return Err(DiscoveryError::Ambiguous);
            }
        }

        let id = self.unused_identity();
        let member = Identity {
            id,
            label: label.to_owned(),
            inheritance: Inheritance::Inherit,
        };
        self.criteria.insert(id, criteria);
        self.known.insert(
            ApplicationId::new(),
            Entry::single(member, false, Protection::default(), vec![]),
        );
        Ok(id)
    }

    /// Resolve against existing criteria without changing the catalog.
    /// Only `Ok(Some(id))` attributes the opening. `Ok(None)` means no
    /// competing member was found. Discovery still needs enough evidence
    /// to create non-overlapping criteria. Retry an error with more facts.
    pub fn resolve(
        &self,
        observed: AudioProperties<'_>,
    ) -> Result<Option<IdentityId>, DiscoveryError> {
        let observed = observed.nonempty();
        match self.recognize(observed) {
            Recognition::Unique(id) => Ok(Some(id)),
            Recognition::Ambiguous => Err(DiscoveryError::Ambiguous),
            Recognition::NoMatch if !self.has_competitor(None, observed) => Ok(None),
            Recognition::NoMatch | Recognition::NameOnly(_) | Recognition::Unconfirmed(_) => {
                Err(DiscoveryError::InsufficientProperties)
            }
        }
    }

    // An excluded sibling may require a different property entirely.
    // Independent applications need actual common evidence to compete.
    pub(crate) fn has_competitor(
        &self,
        matched: Option<IdentityId>,
        observed: AudioProperties<'_>,
    ) -> bool {
        self.known.values().any(|app| {
            let same_group = matched.is_some_and(|id| app.member(id).is_ok());
            app.identities.iter().any(|member| {
                Some(member.id) != matched
                    && self.criteria(member.id).is_some_and(|rule| {
                        (same_group || rule.shares_field(observed))
                            && rule.could_match(self.compatibility, observed)
                    })
            })
        })
    }

    fn unused_identity(&self) -> IdentityId {
        loop {
            let id = IdentityId::generated();
            let known = self.known.values().any(|app| app.member(id).is_ok());
            let pending = self
                .unattributed()
                .into_iter()
                .flatten()
                .any(|p| p.identity == Some(id));
            if !known && !pending {
                return id;
            }
        }
    }
}
