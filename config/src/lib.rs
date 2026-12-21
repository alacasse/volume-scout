//! Versioned preferences for Linux clients. No rule or audio integration.
//! Load again after an external edit. Never reuse targets after a load failure.
mod decode;
mod edit;
mod storage;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use volume_scout_core::{CriteriaError, PreferenceError, Preferences};

/// Pass XDG_CONFIG_HOME and HOME, in that order. Never consults the environment.
pub fn config_path(xdg: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    xdg.filter(|p| p.is_absolute())
        .map(Path::to_owned)
        .or_else(|| home.filter(|p| p.is_absolute()).map(|p| p.join(".config")))
        .map(|p| p.join("volume-scout/config.toml"))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cause {
    Io(ErrorKind),
    Encoding,
    Syntax(String),
    DuplicateKey,
    UnknownKey,
    Missing,
    WrongType(&'static str),
    UnsupportedVersion(i64),
    Criteria(CriteriaError),
    Preference(PreferenceError),
    Conflict,
    Unrepresentable,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Expected {
    MaximumBytes(usize),
    ReadableFile,
    WritableFile,
    Utf8,
    Toml,
    UniqueKey,
    KnownKeys(&'static [&'static str]),
    VersionOne,
    Table,
    Identities,
    Boolean,
    String,
    Gain,
    NonemptyString,
    Criterion,
    UniqueIdentity,
    UniqueApplication,
    Reload,
    LosslessEdit,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: PathBuf,
    /// TOML path with zero-based array indices, or empty for the whole file.
    pub property: String,
    /// One-based line and Unicode character column, when available.
    pub position: Option<(usize, usize)>,
    pub cause: Cause,
    pub expected: Expected,
}

impl Diagnostic {
    fn file(path: &Path, cause: Cause, expected: Expected) -> Self {
        Self {
            file: path.to_owned(),
            property: String::new(),
            position: None,
            expected: if cause == Cause::Io(ErrorKind::FileTooLarge) {
                Expected::MaximumBytes(storage::MAX_BYTES)
            } else {
                expected
            },
            cause,
        }
    }
}

/// Caller instruction. This neither changes suspension nor confirms a stopped rule.
#[derive(Debug)]
pub enum LoadError {
    BlockManagedCorrections(Vec<Diagnostic>),
}

/// Only a successful load provides a writable handle.
#[derive(Debug)]
pub struct Config {
    path: PathBuf,
    original: Option<storage::Snapshot>,
    preferences: Preferences,
}

impl Config {
    /// Missing files start empty. On failure display all diagnostics immediately.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        use LoadError::BlockManagedCorrections;
        let path = path.as_ref();
        let read_error = |e: std::io::Error| {
            BlockManagedCorrections(vec![Diagnostic::file(
                path,
                Cause::Io(e.kind()),
                Expected::ReadableFile,
            )])
        };
        let path = std::path::absolute(path).map_err(read_error)?;
        let original = storage::read(&path).map_err(read_error)?;
        let preferences = match &original {
            Some(snapshot) => {
                decode::parse(&path, snapshot.bytes()).map_err(BlockManagedCorrections)?
            }
            None => Preferences::default(),
        };
        Ok(Self {
            path,
            original,
            preferences,
        })
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    /// Validate and replace as one unit. Failure leaves this handle unchanged.
    pub fn save(&mut self, next: &Preferences) -> Result<(), Vec<Diagnostic>> {
        let errors = decode::validate(&self.path, next);
        if !errors.is_empty() {
            return Err(errors);
        }
        let source = self
            .original
            .as_ref()
            .map(|s| std::str::from_utf8(s.bytes()).expect("validated UTF-8"));
        let bytes = if self.preferences == *next
            && let Some(source) = source
        {
            source.to_owned()
        } else {
            edit::render(source, next).ok_or_else(|| {
                vec![Diagnostic::file(
                    &self.path,
                    Cause::Unrepresentable,
                    Expected::LosslessEdit,
                )]
            })?
        };
        let saved = storage::replace(&self.path, self.original.as_ref(), bytes.as_bytes())
            .map_err(|e| {
                let (cause, expected) = match e {
                    storage::WriteError::Conflict => (Cause::Conflict, Expected::Reload),
                    storage::WriteError::Io(e) => (Cause::Io(e.kind()), Expected::WritableFile),
                };
                vec![Diagnostic::file(&self.path, cause, expected)]
            })?;
        self.original = Some(saved);
        self.preferences = next.clone();
        Ok(())
    }
}
