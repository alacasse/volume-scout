//! The connection owner drives these phases between dispatches, never from
//! a callback. Every wait continues servicing the graph and publishing views.
use super::*;
use crate::{local, session::Command};
use async_channel::{Receiver, TryRecvError};
use pw::spa::{
    pod::{Property, object, serialize::PodSerializer},
    utils::SpaTypes,
};
use std::io::Cursor;

type Check<T> = Result<T, ()>;

fn unity() -> Check<Vec<u8>> {
    let obj = object!(
        SpaTypes::ObjectParamProps,
        ParamType::Props,
        Property::new(SPA_PROP_volume, Value::Float(1.))
    );
    Ok(
        PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj))
            .map_err(|_| ())?
            .0
            .into_inner(),
    )
}

#[derive(Default)]
pub(crate) struct Temporary {
    label: String,
    id: Option<StreamId>,
    identity: Option<Identity>,
    levels: Levels,
    pinned: bool,
    sent: bool,
    removed: bool,
    invalid: bool,
}
impl Temporary {
    pub fn intercept(&mut self, event: &Event, model: &mut Model) -> bool {
        match event {
            Event::Identified(id, i)
                if self.id == Some(*id) || i.label.as_ref() == Some(&self.label) =>
            {
                if self.id.is_none() {
                    self.invalid |= !model.reserve(*id);
                    self.id = Some(*id);
                    self.identity = Some(i.clone());
                }
                self.invalid |= self.id != Some(*id) || self.identity.as_ref() != Some(i);
            }
            Event::Props(id, l) if self.id == Some(*id) => {
                self.invalid |= self.pinned && !self.sent && self.levels != *l;
                self.levels = l.clone();
            }
            Event::Removed(id) if self.id == Some(*id) => {
                self.removed = true;
                if let Some(e) = &mut model.evidence {
                    e.retired();
                }
            }
            _ => return false,
        }
        true
    }
    fn restored(&self, expected: &Identity, before: &Levels) -> Check<Option<StreamId>> {
        if self.invalid || self.removed || self.identity.as_ref().is_some_and(|i| i != expected) {
            return Err(());
        }
        Ok(self.id.filter(|_| before.restored_by(&self.levels)))
    }
}

pub(super) struct Operation<'a> {
    pub session: &'a Rc<Session>,
    pub core: &'a pw::core::CoreRc,
    pub bindings: &'a RefCell<HashMap<u32, Binding>>,
    pub command: &'a Command,
    pub pump: &'a dyn Fn() -> bool,
    pub lost: &'a Cell<bool>,
}
impl Operation<'_> {
    fn active(&self) -> bool {
        !self.session.stopped()
            && !self.lost.get()
            && !self.command.cancelled()
            && self
                .session
                .model
                .borrow()
                .evidence
                .as_ref()
                .is_some_and(|e| !e.expired(Instant::now()))
    }
    fn wait<T>(&self, mut poll: impl FnMut() -> Check<Option<T>>) -> Check<T> {
        let until = Instant::now() + Duration::from_secs(5);
        while self.active() && Instant::now() < until {
            if let Some(value) = poll()? {
                return Ok(value);
            }
            if !(self.pump)() {
                return Err(());
            }
        }
        Err(())
    }
    fn receive<T>(&self, rx: &Receiver<T>) -> Check<T> {
        self.wait(|| match rx.try_recv() {
            Ok(v) => Ok(Some(v)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(_) => Err(()),
        })
    }
    fn barrier(&self) -> Check<()> {
        let seq = self.core.sync(0).map_err(|_| ())?;
        let done = Rc::new(Cell::new(false));
        let signal = done.clone();
        let _listener = self
            .core
            .add_listener_local()
            .done(move |id, n| {
                if id == pw::core::PW_ID_CORE && n == seq {
                    signal.set(true);
                }
            })
            .register();
        self.wait(|| Ok(done.get().then_some(())))
    }
    fn current(&self) -> Check<()> {
        (self.active() && self.session.model.borrow().current(&self.command.target))
            .then_some(())
            .ok_or(())
    }
    fn verify(&self, last: bool) -> Check<Veto> {
        self.current()?;
        let rx = self
            .session
            .checks
            .request(&self.command.target, last)
            .ok_or(())?;
        let check = self.receive(&rx)?;
        self.clear(check.veto)?;
        if !check.disk {
            return Err(());
        }
        self.current()?;
        Ok(check.veto)
    }
    fn clear(&self, v: Veto) -> Check<()> {
        if !v.allows(Instant::now()) {
            self.session.update(|e| e.vetoed = true);
            return Err(());
        }
        Ok(())
    }
    fn prepare(&self) -> Check<(local::Lease, String)> {
        self.verify(false)?;
        let label = format!(
            "Volume Scout {}-{}",
            std::process::id(),
            self.command.request
        );
        *self.session.temp.borrow_mut() = Some(Temporary {
            label: label.clone(),
            ..Temporary::default()
        });
        let lease = self
            .session
            .players
            .launch(self.command.target.key.clone(), label.clone())
            .ok_or(())?;
        Ok((lease, label))
    }
    fn correct(&self, lease: &local::Lease, label: String) -> Check<()> {
        let pid = self.receive(&lease.started)?;
        let t = &self.command.target;
        let mut expected = match &t.key {
            Key::AppName(n) => Identity::new(None, Some(n), Some("pacat"), None),
            Key::AppId(id) => Identity::new(Some(id), Some("Chromium"), Some("pacat"), None),
            _ => return Err(()),
        };
        expected.label = Some(label);
        expected.pid = Some(pid);
        let restored = || {
            self.session
                .temp
                .borrow()
                .as_ref()
                .ok_or(())?
                .restored(&expected, &t.before)
        };
        let id = self.wait(restored)?;
        self.current()?;
        self.session.temp.borrow_mut().as_mut().ok_or(())?.pinned = true;
        let actual = self
            .session
            .temp
            .borrow()
            .as_ref()
            .ok_or(())?
            .levels
            .clone();
        self.session.update(|e| {
            e.expected = Levels {
                gain: Some(1.),
                ..actual
            }
        });
        #[cfg(feature = "bench")]
        let case = crate::bench::case();
        #[cfg(feature = "bench")]
        {
            crate::bench::emit(format!("PREPARED {} {pid}", id.serial.0));
            if matches!(
                case,
                "happy"
                    | "codex"
                    | "omitted"
                    | "before"
                    | "after"
                    | "race"
                    | "close"
                    | "cancel"
                    | "read-loss"
                    | "diverge"
            ) {
                self.wait(|| {
                    Ok(crate::bench::PROCEED
                        .load(std::sync::atomic::Ordering::Acquire)
                        .then_some(()))
                })?;
            }
        }
        self.barrier()?;
        self.barrier()?;
        self.current()?;
        let global = self
            .bindings
            .borrow()
            .iter()
            .find_map(|(g, b)| (b.id == id).then_some(*g))
            .ok_or(())?;
        #[cfg(feature = "bench")]
        let queued = if case == "happy" {
            // Queue Subscribe ahead of SetParam on the same native connection.
            // The callback must see the old levels *after* our request and
            // while the independent reader is collecting its own facts.
            let node = self.bind_serial(global, id)?;
            let before = t.before.clone();
            let owner = Rc::clone(self.session);
            let first = Cell::new(true);
            let listener = node
                .add_listener_local()
                .param(move |_, kind, _, _, p| {
                    if kind != ParamType::Props {
                        return;
                    }
                    if let Some(value) = p.and_then(levels) {
                        if first.replace(false)
                            && before.matches(&value)
                            && owner
                                .model
                                .borrow()
                                .evidence
                                .as_ref()
                                .is_some_and(|e| e.sent == Some(id) && e.read.is_none())
                        {
                            crate::bench::emit(format!(
                                "QUEUED {} {}",
                                id.serial.0,
                                value.gain.unwrap_or_default()
                            ));
                        }
                        owner.event(Event::Props(id, value));
                    }
                })
                .register();
            self.barrier()?;
            Some((listener, node))
        } else {
            None
        };
        self.dispatch(global, id, Some((lease, pid)), &expected, || {
            #[cfg(feature = "bench")]
            if let Some((_, node)) = &queued {
                node.subscribe_params(&[ParamType::Props]);
            }
        })
    }
    fn direct(&self, id: StreamId, expected: &Identity) -> Check<()> {
        self.verify(false)?;
        self.barrier()?;
        self.current()?;
        let global = self
            .bindings
            .borrow()
            .iter()
            .find_map(|(g, b)| (b.id == id).then_some(*g))
            .ok_or(())?;
        if self.sample(global, id, expected)? != self.command.target.before {
            return Err(());
        }
        self.dispatch(global, id, None, expected, || {})
    }
    fn dispatch(
        &self,
        global: u32,
        id: StreamId,
        player: Option<(&local::Lease, u32)>,
        expected: &Identity,
        before_send: impl FnOnce(),
    ) -> Check<()> {
        let bytes = unity()?;
        let pod = Pod::from_bytes(&bytes).ok_or(())?;
        let veto = self.verify(true)?;
        if let Some((lease, pid)) = player {
            if self.receive(&lease.check().ok_or(())?)? != pid {
                return Err(());
            }
            let temp = self.session.temp.borrow();
            if temp
                .as_ref()
                .ok_or(())?
                .restored(expected, &self.command.target.before)?
                != Some(id)
            {
                return Err(());
            }
        }
        {
            let graph = self.bindings.borrow();
            let binding = graph.get(&global).filter(|b| b.id == id).ok_or(())?;
            self.current()?;
            before_send();
            self.clear(veto)?;
            if !self.command.attempt() {
                return Err(());
            }
            binding.node.set_param(ParamType::Props, 0, pod);
        }
        self.session.update(|e| e.sent = Some(id));
        if let Some(t) = self.session.temp.borrow_mut().as_mut() {
            t.sent = true;
        }
        #[cfg(feature = "bench")]
        let case = crate::bench::case();
        #[cfg(feature = "bench")]
        {
            crate::bench::emit(format!("ATTEMPT {}", id.serial.0));
            crate::bench::emit(format!("REQUESTED {}", id.serial.0));
            if matches!(case, "diverge" | "live-loss" | "live-close") {
                self.wait(|| {
                    Ok(crate::bench::MODIFIED
                        .load(std::sync::atomic::Ordering::Acquire)
                        .then_some(()))
                })?;
            }
            if case == "after" {
                self.wait::<()>(|| Ok(None))?;
            }
        }
        let levels = self.sample(global, id, expected)?;
        // WirePlumber may already have saved a new version. Only the
        // original stream identity and the independent reply matter here.
        if !self.active() || !self.session.model.borrow().graph_complete() {
            return Err(());
        }
        if self
            .bindings
            .borrow()
            .get(&global)
            .is_none_or(|b| b.id != id)
        {
            return Err(());
        }
        if player.is_some() {
            let slot = self.session.temp.borrow();
            let temp = slot.as_ref().ok_or(())?;
            if temp.invalid
                || temp.removed
                || temp.id != Some(id)
                || temp.identity.as_ref() != Some(expected)
            {
                return Err(());
            }
        } else if !self
            .session
            .model
            .borrow()
            .still_bound(&self.command.target)
        {
            return Err(());
        }
        let mut accepted = false;
        self.session
            .update(|e| accepted = e.accept(id, levels, Instant::now()));
        if !accepted {
            return Err(());
        }
        #[cfg(feature = "bench")]
        {
            crate::bench::emit(format!("READ {}", id.serial.0));
            if matches!(
                case,
                "happy" | "read-loss" | "diverge" | "codex" | "omitted"
            ) {
                self.wait(|| {
                    Ok(crate::bench::FINISH
                        .load(std::sync::atomic::Ordering::Acquire)
                        .then_some(()))
                })?;
            }
        }
        Ok(())
    }

    fn bind_serial(&self, global: u32, id: StreamId) -> Check<Node> {
        let registry = self.core.get_registry_rc().map_err(|_| ())?;
        let weak = registry.downgrade();
        let slot = Rc::new(RefCell::new(None));
        let bound = slot.clone();
        let bad = Rc::new(Cell::new(false));
        let rejected = bad.clone();
        let _registry = registry
            .add_listener_local()
            .global(move |o| {
                if o.id != global {
                    return;
                }
                if bound.borrow().is_some()
                    || o.type_ != pw::types::ObjectType::Node
                    || o.props
                        .and_then(|p| p.get("object.serial"))
                        .and_then(|v| v.parse().ok())
                        != Some(id.serial.0)
                {
                    rejected.set(true);
                    return;
                }
                if let Some(r) = weak.upgrade()
                    && let Ok(n) = r.bind::<Node, _>(o)
                {
                    *bound.borrow_mut() = Some(n);
                } else {
                    rejected.set(true);
                }
            })
            .register();
        // Install the listener before dispatching the bind reply.
        self.wait(|| {
            if bad.get() {
                Err(())
            } else {
                Ok(slot.borrow_mut().take())
            }
        })
    }
    // The post-write proxy never subscribes. A sync delimits the reply set,
    // but only the one complete parameter callback supplies the value.
    fn sample(&self, global: u32, id: StreamId, expected: &Identity) -> Check<Levels> {
        let node = self.bind_serial(global, id)?;
        let bad = Rc::new(Cell::new(false));
        let identified = Rc::new(Cell::new(false));
        let valid = identified.clone();
        let expected = expected.clone();
        let invalid = bad.clone();
        let duplicate = bad.clone();
        let reply = Rc::new(RefCell::new(None));
        let result = reply.clone();
        let armed = Rc::new(Cell::new(false));
        let reading = armed.clone();
        let _listener = node
            .add_listener_local()
            .info(move |info| {
                if info.change_mask().contains(NodeChangeMask::PROPS) {
                    if info.props().and_then(|p| identity(p, id)).as_ref() != Some(&expected) {
                        invalid.set(true);
                    } else {
                        valid.set(true);
                    }
                }
            })
            .param(move |_, kind, _, _, p| {
                if !reading.get() || kind != ParamType::Props || result.borrow().is_some() {
                    duplicate.set(true);
                    return;
                }
                if let Some(value) = p.and_then(levels).filter(Levels::complete) {
                    *result.borrow_mut() = Some(value);
                } else {
                    duplicate.set(true);
                }
            })
            .register();
        self.barrier()?;
        if bad.get() || !identified.get() {
            return Err(());
        }
        armed.set(true);
        node.enum_params(0, Some(ParamType::Props), 0, u32::MAX);
        self.barrier()?;
        if bad.get() {
            return Err(());
        }
        reply.borrow_mut().take().ok_or(())
    }

    pub fn run(&self) {
        self.session.begin(self.command);
        if let Some((id, i)) = &self.command.target.live {
            let _ = self.direct(*id, i);
        } else if let Ok((lease, label)) = self.prepare() {
            let _ = self.correct(&lease, label);
            lease.live.close();
            let until = Instant::now() + Duration::from_secs(5);
            let mut reaped = false;
            while Instant::now() < until {
                if !reaped {
                    match lease.stopped.try_recv() {
                        Ok(true) => reaped = true,
                        Err(TryRecvError::Empty) => {}
                        _ => break,
                    }
                }
                if reaped
                    && (self.lost.get()
                        || self.session.stopped()
                        || self
                            .session
                            .temp
                            .borrow()
                            .as_ref()
                            .is_none_or(|t| t.removed))
                {
                    break;
                }
                if self.lost.get() {
                    // The connection is gone. Wait only on the supervisor,
                    // never while PipeWire still has events to dispatch.
                    reaped = matches!(lease.stopped.recv_blocking(), Ok(true));
                    break;
                } else {
                    (self.pump)();
                }
            }
            if !reaped
                || (!self.lost.get()
                    && self
                        .session
                        .temp
                        .borrow()
                        .as_ref()
                        .is_some_and(|t| !t.removed))
            {
                self.session.update(|e| e.cleanup_failed = true);
                self.session.event(Event::Gap);
            }
        }
        self.session.temp.borrow_mut().take();
        self.session.finish(self.command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scalar_only() {
        let bytes = unity().unwrap();
        let obj = Pod::from_bytes(&bytes).unwrap().as_object().unwrap();
        assert_eq!(obj.type_(), SpaTypes::ObjectParamProps);
        assert_eq!(obj.id().0, ParamType::Props.as_raw());
        assert_eq!(obj.props().count(), 1);
        assert_eq!(
            obj.find_prop(Id(SPA_PROP_volume))
                .unwrap()
                .value()
                .get_float()
                .unwrap(),
            1.
        );
    }

    #[test]
    fn pinned_identity_cannot_be_replaced() {
        let now = Instant::now();
        let id = StreamId {
            epoch: Epoch(8),
            serial: Serial(33),
        };
        let mut identity = Identity::new(None, Some("Client"), Some("pacat"), None);
        identity.label = Some("Volume Scout test".into());
        identity.pid = Some(55);
        let state = Levels {
            gain: Some(0.5),
            mute: Some(true),
            map: Some(vec!["FL".into(), "FR".into()]),
            channels: Some(vec![0.25, 0.75]),
            invalid: false,
        };
        for change in 0..6 {
            let mut model = Model::new(id.epoch, History::default(), Scan::default());
            model.step(Event::Ready, now);
            model.step(Event::Added(id), now);
            let mut t = Temporary {
                label: identity.label.clone().unwrap(),
                ..Temporary::default()
            };
            assert!(t.intercept(&Event::Identified(id, identity.clone()), &mut model));
            assert!(t.intercept(&Event::Props(id, state.clone()), &mut model));
            assert!(model.view().rows.is_empty());
            assert_eq!(t.restored(&identity, &state), Ok(Some(id)));
            t.pinned = true;
            let mut other = identity.clone();
            let event = match change {
                0 => Event::Removed(id),
                1 => Event::Identified(
                    StreamId {
                        serial: Serial(34),
                        ..id
                    },
                    other,
                ),
                2 => {
                    other.pid = Some(56);
                    Event::Identified(id, other)
                }
                3 => Event::Props(id, Levels::default()),
                4 => Event::Identified(
                    id,
                    Identity::new(None, Some("Client"), Some("pacat"), Some("Notification")),
                ),
                _ => Event::Identified(
                    id,
                    Identity::new(Some("override"), Some("Client"), Some("pacat"), None),
                ),
            };
            assert!(t.intercept(&event, &mut model));
            t.intercept(&Event::Identified(id, identity.clone()), &mut model);
            t.intercept(&Event::Props(id, state.clone()), &mut model);
            assert!(t.restored(&identity, &state).is_err());
        }
    }
}
