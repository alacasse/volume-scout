//! The same playback widgets, disclosures and navigation serve both views.
use super::{
    Columns, Reading,
    measurements::{self, FIELDS, Measurement, Options},
    show, wrapping,
};
use crate::{
    i18n::Lang,
    model::{App, Snapshot},
};
use gtk4::{
    self as gtk, Button, Label,
    Orientation::{Horizontal, Vertical},
    ToggleButton,
    accessible::Property,
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use volume_scout_core::{Playback, PlaybackId};

const NAMES: [&str; FIELDS] = [
    "gain",
    "ceiling",
    "mute",
    "left",
    "right",
    "levels",
    "positions",
    "destination",
];
const ID_WIDTH: i32 = 100;

// Reserve enough room for the translated mute and position labels. The
// destination takes the remaining width, and longer values wrap in place.
fn widths(lang: Lang) -> &'static [i32; FIELDS] {
    match lang {
        Lang::Fr => &[43, 56, 84, 51, 47, 62, 112, 134],
        Lang::En => &[48, 59, 54, 46, 47, 62, 90, 134],
    }
}

pub(super) fn move_to(widget: &impl IsA<gtk::Widget>, parent: &gtk::Box) {
    if let Some(old) = widget.parent() {
        old.downcast::<gtk::Box>().unwrap().remove(widget);
    }
    parent.append(widget);
}

pub(super) struct Comparison {
    wide: Cell<bool>,
    header: gtk::Box,
    contents: gtk::Box,
    parent: gtk::Box,
    options: gtk::Box,
    sort_line: gtk::Box,
    headings: gtk::Box,
    sort_labels: Vec<Label>,
    mute_width: gtk::SizeGroup,
    note: Label,
    differences: Label,
    lang: Lang,
    modes: gtk::Box,
    normal: ToggleButton,
    compare: ToggleButton,
    controls: gtk::Box,
    sort: gtk::DropDown,
    reverse: ToggleButton,
    reference: gtk::DropDown,
    pin: Cell<Option<PlaybackId>>,
    closed: Label,
    syncing: Cell<bool>,
    group: gtk::CheckButton,
    isolate: gtk::CheckButton,
    summary: Label,
    top: Button,
    expanded: RefCell<BTreeSet<Vec<PlaybackId>>>,
    legend: gtk::Box,
    list: gtk::Box,
    pinned: gtk::Box,
    viewport: gtk::ScrolledWindow,
    rows: RefCell<BTreeMap<PlaybackId, Rc<Reading>>>,
    frame: RefCell<Vec<Measurement>>,
}

fn selector(title: &str, name: &str, choices: &[&str]) -> (gtk::Box, gtk::DropDown) {
    let line = gtk::Box::new(Horizontal, 8);
    line.append(&Label::new(Some(title)));
    let dropdown = gtk::DropDown::from_strings(choices);
    dropdown.set_widget_name(name);
    dropdown.set_hexpand(true);
    dropdown.update_property(&[Property::Label(title)]);
    line.append(&dropdown);
    (line, dropdown)
}

impl Comparison {
    pub fn new(
        lang: Lang,
        parent: &gtk::Box,
        legend: gtk::Box,
        header: &gtk::Box,
        contents: &gtk::Box,
        differences: &Label,
    ) -> Rc<Self> {
        let modes = gtk::Box::new(Horizontal, 0);
        modes.add_css_class("vs-segments");
        modes.set_homogeneous(true);
        modes.set_margin_bottom(5);
        let mode = |title: &str, icon: &str| {
            let face = gtk::Box::new(Horizontal, 6);
            face.set_halign(gtk::Align::Center);
            face.append(&gtk::Image::from_icon_name(icon));
            face.append(&Label::new(Some(title)));
            let button = ToggleButton::builder().child(&face).build();
            button.add_css_class("flat");
            button.update_property(&[Property::Label(title)]);
            button
        };
        let normal = mode(lang.tr("Playbacks", "Flux"), "view-list-symbolic");
        normal.set_widget_name("show-streams");
        normal.set_active(true);
        let compare = mode(lang.tr("Compare", "Comparer"), "view-grid-symbolic");
        compare.set_widget_name("compare-now");
        compare.set_group(Some(&normal));
        modes.append(&normal);
        modes.append(&compare);
        parent.append(&modes);
        let closed = wrapping();
        closed.add_css_class("vs-amber");
        closed.set_visible(false);
        parent.append(&closed);
        let controls = gtk::Box::new(Vertical, 5);
        controls.set_margin_bottom(6);
        let (line, reference) =
            selector(lang.tr("Reference", "Référence"), "compare-reference", &[]);
        line.prepend(&gtk::Image::from_icon_name("view-pin-symbolic"));
        let options = gtk::Box::new(Vertical, 10);
        options.append(&line);
        controls.append(&options);
        let mut sorts = vec![lang.tr("Playback", "Flux")];
        sorts.extend(measurements::titles(lang));
        let (line, sort) = selector(lang.tr("Sort by", "Tri"), "compare-sort", &sorts);
        let reverse = ToggleButton::with_label("↑");
        reverse.set_widget_name("compare-reverse");
        let tip = lang.tr("Reverse sort order", "Inverser le tri");
        reverse.set_tooltip_text(Some(tip));
        reverse.update_property(&[Property::Label(tip)]);
        line.append(&reverse);
        let sort_line = line;
        controls.append(&sort_line);
        let group = gtk::CheckButton::with_label(
            lang.tr("Group identical playbacks", "Regrouper les flux identiques"),
        );
        group.set_widget_name("compare-group");
        let isolate =
            gtk::CheckButton::with_label(lang.tr("Isolate differences", "Isoler les différences"));
        isolate.set_widget_name("compare-isolate");
        for option in [&group, &isolate] {
            if let Some(label) = option.last_child().and_downcast::<Label>() {
                label.set_wrap(true);
            }
        }
        options.append(&group);
        options.append(&isolate);
        let summary = wrapping();
        summary.add_css_class("vs-accent");
        summary.add_css_class("heading");
        summary.set_widget_name("compare-summary");
        controls.append(&summary);
        let note = wrapping();
        note.add_css_class("caption");
        note.add_css_class("vs-muted");
        note.set_text(lang.tr(
            "One snapshot, readings may arrive at different times. Incomplete settings stay visible.",
            "Même instantané, mesures parfois décalées. Les réglages incomplets restent visibles."));
        controls.append(&note);
        parent.append(&controls);
        let headings = gtk::Box::new(Horizontal, 3);
        headings.set_widget_name("compare-headings");
        headings.add_css_class("vs-wash");
        headings.add_css_class("vs-muted");
        let mut sort_labels = vec![];
        let mute_width = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        for (i, title) in sorts.into_iter().enumerate() {
            let button = Button::new();
            let name = if i == 0 { "id" } else { NAMES[i - 1] };
            button.set_widget_name(&format!("sort-{name}"));
            if name == "mute" {
                mute_width.add_widget(&button);
            }
            button.add_css_class("flat");
            button.add_css_class("caption-heading");
            button.set_width_request(if i == 0 {
                ID_WIDTH
            } else {
                widths(lang)[i - 1]
            });
            button.set_hexpand(i == FIELDS);
            button.set_tooltip_text(Some(title));
            button.update_property(&[Property::Label(title)]);
            let label = wrapping();
            label.set_max_width_chars(1);
            button.set_child(Some(&label));
            let (by, order) = (sort.clone(), reverse.clone());
            button.connect_clicked(move |_| {
                if by.selected() == i as u32 {
                    order.set_active(!order.is_active())
                } else {
                    by.set_selected(i as u32);
                }
            });
            sort_labels.push(label);
            headings.append(&button);
        }
        let spacer = gtk::Box::new(Horizontal, 0);
        spacer.set_width_request(76);
        headings.append(&spacer);
        parent.append(&headings);
        parent.append(&legend);
        let list = gtk::Box::new(Vertical, 0);
        // The reference and sortable headings stay above the scrolling body
        // of a long comparison. The normal view uses the outer scroll only.
        let pinned = gtk::Box::new(Vertical, 0);
        pinned.add_css_class("vs-mint");
        pinned.add_css_class("vs-reference");
        parent.append(&pinned);
        let viewport = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&list)
            .build();
        parent.append(&viewport);
        let top = Button::with_label(lang.tr("↑  Comparison options", "↑  Options de comparaison"));
        top.add_css_class("flat");
        parent.append(&top);
        let view = Rc::new(Self {
            wide: Cell::new(false),
            header: header.clone(),
            contents: contents.clone(),
            parent: parent.clone(),
            options,
            sort_line,
            headings,
            sort_labels,
            mute_width,
            note,
            differences: differences.clone(),
            lang,
            modes,
            normal,
            compare,
            controls,
            sort,
            reverse,
            reference,
            pin: Cell::default(),
            closed,
            syncing: Cell::default(),
            group,
            isolate,
            summary,
            top,
            expanded: RefCell::default(),
            legend,
            list,
            pinned,
            viewport,
            rows: RefCell::default(),
            frame: RefCell::default(),
        });
        let weak = Rc::downgrade(&view);
        view.compare.connect_toggled(move |_| {
            if let Some(v) = weak.upgrade() {
                v.render();
            }
        });
        let weak = Rc::downgrade(&view);
        view.reverse.connect_toggled(move |b| {
            b.set_label(if b.is_active() { "↓" } else { "↑" });
            if let Some(v) = weak.upgrade() {
                v.render();
            }
        });
        let weak = Rc::downgrade(&view);
        view.sort.connect_selected_notify(move |_| {
            if let Some(v) = weak.upgrade() {
                if v.reverse.is_active() {
                    v.reverse.set_active(false);
                } else {
                    v.render();
                }
            }
        });
        let weak = Rc::downgrade(&view);
        view.group.connect_toggled(move |_| {
            if let Some(v) = weak.upgrade() {
                v.expanded.borrow_mut().clear();
                v.render();
            }
        });
        let weak = Rc::downgrade(&view);
        view.isolate.connect_toggled(move |_| {
            if let Some(v) = weak.upgrade() {
                v.render();
            }
        });
        let weak = Rc::downgrade(&view);
        view.reference.connect_selected_notify(move |d| {
            if let Some(v) = weak.upgrade()
                && !v.syncing.get()
            {
                let pin = d
                    .selected()
                    .checked_sub(1)
                    .and_then(|i| v.frame.borrow().get(i as usize).map(|r| r.id));
                v.select(pin);
            }
        });
        let weak = Rc::downgrade(&view);
        view.top.connect_clicked(move |_| {
            if let Some(v) = weak.upgrade() {
                v.compare.grab_focus();
            }
        });
        // A wide row can be wider than the available space during a resize.
        // Observe the Home viewport, not the row's own minimum width.
        let weak = Rc::downgrade(&view);
        let listening = Cell::new(false);
        header.connect_map(move |parent| {
            if listening.replace(true) {
                return;
            }
            let Some(scroll) = parent
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()
            else {
                return;
            };
            let page = scroll.hadjustment();
            let weak = weak.clone();
            let queued = Rc::new(Cell::new(false));
            let resize = move |page: &gtk::Adjustment| {
                if weak.upgrade().is_some() && !queued.replace(true) {
                    let weak = weak.clone();
                    let page = page.clone();
                    let queued = queued.clone();
                    gtk::glib::idle_add_local_once(move || {
                        queued.set(false);
                        if let Some(view) = weak.upgrade() {
                            view.resize(page.page_size());
                        }
                    });
                }
            };
            resize(&page);
            page.connect_page_size_notify(resize.clone());
            // Recheck after the theme has applied a font or DPI change,
            // even if the viewport did not move. The header owns the
            // connection lifetime, not the display's shared settings.
            let notify = gtk::glib::RustClosure::new_local(move |_| {
                resize(&page);
                None
            });
            parent.watch_closure(&notify);
            for signal in ["notify::gtk-font-name", "notify::gtk-xft-dpi"] {
                parent
                    .settings()
                    .connect_closure(signal, false, notify.clone());
            }
        });
        view
    }

    fn resize(&self, width: f64) {
        // A pixel-only breakpoint crowds the headings and the translated
        // mute states when the user chooses a larger system font. Measure
        // the same tabular digits as the readings, in logical pixels.
        let digits = self.header.create_pango_layout(Some("0123456789"));
        let digit = f64::from(digits.pixel_size().0) / 10.;
        let wide = width >= (100. * digit).max(884.);
        let stacked = width < 40. * digit;
        self.header
            .set_orientation(if stacked { Vertical } else { Horizontal });
        // The identifier shares its width with every row. Keep room for the
        // entire scale and ceiling even with the longest translated title.
        let id = self.legend.first_child().and_downcast::<Label>().unwrap();
        let title = self.lang.tr("Playback", "Flux");
        id.set_text(if stacked { "#" } else { title });
        id.update_property(&[Property::Label(title)]);
        if self.wide.replace(wide) == wide {
            return;
        }
        if wide {
            move_to(&self.modes, &self.header);
            self.header
                .reorder_child_after(&self.modes, Some(&self.contents));
        } else {
            move_to(&self.modes, &self.parent);
            self.parent
                .reorder_child_after(&self.modes, self.differences.parent().as_ref());
        }
        self.modes.set_margin_bottom(if wide { 0 } else { 5 });
        self.modes.set_valign(gtk::Align::Center);
        self.modes.set_margin_end(if wide { 10 } else { 0 });
        self.options
            .set_orientation(if wide { Horizontal } else { Vertical });
        self.render();
    }

    fn select(&self, id: Option<PlaybackId>) {
        self.pin.set(id);
        self.viewport.vadjustment().set_value(0.);
        self.closed.set_visible(false);
        if id.is_none() {
            self.isolate.set_active(false);
        }
        self.render();
    }

    pub fn update(
        self: &Rc<Self>,
        open: &[Playback],
        app: Option<&App>,
        data: &Snapshot,
        columns: &Columns,
        navigate: &super::Navigate,
    ) {
        let lang = self.lang;
        let mut frame = measurements::readings(lang, open, data);
        frame.sort_by_key(|r| r.id);
        let changed = frame
            .iter()
            .map(|r| r.id)
            .ne(self.frame.borrow().iter().map(|r| r.id));
        self.syncing.set(true);
        let comparable = app.is_some() && open.len() > 1;
        self.modes.set_visible(comparable);
        if !comparable {
            self.normal.set_active(true);
        }
        if changed {
            if let Some(id) = self.pin.get()
                && !frame.iter().any(|r| r.id == id)
            {
                self.pin.set(None);
                self.isolate.set_active(false);
                show(
                    &self.closed,
                    &format!(
                        "{} #{} · {}",
                        lang.tr("Reference", "Référence"),
                        id.0,
                        lang.tr("No longer available.", "Indisponible.")
                    ),
                );
            }
            let choices = gtk::StringList::new(&[lang.tr("None", "Aucune")]);
            for row in &frame {
                choices.append(&format!("#{}", row.id.0));
            }
            self.reference.set_model(Some(&choices));
        }
        let mut rows = self.rows.borrow_mut();
        rows.retain(|id, row| {
            if frame.binary_search_by_key(id, |r| r.id).is_ok() {
                return true;
            }
            row.tile
                .parent()
                .unwrap()
                .downcast::<gtk::Box>()
                .unwrap()
                .remove(&row.tile);
            false
        });
        for p in open {
            let row = rows.entry(p.id).or_insert_with(|| {
                let row = Reading::new(lang, p.id, columns, app, navigate);
                self.mute_width.add_widget(&row.matrix.cells[2]);
                let weak = Rc::downgrade(self);
                let id = p.id;
                row.matrix.pin.connect_clicked(move |_| {
                    if let Some(v) = weak.upgrade() {
                        v.select((v.pin.get() != Some(id)).then_some(id));
                        v.reference.grab_focus();
                    }
                });
                let weak = Rc::downgrade(self);
                let key = row.matrix.members.clone();
                row.matrix.pack.connect_clicked(move |button| {
                    if let Some(v) = weak.upgrade() {
                        let focused = button.has_focus();
                        let ids = key.borrow().clone();
                        if !v.expanded.borrow_mut().remove(&ids) {
                            v.expanded.borrow_mut().insert(ids);
                        }
                        v.render();
                        // A wide disclosure moves between the first column and
                        // its own line. Keep Space and Tab on this same group.
                        if focused {
                            button.grab_focus();
                        }
                    }
                });
                self.list.append(&row.tile);
                Rc::new(row)
            });
            row.update(lang, p, data);
        }
        drop(rows);
        *self.frame.borrow_mut() = frame;
        self.syncing.set(false);
        self.render();
    }

    fn render(&self) {
        if self.syncing.replace(true) {
            return;
        }
        let comparing = self.compare.is_active();
        let wide = self.wide.get();
        self.controls.set_visible(comparing);
        self.headings.set_visible(wide && comparing);
        self.sort_line.set_visible(!wide);
        self.note.set_visible(!wide);
        self.differences
            .set_visible(!comparing && !self.differences.text().is_empty());
        let mut slot = self.legend.last_child();
        // Below the wide breakpoint the mute icon and its description
        // share a separate line with Details, leaving the gauge full width.
        for _ in 0..4 {
            let child = slot.unwrap();
            child.set_visible(wide);
            slot = child.prev_sibling();
        }
        if wide && comparing {
            let mut labels = vec![self.lang.tr("Playback", "Flux")];
            labels.extend(measurements::titles(self.lang));
            labels[6] = self.lang.tr("Levels", "Niveaux");
            labels[8] = "Destination";
            for (i, (title, label)) in labels.iter().zip(&self.sort_labels).enumerate() {
                let active = i == self.sort.selected() as usize;
                let arrow = if !active {
                    ""
                } else if self.reverse.is_active() {
                    " ↓"
                } else {
                    " ↑"
                };
                label.set_text(&format!("{title}{arrow}"));
                if active {
                    label.add_css_class("vs-accent");
                } else {
                    label.remove_css_class("vs-accent");
                }
            }
        }
        self.legend.set_visible(!comparing);
        let frame = self.frame.borrow();
        let rows = self.rows.borrow();
        let lang = self.lang;
        let opts = if comparing {
            Options {
                pin: self.pin.get(),
                group: self.group.is_active(),
                isolate: self.isolate.is_active(),
                reverse: self.reverse.is_active(),
                sort: self.sort.selected() as usize,
            }
        } else {
            Options::default()
        };
        let plan = measurements::layout(&frame, &opts);
        let reference = frame.iter().find(|r| Some(r.id) == opts.pin);
        self.isolate.set_sensitive(reference.is_some());
        self.reference.set_selected(
            frame
                .iter()
                .position(|r| Some(r.id) == self.pin.get())
                .map_or(0, |n| n as u32 + 1),
        );
        if comparing {
            let text = if let Some(r) = reference {
                let same = if opts.isolate {
                    lang.tr("hidden", if plan.same > 1 { "masqués" } else { "masqué" })
                } else {
                    lang.tr(
                        "identical",
                        if plan.same > 1 {
                            "identiques"
                        } else {
                            "identique"
                        },
                    )
                };
                format!(
                    "#{}  ·  {} {}  ·  {} {}  ·  {} {same}",
                    r.id.0,
                    plan.changed,
                    lang.tr("with differences", "avec écart"),
                    plan.incomplete,
                    lang.tr("to check", "à vérifier"),
                    plan.same
                )
            } else {
                lang.tr(
                    "Pin a reference to highlight differences.",
                    "Épinglez un flux pour faire ressortir les écarts.",
                )
                .into()
            };
            show(&self.summary, &text);
        }
        let fixed = wide && comparing && frame.len() > 6;
        self.viewport.set_vscrollbar_policy(if fixed {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::Never
        });
        // Leave room for nine standard rows, including the pinned one.
        // Let shorter sets shrink when filtering or folding groups.
        let body_height = if reference.is_some() { 320 } else { 360 };
        if self.viewport.max_content_height() != if fixed { body_height } else { -1 } {
            self.viewport.set_min_content_height(-1);
            self.viewport
                .set_max_content_height(if fixed { body_height } else { -1 });
        }
        let mut visible = BTreeSet::new();
        let mut previous = None;
        for ids in &plan.groups {
            let mut key = ids.clone();
            key.sort_unstable();
            let expanded = self.expanded.borrow().contains(&key);
            for (index, id) in ids.iter().enumerate() {
                if index > 0 && !expanded {
                    break;
                }
                let row = &rows[id];
                let tile = &row.tile;
                visible.insert(*id);
                tile.set_visible(true);
                let locked = fixed && opts.pin == Some(*id);
                let parent = if locked { &self.pinned } else { &self.list };
                if tile.parent().as_ref() != Some(parent.upcast_ref()) {
                    move_to(tile, parent);
                }
                if !locked {
                    if tile.prev_sibling() != previous {
                        self.list.reorder_child_after(tile, previous.as_ref());
                    }
                    previous = Some(tile.clone().upcast::<gtk::Widget>());
                }
                row.arrange(wide, comparing);
                let group = index == 0 && ids.len() > 1;
                row.individual.set_visible(!group || expanded);
                row.details.set_visible(!group || expanded);
                if comparing {
                    let data = &frame[frame.binary_search_by_key(id, |r| r.id).unwrap()];
                    row.matrix.update(
                        lang,
                        data,
                        reference,
                        if group { &key } else { &[] },
                        expanded,
                    );
                }
            }
        }
        for (id, row) in rows.iter() {
            if !visible.contains(id) {
                row.tile.set_visible(false);
            }
        }
        self.viewport
            .set_min_content_height(if fixed && visible.len() >= 9 {
                body_height
            } else {
                -1
            });
        self.top
            .set_visible(comparing && !fixed && visible.len() > 2);
        self.expanded
            .borrow_mut()
            .retain(|ids| ids.iter().all(|id| rows.contains_key(id)));
        self.syncing.set(false);
    }
}

pub(super) struct Row {
    pub root: gtk::Box,
    pub line: gtk::Box,
    widths: &'static [i32; FIELDS],
    wide: Cell<bool>,
    bands: gtk::FlowBox,
    cells: [gtk::Box; FIELDS],
    slots: [gtk::Box; FIELDS],
    journal: Option<Button>,
    identity: gtk::Box,
    header: gtk::Box,
    pin: Button,
    pack: Button,
    group_label: Label,
    members: Rc<RefCell<Vec<PlaybackId>>>,
    status: Label,
    values: [Label; FIELDS],
    captions: [Label; FIELDS],
    pub count: Label,
}

impl Row {
    pub fn new(lang: Lang, id: PlaybackId, journal: Option<Button>) -> Self {
        let root = gtk::Box::new(Vertical, 5);
        let pack = Button::new();
        pack.set_widget_name("compare-pack");
        let group_label = wrapping();
        group_label.add_css_class("heading");
        pack.set_child(Some(&group_label));
        root.append(&pack);
        let line = gtk::Box::new(Horizontal, 3);
        root.append(&line);
        let header = gtk::Box::new(Horizontal, 3);
        let pin = Button::new();
        pin.set_widget_name("compare-pin");
        pin.add_css_class("flat");
        header.append(&pin);
        let number = Label::new(Some(&format!("#{}", id.0)));
        number.set_widget_name("compare-id");
        number.add_css_class("heading");
        number.set_xalign(0.);
        let identity = gtk::Box::new(Horizontal, 4);
        identity.append(&number);
        header.append(&identity);
        let status = wrapping();
        status.add_css_class("caption-heading");
        status.set_hexpand(true);
        identity.append(&status);
        if let Some(button) = &journal {
            button.add_css_class("vs-accent");
            button.set_halign(gtk::Align::End);
            button.set_hexpand(true);
            header.append(button);
        }
        root.append(&header);
        // Keep related fields together as the window narrows. One band
        // fits at phone width, two at the default size, three on a wide screen.
        let bands = gtk::FlowBox::builder()
            .min_children_per_line(1)
            .max_children_per_line(3)
            .homogeneous(true)
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(false)
            .build();
        let grids: [gtk::Grid; 3] = std::array::from_fn(|index| {
            // Only the channel measurements need equal widths. Give the
            // longer mute and position labels room in the other bands.
            let grid = gtk::Grid::builder()
                .column_homogeneous(index == 1)
                .column_spacing(6)
                .build();
            let part = gtk::FlowBoxChild::builder()
                .width_request(238)
                .child(&grid)
                .focusable(false)
                .build();
            bands.append(&part);
            grid
        });
        let fields = measurements::titles(lang);
        let cells = std::array::from_fn(|_| gtk::Box::new(Vertical, 1));
        let slots = std::array::from_fn(|i| {
            let slot = gtk::Box::new(Vertical, 0);
            slot.set_hexpand(true);
            grids[i / 3].attach(&slot, i as i32 % 3, 0, if i == 7 { 2 } else { 1 }, 1);
            slot
        });
        let captions = std::array::from_fn(|i| {
            let caption = wrapping();
            caption.set_text(fields[i]);
            if NAMES[i] == "positions" {
                // Reserve space for the translated unknown state only in
                // the compact layout, where captions are visible.
                caption.set_width_chars(10);
            }
            caption.add_css_class("caption");
            caption.add_css_class("vs-muted");
            caption
        });
        let values = std::array::from_fn(|i| {
            let cell = &cells[i];
            cell.append(&captions[i]);
            let value = wrapping();
            value.set_widget_name(&format!("compare-{}", NAMES[i]));
            if NAMES[i] == "mute" {
                // A translated on/off state should never split mid-word.
                value.set_wrap_mode(gtk::pango::WrapMode::Word);
            }
            value.set_selectable(true);
            value.set_max_width_chars(22);
            value.add_css_class("vs-cell");
            value.add_css_class("vs-mark");
            cell.append(&value);
            slots[i].append(cell);
            value
        });
        let count = wrapping();
        count.add_css_class("caption");
        count.set_widget_name("compare-links");
        count.set_hexpand(true);
        root.append(&bands);
        Self {
            root,
            line,
            widths: widths(lang),
            wide: Cell::default(),
            bands,
            cells,
            slots,
            journal,
            identity,
            header,
            pin,
            pack,
            group_label,
            status,
            values,
            captions,
            count,
            members: Rc::default(),
        }
    }

    pub fn arrange(&self, wide: bool, bottom: &gtk::Box) {
        if self.wide.get() == wide {
            self.line.set_visible(wide);
            return;
        }
        self.wide.set(wide);
        self.line.set_visible(wide);
        self.bands.set_visible(!wide);
        self.root.set_spacing(if wide { 0 } else { 5 });
        self.identity
            .set_orientation(if wide { Vertical } else { Horizontal });
        self.identity.set_spacing(if wide { 0 } else { 4 });
        self.header.set_hexpand(false);
        self.status.set_hexpand(!wide);
        self.identity.set_valign(gtk::Align::Center);
        self.header
            .set_width_request(if wide { ID_WIDTH } else { -1 });
        self.group_label
            .set_max_width_chars(if wide { 9 } else { 48 });
        if wide {
            move_to(&self.header, &self.line);
        } else {
            // A folded group's button replaces the identity in the wide row.
            // Restore it before using it as a sibling in the narrow layout.
            if self.pack.parent().as_ref() == Some(self.line.upcast_ref()) {
                move_to(&self.pack, &self.root);
                self.root
                    .reorder_child_after(&self.pack, None::<&gtk::Widget>);
            }
            move_to(&self.header, &self.root);
            self.root
                .reorder_child_after(&self.header, Some(&self.pack));
        }
        for (i, cell) in self.cells.iter().enumerate() {
            let value = &self.values[i];
            cell.set_width_request(if wide { self.widths[i] } else { -1 });
            cell.set_valign(gtk::Align::Center);
            cell.set_hexpand(wide && i == FIELDS - 1);
            value.set_max_width_chars(if wide { 1 } else { 22 });
            move_to(cell, if wide { &self.line } else { &self.slots[i] });
        }
        self.count.set_hexpand(!wide);
        self.count.set_max_width_chars(if wide { 1 } else { 24 });
        move_to(
            &self.count,
            if wide {
                &self.cells[FIELDS - 1]
            } else {
                bottom
            },
        );
        if let Some(journal) = &self.journal {
            journal.set_hexpand(!wide);
            move_to(journal, if wide { &self.line } else { &self.header });
        }
    }

    fn update(
        &self,
        lang: Lang,
        m: &Measurement,
        reference: Option<&Measurement>,
        group: &[PlaybackId],
        expanded: bool,
    ) {
        let pinned = reference.is_some_and(|r| r.id == m.id);
        let changes = m.changes(reference);
        self.pack.set_visible(!group.is_empty());
        let wide = self.wide.get();
        let collapsed = !group.is_empty() && !expanded;
        self.header.set_visible(!collapsed);
        let target = if wide && collapsed {
            &self.line
        } else {
            &self.root
        };
        if self.pack.parent().as_ref() != Some(target.upcast_ref()) {
            move_to(&self.pack, target);
            target.reorder_child_after(&self.pack, None::<&gtk::Widget>);
        }
        self.pack
            .set_width_request(if wide && collapsed { ID_WIDTH } else { -1 });
        if let Some(journal) = &self.journal {
            journal.set_visible(!collapsed);
        }
        if !group.is_empty() {
            self.members.replace(group.to_vec());
            let ids = if group.len() > 2 && group.windows(2).all(|w| w[1].0 - w[0].0 == 1) {
                format!("#{} – #{}", group[0].0, group[group.len() - 1].0)
            } else {
                group
                    .iter()
                    .map(|id| format!("#{}", id.0))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            show(
                &self.group_label,
                &format!(
                    "{} {} {}{}{ids}",
                    if expanded { "▴" } else { "▾" },
                    group.len(),
                    lang.tr("playbacks", "flux"),
                    if wide && collapsed { "\n" } else { " · " }
                ),
            );
            self.pack
                .update_state(&[gtk::accessible::State::Expanded(Some(expanded))]);
        }
        let tip = format!(
            "{} · #{}",
            if pinned {
                lang.tr("Unpin reference", "Retirer la référence")
            } else {
                lang.tr("Pin reference", "Épingler comme référence")
            },
            m.id.0
        );
        self.pin.set_tooltip_text(Some(&tip));
        self.pin.update_property(&[Property::Label(&tip)]);
        self.pin
            .update_state(&[gtk::accessible::State::Pressed(if pinned {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
        if wide {
            self.pin.set_icon_name(if pinned {
                "edit-clear-symbolic"
            } else {
                "view-pin-symbolic"
            });
        } else {
            self.pin.set_label(if pinned {
                lang.tr("Unpin", "Retirer")
            } else {
                lang.tr("Pin", "Épingler")
            });
        }
        let (status, class) = if pinned {
            (lang.tr("Reference", "Référence"), "vs-accent")
        } else if reference.is_none() {
            ("", "vs-muted")
        } else if changes.contains(&true) {
            (lang.tr("Different", "Écart"), "vs-amber")
        } else if (0..FIELDS).any(|i| !m.known(i) || !reference.unwrap().known(i)) {
            (lang.tr("Check", "À vérifier"), "vs-lilac")
        } else {
            (lang.tr("Identical", "Identique"), "vs-muted")
        };
        self.status
            .set_css_classes(&["caption-heading", "vs-mark", class]);
        show(&self.status, status);
        let fields = measurements::titles(lang);
        for (i, value) in self.values.iter().enumerate() {
            let caption = &self.captions[i];
            if changes[i] {
                caption.set_text(&format!("≠ {}", fields[i]));
            } else {
                caption.set_text(fields[i]);
            }
            let classes: &[&str] = if changes[i] {
                &["vs-cell", "vs-mark", "vs-amber"]
            } else if !m.known(i) {
                &["vs-cell", "vs-muted"]
            } else if i == 0 {
                &["vs-cell", "vs-accent"]
            } else {
                &["vs-cell"]
            };
            value.set_css_classes(classes);
            caption.set_visible(!wide);
            show(value, &m.cells[i]);
            value.set_tooltip_text(Some(&m.cells[i]));
            let label = format!("{} · {}", caption.text(), m.cells[i]);
            value.update_property(&[Property::Label(&label)]);
        }
        show(
            &self.count,
            &m.link_count
                .map(|n| format!("{} · {n}", lang.tr("Direct links", "Liaisons directes")))
                .unwrap_or_default(),
        );
    }
}
