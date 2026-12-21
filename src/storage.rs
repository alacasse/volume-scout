//! Bounded, read-only access to the two existing state authorities.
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

const FILE_LIMIT: usize = 1024 * 1024;
const ENTRY_LIMIT: usize = 256;
const STRING_LIMIT: usize = 512;
const CHANNEL_LIMIT: usize = 64;

fn state_home() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
}

fn read(path: &Path) -> io::Result<Option<String>> {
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

pub fn history() -> History {
    let Some(root) = state_home() else {
        return History {
            incomplete: true,
            ..History::default()
        };
    };
    match read(&root.join("gains-audio/history.json")) {
        Ok(Some(contents)) => parse_history(&contents),
        Ok(None) => History::default(),
        Err(_) => History {
            incomplete: true,
            ..History::default()
        },
    }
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

fn levels(value: &Value) -> Levels {
    let mut result = Levels::default();
    result.gain = value
        .get("volume")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0);
    result.invalid = result.gain.is_none();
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

fn parse_history(text: &str) -> History {
    let mut result = History::default();
    let Ok(Unique(value)) = serde_json::from_str::<Unique>(text) else {
        result.incomplete = true;
        return result;
    };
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
                .filter(|s| s.len() <= STRING_LIMIT),
        ) else {
            result.incomplete = true;
            continue;
        };
        if result.forgotten.contains(&parsed) {
            continue;
        }
        let levels = levels(data);
        result.incomplete |= levels.invalid || data.get("mute").is_none();
        result.known.push(Entry {
            raw: None,
            key: parsed,
            title: title.to_owned(),
            levels,
        });
    }
    result
}

pub(crate) fn parse_profiles(text: &str) -> Scan {
    let mut result = Scan::default();
    let mut active = true;
    let mut seen = HashSet::new();
    for line in text.lines() {
        if line.starts_with('[') {
            active = line == "[stream-properties]";
            continue;
        }
        let Some(raw) = line.strip_prefix("Output/Audio:") else {
            continue;
        };
        if !active {
            result.incomplete = true;
            continue;
        }
        let Some((raw_key, data)) = raw.split_once('=') else {
            result.incomplete = true;
            continue;
        };
        let decoded = raw_key
            .replace(r"\s", " ")
            .replace(r"\o", "[")
            .replace(r"\c", "]");
        let Some(parsed) = key(&decoded) else {
            result.incomplete = true;
            continue;
        };
        if !seen.insert(decoded.clone()) {
            result.incomplete = true;
        }
        if result.entries.len() >= ENTRY_LIMIT {
            result.incomplete = true;
            break;
        }
        let Ok(Unique(value)) = serde_json::from_str::<Unique>(data) else {
            result.incomplete = true;
            continue;
        };
        let levels = levels(&value);
        result.incomplete |= levels.invalid;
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
