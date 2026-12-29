//! Exact, current settings for one application's comparison. Names, source
//! port IDs and playback IDs cannot establish that two configurations differ.
use crate::{
    i18n::Lang,
    model::{Snapshot, stereo, stereo_reversed},
};
use std::{cmp::Ordering, collections::BTreeMap};
use volume_scout_core::{Playback, PlaybackId};
use volume_scout_observer::{Connections, Coverage, GraphId, LinkState};

pub(super) const FIELDS: usize = 8;

pub(super) fn titles(lang: Lang) -> [&'static str; FIELDS] {
    [
        "Gain",
        lang.tr("Ceiling", "Plafond"),
        lang.tr("Mute", "Sourdine"),
        lang.tr("Left", "Gauche"),
        lang.tr("Right", "Droite"),
        lang.tr("Received levels", "Niveaux reçus"),
        "Positions",
        "Destinations",
    ]
}

// The graph uses SPA labels, Props uses their numeric IDs. An unspecified
// channel carries no evidence for either equality or disagreement.
pub(super) fn known_channel(label: &str) -> Option<&str> {
    match label.trim() {
        "" | "UNK" | "0" => None,
        "3" => Some("FL"),
        "4" => Some("FR"),
        name => Some(name),
    }
}

fn positions(lang: Lang, map: Option<&[String]>) -> String {
    match map {
        Some(m) if !m.is_empty() => m
            .iter()
            .map(|s| {
                if s.trim().is_empty() {
                    "?".to_owned()
                } else {
                    s.replace(char::is_control, " ")
                }
            })
            .collect::<Vec<_>>()
            .join(" · "),
        _ => lang.tr("Unknown", "Inconnues").into(),
    }
}

pub(super) fn channel_detail(lang: Lang, p: &Playback, map: Option<&[String]>) -> String {
    let line = format!("Positions · {}", positions(lang, map));
    match stereo(p.channels.as_deref(), map) {
        Some(([l, r], _)) => format!(
            "{} {} · {} {}\n{line}",
            lang.tr("Left", "Gauche"),
            lang.exact_level(l),
            lang.tr("Right", "Droite"),
            lang.exact_level(r)
        ),
        None => line,
    }
}

// Compare the input incarnation, channel mapping, multiplicity and actual
// states. The two playbacks necessarily have different output port IDs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Wire {
    node: GraphId,
    input: GraphId,
    from: Option<String>,
    to: Option<String>,
    state: Option<u8>,
}

#[derive(Debug, PartialEq, PartialOrd)]
enum Value {
    Number(f64),
    Mute(bool),
    Channels(Vec<f64>),
    Positions(Vec<String>),
    Route(Vec<GraphId>, Vec<Wire>),
}

impl Value {
    fn complete(&self) -> bool {
        match self {
            Self::Positions(m) => stereo_reversed(m).is_some(),
            Self::Route(nodes, links) => {
                nodes.iter().all(|n| links.iter().any(|l| l.node == *n))
                    && links
                        .iter()
                        .all(|l| l.from.is_some() && l.to.is_some() && l.state.is_some())
            }
            _ => true,
        }
    }

    fn differs(&self, other: &Self) -> bool {
        if let (Self::Positions(a), Self::Positions(b)) = (self, other) {
            return a.len() != b.len()
                || a.iter()
                    .zip(b)
                    .any(|(l, r)| !l.is_empty() && !r.is_empty() && l != r);
        }
        if let (Self::Route(a, x), Self::Route(b, y)) = (self, other) {
            if a != b || x.len() != y.len() {
                return true;
            }
            // Compare independently observed facts even if a different
            // component of the path is unknown. Never pair unrelated wires.
            if x.iter()
                .zip(y)
                .any(|(l, r)| (l.node, l.input) != (r.node, r.input))
            {
                return true;
            }
            if !self.complete() || !other.complete() {
                return x.iter().zip(y).enumerate().any(|(i, (l, r))| {
                    let unique = (i == 0 || x[i - 1].input != l.input)
                        && x.get(i + 1).is_none_or(|next| next.input != l.input);
                    unique
                        && (known_difference(&l.from, &r.from)
                            || known_difference(&l.to, &r.to)
                            || known_difference(&l.state, &r.state))
                });
            }
        }
        self != other
    }
}

fn known_difference<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
    matches!((a,b), (Some(x), Some(y)) if x != y)
}

fn route(view: &Connections) -> Option<Value> {
    if view.coverage != Coverage::Ready {
        return None;
    }
    let mut nodes = vec![];
    let mut wires = vec![];
    let channel = |s: &Option<String>| s.as_deref().and_then(known_channel).map(str::to_owned);
    for dest in &view.destinations {
        nodes.push(dest.node.id);
        for link in &dest.links {
            wires.push(Wire {
                node: dest.node.id,
                input: link.input.id,
                from: channel(&link.output.channel),
                to: channel(&link.input.channel),
                state: (link.state != LinkState::Unknown).then_some(link.state as u8),
            });
        }
    }
    nodes.sort_unstable();
    wires.sort_unstable();
    Some(Value::Route(nodes, wires))
}

#[derive(Debug)]
pub(super) struct Measurement {
    pub id: PlaybackId,
    pub cells: [String; FIELDS],
    pub link_count: Option<usize>,
    values: [Option<Value>; FIELDS],
}

impl Measurement {
    pub fn known(&self, i: usize) -> bool {
        self.values[i].as_ref().is_some_and(Value::complete)
    }

    fn complete(&self) -> bool {
        (0..FIELDS).all(|i| self.known(i))
    }

    fn identical(&self, other: &Self) -> bool {
        self.complete() && self.values == other.values
    }

    pub fn changes(&self, reference: Option<&Self>) -> [bool; FIELDS] {
        std::array::from_fn(|i| {
            self.values[i]
                .as_ref()
                .zip(reference.and_then(|r| r.values[i].as_ref()))
                .is_some_and(|(a, b)| a.differs(b))
        })
    }

    fn compare(&self, other: &Self, sort: usize, reverse: bool) -> Ordering {
        let order = if sort == 0 {
            self.id.cmp(&other.id)
        } else {
            let i = sort - 1;
            let known = other.known(i).cmp(&self.known(i));
            if known != Ordering::Equal {
                return known;
            }
            if !self.known(i) {
                return self.id.cmp(&other.id);
            }
            if i == FIELDS - 1 {
                self.cells[i].cmp(&other.cells[i])
            } else {
                self.values[i]
                    .partial_cmp(&other.values[i])
                    .unwrap_or(Ordering::Equal)
            }
        };
        (if reverse { order.reverse() } else { order }).then(self.id.cmp(&other.id))
    }
}

pub(super) fn readings(lang: Lang, open: &[Playback], data: &Snapshot) -> Vec<Measurement> {
    let mut ids = BTreeMap::new();
    let mut names = BTreeMap::new();
    let name = |s: &Option<String>| {
        s.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(lang.tr("Unnamed", "Sans nom"))
            .replace(char::is_control, " ")
    };
    for p in open {
        if let Some(view) = data.connections.get(&p.id) {
            for dest in &view.destinations {
                let next = ids.len() + 1;
                if let std::collections::btree_map::Entry::Vacant(e) = ids.entry(dest.node.id) {
                    e.insert(next);
                    *names.entry(name(&dest.node.name)).or_insert(0) += 1;
                }
            }
        }
    }
    open.iter()
        .map(|p| {
            let map = data
                .positions
                .get(&p.id)
                .map(Vec::as_slice)
                .filter(|v| !v.is_empty());
            let levels = p.channels.as_deref().filter(|v| !v.is_empty());
            let pair = stereo(levels, map);
            let side = |i: usize| pair.map(|(v, _)| v[i]);
            let level = |i| {
                side(i)
                    .map(|v| lang.exact_level(v))
                    .unwrap_or_else(|| lang.tr("Unknown", "Inconnu").into())
            };
            let view = data.connections.get(&p.id);
            let mut path = super::connection_summary(lang, view);
            if let Some(view) = view
                && view.coverage != Coverage::Lost
                && view
                    .destinations
                    .iter()
                    .any(|d| names.get(&name(&d.node.name)).is_some_and(|n| *n > 1))
            {
                let numbers = view
                    .destinations
                    .iter()
                    .map(|d| ids[&d.node.id].to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                path.push_str(&format!(" [{numbers}]"));
            }
            Measurement {
                id: p.id,
                cells: [
                    lang.exact_factor(p.gain),
                    lang.exact_factor(p.ceiling),
                    match p.mute {
                        Some(true) => lang.tr("On", "Activée"),
                        Some(false) => lang.tr("Off", "Désactivée"),
                        None => lang.tr("Unknown", "Inconnue"),
                    }
                    .into(),
                    level(0),
                    level(1),
                    levels
                        .map(|v| {
                            v.iter()
                                .map(|&x| lang.exact_level(x))
                                .collect::<Vec<_>>()
                                .join(" · ")
                        })
                        .unwrap_or_else(|| lang.tr("Unknown", "Inconnus").into()),
                    match map.and_then(stereo_reversed) {
                        Some(true) => lang.tr("Right · Left", "Droite · Gauche").into(),
                        Some(false) => lang.tr("Left · Right", "Gauche · Droite").into(),
                        None => positions(lang, map),
                    },
                    path,
                ],
                link_count: view
                    .filter(|v| v.coverage == Coverage::Ready)
                    .map(|v| v.destinations.iter().map(|d| d.links.len()).sum()),
                values: [
                    p.gain.map(Value::Number),
                    p.ceiling.map(Value::Number),
                    p.mute.map(Value::Mute),
                    side(0).map(Value::Number),
                    side(1).map(Value::Number),
                    levels.map(|v| Value::Channels(v.to_vec())),
                    map.map(|m| {
                        Value::Positions(
                            m.iter()
                                .map(|s| known_channel(s).unwrap_or_default().to_owned())
                                .collect(),
                        )
                    }),
                    view.and_then(route),
                ],
            }
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Options {
    pub pin: Option<PlaybackId>,
    pub group: bool,
    pub isolate: bool,
    pub sort: usize,
    pub reverse: bool,
}

#[derive(Default)]
pub(super) struct Layout {
    pub groups: Vec<Vec<PlaybackId>>,
    pub changed: usize,
    pub same: usize,
    pub incomplete: usize,
}

pub(super) fn layout(rows: &[Measurement], opts: &Options) -> Layout {
    let reference = rows.iter().find(|r| Some(r.id) == opts.pin);
    let mut visible = vec![];
    let mut result = Layout::default();
    for row in rows {
        if let Some(r) = reference {
            if r.id == row.id {
                continue;
            }
            if row.identical(r) {
                result.same += 1;
                if opts.isolate {
                    continue;
                }
            } else if row.changes(Some(r)).contains(&true) {
                result.changed += 1;
            } else {
                result.incomplete += 1;
            }
        }
        visible.push(row);
    }
    visible.sort_by(|a, b| a.compare(b, opts.sort, opts.reverse));
    let mut leaders: Vec<&Measurement> = vec![];
    for row in visible {
        if opts.group
            && row.complete()
            && let Some(index) = leaders.iter().position(|first| row.identical(first))
        {
            result.groups[index].push(row.id);
        } else {
            leaders.push(row);
            result.groups.push(vec![row.id]);
        }
    }
    if let Some(r) = reference {
        result.groups.insert(0, vec![r.id]);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::tests::playback;
    use super::*;
    use Lang::{En, Fr};
    use volume_scout_core::Catalog;

    fn example() -> (Snapshot, Vec<Playback>) {
        let mut data = Snapshot::from(&Catalog::new([]).unwrap());
        let open: Vec<_> = (1..=6).map(playback).collect();
        for p in &open {
            data.positions.insert(p.id, vec!["3".into(), "4".into()]);
            data.connections.insert(
                p.id,
                Connections {
                    coverage: Coverage::Ready,
                    destinations: vec![],
                },
            );
        }
        (data, open)
    }

    fn ids(layout: &Layout) -> Vec<Vec<u64>> {
        layout
            .groups
            .iter()
            .map(|g| g.iter().map(|id| id.0).collect())
            .collect()
    }

    #[test]
    fn only_complete_equal_settings_group_and_isolate() {
        let (mut data, mut open) = example();
        let opts = Options {
            pin: Some(PlaybackId(3)),
            group: true,
            ..Default::default()
        };
        data.positions
            .insert(PlaybackId(2), vec!["FL".into(), "FR".into()]);
        let rows = readings(Fr, &open, &data);
        assert_eq!(ids(&layout(&rows, &opts)), [vec![3], vec![1, 2, 4, 5, 6]]);
        open[3].gain = None;
        open[4].gain = None;
        open[5].ceiling = Some(0.);
        open[5].mute = Some(true);
        let rows = readings(Fr, &open, &data);
        assert_eq!(
            rows[5].cells,
            [
                "1×",
                "0×",
                "Activée",
                "1",
                "1",
                "1 · 1",
                "Gauche · Droite",
                "Aucune liaison visible"
            ]
        );
        let grouped = layout(&rows, &opts);
        assert_eq!(
            ids(&grouped),
            [vec![3], vec![1, 2], vec![4], vec![5], vec![6]]
        );
        assert_eq!(
            (grouped.changed, grouped.incomplete, grouped.same),
            (1, 2, 2)
        );
        let isolated = layout(
            &rows,
            &Options {
                isolate: true,
                ..opts
            },
        );
        assert_eq!(ids(&isolated), [vec![3], vec![4], vec![5], vec![6]]);
        let missing = layout(
            &rows,
            &Options {
                pin: Some(PlaybackId(4)),
                isolate: true,
                ..Default::default()
            },
        );
        assert_eq!(missing.same, 0);
        assert_eq!(missing.changed, 1);
        assert_eq!(missing.incomplete, 4);
    }

    #[test]
    fn sorting_keeps_the_reference_ties_and_unknowns_stable() {
        let (data, mut open) = example();
        for (p, gain) in
            open.iter_mut()
                .zip([None, Some(1.), Some(0.), Some(1.), Some(1.00001), None])
        {
            p.gain = gain;
        }
        open.reverse();
        let rows = readings(En, &open, &data);
        let mut opts = Options {
            pin: Some(PlaybackId(6)),
            sort: 1,
            ..Default::default()
        };
        assert_eq!(ids(&layout(&rows, &opts)).concat(), [6, 3, 2, 4, 5, 1]);
        opts.reverse = true;
        assert_eq!(ids(&layout(&rows, &opts)).concat(), [6, 5, 2, 4, 3, 1]);
        opts.sort = 0;
        assert_eq!(ids(&layout(&rows, &opts)).concat(), [6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn a_missing_reference_never_hides_or_replaces_an_opening() {
        let (data, open) = example();
        let rows = readings(En, &open, &data);
        let opts = Options {
            pin: Some(PlaybackId(2)),
            isolate: true,
            ..Default::default()
        };
        assert_eq!(ids(&layout(&rows, &opts)), [vec![2]]);
        let result = layout(&rows[2..], &opts);
        assert_eq!(ids(&result).concat(), [3, 4, 5, 6]);
        assert_eq!((result.same, result.changed, result.incomplete), (0, 0, 0));
    }

    #[test]
    fn reversed_maps_keep_ordered_values_and_missing_maps_keep_only_ranks() {
        let (mut data, mut open) = example();
        open[0].channels = None;
        open[1].channels = Some(vec![0., 0.5]);
        open[2].channels = Some(vec![0.5, 0.]);
        data.positions
            .insert(open[2].id, vec!["FR".into(), "FL".into()]);
        data.positions.remove(&open[3].id);
        data.positions
            .insert(open[4].id, vec!["3".into(), "FL".into()]);
        let rows = readings(En, &open, &data);
        assert_eq!(rows[0].cells[6], "Left · Right");
        assert_eq!(rows[0].cells[3], "Unknown");
        assert_eq!(rows[2].cells[3..7], ["0", "0.5", "0.5 · 0", "Right · Left"]);
        assert_eq!(
            rows[2].changes(Some(&rows[1])),
            [false, false, false, false, false, true, true, false]
        );
        assert_eq!(
            rows[3].cells[3..7],
            ["Unknown", "Unknown", "1 · 1", "Unknown"]
        );
        assert!(!rows[4].complete());
        for unknown in ["0", "UNK", ""] {
            data.positions
                .insert(open[3].id, vec![unknown.into(), "4".into()]);
            let rows = readings(En, &open, &data);
            assert!(!rows[3].changes(Some(&rows[5])).contains(&true));
            assert!(!rows[3].identical(&rows[5]));
            assert!(rows[3].changes(Some(&rows[2]))[6]);
        }
        assert!(!channel_detail(Fr, &open[2], None).contains("Gauche"));
        assert!(
            channel_detail(Fr, &open[2], Some(&data.positions[&open[2].id]))
                .contains("Gauche 0 · Droite 0,5")
        );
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
        let rows = readings(En, &open, &data);
        assert_eq!(rows[0].cells[7], "Logical output · Main [1]");
        assert_eq!(rows[1].cells[7], "Logical output · Main [2]");
        assert_eq!(rows[2].cells[7], "Logical output · Unnamed [3]");
        assert_eq!(rows[3].cells[7], "Logical output · Unnamed [4]");
        assert!(rows[1].changes(Some(&rows[0]))[7]);
    }

    #[test]
    fn links_compare_channels_ports_and_states_without_using_source_ids() {
        let mut data = crate::demo::Demo::new(En).take().unwrap().snapshot;
        let app = data.apps.iter().find(|a| a.label == "Chromium").unwrap();
        let open = app.open.as_deref().unwrap();
        let mut a = data.connections.remove(&open[0].id).unwrap();
        let mut b = data.connections.remove(&open[1].id).unwrap();
        a.destinations[0].links.reverse();
        let original = route(&a).unwrap();
        assert!(original.complete());
        assert_eq!(Some(&original), route(&b).as_ref());
        b.destinations[0].links[0].state = LinkState::Unknown;
        assert!(!route(&b).unwrap().complete());
        assert!(!original.differs(&route(&b).unwrap()));
        b.destinations[0].links[0].state = LinkState::Paused;
        assert!(original.differs(&route(&b).unwrap()));
        assert!(super::super::connection_summary(En, Some(&b)).starts_with("Links · Mixed states"));
        for link in &mut b.destinations[0].links {
            link.state = LinkState::Paused;
        }
        assert!(
            super::super::connection_summary(Lang::Fr, Some(&b)).starts_with("Liaisons · En pause")
        );
        b.coverage = Coverage::Lost;
        assert_eq!(
            super::super::connection_summary(En, Some(&b)),
            "Links unknown"
        );
        b.coverage = Coverage::Ready;
        for link in &mut b.destinations[0].links {
            link.state = LinkState::Active;
        }
        assert_eq!(Some(&original), route(&b).as_ref());
        b.destinations[0].links[0].output.channel = Some("MONO".into());
        assert!(original.differs(&route(&b).unwrap()));
        for channel in [Some("UNK".into()), Some("0".into()), None] {
            b.destinations[0].links[0].output.channel = channel;
            let partial = route(&b).unwrap();
            assert!(!partial.complete());
            assert!(!original.differs(&partial));
        }
        b.destinations[0].links[0].input.id.generation += 1;
        assert!(original.differs(&route(&b).unwrap()));
        for coverage in [Coverage::Partial, Coverage::Lost, Coverage::Discovering] {
            b.coverage = coverage;
            assert!(route(&b).is_none());
        }
    }
}
