//! Two independent sources. A title or key in the import is never evidence
//! about an application, an opening or the origin of a change.
mod channels;
mod inspector;

use crate::{
    backend::Update,
    i18n::Lang,
    recent::{Entry, Marker, Settings},
};
use gtk4::{
    Box, Button, FlowBox, Label, ListBox, ListBoxRow, Orientation, PolicyType, ScrolledWindow,
    SearchEntry, SelectionMode, ToggleButton, glib, pango, prelude::*,
};
use inspector::{Inspector, Presentation};
use libadwaita::{
    self as adw,
    prelude::{BreakpointBinExt, NavigationPageExt},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::UNIX_EPOCH,
};
use volume_scout_core::{ApplicationId, HistoryEntry, HistoryKey, PlaybackId};
use volume_scout_observer::{Comparison, FieldChange, Levels};

pub(super) struct History {
    pub(super) root: Box,
    view: Rc<View>,
    loaded: bool,
    opening_journal: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Change(u64, PlaybackId), // a single reception can affect many openings
    Import(usize),           // immutable file order, loaded once at startup
}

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

struct Imported {
    key: String,
    gain: String,
    mute: &'static str,
}

struct Record {
    imported: Option<Imported>,
    key: Key,
    fields: Fields,
    app: Option<ApplicationId>,
    cells: [String; 4],
    details: String,
    presentation: Option<Presentation>,
    link_states: Vec<String>,
    search: String,
}

fn level(lang: Lang, value: f64) -> String {
    format!("{}×", lang.level(Some(value)))
}

fn exact(lang: Lang, value: f64) -> String {
    let value = value.to_string();
    let value = match lang {
        Lang::En => value,
        Lang::Fr => value.replace('.', ","),
    };
    format!("{value}×")
}

fn mute(lang: Lang, value: Option<bool>) -> &'static str {
    match value {
        Some(true) => lang.tr("Muted", "En sourdine"),
        Some(false) => lang.tr("Unmuted", "Sans sourdine"),
        None => lang.tr("Mute unknown", "Sourdine inconnue"),
    }
}

struct Receipt {
    previous: u64,
    event: u64,
    connection: u64,
    date: String,
    supplemental: Vec<Supplement>,
}

#[derive(Debug, PartialEq)]
struct Supplement {
    name: &'static str,
    previous: String,
    event: Option<String>,
}

impl Receipt {
    fn new(lang: Lang, c: &Comparison, date: Option<&glib::DateTime>) -> Self {
        // Follow the panel language even when the process locale differs.
        let date = date.map_or_else(
            || lang.tr("Unknown", "Inconnue").to_owned(),
            |date| {
                let months = match lang {
                    Lang::En => [
                        "January",
                        "February",
                        "March",
                        "April",
                        "May",
                        "June",
                        "July",
                        "August",
                        "September",
                        "October",
                        "November",
                        "December",
                    ],
                    Lang::Fr => [
                        "janvier",
                        "février",
                        "mars",
                        "avril",
                        "mai",
                        "juin",
                        "juillet",
                        "août",
                        "septembre",
                        "octobre",
                        "novembre",
                        "décembre",
                    ],
                };
                let month = months[date.month() as usize - 1];
                let day = date.day_of_month();
                let year = date.year();
                match lang {
                    Lang::En => format!("{month} {day}, {year}"),
                    Lang::Fr => format!("{day} {month} {year}"),
                }
            },
        );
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
        diagram: bool,
        recovered_sides: bool,
    ) {
        let a = &c.before.as_ref().expect("retained comparison").levels;
        let b = &c.after.levels;
        let number = |n: &f64| exact(lang, *n);
        let vector = |v: &[f64]| v.iter().map(number).collect::<Vec<_>>().join(" · ");
        let flag = |v: &bool| {
            if *v {
                lang.tr("On", "Activée")
            } else {
                lang.tr("Off", "Désactivée")
            }
            .to_owned()
        };
        let unknown = lang.tr("Unknown", "Inconnu");
        let settings = fields.settings;
        let channel_event = settings.channels || settings.map;
        let translated = |levels: &Levels| {
            levels
                .map
                .as_deref()
                .and_then(crate::model::stereo_reversed)
                .is_some()
        };
        if diagram
            || (c.map == FieldChange::Changed && !channel_event)
            || (c.map != FieldChange::Changed && (translated(a) || translated(b)))
        {
            self.add(
                lang.tr(
                    "Position codes in received order",
                    "Codes de position dans l’ordre reçu",
                ),
                a.map.as_deref(),
                b.map.as_deref(),
                lang.tr("Unknown", "Inconnus"),
                |map| map.join(" · ").replace(char::is_control, " "),
            );
        }
        if !fields.gain && c.gain == FieldChange::Changed {
            self.add("Gain", a.gain.as_ref(), b.gain.as_ref(), unknown, number);
        }
        if !fields.ceiling && c.ceiling == FieldChange::Changed {
            self.add(
                lang.tr("Ceiling", "Plafond"),
                a.ceiling.as_ref(),
                b.ceiling.as_ref(),
                unknown,
                number,
            );
        }
        if !settings.mute && c.mute == FieldChange::Changed {
            self.add(
                lang.tr("Mute", "Sourdine"),
                a.mute.as_ref(),
                b.mute.as_ref(),
                lang.tr("Unknown", "Inconnue"),
                flag,
            );
        }
        if recovered_sides || (!channel_event && c.channels == FieldChange::Changed) {
            self.add(
                if recovered_sides {
                    lang.tr(
                        "Unchanged levels in received order",
                        "Niveaux inchangés dans l’ordre reçu",
                    )
                } else {
                    lang.tr("Channels", "Canaux")
                },
                a.channels.as_deref(),
                b.channels.as_deref(),
                lang.tr("Unknown", "Inconnus"),
                vector,
            );
        }
        self.add(
            lang.tr("Floor", "Plancher"),
            a.floor.as_ref(),
            b.floor.as_ref(),
            unknown,
            number,
        );
        self.add(
            lang.tr("Volume lock", "Verrouillage du volume"),
            a.locked.as_ref(),
            b.locked.as_ref(),
            unknown,
            |v| {
                if *v {
                    lang.tr("On", "Activé")
                } else {
                    lang.tr("Off", "Désactivé")
                }
                .to_owned()
            },
        );
        self.add(
            lang.tr("Software mute", "Sourdine logicielle"),
            a.soft_mute.as_ref(),
            b.soft_mute.as_ref(),
            lang.tr("Unknown", "Inconnue"),
            flag,
        );
        self.add(
            lang.tr("Software channels", "Canaux logiciels"),
            a.soft_channels.as_deref(),
            b.soft_channels.as_deref(),
            lang.tr("Unknown", "Inconnus"),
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
    let sound = lang.tr("Mute", "Sourdine");
    let channels = lang.tr("Channels", "Canaux");
    if fields.mute {
        let state = |v| {
            if v == Some(true) {
                lang.tr("on", "oui")
            } else {
                lang.tr("off", "non")
            }
        };
        let delta = format!(
            "{} → {}",
            state(before.levels.mute),
            state(after.levels.mute)
        );
        details.push_str(&format!("\n{sound}   {delta}"));
    }
    for (active, name) in [(fields.channels, channels), (fields.map, "Positions")] {
        if active {
            details.push_str(&format!("\n{name} · {}", lang.tr("Changed", "Variation")));
        }
    }
    if fields.tracking {
        let names = [
            ("Gain", c.gain),
            (lang.tr("Ceiling", "Plafond"), c.ceiling),
            (sound, c.mute),
            (channels, c.channels),
            ("Positions", c.map),
        ];
        for (state, description) in [
            (
                FieldChange::Interrupted,
                lang.tr("Setting unavailable", "Mesure interrompue"),
            ),
            (
                FieldChange::Resumed,
                lang.tr("New reference", "Nouvelle référence"),
            ),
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
    details.push_str(&format!(
        "\n{} {} · {} {} · {} {}",
        lang.tr("Before", "Avant"),
        before.received,
        lang.tr("After", "Après"),
        after.received,
        lang.tr("Epoch", "Époque"),
        after.epoch.0
    ));
    details.push_str(lang.tr("\nOrigin unknown", "\nOrigine inconnue"));
    format!("{details} {}", mute(lang, after.levels.mute))
}

impl Record {
    fn order_by_rank(&self) -> Option<bool> {
        let channels = self.presentation.as_ref()?.channels.as_ref()?;
        Some(channels.order.as_ref()?.same_ranks())
    }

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
        let id = format!("{} #{}", lang.tr("Playback", "Flux"), e.opening.0);
        let title = e.label.replace('\0', "�");
        let mut changes = Vec::new();
        let mut presentation = None;
        let mut link_states = Vec::new();
        let timestamp = format("%Y-%m-%d  %H:%M:%S");
        let reference = format!(
            "{id}  ·  {} {}",
            lang.tr("Reception", "Réception"),
            e.received
        );
        let mut details = if e.path.is_some() || e.marker.is_some() {
            format!("{title}  ·  {reference}  ·  {timestamp}")
        } else {
            format!("{reference}  ·  {title}")
        };
        for (name, delta) in [
            ("Gain", e.gain),
            (lang.tr("Mixing ceiling", "Plafond de mixage"), e.ceiling),
        ] {
            let Some((from, to)) = delta else { continue };
            details.push_str(&format!(
                "\n{name}   {} → {}",
                exact(lang, from),
                exact(lang, to)
            ));
        }
        let mut summary = None;
        if let Some((before, after)) = &e.path {
            let (caption, description) = lang.history_links(before, after);
            link_states.extend([before, after].map(|view| lang.connections(Some(view))));
            if let Some(start) = e.interrupted_at {
                changes.push(format!(
                    "{caption}\n{}",
                    lang.tr("After resumption", "Après reprise")
                ));
                details.push_str(&format!(
                    "\n{} {start}",
                    lang.tr(
                        "Observation interrupted at",
                        "Observation interrompue à la réception"
                    )
                ));
                if let Some(end) = e.resumed_at {
                    details.push_str(&format!(
                        " · {} {end}",
                        lang.tr("Resumed at", "Reprise à la réception")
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
                    changes.push(
                        lang.tr(
                            "Link tracking\ninterrupted",
                            "Suivi des liaisons\ninterrompu",
                        )
                        .into(),
                    );
                    details.push_str(lang.tr(
                        "\nLink observation interrupted. The complete set of links is unknown.",
                        "\nObservation des liaisons interrompue. La liste complète est inconnue.",
                    ));
                }
                Marker::Resumed(view) => {
                    link_states.push(lang.connections(Some(view)));
                    changes.push(
                        lang.tr("Link tracking\nresumed", "Suivi des liaisons\nrepris")
                            .into(),
                    );
                    details.push_str(lang.tr(
                        "\nLink observation resumed",
                        "\nObservation des liaisons reprise",
                    ));
                    if let Some(start) = e.interrupted_at {
                        details.push_str(&format!(
                            " · {} {start}",
                            lang.tr("Interrupted at reception", "Interrompue à la réception")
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
            let number = lang.tr("No.", "Nº");
            let aliases = format!(
                "{}  {number} {previous}\n{}  {number} {}\n{}  {number} {}\n{}  {}\n{reference}  ·  {title}  ·  {timestamp}",
                lang.tr("Previous reading", "Relevé précédent"),
                lang.tr("Event reading", "Relevé de l’événement"),
                c.after.received,
                lang.tr("Audio connection", "Connexion audio"),
                c.after.epoch.0,
                lang.tr("Origin of change", "Origine du changement"),
                lang.tr("Unknown", "Inconnue")
            );
            terms.push_str(&format!(" {aliases} {}", receipt.date));
            let display = Presentation::new(lang, c, Fields::of(e), &mut terms, receipt);
            summary = Some(terms);
            changes.push(display.summary.clone());
            presentation = Some(display);
        }
        let change = changes.join("\n");
        let summary = summary.as_deref().unwrap_or(&details);
        Self {
            imported: None,
            key: Key::of(e),
            fields: Fields::of(e),
            app: e.app,
            search: format!("{summary} {timestamp} {change}").to_lowercase(),
            cells: [format("%H:%M:%S"), id, title, change],
            details,
            presentation,
            link_states,
        }
    }

    fn imported(lang: Lang, index: usize, e: &HistoryEntry) -> Self {
        let key = match &e.key {
            HistoryKey::AppId(id, _) => format!("application.id:{id}"),
            HistoryKey::AppName(name) => format!("application.name:{name}"),
        }
        .replace('\0', "�");
        let title = e.title.replace('\0', "�");
        let level = e.gain.map_or_else(|| lang.level(None), |g| level(lang, g));
        let full = e.gain.map_or_else(|| lang.level(None), |g| exact(lang, g));
        let details = format!(
            "{title}  ·  {}\n{}   {full}  ·  {}\n{key}",
            lang.tr("Origin unknown", "Origine inconnue"),
            lang.tr("Historical gain", "Gain historique"),
            mute(lang, e.mute)
        );
        Self {
            imported: Some(Imported {
                key,
                gain: full,
                mute: mute(lang, e.mute),
            }),
            key: Key::Import(index),
            fields: Fields::default(),
            app: None,
            search: details.to_lowercase(),
            cells: [String::new(), String::new(), title, level],
            details,
            presentation: None,
            link_states: Vec::new(),
        }
    }
}

// Only an explicit change of filter can choose a new first match.
// Eviction, withdrawal or the expiry of a filtered field clears the inspector.
fn selection(shown: &[Rc<Record>], selected: Option<Key>, refiltered: bool) -> Option<usize> {
    if let Some(selected) = selected {
        let index = shown.iter().position(|record| record.key == selected);
        if index.is_some() || !refiltered {
            return index;
        }
    }
    (!shown.is_empty()).then_some(0)
}

// A card opens its own journal. Window and import keep their selections,
// filters and list positions, even while the journal is on screen.
#[derive(Default)]
struct Page {
    selected: Option<Key>,
    query: String,
    filter: usize,
    oldest_first: bool,
    offset: f64,
    detail_offset: f64,
}

// GTK cannot apply a scroll offset before the new content has been laid
// out. A hidden view can make another round trip through Home without a
// single frame. Keep its requested position authoritative until then.
#[derive(Clone, Copy)]
enum ScrollRequest {
    Waiting(f64),
    Ready(f64),
}

#[derive(Clone, Default)]
struct ScrollRestore {
    pending: Rc<Cell<Option<ScrollRequest>>>,
}

impl ScrollRestore {
    fn saved(&self, actual: f64) -> f64 {
        match self.pending.get() {
            Some(ScrollRequest::Waiting(offset) | ScrollRequest::Ready(offset)) => offset,
            None => actual,
        }
    }

    fn request(&self, offset: f64) -> bool {
        if offset == 0. && self.pending.get().is_none() {
            return false;
        }
        self.pending
            .replace(Some(ScrollRequest::Waiting(offset)))
            .is_none()
    }

    fn tick(&self) -> Option<f64> {
        match self.pending.take()? {
            ScrollRequest::Waiting(offset) => {
                self.pending.set(Some(ScrollRequest::Ready(offset)));
                None
            }
            ScrollRequest::Ready(offset) => Some(offset),
        }
    }

    fn restore(&self, window: &ScrolledWindow, offset: f64) {
        window.vadjustment().set_value(0.);
        if !self.request(offset) {
            return;
        }
        let restore = self.clone();
        window.add_tick_callback(move |window, _| {
            if !window.is_mapped() {
                return glib::ControlFlow::Continue;
            }
            let Some(offset) = restore.tick() else {
                return glib::ControlFlow::Continue;
            };
            if offset > 0. {
                window.vadjustment().set_value(offset);
            }
            glib::ControlFlow::Break
        });
    }
}

#[derive(Default)]
struct Routes {
    window: Page,
    archive: Page,
    imported: bool,
    journal: Option<(ApplicationId, Page)>,
}

impl Routes {
    fn page(&mut self) -> &mut Page {
        if let Some((_, page)) = &mut self.journal {
            page
        } else if self.imported {
            &mut self.archive
        } else {
            &mut self.window
        }
    }

    fn app(&self) -> Option<ApplicationId> {
        self.journal.as_ref().map(|(app, _)| *app)
    }

    fn is_imported(&self) -> bool {
        self.journal.is_none() && self.imported
    }

    fn open(&mut self, app: ApplicationId, opening: Option<PlaybackId>) {
        self.journal = Some((
            app,
            Page {
                query: opening.map_or_else(String::new, |id| format!("#{}", id.0)),
                ..Default::default()
            },
        ));
    }
}

#[derive(Default)]
struct Data {
    recent: Vec<Rc<Record>>,
    imported: Vec<Rc<Record>>,
    failed: bool,
    shown: Vec<Rc<Record>>,
    routes: Routes,
    summary: String,
}

struct View {
    light: Cell<bool>,
    frame: Box,
    dock: Box,
    lang: Lang,
    source: Box,
    restoring: Cell<bool>,
    list_restore: ScrollRestore,
    detail_restore: ScrollRestore,
    top: Box,
    tools: ScrolledWindow,
    reveal: Button,
    reset: Button,
    filters: FlowBox,
    buttons: [ToggleButton; 8],
    scope: Label,
    search: SearchEntry,
    summary: Label,
    common: Label,
    order: Button,
    split: adw::NavigationSplitView,
    returning: Cell<bool>,
    list: ListBox,
    scroll: ScrolledWindow,
    empty: Label,
    inspector: Box,
    prompt: Label,
    display: Inspector,
    reading: ScrolledWindow,
    stamp: Box,
    clock: Label,
    position: Label,
    prev: Button,
    next: Button,
    data: RefCell<Data>,
}

const FILTERS: [&str; 8] = [
    "all", "gain", "ceiling", "links", "mute", "channels", "map", "tracking",
];

fn filter_names(lang: Lang) -> [&'static str; 8] {
    [
        lang.tr("All", "Tout"),
        "Gain",
        lang.tr("Ceiling", "Plafond"),
        lang.tr("Links", "Liaisons"),
        lang.tr("Mute", "Sourdine"),
        lang.tr("Channels", "Canaux"),
        "Positions",
        lang.tr("Settings tracking", "Suivi des réglages"),
    ]
}

// Counts describe the searched scope before applying any category. A mixed
// reception counts once in All and once in every retained category.
fn matching(
    records: &[Rc<Record>],
    app: Option<ApplicationId>,
    query: &str,
    filter: u32,
) -> ([usize; 8], Vec<Rc<Record>>) {
    let query = query.trim().to_lowercase();
    // A numeric query that overflows is still an opening lookup. Imported
    // records have no local opening, so their titles and keys stay searchable.
    let number = query
        .strip_prefix('#')
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .map(str::parse::<u64>);
    let mut counts = [0; 8];
    let mut shown = Vec::new();
    for record in records.iter().filter(|r| {
        r.in_scope(app)
            && match (r.key, &number) {
                (Key::Change(_, id), Some(n)) => n.as_ref().is_ok_and(|v| id.0 == *v),
                _ => r.search.contains(&query),
            }
    }) {
        for (index, count) in counts.iter_mut().enumerate() {
            *count += usize::from(record.fields.matches(index as u32));
        }
        if record.fields.matches(filter) {
            shown.push(record.clone());
        }
    }
    (counts, shown)
}

// Even a single opening can have observations under different identities.
// Re-evaluate the header for every filter, search and incoming batch.
fn common_identity(
    scope: Option<ApplicationId>,
    query: &str,
    rows: &[Rc<Record>],
) -> Option<String> {
    let first = rows.first()?;
    let app = first.app?;
    let Key::Change(_, opening) = first.key else {
        return None;
    };
    if let Some(scope) = scope {
        if scope != app {
            return None;
        }
    } else {
        // A global free-text search keeps the identity on each row.
        let digits = query.trim().strip_prefix('#')?;
        if digits.parse::<u64>().ok()? != opening.0 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    rows.iter()
        .all(|row| {
            row.app == Some(app)
                && row.cells[2] == first.cells[2]
                && matches!(row.key, Key::Change(_, id) if id == opening)
        })
        .then(|| format!("{} · {}", first.cells[2], first.cells[1]))
}

fn event_symbol(record: &Record) -> gtk4::DrawingArea {
    let f = record.fields;
    // Retention can drop either category without changing the two readings.
    let order = record.order_by_rank();
    let symbol = gtk4::DrawingArea::builder()
        .content_width(17)
        .content_height(17)
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .build();
    symbol.set_draw_func(move |area, cr, _, _| {
        cr.set_source_color(&area.color());
        cr.set_line_width(1.5);
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        let stroke = |points: &[(f64, f64)]| {
            cr.move_to(points[0].0, points[0].1);
            for &(x, y) in &points[1..] {
                cr.line_to(x, y);
            }
            let _ = cr.stroke();
        };
        if f.settings.tracking {
            stroke(&[
                (1., 9.),
                (5., 9.),
                (7., 2.),
                (10., 15.),
                (12., 9.),
                (16., 9.),
            ]);
        } else if let Some(by_rank) = order {
            for y in [4., 13.] {
                let end = if by_rank { y } else { 17. - y };
                stroke(&[(1., y), (5., y), (12., end), (16., end)]);
                stroke(&[(13., end - 3.), (16., end), (13., end + 3.)]);
            }
        } else if f.settings.channels || f.settings.map {
            for (y, x) in [(3., 6.), (8., 11.), (13., 5.)] {
                stroke(&[(2., y), (15., y)]);
                stroke(&[(x, y - 2.), (x, y + 2.)]);
            }
        } else {
            for (x, y) in [(2., 11.), (6., 8.), (10., 5.), (14., 2.)] {
                stroke(&[(x, 14.), (x, y)]);
            }
        }
    });
    symbol
}

fn journal_row(
    record: &Record,
    common: &Label,
    split: &adw::NavigationSplitView,
    light: bool,
) -> Box {
    let line = Box::new(Orientation::Horizontal, 5);
    line.set_margin_start(6);
    line.set_margin_end(6);
    line.set_margin_top(7);
    line.set_margin_bottom(7);
    if light {
        line.set_margin_start(13);
        line.set_margin_end(8);
        line.set_spacing(8);
        line.set_margin_top(6);
        line.set_margin_bottom(6);
        line.set_height_request(46);
    }
    let [time, id, title, summary] = &record.cells;
    let summary = if light {
        record
            .presentation
            .as_ref()
            .and_then(|p| p.compact.as_deref())
            .unwrap_or(summary)
    } else {
        summary
    };
    let content = Box::new(Orientation::Vertical, 3);
    content.set_hexpand(true);
    if light {
        content.set_valign(gtk4::Align::Center);
    }
    let name = Label::builder()
        .label(title)
        .xalign(0.)
        .single_line_mode(true)
        .ellipsize(pango::EllipsizeMode::End)
        .hexpand(true)
        .build();
    name.set_widget_name("history-app");
    if let Some(imported) = &record.imported {
        name.set_tooltip_text(Some(title));
        name.add_css_class("heading");
        content.append(&name);
        let key = Label::builder()
            .label(&imported.key)
            .xalign(0.)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .build();
        key.add_css_class("caption");
        key.add_css_class("dim-label");
        content.append(&key);
        line.append(&content);
        let gain = Label::builder()
            .label(summary)
            .xalign(1.)
            .single_line_mode(true)
            .width_chars(8)
            .max_width_chars(12)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        gain.set_tooltip_text(Some(&imported.gain));
        gain.add_css_class("heading");
        line.append(&gain);
        return line;
    }

    let f = record.fields;
    let (symbol, tone) = if f.path {
        ("network-wired-symbolic", "vs-h-symbol")
    } else if f.settings.tracking {
        ("dialog-information-symbolic", "vs-amber")
    } else if f.settings.map {
        ("object-flip-horizontal-symbolic", "vs-lilac")
    } else if (1..=6).filter(|n| f.matches(*n)).count() > 1 {
        ("view-grid-symbolic", "vs-h-symbol")
    } else if f.settings.mute {
        ("audio-volume-muted-symbolic", "vs-amber")
    } else if f.ceiling {
        ("go-top-symbolic", "vs-wash")
    } else if f.settings.channels {
        ("audio-speakers-symbolic", "vs-lilac")
    } else {
        ("audio-volume-high-symbolic", "vs-h-symbol")
    };
    let clock = Label::new(Some(time));
    clock.set_widget_name("history-time");
    clock.add_css_class("numeric");
    clock.add_css_class("vs-time");
    line.append(&clock);
    let icon = if light && !f.path && (f.settings.map || (!f.settings.mute && !f.ceiling)) {
        event_symbol(record).upcast::<gtk4::Widget>()
    } else {
        gtk4::Image::from_icon_name(symbol).upcast()
    };
    icon.add_css_class("vs-badge");
    icon.add_css_class(tone);
    icon.set_valign(gtk4::Align::Center);
    split
        .bind_property("collapsed", &icon, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    line.append(&icon);
    // Retained rows must regain their identifiers if a later event no
    // longer shares the same opening, application ID and displayed name.
    // Keep both parts intact when they need separate lines. This is a
    // label group: pointer and keyboard interaction belong to the row.
    let identity = FlowBox::builder()
        .can_target(false)
        .can_focus(false)
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .selection_mode(SelectionMode::None)
        .activate_on_single_click(false)
        .min_children_per_line(1)
        .max_children_per_line(2)
        .column_spacing(8)
        .halign(gtk4::Align::Start)
        .build();
    identity.add_css_class("vs-h-identity");
    let opening = Label::builder()
        .label(id)
        .ellipsize(pango::EllipsizeMode::Middle)
        .build();
    opening.set_widget_name("history-opening");
    opening.add_css_class("vs-opening");
    opening.set_xalign(0.);
    identity.append(&opening);
    identity.append(&name);
    // Avoid obscuring the next row when both labels already fit.
    content.set_has_tooltip(true);
    content.connect_query_tooltip(move |_, _, _, _, tooltip| {
        if !opening.is_mapped()
            || !(opening.layout().is_ellipsized() || name.layout().is_ellipsized())
        {
            return false;
        }
        tooltip.set_text(Some(&format!("{} · {}", name.text(), opening.text())));
        true
    });
    common
        .bind_property("visible", &identity, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    content.append(&identity);
    let caption = Label::builder()
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.)
        .build();
    caption.set_widget_name("history-summary");
    if let Some((main, note)) = summary.split_once('\n') {
        caption.set_markup(&format!(
            "<b>{}</b>\n{}",
            glib::markup_escape_text(main),
            glib::markup_escape_text(note)
        ));
    } else {
        caption.set_text(summary);
        caption.add_css_class("heading");
    }
    content.append(&caption);
    line.append(&content);
    line
}

fn style(root: &Box) {
    root.add_css_class("vs-history");
    let css = gtk4::CssProvider::new();
    css.load_from_data(r#"
        .vs-history .vs-filters button { padding: 4px 6px; border-radius: 20px; min-height: 21px; font-weight: 600; border: 1px solid alpha(currentColor, .21); }
        .vs-history .vs-filters button:checked { background: #006557; color: white; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-filters button:checked { background: #304563; border-color: #94bdff; color: #f4f4f6; }
        .vs-panel:not(.vs-high-contrast) .vs-history .vs-filters button:disabled,
        .vs-panel:not(.vs-high-contrast) .vs-history .vs-filters button:disabled label { filter: none; opacity: 1; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-filters button:disabled { color: #888d9a; border-color: #404148; }
        .vs-panel.vs-light:not(.vs-high-contrast) .vs-history .vs-filters button:disabled { color: #606b71; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-filters button:focus-visible { outline: 2px solid #94bdff; outline-offset: -2px; }
        .vs-history .vs-filters flowboxchild { padding: 2px; }
        .vs-history .vs-badge { padding: 4px; border-radius: 8px; }
        .vs-history .vs-h-identity, .vs-history .vs-h-source { font-size: 1em; font-weight: 500; padding: 1px 0; }
        .vs-history .vs-h-identity flowboxchild { padding: 0; }
        .vs-history .vs-opening { font-weight: 600; }
        .vs-history .vs-h-symbol { padding: 2px; }
        .vs-history .vs-time { font-weight: 600; }
        .vs-history .vs-segments button { padding-left: 4px; padding-right: 4px; }
        .vs-history .vs-journal row { border-radius: 10px; margin: 1px 5px; padding: 0; }
        .vs-history .vs-journal row:selected { background: #dcf3eb; color: #00594d; box-shadow: inset 3px 0 #006557; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal row:hover { background-color: #303238; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal row:selected { background: #304563; color: #f4f4f6; box-shadow: inset 3px 0 #94bdff; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal row:selected:focus-visible { outline-color: #94bdff; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal row:not(:selected) .vs-h-identity,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal row:not(:selected) .vs-time,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal row:not(:selected) .vs-h-symbol,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-source,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-arrow { color: #b9bdc8; }
        .vs-history .vs-journal row:selected:focus-visible { outline: 2px solid currentColor; outline-offset: -2px; }
        .vs-history .vs-block { border-radius: 9px; padding: 5px 10px; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-card,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-table,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-journal { color: #f4f4f6; background-color: #27282d; }
        .vs-history .vs-h-name { font-weight: 600; }
        .vs-history .vs-h-heading { margin: 3px 0 10px; }
        .vs-history .vs-h-heading .vs-h-title { font-size: 1.65em; font-weight: 750; }
        .vs-history .vs-h-rule { padding: 8px 7px; border-bottom: 1px solid alpha(currentColor,.22); min-height: 27px; }
        .vs-history .vs-h-matrix { border-top: 2px solid currentColor; }
        .vs-history .vs-h-matrix .vs-h-stripe { background: alpha(currentColor,.08); padding: 6px 7px; font-weight: 650; min-height: 19px; }
        .vs-history .vs-h-change { background: alpha(currentColor,.055); box-shadow: inset 3px 0 currentColor; min-height: 34px; }
        .vs-history .vs-h-after { font-weight: 750; }
        .vs-history .vs-h-missing { font-style: italic; }
        .vs-history .vs-h-note { padding: 5px 7px; }
        .vs-history .vs-h-key { font-size: 1.46em; font-weight: 710; }
        .vs-history .vs-h-caption { font-weight: 520; }
        .vs-history .vs-h-band { padding: 14px 16px; background: alpha(currentColor,.06); }
        .vs-history .vs-h-symbol { min-width: 1.2em; min-height: 1.2em; }
        .vs-history .vs-h-divider { background: alpha(currentColor,.22); }
        .vs-history .vs-h-extra { padding-top: 9px; border-top: 1px solid alpha(currentColor,.22); }
        .vs-panel.vs-light .vs-history .vs-h-band { background: #edf0ef; color: #22282a; }
        .vs-panel.vs-light .vs-history .vs-h-key.vs-h-after { color: #a6370a; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-band { background: #303238; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-change { background: #293e53; box-shadow: inset 3px 0 #7ab2ff; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-after { color: #92c3ff; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-stripe { background: #30363a; color: #c3cbcf; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-missing { color: #c3cbcf; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-muted,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-history .vs-h-muted .vs-h-level { color: #ffadb3; }
        .vs-panel.vs-light .vs-history .vs-h-matrix .vs-h-stripe { background: #e9eceb; color: #535d62; }
        .vs-panel.vs-light .vs-history .vs-h-change { background: #fff1e9; box-shadow: inset 3px 0 #ed500d; }
        .vs-panel.vs-light .vs-history .vs-h-heading .vs-h-title { margin-bottom: 0; }
        .vs-panel.vs-light .vs-history .vs-h-muted .vs-h-level { color: #972933; }
        .vs-panel.vs-light .vs-history .vs-h-missing { color: #535d62; }
        .vs-history .vs-h-card { padding: 10px 12px; border-radius: 12px; background-color: @card_bg_color; border: 1px solid alpha(currentColor, .16); }
        .vs-history expander.vs-h-card > title { font-weight: 600; }
        .vs-panel.vs-high-contrast .vs-history .vs-journal row:selected, .vs-panel.vs-high-contrast .vs-history .vs-filters button:checked { background: @window_fg_color; color: @window_bg_color; }
        .vs-panel.vs-high-contrast .vs-history .vs-block, .vs-panel.vs-high-contrast .vs-history .vs-h-card, .vs-panel.vs-high-contrast .vs-history .vs-filters button { border: 1px solid currentColor; }

        .vs-panel.vs-light .vs-history { background: #fcfcfb; color: #212528; }
        .vs-panel.vs-light .vs-history .vs-h-tools { padding: 10px 17px 8px; }
        .vs-panel.vs-light .vs-history .vs-h-tools .title-3 { font-size: 1.54em; letter-spacing: -0.6px; }
        .vs-panel.vs-light .vs-history .vs-h-tools .vs-segments button { padding: 5px 12px; }
        .vs-panel.vs-light .vs-history.vs-h-narrow .vs-h-tools { padding: 6px; }
        .vs-panel.vs-light .vs-history.vs-h-narrow .vs-h-tools .vs-segments button { padding: 5px 4px; }
        .vs-panel.vs-light .vs-history.vs-h-narrow .vs-h-tools .title-3 { font-size: 1.26em; }
        .vs-panel.vs-light .vs-history .vs-filters { padding: 0 8px; border-bottom: 1px solid #c8cbca; }
        .vs-panel.vs-light .vs-history .vs-filters flowboxchild { padding: 0 2px; }
        .vs-panel.vs-light .vs-history .vs-filters button { padding: 6px 3px; border: none; border-radius: 0; border-bottom: 3px solid transparent; background: transparent; min-height: 22px; color: #212528; }
        .vs-panel.vs-light .vs-history .vs-filters button:hover { background-color: #eceeed; }
        .vs-panel.vs-light .vs-history .vs-filters button:checked { border-bottom-color: #ef510f; color: #a73509; font-weight: 750; }
        .vs-panel.vs-light .vs-history .vs-filters button:focus-visible { outline-offset: -3px; }
        .vs-panel.vs-light .vs-history .vs-h-info, .vs-panel.vs-light .vs-history .vs-h-dock { background: #e8eae9; min-height: 41px; padding: 0 12px; color: #212528; }
        .vs-panel.vs-light .vs-history .vs-h-dock { border-bottom: 1px solid #c8cbca; }
        .vs-panel.vs-light .vs-history.vs-h-narrow .vs-h-dock { padding: 3px 6px; }
        .vs-panel.vs-light .vs-history .vs-h-dock button { min-height: 28px; min-width: 28px; padding: 0; border-radius: 4px; }
        .vs-panel.vs-light .vs-history .vs-h-dock button:not(.flat) { background: #fcfcfb; border: 1px solid #c8cbca; }
        .vs-panel.vs-light .vs-history .vs-h-dock button:hover { background: #d8dcda; }
        .vs-panel.vs-light .vs-history .vs-h-table { border-radius: 0; box-shadow: none; background: #e8eae9; color: #212528; }
        .vs-panel.vs-light .vs-history .vs-h-info button { padding: 2px 4px; }
        .vs-panel.vs-light .vs-history .vs-journal { background: #f3f4f3; color: #212528; }
        .vs-panel.vs-light .vs-history .vs-journal row { border-radius: 0; margin: 0; border-bottom: 1px solid #d6dad8; }
        .vs-panel.vs-light .vs-history .vs-journal row:hover { background: #e4e7e6; }
        .vs-panel.vs-light .vs-history .vs-journal row:selected { background: #292e31; color: white; box-shadow: inset 4px 0 #ef510f; border-color: #292e31; }
        .vs-panel.vs-light .vs-history .vs-journal row:selected:focus-visible { outline: 1px solid #ff9468; outline-offset: -2px; }
        .vs-panel.vs-light .vs-history .vs-journal .vs-badge { background: transparent; color: #545b60; padding: 0; }
        .vs-panel.vs-light .vs-history .vs-journal row:selected .vs-badge { color: #ff7840; }
        .vs-panel.vs-light .vs-history .vs-time { font-family: monospace; font-weight: 500; font-size: .89em; }
        .vs-panel.vs-light .vs-history .vs-journal row:not(:selected) .vs-time,
        .vs-panel.vs-light .vs-history .vs-journal row:not(:selected) .vs-h-identity { color: #545b60; }
        .vs-panel.vs-light .vs-history .vs-journal #history-summary { letter-spacing: -0.16px; }
        .vs-panel.vs-light .vs-history #history-event-time { font-family: monospace; font-weight: 500; }
        .vs-panel.vs-light .vs-history .vs-h-detail { background: #fcfcfb; color: #212528; }
        .vs-panel.vs-light .vs-history #history-inspector { padding: 10px 13px; }
        .vs-panel.vs-light .vs-history.vs-h-narrow #history-inspector { padding: 4px 0; }
        .vs-panel.vs-light .vs-history .vs-h-card { border: none; padding: 0; background: transparent; border-radius: 0; }
        .vs-panel.vs-light .vs-history .vs-h-card.vs-h-disclosure { border-top: 1px solid #c8cbca; padding: 11px 0; }
        .vs-panel.vs-light .vs-history .vs-h-disclosure > title label { font-weight: 670; }
        .vs-panel.vs-light .vs-history .vs-h-dock button { margin: 5px 0; }
        .vs-panel.vs-light .vs-history .vs-h-dock .flat { padding: 0 7px; font-weight: 650; }
        .vs-panel.vs-light .vs-history .vs-h-title { font-weight: 780; font-size: 1.77em; letter-spacing: -0.65px; margin-bottom: 10px; }
        .vs-panel.vs-light .vs-history.vs-h-narrow .vs-h-title { font-size: 1.5em; }
        .vs-panel.vs-light .vs-history .vs-h-source { color: #545b60; font-weight: 650; }
        .vs-panel.vs-light .vs-history .vs-h-matrix { border-top: 2px solid #212528; }
        .vs-panel.vs-light .vs-history .vs-h-stripe { background: #eceeed; color: #545b60; padding: 6px; font-weight: 600; }
        .vs-panel.vs-light .vs-history .vs-h-rule { border-bottom: 1px solid #c8cbca; padding: 8px 6px; }
        .vs-panel.vs-light .vs-history:not(.vs-h-narrow) .vs-h-level { font-size: 1.09em; }
        .vs-panel.vs-light .vs-history.vs-h-narrow .vs-h-rule { padding: 5px; }
        .vs-panel.vs-light .vs-history .vs-h-after { color: #a73509; font-weight: 700; }
        .vs-panel.vs-light .vs-history .vs-h-muted { color: #93282c; font-weight: 700; }
        .vs-panel.vs-light .vs-history .vs-h-foot { color: #545b60; border-top: 1px solid #c8cbca; padding-top: 10px; }
        .vs-panel.vs-light .vs-history .vs-h-card.vs-h-body { padding-bottom: 12px; }
        .vs-panel.vs-light .vs-history .vs-block { border-radius: 0; background: #eceeed; padding: 10px; border-left: 3px solid #78807e; }
        .vs-panel.vs-light .vs-history .vs-block.vs-amber { background: #f8f1e4; color: #764612; border-color: #995a14; }
        .vs-panel.vs-light .vs-history .vs-block.vs-mint { color: #212528; border-color: #ef510f; }
    "#);
    gtk4::style_context_add_provider_for_display(
        &root.display(),
        &css,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn navigation(icon: &str, text: &str) -> Button {
    let button = Button::from_icon_name(icon);
    button.set_tooltip_text(Some(text));
    button
}

impl History {
    pub(super) fn new(lang: Lang) -> Self {
        let root = Box::new(Orientation::Vertical, 6);
        root.set_margin_top(6);
        root.set_margin_bottom(0);
        root.set_margin_start(6);
        root.set_margin_end(6);
        style(&root);
        let top = Box::new(Orientation::Horizontal, 8);
        top.add_css_class("vs-h-tools");
        let title = Box::new(Orientation::Horizontal, 4);
        let source = Box::new(Orientation::Horizontal, 0);
        source.add_css_class("vs-segments");
        let window = ToggleButton::with_label(lang.tr("Window", "Fenêtre"));
        window.set_widget_name("history-window");
        window.add_css_class("flat");
        let archive = ToggleButton::with_label(lang.tr("Imported", "Importé"));
        archive.add_css_class("flat");
        archive.set_group(Some(&window));
        archive.set_widget_name("history-import");
        window.set_active(true);
        source.append(&window);
        source.append(&archive);
        let filters = FlowBox::builder()
            .selection_mode(SelectionMode::None)
            .min_children_per_line(2)
            .max_children_per_line(8)
            .build();
        filters.add_css_class("vs-filters");
        let buttons = FILTERS.map(|name| {
            let button = ToggleButton::new();
            button.set_widget_name(&format!("history-filter-{name}"));
            button.add_css_class("flat");

            button.set_hexpand(true);
            filters.append(&button);
            button.parent().unwrap().set_focusable(false);
            button
        });
        for button in &buttons[1..] {
            button.set_group(Some(&buttons[0]));
        }
        buttons[0].set_active(true);
        let search = SearchEntry::builder().hexpand(true).build();
        search.set_widget_name("history-search");
        search.set_width_chars(4);
        let scope = Label::builder()
            .xalign(0.)
            .single_line_mode(true)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        scope.add_css_class("title-3");
        title.append(&scope);
        title.append(&source);
        top.append(&title);
        top.append(&search);
        // The split determines stacking only after its first allocation.
        // Isolate the toolbar's horizontal request during that transition
        // while still reserving its full height above the list.
        let tools = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Never)
            .focusable(false)
            .child(&top)
            .build();
        root.append(&tools);
        root.append(&filters);

        let info = Box::new(Orientation::Horizontal, 6);
        info.add_css_class("vs-h-info");
        let summary = Label::builder().xalign(0.).wrap(true).hexpand(true).build();
        summary.add_css_class("caption");
        summary.add_css_class("vs-muted");
        let order = Button::new();
        order.set_widget_name("history-sort");
        order.add_css_class("flat");
        order.add_css_class("caption");
        let common = Label::builder()
            .xalign(0.)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::Middle)
            .single_line_mode(true)
            .build();
        common.set_widget_name("history-common");
        common.add_css_class("vs-h-name");
        info.append(&common);
        info.append(&summary);
        info.append(&order);
        info.set_margin_start(10);
        info.set_margin_end(6);
        info.set_margin_top(5);
        info.set_margin_bottom(5);

        let table = Box::new(Orientation::Vertical, 0);
        table.add_css_class("card");
        table.add_css_class("vs-h-table");
        table.append(&info);
        table.append(&gtk4::Separator::new(Orientation::Horizontal));
        let list = ListBox::builder()
            .selection_mode(SelectionMode::Browse)
            .show_separators(false)
            .build();
        list.set_widget_name("history-list");
        list.add_css_class("vs-journal");
        let empty = Label::builder().wrap(true).build();
        empty.add_css_class("dim-label");
        let placeholder = Box::new(Orientation::Vertical, 10);
        placeholder.set_valign(gtk4::Align::Center);
        placeholder.set_margin_start(10);
        placeholder.set_margin_end(10);
        let reset = Button::new();
        reset.set_halign(gtk4::Align::Center);
        reset.set_widget_name("history-reset");
        placeholder.append(&empty);
        placeholder.append(&reset);
        list.set_placeholder(Some(&placeholder));
        let scroll = ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .child(&list)
            .build();
        table.append(&scroll);

        let inspector = Box::new(Orientation::Vertical, 4);
        let display = Inspector::new();
        let reading = ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .child(&display.root)
            .build();
        let dock = Box::new(Orientation::Horizontal, 6);
        dock.add_css_class("vs-h-dock");
        dock.set_margin_top(6);
        dock.set_margin_start(8);
        dock.set_margin_end(8);
        let reveal = Button::with_label(lang.tr("List", "Liste"));
        reveal.set_widget_name("history-show-list");
        reveal.add_css_class("flat");
        reveal.set_hexpand(true);
        reveal.set_halign(gtk4::Align::Start);
        let prev = navigation(
            "go-up-symbolic",
            lang.tr("Previous row", "Ligne précédente"),
        );
        let next = navigation("go-down-symbolic", lang.tr("Next row", "Ligne suivante"));
        let stamp = Box::new(Orientation::Horizontal, 6);
        let clock = Label::new(None);
        clock.set_widget_name("history-event-time");
        clock.add_css_class("vs-h-name");
        clock.add_css_class("numeric");
        let position = Label::new(None);
        position.add_css_class("vs-muted");
        stamp.append(&clock);
        stamp.append(&position);
        dock.append(&reveal);
        dock.append(&stamp);
        dock.append(&prev);
        dock.append(&next);
        inspector.append(&dock);

        inspector.append(&reading);
        let detail = Box::new(Orientation::Vertical, 0);
        detail.add_css_class("vs-wash");
        detail.add_css_class("vs-h-detail");
        detail.append(&inspector);
        let prompt = Label::new(Some(lang.tr("Select an event", "Choisissez un événement")));
        prompt.add_css_class("dim-label");
        prompt.set_vexpand(true);
        inspector
            .bind_property("visible", &prompt, "visible")
            .invert_boolean()
            .sync_create()
            .build();
        detail.append(&prompt);
        let split = adw::NavigationSplitView::builder()
            .sidebar(&adw::NavigationPage::new(
                &table,
                lang.tr("Events", "Événements"),
            ))
            .content(&adw::NavigationPage::new(
                &detail,
                lang.tr("Details", "Détail"),
            ))
            .min_sidebar_width(290.)
            .max_sidebar_width(470.)
            .sidebar_width_fraction(0.40)
            .build();
        let adaptive = adw::BreakpointBin::builder()
            .child(&split)
            .vexpand(true)
            .height_request(140)
            .width_request(260)
            .build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            680.,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        adaptive.add_breakpoint(narrow);
        root.append(&adaptive);

        let view = Rc::new(View {
            light: Cell::new(false),
            frame: root.clone(),
            dock,
            restoring: Cell::new(false),
            list_restore: ScrollRestore::default(),
            detail_restore: ScrollRestore::default(),
            top,
            tools,
            reset,
            reveal,
            lang,
            source,
            buttons,
            filters,
            scope,
            search,
            summary,
            common,
            order,
            split,
            returning: Cell::new(false),
            list,
            scroll,
            empty,
            inspector,
            prompt,
            display,
            reading,
            stamp,
            clock,
            position,
            prev,
            next,
            data: RefCell::default(),
        });
        let weak = Rc::downgrade(&view);
        archive.connect_toggled(move |button| {
            if let Some(view) = weak.upgrade() {
                view.save_offset();
                view.data.borrow_mut().routes.imported = button.is_active();
                view.switch();
            }
        });
        for (index, button) in view.buttons.iter().enumerate() {
            let weak = Rc::downgrade(&view);
            button.connect_toggled(move |button| {
                if button.is_active()
                    && let Some(view) = weak.upgrade()
                    && !view.restoring.get()
                {
                    view.data.borrow_mut().routes.page().filter = index;
                    view.render(true);
                }
            });
        }
        let weak = Rc::downgrade(&view);
        view.reset.connect_clicked(move |_| {
            if let Some(view) = weak.upgrade() {
                {
                    let mut data = view.data.borrow_mut();
                    let page = data.routes.page();
                    page.query.clear();
                    page.filter = 0;
                    page.offset = 0.;
                    page.detail_offset = 0.;
                    page.selected = None;
                }
                view.switch();
                view.search.grab_focus();
            }
        });
        // Opening the disclosure is an explicit choice of the detail pane,
        // even when a filter selected the row without a list activation.
        let weak = Rc::downgrade(&view);
        view.display
            .technical
            .connect_expanded_notify(move |technical| {
                if technical.is_expanded()
                    && let Some(view) = weak.upgrade()
                {
                    view.split.set_show_content(true);
                }
            });
        for property in ["collapsed", "show-content"] {
            let weak = Rc::downgrade(&view);
            view.split
                .connect_notify_local(Some(property), move |_, _| {
                    if let Some(view) = weak.upgrade() {
                        view.layout();
                        if property == "collapsed"
                            && let Some(row) = view.list.selected_row()
                            && let Some(record) = view.data.borrow().shown.get(row.index() as usize)
                        {
                            view.display.show(
                                view.lang,
                                record,
                                view.light.get(),
                                view.split.is_collapsed(),
                            );
                        }
                    }
                });
        }
        // On a collapsed split view the list may still be unmapped when
        // Back is pressed. Restore keyboard focus after the transition.
        let weak = Rc::downgrade(&view);
        view.split.sidebar().unwrap().connect_shown(move |_| {
            if let Some(view) = weak.upgrade()
                && view.returning.replace(false)
                && let Some(row) = view.list.selected_row()
            {
                row.grab_focus();
            }
        });
        let weak = Rc::downgrade(&view);
        view.list.connect_row_activated(move |list, row| {
            if let Some(view) = weak.upgrade() {
                list.select_row(Some(row));
                view.split.set_show_content(true);
            }
        });
        let weak = Rc::downgrade(&view);
        view.search.connect_changed(move |search| {
            if let Some(view) = weak.upgrade()
                && !view.restoring.get()
            {
                view.data.borrow_mut().routes.page().query = search.text().into();
                view.render(true);
            }
        });
        let weak = Rc::downgrade(&view);
        view.order.connect_clicked(move |_| {
            if let Some(view) = weak.upgrade() {
                {
                    let mut data = view.data.borrow_mut();
                    let page = data.routes.page();
                    page.oldest_first = !page.oldest_first;
                }
                view.render(true);
            }
        });
        let weak = Rc::downgrade(&view);
        view.list.connect_row_selected(move |_, row| {
            if let (Some(view), Some(row)) = (weak.upgrade(), row) {
                view.inspect(row);
            }
        });
        for (button, offset) in [(&view.prev, -1), (&view.reveal, 0), (&view.next, 1)] {
            let weak = Rc::downgrade(&view);
            button.connect_clicked(move |_| {
                if let Some(view) = weak.upgrade()
                    && let Some(row) = view.list.selected_row()
                    && let Some(target) = view.list.row_at_index(row.index() + offset)
                {
                    view.list.select_row(Some(&target));
                    if offset == 0 {
                        if view.split.is_collapsed() {
                            view.returning.set(true);
                            view.split.set_show_content(false);
                        } else {
                            target.grab_focus();
                        }
                    }
                    let y = target.allocation().y() as f64;
                    view.scroll
                        .vadjustment()
                        .clamp_page(y, y + target.height() as f64);
                }
            });
        }
        let keys = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(&view);
        keys.connect_key_pressed(move |_, key, _, mods| {
            if let Some(view) = weak.upgrade() {
                if key == gtk4::gdk::Key::Escape
                    && view.split.is_collapsed()
                    && view.split.shows_content()
                {
                    view.reveal.emit_clicked();
                    return glib::Propagation::Stop;
                }
                if key.to_lower() == gtk4::gdk::Key::f
                    && mods & gtk4::accelerator_get_default_mod_mask()
                        == gtk4::gdk::ModifierType::CONTROL_MASK
                {
                    view.split.set_show_content(false);
                    view.search.grab_focus();
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        root.add_controller(keys);
        let manager = adw::StyleManager::for_display(&root.display());
        let weak = Rc::downgrade(&view);
        let update_style = move |style: &adw::StyleManager| {
            if let Some(view) = weak.upgrade() {
                view.set_light(!style.is_dark() && !style.is_high_contrast());
            }
        };
        update_style(&manager);
        manager.connect_dark_notify(update_style.clone());
        manager.connect_high_contrast_notify(update_style);
        view.switch();
        Self {
            root,
            view,
            loaded: false,
            opening_journal: false,
        }
    }

    pub(super) fn show_app(&mut self, id: ApplicationId, label: &str, opening: Option<PlaybackId>) {
        let view = &self.view;
        view.save_offset();
        view.data.borrow_mut().routes.open(id, opening);
        let scope = format!(
            "{} {}",
            view.lang.tr("Journal ·", "Journal de"),
            label.replace('\0', "�")
        );
        view.scope.set_text(&scope);
        view.scope.set_tooltip_text(Some(&scope));
        // Navigation and update occur on the same panel tick. Select from
        // that update, never from a snapshot cached while Home was visible.
        self.opening_journal = true;
    }

    pub(super) fn clear_app(&mut self) {
        self.opening_journal = false;
        let view = &self.view;
        if view.data.borrow_mut().routes.journal.take().is_some() {
            view.switch();
        }
    }

    pub(super) fn update(&mut self, update: &Update) {
        let lang = self.view.lang;
        let mut data = self.view.data.borrow_mut();
        // Imports are immutable for this worker. A live reception can lose
        // one change to retention while its other change stays selected.
        if !self.loaded {
            data.imported = update
                .snapshot
                .history
                .iter()
                .enumerate()
                .map(|(i, e)| Rc::new(Record::imported(lang, i, e)))
                .collect();
            data.failed = update.history_failed;
            self.loaded = true;
        } else if !self.opening_journal
            && data
                .recent
                .iter()
                .map(|r| (r.key, r.fields))
                .eq(update.recent.iter().map(|e| (Key::of(e), Fields::of(e))))
        {
            return;
        }
        let mut cached: BTreeMap<_, _> = data.recent.drain(..).map(|r| (r.key, r)).collect();
        data.recent = update
            .recent
            .iter()
            .map(|e| {
                cached
                    .remove(&Key::of(e))
                    .filter(|r| r.fields == Fields::of(e))
                    .unwrap_or_else(|| Rc::new(Record::live(lang, e)))
            })
            .collect();
        drop(data);
        if std::mem::take(&mut self.opening_journal) {
            self.view.switch();
            if self.view.list.selected_row().is_some() {
                self.view.split.set_show_content(true);
            }
        } else {
            self.view.render(false);
        }
    }
}

impl View {
    fn save_offset(&self) {
        let mut data = self.data.borrow_mut();
        let page = data.routes.page();
        page.offset = self.list_restore.saved(self.scroll.vadjustment().value());
        page.detail_offset = self
            .detail_restore
            .saved(self.reading.vadjustment().value());
    }

    fn set_light(&self, light: bool) {
        if self.light.replace(light) == light {
            return;
        }
        let focused = self.list.focus_child().is_some();
        self.save_offset();
        let margin = if light { 0 } else { 6 };
        self.frame.set_margin_start(margin);
        self.frame.set_margin_end(margin);
        self.frame.set_margin_top(margin);
        self.frame.set_spacing(margin);
        self.tools.set_hscrollbar_policy(if light {
            PolicyType::External
        } else {
            PolicyType::Never
        });
        self.dock.set_margin_top(margin);
        if let Some(info) = self.summary.parent() {
            info.set_margin_top(if light { 0 } else { 5 });
            info.set_margin_bottom(info.margin_top());
            info.set_margin_start(if light { 0 } else { 10 });
            info.set_margin_end(if light { 0 } else { 6 });
        }
        self.dock.set_margin_start(if light { 0 } else { 8 });
        self.dock.set_margin_end(self.dock.margin_start());
        self.inspector.set_spacing(if light { 0 } else { 4 });
        self.display.set_light(light);
        self.layout();
        self.restoring.set(true);
        self.render(true);
        self.restoring.set(false);
        if focused && let Some(row) = self.list.selected_row() {
            row.grab_focus();
        }
    }

    fn layout(&self) {
        let narrow = self.split.is_collapsed();
        self.top.set_orientation(if narrow {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        });
        self.scope.set_hexpand(narrow);
        // Let ordinary journal titles request their full width. Bound very
        // long names only when they share a row with the search entry.
        self.scope.set_max_width_chars(if narrow { -1 } else { 48 });
        self.stamp.set_orientation(self.top.orientation());
        self.stamp.set_spacing(if narrow { 0 } else { 8 });
        self.stamp.set_hexpand(!narrow);
        self.position.set_xalign(if narrow { 0.5 } else { 0. });
        self.reveal.set_hexpand(narrow);
        let controls = !(narrow && self.split.shows_content());
        self.tools.set_visible(controls || !self.light.get());
        if narrow {
            self.frame.add_css_class("vs-h-narrow");
        } else {
            self.frame.remove_css_class("vs-h-narrow");
        }
        self.top
            .set_spacing(if self.light.get() && !narrow { 18 } else { 8 });
        if let Some(title) = self.source.parent().and_downcast::<Box>() {
            title.set_spacing(if self.light.get() && !narrow { 16 } else { 4 });
        }
        self.search.set_visible(controls);
        // Hide the flow box itself. A hidden parent box would briefly
        // request a zero-width measurement from it on expansion.
        let window_history = self.order.get_visible();
        self.filters.set_visible(controls && window_history);
        if narrow {
            let label = if window_history && !self.light.get() {
                self.lang.tr("List & filters", "Liste et filtres")
            } else {
                self.lang.tr("List", "Liste")
            };
            self.reveal.set_label(label);
            self.reveal.set_tooltip_text(None);
            self.reveal
                .update_property(&[gtk4::accessible::Property::Label(label)]);
        } else {
            let label = self.lang.tr("Find selection", "Retrouver la sélection");
            self.reveal.set_icon_name("view-list-symbolic");
            self.reveal.set_tooltip_text(Some(label));
            self.reveal
                .update_property(&[gtk4::accessible::Property::Label(label)]);
        }
        if let Some(label) = self.reveal.child().and_downcast::<Label>() {
            label.set_wrap(true);
            label.set_justify(gtk4::Justification::Center);
        }
    }

    fn switch(&self) {
        let lang = self.lang;
        let (global, imported, query, filter) = {
            let mut data = self.data.borrow_mut();
            let global = data.routes.app().is_none();
            let imported = data.routes.is_imported();
            let page = data.routes.page();
            (global, imported, page.query.clone(), page.filter)
        };
        self.restoring.set(true);
        self.source.set_visible(global);
        if global {
            self.scope.set_text(lang.tr("History", "Historique"));
            self.scope.set_tooltip_text(None);
        }
        self.search.set_tooltip_text(Some(if imported {
            lang.tr("Search titles or keys", "Rechercher un titre ou une clé")
        } else {
            lang.tr(
                "Search by time, text or exact playback number (#11)",
                "Heure, texte ou numéro de flux exact (#11)",
            )
        }));
        self.search.set_placeholder_text(Some(if imported {
            lang.tr("Search titles or keys", "Rechercher un titre ou une clé")
        } else {
            lang.tr("Search or enter #11", "Texte ou #11")
        }));
        self.order.set_visible(!imported);
        self.split.set_show_content(false);
        self.search.set_text(&query);
        self.buttons[filter].set_active(true);
        self.layout();
        self.render(true);
        self.restoring.set(false);
    }

    fn render(&self, reset: bool) {
        let lang = self.lang;
        let mut data = self.data.borrow_mut();
        let imported = data.routes.is_imported();
        let app = data.routes.app();
        let page = data.routes.page();
        let selected = page.selected;
        let filter = page.filter;
        let query = page.query.clone();
        let oldest_first = page.oldest_first;
        let restoring = self.restoring.get();
        let (offset, detail_offset) = (page.offset, page.detail_offset);
        let records = if imported {
            &data.imported
        } else {
            &data.recent
        };
        let total = records.iter().filter(|r| r.in_scope(app)).count();
        let (counts, mut shown) = matching(records, app, &query, filter as u32);
        for (i, ((button, name), count)) in self
            .buttons
            .iter()
            .zip(filter_names(lang))
            .zip(counts)
            .enumerate()
        {
            button.set_label(&format!("{name}  {count}"));
            // Allow a long category to wrap instead of making every filter
            // take a full row on a narrow screen with large text.
            if let Some(label) = button.child().and_downcast::<Label>() {
                label.set_wrap(true);
                label.set_justify(gtk4::Justification::Center);
            }
            button.set_sensitive(i == 0 || count > 0 || i == filter);
        }
        if !imported && oldest_first {
            shown.reverse();
        }
        self.order.set_label(if oldest_first {
            lang.tr("Oldest first ↑", "Plus anciens ↑")
        } else {
            lang.tr("Newest first ↓", "Plus récents ↓")
        });
        let coverage = if imported {
            lang.tr(
                "Imported at startup · File order",
                "Importé au démarrage · Ordre du fichier",
            )
        } else {
            lang.tr(
                "Identified playbacks · Up to 200 events per type",
                "Flux attribués · Jusqu’à 200 événements par type",
            )
        };
        let count = if shown.len() == total {
            total.to_string()
        } else {
            format!("{} / {total}", shown.len())
        };
        let index = selection(
            &shown,
            selected,
            reset && !self.restoring.get() && records.iter().any(|r| Some(r.key) == selected),
        );
        let common = common_identity(app, &query, &shown);
        self.common.set_text(common.as_deref().unwrap_or(""));
        self.common.set_tooltip_text(common.as_deref());
        self.common.set_visible(common.is_some());
        self.summary.set_hexpand(common.is_none());
        self.summary.set_wrap(common.is_none() || index.is_none());
        self.summary.set_tooltip_text(Some(coverage));
        let noun = if imported {
            if total == 1 {
                lang.tr("entry", "entrée")
            } else {
                lang.tr("entries", "entrées")
            }
        } else if total == 1 {
            lang.tr("event", "événement")
        } else {
            lang.tr("events", "événements")
        };
        let summary = if common.is_some() {
            count
        } else if imported {
            format!(
                "{count} {noun} · {}",
                lang.tr("File order", "Ordre du fichier")
            )
        } else {
            format!("{count} {noun}")
        };
        let notice = if selected.is_some() && index.is_none() && !shown.is_empty() {
            lang.tr(
                "Selection unavailable. Select a row.",
                "Sélection indisponible. Choisissez une ligne.",
            )
        } else {
            &summary
        };
        self.summary.set_text(notice);
        self.empty.set_text(if imported && data.failed {
            lang.tr(
                "Could not read history",
                "Lecture de l’historique impossible",
            )
        } else if total > 0 {
            lang.tr("No matches", "Aucun résultat")
        } else if app.is_some() {
            lang.tr(
                "No recent changes for this application",
                "Aucune variation récente pour cette application",
            )
        } else if imported {
            lang.tr(
                "No visible imported records",
                "Aucune entrée importée visible",
            )
        } else {
            lang.tr("No changes observed yet", "Aucune variation observée")
        });
        self.reset.set_label(if imported {
            lang.tr("Show all entries", "Afficher toutes les entrées")
        } else {
            lang.tr("Show all changes", "Afficher tous les changements")
        });
        self.reset.set_visible(total > 0 && shown.is_empty());
        data.summary = summary;
        let old = std::mem::take(&mut data.shown);
        drop(data);

        // Removing the focused row can make GTK select its neighbour.
        // Leave focus on a stable control when the inspected fact expires.
        if index.is_none() {
            if self.list.focus_child().is_some() || self.inspector.focus_child().is_some() {
                self.search.grab_focus();
            }
            self.display.clear();
            self.split.set_show_content(false);
        }
        self.prompt.set_text(if shown.is_empty() {
            lang.tr("No details available", "Aucun détail disponible")
        } else {
            lang.tr("Select an event", "Choisissez un événement")
        });
        self.inspector.set_visible(index.is_some());

        // Keep surviving widgets and keyboard focus during a live burst.
        // Suppress intermediate selections while GTK removes obsolete rows.
        let keep: BTreeMap<_, _> = shown.iter().map(|r| (r.key, r.fields)).collect();
        let mut retained = BTreeSet::new();
        for (i, record) in old.iter().enumerate().rev() {
            if !reset && keep.get(&record.key) == Some(&record.fields) {
                retained.insert(record.key);
            } else if let Some(row) = self.list.row_at_index(i as i32) {
                self.list.remove(&row);
            }
        }
        for (i, record) in shown.iter().enumerate() {
            if !retained.contains(&record.key) {
                let row = journal_row(record, &self.common, &self.split, self.light.get());
                self.list.insert(&row, i as i32);
            }
        }
        self.data.borrow_mut().shown = shown;
        if let Some(row) = index.and_then(|i| self.list.row_at_index(i as i32)) {
            self.list.select_row(Some(&row));
            self.inspect(&row);
        } else {
            self.list.unselect_all();
        }
        if restoring {
            self.list_restore.restore(&self.scroll, offset);
            if index.is_some() {
                self.detail_restore.restore(&self.reading, detail_offset);
            }
        } else if reset {
            self.list_restore.restore(&self.scroll, 0.);
            // Reordering can put the selected event at the other end of
            // the list. Its new allocation is available after layout.
            if let Some(row) = self.list.selected_row() {
                let adjustment = self.scroll.vadjustment();
                row.add_tick_callback(move |row, _| {
                    if row.height() <= 0 {
                        return glib::ControlFlow::Continue;
                    }
                    if row.is_selected() {
                        let y = row.allocation().y() as f64;
                        adjustment.clamp_page(y, y + row.height() as f64);
                    }
                    glib::ControlFlow::Break
                });
            }
        }
    }

    fn inspect(&self, row: &ListBoxRow) {
        let index = row.index() as usize;
        let mut data = self.data.borrow_mut();
        let Some(record) = data.shown.get(index).cloned() else {
            return;
        };
        data.routes.page().selected = Some(record.key);
        let len = data.shown.len();
        let summary = data.summary.clone();
        drop(data);
        self.inspector.set_visible(true);
        self.summary.set_text(&summary);
        if self.display.show(
            self.lang,
            &record,
            self.light.get(),
            self.split.is_collapsed(),
        ) {
            self.detail_restore.restore(&self.reading, 0.);
        }
        let time = &record.cells[0];
        self.clock.set_visible(!time.is_empty());
        self.clock.set_text(time);
        self.position.set_text(&format!("{} / {len}", index + 1));
        self.prev.set_sensitive(index > 0);
        self.next.set_sensitive(index + 1 < len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recent::demo_entries;
    use Lang::{En, Fr};

    fn settings_rows(readings: &[Levels]) -> Vec<Entry> {
        use crate::recent::Recent;
        use volume_scout_core::{Catalog, IdentityId, Playback};
        use volume_scout_native::Change;
        use volume_scout_observer::{Epoch, Serial};
        let mut recent = Recent::default();
        let mut catalog = Catalog::new([(IdentityId(1), "Zen".into())]).unwrap();
        let opening = PlaybackId(3);
        catalog
            .replace_playbacks(Some(
                (1..=4)
                    .map(|n| Playback {
                        id: PlaybackId(n),
                        identity: Some(IdentityId(1)),
                        gain: Some(1.),
                        ceiling: Some(10.),
                        mute: Some(false),
                        channels: Some(vec![1., 1.]),
                        scope: None,
                    })
                    .collect(),
            ))
            .unwrap();
        for (i, levels) in readings.iter().enumerate() {
            let n = i as u64 + 41;
            recent.observe_event(
                &Change::Props(Serial(33), opening),
                &catalog,
                Epoch(1),
                n,
                |id| {
                    assert_eq!(id, opening);
                    Some((n, levels))
                },
                |_| None,
            );
        }
        recent.entries().into_iter().rev().collect()
    }

    #[test]
    fn reference_readings_retain_both_sides_and_distinguish_tracking_from_changes() {
        let mut reading = Levels {
            gain: Some(1.),
            ceiling: Some(10.),
            mute: Some(false),
            channels: Some(vec![1., 1.]),
            map: Some(vec!["FL".into(), "FR".into()]),
            ..Default::default()
        };
        let mut readings = vec![reading.clone()];
        reading.gain = Some(0.25);
        readings.push(reading.clone());
        reading.mute = Some(true);
        readings.push(reading);
        readings.push(Levels {
            ceiling: Some(0.5),
            ..Default::default()
        });
        readings.push(readings[0].clone());
        let mut reading = readings[0].clone();
        reading.channels = Some(vec![0., 0.5]);
        readings.push(reading.clone());
        reading.map.as_mut().unwrap().reverse();
        readings.push(reading);
        let entries = settings_rows(&readings);
        assert_eq!(entries.len(), 6);
        for (i, entry) in entries.iter().enumerate() {
            let row = Record::live(En, entry);
            let (a, b) = (41 + i, 42 + i);
            assert!(
                row.details
                    .contains(&format!("Playback #3  ·  Reception {b}"))
            );
            assert!(
                row.details
                    .contains(&format!("Before {a} · After {b} · Epoch 1"))
            );
            let filters = (1..=7)
                .filter(|n| row.fields.matches(*n))
                .collect::<Vec<_>>();
            assert_eq!(
                filters,
                [vec![1], vec![4], vec![2, 7], vec![2, 7], vec![5], vec![6]][i]
            );
        }
        let gain = Record::live(En, &entries[0]);
        assert!(gain.search.contains(&gain.cells[0]));
        assert!(gain.search.contains("unmuted") && gain.search.contains("before 41"));
        assert!(
            Record::live(Fr, &entries[0])
                .search
                .contains("sans sourdine")
        );
        let overview = gain.presentation.unwrap();
        assert!(overview.identical.contains(&("Channels", "1× · 1×".into())));
        assert_eq!(
            overview.receipt.supplemental,
            [Supplement {
                name: "Position codes in received order",
                previous: "FL · FR".into(),
                event: None,
            }]
        );
        assert_eq!(
            Record::live(Fr, &entries[1]).cells[3],
            "Sourdine activée\nPlafond inchangé à 10× · Gain inchangé à 0,25×"
        );
        let missing = Record::live(Fr, &entries[2]);
        let event = missing.presentation.as_ref().unwrap();
        assert_eq!(event.title, "Le plafond baisse");
        assert_eq!(
            event.tracking[0].values,
            [
                ("Gain", "0,25×".into()),
                ("Sourdine", "Activée".into()),
                ("Canaux", "1× · 1×".into()),
                ("Positions", "Gauche · Droite".into())
            ]
        );
        assert!(event.identical.is_empty() && event.missing.is_empty());
        assert_eq!(event.receipt.supplemental[0].previous, "FL · FR");
        assert_eq!(
            event.receipt.supplemental[0].event.as_deref(),
            Some("Inconnus")
        );
        assert!(
            missing
                .details
                .contains("Mesure interrompue · Gain, Sourdine, Canaux, Positions")
        );
        let resumed = Record::live(Fr, &entries[3]);
        assert!(
            resumed
                .details
                .contains("Nouvelle référence · Gain, Sourdine, Canaux, Positions")
        );
        let recovery = resumed.presentation.as_ref().unwrap();
        assert_eq!(
            (recovery.receipt.previous, recovery.receipt.event),
            (44, 45)
        );
        assert_eq!(recovery.receipt.supplemental[0].previous, "Inconnus");
        assert_eq!(
            recovery.receipt.supplemental[0].event.as_deref(),
            Some("FL · FR")
        );
        assert!(recovery.tracking[0].values.contains(&("Gain", "1×".into())));
        assert!(resumed.search.contains("gauche 1×"));
        assert!(!resumed.details.contains("0,25×"));
        assert_eq!(resumed.details.matches('→').count(), 1);
        assert!(resumed.cells[3].contains("\n4 mesures de nouveau disponibles"));
        assert!(missing.cells[3].contains("\n4 mesures indisponibles"));
    }

    #[test]
    fn order_and_position_changes_are_visible_before_expanding_the_readings() {
        let make = |values, map: Option<[&str; 2]>| Levels {
            channels: Some(values),
            map: map.map(|pair| pair.map(str::to_owned).to_vec()),
            ..Default::default()
        };
        let front = Some(["FL", "FR"]);
        let entries = settings_rows(&[
            make(vec![0., 0.5], front),
            make(vec![0.5, 0.], Some(["FR", "FL"])),
            make(vec![0.5, 0.], front),
            make(vec![0., 0.], None),
            make(vec![0., 1.], None),
            make(vec![0., 1.], front),
        ]);
        let rows = entries
            .iter()
            .map(|entry| Record::live(Fr, entry))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 5);
        assert!(rows[0].cells[3].contains("Ordre inversé, mêmes niveaux"));
        assert!(rows[1].cells[3].contains("changent de côté"));
        assert_eq!(rows[0].order_by_rank(), Some(false));
        assert_eq!(rows[1].order_by_rank(), Some(true));
        let equal = settings_rows(&[
            make(vec![1., 1.], front),
            make(vec![1., 1.], Some(["FR", "FL"])),
            make(vec![0., 1.], Some(["FL", "FL"])),
        ]);
        // Equal levels follow the known sides. Ambiguous positions do not
        // establish a connection, even when the vector changed too.
        assert_eq!(Record::live(Fr, &equal[0]).order_by_rank(), Some(false));
        assert_eq!(Record::live(Fr, &equal[1]).order_by_rank(), None);
        assert_eq!(
            rows[1].presentation.as_ref().unwrap().compact.as_deref(),
            Some("Les niveaux changent de côté\nGauche 0,5× · Droite 0×")
        );
        assert!(rows[2].presentation.as_ref().unwrap().compact.is_none());
        assert!(rows[1].fields.matches(6) && !rows[1].fields.matches(5));
        assert!(rows[2].cells[3].contains("Suivi interrompu · Positions"));
        assert!(!rows[2].cells[3].contains("Gauche"));
        assert!(rows[3].cells[3].contains("Rang 2 0× → 1×"));
        assert!(rows[3].cells[3].contains("Positions indisponibles"));
        assert!(!rows[3].fields.matches(7));
        assert!(rows[4].cells[3].contains("Suivi repris · Positions"));
        assert!(rows[4].cells[3].contains("Droite 1×") && !rows[4].cells[3].contains('→'));
        let expected = [("Gauche", "0×".to_owned()), ("Droite", "1×".to_owned())];
        assert_eq!(
            rows[4].presentation.as_ref().unwrap().tracking[0].values[..2],
            expected
        );
        let recovered = rows[4].presentation.as_ref().unwrap();
        assert!(
            !recovered
                .identical
                .iter()
                .any(|(name, _)| *name == "Canaux")
        );
        assert_eq!(
            recovered.receipt.supplemental,
            [
                Supplement {
                    name: "Codes de position dans l’ordre reçu",
                    previous: "Inconnus".into(),
                    event: Some("FL · FR".into())
                },
                Supplement {
                    name: "Niveaux inchangés dans l’ordre reçu",
                    previous: "0× · 1×".into(),
                    event: None
                }
            ]
        );
        let mut before = make(vec![0., 1.], None);
        before.gain = Some(1.);
        let mut after = make(vec![0., 1.], Some(["4", "3"]));
        after.gain = Some(0.);
        let baseline = settings_rows(&[before.clone(), after.clone()])
            .pop()
            .unwrap();
        let display = Record::live(En, &baseline).presentation.unwrap();
        assert_eq!(display.receipt.supplemental[1].previous, "0× · 1×");
        assert!(display.baseline.contains(&("Left", "1×".into())));
        // The gain change also retains this pair after tracking expires.
        let mut series = vec![after.clone(), before.clone(), after.clone()];
        before.gain = after.gain;
        for _ in 0..100 {
            series.extend([before.clone(), after.clone()]);
        }
        let expired = settings_rows(&series);
        let retained = Record::live(En, &expired[1]);
        assert!(retained.fields.gain && !retained.fields.settings.tracking);
        let display = retained.presentation.unwrap();
        assert_eq!(display.receipt.supplemental[1].previous, "0× · 1×");
        assert!(display.tracking[0].values.contains(&("Left", "1×".into())));
        let first_levels = settings_rows(&[
            Levels {
                map: Some(vec!["FL".into(), "FR".into()]),
                ..Default::default()
            },
            make(vec![1., 0.], Some(["FR", "FL"])),
        ]);
        let first = Record::live(Fr, &first_levels[0]).presentation.unwrap();
        assert_eq!(first.positions, Some(("FL · FR".into(), "FR · FL".into())));
        assert!(first.tracking.is_empty() && first.channels.is_none());
        assert_eq!(first.baseline, expected);
        // A map can change as levels disappear or resume in reverse order.
        let mut missing = make(vec![], Some(["FR", "FL"]));
        missing.channels = None;
        let burst = settings_rows(&[
            make(vec![1., 1.], front),
            missing.clone(),
            make(vec![0., 1.], front),
            missing,
            make(vec![1., 0.], Some(["FR", "FL"])),
        ]);
        for event in &burst[..3] {
            let display = Record::live(Fr, event).presentation.unwrap();
            assert!(display.positions.is_some() && display.channels.is_none());
        }
        assert_eq!(
            Record::live(Fr, &burst[1]).presentation.unwrap().tracking[0].values[..2],
            expected
        );
        // The tracking quota expires independently. A retained position
        // or gain change still needs the new reference on the same reading.
        for missing_positions in [false, true] {
            let mut known = make(vec![0., 1.], front);
            known.gain = Some(1.);
            let mut gap = known.clone();
            if missing_positions {
                gap.map = None;
                gap.gain = Some(0.5);
            } else {
                gap.channels = None;
                gap.map = Some(vec!["FR".into(), "FL".into()]);
            }
            let mut samples = vec![known.clone(), gap, known.clone()];
            for index in 0..200 {
                known.gain = (index % 2 == 1).then_some(1.);
                samples.push(known.clone());
            }
            let retained = settings_rows(&samples);
            let event = retained.iter().find(|e| e.received == 43).unwrap();
            let row = Record::live(Fr, event);
            assert!(row.fields.matches(if missing_positions { 1 } else { 6 }));
            assert!(!row.fields.matches(7) && !row.search.contains("suivi repris"));
            let display = row.presentation.unwrap();
            assert!(display.channels.is_none());
            assert_eq!(display.tracking[0].values[..2], expected);
            assert!(!display.identical.iter().any(|(key, _)| *key == "Canaux"));
        }
        // A level vector can also return on its own, in reverse order.
        for (map, by_side) in [(["4", "3"], true), (["FL", "FL"], false)] {
            let levels = |channels| Levels {
                map: Some(map.map(str::to_owned).to_vec()),
                channels,
                ..Default::default()
            };
            let events = settings_rows(&[
                levels(Some(vec![0., 1.])),
                levels(None),
                levels(Some(vec![1., 0.])),
            ]);
            let row = Record::live(Fr, &events[1]);
            let reference = &row.presentation.as_ref().unwrap().tracking[0].values;
            if by_side {
                assert_eq!(reference, &expected);
            } else {
                assert_eq!(reference, &[("Canaux", "1× · 0×".into())]);
            }
            assert!(!row.cells[3].contains('→'));
        }
    }

    #[test]
    fn channel_permutation_keeps_its_meaning_after_position_filter_expiry() {
        let first = Levels {
            channels: Some(vec![0., 0.5]),
            map: Some(vec!["FL".into(), "FR".into()]),
            ..Default::default()
        };
        let mut current = first.clone();
        current.channels.as_mut().unwrap().reverse();
        let mut readings = vec![first];
        // The first permutation preserves levels by side. The next 200
        // change only positions, expiring that category on the first row.
        for _ in 0..=200 {
            current.map.as_mut().unwrap().reverse();
            readings.push(current.clone());
        }
        let entries = settings_rows(&readings);
        let rows = entries
            .iter()
            .map(|e| Rc::new(Record::live(Fr, e)))
            .collect::<Vec<_>>();
        let (counts, channels) = matching(&rows, None, "", 5);
        assert_eq!(counts, [201, 0, 0, 0, 0, 1, 200, 0]);
        let [event] = channels.as_slice() else {
            panic!("expected one vector change")
        };
        assert!(event.key == Key::Change(42, PlaybackId(3)));
        assert!(!event.fields.matches(6));
        assert_eq!(event.order_by_rank(), Some(false));
        assert!(event.cells[3].contains("Ordre inversé, mêmes niveaux"));
        let display = event.presentation.as_ref().unwrap();
        assert!(display.channels.as_ref().unwrap().order.is_some());
        assert_eq!(
            display.receipt.supplemental,
            [Supplement {
                name: "Codes de position dans l’ordre reçu",
                previous: "FL · FR".into(),
                event: Some("FR · FL".into())
            }]
        );

        // Conversely, losing the channel filter must not turn the same
        // crossing into two straight arrows on the remaining position row.
        readings.truncate(2);
        let mut current = readings[1].clone();
        for _ in 0..200 {
            current.channels.as_mut().unwrap().reverse();
            readings.push(current.clone());
        }
        let entries = settings_rows(&readings);
        let event = Record::live(Fr, &entries[0]);
        assert!(event.key == Key::Change(42, PlaybackId(3)));
        assert!(event.fields.matches(6) && !event.fields.matches(5));
        assert_eq!(event.order_by_rank(), Some(false));
    }

    #[test]
    fn order_changes_without_levels_still_name_positions() {
        let a = Levels {
            map: Some(vec!["FL".into(), "FR".into()]),
            ..Default::default()
        };
        let mut b = a.clone();
        b.map.as_mut().unwrap().reverse();
        let entries = settings_rows(&[a, b]);
        assert_eq!(entries.len(), 1);
        let row = Record::live(Fr, &entries[0]);
        assert_eq!(row.cells[3], "Positions modifiées");
        assert!(row.fields.matches(6) && !row.fields.matches(5));
        let display = row.presentation.unwrap();
        assert_eq!(
            display.positions,
            Some(("FL · FR".into(), "FR · FL".into()))
        );
        assert!(display.receipt.supplemental.is_empty());

        let surround = |names: [&str; 3], value| Levels {
            map: Some(names.map(String::from).to_vec()),
            channels: Some(vec![1., 1., value]),
            ..Default::default()
        };
        let entries = settings_rows(&[
            surround(["FL", "FR", "FC"], 1.),
            surround(["FR", "FL", "FC"], 0.5),
        ]);
        let row = Record::live(En, &entries[0]);
        assert!(row.fields.matches(6) && row.fields.matches(5));
        assert!(
            row.cells[3].contains("Positions changed")
                && row.cells[3].contains("Index 3 1× → 0.5×")
        );
        assert!(!row.cells[3].contains("Left"));
    }

    #[test]
    fn mixed_reception_counts_once_and_keeps_context_under_each_filter() {
        let a = Levels {
            gain: Some(1.),
            ceiling: Some(10.),
            mute: Some(false),
            channels: Some(vec![0., 1.]),
            map: Some(vec!["FL".into(), "FR".into()]),
            ..Default::default()
        };
        let b = Levels {
            gain: Some(0.),
            ceiling: Some(0.),
            mute: Some(true),
            channels: Some(vec![1., 0.]),
            ..a.clone()
        };
        let c = Levels {
            gain: Some(1.),
            ..b.clone()
        };
        let entries = settings_rows(&[a, b.clone(), b, c]);
        let rows = entries
            .iter()
            .map(|e| Rc::new(Record::live(Fr, e)))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert_eq!(matching(&rows, None, "zen", 0).0, [2, 2, 1, 0, 1, 1, 0, 0]);
        for filter in [1, 2, 4, 5] {
            let (counts, shown) = matching(&rows, None, "réception 42", filter);
            assert_eq!(counts, [1, 1, 1, 0, 1, 1, 0, 0]);
            assert_eq!(shown.len(), 1);
            let caption = &shown[0].cells[3];
            for part in [
                "Gain et plafond à 0×",
                "Sourdine activée",
                "Gauche 0× → 1×",
                "Droite 1× → 0×",
            ] {
                assert!(caption.contains(part), "{caption}");
            }
            assert!(shown[0].details.contains("Gain   1× → 0×"));
            assert!(shown[0].details.contains("Plafond de mixage   10× → 0×"));
        }
        assert_eq!(
            rows[0].presentation.as_ref().unwrap().compact.as_deref(),
            Some("Gain et plafond à 0× · En sourdine\nGauche 0× → 1× · Droite 1× → 0×")
        );
        assert_eq!(rows[1].cells[1], "Flux #3");
        assert!(rows[1].cells[3].contains("Gain 0× → 1×\nSourdine maintenue · Plafond à 0×"));
        assert!(rows[1].details.contains("Avant 43 · Après 44"));
    }

    #[test]
    fn mixed_rank_and_gain_keep_both_results_without_positions() {
        let events = settings_rows(&[(1., 1.), (0.5, 0.)].map(|(gain, second)| Levels {
            gain: Some(gain),
            channels: Some(vec![1., second]),
            ..Default::default()
        }));
        for (lang, gain, rank, unknown) in [
            (
                Fr,
                "Gain 1× → 0,5×",
                "Rang 2 1× → 0×",
                "Positions indisponibles",
            ),
            (
                En,
                "Gain 1× → 0.5×",
                "Index 2 1× → 0×",
                "Positions unavailable",
            ),
        ] {
            let rows = [Rc::new(Record::live(lang, &events[0]))];
            for filter in [0, 1, 5] {
                let (_, shown) = matching(&rows, None, "", filter);
                let caption = &shown[0].cells[3];
                assert!(caption.starts_with(gain), "{caption}");
                assert!(
                    caption.contains(rank) && caption.contains(unknown),
                    "{caption}"
                );
            }
        }
    }

    #[test]
    fn mixed_event_retains_comparison_evidence_under_each_filter() {
        let first = Levels {
            gain: Some(1.),
            ceiling: Some(10.),
            mute: Some(false),
            channels: Some(vec![0., 0.5]),
            map: Some(vec!["FL".into(), "FR".into()]),
            ..Default::default()
        };
        let second = Levels {
            gain: Some(0.),
            ceiling: Some(0.),
            mute: Some(true),
            channels: Some(vec![0.5, 0.]),
            map: Some(vec!["FR".into(), "FL".into()]),
            ..Default::default()
        };
        let last = Levels {
            gain: Some(1.),
            ..second.clone()
        };
        let events = settings_rows(&[first.clone(), second.clone(), second.clone(), last]);
        let rows = events
            .iter()
            .map(|entry| Rc::new(Record::live(En, entry)))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        for filter in [1, 2, 4, 5, 6] {
            let (_, shown) = matching(&rows, None, "#3", filter);
            assert!(Rc::ptr_eq(&shown[0], &rows[0]));
            let display = shown[0].presentation.as_ref().unwrap();
            assert!(display.identical.is_empty());
            assert_eq!(display.title, "5 settings changed together");
            assert!(shown[0].cells[3].contains("Order reversed, same levels"));
            assert!(display.channels.as_ref().unwrap().order.is_some());
            assert_eq!(
                display.receipt.supplemental[0].event.as_deref(),
                Some("FR · FL")
            );
        }
        let mut readings = vec![first, second.clone()];
        for index in 0..200 {
            let mut next = second.clone();
            next.channels = Some(vec![if index % 2 == 0 { 1. } else { 0. }, 0.]);
            readings.push(next);
        }
        let expired = settings_rows(&readings);
        let retained = Record::live(En, &expired[0]);
        assert!(!retained.fields.matches(5) && retained.fields.matches(6));
        let display = retained.presentation.unwrap();
        assert!(display.channels.is_some() && display.positions.is_some());
        assert_eq!(display.title, "Several settings changed together");

        let gain = rows[1].presentation.as_ref().unwrap();
        assert_eq!(
            gain.identical,
            [
                ("Ceiling", "0×".into()),
                ("Mute", "On".into()),
                ("Channels", "0.5× · 0×".into()),
                ("Positions", "Right · Left".into())
            ]
        );
        assert!(rows[1].details.contains("Before 43 · After 44"));
    }

    #[test]
    fn inspector_distinguishes_tiny_changes_and_never_infers_mute_or_cause() {
        let event = settings_rows(&[10., 0.5].map(|ceiling| Levels {
            gain: Some(0.5),
            ceiling: Some(ceiling),
            mute: Some(false),
            channels: Some(vec![1., 1.]),
            ..Default::default()
        }));
        let row = Record::live(Fr, &event[0]);
        let overview = row.presentation.unwrap();
        assert_eq!(overview.title, "Le plafond baisse");
        assert_eq!(
            overview.identical,
            [
                ("Gain", "0,5×".into()),
                ("Sourdine", "Désactivée".into()),
                ("Canaux", "1× · 1×".into())
            ]
        );
        assert_eq!(overview.missing, [("Positions", "Inconnues")]);
        let receipt = &overview.receipt;
        assert_eq!(
            (receipt.previous, receipt.event, receipt.connection),
            (41, 42, 1)
        );
        assert!(!receipt.gap());
        assert!(receipt.supplemental.is_empty());
        let date = glib::DateTime::from_local(2026, 12, 9, 10, 0, 0.).unwrap();
        let comparison = event[0].comparison.as_ref().unwrap();
        let mut long = Receipt::new(En, comparison, Some(&date));
        assert_eq!(long.date, "December 9, 2026");
        long.event = u64::MAX;
        assert!(long.gap());
        long.previous = u64::MAX - 1;
        assert!(!long.gap());
        assert_eq!(
            Receipt::new(Fr, comparison, Some(&date)).date,
            "9 décembre 2026"
        );
        assert_eq!(Receipt::new(Fr, comparison, None).date, "Inconnue");
        assert!(row.search.contains("avant 41") && row.search.contains("nº 42"));
        let rows = settings_rows(&[0.25001, 0.25002, 0.].map(|gain| Levels {
            gain: Some(gain),
            mute: (gain == 0.).then_some(false),
            ..Default::default()
        }));
        let row = Record::live(Fr, &rows[0]);
        assert_eq!(row.cells[3], "Gain 0,25001× → 0,25002×");
        assert!(
            row.presentation
                .unwrap()
                .missing
                .contains(&("Sourdine", "Inconnue"))
        );
        assert!(row.details.contains("Origine inconnue"));
        assert!(row.search.contains("zen") && row.search.contains("#3"));
        let row = Record::live(En, &rows[1]);
        assert!(row.details.contains("→ 0×") && row.search.contains("unmuted"));
        assert!(row.details.contains("Origin unknown"));
    }

    #[test]
    fn imported_rows_keep_typed_keys_separate_from_their_titles() {
        let entry = HistoryEntry {
            key: HistoryKey::AppName("A&B".into()),
            title: "Chromium".into(),
            gain: Some(0.35),
            mute: Some(true),
        };
        let row = Record::imported(En, 0, &entry);
        assert!(row.details.contains("Historical gain   0.35×  ·  Muted"));
        assert!(row.details.contains("application.name:A&B"));
        let facts = row.imported.as_ref().unwrap();
        assert_eq!(facts.key, "application.name:A&B");
        assert_eq!(facts.gain, "0.35×");
        assert_eq!(facts.mute, "Muted");
        assert!(row.cells[0].is_empty() && row.cells[1].is_empty());
        assert!(row.search.contains("application.name:a&b"));
        assert!(!row.details.contains("Playback"));
        assert!(row.key != Key::Change(0, PlaybackId(1)));
    }

    #[test]
    fn hash_number_matches_only_the_live_opening_in_scope_and_counts() {
        let mut e = settings_rows(&[1., 0.25].map(|gain| Levels {
            gain: Some(gain),
            ..Default::default()
        }))
        .pop()
        .unwrap();
        let scope = e.app.unwrap();
        let overflow = "#18446744073709551616";
        e.remap_demo_opening(PlaybackId(1));
        let first = Rc::new(Record::live(Fr, &e));
        e.remap_demo_opening(PlaybackId(11));
        e.label = format!("Zen #4 {overflow}").into();
        let second = Rc::new(Record::live(Fr, &e));
        let rows = [first, second];
        for app in [None, Some(scope)] {
            for query in ["#1", "  #01  "] {
                let (counts, shown) = matching(&rows, app, query, 1);
                assert_eq!(counts, [1, 1, 0, 0, 0, 0, 0, 0]);
                assert!(shown[0].key == rows[0].key);
            }
            assert!(matching(&rows, app, "#11", 0).1[0].key == rows[1].key);
            for query in ["#4", "#42", overflow] {
                let (counts, shown) = matching(&rows, app, query, 0);
                assert_eq!(counts, [0; 8]);
                assert!(shown.is_empty());
            }
            for query in ["4", "Zen", "Réception 42", "#"] {
                assert_eq!(matching(&rows, app, query, 0).1.len(), 2);
            }
            assert_eq!(matching(&rows, app, "Zen #4", 0).1.len(), 1);
        }
        let imported = HistoryEntry {
            key: HistoryKey::AppName(overflow.into()),
            title: "Session #11".into(),
            gain: None,
            mute: None,
        };
        let imports = [Rc::new(Record::imported(En, 0, &imported))];
        for query in ["#1", overflow] {
            assert_eq!(matching(&imports, None, query, 0).1.len(), 1);
        }
    }

    #[test]
    fn unchanged_settings_refer_to_the_selected_reception() {
        let readings = [
            (1., 10., false),
            (0.25, 10., false),
            (0., 0., true),
            (1., 0., true),
            (1., 10., false),
        ]
        .map(|(gain, ceiling, mute)| Levels {
            gain: Some(gain),
            ceiling: Some(ceiling),
            mute: Some(mute),
            ..Default::default()
        });
        let entries = settings_rows(&readings);
        for (lang, plain, muted, alias) in [
            (
                Fr,
                "À cette réception : plafond de 10× · Sans sourdine",
                "À cette réception : en sourdine · plafond de 0×",
                "toujours en sourdine",
            ),
            (
                En,
                "At this reception: ceiling 10× · Unmuted",
                "At this reception: muted · ceiling 0×",
                "still muted",
            ),
        ] {
            let selected = Rc::new(Record::live(lang, &entries[2]));
            let earlier = Record::live(lang, &entries[0]);
            let later = Rc::new(Record::live(lang, &entries[3]));
            assert!(earlier.search.contains(&plain.to_lowercase()));
            assert!(selected.search.contains(&muted.to_lowercase()));
            assert!(!selected.cells[3].to_lowercase().contains(alias));
            let shown = [later, selected.clone()];
            assert_eq!(selection(&shown, Some(selected.key), false), Some(1));
            assert_eq!(matching(&shown, None, alias, 0).1.len(), 1);
        }
    }

    #[test]
    fn journal_scope_restores_window_and_import_independently() {
        let e = settings_rows(&[1., 0.].map(|gain| Levels {
            gain: Some(gain),
            ..Default::default()
        }))
        .pop()
        .unwrap();
        let id = e.app.unwrap();
        let mut routes = Routes::default();
        routes.page().query = "Zen".into();
        routes.page().filter = 1;
        routes.page().selected = Some(Key::of(&e));
        routes.page().oldest_first = true;
        routes.page().offset = 180.;
        routes.imported = true;
        assert!(routes.page().query.is_empty());
        routes.page().query = "Song".into();
        routes.page().selected = Some(Key::Import(6));
        routes.open(id, Some(PlaybackId(11)));
        assert!(!routes.is_imported() && routes.app() == Some(id));
        assert_eq!(routes.page().query, "#11");
        assert_eq!(routes.page().filter, 0);
        assert!(routes.page().selected.is_none());
        routes.open(id, None);
        assert!(routes.page().query.is_empty());
        routes.journal = None;
        assert!(routes.is_imported() && routes.app().is_none());
        assert_eq!(routes.page().query, "Song");
        assert!(routes.page().selected == Some(Key::Import(6)));
        routes.imported = false;
        assert_eq!(routes.page().query, "Zen");
        assert!(routes.page().selected == Some(Key::of(&e)));
        assert!(routes.page().oldest_first);
        assert_eq!(routes.page().offset, 180.);
        assert_eq!(routes.page().filter, 1);

        // Back to Home hides the global page before the next frame.
        // Another journal can open before GTK restores either adjustment.
        let restore = ScrollRestore::default();
        assert!(restore.request(routes.page().offset));
        routes.page().offset = restore.saved(0.);
        routes.open(id, Some(PlaybackId(12)));
        assert!(!restore.request(routes.page().offset));
        assert_eq!(restore.tick(), None);
        routes.journal = None;
        assert!(!restore.request(routes.page().offset));
        assert_eq!(restore.tick(), None);
        assert_eq!(restore.saved(0.), 180.);
        assert_eq!(restore.tick(), Some(180.));
        assert_eq!(restore.saved(240.), 240.);
    }

    #[test]
    fn scoped_history_uses_application_ids_even_for_identical_labels() {
        use volume_scout_core::{Catalog, IdentityId};
        let catalog = Catalog::new([
            (IdentityId(1), "Radio".into()),
            (IdentityId(2), "Radio".into()),
        ])
        .unwrap();
        let mut apps = catalog.applications();
        let a = apps.next().unwrap();
        let b = apps.next().unwrap();
        let mut e = demo_entries().pop().unwrap();
        e.label = a.label.into();
        e.app = Some(a.id);
        let row = Record::live(En, &e);
        let rows = [Rc::new(Record::live(En, &e))];
        assert_eq!(matching(&rows, Some(a.id), "radio", 0).0[0], 1);
        assert_eq!(matching(&rows, Some(b.id), "radio", 0).0[0], 0);
        assert_eq!(matching(&rows, Some(a.id), "missing", 0).0[0], 0);
        assert!(row.in_scope(Some(a.id)));
        assert!(!row.in_scope(Some(b.id)));
        assert!(row.in_scope(None));
        let exact = format!("#{}", e.opening.0);
        let expected = Some(format!("{} · Playback #{}", a.label, e.opening.0));
        assert_eq!(common_identity(None, &exact, &rows), expected);
        assert_eq!(common_identity(Some(a.id), "", &rows), expected);
        assert_eq!(common_identity(Some(a.id), "Radio", &rows), expected);
        assert!(common_identity(None, "", &rows).is_none());
        assert!(common_identity(Some(a.id), "", &[]).is_none());
        let mut other = e.clone();
        other.opening = PlaybackId(e.opening.0 + 1);
        other.received += 1;
        let openings = [rows[0].clone(), Rc::new(Record::live(En, &other))];
        assert!(common_identity(Some(a.id), "", &openings).is_none());
        let (_, subset) = matching(&openings, Some(a.id), &exact, 0);
        assert_eq!(common_identity(Some(a.id), &exact, &subset), expected);
        assert!(common_identity(None, "Radio", &rows).is_none());
        // Simulate a burst, the next filtered subset, and a late rename.
        e.app = Some(b.id);
        e.received += 1;
        let burst = [rows[0].clone(), Rc::new(Record::live(En, &e))];
        assert!(common_identity(None, &exact, &burst).is_none());
        assert!(common_identity(Some(a.id), "", &burst).is_none());
        assert!(common_identity(None, &exact, &burst[1..]).is_some());
        e.app = Some(a.id);
        e.label = "Radio 2".into();
        let renamed = [rows[0].clone(), Rc::new(Record::live(En, &e))];
        assert!(common_identity(None, &exact, &renamed).is_none());
        assert!(common_identity(Some(a.id), "", &renamed).is_none());
        e.app = None;
        assert!(!Record::live(En, &e).in_scope(Some(a.id)));
        let imported = HistoryEntry {
            key: HistoryKey::AppName("Radio".into()),
            title: b.label.into(),
            gain: Some(0.5),
            mute: None,
        };
        assert!(!Record::imported(En, 0, &imported).in_scope(Some(b.id)));
    }

    #[test]
    fn one_reception_can_match_either_filter_then_only_the_surviving_field() {
        let mut entry = settings_rows(&[(1., 10.), (0., 0.5)].map(|(gain, ceiling)| Levels {
            gain: Some(gain),
            ceiling: Some(ceiling),
            ..Default::default()
        }))
        .pop()
        .unwrap();
        let both = Record::live(Fr, &entry);
        assert!(both.fields.matches(1) && both.fields.matches(2));
        assert!(both.details.contains("Gain   1× → 0×"));
        assert!(both.details.contains("Plafond de mixage   10× → 0,5×"));
        assert!(both.search.contains("plafond"));
        entry.gain = None;
        let ceiling = Record::live(En, &entry);
        assert!(both.key == ceiling.key && both.fields != ceiling.fields);
        assert!(!ceiling.fields.matches(1) && ceiling.fields.matches(2));
        assert_eq!(ceiling.cells[3], "Ceiling 10× → 0.5×");
        assert!(!ceiling.search.contains("gain"));
        assert!(ceiling.details.contains("Mixing ceiling"));
        let expected = [Supplement {
            name: "Gain",
            previous: "1×".into(),
            event: Some("0×".into()),
        }];
        assert_eq!(ceiling.presentation.unwrap().receipt.supplemental, expected);
        let initial = Levels {
            gain: Some(1.),
            ceiling: Some(10.),
            ..Default::default()
        };
        let later = Levels {
            gain: Some(0.),
            ceiling: Some(0.5),
            ..Default::default()
        };
        let mut levels = vec![initial, later.clone()];
        for i in 0..200 {
            levels.push(Levels {
                gain: Some(if i % 2 == 0 { 1. } else { 0. }),
                ..later.clone()
            });
        }
        let first = Record::live(En, &settings_rows(&levels)[0]);
        assert!(!first.fields.gain && first.fields.ceiling && !first.search.contains("gain"));
        assert_eq!(first.presentation.unwrap().receipt.supplemental, expected);

        let mut mixed = settings_rows(&[
            Levels {
                gain: Some(1.),
                ceiling: Some(10.),
                mute: Some(false),
                channels: Some(vec![0., 1.]),
                map: Some(vec!["3".into(), "4".into()]),
                floor: Some(0.),
                locked: Some(false),
                soft_mute: Some(true),
                ..Default::default()
            },
            Levels {
                gain: Some(0.),
                ceiling: Some(0.5),
                mute: Some(true),
                channels: Some(vec![1., 0.]),
                map: Some(vec!["4".into(), "3".into()]),
                floor: Some(0.),
                locked: Some(true),
                soft_channels: Some(vec![0., 0.1234567]),
                ..Default::default()
            },
        ])
        .pop()
        .unwrap();
        mixed.ceiling = None;
        mixed.settings = Settings::default();
        let retained = Record::live(En, &mixed);
        assert!(
            !retained.fields.matches(2)
                && !retained.fields.matches(4)
                && !retained.fields.matches(5)
                && !retained.fields.matches(6)
        );
        let display = retained.presentation.unwrap();
        let actual = display
            .receipt
            .supplemental
            .iter()
            .map(|x| (x.name, x.previous.as_str(), x.event.as_deref()))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            [
                ("Position codes in received order", "3 · 4", Some("4 · 3")),
                ("Ceiling", "10×", Some("0.5×")),
                ("Mute", "Off", Some("On")),
                ("Channels", "0× · 1×", Some("1× · 0×")),
                ("Floor", "0×", None),
                ("Volume lock", "Off", Some("On")),
                ("Software mute", "On", Some("Unknown")),
                ("Software channels", "Unknown", Some("0× · 0.1234567×")),
            ]
        );
        assert!(!retained.search.contains("ceiling") && !retained.search.contains("0.1234567"));
    }

    #[test]
    fn links_keep_the_receipt_and_break_when_search_hides_both_markers() {
        use volume_scout_observer::{Connections, Coverage};
        let empty = Connections {
            coverage: Coverage::Ready,
            destinations: vec![],
        };
        let mut entry = demo_entries().pop().unwrap();
        entry.gain = None;
        entry.received = 301;
        entry.marker = Some(Marker::Interrupted);
        entry.interrupted_at = Some(301);
        let interrupted = Record::live(Fr, &entry);
        assert!(interrupted.fields.matches(3) && !interrupted.fields.matches(1));
        assert!(interrupted.details.contains("Réception 301"));
        assert!(!interrupted.details.contains("Aucune liaison visible"));
        entry.received = 302;
        entry.resumed_at = Some(302);
        entry.marker = Some(Marker::Resumed(empty.clone()));
        let resumed = Record::live(Fr, &entry);
        assert_eq!(filter_names(Fr)[7], "Suivi des réglages");
        assert_eq!(filter_names(En)[7], "Settings tracking");
        assert!(!interrupted.fields.matches(7));
        assert!(resumed.fields.matches(3) && !resumed.fields.matches(7));
        assert!(resumed.details.contains("Aucune liaison visible"));
        assert!(!resumed.details.contains("Avant"));
        let frame = crate::demo::Demo::new(En).take().unwrap();
        let mut mixed = frame
            .snapshot
            .connections
            .into_values()
            .find(|view| view.destinations.len() == 1 && view.destinations[0].links.len() == 2)
            .unwrap();
        mixed.destinations[0].links[0].state = volume_scout_observer::LinkState::Unknown;
        entry.marker = Some(Marker::Resumed(mixed));
        for (lang, query) in [
            (Fr, "Observé · États différents"),
            (En, "Observed · Mixed states"),
        ] {
            let row = Rc::new(Record::live(lang, &entry));
            assert!(row.details.contains(query));
            assert_eq!(matching(&[row], None, query, 3).1.len(), 1);
        }
        entry.received = 304;
        entry.marker = None;
        entry.path = Some((empty.clone(), empty));
        let change = Record::live(Fr, &entry);
        let query = "réception 304";
        assert!(!interrupted.search.contains(query) && !resumed.search.contains(query));
        assert!(change.search.contains(query) && change.fields.matches(3));
        assert!(change.cells[3].contains("Après reprise"));
        assert!(change.details.contains("réception 301"));
        assert!(change.details.contains("réception 302"));
        let en = Record::live(En, &entry);
        assert!(en.details.contains("Reception 304"));
        assert!(en.details.contains("Observation interrupted at 301"));
        assert!(en.details.contains("Resumed at 302"));
        // A technical withdrawal can correct the recovery number in place.
        entry.resumed_at = Some(303);
        let repaired = Record::live(En, &entry);
        assert!(repaired.key == en.key && repaired.fields != en.fields);
        assert!(repaired.details.contains("Resumed at 303"));
        assert!(!repaired.search.contains("resumed at 302"));
        // The original recovery may be withdrawn after the first safe
        // comparison has itself expired. Never keep stale cached details.
        entry.resumed_at = None;
        let redacted = Record::live(En, &entry);
        assert!(redacted.key == en.key && redacted.fields != en.fields);
        assert!(redacted.cells[3].contains("After resumption"));
        assert!(redacted.details.contains("Observation interrupted at 301"));
        assert!(!redacted.details.contains("Resumed at 302"));
    }

    #[test]
    fn simultaneous_path_rows_have_distinct_cache_and_selection_keys() {
        use volume_scout_observer::{Connections, Coverage};
        let empty = Connections {
            coverage: Coverage::Ready,
            destinations: Vec::new(),
        };
        let mut entry = demo_entries().pop().unwrap();
        entry.gain = None;
        entry.path = Some((empty.clone(), empty));
        let first = Rc::new(Record::live(En, &entry));
        entry.opening = PlaybackId(entry.opening.0 + 1);
        let second = Rc::new(Record::live(Fr, &entry));
        assert!(first.key != second.key);
        assert!(first.fields.matches(3) && !first.fields.matches(1));
        assert!(second.search.contains("liaisons") && !second.search.contains("sourdine"));
        let rows = [second.clone(), first.clone()];
        assert_eq!(selection(&rows, Some(first.key), false), Some(1));
        assert_eq!(selection(&rows[..1], Some(first.key), false), None);
        assert_eq!(selection(&rows[1..], Some(second.key), false), None);
        assert_eq!(selection(&rows, None, false), Some(0));
    }
}
