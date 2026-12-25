//! Two independent sources. A title or key in the import is never evidence
//! about an application, an opening or the origin of a change.
use crate::{
    backend::Update,
    i18n::Lang,
    recent::{Entry, Marker},
};
use gtk4::{
    Box, Button, DropDown, Label, ListBox, ListBoxRow, Orientation, PolicyType, ScrolledWindow,
    SearchEntry, SelectionMode, glib, pango, prelude::*,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::UNIX_EPOCH,
};
use volume_scout_core::{ApplicationId, HistoryEntry, HistoryKey, PlaybackId};

pub(super) struct History {
    pub(super) root: Box,
    view: Rc<View>,
    loaded: bool,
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
    // A late technical identification can retract a recovery, turn a
    // delta into a safe observation, and update the following rows.
    resumed_at: Option<u64>,
}

impl Fields {
    fn of(entry: &Entry) -> Self {
        Self {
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
            _ => true,
        }
    }
}

struct Record {
    key: Key,
    fields: Fields,
    app: Option<ApplicationId>,
    cells: [String; 4],
    details: String,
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
        let id = format!("#{}", e.opening.0);
        let title = e.label.replace('\0', "�");
        let mut changes = Vec::new();
        let mut details = format!(
            "{}  ·  {} {id}  ·  {} {}  ·  {}",
            title,
            lang.tr("Playback", "Lecture"),
            lang.tr("Reception", "Réception"),
            e.received,
            format("%Y-%m-%d  %H:%M:%S"),
        );
        for (name, caption, delta) in [
            ("Gain", "Gain", e.gain),
            (
                lang.tr("Mixing ceiling", "Plafond de mixage"),
                lang.tr("Ceiling", "Plafond"),
                e.ceiling,
            ),
        ] {
            let Some((from, to)) = delta else { continue };
            let before = level(lang, from);
            let after = level(lang, to);
            let full = format!("{} → {}", exact(lang, from), exact(lang, to));
            details.push_str(&format!("\n{name}   {full}"));
            let compact = if before == after {
                full
            } else {
                format!("{before} → {after}")
            };
            changes.push(format!("{caption}\n{compact}"));
        }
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
        } else {
            details.push_str(&format!(
                "\n{}  ·  {}",
                mute(lang, e.mute),
                lang.tr("Origin unknown", "Origine inconnue")
            ));
        }
        let change = changes.join("\n");
        Self {
            key: Key::of(e),
            fields: Fields::of(e),
            app: e.app,
            search: format!("{details} {change}").to_lowercase(),
            cells: [format("%H:%M:%S"), id, title, change],
            details,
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
            key: Key::Import(index),
            fields: Fields::default(),
            app: None,
            search: details.to_lowercase(),
            cells: [String::new(), String::new(), title, level],
            details,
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

#[derive(Default)]
struct Data {
    recent: Vec<Rc<Record>>,
    imported: Vec<Rc<Record>>,
    failed: bool,
    shown: Vec<Rc<Record>>,
    selected: [Option<Key>; 2],
    summary: String,
    oldest_first: bool,
    app: Option<ApplicationId>,
}

struct View {
    lang: Lang,
    source: DropDown,
    quantity: DropDown,
    scope: Label,
    search: SearchEntry,
    summary: Label,
    order: Button,
    header: Box,
    list: ListBox,
    scroll: ScrolledWindow,
    empty: Label,
    inspector: Box,
    details: Label,
    reading: ScrolledWindow,
    position: Label,
    prev: Button,
    next: Button,
    data: RefCell<Data>,
}

fn columns(values: [&str; 4], imported: bool, filter: Option<&DropDown>) -> Box {
    let line = Box::new(Orientation::Horizontal, 4);
    line.set_margin_start(5);
    line.set_margin_end(5);
    line.set_margin_top(7);
    line.set_margin_bottom(7);
    for (i, value) in values.iter().enumerate() {
        if imported && i < 2 {
            continue;
        }
        if i == 3
            && let Some(filter) = filter
        {
            line.append(filter);
            continue;
        }
        let cell = Label::builder()
            .label(*value)
            .single_line_mode(i != 3)
            .justify(if i == 3 {
                gtk4::Justification::Right
            } else {
                gtk4::Justification::Left
            })
            .xalign(if i == 3 { 1. } else { 0. })
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        if i == 2 {
            cell.set_hexpand(true);
        } else {
            let width = [8, 5, 0, 15][i];
            cell.set_width_chars(width);
            cell.set_max_width_chars(width);
        }
        if i == 1 {
            cell.add_css_class("heading");
        }
        line.append(&cell);
    }
    line
}

fn navigation(icon: &str, text: &str) -> Button {
    let button = Button::from_icon_name(icon);
    button.set_tooltip_text(Some(text));
    button
}

impl History {
    pub(super) fn new(lang: Lang) -> Self {
        let root = Box::new(Orientation::Vertical, 10);
        root.set_margin_top(16);
        root.set_margin_bottom(16);
        root.set_margin_start(16);
        root.set_margin_end(16);
        let controls = Box::new(Orientation::Horizontal, 8);
        let source = DropDown::from_strings(&[
            lang.tr("This window", "Cette fenêtre"),
            lang.tr("Imported", "Importé"),
        ]);
        source.set_tooltip_text(Some(lang.tr("History source", "Source de l’historique")));
        let quantity = DropDown::from_strings(&[
            lang.tr("Changes", "Variations"),
            "Gain",
            lang.tr("Ceiling", "Plafond"),
            lang.tr("Links", "Liaisons"),
        ]);
        quantity.add_css_class("flat");
        quantity.set_tooltip_text(Some(
            lang.tr("Filter by change type", "Filtrer par type de variation"),
        ));
        let search = SearchEntry::builder().hexpand(true).build();
        let scope = Label::builder()
            .xalign(0.)
            .single_line_mode(true)
            .ellipsize(pango::EllipsizeMode::End)
            .max_width_chars(26)
            .visible(false)
            .build();
        scope.add_css_class("heading");
        controls.append(&scope);
        controls.append(&source);
        controls.append(&search);
        root.append(&controls);

        let info = Box::new(Orientation::Horizontal, 6);
        let summary = Label::builder().xalign(0.).wrap(true).hexpand(true).build();
        summary.add_css_class("caption");
        summary.add_css_class("dim-label");
        let order = Button::new();
        order.add_css_class("flat");
        order.add_css_class("caption");
        info.append(&summary);
        info.append(&order);
        root.append(&info);

        let table = Box::new(Orientation::Vertical, 0);
        table.add_css_class("card");
        let header = Box::new(Orientation::Vertical, 0);
        header.add_css_class("dim-label");
        let list = ListBox::builder()
            .selection_mode(SelectionMode::Browse)
            .show_separators(true)
            .build();
        let empty = Label::builder().wrap(true).build();
        empty.add_css_class("dim-label");
        list.set_placeholder(Some(&empty));
        let scroll = ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .child(&list)
            .build();
        table.append(&header);
        table.append(&gtk4::Separator::new(Orientation::Horizontal));
        table.append(&scroll);
        root.append(&table);

        let inspector = Box::new(Orientation::Vertical, 6);
        inspector.add_css_class("card");
        let details = Label::builder()
            .xalign(0.)
            .yalign(0.)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .build();
        let reading = ScrolledWindow::builder()
            .min_content_height(98)
            .hscrollbar_policy(PolicyType::Never)
            .child(&details)
            .build();
        reading.set_margin_top(12);
        reading.set_margin_start(12);
        reading.set_margin_end(12);
        inspector.append(&reading);
        inspector.append(&gtk4::Separator::new(Orientation::Horizontal));
        let dock = Box::new(Orientation::Horizontal, 8);
        dock.set_margin_bottom(8);
        dock.set_margin_start(8);
        dock.set_margin_end(8);
        let reveal = Button::with_label(lang.tr("Show row", "Revoir la ligne"));
        reveal.add_css_class("flat");
        reveal.set_hexpand(true);
        reveal.set_halign(gtk4::Align::Start);
        let prev = navigation(
            "go-previous-symbolic",
            lang.tr("Previous row", "Ligne précédente"),
        );
        let next = navigation("go-next-symbolic", lang.tr("Next row", "Ligne suivante"));
        let position = Label::new(None);
        position.add_css_class("caption");
        dock.append(&reveal);
        dock.append(&prev);
        dock.append(&position);
        dock.append(&next);
        inspector.append(&dock);
        root.append(&inspector);

        let view = Rc::new(View {
            lang,
            source,
            quantity,
            scope,
            search,
            summary,
            order,
            header,
            list,
            scroll,
            empty,
            inspector,
            details,
            reading,
            position,
            prev,
            next,
            data: RefCell::default(),
        });
        let weak = Rc::downgrade(&view);
        view.source.connect_selected_notify(move |_| {
            if let Some(view) = weak.upgrade() {
                view.switch();
            }
        });
        let weak = Rc::downgrade(&view);
        view.quantity.connect_selected_notify(move |_| {
            if let Some(view) = weak.upgrade() {
                view.render(true);
            }
        });
        let weak = Rc::downgrade(&view);
        view.search.connect_search_changed(move |_| {
            if let Some(view) = weak.upgrade() {
                view.render(true);
            }
        });
        let weak = Rc::downgrade(&view);
        view.order.connect_clicked(move |_| {
            if let Some(view) = weak.upgrade() {
                let oldest = view.data.borrow().oldest_first;
                view.data.borrow_mut().oldest_first = !oldest;
                view.render(true);
            }
        });
        let weak = Rc::downgrade(&view);
        view.list.connect_row_selected(move |_, row| {
            if let (Some(view), Some(row)) = (weak.upgrade(), row) {
                view.inspect(row);
            }
        });
        for (button, offset) in [(&view.prev, -1), (&reveal, 0), (&view.next, 1)] {
            let weak = Rc::downgrade(&view);
            button.connect_clicked(move |_| {
                if let Some(view) = weak.upgrade()
                    && let Some(row) = view.list.selected_row()
                    && let Some(target) = view.list.row_at_index(row.index() + offset)
                {
                    view.list.select_row(Some(&target));
                    let y = target.allocation().y() as f64;
                    view.scroll
                        .vadjustment()
                        .clamp_page(y, y + target.height() as f64);
                }
            });
        }
        view.switch();
        Self {
            root,
            view,
            loaded: false,
        }
    }

    pub(super) fn show_app(&self, id: ApplicationId, label: &str) {
        let view = &self.view;
        view.data.borrow_mut().app = Some(id);
        let scope = label.replace('\0', "�");
        view.scope.set_text(&scope);
        view.scope.set_tooltip_text(Some(&scope));
        view.scope.set_visible(true);
        view.source.set_visible(false);
        view.source.set_selected(0);
        view.quantity.set_selected(0);
        view.search.set_text("");
        view.render(true);
    }

    pub(super) fn clear_app(&self) {
        let view = &self.view;
        if view.data.borrow_mut().app.take().is_some() {
            view.scope.set_visible(false);
            view.source.set_visible(true);
            view.quantity.set_selected(0);
            view.search.set_text("");
            view.render(true);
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
        } else if data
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
        self.view.render(false);
    }
}

impl View {
    fn switch(&self) {
        let lang = self.lang;
        let imported = self.source.selected() == 1;
        self.search.set_placeholder_text(Some(if imported {
            lang.tr("Search titles or keys", "Rechercher un titre ou une clé")
        } else {
            lang.tr("Application or #playback", "Application ou nº de lecture")
        }));
        self.order.set_visible(!imported);
        if let Some(row) = self.header.first_child() {
            self.header.remove(&row);
        }
        let titles = if imported {
            [
                "",
                "",
                lang.tr("Imported title", "Titre importé"),
                lang.tr("Historical gain", "Gain historique"),
            ]
        } else {
            [lang.tr("Time", "Heure"), "№", "Application", ""]
        };
        self.header.append(&columns(
            titles,
            imported,
            (!imported).then_some(&self.quantity),
        ));
        self.search.set_text("");
        self.render(true);
    }

    fn render(&self, reset: bool) {
        let lang = self.lang;
        let source = self.source.selected() as usize;
        let imported = source == 1;
        let query = self.search.text().trim().to_lowercase();
        let mut data = self.data.borrow_mut();
        let records = if imported {
            &data.imported
        } else {
            &data.recent
        };
        let scoped = records.iter().filter(|r| r.in_scope(data.app));
        let total = scoped.clone().count();
        let filter = self.quantity.selected();
        let mut shown: Vec<_> = scoped
            .filter(|r| (imported || r.fields.matches(filter)) && r.search.contains(&query))
            .cloned()
            .collect();
        if !imported && data.oldest_first {
            shown.reverse();
        }
        self.order.set_label(if data.oldest_first {
            lang.tr("Oldest first ↑", "Plus anciens ↑")
        } else {
            lang.tr("Newest first ↓", "Plus récents ↓")
        });
        let coverage = if imported {
            lang.tr(
                "Imported at startup · No confirmed owner",
                "Importé au démarrage · Attribution inconnue",
            )
        } else {
            lang.tr(
                "Identified playbacks · Up to 200 changes per type in this window",
                "Lectures attribuées · 200 variations par type dans cette fenêtre",
            )
        };
        let count = if shown.len() == total {
            total.to_string()
        } else {
            format!("{} / {total}", shown.len())
        };
        let selected = data.selected[source];
        let index = selection(
            &shown,
            selected,
            reset && records.iter().any(|r| Some(r.key) == selected),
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
        } else if data.app.is_some() {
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
        data.summary = summary;
        let old = std::mem::take(&mut data.shown);
        drop(data);

        // Removing the focused row can make GTK select its neighbour.
        // Leave focus on a stable control when the inspected fact expires.
        if index.is_none() {
            if self.list.focus_child().is_some() || self.inspector.focus_child().is_some() {
                self.order.grab_focus();
            }
            self.details.set_text("");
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
                let row = columns(record.cells.each_ref().map(String::as_str), imported, None);
                row.set_tooltip_text(Some(&record.details));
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
        if reset {
            self.scroll.vadjustment().set_value(0.);
        }
    }

    fn inspect(&self, row: &ListBoxRow) {
        let index = row.index() as usize;
        let mut data = self.data.borrow_mut();
        let Some(record) = data.shown.get(index).cloned() else {
            return;
        };
        data.selected[self.source.selected() as usize] = Some(record.key);
        self.inspector.set_visible(true);
        self.summary.set_text(&data.summary);
        if self.details.text() != record.details {
            let (heading, body) = record
                .details
                .split_once('\n')
                .unwrap_or((&record.details, ""));
            self.details.set_markup(&format!(
                "<b>{}</b>\n{}",
                glib::markup_escape_text(heading),
                glib::markup_escape_text(body)
            ));
            self.reading.vadjustment().set_value(0.);
        }
        self.position
            .set_text(&format!("{} / {}", index + 1, data.shown.len()));
        self.prev.set_sensitive(index > 0);
        self.next.set_sensitive(index + 1 < data.shown.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recent::demo_entries;
    use Lang::{En, Fr};

    #[test]
    fn inspector_distinguishes_tiny_changes_and_never_infers_mute_or_cause() {
        let mut e = demo_entries().pop().unwrap();
        e.gain = Some((0.25001, 0.25002));
        e.mute = None;
        let row = Record::live(Fr, &e);
        assert_eq!(row.cells[3], "Gain\n0,25001× → 0,25002×");
        assert!(row.details.contains("Sourdine inconnue"));
        assert!(row.details.contains("Origine inconnue"));
        assert!(row.search.contains("chromium"));
        assert!(row.search.contains(&format!("#{}", e.opening.0)));
        e.gain = Some((0.25001, 0.));
        e.mute = Some(false);
        let row = Record::live(En, &e);
        assert!(row.details.contains("→ 0×\nUnmuted"));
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
        assert!(row.search.contains("application.name:a&b"));
        assert!(!row.details.contains("Playback"));
        assert!(row.key != Key::Change(0, PlaybackId(1)));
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
        let mut entry = demo_entries().pop().unwrap();
        entry.gain = Some((1., 0.));
        entry.ceiling = Some((10., 0.5));
        let both = Record::live(Fr, &entry);
        assert!(both.fields.matches(1) && both.fields.matches(2));
        assert!(both.details.contains("Gain   1× → 0×"));
        assert!(both.details.contains("Plafond de mixage   10× → 0,5×"));
        assert!(both.search.contains("plafond"));
        entry.gain = None;
        let ceiling = Record::live(En, &entry);
        assert!(both.key == ceiling.key && both.fields != ceiling.fields);
        assert!(!ceiling.fields.matches(1) && ceiling.fields.matches(2));
        assert_eq!(ceiling.cells[3], "Ceiling\n10× → 0.5×");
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
        assert!(resumed.fields.matches(3));
        assert!(resumed.details.contains("Aucune liaison visible"));
        assert!(!resumed.details.contains("Avant"));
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
