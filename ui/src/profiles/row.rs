//! Reposition the same selectable labels in their grid at every width.
use super::{secondary, text};
use crate::{
    Ui,
    common::{
        MAX_GAIN, accessible_label, draw_gain, mute_icon_name, natural, scale_description,
        text_width,
    },
    i18n::Lang,
    wire::Profile,
};
use gtk::prelude::*;

const GAP: i32 = 12;
type Cells = [(i32, i32, i32); 5]; // column, row, span
const WIDE: Cells = [(0, 0, 15), (15, 0, 11), (26, 0, 9), (35, 0, 8), (43, 0, 6)];
const STACKED: Cells = [(0, 0, 31), (0, 1, 31), (0, 2, 9), (9, 2, 12), (21, 2, 10)];
const VERTICAL: Cells = [(0, 0, 1), (0, 1, 1), (0, 2, 1), (0, 3, 1), (0, 4, 1)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Wide,
    Stacked,
    Vertical,
}

// GtkGrid gives every column a whole number of pixels. Reserve the gap
// inside each field so the same limits work for headings and records.
fn fits(width: i32, cells: &[(i32, i32, i32)], widths: &[i32]) -> bool {
    let unit = width / cells.iter().map(|c| c.2).sum::<i32>();
    cells
        .iter()
        .zip(widths)
        .all(|(cell, needed)| unit * cell.2 >= needed + GAP)
}

pub(super) fn arrangement(columns: &gtk::Grid, rows: &[Row], width: i32) -> Layout {
    let headings = WIDE.map(|(col, _, _)| {
        let label = columns
            .child_at(col, 0)
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap();
        text_width(&label, &label.text())
    });
    let mut wide = fits(width, &WIDE, &headings);
    if let Some(row) = rows.first() {
        let captions = row
            .captions
            .each_ref()
            .map(|label| text_width(label, &label.text()));
        // A wide table does not show captions.
        let mut stacked = fits(width, &STACKED[2..], &captions);
        for row in rows.iter().filter(|r| r.card.get_visible()) {
            let widths = row.widths();
            wide &= fits(width, &WIDE, &widths);
            stacked &= fits(width, &STACKED[2..], &widths[2..]);
            if !wide && !stacked {
                return Layout::Vertical;
            }
        }
        if !wide {
            return Layout::Stacked;
        }
    }
    Layout::Wide
}

pub(super) fn position(
    grid: &gtk::Grid,
    widget: &impl IsA<gtk::Widget>,
    (col, row, span): (i32, i32, i32),
) {
    let cell = grid
        .layout_manager()
        .unwrap()
        .layout_child(widget)
        .downcast::<gtk::GridLayoutChild>()
        .unwrap();
    cell.set_column(col);
    cell.set_row(row);
    cell.set_column_span(span);
}

pub(super) fn columns(tr: Lang) -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .vexpand(false)
        .build();
    grid.add_css_class("vs-columns");
    grid.set_widget_name("profiles-columns");
    let names = [
        tr.tr("Name and criterion"),
        tr.tr("Attribution"),
        tr.tr("Saved gain"),
        tr.tr("Mute"),
        tr.tr("Levels"),
    ];
    for (name, (column, row, span)) in names.into_iter().zip(WIDE) {
        let heading = text(name, &[]);
        heading.set_vexpand(true);
        grid.attach(&heading, column, row, span, 1);
    }
    grid
}

fn gauge(ui: &Ui, gain: f64) -> gtk::Box {
    let gauge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    gauge.set_margin_end(20);
    gauge.add_css_class("vs-profile-gauge");
    let bar = gtk::DrawingArea::builder()
        .content_height(22)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .tooltip_text(scale_description(ui))
        .build();
    let ui = ui.clone();
    bar.set_draw_func(move |area, cr, w, h| {
        let ink = ui.ink();
        let track = ui.segmented().then(|| area.parent().unwrap().color());
        #[cfg(test)]
        super::tests::LAST_DRAW.set(Some((gain, track.is_some(), MAX_GAIN)));
        draw_gain(
            cr,
            w,
            h,
            Some(gain),
            area.color(),
            ink,
            ink,
            track,
            MAX_GAIN,
        );
    });
    gauge.append(&bar);
    gauge
}

pub(super) struct Row {
    pub profile: Profile,
    pub card: gtk::Grid,
    groups: [gtk::Box; 5],
    pub captions: [gtk::Label; 3],
    pub values: [gtk::Label; 6],
    pub about: gtk::MenuButton,
    pub mute: gtk::Box,
}

impl Row {
    pub fn new(ui: &Ui, profile: &Profile, layout: Layout) -> Self {
        let tr = ui.tr;
        let card = gtk::Grid::builder()
            .column_homogeneous(true)
            .vexpand(false)
            .build();
        card.add_css_class("vs-record");

        let title = text(&profile.name, &["vs-profile-name"]);
        let key = text(&profile.key, &["vs-profile-key", "vs-muted"]);
        let source = text(&profile.source, &["vs-link"]);
        title.set_max_width_chars(22);
        key.set_max_width_chars(25);
        source.set_max_width_chars(16);
        source.set_valign(gtk::Align::Center);
        source.set_hexpand(true);
        source.update_property(&[gtk::accessible::Property::Description(&profile.why)]);
        let info = gtk::Box::new(gtk::Orientation::Vertical, 3);
        info.set_valign(gtk::Align::Center);
        info.set_vexpand(true);
        info.append(&title);
        info.append(&key);

        let why = text(&profile.why, &[]);
        why.set_max_width_chars(30);
        let about = gtk::MenuButton::builder()
            .icon_name("help-about-symbolic")
            .has_frame(false)
            .valign(gtk::Align::Center)
            .tooltip_text(&profile.why)
            .popover(&gtk::Popover::builder().child(&why).build())
            .build();
        accessible_label(&about, tr.tr("About attribution"));
        let attribution = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        attribution.append(&source);
        attribution.append(&about);

        let groups = [
            info,
            attribution,
            gtk::Box::new(gtk::Orientation::Vertical, 4),
            gtk::Box::new(gtk::Orientation::Vertical, 4),
            gtk::Box::new(gtk::Orientation::Vertical, 4),
        ];
        let [gain, state, levels] = profile.values.each_ref().map(|value| text(value, &[]));
        levels.set_max_width_chars(10);
        let mute = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        if let Some(muted) = profile.mute {
            mute.append(
                &gtk::Image::builder()
                    .icon_name(mute_icon_name(Some(muted)))
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build(),
            );
            if muted {
                mute.add_css_class("vs-silent");
            }
        }
        mute.append(&state);
        let headings = [tr.tr("Gain"), tr.tr("Mute"), tr.tr("Levels")];
        let captions = headings.map(secondary);
        for (i, (group, value)) in groups[2..].iter().zip([&gain, &state, &levels]).enumerate() {
            accessible_label(
                value,
                &tr.fmt(
                    "{heading} · {value}",
                    &[("heading", &headings[i]), ("value", &profile.values[i])],
                ),
            );
            group.append(&captions[i]);
        }
        groups[2].append(&gain);
        if let Some(amount) = profile.gain {
            gain.add_css_class("vs-factor");
            gain.update_property(&[gtk::accessible::Property::Description(&scale_description(
                ui,
            ))]);
            groups[2].append(&gauge(ui, amount));
        }
        groups[3].append(&mute);
        groups[4].append(&levels);
        let values = [title, source, key, gain, state, levels];
        for (widget, name) in values.iter().zip([
            "profile-name",
            "profile-attribution",
            "profile-key",
            "profile-gain",
            "profile-mute",
            "profile-levels",
        ]) {
            widget.set_selectable(true);
            widget.set_widget_name(name);
        }
        for (index, group) in groups.iter().enumerate() {
            card.attach(group, index as i32, 0, 1, 1);
        }
        let row = Self {
            profile: profile.clone(),
            card,
            groups,
            captions,
            values,
            about,
            mute,
        };
        row.arrange(layout);
        row
    }

    fn widths(&self) -> [i32; 5] {
        let [title, source, key, gain, _, levels] = &self.values;
        [
            natural(title).max(natural(key)),
            natural(source) + natural(&self.about) + self.groups[1].spacing(),
            natural(gain),
            natural(&self.mute),
            natural(levels),
        ]
    }

    pub fn arrange(&self, layout: Layout) {
        let cells = match layout {
            Layout::Wide => WIDE,
            Layout::Stacked => STACKED,
            Layout::Vertical => VERTICAL,
        };
        let wide = layout == Layout::Wide;
        self.card.set_row_spacing(if wide { 0 } else { 8 });
        for (group, cell) in self.groups.iter().zip(cells) {
            position(&self.card, group, cell);
            group.set_margin_end(if wide || (layout == Layout::Stacked && cell.1 == 2) {
                GAP
            } else {
                0
            });
        }
        for (caption, group) in self.captions.iter().zip(&self.groups[2..]) {
            caption.set_visible(!wide);
            group.set_valign(if wide {
                gtk::Align::Center
            } else {
                gtk::Align::Start
            });
        }
    }
}
