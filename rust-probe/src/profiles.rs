//! Read-only view of ordinary playback profiles saved by WirePlumber.
use std::{collections::BTreeMap, fs, io, path::Path};

use serde_json::Value;

pub fn read(path: &Path) -> io::Result<BTreeMap<String, Value>> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(parse(&contents)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error),
    }
}

pub(super) fn parse(contents: &str) -> BTreeMap<String, Value> {
    let mut result = BTreeMap::new();
    let mut in_section = true;
    for line in contents.lines() {
        if line.starts_with('[') {
            in_section = line == "[stream-properties]";
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let Some(key) = key.strip_prefix("Output/Audio:") else {
            continue;
        };
        if !matches!(key.split_once(':'), Some(("application.name" | "application.id", value)) if !value.is_empty())
        {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        if entry.is_object() && entry.get("volume").is_some_and(Value::is_number) {
            result.insert(
                key.replace(r"\s", " ")
                    .replace(r"\o", "[")
                    .replace(r"\c", "]"),
                entry,
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_identity_escapes_and_preserves_original_fields() {
        let profiles = parse(concat!(
            "[stream-properties]\n",
            "Output/Audio:application.name:An\\sApp\\o1\\c={\"volume\":0.25,\"mute\":true,\"channelVolumes\":[0.5,1]}\n",
            "Output/Audio:application.id:local.example={\"volume\":1}\n",
        ));
        assert_eq!(profiles.len(), 2);
        assert_eq!(
            profiles["application.name:An App[1]"],
            json!({"volume":0.25,"mute":true,"channelVolumes":[0.5,1]})
        );
        assert_eq!(profiles["application.id:local.example"]["volume"], 1);
    }

    #[test]
    fn ignores_unrelated_sections_roles_and_malformed_values() {
        let profiles = parse(concat!(
            "Output/Audio:application.name:valid={\"volume\":0}\n",
            "Output/Audio:media.role:Notification={\"volume\":1}\n",
            "Input/Audio:application.name:mic={\"volume\":1}\n",
            "Output/Audio:application.name:broken=nope\n",
            "Output/Audio:application.name:string={\"volume\":\"1\"}\n",
            "Output/Audio:application.name:bool={\"volume\":true}\n",
            "Output/Audio:application.name:array=[1]\n",
            "Output/Audio:application.name:missing={}\n",
            "Output/Audio:application.id:={\"volume\":1}\n",
            "Output/Audio:application.name:no-separator\n",
            "[other]\n",
            "Output/Audio:application.name:other={\"volume\":1}\n",
            "[stream-properties]\n",
            "Output/Audio:application.name:valid={\"volume\":0.5}\n",
        ));
        assert_eq!(
            profiles,
            BTreeMap::from([("application.name:valid".into(), json!({"volume":0.5}))])
        );
    }

    #[test]
    fn missing_file_is_empty_and_other_io_errors_propagate() {
        let directory = std::env::temp_dir();
        assert!(read(&directory).is_err());
        assert!(
            read(&directory.join(format!("volume-scout-missing-{}", std::process::id())))
                .unwrap()
                .is_empty()
        );
    }
}
