//! Blocking work lives outside both event loops. Closing the last control
//! sender also stops the child, independently of disk or veto checks.
use crate::{domain::*, storage};
use async_channel::{Receiver, Sender, bounded};
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::Instant,
};

#[cfg(feature = "bench")]
pub fn scenario() -> Option<String> {
    let dir = runtime()?;
    if std::env::var("SCOUT_ISOLATED").as_deref() != Ok("1")
        || std::env::var("VOLUME_SCOUT_BENCH").as_deref() != Ok("1")
        || std::env::var("GDK_BACKEND").as_deref() != Ok("broadway")
        || std::env::var_os("HOME").as_deref() != Some(dir.as_os_str())
        || !dir.starts_with("/tmp")
        || !dir.join("pipewire/pipewire.conf.d/test.conf").is_file()
        || !std::fs::read_to_string("/proc/1/comm").is_ok_and(|s| s.trim() == "bwrap")
    {
        return None;
    }
    std::env::var("SCOUT_CASE").ok()
}

fn runtime() -> Option<PathBuf> {
    let dir = PathBuf::from(
        std::env::var_os("PIPEWIRE_RUNTIME_DIR").or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))?,
    );
    if !dir.is_absolute()
        || std::env::var_os("PIPEWIRE_REMOTE").is_some_and(|n| n != "pipewire-0")
        || std::env::var_os("PULSE_SERVER")
            .is_some_and(|p| p != format!("unix:{}/pulse/native", dir.display()).as_str())
    {
        return None;
    }
    Some(dir)
}

#[cfg(feature = "bench")]
fn veto(final_check: bool) -> Veto {
    // A bench binary never falls through to host detection.
    match scenario().as_deref() {
        Some("veto-active") => Veto::Active,
        Some("veto-final" | "veto-final-unknown" | "veto-final-stale") if !final_check => {
            Veto::Clear(Instant::now())
        }
        Some("veto-final") => Veto::Active,
        Some("veto-stale" | "veto-final-stale") => {
            Veto::Clear(Instant::now() - std::time::Duration::from_secs(1))
        }
        Some(
            "live" | "live-close" | "omitted" | "live-loss" | "notify" | "role" | "stale" | "codex"
            | "happy" | "after" | "before" | "close" | "race" | "cancel" | "read-loss" | "diverge",
        ) => Veto::Clear(Instant::now()),
        _ => Veto::Unknown,
    }
}

#[cfg(not(feature = "bench"))]
fn veto(_: bool) -> Veto {
    // Same local process signature as the reference. Never run the helper.
    let sampled = Instant::now();
    match Command::new("/usr/bin/pgrep")
        .env_clear()
        .args([
            "-f",
            "^python3 /usr/lib/chatgpt/resources/native/dictation-ducking$",
        ])
        .stdout(Stdio::null())
        .status()
        .ok()
        .and_then(|s| s.code())
    {
        Some(0) => Veto::Active,
        Some(1) => Veto::Clear(sampled),
        _ => Veto::Unknown,
    }
}
pub struct Check {
    pub disk: bool,
    pub veto: Veto,
}
pub struct Checks(Sender<(Target, bool, Sender<Check>)>);
impl Checks {
    pub fn start() -> (Self, thread::JoinHandle<()>) {
        let (tx, rx) = bounded::<(Target, bool, Sender<Check>)>(1);
        (
            Self(tx),
            thread::spawn(move || {
                while let Ok((target, last, reply)) = rx.recv_blocking() {
                    if !reply.is_closed() {
                        let disk = target.live.is_some() || target.disk(&storage::profiles());
                        let _ = reply.try_send(Check {
                            disk,
                            veto: veto(last),
                        });
                    }
                }
            }),
        )
    }
    pub fn request(&self, target: &Target, last: bool) -> Option<Receiver<Check>> {
        let (tx, rx) = bounded(1);
        self.0.try_send((target.clone(), last, tx)).ok()?;
        Some(rx)
    }
}

struct Player(Child);
impl Player {
    fn launch(key: &Key, label: &str) -> Option<Self> {
        let dir = runtime()?;
        let mut command = Command::new("/usr/bin/pacat");
        match key {
            Key::AppName(name) => command.arg(format!("--client-name={name}")),
            Key::AppId(id) if id == "local.codex.playback" => command
                .arg("--client-name=Chromium")
                .arg(format!("--property=application.id={id}")),
            _ => return None,
        };
        let child = command
            .env_clear()
            .env("HOME", std::env::var_os("HOME")?)
            .env("XDG_RUNTIME_DIR", &dir)
            .arg(format!("--server=unix:{}/pulse/native", dir.to_str()?))
            .args(["--playback", "--raw", "--channels=2"])
            .arg(format!("--stream-name={label}"))
            .arg("/dev/zero")
            .stdin(Stdio::null())
            .spawn()
            .ok()?;
        Some(Self(child))
    }
    fn reap(&mut self) -> bool {
        let _ = self.0.kill();
        self.0.wait().is_ok()
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.reap();
    }
}

pub struct Lease {
    pub live: Sender<Sender<u32>>,
    pub started: Receiver<u32>,
    pub stopped: Receiver<bool>,
}
impl Lease {
    pub fn check(&self) -> Option<Receiver<u32>> {
        let (tx, rx) = bounded(1);
        self.live.try_send(tx).ok()?;
        Some(rx)
    }
}
struct Job {
    key: Key,
    label: String,
    commands: Receiver<Sender<u32>>,
    started: Sender<u32>,
    stopped: Sender<bool>,
}
pub struct Players(Sender<Job>);
impl Players {
    pub fn start() -> (Self, thread::JoinHandle<()>) {
        let (tx, rx) = bounded::<Job>(1);
        (
            Self(tx),
            thread::spawn(move || {
                while let Ok(job) = rx.recv_blocking() {
                    let mut ok = true;
                    if !job.commands.is_closed()
                        && let Some(mut player) = Player::launch(&job.key, &job.label)
                    {
                        let pid = player.0.id();
                        let _ = job.started.try_send(pid);
                        while let Ok(reply) = job.commands.recv_blocking() {
                            if !matches!(player.0.try_wait(), Ok(None)) {
                                break;
                            }
                            let _ = reply.try_send(pid);
                        }
                        ok = player.reap();
                        #[cfg(feature = "bench")]
                        if ok {
                            crate::bench::emit(format!("REAPED {pid}"));
                        }
                    }
                    let _ = job.stopped.try_send(ok);
                }
            }),
        )
    }
    pub fn launch(&self, key: Key, label: String) -> Option<Lease> {
        let (live, commands) = bounded(1);
        let (tx, started) = bounded(1);
        let (end, stopped) = bounded(1);
        self.0
            .try_send(Job {
                key,
                label,
                commands,
                started: tx,
                stopped: end,
            })
            .ok()?;
        Some(Lease {
            live,
            started,
            stopped,
        })
    }
}

#[cfg(all(test, not(feature = "bench")))]
#[path = "local_vm_tests.rs"]
mod vm_tests;
