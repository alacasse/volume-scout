//! Imported rows have file order only. A live row is identified by
//! (reception, opening). Its retained evidence can change over time.
use crate::{AppId, Connections, GraphId, LinkState, OpeningId, ReceptionId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub index: usize,
    pub title: String,
    pub key: String,
    pub gain: Option<f64>,
    pub mute: Option<bool>,
    pub record: Record,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub received: ReceptionId,
    pub opening: OpeningId,
    pub app: Option<AppId>,
    pub label: String,
    pub at: Option<u64>,
    pub gain: Option<(f64, f64)>,
    pub ceiling: Option<(f64, f64)>,
    pub settings: Settings,
    pub path: Option<[Connections; 2]>,
    pub marker: Option<Marker>,
    pub resumed: Option<Connections>,
    pub interrupted_at: Option<ReceptionId>,
    pub resumed_at: Option<ReceptionId>,
    pub comparison: Option<Comparison>,
    pub record: Record,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub mute: bool,
    pub channels: bool,
    pub map: bool,
    pub tracking: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Marker {
    Interrupted,
    Resumed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub before: Option<Reading>,
    pub after: Reading,
    pub gain: FieldChange,
    pub ceiling: FieldChange,
    pub mute: FieldChange,
    pub channels: FieldChange,
    pub map: FieldChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldChange {
    Unknown,
    Baseline,
    Unchanged,
    Changed,
    Interrupted,
    Resumed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub epoch: u64,
    pub received: ReceptionId,
    pub opening: OpeningId,
    pub levels: Levels,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Levels {
    pub gain: Option<f64>,
    pub ceiling: Option<f64>,
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
    pub map: Option<Vec<String>>,
    pub floor: Option<f64>,
    pub locked: Option<bool>,
    pub soft_mute: Option<bool>,
    pub soft_channels: Option<Vec<f64>>,
    pub invalid: bool,
}

/// Filters in order: gain, ceiling, links, mute, channels, positions, tracking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub time: String,
    pub playback: String,
    pub title: String,
    pub change: String,
    pub filters: [bool; 7],
    pub details: String,
    pub search: String,
    pub links: Option<Links>,
    pub imported: Option<Imported>,
    pub order_by_rank: Option<bool>,
    pub comparison: Option<Evidence>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    pub key: String,
    pub gain: String,
    pub mute: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Links {
    pub kind: LinkKind,
    pub event: ReceptionId,
    pub date: String,
    pub interrupted_at: Option<ReceptionId>,
    pub resumed_at: Option<ReceptionId>,
    pub before_count: Option<usize>,
    pub after_count: Option<usize>,
    pub destinations: Vec<LinkDestination>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Change,
    Resumed,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkDestination {
    pub id: GraphId,
    pub before: Option<String>,
    pub after: Option<String>,
    pub occurrences: Vec<Occurrence>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Occurrence {
    pub kind: OccurrenceKind,
    pub before: Option<LinkSide>,
    pub after: Option<LinkSide>,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OccurrenceKind {
    Added,
    Removed,
    Kept,
    Observed,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LinkSide {
    pub output: LinkPort,
    pub input: LinkPort,
    pub state: LinkState,
    pub state_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LinkPort {
    pub id: GraphId,
    pub node: GraphId,
    pub number: usize,
    pub channel: Option<String>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub main: Vec<String>,
    pub notes: Vec<Note>,
    pub mute_text: Option<String>,
    pub title: String,
    pub missing_fields: Vec<FieldValue>,
    pub identical_fields: Vec<FieldValue>,
    pub baseline_fields: Vec<FieldValue>,
    pub missing: Vec<(String, String)>,
    pub receipt: Receipt,
    pub identical: Vec<(String, String)>,
    pub pairs: Vec<Pair>,
    pub channels: Option<Channels>,
    pub positions: Option<(String, String)>,
    pub baseline: Vec<(String, String)>,
    pub tracking: Vec<Tracking>,
    pub explanation: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Note {
    Fact(String),
    Channels {
        channels: Vec<(String, String, String)>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub previous: ReceptionId,
    pub event: ReceptionId,
    pub connection: u64,
    pub date: String,
    pub supplemental: Vec<Supplement>,
    pub gap: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Supplement {
    pub name: String,
    pub previous: String,
    pub event: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    pub name: String,
    pub from: String,
    pub to: String,
    #[serde(flatten)]
    pub setting: Setting,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "setting", content = "values", rename_all = "lowercase")]
pub enum Setting {
    Gain(f64, f64),
    Ceiling(()),
    Mute(bool, bool),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tracking {
    pub resumed: bool,
    pub title: String,
    pub note: String,
    pub fields: Vec<FieldValue>,
    pub values: Vec<(String, String)>,
    pub affected: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Gain,
    Ceiling,
    Mute,
    Left,
    Right,
    Channels,
    Map,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldValue {
    pub id: Field,
    pub name: String,
    pub value: String,
    pub mute: Option<bool>,
    pub unknown: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channels {
    pub title: String,
    pub rows: Vec<(String, String, String)>,
    pub levels: Vec<Option<[f64; 2]>>,
    pub trends: Vec<Option<Trend>>,
    pub order: Option<Order>,
    pub by_side: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    Up,
    Down,
    Same,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub before: [(usize, f64); 2],
    pub after: [(usize, f64); 2],
    pub same_sides: bool,
}
