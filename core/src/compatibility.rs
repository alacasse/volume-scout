//! Compiled recognition additions. The product entry points share one
//! immutable selection, including before any preferences are available.

mod codex;
#[cfg(test)]
mod tests;

use std::sync::LazyLock;

use crate::{AppIdScope, AudioProperties, Criteria, ProfileKey};

#[derive(Clone, Copy)]
struct Signature {
    id: &'static str,
    name: &'static str,
    binary: &'static str,
    alias: &'static str,
    prefer_signature: bool,
    insufficient_id: Option<&'static str>,
    visibility_id: Option<&'static str>,
}

impl Signature {
    fn matches(self, properties: AudioProperties<'_>) -> bool {
        properties.name == Some(self.name)
            && (properties.binary == Some(self.binary) || properties.binary == Some(self.alias))
    }
}

/// Keep selection internal so clients cannot mix policies between
/// preference validation, restored catalogs and live mask handling.
#[derive(Clone, Copy)]
pub(crate) struct Compatibility(&'static [Signature]);

impl Compatibility {
    #[cfg(test)]
    const GENERIC: Self = Self(&[]);

    /// Compose the required, compiled modules once on first use. A missing
    /// module is a build error. A conflicting registration is a programming
    /// error and must never fall back to a subset or generic matching.
    pub(crate) fn product() -> Self {
        static PRODUCT: LazyLock<Compatibility> = LazyLock::new(|| {
            Compatibility::compose(&[codex::SIGNATURE]).expect("invalid compiled signatures")
        });
        *PRODUCT
    }

    fn compose(entries: &'static [Signature]) -> Result<Self, &'static str> {
        if entries.is_empty() {
            return Err("missing required signatures");
        }
        for (index, entry) in entries.iter().enumerate() {
            if entry.id.is_empty()
                || entry.name.is_empty()
                || entry.binary.is_empty()
                || entry.alias.is_empty()
                || entry.binary == entry.alias
                || entry.insufficient_id == Some("")
                || entry.visibility_id == Some("")
            {
                return Err(entry.id);
            }
            for other in &entries[..index] {
                if entry.id == other.id
                    || (entry.name == other.name
                        && [entry.binary, entry.alias]
                            .iter()
                            .any(|binary| [other.binary, other.alias].contains(binary)))
                {
                    return Err(entry.id);
                }
            }
        }
        Ok(Self(entries))
    }

    fn signature(self, properties: AudioProperties<'_>) -> Option<&'static Signature> {
        self.0.iter().find(|s| s.matches(properties))
    }

    pub(crate) fn aliases(
        self,
        required: AudioProperties<'_>,
        observed: AudioProperties<'_>,
    ) -> bool {
        self.signature(required)
            .is_some_and(|s| s.matches(observed))
    }

    pub(crate) fn canonical<'a>(self, mut required: AudioProperties<'a>) -> AudioProperties<'a> {
        if let Some(signature) = self.signature(required) {
            required.binary = Some(signature.binary);
        }
        required
    }

    pub(crate) fn profile_only(self, required: AudioProperties<'_>) -> bool {
        required.name.is_none()
            && required.binary.is_none()
            && required
                .app_id
                .is_some_and(|id| self.0.iter().any(|s| s.insufficient_id == Some(id)))
    }

    /// Prefer an explicitly favored signature, then a distinct usable ID,
    /// then the observed name and binary. Keep original values on fallback.
    pub(crate) fn suggest(
        self,
        observed: AudioProperties<'_>,
        scope: AppIdScope,
    ) -> Option<Criteria> {
        let observed = observed.nonempty();
        let id = AudioProperties {
            app_id: observed.app_id,
            ..Default::default()
        };
        let required = if let Some(s) = self.signature(observed).filter(|s| s.prefer_signature) {
            AudioProperties {
                name: Some(s.name),
                binary: Some(s.binary),
                app_id: None,
            }
        } else if scope == AppIdScope::Distinct && id.app_id.is_some() && !self.profile_only(id) {
            id
        } else {
            AudioProperties {
                app_id: None,
                ..observed
            }
        };
        Criteria::new(required).ok()
    }

    /// Historical application key for this event. Never use it as evidence
    /// of the sender or as a replacement for the observed application ID.
    pub(crate) fn application_key(self, properties: AudioProperties<'_>) -> Option<ProfileKey> {
        let properties = properties.nonempty();
        self.signature(properties)
            .and_then(|s| s.visibility_id)
            .or(properties.app_id)
            .map(|id| ProfileKey::AppId(id.into()))
            .or_else(|| properties.name.map(|name| ProfileKey::AppName(name.into())))
    }
}

/// Volume Scout's exact application key for lifting a history mask, independent of role.
pub fn application_key(properties: AudioProperties<'_>) -> Option<ProfileKey> {
    Compatibility::product().application_key(properties)
}
