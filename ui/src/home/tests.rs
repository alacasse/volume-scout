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
fn highlights_limit_openings_and_keep_independent_facts() {
    let tr = Lang::new("fr").unwrap();
    let mut group = group(&[]);
    assert_eq!(digest(tr, &group), "");
    for (id, facts) in [
        (3, vec!["en sourdine", "plafond 0×"]),
        (4, vec!["gain nul sans sourdine"]),
        (8, vec!["en sourdine"]),
    ] {
        group.highlights.push(Highlight {
            id: OpeningId(id),
            facts: facts.into_iter().map(str::to_owned).collect(),
        });
    }
    group.differences = "autres".into();
    assert_eq!(
        digest(tr, &group),
        "#3\u{a0}en sourdine, plafond 0×  ·  #4\u{a0}gain nul sans sourdine  ·  et d’autres flux   ·   autres"
    );
    assert_eq!(group.highlights.len(), 3);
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
    let expander = walk(&app)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Expander>().ok())
        .unwrap();
    expander.set_expanded(true);
    let report: gtk::Label = named(&app, "home-report");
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
        assert_eq!(expander.parent().unwrap().get_visible(), open);
    }
    report.select_region(14, 19);
    home.search.set_text("absent");
    home.update(Rc::new(data.clone()));
    assert!(!app.get_visible());
    assert_eq!(empty.text(), "Aucun résultat");
    data.snapshot.apps[0].details = "Nouveau · Identifiant = radio".into();
    home.search.set_text(" STUDIO ");
    home.update(Rc::new(data.clone()));
    assert!(app.get_visible() && sources.is_active());
    assert_eq!(report.selection_bounds(), Some((24, 29)));
    assert!(labels(&app).contains(&"Dernier gain · 0×".to_owned()));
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
fn studio() {
    adw::init().unwrap();
    let mut frames = studio_frames().into_iter();
    let first = frames.next().unwrap();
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
    let released = details(13).downgrade();
    let gauge13 = gauge(&row(13)).downgrade();
    let exact13 = walk(&row(13))
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .find(|label| label.text().starts_with("Gain 1×  ·  Ceiling"))
        .unwrap()
        .downgrade();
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
    for expanded in [true, false, true] {
        details(15).set_active(expanded);
        assert_eq!(
            named::<gtk::Button>(&row(15), "stream-settings").is_mapped(),
            expanded
        );
    }
    isolate.set_active(true);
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
        assert!(text.contains("Channels  1 · 1"));
        match id {
            22 => assert!(text.contains("USB headphones") && text.contains("Link · Active")),
            28 => assert!(text.find("Ch. 2 · 1").unwrap() < text.find("Ch. 1 · 1").unwrap()),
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
