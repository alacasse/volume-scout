//! Window-local observations in reception order. Never compare snapshots:
//! an opening can change several times and close between two GTK frames.
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, SystemTime},
};
use volume_scout_core::{
    Activity, Application, ApplicationId, Catalog, IdentityId, Playback, PlaybackId,
};
use volume_scout_native::Change;
use volume_scout_observer::{Connections, Coverage, GraphId, StreamId};

const LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub received: u64,
    pub at: SystemTime,
    pub opening: PlaybackId,
    pub app: Option<ApplicationId>,
    pub label: Arc<str>,
    /// Independent (previous, current) pairs for changes in this reception.
    pub gain: Option<(f64, f64)>,
    pub ceiling: Option<(f64, f64)>,
    pub path: Option<(Connections, Connections)>,
    pub mute: Option<bool>,
}

#[derive(Default)]
struct Baseline {
    // A stream address can be reused. Never redact an earlier incarnation.
    since: u64,
    member: Option<IdentityId>,
    gain: Option<f64>,
    ceiling: Option<f64>,
    path: Option<Connections>,
}

// Count parallel links separately. Keep the endpoint incarnations, ignoring
// display names, channel labels, enumeration order and negotiation state.
fn topology(value: &Connections) -> Vec<(GraphId, GraphId, GraphId, GraphId)> {
    let mut links: Vec<_> = value
        .destinations
        .iter()
        .flat_map(|d| &d.links)
        .map(|c| (c.output.node, c.output.id, c.input.node, c.input.id))
        .collect();
    links.sort_unstable();
    links
}

fn difference(previous: Option<f64>, current: Option<f64>) -> Option<(f64, f64)> {
    previous.zip(current).filter(|(a, b)| a != b)
}

// Iterate newest first. A simultaneous change can outlive one of its two
// retention windows. Expire only that field, preserving the reception ID.
#[derive(Default)]
struct Retention {
    gains: usize,
    ceilings: usize,
    paths: usize,
}

impl Retention {
    fn keep(&mut self, entry: &mut Entry) -> bool {
        if entry.gain.is_some() {
            self.gains += 1;
            if self.gains > LIMIT {
                entry.gain = None;
            }
        }
        if entry.ceiling.is_some() {
            self.ceilings += 1;
            if self.ceilings > LIMIT {
                entry.ceiling = None;
            }
        }
        if entry.path.is_some() {
            self.paths += 1;
            if self.paths > LIMIT {
                entry.path = None;
            }
        }
        entry.gain.is_some() || entry.ceiling.is_some() || entry.path.is_some()
    }
}

#[derive(Default)]
pub(crate) struct Recent {
    previous: BTreeMap<PlaybackId, Baseline>,
    changes: VecDeque<Entry>,
}

impl Recent {
    pub fn entries(&self) -> Vec<Entry> {
        self.entries_with_seed(&[])
    }

    /// The optional demo seed predates every interactive reception.
    pub fn entries_with_seed(&self, seed: &[Entry]) -> Vec<Entry> {
        let mut entries: Vec<_> = self.changes.iter().chain(seed).cloned().collect();
        if !seed.is_empty() {
            let mut retention = Retention::default();
            entries.retain_mut(|entry| retention.keep(entry));
        }
        entries
    }

    pub fn disconnect(&mut self) {
        self.previous.clear();
    }

    fn clear_readings(&mut self, id: PlaybackId) {
        if let Some(baseline) = self.previous.get_mut(&id) {
            *baseline = Baseline {
                since: baseline.since,
                ..Baseline::default()
            };
        }
    }

    /// A late technical identification also hides the opening as a destination.
    /// Discard affected comparisons, never reinterpret a hidden link as absent.
    pub fn withdraw(&mut self, id: PlaybackId, stream: Option<StreamId>) {
        let Some(stream) = stream else {
            self.previous.remove(&id);
            self.changes.retain(|entry| entry.opening != id);
            return;
        };
        self.clear_readings(id);
        let since = self.previous.get(&id).map_or(0, |b| b.since);
        let mentions = |view: &Connections| {
            view.destinations
                .iter()
                .any(|d| d.node.stream == Some(stream))
        };
        for baseline in self.previous.values_mut() {
            if baseline.path.as_ref().is_some_and(mentions) {
                baseline.path = None;
            }
        }
        self.changes.retain(|entry| {
            entry.opening != id
                && (entry.received < since
                    || !entry
                        .path
                        .as_ref()
                        .is_some_and(|(a, b)| mentions(a) || mentions(b)))
        });
    }

    #[cfg(test)]
    pub fn observe(&mut self, change: &Change, catalog: &Catalog, received: u64) {
        self.observe_with_connections(change, catalog, received, |_| None);
    }

    pub fn observe_with_connections(
        &mut self,
        change: &Change,
        catalog: &Catalog,
        received: u64,
        get: impl Fn(PlaybackId) -> Option<Connections>,
    ) {
        let target = match change {
            // One graph reception can affect multiple openings.
            Change::Graph => None,
            Change::Ready => {
                self.disconnect();
                None // Seed from the first complete inventory, without inventing a change.
            }
            Change::Props(_, id) | Change::Identified(_, id) => Some(*id),
            Change::Added(_, id) => {
                self.previous.insert(
                    *id,
                    Baseline {
                        since: received,
                        ..Baseline::default()
                    },
                );
                return;
            }
            Change::Removed(_, id) => {
                self.previous.remove(id);
                // Closing a playback can also retire another opening's destination.
                None
            }
            Change::Gap | Change::Lost => return self.disconnect(),
            Change::State(..) | Change::Profiles { .. } => return,
        };
        // Only product-attributed playbacks in a complete inventory qualify.
        // Neither raw stream evidence nor profile keys are display labels.
        for app in catalog.applications() {
            if let Activity::Active(open) = app.activity {
                for playback in open {
                    if target.is_none_or(|id| playback.id == id) {
                        self.sample(playback, app, change, received, &get);
                        if target.is_some() {
                            return;
                        }
                    }
                }
            }
        }
        if let Some(id) = target {
            self.clear_readings(id);
        }
    }

    fn sample(
        &mut self,
        playback: &Playback,
        app: Application<'_>,
        change: &Change,
        received: u64,
        get: &impl Fn(PlaybackId) -> Option<Connections>,
    ) {
        let id = playback.id;
        let Some(member) = playback.identity else {
            self.clear_readings(id);
            return;
        };
        let previous = self.previous.entry(id).or_default();
        if previous.member != Some(member) {
            *previous = Baseline {
                member: Some(member),
                since: previous.since,
                ..Baseline::default()
            };
        }
        // Only a complete view establishes a comparison point. Keep the
        // latest labels and link states even when the topology is unchanged.
        let connections = || get(id).filter(|v| v.coverage == Coverage::Ready);
        let (gain, ceiling, path) = match change {
            Change::Ready | Change::Identified(..) => {
                previous.gain = playback.gain;
                previous.ceiling = playback.ceiling;
                previous.path = connections();
                return;
            }
            Change::Graph | Change::Removed(..) => {
                let before = std::mem::replace(&mut previous.path, connections());
                let (Some(before), Some(after)) = (before, &previous.path) else {
                    return;
                };
                if topology(&before) == topology(after) {
                    return;
                }
                (None, None, Some((before, after.clone())))
            }
            Change::Props(..) => {
                let gain = difference(previous.gain, playback.gain);
                let ceiling = difference(previous.ceiling, playback.ceiling);
                previous.gain = playback.gain;
                previous.ceiling = playback.ceiling;
                if gain.is_none() && ceiling.is_none() {
                    return;
                }
                (gain, ceiling, None)
            }
            _ => return,
        };
        self.changes.push_front(Entry {
            received,
            at: SystemTime::now(),
            opening: id,
            app: Some(app.id),
            label: app.label.into(),
            gain,
            ceiling,
            mute: if path.is_none() { playback.mute } else { None },
            path,
        });
        if self.changes.len() > LIMIT {
            let mut retention = Retention::default();
            self.changes.retain_mut(|entry| retention.keep(entry));
        }
    }
}

/// Called only by the standalone demo. No fixture enters the worker.
pub(crate) fn demo_entries() -> Vec<Entry> {
    let now = SystemTime::now();
    let mut gains = [0.5, 0.25, 1.0];
    let mut entries = Vec::new();
    for i in 0..LIMIT {
        let player = i % gains.len();
        let after = [0.125, 0.5, 0.0, 1.0, 0.25][i % 5];
        let before = std::mem::replace(&mut gains[player], after);
        entries.push(Entry {
            received: i as u64 + 1,
            at: now - Duration::from_secs((LIMIT - i) as u64 * 7),
            opening: PlaybackId(101 + player as u64),
            app: None,
            label: ["Chromium", "Chromium", "Firefox"][player].into(),
            gain: Some((before, after)),
            ceiling: None,
            path: None,
            mute: [Some(false), None, Some(true)][i % 3],
        });
    }
    entries.reverse();
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use volume_scout_observer::Serial;

    fn sample(id: u64, gain: Option<f64>) -> Playback {
        Playback {
            id: PlaybackId(id),
            identity: Some(IdentityId(1)),
            gain,
            ceiling: None,
            mute: None,
            channels: None,
            scope: None,
        }
    }

    fn catalog() -> Catalog {
        Catalog::new([
            (IdentityId(1), "Radio".into()),
            (IdentityId(2), "Other".into()),
        ])
        .unwrap()
    }

    #[test]
    fn captures_interleaved_openings_before_one_frame_even_if_closed() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let mut open = vec![sample(1, Some(0.5)), sample(2, Some(1.))];
        catalog.replace_playbacks(Some(open.clone())).unwrap();
        recent.observe(&Change::Ready, &catalog, 1);
        for (n, (index, gain)) in [(1, 0.25), (0, 0.), (1, 1.), (1, 1.)]
            .into_iter()
            .enumerate()
        {
            let playback = &mut open[index];
            playback.gain = Some(gain);
            playback.mute = Some(n == 1);
            let change = Change::Props(Serial(10 + index as u64), playback.id);
            catalog.replace_playbacks(Some(open.clone())).unwrap();
            recent.observe(&change, &catalog, n as u64 + 2);
        }
        catalog.replace_playbacks(Some(vec![])).unwrap();
        recent.observe(&Change::Removed(Serial(10), PlaybackId(1)), &catalog, 6);
        assert_eq!(
            recent
                .entries()
                .iter()
                .map(|e| (e.received, e.opening.0, e.gain, e.mute))
                .collect::<Vec<_>>(),
            [
                (4, 2, Some((0.25, 1.)), Some(false)),
                (3, 1, Some((0.5, 0.)), Some(true)),
                (2, 2, Some((1., 0.25)), Some(false)),
            ]
        );
        recent.withdraw(PlaybackId(2), None);
        assert_eq!(recent.entries().len(), 1);
        assert_eq!(recent.entries()[0].opening, PlaybackId(1));
    }

    #[test]
    fn unknown_gain_uncertain_identity_and_interruptions_break_continuity() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let props = Change::Props(Serial(7), PlaybackId(1));
        let identify = Change::Identified(Serial(7), PlaybackId(1));
        for (change, member, gain) in [
            (&props, Some(1), Some(1.)),
            (&props, Some(1), None),
            (&props, Some(1), Some(0.25)),
            (&identify, None, Some(0.25)),
            (&props, Some(1), Some(0.)),
            (&props, Some(2), Some(1.)),
            (&Change::Gap, None, None),
            (&props, Some(2), Some(0.25)),
            (&Change::Lost, None, None),
            (&props, Some(2), Some(0.5)),
            (&Change::Removed(Serial(7), PlaybackId(1)), None, None),
            (&props, Some(2), Some(1.)),
        ] {
            let mut p = sample(1, gain);
            p.identity = member.map(IdentityId);
            p.ceiling = gain;
            catalog.replace_playbacks(Some(vec![p])).unwrap();
            recent.observe(change, &catalog, 1);
        }
        assert!(recent.entries().is_empty());
    }

    #[test]
    fn retains_only_the_newest_two_hundred_changes() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        for n in 0..=205 {
            catalog
                .replace_playbacks(Some(vec![sample(1, Some(n as f64))]))
                .unwrap();
            recent.observe(&Change::Props(Serial(1), PlaybackId(1)), &catalog, n);
        }
        let entries = recent.entries();
        assert_eq!(entries.len(), 200);
        assert_eq!((entries[0].received, entries[199].received), (205, 6));
        assert_eq!(demo_entries().len(), 200);
    }

    fn props(
        recent: &mut Recent,
        catalog: &mut Catalog,
        received: u64,
        gain: Option<f64>,
        ceiling: Option<f64>,
    ) {
        let mut p = sample(1, gain);
        p.ceiling = ceiling;
        catalog.replace_playbacks(Some(vec![p])).unwrap();
        recent.observe(&Change::Props(Serial(7), PlaybackId(1)), catalog, received);
    }

    #[test]
    fn fast_round_trip_survives_one_frame_without_a_gain_or_another_opening() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let mut open = vec![sample(1, None), sample(2, Some(1.))];
        open[0].ceiling = Some(10.);
        open[1].ceiling = Some(0.);
        catalog.replace_playbacks(Some(open.clone())).unwrap();
        recent.observe(&Change::Ready, &catalog, 1);
        for (n, (index, ceiling)) in [(0, 0.5), (1, 0.25), (0, 10.)].into_iter().enumerate() {
            open[index].ceiling = Some(ceiling);
            catalog.replace_playbacks(Some(open.clone())).unwrap();
            recent.observe(
                &Change::Props(Serial(index as u64 + 7), open[index].id),
                &catalog,
                n as u64 + 2,
            );
        }
        let rows = recent.entries();
        assert!(rows.iter().all(|e| e.gain.is_none()));
        assert_eq!(
            rows.iter()
                .map(|e| (e.received, e.opening.0, e.ceiling))
                .collect::<Vec<_>>(),
            [
                (4, 1, Some((0.5, 10.))),
                (3, 2, Some((0., 0.25))),
                (2, 1, Some((10., 0.5)))
            ]
        );
        recent.withdraw(PlaybackId(1), None);
        assert_eq!(recent.entries(), [rows[1].clone()]);
    }

    #[test]
    fn missing_fields_break_only_their_own_continuity_and_state_does_not_sample() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(1.), Some(10.));
        props(&mut recent, &mut catalog, 2, Some(0.), None);
        props(&mut recent, &mut catalog, 3, None, Some(0.5));
        props(&mut recent, &mut catalog, 4, Some(1.), Some(0.));
        // Even if the supplied projection differs, a state event is never a reading.
        catalog
            .replace_playbacks(Some(vec![sample(1, Some(0.1))]))
            .unwrap();
        recent.observe(&Change::State(Serial(7), PlaybackId(1)), &catalog, 5);
        props(&mut recent, &mut catalog, 6, Some(0.25), Some(10.));
        props(&mut recent, &mut catalog, 7, Some(0.25), Some(10.));
        assert_eq!(
            recent
                .entries()
                .iter()
                .map(|e| (e.received, e.gain, e.ceiling))
                .collect::<Vec<_>>(),
            [
                (6, Some((1., 0.25)), Some((0., 10.))),
                (4, None, Some((0.5, 0.))),
                (2, Some((1., 0.)), None)
            ]
        );
    }

    #[test]
    fn retention_expires_half_a_pair_without_losing_or_duplicating_the_other_half() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 0, Some(0.), Some(0.));
        for n in 1..=200 {
            props(&mut recent, &mut catalog, n, Some(n as f64), Some(n as f64));
        }
        assert_eq!(recent.entries().len(), 200);
        for n in 201..=400 {
            props(&mut recent, &mut catalog, n, Some(200.), Some(n as f64));
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 400);
        assert!(rows.windows(2).all(|p| p[0].received == p[1].received + 1));
        assert!(
            rows[..200]
                .iter()
                .all(|e| e.gain.is_none() && e.ceiling.is_some())
        );
        assert!(
            rows[200..]
                .iter()
                .all(|e| e.gain.is_some() && e.ceiling.is_none())
        );
        props(&mut recent, &mut catalog, 401, Some(201.), Some(401.));
        let rows = recent.entries();
        assert_eq!(rows.len(), 399);
        assert_eq!(
            (rows[0].gain, rows[0].ceiling),
            (Some((200., 201.)), Some((400., 401.)))
        );
        assert_eq!(rows.iter().filter(|e| e.gain.is_some()).count(), 200);
        assert_eq!(rows.iter().filter(|e| e.ceiling.is_some()).count(), 200);
        assert!(!rows.iter().any(|e| [1, 201].contains(&e.received)));
        for n in 402..=601 {
            props(&mut recent, &mut catalog, n, Some(n as f64), Some(401.));
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 400);
        assert_eq!(rows[200].received, 401);
        assert_eq!(rows[200].gain, None);
        assert_eq!(rows[200].ceiling, Some((400., 401.)));
    }

    fn graph(port: u64) -> Connections {
        use volume_scout_observer::{
            Connection, Destination, Direction, Endpoint, Epoch, Link, LinkState, Node, NodeKind,
            Port,
        };
        let id = |n| GraphId {
            epoch: Epoch(1),
            serial: Serial(n),
            generation: 1,
        };
        let output = Port {
            id: id(11),
            node: id(10),
            direction: Direction::Output,
            channel: None,
        };
        let input = Port {
            id: id(port),
            node: id(20),
            direction: Direction::Input,
            channel: None,
        };
        let link = Link {
            id: id(30),
            output: Endpoint {
                node: output.node,
                port: output.id,
            },
            input: Endpoint {
                node: input.node,
                port: input.id,
            },
        };
        Connections {
            coverage: Coverage::Ready,
            destinations: vec![Destination {
                node: Node {
                    id: input.node,
                    stream: None,
                    kind: NodeKind::Sink,
                    name: Some("Speakers".into()),
                },
                links: vec![Connection {
                    link,
                    output,
                    input,
                    state: LinkState::Unknown,
                }],
            }],
        }
    }

    #[test]
    fn names_order_and_negotiation_are_not_new_paths_but_port_incarnations_are() {
        let mut catalog = catalog();
        catalog
            .replace_playbacks(Some(vec![sample(1, None)]))
            .unwrap();
        let mut recent = Recent::default();
        let mut view = graph(21);
        let mut other = graph(22).destinations.remove(0).links.remove(0);
        other.link.id.serial = Serial(31);
        view.destinations[0].links.push(other);
        recent.observe_with_connections(&Change::Ready, &catalog, 1, |_| Some(view.clone()));
        view.destinations[0].node.name = Some("Renamed".into());
        let links = &mut view.destinations[0].links;
        links.reverse();
        links[0].state = volume_scout_observer::LinkState::Negotiating;
        links[0].input.channel = Some("FR".into());
        recent.observe_with_connections(&Change::Graph, &catalog, 2, |_| Some(view.clone()));
        assert!(recent.entries().is_empty());
        let mut changed = view.clone();
        let link = &mut changed.destinations[0].links[0];
        link.input.id.generation += 1;
        link.link.input.port = link.input.id;
        recent.observe_with_connections(&Change::Graph, &catalog, 3, |_| Some(changed.clone()));
        let entries = recent.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, Some((view, changed)));
    }

    #[test]
    fn incomplete_graph_and_missing_settings_break_only_their_own_comparisons() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(1.), Some(10.));
        recent.observe_with_connections(&Change::Graph, &catalog, 2, |_| Some(graph(21)));
        for (i, coverage) in [Coverage::Partial, Coverage::Discovering, Coverage::Lost]
            .into_iter()
            .enumerate()
        {
            let mut view = graph(22);
            view.coverage = coverage;
            let n = i as u64 * 2 + 3;
            recent.observe_with_connections(&Change::Graph, &catalog, n, |_| Some(view.clone()));
            recent.observe_with_connections(&Change::Graph, &catalog, n + 1, |_| {
                Some(graph(23 + i as u64))
            });
        }
        recent.observe_with_connections(&Change::Graph, &catalog, 9, |_| None);
        recent.observe_with_connections(&Change::Graph, &catalog, 10, |_| Some(graph(21)));
        assert!(recent.entries().is_empty());
        props(&mut recent, &mut catalog, 11, Some(0.), Some(0.5));
        props(&mut recent, &mut catalog, 12, None, None);
        recent.observe_with_connections(&Change::Graph, &catalog, 13, |_| Some(graph(22)));
        let entries = recent.entries();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, Some((graph(21), graph(22))));
        assert_eq!(entries[0].gain, None);
        assert_eq!(entries[1].gain, Some((1., 0.)));
        assert_eq!(entries[1].ceiling, Some((10., 0.5)));
        assert_eq!(entries[1].path, None);
    }

    #[test]
    fn never_compare_across_lost_attribution_replacement_or_removal() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let mut playback = sample(1, None);
        let id = playback.id;
        let identified = Change::Identified(Serial(1), id);
        catalog
            .replace_playbacks(Some(vec![playback.clone()]))
            .unwrap();
        recent.observe_with_connections(&Change::Ready, &catalog, 1, |_| Some(graph(21)));
        playback.identity = None;
        catalog
            .replace_playbacks(Some(vec![playback.clone()]))
            .unwrap();
        recent.observe_with_connections(&identified, &catalog, 2, |_| panic!("unattributed"));
        playback.identity = Some(IdentityId(1));
        catalog
            .replace_playbacks(Some(vec![playback.clone()]))
            .unwrap();
        recent.observe_with_connections(&identified, &catalog, 3, |_| Some(graph(22)));
        playback.identity = Some(IdentityId(2));
        catalog.replace_playbacks(Some(vec![playback])).unwrap();
        recent.observe_with_connections(&identified, &catalog, 4, |_| Some(graph(23)));
        recent.observe_with_connections(&Change::Graph, &catalog, 5, |_| Some(graph(24)));
        for change in [Change::Removed(Serial(1), id), Change::Lost, Change::Gap] {
            recent.observe(&change, &catalog, 6);
            recent.observe_with_connections(&Change::Graph, &catalog, 7, |_| Some(graph(21)));
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, Some((graph(23), graph(24))));
    }

    #[test]
    fn late_reservation_hides_the_destination_without_redacting_the_previous_opening() {
        use volume_scout_observer::{Epoch, NodeKind};
        let stream = StreamId {
            epoch: Epoch(1),
            serial: Serial(20),
        };
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let mut player = graph(21);
        let node = &mut player.destinations[0].node;
        node.kind = NodeKind::Playback;
        node.stream = Some(stream);
        let empty = Connections {
            coverage: Coverage::Ready,
            destinations: vec![],
        };
        props(&mut recent, &mut catalog, 1, Some(1.), None);
        recent.observe_with_connections(&Change::Graph, &catalog, 2, |_| Some(empty.clone()));
        recent.observe_with_connections(&Change::Graph, &catalog, 3, |_| Some(player.clone()));
        recent.observe_with_connections(
            &Change::Removed(stream.serial, PlaybackId(2)),
            &catalog,
            4,
            |_| Some(empty.clone()),
        );

        let new_id = PlaybackId(3);
        recent.observe(&Change::Added(stream.serial, new_id), &catalog, 5);
        player.destinations[0].node.name = Some("Private player".into());
        recent.observe_with_connections(&Change::Graph, &catalog, 6, |_| Some(player.clone()));
        recent.observe_with_connections(&Change::Graph, &catalog, 7, |_| Some(empty.clone()));
        recent.observe_with_connections(&Change::Graph, &catalog, 8, |_| Some(player.clone()));
        assert_eq!(recent.entries().len(), 5);
        recent.withdraw(new_id, Some(stream));
        recent.withdraw(new_id, Some(stream)); // another hidden event
        recent.observe_with_connections(&Change::Graph, &catalog, 9, |_| Some(empty.clone()));
        props(&mut recent, &mut catalog, 10, Some(0.), None);
        let entries = recent.entries();
        assert_eq!(
            entries.iter().map(|r| r.received).collect::<Vec<_>>(),
            [10, 4, 3]
        );
        assert_eq!(entries[0].gain, Some((1., 0.)));
        assert!(!format!("{entries:?}").contains("Private player"));
    }

    #[test]
    fn each_quota_survives_turnover_of_the_other_two() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(0.), Some(0.));
        recent.observe_with_connections(&Change::Graph, &catalog, 2, |_| Some(graph(21)));
        for n in 1..=201 {
            props(&mut recent, &mut catalog, 2 + n, Some(n as f64), Some(0.));
        }
        for n in 1..=201 {
            recent.observe_with_connections(&Change::Graph, &catalog, 203 + n, |_| {
                Some(graph(21 + n % 2))
            });
        }
        for n in 1..=201 {
            props(
                &mut recent,
                &mut catalog,
                404 + n,
                Some(201.),
                Some(n as f64),
            );
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 600);
        assert_eq!(rows.iter().filter(|e| e.path.is_some()).count(), 200);
        assert_eq!(rows.iter().filter(|e| e.ceiling.is_some()).count(), 200);
        assert_eq!(rows.iter().filter(|e| e.gain.is_some()).count(), 200);
    }
}
