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

fn values(lang: Lang, levels: &Levels) -> String {
    let number = |n: Option<f64>| n.map_or_else(|| lang.level(None), |n| exact(lang, n));
    let vector = |v: &[f64]| {
        v.iter()
            .map(|n| exact(lang, *n))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let channels = levels
        .channels
        .as_deref()
        .map_or_else(|| lang.tr("unknown", "inconnus").to_owned(), vector);
    let positions = levels.map.as_ref().map_or_else(
        || lang.tr("unknown", "inconnues").to_owned(),
        |labels| {
            labels
                .iter()
                .map(|s| s.replace(char::is_control, " "))
                .collect::<Vec<_>>()
                .join(" · ")
        },
    );
    let mut text = format!(
        "Gain {} · {} {} · {}\n{}  {channels}\nPositions  {positions}",
        number(levels.gain),
        lang.tr("Ceiling", "Plafond"),
        number(levels.ceiling),
        mute(lang, levels.mute),
        lang.tr("Channels", "Canaux")
    );
    if let Some(floor) = levels.floor {
        text.push_str(&format!(
            "\n{} {}",
            lang.tr("Floor", "Plancher"),
            exact(lang, floor)
        ));
    }
    if let Some(locked) = levels.locked {
        text.push_str(if locked {
            lang.tr("\nVolume locked", "\nVolume verrouillé")
        } else {
            lang.tr("\nVolume unlocked", "\nVolume déverrouillé")
        });
    }
    if let Some(state) = levels.soft_mute {
        text.push_str(&format!(
            "\n{} · {}",
            lang.tr("Software", "Logiciel"),
            mute(lang, Some(state))
        ));
    }
    if let Some(v) = &levels.soft_channels {
        text.push_str(&format!(
            "\n{}  {}",
            lang.tr("Software channels", "Canaux logiciels"),
            vector(v)
        ));
    }
    text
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
    // Index the actual changes and references, not the repeated field
    // headings in both readings. Preserve searches for the current mute.
    let summary_end = details.len();
    for (label, reading) in [
        (lang.tr("Before", "Avant"), before),
        (lang.tr("After", "Après"), after),
    ] {
        details.push_str(&format!(
            "\n{label} · {} {}\n{}",
            lang.tr("Reception", "Réception"),
            reading.received,
            values(lang, &reading.levels)
        ));
    }
    let references = details.len();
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
    format!(
        "{} {} {}",
        &details[..summary_end],
        &details[references..],
        mute(lang, after.levels.mute)
    )
}

impl Record {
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
            details.push_str(&format!(" · {timestamp}"));
            let display = Presentation::new(lang, c, Fields::of(e), &mut terms);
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
    lang: Lang,
    source: Box,
    restoring: Cell<bool>,
    list_restore: ScrollRestore,
    detail_restore: ScrollRestore,
    controls: Box,
    reveal: Button,
    reset: Button,
    filters: FlowBox,
    buttons: [ToggleButton; 8],
    scope: Label,
    search: SearchEntry,
    summary: Label,
    order: Button,
    split: adw::NavigationSplitView,
    returning: Cell<bool>,
    list: ListBox,
    scroll: ScrolledWindow,
    empty: Label,
    inspector: Box,
    display: Inspector,
    reading: ScrolledWindow,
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

fn journal_row(record: &Record) -> Box {
    let line = Box::new(Orientation::Horizontal, 9);
    line.set_margin_start(9);
    line.set_margin_end(9);
    line.set_margin_top(8);
    line.set_margin_bottom(8);
    let [time, id, title, summary] = &record.cells;
    let content = Box::new(Orientation::Vertical, 3);
    content.set_hexpand(true);
    let name = Label::builder()
        .label(title)
        .xalign(0.)
        .single_line_mode(true)
        .ellipsize(pango::EllipsizeMode::End)
        .hexpand(true)
        .build();
    name.set_widget_name("history-app");
    name.set_tooltip_text(Some(title));
    if let Some(imported) = &record.imported {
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
        ("network-wired-symbolic", "vs-links")
    } else if f.settings.tracking {
        ("dialog-information-symbolic", "vs-tracking")
    } else if (1..=6).filter(|n| f.matches(*n)).count() > 1 {
        ("view-grid-symbolic", "vs-mixed")
    } else if f.settings.mute {
        ("audio-volume-muted-symbolic", "vs-mute")
    } else if f.ceiling {
        ("go-top-symbolic", "vs-ceiling")
    } else if f.settings.map || f.settings.channels {
        ("audio-speakers-symbolic", "vs-channels")
    } else {
        ("audio-volume-high-symbolic", "vs-gain")
    };
    let icon = gtk4::Image::from_icon_name(symbol);
    icon.add_css_class("vs-badge");
    icon.add_css_class(tone);
    icon.set_valign(gtk4::Align::Start);
    line.append(&icon);
    let identity = Box::new(Orientation::Horizontal, 7);
    identity.add_css_class("caption");
    let clock = Label::new(Some(time));
    clock.set_widget_name("history-time");
    clock.add_css_class("numeric");
    let opening = Label::builder()
        .label(id)
        .ellipsize(pango::EllipsizeMode::Middle)
        .build();
    opening.set_widget_name("history-opening");
    opening.add_css_class("vs-opening");
    identity.append(&clock);
    identity.append(&name);
    identity.append(&opening);
    content.append(&identity);
    let caption = Label::builder()
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.)
        .build();
    caption.set_widget_name("history-summary");
    if let Some((main, note)) = summary.split_once('\n').filter(|_| !f.path) {
        caption.set_markup(&format!(
            "<b>{}</b>\n<small>{}</small>",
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
        .vs-history .vs-filters button { padding: 5px 9px; border-radius: 18px; min-height: 21px; }
        .vs-history .vs-filters button:checked { background: @accent_bg_color; color: @accent_fg_color; }
        .vs-history .vs-filters flowboxchild { padding: 2px; }
        .vs-history .vs-badge { padding: 7px; border-radius: 10px; }
        .vs-history .vs-opening { padding: 1px 5px; border-radius: 5px; font-weight: 600; }
        .vs-history .vs-opening, .vs-history .vs-gain, .vs-history .vs-links { background-color: alpha(@accent_bg_color, 0.14); }
        .vs-history .vs-channels, .vs-history .vs-mixed { background-color: alpha(#8184dc, 0.17); }
        .vs-history .vs-tracking, .vs-history .vs-mute { background-color: alpha(#e69a37, 0.16); }
        .vs-history .vs-ceiling { background-color: alpha(currentColor, 0.06); }
        .vs-history .vs-block { border-radius: 10px; padding: 8px 10px; }
        .vs-history .vs-journal row:selected { background-color: alpha(@accent_bg_color, 0.15); color: @window_fg_color; box-shadow: inset 3px 0 @accent_bg_color; }
        .vs-history .vs-journal row:selected:focus-visible { outline: 2px solid @accent_bg_color; outline-offset: -2px; }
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
        root.set_margin_top(10);
        root.set_margin_bottom(10);
        root.set_margin_start(12);
        root.set_margin_end(12);
        style(&root);
        let top = Box::new(Orientation::Horizontal, 8);
        let source = Box::new(Orientation::Horizontal, 0);
        source.add_css_class("linked");
        let window = ToggleButton::with_label(lang.tr("Window", "Fenêtre"));
        window.set_widget_name("history-window");
        let archive = ToggleButton::with_label(lang.tr("Imported", "Importé"));
        archive.set_group(Some(&window));
        archive.set_widget_name("history-import");
        window.set_active(true);
        source.append(&window);
        source.append(&archive);
        let controls = Box::new(Orientation::Vertical, 3);
        let filters = FlowBox::builder()
            .selection_mode(SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(8)
            .build();
        filters.add_css_class("vs-filters");
        let buttons = FILTERS.map(|name| {
            let button = ToggleButton::new();
            button.set_widget_name(&format!("history-filter-{name}"));
            button.add_css_class("flat");
            button.add_css_class("caption");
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
        let scope = Label::builder()
            .xalign(0.)
            .single_line_mode(true)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        scope.add_css_class("title-3");
        top.append(&scope);
        top.append(&source);
        root.append(&top);
        controls.append(&search);
        controls.append(&filters);
        root.append(&controls);

        let info = Box::new(Orientation::Horizontal, 6);
        let summary = Label::builder().xalign(0.).wrap(true).hexpand(true).build();
        summary.add_css_class("caption");
        summary.add_css_class("dim-label");
        let order = Button::new();
        order.set_widget_name("history-sort");
        order.add_css_class("flat");
        order.add_css_class("caption");
        info.append(&summary);
        info.append(&order);
        info.set_margin_start(10);
        info.set_margin_end(6);
        info.set_margin_top(5);
        info.set_margin_bottom(5);

        let table = Box::new(Orientation::Vertical, 0);
        table.add_css_class("card");
        table.append(&info);
        table.append(&gtk4::Separator::new(Orientation::Horizontal));
        let list = ListBox::builder()
            .selection_mode(SelectionMode::Browse)
            .show_separators(true)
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
        let display = Inspector::new(lang);
        let reading = ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .child(&display.root)
            .build();
        let dock = Box::new(Orientation::Horizontal, 8);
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
        let position = Label::builder()
            .ellipsize(pango::EllipsizeMode::Middle)
            .build();
        position.add_css_class("caption");
        dock.append(&reveal);
        dock.append(&position);
        dock.append(&prev);
        dock.append(&next);
        inspector.append(&dock);
        inspector.append(&gtk4::Separator::new(Orientation::Horizontal));
        inspector.append(&reading);
        let detail = Box::new(Orientation::Vertical, 0);
        detail.add_css_class("card");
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
            .sidebar_width_fraction(0.42)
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
            restoring: Cell::new(false),
            list_restore: ScrollRestore::default(),
            detail_restore: ScrollRestore::default(),
            controls,
            reset,
            reveal,
            lang,
            source,
            buttons,
            filters,
            scope,
            search,
            summary,
            order,
            split,
            returning: Cell::new(false),
            list,
            scroll,
            empty,
            inspector,
            display,
            reading,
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
        for property in ["collapsed", "show-content"] {
            let weak = Rc::downgrade(&view);
            view.split
                .connect_notify_local(Some(property), move |_, _| {
                    if let Some(view) = weak.upgrade() {
                        view.layout();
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

    fn layout(&self) {
        let narrow = self.split.is_collapsed();
        self.controls
            .set_visible(!(narrow && self.split.shows_content()));
        self.reveal
            .set_label(if narrow && self.filters.get_visible() {
                self.lang.tr("List & filters", "Liste et filtres")
            } else {
                self.lang.tr("List", "Liste")
            });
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
        self.filters.set_visible(!imported);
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
        let notice = if selected.is_some() && index.is_none() && !shown.is_empty() {
            lang.tr(
                "Selection unavailable. Select a row.",
                "Sélection indisponible. Choisissez une ligne.",
            )
        } else {
            coverage
        };
        self.summary.set_text(&format!("{count}   ·   {notice}"));
        let summary = format!("{count}   ·   {coverage}");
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
                let row = journal_row(record);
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
        if self.display.show(self.lang, &record) {
            self.detail_restore.restore(&self.reading, 0.);
        }
        let count = format!("{} / {}", index + 1, len);
        let time = &record.cells[0];
        self.position.set_text(&if time.is_empty() {
            count
        } else {
            format!("{time} · {count}")
        });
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
        assert_eq!(gain.details.matches("Channels  1× · 1×").count(), 2);
        assert_eq!(gain.details.matches("Positions  FL · FR").count(), 2);
        assert_eq!(
            Record::live(Fr, &entries[1]).cells[3],
            "Sourdine activée\nPlafond inchangé à 10× · Gain inchangé à 0,25×"
        );
        let missing = Record::live(Fr, &entries[2]);
        assert!(
            missing
                .details
                .contains("Canaux  inconnus\nPositions  inconnues")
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
        assert!(
            resumed
                .details
                .contains("Avant · Réception 44\nGain inconnu")
        );
        assert!(resumed.details.contains("Après · Réception 45\nGain 1×"));
        assert!(!resumed.details.contains("0,25×"));
        assert_eq!(resumed.details.matches('→').count(), 1);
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
        assert!(rows[1].fields.matches(6) && !rows[1].fields.matches(5));
        assert!(rows[2].cells[3].contains("Suivi interrompu · Positions"));
        assert!(!rows[2].cells[3].contains("Gauche"));
        assert!(rows[3].cells[3].contains("Rang 2 0× → 1×"));
        assert!(rows[3].cells[3].contains("Positions indisponibles"));
        assert!(!rows[3].fields.matches(7));
        assert!(rows[4].cells[3].contains("Suivi repris · Positions"));
        assert!(rows[4].cells[3].contains("Droite 1×") && !rows[4].cells[3].contains('→'));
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
        assert!(event.cells[3].contains("Ordre inversé, mêmes niveaux"));
        assert!(
            event
                .details
                .contains("Canaux  0× · 0,5×\nPositions  FL · FR")
        );
        assert!(
            event
                .details
                .contains("Canaux  0,5× · 0×\nPositions  FR · FL")
        );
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
        assert!(
            row.details.contains("Positions  FL · FR")
                && row.details.contains("Positions  FR · FL")
        );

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
                "Gain 1× → 0×",
                "Plafond 10× → 0×",
                "Sourdine activée",
                "Gauche 0× → 1×",
                "Droite 1× → 0×",
            ] {
                assert!(caption.contains(part), "{caption}");
            }
        }
        assert_eq!(rows[1].cells[1], "Flux #3");
        assert!(
            rows[1].cells[3].contains("Gain 0× → 1×\nSourdine maintenue · Plafond inchangé à 0×")
        );
        assert!(rows[1].details.contains("Avant 43 · Après 44"));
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
        let events = settings_rows(&[first, second.clone(), second, last]);
        let rows = events
            .iter()
            .map(|entry| Rc::new(Record::live(En, entry)))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        for filter in [1, 2, 4, 5, 6] {
            let (_, shown) = matching(&rows, None, "#3", filter);
            assert!(Rc::ptr_eq(&shown[0], &rows[0]));
            assert!(shown[0].presentation.as_ref().unwrap().identical.is_empty());
            assert!(shown[0].cells[3].contains("Order reversed, same levels"));
            assert!(
                shown[0]
                    .details
                    .contains("Channels  0.5× · 0×\nPositions  FR · FL")
            );
        }
        let gain = rows[1].presentation.as_ref().unwrap();
        assert_eq!(
            gain.identical,
            [
                "Ceiling 0×",
                "Muted",
                "Channels  0.5× · 0×",
                "Positions  FR · FL"
            ]
        );
        assert!(rows[1].details.contains("Before 43 · After 44"));
    }

    #[test]
    fn inspector_distinguishes_tiny_changes_and_never_infers_mute_or_cause() {
        let rows = settings_rows(&[0.25001, 0.25002, 0.].map(|gain| Levels {
            gain: Some(gain),
            mute: (gain == 0.).then_some(false),
            ..Default::default()
        }));
        let row = Record::live(Fr, &rows[0]);
        assert_eq!(row.cells[3], "Gain 0,25001× → 0,25002×");
        assert!(row.details.contains("Sourdine inconnue"));
        assert!(row.details.contains("Origine inconnue"));
        assert!(row.search.contains("zen") && row.search.contains("#3"));
        let row = Record::live(En, &rows[1]);
        assert!(row.details.contains("→ 0×") && row.details.contains("Unmuted"));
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
            assert_eq!(earlier.presentation.unwrap().context, plain);
            assert_eq!(selected.presentation.as_ref().unwrap().context, muted);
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
