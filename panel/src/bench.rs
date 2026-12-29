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

fn optional_named<T: IsA<Widget>>(root: &impl IsA<Widget>, name: &str) -> Option<T> {
    let mut matches = mapped::<T>(root)
        .into_iter()
        .filter(|widget| widget.widget_name() == name);
    let widget = matches.next();
    assert!(matches.next().is_none(), "duplicate mapped {name}");
    widget
}

fn named<T: IsA<Widget>>(root: &impl IsA<Widget>, name: &str) -> T {
    optional_named(root, name).unwrap_or_else(|| panic!("missing mapped {name}"))
}

// A row keeps its opening ID when the card switches modes or reorders
// playbacks. Verify the displayed number as well as the widget's identity.
fn playbacks(window: &libadwaita::Window) -> Vec<gtk4::Box> {
    let rows: Vec<_> = mapped::<gtk4::Box>(window)
        .into_iter()
        .filter(|row| row.widget_name().starts_with("playback-"))
        .collect();
    assert!(!rows.is_empty(), "missing mapped playbacks");
    rows
}

fn text(row: &gtk4::Box, name: &str) -> String {
    named::<Label>(row, name).text().to_string()
}

fn number(row: &gtk4::Box, name: &str) -> String {
    let hidden = if name == "stream-id" {
        "compare-"
    } else {
        "stream-"
    };
    for label in mapped::<Label>(row) {
        assert!(
            !label.widget_name().starts_with(hidden),
            "mixed playback modes"
        );
    }
    let id = text(row, name);
    let n = id.strip_prefix('#').unwrap().parse::<u64>().unwrap();
    assert_eq!(row.widget_name(), format!("playback-{n}"));
    id
}

fn state(row: &gtk4::Box) -> String {
    let image = named::<Image>(row, "stream-mute");
    let state = text(row, "stream-state");
    assert_eq!(image.tooltip_text().as_deref(), Some(state.as_str()));
    let icon = match state.as_str() {
        "Muted" => "audio-volume-muted-symbolic",
        "Unmuted" => "audio-volume-high-symbolic",
        _ => panic!("missing stereo mute state"),
    };
    assert_eq!(image.icon_name().as_deref(), Some(icon));
    state
}

fn cards(window: &libadwaita::Window) {
    for row in playbacks(window) {
        let id = number(&row, "stream-id");
        let gain = named::<Label>(&row, "stream-gain");
        let ceiling = named::<Label>(&row, "stream-ceiling");
        let destination = named::<Label>(&row, "stream-destination");
        assert_eq!(
            gain.tooltip_text().unwrap(),
            format!("Gain · {}", gain.text())
        );
        assert_eq!(
            ceiling.tooltip_text().unwrap(),
            format!("Playback {id} · Mixing ceiling {}", ceiling.text())
        );
        assert_eq!(destination.tooltip_text().unwrap(), destination.text());
        let cells = [
            id,
            gain.text().to_string(),
            ceiling.text().to_string(),
            state(&row),
            destination.text().to_string(),
        ];
        emit(format!("card\t{}", cells.join("\t")));
    }
    emit("cards".into());
}

// The wide layout has one row of sortable headings. Its per-cell captions
// are hidden, so check the visible titles, tooltips and actual column order.
const COLUMNS: [(&str, &str, &str); 9] = [
    ("id", "Playback", "Playback"),
    ("gain", "Gain", "Gain"),
    ("ceiling", "Ceiling", "Ceiling"),
    ("mute", "Mute", "Mute"),
    ("left", "Left", "Left"),
    ("right", "Right", "Right"),
    ("levels", "Levels", "Received levels"),
    ("positions", "Positions", "Positions"),
    ("destination", "Destination", "Destinations"),
];

fn headings(window: &libadwaita::Window, active: &str, arrow: &str) {
    let header = named::<gtk4::Box>(window, "compare-headings");
    let buttons = mapped::<Button>(&header);
    assert_eq!(buttons.len(), COLUMNS.len());
    for (button, (field, short, title)) in buttons.iter().zip(COLUMNS) {
        assert_eq!(button.widget_name(), format!("sort-{field}"));
        assert_eq!(button.tooltip_text().unwrap(), title);
        let label = button.child().unwrap().downcast::<Label>().unwrap();
        assert!(label.is_mapped() && button.is_sensitive());
        let suffix = if field == active { arrow } else { "" };
        assert_eq!(label.text(), format!("{short}{suffix}"));
    }
}

// Compare actual allocations after GTK has processed the resize. The first
// control case has two ordinary stereo rows with known sides and short levels.
fn comparison_widths(window: &libadwaita::Window) -> [i32; 3] {
    let header = named::<gtk4::Box>(window, "compare-headings");
    let rows = playbacks(window);
    for (field, _, _) in &COLUMNS[1..] {
        let button = named::<Button>(&header, &format!("sort-{field}"));
        let title = button.compute_bounds(window).unwrap();
        for row in &rows {
            let label = named::<Label>(row, &format!("compare-{field}"));
            let cell = label.compute_bounds(window).unwrap();
            assert_eq!(
                (cell.x(), cell.width()),
                (title.x(), title.width()),
                "{field}"
            );
            if matches!(*field, "left" | "right") {
                assert_eq!(label.layout().line_count(), 1);
            }
        }
    }
    ["levels", "positions", "destination"]
        .map(|field| named::<Button>(&header, &format!("sort-{field}")).width())
}

fn grow_comparison(window: &libadwaita::Window) {
    let before = comparison_widths(window);
    let width = window.width();
    window.set_default_size(1240, 800);
    // The X11 configure event and the idle layout pass can span several
    // frames. Wait for both instead of assuming a particular frame rate.
    window.add_tick_callback(move |window, _| {
        if window.width() <= width || named::<Button>(window, "sort-levels").width() <= before[0] {
            return gtk4::glib::ControlFlow::Continue;
        }
        let after = comparison_widths(window);
        assert!(
            after.iter().zip(before).all(|(&new, old)| new > old),
            "comparison did not share extra space: {before:?} -> {after:?}"
        );
        emit("resized".into());
        gtk4::glib::ControlFlow::Break
    });
}

fn sort_gain(window: &libadwaita::Window, descending: bool) {
    headings(window, "gain", if descending { " ↓" } else { " ↑" });
    let order: Vec<_> = playbacks(window)
        .iter()
        .map(|r| number(r, "compare-id"))
        .collect();
    let (event, next) = if descending {
        ("descending", "sort-id")
    } else {
        ("ascending", "sort-gain")
    };
    named::<Button>(window, next).emit_clicked();
    emit(format!("{event}\t{}", order.join("\t")));
}

fn compare(window: &libadwaita::Window) {
    assert!(named::<ToggleButton>(window, "compare-now").is_active());
    headings(window, "id", " ↑");
    let mut previous = None;
    for row in playbacks(window) {
        let id = number(&row, "compare-id");
        let current = id[1..].parse::<u64>().unwrap();
        assert!(previous.is_none_or(|n| n < current), "wrong playback order");
        previous = Some(current);
        let labels: Vec<_> = mapped::<Label>(&row)
            .into_iter()
            .filter(|l| l.widget_name().starts_with("compare-"))
            .collect();
        assert_eq!(labels.len(), COLUMNS.len() + 1);
        for (label, (field, _, _)) in labels.iter().zip(COLUMNS) {
            assert_eq!(label.widget_name(), format!("compare-{field}"));
            if field != "id" {
                assert_eq!(label.tooltip_text().unwrap(), label.text());
            }
        }
        assert_eq!(labels.last().unwrap().widget_name(), "compare-links");
        let cells: Vec<_> = labels.iter().map(|l| l.text().to_string()).collect();
        let mute = match cells[3].as_str() {
            "On" => "Muted",
            "Off" => "Unmuted",
            _ => panic!("missing comparison mute state"),
        };
        let (a, b) = drawer(&row, true, &cells[1], &cells[2], mute);
        assert_eq!((&a, &b), (&cells[4], &cells[5]));
        let journal = named::<Button>(&row, "compare-journal");
        assert_eq!(
            journal.tooltip_text().unwrap(),
            format!("Journal for playback {id}")
        );
        emit(format!("comparison\t{}", cells.join("\t")));
    }
    named::<ToggleButton>(window, "show-streams").emit_clicked();
    emit("switched".into());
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

// Both modes must reveal the same readings. In wide Compare only
// the disclosure arrow is visible, not the Details label.
fn drawer(
    row: &gtk4::Box,
    compact: bool,
    gain: &str,
    ceiling: &str,
    mute: &str,
) -> (String, String) {
    let button = named::<ToggleButton>(row, "stream-details");
    assert!(button.is_sensitive() && !button.is_active());
    let titles = mapped::<Label>(&button);
    if compact {
        assert!(titles.is_empty());
    } else {
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].text(), "Details");
    }
    let arrow = mapped::<Image>(&button).pop().unwrap();
    assert_eq!(arrow.icon_name().as_deref(), Some("pan-down-symbolic"));
    button.emit_clicked();
    assert_eq!(arrow.icon_name().as_deref(), Some("pan-up-symbolic"));
    let labels = mapped::<Label>(row);
    let channels: Vec<_> = labels
        .iter()
        .map(Label::text)
        .filter(|text| text.starts_with("Ch. "))
        .collect();
    assert_eq!(channels.len(), 2, "expected stereo");
    let a = channels[0].strip_prefix("Ch. 1 · ").unwrap();
    let b = channels[1].strip_prefix("Ch. 2 · ").unwrap();
    let sides = format!("Left {a} · Right {b}\nPositions · 3 · 4");
    assert!(labels.iter().any(|l| l.text() == sides.as_str()));
    let exact = format!("Gain {gain}  ·  Ceiling {ceiling}  ·  {mute}");
    assert!(labels.iter().any(|l| l.text() == exact.as_str()));
    button.emit_clicked();
    assert!(!button.is_active());
    (a.into(), b.into())
}

fn controls(window: &libadwaita::Window) {
    assert!(named::<ToggleButton>(window, "show-streams").is_active());
    let legend = mapped::<Label>(window)
        .into_iter()
        .find(|label| label.text() == "Playback")
        .expect("missing playback legend")
        .parent()
        .unwrap();
    let titles: Vec<_> = mapped::<Label>(&legend)
        .iter()
        .map(Label::text)
        .filter(|text| !text.is_empty())
        .collect();
    assert_eq!(
        titles,
        ["Playback", "1×", "Gain", "Ceiling", "Mute", "Destination"]
    );
    for row in playbacks(window) {
        let id = number(&row, "stream-id");
        let line = named::<Label>(&row, "stream-id").parent().unwrap();
        let columns: Vec<_> = mapped::<Widget>(&line)
            .into_iter()
            .filter(|w| w.parent().as_ref() == Some(&line))
            .filter_map(|w| w.widget_name().strip_prefix("stream-").map(str::to_owned))
            .collect();
        assert_eq!(
            columns,
            [
                "id",
                "gain",
                "ceiling",
                "mute",
                "state",
                "destination",
                "details"
            ]
        );
        let mute = state(&row);
        let (a, b) = drawer(
            &row,
            false,
            &text(&row, "stream-gain"),
            &text(&row, "stream-ceiling"),
            &mute,
        );
        emit(format!("control\t{id}\t{mute}\t{a}\t{b}"));
    }
    emit("controls".into());
}

fn technical_readings(technical: &Expander, links: bool) -> String {
    technical.set_expanded(true);
    // Exclude the disclosure title, but include unnamed labels in its body.
    // Filtering by widget name here could hide a second copy of a reading.
    let body = technical.child().expect("missing disclosure content");
    let labels = mapped::<Label>(&body);
    if links {
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].widget_name(), "history-readings");
    }
    labels
        .iter()
        .map(|label| {
            let text = label.text();
            assert!(label.is_selectable() && !text.is_empty(), "{text}");
            assert!(links || !text.contains(['|', '\n', '\t', '\r']));
            text.replace('\n', "|")
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn inspect(window: &libadwaita::Window) {
    let list = named::<ListBox>(window, "history-list");
    let links = named::<ToggleButton>(window, "history-filter-links").is_active();
    let header = || optional_named::<Label>(window, "history-common").map(|label| label.text());
    let common = header();
    let mut count = 0;
    for index in 0.. {
        let Some(row) = list.row_at_index(index) else {
            break;
        };
        list.select_row(Some(&row));
        assert!(row.is_selected() && row.is_mapped());
        count += 1;
        // A shared identity must stay visible and unchanged across selections.
        // Mixed openings must identify every row independently.
        assert_eq!(header(), common);
        let cell = |name| named::<Label>(&row, name).text().replace('\n', "|");
        let (opening, app) = if let Some(title) = &common {
            for name in ["history-opening", "history-app"] {
                assert!(optional_named::<Label>(&row, name).is_none(), "{name}");
            }
            let (app, opening) = title.rsplit_once(" · ").expect("invalid journal header");
            (opening.to_owned(), app.to_owned())
        } else {
            (cell("history-opening"), cell("history-app"))
        };
        let cells = [cell("history-time"), opening, app, cell("history-summary")];
        assert_eq!(
            named::<Label>(window, "history-event-time").text(),
            cells[0]
        );
        // Selection can rebuild the inspector. Open the actual disclosure
        // for this row and read the selectable text inside it.
        let inspector = named::<gtk4::Box>(window, "history-inspector");
        let technical = named::<Expander>(&inspector, "history-technical");
        let comparison = mapped::<Label>(&inspector)
            .into_iter()
            .filter(|label| !label.is_ancestor(&technical))
            .map(|label| label.text().replace('\n', "|"))
            .collect::<Vec<_>>();
        emit(format!(
            "row\t{}\t{}\t{}",
            cells.join("\t"),
            comparison.join("|"),
            technical_readings(&technical, links)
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
    let identity = if common.is_some() { "common" } else { "rows" };
    emit(format!("inspected\t{identity}"));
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
            "cards" => cards(window),
            "compare" => {
                let button = named::<ToggleButton>(window, "compare-now");
                assert!(!button.is_active());
                button.emit_clicked();
                emit("switched".into());
            }
            "grow-comparison" => grow_comparison(window),
            "sort-gain" => {
                headings(window, "id", " ↑");
                named::<Button>(window, "sort-gain").emit_clicked();
                emit("switched".into());
            }
            "reverse-gain" => sort_gain(window, false),
            "sort-id" => sort_gain(window, true),
            "read-comparison" => compare(window),
            "wide" => {
                // Keep both journal panes visible on the private 1280×900 display.
                window.set_default_size(1160, 800);
                emit("resized".into());
            }
            "history" => {
                named::<Button>(window, "app-journal").emit_clicked();
                emit("opened".into());
            }
            "empty-filters" => {
                let labels = ["map", "tracking", "links"].map(|field| {
                    let filter = named::<ToggleButton>(window, &format!("history-filter-{field}"));
                    assert!(!filter.is_sensitive() && !filter.is_active(), "{field}");
                    filter.label().unwrap().to_string()
                });
                emit(format!("empty\t{}", labels.join("\t")));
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
