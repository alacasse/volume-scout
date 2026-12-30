use super::{label, mapped, named};
use gtk::{Button, Image, Label, ToggleButton, Window, prelude::*};

const COLUMNS: [&str; 9] = [
    "id",
    "gain",
    "ceiling",
    "mute",
    "left",
    "right",
    "levels",
    "positions",
    "destination",
];

fn rows(window: &Window) -> Vec<gtk::Box> {
    let rows: Vec<_> = mapped::<gtk::Box>(window)
        .into_iter()
        .filter(|w| w.widget_name().starts_with("playback-"))
        .collect();
    assert!(!rows.is_empty());
    rows
}

fn number(row: &gtk::Box, compare: bool) -> String {
    let (visible, hidden) = if compare {
        ("compare-id", "stream-")
    } else {
        ("stream-id", "compare-")
    };
    assert!(
        !mapped::<Label>(row)
            .iter()
            .any(|w| w.widget_name().starts_with(hidden))
    );
    let id = label(row, visible);
    let n: u64 = id.strip_prefix('#').unwrap().parse().unwrap();
    assert_eq!(row.widget_name(), format!("playback-{n}"));
    id
}

fn state(row: &gtk::Box) -> String {
    let image = named::<Image>(row, "stream-mute");
    let mute = label(row, "stream-state");
    assert_eq!(image.tooltip_text().as_deref(), Some(mute.as_str()));
    let icon = match mute.as_str() {
        "Muted" => "audio-volume-muted-symbolic",
        "Unmuted" => "audio-volume-high-symbolic",
        _ => panic!("unexpected mute state: {mute}"),
    };
    assert_eq!(image.icon_name().as_deref(), Some(icon));
    mute
}

fn cards(window: &Window) {
    for row in rows(window) {
        let id = number(&row, false);
        let gain = named::<Label>(&row, "stream-gain");
        let ceiling = named::<Label>(&row, "stream-ceiling");
        let dest = named::<Label>(&row, "stream-destination");
        assert_eq!(
            gain.tooltip_text().unwrap(),
            format!("Gain · {}", gain.text())
        );
        assert_eq!(
            ceiling.tooltip_text().unwrap(),
            format!("Playback {id} · Mixing ceiling {}", ceiling.text())
        );
        assert_eq!(dest.tooltip_text().unwrap(), dest.text());
        println!(
            "P1\tcard\t{id}\t{}\t{}\t{}\t{}",
            gain.text(),
            ceiling.text(),
            state(&row),
            dest.text()
        );
    }
    println!("P1\tcards");
}

fn headings(window: &Window, active: &str, arrow: &str) {
    let header = named::<gtk::Box>(window, "compare-headings");
    let buttons = mapped::<Button>(&header);
    assert_eq!(buttons.len(), COLUMNS.len());
    let titles = [
        "Playback",
        "Gain",
        "Ceiling",
        "Mute",
        "Left",
        "Right",
        "Levels",
        "Positions",
        "Destination",
    ];
    for ((button, field), short) in buttons.iter().zip(COLUMNS).zip(titles) {
        let title = match field {
            "levels" => "Received levels",
            "destination" => "Destinations",
            _ => short,
        };
        assert_eq!(button.widget_name(), format!("sort-{field}"));
        assert_eq!(button.tooltip_text().as_deref(), Some(title));
        let caption = button.child().unwrap().downcast::<Label>().unwrap();
        assert!(caption.is_mapped() && button.is_sensitive());
        assert_eq!(
            caption.text(),
            format!("{short}{}", if active == field { arrow } else { "" })
        );
    }
}

fn widths(window: &Window) -> Vec<i32> {
    let bounds = |widget: &gtk::Widget| {
        let rect = widget.compute_bounds(window).unwrap();
        assert!(rect.width() > 0.0);
        (rect.x(), rect.width())
    };
    let header = named::<gtk::Box>(window, "compare-headings");
    let rows = rows(window);
    let mut widths = Vec::new();
    for field in &COLUMNS[1..] {
        let button = named::<Button>(&header, &format!("sort-{field}"));
        for row in &rows {
            let cell = named::<Label>(row, &format!("compare-{field}"));
            assert_eq!(bounds(cell.as_ref()), bounds(button.as_ref()), "{field}");
            if matches!(*field, "left" | "right") {
                assert_eq!(cell.layout().line_count(), 1);
            }
        }
        if matches!(*field, "levels" | "positions" | "destination") {
            widths.push(button.width());
        }
    }
    widths
}

fn grow(window: &Window) {
    headings(window, "id", " ↑");
    let before = widths(window);
    let width = window.width();
    window.set_default_size(1240, 800);
    window.add_tick_callback(move |window, _| {
        // Wait for both the X11 configure event and the idle layout pass.
        if window.width() <= width || named::<Button>(window, "sort-levels").width() <= before[0] {
            return glib::ControlFlow::Continue;
        }
        let after = widths(window);
        assert!(
            after.iter().zip(&before).all(|(new, old)| new > old),
            "{before:?} → {after:?}"
        );
        let values = before
            .iter()
            .chain(&after)
            .map(i32::to_string)
            .collect::<Vec<_>>();
        println!("P1\tresized\t{}", values.join("\t"));
        glib::ControlFlow::Break
    });
}

fn drawer(row: &gtk::Box, compact: bool, gain: &str, ceiling: &str, mute: &str) -> [String; 2] {
    let button = named::<ToggleButton>(row, "stream-details");
    assert!(button.is_sensitive() && !button.is_active());
    let captions: Vec<_> = mapped::<Label>(&button).iter().map(Label::text).collect();
    if compact {
        assert!(captions.is_empty());
    } else {
        assert_eq!(captions, ["Details"]);
    }
    let arrow = mapped::<Image>(&button).pop().unwrap();
    assert_eq!(arrow.icon_name().as_deref(), Some("pan-down-symbolic"));
    button.emit_clicked();
    assert_eq!(arrow.icon_name().as_deref(), Some("pan-up-symbolic"));
    let values: Vec<_> = mapped::<Label>(row)
        .iter()
        .map(|w| w.text().to_string())
        .collect();
    let mut levels = values.iter().filter(|v| v.starts_with("Ch. "));
    let sides = [1, 2].map(|n| {
        levels
            .next()
            .unwrap()
            .strip_prefix(&format!("Ch. {n} · "))
            .unwrap()
            .to_owned()
    });
    assert!(levels.next().is_none());
    assert!(values.contains(&format!(
        "Left {} · Right {}\nPositions · 3 · 4",
        sides[0], sides[1]
    )));
    assert!(values.contains(&format!("Gain {gain}  ·  Ceiling {ceiling}  ·  {mute}")));
    button.emit_clicked();
    assert!(!button.is_active());
    sides
}

fn compare(window: &Window) {
    assert!(named::<ToggleButton>(window, "compare-now").is_active());
    headings(window, "id", " ↑");
    let mut previous = None;
    for row in rows(window) {
        let id = number(&row, true);
        let current: u64 = id[1..].parse().unwrap();
        assert!(previous.is_none_or(|n| n < current));
        previous = Some(current);
        let labels: Vec<_> = mapped::<Label>(&row)
            .into_iter()
            .filter(|w| w.widget_name().starts_with("compare-"))
            .collect();
        assert_eq!(labels.len(), COLUMNS.len() + 1);
        for (w, field) in labels.iter().zip(COLUMNS.into_iter().chain(["links"])) {
            assert_eq!(w.widget_name(), format!("compare-{field}"));
            if !matches!(field, "id" | "links") {
                assert_eq!(w.tooltip_text().unwrap(), w.text());
            }
        }
        let cells: Vec<String> = labels.iter().map(|w| w.text().into()).collect();
        let mute = match cells[3].as_str() {
            "On" => "Muted",
            "Off" => "Unmuted",
            value => panic!("unexpected comparison mute: {value}"),
        };
        assert_eq!(drawer(&row, true, &cells[1], &cells[2], mute), cells[4..6]);
        let journal = named::<Button>(&row, "compare-journal");
        assert_eq!(
            journal.tooltip_text().unwrap(),
            format!("Journal for playback {id}")
        );
        println!("P1\tcomparison\t{}", cells.join("\t"));
    }
    named::<ToggleButton>(window, "show-streams").emit_clicked();
    println!("P1\tswitched");
}

fn controls(window: &Window) {
    assert!(named::<ToggleButton>(window, "show-streams").is_active());
    let legend = mapped::<Label>(window)
        .iter()
        .find(|w| w.text() == "Playback")
        .unwrap()
        .parent()
        .unwrap();
    let captions: Vec<_> = mapped::<Label>(&legend)
        .iter()
        .map(Label::text)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(
        captions,
        ["Playback", "1×", "Gain", "Ceiling", "Mute", "Destination"]
    );
    for row in rows(window) {
        let id = number(&row, false);
        let line = named::<Label>(&row, "stream-id").parent().unwrap();
        let order: Vec<_> = mapped::<gtk::Widget>(&line)
            .iter()
            .filter(|w| w.parent().as_ref() == Some(&line))
            .filter_map(|w| w.widget_name().strip_prefix("stream-").map(str::to_owned))
            .collect();
        assert_eq!(
            order,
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
        let [a, b] = drawer(
            &row,
            false,
            &label(&row, "stream-gain"),
            &label(&row, "stream-ceiling"),
            &mute,
        );
        println!("P1\tcontrol\t{id}\t{mute}\t{a}\t{b}");
    }
    println!("P1\tcontrols");
}

fn sources(window: &Window) {
    let button = mapped::<ToggleButton>(window)
        .into_iter()
        .find(|b| mapped::<Label>(b).iter().any(|w| w.text() == "Sources"))
        .unwrap();
    button.emit_clicked();
    let expander = mapped::<gtk::Expander>(window)
        .into_iter()
        .find(|w| w.label().as_deref() == Some("Identities and sources"))
        .unwrap();
    expander.set_expanded(true);
    let report = expander.child().unwrap().downcast::<Label>().unwrap();
    assert!(report.is_mapped() && report.is_selectable());
    println!("P1\tsources\t{}", report.text().replace('\n', "|"));
    expander.set_expanded(false);
    button.emit_clicked();
}

pub(super) fn command(window: &Window, name: &str) {
    match name {
        "cards" => cards(window),
        "controls" => controls(window),
        "sources" => sources(window),
        "read-comparison" => compare(window),
        "grow-comparison" => grow(window),
        "compare" => {
            let button = named::<ToggleButton>(window, "compare-now");
            assert!(!button.is_active());
            button.emit_clicked();
            println!("P1\tswitched");
        }
        "sort-gain" => {
            headings(window, "id", " ↑");
            named::<Button>(window, "sort-gain").emit_clicked();
            println!("P1\tswitched");
        }
        "reverse-gain" | "sort-id" => {
            let (arrow, button, direction) = if name == "sort-id" {
                (" ↓", "sort-id", "descending")
            } else {
                (" ↑", "sort-gain", "ascending")
            };
            headings(window, "gain", arrow);
            let order: Vec<_> = rows(window).iter().map(|row| number(row, true)).collect();
            named::<Button>(window, button).emit_clicked();
            println!("P1\t{direction}\t{}", order.join("\t"));
        }
        "wide" => {
            window.set_default_size(1160, 800);
            println!("P1\tresized");
        }
        _ => panic!("unknown bench command {name}"),
    }
}
