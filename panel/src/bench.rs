//! Private launcher only. Exercise main(), the ordinary worker, its latest-only
//! slot and the real GTK timer. Nothing in this module ships in the binary.
use crate::backend::Update;
use gtk4::{Button, DropDown, Label, ListBox, Widget, prelude::*};
use std::{
    io::{self, BufRead},
    sync::{Mutex, OnceLock, mpsc},
    thread,
};
use volume_scout_core::Activity;
use volume_scout_native::{Change, Session};
use volume_scout_observer::{Connections, Event, GraphEvent};

static OUTPUT: OnceLock<mpsc::Sender<String>> = OnceLock::new();
static COMMANDS: OnceLock<Mutex<mpsc::Receiver<String>>> = OnceLock::new();

fn emit(line: String) {
    OUTPUT.get().unwrap().send(line).unwrap();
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
    let (Some(_), Some(t)) = (OUTPUT.get(), session.transition()) else {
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
    if OUTPUT.get().is_some() {
        emit(format!("published\t{received}"));
    }
}

pub fn consume(update: Option<&Update>) {
    let Some(update) = update else { return };
    let mut line = format!("gtk\t{:?}", update.status);
    for (id, view) in &update.snapshot.connections {
        line.push_str(&format!("\t{}:{}", id.0, path(view)));
    }
    emit(line);
}

fn mapped<T: IsA<Widget>>(root: &impl IsA<Widget>) -> Vec<T> {
    let mut result = Vec::new();
    let mut child = root.first_child();
    while let Some(widget) = child {
        if widget.is_mapped() {
            if let Ok(instance) = widget.clone().downcast::<T>() {
                result.push(instance);
            }
            result.extend(mapped::<T>(&widget));
        }
        child = widget.next_sibling();
    }
    result
}

fn inspect(window: &libadwaita::Window) {
    let list = mapped::<ListBox>(window)
        .into_iter()
        .find(|l| l.row_at_index(0).is_some())
        .unwrap();
    let details = mapped::<Label>(window)
        .into_iter()
        .find(|l| l.is_selectable())
        .unwrap();
    for index in 0.. {
        let Some(row) = list.row_at_index(index) else {
            break;
        };
        list.select_row(Some(&row));
        let cells = mapped::<Label>(&row)
            .iter()
            .map(|l| l.text().replace('\n', "|"))
            .collect::<Vec<_>>();
        emit(format!(
            "row\t{}\t{}",
            cells.join("\t"),
            details.text().replace('\n', "|")
        ));
    }
    emit("inspected".into());
}

thread_local! {static HOLD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };}

pub fn before_tick(window: &libadwaita::Window) -> bool {
    if let Ok(command) = COMMANDS.get().unwrap().lock().unwrap().try_recv() {
        match command.as_str() {
            "hold" => {
                HOLD.set(true);
                emit("held".into());
            }
            "release" => {
                HOLD.set(false);
                emit("released".into());
            }
            "cards" => {
                for id in mapped::<Label>(window)
                    .into_iter()
                    .filter(|l| l.text().starts_with('#'))
                {
                    let line = id.parent().unwrap().parent().unwrap();
                    let labels = mapped::<Label>(&line)
                        .iter()
                        .map(|l| l.text().to_string())
                        .collect::<Vec<_>>();
                    emit(format!("card\t{}", labels.join("\t")));
                }
                emit("cards".into());
            }
            "history" => {
                let button = mapped::<Button>(window)
                    .into_iter()
                    .find(|b| b.icon_name().as_deref() == Some("document-open-recent-symbolic"))
                    .unwrap();
                button.emit_clicked();
                emit("opened".into());
            }
            "filter" => {
                let filter = mapped::<DropDown>(window)
                    .into_iter()
                    .find(|d| d.tooltip_text().as_deref() == Some("Filter by change type"))
                    .unwrap();
                filter.set_selected(3);
                emit("filtered".into());
            }
            "inspect" => inspect(window),
            "home" => {
                let back = mapped::<Button>(window)
                    .into_iter()
                    .find(|b| b.tooltip_text().as_deref() == Some("Back to Home"))
                    .unwrap();
                back.emit_clicked();
                emit("home".into());
            }
            "quit" => {
                window.close();
                return false;
            }
            _ => panic!("unknown bench command"),
        }
    }
    !HOLD.get()
}

#[test]
#[ignore = "only through the isolated bench launcher"]
fn integrated() {
    use std::{env, path::Path};
    assert_eq!(env::current_exe().unwrap(), Path::new("/panel-test"));
    assert_eq!(env::var("PIPEWIRE_RUNTIME_DIR").unwrap(), "/run/relay");
    assert_eq!(env::var("PIPEWIRE_REMOTE").unwrap(), "scout-test");
    assert_eq!(env::var("DISPLAY").unwrap(), ":0");
    assert_eq!(env::var("XDG_CONFIG_HOME").unwrap(), "/inputs/config");
    assert!(!Path::new("/dev/snd").exists());
    let (send, receive) = mpsc::channel::<String>();
    OUTPUT.set(send).unwrap();
    let printer = thread::spawn(move || {
        for line in receive {
            println!("P1\t{line}");
            if line == "end" {
                break;
            }
        }
    });
    let (send, receive) = mpsc::channel();
    COMMANDS.set(Mutex::new(receive)).unwrap();
    thread::spawn(move || {
        for command in io::stdin().lock().lines() {
            send.send(command.unwrap()).unwrap();
        }
    });
    assert_eq!(crate::main(), gtk4::glib::ExitCode::SUCCESS);
    emit("end".into());
    printer.join().unwrap();
}
