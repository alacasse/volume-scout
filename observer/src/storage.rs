//! Bounded state files and ordered, duplicate-free history decoding.
use crate::Levels;
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{
    fmt,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
};
use volume_scout_core::{AppIdScope, Catalog, HistoryEntry, HistoryKey, ProfileKey};

const FILE_LIMIT: usize = 1024 * 1024;
pub(crate) const ENTRY_LIMIT: usize = 256;
const STRING_LIMIT: usize = 512;
const CHANNEL_LIMIT: usize = 64;

/// A failed load leaves the catalog's previous history and choices intact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadHistoryError {
    /// The history was unreadable, incomplete or unsupported.
    IncompleteHistory,
    /// The catalog rejected the complete translated history.
    InvalidHistory(volume_scout_core::HistoryError),
}

/// Replace only visible history from one explicit path. Missing means empty.
/// A failure leaves prior history intact. Only [`crate::load_catalog`] also
/// installs the forgotten keys as profile masks.
pub fn load_history(path: &Path, catalog: &mut Catalog) -> Result<(), LoadHistoryError> {
    load_history_with_masks(path, catalog).map(|_| ())
}

pub(crate) fn load_history_with_masks(
    path: &Path,
    catalog: &mut Catalog,
) -> Result<Vec<ProfileKey>, LoadHistoryError> {
    let text = StateFile::History
        .read(path)
        .map_err(|_| LoadHistoryError::IncompleteHistory)?;
    let history = match text {
        Some(text) => parse_history(&text).ok_or(LoadHistoryError::IncompleteHistory)?,
        None => History::default(),
    };
    catalog
        .replace_history(&history.visible)
        .map_err(LoadHistoryError::InvalidHistory)?;
    Ok(history.forgotten)
}

#[derive(Default)]
struct History {
    visible: Vec<HistoryEntry>,
    forgotten: Vec<ProfileKey>,
}

fn parse_history(text: &str) -> Option<History> {
    let Unique(value) = serde_json::from_str(text).ok()?;
    let known = value.get("known")?.as_object()?;
    let forgotten = value.get("forgotten")?.as_array()?;
    if value.get("version").is_some()
        || known.len() > ENTRY_LIMIT
        || forgotten.len() > ENTRY_LIMIT
        || !preserves_numbers(text)
    {
        return None;
    }

    let mut history = History::default();
    for raw in forgotten {
        let parsed = key(raw.as_str()?).ok()?;
        if history.forgotten.contains(&parsed) {
            return None;
        }
        history.forgotten.push(parsed);
    }
    for (raw, data) in known {
        let parsed = key(raw).ok()?;
        let title = data.get("title")?.as_str()?;
        let levels = levels(data);
        // Validate even hidden entries before publishing any history.
        if title.len() > STRING_LIMIT
            || title.contains('\0')
            || levels.invalid
            || levels.gain.is_none()
            || data.get("mute").is_none()
        {
            return None;
        }
        let hidden = history.forgotten.contains(&parsed);
        let key = match parsed {
            ProfileKey::AppId(id) => HistoryKey::AppId(id, AppIdScope::SharedOrUnknown),
            ProfileKey::AppName(name) => HistoryKey::AppName(name),
            _ => return None,
        };
        if hidden {
            continue;
        }
        history.visible.push(HistoryEntry {
            key,
            title: title.to_owned(),
            gain: levels.gain,
            mute: levels.mute,
        });
    }
    Some(history)
}

pub(crate) enum StateFile {
    History,
    Profiles,
}

impl StateFile {
    pub(crate) fn read(self, path: &Path) -> io::Result<Option<String>> {
        // History must itself be regular. A profiles path may resolve via a link.
        let metadata = || match self {
            Self::History => path.symlink_metadata(),
            Self::Profiles => path.metadata(),
        };
        let initial = match metadata() {
            Ok(meta) if !meta.is_file() => return Err(io::ErrorKind::InvalidInput.into()),
            Ok(meta) if meta.len() > FILE_LIMIT as u64 => {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let unchanged = |meta: &std::fs::Metadata| {
            meta.is_file()
                && meta.dev() == initial.dev()
                && meta.ino() == initial.ino()
                && meta.len() == initial.len()
                && meta.ctime() == initial.ctime()
                && meta.ctime_nsec() == initial.ctime_nsec()
                && meta.mtime() == initial.mtime()
                && meta.mtime_nsec() == initial.mtime_nsec()
        };
        let file = File::open(path)?;
        if !unchanged(&file.metadata()?) {
            return Err(io::Error::other("state changed before read"));
        }
        let mut text = String::new();
        (&file)
            .take(FILE_LIMIT as u64 + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 != initial.len()
            || !unchanged(&file.metadata()?)
            || !unchanged(&metadata()?)
        {
            return Err(io::Error::other("state changed during read"));
        }
        Ok(Some(text))
    }
}

pub(crate) enum KeyError {
    Invalid,
    Unsupported,
}

pub(crate) fn key(text: &str) -> Result<ProfileKey, KeyError> {
    let (kind, value) = text.split_once(':').ok_or(KeyError::Invalid)?;
    if text.len() > STRING_LIMIT || value.is_empty() || value.contains('\0') {
        return Err(KeyError::Invalid);
    }
    match kind {
        "application.id" => Ok(ProfileKey::AppId(value.into())),
        "application.name" => Ok(ProfileKey::AppName(value.into())),
        "media.role" if value == "Notification" => Ok(ProfileKey::SharedNotification),
        "media.role" => Ok(ProfileKey::MediaRole(value.into())),
        "media.name" => Ok(ProfileKey::MediaName(value.into())),
        "node.name" => Ok(ProfileKey::NodeName(value.into())),
        _ if kind.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        }) =>
        {
            Err(KeyError::Unsupported)
        }
        _ => Err(KeyError::Invalid),
    }
}

pub(crate) fn levels(value: &Value) -> Levels {
    let mut result = Levels::default();
    result.gain = value
        .get("volume")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0);
    result.invalid = !value.is_object() || (result.gain.is_none() && value.get("volume").is_some());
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

// serde_json::Value alone silently keeps the last duplicate object member.
pub(crate) struct Unique(pub(crate) Value);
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

    #[test]
    fn history_preserves_order_nullable_mute_and_forgotten() {
        let history = parse_history(
            r#"{"known":{"application.name:Z":{"title":"Z","volume":0.2,"mute":null},"application.name:A":{"title":"A","volume":1,"mute":false}},"forgotten":["application.name:A"]}"#,
        ).unwrap();
        assert_eq!(history.forgotten, [ProfileKey::AppName("A".into())]);
        assert_eq!(history.visible.len(), 1);
        assert_eq!(history.visible[0].title, "Z");
        assert_eq!(history.visible[0].mute, None);
    }

    #[test]
    fn history_rejects_lossy_metadata_before_replacement() {
        assert!(parse_history(r#"{"known":{},"known":{},"forgotten":[]}"#).is_none());
        for number in [
            "18446744073709551617",
            "0.123456789012345678901234",
            "1e-999",
        ] {
            let fixture = format!(r#"{{"known":{{}},"forgotten":[],"extra":{number}}}"#);
            assert!(parse_history(&fixture).is_none());
        }
        for gain in [0.1_f32, 0.000061, 0.333, 0.0000001, 0.997] {
            assert!(preserves_numbers(
                &serde_json::json!({"volume": f64::from(gain)}).to_string()
            ));
        }
        assert!(preserves_numbers(
            r#"{"escaped":"x\"12345","n":[0.000061,6.1e-5,1.00,-2.75]}"#
        ));
    }
}
