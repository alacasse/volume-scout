use super::{V, model::Row};
use crate::{
    common::{draw_color, label},
    wire::Record,
};
use adw::prelude::*;
use gtk::{cairo, pango::EllipsizeMode};

pub(super) fn build(row: &Row, common: &gtk::Label, split: &adw::NavigationSplitView) -> gtk::Box {
    let record = &row.record;
    let line = gtk::Box::builder()
        .spacing(8)
        .margin_start(12)
        .margin_end(8)
        .margin_top(6)
        .margin_bottom(6)
        .height_request(46)
        .build();
    let content = gtk::Box::builder()
        .orientation(V)
        .spacing(3)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    let name = gtk::Label::builder()
        .name("history-app")
        .label(record.title.replace('\0', "�"))
        .xalign(0.)
        .single_line_mode(true)
        .ellipsize(EllipsizeMode::End)
        .hexpand(true)
        .build();
    if let Some(import) = &record.imported {
        name.set_tooltip_text(Some(&name.text()));
        name.add_css_class("heading");
        content.append(&name);
        let key = label(&import.key);
        key.set_css_classes(&["caption", "dim-label"]);
        content.append(&key);
        line.append(&content);
        line.append(
            &gtk::Label::builder()
                .label(&row.caption)
                .xalign(1.)
                .single_line_mode(true)
                .width_chars(8)
                .max_width_chars(12)
                .ellipsize(EllipsizeMode::End)
                .tooltip_text(&import.gain)
                .css_classes(["heading"])
                .build(),
        );
        return line;
    }
    line.append(
        &gtk::Label::builder()
            .name("history-time")
            .label(&record.time)
            .css_classes(["numeric", "vs-time"])
            .build(),
    );
    let icon = badge(record);
    split
        .bind_property("collapsed", &icon, "visible")
        .sync_create()
        .invert_boolean()
        .build();
    line.append(&icon);
    let group = gtk::FlowBox::builder()
        .can_target(false)
        .can_focus(false)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .selection_mode(gtk::SelectionMode::None)
        .activate_on_single_click(false)
        .min_children_per_line(1)
        .max_children_per_line(2)
        .column_spacing(8)
        .halign(gtk::Align::Start)
        .css_classes(["vs-h-identity"])
        .build();
    let opening = gtk::Label::builder()
        .label(&record.playback)
        .name("history-opening")
        .xalign(0.)
        .ellipsize(EllipsizeMode::Middle)
        .css_classes(["vs-opening"])
        .build();
    group.append(&opening);
    group.append(&name);
    common
        .bind_property("visible", &group, "visible")
        .sync_create()
        .invert_boolean()
        .build();
    content.append(&group);
    content.set_has_tooltip(true);
    content.connect_query_tooltip(move |_, _, _, _, tip| {
        if opening.is_mapped()
            && (opening.layout().is_ellipsized() || name.layout().is_ellipsized())
        {
            tip.set_text(Some(&format!("{} · {}", name.text(), opening.text())));
            return true;
        }
        false
    });
    let caption = label(&row.caption);
    caption.set_widget_name("history-summary");
    caption.add_css_class("heading");
    content.append(&caption);
    line.append(&content);
    line
}

fn badge(record: &Record) -> gtk::Widget {
    let [_, ceiling, path, mute, channels, positions, tracking] = record.filters;
    let (icon, tone) = if path {
        ("network-wired-symbolic", "vs-h-symbol")
    } else if tracking {
        ("dialog-information-symbolic", "vs-amber")
    } else if positions {
        ("object-flip-horizontal-symbolic", "vs-lilac")
    } else if record.filters.into_iter().filter(|b| *b).count() > 1 {
        ("view-grid-symbolic", "vs-h-symbol")
    } else if mute {
        ("audio-volume-muted-symbolic", "vs-amber")
    } else if ceiling {
        ("go-top-symbolic", "vs-wash")
    } else if channels {
        ("audio-speakers-symbolic", "vs-lilac")
    } else {
        ("audio-volume-high-symbolic", "vs-h-symbol")
    };
    let widget: gtk::Widget = if path || (!positions && (mute || ceiling)) {
        gtk::Image::from_icon_name(icon).upcast()
    } else {
        let draw = gtk::DrawingArea::builder()
            .content_width(17)
            .content_height(17)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let rank = record.order_by_rank;
        draw.set_draw_func(move |area, cr, _, _| {
            draw_color(cr, area.color(), None);
            cr.set_line_width(1.5);
            cr.set_line_cap(cairo::LineCap::Round);
            let stroke = |points: &[(f64, f64)]| {
                cr.move_to(points[0].0, points[0].1);
                for &(x, y) in &points[1..] {
                    cr.line_to(x, y);
                }
                let _ = cr.stroke();
            };
            if tracking {
                stroke(&[
                    (1., 9.),
                    (5., 9.),
                    (7., 2.),
                    (10., 15.),
                    (12., 9.),
                    (16., 9.),
                ]);
            } else if let Some(rank) = rank {
                for y in [4., 13.] {
                    let end = if rank { y } else { 17. - y };
                    stroke(&[(1., y), (5., y), (12., end), (16., end)]);
                    stroke(&[(13., end - 3.), (16., end), (13., end + 3.)]);
                }
            } else if channels || positions {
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
        draw.upcast()
    };
    widget.add_css_class("vs-badge");
    widget.add_css_class(tone);
    widget.set_valign(gtk::Align::Center);
    widget
}
