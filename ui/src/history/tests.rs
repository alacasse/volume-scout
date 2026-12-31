//! Synthetic wire input. GTK cases run in separate processes on private Xvfb.
use super::{
    History, View,
    model::{self, Key, Page, Row},
};
use crate::{Journal, Ui, common, i18n::Lang, wire::*};
use adw::prelude::*;
use std::{rc::Rc, time::Duration};

fn lang(id: &str) -> Lang {
    Lang::new(id).unwrap()
}
fn key(received: u64, opening: u64) -> Key {
    Key::Live(ReceptionId(received), OpeningId(opening))
}
fn event(received: u64, opening: u64, fields: &[usize]) -> Event {
    let mut filters = [false; 7];
    for &field in fields {
        filters[field - 1] = true;
    }
    Event {
        received: ReceptionId(received),
        opening: OpeningId(opening),
        app: Some(AppId(1)),
        label: "Zen".into(),
        at: None,
        gain: None,
        ceiling: None,
        settings: Settings {
            mute: filters[3],
            channels: filters[4],
            map: filters[5],
            tracking: filters[6],
        },
        path: None,
        marker: None,
        resumed: None,
        interrupted_at: None,
        resumed_at: None,
        comparison: None,
        record: Record {
            time: "12:30:01".into(),
            title: "Zen".into(),
            playback: format!("Playback #{opening}"),
            filters,
            change: "Change".into(),
            details: "Details".into(),
            search: format!("zen #{opening} reception {received}"),
            links: None,
            imported: None,
            order_by_rank: None,
            comparison: None,
        },
    }
}
fn imported() -> HistoryEntry {
    let mut record = event(0, 0, &[]).record;
    record.time.clear();
    record.title = "Browser #11".into();
    record.change = "0×".into();
    record.playback.clear();
    let key = "application.name:Browser".to_string();
    record.search = format!("browser #11 {}", key.to_lowercase());
    record.imported = Some(Imported {
        key: key.clone(),
        gain: "0×".into(),
        mute: "Mute unknown".into(),
    });
    HistoryEntry {
        index: 0,
        title: record.title.clone(),
        key,
        gain: Some(0.),
        mute: None,
        record,
    }
}
fn find(rows: &[Rc<Row>], query: &str) -> usize {
    Page {
        query: query.into(),
        ..Page::default()
    }
    .matching(rows, false)
    .shown
    .len()
}

#[test]
fn exact_opening_and_import() {
    let overflow = format!("#{}", "9".repeat(5000));
    let mut other = event(42, 11, &[1]);
    other.record.search.push_str(&format!(" #4 {overflow}"));
    let rows = model::reconcile(lang("fr"), &[], &[event(42, 1, &[1]), other]);
    for app in [None, Some(AppId(1))] {
        let mut p = Page {
            app,
            category: 1,
            ..Page::default()
        };
        for query in ["#1", " #01 "] {
            p.query = query.into();
            let result = p.matching(&rows, false);
            assert_eq!(result.total, 2);
            assert_eq!(result.counts, [1, 1, 0, 0, 0, 0, 0, 0]);
            assert_eq!(result.shown[0].key, key(42, 1));
        }
        for query in ["#4", "#42", &overflow] {
            p.query = query.into();
            assert_eq!(p.matching(&rows, false).counts, [0; 8]);
        }
    }
    for query in ["4", "ZEN", "Reception 42", "#"] {
        assert_eq!(find(&rows, query), 2);
    }
    let archive = [Row::imported(&imported())];
    assert_eq!(find(&archive, "#1"), 1);
    assert_eq!(find(&archive, "application.name:browser"), 1);
}

#[test]
fn journal_identity() {
    let mut homonym = event(2, 11, &[1]);
    homonym.app = Some(AppId(2));
    let mut renamed = event(1, 11, &[1]);
    renamed.record.title = "Other".into();
    let rows = model::reconcile(lang("en"), &[], &[event(3, 11, &[1]), homonym, renamed]);
    let mut p = Page {
        query: "#11".into(),
        ..Page::default()
    };
    assert!(p.matching(&rows[..2], false).common.is_none());
    p.app = Some(AppId(1));
    let result = p.matching(&rows, false);
    assert_eq!(result.total, 2);
    assert!(result.common.is_none());
    assert_eq!(
        p.matching(&rows[..1], false).common.as_deref(),
        Some("Zen · Playback #11")
    );
    p.app = None;
    p.query = "Zen".into();
    assert!(p.matching(&rows[..1], false).common.is_none());
}

#[test]
fn mixed_counts_and_selection() {
    let rows = model::reconcile(
        lang("en"),
        &[],
        &[event(52, 11, &[1, 2, 4, 5]), event(51, 11, &[7])],
    );
    for category in [1, 2, 4, 5] {
        let page = Page {
            query: "#11".into(),
            category,
            ..Page::default()
        };
        let result = page.matching(&rows, false);
        assert_eq!(result.counts, [2, 1, 1, 0, 1, 1, 0, 1]);
        assert_eq!(result.shown.len(), 1);
        assert!(Rc::ptr_eq(&result.shown[0], &rows[0]));
    }
}

#[test]
fn corrections_by_opening() {
    let tr = lang("en");
    let other = event(52, 1, &[1]);
    let old = model::reconcile(tr, &[], &[event(52, 11, &[1, 2]), other.clone()]);
    let fresh = model::reconcile(tr, &old, &[event(52, 11, &[2]), other]);
    assert!(Rc::ptr_eq(&old[1], &fresh[1]));
    assert!(!Rc::ptr_eq(&old[0], &fresh[0]));
    let mut p = Page {
        selected: Some(key(52, 11)),
        category: 1,
        ..Page::default()
    };
    assert_eq!(p.matching(&fresh, false).selected, None);
    assert_eq!(p.matching(&fresh, true).selected, Some(0));
    assert_eq!(p.matching(&fresh[1..], true).selected, None);
    p.category = 0;
    p.oldest_first = true;
    assert_eq!(p.matching(&fresh, false).selected, Some(1));
}

fn pair(name: &str, from: &str, to: &str, setting: Setting) -> Pair {
    Pair {
        name: name.into(),
        from: from.into(),
        to: to.into(),
        setting,
    }
}
fn field(id: Field, name: &str, value: &str, mute: Option<bool>) -> FieldValue {
    FieldValue {
        id,
        name: name.into(),
        value: value.into(),
        mute,
        unknown: "Unknown".into(),
    }
}
fn evidence() -> Evidence {
    let rows = vec![
        ("Left".into(), "0×".into(), "1×".into()),
        ("Right".into(), "1×".into(), "0×".into()),
    ];
    Evidence {
        main: vec!["Gain and ceiling at 0×".into(), "Mute turned on".into()],
        notes: vec![Note::Channels {
            channels: rows.clone(),
        }],
        mute_text: Some("Muted".into()),
        title: "4 settings changed together".into(),
        missing_fields: vec![],
        identical_fields: vec![field(Field::Map, "Positions", "Left · Right", None)],
        baseline_fields: vec![],
        missing: vec![],
        identical: vec![],
        receipt: Receipt {
            previous: ReceptionId(290),
            event: ReceptionId(291),
            connection: 1,
            date: "January 1, 2026".into(),
            supplemental: vec![Supplement {
                name: "Position codes in received order".into(),
                previous: "FL · FR".into(),
                event: None,
            }],
            gap: false,
        },
        pairs: vec![
            pair("Gain", "1×", "0×", Setting::Gain(1., 0.)),
            pair("Ceiling", "10×", "0×", Setting::Ceiling(())),
            pair("Mute", "Off", "On", Setting::Mute(false, true)),
        ],
        channels: Some(Channels {
            title: "Levels by side".into(),
            rows,
            levels: vec![Some([0., 1.]), Some([1., 0.])],
            trends: vec![Some(Trend::Up), Some(Trend::Down)],
            order: None,
            by_side: true,
        }),
        positions: None,
        baseline: vec![],
        tracking: vec![],
        explanation: String::new(),
    }
}
fn zen() -> Event {
    let mut e = event(291, 11, &[1, 2, 4, 5]);
    e.record.comparison = Some(evidence());
    e
}
fn reversal() -> Order {
    Order {
        before: [(0, 1.), (1, 0.5)],
        after: [(1, 0.5), (0, 1.)],
        same_sides: true,
    }
}

#[test]
fn captions_and_aliases() {
    let tr = lang("fr");
    let mut rows = (1..=4)
        .map(|i| (format!("Rang {i}"), "1×".into(), "1×".into()))
        .collect::<Vec<_>>();
    rows[3].2 = "0,5×".into();
    assert_eq!(model::channel_summary(tr, &rows), "Rang 4 1× → 0,5× · …");
    assert_eq!(
        model::channel_summary(tr, &rows[..3]),
        "Rang 1 1× · Rang 2 1× · …"
    );
    rows[0].1 = "—".into();
    rows[2].2 = "—".into();
    assert_eq!(
        model::channel_summary(tr, &rows),
        "Rang 1 1× · Rang 3 1× (avant) · …"
    );
    let mut sample = zen();
    let live = model::reconcile(tr, &[], &[sample.clone()]);
    assert_eq!(
        live[0].caption,
        "Gain and ceiling at 0× · Mute turned on\nLeft 0× → 1× · Right 1× → 0×"
    );
    for term in ["0× · Muted", "Mute turned on", "Right 1× → 0×"] {
        assert_eq!(find(&live, term), 1);
    }
    let item = sample.record.comparison.as_mut().unwrap();
    item.pairs.clear();
    item.channels.as_mut().unwrap().order = Some(reversal());
    let reordered = model::reconcile(tr, &[], &[sample.clone()]);
    assert_eq!(find(&reordered, "Levels by side\nLeft 1× · Right 0×"), 1);
    sample.record.filters[6] = true;
    sample
        .record
        .comparison
        .as_mut()
        .unwrap()
        .notes
        .push(Note::Fact("Tracking interrupted".into()));
    let tracked = model::reconcile(tr, &[], &[sample]);
    assert_eq!(find(&tracked, "Levels by side\nLeft 1× · Right 0×"), 0);
    assert!(tracked[0].caption.contains("Tracking interrupted"));
}

fn side(code: &str, output: usize, input: usize, state: LinkState) -> LinkSide {
    let port = |number, node| LinkPort {
        id: [1, number as u64, 1],
        node: [1, node, 1],
        number,
        channel: Some(code.into()),
        label: format!("{code} [{number}]"),
    };
    LinkSide {
        output: port(output, 10),
        input: port(input, 40),
        state,
        state_text: format!("{state:?}"),
    }
}
fn occurrence(
    kind: OccurrenceKind,
    before: Option<LinkSide>,
    after: Option<LinkSide>,
) -> Occurrence {
    Occurrence {
        kind,
        before,
        after,
        summary: String::new(),
    }
}
fn stereo() -> Event {
    let mut e = event(111, 5, &[3]);
    let fl = side("FL", 1, 2, LinkState::Unknown);
    let fr = side("FR", 3, 4, LinkState::Unknown);
    let name = Some("USB Audio Speakers".to_string());
    e.record.links = Some(Links {
        kind: LinkKind::Change,
        event: e.received,
        date: "January 1, 2026".into(),
        interrupted_at: None,
        resumed_at: None,
        before_count: Some(1),
        after_count: Some(2),
        destinations: vec![LinkDestination {
            id: [1, 40, 1],
            before: name.clone(),
            after: name,
            occurrences: vec![
                occurrence(OccurrenceKind::Added, None, Some(fr)),
                occurrence(OccurrenceKind::Kept, Some(fl.clone()), Some(fl)),
            ],
        }],
    });
    e
}

#[test]
fn link_search_and_occurrences() {
    let tr = lang("fr");
    let mut e = stereo();
    let mut links = e.record.links.take().unwrap();
    links.event = ReceptionId(318);
    links.after_count = Some(0);
    let mut old = side("FR", 1, 2, LinkState::Paused);
    old.state_text = "En pause".into();
    links.destinations[0].occurrences = vec![occurrence(OccurrenceKind::Removed, Some(old), None)];
    e.record.links = Some(links.clone());
    let rows = model::reconcile(tr, &[], &[e.clone()]);
    for term in [
        "Nº 318",
        "Présente · En pause",
        "Droite (FR)",
        "Liaisons · 1 → 0",
        "Aucune liaison visible",
        "dernière liaison visible",
        "Retirée · FR [1] → FR [2]",
    ] {
        assert_eq!(find(&rows, term), 1, "{term}");
    }
    assert_eq!(find(&rows, "317"), 0);
    let mut new = links.destinations[0].clone();
    new.id = [1, 44, 1];
    let mut swapped = side("FL", 3, 4, LinkState::Active);
    swapped.input.channel = Some("FR".into());
    swapped.input.label = "FR [4]".into();
    new.occurrences = vec![occurrence(OccurrenceKind::Added, None, Some(swapped))];
    links.destinations.push(new);
    links.after_count = Some(1);
    e.record.links = Some(links.clone());
    let rows = model::reconcile(tr, &[], &[e.clone()]);
    let view = rows[0].links.as_ref().unwrap();
    assert_eq!(view.title, "La liaison change de destination");
    assert_ne!(view.groups[0].name, view.groups[1].name);
    assert_eq!(view.groups[1].paths[0].channel, "FL → FR");
    let added = &mut links.destinations[1].occurrences;
    let port = &mut added[0].after.as_mut().unwrap().input;
    port.channel = None;
    port.label = "Port [4]".into();
    added.push(occurrence(
        OccurrenceKind::Added,
        None,
        Some(side("FR", 5, 6, LinkState::Active)),
    ));
    links.after_count = Some(2);
    e.record.links = Some(links);
    let rows = model::reconcile(tr, &[], &[e]);
    let view = rows[0].links.as_ref().unwrap();
    assert_eq!(view.title, "2 liaisons ajoutées · 1 liaison retirée");
    assert_eq!(view.groups[1].paths[0].channel, "FL → Port [4]");
}

fn wait(ms: u64) {
    let main = glib::MainLoop::new(None, false);
    let done = main.clone();
    glib::timeout_add_local_once(Duration::from_millis(ms), move || done.quit());
    main.run();
}
fn display(id: &str) -> (adw::Window, adw::ToolbarView, History) {
    adw::init().unwrap();
    let ui = Ui::for_test(lang(id), |_| panic!("unexpected action"));
    let root = ui.test_root();
    common::panel_style(&root);
    let history = History::new(ui);
    root.set_content(Some(&history.root()));
    let window = adw::Window::builder()
        .content(&root)
        .default_width(1190)
        .default_height(620)
        .build();
    window.present();
    wait(180);
    (window, root, history)
}
fn widgets(root: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut all = vec![root.as_ref().clone()];
    let mut next = root.first_child();
    while let Some(child) = next {
        next = child.next_sibling();
        all.extend(widgets(&child));
    }
    all
}
fn labels(root: &impl IsA<gtk::Widget>) -> Vec<gtk::Label> {
    widgets(root)
        .into_iter()
        .filter_map(|w| w.downcast().ok())
        .collect()
}
fn texts(root: &impl IsA<gtk::Widget>) -> Vec<String> {
    labels(root).iter().map(|l| l.text().into()).collect()
}
fn named(root: &impl IsA<gtk::Widget>, name: &str) -> Vec<String> {
    labels(root)
        .iter()
        .filter(|l| l.widget_name() == name)
        .map(|l| l.text().into())
        .collect()
}
fn selected(h: &View) -> Option<Key> {
    let row = h.table.list.selected_row()?;
    let key = h.shown.borrow()[row.index() as usize].key;
    assert_eq!(h.page(|p| p.selected), Some(key));
    Some(key)
}
fn show(h: &View, events: &[Event]) {
    h.update(&[imported()], false, events);
}

#[test]
#[ignore = "requires a private GTK display"]
fn navigation_and_expiry() {
    let (window, _root, history) = display("en");
    let h = &history.0;
    let mut events = vec![event(51, 1, &[1]), event(50, 1, &[1]), event(49, 11, &[1])];
    events.extend((1..=25).rev().map(|id| event(id, 1, &[1])));
    let mut archive = vec![imported(); 26];
    for (i, entry) in archive.iter_mut().enumerate() {
        entry.index = i;
    }
    h.update(&archive, false, &events);
    h.controls.search.set_text("#1");
    h.table.order.emit_clicked();
    wait(150);
    let scroll = h.table.scroll.window.vadjustment();
    scroll.set_value(147.);
    assert_eq!(scroll.value(), 147.);
    h.controls.import.set_active(true);
    h.controls.search.set_text("Browser");
    wait(150);
    scroll.set_value(82.);
    assert_eq!(scroll.value(), 82.);
    assert_eq!(selected(h), Some(Key::Imported(0)));
    assert!(!h.table.order.is_visible());
    assert!(texts(&h.detail.inspector.body).contains(&"0×".into()));
    assert!(!h.detail.inspector.technical.is_visible());
    history.navigate(Some(Journal {
        app_id: AppId(1),
        name: "Zen".into(),
        opening: Some(OpeningId(11)),
    }));
    events.insert(0, zen());
    show(h, &events);
    assert_eq!(selected(h), Some(key(291, 11)));
    assert_eq!(h.controls.search.text(), "#11");
    assert!(!h.controls.source.is_visible());
    wait(120);
    history.navigate(None);
    wait(150);
    assert_eq!(scroll.value(), 82.);
    assert_eq!(h.controls.search.text(), "Browser");
    assert_eq!(selected(h), Some(Key::Imported(0)));
    h.controls
        .source
        .first_child()
        .and_downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    wait(150);
    assert_eq!(scroll.value(), 147.);
    assert_eq!(h.controls.search.text(), "#1");
    assert_eq!(selected(h), Some(key(51, 1)));
    assert!(h.page(|p| p.oldest_first));
    h.controls.search.set_text("#011");
    h.controls.buttons[2].set_active(true);
    assert_eq!(selected(h), Some(key(291, 11)));
    let display = &h.detail.inspector;
    display.technical.set_expanded(true);
    for category in [2, 4, 5, 1] {
        h.controls.buttons[category].set_active(true);
        assert_eq!(selected(h), Some(key(291, 11)));
        let body = texts(&display.body);
        for s in [
            "Gain",
            "Ceiling",
            "Mute",
            "Left",
            "Right",
            "↗ Up",
            "↘ Down",
            "Left · Right",
        ] {
            assert!(body.iter().any(|t| t == s), "{s}");
        }
        assert!(!texts(&display.technical.child().unwrap()).contains(&"Gain".into()));
    }
    h.controls.buttons[0].set_active(true);
    let mut expired = zen();
    expired.record.filters[0] = false;
    let item = expired.record.comparison.as_mut().unwrap();
    item.main[0] = "Ceiling at 0×".into();
    item.pairs.remove(0);
    item.receipt.supplemental.push(Supplement {
        name: "Gain".into(),
        previous: "1×".into(),
        event: Some("0×".into()),
    });
    show(h, &[expired.clone()]);
    assert_eq!(selected(h), Some(key(291, 11)));
    assert!(!texts(&display.body).contains(&"Gain".into()));
    assert!(texts(&display.technical.child().unwrap()).contains(&"Gain".into()));
    assert_eq!(h.controls.buttons[1].label().as_deref(), Some("Gain  0"));
    assert!(!h.controls.buttons[1].is_sensitive());
    assert_eq!(find(&h.shown.borrow(), "gain"), 0);
    show(h, &[zen()]);
    h.controls.buttons[1].set_active(true);
    show(h, &[expired]);
    assert!(h.shown.borrow().is_empty());
    assert!(!h.detail.pane.is_visible());
    assert!(display.technical.child().is_none());
    h.controls.buttons[2].set_active(true);
    assert_eq!(selected(h), Some(key(291, 11)));
    window.destroy();
}

fn interruption() -> Event {
    let mut e = event(111, 1, &[3]);
    e.record.links = Some(Links {
        kind: LinkKind::Interrupted,
        event: e.received,
        date: "January 1, 2026".into(),
        interrupted_at: Some(e.received),
        resumed_at: None,
        before_count: None,
        after_count: None,
        destinations: vec![],
    });
    e
}

fn check_parallel(h: &View) {
    let active = side("FL", 1, 2, LinkState::Active);
    let paused = side("FL", 3, 4, LinkState::Paused);
    let mut sample = stereo();
    let mut links = sample.record.links.take().unwrap();
    for resumed in [true, false] {
        let expected = if resumed {
            links.kind = LinkKind::Resumed;
            links.before_count = None;
            links.destinations[0].occurrences = vec![
                occurrence(OccurrenceKind::Observed, None, Some(active.clone())),
                occurrence(OccurrenceKind::Observed, None, Some(paused.clone())),
            ];
            vec![
                "Observed · FL [1] → FL [2] · Active",
                "Observed · FL [3] → FL [4] · Paused",
            ]
        } else {
            links.kind = LinkKind::Change;
            links.before_count = Some(2);
            links.after_count = Some(3);
            links.destinations[0].occurrences = vec![
                occurrence(
                    OccurrenceKind::Added,
                    None,
                    Some(side("FR", 5, 6, LinkState::Active)),
                ),
                occurrence(
                    OccurrenceKind::Kept,
                    Some(active.clone()),
                    Some(active.clone()),
                ),
                occurrence(
                    OccurrenceKind::Kept,
                    Some(side("FL", 3, 4, LinkState::Active)),
                    Some(paused.clone()),
                ),
            ];
            vec![
                "Added · FR [5] → FR [6]",
                "Kept · FL [1] → FL [2] · Active",
                "Kept · FL [3] → FL [4] · Active → Paused",
            ]
        };
        sample.record.links = Some(links.clone());
        show(h, &[sample.clone(), interruption()]);
        if resumed {
            assert_eq!(
                named(&h.detail.inspector.body, "history-link-context"),
                ["Observed at resumption · 2"]
            );
        }
        assert_eq!(
            named(&h.detail.inspector.technical, "history-link-ports"),
            expected
        );
        assert!(
            labels(&h.detail.inspector.technical)
                .iter()
                .filter(|l| l.widget_name() == "history-link-ports")
                .all(|l| l.is_selectable())
        );
        assert_eq!(find(&h.shown.borrow(), expected.last().unwrap()), 1);
        assert_eq!(find(&h.shown.borrow(), "FL [1] → FL [2] · Paused"), 0);
    }
    links.after_count = Some(1);
    links.destinations[0].occurrences = vec![
        occurrence(OccurrenceKind::Removed, Some(active.clone()), None),
        occurrence(OccurrenceKind::Kept, Some(active.clone()), Some(active)),
    ];
    sample.record.links = Some(links);
    show(h, &[sample, interruption()]);
    assert_eq!(
        named(&h.detail.inspector.technical, "history-link-ports"),
        ["Removed · FL [1] → FL [2]", "Kept · FL [1] → FL [2]"]
    );
}

#[test]
#[ignore = "requires a private GTK display"]
fn links_and_reflow() {
    let (window, root, history) = display("en");
    let h = &history.0;
    let inspector = &h.detail.inspector;
    let exp = &inspector.technical;
    show(h, &[stereo(), interruption()]);
    h.controls.search.set_text("#5");
    h.controls.buttons[3].set_active(true);
    assert_eq!(
        named(&inspector.body, "history-link-after"),
        ["2", "Added · Unknown", "Kept · Unknown"]
    );
    assert_eq!(
        named(&inspector.body, "history-link-before"),
        ["1", "Absent"]
    );
    exp.set_expanded(true);
    wait(200);
    let details = exp.child().unwrap();
    assert_eq!(
        texts(&details),
        [
            "No. 111",
            "Event reading",
            "Event date",
            "January 1, 2026",
            "Playback ports → destination ports",
            "Added · FR [3] → FR [4]",
            "Kept · FL [1] → FL [2]",
            "Port numbers apply only to this comparison."
        ]
    );
    assert!(labels(&details).iter().all(|l| l.is_selectable()));
    let port = labels(&details)
        .into_iter()
        .find(|l| l.widget_name() == "history-link-ports")
        .unwrap();
    assert!(port.grab_focus());
    port.select_region(1, 6);
    for width in [620, 360, 1190] {
        window.set_default_size(width, 620);
        wait(260);
        assert!(port.has_focus(), "{width}");
        assert_eq!(port.selection_bounds(), Some((1, 6)));
        assert_eq!(selected(h), Some(key(111, 5)));
        assert!(
            labels(&inspector.body)
                .iter()
                .any(|l| l.is_mapped() && l.text() == "Before")
        );
    }
    let row = h.table.list.selected_row().unwrap();
    let mut newer = stereo();
    newer.received = ReceptionId(112);
    show(h, &[newer, stereo(), interruption()]);
    for (dark, contrast, terminal) in [
        (true, false, false),
        (false, true, false),
        (true, false, true),
    ] {
        common::palette(&root, dark, contrast);
        common::terminal(&root, terminal);
        wait(90);
        assert_eq!(h.table.list.selected_row().unwrap(), row);
        assert!(exp.is_expanded());
        assert_eq!(exp.child().unwrap(), details);
        assert!(port.has_focus());
        assert_eq!(port.selection_bounds(), Some((1, 6)));
    }
    let mut replacement = stereo();
    let mut links = replacement.record.links.take().unwrap();
    links.after_count = Some(1);
    links.destinations[0].occurrences = vec![
        occurrence(
            OccurrenceKind::Added,
            None,
            Some(side("FL", 1, 3, LinkState::Active)),
        ),
        occurrence(
            OccurrenceKind::Removed,
            Some(side("FL", 1, 2, LinkState::Paused)),
            None,
        ),
    ];
    links.interrupted_at = Some(ReceptionId(101));
    for end in [Some(102), Some(103), None] {
        links.resumed_at = end.map(ReceptionId);
        replacement.record.links = Some(links.clone());
        if end.is_none() {
            h.controls.buttons[3].grab_focus();
        }
        let adjustment = h.detail.scroll.window.vadjustment();
        adjustment.set_value(35.);
        assert_eq!(adjustment.value(), 35.);
        show(h, &[replacement.clone(), interruption()]);
        wait(150);
        if end.is_some() {
            assert!(exp.has_focus());
        } else {
            assert!(h.controls.buttons[3].has_focus());
        }
        assert_eq!(adjustment.value(), 35.);
        assert_eq!(selected(h), Some(key(111, 5)));
        assert!(exp.is_expanded());
        assert!(
            labels(&exp.child().unwrap())
                .iter()
                .all(|l| l.selection_bounds().is_none())
        );
        assert_eq!(
            named(&inspector.body, "history-link-title"),
            ["Link changed port"]
        );
        assert_eq!(
            named(&inspector.body, "history-link-added"),
            ["FL [1] → FL [3]"]
        );
        assert_eq!(
            named(&inspector.body, "history-link-removed"),
            ["FL [1] → FL [2]"]
        );
        assert_eq!(
            find(&h.shown.borrow(), "resumed at 102"),
            usize::from(end == Some(102))
        );
        assert_eq!(
            find(&h.shown.borrow(), "resumed at 103"),
            usize::from(end == Some(103))
        );
        assert_eq!(find(&h.shown.borrow(), "Added · FR"), 0);
        let port = labels(exp)
            .into_iter()
            .find(|l| l.widget_name() == "history-link-ports")
            .unwrap();
        port.grab_focus();
        port.select_region(1, 6);
    }
    links.kind = LinkKind::Resumed;
    links.before_count = None;
    links.after_count = Some(0);
    links.destinations.clear();
    replacement.record.links = Some(links);
    show(h, &[replacement, interruption()]);
    assert!(exp.has_focus());
    assert_eq!(
        named(&inspector.body, "history-link-context"),
        ["No visible links"]
    );
    assert_eq!(
        named(&inspector.body, "history-link-title"),
        ["Link tracking resumed"]
    );
    for query in ["Observed at resumption · 0", "No visible links"] {
        assert_eq!(find(&h.shown.borrow(), query), 1);
    }
    h.controls.search.set_text("");
    check_parallel(h);
    show(h, &[interruption()]);
    assert!(exp.child().is_none());
    assert_eq!(selected(h), None);
    assert!(!h.detail.pane.is_visible() && h.detail.prompt.is_visible());
    assert_eq!(
        h.table.summary.text(),
        "Selection unavailable. Select a row."
    );
    assert_eq!(h.controls.buttons[3].label().as_deref(), Some("Links  1"));
    h.table
        .list
        .select_row(h.table.list.row_at_index(0).as_ref());
    assert_eq!(selected(h), Some(key(111, 1)));
    assert_eq!(
        named(&inspector.body, "history-link-context"),
        ["The complete set of links is unknown."]
    );
    window.destroy();
}

// Observe the real drawing callback only during the scale check.
type GaugeCalls = Vec<(f64, f64, bool)>;
thread_local! {
    static DRAWN: std::cell::RefCell<Option<GaugeCalls>> = const {std::cell::RefCell::new(None)};
}

pub(super) fn record_gauge(level: f64, maximum: f64, segmented: bool) {
    DRAWN.with_borrow_mut(|log| {
        if let Some(calls) = log {
            calls.push((level, maximum, segmented));
        }
    });
}

fn gauges(body: &gtk::Box) -> Vec<i32> {
    widgets(body)
        .iter()
        .filter(|w| w.has_css_class("vs-h-track"))
        .map(|track| {
            let bar = track.first_child().unwrap();
            assert!(bar.is_mapped() && bar.height() >= 20);
            bar.width()
        })
        .collect()
}

fn check_settings(h: &View) {
    let body = &h.detail.inspector.body;
    let mut sample = event(52, 11, &[5]);
    let mut item = evidence();
    item.pairs.clear();
    let ch = item.channels.as_mut().unwrap();
    ch.rows[0] = ("Left".into(), "1×".into(), "1×".into());
    ch.levels[0] = Some([1., 1.]);
    ch.trends[0] = Some(Trend::Same);
    sample.record.comparison = Some(item.clone());
    show(h, &[sample.clone()]);
    assert_eq!(named(body, "history-setting-title"), ["Right · Level fell"]);
    assert_eq!(find(&h.shown.borrow(), "right · level fell"), 1);
    sample.record.filters = [false, false, false, false, false, false, true];
    item.channels = None;
    item.identical_fields.clear();
    for resumed in [false, true] {
        item.tracking = vec![Tracking {
            resumed,
            title: String::new(),
            note: "Observation gap".into(),
            fields: vec![
                field(Field::Mute, "Arbitrary name", "Off", Some(true)),
                field(Field::Gain, "Mute", "1×", None),
            ],
            values: vec![],
            affected: vec!["Mute".into(), "Gain".into()],
        }];
        sample.record.comparison = Some(item.clone());
        show(h, &[sample.clone()]);
        let rows: Vec<_> = widgets(body)
            .into_iter()
            .filter(|w| w.has_css_class("vs-h-change"))
            .map(|w| w.downcast::<gtk::Grid>().unwrap())
            .collect();
        assert_eq!(rows.len(), 2);
        for (row, expected) in rows.iter().zip(["Off", "1×"]) {
            let (known, unknown) = if resumed { (14, 6) } else { (6, 14) };
            assert_eq!(texts(&row.child_at(known, 0).unwrap()), [expected]);
            let missing = labels(&row.child_at(unknown, 0).unwrap());
            assert_eq!(missing[0].text(), "Unknown");
            assert!(missing[0].has_css_class("vs-h-missing"));
        }
        let icons = widgets(&rows[0])
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Image>().ok())
            .filter_map(|i| i.icon_name())
            .collect::<Vec<_>>();
        assert!(icons.iter().any(|s| s == "audio-volume-muted-symbolic"));
        assert!(icons.iter().any(|s| s == "dialog-question-symbolic"));
        let plural = if resumed {
            "Tracking resumed for 2 settings"
        } else {
            "Tracking interrupted for 2 settings"
        };
        assert!(texts(body).contains(&plural.into()));
    }
    let mut transitions = vec![];
    for (resumed, title) in [(false, "Tracking interrupted"), (true, "Tracking resumed")] {
        item.tracking = vec![Tracking {
            resumed,
            title: title.into(),
            note: "Observation gap".into(),
            fields: vec![field(Field::Gain, "Gain", "0×", None)],
            values: vec![],
            affected: vec!["Gain".into()],
        }];
        transitions.push(item.tracking[0].clone());
        item.title = format!("{title} · Gain");
        item.main = vec![item.title.clone()];
        item.notes.clear();
        sample.record.comparison = Some(item.clone());
        show(h, &[sample.clone()]);
        assert_eq!(named(body, "history-setting-title"), [item.title.as_str()]);
        assert!(!texts(body).contains(&title.into()));
        assert!(texts(body).contains(&"Observation gap".into()));
        assert!(texts(body).contains(&"0×".into()));
        assert_eq!(find(&h.shown.borrow(), &item.title), 1);

        let mut mixed = sample.clone();
        mixed.record.filters[1] = true;
        let change = mixed.record.comparison.as_mut().unwrap();
        change.title = "Ceiling fell".into();
        change
            .pairs
            .push(pair("Ceiling", "10×", "1×", Setting::Ceiling(())));
        show(h, &[mixed]);
        assert!(texts(body).contains(&title.into()));
    }
    transitions[1].fields = vec![field(Field::Mute, "Mute", "Off", Some(false))];
    transitions[1].affected = vec!["Mute".into()];
    item.title = "Some readings stopped, others resumed".into();
    item.tracking = transitions;
    sample.record.comparison = Some(item.clone());
    show(h, &[sample.clone()]);
    for heading in ["Tracking interrupted", "Tracking resumed"] {
        assert!(texts(body).contains(&heading.into()));
    }
    item.tracking.clear();
    item.missing_fields = vec![field(Field::Mute, "Unknown control", "Unknown", None)];
    item.identical_fields = vec![field(Field::Gain, "Mute", "0×", None)];
    sample.record.comparison = Some(item);
    show(h, &[sample]);
    assert!(texts(body).contains(&"Missing information".into()));
    assert!(texts(body).contains(&"0×".into()));
    assert!(widgets(body).iter().all(|w| !w.has_css_class("vs-h-muted")));
}

#[test]
#[ignore = "requires a private GTK display"]
fn settings_and_reflow() {
    let (window, root, history) = display("en");
    let h = &history.0;
    let settings = gtk::Settings::default().unwrap();
    let original = settings.gtk_font_name();
    let body = &h.detail.inspector.body;
    let mut sample = event(52, 11, &[1, 4, 5]);
    let mut item = evidence();
    item.pairs.remove(1);
    item.pairs[0] = pair("Gain", "2×", "3×", Setting::Gain(2., 3.));
    item.pairs[1] = pair(
        "Sourdine",
        "Désactivée",
        "Activée",
        Setting::Mute(false, true),
    );
    let ch = item.channels.as_mut().unwrap();
    ch.rows[0] = ("Left".into(), "1×".into(), "1×".into());
    ch.rows[1].2 = "0.5×".into();
    ch.levels = vec![Some([1., 1.]), Some([1., 0.5])];
    ch.trends[0] = Some(Trend::Same);
    item.receipt.gap = true;
    item.receipt.previous = ReceptionId(41);
    item.receipt.event = sample.received;
    sample.record.comparison = Some(item.clone());
    show(h, &[sample.clone()]);
    h.split.set_show_content(true);
    for terminal in [false, true] {
        DRAWN.set(Some(Vec::new()));
        common::terminal(&root, terminal);
        wait(160);
        {
            let calls = DRAWN.take().unwrap();
            for (level, scale) in [(2., 3.), (3., 3.), (1., 1.5), (0.5, 1.5)] {
                assert!(calls.contains(&(level, scale, terminal)), "{calls:?}");
            }
            assert!(calls.iter().all(|(_, _, segmented)| *segmented == terminal));
        }
        assert_eq!(gauges(body).len(), 5);
        for s in ["2×", "3×", "0.5×"] {
            assert!(texts(body).iter().any(|v| v == s));
        }
    }
    settings.set_gtk_font_name(Some("Adwaita Sans 17"));
    window.set_default_size(360, 720);
    wait(300);
    let narrow = gauges(body);
    assert_eq!(narrow.len(), 5);
    assert!(
        narrow
            .iter()
            .all(|w| *w > body.width() / 2 && *w == narrow[0]),
        "{narrow:?}"
    );
    settings.set_gtk_font_name(original.as_deref());
    window.set_default_size(1190, 720);
    wait(320);
    let wide = gauges(body);
    assert!(wide.iter().all(|w| *w < body.width() / 2));
    assert!(
        wide.iter().max().unwrap() - wide.iter().min().unwrap() <= 7,
        "{wide:?}"
    );
    let exp = &h.detail.inspector.technical;
    exp.set_expanded(true);
    assert!(texts(exp).iter().any(|s| s.contains("Why the gap?")));
    exp.set_expanded(false);
    check_settings(h);

    item.channels.as_mut().unwrap().order = Some(reversal());
    sample.record.order_by_rank = Some(false);
    sample.record.comparison = Some(item.clone());
    show(h, &[sample.clone()]);
    for width in [360, 1190] {
        settings.set_gtk_font_name(if width == 360 {
            Some("Adwaita Sans 17")
        } else {
            original.as_deref()
        });
        window.set_default_size(width, 720);
        wait(300);
        let names = labels(body)
            .into_iter()
            .filter(|l| l.is_mapped())
            .map(|l| l.text())
            .collect::<Vec<_>>();
        let mut diagram = names
            .iter()
            .skip_while(|s| *s != "Received order · by side");
        assert!(diagram.next().is_some());
        assert_eq!(
            diagram
                .filter(|s| matches!(s.as_str(), "Before" | "After"))
                .count(),
            if width == 360 { 2 } else { 0 }
        );
    }
    sample.record.order_by_rank = Some(true);
    item.channels
        .as_mut()
        .unwrap()
        .order
        .as_mut()
        .unwrap()
        .same_sides = false;
    sample.record.comparison = Some(item.clone());
    show(h, &[sample.clone()]);
    assert!(texts(body).contains(&"Received order · by index".into()));
    let ch = item.channels.as_mut().unwrap();
    ch.by_side = false;
    ch.order = None;
    ch.rows[0].0 = "Index 1".into();
    ch.rows[1].0 = "Index 2".into();
    sample.record.comparison = Some(item);
    show(h, &[sample]);
    assert!(
        texts(body)
            .contains(&"An index identifies the position in the list, not a speaker.".into())
    );
    settings.set_gtk_font_name(Some("Adwaita Sans 16.5"));
    window.set_default_size(1980, 1350);
    history.navigate(Some(Journal {
        app_id: AppId(1),
        name: "Zen".into(),
        opening: Some(OpeningId(11)),
    }));
    show(h, &[zen()]);
    for filter in [2, 4, 5, 1] {
        h.controls.buttons[filter].set_active(true);
    }
    check_copy(&window, h);
    settings.set_gtk_font_name(original.as_deref());
    window.destroy();
}

fn check_copy(window: &adw::Window, h: &View) {
    let exp = &h.detail.inspector.technical;
    exp.set_expanded(true);
    wait(240);
    let code = labels(exp)
        .into_iter()
        .find(|l| l.text() == "FL · FR")
        .unwrap();
    assert!(code.grab_focus());
    code.select_region(0, -1);
    wait(140);
    for widths in [
        [1100, 1840, 670, 1980, 620, 360],
        [620, 1650, 480, 1840, 920, 1980],
    ] {
        for width in widths {
            window.set_default_size(width, 1050);
            wait(25);
        }
        wait(360);
        assert!(code.has_focus() && exp.is_expanded());
        assert_eq!(code.selection_bounds(), Some((0, 7)));
        assert_eq!(selected(h), Some(key(291, 11)));
        let clipboard = code.clipboard();
        clipboard.set_text("previous");
        code.emit_copy_clipboard();
        let copy = glib::MainContext::default()
            .block_on(clipboard.read_text_future())
            .unwrap();
        assert_eq!(copy.as_deref(), Some("FL · FR"));
    }
}
