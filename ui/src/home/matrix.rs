//! A comparison row moves the same selectable values between labeled bands
//! and the table. Its playback details are shared with the ordinary view.
use super::{model::changes, move_to, show, wrapping};
use crate::{
    common::accessible_label,
    i18n::Lang,
    wire::{FIELDS, Measurement, OpeningId},
};
use gtk::{
    Orientation::{Horizontal as H, Vertical as V},
    prelude::*,
};
use std::cell::{Cell, RefCell};

pub(super) const GAP: i32 = 9;
pub(super) const NAMES: [&str; FIELDS] = [
    "gain",
    "ceiling",
    "mute",
    "left",
    "right",
    "levels",
    "positions",
    "destination",
];

pub(super) fn titles(tr: Lang) -> [&'static str; FIELDS] {
    [
        tr.tr("Gain"),
        tr.tr("Ceiling"),
        tr.tr("Mute"),
        tr.tr("Left"),
        tr.tr("Right"),
        tr.tr("Received levels"),
        tr.tr("Positions"),
        tr.tr("Destinations"),
    ]
}

pub(super) struct Field {
    slot: gtk::Box,
    caption: gtk::Label,
    pub cell: gtk::Box,
    pub value: gtk::Label,
}

impl Field {
    fn new(name: &str, title: &str) -> Self {
        let slot = gtk::Box::new(V, 0);
        slot.set_hexpand(true);
        let cell = gtk::Box::new(V, 1);
        let caption = wrapping(title);
        if name == "positions" {
            caption.set_width_chars(10);
        }
        caption.set_css_classes(&["caption", "vs-muted"]);
        let value = wrapping("");
        value.set_widget_name(&format!("compare-{name}"));
        if name == "mute" {
            value.set_wrap_mode(gtk::pango::WrapMode::Word);
        }
        value.set_selectable(true);
        value.set_max_width_chars(22);
        cell.append(&caption);
        cell.append(&value);
        slot.append(&cell);
        Self {
            slot,
            caption,
            cell,
            value,
        }
    }

    fn update(&self, title: &str, text: &str, changed: bool, known: bool, gain: bool, wide: bool) {
        let classes: &[&str] = if changed {
            &["vs-cell", "vs-mark", "vs-amber"]
        } else if !known {
            &["vs-cell", "vs-muted"]
        } else if gain {
            &["vs-cell", "vs-accent"]
        } else {
            &["vs-cell"]
        };
        self.value.set_css_classes(classes);
        let caption = if changed {
            format!("≠ {title}")
        } else {
            title.to_owned()
        };
        self.caption.set_text(&caption);
        self.caption.set_visible(!wide);
        show(&self.value, text);
        self.value.set_tooltip_text(Some(&self.value.text()));
        accessible_label(&self.value, &format!("{caption} · {text}"));
    }
}

pub(super) struct Matrix {
    tr: Lang,
    wide: Cell<bool>,
    group_label: gtk::Label,
    line: gtk::Box,
    identity: gtk::Box,
    bands: gtk::FlowBox,
    pub members: RefCell<Vec<OpeningId>>,
    pub root: gtk::Box,
    pub actions: gtk::Box,
    pub first: gtk::Box,
    pub header: gtk::Box,
    pub pin: gtk::Button,
    pub pack: gtk::Button,
    pub journal: Option<gtk::Button>,
    pub status: gtk::Label,
    pub count: gtk::Label,
    pub fields: [Field; FIELDS],
}

impl Matrix {
    pub fn new(tr: Lang, opening: OpeningId, journal: Option<gtk::Button>) -> Self {
        let root = gtk::Box::new(V, 5);
        let group_label = wrapping("");
        group_label.add_css_class("heading");
        let pack = gtk::Button::builder().child(&group_label).build();
        pack.set_widget_name("compare-pack");
        root.append(&pack);
        let line = gtk::Box::new(H, GAP);
        let first = gtk::Box::new(V, 0);
        first.set_hexpand(false);
        let actions = gtk::Box::new(H, 3);
        line.append(&first);
        line.append(&actions);
        root.append(&line);
        let header = gtk::Box::new(H, 3);
        let pin = gtk::Button::new();
        pin.set_widget_name("compare-pin");
        pin.add_css_class("flat");
        header.append(&pin);
        let identity = gtk::Box::new(H, 4);
        identity.set_hexpand(true);
        let number = gtk::Label::new(Some(&format!("#{opening}")));
        number.set_selectable(true);
        number.set_widget_name("compare-id");
        number.set_xalign(0.);
        number.add_css_class("heading");
        identity.append(&number);
        let status = wrapping("");
        // The first width measurement can precede the first comparison.
        // Measure the status using its final font from the start.
        status.add_css_class("caption-heading");
        status.set_hexpand(true);
        identity.append(&status);
        header.append(&identity);
        if let Some(button) = &journal {
            button.add_css_class("vs-accent");
            button.set_halign(gtk::Align::End);
            header.append(button);
        }
        root.append(&header);
        let bands = gtk::FlowBox::builder()
            .min_children_per_line(1)
            .max_children_per_line(3)
            .homogeneous(true)
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(false)
            .build();
        let titles = titles(tr);
        let fields = std::array::from_fn(|i| Field::new(NAMES[i], titles[i]));
        for (index, band) in fields.chunks(3).enumerate() {
            let grid = gtk::Grid::builder()
                .column_homogeneous(index == 1)
                .column_spacing(6)
                .build();
            for (column, field) in band.iter().enumerate() {
                grid.attach(
                    &field.slot,
                    column as i32,
                    0,
                    if column + 1 == band.len() {
                        4 - band.len() as i32
                    } else {
                        1
                    },
                    1,
                );
            }
            bands.append(
                &gtk::FlowBoxChild::builder()
                    .width_request(238)
                    .child(&grid)
                    .focusable(false)
                    .build(),
            );
        }
        root.append(&bands);
        let count = wrapping("");
        count.add_css_class("caption");
        count.set_widget_name("compare-links");
        count.set_hexpand(true);
        Self {
            tr,
            wide: Cell::new(false),
            group_label,
            line,
            identity,
            bands,
            members: RefCell::default(),
            root,
            actions,
            first,
            header,
            pin,
            pack,
            journal,
            status,
            count,
            fields,
        }
    }

    pub fn arrange(&self, wide: bool, bottom: &gtk::Box) {
        self.line.set_visible(wide);
        if self.wide.replace(wide) == wide {
            return;
        }
        self.bands.set_visible(!wide);
        self.root.set_spacing(if wide { 0 } else { 5 });
        self.identity.set_orientation(if wide { V } else { H });
        self.identity.set_spacing(if wide { 0 } else { 4 });
        self.header.set_hexpand(false);
        self.status.set_hexpand(!wide);
        self.identity.set_valign(gtk::Align::Center);
        self.status.set_max_width_chars(if wide { 1 } else { 48 });
        self.group_label
            .set_max_width_chars(if wide { 1 } else { 48 });
        if wide {
            move_to(&self.header, &self.first);
        } else {
            if self.pack.parent().as_ref() == Some(self.first.upcast_ref()) {
                move_to(&self.pack, &self.root);
                self.root.reorder_child_after(&self.pack, gtk::Widget::NONE);
            }
            move_to(&self.header, &self.root);
            self.root
                .reorder_child_after(&self.header, Some(&self.pack));
        }
        for (i, field) in self.fields.iter().enumerate() {
            field.cell.set_valign(gtk::Align::Center);
            field.cell.set_hexpand(wide && i == FIELDS - 1);
            field.value.set_max_width_chars(if wide { 1 } else { 22 });
            if !wide {
                field.cell.set_width_request(-1);
            }
            move_to(&field.cell, if wide { &self.line } else { &field.slot });
        }
        let last = &self.fields[FIELDS - 1].cell;
        if wide {
            self.line.reorder_child_after(&self.actions, Some(last));
        }
        self.count.set_hexpand(!wide);
        self.count.set_max_width_chars(if wide { 1 } else { 24 });
        move_to(&self.count, if wide { last } else { bottom });
        if let Some(button) = &self.journal {
            move_to(button, if wide { &self.actions } else { &self.header });
        }
    }

    fn group(&self, group: &[OpeningId], expanded: bool) {
        *self.members.borrow_mut() = group.to_vec();
        self.pack.set_visible(!group.is_empty());
        let collapsed = !group.is_empty() && !expanded;
        self.header.set_visible(!collapsed);
        let inline = self.wide.get() && collapsed;
        let target = if inline { &self.first } else { &self.root };
        if self.pack.parent().as_ref() != Some(target.upcast_ref()) {
            move_to(&self.pack, target);
            target.reorder_child_after(&self.pack, gtk::Widget::NONE);
        }
        if let Some(button) = &self.journal {
            button.set_visible(!collapsed);
        }
        if let [first, .., last] = group {
            let ids = if group.len() > 2 && last.0 - first.0 == (group.len() - 1) as u64 {
                format!("#{first} – #{last}")
            } else {
                group
                    .iter()
                    .map(|i| format!("#{i}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let arrow = if expanded { "▴" } else { "▾" };
            let sep = if inline { "\n" } else { " · " };
            let count = self.tr.plural("{n} playback", "{n} playbacks", group.len());
            show(&self.group_label, &format!("{arrow} {count}{sep}{ids}"));
            accessible_label(&self.pack, &format!("{count} · {ids}"));
            self.pack
                .update_state(&[gtk::accessible::State::Expanded(Some(expanded))]);
        }
    }

    fn pin(&self, opening: OpeningId, pinned: bool) {
        let tr = self.tr;
        let tip = if pinned {
            tr.fmt("Unpin reference · #{opening}", &[("opening", &opening)])
        } else {
            tr.fmt("Pin reference · #{opening}", &[("opening", &opening)])
        };
        self.pin.set_tooltip_text(Some(&tip));
        accessible_label(&self.pin, &tip);
        let state = if pinned {
            gtk::AccessibleTristate::True
        } else {
            gtk::AccessibleTristate::False
        };
        self.pin
            .update_state(&[gtk::accessible::State::Pressed(state)]);
        if self.wide.get() {
            self.pin.set_icon_name(if pinned {
                "edit-clear-symbolic"
            } else {
                "view-pin-symbolic"
            });
        } else {
            self.pin
                .set_label(if pinned { tr.tr("Unpin") } else { tr.tr("Pin") });
        }
    }

    pub fn update(
        &self,
        row: &Measurement,
        reference: Option<&Measurement>,
        group: &[OpeningId],
        expanded: bool,
    ) {
        let tr = self.tr;
        let pinned = reference.is_some_and(|r| r.id == row.id);
        let different = changes(row, reference);
        self.group(group, expanded);
        self.pin(row.id, pinned);
        let (status, color) = match reference {
            None => ("", "vs-muted"),
            Some(_) if pinned => (tr.tr("Reference"), "vs-accent"),
            Some(_) if different.contains(&true) => (tr.tr("Different"), "vs-amber"),
            Some(r) if !row.complete || !r.complete => (tr.tr("Check"), "vs-lilac"),
            Some(_) => (tr.tr("Identical"), "vs-muted"),
        };
        self.status
            .set_css_classes(&["caption-heading", "vs-mark", color]);
        show(&self.status, status);
        for (i, title) in titles(tr).into_iter().enumerate() {
            self.fields[i].update(
                title,
                &row.cells[i],
                different[i],
                row.known[i],
                i == 0,
                self.wide.get(),
            );
        }
        let count = row
            .link_count
            .map(|count| tr.fmt("Direct links · {count}", &[("count", &count)]))
            .unwrap_or_default();
        show(&self.count, &count);
    }
}
