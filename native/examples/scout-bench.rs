//! Line-oriented observer for the disposable, isolated test graph only.
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    io::{self, BufRead, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc,
    thread,
};
use volume_scout_core::{Activity, HistoryKey, Playback, ProfileKey, ProfileStatus};
use volume_scout_native::{Change, Session};
use volume_scout_observer::load_catalog;

const GAME: &str = "org.example.ScoutGame";

fn socket() -> io::Result<UnixStream> {
    if env::var("PIPEWIRE_RUNTIME_DIR").as_deref() != Ok("/run/relay")
        || env::var("PIPEWIRE_REMOTE").as_deref() != Ok("scout-test")
    {
        return Err(io::Error::other("expected isolated bench relay"));
    }
    UnixStream::connect("/run/relay/scout-test")
}

fn playback(p: &Playback) -> Value {
    json!({
        "id": p.id.0.to_string(), "member": p.identity.map(|m| m.0.to_string()),
        "gain": p.gain, "mute": p.mute, "channels": p.channels
    })
}

fn trace(session: &Session, seq: &mut u64, change: Option<Change>) -> io::Result<()> {
    let (event, stream) = match change {
        Some(Change::Added(s, id)) => ("added", Some((s, id))),
        Some(Change::Identified(s, id)) => ("identified", Some((s, id))),
        Some(Change::Props(s, id)) => ("props", Some((s, id))),
        Some(Change::Removed(s, id)) => ("removed", Some((s, id))),
        // Node states are outside this protocol and consume no trace number.
        Some(Change::State(..)) => return Ok(()),
        Some(Change::Ready) => ("ready", None),
        Some(Change::Gap) => ("gap", None),
        Some(Change::Lost) => ("lost", None),
        Some(Change::Profiles { complete, .. }) => {
            if !complete {
                eprintln!("incomplete profile scan");
            }
            ("scan", None)
        }
        None => ("end", None),
    };
    *seq = seq
        .checked_add(1)
        .ok_or_else(|| io::Error::other("sequence exhausted"))?;
    let catalog = session.catalog();
    let game = catalog
        .applications()
        .find(|a| a.key == Some("game"))
        .ok_or_else(|| io::Error::other("expected game application"))?;
    let [member] = game.identities else {
        return Err(io::Error::other("expected one game member"));
    };
    let activity = match game.activity {
        Activity::Unknown => "unknown",
        Activity::Active(_) => "active",
        Activity::Inactive => "inactive",
    };
    let open = catalog.unattributed().map(|pending| {
        let mut result = pending.iter().map(playback).collect::<Vec<_>>();
        for app in catalog.applications() {
            if let Activity::Active(playing) = app.activity {
                result.extend(playing.iter().map(playback));
            }
        }
        result
    });
    let status = match catalog.profile_status() {
        ProfileStatus::Unknown => "unknown",
        ProfileStatus::Current => "current",
        ProfileStatus::Stale => "stale",
    };
    let history = catalog
        .history()
        .iter()
        .find(|e| matches!(&e.key, HistoryKey::AppId(key, _) if key == GAME));
    let profile = catalog
        .profiles()
        .find(|(p, _)| matches!(&p.key, ProfileKey::AppId(key) if key == GAME));
    let row = json!({
        "seq": *seq, "epoch": session.epoch().0, "event": event,
        "serial": stream.map(|(s,_)|s.0), "id": stream.map(|(_,id)|id.0.to_string()),
        "activity": activity, "open": open, "last": catalog.last_live(member.id).map(playback),
        "profile_status": status, "profile": profile.and_then(|(p,_)|p.gain),
        "history": history.and_then(|e|e.gain),
        "requested": game.protection.requested_gain(member.inheritance),
    });
    let mut out = io::stdout().lock();
    writeln!(out, "{row}")?;
    out.flush()
}

fn main() -> Result<(), Box<dyn Error>> {
    let [config, history, profiles]: [PathBuf; 3] = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "expected CONFIG HISTORY PROFILES")?;
    let startup = load_catalog(&config, &history);
    startup.config.map_err(|_| "configuration failed")?;
    startup.history.map_err(|_| "history failed")?;
    let mut session = Session::connect(startup.catalog, socket()?)?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut seq = 0u64;
    let mut pending = None;
    let mut scanning = false;
    loop {
        if let Some(change) = session.poll() {
            if matches!(change, Change::Profiles { .. } | Change::Gap | Change::Lost) {
                scanning = false;
            }
            trace(&session, &mut seq, Some(change))?;
        }
        // Finish the command before processing a pipelined quit. A lost
        // connection cancels the pending reply but allows reconnection.
        if scanning {
            continue;
        }
        if pending.is_none() {
            match rx.try_recv() {
                Ok(line) => pending = Some(line?),
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => return Err("EOF before quit".into()),
            }
        }
        match pending.as_deref() {
            Some("scan") => match session.scan(profiles.clone()) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                Ok(_) => scanning = true,
                Err(e) => return Err(e.into()),
            },
            Some("reconnect") => session.reconnect(socket()?)?,
            Some("quit") => return Ok(trace(&session, &mut seq, None)?),
            _ => return Err("unknown command".into()),
        }
        pending = None;
    }
}
