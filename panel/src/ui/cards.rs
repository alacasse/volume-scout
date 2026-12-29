//! Application cards retain their widgets across filtering and live updates.
//! Only the favorite button sends a command. All meters are observations.
mod comparison;
mod measurements;

use super::{Destination, Navigate, Save, SendCommand};
use crate::{
    backend::{Command, Update},
    i18n::Lang,
    model::{App, Filter, Member, Snapshot, stereo},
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
use volume_scout_observer::{Connections, Coverage, LinkState};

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
        let root = gtk::Box::new(Vertical, 0);
        let css = gtk::CssProvider::new();
        css.load_from_data(r#"
            .vs-panel:not(.vs-light) .vs-cards { border-spacing: 12px; }
            .vs-cards .vs-app-head { margin: 12px 8px 10px 14px; }
            .vs-cards .vs-app-live { margin: 0 10px 12px; }
            .vs-cards .vs-app-foot { margin: 0 16px 7px; }
            .vs-panel.vs-light .vs-cards .card {
                background: #fcfcfb; color: #212528; border-radius: 0;
                box-shadow: none; border-bottom: 1px solid #9ca2a1;
            }
            .vs-panel.vs-light .vs-cards .card:nth-child(even) { background: #f6f7f6; }
            .vs-panel.vs-light .vs-cards .vs-app-head { margin: 9px 0 8px; }
            .vs-panel.vs-light .vs-cards .vs-app-head .title-3 {
                font-size: 1.3em; font-weight: 735; letter-spacing: -0.35px;
            }
            .vs-panel.vs-light .vs-cards avatar {
                background: #303535; border-radius: 3px; color: white; font-family: monospace;
            }
            .vs-panel.vs-light .vs-cards .vs-app-live { margin: 0; border-bottom: 1px solid #c8cbca; }
            .vs-panel.vs-light .vs-cards .vs-app-foot { margin: 0; }
            .vs-panel.vs-light .vs-cards separator { background: #c8cbca; }
            .vs-panel.vs-light .vs-cards #app-journal {
                border-radius: 4px; box-shadow: inset 0 0 0 1px #c8cbca; padding: 6px 11px;
                background: #fcfcfb; color: #212528;
            }
            .vs-panel.vs-light .vs-cards #app-journal:hover,
            .vs-panel.vs-light .vs-cards #app-journal:focus-visible {
                background: #353a3c; color: white;
            }
            .vs-panel.vs-light .vs-cards button:focus-visible {
                outline: 2px solid #1e599f; outline-offset: -2px;
            }
            .vs-panel.vs-light .vs-cards #app-journal:focus-visible {
                outline-color: white; outline-offset: -3px;
            }
            .vs-panel.vs-light .vs-cards .vs-favorite { color: #616966; }
            .vs-panel.vs-light .vs-cards .vs-digest {
                border-radius: 0; border-left: 3px solid #ef510f; padding: 4px 8px;
                background: #eceeed; color: #353b3c;
            }
            .vs-panel.vs-light .vs-cards .vs-legend { font-weight: 620; min-height: 23px; }
            .vs-panel.vs-light .vs-cards .vs-legend > label:first-child,
            .vs-panel.vs-light .vs-cards #stream-id { padding-right: 8px; }
            .vs-panel.vs-light .vs-cards .vs-legend .vs-accent,
            .vs-panel.vs-light .vs-cards #stream-gain.vs-accent,
            .vs-panel.vs-light .vs-cards #compare-gain.vs-accent { color: #212528; }
            .vs-panel.vs-light .vs-cards .vs-meter { color: #51585a; }
            .vs-panel.vs-light .vs-cards .vs-left { color: #de490f; }
            .vs-panel.vs-light .vs-cards #stream-gain.vs-amber,
            .vs-panel.vs-light .vs-cards #stream-ceiling.vs-amber {
                background: transparent; color: #a73509; font-weight: 700;
            }
            .vs-panel.vs-light .vs-cards #stream-state.vs-amber,
            .vs-panel.vs-light .vs-cards #stream-mute.vs-amber { background: transparent; color: #93282c; }
            .vs-panel.vs-light .vs-cards button.flat.vs-accent { color: #545b60; border-radius: 3px; }
            .vs-panel.vs-light .vs-cards button.flat.vs-accent:checked {
                background: #e6e8e7; color: #212528; box-shadow: inset 0 -2px #ef510f;
            }
            .vs-panel.vs-light .vs-cards .vs-app-foot > box > button.flat { padding: 3px 5px; }
            .vs-panel.vs-light .vs-cards .vs-drawer {
                border-radius: 0; border-top: 2px solid #303538; border-bottom: 1px solid #c8cbca;
            }
            .vs-panel.vs-light .vs-cards .vs-section {
                border-radius: 0; background: #fcfcfb; border-bottom: 1px solid #c8cbca;
            }
            .vs-panel.vs-light .vs-cards .vs-section image { color: #545b60; }
            .vs-panel.vs-light .vs-cards .vs-drawer button,
            .vs-panel.vs-light .vs-cards dropdown button,
            .vs-panel.vs-light .vs-cards #compare-pack,
            .vs-panel.vs-light .vs-cards #compare-reverse { border-radius: 4px; }
            .vs-panel.vs-light .vs-cards #compare-headings {
                border-radius: 0; border-top: 2px solid #303538;
            }
            .vs-panel.vs-light .vs-cards .vs-reference {
                background: #e6e8e7; color: #212528; box-shadow: inset 3px 0 #ef510f;
            }
            .vs-panel.vs-light .vs-cards .vs-mark { border-radius: 2px; }
            .vs-panel.vs-light .vs-cards .vs-cell.vs-amber {
                background: #faede6; color: #a73509;
            }
            .vs-panel.vs-light .vs-cards #compare-mute.vs-amber { color: #93282c; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards .card { background: #27282d; color: #f4f4f6; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards #app-journal {
                background: #303238; color: #f4f4f6; box-shadow: inset 0 0 0 1px #51545d;
            }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards .vs-digest { background: #303238; color: #e1e3ea; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards button.flat.vs-accent,
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards #stream-details { color: #d8dbe4; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards #stream-gain.vs-accent,
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards #compare-gain.vs-accent { color: #f4f4f6; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards .vs-meter { color: #b4bfd4; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards .vs-left { color: #84dbc0; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards .vs-reference { background: #304563; color: #f4f4f6; }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards button:focus-visible {
                outline: 2px solid #94bdff; outline-offset: -2px;
            }
            .vs-panel:not(.vs-high-contrast) .vs-cards #app-journal:hover { filter: brightness(1.12); }
            .vs-panel:not(.vs-high-contrast) .vs-cards #app-journal:active { filter: brightness(0.9); }
            .vs-panel.vs-dark:not(.vs-high-contrast) .vs-cards .vs-favorite { color: #ffd184; }
            .vs-cards .vs-digest { border-radius: 8px; padding: 7px 10px; font-weight: 500; }
            .vs-cards .vs-drawer { border-radius: 10px; padding: 10px; }
            .vs-cards .vs-section { padding: 9px; border-radius: 8px; background-color: @card_bg_color; }
            .vs-cards .vs-mark { border-radius: 5px; }
            .vs-cards #stream-state.vs-amber, .vs-cards #stream-mute.vs-amber { background: transparent; }
            .vs-cards #compare-headings { border-radius: 6px; }
            .vs-cards #compare-headings button { padding: 2px 1px; min-height: 26px; min-width: 0; }
            .vs-cards #compare-pack { padding: 2px 4px; font-size: 0.90em; }
            .vs-cards #compare-journal, .vs-cards #compare-pin { min-width: 24px; min-height: 24px; padding: 3px; }
            .vs-cards #stream-details { min-width: 20px; min-height: 26px; padding: 3px 6px; }
            .vs-cards #stream-state { font-weight: 500; }
            .vs-cards #stream-state.vs-amber { font-weight: 650; }
            .vs-cards #stream-gain { font-weight: 750; }
            .vs-cards #compare-gain { font-weight: 650; }
            .vs-cards #compare-headings button { font-size: 0.86em; }
            .vs-cards .vs-cell.vs-amber { font-weight: 700; }
            .vs-high-contrast .vs-cards .vs-cell.vs-amber { text-decoration-line: underline; }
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
        empty.add_css_class("vs-muted");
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
                    card.star.add_css_class("vs-favorite")
                } else {
                    card.star.remove_css_class("vs-favorite")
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
            if app.open.is_none() {
                card.status.add_css_class("vs-amber");
                card.status.add_css_class("vs-pill");
            } else {
                card.status.remove_css_class("vs-amber");
                card.status.remove_css_class("vs-pill");
            }
            card.sources.update(lang, app, data);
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

// Call out observed extremes without inferring intent, playback state or
// audibility. Group by opening so mute and a zero ceiling stay distinct.
fn highlights(lang: Lang, open: &[Playback]) -> String {
    let mut items = Vec::new();
    for p in open {
        if p.gain != Some(0.) && p.ceiling != Some(0.) && p.mute != Some(true) {
            continue;
        }
        let mut facts = Vec::new();
        if p.mute == Some(true) {
            facts.push(lang.tr("muted", "en sourdine").into());
        }
        if let Some(gain) = p.gain {
            facts.push(if gain == 0. && p.mute == Some(false) {
                lang.tr("zero gain without mute", "gain nul sans sourdine")
                    .into()
            } else {
                format!("gain {}", factor_text(lang, Some(gain)))
            });
        }
        if p.ceiling == Some(0.) {
            facts.push(lang.tr("ceiling 0×", "plafond 0×").into());
        }
        items.push(format!("#{} {}", p.id.0, facts.join(", ")));
    }
    if items.len() > 2 {
        items.truncate(2);
        items.push(lang.tr("and others", "et d’autres flux").into());
    }
    items.join("  ·  ")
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
    let attrs = gtk::pango::AttrList::new();
    attrs.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    Label::builder()
        .attributes(&attrs)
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

fn last_readings(lang: Lang, member: &Member, data: &Snapshot) -> String {
    let mut lines = Vec::new();
    let gain = member.last.as_ref().and_then(|p| p.gain.map(|v| (p.id, v)));
    for (title, reading) in [
        (lang.tr("Last gain", "Dernier gain"), gain),
        (
            lang.tr("Last ceiling", "Dernier plafond"),
            member.last_ceiling,
        ),
    ] {
        let Some((opening, value)) = reading else {
            lines.push(format!("{title} · {}", lang.tr("None", "Aucun")));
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
            "{title} · {} · {origin} #{}",
            lang.exact_factor(Some(value)),
            opening.0
        ));
    }
    lines.join("\n")
}

fn section(title: &str, icon: &str) -> (gtk::Box, Label) {
    let root = gtk::Box::new(Vertical, 6);
    root.add_css_class("vs-section");
    let heading = gtk::Box::new(Horizontal, 6);
    let image = Image::from_icon_name(icon);
    image.add_css_class("vs-accent");
    heading.append(&image);
    let caption = wrapping();
    caption.set_text(title);
    caption.add_css_class("heading");
    heading.append(&caption);
    root.append(&heading);
    (root, caption)
}

fn saved_reading(lang: Lang, gain: Option<f64>, mute: Option<bool>) -> String {
    format!(
        "{} {} · {}",
        lang.tr("Saved gain", "Gain mémorisé"),
        lang.exact_factor(gain),
        mute_state(lang, mute).1
    )
}

struct Source {
    root: gtk::Box,
    identity: Label,
    criteria: Label,
    readings: Label,
    saved: Label,
}

impl Source {
    fn new(lang: Lang) -> Self {
        let root = gtk::Box::new(Vertical, 6);
        let identity = wrapping();
        identity.set_selectable(true);
        identity.add_css_class("heading");
        root.append(&identity);
        let grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(3)
            .column_spacing(4)
            .row_spacing(4)
            .build();
        root.append(&grid);
        let field = |title, icon| {
            let (panel, _) = section(title, icon);
            panel.set_width_request(220);
            let label = wrapping();
            label.set_max_width_chars(27);
            label.set_selectable(true);
            panel.append(&label);
            let child = gtk::FlowBoxChild::builder()
                .child(&panel)
                .focusable(false)
                .build();
            grid.insert(&child, -1);
            label
        };
        let criteria = field(
            lang.tr("Identity criteria", "Critères d’identité"),
            "system-search-symbolic",
        );
        let readings = field(
            lang.tr("Last readings", "Dernières mesures"),
            "document-open-recent-symbolic",
        );
        let saved = field(
            lang.tr("Saved settings", "Réglages mémorisés"),
            "document-save-symbolic",
        );
        Self {
            root,
            identity,
            criteria,
            readings,
            saved,
        }
    }

    fn update(&self, lang: Lang, index: usize, member: &Member, data: &Snapshot) {
        show(
            &self.identity,
            &format!(
                "{} #{}  ·  {}",
                lang.tr("Identity", "Identité"),
                index + 1,
                member.identity.label
            ),
        );
        let mut fields = Vec::new();
        if let Some(criteria) = &member.criteria {
            let props = criteria.properties();
            for (title, value) in [
                (lang.tr("Name", "Nom"), props.name),
                (lang.tr("Identifier", "Identifiant"), props.app_id),
                (lang.tr("Binary", "Exécutable"), props.binary),
            ] {
                if let Some(v) = value {
                    fields.push(format!("{title} · {v:?}"));
                }
            }
        }
        if fields.is_empty() {
            fields.push(
                lang.tr("No criteria available", "Aucun critère disponible")
                    .into(),
            );
        }
        show(&self.criteria, &fields.join("\n"));
        show(&self.readings, &last_readings(lang, member, data));
        let mut saved = data
            .profiles
            .iter()
            .filter(|(_, owner)| *owner == Some(member.identity.id))
            .map(|(profile, _)| saved_reading(lang, profile.gain, profile.mute))
            .collect::<Vec<_>>();
        if saved.is_empty() {
            saved.push(
                lang.tr("No linked saved profile", "Aucun profil mémorisé attribué")
                    .into(),
            );
        }
        saved.push(lang.freshness(data.freshness).into());
        show(&self.saved, &saved.join("\n"));
    }
}

struct Sources {
    root: gtk::Box,
    sections: Vec<Source>,
}

impl Sources {
    fn update(&mut self, lang: Lang, app: &App, data: &Snapshot) {
        while self.sections.len() > app.members.len() {
            self.root.remove(&self.sections.pop().unwrap().root);
        }
        for (i, member) in app.members.iter().enumerate() {
            if i == self.sections.len() {
                let section = Source::new(lang);
                self.root.append(&section.root);
                self.sections.push(section);
            }
            self.sections[i].update(lang, i, member, data);
        }
    }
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
    sources: Sources,
    report: Label,
}

impl Card {
    fn new(lang: Lang, app: Option<&App>, navigate: Navigate, columns: &Columns) -> Self {
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("card");
        let header = gtk::Box::new(Horizontal, 3);
        header.add_css_class("vs-app-head");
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
        let title = wrapping();
        title.set_text(&name);
        title.add_css_class("title-3");
        info.append(&title);
        let status = wrapping();
        status.set_halign(Align::Start);
        status.add_css_class("vs-muted");
        info.append(&status);
        contents.append(&info);
        header.append(&contents);
        let actions = gtk::Box::new(Horizontal, 3);
        actions.set_visible(app.is_some());
        header.append(&actions);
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
            actions.append(&history);
        }
        let star = Button::builder()
            .valign(Align::Center)
            .visible(app.is_some())
            .build();
        star.add_css_class("flat");
        star.add_css_class("circular");
        actions.append(&star);

        let live = gtk::Box::new(Vertical, 3);
        live.add_css_class("vs-app-live");
        let differences = wrapping();
        differences.set_hexpand(true);
        let digest = gtk::Box::new(Horizontal, 7);
        digest.add_css_class("vs-digest");
        digest.add_css_class(if app.is_some() { "vs-mint" } else { "vs-lilac" });
        digest.set_margin_bottom(4);
        digest.append(&Image::from_icon_name("dialog-information-symbolic"));
        digest.append(&differences);
        differences
            .bind_property("visible", &digest, "visible")
            .sync_create()
            .build();
        let explanation = lang.tr(
            "Only known readings are compared. These settings do not establish audibility.",
            "Seules les mesures connues sont comparées. Ces réglages ne permettent pas de savoir ce qu’on entend."
        );
        differences.set_tooltip_text(Some(explanation));
        differences.update_property(&[Property::Description(explanation)]);
        live.append(&digest);
        let comparison = Comparison::new(lang, &live, columns, &header, &contents, &differences);
        live.set_visible(false);
        root.append(&live);
        let actions = gtk::Box::new(Vertical, 6);
        actions.add_css_class("vs-app-foot");
        let controls = gtk::Box::new(Horizontal, 8);
        let drawer = gtk::Box::new(Vertical, 9);
        drawer.add_css_class("vs-wash");
        drawer.add_css_class("vs-drawer");
        let sources = disclosure("Sources", &drawer, Some("view-list-symbolic"));
        sources.set_tooltip_text(Some(lang.tr(
            "Last readings, identities and sources",
            "Dernières mesures, identités et sources",
        )));
        sources.add_css_class("flat");
        sources.add_css_class("vs-accent");
        controls.append(&sources);
        actions.append(&controls);

        actions.append(&drawer);
        actions.set_visible(app.is_some());
        root.append(&actions);

        let sources = Sources {
            root: gtk::Box::new(Vertical, 10),
            sections: Vec::new(),
        };
        drawer.append(&sources.root);
        let report = wrapping();
        report.set_selectable(true);
        report.add_css_class("caption");
        report.set_margin_top(8);
        let technical = gtk::Expander::builder()
            .label(lang.tr("Identities and sources", "Identités et sources"))
            .child(&report)
            .visible(app.is_some())
            .build();
        drawer.append(&technical);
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
            sources,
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
        let digest = if app.is_none() {
            lang.tr(
                "No confirmed identity. Each playback is listed separately.",
                "Aucune identité confirmée. Chaque flux est présenté séparément.",
            )
            .into()
        } else {
            let notes = highlights(lang, open);
            let fields = differences(lang, open, data);
            [notes, fields]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("   ·   ")
        };
        show(&self.differences, &digest);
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

fn disclosure(
    title: &str,
    content: &impl IsA<gtk::Widget>,
    icon: Option<&str>,
) -> gtk::ToggleButton {
    let face = gtk::Box::new(Horizontal, 5);
    face.set_halign(Align::Center);
    if let Some(icon) = icon {
        face.append(&Image::from_icon_name(icon));
    }
    let label = Label::new(Some(title));
    label.add_css_class("heading");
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

// Share widths across cards so changing the number of openings does not
// move the unity mark on just one meter.
#[derive(Clone)]
struct Columns {
    id: gtk::SizeGroup,
    gain: gtk::SizeGroup,
    ceiling: gtk::SizeGroup,
    mute: gtk::SizeGroup,
    scale: gtk::SizeGroup,
    state: gtk::SizeGroup,
    destination: gtk::SizeGroup,
    details: gtk::SizeGroup,
    channel: gtk::SizeGroup,
}

// A filtered card can still have a wide layout. Only mapped cells belong
// to the shared columns, or that hidden meter and its full "Playback"
// heading would set a minimum for every compact row. The tail cells also
// leave the group when they move to a separate line or to Compare.
fn share_column(group: &gtk::SizeGroup, widget: &impl IsA<gtk::Widget>, line: Option<&gtk::Box>) {
    let group = group.clone();
    let line = line.map(|line| line.upcast_ref::<gtk::Widget>().downgrade());
    let member = Rc::new(Cell::new(false));
    let joined = member.clone();
    let column = group.clone();
    widget.connect_map(move |widget| {
        if line
            .as_ref()
            .is_none_or(|line| widget.parent() == line.upgrade())
        {
            column.add_widget(widget);
            joined.set(true);
        }
    });
    widget.connect_unmap(move |widget| {
        if member.replace(false) {
            group.remove_widget(widget);
        }
    });
}

impl Columns {
    fn new() -> Self {
        let group = || gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        Self {
            id: group(),
            gain: group(),
            ceiling: group(),
            mute: group(),
            scale: group(),
            state: group(),
            destination: group(),
            details: group(),
            channel: group(),
        }
    }

    fn legend(&self, lang: Lang) -> gtk::Box {
        let line = gtk::Box::new(Horizontal, 4);
        line.add_css_class("vs-legend");
        line.add_css_class("vs-muted");
        line.add_css_class("heading");
        line.set_margin_bottom(3);
        let id = Label::new(Some(lang.tr("Playback", "Flux")));
        share_column(&self.id, &id, None);
        line.append(&id);
        let scale = gtk::Grid::builder()
            .column_homogeneous(true)
            .hexpand(true)
            .build();
        // Span the last two thirds to center 1× at the same point as
        // draw_gain, with room for a larger font on a narrow screen.
        scale.attach(&Label::new(None), 0, 0, 1, 1);
        let unity = Label::new(Some("1×"));
        unity.add_css_class("vs-accent");
        scale.attach(&unity, 1, 0, 2, 1);
        share_column(&self.scale, &scale, None);
        line.append(&scale);
        let gain = Label::new(Some("Gain"));
        share_column(&self.gain, &gain, None);
        line.append(&gain);
        let ceiling = Label::new(Some(lang.tr("Ceiling", "Plafond")));
        share_column(&self.ceiling, &ceiling, None);
        line.append(&ceiling);
        let mute = Label::new(Some(""));
        mute.set_width_request(16);
        mute.set_margin_start(8);
        share_column(&self.mute, &mute, None);
        line.append(&mute);
        for (field, group) in [
            (lang.tr("Mute", "Sourdine"), &self.state),
            ("Destination", &self.destination),
            ("", &self.details),
        ] {
            let title = Label::new(Some(field));
            share_column(group, &title, None);
            title.set_hexpand(field == "Destination");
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

// Qualify non-active states in the one-line table, where "Paused" alone
// could otherwise be mistaken for a playback transport state.
fn connection_summary(lang: Lang, view: Option<&Connections>) -> String {
    let text = lang.connections(view);
    if view.is_some_and(|v| {
        v.coverage != Coverage::Lost
            && v.destinations
                .iter()
                .flat_map(|d| &d.links)
                .any(|l| l.state != LinkState::Active)
    }) {
        format!("{} · {text}", lang.tr("Links", "Liaisons"))
    } else {
        text
    }
}

struct LinkRows {
    root: gtk::Box,
    coverage: Label,
    rows: std::cell::RefCell<Vec<(Label, Label)>>,
}

impl LinkRows {
    fn new(lang: Lang) -> Self {
        let (root, _) = section(
            lang.tr("Direct links", "Liaisons directes"),
            "network-wired-symbolic",
        );
        let coverage = wrapping();
        coverage.set_selectable(true);
        coverage.add_css_class("vs-muted");
        root.append(&coverage);
        Self {
            root,
            coverage,
            rows: Default::default(),
        }
    }

    fn update(&self, lang: Lang, number: u64, view: Option<&Connections>) {
        let known = view.filter(|v| v.coverage != Coverage::Lost && !v.destinations.is_empty());
        let coverage = match known {
            None => lang.connections(view),
            Some(v) if v.coverage != Coverage::Ready => {
                lang.tr("Incomplete view", "Vue incomplète").into()
            }
            Some(_) => String::new(),
        };
        show(&self.coverage, &coverage);
        let destinations = known.map_or(&[][..], |v| v.destinations.as_slice());
        let mut rows = self.rows.borrow_mut();
        while rows.len() > destinations.len() {
            let (title, links) = rows.pop().unwrap();
            self.root.remove(&title);
            self.root.remove(&links);
        }
        for (index, dest) in destinations.iter().enumerate() {
            if index == rows.len() {
                let title = wrapping();
                title.set_selectable(true);
                title.add_css_class("vs-accent");
                title.add_css_class("heading");
                self.root.append(&title);
                let links = wrapping();
                links.set_selectable(true);
                self.root.append(&links);
                rows.push((title, links));
            }
            let (route, links) = &rows[index];
            let title = lang.destination(dest);
            let text = if destinations.len() > 1 {
                format!("{}. #{number} → {title}", index + 1)
            } else {
                format!("#{number} → {title}")
            };
            show(route, &text);
            let mut lines = Vec::new();
            let channel = |name: &Option<String>| {
                name.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("?")
                    .replace(char::is_control, " ")
            };
            for link in &dest.links {
                lines.push(format!(
                    "{} → {}   ·   {} · {}",
                    channel(&link.output.channel),
                    channel(&link.input.channel),
                    lang.tr("Link", "Liaison"),
                    lang.link_state(link.state)
                ));
            }
            show(links, &lines.join("\n"));
        }
        self.root
            .set_tooltip_text(Some(&lang.connection_details(number, view)));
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
    mirror_header: gtk::Box,
    panels: gtk::Box,
    footer: gtk::Box,
    links: LinkRows,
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
        levels.set_height_request(39);
        normal.append(&levels);
        let number = format!("#{}", id.0);
        let name = Label::new(Some(&number));
        name.set_widget_name("stream-id");
        name.set_xalign(0.);
        name.set_selectable(true);
        name.add_css_class("heading");
        name.update_property(&[Property::Label(&title)]);
        share_column(&columns.id, &name, None);
        levels.append(&name);
        let gauge = DrawingArea::builder()
            .hexpand(true)
            .content_width(28)
            .build();
        share_column(&columns.scale, &gauge, None);
        gauge.add_css_class("vs-accent");
        gauge.add_css_class("vs-meter");
        let gain = Rc::new(Cell::new(None));
        let current = gain.clone();
        let value = Label::builder().width_chars(5).selectable(true).build();
        value.set_widget_name("stream-gain");
        value.set_valign(Align::Center);
        value.add_css_class("vs-mark");
        share_column(&columns.gain, &value, None);
        let extra = value.clone();
        gauge.set_draw_func(move |area, cr, w, h| {
            let style = libadwaita::StyleManager::for_display(&area.display());
            draw_gain(
                cr,
                w,
                h,
                current.get(),
                [area.color(), extra.color(), name.color()],
                !style.is_dark() && !style.is_high_contrast(),
            )
        });
        levels.append(&gauge);
        levels.append(&value);
        let ceiling = Label::builder().width_chars(5).selectable(true).build();
        ceiling.set_widget_name("stream-ceiling");
        ceiling.set_valign(Align::Center);
        ceiling.add_css_class("vs-mark");
        share_column(&columns.ceiling, &ceiling, None);
        levels.append(&ceiling);
        let mute = Image::new();
        mute.set_widget_name("stream-mute");
        mute.set_margin_start(8);
        share_column(&columns.mute, &mute, None);
        levels.append(&mute);
        let destination = wrapping();
        destination.set_widget_name("stream-destination");
        let bottom = gtk::Box::new(Horizontal, 6);
        normal.append(&destination);
        bottom.append(&matrix.count);
        let state = wrapping();
        state.set_widget_name("stream-state");
        state.set_wrap_mode(gtk::pango::WrapMode::Word);
        state.add_css_class("vs-mark");

        bottom.append(&state);
        let mirror = gtk::Box::new(Vertical, 8);
        mirror.add_css_class("vs-wash");
        mirror.add_css_class("vs-drawer");
        let details = disclosure(lang.tr("Details", "Détails"), &mirror, None);
        details.set_widget_name("stream-details");
        details.add_css_class("flat");
        details.add_css_class("vs-accent");
        let tip = format!("{} · {title}", lang.tr("Details", "Détails"));
        details.update_property(&[Property::Label(&tip)]);
        share_column(&columns.state, &state, Some(&levels));
        share_column(&columns.destination, &destination, Some(&levels));
        share_column(&columns.details, &details, Some(&levels));
        bottom.append(&details);
        tile.insert_child_after(&bottom, Some(&matrix.root));
        individual.append(&mirror);
        mirror.set_margin_bottom(10);
        let mirror_header = gtk::Box::new(Vertical, 6);
        mirror.append(&mirror_header);
        let exact = wrapping();
        exact.set_selectable(true);
        exact.set_hexpand(true);
        exact.add_css_class("heading");
        mirror_header.append(&exact);
        if let Some(app) = app {
            let log = journal(lang, app, id, navigate, false);
            log.add_css_class("vs-accent");
            mirror_header.append(&log);
        }
        let panels = gtk::Box::new(Vertical, 8);
        mirror.append(&panels);
        let (channels, caption) = section("", "audio-volume-high-symbolic");
        panels.append(&channels);
        let pair = gtk::Box::new(Horizontal, 9);
        let first = Channel::new(true);
        let second = Channel::new(false);
        columns.channel.add_widget(&first.text);
        columns.channel.add_widget(&second.text);
        pair.append(&first.root);
        pair.append(&Label::new(Some(&number)));
        pair.append(&second.root);
        channels.append(&pair);
        let other = wrapping();
        other.set_selectable(true);
        other.add_css_class("vs-muted");
        channels.append(&other);
        let positions = wrapping();
        positions.set_selectable(true);
        channels.append(&positions);
        let links = LinkRows::new(lang);
        panels.append(&links.root);
        let footer = gtk::Box::new(Vertical, 8);
        let note = wrapping();
        note.add_css_class("vs-muted");
        note.set_hexpand(true);
        note.set_text(lang.tr(
            "Link states and settings do not tell us what is audible.",
            "L’état des liaisons et les réglages ne permettent pas de savoir ce qu’on entend.",
        ));
        footer.append(&note);
        footer.append(&lookup(lang, app, Some(id), navigate));
        mirror.append(&footer);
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
            mirror_header,
            panels,
            footer,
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
        self.tile.set_spacing(if wide && comparing { 0 } else { 2 });
        for line in [&self.mirror_header, &self.panels, &self.footer] {
            line.set_orientation(if wide { Horizontal } else { Vertical });
        }
        self.panels.set_homogeneous(wide);
        // On a narrow display the two channel captions can consume the
        // entire line. Stack each caption above its half of the meter.
        for channel in [&self.first, &self.second] {
            channel
                .root
                .set_orientation(if wide { Horizontal } else { Vertical });
        }
        self.second
            .root
            .reorder_child_after(&self.second.text, wide.then_some(&self.second.bar));
        self.matrix.root.set_visible(comparing);
        self.bottom.set_visible(!wide);
        self.destination.set_visible(!comparing);
        self.state.set_visible(!comparing);
        self.mute.set_visible(!comparing);
        let parent = if wide { &self.levels } else { &self.bottom };
        comparison::move_to(&self.mute, parent);
        self.mute.set_margin_start(if wide { 8 } else { 0 });
        comparison::move_to(&self.state, parent);
        comparison::move_to(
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
        self.gauge.set_content_width(if wide { 96 } else { 28 });
        self.details
            .child()
            .unwrap()
            .first_child()
            .unwrap()
            .set_visible(!(wide && comparing));
        comparison::move_to(
            &self.details,
            if comparing && wide {
                &self.matrix.actions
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
        let summary = connection_summary(lang, connections);
        if self.destination.text() != summary {
            show(&self.destination, &summary);
            self.destination.set_visible(self.normal.get_visible());
            self.destination.set_tooltip_text(Some(&summary));
            let description = format!("{} #{} · {summary}", lang.tr("Playback", "Flux"), p.id.0);
            self.destination
                .update_property(&[Property::Label(&description)]);
        }
        self.links.update(lang, p.id.0, connections);
        if self.gain.replace(p.gain) != p.gain || self.value.text().is_empty() {
            let text = factor_text(lang, p.gain);
            show(&self.value, &text);
            self.value.remove_css_class("vs-amber");
            self.value.remove_css_class("vs-accent");
            self.value.remove_css_class("vs-muted");
            if p.gain.is_some_and(|v| v > 1.) {
                self.value.add_css_class("vs-amber");
            } else if p.gain.is_some() {
                self.value.add_css_class("vs-accent");
            } else {
                self.value.add_css_class("vs-muted");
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
            if p.ceiling == Some(0.) {
                self.ceiling.add_css_class("vs-amber");
            } else {
                self.ceiling.remove_css_class("vs-amber");
            }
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
                self.state.add_css_class("vs-amber");
                self.mute.add_css_class("vs-amber")
            } else {
                self.state.remove_css_class("vs-amber");
                self.mute.remove_css_class("vs-amber")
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
            if pair.is_some() {
                self.first.bar.add_css_class("vs-left");
            } else {
                self.first.bar.remove_css_class("vs-left");
            }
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
    [accent, extra, ink]: [gtk::gdk::RGBA; 3],
    segmented: bool,
) {
    let width = f64::from(w);
    let y = f64::from(h / 2);
    let unity = (width / MAX_GAIN).round();
    let height = if segmented { 8. } else { 7. };
    let top = y - height / 2.;
    let bar = |end: f64| {
        if segmented {
            cr.rectangle(0., top, end, height);
            let _ = cr.fill();
        } else {
            let radius = end.min(height) / 2.;
            cr.set_line_width(2. * radius);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.move_to(radius, y);
            cr.line_to(end - radius, y);
            let _ = cr.stroke();
        }
    };
    let mut faint = ink;
    if segmented {
        // Thirty divisions at normal width. Keep the thirds exact when
        // the available space calls for fewer, wider segments. Clip a
        // continuous fill so a reading is never rounded to a whole step.
        let count = (w / 9).clamp(1, 10) * 3;
        let edge = |i| (f64::from(i) * width / f64::from(count)).round();
        let _ = cr.save();
        for i in 0..count {
            let start = edge(i);
            cr.rectangle(start, top, edge(i + 1) - start - 1., height);
        }
        cr.clip();
        cr.set_source_rgb(199. / 255., 204. / 255., 202. / 255.);
    } else {
        faint.set_alpha(0.16);
        cr.set_source_color(&faint);
    }
    bar(width);
    if let Some(v) = gain {
        let end = width * (v / MAX_GAIN).min(1.);
        if end > 0. {
            cr.set_source_color(&accent);
            bar(end);
            if end > unity {
                let _ = cr.save();
                cr.rectangle(unity, top, end - unity, height);
                cr.clip();
                cr.set_source_color(&extra);
                bar(end);
                let _ = cr.restore();
            }
        }
    }
    if segmented {
        let _ = cr.restore();
    }
    if let Some(v) = gain {
        if v == 0. {
            cr.set_source_color(&accent);
            cr.rectangle(0., y - 4.5, 3., 9.);
            let _ = cr.fill();
        }
        if v > MAX_GAIN {
            cr.set_source_color(&extra);
            cr.move_to(width - 5., y - 7.);
            cr.line_to(width, y);
            cr.line_to(width - 5., y + 7.);
            let _ = cr.fill();
        }
    } else {
        let _ = cr.save();
        cr.rectangle(0., y - 3., width, 6.);
        cr.clip();
        faint.set_alpha(0.45);
        cr.set_source_color(&faint);
        cr.set_line_width(1.5);
        for x in (0..w).step_by(8) {
            cr.move_to(f64::from(x) - 3., y + 3.);
            cr.line_to(f64::from(x) + 3., y - 3.);
        }
        let _ = cr.stroke();
        let _ = cr.restore();
    }
    cr.set_source_color(&ink);
    let half = if segmented { 10. } else { 7. };
    cr.rectangle(unity - 1., y - half, 2., 2. * half);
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
        let text = wrapping();
        text.set_xalign(0.5);
        text.set_selectable(true);
        text.add_css_class("caption-heading");
        let bar = DrawingArea::builder()
            .hexpand(true)
            .content_width(50)
            .content_height(18)
            .build();
        bar.add_css_class("vs-accent");
        bar.add_css_class("vs-meter");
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
        assert!(highlights(Fr, &open).contains("#3 gain nul sans sourdine"));
        open[0].mute = None;
        open[0].ceiling = Some(0.);
        assert_eq!(highlights(En, &open[..1]), "#3 gain 0×, ceiling 0×");
        open[0].mute = Some(true);
        open[0].gain = None;
        assert_eq!(highlights(Fr, &open[..1]), "#3 en sourdine, plafond 0×");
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
            last_readings(En, &data.apps[0].members[0], &data)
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
        let text = last_readings(Fr, &data.apps[0].members[0], &data);
        assert!(text.contains("Dernier gain · 0,25× · lecture ouverte #7"));
        assert!(text.contains("Dernier plafond · 0,5× · lecture fermée #8"));
        assert_eq!(factor_text(Fr, Some(10.)), "10×");
        assert_eq!(Fr.exact_factor(Some(0.50001)), "0,50001×");
        assert_eq!(En.exact_factor(None), "unknown");
        assert_eq!(
            saved_reading(Fr, Some(0.99999), Some(false)),
            "Gain mémorisé 0,99999× · Sourdine désactivée"
        );
        assert_eq!(
            saved_reading(En, Some(1.00001), None),
            "Saved gain 1.00001× · Mute unknown"
        );
        assert_eq!(
            saved_reading(En, None, Some(true)),
            "Saved gain unknown · Muted"
        );
    }

    #[test]
    fn gain_meter_distinguishes_unity_overflow_zero_and_missing() {
        // Exercise the real Cairo renderer without initializing GTK or a display.
        let sample = |gain, x: usize, segmented| {
            let mut image = ImageSurface::create(Format::ARgb32, 150, 20).unwrap();
            let cr = Context::new(&image).unwrap();
            draw_gain(
                &cr,
                150,
                20,
                gain,
                [RGBA::RED, RGBA::GREEN, RGBA::BLUE],
                segmented,
            );
            drop(cr);
            let offset = image.stride() as usize * 10 + 4 * x;
            let data = image.data().unwrap();
            u32::from_ne_bytes(data[offset..offset + 4].try_into().unwrap())
        };
        let pixel = |gain, x| sample(gain, x, false);
        assert_eq!(pixel(Some(0.5), 40), 0xffff0000);
        assert_ne!(pixel(Some(0.5), 60), 0xffff0000);
        assert_eq!(pixel(None, 100), 0xff0000ff);
        assert_eq!(pixel(Some(1.25), 100), 0xff0000ff);
        assert_eq!(pixel(Some(1.25), 120), 0xff00ff00);
        assert_eq!(pixel(Some(2.), 140), 0xff00ff00);
        assert_ne!(pixel(None, 8), pixel(Some(0.), 8));
        assert_eq!(pixel(Some(0.), 1), 0xffff0000);
        assert_ne!(pixel(None, 1), 0xffff0000);
        let segment = |gain, x| sample(gain, x, true);
        assert_eq!(segment(Some(0.5), 43), 0xffff0000);
        assert_eq!(segment(Some(0.5), 44), 0);
        assert_eq!(segment(Some(0.5), 50), 0xffc7ccca);
        assert_eq!(segment(Some(0.52), 51), 0xffff0000);
        assert_eq!(segment(Some(0.52), 52), 0xffc7ccca);
        assert_eq!(segment(Some(1.25), 100), 0xff0000ff);
        assert_eq!(segment(Some(1.25), 120), 0xff00ff00);
        assert_eq!(segment(Some(2.), 148), 0xff00ff00);
        assert_eq!(segment(Some(0.), 1), 0xffff0000);
        assert_ne!(segment(None, 1), 0xffff0000);
        assert_ne!(segment(None, 8), segment(Some(0.), 8));
        assert_eq!(factor_text(Fr, Some(0.)), "0×");
        assert_eq!(factor_text(Fr, None), "inconnu");
        assert_eq!(factor_text(En, Some(1.00001)), ">1×");
        assert_ne!(mute_state(En, None).0, mute_state(En, Some(false)).0);
        assert_ne!(mute_state(Fr, Some(false)).0, mute_state(Fr, Some(true)).0);
    }
}
