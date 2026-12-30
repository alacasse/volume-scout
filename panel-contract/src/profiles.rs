//! Visible profiles and lookup criteria. A shared key does not identify a sender.
use crate::IdentityId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Unknown,
    Current,
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub title: String,
    pub keys: Vec<String>,
    pub multiple: bool,
    pub initial_query: String,
    pub reason: String,
    pub exact_reasons: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    AppId,
    AppName,
    SharedNotification,
    MediaName,
    MediaRole,
    NodeName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileScope {
    Dedicated,
    Shared,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub key: String,
    pub kind: ProfileKind,
    pub value: String,
    pub scope: Option<ProfileScope>,
    pub identity: Option<IdentityId>,
    pub gain: Option<f64>,
    pub mute: Option<bool>,
    pub channels: Option<Vec<f64>>,
    pub name: String,
    pub why: String,
    pub source: String,
    pub shared: bool,
    pub linked: bool,
    pub values: [String; 3],
    pub search: String,
}
