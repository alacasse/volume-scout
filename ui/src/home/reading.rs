//! One current opening. Its details and selection survive layout and mode changes.
use super::{
    Columns, Matrix, disclosure, journal, lookup, move_to, section, share_column, show, wrapping,
};
use crate::{
    Ui,
    common::{
        MAX_GAIN, accessible_label, draw_color, draw_gain, mute_icon_name, restore_focus,
        text_width,
    },
    i18n::Lang,
    wire::{Application, Measurement, OpeningId, Playback},
};
use gtk::{
    Orientation::{Horizontal, Vertical},
    pango,
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn exact_level(lang: Lang, value: f64) -> String {
    lang.decimal(&value.to_string())
}

pub(super) fn mute_state(ui: &Ui, mute: Option<bool>) -> (&'static str, &'static str) {
    let title = match mute {
        Some(true) => ui.tr.tr("Muted"),
        Some(false) => ui.tr.tr("Unmuted"),
        None => ui.tr.tr("Mute unknown"),
    };
    (mute_icon_name(mute), title)
}

fn describe(widget: &impl IsA<gtk::Widget>, text: &str) {
    widget.set_tooltip_text(Some(text));
    accessible_label(widget, text);
}

fn style(widget: &impl IsA<gtk::Widget>, class: &str, enabled: bool) {
    if enabled {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

fn selectable(parent: &gtk::Box, classes: &[&str]) -> gtk::Label {
    let label = wrapping("");
    label.set_selectable(true);
    for class in classes {
        label.add_css_class(class);
    }
    parent.append(&label);
    label
}

struct Links {
    root: gtk::Box,
    coverage: gtk::Label,
    rows: RefCell<Vec<(gtk::Label, gtk::Label)>>,
}

impl Links {
    fn new(lang: Lang) -> Self {
        let (root, _) = section(lang.tr("Direct links"), "network-wired-symbolic");
        let coverage = selectable(&root, &["vs-muted"]);
        Self {
            root,
            coverage,
            rows: RefCell::default(),
        }
    }

    fn update(&self, measurement: &Measurement) {
        show(&self.coverage, &measurement.coverage_text);
        let mut rows = self.rows.borrow_mut();
        let kept = measurement.destinations.len().min(rows.len());
        for (route, links) in rows.drain(kept..) {
            self.root.remove(&route);
            self.root.remove(&links);
        }
        for (i, destination) in measurement.destinations.iter().enumerate() {
            if i == rows.len() {
                rows.push((
                    selectable(&self.root, &["vs-accent", "heading"]),
                    selectable(&self.root, &[]),
                ));
            }
            show(&rows[i].0, &destination.title);
            show(&rows[i].1, &destination.links);
        }
        self.root
            .set_tooltip_text(Some(&measurement.links.replace('\0', "�")));
    }
}

// Only a confirmed stereo pair may be reordered. Keep the original indices on screen.
fn pair_order(stereo: bool, positions: Option<&[String]>) -> [usize; 2] {
    if stereo
        && matches!(
            positions.and_then(|p| p.first()).map(String::as_str),
            Some("FR" | "4")
        )
    {
        [1, 0]
    } else {
        [0, 1]
    }
}

struct Channel {
    root: gtk::Box,
    text: gtk::Label,
    bar: gtk::DrawingArea,
    level: Rc<Cell<Option<f64>>>,
    rank: RefCell<String>,
    full: RefCell<String>,
}

impl Channel {
    fn new(reverse: bool, group: &gtk::SizeGroup) -> Self {
        let root = gtk::Box::new(Horizontal, 6);
        let text = selectable(&root, &["caption-heading"]);
        text.set_xalign(0.5);
        text.set_widget_name(if reverse {
            "channel-first"
        } else {
            "channel-second"
        });
        group.add_widget(&text);
        let bar = gtk::DrawingArea::builder()
            .hexpand(true)
            .content_width(50)
            .content_height(18)
            .build();
        bar.add_css_class("vs-accent");
        bar.add_css_class("vs-meter");
        let level = Rc::new(Cell::new(None::<f64>));
        let current = level.clone();
        bar.set_draw_func(move |area, cr, width, height| {
            let Some(value) = current.get() else {
                return;
            };
            if reverse {
                cr.translate(f64::from(width), 0.0);
                cr.scale(-1.0, 1.0);
            }
            let step = f64::from(width) / 10.0;
            let segment = (step - 2.0).max(0.0);
            let color = area.color();
            for i in 0..10 {
                let i = f64::from(i);
                let fraction = (value * 10.0 - i).clamp(0.0, 1.0);
                for (alpha, length) in [(Some(0.18), segment), (None, segment * fraction)] {
                    draw_color(cr, color, alpha);
                    cr.rectangle(i * step + 1.0, f64::from(height / 2 - 5), length, 10.0);
                    let _ = cr.fill();
                }
            }
        });
        if reverse {
            root.append(&bar)
        } else {
            root.prepend(&bar)
        }
        Self {
            root,
            text,
            bar,
            level,
            rank: RefCell::default(),
            full: RefCell::default(),
        }
    }

    fn update(&self, lang: Lang, index: usize, value: f64, side: Option<&str>) {
        let value_text = exact_level(lang, value);
        let prefix = |label: String| match side {
            Some(side) => format!("{side} · {label}"),
            None => label,
        };
        let full = prefix(lang.fmt(
            "Ch. {index} · {value}",
            &[("index", &index), ("value", &value_text)],
        ));
        if *self.full.borrow() == full {
            return;
        }
        describe(
            &self.text,
            &prefix(lang.fmt(
                "Channel {index} · {value}",
                &[("index", &index), ("value", &value_text)],
            )),
        );
        self.rank
            .replace(prefix(lang.fmt("Ch. {index}", &[("index", &index)])));
        self.full.replace(full);
        self.level.set(Some(value));
        self.bar.queue_draw();
    }

    fn display(&self, inline: bool) {
        let label = if inline { &self.full } else { &self.rank };
        show(&self.text, &label.borrow());
    }
}

struct Drawer {
    header: gtk::Box,
    gain: gtk::Label,
    ceiling: gtk::Label,
    center: gtk::Label,
    panels: gtk::Box,
    caption: gtk::Label,
    pair: gtk::Box,
    first: Channel,
    second: Channel,
    received: gtk::Label,
    positions: gtk::Label,
    links: Links,
    footer: gtk::Box,
}

impl Drawer {
    fn new(ui: &Ui, root: &gtk::Box, owner: Option<&Application>, opening: OpeningId) -> Self {
        let header = gtk::Box::new(Vertical, 6);
        root.append(&header);
        let gain = selectable(&header, &["heading"]);
        gain.set_widget_name("detail-gain");
        let ceiling = selectable(&header, &["heading"]);
        ceiling.set_widget_name("detail-ceiling");

        let panels = gtk::Box::new(Vertical, 8);
        root.append(&panels);
        let (channels, caption) = section("", "audio-volume-high-symbolic");
        panels.append(&channels);
        let pair = gtk::Box::new(Horizontal, 9);
        // Align this pair without making a long value widen other drawers.
        let widths = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let first = Channel::new(true, &widths);
        let second = Channel::new(false, &widths);
        let center = gtk::Label::new(Some(&format!("#{opening}")));
        pair.append(&first.root);
        pair.append(&center);
        pair.append(&second.root);
        channels.append(&pair);
        let received = selectable(&channels, &["vs-muted"]);
        received.set_widget_name("detail-received");
        let positions = selectable(&channels, &[]);
        let links = Links::new(ui.tr);
        panels.append(&links.root);
        let footer = gtk::Box::new(Vertical, 8);
        if let Some(owner) = owner {
            let log = journal(ui, owner, opening, false);
            log.add_css_class("vs-accent");
            footer.append(&log);
        }
        footer.append(&lookup(ui, owner, Some(opening)));
        root.append(&footer);
        Self {
            header,
            gain,
            ceiling,
            center,
            panels,
            caption,
            pair,
            first,
            second,
            received,
            positions,
            links,
            footer,
        }
    }

    fn arrange(&self, wide: bool, comparing: bool) {
        self.show_factors(comparing);
        for line in [
            &self.header,
            &self.panels,
            &self.footer,
            &self.first.root,
            &self.second.root,
        ] {
            line.set_orientation(if wide { Horizontal } else { Vertical });
        }
        self.panels.set_homogeneous(wide);
        self.second
            .root
            .reorder_child_after(&self.second.text, wide.then_some(&self.second.bar));
    }

    fn show_factors(&self, comparing: bool) {
        // Compare already shows the exact, selectable values in both layouts.
        self.header
            .set_visible(!comparing && (self.gain.get_visible() || self.ceiling.get_visible()));
    }

    fn fit_channels(&self, width: i32) -> bool {
        if !self.pair.get_visible() {
            return false;
        }
        let wide = self.panels.orientation() == Horizontal;
        let label = [&self.first, &self.second]
            .into_iter()
            .map(|ch| text_width(&ch.text, &ch.full.borrow()))
            .max()
            .unwrap();
        let bar = self.first.bar.content_width();
        let side = if wide {
            label + self.first.root.spacing() + bar
        } else {
            label.max(bar)
        };
        let needed = 2 * (side + self.pair.spacing()) + self.center.measure(Horizontal, -1).1;
        // Allow for the drawer and section padding and the adjacent links panel.
        let inside = width - 20;
        let space = if wide {
            (inside - self.panels.spacing()) / 2
        } else {
            inside
        };
        let fits = needed <= space - 18;
        // Keep selected text on its current widget. Both representations wrap.
        let inline = if self.received.selection_bounds().is_some() {
            false
        } else if self.first.text.selection_bounds().is_some()
            || self.second.text.selection_bounds().is_some()
        {
            !self.received.get_visible()
        } else {
            fits
        };
        self.first.display(inline);
        self.second.display(inline);
        if inline && self.received.has_focus() {
            restore_focus(&self.first.text, None);
        }
        self.received.set_visible(!inline);
        inline != fits
    }

    fn update(&self, lang: Lang, playback: &Playback, m: &Measurement, comparing: bool) {
        self.links.update(m);
        show(&self.positions, &m.channel_detail);
        let factor = |label: &gtk::Label, title: &str, compact: &str, exact: &str| {
            if compact == exact {
                label.set_visible(false);
            } else {
                show(label, &format!("{title} · {exact}"));
            }
        };
        factor(&self.gain, lang.tr("Gain"), &m.gain_text, &m.cells[0]);
        factor(
            &self.ceiling,
            lang.tr("Ceiling"),
            &m.ceiling_text,
            &m.cells[1],
        );
        self.show_factors(comparing);
        let stereo = m.known[3];
        show(
            &self.caption,
            if stereo {
                lang.tr("Channels by side")
            } else {
                lang.tr("Channels · received order")
            },
        );
        let Some(channels) = playback.channels.as_deref().filter(|v| !v.is_empty()) else {
            self.pair.set_visible(false);
            show(&self.received, lang.tr("Channels unknown"));
            return;
        };
        self.pair.set_visible(channels.len() == 2);
        if channels.len() == 2 {
            style(&self.first.bar, "vs-left", stereo);
            let [a, b] = pair_order(stereo, playback.positions.as_deref());
            self.first
                .update(lang, a + 1, channels[a], stereo.then(|| lang.tr("Left")));
            self.second
                .update(lang, b + 1, channels[b], stereo.then(|| lang.tr("Right")));
        }
        // The comparison field preserves the original order and precision.
        let text = if stereo {
            lang.fmt("Received levels  {values}", &[("values", &m.cells[5])])
        } else {
            m.cells[5].clone()
        };
        if channels.len() != 2 || self.received.get_visible() {
            show(&self.received, &text);
        } else if self.received.text().as_str() != text {
            // Do not map a hidden fallback on each refresh.
            self.received.set_text(&text);
        }
    }
}

struct Meter {
    gauge: gtk::DrawingArea,
    value: gtk::Label,
    ceiling: gtk::Label,
    gain: Rc<Cell<Option<f64>>>,
    ceiling_value: Cell<Option<f64>>,
}

fn number(name: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .width_chars(5)
        .selectable(true)
        .valign(gtk::Align::Center)
        .build();
    label.set_widget_name(name);
    label.add_css_class("vs-mark");
    label
}

impl Meter {
    fn new(ui: &Ui, levels: &gtk::Box, columns: &Columns, name: &gtk::Label) -> Self {
        let track = gtk::Box::new(Horizontal, 0);
        track.set_hexpand(true);
        track.add_css_class("vs-meter-track");
        let gauge = gtk::DrawingArea::builder()
            .hexpand(true)
            .content_width(28)
            .build();
        track.append(&gauge);
        gauge.add_css_class("vs-accent");
        gauge.add_css_class("vs-meter");
        let value = number("stream-gain");
        let ceiling = number("stream-ceiling");
        share_column(&columns.scale, &track, None);
        share_column(&columns.gain, &value, None);
        share_column(&columns.ceiling, &ceiling, None);
        levels.append(&track);
        levels.append(&value);
        levels.append(&ceiling);

        // Re-read the theme on every draw. In particular, never retain the
        // enclosing track through a callback owned by its own child.
        let gain = Rc::new(Cell::new(None));
        let current = gain.clone();
        let ui = ui.clone();
        let track = track.downgrade();
        let extra = value.downgrade();
        let ink = name.downgrade();
        gauge.set_draw_func(move |area, cr, w, h| {
            let (Some(extra), Some(ink)) = (extra.upgrade(), ink.upgrade()) else {
                return;
            };
            let background = if ui.segmented() {
                track.upgrade().map(|track| track.color())
            } else {
                None
            };
            draw_gain(
                cr,
                w,
                h,
                current.get(),
                area.color(),
                extra.color(),
                ink.color(),
                background,
                MAX_GAIN,
            );
        });
        Self {
            gauge,
            value,
            ceiling,
            gain,
            ceiling_value: Cell::default(),
        }
    }

    fn update(&self, lang: Lang, title: &str, p: &Playback, m: &Measurement) {
        if self.gain.replace(p.gain) != p.gain || self.value.text().is_empty() {
            show(&self.value, &m.gain_text);
            style(&self.value, "vs-muted", p.gain.is_none());
            style(
                &self.value,
                "vs-accent",
                p.gain.is_some_and(|v| v > 0.0 && v <= 1.0),
            );
            style(
                &self.value,
                "vs-amber",
                p.gain.is_some_and(|v| v == 0.0 || v > 1.0),
            );
            let tooltip = if p.gain.is_some_and(|v| v > MAX_GAIN) {
                lang.fmt("{gain} · Above the 1.5× scale", &[("gain", &m.cells[0])])
            } else {
                lang.fmt("Gain · {gain}", &[("gain", &m.cells[0])])
            };
            self.gauge.set_tooltip_text(Some(&tooltip));
            describe(&self.value, &tooltip);
            self.gauge.queue_draw();
        }
        // A change to the mixing ceiling never rescales the gain.
        if self.ceiling_value.replace(p.ceiling) != p.ceiling || self.ceiling.text().is_empty() {
            show(&self.ceiling, &m.ceiling_text);
            style(&self.ceiling, "vs-amber", p.ceiling == Some(0.0));
            describe(
                &self.ceiling,
                &lang.fmt(
                    "{playback} · Mixing ceiling {ceiling}",
                    &[("playback", &title), ("ceiling", &m.cells[1])],
                ),
            );
        }
    }
}

pub(super) struct Reading {
    ui: Ui,
    title: String,
    layout: Cell<Option<(bool, bool)>>,
    pub(super) tile: gtk::Box,
    normal: gtk::Box,
    levels: gtk::Box,
    pub(super) bottom: gtk::Box,
    pub(super) individual: gtk::Box,
    pub(super) state: gtk::Label,
    pub(super) destination: gtk::Label,
    pub(super) details: gtk::ToggleButton,
    pub(super) matrix: Matrix,
    meter: Meter,
    mute: gtk::Image,
    drawer: Drawer,
}

impl Reading {
    pub(super) fn new(
        ui: &Ui,
        opening: OpeningId,
        columns: &Columns,
        owner: Option<&Application>,
        matrix: Matrix,
    ) -> Self {
        let title = ui.tr.fmt("Playback #{opening}", &[("opening", &opening)]);
        let tile = gtk::Box::new(Vertical, 2);
        tile.set_widget_name(&format!("playback-{opening}"));
        tile.append(&gtk::Separator::new(Horizontal));
        let normal = gtk::Box::new(Vertical, 0);
        let levels = gtk::Box::new(Horizontal, 4);
        levels.set_height_request(39);
        normal.append(&levels);
        let bottom = gtk::Box::new(Horizontal, 6);
        let individual = gtk::Box::new(Vertical, 2);
        for child in [&normal, &matrix.root, &bottom, &individual] {
            tile.append(child);
        }
        let name = gtk::Label::new(Some(&format!("#{opening}")));
        name.set_widget_name("stream-id");
        name.set_xalign(0.0);
        name.set_selectable(true);
        name.add_css_class("heading");
        accessible_label(&name, &title);
        share_column(&columns.id, &name, None);
        levels.append(&name);

        let meter = Meter::new(ui, &levels, columns, &name);
        let mute = gtk::Image::new();
        mute.set_widget_name("stream-mute");
        mute.set_margin_start(8);
        share_column(&columns.mute, &mute, None);
        levels.append(&mute);
        let destination = wrapping("");
        destination.set_selectable(true);
        destination.set_widget_name("stream-destination");
        normal.append(&destination);
        bottom.append(&matrix.count);
        let state = wrapping("");
        state.set_selectable(true);
        state.set_widget_name("stream-state");
        state.set_wrap_mode(pango::WrapMode::Word);
        state.add_css_class("vs-mark");
        bottom.append(&state);

        let mirror = gtk::Box::new(Vertical, 8);
        mirror.set_widget_name("stream-drawer");
        mirror.set_margin_bottom(10);
        mirror.add_css_class("vs-wash");
        mirror.add_css_class("vs-drawer");
        individual.append(&mirror);
        let details = disclosure(ui.tr.tr("Details"), &mirror, None);
        details.set_widget_name("stream-details");
        details.add_css_class("flat");
        details.add_css_class("vs-accent");
        accessible_label(
            &details,
            &ui.tr.fmt("Details · {playback}", &[("playback", &title)]),
        );
        share_column(&columns.state, &state, Some(&levels));
        share_column(&columns.destination, &destination, Some(&levels));
        share_column(&columns.details, &details, Some(&levels));
        bottom.append(&details);
        let drawer = Drawer::new(ui, &mirror, owner, opening);
        Self {
            ui: ui.clone(),
            title,
            layout: Cell::default(),
            tile,
            normal,
            levels,
            bottom,
            individual,
            state,
            destination,
            details,
            matrix,
            meter,
            mute,
            drawer,
        }
    }

    pub(super) fn arrange(&self, wide: bool, comparing: bool) {
        let layout = Some((wide, comparing));
        if self.layout.replace(layout) == layout {
            return;
        }
        let table = wide && comparing;
        self.normal.set_visible(!comparing);
        self.tile.set_spacing(if table { 0 } else { 2 });
        self.drawer.arrange(wide, comparing);
        self.matrix.root.set_visible(comparing);
        self.bottom.set_visible(!wide);
        self.destination.set_visible(!comparing);
        self.state.set_visible(!comparing);
        self.mute.set_visible(!comparing);
        let line = if wide { &self.levels } else { &self.bottom };
        move_to(&self.mute, line);
        self.mute.set_margin_start(if wide { 8 } else { 0 });
        move_to(&self.state, line);
        move_to(
            &self.destination,
            if wide { &self.levels } else { &self.normal },
        );
        if !wide || comparing {
            self.state.set_width_request(-1);
            self.destination.set_width_request(-1);
        }
        self.state.set_max_width_chars(if wide { 1 } else { 48 });
        self.state.set_hexpand(!wide);
        self.destination.set_hexpand(wide);
        self.destination
            .set_max_width_chars(if wide { 1 } else { 25 });
        self.meter
            .gauge
            .set_content_width(if wide { 96 } else { 28 });
        if let Some(caption) = self.details.child().and_then(|face| face.first_child()) {
            caption.set_visible(!table);
        }
        move_to(
            &self.details,
            if table { &self.matrix.actions } else { line },
        );
        if !comparing {
            self.matrix.count.set_visible(false);
        }
    }

    /// Return whether a selection still prevents the preferred layout.
    pub(super) fn fit_channels(&self, width: i32) -> bool {
        self.details.is_active()
            && self.individual.get_visible()
            && self.tile.get_visible()
            && self.drawer.fit_channels(width)
    }

    pub(super) fn update(&self, playback: &Playback, measurement: &Measurement) {
        let summary = &measurement.connection_summary;
        if self.destination.text().as_str() != summary {
            show(&self.destination, summary);
            self.destination.set_visible(self.normal.get_visible());
            self.destination
                .set_tooltip_text(Some(&summary.replace('\0', "�")));
            accessible_label(&self.destination, &format!("{} · {summary}", self.title));
        }
        self.meter
            .update(self.ui.tr, &self.title, playback, measurement);
        let (icon, title) = mute_state(&self.ui, playback.mute);
        if self.mute.icon_name().as_deref() != Some(icon) {
            show(&self.state, title);
            self.state.set_visible(self.normal.get_visible());
            self.mute.set_icon_name(Some(icon));
            describe(&self.mute, title);
            style(&self.state, "vs-amber", playback.mute == Some(true));
            style(&self.mute, "vs-amber", playback.mute == Some(true));
        }
        self.drawer.update(
            self.ui.tr,
            playback,
            measurement,
            self.matrix.root.get_visible(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_levels_keep_nonzero_digits_in_both_languages() {
        for (id, exact) in [("fr", "0,00005"), ("en", "0.00005")] {
            let lang = Lang::new(id).unwrap();
            assert_eq!(exact_level(lang, 0.00005), exact);
            assert_eq!(exact_level(lang, 0.0), "0");
            assert_eq!(exact_level(lang, 1.0), "1");
        }
        let en = Lang::new("en").unwrap();
        assert_eq!(exact_level(en, 0.123456789), "0.123456789");
    }

    #[test]
    fn only_confirmed_stereo_changes_the_display_order() {
        for positions in [["FR".into(), "FL".into()], ["4".into(), "3".into()]] {
            assert_eq!(pair_order(true, Some(&positions)), [1, 0]);
            assert_eq!(pair_order(false, Some(&positions)), [0, 1]);
        }
        assert_eq!(pair_order(true, Some(&["FL".into(), "FR".into()])), [0, 1]);
        assert_eq!(pair_order(false, None), [0, 1]);
    }
}
