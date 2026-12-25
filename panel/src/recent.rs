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

/// Coverage changes describe observation only, never a change in audio.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Marker {
    Interrupted,
    Resumed(Connections),
}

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
    pub marker: Option<Marker>,
    /// Keep the latest observation break on every subsequent path change.
    /// The markers themselves may be filtered out or already expired.
    pub interrupted_at: Option<u64>,
    pub resumed_at: Option<u64>,
    // Share only the recovery's player addresses among retained path changes.
    // Neither the marker nor the active baseline has to outlive a change.
    resumed_players: Arc<[StreamId]>,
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
    interrupted_at: Option<u64>,
    resumed_at: Option<u64>,
    // A recovery can be withdrawn even after the marker quota turns over.
    resumed_players: Arc<[StreamId]>,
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

fn players(view: &Connections) -> Arc<[StreamId]> {
    view.destinations
        .iter()
        .filter_map(|d| d.node.stream)
        .collect()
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
    markers: usize,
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
        if entry.marker.is_some() {
            self.markers += 1;
            return self.markers <= LIMIT;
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
        // Retraction can happen after a safe view was already observed.
        // Keep that exact reception as the recovery, never its unsafe delta.
        let mut replacements = BTreeMap::new();
        for entry in self.changes.iter_mut().rev() {
            let Some(at) = entry.resumed_at else { continue };
            if at < since || !entry.resumed_players.contains(&stream) {
                continue;
            }
            let key = (entry.opening, at);
            if let Some((before, after)) = &entry.path
                && mentions(before)
                && !mentions(after)
                && let std::collections::btree_map::Entry::Vacant(slot) = replacements.entry(key)
            {
                slot.insert((entry.received, players(after)));
                entry.marker = Some(Marker::Resumed(after.clone()));
                entry.path = None;
            }
            let replacement = replacements.get(&key);
            entry.resumed_at = replacement.map(|(at, _)| *at);
            entry.resumed_players = replacement.map(|(_, ids)| ids.clone()).unwrap_or_default();
        }
        for (&opening, baseline) in &mut self.previous {
            if baseline.path.as_ref().is_some_and(mentions) {
                baseline.path = None;
            }
            if let Some(at) = baseline.resumed_at
                && at >= since
                && baseline.resumed_players.contains(&stream)
            {
                let replacement = replacements.remove(&(opening, at));
                baseline.resumed_at = replacement.as_ref().map(|(at, _)| *at);
                baseline.resumed_players =
                    replacement.map(|(_, players)| players).unwrap_or_default();
            }
        }
        let mut retention = Retention::default();
        self.changes.retain_mut(|entry| {
            if entry.opening == id {
                return false;
            }
            if entry.received >= since {
                if matches!(&entry.marker, Some(Marker::Resumed(view)) if mentions(view)) {
                    return false;
                }
                if entry
                    .path
                    .as_ref()
                    .is_some_and(|(a, b)| mentions(a) || mentions(b))
                {
                    return false;
                }
            }
            retention.keep(entry)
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
        let mut path = None;
        let mut marker = None;
        let mut gain = None;
        let mut ceiling = None;
        match change {
            Change::Ready | Change::Identified(..) | Change::Graph | Change::Removed(..) => {
                if matches!(change, Change::Ready | Change::Identified(..)) {
                    previous.gain = playback.gain;
                    previous.ceiling = playback.ceiling;
                }
                let before = std::mem::replace(&mut previous.path, connections());
                match (before, &previous.path) {
                    (Some(before), Some(after)) if topology(&before) != topology(after) => {
                        path = Some((before, after.clone()));
                    }
                    (Some(_), None) => {
                        previous.interrupted_at = Some(received);
                        previous.resumed_at = None;
                        previous.resumed_players = Arc::default();
                        marker = Some(Marker::Interrupted);
                    }
                    (None, Some(after))
                        if previous.interrupted_at.is_some() && previous.resumed_at.is_none() =>
                    {
                        previous.resumed_at = Some(received);
                        previous.resumed_players = players(after);
                        marker = Some(Marker::Resumed(after.clone()));
                    }
                    _ => return,
                }
            }
            Change::Props(..) => {
                gain = difference(previous.gain, playback.gain);
                ceiling = difference(previous.ceiling, playback.ceiling);
                previous.gain = playback.gain;
                previous.ceiling = playback.ceiling;
                if gain.is_none() && ceiling.is_none() {
                    return;
                }
            }
            _ => return,
        }
        let links = path.is_some() || marker.is_some();
        self.changes.push_front(Entry {
            received,
            at: SystemTime::now(),
            opening: id,
            app: Some(app.id),
            label: app.label.into(),
            gain,
            ceiling,
            marker,
            interrupted_at: if links { previous.interrupted_at } else { None },
            resumed_at: if links { previous.resumed_at } else { None },
            resumed_players: if path.is_some() {
                previous.resumed_players.clone()
            } else {
                Arc::default()
            },
            mute: if links { None } else { playback.mute },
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
            marker: None,
            interrupted_at: None,
            resumed_at: None,
            resumed_players: Arc::default(),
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
        let markers = recent.entries();
        assert_eq!(markers.len(), 8);
        for pair in markers.as_chunks::<2>().0 {
            assert_eq!(pair[1].marker, Some(Marker::Interrupted));
            assert!(matches!(pair[0].marker, Some(Marker::Resumed(_))));
            assert_eq!(pair[0].interrupted_at, Some(pair[1].received));
            assert!(pair.iter().all(|entry| entry.path.is_none()));
        }
        props(&mut recent, &mut catalog, 11, Some(0.), Some(0.5));
        props(&mut recent, &mut catalog, 12, None, None);
        recent.observe_with_connections(&Change::Graph, &catalog, 13, |_| Some(graph(22)));
        let entries = recent.entries();
        assert_eq!(entries.len(), 10);
        assert_eq!(entries[0].interrupted_at, Some(9));
        assert_eq!(entries[0].resumed_at, Some(10));
        assert_eq!(entries[1].interrupted_at, None);
        assert_eq!(entries[0].path, Some((graph(21), graph(22))));
        assert_eq!(entries[0].gain, None);
        assert_eq!(entries[1].gain, Some((1., 0.)));
        assert_eq!(entries[1].ceiling, Some((10., 0.5)));
        assert_eq!(entries[1].path, None);
    }

    #[test]
    fn initial_discovery_is_quiet_and_identical_recovery_is_reported_once() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(1.), None);
        let empty = Connections {
            coverage: Coverage::Ready,
            destinations: vec![],
        };
        for (i, coverage) in [
            Coverage::Discovering,
            Coverage::Partial,
            Coverage::Ready,
            Coverage::Ready,
            Coverage::Partial,
            Coverage::Partial,
            Coverage::Ready,
            Coverage::Ready,
        ]
        .into_iter()
        .enumerate()
        {
            recent.observe_with_connections(&Change::Graph, &catalog, i as u64 + 2, |_| {
                Some(Connections {
                    coverage,
                    destinations: vec![],
                })
            });
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[1].received, rows[0].received), (6, 8));
        assert_eq!(rows[1].marker, Some(Marker::Interrupted));
        assert_eq!(rows[0].marker, Some(Marker::Resumed(empty)));
        assert_eq!(rows[0].interrupted_at, Some(6));
        assert!(rows.iter().all(|e| e.path.is_none()));
    }

    #[test]
    fn pending_interruption_does_not_resume_under_another_identity() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(1.), None);
        recent.observe_with_connections(&Change::Graph, &catalog, 2, |_| Some(graph(21)));
        recent.observe_with_connections(&Change::Graph, &catalog, 3, |_| None);
        let mut new = sample(1, Some(1.));
        new.identity = Some(IdentityId(2));
        catalog.replace_playbacks(Some(vec![new])).unwrap();
        recent.observe_with_connections(
            &Change::Identified(Serial(1), PlaybackId(1)),
            &catalog,
            4,
            |_| Some(graph(22)),
        );
        recent.observe_with_connections(&Change::Graph, &catalog, 5, |_| Some(graph(23)));
        let rows = recent.entries();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].marker, Some(Marker::Interrupted));
        assert_eq!(rows[0].interrupted_at, None);
        assert_eq!(rows[0].path, Some((graph(22), graph(23))));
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
    fn late_reservation_redacts_resumed_destinations_before_and_after_marker_eviction() {
        use volume_scout_observer::{Epoch, NodeKind};
        for (evict, early) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut catalog = catalog();
            let mut recent = Recent::default();
            props(&mut recent, &mut catalog, 1, Some(1.), None);
            let stream = StreamId {
                epoch: Epoch(1),
                serial: Serial(7),
            };
            let hidden = PlaybackId(2);
            recent.observe(&Change::Added(stream.serial, hidden), &catalog, 2);
            recent.observe_with_connections(&Change::Graph, &catalog, 3, |_| Some(graph(21)));
            recent.observe_with_connections(&Change::Graph, &catalog, 4, |_| None);
            let mut player = graph(22);
            let node = &mut player.destinations[0].node;
            node.kind = NodeKind::Playback;
            node.stream = Some(stream);
            node.name = Some("Private player".into());
            recent.observe_with_connections(&Change::Graph, &catalog, 5, |_| Some(player.clone()));
            assert_eq!(
                recent.entries()[0].marker,
                Some(Marker::Resumed(player.clone()))
            );
            let mut next = 6;
            if evict {
                catalog
                    .replace_playbacks(Some(vec![sample(1, Some(1.)), sample(3, None)]))
                    .unwrap();
                for i in 0..=LIMIT {
                    recent.observe_with_connections(&Change::Graph, &catalog, next, |id| {
                        if id == PlaybackId(1) {
                            Some(player.clone())
                        } else {
                            i.is_multiple_of(2).then(|| graph(30))
                        }
                    });
                    next += 1;
                }
                assert!(recent.entries().iter().all(|e| e.opening == PlaybackId(3)));
                catalog
                    .replace_playbacks(Some(vec![sample(1, Some(1.))]))
                    .unwrap();
            }
            if early {
                recent
                    .observe_with_connections(&Change::Graph, &catalog, next, |_| Some(graph(23)));
            }
            recent.withdraw(hidden, Some(stream));
            if !early {
                recent
                    .observe_with_connections(&Change::Graph, &catalog, next, |_| Some(graph(23)));
            }
            let retained = recent.entries();
            if !evict {
                assert_eq!(retained.len(), 2);
                assert_eq!(retained[1].marker, Some(Marker::Interrupted));
            }
            assert_eq!(retained[0].marker, Some(Marker::Resumed(graph(23))));
            assert_eq!(retained[0].received, next);
            assert_eq!(retained[0].interrupted_at, Some(4));
            assert!(retained[0].path.is_none());
            assert!(!format!("{retained:?}").contains("Private player"));
            recent
                .observe_with_connections(&Change::Graph, &catalog, next + 1, |_| Some(graph(24)));
            let changes = recent.entries();
            assert_eq!(changes[0].path, Some((graph(23), graph(24))));
            assert_eq!(
                (changes[0].interrupted_at, changes[0].resumed_at),
                (Some(4), Some(next))
            );
        }
    }

    #[test]
    fn late_reservation_repairs_older_changes_after_another_gap_and_marker_eviction() {
        use volume_scout_observer::{Epoch, NodeKind};
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(1.), None);
        let stream = StreamId {
            epoch: Epoch(1),
            serial: Serial(7),
        };
        let hidden = PlaybackId(2);
        recent.observe(&Change::Added(stream.serial, hidden), &catalog, 2);
        recent.observe_with_connections(&Change::Graph, &catalog, 3, |_| Some(graph(21)));
        recent.observe_with_connections(&Change::Graph, &catalog, 4, |_| None);
        let mut player = graph(22);
        let node = &mut player.destinations[0].node;
        node.kind = NodeKind::Playback;
        node.stream = Some(stream);
        node.name = Some("Private player".into());
        recent.observe_with_connections(&Change::Graph, &catalog, 5, |_| Some(player.clone()));
        recent.observe_with_connections(&Change::Graph, &catalog, 6, |_| Some(graph(23)));
        recent.observe_with_connections(&Change::Graph, &catalog, 7, |_| Some(graph(24)));
        for i in 0..=LIMIT {
            recent.observe_with_connections(&Change::Graph, &catalog, 8 + i as u64, |_| {
                (i % 2 == 1).then(|| graph(24))
            });
        }
        let before = recent.entries();
        assert!(!before.iter().any(|e| e.received == 5));
        assert_eq!(
            before.iter().find(|e| e.received == 7).unwrap().resumed_at,
            Some(5)
        );
        recent.withdraw(hidden, Some(stream));
        let rows = recent.entries();
        let change = rows.iter().find(|e| e.received == 7).unwrap();
        assert_eq!(change.resumed_at, Some(6));
        assert_eq!(change.interrupted_at, Some(4));
        assert_eq!(change.path, Some((graph(23), graph(24))));
        assert_eq!(rows.iter().filter(|e| e.marker.is_some()).count(), LIMIT);
        assert!(!format!("{rows:?}").contains("Private player"));
        assert!(rows.iter().all(|e| !e.resumed_players.contains(&stream)));
        // A newer interruption on the same opening still has its own recovery.
        recent.observe_with_connections(&Change::Graph, &catalog, 9 + LIMIT as u64, |_| {
            Some(graph(25))
        });
        assert_eq!(recent.entries()[0].interrupted_at, Some(8 + LIMIT as u64));
    }

    #[test]
    fn marker_and_measurement_quotas_expire_independently() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(0.), Some(0.));
        recent.observe_with_connections(&Change::Graph, &catalog, 2, |_| Some(graph(21)));
        recent.observe_with_connections(&Change::Graph, &catalog, 3, |_| None);
        recent.observe_with_connections(&Change::Graph, &catalog, 4, |_| Some(graph(21)));
        for n in 1..=201 {
            props(&mut recent, &mut catalog, 4 + n, Some(n as f64), Some(0.));
        }
        for n in 1..=201 {
            recent.observe_with_connections(&Change::Graph, &catalog, 205 + n, |_| {
                Some(graph(21 + n % 2))
            });
        }
        for n in 1..=201 {
            props(
                &mut recent,
                &mut catalog,
                406 + n,
                Some(201.),
                Some(n as f64),
            );
        }
        for n in 0..101 {
            recent.observe_with_connections(&Change::Graph, &catalog, 608 + 2 * n, |_| None);
            recent.observe_with_connections(&Change::Graph, &catalog, 609 + 2 * n, |_| {
                Some(graph(22))
            });
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 800);
        assert_eq!(rows.iter().filter(|e| e.marker.is_some()).count(), 200);
        assert!(
            rows.iter()
                .filter(|e| e.path.is_some())
                .all(|e| e.interrupted_at == Some(3) && e.resumed_at == Some(4))
        );
        assert!(rows.iter().all(|e| e.received > 4));
        assert_eq!(rows.iter().filter(|e| e.path.is_some()).count(), 200);
        assert_eq!(rows.iter().filter(|e| e.ceiling.is_some()).count(), 200);
        assert_eq!(rows.iter().filter(|e| e.gain.is_some()).count(), 200);
    }
}
