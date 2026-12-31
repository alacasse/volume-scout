//! One inspector per window, shared by both live scopes and all filters.
use super::{
    H, V,
    matrix::{Matrix, drawing},
    model::Row,
    receipt,
};
use crate::{
    Ui,
    common::{MAX_GAIN, draw_color, draw_gain, label, mute_icon_name, restore_focus},
    i18n::Lang,
    wire::{self, Field, LinkKind, Setting, Trend},
};
use gtk::{pango, prelude::*};
use std::{cell::RefCell, f64::consts::TAU, rc::Rc};

pub(super) fn container(axis: gtk::Orientation, gap: i32, classes: &[&str]) -> gtk::Box {
    gtk::Box::builder()
        .orientation(axis)
        .spacing(gap)
        .css_classes(classes)
        .build()
}
pub(super) fn text(value: &str, classes: &[&str]) -> gtk::Label {
    let item = label(value);
    item.set_css_classes(classes);
    item
}
pub(super) fn selectable(value: &str, classes: &[&str]) -> gtk::Label {
    let item = text(value, classes);
    item.set_selectable(true);
    item.set_valign(gtk::Align::Start);
    item
}
pub(super) fn centered(value: &str, classes: &[&str]) -> gtk::Label {
    let item = text(value, classes);
    item.set_xalign(0.5);
    item.set_justify(gtk::Justification::Center);
    item
}

pub(super) struct Inspector {
    ui: Ui,
    pub root: gtk::Box,
    pub body: gtk::Box,
    pub technical: gtk::Expander,
    ear: gtk::DrawingArea,
    footnote: gtk::Label,
    selected: RefCell<Option<Rc<Row>>>,
}

impl Inspector {
    pub fn new(ui: Ui) -> Self {
        let root = gtk::Box::builder()
            .orientation(V)
            .spacing(10)
            .name("history-inspector")
            .margin_start(12)
            .margin_end(12)
            .margin_top(10)
            .margin_bottom(12)
            .build();
        let body = container(V, 5, &["vs-h-card", "vs-h-body"]);
        let technical = gtk::Expander::builder()
            .name("history-technical")
            .css_classes(["vs-h-card", "vs-h-disclosure"])
            .label(ui.tr.tr("Reception details"))
            .build();
        let footer = container(H, 9, &["vs-h-foot"]);
        let ear = receipt::icon(receipt::Icon::Ear);
        let footnote = text("", &["vs-muted"]);
        footer.append(&ear);
        footer.append(&footnote);
        root.append(&body);
        root.append(&technical);
        root.append(&footer);
        Self {
            ui,
            root,
            body,
            technical,
            ear,
            footnote,
            selected: RefCell::default(),
        }
    }

    pub fn clear(&self) {
        if self.technical.is_mapped()
            && (self.body.focus_child().is_some()
                || self
                    .technical
                    .child()
                    .is_some_and(|d| d.focus_child().is_some()))
        {
            restore_focus(&self.technical, None);
        }
        while let Some(child) = self.body.first_child() {
            self.body.remove(&child);
        }
        self.technical.set_child(gtk::Widget::NONE);
        self.selected.take();
    }

    pub fn show(&self, row: &Rc<Row>) -> bool {
        if self
            .selected
            .borrow()
            .as_ref()
            .is_some_and(|old| Rc::ptr_eq(row, old))
        {
            return false;
        }
        self.clear();
        self.selected.replace(Some(row.clone()));
        let record = &row.record;
        let tr = self.ui.tr;
        self.ear.set_visible(record.comparison.is_some());
        self.technical.set_visible(record.imported.is_none());
        if let Some(archive) = &record.imported {
            imported(tr, &self.body, &record.title, archive);
            self.footnote.set_text(tr.tr("This entry has no time or playback number. Its key cannot tie it to a playback in this window."));
            return true;
        }
        let source = container(H, 5, &["vs-h-name", "vs-h-source"]);
        source.append(&selectable(
            &format!("{}  ·  {}", record.title, record.playback),
            &[],
        ));
        self.body.append(&source);
        if let Some(evidence) = &record.comparison {
            self.technical
                .set_child(Some(&receipt::thread(tr, &evidence.receipt)));
            comparison(&self.ui, &self.body, row, evidence);
            self.footnote
                .set_text(tr.tr("These settings do not measure what you hear."));
        } else if let (Some(links), Some(view)) = (&record.links, &row.links) {
            self.technical
                .set_child(Some(&connections(tr, &self.body, links, view)));
            self.footnote.set_text(tr.tr("Only direct links are shown. They do not establish audibility or a physical connection."));
        } else {
            self.technical.set_visible(false);
            self.footnote.set_text("");
            self.body.append(&selectable(&record.details, &[]));
        }
        true
    }
}

fn imported(tr: Lang, body: &gtk::Box, title: &str, archive: &wire::Imported) {
    let source = container(H, 5, &["vs-h-name", "vs-accent"]);
    source.append(&gtk::Image::from_icon_name("document-open-symbolic"));
    source.append(&selectable(
        tr.tr("Imported at startup · Origin unknown"),
        &[],
    ));
    body.append(&source);
    body.append(&text(title, &["title-2", "vs-h-title"]));
    let key = text(&archive.key, &["monospace"]);
    key.set_selectable(true);
    body.append(&key);
    let block = container(V, 2, &["vs-block", "vs-wash"]);
    let grid = gtk::Grid::builder()
        .row_spacing(5)
        .column_spacing(8)
        .build();
    for (i, (name, value)) in [
        (tr.tr("Historical gain"), &archive.gain),
        (tr.tr("Mute"), &archive.mute),
    ]
    .into_iter()
    .enumerate()
    {
        let data = text(value, &["heading", "numeric"]);
        data.set_selectable(true);
        data.set_hexpand(true);
        data.set_xalign(1.);
        data.set_justify(gtk::Justification::Right);
        grid.attach(&label(name), 0, i as i32, 1, 1);
        grid.attach(&data, 1, i as i32, 1, 1);
    }
    block.append(&grid);
    body.append(&block);
}

fn title(symbol: &str, value: &str, name: &str) -> gtk::Box {
    let line = container(H, 8, &["vs-h-heading"]);
    let icon = gtk::Image::from_icon_name(symbol);
    icon.set_icon_size(gtk::IconSize::Large);
    icon.add_css_class("vs-accent");
    line.append(&icon);
    let caption = selectable(value, &["vs-h-title"]);
    caption.set_widget_name(name);
    line.append(&caption);
    line
}

pub(super) fn link_fact(name: &str, value: &str, classes: &[&str]) -> gtk::Label {
    let label = selectable(value, classes);
    label.set_widget_name(&format!("history-link-{name}"));
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrInt::new_insert_hyphens(false));
    label.set_attributes(Some(&attrs));
    label
}
fn link_value(name: &str, value: &str, changed: bool) -> gtk::Label {
    let label = link_fact(name, value, &["numeric"]);
    label.set_valign(gtk::Align::Center);
    label.set_xalign(0.5);
    label.set_justify(gtk::Justification::Center);
    if changed {
        label.add_css_class("vs-h-after");
    }
    label
}
fn connections(
    tr: Lang,
    body: &gtk::Box,
    links: &wire::Links,
    view: &super::links::LinkView,
) -> gtk::Box {
    body.append(&title(
        "network-wired-symbolic",
        &view.title,
        "history-link-title",
    ));
    if let Some(note) = &view.note {
        body.append(&link_fact("context", note, &["heading"]));
    }
    let details = receipt::link(tr, links);
    for (role, note) in &view.markers {
        details.append(&link_fact(role, note, &["numeric", "vs-muted"]));
    }
    if links.kind == LinkKind::Change || !view.groups.is_empty() {
        let mut grid = Matrix::new(
            tr,
            (links.kind == LinkKind::Change).then(|| tr.tr("Visible links")),
        );
        if links.kind == LinkKind::Change
            && let (Some(a), Some(b)) = (links.before_count, links.after_count)
        {
            grid.pair(
                &link_fact("total", tr.tr("Total"), &["heading"]),
                &link_value("before", &a.to_string(), false),
                &link_value("after", &b.to_string(), a != b),
                a != b,
            );
        }
        if !view.groups.is_empty() {
            details.append(&link_fact(
                "direction",
                tr.tr("Playback ports → destination ports"),
                &["heading"],
            ));
            for group in &view.groups {
                grid.append(&link_fact("destination", &group.name, &["vs-h-stripe"]));
                if let Some(number) = &group.number {
                    details.append(&link_fact("group", number, &["vs-h-name", "vs-h-extra"]));
                }
                for path in &group.paths {
                    let field = link_fact(path.role, &path.channel, &["vs-h-name"]);
                    field.set_valign(gtk::Align::Center);
                    if let Some(before) = &path.before {
                        let changed = matches!(path.role, "added" | "removed");
                        grid.pair(
                            &field,
                            &link_value("before", before, false),
                            &link_value("after", &path.after, changed),
                            changed,
                        );
                    } else {
                        grid.single(&field, &link_fact("after", &path.after, &[]), false);
                    }
                    details.append(&link_fact("ports", &path.ports, &["numeric"]));
                }
            }
            details.append(&link_fact(
                "scope",
                tr.tr("Port numbers apply only to this comparison."),
                &["vs-muted"],
            ));
        }
        grid.finish(body);
    }
    if links.after_count == Some(0) {
        body.append(&link_fact(
            "context",
            tr.tr("No visible links"),
            &["heading", "vs-h-note"],
        ));
    }
    details
}

fn value(s: &str, missing: bool) -> gtk::Label {
    let item = centered(s, &["numeric", "vs-h-level"]);
    item.set_selectable(true);
    if missing {
        item.add_css_class("vs-h-missing");
    }
    item
}
fn mute_image(mute: Option<bool>) -> gtk::Image {
    gtk::Image::builder()
        .icon_name(mute_icon_name(mute))
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

fn cell(ui: &Ui, s: &str, levels: Option<[f64; 2]>, new: bool, mute: Option<bool>) -> gtk::Box {
    let cell = container(V, 2, &[]);
    cell.set_valign(gtk::Align::Center);
    let line = container(H, 4, &[]);
    line.set_halign(gtk::Align::Center);
    if let Some(enabled) = mute {
        line.append(&mute_image(mute));
        if enabled {
            line.add_css_class("vs-h-muted");
        }
    }
    let item = value(s, s == "—");
    if new {
        item.add_css_class("vs-h-after");
    }
    line.append(&item);
    cell.append(&line);
    if let Some([a, b]) = levels {
        let track = container(H, 0, &["vs-h-track"]);
        let bar = drawing(&[if new { "vs-h-after" } else { "vs-h-before" }]);
        bar.set_content_height(22);
        bar.set_hexpand(true);
        let ui = ui.clone();
        let maximum = MAX_GAIN.max(a).max(b);
        let level = if new { b } else { a };
        bar.set_draw_func(move |area, cr, w, h| {
            let color = area.color();
            let bg = if ui.segmented() {
                area.parent().map(|p| p.color())
            } else {
                None
            };
            draw_gain(cr, w, h, Some(level), color, color, ui.ink(), bg, maximum);
            #[cfg(test)]
            super::tests::record_gauge(level, maximum, bg.is_some());
        });
        track.append(&bar);
        cell.append(&track);
    }
    cell
}

fn section(name: &str) -> gtk::Label {
    text(name, &["vs-h-stripe"])
}

fn symbol(item: &wire::Evidence) -> &'static str {
    match item.pairs.as_slice() {
        [] if !item.tracking.is_empty() => "dialog-information-symbolic",
        [] => "audio-speakers-symbolic",
        [pair] if item.channels.is_none() && item.positions.is_none() => match pair.setting {
            Setting::Ceiling(()) => "go-top-symbolic",
            Setting::Mute(_, enabled) => mute_icon_name(Some(enabled)),
            Setting::Gain(..) => "audio-volume-high-symbolic",
        },
        _ => "view-grid-symbolic",
    }
}

fn comparison(ui: &Ui, body: &gtk::Box, row: &Row, item: &wire::Evidence) {
    let tr = ui.tr;
    body.append(&title(
        symbol(item),
        row.channel_title.as_deref().unwrap_or(&item.title),
        "history-setting-title",
    ));
    let mut grid = Matrix::new(tr, Some(tr.tr("Setting")));
    for pair in &item.pairs {
        let (levels, before, after) = match pair.setting {
            Setting::Gain(a, b) => (Some([a, b]), None, None),
            Setting::Mute(a, b) => (None, Some(a), Some(b)),
            Setting::Ceiling(()) => (None, None, None),
        };
        grid.pair(
            &text(&pair.name, &["heading"]),
            &cell(ui, &pair.from, levels, false, before),
            &cell(ui, &pair.to, levels, true, after),
            true,
        );
    }
    channels(
        ui,
        &mut grid,
        item,
        row.record.order_by_rank.unwrap_or(false),
    );
    // A lone tracking change already names the transition and setting in
    // the main title. Other changes can retain evidence after a filter expires.
    let tracking_only = row.record.filters == [false, false, false, false, false, false, true]
        && item.tracking.len() == 1;
    for entry in &item.tracking {
        tracking(tr, &mut grid, entry, tracking_only);
    }
    let unchanged = tr.plural(
        "Unchanged setting",
        "Unchanged settings",
        item.identical_fields.len(),
    );
    for (name, fields, missing) in [
        (tr.tr("New reference"), &item.baseline_fields, false),
        (&unchanged, &item.identical_fields, false),
        (tr.tr("Missing information"), &item.missing_fields, true),
    ] {
        if fields.is_empty() {
            continue;
        }
        grid.append(&section(name));
        for field in fields {
            let line = container(H, 8, &[]);
            if field.id == Field::Mute {
                line.append(&mute_image(field.mute));
            }
            line.append(&value(&field.value, missing));
            grid.single(
                &text(&field.name, &["vs-h-name"]),
                &line,
                field.mute == Some(true),
            );
        }
    }
    grid.finish(body);
}

fn tracking(tr: Lang, grid: &mut Matrix, event: &wire::Tracking, tracking_only: bool) {
    let n = event.affected.len();
    if n == 1 {
        if !tracking_only {
            grid.append(&section(&event.title));
        }
    } else if event.resumed {
        grid.append(&section(&tr.plural(
            "Tracking resumed for {n} setting",
            "Tracking resumed for {n} settings",
            n,
        )));
    } else {
        grid.append(&section(&tr.plural(
            "Tracking interrupted for {n} setting",
            "Tracking interrupted for {n} settings",
            n,
        )));
    }
    grid.append(&text(&event.note, &["vs-muted", "vs-h-note"]));
    for field in &event.fields {
        let state = |missing: bool| -> gtk::Widget {
            let label = value(
                if missing {
                    &field.unknown
                } else {
                    &field.value
                },
                missing,
            );
            if field.id != Field::Mute {
                return label.upcast();
            }
            let line = container(H, 4, &[]);
            line.set_halign(gtk::Align::Center);
            line.append(&mute_image(if missing { None } else { field.mute }));
            line.append(&label);
            line.upcast()
        };
        grid.pair(
            &text(&field.name, &["vs-h-name"]),
            &state(event.resumed),
            &state(!event.resumed),
            true,
        );
    }
}

fn channels(ui: &Ui, grid: &mut Matrix, item: &wire::Evidence, by_rank: bool) {
    let tr = ui.tr;
    let channels = item.channels.as_ref();
    let order = channels.and_then(|c| c.order.as_ref());
    if let (Some(ch), Some(order)) = (channels, order) {
        grid.append(&section(if by_rank {
            tr.tr("Received order · by index")
        } else {
            tr.tr("Received order · by side")
        }));
        grid.append(&diagram(ch, order, by_rank, &grid.headers));
    } else if let Some((a, b)) = &item.positions {
        grid.pair(
            &text(tr.tr("Positions"), &["heading"]),
            &value(a, false),
            &cell(ui, b, None, true, None),
            true,
        );
    }
    let Some(ch) = channels else {
        return;
    };
    if !order.is_some_and(|o| o.same_sides)
        && (item.positions.is_none() || ch.rows.iter().any(|(_, a, b)| a != b))
    {
        grid.append(&section(if ch.by_side {
            tr.tr("Channels")
        } else {
            tr.tr("Channels · by index")
        }));
        for (i, (name, a, b)) in ch.rows.iter().enumerate() {
            let field = container(V, 0, &[]);
            field.set_valign(gtk::Align::Center);
            field.append(&text(name, &["heading"]));
            let levels = ch.trends.get(i).copied().flatten().and_then(|trend| {
                let caption = match trend {
                    Trend::Up => tr.tr("↗ Up"),
                    Trend::Down => tr.tr("↘ Down"),
                    Trend::Same => tr.tr("Same"),
                };
                field.append(&text(caption, &["caption", "vs-muted"]));
                ch.levels.get(i).copied().flatten()
            });
            let left = cell(ui, a, levels, false, None);
            if levels.is_some_and(|[a, b]| a == b) {
                grid.shared_level(&field, &left);
            } else {
                grid.pair(
                    &field,
                    &left,
                    &cell(ui, b, levels, levels.is_some(), None),
                    levels.is_some(),
                );
            }
        }
    }
    if order.is_some() || !ch.by_side {
        let why = if !ch.by_side && item.explanation.is_empty() {
            tr.tr("An index identifies the position in the list, not a speaker.")
        } else {
            &item.explanation
        };
        if !why.is_empty() {
            grid.append(&text(why, &["vs-muted", "vs-h-note"]));
        }
    }
}

fn diagram(
    ch: &wire::Channels,
    order: &wire::Order,
    by_rank: bool,
    headers: &[gtk::Label; 2],
) -> gtk::Box {
    let root = container(V, 0, &["vs-h-rule"]);
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(6)
        .build();
    for (column, entries, header) in [
        (0, order.before, &headers[0]),
        (7, order.after, &headers[1]),
    ] {
        let caption = centered(&header.text(), &["vs-h-name"]);
        header
            .bind_property("visible", &caption, "visible")
            .sync_create()
            .invert_boolean()
            .build();
        grid.attach(&caption, column, 0, 3, 1);
        let ends = container(V, 0, &[]);
        ends.set_homogeneous(true);
        for (side, _) in entries {
            let Some((name, before, after)) = ch.rows.get(side) else {
                continue;
            };
            let title = if column == 0 {
                format!("{name}  {before}")
            } else {
                format!("{after}  {name}")
            };
            let item = label(&title);
            item.set_selectable(true);
            item.set_xalign(if column == 0 { 1. } else { 0. });
            item.set_margin_top(if by_rank { 9 } else { 15 });
            item.set_margin_bottom(item.margin_top());
            ends.append(&item);
        }
        grid.attach(&ends, column, 1, 3, 1);
    }
    let lines = drawing(&[]);
    let first = order.before[0].0;
    lines.set_draw_func(move |area, cr, w, h| {
        draw_color(cr, area.color(), None);
        let (w, h) = (f64::from(w), f64::from(h));
        for n in 0..2 {
            let y = h * (0.25 + n as f64 * 0.5);
            let end = if by_rank { y } else { h - y };
            let dashed = if by_rank { n == 1 } else { n != first };
            cr.set_line_width(if by_rank { 2. } else { 3. });
            if dashed {
                cr.set_dash(&[7., 5.], 0.);
            }
            cr.move_to(4., y);
            cr.curve_to(w * 0.44, y, w * 0.56, end, w - 4., end);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.);
            for (x, cy) in [(4., y), (w - 4., end)] {
                cr.arc(x, cy, 3., 0., TAU);
                let _ = cr.fill();
            }
        }
    });
    grid.attach(&lines, 3, 1, 4, 1);
    root.append(&grid);
    root
}
