use super::Lang;
use crate::favorites::SaveError;
use std::io::ErrorKind;
use volume_scout_config::{Cause, Diagnostic, Expected};
use volume_scout_core::PreferenceError;
use volume_scout_native::ProfileDiagnostic;
use volume_scout_observer::ProfileProblem;

impl SaveError {
    pub fn describe(&self, lang: Lang) -> String {
        match self {
            Self::Unavailable => lang
                .tr("Favorites cannot be edited. Fix preferences and restart.")
                .into(),
            Self::UnknownApplication => lang
                .tr("The application is no longer available. Select it again.")
                .into(),
            Self::Export(error) => preference_hint(lang, error).into(),
            Self::File(diagnostics) => describe(lang, diagnostics),
        }
    }
}

pub fn describe(lang: Lang, diagnostics: &[Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| {
            let mut location = d.file.display().to_string();
            if let Some((line, column)) = d.position {
                location.push_str(&format!(":{line}:{column}"));
            }
            if !d.property.is_empty() {
                location.push_str(&format!(" · {}", d.property));
            }
            format!("{location} — {}", hint(lang, d))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn preference_hint(lang: Lang, error: &PreferenceError) -> &'static str {
    match error {
        PreferenceError::EmptyKey { .. } => lang.tr("Use a nonblank application key."),
        PreferenceError::DuplicateKey { .. } => lang.tr("Use a unique application key."),
        PreferenceError::EmptyGroup { .. } => lang.tr("Add at least one identity."),
        PreferenceError::MissingCriteria { .. } => {
            lang.tr("The application has no recognition criteria.")
        }
        PreferenceError::ProfileOnly { .. } => {
            lang.tr("Add name or binary to the shared profile ID.")
        }
        PreferenceError::DuplicateCriteria { .. } => {
            lang.tr("Use distinct criteria for each identity.")
        }
    }
}

fn hint(lang: Lang, diagnostic: &Diagnostic) -> String {
    if let Cause::Preference(error) = &diagnostic.cause {
        return preference_hint(lang, error).into();
    }
    let message = match &diagnostic.expected {
        Expected::MaximumBytes(bytes) => {
            return lang.format(
                lang.tr("Limit the file to {bytes} bytes."),
                &[("bytes", bytes.to_string())],
            );
        }
        Expected::ReadableFile => {
            lang.tr("Cannot read preferences. Check the file and permissions.")
        }
        Expected::WritableFile => {
            lang.tr("Cannot save preferences. Check permissions and disk space.")
        }
        Expected::Utf8 => lang.tr("Save the file as UTF-8."),
        Expected::Toml => lang.tr("Correct the TOML syntax."),
        Expected::UniqueKey => lang.tr("Remove the duplicate key."),
        Expected::KnownKeys(keys) => {
            let keys = keys.join(", ");
            return lang.format(
                lang.tr("Unknown key. Choose from {keys}."),
                &[("keys", keys)],
            );
        }
        Expected::VersionOne => lang.tr("Set version = 1."),
        Expected::Table => lang.tr("Use a TOML table."),
        Expected::Identities => lang.tr("Supply an array of identity tables."),
        Expected::Boolean => lang.tr("Use true or false without quotes."),
        Expected::String => lang.tr("Use a quoted string."),
        Expected::NonemptyString => lang.tr("Use a nonempty string."),
        Expected::Criterion => lang.tr("Specify app_id, name or binary."),
        Expected::UniqueIdentity => lang.tr("Use distinct criteria for each identity."),
        Expected::UniqueApplication => lang.tr("Use a unique application key."),
        Expected::Reload => lang
            .tr("Preferences changed on disk. Restart the panel to reload them before retrying."),
        Expected::LosslessEdit => lang.tr(
            "Cannot preserve the file during this edit. Edit it manually and restart the panel.",
        ),
    };
    message.into()
}

impl Lang {
    pub fn profile_message(self, diagnostic: ProfileDiagnostic) -> String {
        match diagnostic {
            ProfileDiagnostic::Read(kind) => {
                let reason = match kind {
                    ErrorKind::PermissionDenied => self.tr("Permission denied."),
                    ErrorKind::FileTooLarge => self.tr("The file exceeds 1 MiB."),
                    ErrorKind::InvalidInput => self.tr("Expected a regular file."),
                    ErrorKind::InvalidData => self.tr("Invalid UTF-8."),
                    _ => self.tr("Check the file and try again."),
                };
                self.format(
                    self.tr("Cannot read saved profiles (stream-properties). {reason}"),
                    &[("reason", reason.into())],
                )
            }
            ProfileDiagnostic::Line(line, problem) => {
                let reason = match problem {
                    ProfileProblem::UnsupportedType => self.tr("Unsupported profile type skipped. The last complete scan covers only recognized settings."),
                    ProfileProblem::InvalidLine => self.tr("Malformed section or assignment."),
                    ProfileProblem::WrongSection => self.tr("Profile outside [stream-properties]."),
                    ProfileProblem::InvalidKey => self.tr("Malformed, empty or oversized profile key."),
                    ProfileProblem::DuplicateKey => self.tr("Duplicate profile key."),
                    ProfileProblem::TooManyEntries => self.tr("More than 256 profiles."),
                    ProfileProblem::InvalidJson => self.tr("Invalid JSON or duplicate field."),
                    ProfileProblem::InvalidLevels => self.tr("Invalid profile data. Check gain, mute and channels."),
                    ProfileProblem::ChannelLayout => self.tr("Empty channels or mismatched channel map."),
                };
                self.format(
                    self.tr("stream-properties · line {line} — {reason}"),
                    &[("line", line.to_string()), ("reason", reason.into())],
                )
            }
        }
    }
}
