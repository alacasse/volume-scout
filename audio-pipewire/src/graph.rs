//! Resolve registry addresses at the PipeWire boundary. Only incarnation IDs
//! leave this module. The engine owns the connections and their current state.

use audio_engine::{
    Direction, Endpoint, Epoch, Event, GraphEvent, GraphId, Link, LinkState, Node, NodeKind, Port,
    Serial, StreamId,
};
use pipewire::{
    self as pw, link::LinkInfoRef, registry::GlobalObject, spa::utils::dict::DictRef,
    types::ObjectType,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_GLOBALS: usize = 16_384;
pub(super) const MAX_PROXIES: usize = 4096;

fn label(value: Option<&str>) -> Option<String> {
    value
        .filter(|v| !v.is_empty() && v.len() <= 1024)
        .map(str::to_owned)
}

fn address(dict: &DictRef, key: &str) -> Option<u32> {
    dict.get(key)?.parse().ok().filter(|id| *id != u32::MAX)
}

fn non_audio(dict: &DictRef) -> bool {
    matches!(
        dict.get("media.type"),
        Some("Video" | "Midi" | "Control" | "Application")
    ) || dict.get("format.dsp").is_some_and(|s| {
        s.split_ascii_whitespace().any(|word| {
            ["video", "midi", "control", "ump"]
                .iter()
                .any(|kind| word.eq_ignore_ascii_case(kind))
        })
    })
}

fn kind(dict: &DictRef) -> Option<NodeKind> {
    match dict.get("media.class") {
        Some("Stream/Output/Audio") => Some(NodeKind::Playback),
        Some("Audio/Sink") => Some(NodeKind::Sink),
        Some(c) if c.starts_with("Audio/Source") => None,
        Some(c) if c.starts_with("Audio/") => Some(NodeKind::Intermediate),
        Some(c)
            if c.starts_with("Stream/")
                || c.starts_with("Video/")
                || c.starts_with("Midi/")
                || c.starts_with("Control/") =>
        {
            None
        }
        _ if non_audio(dict) => None,
        _ => Some(NodeKind::Unknown),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ends {
    source: u32,
    output: u32,
    // An incomplete destination still leaves the source available for
    // coverage. Both input addresses are required before binding a link.
    destination: Option<u32>,
    input: Option<u32>,
}

impl Ends {
    fn read(dict: &DictRef) -> Option<Self> {
        Some(Self {
            source: address(dict, "link.output.node")?,
            output: address(dict, "link.output.port")?,
            destination: address(dict, "link.input.node"),
            input: address(dict, "link.input.port"),
        })
    }

    fn uses(self, global: u32) -> bool {
        self.source == global
            || self.output == global
            || self.destination == Some(global)
            || self.input == Some(global)
    }
}

pub(super) struct Bind {
    pub global: GlobalObject<&'static DictRef>,
    pub id: GraphId,
    ends: Ends,
}

impl Bind {
    pub fn uses(&self, global: u32) -> bool {
        self.global.id == global || self.ends.uses(global)
    }

    pub fn state(&self, info: &LinkInfoRef) -> Option<LinkState> {
        let ends = Ends {
            source: info.output_node_id(),
            output: info.output_port_id(),
            destination: Some(info.input_node_id()),
            input: Some(info.input_port_id()),
        };
        (self.global.id == info.id() && self.ends == ends).then(|| link_state(info.as_raw().state))
    }
}

// LinkInfoRef::state panics for unknown codes and reads the error text.
fn link_state(raw: pw::sys::pw_link_state) -> LinkState {
    match raw {
        pw::sys::pw_link_state_PW_LINK_STATE_ERROR => LinkState::Error,
        pw::sys::pw_link_state_PW_LINK_STATE_UNLINKED => LinkState::Unlinked,
        pw::sys::pw_link_state_PW_LINK_STATE_INIT => LinkState::Init,
        pw::sys::pw_link_state_PW_LINK_STATE_NEGOTIATING => LinkState::Negotiating,
        pw::sys::pw_link_state_PW_LINK_STATE_ALLOCATING => LinkState::Allocating,
        pw::sys::pw_link_state_PW_LINK_STATE_PAUSED => LinkState::Paused,
        pw::sys::pw_link_state_PW_LINK_STATE_ACTIVE => LinkState::Active,
        _ => LinkState::Unknown,
    }
}

enum Object {
    Node(NodeKind),
    Port(GraphId, Direction),
    Link { reported_error: bool, resolved: u64 },
    OtherOutput,
    NonAudioPort,
    // Remember only that an address is outside the playback graph.
    Excluded,
}

enum Pending {
    Port(Option<u32>, Direction, Option<String>),
    Link(Bind),
    Invalid,
}

impl Pending {
    fn uses(&self, global: u32) -> bool {
        match self {
            Self::Port(node, ..) => *node == Some(global),
            Self::Link(bind) => bind.uses(global),
            Self::Invalid => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Registry {
    generation: u64,
    objects: BTreeMap<u32, (GraphId, Object)>,
    pending: BTreeMap<u32, (GraphId, Pending)>,
    serials: BTreeSet<Serial>,
    failed: BTreeMap<u32, (GraphId, Ends)>,
    barrier: Option<i32>,
    discovered: bool,
    partial: bool,
    partial_sources: BTreeSet<GraphId>,
    lost: bool,
}

impl Registry {
    pub fn gap(&mut self, emit: impl FnOnce(GraphEvent)) {
        if !self.lost {
            self.lost = true;
            emit(GraphEvent::Gap);
        }
    }

    pub fn barrier(&mut self, seq: i32) {
        self.barrier = Some(seq);
    }

    pub fn done(&mut self, seq: i32, emit: impl Fn(GraphEvent)) {
        if !self.lost && self.barrier == Some(seq) {
            self.barrier = None;
            self.discovered = true;
            if !self.partial {
                emit(GraphEvent::Ready);
            }
        }
    }

    fn coverage(&mut self, emit: impl Fn(GraphEvent)) {
        let mut sources: BTreeSet<_> = self.failed.values().map(|(source, _)| *source).collect();
        let mut global = false;
        for (_, pending) in self.pending.values() {
            // Input ports do not originate playback connections. Any
            // uncertainty about their owner is counted at each incoming link.
            if matches!(pending, Pending::Port(_, Direction::Input, _)) {
                continue;
            }
            if let Pending::Link(bind) = pending
                && let Some(output) =
                    self.endpoint(bind.ends.source, bind.ends.output, Direction::Output)
            {
                sources.insert(output.node);
            } else {
                global = true;
            }
        }

        // Install every new restriction before releasing old ones. Each
        // individual event may be observed in the caller's queue.
        if global && !self.partial {
            emit(GraphEvent::Partial);
        }
        for &id in sources.difference(&self.partial_sources) {
            emit(GraphEvent::SourcePartial(id));
        }
        for &id in self.partial_sources.difference(&sources) {
            emit(GraphEvent::SourceReady(id));
        }
        if !global && self.partial && self.discovered {
            emit(GraphEvent::Ready);
        }
        self.partial = global;
        self.partial_sources = sources;
    }

    // A delayed callback must not follow a recycled registry address.
    // The generation counter increases on every global announcement.
    fn bound_source(&self, bind: &Bind) -> Option<GraphId> {
        let (id, Object::Link { resolved, .. }) = self.objects.get(&bind.global.id)? else {
            return None;
        };
        let ends = bind.ends;
        if self.lost
            || *id != bind.id
            || [ends.source, ends.output, ends.destination?, ends.input?]
                .iter()
                .any(|key| {
                    self.objects
                        .get(key)
                        .is_none_or(|(id, _)| id.generation > *resolved)
                })
        {
            return None;
        }
        Some(self.objects[&ends.source].0)
    }

    pub fn info(&mut self, bind: &Bind, state: Option<LinkState>, emit: impl Fn(GraphEvent)) {
        if self.bound_source(bind).is_none() {
            return;
        }
        let Some((_, Object::Link { reported_error, .. })) = self.objects.get_mut(&bind.global.id)
        else {
            return;
        };
        let Some(state) = state else {
            return self.gap(emit);
        };
        *reported_error = state == LinkState::Error;
        emit(GraphEvent::State(bind.id, state));
        if self.failed.remove(&bind.global.id).is_some() {
            self.coverage(emit);
        }
    }

    pub fn failed(&mut self, bind: &Bind, emit: impl Fn(GraphEvent)) {
        // PipeWire also reports a resource error for Link.info(Error).
        // This is an observed state, not a failure to observe the link.
        if let Some(source) = self.bound_source(bind)
            && matches!(
                self.objects[&bind.global.id].1,
                Object::Link {
                    reported_error: false,
                    ..
                }
            )
            && self
                .failed
                .insert(bind.global.id, (source, bind.ends))
                .is_none()
        {
            self.coverage(&emit);
            emit(GraphEvent::State(bind.id, LinkState::Unknown));
        }
    }

    pub fn add(
        &mut self,
        epoch: Epoch,
        global: &GlobalObject<&DictRef>,
        emit: impl Fn(GraphEvent),
    ) -> Vec<Bind> {
        if self.lost
            || !matches!(
                global.type_,
                ObjectType::Node | ObjectType::Port | ObjectType::Link
            )
        {
            return vec![];
        }
        let key = global.id;
        if self.objects.len() + self.pending.len() >= MAX_GLOBALS
            || self.objects.contains_key(&key)
            || self.pending.contains_key(&key)
            || self.generation == u64::MAX
        {
            self.gap(emit);
            return vec![];
        }
        self.generation += 1;
        let Some(dict) = global.props else {
            self.gap(emit);
            return vec![];
        };
        let Some(serial) = dict
            .get("object.serial")
            .and_then(|s| s.parse().ok())
            .map(Serial)
        else {
            self.gap(emit);
            return vec![];
        };
        if !self.serials.insert(serial) {
            self.gap(emit);
            return vec![];
        }
        let id = GraphId {
            epoch,
            serial,
            generation: self.generation,
        };
        match global.type_ {
            ObjectType::Node => {
                let object = match kind(dict) {
                    None => Object::Excluded,
                    Some(kind) => {
                        emit(GraphEvent::Node(Node {
                            id,
                            kind,
                            stream: (kind == NodeKind::Playback)
                                .then_some(StreamId { epoch, serial }),
                            name: if kind == NodeKind::Unknown {
                                None
                            } else {
                                label(dict.get("node.description"))
                                    .or_else(|| label(dict.get("node.name")))
                            },
                        }));
                        Object::Node(kind)
                    }
                };
                self.objects.insert(key, (id, object));
            }
            ObjectType::Port
                if matches!(dict.get("port.direction"), Some("control" | "notify"))
                    || non_audio(dict) =>
            {
                self.objects.insert(key, (id, Object::NonAudioPort));
            }
            ObjectType::Port
                if address(dict, "node.id").is_some_and(|node| {
                    matches!(self.objects.get(&node), Some((_, Object::Excluded)))
                }) =>
            {
                self.objects.insert(key, (id, Object::Excluded));
            }
            ObjectType::Port => {
                let pending = match dict.get("port.direction") {
                    Some(direction @ ("out" | "in")) => Pending::Port(
                        address(dict, "node.id"),
                        if direction == "out" {
                            Direction::Output
                        } else {
                            Direction::Input
                        },
                        label(dict.get("audio.channel")),
                    ),
                    _ => Pending::Invalid,
                };
                self.pending.insert(key, (id, pending));
            }
            ObjectType::Link if non_audio(dict) => {
                self.objects.insert(key, (id, Object::Excluded));
            }
            ObjectType::Link => {
                let pending = Ends::read(dict).map_or(Pending::Invalid, |ends| {
                    Pending::Link(Bind {
                        id,
                        ends,
                        // A deferred bind needs no borrowed dictionary or other metadata.
                        global: GlobalObject {
                            id: key,
                            type_: ObjectType::Link,
                            version: global.version,
                            permissions: global.permissions,
                            props: None,
                        },
                    })
                });
                self.pending.insert(key, (id, pending));
            }
            _ => unreachable!(),
        }
        let binds = self.resolve(&emit);
        self.coverage(emit);
        binds
    }

    fn endpoint(&self, node: u32, port: u32, direction: Direction) -> Option<Endpoint> {
        let &(node, Object::Node(_)) = self.objects.get(&node)? else {
            return None;
        };
        let &(port, Object::Port(owner, dir)) = self.objects.get(&port)? else {
            return None;
        };
        (owner == node && dir == direction).then_some(Endpoint { node, port })
    }

    fn resolve(&mut self, emit: impl Fn(GraphEvent)) -> Vec<Bind> {
        // Resolve ports first, even when the link was advertised before both nodes.
        self.pending.retain(|&key, (id, pending)| {
            let Pending::Port(Some(parent), direction, channel) = pending else {
                return true;
            };
            let Some(&(node, ref object)) = self.objects.get(parent) else {
                return true;
            };
            let object = match object {
                Object::Node(NodeKind::Playback) if *direction == Direction::Output => {
                    Object::Port(node, *direction)
                }
                Object::Node(_) if *direction == Direction::Input => Object::Port(node, *direction),
                Object::Node(_) => Object::OtherOutput,
                Object::Excluded => Object::Excluded,
                _ => return true,
            };
            if matches!(object, Object::Port(..)) {
                emit(GraphEvent::Port(Port {
                    id: *id,
                    node,
                    direction: *direction,
                    channel: channel.take(),
                }));
            }
            self.objects.insert(key, (*id, object));
            false
        });
        let mut binds = Vec::new();
        for key in self.pending.keys().copied().collect::<Vec<_>>() {
            let (id, Pending::Link(bind)) = &self.pending[&key] else {
                continue;
            };
            let ends = bind.ends;
            let object = match self.objects.get(&ends.source) {
                // Only a positively non-audio port rules out an audio link.
                // A playback connected to a hidden input stays unresolved.
                _ if [Some(ends.output), ends.input].iter().flatten().any(|key| {
                    matches!(self.objects.get(key), Some((_, Object::NonAudioPort)))
                }) =>
                {
                    Object::Excluded
                }
                Some((_, Object::Node(NodeKind::Playback))) => {
                    let Some(output) = self.endpoint(ends.source, ends.output, Direction::Output)
                    else {
                        continue;
                    };
                    let (Some(destination), Some(port)) = (ends.destination, ends.input) else {
                        continue;
                    };
                    let Some(input) = self.endpoint(destination, port, Direction::Input) else {
                        continue;
                    };
                    emit(GraphEvent::Link(Link {
                        id: *id,
                        output,
                        input,
                    }));
                    Object::Link {
                        reported_error: false,
                        resolved: self.generation,
                    }
                }
                // A playback output port contradicts a non-playback source.
                // Wait for the port even if the link was announced first.
                Some((_, Object::Node(_) | Object::Excluded))
                    if matches!(
                        self.objects.get(&ends.output),
                        Some((_, Object::OtherOutput | Object::Excluded))
                    ) =>
                {
                    Object::Excluded
                }
                _ => continue,
            };
            self.objects.insert(key, (*id, object));
            if let Some((_, Pending::Link(bind))) = self.pending.remove(&key)
                && matches!(self.objects[&key].1, Object::Link { .. })
            {
                binds.push(bind);
            }
        }
        binds
    }

    pub fn remove_global(&mut self, key: u32, stream: Option<StreamId>, emit: impl Fn(Event)) {
        // One registry callback closes the opening and removes its node.
        // Never expose the closing playback with a missing graph source.
        if let Some(stream) = stream {
            emit(Event::Removed(stream));
        }
        self.remove(key, |event| emit(Event::Graph(event)));
    }

    fn remove(&mut self, key: u32, emit: impl Fn(GraphEvent)) {
        if self.lost {
            return;
        }
        // An orphan that has not yet been published must never resolve to a
        // replacement. Published references already name immutable incarnations.
        self.pending.retain(|&global, (id, pending)| {
            if global != key && pending.uses(key) {
                self.objects.insert(global, (*id, Object::Excluded));
                return false;
            }
            true
        });
        if let Some((id, object)) = self.objects.remove(&key) {
            self.serials.remove(&id.serial);
            self.partial_sources.remove(&id);
            // A revoked relation cannot keep unrelated playbacks partial
            // while we wait for the link's own removal.
            self.failed
                .retain(|&link, (_, ends)| link != key && !ends.uses(key));
            if !matches!(
                object,
                Object::Excluded | Object::OtherOutput | Object::NonAudioPort
            ) {
                emit(GraphEvent::Removed(id));
            }
        } else if let Some((id, _)) = self.pending.remove(&key) {
            self.serials.remove(&id.serial);
        }
        self.coverage(emit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_engine::{Coverage, Engine};
    use pipewire::{permissions::PermissionFlags, properties::PropertiesBox};
    use std::cell::RefCell;

    const EPOCH: Epoch = Epoch(1);
    const STREAM: StreamId = StreamId {
        epoch: EPOCH,
        serial: Serial(101),
    };

    #[derive(Default)]
    struct Fixture {
        registry: Registry,
        events: RefCell<Vec<GraphEvent>>,
    }

    impl Fixture {
        fn add(&mut self, id: u32, type_: ObjectType, fields: &[(&str, &str)]) -> Vec<Bind> {
            let mut props = PropertiesBox::new();
            props.insert("object.serial", (id + 100).to_string());
            for &(key, value) in fields {
                props.insert(key, value);
            }
            let global = GlobalObject {
                id,
                type_,
                permissions: PermissionFlags::R,
                version: 3,
                props: Some(props.dict()),
            };
            self.registry
                .add(EPOCH, &global, |event| self.events.borrow_mut().push(event))
        }

        fn remove(&mut self, key: u32) {
            self.registry
                .remove(key, |event| self.events.borrow_mut().push(event));
        }

        fn nodes(&mut self) {
            self.add(
                1,
                ObjectType::Node,
                &[("media.class", "Stream/Output/Audio")],
            );
            self.add(
                2,
                ObjectType::Node,
                &[("media.class", "Audio/Sink"), ("node.name", "HP")],
            );
        }

        fn port(&mut self, id: u32, owner: &str, direction: &str) -> Vec<Bind> {
            self.add(
                id,
                ObjectType::Port,
                &[
                    ("node.id", owner),
                    ("port.direction", direction),
                    ("audio.channel", "FL"),
                ],
            )
        }

        fn link(&mut self) -> Vec<Bind> {
            self.direct(5, "1", "3", "2", "4")
        }

        fn direct(
            &mut self,
            id: u32,
            source: &str,
            out: &str,
            destination: &str,
            input: &str,
        ) -> Vec<Bind> {
            self.add(
                id,
                ObjectType::Link,
                &[
                    ("link.output.node", source),
                    ("link.output.port", out),
                    ("link.input.node", destination),
                    ("link.input.port", input),
                ],
            )
        }

        fn discover(&mut self) {
            self.registry.barrier(12);
            self.registry.done(11, |_| panic!());
            self.registry
                .done(12, |event| self.events.borrow_mut().push(event));
            self.registry.done(12, |_| panic!());
        }

        fn apply(&self, engine: &mut Engine) -> audio_engine::Connections {
            for event in self.events.take() {
                engine.apply(EPOCH, &Event::Graph(event));
            }
            engine
                .connections(engine.opening(STREAM).unwrap().id)
                .unwrap()
        }
    }

    const OTHER: StreamId = StreamId {
        epoch: EPOCH,
        serial: Serial(110),
    };

    fn pair() -> (Fixture, Engine) {
        let mut f = Fixture::default();
        let mut engine = Engine::new(EPOCH);
        for stream in [STREAM, OTHER] {
            let identity = audio_engine::Identity::new(Some("same"), Some("Player"), None, None);
            let levels = audio_engine::Levels {
                gain: Some(0.5),
                ceiling: Some(10.0),
                ..Default::default()
            };
            for event in [
                Event::Added(stream),
                Event::Identified(stream, identity),
                Event::Props(stream, levels),
            ] {
                engine.apply(EPOCH, &event).unwrap();
            }
        }
        engine.apply(EPOCH, &Event::Ready).unwrap();
        f.nodes();
        f.add(
            10,
            ObjectType::Node,
            &[("media.class", "Stream/Output/Audio")],
        );
        f.port(3, "1", "out");
        f.port(4, "2", "in");
        f.port(11, "10", "out");
        f.apply(&mut engine);
        (f, engine)
    }

    fn other(engine: &Engine) -> audio_engine::Connections {
        engine
            .connections(engine.opening(OTHER).unwrap().id)
            .unwrap()
    }

    #[test]
    fn a_single_removal_closes_the_opening_before_retiring_its_node() {
        for interrupted in [false, true] {
            let (mut f, mut engine) = pair();
            f.link();
            f.direct(12, "10", "11", "2", "4");
            f.discover();
            assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
            let original = other(&engine);
            let opening = engine.opening(STREAM).unwrap().id;
            let node = f.registry.objects[&1].0;
            if interrupted {
                f.direct(13, "1", "3", "22", "23");
                assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
                assert_eq!(other(&engine), original);
            }
            let events = RefCell::new(Vec::new());
            f.registry
                .remove_global(1, Some(STREAM), |event| events.borrow_mut().push(event));
            let events = events.into_inner();
            assert_eq!(
                events,
                [
                    Event::Removed(STREAM),
                    Event::Graph(GraphEvent::Removed(node))
                ]
            );
            let before = engine.received();
            for (index, event) in events.iter().enumerate() {
                let transition = engine.apply(EPOCH, event).unwrap();
                assert_eq!(transition.received, before + index as u64 + 1);
                assert_eq!(transition.opening, (index == 0).then_some(opening));
                assert!(engine.connections(opening).is_none());
                assert_eq!(other(&engine), original);
            }
            assert!(engine.apply(EPOCH, &events[1]).is_none());
        }
    }

    #[test]
    fn hidden_input_does_not_interrupt_another_opening_of_the_same_app() {
        let (mut f, mut engine) = pair();
        let original = engine.openings().to_vec();
        f.discover();
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        f.add(
            6,
            ObjectType::Node,
            &[("media.class", "Stream/Input/Audio")],
        );
        f.port(7, "6", "in");
        assert!(f.direct(8, "1", "3", "6", "7").is_empty());
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        assert_eq!(other(&engine).coverage, Coverage::Ready);
        let b = f.direct(12, "10", "11", "2", "4");
        f.registry.info(&b[0], Some(LinkState::Active), |event| {
            f.events.borrow_mut().push(event)
        });
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        let view = other(&engine);
        assert_eq!(view.coverage, Coverage::Ready);
        assert_eq!(view.destinations[0].links[0].state, LinkState::Active);
        f.remove(8);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        assert_eq!(other(&engine), view);
        assert_eq!(engine.openings(), original);
        assert_eq!(engine.inventory(), audio_engine::Inventory::Ready);
    }

    #[test]
    fn incomplete_input_keeps_the_proven_source_even_when_its_port_arrives_first() {
        let (mut f, mut engine) = pair();
        f.discover();
        f.apply(&mut engine);
        assert!(f.direct(20, "1", "3", "22", "23").is_empty());
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        assert_eq!(other(&engine).coverage, Coverage::Ready);
        f.port(23, "22", "in");
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        assert_eq!(other(&engine).coverage, Coverage::Ready);
        f.remove(20);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        f.remove(23);
        f.add(23, ObjectType::Port, &[("port.direction", "in")]);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        for input in [("link.input.node", "22"), ("link.input.port", "23")] {
            let binds = f.add(
                20,
                ObjectType::Link,
                &[("link.output.node", "1"), ("link.output.port", "3"), input],
            );
            assert!(binds.is_empty());
            assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
            assert_eq!(other(&engine).coverage, Coverage::Ready);
            f.remove(20);
            assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        }
    }

    #[test]
    fn global_and_source_uncertainty_switch_without_ready_windows() {
        let (mut f, mut engine) = pair();
        f.discover();
        f.apply(&mut engine);
        // The output port itself has not arrived yet, so either playback
        // could be involved. Only a matching owner and direction prove A.
        assert!(f.direct(20, "1", "21", "22", "23").is_empty());
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        assert_eq!(other(&engine).coverage, Coverage::Partial);
        f.port(21, "1", "out");
        let a = f.registry.objects[&1].0;
        let events = f.events.take();
        assert!(
            matches!(events.as_slice(), [GraphEvent::Port(_), GraphEvent::SourcePartial(id), GraphEvent::Ready] if *id == a)
        );
        for event in events {
            engine.apply(EPOCH, &Event::Graph(event)).unwrap();
            assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        }
        assert_eq!(other(&engine).coverage, Coverage::Ready);
        // A different link claims A as source but names B's port.
        assert!(f.direct(24, "1", "11", "2", "4").is_empty());
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        assert_eq!(other(&engine).coverage, Coverage::Partial);
        f.remove(20);
        assert_eq!(f.events.borrow().as_slice(), [GraphEvent::SourceReady(a)]);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        assert_eq!(other(&engine).coverage, Coverage::Partial);
        f.remove(24);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        assert_eq!(other(&engine).coverage, Coverage::Ready);
    }

    #[test]
    fn simultaneous_failures_clear_per_source_and_late_callbacks_cannot_follow_reuse() {
        let (mut f, mut engine) = pair();
        let first = f.link();
        let second = f.direct(15, "1", "3", "2", "4");
        let b = f.direct(16, "10", "11", "2", "4");
        let emit = |event| f.events.borrow_mut().push(event);
        f.registry.failed(&first[0], emit);
        f.registry.failed(&second[0], emit);
        f.registry.info(&b[0], Some(LinkState::Error), emit);
        f.registry.failed(&b[0], emit);
        f.apply(&mut engine);
        assert_eq!(other(&engine).coverage, Coverage::Discovering);
        f.discover();
        let partial = f.apply(&mut engine);
        assert_eq!(partial.coverage, Coverage::Partial);
        assert_eq!(partial.destinations[0].links.len(), 2);
        assert_eq!(other(&engine).coverage, Coverage::Ready);
        assert_eq!(
            other(&engine).destinations[0].links[0].state,
            LinkState::Error
        );
        f.registry.info(&first[0], Some(LinkState::Active), |e| {
            f.events.borrow_mut().push(e)
        });
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        f.remove(15);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        f.registry
            .failed(&first[0], |e| f.events.borrow_mut().push(e));
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        f.remove(3);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        f.port(3, "10", "out");
        f.apply(&mut engine);
        f.registry.failed(&first[0], |_| panic!("retired bind"));
        f.registry.info(&first[0], Some(LinkState::Paused), |_| {
            panic!("retired info")
        });
        assert_eq!(other(&engine).coverage, Coverage::Ready);
    }

    #[test]
    fn pending_link_resolves_by_global_port_and_survives_unknown_state() {
        let mut f = Fixture::default();
        let mut engine = Engine::new(EPOCH);
        engine.apply(EPOCH, &Event::Added(STREAM));
        assert!(f.link().is_empty());
        f.port(3, "1", "out");
        f.nodes();
        f.discover();
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
        let binds = f.port(4, "2", "in");
        assert_eq!(binds.len(), 1);
        let bind = &binds[0];
        assert_eq!(bind.global.id, 5);
        assert!(bind.global.props.is_none());
        let view = f.apply(&mut engine);
        assert_eq!(view.coverage, Coverage::Ready);
        assert_eq!(view.destinations[0].node.name.as_deref(), Some("HP"));
        let edge = &view.destinations[0].links[0];
        assert_eq!(edge.state, LinkState::Unknown);
        assert_eq!(edge.link.id, bind.id);
        assert_eq!(edge.output.id.serial, Serial(103));
        assert_eq!(edge.input.channel.as_deref(), Some("FL"));
        f.events
            .borrow_mut()
            .push(GraphEvent::State(bind.id, LinkState::Active));
        assert_eq!(
            f.apply(&mut engine).destinations[0].links[0].state,
            LinkState::Active
        );
        f.registry
            .failed(bind, |event| f.events.borrow_mut().push(event));
        let view = f.apply(&mut engine);
        assert_eq!(view.coverage, Coverage::Partial);
        assert_eq!(view.destinations[0].links[0].state, LinkState::Unknown);
        f.remove(5);
        assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
        f.link();
        f.remove(5);
        assert!(!f.events.borrow().contains(&GraphEvent::Partial));
    }

    #[test]
    fn unplug_before_link_removal_never_retargets_old_or_pending_links() {
        for resolved in [false, true] {
            let mut f = Fixture::default();
            let mut engine = Engine::new(EPOCH);
            engine.apply(EPOCH, &Event::Added(STREAM));
            f.nodes();
            f.port(3, "1", "out");
            if resolved {
                f.port(4, "2", "in");
            }
            let previous = f.link();
            f.discover();
            let first = f.apply(&mut engine);
            assert_eq!(first.destinations.len(), usize::from(resolved));
            f.remove(2);
            assert!(f.apply(&mut engine).destinations.is_empty());
            if resolved {
                f.remove(4);
            }
            f.add(2, ObjectType::Node, &[("media.class", "Audio/Sink")]);
            assert!(f.port(4, "2", "in").is_empty());
            if resolved {
                f.events
                    .borrow_mut()
                    .push(GraphEvent::State(previous[0].id, LinkState::Active));
            }
            let unresolved = f.apply(&mut engine);
            assert_eq!(unresolved.coverage, Coverage::Ready);
            assert!(unresolved.destinations.is_empty());
            f.remove(5);
            assert_eq!(f.apply(&mut engine).coverage, Coverage::Ready);
            let new = f.link();
            assert_eq!(new.len(), 1);
            if resolved {
                assert!(new[0].id.generation > previous[0].id.generation);
                assert_eq!(new[0].id.serial, previous[0].id.serial);
            }
            assert_eq!(f.apply(&mut engine).destinations.len(), 1);
        }
    }

    #[test]
    fn controls_capture_and_non_audio_are_not_unresolved_playback_links() {
        let mut f = Fixture::default();
        for (id, class) in [
            (11, "Stream/Input/Audio"),
            (12, "Audio/Source"),
            (13, "Stream/Output/Video"),
            (14, "Video/Source"),
        ] {
            f.add(
                id,
                ObjectType::Node,
                &[("media.class", class), ("node.name", "unrelated")],
            );
        }
        assert!(f.events.take().is_empty());
        f.nodes();
        f.events.take();
        f.port(3, "1", "notify");
        f.port(4, "2", "control");
        f.add(
            6,
            ObjectType::Port,
            &[
                ("node.id", "2"),
                ("port.direction", "in"),
                ("format.dsp", "8 bit raw midi"),
            ],
        );
        f.port(7, "11", "in");
        f.add(
            8,
            ObjectType::Port,
            &[
                ("node.id", "999"),
                ("port.direction", "in"),
                ("format.dsp", "32 bit raw UMP"),
            ],
        );
        assert!(f.link().is_empty());
        f.discover();
        assert_eq!(f.events.take(), [GraphEvent::Ready]);
        f.remove(5);
        f.remove(3);
        f.remove(4);
        f.port(3, "1", "out");
        f.port(4, "2", "out");
        assert!(f.link().is_empty());
        assert!(
            f.events
                .take()
                .contains(&GraphEvent::SourcePartial(f.registry.objects[&1].0))
        );
    }

    #[test]
    fn hidden_audio_input_keeps_visible_links_and_prevents_a_false_empty_result() {
        for visible in [false, true] {
            let mut f = Fixture::default();
            let mut engine = Engine::new(EPOCH);
            engine.apply(EPOCH, &Event::Added(STREAM));
            f.nodes();
            f.port(3, "1", "out");
            if visible {
                f.port(4, "2", "in");
                assert_eq!(f.link().len(), 1);
            }
            f.discover();
            let before = f.apply(&mut engine);
            assert_eq!(before.coverage, Coverage::Ready);
            assert_eq!(before.destinations.len(), usize::from(visible));
            f.add(
                6,
                ObjectType::Node,
                &[
                    ("media.class", "Stream/Input/Audio"),
                    ("node.name", "hidden"),
                ],
            );
            f.port(7, "6", "in");
            assert!(f.events.take().is_empty());
            let hidden = |f: &mut Fixture| {
                f.add(
                    8,
                    ObjectType::Link,
                    &[
                        ("link.output.node", "1"),
                        ("link.output.port", "3"),
                        ("link.input.node", "6"),
                        ("link.input.port", "7"),
                    ],
                )
            };
            assert!(hidden(&mut f).is_empty());
            assert_eq!(
                *f.events.borrow(),
                [GraphEvent::SourcePartial(f.registry.objects[&1].0)]
            );
            let partial = f.apply(&mut engine);
            assert_eq!(partial.coverage, Coverage::Partial);
            assert_eq!(partial.destinations, before.destinations);
            f.remove(8);
            assert_eq!(f.apply(&mut engine), before);
            assert!(hidden(&mut f).is_empty());
            assert_eq!(f.apply(&mut engine).coverage, Coverage::Partial);
            f.remove(6);
            assert_eq!(f.apply(&mut engine), before);
            f.add(6, ObjectType::Node, &[("media.class", "Audio/Sink")]);
            f.remove(7);
            assert!(f.port(7, "6", "in").is_empty());
            assert_eq!(f.apply(&mut engine), before);
        }
    }

    #[test]
    fn a_non_playback_source_cannot_hide_a_contradictory_playback_port() {
        for port_first in [false, true] {
            let mut f = Fixture::default();
            f.nodes();
            f.add(6, ObjectType::Node, &[("media.class", "Audio/Filter")]);
            f.port(4, "2", "in");
            if port_first {
                f.port(3, "1", "out");
            }
            f.discover();
            f.events.take();
            let link = |f: &mut Fixture| {
                f.add(
                    8,
                    ObjectType::Link,
                    &[
                        ("link.output.node", "6"),
                        ("link.output.port", "3"),
                        ("link.input.node", "2"),
                        ("link.input.port", "4"),
                    ],
                )
            };
            assert!(link(&mut f).is_empty());
            if !port_first {
                assert!(f.port(3, "1", "out").is_empty());
            }
            let events = f.events.take();
            assert!(events.contains(&GraphEvent::Partial));
            assert!(!events.contains(&GraphEvent::Ready));
            f.remove(8);
            assert_eq!(f.events.take(), [GraphEvent::Ready]);
            f.remove(3);
            f.port(3, "6", "out");
            f.events.take();
            assert!(link(&mut f).is_empty());
            assert!(f.events.take().is_empty());
        }
    }

    #[test]
    fn link_error_then_resource_error_preserves_the_observation_and_recovers() {
        let mut f = Fixture::default();
        f.nodes();
        f.port(3, "1", "out");
        f.port(4, "2", "in");
        let binds = f.link();
        let bind = &binds[0];
        let source = f.registry.objects[&1].0;
        f.discover();
        f.events.take();
        let emit = |event| f.events.borrow_mut().push(event);
        f.registry.info(bind, Some(LinkState::Error), emit);
        f.registry.failed(bind, emit);
        f.registry.info(bind, Some(LinkState::Paused), emit);
        assert_eq!(
            f.events.take(),
            [
                GraphEvent::State(bind.id, LinkState::Error),
                GraphEvent::State(bind.id, LinkState::Paused),
            ]
        );
        f.registry.failed(bind, emit);
        f.registry.info(bind, Some(LinkState::Active), emit);
        assert_eq!(
            f.events.take(),
            [
                GraphEvent::SourcePartial(source),
                GraphEvent::State(bind.id, LinkState::Unknown),
                GraphEvent::State(bind.id, LinkState::Active),
                GraphEvent::SourceReady(source),
            ]
        );
        f.registry.failed(bind, emit);
        f.events.take();
        f.remove(2);
        assert!(matches!(
            f.events.take().as_slice(),
            [GraphEvent::Removed(_), GraphEvent::SourceReady(id)] if *id == source
        ));
    }

    #[test]
    fn graph_overflow_is_terminal_and_state_decoding_does_not_read_error_text() {
        let mut f = Fixture::default();
        f.registry.generation = u64::MAX;
        f.nodes();
        f.discover();
        assert_eq!(f.events.take(), [GraphEvent::Gap]);
        assert_eq!(
            link_state(pw::sys::pw_link_state_PW_LINK_STATE_ERROR),
            LinkState::Error
        );
        assert_eq!(
            link_state(pw::sys::pw_link_state_PW_LINK_STATE_ACTIVE),
            LinkState::Active
        );
        assert_eq!(link_state(999), LinkState::Unknown);
    }
}
