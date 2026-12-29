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
            Self::UnknownApplication => lang
                .tr(
                    "The application is no longer available. Select it again.",
                    "L’application n’est plus disponible. Sélectionnez-la de nouveau.",
                )
                .into(),
            Self::Export(error) => preference_hint(lang, error).into(),
            Self::File(diagnostics) => panel_message(lang, diagnostics),
        }
    }
}

pub fn describe(lang: Lang, diagnostics: &[Diagnostic]) -> String {
    messages(lang, diagnostics, |_| true)
}

fn messages(
    lang: Lang,
    diagnostics: &[Diagnostic],
    show_property: impl Fn(&Diagnostic) -> bool,
) -> String {
    diagnostics
        .iter()
        .map(|d| {
            let mut location = d.file.display().to_string();
            if let Some((line, column)) = d.position {
                location.push_str(&format!(":{line}:{column}"));
            }
            if !d.property.is_empty() && show_property(d) {
                location.push_str(&format!(" · {}", d.property));
            }
            format!("{location} — {}", hint(lang, d))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn legacy_key(key: &str) -> bool {
    matches!(
        key,
        "protection" | "protected" | "suspended" | "gain" | "excluded"
    )
}

// Keep the exact file position and corrective hint for legacy settings.
// A duplicate key can be reported on its own, without its table name.
pub(super) fn panel_message(lang: Lang, diagnostics: &[Diagnostic]) -> String {
    let legacy = |d: &Diagnostic| {
        d.property.starts_with("protection.")
            || d.property
                .rsplit('.')
                .next()
                .is_some_and(|key| legacy_key(key.trim_matches(['\'', '"'])))
    };
    if diagnostics.iter().any(legacy) {
        messages(lang, diagnostics, |d| !legacy(d))
    } else {
        describe(lang, diagnostics)
    }
}

fn preference_hint(lang: Lang, error: &PreferenceError) -> &'static str {
    match error {
        PreferenceError::EmptyKey { .. } => lang.tr(
            "Use a nonblank application key.",
            "Utilisez une clé d’application non vide.",
        ),
        PreferenceError::DuplicateKey { .. } => lang.tr(
            "Use a unique application key.",
            "Utilisez une clé d’application unique.",
        ),
        PreferenceError::EmptyGroup { .. } => lang.tr(
            "Add at least one identity.",
            "Ajoutez au moins une identité.",
        ),
        PreferenceError::InvalidGain { .. } => lang.tr(
            "Use a number from 0 to 1 inclusive.",
            "Utilisez un nombre entre 0 et 1 inclusivement.",
        ),
        PreferenceError::MissingCriteria { .. } => lang.tr(
            "The application has no recognition criteria.",
            "L’application n’a aucun critère de reconnaissance.",
        ),
        PreferenceError::ProfileOnly { .. } => lang.tr(
            "Add name or binary to the shared profile ID.",
            "Ajoutez name ou binary à l’identifiant de profil partagé.",
        ),
        PreferenceError::DuplicateCriteria { .. } => lang.tr(
            "Use distinct criteria for each identity.",
            "Utilisez des critères distincts pour chaque identité.",
        ),
    }
}

fn hint(lang: Lang, diagnostic: &Diagnostic) -> String {
    if let Cause::Preference(error) = &diagnostic.cause {
        return preference_hint(lang, error).into();
    }
    let message = match &diagnostic.expected {
        Expected::MaximumBytes(bytes) => return match lang {
            Lang::En => format!("Limit the file to {bytes} bytes."),
            Lang::Fr => format!("Limitez le fichier à {bytes} octets."),
        },
        Expected::ReadableFile => lang.tr("Cannot read preferences. Check the file and permissions.", "Lecture des préférences impossible. Vérifiez le fichier et ses permissions."),
        Expected::WritableFile => lang.tr("Cannot save preferences. Check permissions and disk space.", "Enregistrement des préférences impossible. Vérifiez les permissions et l’espace disque."),
        Expected::Utf8 => lang.tr("Save the file as UTF-8.", "Enregistrez le fichier en UTF-8."),
        Expected::Toml => lang.tr("Correct the TOML syntax.", "Corrigez la syntaxe TOML."),
        Expected::UniqueKey => lang.tr("Remove the duplicate key.", "Retirez la clé en double."),
        Expected::KnownKeys(keys) => {
            let keys = keys.iter().copied().filter(|k| !legacy_key(k)).collect::<Vec<_>>();
            if keys.is_empty() {
                return lang.tr("Unknown key. Check the spelling.", "Clé inconnue. Vérifiez l’orthographe.").into();
            }
            let keys = keys.join(", ");
            return match lang {
                Lang::En => format!("Unknown key. Choose from {keys}."),
                Lang::Fr => format!("Clé inconnue. Choisissez parmi {keys}."),
            };
        }
        Expected::VersionOne => lang.tr("Set version = 1.", "Indiquez version = 1."),
        Expected::Table => lang.tr("Use a TOML table.", "Utilisez une table TOML."),
        Expected::Identities => lang.tr("Supply an array of identity tables.", "Fournissez un tableau de tables d’identité."),
        Expected::Boolean => lang.tr("Use true or false without quotes.", "Utilisez true ou false sans guillemets."),
        Expected::String => lang.tr("Use a quoted string.", "Utilisez une chaîne entre guillemets."),
        Expected::Gain => lang.tr("Use a number from 0 to 1 inclusive.", "Utilisez un nombre entre 0 et 1 inclusivement."),
        Expected::NonemptyString => lang.tr("Use a nonempty string.", "Utilisez une chaîne non vide."),
        Expected::Criterion => lang.tr("Specify app_id, name or binary.", "Indiquez app_id, name ou binary."),
        Expected::UniqueIdentity => lang.tr("Use distinct criteria for each identity.", "Utilisez des critères distincts pour chaque identité."),
        Expected::UniqueApplication => lang.tr("Use a unique application key.", "Utilisez une clé d’application unique."),
        Expected::Reload => lang.tr("Preferences changed on disk. Restart the panel to reload them before retrying.", "Les préférences ont changé sur le disque. Redémarrez le panneau pour les recharger avant de réessayer."),
        Expected::LosslessEdit => lang.tr("Cannot preserve the file during this edit. Edit it manually and restart the panel.", "Impossible de préserver le fichier lors de cette modification. Modifiez-le manuellement et redémarrez le panneau."),
    };
    message.into()
}

impl Lang {
    pub fn profile_message(self, diagnostic: ProfileDiagnostic) -> String {
        match diagnostic {
            ProfileDiagnostic::Read(kind) => {
                let reason = match kind {
                    ErrorKind::PermissionDenied => self.tr("Permission denied.", "Accès refusé."),
                    ErrorKind::FileTooLarge => {
                        self.tr("The file exceeds 1 MiB.", "Le fichier dépasse 1 Mio.")
                    }
                    ErrorKind::InvalidInput => self.tr(
                        "Expected a regular file.",
                        "Un fichier ordinaire est requis.",
                    ),
                    ErrorKind::InvalidData => self.tr("Invalid UTF-8.", "Encodage UTF-8 invalide."),
                    _ => self.tr(
                        "Check the file and try again.",
                        "Vérifiez le fichier et réessayez.",
                    ),
                };
                format!(
                    "{} {reason}",
                    self.tr(
                        "Cannot read saved profiles (stream-properties).",
                        "Lecture des profils mémorisés impossible (stream-properties)."
                    )
                )
            }
            ProfileDiagnostic::Line(line, problem) => {
                let reason = match problem {
                    ProfileProblem::UnsupportedType => self.tr(
                        "Unsupported profile type skipped. The last complete scan covers only recognized settings.",
                        "Ce type de profil non pris en charge a été ignoré. Le dernier relevé complet porte uniquement sur les réglages reconnus.",
                    ),
                    ProfileProblem::InvalidLine => self.tr("Malformed section or assignment.", "Section ou affectation mal formée."),
                    ProfileProblem::WrongSection => self.tr("Profile outside [stream-properties].", "Profil en dehors de [stream-properties]."),
                    ProfileProblem::InvalidKey => self.tr("Malformed, empty or oversized profile key.", "Clé de profil mal formée, vide ou trop longue."),
                    ProfileProblem::DuplicateKey => self.tr("Duplicate profile key.", "Clé de profil en double."),
                    ProfileProblem::TooManyEntries => self.tr("More than 256 profiles.", "Plus de 256 profils."),
                    ProfileProblem::InvalidJson => self.tr("Invalid JSON or duplicate field.", "JSON invalide ou champ en double."),
                    ProfileProblem::InvalidLevels => self.tr("Invalid profile data. Check gain, mute and channels.", "Profil invalide. Vérifiez le gain, la sourdine et les canaux."),
                    ProfileProblem::ChannelLayout => self.tr("Empty channels or mismatched channel map.", "Canaux vides ou disposition des canaux incohérente."),
                };
                let location = self.tr("line", "ligne");
                format!("stream-properties · {location} {line} — {reason}")
            }
        }
    }
}
