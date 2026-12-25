//! Direct playback connections. All references name object incarnations,
//! never reusable backend addresses. No downstream route is inferred.

use crate::{Epoch, Opening, OpeningId, Serial, StreamId};
use std::collections::{BTreeMap, HashMap};

/// Increase the generation when the same serial reappears within an epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GraphId {
    pub epoch: Epoch,
    pub serial: Serial,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Playback,
    /// A logical audio sink, not necessarily a physical device.
    Sink,
    Intermediate,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: GraphId,
    /// Only for playback nodes. Announce the opening before the first
    /// reference to this node, including a port or link announcement.
    pub stream: Option<StreamId>,
    pub kind: NodeKind,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Output,
    Input,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub id: GraphId,
    pub node: GraphId,
    pub direction: Direction,
    pub channel: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub node: GraphId,
    pub port: GraphId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: GraphId,
    pub output: Endpoint,
    pub input: Endpoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Unknown,
    Error,
    Unlinked,
    Init,
    Negotiating,
    Allocating,
    Paused,
    Active,
}

/// Facts from one connection, ordered alongside the playback events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphEvent {
    Node(Node),
    Port(Port),
    Link(Link),
    State(GraphId, LinkState),
    Removed(GraphId),
    /// There is uncertainty that cannot be scoped to one playback source.
    Partial,
    /// Enumeration is complete and no unscoped uncertainty remains.
    /// Does not clear any source-specific uncertainty.
    Ready,
    /// This playback node incarnation has at least one unresolved observation.
    SourcePartial(GraphId),
    /// All adapter-side uncertainties for this playback node have cleared.
    /// Does not override discovery, global uncertainty or missing endpoints.
    SourceReady(GraphId),
    /// The graph requires a new epoch. Playback observation can continue.
    Gap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coverage {
    #[default]
    Discovering,
    /// All visible direct connections are accounted for. No claim about sound.
    Ready,
    Partial,
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub link: Link,
    pub output: Port,
    pub input: Port,
    pub state: LinkState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub node: Node,
    pub links: Vec<Connection>,
}

/// A point-in-time view, grouped by destination incarnation, never by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connections {
    pub coverage: Coverage,
    pub destinations: Vec<Destination>,
}

// Active objects and retired serials have separate limits so normal link
// churn can reuse capacity without losing protection against late events.
const MAX_OBJECTS: usize = 16_384;
const MAX_SERIALS: usize = 262_144;
const MAX_LABEL_BYTES: usize = 1024;

struct NodeRecord {
    node: Node,
    // Bound exactly once at announcement, never re-resolved by stream address.
    opening: Option<OpeningId>,
    partial: bool,
}

struct Incarnation {
    generation: u64,
    // Closing an opening revokes its node immediately. The explicit
    // removal of that same node can still be reported once.
    awaiting_removal: bool,
}

#[derive(Default)]
pub(crate) struct Graph {
    coverage: Coverage,
    // Keep the generation even after removal. An absent object at the
    // latest generation is retired, not waiting for another announcement.
    latest: HashMap<Serial, Incarnation>,
    // A pending node may only attach to an opening already alive when
    // the incarnation was first mentioned, even if its ports arrive first.
    pending_nodes: HashMap<GraphId, u64>,
    nodes: BTreeMap<GraphId, NodeRecord>,
    ports: BTreeMap<GraphId, Port>,
    links: BTreeMap<GraphId, (Link, LinkState)>,
}

impl Graph {
    pub(crate) fn lose(&mut self) {
        *self = Self {
            coverage: Coverage::Lost,
            ..Self::default()
        };
    }

    fn gap(&mut self) -> Option<GraphEvent> {
        self.lose();
        Some(GraphEvent::Gap)
    }

    fn has(&self, id: GraphId) -> bool {
        self.nodes.contains_key(&id) || self.ports.contains_key(&id) || self.links.contains_key(&id)
    }

    fn retired(&self, id: GraphId) -> bool {
        self.latest.get(&id.serial).is_some_and(|last| {
            last.generation > id.generation || (last.generation == id.generation && !self.has(id))
        })
    }

    fn advance(&mut self, id: GraphId) -> bool {
        // Keep dependent announcements until their own removals. The last
        // generation distinguishes a retired endpoint from an unseen one.
        if let Some(last) = self.latest.get(&id.serial) {
            let previous = GraphId {
                generation: last.generation,
                ..id
            };
            self.nodes.remove(&previous);
            self.ports.remove(&previous);
            self.links.remove(&previous);
        } else if self.latest.len() >= MAX_SERIALS {
            return false;
        }
        self.latest.insert(
            id.serial,
            Incarnation {
                generation: id.generation,
                awaiting_removal: false,
            },
        );
        self.pending_nodes.remove(&id);
        true
    }

    fn reference(&mut self, node: GraphId, open: &[Opening]) -> bool {
        if self.nodes.contains_key(&node) || self.pending_nodes.contains_key(&node) {
            return true;
        }
        if self.pending_nodes.len() >= MAX_SERIALS {
            return false;
        }
        // Openings are in allocation order, and their numbers never repeat.
        self.pending_nodes
            .insert(node, open.last().map_or(0, |o| o.id.number()));
        true
    }

    pub(crate) fn close(&mut self, opening: OpeningId) {
        self.nodes.retain(|id, record| {
            if record.opening != Some(opening) {
                return true;
            }
            if let Some(last) = self.latest.get_mut(&id.serial) {
                last.awaiting_removal = true;
            }
            false
        });
    }

    pub(crate) fn apply(
        &mut self,
        epoch: Epoch,
        open: &[Opening],
        event: &GraphEvent,
    ) -> Option<GraphEvent> {
        if self.coverage == Coverage::Lost {
            return None;
        }
        let id = match event {
            GraphEvent::Gap => return self.gap(),
            GraphEvent::Partial | GraphEvent::Ready => {
                self.coverage = if matches!(event, GraphEvent::Ready) {
                    Coverage::Ready
                } else {
                    Coverage::Partial
                };
                return Some(event.clone());
            }
            GraphEvent::SourcePartial(id) | GraphEvent::SourceReady(id) => {
                let source = self.nodes.get_mut(id)?;
                source.opening?;
                source.partial = matches!(event, GraphEvent::SourcePartial(_));
                return Some(event.clone());
            }
            GraphEvent::State(id, state) => {
                let (link, _) = self.links.get(id)?;
                if self.stale_endpoint(link.output) || self.stale_endpoint(link.input) {
                    return None;
                }
                self.links.get_mut(id)?.1 = *state;
                return Some(event.clone());
            }
            GraphEvent::Node(node) => node.id,
            GraphEvent::Port(port) => port.id,
            GraphEvent::Link(link) => link.id,
            GraphEvent::Removed(id) => {
                if id.epoch == epoch
                    && let Some(last) = self.latest.get_mut(&id.serial)
                    && last.generation == id.generation
                    && last.awaiting_removal
                {
                    last.awaiting_removal = false;
                    return Some(event.clone());
                }
                *id
            }
        };
        if id.epoch != epoch || self.retired(id) {
            return None;
        }
        if self.has(id) && !matches!(event, GraphEvent::Removed(_)) {
            // A repeated announcement must not reset a link's state. A
            // conflicting definition cannot safely redirect an incarnation.
            let same = match event {
                GraphEvent::Node(node) => self.nodes.get(&id).is_some_and(|r| r.node == *node),
                GraphEvent::Port(port) => self.ports.get(&id) == Some(port),
                GraphEvent::Link(link) => self.links.get(&id).is_some_and(|(old, _)| old == link),
                _ => unreachable!(),
            };
            return if same { None } else { self.gap() };
        }
        let mut opening = None;
        match event {
            GraphEvent::Node(node) => {
                if let Some(stream) = node.stream {
                    if stream.epoch != epoch {
                        return None;
                    }
                    // Remember even a late announcement between openings.
                    // A duplicate must not attach to the next opening.
                    if !self.reference(id, open) {
                        return self.gap();
                    }
                    let current = open.iter().find(|o| o.stream == stream)?.id;
                    if self
                        .pending_nodes
                        .get(&id)
                        .is_some_and(|&last| current.number() > last)
                    {
                        return None;
                    }
                    opening = Some(current);
                }
                if (node.kind == NodeKind::Playback) != node.stream.is_some()
                    || node
                        .name
                        .as_ref()
                        .is_some_and(|s| s.len() > MAX_LABEL_BYTES)
                {
                    return self.gap();
                }
            }
            GraphEvent::Port(port) => {
                if port.node.epoch != epoch || self.retired(port.node) {
                    return None;
                }
                if !self.reference(port.node, open)
                    || port
                        .channel
                        .as_ref()
                        .is_some_and(|s| s.len() > MAX_LABEL_BYTES)
                {
                    return self.gap();
                }
            }
            GraphEvent::Link(link) => {
                let ends = [link.output, link.input];
                if ends.iter().any(|end| {
                    end.node.epoch != epoch || end.port.epoch != epoch || self.stale_endpoint(*end)
                }) {
                    return None;
                }
                if !ends.iter().all(|end| self.reference(end.node, open)) {
                    return self.gap();
                }
            }
            _ => {}
        }
        if !self.advance(id) {
            return self.gap();
        }
        if matches!(event, GraphEvent::Removed(_)) {
            return Some(event.clone());
        }
        if self.nodes.len() + self.ports.len() + self.links.len() >= MAX_OBJECTS {
            return self.gap();
        }
        match event {
            GraphEvent::Node(node) => {
                if opening.is_some() && self.nodes.values().any(|r| r.opening == opening) {
                    return self.gap();
                }
                self.nodes.insert(
                    id,
                    NodeRecord {
                        node: node.clone(),
                        opening,
                        partial: false,
                    },
                );
            }
            GraphEvent::Port(port) => {
                self.ports.insert(id, port.clone());
            }
            GraphEvent::Link(link) => {
                self.links.insert(id, (*link, LinkState::Unknown));
            }
            _ => unreachable!(),
        }
        Some(event.clone())
    }

    fn stale_endpoint(&self, end: Endpoint) -> bool {
        self.retired(end.node) || self.retired(end.port)
    }

    fn port(&self, end: Endpoint, direction: Direction) -> Option<&Port> {
        self.ports
            .get(&end.port)
            .filter(|p| p.node == end.node && p.direction == direction)
    }

    pub(crate) fn connections(&self, opening: OpeningId) -> Connections {
        let mut result = Connections {
            coverage: self.coverage,
            ..Connections::default()
        };
        let Some(source) = self.nodes.values().find(|r| r.opening == Some(opening)) else {
            if result.coverage == Coverage::Ready {
                result.coverage = Coverage::Partial;
            }
            return result;
        };
        if source.partial && result.coverage == Coverage::Ready {
            result.coverage = Coverage::Partial;
        }
        let mut destinations = BTreeMap::new();
        for (link, state) in self.links.values() {
            // A known endpoint removal definitively withdraws the relation.
            // Only a still unresolved announcement makes coverage partial.
            if self.stale_endpoint(link.output) || self.stale_endpoint(link.input) {
                continue;
            }
            if link.output.node != source.node.id {
                // The link and port may disagree about the source. Neither
                // alleged owner can then assert complete coverage.
                if result.coverage == Coverage::Ready
                    && self
                        .ports
                        .get(&link.output.port)
                        .is_some_and(|p| p.node == source.node.id)
                {
                    result.coverage = Coverage::Partial;
                }
                continue;
            }
            let (Some(node), Some(output), Some(input)) = (
                self.nodes.get(&link.input.node).map(|r| &r.node),
                self.port(link.output, Direction::Output),
                self.port(link.input, Direction::Input),
            ) else {
                if result.coverage == Coverage::Ready {
                    result.coverage = Coverage::Partial;
                }
                continue;
            };
            let destination = destinations.entry(node.id).or_insert_with(|| Destination {
                node: node.clone(),
                links: Vec::new(),
            });
            destination.links.push(Connection {
                link: *link,
                output: output.clone(),
                input: input.clone(),
                state: *state,
            });
        }
        result.destinations = destinations.into_values().collect();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Event, Inventory};

    #[test]
    fn capacity_and_serial_churn_revoke_only_the_graph() {
        let epoch = Epoch(1);
        let announcement = |n| {
            GraphEvent::Node(Node {
                id: GraphId {
                    epoch,
                    serial: Serial(n as u64),
                    generation: 1,
                },
                stream: None,
                kind: NodeKind::Sink,
                name: None,
            })
        };
        for churn in [false, true] {
            let mut engine = Engine::new(epoch);
            let stream = StreamId {
                epoch,
                serial: Serial(0),
            };
            let opening = engine
                .apply(epoch, &Event::Added(stream))
                .unwrap()
                .opening
                .unwrap();
            engine.apply(epoch, &Event::Ready).unwrap();
            let limit = if churn { MAX_SERIALS } else { MAX_OBJECTS };
            for n in 1..=limit {
                let node = announcement(n);
                let Some(transition) = engine.apply(epoch, &Event::Graph(node)) else {
                    panic!("graph lost before reaching capacity");
                };
                let Event::Graph(GraphEvent::Node(added)) = transition.event else {
                    panic!("announcement not retained");
                };
                if churn {
                    engine
                        .apply(epoch, &Event::Graph(GraphEvent::Removed(added.id)))
                        .unwrap();
                }
            }
            let overflow = engine
                .apply(epoch, &Event::Graph(announcement(limit + 1)))
                .unwrap();
            assert_eq!(overflow.event, Event::Graph(GraphEvent::Gap));
            assert_eq!(
                engine.connections(opening).unwrap().coverage,
                Coverage::Lost
            );
            assert_eq!(engine.inventory(), Inventory::Ready);
            assert!(engine.graph.latest.is_empty());
        }
    }
}
