use crate::{
    Message,
    graph::{self, Bind},
    props,
};
use audio_engine::{Epoch, Event, GraphEvent, Identity, NodeState, Serial, StreamId};
use pipewire::{
    self as pw,
    context::ContextRc,
    core::{CoreRc, PW_ID_CORE},
    link::{Link, LinkListener},
    main_loop::MainLoopRc,
    node::{Node, NodeChangeMask, NodeListener},
    proxy::ProxyT,
    registry::{GlobalObject, RegistryRc},
    spa::{param::ParamType, utils::dict::DictRef},
    types::ObjectType,
};
use std::{cell::RefCell, collections::HashMap, os::unix::net::UnixStream, rc::Rc, time::Duration};

// Read only the numeric state. NodeInfoRef::state also dereferences the
// backend error string and panics for state codes unknown to the binding.
pub(super) fn node_state(raw: pw::sys::pw_node_state) -> NodeState {
    match raw {
        pw::sys::pw_node_state_PW_NODE_STATE_CREATING => NodeState::Creating,
        pw::sys::pw_node_state_PW_NODE_STATE_SUSPENDED => NodeState::Suspended,
        pw::sys::pw_node_state_PW_NODE_STATE_IDLE => NodeState::Idle,
        pw::sys::pw_node_state_PW_NODE_STATE_RUNNING => NodeState::Running,
        pw::sys::pw_node_state_PW_NODE_STATE_ERROR => NodeState::Error,
        _ => NodeState::Unknown,
    }
}

// Listeners must be dropped before their respective proxies.
struct Opening {
    stream: StreamId,
    _listener: NodeListener,
    node: Rc<Node>,
}

// Core errors name a *local proxy*, not a registry global or object.serial.
// A retired proxy is kept alive without listeners until the server has
// processed its bind. Both types share one address space: if PipeWire
// recycles a local ID, the new binding replaces its previous attribution.
pub(super) enum Target<T> {
    Link(Watch),
    Binding,
    Measuring {
        stream: StreamId,
        awaiting_reply: bool,
    },
    Retired {
        until: i32,
        awaiting_reply: bool,
        _proxy: T,
    },
}

impl<T> Target<T> {
    pub(super) fn retire(&mut self, until: i32, proxy: T) {
        let awaiting_reply = matches!(
            self,
            Self::Measuring {
                awaiting_reply: true,
                ..
            }
        );
        *self = Self::Retired {
            until,
            awaiting_reply,
            _proxy: proxy,
        };
    }
}

pub(super) type Targets<T> = HashMap<u32, Target<T>>;

pub(super) fn classify<T>(
    targets: &mut Targets<T>,
    id: u32,
    result: i32,
    message: &str,
) -> Option<Event> {
    use std::io::{Error, ErrorKind};
    let kind = Error::from_raw_os_error(result.saturating_neg()).kind();
    if id == PW_ID_CORE {
        // pipewire-rs 0.9 discards subscribe_params' sequence. PipeWire
        // 1.6.12 (module-protocol-native.c, process_messages) reports a
        // vanished resource on the core itself. Accept exactly one such
        // reply for a pending subscription between global_remove and sync.
        // Different diagnostics or opcodes must still fail closed.
        if kind == ErrorKind::NotFound {
            for (proxy, target) in targets {
                if let Target::Retired { awaiting_reply, .. } = target
                    && *awaiting_reply
                    && message
                        == format!(
                            "unknown resource {proxy} op:{}",
                            pw::sys::PW_NODE_METHOD_SUBSCRIBE_PARAMS
                        )
                {
                    *awaiting_reply = false;
                    return None;
                }
            }
        }
        return Some(Event::Lost);
    }
    match (targets.get_mut(&id), kind) {
        (
            Some(Target::Measuring {
                stream,
                awaiting_reply,
            }),
            ErrorKind::NotFound | ErrorKind::Unsupported | ErrorKind::PermissionDenied,
        ) => {
            // The only request made on a bound node is the Props subscription.
            *awaiting_reply = false;
            Some(Event::Props(*stream, Default::default()))
        }
        (
            Some(Target::Retired { awaiting_reply, .. }),
            ErrorKind::NotFound | ErrorKind::StaleNetworkFileHandle,
        ) => {
            *awaiting_reply = false;
            None
        }
        _ => Some(Event::Gap),
    }
}

// Keep graph proxy errors separate from node subscription failures. A
// listener is detached as soon as either endpoint or the link disappears.
pub(super) struct Watch {
    bind: Rc<Bind>,
    listener: Option<LinkListener>,
    _proxy: Link,
    until: Option<i32>,
}

#[derive(Clone)]
struct Sink {
    epoch: Epoch,
    send: Rc<dyn Fn(Message)>,
    targets: Rc<RefCell<Targets<Rc<Node>>>>,
    graph: Rc<RefCell<graph::Registry>>,
}

impl Sink {
    fn audio(&self, event: Event) {
        (self.send)(Message::Audio(self.epoch, event));
    }

    fn subscribe(
        &self,
        registry: &RegistryRc,
        global: &GlobalObject<&DictRef>,
        serial: Serial,
    ) -> Result<Opening, pw::Error> {
        let stream = StreamId {
            epoch: self.epoch,
            serial,
        };
        self.audio(Event::Added(stream));
        let node = Rc::new(registry.bind::<Node, _>(global)?);
        let proxy = node.upcast_ref().id();
        self.targets.borrow_mut().insert(proxy, Target::Binding);
        let weak = Rc::downgrade(&node);
        let info = self.clone();
        let params = self.clone();
        let listener = node
            .add_listener_local()
            .info(move |node| {
                if node.change_mask().contains(NodeChangeMask::PROPS) {
                    let prop = |key| node.props()?.get(key);
                    let identity = Identity::new(
                        prop("application.id"),
                        prop("application.name"),
                        prop("application.process.binary"),
                        prop("media.role"),
                    );
                    info.audio(Event::Identified(stream, identity));
                }
                if node.change_mask().contains(NodeChangeMask::STATE) {
                    info.audio(Event::State(stream, node_state(node.as_raw().state)));
                }
                // Sending a request before a successful bind can turn an
                // ordinary removal race into an unknown-resource core error.
                let binding = matches!(info.targets.borrow().get(&proxy), Some(Target::Binding));
                if binding && let Some(node) = weak.upgrade() {
                    info.targets.borrow_mut().insert(
                        proxy,
                        Target::Measuring {
                            stream,
                            awaiting_reply: true,
                        },
                    );
                    node.subscribe_params(&[ParamType::Props]);
                }
            })
            .param(move |_, id, index, next, pod| {
                if id == ParamType::Props {
                    if let Some(Target::Measuring { awaiting_reply, .. }) =
                        params.targets.borrow_mut().get_mut(&proxy)
                    {
                        *awaiting_reply = false;
                    }
                    if let Some(levels) = props::measurement(index, next, pod) {
                        params.audio(Event::Props(stream, levels));
                    }
                }
            })
            .register();
        Ok(Opening {
            stream,
            _listener: listener,
            node,
        })
    }

    fn graph(&self, event: GraphEvent) {
        self.audio(Event::Graph(event));
    }

    fn watch(&self, registry: &RegistryRc, bind: Bind) {
        if self.targets.borrow().len() >= graph::MAX_PROXIES {
            return self.graph.borrow_mut().gap(|event| self.graph(event));
        }
        let Ok(link) = registry.bind::<Link, _>(&bind.global) else {
            return self
                .graph
                .borrow_mut()
                .failed(&bind, |event| self.graph(event));
        };
        let proxy = link.upcast_ref().id();
        let bind = Rc::new(bind);
        // Do not capture the map that owns this listener.
        let expected = bind.clone();
        let graph = self.graph.clone();
        let send = self.send.clone();
        let epoch = self.epoch;
        let listener = link
            .add_listener_local()
            .info(move |info| {
                graph
                    .borrow_mut()
                    .info(&expected, expected.state(info), |event| {
                        send(Message::Audio(epoch, Event::Graph(event)));
                    });
            })
            .register();
        self.targets.borrow_mut().insert(
            proxy,
            Target::Link(Watch {
                bind,
                listener: Some(listener),
                _proxy: link,
                until: None,
            }),
        );
    }

    fn unwatch(&self, global: u32, sync: impl FnOnce() -> Option<i32>) {
        let mut targets = self.targets.borrow_mut();
        let mut retired = targets
            .values_mut()
            .filter_map(|target| match target {
                Target::Link(w) if w.listener.is_some() && w.bind.uses(global) => Some(w),
                _ => None,
            })
            .peekable();
        if retired.peek().is_none() {
            return;
        }
        let until = sync();
        for watch in retired {
            watch.listener = None;
            watch.until = until;
        }
        if until.is_none() {
            self.graph.borrow_mut().gap(|event| self.graph(event));
        }
    }

    fn error(&self, id: u32, result: i32, message: &str) {
        if id != PW_ID_CORE
            && let Some(Target::Link(watch)) = self.targets.borrow().get(&id)
        {
            if watch.listener.is_some() {
                self.graph
                    .borrow_mut()
                    .failed(&watch.bind, |event| self.graph(event));
            }
            return;
        }
        if let Some(event) = classify(&mut self.targets.borrow_mut(), id, result, message) {
            self.audio(event);
        }
    }

    fn listen(&self, registry: &RegistryRc, core: &CoreRc) -> pw::registry::Listener {
        let openings = Rc::new(RefCell::new(HashMap::new()));
        let closing = openings.clone();
        let added = self.clone();
        let removed = self.clone();
        let weak = registry.downgrade();
        let core = core.downgrade();
        registry
            .add_listener_local()
            .global(move |global| {
                let Some(registry) = weak.upgrade() else {
                    return added.audio(Event::Gap);
                };
                if global.type_ == ObjectType::Node {
                    let Some(dict) = global.props else {
                        return added.audio(Event::Gap);
                    };
                    if dict.get("media.class") == Some("Stream/Output/Audio") {
                        let Some(serial) = dict.get("object.serial").and_then(|s| s.parse().ok())
                        else {
                            return added.audio(Event::Gap);
                        };
                        let mut open = openings.borrow_mut();
                        if open.contains_key(&global.id) || open.len() >= 256 {
                            return added.audio(Event::Gap);
                        }
                        let Ok(opening) = added.subscribe(&registry, global, Serial(serial)) else {
                            return added.audio(Event::Gap);
                        };
                        open.insert(global.id, opening);
                    }
                }
                let binds = added
                    .graph
                    .borrow_mut()
                    .add(added.epoch, global, |event| added.graph(event));
                for bind in binds {
                    added.watch(&registry, bind);
                }
            })
            .global_remove(move |id| {
                let opening = closing.borrow_mut().remove(&id);
                removed.graph.borrow_mut().remove_global(
                    id,
                    opening.as_ref().map(|o| o.stream),
                    |event| removed.audio(event),
                );
                removed.unwatch(id, || core.upgrade()?.sync(0).ok().map(|seq| seq.raw()));
                if let Some(opening) = opening {
                    let Some(sync) = core.upgrade().and_then(|c| c.sync(0).ok()) else {
                        return removed.audio(Event::Gap);
                    };
                    let proxy = opening.node.upcast_ref().id();
                    if let Some(target) = removed.targets.borrow_mut().get_mut(&proxy) {
                        target.retire(sync.raw(), opening.node);
                    } else {
                        removed.audio(Event::Gap);
                    }
                }
            })
            .register()
    }
}

// Sync the registry, initial binds and then subscriptions. Later openings are already
// in reception order and count even if their own Props arrive after Ready.
pub(super) enum Discovery {
    Registry(Epoch, i32),
    Bindings(Epoch, i32),
    Subscriptions(Epoch, i32),
    Ready,
}

impl Discovery {
    pub(super) fn done(
        &mut self,
        epoch: Epoch,
        seq: i32,
        sync: impl FnOnce() -> Result<i32, pw::Error>,
    ) -> Option<Event> {
        match *self {
            Self::Registry(owner, expected) | Self::Bindings(owner, expected)
                if epoch == owner && seq == expected =>
            {
                let Ok(next) = sync() else {
                    return Some(Event::Gap);
                };
                *self = if matches!(self, Self::Registry(..)) {
                    Self::Bindings(epoch, next)
                } else {
                    Self::Subscriptions(epoch, next)
                };
                None
            }
            Self::Subscriptions(owner, expected) if epoch == owner && seq == expected => {
                *self = Self::Ready;
                Some(Event::Ready)
            }
            _ => None,
        }
    }
}

/// Owns the listeners, proxies and event loop for one socket.
pub struct Connection {
    _registry_listener: pw::registry::Listener,
    _registry: RegistryRc,
    _core_listener: pw::core::Listener,
    sink: Sink, // Drop retired proxies before the core as well.
    core: CoreRc,
    main_loop: MainLoopRc,
    discovery: Discovery,
}

// SPA returns a negative errno on failure. An interrupted wait says nothing
// about the connection. Let the owner drain callbacks and check its deadline.
pub(super) fn iteration_event(result: i32) -> Option<Event> {
    use std::io::{Error, ErrorKind};
    if result < 0
        && Error::from_raw_os_error(result.saturating_neg()).kind() != ErrorKind::Interrupted
    {
        Some(Event::Lost)
    } else {
        None
    }
}

impl Connection {
    /// Start discovery. The callback runs on the owner thread and should
    /// only enqueue the message, without blocking or reentering PipeWire.
    pub fn new(
        socket: UnixStream,
        epoch: Epoch,
        send: impl Fn(Message) + 'static,
    ) -> Result<Self, pw::Error> {
        socket
            .set_nonblocking(true)
            .map_err(|_| pw::Error::CreationFailed)?;
        let main_loop = MainLoopRc::new(None)?;
        let context = ContextRc::new(&main_loop, None)?;
        let core = context.connect_fd_rc(socket.into(), None)?;
        let sink = Sink {
            epoch,
            send: Rc::new(send),
            targets: Default::default(),
            graph: Default::default(),
        };
        let done = sink.clone();
        let error = sink.clone();
        let core_listener = core
            .add_listener_local()
            .done(move |id, seq| {
                if id == PW_ID_CORE {
                    done.targets.borrow_mut().retain(|_, target| match target {
                        Target::Retired { until, .. } => *until != seq.raw(),
                        Target::Link(watch) => watch.until != Some(seq.raw()),
                        _ => true,
                    });
                    (done.send)(Message::Done(epoch, seq.raw()));
                    // Queue graph readiness here, before later callbacks in
                    // the same dispatch can change resolution or coverage.
                    done.graph
                        .borrow_mut()
                        .done(seq.raw(), |event| done.graph(event));
                }
            })
            .error(move |id, _, result, message| {
                error.error(id, result, message);
            })
            .register();
        let registry = core.get_registry_rc()?;
        let registry_listener = sink.listen(&registry, &core);
        let discovery = Discovery::Registry(epoch, core.sync(0)?.raw());
        Ok(Self {
            _registry_listener: registry_listener,
            _registry: registry,
            _core_listener: core_listener,
            core,
            main_loop,
            sink,
            discovery,
        })
    }

    /// Dispatch callbacks for one iteration, waiting up to `wait` when idle.
    pub fn iterate(&self, wait: Duration) {
        if let Some(event) = iteration_event(self.main_loop.loop_().iterate(wait)) {
            self.sink.audio(event);
        }
    }

    /// Advance discovery on a matching reply. A stale reply cannot advance
    /// a new connection even when its sequence number is reused.
    pub fn done(&mut self, epoch: Epoch, seq: i32) -> Option<Event> {
        let event = self
            .discovery
            .done(epoch, seq, || self.core.sync(0).map(|s| s.raw()));
        if let Discovery::Subscriptions(owner, expected) = self.discovery
            && owner == epoch
        {
            self.sink.graph.borrow_mut().barrier(expected);
        }
        event
    }
}
