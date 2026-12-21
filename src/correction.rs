//! Immutable click identity and evidence retained independently of UI delivery.
use super::*;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub key: Key,
    pub live: Option<(StreamId, Identity)>,
    identity_revision: u64,
    consent: Option<Instant>,
    pub(crate) before: Levels,
    epoch: Epoch,
    version: u64,
    arrivals: u64,
    raw: std::sync::Arc<str>,
}

impl Levels {
    pub(crate) fn restorable(&self) -> bool {
        self.valid_values()
            && self.map.as_ref().is_none_or(|m| m == &["FL", "FR"])
            && self.channels.as_ref().is_none_or(|v| v.len() == 2)
    }
    fn valid_values(&self) -> bool {
        let valid = |x: f64| x >= 0. && (x as f32).is_finite() && (x == 0. || x as f32 != 0.);
        !self.invalid
            && self.gain.is_some_and(valid)
            && self.channels.iter().flatten().copied().all(valid)
    }
    pub(crate) fn complete(&self) -> bool {
        self.valid_values()
            && self.mute.is_some()
            && matches!((&self.map,&self.channels),(Some(m),Some(c)) if !m.is_empty() && m.len()==c.len())
    }
    pub(crate) fn restored_by(&self, actual: &Self) -> bool {
        self.restorable()
            && actual.complete()
            && actual.restorable()
            && self.mute.is_none_or(|v| actual.mute == Some(v))
            && self.gain.map(|v| v as f32) == actual.gain.map(|v| v as f32)
            && self.channels.as_ref().is_none_or(|c| {
                c.iter()
                    .zip(actual.channels.iter().flatten())
                    .all(|(a, b)| *a as f32 == *b as f32)
            })
    }
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.complete()
            && other.complete()
            && self.map == other.map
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
    fn unique(&self, key: &Key) -> Option<&Entry> {
        let mut rows = self.entries.iter().filter(|e| &e.key == key);
        let e = rows.next()?;
        (!self.incomplete && rows.next().is_none() && !e.levels.invalid).then_some(e)
    }
}
impl Target {
    pub fn confirm(mut self, opened: Instant) -> Self {
        self.consent = Some(opened);
        self
    }
    pub(crate) fn disk(&self, scan: &Scan) -> bool {
        scan.unique(&self.key)
            .is_some_and(|e| e.raw.as_ref() == Some(&self.raw) && e.levels == self.before)
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            name: "fixture".into(),
            key: Key::AppName("fixture".into()),
            live: None,
            identity_revision: 0,
            consent: None,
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
        let name = match &k.key {
            Key::AppName(n) => n.as_str(),
            Key::AppId(id) if id == CODEX => "Codex / ChatGPT",
            _ => return None,
        };
        if !self.graph_complete()
            || name.trim().is_empty()
            || name.contains(['\\', '='])
            || name.chars().any(char::is_control)
            || self.streams.iter().any(|s| {
                s.identity
                    .as_ref()
                    .is_none_or(|i| i.scope.is_none() || i.collides(&k.key))
            })
        {
            return None;
        }
        let e = self.saved.unique(&k.key)?;
        if !e.levels.restorable() || e.levels.gain? as f32 == 1. {
            return None;
        }
        Some(Target {
            name: name.into(),
            key: k.key.clone(),
            live: None,
            consent: None,
            identity_revision: 0,
            epoch: self.epoch,
            version: k.version,
            arrivals: k.arrivals,
            before: e.levels.clone(),
            raw: e.raw.clone()?,
        })
    }
    pub(super) fn live_target(&self, s: &Stream) -> Option<Target> {
        if !self.graph_complete() || !s.levels.complete() || s.levels.gain? as f32 == 1. {
            return None;
        }
        let i = s.identity.as_ref()?;
        Some(Target {
            name: i.app.as_ref()?.title(i.name.as_deref()),
            key: i.scope.clone()?,
            live: Some((s.id, i.clone())),
            epoch: self.epoch,
            identity_revision: s.identity_revision,
            version: s.revision,
            arrivals: 0,
            raw: "".into(),
            consent: None,
            before: s.levels.clone(),
        })
    }
    pub(crate) fn still_bound(&self, t: &Target) -> bool {
        t.live.as_ref().is_some_and(|(id, i)| {
            self.streams.iter().any(|s| {
                s.id == *id
                    && s.identity_revision == t.identity_revision
                    && s.identity.as_ref() == Some(i)
            })
        })
    }
    pub(crate) fn current(&self, t: &Target) -> bool {
        if let Some((id, _)) = &t.live {
            if t.key == Key::SharedNotification
                && !t
                    .consent
                    .and_then(|opened| Instant::now().checked_duration_since(opened))
                    .is_some_and(|age| age < Duration::from_secs(30))
            {
                return false;
            }
            return self
                .streams
                .iter()
                .find(|s| s.id == *id)
                .and_then(|s| self.live_target(s))
                .is_some_and(|mut fresh| {
                    fresh.consent = t.consent;
                    &fresh == t
                });
        }
        self.known
            .iter()
            .any(|k| k.key == t.key && self.target(k).as_ref() == Some(t))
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
    pub key: Key,
    pub live: bool,
    pub(super) app: Key,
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
            key: t.key.clone(),
            live: t.live.is_some(),
            app: t
                .live
                .as_ref()
                .and_then(|(_, i)| i.app.clone())
                .unwrap_or_else(|| t.key.clone()),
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
        if !self.live {
            self.retired = !self.cleanup_failed;
        }
        if self.retired {
            self.cleaned_at.get_or_insert(now);
        }
        self.outcome = Some(if self.read.is_some() {
            Outcome::ReadBack
        } else if self.sent.is_some() {
            Outcome::Unconfirmed
        } else {
            Outcome::NotSent
        });
        self.outcome
    }
    pub(crate) fn ready_for_scan(&self) -> bool {
        self.outcome == Some(Outcome::ReadBack) && self.cleaned_at.is_some()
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
        if let Some(e) = scan.unique(&self.key) {
            self.saved = Some(e.levels.clone());
        }
    }
    pub(super) fn playback(&mut self, event: &Event, now: Instant) {
        let Some(sent) = self.sent else { return };
        if self.live && !self.retired {
            match event {
                Event::Removed(id) if *id == sent && !self.missed => {
                    self.retired = true;
                    self.cleaned_at = Some(now);
                    return;
                }
                Event::Identified(id, i)
                    if *id == sent
                        && (i.scope.as_ref() != Some(&self.key)
                            || i.app.as_ref() != Some(&self.app)) =>
                {
                    self.missed = true
                }
                _ => {}
            }
        }
        if self.closed || self.missed {
            return;
        }
        match event {
            Event::Identified(id, i) if id.epoch == sent.epoch && *id != sent => {
                let compatible = i.scope.as_ref() == Some(&self.key);
                if compatible {
                    if !self.retired
                        || self.read.is_none()
                        || self.candidate.is_some_and(|s| s != *id)
                    {
                        self.missed = true;
                    } else {
                        self.candidate = Some(*id);
                    }
                } else if self.candidate == Some(*id) || i.collides(&self.key) {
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
