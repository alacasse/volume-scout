//! Application cards retain their widgets across filtering and live updates.
//! Only the favorite button sends a command. All meters are observations.
mod comparison;
mod measurements;

use super::{Destination, Navigate, Save, SendCommand};
use crate::{
    backend::{Command, Update},
    i18n::Lang,
    model::{App, Filter, Snapshot, stereo},
};
use comparison::Comparison;
use gtk4::{
    self as gtk, Align, Button, DrawingArea, Image, Label,
    Orientation::{Horizontal, Vertical},
    accessible::{Property, State},
    prelude::*,
};
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
use volume_scout_core::{ApplicationId, Playback, PlaybackId};
use volume_scout_observer::Coverage;

pub(super) struct Cards {
    navigate: Navigate,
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
    pub(super) fn new(lang: Lang, send: SendCommand, save: Save, navigate: Navigate) -> Self {
        let root = gtk::Box::new(Vertical, 12);
        let css = gtk::CssProvider::new();
        css.load_from_data(r#"
            .vs-cards #compare-headings { background: alpha(@accent_bg_color, 0.08); border-radius: 6px; }
            .vs-cards #compare-headings button { padding: 2px 1px; min-height: 26px; min-width: 0; }
            .vs-cards #compare-pack { padding: 2px 4px; font-size: 0.90em; }
            .vs-cards .vs-pinned { background: alpha(@accent_bg_color, 0.10); }
        "#);
        root.add_css_class("vs-cards");
        gtk::style_context_add_provider_for_display(
            &root.display(),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let empty = wrapping();
        empty.set_xalign(0.5);
        empty.set_margin_top(32);
        empty.add_css_class("dim-label");
        root.append(&empty);
        let columns = Columns::new();
        let unattributed = Card::new(lang, None, navigate.clone(), &columns);
        unattributed.root.set_visible(false);
        root.append(&unattributed.root);
        Self {
            root,
            navigate,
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
        let mut any = !unknown.is_empty()
            && (matches_number(unknown, &query) == Some(true)
                || lang.unattributed().to_lowercase().contains(&query)
                || lang
                    .tr("Unattributed playbacks", "Flux non attribués")
                    .to_lowercase()
                    .contains(&query));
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
                let card = Card::new(lang, Some(app), self.navigate.clone(), &self.columns);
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
            if app.open.as_ref().is_none_or(Vec::is_empty) {
                show(&card.status, &lang.app_summary(app, data));
            }
            show(&card.last, &last_readings(lang, app, data));
            show(&card.report, &lang.details(app, data));
        }
        if any {
            self.empty.set_visible(false);
        } else {
            show(
                &self.empty,
                empty_text(lang, filter, &query, data.unattributed.is_some()),
            );
        }
    }
}

fn summary(lang: Lang, open: &[Playback]) -> String {
    let mut text = if lang == Lang::Fr {
        format!(
            "{} {}",
            open.len(),
            if open.len() == 1 {
                "flux ouvert"
            } else {
                "flux ouverts"
            }
        )
    } else {
        lang.count(open.len())
    };
    if open.len() > 1
        && let Some(gain) = open[0].gain
        && open.iter().all(|p| p.gain == Some(gain))
    {
        text.push_str(&format!(
            " · {} {}",
            lang.tr("All at", "Gain commun"),
            lang.exact_factor(Some(gain))
        ));
    }
    text
}

fn matches_number(open: &[Playback], query: &str) -> Option<bool> {
    let digits = query.strip_prefix('#')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(open.iter().any(|p| p.id.0.to_string() == digits))
}

fn matches_query(app: &App, query: &str) -> bool {
    if let Some(found) = matches_number(app.open.as_deref().unwrap_or_default(), query) {
        return found;
    }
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

// Compare current values within one application, never across time. Name
// one opening only when at least two others agree and it alone differs.
fn difference<T: PartialEq>(
    field: &str,
    mut known: impl Iterator<Item = (PlaybackId, T)>,
) -> Option<(&str, Option<PlaybackId>)> {
    let (first_id, first) = known.next()?;
    let mut first_count = 1;
    let (other_id, other) = known.find(|(_, value)| {
        if *value == first {
            first_count += 1;
            false
        } else {
            true
        }
    })?;
    let mut other_count = 1;
    for (_, value) in known {
        if value == first {
            first_count += 1;
        } else if value == other {
            other_count += 1;
        } else {
            return Some((field, None));
        }
    }
    let distinct = match (first_count, other_count) {
        (1, 2..) => Some(first_id),
        (2.., 1) => Some(other_id),
        _ => None,
    };
    Some((field, distinct))
}

fn destination_difference(
    open: &[Playback],
    data: &Snapshot,
) -> Option<(&'static str, Option<PlaybackId>)> {
    difference(
        "Destinations",
        open.iter().filter_map(|p| {
            let view = data.connections.get(&p.id)?;
            if view.coverage != Coverage::Ready {
                return None;
            }
            // Compare incarnations, not display names or per-stream ports.
            let mut nodes: Vec<_> = view.destinations.iter().map(|d| d.node.id).collect();
            nodes.sort_unstable();
            Some((p.id, nodes))
        }),
    )
}

fn differences(lang: Lang, open: &[Playback], data: &Snapshot) -> String {
    if open.len() < 2 {
        return String::new();
    }
    let maps = open.iter().filter_map(|p| {
        let map = data.positions.get(&p.id).filter(|m| !m.is_empty())?;
        Some((p.id, map))
    });
    let widths = difference("Positions", maps.clone().map(|(id, m)| (id, m.len())));
    let ranks = (0..maps.clone().map(|(_, m)| m.len()).max().unwrap_or(0)).filter_map(|i| {
        difference(
            "Positions",
            maps.clone()
                .filter_map(|(id, m)| Some((id, measurements::known_channel(m.get(i)?)?))),
        )
    });
    let positions = widths
        .into_iter()
        .chain(ranks)
        .reduce(|a, b| if a == b { a } else { ("Positions", None) });
    let fields = [
        difference("Gain", open.iter().filter_map(|p| Some((p.id, p.gain?)))),
        difference(
            lang.tr("Ceiling", "Plafond"),
            open.iter().filter_map(|p| Some((p.id, p.ceiling?))),
        ),
        difference(
            lang.tr("Mute", "Sourdine"),
            open.iter().filter_map(|p| Some((p.id, p.mute?))),
        ),
        difference(
            lang.tr("Channels", "Canaux"),
            open.iter()
                .filter_map(|p| Some((p.id, p.channels.as_deref().filter(|v| !v.is_empty())?))),
        ),
        positions,
        destination_difference(open, data),
    ];
    let labels = fields.into_iter().flatten();
    let Some((_, first_id)) = labels.clone().next() else {
        return String::new();
    };
    let common = first_id.filter(|id| labels.clone().all(|(_, other)| other == Some(*id)));
    let mut text = lang.tr("Differences", "Différences").to_owned();
    if let Some(id) = common {
        text.push_str(&format!(" · #{}", id.0));
    }
    for (field, id) in labels {
        text.push_str(" · ");
        text.push_str(field);
        if common.is_none()
            && let Some(id) = id
        {
            text.push_str(&format!("\u{a0}(#{})", id.0));
        }
    }
    text
}

fn empty_text(lang: Lang, filter: Filter, query: &str, known: bool) -> &'static str {
    if !query.is_empty() {
        return lang.tr(
            "No matching applications.",
            "Aucune application ne correspond à la recherche.",
        );
    }
    match filter {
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
    navigate: Navigate,
    live: gtk::Box,
    differences: Label,
    comparison: Rc<Comparison>,
    last: Label,
    report: Label,
}

impl Card {
    fn new(lang: Lang, app: Option<&App>, navigate: Navigate, columns: &Columns) -> Self {
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("card");
        let header = gtk::Box::new(Horizontal, 3);
        header.set_margin_start(14);
        header.set_margin_end(8);
        header.set_margin_top(12);
        header.set_margin_bottom(10);
        root.append(&header);
        let contents = gtk::Box::new(Horizontal, 9);
        let name = app
            .map_or(
                lang.tr("Unattributed playbacks", "Flux non attribués"),
                |a| &a.label,
            )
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
        title.add_css_class("title-3");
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
        header.append(&contents);
        if let Some(app) = app {
            let history = Button::builder().valign(Align::Center).build();
            history.set_widget_name("app-journal");
            let face = gtk::Box::new(Horizontal, 5);
            face.append(&Image::from_icon_name("document-open-recent-symbolic"));
            face.append(&Label::new(Some("Journal")));
            history.set_child(Some(&face));
            history.add_css_class("suggested-action");
            let tip = match lang {
                Lang::En => format!("Change journal · {name}"),
                Lang::Fr => format!("Journal de {name}"),
            };
            history.set_tooltip_text(Some(&tip));
            history.update_property(&[Property::Label(&tip)]);
            let id = app.id;
            let open = navigate.clone();
            history.connect_clicked(move |_| open(Destination::Journal(id, name.clone(), None)));
            header.append(&history);
        }
        let star = Button::builder()
            .valign(Align::Center)
            .visible(app.is_some())
            .build();
        star.add_css_class("flat");
        star.add_css_class("circular");
        header.append(&star);

        let live = inset(3);
        live.set_margin_start(10);
        live.set_margin_end(10);
        let differences = wrapping();
        differences.add_css_class("caption-heading");
        differences.add_css_class("accent");
        differences.set_margin_start(6);
        differences.set_margin_bottom(4);
        let explanation = lang.tr(
            "Only known readings are compared. A number identifies the one playback that differs from the others.",
            "Seules les mesures connues sont comparées. Un numéro indique le seul flux qui diffère des autres."
        );
        differences.set_tooltip_text(Some(explanation));
        differences.update_property(&[Property::Description(explanation)]);
        live.append(&differences);
        let comparison = Comparison::new(
            lang,
            &live,
            columns.legend(lang),
            &header,
            &contents,
            &differences,
        );
        live.set_visible(false);
        root.append(&live);
        let actions = inset(6);
        let controls = gtk::Box::new(Horizontal, 8);
        let drawer = gtk::Box::new(Vertical, 9);
        let sources = disclosure("Sources", &drawer);
        sources.set_tooltip_text(Some(lang.tr(
            "Last readings, identities and sources",
            "Dernières mesures, identités et sources",
        )));
        sources.add_css_class("flat");
        controls.append(&sources);
        actions.append(&controls);

        actions.append(&drawer);
        actions.set_visible(app.is_some());
        root.append(&actions);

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
        drawer.append(&lookup(lang, app, None, &navigate));

        Self {
            root,
            status,
            star,
            favorite: Rc::default(),
            navigate,
            live,
            differences,
            comparison,
            last,
            report,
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
        if !open.is_empty() {
            show(&self.status, &summary(lang, open));
        }
        if app.is_none() {
            self.differences.set_visible(false);
        } else {
            show(&self.differences, &differences(lang, open, data));
        }
        self.live.set_visible(!open.is_empty());
        self.comparison
            .update(open, app, data, columns, &self.navigate);
    }
}

fn lookup(
    lang: Lang,
    app: Option<&App>,
    opening: Option<PlaybackId>,
    navigate: &Navigate,
) -> Button {
    let button = Button::new();
    button.set_widget_name(if opening.is_some() {
        "stream-settings"
    } else {
        "source-settings"
    });
    let label = wrapping();
    label.set_text(lang.tr("Find saved settings", "Rechercher les réglages mémorisés"));
    label.set_xalign(0.5);
    button.set_child(Some(&label));
    let id = app.map(|a| a.id);
    let go = navigate.clone();
    button.connect_clicked(move |_| go(Destination::Settings(id, opening)));
    button
}

fn journal(lang: Lang, app: &App, id: PlaybackId, navigate: &Navigate, compact: bool) -> Button {
    let title = format!(
        "{} #{}",
        lang.tr("Journal for playback", "Journal du flux"),
        id.0
    );
    let button = if compact {
        Button::from_icon_name("document-open-recent-symbolic")
    } else {
        Button::with_label(&title)
    };
    button.set_tooltip_text(Some(&title));
    button.update_property(&[Property::Label(&title)]);
    button.set_widget_name(if compact {
        "compare-journal"
    } else {
        "stream-journal"
    });
    button.add_css_class("flat");
    let (owner, label, go) = (app.id, app.label.clone(), navigate.clone());
    button.connect_clicked(move |_| go(Destination::Journal(owner, label.clone(), Some(id))));
    button
}

fn disclosure(title: &str, content: &impl IsA<gtk::Widget>) -> gtk::ToggleButton {
    let face = gtk::Box::new(Horizontal, 5);
    face.set_halign(Align::Center);
    let label = Label::new(Some(title));
    label.add_css_class("caption-heading");
    face.append(&label);
    let arrow = Image::from_icon_name("pan-down-symbolic");
    face.append(&arrow);
    let toggle = gtk::ToggleButton::builder().child(&face).build();
    let content = content.as_ref().clone();
    content.set_visible(false);
    toggle.update_state(&[State::Expanded(Some(false))]);
    toggle.connect_toggled(move |button| {
        let expanded = button.is_active();
        content.set_visible(expanded);
        arrow.set_icon_name(Some(if expanded {
            "pan-up-symbolic"
        } else {
            "pan-down-symbolic"
        }));
        button.update_state(&[State::Expanded(Some(expanded))]);
    });
    toggle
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
        let line = gtk::Box::new(Horizontal, 4);
        line.add_css_class("caption");
        line.add_css_class("dim-label");
        let id = Label::new(Some(lang.tr("Playback", "Flux")));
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
        let mute = Label::new(Some(""));
        mute.set_width_request(16);
        self.mute.add_widget(&mute);
        line.append(&mute);
        for (field, w) in [
            (lang.tr("Mute", "Sourdine"), 132),
            ("Destination", 189),
            ("", 104),
        ] {
            let title = Label::new(Some(field));
            title.set_width_request(w);
            title.set_xalign(0.);
            line.append(&title);
        }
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
    tile: gtk::Box,
    normal: gtk::Box,
    levels: gtk::Box,
    bottom: gtk::Box,
    layout: Cell<Option<(bool, bool)>>,
    individual: gtk::Box,
    details: gtk::ToggleButton,
    matrix: comparison::Row,
    exact: Label,
    caption: Label,
    state: Label,
    positions: Label,
    destination: Label,
    links: Label,
    value: Label,
    ceiling: Label,
    ceiling_value: Cell<Option<f64>>,
    mute: Image,
    gauge: DrawingArea,
    gain: Rc<Cell<Option<f64>>>,
    pair: gtk::Box,
    first: Channel,
    second: Channel,
    other: Label,
}

impl Reading {
    fn new(
        lang: Lang,
        id: PlaybackId,
        columns: &Columns,
        app: Option<&App>,
        navigate: &Navigate,
    ) -> Self {
        let name_prefix = lang.tr("Playback", "Flux");
        let title = format!("{name_prefix} #{}", id.0);
        let tile = gtk::Box::new(Vertical, 2);
        tile.set_widget_name(&format!("playback-{}", id.0));
        tile.append(&gtk::Separator::new(Horizontal));
        let normal = gtk::Box::new(Vertical, 0);
        tile.append(&normal);
        let matrix =
            comparison::Row::new(lang, id, app.map(|a| journal(lang, a, id, navigate, true)));
        tile.append(&matrix.root);
        let individual = gtk::Box::new(Vertical, 2);
        tile.append(&individual);
        let levels = gtk::Box::new(Horizontal, 4);
        levels.set_height_request(28);
        normal.append(&levels);
        let number = format!("#{}", id.0);
        let name = Label::new(Some(&number));
        name.set_widget_name("stream-id");
        name.set_xalign(0.);
        name.set_selectable(true);
        name.add_css_class("heading");
        name.update_property(&[Property::Label(&title)]);
        columns.id.add_widget(&name);
        levels.append(&name);
        let gauge = DrawingArea::builder()
            .hexpand(true)
            .content_width(28)
            .build();
        gauge.add_css_class("accent");
        let gain = Rc::new(Cell::new(None));
        let current = gain.clone();
        let value = Label::builder().width_chars(5).selectable(true).build();
        value.set_widget_name("stream-gain");
        value.add_css_class("caption-heading");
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
        let ceiling = Label::builder().width_chars(5).selectable(true).build();
        ceiling.set_widget_name("stream-ceiling");
        ceiling.add_css_class("caption");
        columns.ceiling.add_widget(&ceiling);
        levels.append(&ceiling);
        let mute = Image::new();
        mute.set_widget_name("stream-mute");
        columns.mute.add_widget(&mute);
        levels.append(&mute);
        let destination = Label::builder()
            .xalign(0.)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(25)
            .build();
        destination.add_css_class("caption");
        destination.set_widget_name("stream-destination");
        let bottom = gtk::Box::new(Horizontal, 6);
        bottom.append(&destination);
        bottom.append(&matrix.count);
        let state = wrapping();
        state.set_widget_name("stream-state");
        state.set_wrap_mode(gtk::pango::WrapMode::Word);
        state.add_css_class("caption-heading");
        state.set_max_width_chars(16);
        bottom.append(&state);
        let mirror = gtk::Box::new(Vertical, 4);
        let details = disclosure(lang.tr("Details", "Détails"), &mirror);
        details.set_widget_name("stream-details");
        details.add_css_class("flat");
        let tip = format!("{} · {title}", lang.tr("Details", "Détails"));
        details.update_property(&[Property::Label(&tip)]);
        bottom.append(&details);
        tile.insert_child_after(&bottom, Some(&matrix.root));
        individual.append(&mirror);
        mirror.set_margin_bottom(10);
        if let Some(app) = app {
            mirror.append(&journal(lang, app, id, navigate, false));
        }
        let exact = wrapping();
        exact.set_selectable(true);
        exact.add_css_class("caption");
        mirror.append(&exact);
        let caption = wrapping();
        caption.add_css_class("caption-heading");
        mirror.append(&caption);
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
        other.set_max_width_chars(26);
        other.set_selectable(true);
        other.add_css_class("caption");
        mirror.append(&other);
        let positions = wrapping();
        positions.add_css_class("caption");
        positions.set_selectable(true);
        positions.set_max_width_chars(26);
        mirror.append(&positions);
        let links = wrapping();
        links.set_max_width_chars(26);
        links.add_css_class("caption");
        links.set_selectable(true);
        links.set_margin_top(4);
        mirror.append(&links);
        mirror.append(&lookup(lang, app, Some(id), navigate));
        Self {
            tile,
            normal,
            levels,
            bottom,
            layout: Cell::default(),
            individual,
            details,
            matrix,
            exact,
            caption,
            state,
            positions,
            destination,
            links,
            value,
            ceiling,
            ceiling_value: Cell::new(None),
            mute,
            gauge,
            gain,
            pair,
            first,
            second,
            other,
        }
    }

    fn arrange(&self, wide: bool, comparing: bool) {
        if self.layout.replace(Some((wide, comparing))) == Some((wide, comparing)) {
            return;
        }
        self.normal.set_visible(!comparing);
        self.matrix.root.set_visible(comparing);
        self.bottom.set_visible(!wide);
        self.destination.set_visible(!comparing);
        self.state.set_visible(!comparing);
        let parent = if wide { &self.levels } else { &self.bottom };
        comparison::move_to(&self.state, parent);
        comparison::move_to(&self.destination, parent);
        self.state.set_width_request(if wide { 132 } else { -1 });
        self.state.set_hexpand(false);
        self.destination
            .set_width_request(if wide { 189 } else { -1 });
        self.destination.set_hexpand(!wide);
        self.destination
            .set_max_width_chars(if wide { 1 } else { 25 });
        self.details
            .set_width_request(if wide && !comparing { 104 } else { -1 });
        self.details
            .child()
            .unwrap()
            .first_child()
            .unwrap()
            .set_visible(!(wide && comparing));
        self.matrix.arrange(wide, &self.bottom);
        comparison::move_to(
            &self.details,
            if comparing && wide {
                &self.matrix.line
            } else {
                parent
            },
        );
        if !comparing {
            self.matrix.count.set_visible(false);
        }
    }

    fn update(&self, lang: Lang, p: &Playback, data: &Snapshot) {
        let connections = data.connections.get(&p.id);
        let summary = lang.connections(connections);
        if self.destination.text() != summary {
            show(&self.destination, &summary);
            self.destination.set_visible(self.normal.get_visible());
            self.destination.set_tooltip_text(Some(&summary));
            let description = format!("{} #{} · {summary}", lang.tr("Playback", "Flux"), p.id.0);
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
                lang.tr("Playback", "Flux"),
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
            show(&self.state, title);
            self.state.set_visible(self.normal.get_visible());
            self.mute.set_icon_name(Some(icon));
            self.mute.set_tooltip_text(Some(title));
            self.mute.update_property(&[Property::Label(title)]);
            if p.mute == Some(true) {
                self.state.add_css_class("warning");
                self.mute.add_css_class("warning")
            } else {
                self.state.remove_css_class("warning");
                self.mute.remove_css_class("warning")
            }
        }

        let map = data.positions.get(&p.id).map(Vec::as_slice);
        show(&self.positions, &measurements::channel_detail(lang, p, map));
        show(
            &self.exact,
            &format!(
                "Gain {}  ·  {} {}  ·  {}",
                lang.exact_factor(p.gain),
                lang.tr("Ceiling", "Plafond"),
                lang.exact_factor(p.ceiling),
                title
            ),
        );
        let pair = stereo(p.channels.as_deref(), map);
        show(
            &self.caption,
            if pair.is_some() {
                lang.tr("Channels by side", "Canaux par côté")
            } else {
                lang.tr("Channels · received order", "Canaux · ordre reçu")
            },
        );
        if let Some([a, b]) = p.channels.as_deref() {
            self.pair.set_visible(true);
            let ([left, right], rev) = pair.unwrap_or(([*a, *b], false));
            self.first.update(lang, if rev { 2 } else { 1 }, left);
            self.second.update(lang, if rev { 1 } else { 2 }, right);
        } else {
            self.pair.set_visible(false);
        }
        show(&self.other, &lang.channels(p.channels.as_deref()));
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
        let changed = self.level.replace(level) != level;
        if changed
            || !self
                .text
                .text()
                .starts_with(&format!("{} {index} · ", lang.tr("Ch.", "Can.")))
        {
            let exact = format!(
                "{} {index} · {}",
                lang.tr("Channel", "Canal"),
                lang.exact_level(level)
            );
            self.text.set_tooltip_text(Some(&exact));
            self.text.update_property(&[Property::Label(&exact)]);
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
    use volume_scout_core::{AppIdScope, AudioProperties, Catalog, IdentityId};

    pub(super) fn playback(number: u64) -> Playback {
        Playback {
            id: PlaybackId(number),
            identity: Some(IdentityId(1)),
            gain: Some(1.),
            ceiling: Some(10.),
            mute: Some(false),
            channels: Some(vec![1., 1.]),
            scope: None,
        }
    }

    #[test]
    fn differences_follow_current_fields_and_never_fill_in_missing_values() {
        let data = Snapshot::from(&Catalog::new([]).unwrap());
        let mut open = (1..=4).map(playback).collect::<Vec<_>>();
        assert!(differences(Fr, &open, &data).is_empty());
        assert!(summary(Fr, &open).contains("Gain commun 1×"));
        open[2].gain = None;
        assert!(!summary(Fr, &open).contains("Gain commun"));
        open[2].gain = Some(0.25);
        assert!(!summary(Fr, &open).contains("Gain commun"));
        assert_eq!(differences(Fr, &open, &data), "Différences · #3 · Gain");
        open[2].mute = Some(true);
        open.swap(0, 2);
        assert_eq!(
            differences(En, &open, &data),
            "Differences · #3 · Gain · Mute"
        );
        open[1].ceiling = Some(0.5);
        assert_eq!(
            differences(En, &open, &data),
            "Differences · Gain\u{a0}(#3) · Ceiling\u{a0}(#2) · Mute\u{a0}(#3)"
        );
        open[1].ceiling = Some(10.);
        open[0].gain = None;
        open[0].mute = None;
        open[0].channels = None;
        open[0].ceiling = Some(0.5);
        assert_eq!(differences(Fr, &open, &data), "Différences · #3 · Plafond");
        open[0] = playback(3);
        assert!(differences(Fr, &open, &data).is_empty());

        open[0].gain = Some(0.);
        open[1].gain = Some(0.);
        open[2].channels = Some(vec![0., 1.]);
        open[3].channels = Some(vec![1., 0.]);
        assert_eq!(
            differences(En, &open, &data),
            "Differences · Gain · Channels"
        );
        assert_eq!(
            differences(Fr, &open[..3], &data),
            "Différences · #1 · Gain · Canaux"
        );
        assert!(differences(En, &open[..1], &data).is_empty());
    }

    #[test]
    fn position_order_is_independent_of_level_availability_and_encoding() {
        let mut data = Snapshot::from(&Catalog::new([]).unwrap());
        let mut open = [playback(1), playback(2), playback(3)];
        open[0].channels = None;
        for (p, map) in open.iter().zip([["FL", "FR"], ["3", "4"], ["FL", "4"]]) {
            data.positions.insert(p.id, map.map(String::from).into());
        }
        assert!(differences(Fr, &open, &data).is_empty());
        data.positions.get_mut(&open[0].id).unwrap().reverse();
        assert_eq!(
            differences(Fr, &open, &data),
            "Différences · #1 · Positions"
        );
        data.positions
            .insert(open[0].id, vec!["0".into(), "4".into()]);
        assert!(differences(Fr, &open, &data).is_empty());
        data.positions
            .insert(open[0].id, vec!["UNK".into(), "3".into()]);
        assert_eq!(
            differences(Fr, &open, &data),
            "Différences · #1 · Positions"
        );
    }

    #[test]
    fn small_differences_remain_verifiable_in_details() {
        let data = Snapshot::from(&Catalog::new([]).unwrap());
        let mut open = [playback(1), playback(2), playback(3)];
        for p in &mut open {
            p.channels = Some(vec![0.5, 1.]);
        }
        open[2].channels = Some(vec![0.50001, 1.]);
        open[2].gain = Some(0.99999);
        assert_eq!(
            differences(Fr, &open, &data),
            "Différences · #3 · Gain · Canaux"
        );
        let text = Fr.playbacks(&open, None);
        assert!(text.contains("Gain 0,99999"));
        assert!(text.contains("Canaux  0,50001 · 1"));
        assert_eq!(text.matches("Canaux  0,5 · 1").count(), 2);
    }

    #[test]
    fn only_complete_destination_sets_can_differ_even_with_identical_names() {
        use volume_scout_observer::{
            Connections, Destination, Epoch, GraphId, Node, NodeKind, Serial,
        };
        let mut data = Snapshot::from(&Catalog::new([]).unwrap());
        let open = [playback(3), playback(4)];
        let view = |generation, coverage| Connections {
            coverage,
            destinations: vec![Destination {
                node: Node {
                    id: GraphId {
                        epoch: Epoch(1),
                        serial: Serial(14),
                        generation,
                    },
                    stream: None,
                    kind: NodeKind::Sink,
                    name: Some("Speakers".into()),
                },
                links: vec![],
            }],
        };
        data.connections
            .insert(open[0].id, view(1, Coverage::Ready));
        for coverage in [Coverage::Discovering, Coverage::Partial, Coverage::Lost] {
            data.connections.insert(open[1].id, view(2, coverage));
            assert!(differences(En, &open, &data).is_empty());
        }
        data.connections
            .insert(open[1].id, view(2, Coverage::Ready));
        assert_eq!(differences(Fr, &open, &data), "Différences · Destinations");
        data.connections
            .insert(open[1].id, view(1, Coverage::Ready));
        assert!(differences(En, &open, &data).is_empty());
    }

    #[test]
    fn distinct_search_results_and_unknown_inventory() {
        let open = [playback(11), playback(21)];
        assert_eq!(matches_number(&open, "#1"), Some(false));
        assert_eq!(matches_number(&open, "#11"), Some(true));
        assert_eq!(matches_number(&open, "11"), None);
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
    fn reading_origin_is_independent_of_activity() {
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
