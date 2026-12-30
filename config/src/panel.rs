//! Interface preferences have their own file and conflict history.
use crate::storage;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Value, value};

/// Use the same absolute configuration directory as the catalog.
pub fn panel_path(xdg: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    Some(crate::config_path(xdg, home)?.with_file_name("panel.toml"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelError {
    Conflict,
    Invalid,
    Read,
    Write,
}

#[derive(Debug)]
pub struct PanelConfig {
    path: PathBuf,
    original: Option<storage::Snapshot>,
    document: DocumentMut,
}

fn valid_appearance(choice: &str) -> bool {
    matches!(choice, "system" | "light" | "dark")
}

fn valid_language(choice: &str) -> bool {
    choice == "system" || valid_language_id(choice)
}

/// Check a catalog identifier independently of the installed translations.
/// The preference sentinel "system" is not a catalog identifier.
pub fn valid_language_id(choice: &str) -> bool {
    let mut parts = choice.split(['-', '_']);
    let base = parts.next().unwrap_or_default();
    choice.len() <= 63
        && (2..=3).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

impl PanelConfig {
    /// A missing file follows the system until the first change.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, PanelError> {
        let path = std::path::absolute(path).map_err(|_| PanelError::Read)?;
        let original = storage::read(&path).map_err(|_| PanelError::Read)?;
        let document = if let Some(snapshot) = &original {
            let text = std::str::from_utf8(snapshot.bytes()).map_err(|_| PanelError::Invalid)?;
            let doc = text
                .parse::<DocumentMut>()
                .map_err(|_| PanelError::Invalid)?;
            if doc.get("version").and_then(Item::as_integer) != Some(1)
                || !doc.iter().all(|(key, item)| match key {
                    "version" => true,
                    "appearance" => item.as_str().is_some_and(valid_appearance),
                    "language" => item.as_str().is_some_and(valid_language),
                    _ => false,
                })
            {
                return Err(PanelError::Invalid);
            }
            doc
        } else {
            let mut doc = DocumentMut::new();
            doc["version"] = value(1);
            doc
        };
        Ok(Self {
            path,
            original,
            document,
        })
    }

    pub fn appearance(&self) -> &str {
        self.document
            .get("appearance")
            .and_then(Item::as_str)
            .unwrap_or("system")
    }

    pub fn language(&self) -> &str {
        self.document
            .get("language")
            .and_then(Item::as_str)
            .unwrap_or("system")
    }

    /// Confirm both choices together. On failure keep the last confirmed pair.
    pub fn save(&mut self, appearance: &str, language: &str) -> Result<(), PanelError> {
        if !valid_appearance(appearance) || !valid_language(language) {
            return Err(PanelError::Invalid);
        }
        if appearance == self.appearance() && language == self.language() {
            // Even identical content can be replaced to tighten permissions
            // on a write. A no-op must leave other windows' snapshots valid.
            let current = storage::read(&self.path).map_err(|_| PanelError::Read)?;
            return if storage::matches(self.original.as_ref(), current.as_ref()) {
                Ok(())
            } else {
                Err(PanelError::Conflict)
            };
        }
        let mut next = self.document.clone();
        for (key, current, choice) in [
            ("appearance", self.appearance(), appearance),
            ("language", self.language(), language),
        ] {
            if current != choice {
                let mut replacement = Value::from(choice);
                if let Some(old) = next.get(key).and_then(Item::as_value) {
                    *replacement.decor_mut() = old.decor().clone();
                }
                next[key] = Item::Value(replacement);
            }
        }
        self.original = Some(self.replace(next.to_string().as_bytes())?);
        self.document = next;
        Ok(())
    }

    fn replace(&self, bytes: &[u8]) -> Result<storage::Snapshot, PanelError> {
        storage::replace(&self.path, self.original.as_ref(), bytes).map_err(|err| match err {
            storage::WriteError::Conflict => PanelError::Conflict,
            storage::WriteError::Io(_) => PanelError::Write,
        })
    }
}
