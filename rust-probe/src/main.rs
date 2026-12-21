//! Bench-only client. PipeWire proxies stay on the loop thread.
mod inactive;
mod outcome;
mod profiles;

use pipewire as pw;
use pw::node::{Node, NodeChangeMask, NodeListener};
use pw::spa::{
    param::ParamType,
    pod::{
        Pod, Property, Value, ValueArray, deserialize::PodDeserializer, object,
        serialize::PodSerializer,
    },
    sys::{SPA_PROP_channelVolumes, SPA_PROP_mute, SPA_PROP_volume},
    utils::{Id, SpaTypes, dict::DictRef},
};
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    env,
    error::Error,
    io::{self, Cursor, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    rc::Rc,
};

const KEY: &str = "application.name:ScoutBench";

fn bench_dir() -> io::Result<PathBuf> {
    let dir = env::var_os("PIPEWIRE_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_default();
    if !dir.is_absolute()
        || env::var_os("HOME").as_deref() != Some(dir.as_os_str())
        || !dir.join("pipewire/pipewire.conf.d/test.conf").is_file()
    {
        return Err(io::Error::other(
            "Run via audio/check_rust.py on a disposable server",
        ));
    }
    Ok(dir)
}

fn emit(event: Json) {
    // A broken test driver must not cause unwinding across a C callback.
    let _ = writeln!(io::stdout().lock(), "{event}");
}

fn profile_key(props: &DictRef, serial: u64) -> Option<String> {
    if props.get("media.class") != Some("Stream/Output/Audio")
        || props.get("object.serial")?.parse::<u64>().ok()? != serial
        || props.get("media.role") == Some("Notification")
    {
        return None;
    }
    ["application.id", "application.name"]
        .into_iter()
        .find_map(|key| {
            props
                .get(key)
                .filter(|s| !s.is_empty())
                .map(|s| format!("{key}:{s}"))
        })
}

fn snapshot(param: &Pod, serial: u64, key: &str) -> Option<Json> {
    let obj = param.as_object().ok()?;
    let field = |key| obj.find_prop(Id(key)).map(|p| p.value());
    let volume = field(SPA_PROP_volume)?.get_float().ok()?;
    let mute = field(SPA_PROP_mute)?.get_bool().ok()?;
    let array = field(SPA_PROP_channelVolumes)?;
    let (_, Value::ValueArray(ValueArray::Float(channels))) =
        PodDeserializer::deserialize_any_from(array.as_bytes()).ok()?
    else {
        return None;
    };
    Some(json!({"event":"state", "serial":serial, "key":key,
                "volume":volume, "mute":mute, "channels":channels}))
}

fn unity_pod() -> Vec<u8> {
    let obj = object!(
        SpaTypes::ObjectParamProps,
        ParamType::Props,
        Property::new(SPA_PROP_volume, Value::Float(1.0))
    );
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj))
        .expect("fixed Props object")
        .0
        .into_inner()
}

#[derive(Default)]
struct Discovery {
    // A second arrival matters even if it leaves before the apply command.
    arrivals: Cell<u64>,
    incomplete: Cell<bool>,
}

#[derive(Default)]
struct Observation {
    hold_props: bool,
    identified: bool,
    temporary_pid: Option<u32>,
    stereo: bool,
    key: Option<String>,
    state: Option<Json>,
}

struct Stream {
    // Drop the listener before releasing its node.
    _listener: NodeListener,
    node: Node,
    serial: u64,
    observation: Rc<RefCell<Observation>>,
}

impl Stream {
    fn request_gain(&self, pod: &Pod, test_calls: Option<&mut u32>) {
        let serial = self.serial;
        if let Some(calls) = test_calls {
            // Keep discovery and the last identity/level checks live until
            // the write. No event dispatch occurs between here and set_param.
            self.observation.borrow_mut().hold_props = true;
            *calls += 1;
            emit(json!({"event":"attempt","serial":serial}));
        }
        self.node.set_param(ParamType::Props, 0, pod);
        emit(json!({"event":"requested","serial":serial}));
        self.node
            .enum_params(1, Some(ParamType::Props), 0, u32::MAX);
    }

    fn observe(node: Node, serial: u64, inspect: bool, discovery: Rc<Discovery>) -> Self {
        let observation = Rc::new(RefCell::new(Observation::default()));
        let identity = observation.clone();
        let active = observation.clone();
        let listener = node
            .add_listener_local()
            .info(move |info| {
                if info.change_mask().contains(NodeChangeMask::PROPS) {
                    let key = info
                        .props()
                        .filter(|p| inspect || p.get("application.name") == Some("ScoutBench"))
                        .and_then(|p| profile_key(p, serial));
                    let mut current = identity.borrow_mut();
                    current.identified = info.props().is_some();
                    current.temporary_pid = info.props().and_then(inactive::temporary_pid);
                    if current.key != key {
                        if key.as_deref() == Some(KEY) {
                            discovery.arrivals.set(discovery.arrivals.get() + 1);
                        }
                        current.key = key;
                        current.state = None;
                    }
                }
            })
            .param(move |_, id, _, _, param| {
                if id == ParamType::Props {
                    let mut current = active.borrow_mut();
                    // Both subscribed and enumerated Props arrive here. The
                    // interruption bench withholds delivery only on this proxy.
                    if current.hold_props {
                        return;
                    }
                    current.stereo = param.is_some_and(inactive::stereo);
                    current.state = current
                        .key
                        .as_deref()
                        .and_then(|key| param.and_then(|p| snapshot(p, serial, key)));
                    if let Some(state) = &current.state {
                        emit(state.clone());
                    }
                }
            })
            .register();
        node.subscribe_params(&[ParamType::Props]);
        Self {
            _listener: listener,
            node,
            serial,
            observation,
        }
    }
}

fn inspect_profiles(path: &std::path::Path, streams: &HashMap<u32, Stream>) -> io::Result<Json> {
    let mut saved = profiles::read(path)?;
    let mut rows = Vec::new();
    for stream in streams.values() {
        let obs = stream.observation.borrow();
        let Some(key) = &obs.key else { continue };
        // A shared key may have several live streams. Never substitute a
        // saved gain while the matching stream's first Props is pending.
        saved.remove(key);
        if let Some(state) = &obs.state {
            rows.push(json!({"source":"live", "key":key, "serial":stream.serial,
                "volume":state["volume"], "mute":state["mute"], "channels":state["channels"]}));
        } else {
            rows.push(json!({"source":"pending", "key":key, "serial":stream.serial}));
        }
    }
    for (key, props) in saved {
        rows.push(
            json!({"source":"saved", "key":key, "volume":props["volume"],
                         "mute":props["mute"], "channels":props["channelVolumes"]}),
        );
    }
    Ok(json!({"event":"profiles","rows":rows}))
}

fn main() -> Result<(), Box<dyn Error>> {
    let dir = bench_dir()?;
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let interrupt_test = matches!(args.as_slice(), [mode, flag]
        if mode == "--inactive" && flag == "--interrupt-test");
    let inactive = interrupt_test || matches!(args.as_slice(), [flag] if flag == "--inactive");
    let inspection = match args.as_slice() {
        _ if inactive => None,
        [] => None,
        [flag] if flag == "--inspect" => {
            let state =
                PathBuf::from(env::var_os("XDG_STATE_HOME").ok_or("Missing state directory")?);
            if state != dir && state != dir.join("fixture") {
                return Err("Expected disposable bench state directory".into());
            }
            Some(state.join("wireplumber/stream-properties"))
        }
        _ => return Err("Expected no arguments, --inactive or --inspect".into()),
    };
    let inspect = inspection.is_some();
    // Never let a missing socket fall back to the default desktop connection.
    let socket = UnixStream::connect(dir.join("pipewire-0"))?;
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_fd_rc(socket.into(), None)?;
    let registry = core.get_registry_rc()?;
    let weak = registry.downgrade();
    let streams = Rc::new(RefCell::new(HashMap::new()));
    let discovery = Rc::new(Discovery::default());
    let tracked = discovery.clone();
    let added = streams.clone();
    let removed = streams.clone();
    let _registry_listener = registry
        .add_listener_local()
        .global(move |obj| {
            if obj.type_ != pw::types::ObjectType::Node {
                return;
            }
            let Some(props) = obj.props else { return };
            if props.get("media.class") != Some("Stream/Output/Audio") {
                return;
            }
            let Some(serial) = props.get("object.serial").and_then(|s| s.parse().ok()) else {
                tracked.incomplete.set(true);
                return;
            };
            if let Some(registry) = weak.upgrade()
                && let Ok(node) = registry.bind::<Node, _>(obj)
            {
                added.borrow_mut().insert(
                    obj.id,
                    Stream::observe(node, serial, inspect, tracked.clone()),
                );
            } else {
                tracked.incomplete.set(true);
            }
        })
        .global_remove(move |id| {
            if let Some(stream) = removed.borrow_mut().remove(&id)
                && stream.observation.borrow().key.is_some()
            {
                emit(json!({"event":"removed", "serial":stream.serial}));
            }
        })
        .register();

    let failed = Rc::new(Cell::new(false));
    let disconnected = failed.clone();
    let stop = mainloop.clone();
    let _errors = core
        .add_listener_local()
        .error(move |id, _, res, message| {
            eprintln!("PipeWire error on {id}: {message}");
            if id == 0 || inactive {
                if interrupt_test {
                    emit(json!({"event":"disconnected","id":id,"res":res}));
                } else {
                    emit(json!({"event":"disconnected"}));
                }
                disconnected.set(true);
                stop.quit();
            }
        })
        .register();

    let (tx, rx) = pw::channel::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            if line == "quit" || tx.send(line).is_err() {
                break;
            }
        }
        let _ = tx.send("quit".to_owned());
    });

    let graph = inactive::Graph {
        core: &core,
        event_loop: mainloop.loop_(),
        failed: &failed,
        interrupt_test,
        streams: &streams,
        discovery: &discovery,
    };
    // Do not dispatch stdin commands against an empty startup snapshot.
    graph.sync()?;
    if inactive {
        return graph.run(&dir, rx);
    }

    let bytes = unity_pod();
    let stop = mainloop.clone();
    let _commands = rx.attach(mainloop.loop_(), move |line| {
        if line == "quit" {
            stop.quit();
            return;
        }
        if let Some(path) = &inspection {
            match line.as_str() {
                "profiles" => match inspect_profiles(path, &streams.borrow()) {
                    Ok(result) => emit(result),
                    Err(err) => emit(json!({"event":"read-error","error":err.to_string()})),
                },
                _ => emit(json!({"event":"rejected","reason":"read-only"})),
            }
            return;
        }
        let Some((number, key)) = line.strip_prefix("reset ").and_then(|s| s.split_once(' '))
        else {
            return;
        };
        let Ok(serial) = number.parse::<u64>() else {
            return;
        };
        // Resolve the serial against the latest node info and use its bound
        // proxy. Never re-bind by a potentially recycled global ID.
        let current = streams.borrow();
        let target = current.values().find(|s| {
            s.serial == serial && key == KEY && s.observation.borrow().key.as_deref() == Some(key)
        });
        if let Some(stream) = target
            && let Some(pod) = Pod::from_bytes(&bytes)
        {
            stream.request_gain(pod, None);
        } else {
            emit(json!({"event":"rejected", "serial":serial}));
        }
    });
    mainloop.run();
    if failed.get() {
        return Err("PipeWire disconnected".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_payload_contains_only_scalar_gain() {
        let bytes = unity_pod();
        let obj = Pod::from_bytes(&bytes).unwrap().as_object().unwrap();
        assert_eq!(obj.type_(), SpaTypes::ObjectParamProps);
        assert_eq!(obj.id().0, ParamType::Props.as_raw());
        assert_eq!(obj.props().count(), 1);
        let volume = obj.find_prop(Id(SPA_PROP_volume)).unwrap().value();
        assert_eq!(volume.get_float().unwrap(), 1.0);
    }

    #[test]
    fn identity_fails_closed_on_serial_or_role_change() {
        let mut props = pw::properties::properties! {
            "media.class" => "Stream/Output/Audio",
            "object.serial" => "54",
            "application.name" => "ScoutBench",
        };
        assert_eq!(profile_key(props.dict(), 54).as_deref(), Some(KEY));
        assert_eq!(profile_key(props.dict(), 55), None);
        props.insert("application.id", "Example");
        assert_eq!(
            profile_key(props.dict(), 54).as_deref(),
            Some("application.id:Example")
        );
        props.insert("media.role", "Notification");
        assert_eq!(profile_key(props.dict(), 54), None);
    }
}
