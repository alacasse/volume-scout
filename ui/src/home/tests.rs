//! The test data describe a projection. No audio service, settings or files
//! are needed, including for the tests run on the bench's private display.
use super::{Home, model::*};
use crate::{Intent, Ui, common, i18n::Lang, wire::*};
use adw::prelude::*;
use std::{cell::RefCell, rc::Rc, time::Duration};

fn measurement(n: u64) -> Measurement {
    let mut cells = [
        "1×",
        "10×",
        "Off",
        "1",
        "1",
        "1 · 1",
        "Left · Right",
        "Speakers",
    ]
    .map(str::to_owned);
    let mut known = [true; FIELDS];
    match n {
        19..=21 => cells[0] = "0.5×".into(),
        22..=24 => cells[7] = "USB headphones".into(),
        25 => cells[0] = "0×".into(),
        26 => cells[2] = "On".into(),
        27 => cells[1] = "2×".into(),
        28 => cells[6] = "Right · Left".into(),
        29 => cells[3] = "0.5".into(),
        30 => cells[7] = "Paused".into(),
        31 | 32 => {
            known[0] = false;
            cells[0] = "unknown".into();
        }
        33 => {
            known[7] = false;
            cells[7] = "Partial view".into();
        }
        34 => {
            for i in [3, 4, 6] {
                known[i] = false;
                cells[i] = "Unknown".into();
            }
        }
        _ => {}
    }
    let facts = std::array::from_fn(|i| {
        if known[i] {
            Facts::from([("value".into(), Fact::Label(cells[i].clone()))])
        } else {
            Facts::new()
        }
    });
    Measurement {
        id: OpeningId(n),
        gain_text: cells[0].clone(),
        ceiling_text: cells[1].clone(),
        mute_text: cells[2].clone(),
        channel_detail: cells[6].clone(),
        link_count: Some(2),
        connection_summary: cells[7].clone(),
        links: cells[7].clone(),
        coverage_text: if n == 33 {
            "Partial view".into()
        } else {
            String::new()
        },
        destinations: if n == 33 {
            vec![]
        } else {
            vec![DestinationText {
                title: if (22..=24).contains(&n) {
                    "USB headphones"
                } else {
                    "Speakers"
                }
                .into(),
                links: if n == 30 {
                    "Link · Paused"
                } else {
                    "Link · Active"
                }
                .into(),
            }]
        },
        complete: known.iter().all(|x| *x),
        facts,
        cells,
        known,
    }
}

fn group(ids: &[u64]) -> Group {
    let forward: Vec<_> = ids.iter().copied().map(OpeningId).collect();
    let mut reverse = forward.clone();
    reverse.reverse();
    let mut orders = vec![[forward.clone(), reverse]; FIELDS + 1];
    for descending in [false, true] {
        let mut order = forward.clone();
        order.sort_by_key(|id| match id.0 {
            31 | 32 => 3,
            25 if descending => 2,
            25 => 0,
            19..=21 => 1,
            _ if descending => 0,
            _ => 2,
        });
        orders[1][usize::from(descending)] = order;
    }
    let mut identical = Vec::new();
    for set in [13..=18, 19..=21, 22..=24] {
        let members: Vec<_> = forward
            .iter()
            .copied()
            .filter(|id| set.contains(&id.0))
            .collect();
        if !members.is_empty() {
            identical.push(members);
        }
    }
    identical.extend(
        forward
            .iter()
            .filter(|id| !(13..=24).contains(&id.0))
            .map(|id| vec![*id]),
    );
    Group {
        opening_terms: ids.iter().map(|n| format!("#{n}")).collect(),
        summary: "Activity".into(),
        differences: String::new(),
        highlights: vec![],
        search: "studio #1\nplayer".into(),
        orders,
        identical,
        titles: Default::default(),
        measurements: ids.iter().copied().map(measurement).collect(),
        empty_text: None,
    }
}

#[test]
fn highlights_follow_playback_rows_and_keep_independent_facts() {
    let tr = Lang::new("fr").unwrap();
    let ids = [7, 21, 39, 40, 46, 51, 58];
    let mut group = group(&ids);
    let notes = |group: &Group, ids: &[u64]| markers(tr, group, ids.iter().copied().map(OpeningId));
    assert_eq!(notes(&group, &ids), "");
    for (id, facts) in [
        (58, vec!["en sourdine", "plafond 0×"]),
        (39, vec!["gain 0×"]),
        (51, vec!["en sourdine"]),
        (40, vec!["en sourdine", "plafond 0×"]),
        (46, vec!["gain 0×"]),
    ] {
        group.highlights.push(Highlight {
            id: OpeningId(id),
            facts: facts.into_iter().map(str::to_owned).collect(),
        });
    }
    group.differences = "Différences · Gain".into();
    assert_eq!(notes(&group, &ids[..3]), "");
    assert_eq!(
        notes(&group, &ids[..4]),
        "Repères  ·  #40\u{a0}en sourdine, plafond 0×"
    );
    assert_eq!(
        notes(&group, &ids),
        "Repères  ·  #40, #58\u{a0}en sourdine, plafond 0×  ·  #46\u{a0}gain 0×  ·  #51\u{a0}en sourdine"
    );

    let many: Vec<_> = (1..=100).collect();
    group.highlights = many
        .iter()
        .skip(3)
        .rev()
        .map(|&id| Highlight {
            id: OpeningId(id),
            facts: vec!["gain 0×".into()],
        })
        .collect();
    assert_eq!(notes(&group, &many), "Repères  ·  #4, #5, +95\u{a0}gain 0×");
    group.highlights[0].facts.push("plafond 0×".into());
    assert_eq!(
        notes(&group, &many),
        "Repères  ·  #4, #5, +94\u{a0}gain 0×  ·  #100\u{a0}gain 0×, plafond 0×"
    );
}

#[test]
fn exact_playback_search() {
    let g = group(&[11]);
    assert!(matches(&g, "#11") && matches(&g, "play"));
    for text in ["#1", "#011", "#１１", &format!("#{}", "9".repeat(5000))] {
        assert!(!matches(&g, text));
    }
}

#[test]
fn short_columns_and_surplus() {
    let minimum = [61, 65, 80, 64, 64, 67, 71, 96];
    let mut wanted = [61, 65, 80, 64, 64, 73, 107, 210];
    let full = wanted.iter().sum::<i32>();
    assert_eq!(allocate(minimum, wanted, full), wanted);
    let wide = allocate(minimum, wanted, full + 301);
    assert_eq!(wide.iter().sum::<i32>(), full + 301);
    assert_eq!(wide[..5], wanted[..5]);
    assert!((5..8).all(|i| wide[i] > wanted[i]));
    wanted[7] = 10000;
    assert_eq!(
        allocate(minimum, wanted, full - 40),
        [61, 65, 80, 64, 64, 73, 107, 170]
    );
}

#[test]
fn partial_positions_and_links_compare_only_proven_facts() {
    let mut a = measurement(13);
    let mut b = measurement(31);
    a.facts[6].insert("0".into(), Fact::Label("FL".into()));
    b.facts[7].insert("port".into(), Fact::Count(42));
    assert_eq!(changes(&b, None), [false; 8]);
    assert_eq!(changes(&a, Some(&b)), [false; 8]);
    for i in 0..8 {
        let mut a = a.clone();
        let mut b = b.clone();
        let seq = |x, y| Fact::Sequence(vec![FactItem::Level(x), FactItem::Level(y)]);
        a.facts[i].insert("a".into(), seq(0., 1.));
        b.facts[i].insert("a".into(), seq(1., 0.));
        assert_eq!(changes(&a, Some(&b)), std::array::from_fn(|j| i == j));
        assert_eq!(changes(&a, Some(&b)), changes(&b, Some(&a)));
    }
}

#[test]
fn pin_and_isolation_follow_backend_order_and_matches() {
    let mut g = group(&[13, 14, 15, 25, 31, 32]);
    g.measurements[5].facts[2].insert("value".into(), Fact::Bool(true));
    let pin = Some(OpeningId(14));
    let ids = |groups: Vec<Vec<OpeningId>>| {
        groups
            .into_iter()
            .map(|v| v.into_iter().map(|id| id.0).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let result = layout(&g, pin, 1, false, true, false);
    assert_eq!((result.changed, result.incomplete, result.same), (2, 1, 2));
    assert_eq!(
        ids(result.groups),
        [vec![14], vec![25], vec![13, 15], vec![31], vec![32]]
    );
    assert_eq!(
        ids(layout(&g, pin, 1, true, true, true).groups),
        [vec![14], vec![25], vec![31], vec![32]]
    );
    assert_eq!(
        layout(&g, Some(OpeningId(77)), 1, true, false, true)
            .groups
            .len(),
        6
    );
}

#[test]
fn comparison_plurals() {
    let tr = Lang::new("fr").unwrap();
    for (same, word) in ["masqué", "masqué", "masqués"].into_iter().enumerate() {
        let layout = Layout {
            same,
            changed: 2,
            incomplete: 1,
            ..Default::default()
        };
        assert_eq!(
            layout.summary(tr, Some(OpeningId(12)), true),
            format!("#12  ·  2 avec écart  ·  1 à vérifier  ·  {same} {word}")
        );
    }
}

fn frame(ids: &[u64]) -> Update {
    let open = ids
        .iter()
        .map(|&n| Playback {
            id: OpeningId(n),
            identity: None,
            gain: match n {
                25 => Some(0.),
                31 | 32 => None,
                19..=21 => Some(0.5),
                _ => Some(1.),
            },
            ceiling: Some(if n == 27 { 2. } else { 10. }),
            mute: Some(n == 26),
            channels: Some(vec![1., 1.]),
            positions: match n {
                28 => Some(vec!["FR".into(), "FL".into()]),
                34 => None,
                _ => Some(vec!["FL".into(), "FR".into()]),
            },
            connections: None,
            origin: None,
        })
        .collect();
    let app = Application {
        id: AppId(10),
        label: "Studio".into(),
        favorite: false,
        main: !ids.is_empty(),
        app_summary: String::new(),
        details: "Identifiant = radio".into(),
        origin: Origin {
            title: String::new(),
            keys: vec![],
            multiple: false,
            initial_query: String::new(),
            reason: String::new(),
            exact_reasons: Default::default(),
        },
        members: vec![Member {
            id: IdentityId(1),
            label: "Studio".into(),
            criteria: None,
            last: None,
            last_ceiling: None,
            criteria_text: "studio".into(),
            last_readings: "Dernier gain · 0×".into(),
            saved_text: "Aucun profil".into(),
        }],
        open: Some(open),
        group: group(ids),
    };
    let mut empty = group(&[]);
    empty.empty_text = Some(EmptyText {
        main: "Aucun favori".into(),
        all: "Aucune application".into(),
        search: "Aucun résultat".into(),
    });
    Update {
        status: Status::Ready,
        status_text: String::new(),
        status_detail: String::new(),
        warnings: String::new(),
        startup_errors: String::new(),
        history_failed: false,
        save_error: None,
        profile_diagnostic: None,
        profile_warning: false,
        editable: true,
        saves: 0,
        scanning: false,
        can_add_studio: false,
        scan_status: String::new(),
        recent: vec![],
        snapshot: Snapshot {
            freshness: Freshness::Current,
            apps: vec![app],
            history: vec![],
            profiles: vec![],
            unattributed: Some(vec![]),
            unattributed_group: empty,
        },
    }
}

fn walk(root: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut result = vec![root.clone().upcast()];
    let mut child = root.first_child();
    while let Some(w) = child {
        child = w.next_sibling();
        result.extend(walk(&w));
    }
    result
}
fn named<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>, name: &str) -> T {
    walk(root)
        .into_iter()
        .find(|w| w.widget_name() == name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .downcast()
        .unwrap()
}
fn labels(root: &impl IsA<gtk::Widget>) -> Vec<String> {
    walk(root)
        .into_iter()
        .filter(|w| w.is_mapped())
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .map(|l| l.text().to_string())
        .collect()
}
fn settle() {
    let loop_ = glib::MainLoop::new(None, false);
    let timer = loop_.clone();
    glib::timeout_add_local_once(Duration::from_millis(200), move || timer.quit());
    loop_.run();
}
fn wait_for(ready: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "GTK layout did not settle"
        );
        settle();
    }
}

fn display(ui: Ui, frame: Update) -> (gtk::Window, Home) {
    let root = ui.test_root();
    common::panel_style(&root);
    let home = Home::new(ui);
    root.set_content(Some(&home.root()));
    let window = gtk::Window::builder()
        .child(&root)
        .default_width(1640)
        .default_height(960)
        .build();
    home.update(Rc::new(frame));
    window.present();
    settle();
    (window, home)
}

#[test]
#[ignore = "private GTK display"]
fn cards_and_sources() {
    // The bench disables desktop assistive services. Use GTK's in-process
    // test context so GTK actually stores and compares accessible states.
    if std::env::var("GTK_A11Y").as_deref() != Ok("test") {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "home::tests::cards_and_sources"])
            .env("GTK_A11Y", "test")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    adw::init().unwrap();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let log = actions.clone();
    let ui = Ui::for_test(Lang::new("fr").unwrap(), move |intent| {
        log.borrow_mut().push(intent);
        true
    });
    let mut data = frame(&[]);
    let (window, home) = display(ui.clone(), data.clone());
    let empty: gtk::Label = named(&home.root, "home-empty");
    assert_eq!(empty.text(), "Aucun favori");
    home.all.set_active(true);
    home.update(Rc::new(data.clone()));
    let app: gtk::Box = named(&home.root, "home-card-10");
    let sources: gtk::ToggleButton = named(&app, "home-sources");
    assert!(
        !walk(&app)
            .iter()
            .any(|w| w.is::<gtk::Expander>() || w.widget_name() == "home-report")
    );
    let preview: gtk::Button = named(&app, "source-report");
    let identity: gtk::Label = named(&app, "source-label");
    for open in [false, true, false, true] {
        sources.set_active(open);
        check_state(&sources, gtk::AccessibleState::Expanded, open);
        let arrow = sources
            .child()
            .unwrap()
            .last_child()
            .and_downcast::<gtk::Image>()
            .unwrap();
        assert_eq!(
            arrow.icon_name().as_deref(),
            Some(if open {
                "pan-up-symbolic"
            } else {
                "pan-down-symbolic"
            })
        );
        assert_eq!(preview.is_mapped(), open);
    }
    assert!(identity.is_selectable());
    assert_eq!(identity.text(), "Studio");
    assert!(labels(&app).contains(&"Aucun critère disponible".into()));
    assert_eq!(
        labels(&app)
            .iter()
            .filter(|s| *s == "Aucune mesure")
            .count(),
        2
    );
    assert!(!labels(&app).contains(&"Dernier gain · 0×".to_owned()));
    home.search.set_text("absent");
    home.update(Rc::new(data.clone()));
    assert!(!app.get_visible());
    assert_eq!(empty.text(), "Aucun résultat");
    home.search.set_text(" STUDIO ");
    home.update(Rc::new(data.clone()));
    assert!(app.get_visible() && sources.is_active());
    let star: gtk::Button = named(&app, "home-favorite");
    named::<gtk::Button>(&app, "app-journal").emit_clicked();
    named::<gtk::Button>(&app, "source-settings").emit_clicked();
    star.emit_clicked();
    star.emit_clicked();
    assert!(
        matches!(&actions.borrow()[..],[Intent::Journal(j),Intent::Lookup(l),Intent::Favorite(AppId(10),true)]
        if j.app_id==AppId(10)&&j.opening.is_none()&&l.app_id==Some(AppId(10))&&l.opening.is_none())
    );
    data.status = Status::Offline;
    data.editable = false;
    data.snapshot.apps[0].open = None;
    home.update(Rc::new(data.clone()));
    let status: gtk::Label = named(&app, "home-status");
    assert!(status.has_css_class("vs-pill") && !star.get_sensitive() && !home.scale.get_visible());
    assert!(home.inventory.text.text().contains("inconnue"));
    ui.set_saving(true);
    data.status = Status::Ready;
    data.editable = true;
    data.snapshot.apps[0].open = Some(vec![]);
    data.snapshot.apps[0].favorite = true;
    data.snapshot.apps[0].main = true;
    home.update(Rc::new(data.clone()));
    assert!(!status.has_css_class("vs-pill") && !star.get_sensitive() && home.scale.get_visible());
    ui.set_saving(false);
    home.all.set_active(false);
    let mut twin = data.snapshot.apps[0].clone();
    twin.id = AppId(11);
    data.snapshot.apps.push(twin);
    home.update(Rc::new(data.clone()));
    assert!(star.has_css_class("vs-favorite") && sources.is_active() && star.get_sensitive());
    named::<gtk::Button>(
        &named::<gtk::Box>(&home.root, "home-card-11"),
        "app-journal",
    )
    .emit_clicked();
    assert!(matches!(actions.borrow().last(),Some(Intent::Journal(j)) if j.app_id==AppId(11)));
    let mut own = frame(&[12]).snapshot.apps.remove(0);
    let playback = &mut own.open.as_mut().unwrap()[0];
    playback.ceiling = Some(0.);
    playback.gain = None;
    playback.channels = None;
    let m = &mut own.group.measurements[0];
    m.gain_text = "inconnu".into();
    m.ceiling_text = "0×".into();
    m.cells[0] = m.gain_text.clone();
    m.cells[1] = m.ceiling_text.clone();
    own.group.empty_text = data.snapshot.unattributed_group.empty_text.take();
    data.snapshot.unattributed_group = own.group;
    data.snapshot.unattributed = own.open;
    let unknown: gtk::Box = named(&home.root, "home-unattributed");
    for (mute, icon) in [
        (Some(true), "audio-volume-muted-symbolic"),
        (None, "dialog-question-symbolic"),
        (Some(false), "audio-volume-high-symbolic"),
    ] {
        data.snapshot.unattributed.as_mut().unwrap()[0].mute = mute;
        home.update(Rc::new(data.clone()));
        let image: gtk::Image = named(&unknown, "stream-mute");
        assert_eq!(image.icon_name().as_deref(), Some(icon));
        assert_eq!(image.has_css_class("vs-amber"), mute == Some(true));
        assert_eq!(
            image.tooltip_text().unwrap(),
            named::<gtk::Label>(&unknown, "stream-state").text()
        );
    }
    assert_eq!(
        named::<gtk::Label>(&unknown, "stream-gain").text(),
        "inconnu"
    );
    assert_eq!(named::<gtk::Label>(&unknown, "stream-ceiling").text(), "0×");
    assert!(
        !walk(&unknown)
            .iter()
            .any(|w| w.widget_name().ends_with("-journal"))
    );
    named::<gtk::Button>(&unknown, "stream-settings").emit_clicked();
    assert!(
        matches!(actions.borrow().last(),Some(Intent::Lookup(l)) if l.app_id.is_none()&&l.opening==Some(OpeningId(12)))
    );
    home.all.set_active(true);
    for q in ["#1", "#12"] {
        home.search.set_text(q);
        home.update(Rc::new(data.clone()));
        assert_eq!(unknown.get_visible(), q == "#12");
    }
    home.search.set_text("");
    let mut pair = frame(&[13, 14]);
    for measurement in &mut pair.snapshot.apps[0].group.measurements {
        measurement.cells[7] = "Sortie logique · Haut-parleurs".into();
    }
    home.update(Rc::new(pair));
    let row: gtk::Box = named(&app, "playback-13");
    let details: gtk::ToggleButton = named(&row, "stream-details");
    for open in [false, true, false] {
        details.set_active(open);
        check_state(&details, gtk::AccessibleState::Expanded, open);
    }
    window
        .settings()
        .set_gtk_font_name(Some("Adwaita Sans 16.5"));
    settle();
    named::<gtk::ToggleButton>(&app, "compare-now").set_active(true);
    let heading: gtk::Button = named(&app, "sort-gain");
    wait_for(|| heading.is_mapped());
    heading.emit_clicked();
    settle();
    // On the first pass the status label may still be empty. Its measured
    // font must already match the one used after a compact/wide round trip.
    let id: gtk::Label = named(&row, "compare-id");
    let destination: gtk::Label = named(&row, "compare-destination");
    let geometry = || {
        (
            id.width(),
            destination.width(),
            destination.layout().line_count(),
        )
    };
    let before = geometry();
    assert!(before.0 > 0 && before.1 > 0);
    window.set_default_size(610, 650);
    wait_for(|| named::<gtk::DropDown>(&app, "compare-sort").is_mapped());
    window.set_default_size(1640, 960);
    wait_for(|| heading.is_mapped());
    settle();
    assert_eq!(geometry(), before);
    let pin: gtk::Button = named(&row, "compare-pin");
    check_state(&pin, gtk::AccessibleState::Pressed, false);
    for active in [true, false] {
        pin.emit_clicked();
        check_state(&pin, gtk::AccessibleState::Pressed, active);
    }
    named::<gtk::CheckButton>(&app, "compare-group").set_active(true);
    let pack: gtk::Button = named(&row, "compare-pack");
    check_state(&pack, gtk::AccessibleState::Expanded, false);
    for open in [true, false] {
        pack.emit_clicked();
        check_state(&pack, gtk::AccessibleState::Expanded, open);
    }
    // A replacement application must not inherit focus or a primary selection.
    assert!(sources.grab_focus());
    let mut replacement = frame(&[15]);
    replacement.snapshot.apps[0].id = AppId(11);
    home.update(Rc::new(replacement));
    settle();
    assert!(home.all.has_focus());
    let next: gtk::Box = named(&home.root, "home-card-11");
    assert_eq!(
        named::<gtk::Label>(&next, "home-status").selection_bounds(),
        None
    );
    window.destroy();
}

// The C test API for reading the value takes varargs. Through safe bindings,
// compare by applying the expected value: GTK must report no state change.
// The opposite value must trigger one. Restore the actual state afterwards.
fn check_state(button: &impl IsA<gtk::Widget>, key: gtk::AccessibleState, expected: bool) {
    use gtk::{AccessibleState, AccessibleTristate, accessible::State};
    let button = button.as_ref();
    // Focus realizes the test AT context even in a nested, scrolled card.
    button.root().unwrap().set_focus(gtk::Widget::NONE);
    assert!(button.grab_focus());
    settle();
    assert!(
        gtk::test_accessible_has_state(button, key),
        "missing {key:?}"
    );
    let changes = Rc::new(std::cell::Cell::new(0));
    let events = changes.clone();
    let ctx = button.at_context();
    let signal = ctx.connect_state_change(move |_| events.set(events.get() + 1));
    let set = |value: bool| {
        let state = match key {
            AccessibleState::Expanded => State::Expanded(Some(value)),
            AccessibleState::Pressed => State::Pressed(if value {
                AccessibleTristate::True
            } else {
                AccessibleTristate::False
            }),
            _ => unreachable!(),
        };
        button.update_state(&[state]);
    };
    set(expected);
    assert_eq!(
        changes.get(),
        0,
        "wrong {key:?} on {}",
        button.widget_name()
    );
    set(!expected);
    assert!(
        changes.get() > 0,
        "GTK did not observe the opposite {key:?} state on {}",
        button.widget_name()
    );
    set(expected);
    ctx.disconnect(signal);
}

fn studio_frames() -> Vec<Update> {
    let mut offline = frame(&[]);
    offline.status = Status::Offline;
    offline.snapshot.apps[0].open = None;
    vec![
        frame(&(13..=34).collect::<Vec<_>>()),
        frame(&(14..=34).collect::<Vec<_>>()),
        frame(&[14]),
        frame(&[]),
        offline,
        frame(&(44..=65).collect::<Vec<_>>()),
    ]
}

fn order(card: &gtk::Box) -> Vec<u64> {
    walk(card)
        .iter()
        .filter(|w| w.is_mapped())
        .filter_map(|w| {
            w.widget_name()
                .strip_prefix("playback-")
                .map(|s| s.parse().unwrap())
        })
        .collect()
}

fn align(card: &gtk::Box, id: u64) {
    let row: gtk::Box = named(card, &format!("playback-{id}"));
    for name in super::matrix::NAMES {
        let heading: gtk::Button = named(card, &format!("sort-{name}"));
        let field: gtk::Label = named(&row, &format!("compare-{name}"));
        let x = |w: &gtk::Widget| w.compute_bounds(card).unwrap().x();
        let delta = (x(heading.upcast_ref()) - x(&field.parent().unwrap())).abs();
        assert!(delta <= 1., "#{id} {name} off by {delta}px");
    }
}

#[test]
#[ignore = "private GTK display"]
fn repeated_marker_selection() {
    adw::init().unwrap();
    let update = |first: &str, last: &str| {
        let mut data = frame(&[13, 14, 15, 25, 26]);
        data.snapshot.apps[0].group.highlights = [(25, first), (26, last)]
            .map(|(id, facts)| Highlight {
                id: OpeningId(id),
                facts: facts.split(", ").map(str::to_owned).collect(),
            })
            .into();
        data
    };
    let ui = Ui::for_test(Lang::new("en").unwrap(), |_| true);
    let (window, home) = display(ui, update("gain 0×", "gain 0×, ceiling 0×"));
    let card: gtk::Box = named(&home.root, "home-card-10");
    let markers: gtk::Label = named(&card, "home-markers");
    assert!(markers.grab_focus());
    settle();
    let select = |index| {
        let text = markers.text();
        let prefix = text.match_indices("gain 0×").nth(index).unwrap().0;
        let start = text[..prefix].chars().count() as i32;
        let bounds = (start, start + 7);
        markers.select_region(bounds.0, bounds.1);
        settle();
        assert_eq!(markers.selection_bounds(), Some(bounds));
        start
    };
    let first = select(0);
    home.update(Rc::new(update("gain 0×", "muted, gain 0×, ceiling 0×")));
    settle();
    assert!(markers.has_focus());
    assert_eq!(markers.selection_bounds(), Some((first, first + 7)));
    let last = select(1);
    home.update(Rc::new(update(
        "muted, gain 0×",
        "muted, gain 0×, ceiling 0×",
    )));
    settle();
    let shifted = last + "muted, ".len() as i32;
    assert_eq!(markers.selection_bounds(), Some((shifted, shifted + 7)));
    window.close();
}

#[test]
#[ignore = "private GTK display"]
fn studio() {
    adw::init().unwrap();
    let mut frames = studio_frames().into_iter();
    let mut first = frames.next().unwrap();
    let group = &mut first.snapshot.apps[0].group;
    group.differences = "Differences · Gain · Mute".into();
    group.highlights = vec![
        Highlight {
            id: OpeningId(25),
            facts: vec!["gain 0×".into()],
        },
        Highlight {
            id: OpeningId(26),
            facts: vec!["muted".into()],
        },
    ];
    let ui = Ui::for_test(Lang::new("en").unwrap(), |_| true);
    let (window, home) = display(ui.clone(), first.clone());
    home.all.set_active(true);
    home.search.set_text("Studio");
    home.update(Rc::new(first));
    settle();
    let card: gtk::Box = named(&home.root, "home-card-10");
    let row = |id| named::<gtk::Box>(&card, &format!("playback-{id}"));
    let details = |id| named::<gtk::ToggleButton>(&row(id), "stream-details");
    let compare: gtk::ToggleButton = named(&card, "compare-now");
    let normal: gtk::ToggleButton = named(&card, "show-streams");
    let gain: gtk::Button = named(&card, "sort-gain");
    let sort: gtk::DropDown = named(&card, "compare-sort");
    let reference: gtk::DropDown = named(&card, "compare-reference");
    let isolate: gtk::CheckButton = named(&card, "compare-isolate");
    let group: gtk::CheckButton = named(&card, "compare-group");
    let notice: gtk::Label = named(&card, "compare-closed");
    assert_eq!(order(&card), (13..=34).collect::<Vec<_>>());
    let differences: gtk::Label = named(&card, "home-differences");
    let markers: gtk::Label = named(&card, "home-markers");
    assert!(differences.is_mapped() && differences.is_selectable());
    assert_eq!(differences.text(), "Differences · Gain · Mute");
    assert!(markers.is_mapped() && markers.is_selectable());
    assert_eq!(
        markers.text(),
        "Highlights  ·  #25\u{a0}gain 0×  ·  #26\u{a0}muted"
    );
    assert!(named::<gtk::Label>(&row(25), "stream-gain").has_css_class("vs-amber"));
    assert!(named::<gtk::Label>(&row(26), "stream-state").has_css_class("vs-amber"));
    let released = details(13).downgrade();
    let gauge13 = gauge(&row(13)).downgrade();
    let exact13 = named::<gtk::Label>(&row(13), "detail-gain").downgrade();
    let levels13 = named::<gtk::Label>(&row(13), "stream-id")
        .parent()
        .unwrap()
        .downgrade();
    let columns = |id| {
        let meter = gauge(&row(id)).compute_bounds(&card).unwrap();
        let destination = named::<gtk::Label>(&row(id), "stream-destination")
            .compute_bounds(&card)
            .unwrap();
        (
            (meter.x(), meter.width()),
            (destination.x(), destination.width()),
        )
    };
    let measure = |width| {
        // A small display can clamp both requests to the same allocation.
        let clock = window.frame_clock().unwrap();
        let frame = clock.frame_counter();
        let start = std::time::Instant::now();
        window.set_default_size(width, 960);
        window.queue_draw();
        while window.width() != width || clock.frame_counter() == frame {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "expected a frame at {width}px, got {}px after {:?}",
                window.width(),
                start.elapsed()
            );
            settle();
        }
        let measured = columns(13);
        assert_eq!(measured, columns(25), "alignment at {width}px");
        let ((_, meter), (_, destination)) = measured;
        assert!(meter > 0. && destination > 0.);
        eprintln!(
            "Studio {}px after {:?}, meter {meter}px, destination {destination}px",
            window.width(),
            start.elapsed()
        );
        (meter, destination)
    };
    let original = measure(1640);
    let wider = measure(1830);
    assert!(wider.0 > original.0 && wider.1 > original.1);
    compare.set_active(true);
    settle();
    assert!(gain.is_mapped());
    assert!(!differences.is_mapped() && !markers.is_mapped());
    let pin: gtk::Button = named(&row(13), "compare-pin");
    for selected in [1, 0, 1] {
        pin.emit_clicked();
        assert_eq!(reference.selected(), selected);
        assert_eq!(isolate.is_sensitive(), selected == 1);
    }
    gain.emit_clicked();
    assert_eq!(&order(&card)[..6], &[13, 25, 19, 20, 21, 14]);
    gain.emit_clicked();
    settle();
    assert_eq!(
        order(&card),
        [
            13, 14, 15, 16, 17, 18, 22, 23, 24, 26, 27, 28, 29, 30, 33, 34, 19, 20, 21, 25, 31, 32
        ]
    );
    assert_eq!(labels(&gain), ["Gain ↓"]);
    for (id, text) in [(25, "0×"), (31, "unknown"), (32, "unknown")] {
        assert_eq!(named::<gtk::Label>(&row(id), "compare-gain").text(), text);
    }
    align(&card, 13);
    align(&card, 25);
    group.set_active(true);
    settle();
    let pack: gtk::Button = named(&row(14), "compare-pack");
    assert!(!details(14).is_mapped() && !row(15).is_mapped());
    align(&card, 14);
    assert!(gain.grab_focus());
    window.set_default_size(610, 650);
    settle();
    wait_for(|| sort.is_mapped() && !gain.is_mapped());
    assert!(RootExt::focus(&window).is_some_and(|f| f == sort || f.is_ancestor(&sort)));
    window.set_default_size(1640, 960);
    settle();
    wait_for(|| gain.has_focus());
    for expanded in [true, false, true] {
        pack.emit_clicked();
        assert_eq!(details(14).is_mapped(), expanded);
        assert_eq!(row(15).is_mapped(), expanded);
    }
    let note: gtk::Label = named(&card, "detail-note");
    for expanded in [true, false, true] {
        details(15).set_active(expanded);
        assert_eq!(note.is_mapped(), expanded);
        assert_eq!(
            named::<gtk::Button>(&row(15), "stream-settings").is_mapped(),
            expanded
        );
    }
    pack.emit_clicked();
    assert!(!note.is_mapped());
    pack.emit_clicked();
    assert!(note.is_mapped());
    isolate.set_active(true);
    assert!(!note.is_mapped());
    assert_eq!(
        named::<gtk::Label>(&card, "compare-summary").text(),
        "#13  ·  12 with differences  ·  4 to check  ·  5 hidden"
    );
    for id in 14..=18 {
        assert!(!row(id).is_mapped());
    }
    for id in [25, 31, 32] {
        assert!(row(id).is_mapped());
    }
    for id in [22, 28, 30, 33, 34] {
        if !details(id).is_mapped() {
            named::<gtk::Button>(&row(id), "compare-pack").emit_clicked();
        }
        details(id).set_active(true);
        let drawer = named::<gtk::Button>(&row(id), "stream-settings")
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let before = labels(&drawer);
        let text = before.join("\n");
        assert!(!text.contains("Channels  1 · 1"));
        assert!(note.is_mapped());
        match id {
            22 => assert!(text.contains("USB headphones") && text.contains("Link · Active")),
            28 => assert!(
                text.find("Left · Ch. 2 · 1").unwrap() < text.find("Right · Ch. 1 · 1").unwrap()
            ),
            30 => assert!(text.contains("Link · Paused")),
            33 => assert!(text.contains("Partial view") && !text.contains("Link · Active")),
            34 => {
                assert!(
                    text.contains("Channels · received order")
                        && !text.contains("Channels by side")
                );
                assert!(text.find("Ch. 1 · 1").unwrap() < text.find("Ch. 2 · 1").unwrap());
            }
            _ => unreachable!(),
        }
        normal.set_active(true);
        assert_eq!(before, labels(&drawer));
        details(id).set_active(false);
        compare.set_active(true);
    }
    let field: gtk::Label = named(&row(28), "compare-positions");
    field.grab_focus();
    field.select_region(0, 4);
    settle();
    let root = ui.test_root();
    let scroll = field
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap()
        .vadjustment();
    scroll.set_value(20.);
    assert_eq!(scroll.value(), 20.);
    let column_width = field.width();
    for (dark, contrast, terminal) in [
        (true, false, false),
        (true, false, true),
        (false, true, true),
        (false, false, false),
    ] {
        common::palette(&root, dark, contrast);
        common::terminal(&root, terminal);
        settle();
        assert!(field.has_focus() && isolate.is_active() && details(15).is_active());
        assert_eq!(scroll.value(), 20.);
        assert_eq!(field.width(), column_width);
        assert_eq!(home.search.text(), "Studio");
        assert_eq!(reference.selected(), 1);
        assert_eq!(field.selection_bounds(), Some((0, 4)));
    }
    window
        .settings()
        .set_gtk_font_name(Some("Adwaita Sans 16.5"));
    window.set_default_size(610, 620);
    settle();
    wait_for(|| sort.is_mapped() && field.has_focus());
    assert_eq!(field.selection_bounds(), Some((0, 4)));
    window.set_default_size(1950, 880);
    settle();
    wait_for(|| gain.is_mapped() && field.has_focus());
    assert_eq!(field.selection_bounds(), Some((0, 4)));
    align(&card, 13);
    align(&card, 28);
    // Return to the live meters after changing the theme in comparison.
    common::terminal(&root, true);
    normal.set_active(true);
    home.scroll.vadjustment().set_value(0.);
    settle();
    assert!(differences.is_mapped() && markers.is_mapped());
    let meter = gauge(&row(13));
    for (dark, segmented) in [(false, true), (true, true), (true, false), (false, false)] {
        common::palette(&root, dark, false);
        common::terminal(&root, segmented);
        settle();
        check_meter(&meter, segmented);
    }
    drop(meter);
    compare.set_active(true);
    assert!(isolate.is_active() && reference.selected() == 1);
    home.search.grab_focus();
    for (data, count) in frames.zip([21, 1, 0, 0, 22]) {
        home.search.set_text("Chromium");
        home.update(Rc::new(data.clone()));
        assert!(!card.is_mapped());
        assert_eq!(reference.selected(), 0);
        assert!(!isolate.is_active() && !isolate.is_sensitive());
        assert!(
            released.upgrade().is_none()
                && gauge13.upgrade().is_none()
                && levels13.upgrade().is_none()
                && exact13.upgrade().is_none()
        );
        home.search.set_text("Studio");
        home.update(Rc::new(data));
        settle();
        assert!(
            RootExt::focus(&window)
                .is_some_and(|w| w == home.search || w.is_ancestor(&home.search))
        );
        assert!(!markers.is_mapped() && !differences.is_mapped());
        assert_eq!(notice.is_mapped(), count > 0);
        assert_eq!(notice.text(), "Reference #13 · No longer available.");
        if count == 22 {
            compare.set_active(true);
        }
        assert_eq!(compare.is_active(), count > 1);
        group.set_active(false);
        assert_eq!(order(&card).len(), count);
        assert!(!order(&card).contains(&13));
        if count == 22 {
            assert!(order(&card).iter().all(|id| (44..=65).contains(id)));
        }
    }
    window.destroy();
}

fn gauge(row: &gtk::Box) -> gtk::DrawingArea {
    walk(row)
        .into_iter()
        .find(|w| w.has_css_class("vs-meter-track"))
        .unwrap()
        .first_child()
        .and_downcast::<gtk::DrawingArea>()
        .unwrap()
}

/// Sample the actual widget snapshot, including GTK's cached render node.
/// A missing redraw must leave the wrong track or color after a style change.
fn check_meter(meter: &gtk::DrawingArea, segmented: bool) {
    use gtk::cairo;
    assert!(meter.is_mapped());
    let (w, h) = (meter.width(), meter.height());
    assert!(w >= 90 && h > 8);
    let paintable = gtk::WidgetPaintable::new(Some(meter));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, w.into(), h.into());
    let node = snapshot.to_node().unwrap();
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
    node.draw(&cairo::Context::new(&surface).unwrap());
    let stride = surface.stride() as usize;
    let bytes = surface.data().unwrap();
    let pixel = |x: i32| {
        let offset = stride * (h / 2) as usize + x as usize * 4;
        u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
    };
    let gap = (0.8 * f64::from(w)).round() as i32 - 1;
    let accent = pixel(2);
    let track = pixel(gap + 2);
    assert_ne!(track, accent);
    if segmented {
        assert_eq!(pixel(gap), 0);
        assert_eq!(track >> 24, 255);
        let color = meter.parent().unwrap().color();
        for (shift, c) in [(16, color.red()), (8, color.green()), (0, color.blue())] {
            let channel = ((track >> shift) & 255u32) as i32;
            assert!((channel - (c * 255.).round() as i32).abs() <= 1);
        }
    } else {
        assert_eq!(pixel(gap), track);
        assert!((1..255).contains(&(track >> 24)));
    }
}

#[test]
#[ignore = "private GTK display"]
fn independent_sources() {
    adw::init().unwrap();
    let ui = Ui::for_test(Lang::new("fr").unwrap(), |_| true);
    let mut data = frame(&[1, 2, 3, 4]);
    let app = &mut data.snapshot.apps[0];
    let mut second = app.members[0].clone();
    second.id = IdentityId(98);
    second.label = "Studio Monitor".into();
    second.criteria = Some(Criteria {
        app_id: Some("org.monitor".into()),
        name: Some("Monitor".into()),
        binary: Some("monitor".into()),
    });
    let rows = app.open.as_mut().unwrap();
    for row in &mut *rows {
        row.identity = Some(if row.id.0 <= 2 {
            IdentityId(1)
        } else {
            second.id
        });
    }
    rows[2].gain = None;
    rows[3].gain = Some(0.50001);
    rows[3].channels = Some(vec![0.5, 0.]);
    rows[3].mute = Some(true);
    second.last = Some(rows[3].clone());
    second.last_ceiling = Some((OpeningId(4), 1.00001));
    app.members[0].last = Some(rows[1].clone());
    app.members[0].last_ceiling = Some((OpeningId(2), 10.));
    app.members.push(second);
    let (window, home) = display(ui, data.clone());
    named::<gtk::ToggleButton>(&home.root, "home-sources").set_active(true);
    let first = named::<gtk::Box>(&home.root, "source-identity-1");
    let other = named::<gtk::Box>(&home.root, "source-identity-2");
    let field = |name| named::<gtk::Label>(&other, name);
    let text = |name| {
        let label = field(name);
        assert!(label.is_mapped() && label.is_selectable(), "{name}");
        label.text()
    };
    assert_eq!(
        named::<gtk::Label>(&first, "source-openings").text(),
        "nº 1 · nº 2"
    );
    assert_eq!(text("source-openings"), "nº 3 · nº 4");
    assert_eq!(text("source-label"), "Studio Monitor");
    assert_eq!(text("source-name"), "Monitor");
    assert_eq!(text("source-identifier"), "org.monitor");
    assert_eq!(text("source-origin"), "Flux nº 4 · ouvert");
    assert_eq!(text("source-gain"), "0,50001×");
    assert_eq!(text("source-ceiling"), "1,00001×");
    assert!(!field("source-mute").is_mapped() && !field("source-channels").is_mapped());
    assert_eq!(
        walk(&home.root)
            .iter()
            .filter(|w| w.widget_name() == "source-settings")
            .count(),
        1
    );
    for change in 0..3 {
        let mut changed = data.clone();
        let row = &mut changed.snapshot.apps[0].open.as_mut().unwrap()[3];
        match change {
            0 => row.gain = None,
            1 => row.mute = None,
            _ => row.channels = Some(vec![0., 0.5]),
        }
        home.update(Rc::new(changed));
        assert_eq!(text("source-origin"), "Flux nº 4 · ouvert");
        assert_eq!(text("source-mute"), "Activée");
        assert_eq!(text("source-channels"), "0,5 · 0");
    }
    let app = &mut data.snapshot.apps[0];
    let mut closed = app.open.as_mut().unwrap().pop().unwrap();
    app.group = group(&[1, 2, 3]);
    home.update(Rc::new(data.clone()));
    assert_eq!(text("source-openings"), "nº 3");
    assert_eq!(text("source-origin"), "Flux nº 4 · fermé");
    assert_eq!(text("source-channels"), "0,5 · 0");
    assert!(!named::<gtk::Label>(&first, "source-channels").is_mapped());
    closed.identity = None;
    data.snapshot.unattributed = Some(vec![closed]);
    data.snapshot.unattributed_group = group(&[4]);
    home.update(Rc::new(data.clone()));
    assert_eq!(text("source-origin"), "Flux nº 4 · ouvert");
    assert_eq!(text("source-openings"), "nº 3");
    assert_eq!(text("source-mute"), "Activée");
    let mut data = frame(&[1]);
    let app = &mut data.snapshot.apps[0];
    let measured = &mut app.open.as_mut().unwrap()[0];
    measured.gain = Some(0.75);
    measured.ceiling = None;
    measured.mute = None;
    measured.channels = None;
    app.members[0].last = Some(measured.clone());
    app.members[0].last_ceiling = Some((OpeningId(2), 0.));
    home.update(Rc::new(data.clone()));
    let value = |name| named::<gtk::Label>(&first, name);
    assert!(!value("source-origin").is_mapped());
    assert_eq!(value("source-gain").text(), "0,75×");
    assert_eq!(value("source-gain-origin").text(), "Flux nº 1 · ouvert");
    assert_eq!(value("source-ceiling").text(), "0×");
    assert_eq!(value("source-ceiling-origin").text(), "Flux nº 2 · fermé");
    data.snapshot.apps[0].open = None;
    data.snapshot.unattributed = None;
    data.status = Status::Offline;
    home.update(Rc::new(data));
    assert_eq!(
        value("source-gain-origin").text(),
        "Flux nº 1 · activité inconnue"
    );
    assert_eq!(
        value("source-ceiling-origin").text(),
        "Flux nº 2 · activité inconnue"
    );
    assert!(labels(&first).contains(&"Inconnue".to_owned()));
    assert!(labels(&first).contains(&"Inconnus".to_owned()));
    window.destroy();
}

#[test]
#[ignore = "private GTK display"]
fn linked_source_keys_and_visibility() {
    adw::init().unwrap();
    let ui = Ui::for_test(Lang::new("en").unwrap(), |_| true);
    let mut data = frame(&[5]);
    let profile = |name: &str, identity: Option<IdentityId>| Profile {
        key: format!("application.id:{name}"),
        kind: ProfileKind::AppId,
        value: name.into(),
        scope: Some(ProfileScope::Dedicated),
        identity,
        gain: Some(0.99999),
        mute: Some(false),
        channels: Some(vec![0.5, 0.]),
        name: name.into(),
        why: String::new(),
        source: String::new(),
        shared: false,
        linked: identity.is_some(),
        values: ["0.99999×", "Off", "0.5 · 0"].map(String::from),
        search: String::new(),
    };
    data.snapshot.profiles = vec![
        profile("org.z", Some(IdentityId(1))),
        profile("unlinked", None),
        profile("org.a", Some(IdentityId(1))),
    ];
    let (window, home) = display(ui, data.clone());
    named::<gtk::ToggleButton>(&home.root, "home-sources").set_active(true);
    let card = named::<gtk::Box>(&home.root, "source-identity-1");
    let keys = || {
        labels(&card)
            .into_iter()
            .filter(|l| l.starts_with("application.id:"))
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(), ["application.id:org.z", "application.id:org.a"]);
    let key = named::<gtk::Label>(&card, "source-key");
    key.grab_focus();
    key.select_region(0, -1);
    data.snapshot.freshness = Freshness::Stale;
    data.snapshot.profiles.reverse();
    home.update(Rc::new(data.clone()));
    assert_eq!(keys(), ["application.id:org.a", "application.id:org.z"]);
    assert_eq!(key.selection_bounds(), Some((0, 20)));
    assert!(key.has_focus());
    for value in ["0.99999×", "Off", "0.5 · 0"] {
        assert_eq!(labels(&card).iter().filter(|s| *s == value).count(), 2);
    }
    assert_eq!(
        labels(&card)
            .iter()
            .filter(|s| s.contains("Outdated"))
            .count(),
        1
    );
    for (status, failed) in [(Freshness::Current, true), (Freshness::Unknown, false)] {
        data.snapshot.freshness = status;
        data.history_failed = failed;
        home.update(Rc::new(data.clone()));
        assert!(keys().is_empty());
        assert!(
            !labels(&card)
                .iter()
                .any(|s| s == "0.99999×" || s == "No linked saved profile")
        );
        assert!(labels(&card).iter().any(|s| s.contains(if failed {
            "Settings hidden"
        } else {
            "No complete scan"
        })));
    }
    window.destroy();
}

#[test]
#[ignore = "private GTK display"]
fn source_report_copy_and_return() {
    adw::init().unwrap();
    let ui = Ui::for_test(Lang::new("fr").unwrap(), |_| true);
    let mut data = frame(&[5]);
    let (window, home) = display(ui, data.clone());
    let app: gtk::Box = named(&home.root, "home-card-10");
    let sources: gtk::ToggleButton = named(&app, "home-sources");
    sources.set_active(true);
    let preview: gtk::Button = named(&app, "source-report");
    preview.grab_focus();
    let clipboard = preview.clipboard();
    clipboard.set_text("untouched");
    let copied = || {
        glib::MainContext::default()
            .block_on(clipboard.read_text_future())
            .unwrap()
            .unwrap()
    };
    preview.emit_clicked();
    settle();
    let dialog = gtk::Window::list_toplevels()
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Window>().ok().filter(|w| w.is_modal()))
        .unwrap();
    let report: gtk::TextView = named(&dialog, "home-report");
    assert!(report.is_mapped() && !report.is_editable() && report.has_focus());
    assert_eq!(copied(), "untouched");
    let buffer = report.buffer();
    buffer.select_range(&buffer.iter_at_offset(14), &buffer.iter_at_offset(19));
    buffer.copy_clipboard(&clipboard);
    assert_eq!(copied(), "radio");
    data.snapshot.apps[0].details = "Nouveau · Identifiant = radio".into();

    home.update(Rc::new(data.clone()));
    assert!(app.get_visible() && sources.is_active());
    let (a, b) = buffer.selection_bounds().unwrap();
    assert_eq!((a.offset(), b.offset()), (24, 29));
    named::<gtk::Button>(&dialog, "report-copy").emit_clicked();
    assert_eq!(copied(), data.snapshot.apps[0].details);
    // Changing the ceiling shifts both identical channel lines. Keep the
    // selected occurrence and the direction of the keyboard selection.
    let line = "Canaux  1 · 1";
    let report = |ceiling: &str| {
        format!("Plafond {ceiling}\n{line}\nDernière mesure\n{line}\nDernier plafond {ceiling}")
    };
    data.snapshot.apps[0].details = report("10×");
    home.update(Rc::new(data.clone()));
    // Let GTK process the loss of the previous primary selection before
    // the user selects a line in this completely different report.
    settle();
    assert!(buffer.selection_bounds().is_none());
    let start = buffer.iter_at_line(3).unwrap();
    let mut end = start;
    end.forward_to_line_end();
    buffer.select_range(&end, &start);
    settle();
    let (a, b) = buffer.selection_bounds().expect("selection before refresh");
    assert_eq!(a.line(), 3);
    assert_eq!(buffer.text(&a, &b, true), line);
    assert_eq!(buffer.cursor_position(), b.offset());
    data.snapshot.apps[0].details = report("0,75×");
    home.update(Rc::new(data));
    settle();
    let (a, b) = buffer.selection_bounds().expect("selection after refresh");
    assert_eq!(a.line(), 3);
    assert_eq!(buffer.text(&a, &b, true), line);
    assert_eq!(buffer.cursor_position(), b.offset());
    buffer.copy_clipboard(&clipboard);
    assert_eq!(copied(), line);
    named::<gtk::Button>(&dialog, "report-back").emit_clicked();
    settle();
    assert!(
        !dialog.is_visible()
            && gtk::prelude::RootExt::focus(&window) == Some(preview.clone().upcast())
    );
    assert!(sources.is_active());

    window.destroy();
}

#[test]
#[ignore = "private GTK display"]
fn playback_details() {
    adw::init().unwrap();
    let ui = Ui::for_test(Lang::new("en").unwrap(), |_| true);
    let mut data = frame(&[28, 34]);
    let app = &mut data.snapshot.apps[0];
    let rows = app.open.as_mut().unwrap();
    rows[0].gain = Some(0.50001);
    rows[0].ceiling = Some(0.999999);
    rows[0].channels = Some(vec![0.5, 0.]);
    rows[1].gain = Some(0.0000000123456789);
    rows[1].ceiling = Some(0.);
    let m = &mut app.group.measurements;
    m[0].gain_text = "0.5×".into();
    m[0].ceiling_text = "<1×".into();
    m[0].cells[..6].clone_from_slice(
        &["0.50001×", "0.999999×", "Off", "0", "0.5", "0.5 · 0"].map(str::to_owned),
    );
    m[0].channel_detail = "Positions · FR · FL".into();
    m[1].gain_text = "1.235e-8×".into();
    m[1].cells[0] = "0.0000000123456789×".into();
    m[1].ceiling_text = "0×".into();
    m[1].cells[1] = "0×".into();
    let (window, home) = display(ui, data.clone());
    let first: gtk::Box = named(&home.root, "playback-28");
    let second: gtk::Box = named(&home.root, "playback-34");
    let field = |name| named::<gtk::Label>(&first, name);
    let details: gtk::ToggleButton = named(&first, "stream-details");
    let other: gtk::ToggleButton = named(&second, "stream-details");
    let note: gtk::Label = named(
        &named::<gtk::Box>(&home.root, "home-card-10"),
        "detail-note",
    );
    assert!(!note.is_mapped());
    details.set_active(true);
    other.set_active(true);
    assert!(note.is_mapped());
    assert!(field("stream-state").is_selectable());
    for (key, text) in [
        ("stream-gain", "0.5×"),
        ("detail-gain", "Gain · 0.50001×"),
        ("detail-ceiling", "Ceiling · 0.999999×"),
        ("channel-first", "Left · Ch. 2 · 0"),
        ("channel-second", "Right · Ch. 1 · 0.5"),
    ] {
        let label = field(key);
        assert!(label.is_mapped() && label.is_selectable());
        assert_eq!(label.text(), text);
    }
    assert!(!field("detail-received").is_mapped());
    assert!(labels(&second).contains(&"Gain · 0.0000000123456789×".into()));
    assert!(!named::<gtk::Label>(&second, "detail-ceiling").is_mapped());
    assert!(labels(&second).contains(&"Ch. 1 · 1".into()));

    named::<gtk::ToggleButton>(&home.root, "compare-now").set_active(true);
    assert!(!field("detail-gain").is_mapped() && !field("detail-ceiling").is_mapped());
    assert_eq!(field("compare-gain").text(), "0.50001×");
    assert_eq!(field("compare-ceiling").text(), "0.999999×");
    assert!(field("compare-mute").is_selectable());
    named::<gtk::ToggleButton>(&home.root, "show-streams").set_active(true);
    assert!(field("detail-gain").is_mapped());
    let long = vec![0.1234567891234567, 0.00000000000012345678];
    data.snapshot.apps[0].group.measurements[0].cells[5] =
        "0.1234567891234567 · 0.00000000000012345678".into();
    data.snapshot.apps[0].open.as_mut().unwrap()[0].channels = Some(long);
    home.update(Rc::new(data.clone()));
    window.set_default_size(420, 800);
    let received = field("detail-received");
    wait_for(|| received.is_mapped());
    assert_eq!(
        received.text(),
        "Received levels  0.1234567891234567 · 0.00000000000012345678"
    );
    assert_eq!(field("channel-first").text(), "Left · Ch. 2");
    assert_eq!(field("channel-second").text(), "Right · Ch. 1");
    assert!(received.is_selectable());
    received.grab_focus();
    settle();
    received.select_region(17, 22);
    settle();
    window.set_default_size(1950, 960);
    settle();
    assert!(received.is_mapped() && received.has_focus());
    assert_eq!(received.selection_bounds(), Some((17, 22)));
    received.select_region(0, 0);
    wait_for(|| !received.is_mapped());
    assert!(field("channel-first").has_focus());
    assert!(field("channel-first").selection_bounds().is_none());
    assert_eq!(
        field("channel-second").text(),
        "Right · Ch. 1 · 0.1234567891234567"
    );
    for (levels, text) in [
        (Some(vec![0.5]), "0.5"),
        (Some(vec![1., 0.5, 0., 0.123456]), "1 · 0.5 · 0 · 0.123456"),
        (None, "Channels unknown"),
    ] {
        let app = &mut data.snapshot.apps[0];
        app.open.as_mut().unwrap()[0].channels = levels;
        app.group.measurements[0].known[3] = false;
        app.group.measurements[0].cells[5] = text.into();
        home.update(Rc::new(data.clone()));
        assert!(received.is_mapped());
        assert_eq!(received.text(), text);
        assert!(!field("channel-first").is_mapped());
    }
    details.set_active(false);
    assert!(note.is_mapped());
    other.set_active(false);
    assert!(!note.is_mapped());
    window.destroy();
}
