use super::{label, mapped, named, optional};
use gtk::{Button, Expander, Label, ToggleButton, Window, prelude::*};

fn folded(inspector: &gtk::Box, technical: &Expander, links: bool) -> String {
    assert_eq!(technical.label().as_deref(), Some("Reception details"));
    technical.set_expanded(false);
    assert!(!technical.child().unwrap().is_mapped());
    let title = if links {
        "history-link-title"
    } else {
        "history-setting-title"
    };
    named::<Label>(inspector, title);
    let mut values = Vec::new();
    for w in mapped::<Label>(inspector) {
        if w.is_ancestor(technical) {
            continue;
        }
        if w.widget_name() == "history-link-before" {
            // Widget traversal alone cannot detect reversed grid attachments.
            let grid = w.parent().unwrap().downcast::<gtk::Grid>().unwrap();
            let after = named::<Label>(&grid, "history-link-after");
            let (x, y, ..) = grid.query_child(&w);
            let (u, v, ..) = grid.query_child(&after);
            assert!((y == v && x < u) || (x == u && y < v));
        }
        values.push(w.text().replace('\n', "|"));
    }
    values.join("|")
}

fn expanded(technical: &Expander, links: bool) -> String {
    technical.set_expanded(true);
    if links {
        named::<Label>(technical, "history-link-receipt");
    }
    // Include unnamed duplicates in the evidence, not just expected fields.
    let mut values = Vec::new();
    for w in mapped::<Label>(&technical.child().unwrap()) {
        let text = w.text();
        assert!(w.is_selectable() && !text.is_empty() && !text.contains(['|', '\n', '\t', '\r']));
        values.push(text.to_string());
    }
    values.join("|")
}

fn inspect(window: &Window) {
    let rows = named::<gtk::ListBox>(window, "history-list");
    let links = named::<ToggleButton>(window, "history-filter-links").is_active();
    let header = || optional::<Label>(window, "history-common").map(|w| w.text());
    let common = header();
    let mut count = 0;
    while let Some(row) = rows.row_at_index(count) {
        rows.select_row(Some(&row));
        assert!(row.is_selected() && row.is_mapped());
        assert_eq!(header(), common);
        count += 1;
        let cell = |key: &str| label(&row, &format!("history-{key}")).replace('\n', "|");
        let (app, opening) = if let Some(title) = &common {
            for name in ["history-opening", "history-app"] {
                assert!(optional::<Label>(&row, name).is_none());
            }
            let (app, opening) = title.rsplit_once(" · ").unwrap();
            (app.to_owned(), opening.to_owned())
        } else {
            (cell("app"), cell("opening"))
        };
        let time = cell("time");
        assert_eq!(label(window, "history-event-time"), time);
        let inspector = named::<gtk::Box>(window, "history-inspector");
        let technical = named::<Expander>(&inspector, "history-technical");
        let comparison = folded(&inspector, &technical, links);
        let details = expanded(&technical, links);
        println!(
            "P1\trow\t{time}\t{opening}\t{app}\t{}\t{comparison}\t{details}",
            cell("summary")
        );
    }
    let mut active = mapped::<ToggleButton>(window)
        .into_iter()
        .filter(|w| w.widget_name().starts_with("history-filter-") && w.is_active());
    let caption = active.next().unwrap().label().unwrap();
    assert!(active.next().is_none());
    assert_eq!(
        caption.split_whitespace().next_back().unwrap(),
        count.to_string()
    );
    println!(
        "P1\tinspected\t{}",
        if common.is_some() { "common" } else { "rows" }
    );
}

pub(super) fn command(window: &Window, name: &str) {
    match name {
        "history" => {
            named::<Button>(window, "app-journal").emit_clicked();
            println!("P1\topened");
        }
        "inspect" => inspect(window),
        "empty-filters" => {
            let labels = ["map", "tracking", "links"].map(|field| {
                let button = named::<ToggleButton>(window, &format!("history-filter-{field}"));
                assert!(!button.is_sensitive() && !button.is_active());
                button.label().unwrap().to_string()
            });
            println!("P1\tempty\t{}", labels.join("\t"));
        }
        "home" => {
            mapped::<Button>(window)
                .into_iter()
                .find(|w| w.tooltip_text().as_deref() == Some("Back to Home"))
                .unwrap()
                .emit_clicked();
            println!("P1\thome");
        }
        _ => {
            let button = named::<ToggleButton>(window, &format!("history-{name}"));
            assert!(button.is_sensitive());
            if !button.is_active() {
                button.emit_clicked();
            }
            assert!(button.is_active());
            println!("P1\tfiltered");
        }
    }
}
