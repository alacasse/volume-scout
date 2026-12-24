//! Recognition uses raw application properties supplied for one playback.
//! It neither authenticates the source nor authorizes an audio operation.

use crate::{Catalog, Compatibility, IdentityId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct AudioProperties<'a> {
    pub app_id: Option<&'a str>,
    /// The audio application name, independent of the catalog label.
    pub name: Option<&'a str>,
    pub binary: Option<&'a str>,
}

impl AudioProperties<'_> {
    pub(crate) fn nonempty(self) -> Self {
        Self {
            app_id: self.app_id.filter(|s| !s.is_empty()),
            name: self.name.filter(|s| !s.is_empty()),
            binary: self.binary.filter(|s| !s.is_empty()),
        }
    }
}

/// The caller must know the ID's scope independently of current activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIdScope {
    Distinct,
    SharedOrUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriteriaError {
    MissingProperties,
    EmptyAppId,
    EmptyName,
    EmptyBinary,
}

/// An owned conjunction of exact, case-sensitive requirements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Criteria {
    app_id: Option<String>,
    name: Option<String>,
    binary: Option<String>,
}

impl Criteria {
    pub fn new(required: AudioProperties<'_>) -> Result<Self, CriteriaError> {
        let AudioProperties {
            app_id,
            name,
            binary,
        } = required;
        if app_id.is_none() && name.is_none() && binary.is_none() {
            return Err(CriteriaError::MissingProperties);
        }
        if app_id == Some("") {
            return Err(CriteriaError::EmptyAppId);
        }
        if name == Some("") {
            return Err(CriteriaError::EmptyName);
        }
        if binary == Some("") {
            return Err(CriteriaError::EmptyBinary);
        }
        Ok(Self {
            app_id: app_id.map(str::to_owned),
            name: name.map(str::to_owned),
            binary: binary.map(str::to_owned),
        })
    }

    pub fn properties(&self) -> AudioProperties<'_> {
        AudioProperties {
            app_id: self.app_id.as_deref(),
            name: self.name.as_deref(),
            binary: self.binary.as_deref(),
        }
    }

    /// Suggest criteria using Volume Scout compatibility. A suggested
    /// name alone still requires more evidence for attribution.
    pub fn suggest(observed: AudioProperties<'_>, scope: AppIdScope) -> Option<Self> {
        Compatibility::product().suggest(observed, scope)
    }

    // A missing requirement could conceal a second match, e.g. the
    // excluded launcher when the shared ID is present but its binary is not.
    pub(crate) fn shares_field(&self, observed: AudioProperties<'_>) -> bool {
        let required = self.properties();
        (required.app_id.is_some() && observed.app_id.is_some())
            || (required.name.is_some() && observed.name.is_some())
            || (required.binary.is_some() && observed.binary.is_some())
    }

    pub(crate) fn could_match(
        &self,
        compatibility: Compatibility,
        observed: AudioProperties<'_>,
    ) -> bool {
        let required = self.properties();
        self.matches(
            compatibility,
            AudioProperties {
                app_id: observed.app_id.or(required.app_id),
                name: observed.name.or(required.name),
                binary: observed.binary.or(required.binary),
            },
        )
    }

    // Can one opening satisfy both conjunctions? Try both binary spellings
    // through the regular matcher, including name-dependent aliases.
    pub(crate) fn overlaps(&self, compatibility: Compatibility, other: &Self) -> bool {
        let a = self.properties();
        let b = other.properties();
        [a.binary, b.binary].into_iter().any(|binary| {
            let opening = AudioProperties {
                app_id: a.app_id.or(b.app_id),
                name: a.name.or(b.name),
                binary,
            };
            self.matches(compatibility, opening) && other.matches(compatibility, opening)
        })
    }

    fn matches(&self, compatibility: Compatibility, observed: AudioProperties<'_>) -> bool {
        let required = self.properties();
        required.app_id.is_none_or(|id| observed.app_id == Some(id))
            && required.name.is_none_or(|name| observed.name == Some(name))
            && (required
                .binary
                .is_none_or(|binary| observed.binary == Some(binary))
                || compatibility.aliases(required, observed))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recognition {
    NoMatch,
    Unique(IdentityId),
    NameOnly(IdentityId),
    /// One direct match, but its criterion is a profile key alone or
    /// missing evidence could conceal a competing identity.
    Unconfirmed(IdentityId),
    Ambiguous,
}

impl Recognition {
    /// For Playback::identity. Only a confirmed match supplies an identity.
    pub fn attributed_identity(self) -> Option<IdentityId> {
        match self {
            Self::Unique(id) => Some(id),
            _ => None,
        }
    }
}

impl Catalog {
    pub fn criteria(&self, id: IdentityId) -> Option<&Criteria> {
        self.criteria.get(&id)
    }

    /// Direct matches for diagnostics, including excluded members. Even
    /// one candidate may be insufficient. Use [Self::resolve] for attribution.
    pub fn matching_identities(
        &self,
        observed: AudioProperties<'_>,
    ) -> impl Iterator<Item = IdentityId> {
        self.criteria.iter().filter_map(move |(&id, criteria)| {
            criteria.matches(self.compatibility, observed).then_some(id)
        })
    }

    /// Explain a direct match. NoMatch includes incomplete observations
    /// with no direct match. [Self::resolve] also checks for partial matches
    /// before reporting absence.
    pub fn recognize(&self, observed: AudioProperties<'_>) -> Recognition {
        let observed = observed.nonempty();
        let mut matches = self.matching_identities(observed);
        let Some(id) = matches.next() else {
            return Recognition::NoMatch;
        };
        if matches.next().is_some() {
            return Recognition::Ambiguous;
        }
        let required = self.criteria[&id].properties();
        if required.app_id.is_none() && required.binary.is_none() {
            Recognition::NameOnly(id)
        } else if self.compatibility.profile_only(required)
            || self.has_competitor(Some(id), observed)
        {
            Recognition::Unconfirmed(id)
        } else {
            Recognition::Unique(id)
        }
    }
}
