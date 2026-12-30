//! Two independent sources. A title or key in the import is never evidence
//! about an application, an opening or the origin of a change.
mod channels;
mod comparison;
use crate::{
    i18n::{Lang, PortLabel, PortLabels},
    projection::{graph_id, state_id},
    recent::{Entry, Marker, PathKey, Settings, path_key},
};
use comparison::Evidence;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::UNIX_EPOCH};
#[cfg(test)]
use volume_scout_core::{ApplicationId, PlaybackId};
use volume_scout_core::{HistoryEntry, HistoryKey};
use volume_scout_observer::{Comparison, FieldChange, GraphId, Levels, Port};

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Change(u64, PlaybackId), // a single reception can affect many openings
    Import(usize),           // immutable file order, loaded once at startup
}

#[cfg(test)]
impl Key {
    fn of(entry: &Entry) -> Self {
        Self::Change(entry.received, entry.opening)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Fields {
    gain: bool,
    ceiling: bool,
    path: bool,
    settings: Settings,
    // A late technical identification can retract a recovery, turn a
    // delta into a safe observation, and update the following rows.
    resumed_at: Option<u64>,
}

impl Fields {
    fn of(entry: &Entry) -> Self {
        Self {
            settings: entry.settings,
            gain: entry.gain.is_some(),
            ceiling: entry.ceiling.is_some(),
            path: entry.path.is_some() || entry.marker.is_some(),
            resumed_at: entry.resumed_at,
        }
    }

    fn matches(self, filter: u32) -> bool {
        match filter {
            1 => self.gain,
            2 => self.ceiling,
            3 => self.path,
            4 => self.settings.mute,
            5 => self.settings.channels,
            6 => self.settings.map,
            7 => self.settings.tracking,
            _ => true,
        }
    }
}

#[derive(serde::Serialize)]
struct Imported {
    key: String,
    gain: String,
    mute: &'static str,
}

struct Record {
    imported: Option<Imported>,
    #[cfg(test)]
    key: Key,
    fields: Fields,
    #[cfg(test)]
    app: Option<ApplicationId>,
    cells: [String; 4],
    details: String,
    evidence: Option<Evidence>,
    links: Option<Links>,
    search: String,
}

#[derive(serde::Serialize)]
struct Links {
    kind: &'static str,
    event: u64,
    date: String,
    interrupted_at: Option<u64>,
    resumed_at: Option<u64>,
    before_count: Option<usize>,
    after_count: Option<usize>,
    destinations: Vec<LinkDestination>,
}

#[derive(serde::Serialize)]
struct LinkDestination {
    id: [u64; 3],
    before: Option<String>,
    after: Option<String>,
    occurrences: Vec<Occurrence>,
}

#[derive(serde::Serialize)]
struct Occurrence {
    kind: &'static str,
    before: Option<LinkSide>,
    after: Option<LinkSide>,
    summary: String,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
struct LinkSide {
    output: LinkPort,
    input: LinkPort,
    state: &'static str,
    state_text: &'static str,
}

// Keep the complete endpoint in the cache key even when a correction
// leaves its local number and channel unchanged. The UI only shows text.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
struct LinkPort {
    id: [u64; 3],
    node: [u64; 3],
    #[serde(flatten)]
    text: PortLabel,
}

impl LinkPort {
    fn new(lang: Lang, ports: &mut PortLabels, port: &Port) -> Self {
        Self {
            id: graph_id(port.id),
            node: graph_id(port.node),
            text: ports.get(lang, port),
        }
    }
}

impl LinkSide {
    fn channels(&self) -> String {
        let (output, input) = (&self.output.text, &self.input.text);
        match (&output.channel, &input.channel) {
            (Some(a), Some(b)) if a == b => a.clone(),
            (a, b) => format!(
                "{} → {}",
                a.as_ref().unwrap_or(&output.label),
                b.as_ref().unwrap_or(&input.label)
            ),
        }
    }
}

impl Occurrence {
    fn new(lang: Lang, before: Option<LinkSide>, after: Option<LinkSide>, observed: bool) -> Self {
        let (kind, message, side) = match (&before, &after) {
            (None, Some(b)) if observed => ("observed", lang.tr("{channel} observed · {state}"), b),
            (None, Some(b)) => ("added", lang.tr("{channel} added · {state}"), b),
            (Some(a), None) => ("removed", lang.tr("{channel} removed · {state}"), a),
            (Some(_), Some(b)) => ("kept", lang.tr("{channel} kept · {state}"), b),
            _ => unreachable!(),
        };
        let mut channel = side.channels();
        let mut state = side.state_text.to_owned();
        if let (Some(a), Some(b)) = (&before, &after) {
            if a.output.text.channel != b.output.text.channel
                || a.input.text.channel != b.input.text.channel
            {
                channel = format!("{} → {channel}", a.channels());
            }
            if a.state != b.state {
                state = format!("{} → {state}", a.state_text);
            }
        }
        let summary = lang.format(message, &[("channel", channel), ("state", state)]);
        Self {
            kind,
            before,
            after,
            summary,
        }
    }
}

#[derive(Default)]
struct DestinationPair {
    labels: [Option<String>; 2],
    paths: BTreeMap<PathKey, BTreeMap<LinkSide, [usize; 2]>>,
}

impl DestinationPair {
    fn project(self, lang: Lang, id: GraphId, observed: bool) -> LinkDestination {
        let mut occurrences = Vec::new();
        for variants in self.paths.into_values() {
            // Match identical observations first within a single endpoint key.
            // A permutation of parallel links must not suggest state changes.
            let mut previous = Vec::new();
            let mut current = Vec::new();
            for (side, [old, new]) in variants {
                let shared = old.min(new);
                for _ in 0..shared {
                    occurrences.push(Occurrence::new(
                        lang,
                        Some(side.clone()),
                        Some(side.clone()),
                        false,
                    ));
                }
                previous.extend(std::iter::repeat_n(side.clone(), old - shared));
                current.extend(std::iter::repeat_n(side, new - shared));
            }
            let count = previous.len().max(current.len());
            let mut previous = previous.into_iter();
            let mut current = current.into_iter();
            for _ in 0..count {
                occurrences.push(Occurrence::new(
                    lang,
                    previous.next(),
                    current.next(),
                    observed,
                ));
            }
        }
        // Present what changed first, retaining every parallel occurrence.
        occurrences.sort_by_key(|item| match item.kind {
            "added" => 0,
            "removed" => 1,
            _ => 2,
        });
        let [before, after] = self.labels;
        LinkDestination {
            id: graph_id(id),
            before,
            after,
            occurrences,
        }
    }
}

impl Links {
    fn new(lang: Lang, e: &Entry, date: Option<&glib::DateTime>) -> Option<Self> {
        let (kind, views) = match (&e.path, &e.marker) {
            (Some((a, b)), _) => ("change", [Some(a), Some(b)]),
            (_, Some(Marker::Resumed(b))) => ("resumed", [None, Some(b)]),
            (_, Some(Marker::Interrupted)) => ("interrupted", [None, None]),
            _ => return None,
        };
        let mut pairs = BTreeMap::<_, DestinationPair>::new();
        let mut ports = PortLabels::default();
        let mut counts = [None, None];
        for (index, view) in views.into_iter().enumerate() {
            let Some(view) = view else { continue };
            let mut count = 0;
            for destination in &view.destinations {
                let pair = pairs.entry(destination.node.id).or_default();
                pair.labels[index] = Some(lang.destination(destination));
                count += destination.links.len();
                for link in &destination.links {
                    let side = LinkSide {
                        output: LinkPort::new(lang, &mut ports, &link.output),
                        input: LinkPort::new(lang, &mut ports, &link.input),
                        state: state_id(link.state),
                        state_text: lang.link_state(link.state),
                    };
                    let variants = pair.paths.entry(path_key(link)).or_default();
                    variants.entry(side).or_default()[index] += 1;
                }
            }
            counts[index] = Some(count);
        }
        let [before_count, after_count] = counts;
        Some(Self {
            kind,
            event: e.received,
            date: event_date(lang, date),
            interrupted_at: e.interrupted_at,
            resumed_at: e.resumed_at,
            before_count,
            after_count,
            destinations: pairs
                .into_iter()
                .map(|(id, pair)| pair.project(lang, id, kind == "resumed"))
                .collect(),
        })
    }
}

fn event_date(lang: Lang, date: Option<&glib::DateTime>) -> String {
    date.map_or_else(
        || lang.ctx("date", "Unknown").to_owned(),
        |date| lang.date(date),
    )
}

fn level(lang: Lang, value: f64) -> String {
    format!("{}×", lang.level(Some(value)))
}

fn exact(lang: Lang, value: f64) -> String {
    format!("{}×", lang.decimal(&value.to_string()))
}

fn reading(lang: Lang, name: &str, value: &str) -> String {
    lang.format(
        lang.tr("{name} {value}"),
        &[("name", name.into()), ("value", value.into())],
    )
}

fn delta(lang: Lang, name: &str, from: &str, to: &str) -> String {
    lang.format(
        lang.tr("{name} {from} → {to}"),
        &[
            ("name", name.into()),
            ("from", from.into()),
            ("to", to.into()),
        ],
    )
}

fn mute(lang: Lang, value: Option<bool>) -> &'static str {
    match value {
        Some(true) => lang.ctx("state", "Muted"),
        Some(false) => lang.ctx("state", "Unmuted"),
        None => lang.tr("Mute unknown"),
    }
}

#[derive(serde::Serialize)]
struct Receipt {
    previous: u64,
    event: u64,
    connection: u64,
    date: String,
    supplemental: Vec<Supplement>,
}

#[derive(Debug, PartialEq, serde::Serialize)]
struct Supplement {
    name: &'static str,
    previous: String,
    event: Option<String>,
}

impl Receipt {
    fn new(lang: Lang, c: &Comparison, date: Option<&glib::DateTime>) -> Self {
        // Follow the panel language even when the process locale differs.
        let date = event_date(lang, date);
        Self {
            previous: c.before.as_ref().expect("retained comparison").received,
            event: c.after.received,
            connection: c.after.epoch.0,
            date,
            supplemental: Vec::new(),
        }
    }

    fn gap(&self) -> bool {
        self.event.saturating_sub(self.previous) > 1
    }

    fn add<T: PartialEq + ?Sized>(
        &mut self,
        name: &'static str,
        a: Option<&T>,
        b: Option<&T>,
        unknown: &'static str,
        render: impl Fn(&T) -> String,
    ) {
        if a.is_some() || b.is_some() {
            self.supplemental.push(Supplement {
                name,
                previous: a.map_or_else(|| unknown.to_owned(), &render),
                event: (a != b).then(|| b.map_or_else(|| unknown.to_owned(), render)),
            });
        }
    }

    // Retention can remove a setting from the table without removing the
    // comparison. Keep those values accessible but out of the search index.
    fn complete(
        &mut self,
        lang: Lang,
        c: &Comparison,
        fields: Fields,
        reversal: bool,
        recovered_sides: bool,
    ) {
        let a = &c.before.as_ref().expect("retained comparison").levels;
        let b = &c.after.levels;
        let number = |n: &f64| exact(lang, *n);
        let vector = |v: &[f64]| v.iter().map(number).collect::<Vec<_>>().join(" · ");
        let flag = |v: &bool| {
            if *v {
                lang.ctx("mute", "On")
            } else {
                lang.ctx("mute", "Off")
            }
            .to_owned()
        };
        let unknown = lang.ctx("level", "Unknown");
        let settings = fields.settings;
        let channel_event = settings.channels || settings.map;
        let translated = |levels: &Levels| {
            levels
                .map
                .as_deref()
                .and_then(crate::model::stereo_reversed)
                .is_some()
        };
        if reversal
            || (c.map == FieldChange::Changed && !channel_event)
            || (c.map != FieldChange::Changed && (translated(a) || translated(b)))
        {
            self.add(
                lang.tr("Position codes in received order"),
                a.map.as_deref(),
                b.map.as_deref(),
                lang.ctx("channels", "Unknown"),
                |map| map.join(" · ").replace(char::is_control, " "),
            );
        }
        if !fields.gain && c.gain == FieldChange::Changed {
            self.add(
                lang.tr("Gain"),
                a.gain.as_ref(),
                b.gain.as_ref(),
                unknown,
                number,
            );
        }
        if !fields.ceiling && c.ceiling == FieldChange::Changed {
            self.add(
                lang.tr("Ceiling"),
                a.ceiling.as_ref(),
                b.ceiling.as_ref(),
                unknown,
                number,
            );
        }
        if !settings.mute && c.mute == FieldChange::Changed {
            self.add(
                lang.tr("Mute"),
                a.mute.as_ref(),
                b.mute.as_ref(),
                lang.ctx("mute", "Unknown"),
                flag,
            );
        }
        if recovered_sides || (!channel_event && c.channels == FieldChange::Changed) {
            self.add(
                if recovered_sides {
                    lang.tr("Unchanged levels in received order")
                } else {
                    lang.tr("Channels")
                },
                a.channels.as_deref(),
                b.channels.as_deref(),
                lang.ctx("channels", "Unknown"),
                vector,
            );
        }
        self.add(
            lang.tr("Floor"),
            a.floor.as_ref(),
            b.floor.as_ref(),
            unknown,
            number,
        );
        self.add(
            lang.tr("Volume lock"),
            a.locked.as_ref(),
            b.locked.as_ref(),
            unknown,
            |v| {
                if *v {
                    lang.ctx("lock", "On")
                } else {
                    lang.ctx("lock", "Off")
                }
                .to_owned()
            },
        );
        self.add(
            lang.tr("Software mute"),
            a.soft_mute.as_ref(),
            b.soft_mute.as_ref(),
            lang.ctx("mute", "Unknown"),
            flag,
        );
        self.add(
            lang.tr("Software channels"),
            a.soft_channels.as_deref(),
            b.soft_channels.as_deref(),
            lang.ctx("channels", "Unknown"),
            vector,
        );
    }
}

fn settings_details(lang: Lang, c: &Comparison, fields: Settings, details: &mut String) -> String {
    let before = c
        .before
        .as_ref()
        .expect("a retained comparison has two readings");
    let after = &c.after;
    let sound = lang.tr("Mute");
    let channels = lang.tr("Channels");
    if fields.mute {
        let state = |v| {
            if v == Some(true) {
                lang.tr("on")
            } else {
                lang.tr("off")
            }
        };
        details.push('\n');
        details.push_str(&lang.format(
            lang.tr("Mute   {from} → {to}"),
            &[
                ("from", state(before.levels.mute).into()),
                ("to", state(after.levels.mute).into()),
            ],
        ));
    }
    for (active, change) in [
        (fields.channels, lang.tr("Channels · Changed")),
        (fields.map, lang.tr("Positions · Changed")),
    ] {
        if active {
            details.push('\n');
            details.push_str(change);
        }
    }
    if fields.tracking {
        let names = [
            (lang.tr("Gain"), c.gain),
            (lang.tr("Ceiling"), c.ceiling),
            (sound, c.mute),
            (channels, c.channels),
            (lang.tr("Positions"), c.map),
        ];
        for (state, description) in [
            (FieldChange::Interrupted, lang.tr("Setting unavailable")),
            (FieldChange::Resumed, lang.tr("New reference")),
        ] {
            let affected = names
                .iter()
                .filter_map(|(name, change)| (*change == state).then_some(*name))
                .collect::<Vec<_>>();
            if !affected.is_empty() {
                details.push_str(&format!("\n{description} · {}", affected.join(", ")));
            }
        }
    }
    details.push('\n');
    details.push_str(&lang.format(
        lang.tr("Before {before} · After {after} · Epoch {epoch}"),
        &[
            ("before", before.received.to_string()),
            ("after", after.received.to_string()),
            ("epoch", after.epoch.0.to_string()),
        ],
    ));
    details.push_str(lang.tr("\nOrigin unknown"));
    format!("{details} {}", mute(lang, after.levels.mute))
}

impl Record {
    fn order_by_rank(&self) -> Option<bool> {
        let channels = self.evidence.as_ref()?.channels.as_ref()?;
        Some(channels.order.as_ref()?.same_ranks())
    }

    #[cfg(test)]
    fn in_scope(&self, app: Option<ApplicationId>) -> bool {
        app.is_none() || self.app == app
    }

    fn live(lang: Lang, e: &Entry) -> Self {
        let date =
            e.at.duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|d| glib::DateTime::from_unix_local(d.as_secs() as i64).ok());
        let format = |fmt| {
            date.as_ref()
                .and_then(|d| d.format(fmt).ok())
                .map_or_else(|| "—".into(), |s| s.to_string())
        };
        let id = lang.format(
            lang.tr("Playback #{opening}"),
            &[("opening", e.opening.0.to_string())],
        );
        let title = e.label.replace('\0', "�");
        let mut changes = Vec::new();
        let mut evidence = None;
        let links = Links::new(lang, e, date.as_ref());
        let timestamp = format("%Y-%m-%d  %H:%M:%S");
        let reference = lang.format(
            lang.tr("{playback}  ·  Reception {number}"),
            &[("playback", id.clone()), ("number", e.received.to_string())],
        );
        let mut details = if e.path.is_some() || e.marker.is_some() {
            format!("{title}  ·  {reference}  ·  {timestamp}")
        } else {
            format!("{reference}  ·  {title}")
        };
        for (name, delta) in [
            (lang.tr("Gain"), e.gain),
            (lang.tr("Mixing ceiling"), e.ceiling),
        ] {
            let Some((from, to)) = delta else { continue };
            details.push('\n');
            details.push_str(&lang.format(
                lang.tr("{name}   {from} → {to}"),
                &[
                    ("name", name.into()),
                    ("from", exact(lang, from)),
                    ("to", exact(lang, to)),
                ],
            ));
        }
        let mut summary = None;
        if let Some((before, after)) = &e.path {
            let (caption, description) = lang.history_links(before, after);
            if let Some(start) = e.interrupted_at {
                changes.push(format!("{caption}\n{}", lang.tr("After resumption")));
                details.push('\n');
                details.push_str(&lang.format(
                    lang.tr("Observation interrupted at {number}"),
                    &[("number", start.to_string())],
                ));
                if let Some(end) = e.resumed_at {
                    details.push_str(" · ");
                    details.push_str(&lang.format(
                        lang.tr("Resumed at {number}"),
                        &[("number", end.to_string())],
                    ));
                }
            } else {
                changes.push(caption);
            }
            details.push('\n');
            details.push_str(&description);
        } else if let Some(marker) = &e.marker {
            match marker {
                Marker::Interrupted => {
                    changes.push(lang.tr("Link tracking\ninterrupted").into());
                    details.push_str(lang.tr(
                        "\nLink observation interrupted. The complete set of links is unknown.",
                    ));
                }
                Marker::Resumed(view) => {
                    changes.push(lang.tr("Link tracking\nresumed").into());
                    details.push_str(lang.tr("\nLink observation resumed"));
                    if let Some(start) = e.interrupted_at {
                        details.push_str(" · ");
                        details.push_str(&lang.format(
                            lang.tr("Interrupted at reception {number}"),
                            &[("number", start.to_string())],
                        ));
                    }
                    details.push('\n');
                    details.push_str(&lang.history_resumed(view));
                }
            }
        } else if let Some(c) = &e.comparison {
            let mut terms = settings_details(lang, c, e.settings, &mut details);
            let receipt = Receipt::new(lang, c, date.as_ref());
            let previous = receipt.previous;
            // Keep searches for the original references separate from display.
            let aliases = lang.format(
                lang.tr("Previous reading  No. {previous}\nEvent reading  No. {event}\nAudio connection  No. {connection}\nOrigin of change  Unknown\n{reference}  ·  {title}  ·  {timestamp}"),
                &[("previous",previous.to_string()),("event",receipt.event.to_string()),("connection",receipt.connection.to_string()),("reference",reference.clone()),("title",title.clone()),("timestamp",timestamp.clone())]
            );
            terms.push_str(&format!(" {aliases} {}", receipt.date));
            let display = Evidence::new(lang, c, Fields::of(e), &mut terms, receipt);
            summary = Some(terms);
            changes.push(display.description());
            evidence = Some(display);
        }
        let change = changes.join("\n");
        let summary = summary.as_deref().unwrap_or(&details);
        let mut search = format!("{summary} {timestamp} {change}");
        if let Some(links) = &links {
            search.push(' ');
            search.push_str(&links.date);
            for dest in &links.destinations {
                for occurrence in &dest.occurrences {
                    search.push(' ');
                    search.push_str(&occurrence.summary);
                }
            }
        }
        Self {
            imported: None,
            #[cfg(test)]
            key: Key::of(e),
            fields: Fields::of(e),
            #[cfg(test)]
            app: e.app,
            search: search.to_lowercase(),
            cells: [format("%H:%M:%S"), id, title, change],
            details,
            evidence,
            links,
        }
    }

    fn imported(lang: Lang, _index: usize, e: &HistoryEntry) -> Self {
        let key = match &e.key {
            HistoryKey::AppId(id, _) => format!("application.id:{id}"),
            HistoryKey::AppName(name) => format!("application.name:{name}"),
        }
        .replace('\0', "�");
        let title = e.title.replace('\0', "�");
        let level = e.gain.map_or_else(|| lang.level(None), |g| level(lang, g));
        let full = e.gain.map_or_else(|| lang.level(None), |g| exact(lang, g));
        let details = lang.format(
            lang.tr("{title}  ·  Origin unknown\nHistorical gain   {value}  ·  {mute}\n{key}"),
            &[
                ("title", title.clone()),
                ("value", full.clone()),
                ("mute", mute(lang, e.mute).into()),
                ("key", key.clone()),
            ],
        );
        Self {
            imported: Some(Imported {
                key,
                gain: full,
                mute: mute(lang, e.mute),
            }),
            #[cfg(test)]
            key: Key::Import(_index),
            fields: Fields::default(),
            #[cfg(test)]
            app: None,
            search: details.to_lowercase(),
            cells: [String::new(), String::new(), title, level],
            details,
            evidence: None,
            links: None,
        }
    }

    fn metadata(&self) -> Value {
        let [time, playback, title, change] = &self.cells;
        let mut comparison = json!(self.evidence);
        if let Some(evidence) = &self.evidence {
            comparison["receipt"]["gap"] = json!(evidence.receipt.gap());
            if let Some(order) = evidence.channels.as_ref().and_then(|ch| ch.order.as_ref()) {
                comparison["channels"]["order"]["same_sides"] = json!(order.same_sides());
            }
        }
        let mut metadata = json!({
            "time": time, "playback": playback, "title": title, "change": change,
            "filters": (1..=7).map(|index| self.fields.matches(index)).collect::<Vec<_>>(),
            "details": self.details, "search": self.search,
            "links": self.links, "imported": self.imported,
            "order_by_rank": self.order_by_rank(),
        });
        metadata["comparison"] = comparison;
        metadata
    }
}

pub(crate) fn live(lang: Lang, e: &Entry) -> Value {
    Record::live(lang, e).metadata()
}

pub(crate) fn imported(lang: Lang, index: usize, e: &HistoryEntry) -> Value {
    Record::imported(lang, index, e).metadata()
}

#[cfg(test)]
mod tests;
