use crate::{LoadHistoryError, storage::load_history_with_masks};
use std::path::Path;
use volume_scout_config::{Config, LoadError};
use volume_scout_core::Catalog;

/// Independent results of reading preferences and history before observation.
#[must_use = "check for blocked managed corrections and history errors"]
pub struct Startup {
    /// A fresh catalog with unknown activity, even if either read failed.
    pub catalog: Catalog,
    /// On failure, report all diagnostics and block managed corrections, including
    /// previous targets. This neither changes suspension nor confirms a stopped rule.
    pub config: Result<Config, LoadError>,
    /// On failure history stays empty and profile masks are unknown.
    pub history: Result<(), LoadHistoryError>,
}

/// Read two explicit paths without saving, observing playbacks or applying rules.
/// Missing files supply defaults. Invalid preferences leave the catalog available
/// for observation and history without restoring any choices.
pub fn load_catalog(config_path: &Path, history_path: &Path) -> Startup {
    let config = Config::load(config_path);
    let preferences = match &config {
        Ok(config) => config.preferences().clone(),
        Err(_) => Default::default(),
    };
    // Config::load checks the same Preferences::validation_errors as restoration.
    let mut catalog = Catalog::from_preferences(preferences)
        .unwrap_or_else(|error| unreachable!("validated or empty preferences: {error:?}"));
    let history = load_history_with_masks(history_path, &mut catalog);
    let history = match history {
        Ok(keys) => {
            catalog.restrict_profiles(Some(keys));
            Ok(())
        }
        Err(error) => {
            catalog.restrict_profiles(None);
            Err(error)
        }
    };
    Startup {
        catalog,
        config,
        history,
    }
}
