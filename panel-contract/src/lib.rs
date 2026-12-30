//! Owned v1 messages for a single panel window. The backend supplies the
//! evidence and localized descriptions. The window owns presentation state.
mod cards;
mod history;
mod profiles;

pub use cards::*;
pub use history::*;
pub use profiles::*;
use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;

// Serde's default struct decoder also accepts positional arrays. The v1
// envelope and frames require JSON objects. Use the derived field decoder
// only after the input has been identified as a map, without buffering it.
macro_rules! object {
    ($ty:ident) => {
        impl Serialize for $ty {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                $ty::serialize(self, serializer)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct Object;
                impl<'de> serde::de::Visitor<'de> for Object {
                    type Value = $ty;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str(concat!(stringify!($ty), " object"))
                    }

                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        map: A,
                    ) -> Result<$ty, A::Error> {
                        $ty::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    }
                }
                deserializer.deserialize_map(Object)
            }
        }
    };
}
object!(Startup);
object!(Reply);
object!(Update);

macro_rules! handle {
    ($name:ident) => {
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

handle!(AppId);
handle!(IdentityId);
handle!(OpeningId);
handle!(ReceptionId);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Startup {
    pub appearance: String,
    /// Saved preference, including a possibly unavailable catalog.
    pub language: String,
    /// Effective language, fixed for this session.
    pub lang: String,
    pub languages: Vec<Language>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    pub editable: bool,
    pub version: String,
    pub license: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Language {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Zen,
    Studio,
    Gain,
    Ceiling,
    Links,
    Tracking,
    Connection,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Poll {
        v: u8,
    },
    Favorite {
        v: u8,
        app: AppId,
        value: bool,
    },
    Refresh {
        v: u8,
    },
    Demo {
        v: u8,
        action: Action,
    },
    Preferences {
        v: u8,
        appearance: String,
        language: String,
    },
    Restart {
        v: u8,
        warned: bool,
    },
    Quit {
        v: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Reply {
    pub v: u8,
    pub lang: String,
    pub demo: bool,
    pub ok: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    pub quit: bool,
    pub pending: bool,
    /// Explicit null means the previous frame remains in effect.
    #[serde(deserialize_with = "Option::deserialize")]
    pub update: Option<Update>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_lang: Option<String>,
}

impl Reply {
    /// Validate a complete line against the outstanding request and window.
    /// Only a successful preferences write reports the next launch language.
    pub fn valid_for(&self, request: &Request, lang: &str, demo: bool) -> bool {
        let preferences = matches!(request, Request::Preferences { .. });
        self.v == VERSION
            && !lang.is_empty()
            && self.lang == lang
            && self.demo == demo
            && self.ok == self.error.is_none()
            && match &self.next_lang {
                Some(next) => self.ok && preferences && !next.is_empty(),
                None => !self.ok || !preferences,
            }
            && (!preferences || self.update.is_none())
            && match request {
                Request::Quit { .. } => self.quit == self.ok,
                Request::Restart { .. } => !self.quit || self.ok,
                _ => !self.quit,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    MissingSocket,
    Offline,
    Discovering,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Update {
    pub status: Status,
    pub status_text: String,
    pub status_detail: String,
    pub warnings: String,
    pub startup_errors: String,
    pub history_failed: bool,
    // Only explicit null acknowledges a successful save.
    #[serde(deserialize_with = "Option::deserialize")]
    pub save_error: Option<String>,
    pub profile_diagnostic: Option<String>,
    pub profile_warning: bool,
    pub editable: bool,
    pub saves: u64,
    pub scanning: bool,
    pub can_add_studio: bool,
    pub scan_status: String,
    pub snapshot: Snapshot,
    pub recent: Vec<Event>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub freshness: Freshness,
    pub apps: Vec<Application>,
    pub history: Vec<HistoryEntry>,
    pub profiles: Vec<Profile>,
    pub unattributed: Option<Vec<Playback>>,
    pub unattributed_group: Group,
}
