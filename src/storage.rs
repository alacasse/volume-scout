//! Bounded state access: read-only WirePlumber profiles and private local history.
use crate::domain::{Entry, History, Key, Levels, Scan};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{
    collections::HashSet,
    fmt,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use volume_scout_core::ProfileKey;

const FILE_LIMIT: usize = 1024 * 1024;
const ENTRY_LIMIT: usize = 256;
const STRING_LIMIT: usize = 512;
const CHANNEL_LIMIT: usize = 64;

/// A failed load leaves the catalog's previous history and choices intact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadHistoryError {
    /// The existing reader could not obtain a complete, supported history.
    IncompleteHistory,
    /// The catalog rejected the complete translated history.
    InvalidHistory(volume_scout_core::HistoryError),
}

/// Read visible history through the panel's existing bounded reader.
///
/// This never saves the file or supplies evidence that an application ID is
/// distinct. Missing files supply an empty history; incomplete loads leave the
/// catalog unchanged. No applications, preferences or playbacks are modified.
pub fn load_history(
    path: &Path,
    catalog: &mut volume_scout_core::Catalog,
) -> Result<(), LoadHistoryError> {
    load_history_with_masks(path, catalog).map(|_| ())
}

pub(crate) fn load_history_with_masks(
    path: &Path,
    catalog: &mut volume_scout_core::Catalog,
) -> Result<Vec<ProfileKey>, LoadHistoryError> {
    use volume_scout_core::{AppIdScope, HistoryEntry, HistoryKey};

    let (_, history) = HistoryFile::at(Some(path.to_owned()));
    if history.incomplete {
        return Err(LoadHistoryError::IncompleteHistory);
    }
    let mut visible = Vec::with_capacity(history.known.len());
    for entry in history.known {
        let key = match entry.key {
            Key::AppId(value) => HistoryKey::AppId(value, AppIdScope::SharedOrUnknown),
            Key::AppName(value) => HistoryKey::AppName(value),
            Key::SharedNotification => return Err(LoadHistoryError::IncompleteHistory),
        };
        visible.push(HistoryEntry {
            key,
            title: entry.title,
            gain: entry.levels.gain,
            mute: entry.levels.mute,
        });
    }
    catalog
        .replace_history(&visible)
        .map_err(LoadHistoryError::InvalidHistory)?;
    Ok(history.forgotten.iter().map(profile_key).collect())
}

fn state_home() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
}

pub(crate) fn read(path: &Path) -> io::Result<Option<String>> {
    match path.metadata() {
        Ok(metadata) if !metadata.is_file() => {
            return Err(io::Error::other("state path is not a regular file"));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
        Ok(_) => {}
    }
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let before = file.metadata()?;
    if !before.is_file() || before.len() > FILE_LIMIT as u64 {
        return Err(io::Error::other(
            "state file exceeds bounds or is not regular",
        ));
    }
    let mut bytes = Vec::new();
    (&file)
        .take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    let current = path.metadata()?;
    if bytes.len() > FILE_LIMIT
        || before.len() != after.len()
        || before.modified()? != after.modified()?
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || after.dev() != current.dev()
        || after.ino() != current.ino()
        || after.len() != current.len()
        || after.modified()? != current.modified()?
    {
        return Err(io::Error::other("state changed during read"));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

type FileRevision = (u64, u64, u64, i64, i64);

/// Owns one loaded revision. Used only by the storage worker, never GTK/PipeWire.
pub struct HistoryFile {
    path: Option<PathBuf>,
    source: Option<String>,
    revision: Option<FileRevision>,
    document: Value,
    baseline: Value,
    blocked: bool,
}
impl HistoryFile {
    pub fn open() -> (Self, History) {
        Self::at(state_home().map(|p| p.join("gains-audio/history.json")))
    }
    fn at(path: Option<PathBuf>) -> (Self, History) {
        let loaded = path
            .as_ref()
            .map(|p| {
                let before = revision(p)?;
                let contents = read(p)?;
                if before != revision(p)? || before.is_some() != contents.is_some() {
                    return Err(io::Error::other("history changed during load"));
                }
                Ok((contents, before))
            })
            .transpose();
        let (source, revision, blocked) = match loaded {
            Ok(Some((source, stamp))) => (source, stamp, false),
            _ => (None, None, true),
        };
        let mut history = source.as_deref().map(parse_history).unwrap_or_default();
        history.incomplete |= blocked;
        let document = source
            .as_deref()
            .and_then(|s| serde_json::from_str::<Unique>(s).ok())
            .map(|Unique(v)| v)
            .unwrap_or_else(|| serde_json::json!({"known":{},"forgotten":[]}));
        let baseline = history_value(&history);
        let blocked = history.incomplete;
        (
            Self {
                path,
                source,
                revision,
                document,
                baseline,
                blocked,
            },
            history,
        )
    }
    /// Retryable I/O failures retain the loaded revision and dirty comparison.
    /// A changed external revision is never adopted or overwritten implicitly.
    pub fn save(&mut self, history: &History) -> io::Result<()> {
        if self.blocked || history.incomplete {
            return Err(io::Error::other("history is incomplete; saving disabled"));
        }
        let desired = history_value(history);
        let invalid = || io::Error::other("history contains non-preservable observations");
        let new_known = desired["known"].as_object().ok_or_else(invalid)?;
        if parse_history(&desired.to_string()).incomplete || new_known.len() != history.known.len()
        {
            return Err(invalid());
        }
        if desired == self.baseline
            && new_known.keys().eq(self.baseline["known"]
                .as_object()
                .ok_or_else(invalid)?
                .keys())
        {
            return Ok(());
        }
        let path = self.path.as_ref().ok_or_else(invalid)?;
        if read(path)? != self.source || revision(path)? != self.revision {
            return Err(io::Error::other(
                "history changed externally; saving refused",
            ));
        }
        let mut document = self.document.clone();
        let mut known = serde_json::Map::new();
        for (key, entry) in new_known {
            let mut item = document["known"]
                .get(key)
                .cloned()
                .unwrap_or_else(|| entry.clone());
            if self.baseline["known"].get(key) != Some(entry) {
                for (field, value) in entry.as_object().ok_or_else(invalid)? {
                    item[field] = value.clone();
                }
            }
            known.insert(key.clone(), item);
        }
        // A forgotten record may still carry unknown metadata. Retain that
        // hidden record until a genuine new observation reactivates the key.
        for (key, entry) in document["known"].as_object().ok_or_else(invalid)? {
            if self.baseline["known"].get(key).is_none() && !known.contains_key(key) {
                known.insert(key.clone(), entry.clone());
            }
        }
        document["known"] = Value::Object(known);
        document["forgotten"] = desired["forgotten"].clone();
        let contents = serde_json::to_string(&document)?;
        if contents.len() > FILE_LIMIT || parse_history(&contents).incomplete {
            return Err(io::Error::other("history exceeds size limit"));
        }
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("invalid history path"))?;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        // A private exclusive directory prevents following a pre-existing temp symlink.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let folder = parent.join(format!(
            ".history-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
        let result = (|| {
            let temporary = folder.join("history.json");
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temporary)?;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            file.write_all(contents.as_bytes())?;
            file.sync_all()?;
            if read(path)? != self.source || revision(path)? != self.revision {
                return Err(io::Error::other(
                    "history changed externally; saving refused",
                ));
            }
            std::fs::rename(&temporary, path)?;
            Ok(())
        })();
        let _ = std::fs::remove_file(folder.join("history.json"));
        let _ = std::fs::remove_dir(&folder);
        result?;
        self.revision = revision(path)?;
        self.source = Some(contents);
        self.document = document;
        self.baseline = desired;
        Ok(())
    }
}
fn revision(path: &Path) -> io::Result<Option<FileRevision>> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(Some((m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()))),
        Ok(_) => Err(io::Error::other("history is not a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn history_key(key: &Key) -> String {
    match key {
        Key::AppId(s) => format!("application.id:{s}"),
        Key::AppName(s) => format!("application.name:{s}"),
        Key::SharedNotification => "media.role:Notification".into(),
    }
}
fn history_value(history: &History) -> Value {
    let mut known = serde_json::Map::new();
    for entry in &history.known {
        known.insert(history_key(&entry.key), serde_json::json!({"title":entry.title,"volume":entry.levels.gain,"mute":entry.levels.mute}));
    }
    let forgotten: Vec<_> = history.forgotten.iter().map(history_key).collect();
    serde_json::json!({"known":known,"forgotten":forgotten})
}

pub fn profiles() -> Scan {
    let Some(root) = state_home() else {
        return Scan {
            incomplete: true,
            ..Scan::default()
        };
    };
    match read(&root.join("wireplumber/stream-properties")) {
        Ok(Some(contents)) => parse_profiles(&contents),
        Ok(None) => Scan::default(),
        Err(_) => Scan {
            incomplete: true,
            ..Scan::default()
        },
    }
}

fn key(text: &str) -> Option<Key> {
    (text.len() <= STRING_LIMIT)
        .then(|| Key::parse(text))
        .flatten()
}

fn levels(value: &Value, require_gain: bool) -> Levels {
    let mut result = Levels::default();
    result.gain = value
        .get("volume")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0);
    result.invalid = !value.is_object()
        || (result.gain.is_none() && (require_gain || value.get("volume").is_some()));
    if let Some(mute) = value.get("mute") {
        result.mute = mute.as_bool();
        result.invalid |= !mute.is_null() && result.mute.is_none();
    }
    if let Some(map) = value.get("channelMap") {
        result.map = map
            .as_array()
            .filter(|a| a.len() <= CHANNEL_LIMIT)
            .and_then(|a| {
                a.iter()
                    .map(|v| {
                        v.as_str()
                            .filter(|s| s.len() <= STRING_LIMIT)
                            .map(str::to_owned)
                    })
                    .collect()
            });
        result.invalid |= result.map.is_none();
    }
    if let Some(channels) = value.get("channelVolumes") {
        result.channels = channels
            .as_array()
            .filter(|a| a.len() <= CHANNEL_LIMIT)
            .and_then(|a| {
                a.iter()
                    .map(|v| v.as_f64().filter(|n| n.is_finite() && *n >= 0.0))
                    .collect()
            });
        result.invalid |= result.channels.is_none();
    }
    result
}

// Parsing a large integer as f64 can silently round unrelated metadata.
// After JSON validation, check every numeric token outside quoted strings.
// Compare decimal digits and scale so 0.000061 and 6.1e-5 remain equivalent.
fn decimal(token: &str) -> Option<(bool, String, i64)> {
    let negative = token.starts_with('-');
    let unsigned = token.trim_start_matches('-');
    let (base, power) = match unsigned.split_once(['E', 'e']) {
        Some((base, power)) => (base, power.parse::<i64>().ok()?),
        None => (unsigned, 0),
    };
    let fraction = base.split_once('.').map_or(0, |(_, part)| part.len());
    let digits = base.replace('.', "");
    let significant = digits.trim_matches('0');
    if significant.is_empty() {
        return Some((negative, "0".into(), 0));
    }
    let trailing = digits.len() - digits.trim_end_matches('0').len();
    Some((
        negative,
        significant.into(),
        power.checked_add(trailing as i64 - fraction as i64)?,
    ))
}

fn preserves_numbers(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                while i < bytes.len()
                    && matches!(bytes[i], b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E')
                {
                    i += 1;
                }
                let token = &text[start..i];
                let Ok(n) = serde_json::from_str::<serde_json::Number>(token) else {
                    return false;
                };
                let Some(original) = decimal(token) else {
                    return false;
                };
                if Some(original) != decimal(&n.to_string()) {
                    return false;
                }
            }
            _ => i += 1,
        }
    }
    true
}

fn parse_history(text: &str) -> History {
    let mut result = History::default();
    let Ok(Unique(value)) = serde_json::from_str::<Unique>(text) else {
        result.incomplete = true;
        return result;
    };
    if value.get("version").is_some() || !preserves_numbers(text) {
        result.incomplete = true;
        return result;
    }
    let (Some(known), Some(forgotten)) = (
        value.get("known").and_then(Value::as_object),
        value.get("forgotten").and_then(Value::as_array),
    ) else {
        result.incomplete = true;
        return result;
    };
    result.incomplete = known.len() > ENTRY_LIMIT || forgotten.len() > ENTRY_LIMIT;
    for raw in forgotten.iter().take(ENTRY_LIMIT) {
        if let Some(parsed) = raw.as_str().and_then(key) {
            if result.forgotten.contains(&parsed) {
                result.incomplete = true;
            }
            result.forgotten.push(parsed);
        } else {
            result.incomplete = true;
        }
    }
    for (raw, data) in known.iter().take(ENTRY_LIMIT) {
        let (Some(parsed), Some(title)) = (
            key(raw),
            data.get("title")
                .and_then(Value::as_str)
                .filter(|s| s.len() <= STRING_LIMIT && !s.contains('\0')),
        ) else {
            result.incomplete = true;
            continue;
        };
        let levels = levels(data, true);
        result.incomplete |=
            parsed == Key::SharedNotification || levels.invalid || data.get("mute").is_none();
        if result.forgotten.contains(&parsed) {
            continue;
        }

        result.known.push(Entry {
            raw: None,
            key: parsed,
            title: title.to_owned(),
            levels,
        });
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileProblem {
    InvalidLine,
    WrongSection,
    InvalidKey,
    DuplicateKey,
    TooManyEntries,
    InvalidJson,
    InvalidLevels,
    ChannelLayout,
}

pub(crate) fn profile_key(key: &Key) -> ProfileKey {
    match key {
        Key::AppId(id) => ProfileKey::AppId(id.clone()),
        Key::AppName(name) => ProfileKey::AppName(name.clone()),
        Key::SharedNotification => ProfileKey::SharedNotification,
    }
}

pub(crate) fn parse_profiles(text: &str) -> Scan {
    parse_profiles_with(text, ProfileReader::Panel)
}

pub(crate) enum ProfileReader<'a> {
    Panel,
    Catalog(&'a mut Vec<(usize, ProfileProblem)>),
}

pub(crate) fn parse_profiles_with(text: &str, mut reader: ProfileReader<'_>) -> Scan {
    let panel = matches!(reader, ProfileReader::Panel);
    let mut result = Scan::default();
    let mut active = true;
    let mut seen = HashSet::new();
    for (index, line) in text.lines().enumerate() {
        let mut problem = |cause| {
            if let ProfileReader::Catalog(problems) = &mut reader {
                problems.push((index + 1, cause));
            }
        };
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
            result.incomplete = true;
            continue;
        }
        let Some((raw_key, data)) = raw.split_once('=') else {
            problem(ProfileProblem::InvalidLine);
            result.incomplete = true;
            continue;
        };
        let decoded = raw_key
            .replace(r"\s", " ")
            .replace(r"\o", "[")
            .replace(r"\c", "]");
        let Some(parsed) = key(&decoded) else {
            problem(ProfileProblem::InvalidKey);
            result.incomplete = true;
            continue;
        };
        if !seen.insert(decoded.clone()) {
            problem(ProfileProblem::DuplicateKey);
            result.incomplete = true;
        }
        if result.entries.len() >= ENTRY_LIMIT {
            problem(ProfileProblem::TooManyEntries);
            result.incomplete = true;
            break;
        }
        let Ok(Unique(value)) = serde_json::from_str::<Unique>(data) else {
            problem(ProfileProblem::InvalidJson);
            result.incomplete = true;
            continue;
        };
        let mut levels = levels(&value, panel);
        levels.invalid |= value.get("mute").is_some_and(Value::is_null);
        if levels.invalid {
            problem(ProfileProblem::InvalidLevels);
            result.incomplete = true;
        }
        if levels.map.as_ref().is_some_and(Vec::is_empty)
            || levels.channels.as_ref().is_some_and(|v| {
                v.is_empty() || levels.map.as_ref().is_some_and(|map| map.len() != v.len())
            })
        {
            problem(ProfileProblem::ChannelLayout);
            if !panel {
                levels.invalid = true;
                levels.channels = None;
            }
        }
        let title = match &parsed {
            Key::AppId(s) | Key::AppName(s) => s.clone(),
            Key::SharedNotification => "Notification".to_owned(),
        };
        result.entries.push(Entry {
            raw: Some(line.into()),
            key: parsed,
            title,
            levels,
        });
    }
    result
}

// serde_json::Value alone silently keeps the last duplicate object member.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Unique;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON without duplicate object members")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Unique, A::Error> {
                let mut map = serde_json::Map::new();
                while let Some((key, Unique(value))) = access.next_entry::<String, Unique>()? {
                    if map.contains_key(&key) {
                        return Err(de::Error::custom("duplicate JSON member"));
                    }
                    map.insert(key, value);
                }
                Ok(Unique(Value::Object(map)))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Unique, A::Error> {
                let mut values = Vec::new();
                while let Some(Unique(value)) = access.next_element()? {
                    values.push(value);
                }
                Ok(Unique(Value::Array(values)))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Unique, E> {
                Ok(Unique(Value::Bool(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Unique, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| Unique(Value::Number(n)))
                    .ok_or_else(|| E::custom("nonfinite number"))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Unique, E> {
                Ok(Unique(Value::String(v.into())))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
        }
        deserializer.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_history() -> PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "volume-scout-history-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&root).unwrap();
        root.join("history.json")
    }
    #[test]
    fn history_python_rust_python_real_implementations() {
        let path = temporary_history();
        let program = r#"
import ast,json,tempfile,sys
from pathlib import Path
source=Path(sys.argv[1]).read_text()
node=next(n for n in ast.parse(source).body if isinstance(n,ast.ClassDef) and n.name=='History')
exec(compile(ast.Module(body=[node],type_ignores=[]),'gains.py','exec'))
p=Path(sys.argv[2])
h=History(p)
if sys.argv[3]=='write':
 h.observe('application.name:Z','Été',0.000061,None)
 h.observe('application.name:A','A',0.5,False)
 h.observe('application.name:Forgotten','F',0.25,True)
 h.forget('application.name:Forgotten')
 h.save()
else:
 assert list(h.known)==['application.name:Z','application.name:A']
 assert h.known['application.name:Z']==dict(title='Été',volume=1.0,mute=None)
 assert h.forgotten=={'application.name:Forgotten'}
 h.observe('application.name:A','A',0.75,False)
 h.save()
"#;
        let run = |mode| {
            std::process::Command::new("python3")
                .args(["-B", "-c", program])
                .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/audio/gains.py"))
                .arg(&path)
                .arg(mode)
                .status()
                .unwrap()
        };
        assert!(run("write").success());
        let (mut file, mut history) = HistoryFile::at(Some(path.clone()));
        history.known[0].levels.gain = Some(1.0);
        file.save(&history).unwrap();
        drop(file);
        assert!(run("read").success());
        let (_, reopened) = HistoryFile::at(Some(path.clone()));
        assert_eq!(reopened.known[1].levels.gain, Some(0.75));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn history_contract_roundtrip_preserves_unknown_fields_and_noop_bytes() {
        let path = temporary_history();
        let fixture = r#"{"extra":{"keep":true},"known":{"application.name:Z":{"title":"Été","volume":0.000061,"mute":null,"extra":[1,2]},"application.name:A":{"title":"A","volume":0.5,"mute":false}},"forgotten":[]}"#;
        std::fs::write(&path, fixture).unwrap();
        let (mut file, mut history) = HistoryFile::at(Some(path.clone()));
        assert!(!history.incomplete);
        let original = revision(&path).unwrap();
        file.save(&history).unwrap();
        assert_eq!(read(&path).unwrap().as_deref(), Some(fixture));
        assert_eq!(revision(&path).unwrap(), original);
        history.known[0].levels.gain = Some(1.0);
        file.save(&history).unwrap();
        let value: Value = serde_json::from_str(&read(&path).unwrap().unwrap()).unwrap();
        assert_eq!(
            value["known"]["application.name:Z"]["extra"],
            serde_json::json!([1, 2])
        );
        assert_eq!(value["extra"]["keep"], true);
        assert_eq!(
            value["known"].as_object().unwrap().keys().next().unwrap(),
            "application.name:Z"
        );
        assert!(value["known"]["application.name:Z"]["mute"].is_null());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let (_, reopened) = HistoryFile::at(Some(path.clone()));
        assert_eq!(reopened.known[0].levels.gain, Some(1.0));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn history_rejects_lossy_metadata_before_replacement() {
        let path = temporary_history();
        for number in [
            "18446744073709551617",
            "0.123456789012345678901234",
            "1e-999",
        ] {
            let fixture = format!(r#"{{"known":{{}},"forgotten":[],"extra":{number}}}"#);
            std::fs::write(&path, &fixture).unwrap();
            let (mut file, mut history) = HistoryFile::at(Some(path.clone()));
            assert!(history.incomplete);
            history.forgotten.push(Key::AppName("A".into()));
            assert!(file.save(&history).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), fixture);
        }
        for gain in [0.1_f32, 0.000061, 0.333, 0.0000001, 0.997] {
            assert!(preserves_numbers(
                &serde_json::json!({"volume": f64::from(gain)}).to_string()
            ));
        }
        assert!(preserves_numbers(
            r#"{"escaped":"x\"12345","n":[0.000061,6.1e-5,1.00,-2.75]}"#
        ));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn history_contract_refuses_corruption_and_external_revision() {
        let path = temporary_history();
        std::fs::write(&path, "{").unwrap();
        let (mut file, history) = HistoryFile::at(Some(path.clone()));
        assert!(history.incomplete);
        assert!(file.save(&history).is_err());
        assert_eq!(read(&path).unwrap().unwrap(), "{");
        std::fs::write(&path, r#"{"known":{},"forgotten":[]}"#).unwrap();
        let (mut file, mut history) = HistoryFile::at(Some(path.clone()));
        history.forgotten.push(Key::AppName("A".into()));
        std::fs::write(
            &path,
            r#"{"known":{},"forgotten":["application.name:External"]}"#,
        )
        .unwrap();
        assert!(file.save(&history).is_err());
        assert!(read(&path).unwrap().unwrap().contains("External"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn history_contract_missing_file_forget_restart_and_retry() {
        let path = temporary_history();
        let (mut file, mut history) = HistoryFile::at(Some(path.clone()));
        assert!(!history.incomplete);
        history.forgotten.push(Key::AppName("A".into()));
        // Fail temporary allocation without losing the pending change.
        let parent = path.parent().unwrap();
        std::fs::remove_dir(parent).unwrap();
        std::fs::write(parent, "blocked").unwrap();
        assert!(file.save(&history).is_err());
        std::fs::remove_file(parent).unwrap();
        file.save(&history).unwrap();
        let (_, reopened) = HistoryFile::at(Some(path.clone()));
        assert_eq!(reopened.forgotten, history.forgotten);
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn history_preserves_order_nullable_mute_and_forgotten() {
        let history = parse_history(
            r#"{"known":{"application.name:Z":{"title":"Z","volume":0.2,"mute":null},"application.name:A":{"title":"A","volume":1,"mute":false}},"forgotten":["application.name:A"]}"#,
        );
        assert!(!history.incomplete);
        assert_eq!(history.known.len(), 1);
        assert_eq!(history.known[0].title, "Z");
        assert_eq!(history.known[0].levels.mute, None);
    }

    #[test]
    fn profiles_preserve_occurrences_and_flag_decoded_duplicates() {
        let scan = parse_profiles(
            "Output/Audio:application.name:An\\sApp={\"volume\":0.2}\nOutput/Audio:application.name:An App={\"volume\":0.7}\n",
        );
        assert!(scan.incomplete);
        assert_eq!(scan.entries.len(), 2);
        assert_eq!(scan.entries[0].levels.gain, Some(0.2));
    }

    #[test]
    fn shared_notification_does_not_invent_sender() {
        let scan = parse_profiles(
            "[stream-properties]\nOutput/Audio:media.role:Notification={\"volume\":0.25}\n",
        );
        assert!(!scan.incomplete);
        assert!(matches!(scan.entries[0].key, Key::SharedNotification));
        assert_eq!(scan.entries[0].title, "Notification");
    }

    #[test]
    fn ambiguous_json_is_rejected_and_valid_lines_survive() {
        let scan = parse_profiles(
            "Output/Audio:application.name:A={\"volume\":0.2,\"volume\":1}\nOutput/Audio:application.name:B={\"volume\":0.5}\n[other]\nOutput/Audio:application.name:C={\"volume\":1}\n",
        );
        assert!(scan.incomplete);
        assert_eq!(scan.entries.len(), 1);
        assert_eq!(scan.entries[0].title, "B");
        assert!(parse_history(r#"{"known":{},"known":{},"forgotten":[]}"#).incomplete);
    }

    #[test]
    fn malformed_levels_remain_unknown_and_limits_are_explicit() {
        let no_gain = parse_profiles(r#"Output/Audio:application.name:A={"mute":false}"#);
        assert!(no_gain.incomplete);
        assert!(no_gain.entries[0].levels.invalid);
        let scan =
            parse_profiles("Output/Audio:application.name:A={\"volume\":-1,\"mute\":\"false\"}\n");
        assert!(scan.incomplete);
        assert!(scan.entries[0].levels.invalid);
        assert_eq!(scan.entries[0].levels.gain, None);
        let text = (0..300)
            .map(|i| format!("Output/Audio:application.name:{i}={{\"volume\":1}}\n"))
            .collect::<String>();
        let scan = parse_profiles(&text);
        assert!(scan.incomplete);
        assert_eq!(scan.entries.len(), ENTRY_LIMIT);
    }
}
