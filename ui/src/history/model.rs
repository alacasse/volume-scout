//! Stable row identity and per-source navigation. A correction replaces
//! evidence even when the same event is still in the result set.
use super::links::LinkView;
use crate::{
    i18n::Lang,
    wire::{self, AppId, Note, OpeningId, ReceptionId, Record, Setting, Trend},
};
use std::{collections::HashMap, rc::Rc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Live(ReceptionId, OpeningId),
    Imported(usize),
}

pub(super) struct Row {
    pub key: Key,
    pub app: Option<AppId>,
    pub record: Record,
    pub caption: String,
    pub channel_title: Option<String>,
    pub links: Option<LinkView>,
    pub search: String,
}

impl Row {
    pub fn imported(entry: &wire::HistoryEntry) -> Rc<Self> {
        let record = &entry.record;
        Rc::new(Self {
            key: Key::Imported(entry.index),
            app: None,
            record: record.clone(),
            caption: record.change.clone(),
            channel_title: None,
            links: None,
            search: record.search.clone(),
        })
    }

    fn live(tr: Lang, key: Key, event: &wire::Event) -> Self {
        let record = &event.record;
        let mut terms = vec![record.search.clone()];
        let mut caption = record.change.clone();
        let mut channel_title = None;
        if let Some(item) = &record.comparison {
            let notes = item
                .notes
                .iter()
                .map(|n| match n {
                    Note::Fact(s) => s.clone(),
                    Note::Channels { channels } => channel_summary(tr, channels),
                })
                .collect::<Vec<_>>();
            let suffix = if notes.is_empty() {
                String::new()
            } else {
                format!("\n{}", notes.join(" · "))
            };
            caption = item.main.join(" · ") + &suffix;
            terms.push(caption.clone());
            // Keep former short captions searchable, without hiding tracking.
            if !record.filters[6] {
                if let (
                    [first, _],
                    [
                        _,
                        _,
                        wire::Pair {
                            setting: Setting::Mute(..),
                            ..
                        },
                    ],
                    Some(mute),
                ) = (item.main.as_slice(), item.pairs.as_slice(), &item.mute_text)
                {
                    terms.push(format!("{first} · {mute}{suffix}"));
                } else if let Some(ch) = &item.channels
                    && item.pairs.is_empty()
                    && ch.order.is_some()
                {
                    let levels = ch
                        .rows
                        .iter()
                        .map(|(name, _, v)| format!("{name} {v}"))
                        .collect::<Vec<_>>();
                    terms.push(format!("{}\n{}", ch.title, levels.join(" · ")));
                }
            }
            if record.filters == [false, false, false, false, true, false, false]
                && let Some(ch) = &item.channels
                && ch.order.is_none()
                && ch.trends.iter().all(Option::is_some)
            {
                let mut changes = ch
                    .rows
                    .iter()
                    .zip(&ch.trends)
                    .filter(|(_, t)| **t != Some(Trend::Same));
                if let Some(((name, _, _), trend)) = changes.next()
                    && changes.next().is_none()
                {
                    let title = if *trend == Some(Trend::Up) {
                        tr.fmt("{channel} · Level rose", &[("channel", name)])
                    } else {
                        tr.fmt("{channel} · Level fell", &[("channel", name)])
                    };
                    terms.push(title.clone());
                    channel_title = Some(title);
                }
            }
        }
        let links = record
            .links
            .as_ref()
            .map(|links| LinkView::new(tr, links, &record.time, &mut terms));
        Self {
            key,
            app: event.app,
            record: record.clone(),
            caption,
            channel_title,
            links,
            search: terms.join(" ").to_lowercase(),
        }
    }
}

pub(super) fn channel_summary(tr: Lang, rows: &[(String, String, String)]) -> String {
    let prioritize = rows.len() > 2 && rows.iter().any(|(_, a, b)| a != b);
    let mut result = rows
        .iter()
        .filter(|(_, a, b)| !prioritize || a != b)
        .take(2)
        .map(|(name, a, b)| {
            if b == "—" {
                tr.fmt("{name} {value} (before)", &[("name", name), ("value", a)])
            } else if a == b || a == "—" {
                format!("{name} {b}")
            } else {
                format!("{name} {a} → {b}")
            }
        })
        .collect::<Vec<_>>();
    if rows.len() > 2 {
        result.push("…".into());
    }
    result.join(" · ")
}

pub(super) fn reconcile(tr: Lang, old: &[Rc<Row>], events: &[wire::Event]) -> Vec<Rc<Row>> {
    let prior: HashMap<_, _> = old.iter().map(|row| (row.key, row)).collect();
    events
        .iter()
        .map(|event| {
            let key = Key::Live(event.received, event.opening);
            if let Some(row) = prior.get(&key)
                && row.app == event.app
                && row.record == event.record
            {
                return Rc::clone(row);
            }
            Rc::new(Row::live(tr, key, event))
        })
        .collect()
}

// Compare digits as text so an overflowing opening never falls back to substring search.
fn opening(query: &str) -> Option<&str> {
    let digits = query.trim().strip_prefix('#')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = digits.trim_start_matches('0');
    Some(if number.is_empty() { "0" } else { number })
}

#[derive(Default)]
pub(super) struct Page {
    pub app: Option<AppId>,
    pub query: String,
    pub category: usize,
    pub oldest_first: bool,
    pub selected: Option<Key>,
    pub offsets: [f64; 2],
}

#[derive(Default)]
pub(super) struct Results {
    pub total: usize,
    pub counts: [usize; 8],
    pub shown: Vec<Rc<Row>>,
    pub selected: Option<usize>,
    pub common: Option<String>,
}

impl Page {
    pub fn matching(&self, rows: &[Rc<Row>], refiltered: bool) -> Results {
        let mut result = Results::default();
        let query = self.query.trim().to_lowercase();
        let exact = opening(&query);
        for row in rows {
            if self.app.is_some() && self.app != row.app {
                continue;
            }
            result.total += 1;
            let matches = match (exact, row.key) {
                (Some(number), Key::Live(_, id)) => id.to_string() == number,
                _ => row.search.contains(&query),
            };
            if !matches {
                continue;
            }
            result.counts[0] += 1;
            for (count, flag) in result.counts[1..].iter_mut().zip(row.record.filters) {
                *count += usize::from(flag);
            }
            if self.category == 0 || row.record.filters[self.category - 1] {
                result.shown.push(row.clone());
            }
        }
        if self.oldest_first {
            result.shown.reverse();
        }
        let shown = &result.shown;
        result.selected = shown
            .iter()
            .position(|row| Some(row.key) == self.selected)
            .or_else(|| {
                // Only an explicit filter change can replace a still-retained
                // selection. Never pick a neighbour on withdrawal or expiry.
                let can_choose = self.selected.is_none()
                    || (refiltered && rows.iter().any(|row| Some(row.key) == self.selected));
                (can_choose && !shown.is_empty()).then_some(0)
            });
        if let Some(first) = shown.first()
            && let Key::Live(_, id) = first.key
            && first.app.is_some()
            && (self.app.is_some() || exact == Some(id.to_string().as_str()))
            && shown.iter().all(|r| {
                r.app == first.app
                    && matches!(r.key,Key::Live(_,other) if other==id)
                    && r.record.title == first.record.title
            })
        {
            result.common = Some(format!(
                "{} · {}",
                first.record.title, first.record.playback
            ));
        }
        result
    }
}
