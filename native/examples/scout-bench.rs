//! Line-oriented observer for the disposable, isolated test graph only.
use audio_engine::{Coverage, Direction, Event, GraphEvent, GraphId, LinkState, NodeKind, Serial};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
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

struct Trace {
    seq: u64,
    links: bool,
    generations: BTreeMap<Serial, u64>,
}

impl Trace {
    // This single-epoch scenario never reintroduces a retired serial.
    fn check_id(&mut self, session: &Session, id: GraphId) -> io::Result<()> {
        if id.epoch != session.epoch()
            || *self.generations.entry(id.serial).or_insert(id.generation) != id.generation
        {
            return Err(io::Error::other("changed graph incarnation"));
        }
        Ok(())
    }
}

fn open_playback(session: &Session, p: &Playback, trace: &mut Trace) -> io::Result<Value> {
    let mut row = playback(p);
    if !trace.links {
        return Ok(row);
    }
    row["ceiling"] = json!(p.ceiling);
    row["connections"] = Value::Null;
    let Some(view) = session.connections(p.id) else {
        return Ok(row);
    };
    let mut destinations = Vec::new();
    for destination in view.destinations {
        let node = destination.node;
        let mut edges = Vec::new();
        for connection in destination.links {
            let link = connection.link;
            let output = connection.output;
            let input = connection.input;
            for id in [link.id, output.id, output.node, input.id, input.node] {
                trace.check_id(session, id)?;
            }
            if link.output.port != output.id
                || link.output.node != output.node
                || output.direction != Direction::Output
                || link.input.port != input.id
                || link.input.node != input.node
                || input.direction != Direction::Input
                || input.node != node.id
            {
                return Err(io::Error::other("inconsistent link endpoints"));
            }
            edges.push(json!({
                "id": link.id.serial.0,
                "output_node": output.node.serial.0, "output_port": output.id.serial.0,
                "output_channel": output.channel,
                "input_node": input.node.serial.0, "input_port": input.id.serial.0,
                "input_channel": input.channel,
                "state": match connection.state {
                    LinkState::Unknown => "unknown",
                    LinkState::Error => "error",
                    LinkState::Unlinked => "unlinked",
                    LinkState::Init => "init",
                    LinkState::Negotiating => "negotiating",
                    LinkState::Allocating => "allocating",
                    LinkState::Paused => "paused",
                    LinkState::Active => "active",
                },
            }));
        }
        if edges.is_empty() {
            return Err(io::Error::other("destination without a link"));
        }
        destinations.push(json!({
            "node": node.id.serial.0, "kind": match node.kind {
                NodeKind::Playback => "playback",
                NodeKind::Sink => "sink",
                NodeKind::Intermediate => "intermediate",
                NodeKind::Unknown => "unknown",
            },
            "links": edges,
        }));
    }
    row["connections"] = json!({
        "coverage": match view.coverage {
            Coverage::Discovering => "discovering",
            Coverage::Ready => "ready",
            Coverage::Partial => "partial",
            Coverage::Lost => "lost",
        },
        "destinations": destinations,
    });
    Ok(row)
}

fn trace_transition(
    session: &Session,
    change: Option<&Change>,
    trace: &mut Trace,
    row: &mut Value,
) -> io::Result<()> {
    row["received"] = Value::Null;
    row["removed"] = Value::Null;
    // Quit can arrive in the same iteration as an audio poll.
    if matches!(change, None | Some(Change::Profiles { .. })) {
        return Ok(());
    }
    let t = session
        .transition()
        .ok_or_else(|| io::Error::other("missing transition"))?;
    if t.epoch != session.epoch()
        || matches!(t.event, Event::Graph(_)) != matches!(change, Some(Change::Graph))
    {
        return Err(io::Error::other("mismatched audio transition"));
    }
    row["received"] = json!(t.received);
    match &t.event {
        Event::Graph(_) if t.opening.is_some() => {
            return Err(io::Error::other("graph event with an opening"));
        }
        Event::Graph(GraphEvent::Gap) => return Err(io::Error::other("graph gap")),
        Event::Graph(GraphEvent::Node(node)) => trace.check_id(session, node.id)?,
        Event::Graph(GraphEvent::Port(port)) => trace.check_id(session, port.id)?,
        Event::Graph(GraphEvent::Link(link)) => trace.check_id(session, link.id)?,
        Event::Graph(GraphEvent::State(id, _)) => trace.check_id(session, *id)?,
        Event::Graph(GraphEvent::Removed(id)) => {
            trace.check_id(session, *id)?;
            row["removed"] = json!(id.serial.0);
        }
        _ => {}
    }
    Ok(())
}

fn trace(session: &Session, state: &mut Trace, change: Option<Change>) -> io::Result<()> {
    let (event, stream) = match change {
        Some(Change::Added(s, id)) => ("added", Some((s, id))),
        Some(Change::Identified(s, id)) => ("identified", Some((s, id))),
        Some(Change::Props(s, id)) => ("props", Some((s, id))),
        Some(Change::Removed(s, id)) => ("removed", Some((s, id))),
        // Keep the original protocol and sequence numbers for the gain scenarios.
        Some(Change::State(..) | Change::Graph) if !state.links => return Ok(()),
        Some(Change::State(s, id)) => ("state", Some((s, id))),
        Some(Change::Graph) => ("graph", None),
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
    state.seq = state
        .seq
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
    let open = catalog
        .unattributed()
        .map(|pending| {
            let attributed = catalog.applications().flat_map(|app| match app.activity {
                Activity::Active(playing) => playing,
                _ => &[],
            });
            pending
                .iter()
                .chain(attributed)
                .map(|p| open_playback(session, p, state))
                .collect::<io::Result<Vec<_>>>()
        })
        .transpose()?;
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
    let mut row = json!({
        "seq": state.seq, "epoch": session.epoch().0, "event": event,
        "serial": stream.map(|(s,_)|s.0), "id": stream.map(|(_,id)|id.0.to_string()),
        "activity": activity, "open": open, "last": catalog.last_live(member.id).map(playback),
        "profile_status": status, "profile": profile.and_then(|(p,_)|p.gain),
        "history": history.and_then(|e|e.gain),
        "requested": game.protection.requested_gain(member.inheritance),
    });
    if state.links {
        trace_transition(session, change.as_ref(), state, &mut row)?;
    }
    let mut out = io::stdout().lock();
    writeln!(out, "{row}")?;
    out.flush()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let (config, history, profiles, links) = match args.as_slice() {
        [config, history, profiles] => (config, history, profiles, false),
        [config, history, profiles, flag] if flag.as_os_str() == "--links" => {
            (config, history, profiles, true)
        }
        _ => return Err("expected CONFIG HISTORY PROFILES [--links]".into()),
    };
    let startup = load_catalog(config, history);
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
    let mut state = Trace {
        seq: 0,
        links,
        generations: BTreeMap::new(),
    };
    let mut pending = None;
    let mut scanning = false;
    loop {
        if let Some(change) = session.poll() {
            if matches!(change, Change::Profiles { .. } | Change::Gap | Change::Lost) {
                scanning = false;
            }
            trace(&session, &mut state, Some(change))?;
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
            Some("quit") => return Ok(trace(&session, &mut state, None)?),
            _ => return Err("unknown command".into()),
        }
        pending = None;
    }
}
