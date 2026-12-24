//! Track ordered playback events without opening an audio connection.

mod graph;
pub use graph::{
    Connection, Connections, Coverage, Destination, Direction, Endpoint, GraphEvent, GraphId, Link,
    LinkState, Node, NodeKind, Port,
};

use std::collections::{HashMap, hash_map::Entry};

/// Monotonically increasing connection number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Epoch(pub u64);

/// Backend object serial, scoped to one connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Serial(pub u64);

/// A backend stream address. Each opening gets a separate playback ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StreamId {
    /// Connection that owns the stream.
    pub epoch: Epoch,
    /// Object serial within that connection.
    pub serial: Serial,
}

/// Verbatim backend evidence. None of these fields identifies an opening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Application ID.
    pub id: Option<String>,
    /// Application name.
    pub name: Option<String>,
    /// Process binary.
    pub binary: Option<String>,
    /// Media role, including roles unknown to the consumer.
    pub role: Option<String>,
}

impl Identity {
    /// Capture supplied strings without interpreting them.
    pub fn new(
        id: Option<&str>,
        name: Option<&str>,
        binary: Option<&str>,
        role: Option<&str>,
    ) -> Self {
        Self {
            id: id.map(str::to_owned),
            name: name.map(str::to_owned),
            binary: binary.map(str::to_owned),
            role: role.map(str::to_owned),
        }
    }
}

/// Independently optional measurements in backend channel order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    /// Scalar playback gain, independent of mute and channel levels.
    pub gain: Option<f64>,
    /// Explicit mute state, if supplied.
    pub mute: Option<bool>,
    /// Channel labels in the same order as the channel levels.
    pub map: Option<Vec<String>>,
    /// Per-channel levels without gain or mute applied.
    pub channels: Option<Vec<f64>>,
    /// Reported upper mixing limit, independent of gain.
    pub ceiling: Option<f64>,
    /// Reported lower mixing limit.
    pub floor: Option<f64>,
    /// Whether volumes are locked.
    pub locked: Option<bool>,
    /// Software mute, independent of the ordinary mute.
    pub soft_mute: Option<bool>,
    /// Software channel levels in backend order.
    pub soft_channels: Option<Vec<f64>>,
    /// An input error can coexist with usable individual fields.
    pub invalid: bool,
}

/// Processing state reported by the backend. No state proves audibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeState {
    Creating,
    Suspended,
    Idle,
    Running,
    Error,
    Unknown,
}

/// Ordered input to the playback engine.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A direct graph observation independent of playback visibility.
    Graph(GraphEvent),
    /// Open a stream, possibly before its properties are known.
    Added(StreamId),
    /// Supply or revise the application's evidence.
    Identified(StreamId, Identity),
    /// Replace the current measurements for an opening.
    Props(StreamId, Levels),
    /// Report the node's processing state independently of any measurements.
    State(StreamId, NodeState),
    /// Close one opening.
    Removed(StreamId),
    /// The initial inventory is complete, even if empty.
    Ready,
    /// The connection ended.
    Lost,
    /// The audio inventory may have missed events.
    Gap,
}

impl Levels {
    /// Discard bad measurements independently, preserving channel order and
    /// any backend error. A missing field alone does not indicate an error.
    pub fn validated(&self) -> Self {
        let valid = |value: &f64| value.is_finite() && *value >= 0.0;
        let gain = self.gain.filter(valid);
        let ceiling = self.ceiling.filter(valid);
        let floor = self.floor.filter(valid);
        let count = 1..=64;
        let map = self.map.as_ref().filter(|v| count.contains(&v.len()));
        let validated_channels = |values: &Option<Vec<f64>>| {
            values
                .as_ref()
                .filter(|v| {
                    count.contains(&v.len())
                        && v.iter().all(valid)
                        && self.map.as_ref().is_none_or(|m| m.len() == v.len())
                })
                .cloned()
        };
        let channels = validated_channels(&self.channels);
        let soft_channels = validated_channels(&self.soft_channels);
        let invalid = self.invalid
            || self.map.is_some() != map.is_some()
            || self.gain.is_some() != gain.is_some()
            || self.ceiling.is_some() != ceiling.is_some()
            || self.floor.is_some() != floor.is_some()
            || self.soft_channels.is_some() != soft_channels.is_some()
            || self.channels.is_some() != channels.is_some();
        Self {
            gain,
            ceiling,
            floor,
            locked: self.locked,
            soft_mute: self.soft_mute,
            soft_channels,
            mute: self.mute,
            map: map.cloned(),
            channels,
            invalid,
        }
    }
}

/// Unique for the lifetime of one allocator, including reconnections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpeningId(u64);

impl OpeningId {
    /// A local number for consumers that represent handles as integers.
    pub fn number(self) -> u64 {
        self.0
    }
}

#[derive(Default)]
struct Sequence {
    last: u64,
}

impl Sequence {
    /// Issue a fresh handle, or return None permanently on exhaustion.
    fn allocate(&mut self) -> Option<OpeningId> {
        self.last = self.last.checked_add(1)?;
        Some(OpeningId(self.last))
    }
}

/// For callers managing individual stream lifetimes instead of using Engine.
#[derive(Default)]
pub struct OpeningIds {
    open: HashMap<StreamId, OpeningId>,
    ids: Sequence,
}

impl OpeningIds {
    /// Reuse the current handle or issue a new one unless exhausted.
    pub fn id_for(&mut self, stream: StreamId) -> Option<OpeningId> {
        match self.open.entry(stream) {
            Entry::Occupied(entry) => Some(*entry.get()),
            Entry::Vacant(entry) => Some(*entry.insert(self.ids.allocate()?)),
        }
    }

    /// Retire the handle associated with this address.
    pub fn release(&mut self, stream: StreamId) {
        self.open.remove(&stream);
    }

    /// Retire every handle without resetting the sequence.
    pub fn clear(&mut self) {
        self.open.clear();
    }
}

/// Visibility of the current connection's openings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inventory {
    /// Openings seen so far may be a partial list.
    Discovering,
    /// The list is complete, even when empty.
    Ready,
    /// All handles have been revoked. A new connection is required.
    Lost,
}

/// Most recent Props reception for one opening, including missing values.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    /// Original event number, unchanged by later identification.
    pub received: u64,
    /// Validated measurements in backend order.
    pub levels: Levels,
}

/// Current evidence for one opening. Identity revisions do not rewrite measurements.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// Handle retired on removal, loss or reconnection.
    pub id: OpeningId,
    /// Address assigned by the backend.
    pub stream: StreamId,
    /// Last evidence, absent before the first identification.
    pub identity: Option<Identity>,
    /// Most recent reported state. None until the first state event.
    pub state: Option<NodeState>,
    /// Last reading, absent before the first Props.
    pub measurement: Option<Measurement>,
}

/// An accepted event, owned so a consumer can retain its values after closure.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// Connection that supplied this event.
    pub epoch: Epoch,
    /// Sequence across all accepted events, including repeated measurements.
    pub received: u64,
    /// Present for stream events, including the closing event.
    pub opening: Option<OpeningId>,
    /// Props contains validated fields. A local tracking failure emits Gap.
    pub event: Event,
}

const MAX_OPEN: usize = 256;

/// One ordered source. Apply each event once and share the transition and
/// immutable state with all interested consumers before the next call.
pub struct Engine {
    epoch: Epoch,
    inventory: Inventory,
    received: u64,
    ids: Sequence,
    open: Vec<Opening>,
    graph: graph::Graph,
}

impl Engine {
    /// Start discovery without asserting that the inventory is empty.
    pub fn new(epoch: Epoch) -> Self {
        Self {
            epoch,
            inventory: Inventory::Discovering,
            received: 0,
            ids: Sequence::default(),
            open: Vec::new(),
            graph: graph::Graph::default(),
        }
    }

    /// Current connection, including while lost.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// Number of accepted events across connections.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Whether the current list is authoritative.
    pub fn inventory(&self) -> Inventory {
        self.inventory
    }

    /// In opening order. Only a ready inventory confirms inactivity.
    pub fn openings(&self) -> &[Opening] {
        &self.open
    }

    /// Current opening at this address, even during discovery.
    pub fn opening(&self, stream: StreamId) -> Option<&Opening> {
        self.open.iter().find(|o| o.stream == stream)
    }

    /// Visible direct links for the current opening. Only ready coverage
    /// can confirm that there are no visible links. None means a retired or
    /// unknown opening. Playback inventory readiness is independent.
    pub fn connections(&self, id: OpeningId) -> Option<Connections> {
        self.open
            .iter()
            .any(|o| o.id == id)
            .then(|| self.graph.connections(id))
    }

    /// Revoke all handles and begin discovery only for a newer connection.
    /// This changes the epoch without consuming an event number.
    pub fn reconnect(&mut self, epoch: Epoch) -> bool {
        if epoch.0 <= self.epoch.0 || self.received == u64::MAX {
            return false;
        }
        self.open.clear();
        self.graph = graph::Graph::default();
        self.epoch = epoch;
        self.inventory = Inventory::Discovering;
        true
    }

    /// Ignore stale events and updates for absent streams. Duplicate openings
    /// and exhausted tracking capacity invalidate the entire inventory.
    pub fn apply(&mut self, epoch: Epoch, event: &Event) -> Option<Transition> {
        if epoch != self.epoch || self.inventory == Inventory::Lost {
            return None;
        }
        let received = self.received.checked_add(1)?;
        let (opening, event) = match event {
            Event::Graph(event) => {
                let accepted = self.graph.apply(epoch, &self.open, event)?;
                (None, Event::Graph(accepted))
            }
            Event::Added(stream) => {
                if stream.epoch != epoch {
                    return None;
                }
                match self.add(*stream) {
                    Some(id) => (Some(id), event.clone()),
                    None => (None, Event::Gap),
                }
            }
            Event::Identified(stream, identity) => {
                let current = self.open.iter_mut().find(|o| o.stream == *stream)?;
                current.identity = Some(identity.clone());
                (Some(current.id), event.clone())
            }
            Event::Props(stream, levels) => {
                let current = self.open.iter_mut().find(|o| o.stream == *stream)?;
                let levels = levels.validated();
                current.measurement = Some(Measurement {
                    received,
                    levels: levels.clone(),
                });
                (Some(current.id), Event::Props(*stream, levels))
            }
            Event::State(stream, state) => {
                let current = self.open.iter_mut().find(|o| o.stream == *stream)?;
                current.state = Some(*state);
                (Some(current.id), event.clone())
            }
            Event::Removed(stream) => {
                let index = self.open.iter().position(|o| o.stream == *stream)?;
                let id = self.open.remove(index).id;
                self.graph.close(id);
                (Some(id), event.clone())
            }
            Event::Ready => {
                self.inventory = Inventory::Ready;
                (None, Event::Ready)
            }
            Event::Lost | Event::Gap => (None, event.clone()),
        };
        // Only an accepted event can consume the last number. Report loss
        // instead of silently wrapping or leaving stale handles valid.
        let (opening, event) = if received == u64::MAX {
            (None, Event::Gap)
        } else {
            (opening, event)
        };
        if matches!(event, Event::Gap | Event::Lost) {
            self.open.clear();
            self.graph.lose();
            self.inventory = Inventory::Lost;
        }
        self.received = received;
        Some(Transition {
            epoch,
            received,
            opening,
            event,
        })
    }

    fn add(&mut self, stream: StreamId) -> Option<OpeningId> {
        if self.open.len() >= MAX_OPEN || self.opening(stream).is_some() {
            return None;
        }
        let id = self.ids.allocate()?;
        self.open.push(Opening {
            id,
            stream,
            identity: None,
            measurement: None,
            state: None,
        });
        Some(id)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_ids_preserve_openings_and_never_wrap() {
        let mut ids = OpeningIds {
            ids: Sequence { last: u64::MAX - 1 },
            ..Default::default()
        };
        let stream = StreamId {
            epoch: Epoch(1),
            serial: Serial(1),
        };
        assert_eq!(ids.id_for(stream), Some(OpeningId(u64::MAX)));
        assert_eq!(
            ids.id_for(StreamId {
                serial: Serial(2),
                ..stream
            }),
            None
        );
        assert_eq!(ids.id_for(stream), Some(OpeningId(u64::MAX)));
        ids.clear();
        assert_eq!(ids.id_for(stream), None);
    }

    #[test]
    fn counter_exhaustion_reports_loss_without_reusing_numbers() {
        let epoch = Epoch(1);
        let stream = StreamId {
            epoch,
            serial: Serial(1),
        };
        let mut engine = Engine::new(epoch);
        engine.ids.last = u64::MAX;
        assert_eq!(
            engine.apply(epoch, &Event::Added(stream)).unwrap().event,
            Event::Gap
        );
        assert_eq!(engine.inventory(), Inventory::Lost);

        let mut engine = Engine::new(epoch);
        engine.received = u64::MAX - 2;
        engine.apply(epoch, &Event::Added(stream)).unwrap();
        let stale = StreamId {
            epoch: Epoch(0),
            ..stream
        };
        assert_eq!(engine.apply(epoch, &Event::Removed(stale)), None);
        let loss = engine.apply(epoch, &Event::Ready).unwrap();
        assert_eq!(loss.received, u64::MAX);
        assert_eq!(loss.event, Event::Gap);
        assert!(engine.openings().is_empty());
        assert_eq!(engine.inventory(), Inventory::Lost);
        assert!(!engine.reconnect(Epoch(2)));
    }
}
