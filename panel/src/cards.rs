//! Application and opening facts for the private panel protocol.
mod measurements;

use crate::{
    i18n::Lang,
    model::{App, Filter, Member, Snapshot},
};
use measurements::{Options, layout};
#[cfg(test)]
use serde_json::json;
use volume_scout_core::{Playback, PlaybackId};
use volume_scout_observer::{Connections, Coverage, LinkState};
use volume_scout_panel_contract::{self as wire, FIELDS, OpeningId};

pub(crate) fn group(
    lang: Lang,
    app: Option<&App>,
    open: &[Playback],
    data: &Snapshot,
    history_failed: bool,
) -> wire::Group {
    let rows = measurements::readings(lang, open, data);
    let readings: Vec<_> = rows
        .iter()
        .zip(open)
        .map(|(row, p)| {
            let view = data.connections.get(&p.id);
            let (coverage, destinations) = link_descriptions(lang, p.id.0, view);
            let known: [bool; FIELDS] = std::array::from_fn(|i| row.known(i));
            let map = data.positions.get(&p.id).map(Vec::as_slice);
            wire::Measurement {
                id: OpeningId(p.id.0),
                cells: row.cells.clone(),
                known,
                complete: row.complete(),
                facts: row.facts(),
                gain_text: factor_text(lang, p.gain),
                ceiling_text: factor_text(lang, p.ceiling),
                mute_text: mute_state(lang, p.mute).into(),
                channel_detail: measurements::channel_detail(lang, map),
                link_count: row.link_count,
                connection_summary: connection_summary(lang, view),
                links: lang.connection_details(p.id.0, view),
                coverage_text: coverage,
                destinations,
            }
        })
        .collect();
    let orders: Vec<_> = (0..=FIELDS)
        .map(|sort| {
            [false, true].map(|reverse| {
                layout(
                    &rows,
                    &Options {
                        sort,
                        reverse,
                        ..Default::default()
                    },
                )
                .groups
                .into_iter()
                .flatten()
                .map(|id| OpeningId(id.0))
                .collect::<Vec<_>>()
            })
        })
        .collect();
    let identical: Vec<_> = layout(
        &rows,
        &Options {
            group: true,
            ..Default::default()
        },
    )
    .groups
    .into_iter()
    .map(|ids| {
        ids.into_iter()
            .map(|id| OpeningId(id.0))
            .collect::<Vec<_>>()
    })
    .collect();
    let summary = match app {
        Some(app) if open.is_empty() => lang.app_summary(app, data, history_failed),
        _ => summary(lang, open),
    };
    let opening_terms: Vec<_> = open.iter().map(|p| format!("#{}", p.id.0)).collect();
    let differences = if app.is_some() {
        differences(lang, open, data)
    } else {
        lang.tr("No confirmed identity. Each playback is listed separately.")
            .to_owned()
    };
    let empty_text = app.is_none().then(|| {
        let known = data.unattributed.is_some();
        wire::EmptyText {
            main: empty_text(lang, Filter::Main, "", known).into(),
            all: empty_text(lang, Filter::All, "", known).into(),
            search: empty_text(lang, Filter::All, "query", known).into(),
        }
    });
    wire::Group {
        opening_terms,
        summary,
        differences,
        highlights: highlights(lang, open),
        search: search(lang, app),
        orders,
        identical,
        titles: measurements::titles(lang).map(str::to_owned),
        measurements: readings,
        empty_text,
    }
}

fn search(lang: Lang, app: Option<&App>) -> String {
    let Some(app) = app else {
        return format!(
            "{}\n{}",
            lang.unattributed(),
            lang.ctx("openings", "Unattributed playbacks")
        )
        .to_lowercase();
    };
    let mut terms = vec![app.label.as_str()];
    for member in &app.members {
        terms.push(&member.identity.label);
        if let Some(criteria) = &member.criteria {
            let p = criteria.properties();
            terms.extend([p.app_id, p.name, p.binary].into_iter().flatten());
        }
    }
    terms.join("\n").to_lowercase()
}

pub(crate) fn source(
    lang: Lang,
    member: &Member,
    data: &Snapshot,
    history_failed: bool,
) -> (String, String, String) {
    let mut fields = Vec::new();
    if let Some(criteria) = &member.criteria {
        let props = criteria.properties();
        for (title, value) in [
            (lang.tr("Name"), props.name),
            (lang.tr("Identifier"), props.app_id),
            (lang.tr("Binary"), props.binary),
        ] {
            if let Some(v) = value {
                fields.push(format!("{title} · {v:?}"));
            }
        }
    }
    if fields.is_empty() {
        fields.push(lang.tr("No criteria available").into());
    }
    let mut saved = crate::profiles::visible(data, history_failed)
        .iter()
        .filter(|(_, owner)| *owner == Some(member.identity.id))
        .map(|(profile, _)| saved_reading(lang, profile.gain, profile.mute))
        .collect::<Vec<_>>();
    if saved.is_empty() {
        saved.push(lang.tr("No linked saved profile").into());
    }
    saved.push(lang.freshness(data.freshness).into());

    (
        fields.join("\n"),
        last_readings(lang, member, data),
        saved.join("\n"),
    )
}

fn link_descriptions(
    lang: Lang,
    number: u64,
    view: Option<&Connections>,
) -> (String, Vec<wire::DestinationText>) {
    let known = view.filter(|v| v.coverage != Coverage::Lost && !v.destinations.is_empty());
    let coverage = match known {
        None => lang.connections(view),
        Some(v) if v.coverage != Coverage::Ready => lang.tr("Incomplete view").into(),
        Some(_) => String::new(),
    };

    let destinations = known.map_or(&[][..], |v| v.destinations.as_slice());
    let rows = destinations
        .iter()
        .enumerate()
        .map(|(index, dest)| {
            let title = lang.destination(dest);
            let text = if destinations.len() > 1 {
                format!("{}. #{number} → {title}", index + 1)
            } else {
                format!("#{number} → {title}")
            };
            let mut lines = Vec::new();
            let channel = |name: &Option<String>| {
                name.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("?")
                    .replace(char::is_control, " ")
            };
            for link in &dest.links {
                lines.push(lang.format(
                    lang.tr("{output} → {input}   ·   Link · {state}"),
                    &[
                        ("output", channel(&link.output.channel)),
                        ("input", channel(&link.input.channel)),
                        ("state", lang.link_state(link.state).into()),
                    ],
                ));
            }

            wire::DestinationText {
                title: text,
                links: lines.join("\n"),
            }
        })
        .collect();
    (coverage, rows)
}

fn common_gain(open: &[Playback]) -> Option<f64> {
    let gain = open.first()?.gain?;
    (open.len() > 1 && open.iter().all(|p| p.gain == Some(gain))).then_some(gain)
}

fn summary(lang: Lang, open: &[Playback]) -> String {
    let count = open.len();
    let text = lang.format(
        lang.ctx_plural("open", "{count} playback", "{count} playbacks", count),
        &[("count", count.to_string())],
    );
    if let Some(gain) = common_gain(open) {
        lang.format(
            lang.tr("{playbacks} · All at {gain}"),
            &[("playbacks", text), ("gain", lang.exact_factor(Some(gain)))],
        )
    } else {
        text
    }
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
    lang: Lang,
    open: &[Playback],
    data: &Snapshot,
) -> Option<(&'static str, Option<PlaybackId>)> {
    difference(
        lang.tr("Destinations"),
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
    let position_label = lang.tr("Positions");
    let widths = difference(position_label, maps.clone().map(|(id, m)| (id, m.len())));
    let ranks = (0..maps.clone().map(|(_, m)| m.len()).max().unwrap_or(0)).filter_map(|i| {
        difference(
            position_label,
            maps.clone()
                .filter_map(|(id, m)| Some((id, measurements::known_channel(m.get(i)?)?))),
        )
    });
    let positions = widths.into_iter().chain(ranks).reduce(|a, b| {
        if a.1 == b.1 {
            a
        } else {
            (position_label, None)
        }
    });
    let fields = [
        difference(
            lang.tr("Gain"),
            open.iter().filter_map(|p| Some((p.id, p.gain?))),
        ),
        difference(
            lang.tr("Ceiling"),
            open.iter().filter_map(|p| Some((p.id, p.ceiling?))),
        ),
        difference(
            lang.tr("Mute"),
            open.iter().filter_map(|p| Some((p.id, p.mute?))),
        ),
        difference(
            lang.tr("Channels"),
            open.iter()
                .filter_map(|p| Some((p.id, p.channels.as_deref().filter(|v| !v.is_empty())?))),
        ),
        positions,
        destination_difference(lang, open, data),
    ];
    let labels = fields.into_iter().flatten();
    let Some((_, first_id)) = labels.clone().next() else {
        return String::new();
    };
    let common = first_id.filter(|id| labels.clone().all(|(_, other)| other == Some(*id)));
    let mut text = lang.tr("Differences").to_owned();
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
fn highlights(lang: Lang, open: &[Playback]) -> Vec<wire::Highlight> {
    let mut items = Vec::new();
    let zero_in_summary = common_gain(open) == Some(0.);
    for p in open {
        let mut facts: Vec<String> = Vec::new();
        if p.mute == Some(true) {
            facts.push(lang.tr("muted").into());
        }
        if !zero_in_summary && p.gain == Some(0.) {
            facts.push(lang.tr("gain 0×").into());
        }
        if p.ceiling == Some(0.) {
            facts.push(lang.tr("ceiling 0×").into());
        }
        if facts.is_empty() {
            continue;
        }
        items.push(wire::Highlight {
            id: OpeningId(p.id.0),
            facts,
        });
    }
    items
}

fn empty_text(lang: Lang, filter: Filter, query: &str, known: bool) -> &'static str {
    if !query.is_empty() {
        return lang.tr("No matching applications.");
    }
    match filter {
        _ if !known => lang.tr("Playback activity is unknown."),
        Filter::Main => lang.tr("No favorites or open playbacks."),
        Filter::All => lang.empty(),
    }
}

pub(crate) fn opening_state(lang: Lang, data: &Snapshot, opening: PlaybackId) -> &'static str {
    match &data.unattributed {
        None => lang.tr("activity unknown"),
        Some(unassigned)
            if unassigned
                .iter()
                .chain(data.apps.iter().flat_map(|a| a.open.iter().flatten()))
                .any(|now| now.id == opening) =>
        {
            lang.tr("open playback")
        }
        Some(_) => lang.tr("closed playback"),
    }
}

pub(crate) fn last_readings(lang: Lang, member: &Member, data: &Snapshot) -> String {
    let mut lines = Vec::new();
    let gain = member.last.as_ref().and_then(|p| p.gain.map(|v| (p.id, v)));
    for (template, missing, reading) in [
        (
            lang.tr("Last gain · {value} · {origin} #{number}"),
            lang.tr("Last gain · None"),
            gain,
        ),
        (
            lang.tr("Last ceiling · {value} · {origin} #{number}"),
            lang.tr("Last ceiling · None"),
            member.last_ceiling,
        ),
    ] {
        let Some((opening, value)) = reading else {
            lines.push(missing.to_owned());
            continue;
        };
        let origin = opening_state(lang, data, opening);
        lines.push(lang.format(
            template,
            &[
                ("value", lang.exact_factor(Some(value))),
                ("origin", origin.into()),
                ("number", opening.0.to_string()),
            ],
        ));
    }
    lines.join("\n")
}

fn saved_reading(lang: Lang, gain: Option<f64>, mute: Option<bool>) -> String {
    lang.format(
        lang.tr("Saved gain {gain} · {mute}"),
        &[
            ("gain", lang.exact_factor(gain)),
            ("mute", mute_state(lang, mute).into()),
        ],
    )
}

fn factor_text(lang: Lang, factor: Option<f64>) -> String {
    match factor {
        None => lang.level(None),
        Some(value) => {
            let number = lang.level(Some(value));
            if value != 1. && format!("{value:.4}") == "1.0000" {
                format!("{}1×", if value > 1. { ">" } else { "<" })
            } else {
                format!("{number}×")
            }
        }
    }
}

fn mute_state(lang: Lang, mute: Option<bool>) -> &'static str {
    match mute {
        Some(true) => lang.ctx("playback", "Muted"),
        Some(false) => lang.ctx("playback", "Unmuted"),
        None => lang.tr("Mute unknown"),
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
        lang.format(lang.tr("Links · {status}"), &[("status", text)])
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{EN, FR};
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
        assert!(differences(FR, &open, &data).is_empty());
        assert_eq!(summary(FR, &open), "4 flux ouverts · Gain commun 1×");
        assert_eq!(summary(EN, &open), "4 playbacks · All at 1×");
        assert_eq!(summary(FR, &open[..1]), "1 flux ouvert");
        assert_eq!(summary(EN, &open[..1]), "1 playback");
        open[2].gain = None;
        assert!(!summary(FR, &open).contains("Gain commun"));
        open[2].gain = Some(0.25);
        assert!(!summary(FR, &open).contains("Gain commun"));
        assert_eq!(differences(FR, &open, &data), "Différences · #3 · Gain");
        open[2].mute = Some(true);
        open.swap(0, 2);
        assert_eq!(
            differences(EN, &open, &data),
            "Differences · #3 · Gain · Mute"
        );
        open[1].ceiling = Some(0.5);
        assert_eq!(
            differences(EN, &open, &data),
            "Differences · Gain\u{a0}(#3) · Ceiling\u{a0}(#2) · Mute\u{a0}(#3)"
        );
        open[1].ceiling = Some(10.);
        open[0].gain = None;
        open[0].mute = None;
        open[0].channels = None;
        open[0].ceiling = Some(0.5);
        assert_eq!(differences(FR, &open, &data), "Différences · #3 · Plafond");
        open[0] = playback(3);
        assert!(differences(FR, &open, &data).is_empty());

        open[0].gain = Some(0.);
        open[1].gain = Some(0.);
        open[2].channels = Some(vec![0., 1.]);
        open[3].channels = Some(vec![1., 0.]);
        assert_eq!(
            differences(EN, &open, &data),
            "Differences · Gain · Channels"
        );
        assert_eq!(
            differences(FR, &open[..3], &data),
            "Différences · #1 · Gain · Canaux"
        );
        assert!(differences(EN, &open[..1], &data).is_empty());
        assert_eq!(
            json!(highlights(FR, &open)[0]),
            json!({"id":3,"facts":["gain 0×"]})
        );
        open[0].mute = None;
        open[0].ceiling = Some(0.);
        assert_eq!(
            json!(highlights(EN, &open[..1])),
            json!([{"id":3,"facts":["gain 0×","ceiling 0×"]}])
        );
        open[0].mute = Some(true);
        open[0].gain = None;
        assert_eq!(
            json!(highlights(FR, &open[..1])),
            json!([{"id":3,"facts":["en sourdine","plafond 0×"]}])
        );
    }

    #[test]
    fn highlights_retain_every_affected_opening_in_order() {
        let mut open = [playback(5), playback(2), playback(4), playback(3)];
        for p in &mut open {
            p.gain = Some(0.);
            p.mute = Some(false);
        }
        assert_eq!(summary(EN, &open), "4 playbacks · All at 0×");
        assert!(highlights(EN, &open).is_empty());
        open[3].mute = Some(true);
        open[3].ceiling = Some(0.);
        assert_eq!(
            json!(highlights(FR, &open)),
            json!([{"id":3,"facts":["en sourdine","plafond 0×"]}])
        );
        open[3].gain = None;
        open[3].mute = None;
        open[3].ceiling = None;
        assert_eq!(summary(EN, &open), "4 playbacks");
        let facts = highlights(EN, &open);
        assert_eq!(facts.len(), 3);
        for (row, p) in facts.iter().zip(&open) {
            assert_eq!(row.id, OpeningId(p.id.0));
            assert_eq!(row.facts, ["gain 0×"]);
        }
        open[0].gain = Some(0.5);
        open[0].mute = Some(true);
        open[1].gain = Some(0.00001);
        open[1].ceiling = Some(0.);
        open[2].mute = Some(true);
        open[2].ceiling = Some(0.);
        assert_eq!(
            json!(highlights(EN, &open)),
            json!([
                {"id":5,"facts":["muted"]},
                {"id":2,"facts":["ceiling 0×"]},
                {"id":4,"facts":["muted","gain 0×","ceiling 0×"]}
            ])
        );
    }

    #[test]
    fn position_order_is_independent_of_level_availability_and_encoding() {
        let mut data = Snapshot::from(&Catalog::new([]).unwrap());
        let mut open = [playback(1), playback(2), playback(3)];
        open[0].channels = None;
        for (p, map) in open.iter().zip([["FL", "FR"], ["3", "4"], ["FL", "4"]]) {
            data.positions.insert(p.id, map.map(String::from).into());
        }
        assert!(differences(FR, &open, &data).is_empty());
        data.positions.get_mut(&open[0].id).unwrap().reverse();
        assert_eq!(
            differences(FR, &open, &data),
            "Différences · #1 · Positions"
        );
        data.positions
            .insert(open[0].id, vec!["0".into(), "4".into()]);
        assert!(differences(FR, &open, &data).is_empty());
        data.positions
            .insert(open[0].id, vec!["UNK".into(), "3".into()]);
        assert_eq!(
            differences(FR, &open, &data),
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
            differences(FR, &open, &data),
            "Différences · #3 · Gain · Canaux"
        );
        let text = FR.playbacks(&open, None);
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
            assert!(differences(EN, &open, &data).is_empty());
        }
        data.connections
            .insert(open[1].id, view(2, Coverage::Ready));
        assert_eq!(differences(FR, &open, &data), "Différences · Destinations");
        data.connections
            .insert(open[1].id, view(1, Coverage::Ready));
        assert!(differences(EN, &open, &data).is_empty());
    }

    #[test]
    fn distinct_search_results_and_unknown_inventory() {
        let open = [playback(11), playback(21)];
        let result = json!(group(
            FR,
            None,
            &open,
            &Snapshot::from(&Catalog::new([]).unwrap()),
            false
        ));
        assert_eq!(result["opening_terms"], json!(["#11", "#21"]));
        assert!(
            result["differences"]
                .as_str()
                .unwrap()
                .contains("Aucune identité")
        );
        assert!(
            result["search"]
                .as_str()
                .unwrap()
                .contains("flux non attribués")
        );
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
        let count = |q: &str| {
            frame
                .apps
                .iter()
                .filter(|a| search(EN, Some(a)).contains(q))
                .count()
        };
        assert_eq!(count("radio"), 2);
        assert_eq!(count("receiver"), 2);
        assert_eq!(count("player-b"), 1);
        assert_eq!(count("player-c"), 0);
        assert!(empty_text(FR, Filter::Main, "", false).contains("inconnue"));
        assert!(empty_text(EN, Filter::Main, "", true).contains("No favorites"));
        assert!(empty_text(EN, Filter::All, "radio", true).contains("matching"));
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
            last_readings(EN, &data.apps[0].members[0], &data)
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
        let text = last_readings(FR, &data.apps[0].members[0], &data);
        assert!(text.contains("Dernier gain · 0,25× · lecture ouverte #7"));
        assert!(text.contains("Dernier plafond · 0,5× · lecture fermée #8"));
        assert_eq!(factor_text(FR, Some(10.)), "10×");
        assert_eq!(FR.exact_factor(Some(0.50001)), "0,50001×");
        assert_eq!(EN.exact_factor(None), "unknown");
        assert_eq!(
            saved_reading(FR, Some(0.99999), Some(false)),
            "Gain mémorisé 0,99999× · Sourdine désactivée"
        );
        assert_eq!(
            saved_reading(EN, Some(1.00001), None),
            "Saved gain 1.00001× · Mute unknown"
        );
        assert_eq!(
            saved_reading(EN, None, Some(true)),
            "Saved gain unknown · Muted"
        );
    }
}
