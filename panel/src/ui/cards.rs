//! Application cards retain their widgets across filtering and live updates.
//! Only the favorite button sends a command. All meters are observations.
use super::{Save, SendCommand};
use crate::{
    backend::{Command, Update},
    i18n::Lang,
    model::{App, Filter, Snapshot},
};
use gtk4::{
    self as gtk, Align, Button, DrawingArea, Image, Label,
    Orientation::{Horizontal, Vertical},
    accessible::{Property, State},
    prelude::*,
};
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
use volume_scout_core::{ApplicationId, Playback, PlaybackId};
use volume_scout_observer::Connections;

type OpenHistory = Rc<dyn Fn(ApplicationId, String)>;

pub(super) struct Cards {
    open_history: Option<OpenHistory>,
    pub(super) root: gtk::Box,
    lang: Lang,
    send: SendCommand,
    save: Save,
    empty: Label,
    rows: BTreeMap<ApplicationId, Card>,
    unattributed: Card,
    columns: Columns,
}

impl Cards {
    pub(super) fn new(
        lang: Lang,
        send: SendCommand,
        save: Save,
        open_history: Option<OpenHistory>,
    ) -> Self {
        let root = gtk::Box::new(Vertical, 12);
        let empty = wrapping();
        empty.set_xalign(0.5);
        empty.set_margin_top(32);
        empty.add_css_class("dim-label");
        root.append(&empty);
        let columns = Columns::new();
        let unattributed = Card::new(lang, None, &columns, None);
        unattributed.root.set_visible(false);
        root.append(&unattributed.root);
        Self {
            root,
            open_history,
            lang,
            send,
            save,
            empty,
            rows: BTreeMap::new(),
            unattributed,
            columns,
        }
    }

    pub(super) fn update(&mut self, update: &Update, filter: Filter, query: &str) {
        let lang = self.lang;
        let data = &update.snapshot;
        let query = query.trim().to_lowercase();
        let unknown = data.unattributed.as_deref().unwrap_or_default();
        let mut any = filter != Filter::Protection
            && !unknown.is_empty()
            && lang.unattributed().to_lowercase().contains(&query);
        self.unattributed.root.set_visible(any);
        if any {
            self.unattributed
                .readings(lang, unknown, None, data, &self.columns);
        }
        // IDs persist for the session. Filtering hides a card without
        // disturbing its disclosure or attaching its star to a namesake.
        for app in &data.apps {
            if !filter.includes(app) || !matches_query(app, &query) {
                if let Some(card) = self.rows.get(&app.id) {
                    card.root.set_visible(false);
                }
                continue;
            }
            any = true;
            let card = self.rows.entry(app.id).or_insert_with(|| {
                let card = Card::new(lang, Some(app), &self.columns, self.open_history.clone());
                self.root.append(&card.root);
                self.root
                    .reorder_child_after(&self.unattributed.root, Some(&card.root));
                let (save, send, favorite, id) = (
                    self.save.clone(),
                    self.send.clone(),
                    card.favorite.clone(),
                    app.id,
                );
                card.star.connect_clicked(move |button| {
                    if save.start() {
                        button.set_sensitive(false);
                        send(Command::Favorite(id, !favorite.get()));
                    }
                });
                card
            });
            card.root.set_visible(true);
            card.favorite.set(app.favorite);
            card.star
                .set_sensitive(update.editable && !self.save.pending());
            let icon = if app.favorite {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            };
            if card.star.icon_name().as_deref() != Some(icon) {
                card.star.set_icon_name(icon);
                card.star.set_tooltip_text(Some(lang.star(app.favorite)));
                card.star
                    .update_property(&[Property::Label(lang.star(app.favorite))]);
                if app.favorite {
                    card.star.add_css_class("accent")
                } else {
                    card.star.remove_css_class("accent")
                }
            }
            card.readings(
                lang,
                app.open.as_deref().unwrap_or_default(),
                Some(app),
                data,
                &self.columns,
            );
            show(&card.status, &lang.app_summary(app, data));
            show(&card.request, &request(lang, app, filter));
            show(&card.last, &last_readings(lang, app, data));
            show(&card.report, &lang.details(app, data));
        }
        if any || (filter == Filter::Protection && !update.startup_errors.is_empty()) {
            self.empty.set_visible(false);
        } else {
            show(
                &self.empty,
                empty_text(lang, filter, &query, data.unattributed.is_some()),
            );
        }
    }
}

fn matches_query(app: &App, query: &str) -> bool {
    let matches = |s: &str| s.to_lowercase().contains(query);
    query.is_empty()
        || matches(&app.label)
        || app.members.iter().any(|m| {
            matches(&m.identity.label)
                || m.criteria.as_ref().is_some_and(|c| {
                    let p = c.properties();
                    [p.app_id, p.name, p.binary]
                        .into_iter()
                        .flatten()
                        .any(matches)
                })
        })
}

fn empty_text(lang: Lang, filter: Filter, query: &str, known: bool) -> &'static str {
    if !query.is_empty() {
        return lang.tr(
            "No matching applications.",
            "Aucune application ne correspond à la recherche.",
        );
    }
    match filter {
        Filter::Protection => lang.tr(
            "No saved protection choices.",
            "Aucun choix de protection enregistré.",
        ),
        _ if !known => lang.tr(
            "Playback activity is unknown.",
            "L’activité des lectures est inconnue.",
        ),
        Filter::Main => lang.tr(
            "No favorites or open playbacks.",
            "Aucun favori ni aucune lecture ouverte.",
        ),
        Filter::All => lang.empty(),
    }
}

fn wrapping() -> Label {
    Label::builder()
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(48)
        .build()
}

fn show(label: &Label, text: &str) {
    let text = text.replace('\0', "�");
    let old = label.text();
    if old != text {
        // A gain change can shift a selected criterion in the source report.
        // Restore it only when its text still identifies one range.
        let selection = label.selection_bounds().and_then(|(start, end)| {
            let selected: String = old
                .chars()
                .skip(start as usize)
                .take((end - start) as usize)
                .collect();
            let (prefix, rest) = text.split_once(&selected)?;
            if old.matches(&selected).nth(1).is_some() || rest.contains(&selected) {
                return None;
            }
            let offset = prefix.chars().count() as i32;
            Some((offset, offset + end - start))
        });
        label.set_text(&text);
        if let Some((start, end)) = selection {
            label.select_region(start, end);
        }
    }
    label.set_visible(!text.is_empty());
}

fn request(lang: Lang, app: &App, filter: Filter) -> String {
    if filter != Filter::Protection || !app.protection.enabled {
        return String::new();
    }
    let gain = factor_text(lang, Some(app.protection.desired_gain()));
    if app.members.iter().any(|m| {
        app.protection
            .requested_gain(m.identity.inheritance)
            .is_some()
    }) {
        format!("{}  {gain}", lang.tr("Requested gain", "Gain souhaité"))
    } else {
        format!(
            "{}  {gain}  ·  {}",
            lang.tr("Group preference", "Préférence du groupe"),
            lang.tr(
                "All identities excluded",
                "Toutes les identités sont exclues"
            )
        )
    }
}

fn last_readings(lang: Lang, app: &App, data: &Snapshot) -> String {
    let mut lines = Vec::new();
    for (index, member) in app.members.iter().enumerate() {
        let identity = if app.members.len() > 1 {
            format!(" · {} #{}", lang.tr("Identity", "Identité"), index + 1)
        } else {
            String::new()
        };
        let gain = member.last.as_ref().and_then(|p| p.gain.map(|v| (p.id, v)));
        for (title, reading) in [
            (lang.tr("Last gain", "Dernier gain"), gain),
            (
                lang.tr("Last ceiling", "Dernier plafond"),
                member.last_ceiling,
            ),
        ] {
            let Some((opening, value)) = reading else {
                lines.push(format!("{title}{identity} · {}", lang.tr("None", "Aucun")));
                continue;
            };
            let origin = match &data.unattributed {
                None => lang.tr("activity unknown", "activité inconnue"),
                Some(unassigned)
                    if unassigned
                        .iter()
                        .chain(data.apps.iter().flat_map(|a| a.open.iter().flatten()))
                        .any(|now| now.id == opening) =>
                {
                    lang.tr("open playback", "lecture ouverte")
                }
                Some(_) => lang.tr("closed playback", "lecture fermée"),
            };
            lines.push(format!(
                "{title}{identity} · {} · {origin} #{}",
                factor_text(lang, Some(value)),
                opening.0
            ));
        }
    }
    if !data
        .profiles
        .iter()
        .any(|(_, owner)| app.members.iter().any(|m| Some(m.identity.id) == *owner))
    {
        lines.push(
            lang.tr("No linked saved profile", "Aucun profil mémorisé attribué")
                .into(),
        );
    }
    lines.join("\n")
}

fn app_icon(root: &gtk::Box, app: &App, label: &str) -> gtk::Widget {
    let theme = gtk::IconTheme::for_display(&root.display());
    let name = app
        .members
        .iter()
        .filter_map(|m| m.criteria.as_ref())
        .flat_map(|c| {
            let p = c.properties();
            [p.app_id, p.binary, p.name].into_iter().flatten()
        })
        .filter(|s| !s.contains(['/', '\0']))
        .find(|s| theme.has_icon(s));
    match name {
        Some(name) => Image::builder()
            .icon_name(name)
            .pixel_size(36)
            .build()
            .upcast(),
        None => libadwaita::Avatar::new(36, Some(label), true).upcast(),
    }
}

struct Card {
    root: gtk::Box,
    status: Label,
    star: Button,
    favorite: Rc<Cell<bool>>,
    request: Label,
    live: gtk::Box,
    channels: gtk::Box,
    last: Label,
    report: Label,
    rows: BTreeMap<PlaybackId, Reading>,
}

impl Card {
    fn new(
        lang: Lang,
        app: Option<&App>,
        columns: &Columns,
        open_history: Option<OpenHistory>,
    ) -> Self {
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("card");
        let header = gtk::Box::new(Horizontal, 3);
        header.set_margin_start(4);
        header.set_margin_end(8);
        header.set_margin_top(4);
        header.set_margin_bottom(4);
        root.append(&header);
        let contents = gtk::Box::new(Horizontal, 9);
        let name = app
            .map_or(lang.unattributed(), |a| &a.label)
            .replace(['\0', '\n', '\r'], " ");
        let icon = app.map_or_else(
            || {
                Image::builder()
                    .icon_name("audio-x-generic-symbolic")
                    .pixel_size(36)
                    .build()
                    .upcast()
            },
            |app| app_icon(&root, app, &name),
        );
        contents.append(&icon);
        let info = gtk::Box::new(Vertical, 2);
        info.set_hexpand(true);
        let title = Label::builder()
            .label(&name)
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        title.add_css_class("heading");
        title.set_has_tooltip(true);
        title.connect_query_tooltip(|label, _, _, _, tooltip| {
            if !label.layout().is_ellipsized() {
                return false;
            }
            tooltip.set_text(Some(&label.text()));
            true
        });
        info.append(&title);
        let status = wrapping();
        status.add_css_class("caption");
        status.add_css_class("dim-label");
        info.append(&status);
        contents.append(&info);
        let details = Label::new(Some(lang.tr("Details", "Détails")));
        details.add_css_class("caption-heading");
        contents.append(&details);
        let arrow = Image::from_icon_name("pan-down-symbolic");
        contents.append(&arrow);
        let button = Button::builder().child(&contents).build();
        button.add_css_class("flat");
        header.append(&button);
        if let (Some(app), Some(open)) = (app, open_history) {
            let history = Button::from_icon_name("document-open-recent-symbolic");
            history.add_css_class("flat");
            history.add_css_class("circular");
            history.set_valign(Align::Center);
            let tip = format!(
                "{} · {name}",
                lang.tr("Recent history", "Historique récent")
            );
            history.set_tooltip_text(Some(&tip));
            history.update_property(&[Property::Label(&tip)]);
            let id = app.id;
            history.connect_clicked(move |_| open(id, name.clone()));
            header.append(&history);
        }
        let star = Button::builder()
            .valign(Align::Center)
            .visible(app.is_some())
            .build();
        star.add_css_class("flat");
        star.add_css_class("circular");
        header.append(&star);

        let live = inset(2);
        live.append(&columns.legend(lang));
        live.set_visible(false);
        root.append(&live);
        let request = wrapping();
        request.add_css_class("heading");
        request.set_margin_start(16);
        request.set_margin_bottom(12);
        request.set_visible(false);
        root.append(&request);

        let drawer = inset(9);
        drawer.set_visible(false);
        drawer.append(&gtk::Separator::new(Horizontal));
        let channels = gtk::Box::new(Vertical, 6);
        let caption = Label::new(Some(
            lang.tr("Channels · backend order", "Canaux · ordre reçu"),
        ));
        caption.add_css_class("caption-heading");
        channels.append(&caption);
        drawer.append(&channels);
        let last = wrapping();
        last.set_selectable(true);
        last.set_visible(false);
        drawer.append(&last);
        let report = wrapping();
        report.set_selectable(true);
        report.add_css_class("caption");
        report.set_margin_top(8);
        let sources = gtk::Expander::builder()
            .label(lang.tr("Identities and sources", "Identités et sources"))
            .child(&report)
            .visible(app.is_some())
            .build();
        drawer.append(&sources);
        root.append(&drawer);
        button.update_state(&[State::Expanded(Some(false))]);
        button.connect_clicked(move |button| {
            let expanded = !drawer.get_visible();
            drawer.set_visible(expanded);
            arrow.set_icon_name(Some(if expanded {
                "pan-up-symbolic"
            } else {
                "pan-down-symbolic"
            }));
            button.update_state(&[State::Expanded(Some(expanded))]);
        });
        Self {
            root,
            status,
            star,
            favorite: Rc::default(),
            request,
            live,
            channels,
            last,
            report,
            rows: BTreeMap::new(),
        }
    }

    fn readings(
        &mut self,
        lang: Lang,
        open: &[Playback],
        app: Option<&App>,
        data: &Snapshot,
        columns: &Columns,
    ) {
        if app.is_none() {
            show(&self.status, &lang.count(open.len()));
        }
        self.live.set_visible(!open.is_empty());
        self.channels.set_visible(!open.is_empty());
        self.rows.retain(|id, row| {
            if open.iter().any(|p| p.id == *id) {
                return true;
            }
            self.live.remove(&row.line);
            self.channels.remove(&row.mirror);
            false
        });
        for p in open {
            let row = self.rows.entry(p.id).or_insert_with(|| {
                let row = Reading::new(p.id, columns);
                self.live.append(&row.line);
                self.channels.append(&row.mirror);
                row
            });
            row.update(lang, p, app, data.connections.get(&p.id));
        }
    }
}

fn inset(spacing: i32) -> gtk::Box {
    gtk::Box::builder()
        .orientation(Vertical)
        .spacing(spacing)
        .margin_start(16)
        .margin_end(16)
        .margin_bottom(12)
        .build()
}

// Share widths across cards so changing the number of openings does not
// move the unity mark on just one meter.
struct Columns {
    id: gtk::SizeGroup,
    gain: gtk::SizeGroup,
    ceiling: gtk::SizeGroup,
    mute: gtk::SizeGroup,
    channel: gtk::SizeGroup,
}

impl Columns {
    fn new() -> Self {
        let group = || gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        Self {
            id: group(),
            gain: group(),
            ceiling: group(),
            mute: group(),
            channel: group(),
        }
    }

    fn legend(&self, lang: Lang) -> gtk::Box {
        let line = gtk::Box::new(Horizontal, 6);
        line.add_css_class("caption");
        line.add_css_class("dim-label");
        let id = Label::new(Some(lang.tr("Playback", "Lecture")));
        id.set_xalign(0.);
        self.id.add_widget(&id);
        line.append(&id);
        let scale = gtk::Grid::builder()
            .column_homogeneous(true)
            .hexpand(true)
            .build();
        // Center 1× on column boundary 4 of 6, as in draw_gain.
        scale.attach(&Label::new(None), 0, 0, 3, 1);
        scale.attach(&Label::new(Some("1×")), 3, 0, 2, 1);
        scale.attach(&Label::new(None), 5, 0, 1, 1);
        line.append(&scale);
        let gain = Label::new(Some("Gain"));
        self.gain.add_widget(&gain);
        line.append(&gain);
        let ceiling = Label::new(Some(lang.tr("Ceiling", "Plafond")));
        self.ceiling.add_widget(&ceiling);
        line.append(&ceiling);
        let mute = Label::new(Some(lang.tr("Mute", "Son")));
        self.mute.add_widget(&mute);
        line.append(&mute);
        line
    }
}

const MAX_GAIN: f64 = 1.5;

fn factor_text(lang: Lang, factor: Option<f64>) -> String {
    match factor {
        None => lang.level(None),
        Some(value) => {
            let number = lang.level(Some(value));
            if number == "1" && value != 1. {
                format!("{}1×", if value > 1. { ">" } else { "<" })
            } else {
                format!("{number}×")
            }
        }
    }
}

fn mute_state(lang: Lang, mute: Option<bool>) -> (&'static str, &'static str) {
    match mute {
        Some(true) => (
            "audio-volume-muted-symbolic",
            lang.tr("Muted", "Sourdine activée"),
        ),
        Some(false) => (
            "audio-volume-high-symbolic",
            lang.tr("Unmuted", "Sourdine désactivée"),
        ),
        None => (
            "dialog-question-symbolic",
            lang.tr("Mute unknown", "Sourdine inconnue"),
        ),
    }
}

struct Reading {
    line: gtk::Box,
    destination: Label,
    links: Label,
    value: Label,
    ceiling: Label,
    ceiling_value: Cell<Option<f64>>,
    mute: Image,
    gauge: DrawingArea,
    gain: Rc<Cell<Option<f64>>>,
    mirror: gtk::Box,
    pair: gtk::Box,
    first: Channel,
    second: Channel,
    other: Label,
}

impl Reading {
    fn new(id: PlaybackId, columns: &Columns) -> Self {
        let line = gtk::Box::new(Vertical, 0);
        let levels = gtk::Box::new(Horizontal, 6);
        levels.set_height_request(28);
        line.append(&levels);
        let number = format!("#{}", id.0);
        let name = Label::new(Some(&number));
        name.set_xalign(0.);
        name.set_selectable(true);
        columns.id.add_widget(&name);
        levels.append(&name);
        let gauge = DrawingArea::builder()
            .hexpand(true)
            .content_width(36)
            .build();
        gauge.add_css_class("accent");
        let gain = Rc::new(Cell::new(None));
        let current = gain.clone();
        let value = Label::builder().width_chars(6).selectable(true).build();
        value.add_css_class("heading");
        columns.gain.add_widget(&value);
        let extra = value.clone();
        gauge.set_draw_func(move |area, cr, w, h| {
            draw_gain(
                cr,
                w,
                h,
                current.get(),
                area.color(),
                extra.color(),
                name.color(),
            )
        });
        levels.append(&gauge);
        levels.append(&value);
        let ceiling = Label::builder().width_chars(6).selectable(true).build();
        columns.ceiling.add_widget(&ceiling);
        levels.append(&ceiling);
        let mute = Image::new();
        columns.mute.add_widget(&mute);
        levels.append(&mute);
        let path = gtk::Box::new(Horizontal, 6);
        let arrow = Label::new(Some("→"));
        arrow.add_css_class("dim-label");
        columns.id.add_widget(&arrow);
        path.append(&arrow);
        let destination = Label::builder()
            .xalign(0.)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        destination.add_css_class("caption");
        path.append(&destination);
        line.append(&path);

        let mirror = gtk::Box::new(Vertical, 0);
        let pair = gtk::Box::new(Horizontal, 9);
        let first = Channel::new(true);
        let second = Channel::new(false);
        columns.channel.add_widget(&first.text);
        columns.channel.add_widget(&second.text);
        pair.append(&first.root);
        pair.append(&Label::new(Some(&number)));
        pair.append(&second.root);
        mirror.append(&pair);
        let other = wrapping();
        other.set_selectable(true);
        other.add_css_class("caption");
        mirror.append(&other);
        let links = wrapping();
        links.add_css_class("caption");
        links.set_selectable(true);
        links.set_margin_top(4);
        mirror.append(&links);
        Self {
            line,
            destination,
            links,
            value,
            ceiling,
            ceiling_value: Cell::new(None),
            mute,
            gauge,
            gain,
            mirror,
            pair,
            first,
            second,
            other,
        }
    }

    fn update(
        &self,
        lang: Lang,
        p: &Playback,
        app: Option<&App>,
        connections: Option<&Connections>,
    ) {
        let summary = lang.connections(connections);
        if self.destination.text() != summary {
            show(&self.destination, &summary);
            self.destination.set_tooltip_text(Some(&summary));
            let description = format!("{} #{} · {summary}", lang.tr("Playback", "Lecture"), p.id.0);
            self.destination
                .update_property(&[Property::Label(&description)]);
        }
        show(&self.links, &lang.connection_details(p.id.0, connections));
        if self.gain.replace(p.gain) != p.gain || self.value.text().is_empty() {
            let text = factor_text(lang, p.gain);
            show(&self.value, &text);
            self.value.remove_css_class("warning");
            self.value.remove_css_class("accent");
            if p.gain.is_some_and(|v| v > 1.) {
                self.value.add_css_class("warning");
            } else if p.gain.is_some() {
                self.value.add_css_class("accent");
            }
            let exact = lang.exact_factor(p.gain);
            let tooltip = if p.gain.is_some_and(|v| v > MAX_GAIN) {
                format!(
                    "{exact} · {}",
                    lang.tr("Above the 1.5× scale", "Au-delà de l’échelle de 1,5×")
                )
            } else {
                format!("Gain · {exact}")
            };
            self.gauge.set_tooltip_text(Some(&tooltip));
            self.value.set_tooltip_text(Some(&tooltip));
            self.value.update_property(&[Property::Label(&tooltip)]);
            self.gauge.queue_draw();
        }
        // A ceiling can change independently of the gain, including when
        // the gain is missing. Never use it to scale the gain meter.
        if self.ceiling_value.replace(p.ceiling) != p.ceiling || self.ceiling.text().is_empty() {
            let description = format!(
                "{} #{} · {} {}",
                lang.tr("Playback", "Lecture"),
                p.id.0,
                lang.tr("Mixing ceiling", "Plafond de mixage"),
                lang.exact_factor(p.ceiling)
            );
            show(&self.ceiling, &factor_text(lang, p.ceiling));
            self.ceiling.set_tooltip_text(Some(&description));
            self.ceiling
                .update_property(&[Property::Label(&description)]);
        }
        let (icon, title) = mute_state(lang, p.mute);
        if self.mute.icon_name().as_deref() != Some(icon) {
            self.mute.set_icon_name(Some(icon));
            self.mute.set_tooltip_text(Some(title));
            self.mute.update_property(&[Property::Label(title)]);
            if p.mute == Some(true) {
                self.mute.add_css_class("warning")
            } else {
                self.mute.remove_css_class("warning")
            }
        }

        // The snapshot retains channel order, not speaker positions.
        if let Some([first, second]) = p.channels.as_deref() {
            self.pair.set_visible(true);
            self.other.set_visible(false);
            self.first.update(lang, 1, *first);
            self.second.update(lang, 2, *second);
        } else {
            self.pair.set_visible(false);
            show(&self.other, &lang.playbacks(std::slice::from_ref(p), app));
        }
    }
}

fn draw_gain(
    cr: &gtk::cairo::Context,
    w: i32,
    h: i32,
    gain: Option<f64>,
    accent: gtk::gdk::RGBA,
    extra: gtk::gdk::RGBA,
    ink: gtk::gdk::RGBA,
) {
    let width = f64::from(w);
    let y = f64::from(h / 2);
    let unity = (width / MAX_GAIN).round();
    let mut faint = ink;
    faint.set_alpha(0.16);
    cr.set_source_color(&faint);
    cr.set_line_width(6.);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    if gain.is_none() {
        cr.set_dash(&[1., 9.], 0.);
    }
    cr.move_to(3., y);
    cr.line_to(width - 3., y);
    let _ = cr.stroke();
    if let Some(v) = gain {
        let end = width * (v / MAX_GAIN).min(1.);
        if end > 0. {
            let radius = (end / 2.).min(3.);
            cr.set_line_width(2. * radius);
            cr.set_source_color(&accent);
            cr.move_to(radius, y);
            cr.line_to(end - radius, y);
            let _ = cr.stroke();
            if end > unity {
                let _ = cr.save();
                cr.rectangle(unity, y - 3., end - unity, 6.);
                cr.clip();
                cr.set_source_color(&extra);
                cr.move_to(radius, y);
                cr.line_to(end - radius, y);
                let _ = cr.stroke();
                let _ = cr.restore();
            }
        }
        if v > MAX_GAIN {
            cr.move_to(width - 5., y - 7.);
            cr.line_to(width, y);
            cr.line_to(width - 5., y + 7.);
            let _ = cr.fill();
        }
    }
    cr.set_source_color(&ink);
    cr.rectangle(unity - 1., y - 7., 2., 14.);
    let _ = cr.fill();
}

struct Channel {
    root: gtk::Box,
    text: Label,
    bar: DrawingArea,
    level: Rc<Cell<f64>>,
}

impl Channel {
    fn new(reverse: bool) -> Self {
        let root = gtk::Box::new(Horizontal, 6);
        let text = Label::builder().width_chars(9).selectable(true).build();
        text.add_css_class("caption-heading");
        let bar = DrawingArea::builder()
            .hexpand(true)
            .content_height(18)
            .build();
        bar.add_css_class("accent");
        let level = Rc::new(Cell::new(0_f64));
        let current = level.clone();
        bar.set_draw_func(move |widget, cr, w, h| {
            let step = f64::from(w) / 10.;
            if reverse {
                cr.translate(f64::from(w), 0.);
                cr.scale(-1., 1.);
            }
            let color = widget.color();
            let mut faint = color;
            faint.set_alpha(0.18);
            for i in 0..10 {
                let start = f64::from(i) * step;
                let width = (step - 2.).max(0.);
                let fraction = (current.get() * 10. - f64::from(i)).clamp(0., 1.);
                for (ink, length) in [(faint, width), (color, width * fraction)] {
                    cr.set_source_color(&ink);
                    cr.rectangle(start + 1., f64::from(h / 2) - 5., length, 10.);
                    let _ = cr.fill();
                }
            }
        });
        root.append(&bar);
        if reverse {
            root.prepend(&text)
        } else {
            root.append(&text)
        }
        Self {
            root,
            text,
            bar,
            level,
        }
    }

    fn update(&self, lang: Lang, index: u8, level: f64) {
        if self.level.replace(level) != level || self.text.text().is_empty() {
            show(
                &self.text,
                &format!(
                    "{} {index} · {}",
                    lang.tr("Ch.", "Can."),
                    lang.level(Some(level))
                ),
            );
            self.bar.queue_draw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang::{En, Fr};
    use gtk::cairo::{Context, Format, ImageSurface};
    use gtk::gdk::RGBA;
    use volume_scout_core::{AppIdScope, AudioProperties, Catalog, IdentityId, Inheritance};

    #[test]
    fn distinct_search_results_and_unknown_inventory() {
        let mut catalog = Catalog::new([]).unwrap();
        for binary in ["Player-A", "Player-B"] {
            catalog
                .discover(
                    "Radio",
                    AudioProperties {
                        name: Some("Receiver"),
                        binary: Some(binary),
                        ..Default::default()
                    },
                    AppIdScope::SharedOrUnknown,
                )
                .unwrap();
        }
        let frame = Snapshot::from(&catalog);
        let count = |q: &str| frame.apps.iter().filter(|a| matches_query(a, q)).count();
        assert_eq!(count("radio"), 2);
        assert_eq!(count("receiver"), 2);
        assert_eq!(count("player-b"), 1);
        assert_eq!(count("player-c"), 0);
        assert!(empty_text(Fr, Filter::Main, "", false).contains("inconnue"));
        assert!(empty_text(En, Filter::Main, "", true).contains("No favorites"));
        assert!(empty_text(En, Filter::All, "radio", true).contains("matching"));
    }

    #[test]
    fn reading_origin_is_independent_of_activity_and_preferences() {
        let id = IdentityId(1);
        let mut c = Catalog::new([(id, "Radio".into())]).unwrap();
        let mut p = Playback {
            id: PlaybackId(7),
            identity: Some(id),
            gain: Some(0.25),
            ceiling: None,
            mute: Some(true),
            channels: None,
            scope: None,
        };
        c.record_live(1, &p);
        let origin = |c: &Catalog| {
            let data = Snapshot::from(c);
            last_readings(En, &data.apps[0], &data)
        };
        assert!(origin(&c).contains("activity unknown"));
        p.identity = None;
        p.gain = None;
        c.replace_playbacks(Some(vec![p])).unwrap();
        assert!(origin(&c).contains("open playback #7"));
        c.replace_playbacks(Some(vec![])).unwrap();
        assert!(origin(&c).contains("closed playback #7"));
        let mut frame = Snapshot::from(&c);
        frame.suspended = true;
        let app = &mut frame.apps[0];
        app.protection.enabled = true;
        app.protection.custom_gain = Some(0.875);
        assert_eq!(
            request(En, app, Filter::Protection),
            "Requested gain  0.875×"
        );
        app.members[0].identity.inheritance = Inheritance::Exclude;
        assert!(request(En, app, Filter::Protection).contains("All identities excluded"));
        assert!(request(Fr, app, Filter::Main).is_empty());
        assert!(request(Fr, app, Filter::Protection).contains("0,875×"));
        assert!(
            En.details(&frame.apps[0], &frame)
                .contains("Excluded from protection")
        );
    }

    #[test]
    fn separate_last_gain_and_ceiling_keep_their_own_sources() {
        let id = IdentityId(1);
        let mut c = Catalog::new([(id, "Radio".into())]).unwrap();
        let gain = Playback {
            id: PlaybackId(7),
            identity: Some(id),
            gain: Some(0.25),
            ceiling: Some(10.),
            mute: None,
            channels: None,
            scope: None,
        };
        let ceiling = Playback {
            id: PlaybackId(8),
            gain: None,
            ceiling: Some(0.5),
            ..gain.clone()
        };
        c.record_live(1, &gain);
        c.record_live(2, &ceiling);
        c.replace_playbacks(Some(vec![gain])).unwrap();
        let data = Snapshot::from(&c);
        let text = last_readings(Fr, &data.apps[0], &data);
        assert!(text.contains("Dernier gain · 0,25× · lecture ouverte #7"));
        assert!(text.contains("Dernier plafond · 0,5× · lecture fermée #8"));
        assert_eq!(factor_text(Fr, Some(10.)), "10×");
        assert_eq!(Fr.exact_factor(Some(0.50001)), "0,50001×");
        assert_eq!(En.exact_factor(None), "unknown");
    }

    #[test]
    fn gain_meter_distinguishes_unity_overflow_zero_and_missing() {
        // Exercise the real Cairo renderer without initializing GTK or a display.
        let pixel = |gain, x: usize| {
            let mut image = ImageSurface::create(Format::ARgb32, 150, 20).unwrap();
            let cr = Context::new(&image).unwrap();
            draw_gain(&cr, 150, 20, gain, RGBA::RED, RGBA::GREEN, RGBA::BLUE);
            drop(cr);
            let offset = image.stride() as usize * 10 + 4 * x;
            let data = image.data().unwrap();
            u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap())
        };
        assert_eq!(pixel(Some(0.5), 40), 0xffff0000);
        assert_ne!(pixel(Some(0.5), 60), 0xffff0000);
        assert_eq!(pixel(None, 100), 0xff0000ff);
        assert_eq!(pixel(Some(1.25), 100), 0xff0000ff);
        assert_eq!(pixel(Some(1.25), 120), 0xff00ff00);
        assert_eq!(pixel(Some(2.), 140), 0xff00ff00);
        assert_ne!(pixel(None, 8), pixel(Some(0.), 8));
        assert_eq!(factor_text(Fr, Some(0.)), "0×");
        assert_eq!(factor_text(Fr, None), "inconnu");
        assert_eq!(factor_text(En, Some(1.00001)), ">1×");
        assert_ne!(mute_state(En, None).0, mute_state(En, Some(false)).0);
        assert_ne!(mute_state(Fr, Some(false)).0, mute_state(Fr, Some(true)).0);
    }
}
