use crate::{Capture, Result, format::*};
use audio_engine::{Event as Audio, Transition};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Write},
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use volume_scout_core::{Catalog, PlaybackId};
use volume_scout_native::Session;

#[derive(Serialize, Default)]
struct Available {
    opening: u64,
    #[serde(skip)]
    measured: bool,
    gain: bool,
    ceiling: bool,
    mute: bool,
    channels: bool,
    map: bool,
}

struct Retained {
    opening: Option<u64>,
    measurement: Option<u64>,
    bytes: Vec<u8>,
}

struct Recorder {
    remaining: usize,
    records: Vec<Retained>,
    active: BTreeMap<u64, Available>,
    ready: bool,
    break_received: Option<u64>,
}

impl Recorder {
    fn new(max_bytes: usize) -> Self {
        Self {
            remaining: max_bytes - HEADER.len() - RESERVE,
            records: Vec::new(),
            active: BTreeMap::new(),
            ready: false,
            break_received: None,
        }
    }

    fn withdraw(&mut self, id: u64) {
        if self.active.remove(&id).is_some() {
            self.records.retain(|r| {
                if r.opening == Some(id) {
                    self.remaining += r.bytes.len();
                    return false;
                }
                true
            });
        }
    }

    // An accepted stream transition without a product change withdraws
    // the entire opening. Do this even on the last allowed transition.
    fn accept(
        &mut self,
        t: &Transition,
        visible: bool,
        has_measurement: impl FnOnce(PlaybackId) -> bool,
        elapsed: Duration,
        duration: Duration,
        stopped: bool,
    ) -> Option<Reason> {
        let id = t.opening.map(|o| o.number());
        if !visible && let Some(id) = id {
            self.withdraw(id);
        }
        // A dispatch started within the window can finish outside it.
        if let Some(reason) = expired(elapsed, duration, self.ready) {
            return Some(reason);
        }
        if matches!(t.event, Audio::Lost | Audio::Gap) {
            self.break_received = Some(t.received);
            return Some(if t.event == Audio::Lost {
                Reason::Lost
            } else {
                Reason::Gap
            });
        }
        if stopped {
            return Some(Reason::Stop);
        }
        if t.received >= MAX_TRANSITIONS || id.is_some_and(|n| n > MAX_OPENINGS) {
            return Some(Reason::Limit);
        }
        if !visible {
            return None;
        }
        let event = match (&t.event, id) {
            (Audio::Ready, _) if !self.ready => Event::Ready,
            (Audio::Added(_), Some(id)) => Event::Open(id),
            (Audio::Removed(_), Some(id)) => Event::Close(id),
            // Contradictory identification can invalidate a product reading
            // even when the opening remains visible. Keep the earlier facts
            // anonymous and mark the boundary without storing identity.
            (Audio::Identified(..), Some(id))
                if self.active.get(&id).is_some_and(|a| a.measured)
                    && !has_measurement(PlaybackId(id)) =>
            {
                Event::Reset(id)
            }
            (Audio::Props(_, levels), Some(id)) => {
                let values = Values::from_levels(levels);
                if !values.valid() {
                    return Some(Reason::Limit);
                }
                Event::Reading(id, values)
            }
            _ => return None,
        };
        let record = Record {
            received: t.received,
            elapsed_ms: elapsed.as_millis() as u64,
            event,
        };
        let bytes = line(&record);
        if self.records.len() >= MAX_RECORDS || bytes.len() > MAX_LINE {
            return Some(Reason::Limit);
        }
        if bytes.len() > self.remaining {
            return Some(Reason::Quota);
        }
        let measurement = match record.event {
            Event::Open(opening) | Event::Reset(opening) => {
                self.active.insert(
                    opening,
                    Available {
                        opening,
                        ..Available::default()
                    },
                );
                None
            }
            Event::Close(id) => {
                self.active.remove(&id);
                None
            }
            Event::Ready => {
                self.ready = true;
                None
            }
            Event::Reading(id, v) => {
                let Some(a) = self.active.get_mut(&id) else {
                    return Some(Reason::Limit);
                };
                a.measured = true;
                a.gain = v.gain.is_some();
                a.ceiling = v.ceiling.is_some();
                a.mute = v.mute.is_some();
                a.channels = v.channels.is_some();
                a.map = v.map.is_some();
                Some(t.received)
            }
        };
        self.remaining -= bytes.len();
        self.records.push(Retained {
            opening: id,
            measurement,
            bytes,
        });
        None
    }

    fn signal(&self) -> Vec<u8> {
        let openings: Vec<_> = self.active.values().collect();
        line(&serde_json::json!({"event":"ready", "openings":openings}))
    }

    fn finish(self, path: &Path, reason: Reason, elapsed_ms: u64) -> io::Result<()> {
        let footer = line(&Footer {
            records: self.records.len(),
            end: End {
                reason,
                elapsed_ms,
                tail_uncertain: true,
                last_received: self.records.iter().rev().find_map(|r| r.measurement),
                break_received: self.break_received,
            },
        });
        assert!(footer.len() <= RESERVE);
        let file = File::options()
            .write(true)
            .mode(0o600)
            .create_new(true)
            .open(path)?;
        let mut out = io::BufWriter::new(file);
        out.write_all(HEADER)?;
        for record in self.records {
            out.write_all(&record.bytes)?;
        }
        out.write_all(&footer)?;
        out.flush()?;
        out.get_ref().sync_all()
    }
}

fn connect(path: &Path) -> io::Result<UnixStream> {
    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    Ok(fd.into())
}

fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err("invalid or inaccessible file"),
    }
}

fn new_path(path: &Path) -> Result<PathBuf> {
    let parent = path.parent().ok_or("invalid path")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let name = path.file_name().ok_or("invalid path")?;
    if !path
        .as_os_str()
        .as_encoded_bytes()
        .ends_with(name.as_encoded_bytes())
        || !parent.is_dir()
        || present(path)?
    {
        return Err("expected a new file in an existing directory");
    }
    Ok(parent
        .canonicalize()
        .map_err(|_| "cannot resolve directory")?
        .join(name))
}

// A full stdout pipe must not keep observation alive or prevent finalization.
fn notify(output: &File, bytes: Vec<u8>, timeout: Duration) -> bool {
    let Ok(mut file) = output.try_clone() else {
        return false;
    };
    let (send, receive) = mpsc::channel();
    if thread::Builder::new()
        .spawn(move || {
            let _ = send.send(file.write_all(&bytes).and_then(|_| file.flush()));
        })
        .is_err()
    {
        return false;
    }
    matches!(receive.recv_timeout(timeout), Ok(Ok(())))
}

fn reader_lost(output: &File) -> bool {
    let mut descriptors = [PollFd::new(output, PollFlags::empty())];
    // Error and hangup are reported even without requesting writes.
    poll(&mut descriptors, Some(&Timespec::default())).is_ok_and(|n| n > 0)
}

fn expired(elapsed: Duration, duration: Duration, ready: bool) -> Option<Reason> {
    if elapsed >= duration {
        Some(Reason::Duration)
    } else if !ready && elapsed >= Duration::from_secs(5) {
        Some(Reason::DiscoveryTimeout)
    } else {
        None
    }
}

trait CaptureSource {
    fn poll_visible(&mut self) -> bool;
    fn transition(&self) -> Option<&Transition>;
    fn has_measurement(&self, id: PlaybackId) -> bool;
}

impl CaptureSource for Session {
    fn poll_visible(&mut self) -> bool {
        self.poll().is_some()
    }

    fn transition(&self) -> Option<&Transition> {
        Session::transition(self)
    }

    fn has_measurement(&self, id: PlaybackId) -> bool {
        self.measurement(id).is_some()
    }
}

pub fn run(options: Capture, output: File, discovered: mpsc::Sender<()>) -> Result<()> {
    let start = Instant::now();
    capture(
        options,
        output,
        discovered,
        || start.elapsed(),
        |path| {
            let socket = connect(path).map_err(|_| "socket connection failed")?;
            Session::connect(Catalog::new([]).unwrap(), socket).map_err(|_| "session setup failed")
        },
    )
}

fn capture<S: CaptureSource>(
    options: Capture,
    output: File,
    discovered: mpsc::Sender<()>,
    elapsed: impl Fn() -> Duration,
    open: impl FnOnce(&Path) -> Result<S>,
) -> Result<()> {
    let destination = new_path(&options.output)?;
    let stop_file = options.stop_file.as_deref().map(new_path).transpose()?;
    if stop_file.as_ref() == Some(&destination) {
        return Err("output and stop file must be distinct");
    }
    let stop_requested = || match &stop_file {
        Some(path) => present(path),
        None => Ok(false),
    };
    let mut session = open(&options.socket)?;
    let mut recorder = Recorder::new(options.max_bytes);
    let reason = loop {
        if let Some(reason) = expired(elapsed(), options.duration, recorder.ready) {
            break reason;
        }
        if stop_requested()? {
            break Reason::Stop;
        }
        if reader_lost(&output) {
            break Reason::ReaderLost;
        }
        let visible = session.poll_visible();
        let Some(t) = session.transition() else {
            continue;
        };
        // A marker can appear during poll. Include its lookup in the
        // deadline check and still process exclusions and observed breaks.
        let stopped = stop_requested()?;
        let now = elapsed();
        let was_ready = recorder.ready;
        if let Some(reason) = recorder.accept(
            t,
            visible,
            |id| session.has_measurement(id),
            now,
            options.duration,
            stopped,
        ) {
            break reason;
        }
        if !was_ready && recorder.ready {
            let _ = discovered.send(());
            let timeout = (options.duration - now).min(Duration::from_millis(500));
            if !notify(&output, recorder.signal(), timeout) {
                break Reason::ReaderLost;
            }
        }
    };
    let elapsed_ms = elapsed().as_millis() as u64;
    recorder
        .finish(&destination, reason, elapsed_ms)
        .map_err(|_| "cannot finalize capture")?;
    if reason == Reason::ReaderLost
        || !notify(
            &output,
            line(&serde_json::json!({"event":"end","reason":reason})),
            Duration::from_millis(500),
        )
    {
        return Err("capture finalized but stdout unavailable");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
