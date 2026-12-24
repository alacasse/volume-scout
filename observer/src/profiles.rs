//! Read-only translation of one bounded stream-properties snapshot.
use crate::{
    Levels,
    storage::{ENTRY_LIMIT, KeyError, StateFile, Unique, key, levels},
};
use std::{collections::HashSet, io, path::Path};
use volume_scout_core::{Catalog, ProfileKey, ProfileScan, ProfileScope, SavedProfile};

/// One parsed occurrence. The original line retains unknown fields and escapes.
#[derive(Debug, PartialEq)]
pub struct ProfileEntry {
    /// Original line without its line ending.
    pub raw: String,
    /// Decoded restoration key, which may be shared.
    pub key: ProfileKey,
    /// Available measurements, including usable fields on a malformed line.
    pub levels: Levels,
}

/// Parsed occurrences in file order, including duplicates and masked keys.
#[derive(Debug, Default, PartialEq)]
pub struct Scan {
    /// All recognized occurrences, before masks or ownership resolution.
    pub entries: Vec<ProfileEntry>,
    /// Incomplete scans are diagnostic only.
    pub incomplete: bool,
}

/// A line diagnostic. Only warnings permit replacing the last complete scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileProblem {
    /// Malformed section header or assignment.
    InvalidLine,
    /// An output profile appeared outside the stream-properties section.
    WrongSection,
    /// A valid entry with an unsupported key type was skipped.
    UnsupportedType,
    /// Empty, oversized or malformed restoration key.
    InvalidKey,
    /// A previous occurrence decoded to the same key.
    DuplicateKey,
    /// More than 256 profile entries. Parsing stopped at this line.
    TooManyEntries,
    /// Invalid JSON or a duplicate object member.
    InvalidJson,
    /// The payload or a measurement has an invalid type or value.
    InvalidLevels,
    /// Empty channel data or inconsistent map and level counts.
    ChannelLayout,
}

impl ProfileProblem {
    pub fn is_warning(self) -> bool {
        self == Self::UnsupportedType
    }
}

/// Unfiltered diagnostics. Use the catalog for visible profiles and freshness.
#[must_use = "check for incomplete input before interpreting diagnostics"]
pub struct ProfileReport {
    /// Occurrences and completeness from this read only.
    pub scan: Scan,
    /// One-based line numbers. More than one issue can affect a line.
    pub problems: Vec<(usize, ProfileProblem)>,
}

/// Apply a single read to the existing catalog. Missing files are complete
/// empty scans. An I/O failure also invalidates freshness before returning.
pub fn load_profiles(path: &Path, catalog: &mut Catalog) -> io::Result<ProfileReport> {
    let result = read_profiles(path);
    apply_profiles(&result, catalog);
    result
}

/// Read and parse away from the catalog owner. Like the synchronous loader,
/// a missing file is a complete empty scan.
pub fn read_profiles(path: &Path) -> io::Result<ProfileReport> {
    let contents = StateFile::Profiles.read(path)?;
    Ok(parse_profiles(contents.as_deref().unwrap_or_default()))
}

/// Apply a still-relevant result, including failures, under the current masks.
pub fn apply_profiles(result: &io::Result<ProfileReport>, catalog: &mut Catalog) {
    let Ok(report) = result else {
        catalog.update_profiles(ProfileScan::Partial(Vec::new()));
        return;
    };
    let profiles = report
        .scan
        .entries
        .iter()
        .map(|entry| SavedProfile {
            key: entry.key.clone(),
            scope: (entry.key == ProfileKey::SharedNotification).then_some(ProfileScope::Shared),
            gain: entry.levels.gain,
            mute: entry.levels.mute,
            channels: entry.levels.channels.clone(),
        })
        .collect();
    catalog.update_profiles(if report.scan.incomplete {
        ProfileScan::Partial(profiles)
    } else {
        ProfileScan::Complete(profiles)
    });
}

fn parse_profiles(text: &str) -> ProfileReport {
    let mut problems = Vec::new();
    let mut entries = Vec::new();
    let mut active = true;
    let mut seen = HashSet::new();
    let mut count = 0;
    for (index, line) in text.lines().enumerate() {
        let mut problem = |cause| problems.push((index + 1, cause));
        if line.starts_with('[') {
            if !line.trim_end().ends_with(']') {
                problem(ProfileProblem::InvalidLine);
            }
            active = line == "[stream-properties]";
            continue;
        }
        let Some(raw) = line.strip_prefix("Output/Audio:") else {
            let trimmed = line.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with(['#', ';'])
                && (!trimmed.contains('=') || trimmed.starts_with("Output/Audio"))
            {
                problem(ProfileProblem::InvalidLine);
            }
            continue;
        };
        if !active {
            problem(ProfileProblem::WrongSection);
            continue;
        }
        let Some((raw_key, data)) = raw.split_once('=') else {
            problem(ProfileProblem::InvalidLine);
            continue;
        };
        let decoded = raw_key
            .replace(r"\s", " ")
            .replace(r"\o", "[")
            .replace(r"\c", "]");
        let parsed = match key(&decoded) {
            Ok(key) => Some(key),
            Err(KeyError::Unsupported) => None,
            Err(KeyError::Invalid) => {
                problem(ProfileProblem::InvalidKey);
                continue;
            }
        };
        count += 1;
        if count > ENTRY_LIMIT {
            problem(ProfileProblem::TooManyEntries);
            break;
        }
        let duplicate = !seen.insert(decoded);
        if duplicate {
            problem(ProfileProblem::DuplicateKey);
        }
        let Ok(Unique(value)) = serde_json::from_str::<Unique>(data) else {
            problem(ProfileProblem::InvalidJson);
            continue;
        };
        let mut levels = levels(&value);
        levels.invalid |= value.get("mute").is_some_and(serde_json::Value::is_null);
        if levels.invalid {
            problem(ProfileProblem::InvalidLevels);
        }
        if levels.map.as_ref().is_some_and(Vec::is_empty)
            || levels.channels.as_ref().is_some_and(|v| {
                v.is_empty() || levels.map.as_ref().is_some_and(|map| map.len() != v.len())
            })
        {
            problem(ProfileProblem::ChannelLayout);
            levels.invalid = true;
            levels.channels = None;
        }
        if let Some(key) = parsed {
            entries.push(ProfileEntry {
                raw: line.into(),
                key,
                levels,
            });
        } else if !duplicate && !levels.invalid {
            problem(ProfileProblem::UnsupportedType);
        }
    }
    ProfileReport {
        scan: Scan {
            entries,
            incomplete: problems.iter().any(|(_, problem)| !problem.is_warning()),
        },
        problems,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_preserve_occurrences_and_flag_decoded_duplicates() {
        let scan = parse_profiles(
            "Output/Audio:application.name:An\\sApp={\"volume\":0.2}\nOutput/Audio:application.name:An App={\"volume\":0.7}\n",
        ).scan;
        assert!(scan.incomplete);
        assert_eq!(scan.entries.len(), 2);
        assert_eq!(scan.entries[0].levels.gain, Some(0.2));
    }

    #[test]
    fn shared_notification_does_not_invent_sender() {
        let scan = parse_profiles(
            "[stream-properties]\nOutput/Audio:media.role:Notification={\"volume\":0.25}\n",
        )
        .scan;
        assert!(!scan.incomplete);
        assert!(matches!(
            scan.entries[0].key,
            ProfileKey::SharedNotification
        ));
    }

    #[test]
    fn ambiguous_json_is_rejected_and_valid_lines_survive() {
        let scan = parse_profiles(
            "Output/Audio:application.name:A={\"volume\":0.2,\"volume\":1}\nOutput/Audio:application.name:B={\"volume\":0.5}\n[other]\nOutput/Audio:application.name:C={\"volume\":1}\n",
        ).scan;
        assert!(scan.incomplete);
        assert_eq!(scan.entries.len(), 1);
        assert_eq!(scan.entries[0].key, ProfileKey::AppName("B".into()));
    }

    #[test]
    fn malformed_levels_remain_unknown_and_limits_are_explicit() {
        let no_gain = parse_profiles(r#"Output/Audio:application.name:A={"mute":false}"#).scan;
        assert!(!no_gain.incomplete);
        assert!(!no_gain.entries[0].levels.invalid);
        let scan =
            parse_profiles("Output/Audio:application.name:A={\"volume\":-1,\"mute\":\"false\"}\n")
                .scan;
        assert!(scan.incomplete);
        assert!(scan.entries[0].levels.invalid);
        assert_eq!(scan.entries[0].levels.gain, None);
        let text = (0..300)
            .map(|i| format!("Output/Audio:application.name:{i}={{\"volume\":1}}\n"))
            .collect::<String>();
        let scan = parse_profiles(&text).scan;
        assert!(scan.incomplete);
        assert_eq!(scan.entries.len(), ENTRY_LIMIT);
    }
}
