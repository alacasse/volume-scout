//! Two-step bench operation. Keep dispatching PipeWire events while the
//! driver checks the temporary player or introduces a competing stream.
use super::{Discovery, KEY, Stream, emit, outcome::Outcome, profiles, unity_pod};
use pipewire as pw;
use pw::{
    loop_::{Loop, Timeout},
    spa::{
        pod::{Pod, Value, ValueArray, deserialize::PodDeserializer},
        sys::{SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR, SPA_PROP_channelMap},
        utils::{Id, dict::DictRef},
    },
};
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    error::Error,
    path::Path,
    process::{Child, Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(5);
const LABEL: &str = "Volume Scout probe";

pub fn temporary_pid(props: &DictRef) -> Option<u32> {
    if props.get("application.process.binary") != Some("pacat")
        || props.get("media.name") != Some(LABEL)
        || props.get("application.id").is_some()
        || props.get("media.role").is_some()
    {
        return None;
    }
    props.get("application.process.id")?.parse().ok()
}

pub fn stereo(param: &Pod) -> bool {
    let Ok(obj) = param.as_object() else {
        return false;
    };
    let Some(map) = obj.find_prop(Id(SPA_PROP_channelMap)) else {
        return false;
    };
    matches!(PodDeserializer::deserialize_any_from(map.value().as_bytes()),
        Ok((_, Value::ValueArray(ValueArray::Id(ids))))
        if ids == [Id(SPA_AUDIO_CHANNEL_FL), Id(SPA_AUDIO_CHANNEL_FR)])
}

type Check<T> = Result<T, &'static str>;

fn saved(dir: &Path) -> Check<Json> {
    let contents =
        std::fs::read_to_string(dir.join("wireplumber/stream-properties")).map_err(|_| "state")?;
    eligible(&contents)
}

fn eligible(contents: &str) -> Check<Json> {
    // Inspection keeps the last valid entry. For writes require exactly one
    // occurrence of the fixed (unescaped) bench key, even across sections.
    let prefix = format!("Output/Audio:{KEY}=");
    if contents
        .lines()
        .filter(|line| line.starts_with(&prefix))
        .count()
        > 1
    {
        return Err("ambiguous");
    }
    let entry = profiles::parse(contents).remove(KEY).ok_or("missing")?;
    if entry["channelMap"] != json!(["FL", "FR"])
        || !entry["channelVolumes"]
            .as_array()
            .is_some_and(|v| v.len() == 2 && v.iter().all(Json::is_number))
        || !entry["mute"].is_boolean()
    {
        return Err("layout");
    }
    if entry["volume"] != 0.25 {
        return Err("gain");
    }
    Ok(entry)
}

struct Player(Child);

impl Player {
    fn start(dir: &Path) -> Check<Self> {
        // The explicit Pulse socket must belong to the same disposable server.
        Command::new("/usr/bin/pacat")
            .env_clear()
            .env("HOME", dir)
            .env("XDG_RUNTIME_DIR", dir)
            .arg(format!("--server=unix:{}/pulse/native", dir.display()))
            .args([
                "--playback",
                "--raw",
                "--channels=2",
                "--client-name=ScoutBench",
            ])
            .arg(format!("--stream-name={LABEL}"))
            .arg("/dev/zero")
            .stdin(Stdio::null())
            .spawn()
            .map(Self)
            .map_err(|_| "spawn")
    }

    fn reap(&mut self) -> Check<()> {
        let _ = self.0.kill();
        self.0.wait().map(|_| ()).map_err(|_| "player")
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Also covers early returns. Child caches a successful wait.
        let _ = self.reap();
    }
}

pub struct Graph<'a> {
    pub interrupt_test: bool,
    pub core: &'a pw::core::Core,
    pub event_loop: &'a Loop,
    pub failed: &'a Cell<bool>,
    pub streams: &'a RefCell<HashMap<u32, Stream>>,
    pub discovery: &'a Discovery,
}

impl Graph<'_> {
    fn until<T>(&self, mut check: impl FnMut() -> Check<Option<T>>) -> Check<T> {
        let deadline = Instant::now() + LIMIT;
        while !self.failed.get() {
            if let Some(result) = check()? {
                return Ok(result);
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return Err("timeout");
            };
            self.event_loop.iterate(Timeout::Finite(left));
        }
        Err("disconnected")
    }

    pub fn sync(&self) -> Check<()> {
        // First drain registry globals, then the node binds and subscriptions
        // issued from their callbacks. This is not a lock on the server.
        for _ in 0..2 {
            let seq = self.core.sync(0).map_err(|_| "sync")?;
            let done = Rc::new(Cell::new(false));
            let signal = done.clone();
            let _listener = self
                .core
                .add_listener_local()
                .done(move |id, received| {
                    if id == pw::core::PW_ID_CORE && received == seq {
                        signal.set(true);
                    }
                })
                .register();
            self.until(|| Ok(done.get().then_some(())))?;
        }
        Ok(())
    }

    fn target<'a>(&self, streams: &'a HashMap<u32, Stream>) -> Check<Option<&'a Stream>> {
        if self.discovery.incomplete.get() {
            return Err("discovery");
        }
        let mut target = None;
        for stream in streams.values() {
            let obs = stream.observation.borrow();
            if !obs.identified {
                return Err("pending");
            }
            if obs.key.as_deref() == Some(KEY) && target.replace(stream).is_some() {
                return Err("busy");
            }
        }
        Ok(target)
    }

    fn correct(
        &self,
        dir: &Path,
        next: impl Fn() -> Option<String>,
        outcome: &mut Outcome,
    ) -> Check<()> {
        self.sync()?;
        if self.target(&self.streams.borrow())?.is_some() {
            return Err("busy");
        }
        let before = saved(dir)?;
        let expected = self.discovery.arrivals.get() + 1;
        let mut player = Player::start(dir)?;
        let pid = player.0.id();
        let mut verify = |stream: &Stream, gain: f64| -> Check<bool> {
            if self.discovery.arrivals.get() != expected {
                return Err("busy");
            }
            let obs = stream.observation.borrow();
            if obs.temporary_pid != Some(pid) {
                return Err("busy");
            }
            if player.0.try_wait().map_err(|_| "player")?.is_some() {
                return Err("player");
            }
            Ok(obs.stereo
                && obs.state.as_ref().is_some_and(|state| {
                    state["volume"] == gain
                        && state["mute"] == before["mute"]
                        && state["channels"] == before["channelVolumes"]
                }))
        };
        let serial = self.until(|| {
            let streams = self.streams.borrow();
            match self.target(&streams) {
                Ok(Some(stream)) => Ok(verify(stream, 0.25)?.then_some(stream.serial)),
                Ok(None) | Err("pending") => Ok(None),
                Err(reason) => Err(reason),
            }
        })?;
        emit(json!({"event":"prepared", "serial":serial}));
        let mut test_calls = None;
        if self.interrupt_test {
            if self.until(|| Ok(next()))? != format!("hold {serial}") {
                return Err("command");
            }
            test_calls = Some(0);
            emit(json!({"event":"armed","serial":serial,"pid":pid}));
        }
        match self.until(|| Ok(next()))?.as_str() {
            "apply" => (),
            "quit" => return Err("quit"),
            _ => return Err("command"),
        }
        if saved(dir)? != before {
            return Err("changed");
        }
        self.sync()?;
        let bytes = unity_pod();
        {
            let streams = self.streams.borrow();
            let stream = self.target(&streams)?.ok_or("gone")?;
            if stream.serial != serial || !verify(stream, 0.25)? {
                return Err("changed");
            }
            let pod = Pod::from_bytes(&bytes).ok_or("pod")?;
            outcome.attempt(serial, || stream.request_gain(pod, test_calls.as_mut()));
        }
        // Once requested, a lost readback cannot prove that no write occurred.
        let readback = self.until(|| {
            let streams = self.streams.borrow();
            let stream = self.target(&streams)?.ok_or("gone")?;
            Ok((stream.serial == serial && verify(stream, 1.0)?).then_some(()))
        });
        if readback.is_ok() {
            outcome.read_back(serial);
        }
        player.reap().map_err(|_| "reap")?;
        if let Some(calls) = test_calls {
            emit(json!({"event":"reaped","serial":serial,"pid":pid,"calls":calls}));
        }
        readback
    }

    pub fn run(&self, dir: &Path, rx: pw::channel::Receiver<String>) -> Result<(), Box<dyn Error>> {
        let queue = Rc::new(RefCell::new(VecDeque::new()));
        let incoming = queue.clone();
        let _commands = rx.attach(self.event_loop, move |line| {
            incoming.borrow_mut().push_back(line)
        });
        let next = || queue.borrow_mut().pop_front();
        while !self.failed.get() {
            let Some(line) = next() else {
                self.event_loop.iterate(Timeout::Infinite);
                continue;
            };
            if line == "quit" {
                return Ok(());
            }
            if line.strip_prefix("prepare ") != Some(KEY) {
                emit(json!({"event":"rejected","reason":"key"}));
                continue;
            }
            let mut outcome = Outcome::default();
            let result = self.correct(dir, next, &mut outcome);
            if result == Err("quit") {
                return Ok(());
            }
            if let Some(event) = outcome.finish(result.err()) {
                emit(event);
            }
            if result == Err("reap") {
                return Err("Failed to reap temporary player".into());
            }
        }
        Err("PipeWire disconnected".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_identity_requires_binary_label_pid_and_no_overrides() {
        let mut props = pw::properties::properties! {
            "application.process.binary" => "pacat",
            "media.name" => LABEL,
            "application.process.id" => "22",
        };
        assert_eq!(temporary_pid(props.dict()), Some(22));
        for (key, value) in [
            ("application.process.binary", "other"),
            ("media.name", "other"),
            ("application.process.id", "invalid"),
            ("media.role", "Notification"),
            ("application.id", "other"),
        ] {
            let mut altered = props.clone();
            altered.insert(key, value);
            assert_eq!(temporary_pid(altered.dict()), None);
        }
        props.remove("application.process.id");
        assert_eq!(temporary_pid(props.dict()), None);
    }

    #[test]
    fn require_one_explicit_stereo_profile_at_the_bench_gain() {
        let entry = json!({"volume":0.25, "channelMap":["FL","FR"], "mute":true, "channelVolumes":[0.125,0.5]});
        let line = format!("Output/Audio:{KEY}={entry}\n");
        assert_eq!(eligible(&line), Ok(entry));
        assert_eq!(eligible(&line.repeat(2)), Err("ambiguous"));
        assert_eq!(eligible(&line.replace("0.25", "0.5")), Err("gain"));
        assert_eq!(eligible(&line.replace("FR", "LFE")), Err("layout"));
        assert_eq!(
            eligible(&line.replace("channelMap", "missing")),
            Err("layout")
        );
        assert_eq!(eligible(""), Err("missing"));
    }
}
