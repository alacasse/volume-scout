//! One current snapshot, never a comparison with a previous reception.
use super::{destination_difference, show, wrapping};
use crate::{
    i18n::Lang,
    model::{Snapshot, stereo, stereo_reversed},
};
use gtk4::{self as gtk, Label, prelude::*};
use std::collections::BTreeMap;
use volume_scout_core::{Playback, PlaybackId};
use volume_scout_observer::{Coverage, LinkState};

fn positions(lang: Lang, map: Option<&[String]>) -> String {
    let Some(map) = map.filter(|m| !m.is_empty()) else {
        return lang.tr("Unknown", "Inconnues").to_owned();
    };
    map.iter()
        .map(|s| {
            if s.trim().is_empty() {
                "?".to_owned()
            } else {
                s.replace(char::is_control, " ")
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn by_side(lang: Lang, values: [f64; 2], space: &str) -> String {
    format!(
        "{}{space}{} · {}{space}{}",
        lang.tr("Left", "Gauche"),
        lang.exact_level(values[0]),
        lang.tr("Right", "Droite"),
        lang.exact_level(values[1])
    )
}

pub(super) fn channel_detail(lang: Lang, p: &Playback, map: Option<&[String]>) -> String {
    let line = format!("Positions · {}", positions(lang, map));
    match stereo(p.channels.as_deref(), map).map(|(pair, _)| pair) {
        Some(pair) => format!("{}\n{line}", by_side(lang, pair, " ")),
        None => line,
    }
}

#[derive(Debug)]
struct Column {
    ids: Vec<PlaybackId>,
    cells: [String; 7],
    known: [bool; 7],
}

fn columns(lang: Lang, open: &[Playback], data: &Snapshot) -> Vec<Column> {
    let mut result: Vec<Column> = Vec::new();
    let mut groups = BTreeMap::new();
    // Give namesakes different local numbers without showing backend IDs.
    let mut dest_ids = BTreeMap::new();
    let mut names = BTreeMap::new();
    let display_name = |name: &Option<String>| {
        name.as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(lang.tr("Unnamed", "Sans nom"))
            .replace(char::is_control, " ")
    };
    for p in open {
        if let Some(view) = data.connections.get(&p.id) {
            for dest in &view.destinations {
                let next = dest_ids.len() + 1;
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    dest_ids.entry(dest.node.id)
                {
                    slot.insert(next);
                    *names.entry(display_name(&dest.node.name)).or_insert(0) += 1;
                }
            }
        }
    }
    for p in open {
        let map = data.positions.get(&p.id).map(Vec::as_slice);
        let pair = stereo(p.channels.as_deref(), map);
        let channels = p.channels.as_deref().filter(|v| !v.is_empty()).map_or_else(
            || lang.tr("Unknown", "Inconnus").to_owned(),
            |v| {
                v.iter()
                    .map(|&x| lang.exact_level(x))
                    .collect::<Vec<_>>()
                    .join(" · ")
            },
        );
        let view = data.connections.get(&p.id);
        let mut path = lang.connections(view);
        if let Some(view) = view
            && view.coverage != Coverage::Lost
            && view.destinations.iter().any(|d| {
                names
                    .get(&display_name(&d.node.name))
                    .is_some_and(|n| *n > 1)
            })
        {
            let numbers = view
                .destinations
                .iter()
                .map(|d| dest_ids[&d.node.id].to_string())
                .collect::<Vec<_>>()
                .join(", ");
            path.push_str(&format!(" [{numbers}]"));
        }
        let cells = [
            lang.exact_factor(p.gain),
            lang.exact_factor(p.ceiling),
            match p.mute {
                Some(true) => lang.tr("On", "Activée"),
                Some(false) => lang.tr("Off", "Désactivée"),
                None => lang.tr("Unknown", "Inconnue"),
            }
            .to_owned(),
            pair.map_or_else(
                || lang.tr("Unavailable", "Indisponible").to_owned(),
                |(v, _)| by_side(lang, v, lang.tr(" ", "\u{a0}")),
            ),
            channels,
            match map.and_then(stereo_reversed) {
                Some(true) => lang.tr("Right · Left", "Droite · Gauche").into(),
                Some(false) => lang.tr("Left · Right", "Gauche · Droite").into(),
                None => positions(lang, map),
            },
            path,
        ];
        // Only collapse complete, exact readings. A shared gap, partial
        // graph or ambiguous map never establishes agreement.
        if p.gain.is_some()
            && p.ceiling.is_some()
            && p.mute.is_some()
            && pair.is_some()
            && let Some(view) = view.filter(|v| v.coverage == Coverage::Ready)
            && view.destinations.iter().all(|d| {
                !d.links.is_empty() && d.links.iter().all(|l| l.state == LinkState::Active)
            })
        {
            let nodes = view
                .destinations
                .iter()
                .map(|d| d.node.id)
                .collect::<Vec<_>>();
            let index = *groups.entry((cells.clone(), nodes)).or_insert(result.len());
            if let Some(group) = result.get_mut(index) {
                group.ids.push(p.id);
                continue;
            }
        }
        result.push(Column {
            ids: vec![p.id],
            cells,
            known: [
                p.gain.is_some(),
                p.ceiling.is_some(),
                p.mute.is_some(),
                pair.is_some(),
                p.channels.as_ref().is_some_and(|v| !v.is_empty()),
                map.is_some_and(|m| !m.is_empty()),
                view.is_some_and(|v| v.coverage == Coverage::Ready),
            ],
        });
    }
    result
}

fn highlighted(groups: &[Column], open: &[Playback], data: &Snapshot) -> [bool; 7] {
    std::array::from_fn(|i| {
        // Link states are useful context, but cannot identify a destination.
        if i == 6 {
            return destination_difference(open, data).is_some();
        }
        let mut values = groups.iter().filter(|c| c.known[i]).map(|c| &c.cells[i]);
        values
            .next()
            .is_some_and(|first| values.any(|v| v != first))
    })
}

pub(super) struct Comparison {
    pub root: gtk::Grid,
    rows: Vec<[Label; 3]>,
}

impl Comparison {
    pub fn new() -> Self {
        let root = gtk::Grid::builder()
            .column_homogeneous(true)
            .column_spacing(8)
            .row_spacing(6)
            .margin_top(8)
            .margin_bottom(8)
            .build();
        Self {
            root,
            rows: Vec::new(),
        }
    }

    pub fn update(&mut self, lang: Lang, open: &[Playback], data: &Snapshot) {
        let fields = [
            "Gain",
            lang.tr("Ceiling", "Plafond"),
            lang.tr("Mute", "Sourdine"),
            lang.tr("By side", "Par côté"),
            lang.tr("Received levels", "Niveaux reçus"),
            "Positions",
            "Destinations",
        ];
        let groups = columns(lang, open, data);
        let different = highlighted(&groups, open, data);
        // Two value columns fit a narrow window. Repeat headings when there
        // are more distinct readings, keeping every opening accessible.
        let height = fields.len() + 1;
        let count = groups.len().div_ceil(2) * height;
        while self.rows.len() > count {
            for label in self.rows.pop().unwrap() {
                self.root.remove(&label);
            }
        }
        while self.rows.len() < count {
            let y = self.rows.len();
            self.rows.push(std::array::from_fn(|x| {
                let cell = wrapping();
                cell.set_xalign(if x == 0 { 0. } else { 1. });
                cell.set_hexpand(true);
                cell.set_selectable(x != 0);
                cell.set_max_width_chars(20);
                if y.is_multiple_of(height) {
                    cell.add_css_class("caption-heading");
                    cell.set_margin_top(6);
                } else {
                    cell.add_css_class("caption");
                }
                self.root.attach(&cell, x as i32, y as i32, 1, 1);
                cell
            }));
        }
        for (pair, rows) in groups.chunks(2).zip(self.rows.chunks(height)) {
            show(&rows[0][0], lang.tr("Setting", "Réglage"));
            for (row, field) in rows[1..].iter().zip(fields) {
                show(&row[0], field);
            }
            for x in 1..=2 {
                let group = pair.get(x - 1);
                let heading = group.map_or_else(String::new, |col| {
                    let ids = col
                        .ids
                        .iter()
                        .map(|id| format!("#{}", id.0))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let noun = if col.ids.len() == 1 {
                        lang.tr("Playback", "Flux")
                    } else {
                        lang.tr("Playbacks", "Flux")
                    };
                    format!("{noun} {ids}")
                });
                let changed = rows[0][x].text() != heading;
                show(&rows[0][x], &heading);
                for (i, row) in rows[1..].iter().enumerate() {
                    let value = group.map_or("", |col| col.cells[i].as_str());
                    if different[i] && group.is_some_and(|c| c.known[i]) {
                        row[x].add_css_class("accent");
                        row[x].add_css_class("heading");
                    } else {
                        row[x].remove_css_class("accent");
                        row[x].remove_css_class("heading");
                    }
                    if changed || row[x].text() != value {
                        let label = format!("{heading} · {} · {value}", fields[i]);
                        row[x].update_property(&[gtk::accessible::Property::Label(&label)]);
                    }
                    show(&row[x], value);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{summary, tests::playback};
    use super::*;
    use volume_scout_core::Catalog;
    use volume_scout_observer::Connections;

    fn example() -> (Snapshot, Vec<Playback>) {
        let mut frame = Snapshot::from(&Catalog::new([]).unwrap());
        let open: Vec<_> = (1..=4).map(playback).collect();
        for p in &open {
            frame.positions.insert(p.id, vec!["3".into(), "4".into()]);
            frame.connections.insert(
                p.id,
                Connections {
                    coverage: Coverage::Ready,
                    destinations: Vec::new(),
                },
            );
        }
        (frame, open)
    }

    #[test]
    fn link_state_alone_never_highlights_a_destination_change() {
        let mut data = crate::demo::Demo::new(Lang::En).take().unwrap().snapshot;
        let app = data.apps.iter().find(|a| a.label == "Chromium").unwrap();
        let open = app.open.as_deref().unwrap();
        let dest = &mut data.connections.get_mut(&open[1].id).unwrap().destinations[0];
        for link in &mut dest.links {
            link.state = LinkState::Unknown;
        }
        let groups = columns(Lang::En, open, &data);
        assert_ne!(groups[0].cells[6], groups[1].cells[6]);
        assert!(!highlighted(&groups, open, &data)[6]);
    }

    #[test]
    fn identical_destination_labels_get_distinct_references() {
        use volume_scout_observer::{Destination, Epoch, GraphId, Node, NodeKind, Serial};
        let (mut data, open) = example();
        for (p, name) in open
            .iter()
            .zip([Some(" Main "), Some("Main"), None, Some(" ")])
        {
            data.connections
                .get_mut(&p.id)
                .unwrap()
                .destinations
                .push(Destination {
                    node: Node {
                        id: GraphId {
                            epoch: Epoch(1),
                            serial: Serial(p.id.0),
                            generation: 1,
                        },
                        stream: None,
                        kind: NodeKind::Sink,
                        name: name.map(str::to_owned),
                    },
                    links: vec![],
                });
        }
        let groups = columns(Lang::En, &open, &data);
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[0].cells[6], "Logical output · Main [1]");
        assert_eq!(groups[1].cells[6], "Logical output · Main [2]");
        assert_eq!(groups[2].cells[6], "Logical output · Unnamed [3]");
        assert_eq!(groups[3].cells[6], "Logical output · Unnamed [4]");
        assert!(highlighted(&groups, &open, &data)[6]);
    }

    #[test]
    fn only_complete_identical_playbacks_share_a_column() {
        let (mut data, mut open) = example();
        assert_eq!(columns(Lang::En, &open, &data).len(), 1);
        let p = &mut open[2];
        p.mute = Some(true);
        p.ceiling = Some(0.);
        p.channels = Some(vec![1., 0.]);
        let groups = columns(Lang::Fr, &open, &data);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].ids, [PlaybackId(1), PlaybackId(2), PlaybackId(4)]);
        assert_eq!(groups[1].ids, [PlaybackId(3)]);
        assert_eq!(
            groups[1].cells,
            [
                "1×",
                "0×",
                "Activée",
                "Gauche\u{a0}1 · Droite\u{a0}0",
                "1 · 0",
                "Gauche · Droite",
                "Aucune liaison visible"
            ]
        );
        assert!(summary(Lang::Fr, &open).contains("Gain commun 1×"));
        open[0].gain = None;
        open[1].gain = None;
        assert!(!summary(Lang::Fr, &open).contains("Gain commun"));
        let groups = columns(Lang::En, &open, &data);
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[0].cells[0], "unknown");
        open[0].gain = Some(1.);
        open[1].gain = Some(1.);
        data.positions.remove(&open[0].id);
        data.connections.get_mut(&open[1].id).unwrap().coverage = Coverage::Partial;
        assert_eq!(columns(Lang::En, &open, &data).len(), 4);
    }

    #[test]
    fn reversed_maps_keep_ordered_values_and_missing_maps_keep_only_ranks() {
        let (mut data, mut open) = example();
        open[0].channels = None;
        let groups = columns(Lang::En, &open, &data);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].cells[3], "Unavailable");
        assert_eq!(groups[0].cells[5], "Left · Right");
        assert_eq!(groups[0].cells[5], groups[1].cells[5]);
        open[0] = playback(1);
        open[2].channels = Some(vec![0.5, 0.]);
        for (map, expected) in [
            (["FR", "FL"], "Left 0 · Right 0.5"),
            (["3", "4"], "Left 0.5 · Right 0"),
            (["FL", "3"], "Unavailable"),
        ] {
            data.positions
                .insert(open[2].id, map.map(String::from).into());
            let groups = columns(Lang::En, &open, &data);
            assert_eq!(groups[1].cells[3], expected);
            assert_eq!(groups[1].cells[4], "0.5 · 0");
        }
        data.positions.clear();
        let groups = columns(Lang::Fr, &open, &data);
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[2].cells[3], "Indisponible");
        assert_eq!(groups[2].cells[4], "0,5 · 0");
        assert_eq!(groups[2].cells[5], "Inconnues");
        assert!(!channel_detail(Lang::Fr, &open[2], None).contains("Gauche"));
    }
}
