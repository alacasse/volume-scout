//! Recognition uses raw application properties supplied for one playback.
//! It neither authenticates the source nor authorizes an audio operation.

use crate::{Catalog, IdentityId};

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

    pub(crate) fn is_codex_profile_only(self) -> bool {
        self.app_id == Some("local.codex.playback") && self.name.is_none() && self.binary.is_none()
    }

    // Compare requirements using exactly the same exception as recognition.
    pub(crate) fn canonical(mut self) -> Self {
        if self.is_codex() {
            self.binary = Some("ChatGPT");
        }
        self
    }

    fn is_codex(self) -> bool {
        self.name == Some("Chromium")
            && matches!(self.binary, Some("ChatGPT" | "ChatGPT (deleted)"))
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

    /// Ignore empty observations. Prefer the Codex signature, then a known
    /// distinct ID, otherwise keep the available name and binary together.
    /// A suggested name alone still requires more evidence for attribution.
    pub fn suggest(observed: AudioProperties<'_>, scope: AppIdScope) -> Option<Self> {
        let observed = observed.nonempty();
        let required = if observed.is_codex() {
            AudioProperties {
                app_id: None,
                name: Some("Chromium"),
                binary: Some("ChatGPT"),
            }
        } else if scope == AppIdScope::Distinct
            && !matches!(observed.app_id, None | Some("local.codex.playback"))
        {
            AudioProperties {
                app_id: observed.app_id,
                ..AudioProperties::default()
            }
        } else {
            AudioProperties {
                app_id: None,
                name: observed.name,
                binary: observed.binary,
            }
        };
        Self::new(required).ok()
    }

    // A missing requirement could conceal a second match, e.g. the
    // excluded launcher when the shared ID is present but its binary is not.
    pub(crate) fn shares_field(&self, observed: AudioProperties<'_>) -> bool {
        let required = self.properties();
        (required.app_id.is_some() && observed.app_id.is_some())
            || (required.name.is_some() && observed.name.is_some())
            || (required.binary.is_some() && observed.binary.is_some())
    }

    pub(crate) fn could_match(&self, observed: AudioProperties<'_>) -> bool {
        let required = self.properties();
        self.matches(AudioProperties {
            app_id: observed.app_id.or(required.app_id),
            name: observed.name.or(required.name),
            binary: observed.binary.or(required.binary),
        })
    }

    // Can one opening satisfy both conjunctions? Try both binary spellings
    // through the regular matcher, including asymmetric Codex aliases.
    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let a = self.properties();
        let b = other.properties();
        [a.binary, b.binary].into_iter().any(|binary| {
            let opening = AudioProperties {
                app_id: a.app_id.or(b.app_id),
                name: a.name.or(b.name),
                binary,
            };
            self.matches(opening) && other.matches(opening)
        })
    }

    fn matches(&self, observed: AudioProperties<'_>) -> bool {
        let required = self.properties();
        required.app_id.is_none_or(|id| observed.app_id == Some(id))
            && required.name.is_none_or(|name| observed.name == Some(name))
            && (required
                .binary
                .is_none_or(|binary| observed.binary == Some(binary))
                || (required.is_codex() && observed.is_codex()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recognition {
    NoMatch,
    Unique(IdentityId),
    NameOnly(IdentityId),
    Ambiguous,
}

impl Recognition {
    /// For Playback::identity. A lone name can identify a candidate only.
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

    /// Consider every identity with criteria, even excluded members of the
    /// same application. A second match always makes attribution ambiguous.
    /// Catalog::new starts with no criteria.
    pub fn recognize(&self, observed: AudioProperties<'_>) -> Recognition {
        let mut matches = self.criteria.iter().filter(|(_, c)| c.matches(observed));
        let Some((&id, criteria)) = matches.next() else {
            return Recognition::NoMatch;
        };
        if matches.next().is_some() {
            Recognition::Ambiguous
        } else if criteria.app_id.is_none() && criteria.binary.is_none() {
            Recognition::NameOnly(id)
        } else {
            Recognition::Unique(id)
        }
    }
}
