//! Version 1 is a bounded sequence of canonical JSON lines. The footer
//! commits to the number of retained records and the final measurement.
use audio_engine::Levels;
use serde::{Deserialize, Serialize};

pub const MAX_BYTES: u64 = 8 << 20;
pub const MAX_LINE: usize = 4096;
pub const MAX_OPENINGS: u64 = 512;
pub const MAX_TRANSITIONS: u64 = 100_000;
pub const MAX_RECORDS: usize = 32_768;
pub const HEADER: &[u8] = b"{\"version\":1,\"epoch\":1}\n";
pub const RESERVE: usize = 256;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Duration,
    Stop,
    DiscoveryTimeout,
    Quota,
    Limit,
    Gap,
    Lost,
    ReaderLost,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct End {
    pub reason: Reason,
    pub elapsed_ms: u64,
    pub last_received: Option<u64>,
    pub tail_uncertain: bool,
    pub break_received: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Footer {
    pub records: usize,
    pub end: End,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub received: u64,
    pub elapsed_ms: u64,
    pub event: Event,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Ready,
    Open(u64),
    Close(u64),
    Reset(u64),
    Reading(u64, Values),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Values {
    pub gain: Option<f64>,
    pub ceiling: Option<f64>,
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
    pub map: Option<Vec<String>>,
    pub invalid: bool,
}

impl Values {
    pub fn from_levels(levels: &Levels) -> Self {
        Self {
            gain: levels.gain,
            ceiling: levels.ceiling,
            mute: levels.mute,
            channels: levels.channels.clone(),
            map: levels.map.clone(),
            invalid: levels.invalid,
        }
    }

    pub fn levels(&self) -> Levels {
        Levels {
            gain: self.gain,
            ceiling: self.ceiling,
            mute: self.mute,
            channels: self.channels.clone(),
            map: self.map.clone(),
            invalid: self.invalid,
            ..Levels::default()
        }
    }

    pub fn valid(&self) -> bool {
        // PipeWire supplies decimal SPA position IDs. Allow short standard
        // labels for synthetic sources, never arbitrary text from a file.
        let positions_ok = self.map.iter().flatten().all(|s| {
            s.parse::<u32>().is_ok_and(|id| id.to_string() == *s)
                || matches!(
                    s.as_str(),
                    "FL" | "FR" | "FC" | "LFE" | "RL" | "RR" | "SL" | "SR" | "MONO" | "UNKNOWN"
                )
        });
        let levels = self.levels();
        positions_ok && levels.validated() == levels
    }
}

pub fn line(value: &impl Serialize) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(value).expect("serializable capture data");
    bytes.push(b'\n');
    bytes
}
