//! PipeWire objects never leave this thread. Registry IDs only index bindings.
use crate::{domain::*, session::Session};
use pipewire as pw;
#[path = "reset.rs"]
mod reset;
use pw::{
    node::{Node, NodeChangeMask, NodeListener},
    spa::{
        param::ParamType,
        pod::{Pod, Value, ValueArray, deserialize::PodDeserializer},
        sys::{
            SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR, SPA_PROP_channelMap,
            SPA_PROP_channelVolumes, SPA_PROP_mute, SPA_PROP_volume,
        },
        utils::{Id, dict::DictRef},
    },
};
pub(crate) use reset::Temporary;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

fn identity(props: &DictRef, id: StreamId) -> Option<Identity> {
    if props.get("media.class") != Some("Stream/Output/Audio")
        || props.get("object.serial")?.parse::<u64>().ok()? != id.serial.0
    {
        return None;
    }
    let raw = [
        "application.id",
        "application.name",
        "application.process.binary",
        "media.role",
    ]
    .map(|k| props.get(k));
    if raw.iter().flatten().any(|s| s.len() > 512) {
        return None;
    }
    let [app, name, binary, role] = raw;
    let mut value = Identity::new(app, name, binary, role);
    if binary == Some("pacat") {
        value.pid = props
            .get("application.process.id")
            .and_then(|s| s.parse().ok());
        value.label = props
            .get("media.name")
            .filter(|s| s.starts_with("Volume Scout ") && s.len() < 128)
            .map(str::to_owned);
    }
    Some(value)
}
fn levels(pod: &Pod) -> Option<Levels> {
    let obj = pod.as_object().ok()?;
    if [
        SPA_PROP_volume,
        SPA_PROP_mute,
        SPA_PROP_channelMap,
        SPA_PROP_channelVolumes,
    ]
    .iter()
    .any(|key| obj.props().filter(|p| p.key() == Id(*key)).count() > 1)
    {
        return None;
    }
    let field = |key| obj.find_prop(Id(key)).map(|p| p.value());
    let mut levels = Levels::default();
    if let Some(p) = field(SPA_PROP_volume) {
        levels.gain = p
            .get_float()
            .ok()
            .filter(|f| f.is_finite() && *f >= 0.)
            .map(f64::from);
        levels.invalid |= levels.gain.is_none();
    }
    if let Some(p) = field(SPA_PROP_mute) {
        levels.mute = p.get_bool().ok();
        levels.invalid |= levels.mute.is_none();
    }
    let array = |p: &Pod| {
        let bytes = p.as_bytes();
        if bytes.len() > 16 + 64 * 4 {
            return None;
        }
        PodDeserializer::deserialize_any_from(bytes)
            .ok()
            .map(|(_, v)| v)
    };
    if let Some(p) = field(SPA_PROP_channelVolumes) {
        if let Some(Value::ValueArray(ValueArray::Float(v))) = array(p)
            && v.iter().all(|f| f.is_finite() && *f >= 0.)
        {
            levels.channels = Some(v.into_iter().map(f64::from).collect());
        } else {
            levels.invalid = true
        }
    }
    if let Some(p) = field(SPA_PROP_channelMap) {
        if let Some(Value::ValueArray(ValueArray::Id(v))) = array(p) {
            levels.map = Some(
                v.into_iter()
                    .map(|Id(n)| match n {
                        SPA_AUDIO_CHANNEL_FL => "FL".into(),
                        SPA_AUDIO_CHANNEL_FR => "FR".into(),
                        _ => format!("#{n}"),
                    })
                    .collect(),
            );
        } else {
            levels.invalid = true
        }
    }
    Some(levels)
}

struct Binding {
    _listener: NodeListener,
    node: Node,
    id: StreamId,
}
impl Binding {
    fn new(node: Node, id: StreamId, session: Rc<Session>) -> Self {
        let updates = session.clone();
        let listener = node
            .add_listener_local()
            .info(move |info| {
                if info.change_mask().contains(NodeChangeMask::PROPS) {
                    if let Some(value) = info.props().and_then(|p| identity(p, id)) {
                        session.event(Event::Identified(id, value));
                    } else {
                        session.event(Event::Removed(id));
                        session.event(Event::Gap);
                    }
                }
            })
            .param(move |_, kind, _, _, param| {
                if kind != ParamType::Props {
                    return;
                }
                let value = param.and_then(levels).unwrap_or(Levels {
                    invalid: true,
                    ..Levels::default()
                });
                #[cfg(feature = "bench")]
                if let Some(g) = value.gain {
                    crate::bench::emit(format!("OBSERVED {} {g}", id.serial.0))
                }
                updates.event(Event::Props(id, value));
            })
            .register();
        node.subscribe_params(&[ParamType::Props]);
        Self {
            _listener: listener,
            node,
            id,
        }
    }
}

pub(crate) fn observe(
    session: Rc<Session>,
    epoch: Epoch,
    mut publish: impl FnMut(),
) -> Result<(), Box<dyn std::error::Error>> {
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;
    let weak = registry.downgrade();
    let bindings = Rc::new(RefCell::new(HashMap::new()));
    let added = bindings.clone();
    let removed = bindings.clone();
    let on_add = session.clone();
    let on_remove = session.clone();
    let _registry = registry
        .add_listener_local()
        .global(move |object| {
            if object.type_ != pw::types::ObjectType::Node {
                return;
            }
            let Some(p) = object.props else { return };
            if p.get("media.class") != Some("Stream/Output/Audio") {
                return;
            }
            if added.borrow().len() >= LIMIT {
                on_add.event(Event::Gap);
                return;
            }
            let Some(serial) = p.get("object.serial").and_then(|s| s.parse().ok()) else {
                on_add.event(Event::Gap);
                return;
            };
            let id = StreamId {
                epoch,
                serial: Serial(serial),
            };
            if let Some(registry) = weak.upgrade()
                && let Ok(node) = registry.bind::<Node, _>(object)
            {
                on_add.event(Event::Added(id));
                let binding = Binding::new(node, id, on_add.clone());
                added.borrow_mut().insert(object.id, binding);
            } else {
                on_add.event(Event::Gap)
            }
        })
        .global_remove(move |global| {
            let binding = removed.borrow_mut().remove(&global);
            if let Some(binding) = binding {
                on_remove.event(Event::Removed(binding.id));
                #[cfg(feature = "bench")]
                crate::bench::emit(format!("REMOVED {}", binding.id.serial.0));
            }
        })
        .register();
    let lost = Rc::new(Cell::new(false));
    let failed = lost.clone();
    let errors = session.clone();
    let _core = core
        .add_listener_local()
        .error(move |id, _, _, _| {
            if id == pw::core::PW_ID_CORE {
                #[cfg(feature = "bench")]
                if !failed.get() {
                    crate::bench::emit(format!("CORE_LOST {}", epoch.0));
                }
                failed.set(true)
            } else {
                errors.event(Event::Gap)
            }
        })
        .register();
    // The finite wait also bounds stop and background scan delivery latency.
    let dispatch = || {
        mainloop
            .loop_()
            .iterate(pw::loop_::Timeout::Finite(Duration::from_millis(40)))
            >= 0
            && !lost.get()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    for _ in 0..2 {
        let seq = core.sync(0)?;
        let done = Rc::new(Cell::new(false));
        let received = done.clone();
        let _sync = core
            .add_listener_local()
            .done(move |id, n| {
                if id == pw::core::PW_ID_CORE && n == seq {
                    received.set(true)
                }
            })
            .register();
        while !done.get() {
            if session.stopped() || Instant::now() >= deadline || !dispatch() {
                return Ok(());
            }
        }
    }
    while session.unresolved() {
        if session.stopped() || Instant::now() >= deadline || !dispatch() {
            return Ok(());
        }
    }
    session.event(Event::Ready);
    #[cfg(feature = "bench")]
    crate::bench::emit(format!("READY {}", epoch.0));
    let publish = RefCell::new(&mut publish);
    let pump = || {
        (publish.borrow_mut())();
        if !dispatch() {
            lost.set(true);
        }
        !lost.get()
    };
    while !session.stopped() && pump() {
        if let Some(command) = session.next() {
            reset::Operation {
                session: &session,
                core: &core,
                command: &command,
                bindings: &bindings,
                pump: &pump,
                lost: &lost,
            }
            .run();
            if lost.get() {
                break;
            }
        }
    }
    Ok(())
}
