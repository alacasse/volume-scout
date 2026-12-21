//! Read-only translation of one bounded stream-properties snapshot.
use crate::domain::{Key, Scan};
use crate::storage::{ProfileProblem, ProfileReader, parse_profiles_with, profile_key, read};
use std::{io, path::Path};
use volume_scout_core::{Catalog, ProfileScan, ProfileScope, SavedProfile};

/// Unfiltered diagnostic data, never a source of visible rows. Entries retain
/// their original lines (including unknown fields), order and occurrences.
#[must_use = "check for incomplete input before interpreting diagnostics"]
pub struct ProfileReport {
    pub scan: Scan,
    /// One-based line numbers. More than one issue can affect a line.
    pub problems: Vec<(usize, ProfileProblem)>,
}

/// Apply a single read to the existing catalog. Missing files are complete
/// empty scans. An I/O failure also invalidates freshness before returning.
pub fn load_profiles(path: &Path, catalog: &mut Catalog) -> io::Result<ProfileReport> {
    let contents = read(path).inspect_err(|_| {
        catalog.update_profiles(ProfileScan::Partial(Vec::new()));
    })?;
    let mut problems = Vec::new();
    let mut scan = parse_profiles_with(
        contents.as_deref().unwrap_or_default(),
        ProfileReader::Catalog(&mut problems),
    );
    scan.incomplete |= !problems.is_empty();
    let profiles = scan
        .entries
        .iter()
        .map(|entry| {
            let levels = &entry.levels;
            SavedProfile {
                key: profile_key(&entry.key),
                scope: (entry.key == Key::SharedNotification).then_some(ProfileScope::Shared),
                gain: levels.gain,
                mute: levels.mute,
                channels: levels.channels.clone(),
            }
        })
        .collect();
    catalog.update_profiles(if scan.incomplete {
        ProfileScan::Partial(profiles)
    } else {
        ProfileScan::Complete(profiles)
    });
    Ok(ProfileReport { scan, problems })
}
