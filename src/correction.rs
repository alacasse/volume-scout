//! Immutable click identity and evidence retained independently of UI delivery.
use super::*;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub(crate) before: Levels,
    epoch: Epoch,
    version: u64,
    arrivals: u64,
    raw: std::sync::Arc<str>,
}

impl Levels {
    pub(crate) fn complete(&self) -> bool {
        let valid = |x: f64| x >= 0. && (x as f32).is_finite() && (x == 0. || x as f32 != 0.);
        !self.invalid
            && self.gain.is_some_and(valid)
            && self.mute.is_some()
            && self.map.as_ref().is_some_and(|m| m == &["FL", "FR"])
            && self
                .channels
                .as_ref()
                .is_some_and(|v| v.len() == 2 && v.iter().copied().all(valid))
    }
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.complete()
            && other.complete()
            && self.mute == other.mute
            && self.gain.map(|v| v as f32) == other.gain.map(|v| v as f32)
            && self
                .channels
                .iter()
                .flatten()
                .zip(other.channels.iter().flatten())
                .all(|(a, b)| *a as f32 == *b as f32)
    }
}
impl Scan {
    fn unique(&self, name: &str) -> Option<&Entry> {
        let mut rows = self
            .entries
            .iter()
            .filter(|e| matches!(&e.key,Key::AppName(n) if n==name));
        let e = rows.next()?;
        (!self.incomplete && rows.next().is_none() && e.levels.complete()).then_some(e)
    }
}
impl Target {
    pub(crate) fn disk(&self, scan: &Scan) -> bool {
        scan.unique(&self.name)
            .is_some_and(|e| e.raw.as_ref() == Some(&self.raw) && e.levels == self.before)
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            name: "fixture".into(),
            before: Levels::default(),
            epoch: Epoch(1),
            version: 1,
            arrivals: 0,
            raw: "".into(),
        }
    }
}
impl Model {
    pub(super) fn target(&self, k: &Known) -> Option<Target> {
        let Key::AppName(name) = &k.key else {
            return None;
        };
        if self.connection != Connection::Ready
            || self.gap
            || name.trim().is_empty()
            || name.contains(['\\', '='])
            || name.chars().any(char::is_control)
            || self.streams.iter().any(|s| {
                s.identity
                    .as_ref()
                    .is_none_or(|i| i.scope.is_none() || i.name.as_ref() == Some(name))
            })
        {
            return None;
        }
        let e = self.saved.unique(name)?;
        if e.levels.gain? as f32 == 1. {
            return None;
        }
        Some(Target {
            name: name.clone(),
            epoch: self.epoch,
            version: k.version,
            arrivals: k.arrivals,
            before: e.levels.clone(),
            raw: e.raw.clone()?,
        })
    }
    pub(crate) fn current(&self, t: &Target) -> bool {
        self.known.iter().any(|k| {
            matches!(&k.key,Key::AppName(n) if n==&t.name) && self.target(k).as_ref() == Some(t)
        })
    }
    pub(crate) fn reconnect(&mut self, epoch: Epoch, saved: Scan) {
        self.connection = Connection::Discovering;
        self.epoch = epoch;
        self.initial = self.known.len();
        self.gap = self.history_gap;
        self.saved = saved;
        self.revision += 1;
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Veto {
    Clear(Instant),
    Active,
    Unknown,
}
impl Veto {
    pub(crate) fn allows(self, now: Instant) -> bool {
        matches!(self,Self::Clear(t) if now.checked_duration_since(t).is_some_and(|age|age<Duration::from_millis(250)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    NotSent,
    Unconfirmed,
    ReadBack,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub request: u64,
    pub name: String,
    pub sent: Option<StreamId>,
    pub outcome: Option<Outcome>,
    pub read: Option<Levels>,
    pub saved: Option<Levels>,
    pub late: bool,
    pub next: Option<(StreamId, Levels)>,
    pub missed: bool,
    pub changed: bool,
    pub expected: Levels,
    pub vetoed: bool,
    pub cleanup_failed: bool,
    candidate: Option<StreamId>,
    closed: bool,
    retired: bool,
    start: Instant,
    cleaned_at: Option<Instant>,
}
impl Evidence {
    pub(crate) fn new(request: u64, t: &Target, now: Instant) -> Self {
        Self {
            request,
            name: t.name.clone(),
            sent: None,
            outcome: None,
            read: None,
            saved: None,
            late: false,
            next: None,
            missed: false,
            changed: false,
            expected: Levels {
                gain: Some(1.),
                ..t.before.clone()
            },
            vetoed: false,
            cleanup_failed: false,
            candidate: None,
            closed: false,
            retired: false,
            start: now,
            cleaned_at: None,
        }
    }
    pub(crate) fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.start) >= Duration::from_secs(20)
    }
    pub(crate) fn accept(&mut self, id: StreamId, value: Levels, now: Instant) -> bool {
        if self.expired(now)
            || self.sent != Some(id)
            || self.read.is_some()
            || self.outcome.is_some()
            || !value.complete()
        {
            return false;
        }
        self.read = Some(value);
        true
    }
    pub(crate) fn retired(&mut self) {
        self.retired = true;
    }
    pub(crate) fn finish(&mut self, now: Instant) -> Option<Outcome> {
        if self.outcome.is_some() {
            return None;
        }
        self.retired = !self.cleanup_failed;
        self.cleaned_at = self.retired.then_some(now);
        self.outcome = Some(if self.read.is_some() {
            Outcome::ReadBack
        } else if self.sent.is_some() {
            Outcome::Unconfirmed
        } else {
            Outcome::NotSent
        });
        self.outcome
    }
    pub(crate) fn scan(&mut self, scan: &Scan, now: Instant) {
        if self.outcome != Some(Outcome::ReadBack) {
            return;
        }
        if self
            .saved
            .as_ref()
            .is_some_and(|l| self.expected.matches(l))
        {
            return;
        }
        let Some(elapsed) = self.cleaned_at.and_then(|t| now.checked_duration_since(t)) else {
            return;
        };
        self.late |= elapsed >= Duration::from_secs(5);
        if let Some(e) = scan.unique(&self.name) {
            self.saved = Some(e.levels.clone());
        }
    }
    pub(super) fn playback(&mut self, event: &Event) {
        let Some(sent) = self.sent else { return };
        if self.closed || self.missed {
            return;
        }
        match event {
            Event::Identified(id, i) if id.epoch == sent.epoch && *id != sent => {
                let compatible = matches!(&i.scope,Some(Key::AppName(n)) if n==&self.name);
                if compatible {
                    if !self.retired
                        || self.read.is_none()
                        || self.candidate.is_some_and(|s| s != *id)
                    {
                        self.missed = true;
                    } else {
                        self.candidate = Some(*id);
                    }
                } else if self.candidate == Some(*id) || i.name.as_ref() == Some(&self.name) {
                    self.missed = true;
                }
            }
            Event::Props(id, l) if Some(*id) == self.candidate && l.complete() => {
                self.changed |= !self.expected.matches(l)
                    || self
                        .next
                        .as_ref()
                        .is_some_and(|(_, first)| !first.matches(l));
                self.next = Some((*id, l.clone()));
            }
            Event::Removed(id) if Some(*id) == self.candidate => {
                self.closed = true;
                self.missed = self.next.is_none();
            }
            Event::Gap | Event::Lost => self.missed = true,
            _ => {}
        }
    }
}
