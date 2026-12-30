//! Worker trace and private JSON endpoint for the isolated GTK bench.
use crate::{backend::Update, i18n::Lang};
use std::{env, fs, io, os::unix::fs::FileTypeExt, path::Path, sync::OnceLock};
use volume_scout_core::Activity;
use volume_scout_native::{Change, Session};
use volume_scout_observer::{Connections, Event, GraphEvent};

static TRACING: OnceLock<()> = OnceLock::new();

fn emit(line: String) {
    println!("P1\t{line}");
}

fn path(view: &Connections) -> String {
    let mut fields = vec![format!("{:?}", view.coverage)];
    for dest in &view.destinations {
        for c in &dest.links {
            assert_eq!(c.input.node, dest.node.id);
            fields.push(format!(
                "{},{},{},{},{},{},{},{:?},{:?}",
                c.link.id.serial.0,
                c.output.node.serial.0,
                c.output.id.serial.0,
                c.output.channel.as_deref().unwrap_or("-"),
                dest.node.id.serial.0,
                c.input.id.serial.0,
                c.input.channel.as_deref().unwrap_or("-"),
                dest.node.kind,
                c.state,
            ));
        }
    }
    fields.join(";")
}

pub fn received(session: &Session, change: Option<&Change>) {
    let (Some(_), Some(t)) = (TRACING.get(), session.transition()) else {
        return;
    };
    if let Some(Change::Added(serial, id)) = change {
        emit(format!("open\t{}\t{}", serial.0, id.0));
    }
    let event = match Event::from(t.event.clone()) {
        Event::Graph(GraphEvent::Node(node)) => format!("node:{}", node.id.serial.0),
        Event::Graph(GraphEvent::Removed(id)) => format!("removed:{}", id.serial.0),
        Event::Graph(GraphEvent::Gap) => "graph-gap".to_owned(),
        _ => format!("{change:?}"),
    };
    let mut line = format!("rx\t{}\t{}\t{event}", t.epoch.0, t.received);
    for app in session.catalog().applications() {
        if let Activity::Active(open) = app.activity {
            for p in open {
                let levels = p
                    .channels
                    .as_ref()
                    .map(|c| c.iter().map(f64::to_string).collect::<Vec<_>>().join(","))
                    .unwrap_or_default();
                line.push_str(&format!(
                    "\t{}:{}:{}:{}:{}:{}:{}",
                    p.id.0,
                    p.identity.map_or(0, |m| m.0),
                    p.gain.unwrap_or(-1.0),
                    p.ceiling.unwrap_or(-1.0),
                    p.mute.map_or("-", |m| if m { "1" } else { "0" }),
                    levels,
                    session
                        .connections(p.id)
                        .as_ref()
                        .map(path)
                        .unwrap_or_default()
                ));
            }
        }
    }
    emit(line);
}

pub fn published(received: u64) {
    if TRACING.get().is_some() {
        emit(format!("published\t{received}"));
    }
}

pub fn consume(update: Option<&Update>) {
    let (Some(_), Some(update)) = (TRACING.get(), update) else {
        return;
    };
    let mut line = format!("taken\t{:?}", update.status);
    for (id, view) in &update.snapshot.connections {
        line.push_str(&format!("\t{}:{}", id.0, path(view)));
    }
    emit(line);
}

#[test]
#[ignore = "only through the isolated bench launcher"]
fn integrated() {
    assert_eq!(env::current_exe().unwrap(), Path::new("/panel-test"));
    assert_eq!(env::var("PIPEWIRE_RUNTIME_DIR").unwrap(), "/run/relay");
    assert_eq!(env::var("PIPEWIRE_REMOTE").unwrap(), "scout-test");
    assert_eq!(env::var("DISPLAY").unwrap(), ":0");
    assert_eq!(env::var("XDG_CONFIG_HOME").unwrap(), "/inputs/config");
    assert!(!Path::new("/dev/snd").exists());
    // Keep libtest and worker traces on stdout. Only JSON replies go
    // through the extra anonymous pipe inherited from the GTK driver.
    let fd: u32 = env::var("BENCH_REPLY_FD").unwrap().parse().unwrap();
    let path = format!("/proc/self/fd/{fd}");
    assert!(fs::metadata(&path).unwrap().file_type().is_fifo());
    let replies = fs::OpenOptions::new().write(true).open(path).unwrap();
    TRACING.set(()).unwrap();
    crate::serve(Lang::current(), false, io::stdin().lock(), replies).unwrap();
}
