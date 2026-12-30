//! The catalog owner serializes edits with observation. Keep the live handles,
//! readings and masks intact, even when a save fails on the first customization.
use volume_scout_config::{Config, Diagnostic};
use volume_scout_core::{ApplicationId, PreferenceError};
use volume_scout_native::Session;

#[derive(Debug)]
pub enum SaveError {
    Unavailable,
    UnknownApplication,
    Export(PreferenceError),
    File(Vec<Diagnostic>),
}

pub fn save(
    session: &mut Session,
    config: &mut Config,
    id: ApplicationId,
    favorite: bool,
) -> Result<(), SaveError> {
    let next = session
        .catalog()
        .preview_favorite(id, favorite)
        .map_err(SaveError::Export)?
        .ok_or(SaveError::UnknownApplication)?;
    config.save(&next).map_err(SaveError::File)?;
    session
        .set_favorite(id, favorite)
        .expect("exclusive catalog access since preview");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::diagnostics::describe;
    use std::fs;
    use volume_scout_core::Catalog;
    use volume_scout_core::{AudioProperties, Criteria, IdentityId};

    fn discovery() -> (Session, ApplicationId) {
        let criteria = Criteria::new(AudioProperties {
            binary: Some("player"),
            ..Default::default()
        })
        .unwrap();
        let catalog = Catalog::with_criteria([(IdentityId(7), "Radio".into(), criteria)]).unwrap();
        let id = catalog.applications().next().unwrap().id;
        (Session::disconnected(catalog), id)
    }

    #[test]
    fn first_save_and_removal_keep_the_same_application_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/config.toml");
        let mut config = Config::load(&path).unwrap();
        let (mut session, id) = discovery();
        for favorite in [true, false] {
            save(&mut session, &mut config, id, favorite).unwrap();
            let loaded = Config::load(&path).unwrap();
            let app = &loaded.preferences().applications[0];
            assert_eq!(app.key, "radio");
            assert_eq!(app.favorite, favorite);
            assert_eq!(
                loaded.preferences(),
                &session.catalog().export_preferences().unwrap()
            );
        }
    }

    #[test]
    fn external_edit_preserves_both_the_file_and_unkeyed_discovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "version = 1").unwrap();
        let mut config = Config::load(&path).unwrap();
        let (mut session, id) = discovery();
        fs::write(&path, "version = 2").unwrap();
        let error = save(&mut session, &mut config, id, true).unwrap_err();
        assert!(error.describe(crate::i18n::FR).contains("Redémarrez"));
        assert!(error.describe(crate::i18n::EN).contains("Restart"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "version = 2");
        let app = session.catalog().applications().next().unwrap();
        assert!(!app.favorite);
        assert_eq!(app.key, None);
        assert!(config.preferences().applications.is_empty());
    }

    #[test]
    fn invalid_preferences_report_the_file_property_and_position_in_both_languages() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "version = 1\n[applications.radio]\nfavorite = 1\nidentities = [{name = 'Radio'}]\n",
        )
        .unwrap();
        let errors = Config::load(&path).unwrap_err();
        for (lang, expected) in [
            (crate::i18n::FR, "sans guillemets"),
            (crate::i18n::EN, "without quotes"),
        ] {
            let message = describe(lang, &errors);
            assert!(message.contains("config.toml:3:12"), "{message}");
            assert!(message.contains("applications.radio.favorite"));
            assert!(message.contains(expected));
        }
    }
}
