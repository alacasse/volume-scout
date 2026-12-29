//! Private launcher only. Exercise main(), the ordinary worker, its latest-only
//! slot and the real GTK timer. Nothing in this module ships in the binary.
use crate::backend::Update;
use gtk4::{Button, Expander, Image, Label, ListBox, ToggleButton, Widget, prelude::*};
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

fn named<T: IsA<Widget>>(root: &impl IsA<Widget>, name: &str) -> T {
    let mut matches = mapped::<T>(root)
        .into_iter()
        .filter(|widget| widget.widget_name() == name);
    let widget = matches
        .next()
        .unwrap_or_else(|| panic!("missing mapped {name}"));
    assert!(matches.next().is_none(), "duplicate mapped {name}");
    widget
}

// The two synthetic openings have different readings. Read both complete
// columns, including their headings, while the comparison is open.
fn compare(window: &libadwaita::Window) {
    let button = named::<ToggleButton>(window, "compare-now");
    button.emit_clicked();
    let grid = mapped::<gtk4::Grid>(window)
        .into_iter()
        .find(|grid| {
            grid.child_at(0, 0)
                .and_then(|w| w.downcast::<Label>().ok())
                .is_some_and(|label| label.text() == "Setting")
        })
        .expect("missing current comparison");
    let column = |x| {
        (0..8)
            .map(|y| {
                let label = grid.child_at(x, y).unwrap().downcast::<Label>().unwrap();
                assert!(label.is_mapped());
                label.text().to_string()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        column(0),
        [
            "Setting",
            "Gain",
            "Ceiling",
            "Mute",
            "By side",
            "Received levels",
            "Positions",
            "Destinations"
        ]
    );
    for x in 1..=2 {
        emit(format!("comparison\t{}", column(x).join("\t")));
    }
    button.emit_clicked();
    assert!(!grid.is_mapped());
}

fn sources(window: &libadwaita::Window) {
    let button = mapped::<ToggleButton>(window)
        .into_iter()
        .find(|b| mapped::<Label>(b).iter().any(|l| l.text() == "Sources"))
        .expect("missing Sources button");
    button.emit_clicked();
    let expander = mapped::<Expander>(window)
        .into_iter()
        .find(|e| e.label().as_deref() == Some("Identities and sources"))
        .expect("missing source report");
    expander.set_expanded(true);
    let report = expander.child().unwrap().downcast::<Label>().unwrap();
    assert!(report.is_mapped() && report.is_selectable());
    emit(format!("sources\t{}", report.text().replace('\n', "|")));
    expander.set_expanded(false);
    button.emit_clicked();
}

// The isolated stereo scenario checks the rendered controls independently
// of the worker transcript. Restore each drawer to its original state.
fn controls(window: &libadwaita::Window) {
    compare(window);
    let closed: Vec<_> = mapped::<Button>(window)
        .into_iter()
        .filter(|button| {
            mapped::<Label>(button)
                .iter()
                .any(|l| l.text() == "Details")
                && mapped::<Image>(button)
                    .iter()
                    .any(|i| i.icon_name().as_deref() == Some("pan-down-symbolic"))
        })
        .collect();
    for button in &closed {
        button.emit_clicked();
    }
    let mut states = std::collections::BTreeMap::new();
    let mut channels = std::collections::BTreeMap::new();
    for id in mapped::<Label>(window) {
        let number = id.text();
        if !number
            .strip_prefix('#')
            .is_some_and(|n| n.parse::<u64>().is_ok())
        {
            continue;
        }
        let line = id.parent().unwrap();
        if let Some(image) = mapped::<Image>(&line).first() {
            let state = image.tooltip_text().unwrap();
            assert!(matches!(state.as_str(), "Muted" | "Unmuted"));
            let tile = line.ancestor(gtk4::FlowBoxChild::static_type()).unwrap();
            assert!(mapped::<Label>(&tile).iter().any(|l| l.text() == state));
            assert!(states.insert(number.to_string(), state).is_none());
        } else {
            let values: Vec<_> = mapped::<Label>(&line)
                .into_iter()
                .filter_map(|label| {
                    label
                        .text()
                        .split_once(" · ")
                        .map(|(channel, value)| (channel.to_owned(), value.to_owned()))
                })
                .collect();
            let [(first, a), (second, b)] = values.as_slice() else {
                panic!("Missing stereo labels for {number}")
            };
            assert_eq!((first.as_str(), second.as_str()), ("Ch. 1", "Ch. 2"));
            let sides = format!("Left {a} · Right {b}\nPositions · 3 · 4");
            assert!(
                mapped::<Label>(&line.parent().unwrap())
                    .iter()
                    .any(|l| l.text() == sides.as_str())
            );
            assert!(
                channels
                    .insert(number.to_string(), (a.clone(), b.clone()))
                    .is_none()
            );
        }
    }
    for button in closed {
        button.emit_clicked();
    }
    assert!(!states.is_empty() && states.len() == channels.len());
    for (id, state) in states {
        let (a, b) = &channels[&id];
        emit(format!("control\t{id}\t{state}\t{a}\t{b}"));
    }
    emit("controls".into());
}

fn inspect(window: &libadwaita::Window) {
    let list = named::<ListBox>(window, "history-list");
    let mut count = 0;
    for index in 0.. {
        let Some(row) = list.row_at_index(index) else {
            break;
        };
        list.select_row(Some(&row));
        assert!(row.is_selected() && row.is_mapped());
        count += 1;
        let cells = [
            "history-time",
            "history-opening",
            "history-app",
            "history-summary",
        ]
        .map(|name| named::<Label>(&row, name).text().replace('\n', "|"));
        // Selection can rebuild the inspector. Open the actual disclosure
        // for this row and read the selectable text inside it.
        let inspector = named::<gtk4::Box>(window, "history-inspector");
        let technical = named::<Expander>(&inspector, "history-technical");
        let comparison = mapped::<Label>(&inspector)
            .into_iter()
            .filter(|label| !label.is_ancestor(&technical))
            .map(|label| label.text().replace('\n', "|"))
            .collect::<Vec<_>>();
        technical.set_expanded(true);
        let details = named::<Label>(&technical, "history-readings");
        assert!(details.is_selectable() && !details.text().is_empty());
        emit(format!(
            "row\t{}\t{}\t{}",
            cells.join("\t"),
            comparison.join("|"),
            details.text().replace('\n', "|")
        ));
    }
    let active: Vec<_> = mapped::<ToggleButton>(window)
        .into_iter()
        .filter(|button| button.widget_name().starts_with("history-filter-") && button.is_active())
        .collect();
    assert_eq!(active.len(), 1);
    let caption = active[0].label().unwrap();
    assert_eq!(
        caption.split_whitespace().next_back().unwrap(),
        count.to_string()
    );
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
            "controls" => controls(window),
            "sources" => sources(window),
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
            "wide" => {
                // Keep both journal panes visible on the private 1280×900 display.
                window.set_default_size(1160, 800);
                emit("resized".into());
            }
            "history" => {
                named::<Button>(window, "app-journal").emit_clicked();
                emit("opened".into());
            }
            name if name.starts_with("filter-") => {
                let filter = named::<ToggleButton>(window, &format!("history-{name}"));
                assert!(filter.is_sensitive());
                if !filter.is_active() {
                    filter.emit_clicked();
                }
                assert!(filter.is_active(), "inactive {name}");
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
