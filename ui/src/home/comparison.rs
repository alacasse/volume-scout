//! One comparison per application. The row widgets survive sorting,
//! filtering, grouping, changes of presentation and live measurements.
mod sizing;
use super::{
    Columns, Matrix, journal,
    matrix::{GAP, NAMES, titles},
    model::{layout, markers},
    move_to,
    reading::Reading,
    show, wrapping,
};
use crate::{
    Ui,
    common::accessible_label,
    wire::{Application, FIELDS, Group, OpeningId, Playback},
};
use gtk::{
    Orientation::{Horizontal as H, Vertical as V},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

fn selector(title: &str, name: &str, choices: &[&str]) -> (gtk::Box, gtk::DropDown) {
    let line = gtk::Box::new(H, 8);
    line.append(&gtk::Label::new(Some(title)));
    let dropdown = gtk::DropDown::from_strings(choices);
    dropdown.set_widget_name(name);
    dropdown.set_hexpand(true);
    accessible_label(&dropdown, title);
    line.append(&dropdown);
    (line, dropdown)
}

fn mode(title: &str, icon: &str, name: &str) -> gtk::ToggleButton {
    let face = gtk::Box::new(H, 6);
    face.set_halign(gtk::Align::Center);
    face.append(&gtk::Image::from_icon_name(icon));
    face.append(&gtk::Label::new(Some(title)));
    let button = gtk::ToggleButton::builder().child(&face).build();
    button.set_widget_name(name);
    button.add_css_class("flat");
    accessible_label(&button, title);
    button
}

struct Controls {
    root: gtk::Box,
    options: gtk::Box,
    reference: gtk::DropDown,
    sort_line: gtk::Box,
    sort: gtk::DropDown,
    reverse: gtk::ToggleButton,
    group: gtk::CheckButton,
    isolate: gtk::CheckButton,
    summary: gtk::Label,
    note: gtk::Label,
}

impl Controls {
    fn new(ui: &Ui, sorts: &[&str]) -> Self {
        let tr = ui.tr;
        let root = gtk::Box::new(V, 5);
        root.set_margin_bottom(6);
        let (line, reference) = selector(tr.tr("Reference"), "compare-reference", &[]);
        reference.set_hexpand(false);
        line.prepend(&gtk::Image::from_icon_name("view-pin-symbolic"));
        let options = gtk::Box::new(V, 10);
        options.append(&line);
        root.append(&options);
        let (sort_line, sort) = selector(tr.tr("Sort by"), "compare-sort", sorts);
        let tip = tr.tr("Reverse sort order");
        let reverse = gtk::ToggleButton::with_label("↑");
        reverse.set_widget_name("compare-reverse");
        reverse.set_tooltip_text(Some(tip));
        accessible_label(&reverse, tip);
        sort_line.append(&reverse);
        root.append(&sort_line);
        let group = gtk::CheckButton::with_label(tr.tr("Group identical playbacks"));
        group.set_widget_name("compare-group");
        let isolate = gtk::CheckButton::with_label(tr.tr("Isolate differences"));
        isolate.set_widget_name("compare-isolate");
        for option in [&group, &isolate] {
            if let Some(label) = option.last_child().and_downcast::<gtk::Label>() {
                label.set_wrap(true);
            }
            options.append(option);
        }
        let summary = wrapping("");
        summary.set_css_classes(&["vs-accent", "heading"]);
        summary.set_widget_name("compare-summary");
        root.append(&summary);
        let note=wrapping(tr.tr("One snapshot, readings may arrive at different times. Incomplete settings stay visible."));
        note.set_css_classes(&["caption", "vs-muted"]);
        root.append(&note);
        Self {
            root,
            options,
            reference,
            sort_line,
            sort,
            reverse,
            group,
            isolate,
            summary,
            note,
        }
    }
}

struct Headings {
    root: gtk::Box,
    titles: Vec<&'static str>,
    labels: Vec<gtk::Label>,
    buttons: Vec<gtk::Button>,
    id_width: gtk::SizeGroup,
    action_width: gtk::SizeGroup,
    spacer: gtk::Box,
}

impl Headings {
    fn new(ui: &Ui, sorts: Vec<&'static str>) -> Self {
        let root = gtk::Box::new(H, GAP);
        root.set_widget_name("compare-headings");
        root.set_css_classes(&["vs-wash", "vs-muted"]);
        let id_width = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let action_width = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let mut titles = sorts.clone();
        titles[6] = ui.tr.tr("Levels");
        titles[8] = ui.tr.tr("Destination");
        let mut labels = Vec::new();
        let mut buttons = Vec::new();
        for (i, name) in std::iter::once("id").chain(NAMES).enumerate() {
            let label = gtk::Label::new(Some(titles[i]));
            label.set_xalign(0.);
            let button = gtk::Button::builder()
                .child(&label)
                .hexpand(i == FIELDS)
                .tooltip_text(sorts[i])
                .build();
            button.set_css_classes(&["flat", "caption-heading"]);
            button.set_widget_name(&format!("sort-{name}"));
            accessible_label(&button, sorts[i]);
            if i == 0 {
                id_width.add_widget(&button);
            }
            root.append(&button);
            labels.push(label);
            buttons.push(button);
        }
        let spacer = gtk::Box::new(H, 0);
        action_width.add_widget(&spacer);
        root.append(&spacer);
        Self {
            root,
            titles,
            labels,
            buttons,
            id_width,
            action_width,
            spacer,
        }
    }

    fn highlight(&self, sort: usize, reverse: bool) {
        for (i, label) in self.labels.iter().enumerate() {
            let title = self.titles[i];
            if i == sort {
                label.set_text(&format!("{title} {}", if reverse { "↓" } else { "↑" }));
                label.add_css_class("vs-accent");
            } else {
                label.set_text(title);
                label.remove_css_class("vs-accent");
            }
        }
    }
}

pub(super) struct Comparison {
    ui: Ui,
    parent: gtk::Box,
    columns: Columns,
    header: gtk::Box,
    contents: gtk::Box,
    differences: gtk::Label,
    markers: gtk::Label,
    detail_note: gtk::Label,
    legend: gtk::Box,
    modes: gtk::Box,
    normal: gtk::ToggleButton,
    compare: gtk::ToggleButton,
    closed: gtk::Label,
    controls: Controls,
    headings: Headings,
    pinned: gtk::Box,
    list: gtk::Box,
    viewport: gtk::ScrolledWindow,
    top: gtk::Button,
    wide: Cell<bool>,
    queued: Cell<bool>,
    pending_levels: Cell<bool>,
    listeners: RefCell<Vec<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>>,
    pin: Cell<Option<OpeningId>>,
    syncing: Cell<bool>,
    expanded: RefCell<BTreeSet<Vec<OpeningId>>>,
    rows: RefCell<BTreeMap<OpeningId, Reading>>,
    data: RefCell<Option<Group>>,
}

impl Comparison {
    pub(super) fn new(
        ui: &Ui,
        parent: &gtk::Box,
        columns: &Columns,
        header: &gtk::Box,
        contents: &gtk::Box,
        differences: &gtk::Label,
    ) -> Rc<Self> {
        let tr = ui.tr;
        let markers = wrapping("");
        markers.set_widget_name("home-markers");
        markers.set_selectable(true);
        markers.set_margin_bottom(4);
        parent.append(&markers);
        let modes = gtk::Box::new(H, 0);
        modes.set_homogeneous(true);
        modes.set_margin_bottom(5);
        modes.add_css_class("vs-segments");
        let normal = mode(tr.tr("Playbacks"), "view-list-symbolic", "show-streams");
        normal.set_active(true);
        let compare = mode(tr.tr("Compare"), "view-grid-symbolic", "compare-now");
        compare.set_group(Some(&normal));
        modes.append(&normal);
        modes.append(&compare);
        parent.append(&modes);
        let closed = wrapping("");
        closed.set_widget_name("compare-closed");
        closed.add_css_class("vs-amber");
        closed.set_accessible_role(gtk::AccessibleRole::Status);
        closed.set_visible(false);
        parent.append(&closed);
        let sorts = std::iter::once(tr.tr("Playback"))
            .chain(titles(tr))
            .collect::<Vec<_>>();
        let controls = Controls::new(ui, &sorts);
        parent.append(&controls.root);
        let headings = Headings::new(ui, sorts);
        parent.append(&headings.root);
        let legend = columns.legend(ui);
        parent.append(&legend);
        let pinned = gtk::Box::new(V, 0);
        pinned.set_css_classes(&["vs-mint", "vs-reference"]);
        parent.append(&pinned);
        let list = gtk::Box::new(V, 0);
        let viewport = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&list)
            .build();
        parent.append(&viewport);
        let detail_note =
            wrapping(tr.tr("Link states and settings do not tell us what is audible."));
        detail_note.set_widget_name("detail-note");
        detail_note.add_css_class("vs-muted");
        detail_note.set_visible(false);
        parent.append(&detail_note);
        let top = gtk::Button::with_label(tr.tr("↑  Comparison options"));
        top.add_css_class("flat");
        parent.append(&top);
        let this = Rc::new(Self {
            ui: ui.clone(),
            parent: parent.clone(),
            columns: columns.clone(),
            header: header.clone(),
            contents: contents.clone(),
            differences: differences.clone(),
            markers,
            legend,
            detail_note,
            modes,
            normal,
            compare,
            closed,
            controls,
            headings,
            pinned,
            list,
            viewport,
            top,
            wide: Cell::default(),
            queued: Cell::default(),
            pending_levels: Cell::default(),
            listeners: RefCell::default(),
            pin: Cell::default(),
            syncing: Cell::default(),
            expanded: RefCell::default(),
            rows: RefCell::default(),
            data: RefCell::default(),
        });
        this.connect();
        this
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.top.connect_clicked(move |_| {
            if let Some(c) = weak.upgrade() {
                c.compare.grab_focus();
            }
        });
        let weak = Rc::downgrade(self);
        self.compare.connect_toggled(move |_| {
            if let Some(c) = weak.upgrade() {
                c.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.controls.isolate.connect_toggled(move |_| {
            if let Some(c) = weak.upgrade() {
                c.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.controls.group.connect_toggled(move |_| {
            if let Some(c) = weak.upgrade() {
                c.expanded.borrow_mut().clear();
                c.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.controls.reverse.connect_toggled(move |button| {
            button.set_label(if button.is_active() { "↓" } else { "↑" });
            if let Some(c) = weak.upgrade() {
                c.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.controls.sort.connect_selected_notify(move |_| {
            if let Some(c) = weak.upgrade() {
                if c.controls.reverse.is_active() {
                    c.controls.reverse.set_active(false);
                } else {
                    c.render();
                }
            }
        });
        for (index, button) in self.headings.buttons.iter().enumerate() {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(c) = weak.upgrade() {
                    if c.controls.sort.selected() == index as u32 {
                        c.controls
                            .reverse
                            .set_active(!c.controls.reverse.is_active());
                    } else {
                        c.controls.sort.set_selected(index as u32);
                    }
                }
            });
        }
        let weak = Rc::downgrade(self);
        self.controls
            .reference
            .connect_selected_notify(move |selector| {
                if let Some(c) = weak.upgrade()
                    && !c.syncing.get()
                {
                    let pin = selector
                        .selected()
                        .checked_sub(1)
                        .and_then(|i| c.rows.borrow().keys().nth(i as usize).copied());
                    c.select(pin);
                }
            });
        let weak = Rc::downgrade(self);
        self.header.connect_map(move |_| {
            if let Some(c) = weak.upgrade() {
                c.observe();
            }
        });
        let weak = Rc::downgrade(self);
        self.header.connect_unmap(move |_| {
            if let Some(c) = weak.upgrade() {
                c.disconnect();
            }
        });
    }

    fn select(&self, pin: Option<OpeningId>) {
        self.pin.set(pin);
        self.viewport.vadjustment().set_value(0.);
        self.closed.set_visible(false);
        if pin.is_none() {
            self.controls.isolate.set_active(false);
        }
        self.render();
    }

    fn reading(self: &Rc<Self>, owner: Option<&Application>, id: OpeningId) -> Reading {
        let button = owner.map(|app| journal(&self.ui, app, id, true));
        let matrix = Matrix::new(self.ui.tr, id, button);
        self.headings.id_width.add_widget(&matrix.first);
        self.headings.action_width.add_widget(&matrix.actions);
        let weak = Rc::downgrade(self);
        matrix.pin.connect_clicked(move |_| {
            if let Some(c) = weak.upgrade() {
                c.select((c.pin.get() != Some(id)).then_some(id));
                c.controls.reference.grab_focus();
            }
        });
        let weak = Rc::downgrade(self);
        matrix.pack.connect_clicked(move |button| {
            if let Some(c) = weak.upgrade() {
                let focused = button.has_focus();
                let key = c.rows.borrow()[&id].matrix.members.borrow().clone();
                if !c.expanded.borrow_mut().remove(&key) {
                    c.expanded.borrow_mut().insert(key);
                }
                c.render();
                if focused {
                    button.grab_focus();
                }
            }
        });
        let row = Reading::new(&self.ui, id, &self.columns, owner, matrix);
        let weak = Rc::downgrade(self);
        row.details.connect_toggled(move |_| {
            if let Some(c) = weak.upgrade() {
                c.update_note(&c.rows.borrow());
                c.size_columns();
            }
        });
        self.list.append(&row.tile);
        row
    }

    pub(super) fn update(
        self: &Rc<Self>,
        owner: Option<&Application>,
        playbacks: &[Playback],
        group: &Group,
    ) {
        self.syncing.set(true);
        let comparable = owner.is_some() && playbacks.len() > 1;
        self.modes.set_visible(comparable);
        if !comparable {
            self.normal.set_active(true);
        }
        let measurements: BTreeMap<_, _> = group.measurements.iter().map(|m| (m.id, m)).collect();
        let mut rows = self.rows.borrow_mut();
        let changed = rows.keys().ne(measurements.keys());
        let tr = self.ui.tr;
        if let Some(opening) = self.pin.get()
            && !measurements.contains_key(&opening)
        {
            show(
                &self.closed,
                &tr.fmt(
                    "Reference #{opening} · No longer available.",
                    &[("opening", &opening)],
                ),
            );
            self.pin.set(None);
            self.controls.isolate.set_active(false);
        }
        if changed {
            let choices = gtk::StringList::new(&[tr.ctx("playback reference", "None")]);
            for id in measurements.keys() {
                choices.append(&format!("#{id}"));
            }
            self.controls.reference.set_model(Some(&choices));
            rows.retain(|id, row| {
                if measurements.contains_key(id) {
                    return true;
                }
                if let Some(parent) = row.tile.parent().and_downcast::<gtk::Box>() {
                    parent.remove(&row.tile);
                }
                false
            });
            self.expanded
                .borrow_mut()
                .retain(|ids| ids.iter().all(|id| measurements.contains_key(id)));
        }
        for playback in playbacks {
            if let Some(m) = measurements.get(&playback.id) {
                let row = rows
                    .entry(playback.id)
                    .or_insert_with(|| self.reading(owner, playback.id));
                row.update(playback, m);
            }
        }
        show(&self.markers, &markers(tr, group, rows.keys().copied()));
        drop(rows);
        self.data.replace(Some(group.clone()));
        self.syncing.set(false);
        self.render();
        if changed {
            self.queue_resize();
        }
    }

    fn render(&self) {
        if self.syncing.replace(true) {
            return;
        }
        if let Some(data) = self.data.borrow().as_ref() {
            let rows = self.rows.borrow();
            let comparing = self.compare.is_active();
            let pin = self.pin.get().filter(|_| comparing);
            let controls = &self.controls;
            let sort = controls.sort.selected() as usize;
            let reverse = controls.reverse.is_active();
            controls.root.set_visible(comparing);
            self.headings.root.set_visible(self.wide.get() && comparing);
            controls.sort_line.set_visible(!self.wide.get());
            controls.note.set_visible(!self.wide.get());
            self.differences
                .set_visible(!comparing && !self.differences.text().is_empty());
            self.markers
                .set_visible(!comparing && !self.markers.text().is_empty());
            let mut last = self.legend.last_child();
            for _ in 0..4 {
                if let Some(widget) = last {
                    widget.set_visible(self.wide.get());
                    last = widget.prev_sibling();
                }
            }
            self.legend.set_visible(!comparing && !rows.is_empty());
            controls.isolate.set_sensitive(pin.is_some());
            let index = rows.keys().position(|id| Some(*id) == self.pin.get());
            controls
                .reference
                .set_selected(index.map_or(0, |i| i as u32 + 1));
            let groups = if comparing {
                self.headings.highlight(sort, reverse);
                let isolate = controls.isolate.is_active();
                let layout = layout(
                    data,
                    pin,
                    sort,
                    reverse,
                    controls.group.is_active(),
                    isolate,
                );
                show(&controls.summary, &layout.summary(self.ui.tr, pin, isolate));
                layout.groups
            } else {
                rows.keys().map(|&id| vec![id]).collect()
            };
            self.render_rows(data, &rows, groups, comparing, pin);
            self.size_columns();
        }
        self.syncing.set(false);
    }

    fn update_note(&self, rows: &BTreeMap<OpeningId, Reading>) {
        // A collapsed group or an isolated reference can hide an open drawer.
        self.detail_note.set_visible(rows.values().any(|row| {
            row.tile.get_visible() && row.individual.get_visible() && row.details.is_active()
        }));
    }

    fn render_rows(
        &self,
        data: &Group,
        rows: &BTreeMap<OpeningId, Reading>,
        groups: Vec<Vec<OpeningId>>,
        comparing: bool,
        pin: Option<OpeningId>,
    ) {
        let measurements: BTreeMap<_, _> = data.measurements.iter().map(|m| (m.id, m)).collect();
        let reference = pin.and_then(|id| measurements.get(&id).copied());
        let wide = self.wide.get();
        let fixed = wide && comparing && rows.len() > 6;
        self.viewport.set_vscrollbar_policy(if fixed {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::Never
        });
        let height = if pin.is_some() { 320 } else { 360 };
        let limit = if fixed { height } else { -1 };
        if self.viewport.max_content_height() != limit {
            self.viewport.set_min_content_height(-1);
            self.viewport.set_max_content_height(limit);
        }
        let mut visible = BTreeSet::new();
        let mut previous: Option<&gtk::Box> = None;
        for ids in groups {
            let mut key = ids.clone();
            key.sort_unstable();
            let expanded = self.expanded.borrow().contains(&key);
            for (index, id) in ids.iter().enumerate() {
                if index > 0 && !expanded {
                    break;
                }
                let Some(row) = rows.get(id) else { continue };
                visible.insert(*id);
                let tile = &row.tile;
                tile.set_visible(true);
                let locked = fixed && Some(*id) == pin;
                let parent = if locked { &self.pinned } else { &self.list };
                if tile.parent().as_ref() != Some(parent.upcast_ref()) {
                    move_to(tile, parent);
                }
                if !locked {
                    if tile.prev_sibling().as_ref() != previous.map(|p| p.upcast_ref()) {
                        self.list.reorder_child_after(tile, previous);
                    }
                    previous = Some(tile);
                }
                row.matrix.arrange(wide, &row.bottom);
                row.arrange(wide, comparing);
                let group = index == 0 && ids.len() > 1;
                row.individual.set_visible(!group || expanded);
                row.details.set_visible(!group || expanded);
                if comparing {
                    row.matrix.update(
                        measurements[id],
                        reference,
                        if group { &key } else { &[] },
                        expanded,
                    );
                }
            }
        }
        for (id, row) in rows {
            if !visible.contains(id) {
                row.tile.set_visible(false);
            }
        }
        self.update_note(rows);
        self.viewport
            .set_min_content_height(if fixed && visible.len() >= 9 {
                height
            } else {
                -1
            });
        self.top
            .set_visible(comparing && !fixed && visible.len() > 2);
    }
}
