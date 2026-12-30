//! A setting event has a previous reading. A link event has only its
//! own number, even when two link views can be compared.
use super::{
    H, V,
    inspector::{container, selectable},
    matrix::{drawing, responsive},
};
use crate::{
    common::{draw_color, natural},
    i18n::Lang,
    wire::{Links, Receipt, ReceptionId},
};
use gtk::{cairo, prelude::*};
use std::f64::consts::{PI, TAU};

pub(super) enum Icon {
    Calendar,
    Plug,
    Origin,
    Ear,
}

pub(super) fn icon(symbol: Icon) -> gtk::DrawingArea {
    let icon = drawing(&["vs-h-symbol", "vs-muted"]);
    icon.set_can_target(false);
    icon.set_valign(gtk::Align::Start);
    icon.set_draw_func(move |area, cr, w, h| {
        if w <= 0 || h <= 0 {
            return;
        }
        let line = |x, y, u, v| {
            cr.move_to(x, y);
            cr.line_to(u, v);
        };
        cr.scale(f64::from(w) / 24., f64::from(h) / 24.);
        draw_color(cr, area.color(), None);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_width(1.8);
        match symbol {
            Icon::Calendar => {
                cr.rectangle(3., 5., 18., 16.);
                line(7.5, 3., 7.5, 7.);
                line(16.5, 3., 16.5, 7.);
                line(3., 10., 21., 10.);
                for (x, y) in [(7., 14.), (11.5, 14.), (16., 14.), (7., 17.5), (11.5, 17.5)] {
                    line(x, y, x + 1., y);
                }
            }
            Icon::Plug => {
                line(9., 3., 9., 8.);
                line(15., 3., 15., 8.);
                line(5., 8., 19., 8.);
                cr.move_to(6.5, 8.);
                cr.arc_negative(12., 11., 5.5, PI, 0.);
                cr.line_to(17.5, 8.);
                line(12., 16.5, 12., 21.);
            }
            Icon::Origin => {
                cr.arc(6., 18., 2.5, 0., TAU);
                cr.arc_negative(15., 15., 3., PI / 2., -PI / 2.);
                cr.line_to(13.5, 12.);
                cr.new_sub_path();
                cr.arc(7., 5.5, 3.3, PI, TAU + 0.91);
                cr.curve_to(7.8, 9.1, 7., 9.1, 7., 10.2);
                line(7., 12.9, 7.01, 12.9);
            }
            Icon::Ear => {
                cr.arc(12., 9.5, 7.5, PI, TAU + 0.16);
                cr.curve_to(19., 14.4, 15., 15.4, 13.8, 18.8);
                cr.curve_to(12.6, 23., 6., 22.6, 6., 18.);
                cr.new_sub_path();
                cr.arc(12., 9.5, 4., PI, TAU + 0.23);
                cr.move_to(8., 9.5);
                cr.curve_to(8., 11.9, 11.1, 10.7, 11.1, 13.4);
                cr.curve_to(11.1, 14.5, 10.5, 15.2, 9.7, 15.7);
            }
        }
        let _ = cr.stroke();
    });
    icon
}

fn connector(previous: gtk::Label, event: gtk::Label, gap: bool) -> gtk::DrawingArea {
    let track = drawing(&["vs-muted"]);
    track.set_can_target(false);
    track.set_draw_func(move |area, cr, width, _| {
        let x = f64::from(natural(&previous) + 19);
        let end = f64::from(width - natural(&event) - 21);
        if end - x < 48. {
            return;
        }
        let y = f64::from(previous.height() / 2) + 0.5;
        let mid = (x + end) / 2.;
        draw_color(cr, area.color(), None);
        cr.set_line_width(1.);
        cr.move_to(x + 5., y);
        if gap {
            cr.line_to(mid - 13., y);
            cr.move_to(mid + 13., y);
        }
        cr.line_to(end - 9., y);
        let _ = cr.stroke();
        cr.set_line_width(2.);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.arc(x, y, 4.5, 0., TAU);
        if gap {
            for start in [mid - 5.5, mid + 0.5] {
                cr.move_to(start, y + 6.);
                cr.line_to(start + 5., y - 6.);
            }
        }
        let _ = cr.stroke();
        draw_color(cr, event.color(), None);
        cr.arc(end, y, 5., 0., TAU);
        let _ = cr.fill();
        cr.set_line_width(1.);
        cr.arc(end, y, 8.5, 0., TAU);
        let _ = cr.stroke();
    });
    track
}

struct Fact {
    pair: gtk::Box,
    name: gtk::Label,
    data: gtk::Label,
}
impl Fact {
    fn new(pair: gtk::Box, name: gtk::Label, data: gtk::Label) -> Self {
        pair.append(&name);
        pair.append(&data);
        Self { pair, name, data }
    }
    fn width(&self) -> i32 {
        natural(&self.name).max(natural(&self.data))
    }
    fn align(&self, available: i32) {
        let row = available >= natural(&self.name) + natural(&self.data) + 12;
        self.pair.set_orientation(if row { H } else { V });
        self.data.set_hexpand(row);
        self.data.set_xalign(if row { 1. } else { 0. });
    }
}

fn fact(parent: &gtk::Box, symbol: Icon, title: &str, value: &str) -> (gtk::DrawingArea, Fact) {
    let group = container(H, 7, &[]);
    group.set_hexpand(true);
    let icon = icon(symbol);
    group.append(&icon);
    let fact = Fact::new(
        container(V, 3, &[]),
        selectable(title, &["vs-muted"]),
        selectable(value, &["numeric", "vs-h-name"]),
    );
    fact.pair.set_hexpand(true);
    group.append(&fact.pair);
    parent.append(&group);
    (icon, fact)
}

fn reference(
    tr: Lang,
    parent: &gtk::Box,
    id: ReceptionId,
    event: bool,
) -> (gtk::Label, gtk::Label) {
    let group = container(V, 3, &[]);
    let number = selectable(
        &tr.fmt("No. {number}", &[("number", &id)]),
        &["numeric", "vs-h-key"],
    );
    if event {
        number.add_css_class("vs-h-after");
    }
    let caption = selectable(
        if event {
            tr.tr("Event reading")
        } else {
            tr.tr("Previous reading for this playback")
        },
        &["vs-h-caption"],
    );
    group.append(&number);
    group.append(&caption);
    group.set_hexpand(true);
    parent.append(&group);
    (number, caption)
}

fn details() -> gtk::Box {
    let root = container(V, 14, &[]);
    root.set_margin_top(10);
    root
}

pub(super) fn link(tr: Lang, links: &Links) -> gtk::Box {
    let root = details();
    let band = container(H, 12, &["vs-h-band"]);
    let (event, caption) = reference(tr, &band, links.event, true);
    event.set_widget_name("history-link-receipt");
    let (icon, date) = fact(&band, Icon::Calendar, tr.tr("Event date"), &links.date);
    root.append(&responsive(&band.clone(), move |_| {
        let width = band.width();
        let required = natural(&event).max(natural(&caption)) + natural(&icon) + 7 + band.spacing();
        let columns = width >= required + date.width();
        band.set_orientation(if columns { H } else { V });
        date.align(if columns {
            0
        } else {
            width - natural(&icon) - 7
        });
    }));
    root
}

pub(super) fn thread(tr: Lang, r: &Receipt) -> gtk::Overlay {
    let root = details();
    let band = container(V, 12, &["vs-h-band"]);
    let numbers = container(H, 12, &[]);
    let (previous, first) = reference(tr, &numbers, r.previous, false);
    let (event, last) = reference(tr, &numbers, r.event, true);
    let track = connector(previous.clone(), event.clone(), r.gap);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&numbers));
    overlay.add_overlay(&track);
    band.append(&overlay);
    let rule = drawing(&["vs-h-divider"]);
    rule.set_content_height(1);
    band.append(&rule);
    let hint =
        tr.tr("This window numbers observations for all playbacks in the order they arrive.");
    let why = selectable(hint, &["vs-muted"]);
    if r.gap {
        why.set_markup(&format!(
            "<b>{}</b> {}",
            glib::markup_escape_text(tr.tr("Why the gap?")),
            glib::markup_escape_text(hint)
        ));
    }
    band.append(&why);
    root.append(&band);
    let facts = container(V, 9, &[]);
    let entries = [
        fact(&facts, Icon::Calendar, tr.tr("Event date"), &r.date),
        fact(
            &facts,
            Icon::Plug,
            tr.tr("Audio connection"),
            &tr.fmt("No. {number}", &[("number", &r.connection)]),
        ),
        fact(
            &facts,
            Icon::Origin,
            tr.tr("Origin of change"),
            tr.ctx("Origin of change", "Unknown"),
        ),
    ];
    root.append(&facts);
    let mut extras = vec![];
    for extra in &r.supplemental {
        let group = container(V, 6, &["vs-h-extra"]);
        let name = selectable(&extra.name, &["vs-h-name"]);
        if let Some(after) = &extra.event {
            group.append(&name);
            for (number, value) in [(r.previous, &extra.previous), (r.event, after)] {
                let key = selectable(
                    &tr.fmt("No. {number}", &[("number", &number)]),
                    &["numeric", "vs-muted"],
                );
                let row = Fact::new(container(V, 3, &[]), key, selectable(value, &["numeric"]));
                group.append(&row.pair);
                extras.push(row);
            }
        } else {
            extras.push(Fact::new(
                group.clone(),
                name,
                selectable(&extra.previous, &["numeric"]),
            ));
        }
        root.append(&group);
    }
    responsive(&root, move |_| {
        let width = rule.width();
        let keys = natural(&previous) + natural(&event);
        let groups = natural(&previous).max(natural(&first)) + natural(&event).max(natural(&last));
        let stacked = width < (keys + 88).max(groups + numbers.spacing());
        numbers.set_orientation(if stacked { V } else { H });
        for item in [&event, &last] {
            item.set_xalign(if stacked { 0. } else { 1. });
        }
        track.set_visible(!stacked);
        let pad = natural(&entries[0].0) + 7;
        let required: i32 = entries.iter().map(|(_, fact)| fact.width() + pad).sum();
        let columns = width >= required + 2 * facts.spacing();
        facts.set_orientation(if columns { H } else { V });
        for (_, entry) in &entries {
            entry.align(if columns { 0 } else { facts.width() - pad });
        }
        for extra in &extras {
            extra.align(facts.width());
        }
    })
}
