//! Ordered facts from one connection. Only presentation snapshots can be skipped.
#![forbid(unsafe_code)]
use std::time::Instant;
#[path = "correction.rs"]
mod correction;
pub use correction::*;

pub const LIMIT: usize = 256;
const CODEX: &str = "local.codex.playback";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Epoch(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Serial(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamId {
    pub epoch: Epoch,
    pub serial: Serial,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    AppId(String),
    AppName(String),
    SharedNotification,
}
impl Key {
    pub fn parse(s: &str) -> Option<Self> {
        let (kind, value) = s.split_once(':')?;
        if value.is_empty() || value.contains('\0') {
            return None;
        }
        match kind {
            "application.id" => Some(Self::AppId(value.into())),
            "application.name" => Some(Self::AppName(value.into())),
            "media.role" if value == "Notification" => Some(Self::SharedNotification),
            _ => None,
        }
    }
    fn title(&self, name: Option<&str>) -> String {
        match self {
            Self::AppId(s) if s == CODEX => "Codex / ChatGPT".into(),
            Self::AppName(s) | Self::AppId(s) => name.unwrap_or(s).into(),
            Self::SharedNotification => String::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub app: Option<Key>,
    pub scope: Option<Key>,
    pub name: Option<String>,
    pub(crate) pid: Option<u32>,
    pub(crate) label: Option<String>,
    id: Option<String>,
    binary: Option<String>,
    role: Option<String>,
}
impl Identity {
    pub fn new(
        id: Option<&str>,
        name: Option<&str>,
        binary: Option<&str>,
        role: Option<&str>,
    ) -> Self {
        let nonempty = |v: &&str| !v.is_empty();
        let name = name.filter(nonempty);
        let raw = id
            .filter(nonempty)
            .map(|s| Key::AppId(s.into()))
            .or_else(|| name.map(|s| Key::AppName(s.into())));
        let app = if name == Some("Chromium")
            && matches!(binary, Some("ChatGPT" | "ChatGPT (deleted)"))
        {
            Some(Key::AppId(CODEX.into()))
        } else {
            raw.clone()
        };
        let scope = if role == Some("Notification") {
            Some(Key::SharedNotification)
        } else {
            raw
        };
        Self {
            app,
            pid: None,
            label: None,
            scope,
            name: name.map(str::to_owned),
            id: id.map(str::to_owned),
            binary: binary.map(str::to_owned),
            role: role.map(str::to_owned),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub gain: Option<f64>,
    pub mute: Option<bool>,
    pub map: Option<Vec<String>>,
    pub channels: Option<Vec<f64>>,
    pub invalid: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub raw: Option<std::sync::Arc<str>>,
    pub key: Key,
    pub title: String,
    pub levels: Levels,
}
#[derive(Default)]
pub struct History {
    pub known: Vec<Entry>,
    pub forgotten: Vec<Key>,
    pub incomplete: bool,
}
#[derive(Default, PartialEq)]
pub struct Scan {
    pub entries: Vec<Entry>,
    pub incomplete: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Connection {
    Discovering,
    Ready,
    Disconnected,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    Live(StreamId),
    Pending(StreamId),
    Saved,
    LastObserved,
}
#[derive(Debug)]
pub struct Row {
    pub target: Option<Target>,
    pub title: String,
    pub levels: Levels,
    pub origin: Origin,
    pub observed: Option<Instant>,
    pub shared: bool,
    pub anonymous: bool,
}
#[derive(Debug)]
pub struct View {
    pub evidence: Option<Evidence>,
    pub epoch: Epoch,
    pub revision: u64,
    pub connection: Connection,
    pub rows: Vec<Row>,
    pub gap: bool,
}
pub enum Event {
    Added(StreamId),
    Identified(StreamId, Identity),
    Props(StreamId, Levels),
    Removed(StreamId),
    Profiles(Scan),
    Ready,
    Lost,
    Gap,
}
struct Stream {
    id: StreamId,
    identity: Option<Identity>,
    levels: Levels,
    observed: Option<Instant>,
}
struct Known {
    version: u64,
    arrivals: u64,
    key: Key,
    title: String,
    last: Option<(Levels, Option<Instant>)>,
}
pub struct Model {
    pub(crate) evidence: Option<Evidence>,
    history_gap: bool,
    epoch: Epoch,
    revision: u64,
    connection: Connection,
    streams: Vec<Stream>,
    known: Vec<Known>,
    forgotten: Vec<Key>,
    saved: Scan,
    gap: bool,
    initial: usize,
}
impl Model {
    pub(crate) fn touch(&mut self) {
        self.revision += 1;
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn new(epoch: Epoch, history: History, saved: Scan) -> Self {
        let initial = history.known.len();
        let known = history
            .known
            .into_iter()
            .map(|e| Known {
                version: 0,
                arrivals: 0,
                key: e.key,
                title: e.title,
                last: Some((e.levels, None)),
            })
            .collect();
        Self {
            epoch,
            revision: 0,
            evidence: None,
            history_gap: history.incomplete,
            connection: Connection::Discovering,
            streams: vec![],
            known,
            forgotten: history.forgotten,
            saved,
            gap: history.incomplete,
            initial,
        }
    }
    fn remember(&mut self, key: Key, title: String, last: Option<(Levels, Instant)>) {
        if let Some(k) = self.known.iter_mut().find(|k| k.key == key) {
            if let Some((levels, now)) = last {
                k.title = title;
                k.last = Some((levels, Some(now)))
            }
        } else if self.known.len() < LIMIT {
            self.known.push(Known {
                version: 0,
                arrivals: 0,
                key,
                title,
                last: last.map(|(l, t)| (l, Some(t))),
            });
        } else {
            self.gap = true
        }
    }
    fn merge(&mut self) {
        for i in 0..self.saved.entries.len() {
            let e = &self.saved.entries[i];
            if !self.forgotten.contains(&e.key) {
                self.remember(e.key.clone(), e.key.title(None), None)
            }
        }
        if self.connection == Connection::Discovering {
            self.known[self.initial..].sort_by_key(|k| match &k.key {
                Key::AppId(s) if s == CODEX => 0,
                Key::AppName(s) if s == "Zen" => 1,
                Key::AppName(s) if s == "YouTube Music Desktop App" => 2,
                Key::AppName(s) if s == "Chromium" => 3,
                _ => 4,
            });
        }
    }
    pub fn step(&mut self, event: Event, now: Instant) {
        if self.connection == Connection::Disconnected {
            return;
        }
        if let Event::Identified(id, _) | Event::Props(id, _) | Event::Removed(id) = &event
            && !self.streams.iter().any(|s| s.id == *id)
        {
            return;
        }
        if let Some(e) = &mut self.evidence {
            e.playback(&event);
        }
        match event {
            Event::Added(id) => {
                if id.epoch != self.epoch {
                    return;
                }
                if self.streams.len() >= LIMIT || self.streams.iter().any(|s| s.id == id) {
                    self.gap = true
                } else {
                    self.streams.push(Stream {
                        id,
                        identity: None,
                        levels: Levels::default(),
                        observed: None,
                    })
                }
            }
            Event::Identified(id, identity) => {
                let Some(s) = self.streams.iter_mut().find(|s| s.id == id) else {
                    return;
                };
                if s.identity.as_ref() == Some(&identity) {
                    return;
                }
                if s.identity.is_some() {
                    self.gap |= s.observed.is_none()
                        || s.identity.as_ref().is_some_and(|i| i.app.is_none());
                    s.levels = Levels::default();
                    s.observed = None
                }
                for k in &mut self.known {
                    if matches!(&k.key,Key::AppName(n) if identity.name.as_ref()==Some(n)) {
                        k.arrivals += 1;
                    }
                }
                s.identity = Some(identity);
                self.observe(id);
                if let Some(s) = self.streams.iter().find(|s| s.id == id)
                    && let Some(e) = &mut self.evidence
                {
                    e.playback(&Event::Props(id, s.levels.clone()));
                }
            }
            Event::Props(id, levels) => {
                let Some(s) = self.streams.iter_mut().find(|s| s.id == id) else {
                    return;
                };
                if s.levels == levels {
                    return;
                }
                s.observed = levels.gain.map(|_| now);
                self.gap |= levels.invalid;
                s.levels = levels;
                self.observe(id);
            }
            Event::Removed(id) => {
                if let Some(i) = self.streams.iter().position(|s| s.id == id) {
                    let s = self.streams.remove(i);
                    self.gap |= s.observed.is_none() || s.identity.is_none_or(|i| i.app.is_none());
                } else {
                    return;
                }
            }
            Event::Ready => {
                self.merge();
                self.connection = Connection::Ready
            }
            Event::Profiles(scan) => {
                if scan == self.saved {
                    return;
                }
                for k in &mut self.known {
                    if self.saved.incomplete != scan.incomplete
                        || self
                            .saved
                            .entries
                            .iter()
                            .filter(|e| e.key == k.key)
                            .ne(scan.entries.iter().filter(|e| e.key == k.key))
                    {
                        k.version += 1;
                    }
                }
                self.saved = scan;
                if self.connection == Connection::Ready {
                    self.merge()
                }
            }
            Event::Lost => {
                self.gap |= self.streams.iter().any(|s| {
                    s.observed.is_none() || s.identity.as_ref().is_none_or(|i| i.app.is_none())
                });
                self.merge();
                self.connection = Connection::Disconnected;
                self.streams.clear()
            }
            Event::Gap => self.gap = true,
        }
        if self.gap
            && let Some(e) = &mut self.evidence
        {
            e.playback(&Event::Gap);
        }
        self.revision += 1;
    }
    pub(crate) fn graph_complete(&self) -> bool {
        !self.gap && self.connection == Connection::Ready
    }
    fn observe(&mut self, id: StreamId) {
        let Some(s) = self.streams.iter().find(|s| s.id == id) else {
            return;
        };
        let Some(identity) = &s.identity else { return };
        let Some(key) = &identity.app else { return };
        let title = key.title(identity.name.as_deref());
        let last = s.observed.map(|t| (s.levels.clone(), t));
        self.forgotten.retain(|f| f != key);
        self.remember(key.clone(), title, last);
    }
    pub(crate) fn reserve(&mut self, id: StreamId) -> bool {
        if let Some(i) = self
            .streams
            .iter()
            .position(|s| s.id == id && s.identity.is_none())
        {
            self.streams.remove(i);
            self.touch();
            return true;
        }
        false
    }
    pub fn unresolved(&self) -> bool {
        self.streams.iter().any(|s| s.identity.is_none())
    }
    pub fn view(&self) -> View {
        let mut rows = Vec::new();
        for known in &self.known {
            let start = rows.len();
            for s in &self.streams {
                if let Some(i) = &s.identity
                    && i.app.as_ref() == Some(&known.key)
                {
                    rows.push(s.row(i));
                }
            }
            if rows.len() != start {
                continue;
            }
            let shared = known.key == Key::SharedNotification;
            if !self.streams.iter().any(|s| {
                s.identity
                    .as_ref()
                    .is_some_and(|i| i.scope.as_ref() == Some(&known.key))
            }) {
                for e in self.saved.entries.iter().filter(|e| e.key == known.key) {
                    rows.push(Row {
                        title: known.title.clone(),
                        levels: e.levels.clone(),
                        origin: Origin::Saved,
                        target: self.target(known),
                        observed: None,
                        shared,
                        anonymous: shared,
                    });
                }
            }
            if rows.len() == start
                && let Some((levels, observed)) = &known.last
            {
                rows.push(Row {
                    title: known.title.clone(),
                    levels: levels.clone(),
                    origin: Origin::LastObserved,
                    target: None,
                    observed: *observed,
                    shared,
                    anonymous: shared,
                });
            }
        }
        for s in &self.streams {
            if let Some(i) = &s.identity
                && !self.known.iter().any(|k| Some(&k.key) == i.app.as_ref())
            {
                rows.push(s.row(i))
            }
        }
        View {
            epoch: self.epoch,
            evidence: self.evidence.clone(),
            revision: self.revision,
            connection: self.connection,
            rows,
            gap: self.gap || self.saved.incomplete,
        }
    }
}
impl Stream {
    fn row(&self, i: &Identity) -> Row {
        Row {
            title: i
                .app
                .as_ref()
                .map(|k| k.title(i.name.as_deref()))
                .unwrap_or_default(),
            levels: self.levels.clone(),
            target: None,
            origin: if self.levels.gain.is_some() {
                Origin::Live(self.id)
            } else {
                Origin::Pending(self.id)
            },
            observed: self.observed,
            shared: i.scope == Some(Key::SharedNotification),
            anonymous: i.app.is_none(),
        }
    }
}

#[cfg(test)]
#[path = "correction_tests.rs"]
mod correction_tests;
