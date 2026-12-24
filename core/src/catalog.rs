use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    Compatibility, Criteria, GroupPreview, IdentityId, Inheritance, Playback, PlaybackId,
    Protection, SeparationChoice, SeparationPreview,
};

pub(crate) mod discovery;
mod live;
pub(crate) mod preferences;
pub(crate) mod profiles;

impl IdentityId {
    // Restoration and discovery share a sequence. A caller can also supply
    // arbitrary numbers, so discovery checks the current catalog for clashes.
    fn generated() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 63);
        Self(
            NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .expect("generated identity IDs exhausted"),
        )
    }
}

/// Process-local handle. A removed application never lends its ID to a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ApplicationId(u64);

impl ApplicationId {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("application IDs exhausted");
        Self(id)
    }
}

/// Capture this when making a choice. A change to members, protection
/// preferences or suspension invalidates it even after a round trip.
/// Playback updates and favorite changes leave it valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Membership {
    application: ApplicationId,
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogError {
    DuplicateIdentity(IdentityId),
    DuplicatePlayback(PlaybackId),
    UnknownApplication(ApplicationId),
    UnknownIdentity(IdentityId),
    StaleMembership(ApplicationId),
    InvalidGain,
    SameApplication,
    OnlyIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Activity<'a> {
    Unknown,
    Inactive,
    Active(&'a [Playback]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub id: IdentityId,
    pub label: String,
    pub inheritance: Inheritance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Application<'a> {
    pub id: ApplicationId,
    /// Stable once customized. Untouched discoveries have no key.
    pub key: Option<&'a str>,
    pub membership: Membership,
    pub identities: &'a [Identity],
    /// An explicit name or the label of the first remaining identity.
    pub label: &'a str,
    pub favorite: bool,
    pub protection: Protection,
    pub activity: Activity<'a>,
}

struct Entry {
    key: Option<String>,
    label: Option<String>,
    identities: Vec<Identity>,
    revision: u64,
    protection: Protection,
    favorite: bool,
    playbacks: Vec<Playback>,
}

impl Entry {
    fn single(
        identity: Identity,
        favorite: bool,
        protection: Protection,
        playbacks: Vec<Playback>,
    ) -> Self {
        Self {
            key: None,
            label: None,
            identities: vec![identity],
            revision: 0,
            protection,
            favorite,
            playbacks,
        }
    }

    fn member(&self, id: IdentityId) -> Result<&Identity, CatalogError> {
        self.identities
            .iter()
            .find(|member| member.id == id)
            .ok_or(CatalogError::UnknownIdentity(id))
    }

    fn take_identity(&mut self, id: IdentityId) -> Result<(Identity, Vec<Playback>), CatalogError> {
        let index = self
            .identities
            .iter()
            .position(|member| member.id == id)
            .ok_or(CatalogError::UnknownIdentity(id))?;
        self.revision += 1;
        let identity = self.identities.remove(index);
        let playbacks = self
            .playbacks
            .extract_if(.., |p| p.identity == Some(id))
            .collect();
        Ok((identity, playbacks))
    }

    fn view(&self, id: ApplicationId, observed: bool) -> Application<'_> {
        Application {
            id,
            key: self.key.as_deref(),
            membership: Membership {
                application: id,
                revision: self.revision,
            },
            identities: &self.identities,
            label: self.label.as_deref().unwrap_or(&self.identities[0].label),
            favorite: self.favorite,
            protection: self.protection,
            activity: match (observed, self.playbacks.is_empty()) {
                (false, _) => Activity::Unknown,
                (true, true) => Activity::Inactive,
                (true, false) => Activity::Active(&self.playbacks),
            },
        }
    }
}

pub struct Catalog {
    pub(crate) compatibility: Compatibility,
    known: BTreeMap<ApplicationId, Entry>,
    history: Vec<discovery::HistoryEntry>,
    profiles: profiles::Profiles,
    // Membership and protection edits never change the set of candidates.
    pub(crate) criteria: BTreeMap<IdentityId, Criteria>,
    suspended: bool,
    // None distinguishes loss of visibility from a complete observation.
    unattributed: Option<Vec<Playback>>,
    last_live: BTreeMap<IdentityId, (u64, Playback)>,
    last_ceiling: BTreeMap<IdentityId, (u64, PlaybackId, f64)>,
}

impl Catalog {
    /// One application per supplied identity. Activity starts unknown.
    pub fn new(
        identities: impl IntoIterator<Item = (IdentityId, String)>,
    ) -> Result<Self, CatalogError> {
        Self::build(
            Compatibility::product(),
            identities.into_iter().map(|(id, label)| (id, label, None)),
        )
    }

    /// Supply one set of criteria per identity, including inactive sources.
    /// Overlap is allowed and reported at recognition time.
    pub fn with_criteria(
        identities: impl IntoIterator<Item = (IdentityId, String, Criteria)>,
    ) -> Result<Self, CatalogError> {
        Compatibility::product().with_criteria(identities)
    }
}

impl Compatibility {
    /// Create a catalog using this selection for every subsequent operation.
    pub(crate) fn with_criteria(
        self,
        identities: impl IntoIterator<Item = (IdentityId, String, Criteria)>,
    ) -> Result<Catalog, CatalogError> {
        Catalog::build(
            self,
            identities
                .into_iter()
                .map(|(id, label, c)| (id, label, Some(c))),
        )
    }
}

impl Catalog {
    fn build(
        compatibility: Compatibility,
        identities: impl IntoIterator<Item = (IdentityId, String, Option<Criteria>)>,
    ) -> Result<Self, CatalogError> {
        let mut labels = BTreeMap::new();
        let mut criteria = BTreeMap::new();
        for (id, label, rule) in identities {
            if labels.insert(id, label).is_some() {
                return Err(CatalogError::DuplicateIdentity(id));
            }
            if let Some(rule) = rule {
                criteria.insert(id, rule);
            }
        }
        let known = labels
            .into_iter()
            .map(|(id, label)| {
                (
                    ApplicationId::new(),
                    Entry::single(
                        Identity {
                            id,
                            label,
                            inheritance: Inheritance::Inherit,
                        },
                        false,
                        Protection::default(),
                        vec![],
                    ),
                )
            })
            .collect();
        Ok(Self {
            compatibility,
            known,
            criteria,
            history: Vec::new(),
            profiles: Default::default(),
            suspended: false,
            unattributed: None,
            last_live: BTreeMap::new(),
            last_ceiling: BTreeMap::new(),
        })
    }

    /// Replace the entire observation. None means visibility was lost.
    /// Some(vec![]) confirms that all playbacks are closed. A duplicate
    /// reference rejects the whole update, retaining the prior observation.
    pub fn replace_playbacks(
        &mut self,
        snapshot: Option<Vec<Playback>>,
    ) -> Result<(), CatalogError> {
        let mut seen = BTreeSet::new();
        for playback in snapshot.iter().flatten() {
            if !seen.insert(playback.id) {
                return Err(CatalogError::DuplicatePlayback(playback.id));
            }
        }

        let mut owners = BTreeMap::new();
        for (&id, entry) in &mut self.known {
            entry.playbacks.clear();
            for identity in &entry.identities {
                owners.insert(identity.id, id);
            }
        }
        self.unattributed = snapshot.map(|playbacks| {
            let mut unattributed = Vec::new();
            for playback in playbacks {
                match playback.identity.and_then(|id| owners.get(&id)) {
                    Some(id) => self.known.get_mut(id).unwrap().playbacks.push(playback),
                    None => unattributed.push(playback),
                }
            }
            unattributed
        });
        Ok(())
    }

    pub fn applications(&self) -> impl Iterator<Item = Application<'_>> {
        self.known
            .iter()
            .map(|(&id, entry)| entry.view(id, self.unattributed.is_some()))
    }

    /// With unknown activity, only favorites qualify.
    pub fn active_or_favorite(&self) -> impl Iterator<Item = Application<'_>> {
        self.applications()
            .filter(|app| app.favorite || matches!(app.activity, Activity::Active(_)))
    }

    /// Playbacks with no identity or an identity outside the supplied catalog.
    /// None means there is no current observation.
    pub fn unattributed(&self) -> Option<&[Playback]> {
        self.unattributed.as_deref()
    }

    /// Look up a current playback regardless of attribution. Absence alone
    /// cannot confirm closure when activity is unknown.
    pub fn playback(&self, id: PlaybackId) -> Option<&Playback> {
        self.known
            .values()
            .flat_map(|entry| &entry.playbacks)
            .chain(self.unattributed()?)
            .find(|p| p.id == id)
    }

    pub fn set_favorite(&mut self, id: ApplicationId, favorite: bool) -> Result<(), CatalogError> {
        let entry = self
            .known
            .get_mut(&id)
            .ok_or(CatalogError::UnknownApplication(id))?;
        if entry.favorite != favorite {
            entry.favorite = favorite;
            self.customize(id);
        }
        Ok(())
    }

    /// Override the display label without changing recognition or membership.
    pub fn rename(&mut self, id: ApplicationId, label: String) -> Result<(), CatalogError> {
        let entry = self
            .known
            .get_mut(&id)
            .ok_or(CatalogError::UnknownApplication(id))?;
        if entry.label.as_deref() != Some(&label) {
            entry.label = Some(label);
            self.customize(id);
        }
        Ok(())
    }

    /// Includes inactive applications, even when every member is excluded.
    pub fn checked_applications(&self) -> impl Iterator<Item = Application<'_>> {
        self.applications().filter(|app| app.protection.enabled)
    }

    /// Requested targets to pass on. This never sends or applies them.
    pub fn targets(&self) -> impl Iterator<Item = (IdentityId, f64)> {
        self.checked_applications()
            .filter(|_| !self.suspended)
            .flat_map(|app| {
                app.identities.iter().filter_map(move |member| {
                    app.protection
                        .requested_gain(member.inheritance)
                        .map(|gain| (member.id, gain))
                })
            })
    }

    pub fn suspended(&self) -> bool {
        self.suspended
    }

    pub fn set_suspended(&mut self, suspended: bool) {
        if self.suspended != suspended {
            self.suspended = suspended;
            for entry in self.known.values_mut() {
                entry.revision += 1;
            }
        }
    }

    pub fn set_protection(
        &mut self,
        membership: Membership,
        enabled: bool,
    ) -> Result<(), CatalogError> {
        let entry = self.checked_mut(membership)?;
        if entry.protection.enabled != enabled {
            entry.protection.enabled = enabled;
            entry.revision += 1;
            self.customize(membership.application);
        }
        Ok(())
    }

    /// None restores the default. Choosing a gain never enables protection.
    pub fn set_custom_gain(
        &mut self,
        membership: Membership,
        gain: Option<f64>,
    ) -> Result<(), CatalogError> {
        let entry = self.checked_mut(membership)?;
        if gain.is_some_and(|g| !g.is_finite() || g < 0.0) {
            return Err(CatalogError::InvalidGain);
        }
        if entry.protection.custom_gain != gain {
            entry.protection.custom_gain = gain;
            entry.revision += 1;
            self.customize(membership.application);
        }
        Ok(())
    }

    pub fn set_inheritance(
        &mut self,
        membership: Membership,
        identity: IdentityId,
        choice: Inheritance,
    ) -> Result<(), CatalogError> {
        let entry = self.checked_mut(membership)?;
        let member = entry
            .identities
            .iter_mut()
            .find(|m| m.id == identity)
            .ok_or(CatalogError::UnknownIdentity(identity))?;
        if member.inheritance != choice {
            member.inheritance = choice;
            entry.revision += 1;
            self.customize(membership.application);
        }
        Ok(())
    }

    pub fn preview_group(
        &self,
        identity: IdentityId,
        source: Membership,
        destination: Membership,
    ) -> Result<GroupPreview, CatalogError> {
        let target = self.check(destination)?;
        if source.application == destination.application {
            return Err(CatalogError::SameApplication);
        }
        let origin = self.check(source)?;
        let member = origin.member(identity)?;
        Ok(GroupPreview {
            identity,
            source,
            destination,
            before: origin.protection.requested_gain(member.inheritance),
            protection: target.protection,
        })
    }

    /// Move one identity into an existing application, retaining either star.
    /// A nonempty source keeps its ID and favorite. An empty source disappears.
    pub fn group(
        &mut self,
        preview: GroupPreview,
        choice: Inheritance,
    ) -> Result<Application<'_>, CatalogError> {
        self.check(preview.destination)?;
        let origin = self.checked_mut(preview.source)?;
        let (mut member, playbacks) = origin.take_identity(preview.identity)?;
        member.inheritance = choice;
        let favorite = origin.favorite;
        let empty = origin.identities.is_empty();
        let destination = preview.destination.application;
        self.customize(destination);
        if empty {
            self.known.remove(&preview.source.application);
        }

        let target = self.known.get_mut(&destination).unwrap();
        target.revision += 1;
        target.favorite |= favorite;
        target.identities.push(member);
        target.playbacks.extend(playbacks);
        Ok(target.view(destination, self.unattributed.is_some()))
    }

    pub fn preview_separation(
        &self,
        identity: IdentityId,
        source: Membership,
    ) -> Result<SeparationPreview, CatalogError> {
        let origin = self.check(source)?;
        if origin.identities.len() == 1 {
            return Err(CatalogError::OnlyIdentity);
        }
        let member = origin.member(identity)?;
        let mut suggested = origin.protection;
        suggested.enabled = suggested.requested_gain(member.inheritance).is_some();
        Ok(SeparationPreview {
            identity,
            source,
            suggested,
        })
    }

    /// The remaining application keeps its ID, star and protection choices.
    pub fn separate(
        &mut self,
        preview: SeparationPreview,
        favorite: bool,
        choice: SeparationChoice,
    ) -> Result<Application<'_>, CatalogError> {
        let origin = self.checked_mut(preview.source)?;
        let (mut member, playbacks) = origin.take_identity(preview.identity)?;
        member.inheritance = Inheritance::Inherit;
        let mut protection = preview.suggested;
        if choice == SeparationChoice::Disable {
            protection.enabled = false;
        }
        let id = ApplicationId::new();
        self.known
            .insert(id, Entry::single(member, favorite, protection, playbacks));
        self.customize(id);
        Ok(self.known[&id].view(id, self.unattributed.is_some()))
    }

    fn checked_mut(&mut self, membership: Membership) -> Result<&mut Entry, CatalogError> {
        self.check(membership)?;
        Ok(self.known.get_mut(&membership.application).unwrap())
    }

    fn check(&self, membership: Membership) -> Result<&Entry, CatalogError> {
        let id = membership.application;
        let entry = self
            .known
            .get(&id)
            .ok_or(CatalogError::UnknownApplication(id))?;
        if entry.revision != membership.revision {
            return Err(CatalogError::StaleMembership(id));
        }
        Ok(entry)
    }
}
