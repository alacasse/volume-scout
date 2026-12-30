//! Read once per window. A successful language write affects the next launch.
use crate::i18n::{Lang, Language, inventory};
use std::path::{Path, PathBuf};
use volume_scout_config::{PanelConfig, PanelError, panel_path};
use volume_scout_panel_contract::{Language as StartupLanguage, Startup};

pub(crate) struct Preferences {
    pub lang: Lang,
    system: Lang,
    languages: Vec<Language>,
    config: Option<Result<PanelConfig, PanelError>>,
}

fn available(root: &Path) -> Vec<Language> {
    inventory()
        .filter(|language| {
            let dir = root.join(language.id);
            language.id == "en"
                || (dir.join("panel-rust.po").is_file() && dir.join("panel-ui.po").is_file())
        })
        .collect()
}

fn message(lang: Lang, error: PanelError) -> &'static str {
    match error {
        PanelError::Conflict => {
            lang.tr("Panel preferences changed elsewhere. Reopen the panel to reload them.")
        }
        PanelError::Invalid => {
            lang.tr("Invalid panel.toml. Correct the file and reopen the panel.")
        }
        PanelError::Read => {
            lang.tr("Cannot read panel.toml. Check permissions and reopen the panel.")
        }
        PanelError::Write => {
            lang.tr("Cannot save panel preferences. Check permissions and disk space.")
        }
    }
}

impl Preferences {
    pub fn open(root: &Path, demo: bool) -> Self {
        let languages = available(&root.join("po"));
        let config = (!demo).then(|| {
            let env = |key| std::env::var_os(key).map(PathBuf::from);
            panel_path(env("XDG_CONFIG_HOME").as_deref(), env("HOME").as_deref())
                .ok_or(PanelError::Read)
                .and_then(PanelConfig::load)
        });
        Self::new(config, languages, glib::language_names())
    }

    pub(crate) fn new(
        config: Option<Result<PanelConfig, PanelError>>,
        languages: Vec<Language>,
        system: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Self {
        let system = Lang::system(system, &languages);
        let mut prefs = Self {
            lang: system,
            system,
            languages,
            config,
        };
        prefs.lang = prefs.next_lang();
        prefs
    }

    pub fn next_lang(&self) -> Lang {
        self.config
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|file| Lang::preferred(file.language(), &self.languages))
            .unwrap_or(self.system)
    }

    pub fn can_restart_as(&self, expected: Lang) -> bool {
        matches!(&self.config, Some(Ok(file)) if self.lang == expected
            && (file.language() == "system" || file.language() == expected.id()))
    }

    pub fn startup(&self) -> Startup {
        let (appearance, language, error, editable) = match &self.config {
            None => ("system", "system", None, true),
            Some(Err(error)) => ("system", "system", Some(message(self.lang, *error)), false),
            Some(Ok(file)) => {
                let language = file.language();
                let unavailable =
                    language != "system" && Lang::preferred(language, &self.languages).is_none();
                (
                    file.appearance(),
                    language,
                    unavailable.then(|| {
                        self.lang.tr(
                            "The selected language is unavailable. Following the system language.",
                        )
                    }),
                    true,
                )
            }
        };
        Startup {
            appearance: appearance.into(),
            language: language.into(),
            lang: self.lang.id().into(),
            languages: self
                .languages
                .iter()
                .map(|item| StartupLanguage {
                    id: item.id.into(),
                    name: item.name.into(),
                })
                .collect(),
            error: error.map(str::to_owned),
            editable,
            version: env!("CARGO_PKG_VERSION").into(),
            license: env!("CARGO_PKG_LICENSE").into(),
        }
    }

    pub fn save(&mut self, appearance: &str, language: &str) -> Result<(), &'static str> {
        let Some(Ok(file)) = &mut self.config else {
            return Err(self.lang.tr("Panel preferences cannot be edited."));
        };
        if language != "system"
            && language != file.language()
            && Lang::preferred(language, &self.languages).is_none()
        {
            return Err(self
                .lang
                .tr("This language is unavailable. Reopen the panel to refresh the list."));
        }
        file.save(appearance, language)
            .map_err(|error| match error {
                // The loaded document was validated before obtaining this handle.
                PanelError::Invalid => self.lang.tr("Invalid panel request."),
                _ => message(self.lang, error),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn missing_domain_preserves_stored_choice_and_uses_system_until_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panel.toml");
        let fr = dir.path().join("fr");
        fs::create_dir(&fr).unwrap();
        fs::write(fr.join("panel-rust.po"), "").unwrap();
        fs::write(&path, "version = 1\nlanguage = 'fr'").unwrap();
        let load = || {
            Preferences::new(
                Some(PanelConfig::load(&path)),
                available(dir.path()),
                ["fr_CA", "en"],
            )
        };
        let mut prefs = load();
        let startup = prefs.startup();
        assert_eq!(startup.lang, "en");
        assert_eq!(startup.language, "fr");
        assert!(startup.editable && startup.error.is_some());
        assert!(prefs.save("light", "zz").is_err());
        assert_eq!(prefs.save("sepia", "fr"), Err("Invalid panel request."));
        prefs.save("dark", "fr").unwrap();
        fs::write(fr.join("panel-ui.po"), "").unwrap();
        let mut prefs = load();
        assert_eq!(prefs.startup().lang, "fr");
        assert_eq!(prefs.startup().appearance, "dark");
        assert!(prefs.startup().error.is_none());
        prefs.save("dark", "en").unwrap();
        assert_eq!(prefs.lang.id(), "fr");
        assert_eq!(load().lang.id(), "en");
    }

    #[test]
    fn invalid_preferences_preserve_the_file_and_demo_has_no_storage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panel.toml");
        fs::write(&path, "version = 2").unwrap();
        let mut prefs = Preferences::new(
            Some(PanelConfig::load(&path)),
            inventory().collect(),
            ["fr"],
        );
        assert!(!prefs.startup().editable);
        assert!(prefs.startup().error.unwrap().contains("invalide"));
        assert!(prefs.save("dark", "fr").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "version = 2");
        let mut demo = Preferences::open(dir.path(), true);
        assert!(demo.startup().editable);
        assert!(demo.save("dark", "fr").is_err());
    }
}
