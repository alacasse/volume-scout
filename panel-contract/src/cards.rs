//! Application cards and exact evidence for comparing current openings.
use crate::{AppId, IdentityId, OpeningId, Origin};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Application {
    pub id: AppId,
    pub label: String,
    pub favorite: bool,
    pub main: bool,
    pub app_summary: String,
    pub details: String,
    pub origin: Origin,
    pub members: Vec<Member>,
    pub open: Option<Vec<Playback>>,
    pub group: Group,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: IdentityId,
    pub label: String,
    pub criteria: Option<Criteria>,
    pub last: Option<Playback>,
    pub last_ceiling: Option<(OpeningId, f64)>,
    pub criteria_text: String,
    pub last_readings: String,
    pub saved_text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Criteria {
    pub app_id: Option<String>,
    pub name: Option<String>,
    pub binary: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playback {
    pub id: OpeningId,
    pub identity: Option<IdentityId>,
    pub gain: Option<f64>,
    pub ceiling: Option<f64>,
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
    pub positions: Option<Vec<String>>,
    pub connections: Option<Connections>,
    pub origin: Option<Origin>,
}

pub const FIELDS: usize = 8;

/// Sort index zero is opening order. Each index has ascending and descending orders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub opening_terms: Vec<String>,
    pub summary: String,
    pub differences: String,
    pub highlights: Vec<Highlight>,
    pub search: String,
    pub orders: Vec<[Vec<OpeningId>; 2]>,
    pub identical: Vec<Vec<OpeningId>>,
    pub titles: [String; crate::FIELDS],
    pub measurements: Vec<Measurement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty_text: Option<EmptyText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Highlight {
    pub id: OpeningId,
    pub facts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmptyText {
    pub main: String,
    pub all: String,
    pub search: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub id: OpeningId,
    pub cells: [String; crate::FIELDS],
    pub known: [bool; crate::FIELDS],
    pub complete: bool,
    pub facts: [Facts; crate::FIELDS],
    pub gain_text: String,
    pub ceiling_text: String,
    pub mute_text: String,
    pub channel_detail: String,
    pub link_count: Option<usize>,
    pub connection_summary: String,
    pub links: String,
    pub coverage_text: String,
    pub destinations: Vec<DestinationText>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DestinationText {
    pub title: String,
    pub links: String,
}

/// Compare only keys present on both sides. No key means no evidence.
pub type Facts = BTreeMap<String, Fact>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Fact {
    Bool(bool),
    Count(u64),
    Number(f64),
    Label(String),
    Sequence(Vec<FactItem>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FactItem {
    Level(f64),
    Node(String),
    Input(String, String),
    Wire(String, String, Option<String>, Option<String>, Option<u8>),
}

pub type GraphId = [u64; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Discovering,
    Ready,
    Partial,
    Lost,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Connections {
    pub coverage: Coverage,
    pub destinations: Vec<Destination>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Destination {
    pub node: Node,
    pub links: Vec<Link>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Playback,
    Sink,
    Intermediate,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: GraphId,
    pub kind: NodeKind,
    pub name: Option<String>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub id: GraphId,
    pub output: Port,
    pub input: Port,
    pub state: LinkState,
    pub state_text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    // Preserve v1 lexical state ordering for parallel occurrences.
    Active,
    Allocating,
    Error,
    Init,
    Negotiating,
    Paused,
    Unknown,
    Unlinked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Port {
    pub id: GraphId,
    pub node: GraphId,
    pub channel: Option<String>,
}
