//! Saved settings. The backend supplies complete visible profiles and source
//! criteria. The page owns the active criterion, free query, focus and layout.
mod lookup;
pub(crate) use lookup::visible;
mod row;
#[cfg(test)]
mod tests;

use crate::{
    Intent, Lookup, Ui,
    common::{accessible_label, label, natural, preserve_focus, reveal_focus, scroll, text_width},
    i18n::Lang,
    wire::{Origin, Profile, Update},
};
use adw::prelude::*;
use gtk::{
    Align,
    Orientation::{Horizontal, Vertical},
    pango,
};
use row::{Layout, Row};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

fn text(value: &str, classes: &[&str]) -> gtk::Label {
    let label = label(value);
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrInt::new_insert_hyphens(false));
    label.set_attributes(Some(&attrs));
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn secondary(value: &str) -> gtk::Label {
    text(value, &["vs-secondary", "vs-muted"])
}

fn limit(label: &gtk::Label) {
    label.set_max_width_chars(80);
    label.set_halign(Align::Start);
}

struct Header {
    grid: gtk::Grid,
    heading: gtk::Label,
    refresh: gtk::Button,
    refresh_text: gtk::Label,
    scan: gtk::Box,
    scan_icon: gtk::Image,
    scan_text: gtk::Box,
    status: gtk::Label,
    count: gtk::Label,
    find: gtk::Box,
    search: gtk::SearchEntry,
}

impl Header {
    fn new(ui: &Ui) -> Self {
        let tr = ui.tr;
        let grid = gtk::Grid::builder().column_spacing(14).build();
        let heading = text(tr.tr("Saved settings"), &["title-3", "vs-heading"]);
        heading.set_hexpand(true);
        grid.attach(&heading, 0, 0, 1, 1);

        let action = gtk::Box::new(Horizontal, 6);
        action.append(&gtk::Image::from_icon_name("view-refresh-symbolic"));
        let refresh_text = text(tr.tr("Refresh"), &[]);
        refresh_text.set_wrap(false);
        action.append(&refresh_text);
        let tooltip = tr.tr("Refresh saved settings");
        let refresh = gtk::Button::builder()
            .child(&action)
            .sensitive(false)
            .tooltip_text(tooltip)
            .valign(Align::Center)
            .halign(Align::End)
            .build();
        refresh.set_widget_name("profiles-refresh");
        refresh.set_css_classes(&["vs-accent", "vs-refresh"]);
        accessible_label(&refresh, tooltip);
        let sender = ui.clone();
        refresh.connect_clicked(move |button| {
            if !button.is_sensitive() {
                return;
            }
            button.set_sensitive(false);
            if !sender.send(Intent::Refresh) {
                button.set_sensitive(true);
            }
        });
        grid.attach(&refresh, 2, 0, 1, 1);

        let find = gtk::Box::new(Horizontal, 0);
        find.set_valign(Align::Center);
        find.add_css_class("vs-find");
        let search = gtk::SearchEntry::builder()
            .hexpand(true)
            .placeholder_text(tr.tr("Name, ID, role or key"))
            .build();
        search.set_widget_name("profiles-search");
        accessible_label(&search, tr.tr("Search saved settings"));
        find.append(&search);
        grid.attach(&find, 0, 1, 3, 1);

        let intro = text(tr.tr("Your audio system can reuse saved settings when playback starts. Several applications can share a setting."),&["vs-intro"]);
        limit(&intro);
        grid.attach(&intro, 0, 2, 3, 1);
        let scan = gtk::Box::new(Horizontal, 8);
        scan.add_css_class("vs-scan");
        let scan_icon = gtk::Image::builder().valign(Align::Start).build();
        let status = text("", &["vs-secondary"]);
        status.set_widget_name("profiles-status");
        limit(&status);
        let count = secondary("");
        count.set_widget_name("profiles-count");
        count.set_hexpand(true);
        let scan_text = gtk::Box::new(Horizontal, 6);
        scan_text.set_hexpand(true);
        scan_text.append(&status);
        scan_text.append(&count);
        scan.append(&scan_icon);
        scan.append(&scan_text);
        grid.attach(&scan, 0, 3, 3, 1);
        Self {
            grid,
            heading,
            refresh,
            refresh_text,
            scan,
            scan_icon,
            scan_text,
            status,
            count,
            find,
            search,
        }
    }

    fn update(&self, frame: &Update, pending: bool) {
        self.refresh.set_sensitive(!pending && !frame.scanning);
        if self.status.text() != frame.scan_status {
            self.status.set_text(&frame.scan_status);
        }
        let (style, icon) = lookup::indicator(frame);
        if !self.scan.has_css_class(style) {
            self.scan.set_css_classes(&["vs-scan", style]);
            self.scan_icon.set_icon_name(Some(icon));
        }
    }

    fn arrange(&self, page: &gtk::Box, width: i32) {
        let mut action = natural(&self.refresh);
        if !self.refresh_text.get_visible() {
            action += 6 + text_width(&self.refresh_text, &self.refresh_text.text());
        }
        let title_and_action =
            natural(&self.heading) + 2 * self.grid.column_spacing() as i32 + action;
        self.refresh_text.set_visible(width >= title_and_action);
        // Reserve space for both icons and padding even with an empty query.
        let entry = text_width(
            &self.search,
            &self.search.placeholder_text().unwrap_or_default(),
        ) + 60;
        let inline = width >= title_and_action + entry;
        row::position(
            &self.grid,
            &self.find,
            if inline { (1, 0, 1) } else { (0, 1, 3) },
        );
        self.search
            .set_width_request(if inline { entry } else { -1 });
        self.find.set_hexpand(!inline);
        self.scan_text
            .set_orientation(if inline { Horizontal } else { Vertical });
        self.count.set_xalign(if inline { 1.0 } else { 0.0 });
        if inline {
            page.remove_css_class("vs-narrow");
        } else {
            page.add_css_class("vs-narrow");
        }
    }
}

struct Context {
    card: gtk::Box,
    title: gtk::Label,
    all: gtk::Button,
    reason: gtk::Label,
    missing_key: gtk::Label,
    active: RefCell<Option<String>>,
    choices: gtk::FlowBox,
    buttons: RefCell<Vec<(String, gtk::ToggleButton)>>,
    origin: RefCell<Option<Origin>>,
}

impl Context {
    fn new(tr: Lang) -> Self {
        let card = gtk::Box::new(Vertical, 0);
        card.set_css_classes(&["card", "vs-origin"]);
        card.set_visible(false);
        let body = gtk::Box::builder()
            .orientation(Vertical)
            .spacing(6)
            .margin_start(14)
            .margin_end(14)
            .margin_top(10)
            .margin_bottom(10)
            .build();
        let line = gtk::Box::new(Horizontal, 6);
        let title = text("", &["vs-profile-name"]);
        title.set_widget_name("profiles-source");
        title.set_hexpand(true);
        line.append(&title);
        let all = gtk::Button::with_label(tr.tr("All settings"));
        all.set_widget_name("profiles-all");
        all.set_valign(Align::Center);
        all.child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .set_wrap(true);
        all.set_css_classes(&["flat", "vs-accent", "vs-all"]);
        line.append(&all);
        body.append(&line);
        let reason = secondary("");
        reason.set_widget_name("profiles-reason");
        limit(&reason);
        body.append(&reason);
        let choices = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(4)
            .column_spacing(6)
            .row_spacing(6)
            .halign(Align::Start)
            .build();
        choices.set_widget_name("profiles-choices");
        choices.add_css_class("vs-criteria");
        body.append(&choices);
        let missing_key = text("", &["vs-profile-key"]);
        missing_key.set_widget_name("profiles-criterion-key");
        missing_key.set_selectable(true);
        missing_key.set_visible(false);
        body.append(&missing_key);
        card.append(&body);
        Self {
            card,
            title,
            all,
            reason,
            missing_key,
            active: RefCell::default(),
            choices,
            buttons: RefCell::default(),
            origin: RefCell::default(),
        }
    }

    fn set(&self, origin: Option<Origin>, page: &Rc<Page>) {
        let tr = page.ui.tr;
        let search = &page.header.search;
        let scoped = origin
            .as_ref()
            .is_some_and(|source| !source.keys.is_empty());
        let hint = tr.tr("Name, ID, role or key");
        let prompt = if scoped { tr.tr("Free search") } else { hint };
        if search.placeholder_text().as_deref() != Some(prompt) {
            search.set_placeholder_text(Some(prompt));
            search.set_tooltip_text(scoped.then_some(hint));
            accessible_label(
                search,
                if scoped {
                    tr.tr("Free search. Typing clears the selected criterion.")
                } else {
                    tr.tr("Search saved settings")
                },
            );
        }
        self.origin.replace(origin);
        let origin = self.origin.borrow();
        let origin = origin.as_ref();
        self.card.set_visible(origin.is_some());
        if let Some(source) = origin {
            self.title.set_text(&source.title);
        }
        let keys = origin.map_or(&[][..], |source| source.keys.as_slice());
        if !self.buttons.borrow().iter().map(|(key, _)| key).eq(keys) {
            while let Some(child) = self.choices.child_at_index(0) {
                self.choices.remove(&child);
            }
            self.buttons.borrow_mut().clear();
            for key in keys {
                let (kind, value) = key.split_once(':').unwrap_or(("", key));
                let caption = if kind == "application.name" {
                    tr.fmt("Name · {value}", &[("value", &value)])
                } else {
                    tr.fmt("ID · {value}", &[("value", &value)])
                };
                let title = text(&caption, &[]);
                title.set_max_width_chars(36);
                title.set_xalign(0.5);
                let button = gtk::ToggleButton::builder()
                    .child(&title)
                    .tooltip_text(&caption)
                    .build();
                accessible_label(&button, &caption);
                let weak = Rc::downgrade(page);
                let selected = key.clone();
                button.connect_clicked(move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.choose(Some(selected.clone()));
                    }
                });
                self.choices.append(&button);
                button.parent().unwrap().set_focusable(false);
                self.buttons.borrow_mut().push((key.clone(), button));
            }
        }
        // The source owns the criteria. A missing result alone never
        // invalidates the choice or selects another matching profile.
        if self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|key| !keys.contains(key))
        {
            self.active.take();
        }
    }

    fn filter(&self, available: bool, exact: Option<&str>, count: usize) {
        if let Some(origin) = self.origin.borrow().as_ref() {
            let selectable = !origin.keys.is_empty();
            self.choices.set_visible(selectable);
            self.all.set_visible(selectable);
            let reason = exact
                .and_then(|key| origin.exact_reasons.get(key))
                .unwrap_or(&origin.reason);
            self.reason.set_visible(available);
            self.reason.set_text(reason);
            for (key, button) in self.buttons.borrow().iter() {
                button.set_active(Some(key.as_str()) == exact);
            }
        }
        let missing = exact.filter(|_| count == 0).unwrap_or_default();
        if self.missing_key.text() != missing {
            self.missing_key.set_text(missing);
        }
        self.missing_key.set_visible(!missing.is_empty());
    }
}

enum SavedFocus {
    Search(i32, i32),
    Key(String, Option<(i32, i32)>),
}

pub(crate) struct Profiles(Rc<Page>);

struct Page {
    ui: Ui,
    root: gtk::Box,
    page: gtk::Box,
    scroll: gtk::ScrolledWindow,
    header: Header,
    context: Context,
    columns: gtk::Grid,
    list: gtk::Box,
    note: gtk::Box,
    hint: gtk::Label,
    rows: RefCell<Vec<Row>>,
    request: RefCell<Option<Lookup>>,
    global_query: RefCell<String>,
    global_focus: RefCell<Option<SavedFocus>>,
    global_position: gtk::Adjustment,
    layout: Cell<Layout>,
    queued: Cell<bool>,
}

impl Profiles {
    pub fn new(ui: Ui) -> Self {
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("vs-profiles");
        let page = gtk::Box::new(Vertical, 0);
        let header = Header::new(&ui);
        let context = Context::new(ui.tr);
        header.grid.attach(&context.card, 0, 4, 3, 1);
        let columns = row::columns(ui.tr);
        let list = gtk::Box::new(Vertical, 0);
        list.set_widget_name("profiles-list");
        page.append(&header.grid);
        page.append(&columns);
        page.append(&list);
        let note = gtk::Box::new(Horizontal, 9);
        note.add_css_class("vs-hint");
        let icon = gtk::Image::builder()
            .icon_name("help-about-symbolic")
            .valign(Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        icon.add_css_class("vs-muted");
        note.append(&icon);
        let hint = secondary("");
        hint.set_widget_name("profiles-hint");
        limit(&hint);
        note.append(&hint);
        page.append(&note);

        // The entire page scrolls, even the search and criteria. Let the
        // viewport shrink below the previous grid's minimum before reflow.
        let scroll = scroll(&page);
        scroll.set_policy(gtk::PolicyType::External, gtk::PolicyType::Automatic);
        page.set_margin_start(0);
        page.set_margin_end(0);
        let global_position = scroll.vadjustment();
        let adaptive = adw::BreakpointBin::builder()
            .child(&scroll)
            .vexpand(true)
            .height_request(140)
            .width_request(260)
            .build();
        preserve_focus(&adaptive, &scroll);
        root.append(&adaptive);
        let state = Rc::new(Page {
            ui,
            root,
            page,
            scroll,
            header,
            context,
            columns,
            list,
            note,
            hint,
            global_position,
            global_focus: RefCell::default(),
            rows: RefCell::default(),
            request: RefCell::default(),
            global_query: RefCell::default(),
            layout: Cell::new(Layout::Vertical),
            queued: Cell::new(false),
        });
        state.connect();
        state.filter();
        Self(state)
    }

    pub fn root(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    pub fn navigate(&self, request: Option<Lookup>, frame: Rc<Update>) {
        let page = &self.0;
        let previous = page.request.replace(request.clone());
        let entry = &page.header.search;
        if let Some(request) = request {
            if previous.is_none() {
                page.global_query.replace(entry.text().into());
            }
            page.scroll
                .set_vadjustment(Some(&gtk::Adjustment::default()));
            let origin = lookup::resolve(&frame, &request, page.ui.tr);
            let initial = lookup::exact(Some(&origin), &origin.initial_query).map(str::to_owned);
            page.context.set(Some(origin), page);
            page.choose(initial);
            return;
        } else if previous.is_some() {
            page.context.set(None, page);
            entry.set_text(&page.global_query.borrow());
            page.scroll.set_vadjustment(Some(&page.global_position));
        }
        page.filter();
    }

    // Save the selection before leaving the global page. Opening a lookup
    // can change the same entry and transfer the primary selection.
    pub fn remember_focus(&self) {
        let page = &self.0;
        if page.request.borrow().is_some() {
            return;
        }
        let entry = &page.header.search;
        let focus = if entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN) {
            let cursor = entry.position();
            let (a, b) = entry.selection_bounds().unwrap_or((cursor, cursor));
            let bound = if cursor == a { b } else { a };
            Some(SavedFocus::Search(bound, cursor))
        } else {
            page.focused_key()
        };
        page.global_focus.replace(focus);
    }

    pub fn restore_focus(&self) {
        let page = &self.0;
        let entry = &page.header.search;
        match page.global_focus.take() {
            Some(SavedFocus::Search(bound, cursor)) if entry.is_mapped() => {
                if let Some(text) = entry.delegate().and_downcast::<gtk::Text>() {
                    crate::common::restore_focus(&text, None);
                } else {
                    entry.grab_focus();
                }
                let weak = entry.downgrade();
                let expected = entry.text();
                glib::idle_add_local_once(move || {
                    if let Some(entry) = weak.upgrade()
                        && entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
                        && entry.text() == expected
                    {
                        entry.select_region(bound, cursor);
                    }
                });
            }
            Some(SavedFocus::Key(key, range)) => page.restore_key(&key, range),
            _ => {}
        }
    }

    pub fn update(&self, frame: Rc<Update>) {
        let page = &self.0;
        page.header.update(&frame, page.ui.refresh_pending());
        let origin = page
            .request
            .borrow()
            .as_ref()
            .map(|r| lookup::resolve(&frame, r, page.ui.tr));
        let changed = *page.context.origin.borrow() != origin;
        if changed {
            page.context.set(origin, page);
        }
        let focused = page.focused_key();
        if page.reconcile(lookup::visible(&frame)) || changed {
            page.filter();
            if let Some(SavedFocus::Key(key, range)) = focused {
                page.restore_key(&key, range);
            }
        }
    }
}

impl Page {
    fn focused_key(&self) -> Option<SavedFocus> {
        let rows = self.rows.borrow();
        let key = rows
            .iter()
            .map(|row| &row.values[2])
            .chain([&self.context.missing_key])
            .find(|key| key.has_focus())?;
        Some(SavedFocus::Key(key.text().into(), key.selection_bounds()))
    }

    fn restore_key(&self, key: &str, range: Option<(i32, i32)>) {
        let rows = self.rows.borrow();
        let Some(label) = rows
            .iter()
            .map(|row| &row.values[2])
            .chain([&self.context.missing_key])
            .find(|label| label.is_mapped() && label.text() == key)
        else {
            return;
        };
        // A direct return can keep the same label focused in both views,
        // with different parts of the key selected.
        if label.has_focus() && label.selection_bounds() == range {
            return;
        }
        crate::common::restore_focus(label, None);
        label.select_region(0, 0);
        if let Some((a, b)) = range {
            // X11 can deliver the old primary selection's loss after the
            // replacement row has acquired focus.
            let weak = label.downgrade();
            let expected = label.text();
            glib::idle_add_local_once(move || {
                if let Some(label) = weak.upgrade()
                    && label.has_focus()
                    && label.text() == expected
                    && label.selection_bounds().is_none()
                {
                    label.select_region(a, b);
                }
            });
        }
    }

    fn choose(self: &Rc<Self>, key: Option<String>) {
        // Clearing the entry can emit changed synchronously, or not at all
        // between two exact choices. Apply the requested criterion last.
        self.header.search.set_text("");
        self.context.active.replace(key);
        self.filter();
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.context.all.connect_clicked(move |_| {
            if let Some(page) = weak.upgrade() {
                page.choose(None);
                page.header.search.grab_focus();
            }
        });
        let weak = Rc::downgrade(self);
        self.header.search.connect_stop_search(move |_| {
            if let Some(page) = weak.upgrade() {
                page.choose(None);
            }
        });
        let weak = Rc::downgrade(self);
        self.header.search.connect_changed(move |entry| {
            if let Some(page) = weak.upgrade() {
                page.context.active.take();
                page.filter();
                if entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN) {
                    reveal_focus(entry);
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.scroll
            .hadjustment()
            .connect_page_size_notify(move |_| {
                if let Some(page) = weak.upgrade() {
                    page.queue();
                }
            });
        let weak = Rc::downgrade(self);
        let listeners = Rc::new(RefCell::new(Vec::new()));
        let mapped = listeners.clone();
        self.page.connect_map(move |widget| {
            if let Some(page) = weak.upgrade() {
                page.queue();
            }
            for property in ["gtk-font-name", "gtk-xft-dpi"] {
                let weak = weak.clone();
                mapped
                    .borrow_mut()
                    .push(
                        widget
                            .settings()
                            .connect_notify_local(Some(property), move |_, _| {
                                if let Some(page) = weak.upgrade() {
                                    page.queue();
                                }
                            }),
                    );
            }
        });
        self.page.connect_unmap(move |widget| {
            for id in listeners.take() {
                widget.settings().disconnect(id);
            }
        });
    }

    fn reconcile(&self, profiles: &[Profile]) -> bool {
        if self.rows.borrow().iter().map(|r| &r.profile).eq(profiles) {
            return false;
        }
        let mut previous: HashMap<_, _> = self
            .rows
            .take()
            .into_iter()
            .map(|row| (row.profile.key.clone(), row))
            .collect();
        let mut rows = Vec::with_capacity(profiles.len());
        let mut after: Option<gtk::Grid> = None;
        for profile in profiles {
            let row = match previous.remove(&profile.key) {
                Some(row) if &row.profile == profile => row,
                old => {
                    if let Some(old) = old {
                        self.list.remove(&old.card);
                    }
                    let row = Row::new(&self.ui, profile, self.layout.get());
                    self.list.append(&row.card);
                    row
                }
            };
            self.list.reorder_child_after(&row.card, after.as_ref());
            after = Some(row.card.clone());
            rows.push(row);
        }
        for row in previous.into_values() {
            self.list.remove(&row.card);
        }
        self.rows.replace(rows);
        true
    }

    fn filter(self: &Rc<Self>) {
        let query = self.header.search.text();
        let active = self.context.active.borrow();
        let exact = active.as_deref();
        let text = lookup::normalized(&query);
        let rows = self.rows.borrow();
        let mut count = 0;
        for row in rows.iter() {
            let show = lookup::matches(&row.profile, exact, &text);
            row.card.set_visible(show);
            count += usize::from(show);
        }
        let available = !rows.is_empty();
        let searchable = available || !self.context.buttons.borrow().is_empty();
        self.header.find.set_visible(searchable);
        self.header.search.set_visible(searchable);
        self.header
            .count
            .set_visible(available && (count > 0 || exact.is_none()));
        self.columns
            .set_visible(count > 0 && self.layout.get() == Layout::Wide);
        self.list.set_visible(count > 0);
        self.note.set_visible(count > 0);
        let tr = self.ui.tr;
        self.hint.set_text(if exact.is_some() {
            tr.tr("Levels follow file order. Channel positions are unknown.")
        } else {
            tr.tr("A matching name or ID does not prove the setting was applied. Levels follow file order. Channel positions are unknown.")
        });
        let summary = if count == 0 {
            tr.tr("No visible settings match this search.").into()
        } else {
            tr.plural("{n} visible setting", "{n} visible settings", count)
        };
        self.header.count.set_text(&summary);
        self.context.filter(available, exact, count);
        self.queue();
    }

    fn queue(self: &Rc<Self>) {
        if !self.page.is_mapped() || self.queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(page) = weak.upgrade() else { return };
            page.queued.set(false);
            let width = page.scroll.hadjustment().page_size() as i32;
            if !page.page.is_mapped() || width <= 0 {
                return;
            }
            page.header.arrange(&page.page, width);
            // The header and records both have 17px CSS padding per side.
            let rows = page.rows.borrow();
            let next = row::arrangement(&page.columns, &rows, width - 34);
            if page.layout.replace(next) != next {
                page.columns
                    .set_visible(page.list.get_visible() && next == Layout::Wide);
                for row in rows.iter() {
                    row.arrange(next);
                }
            }
        });
    }
}
