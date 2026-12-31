mod fixtures;
mod lookup;

use super::*;
use crate::{
    common,
    wire::{AppId, Freshness, OpeningId},
};
use fixtures::{ID, NAME, sample, setting};
use std::time::{Duration, Instant};

fn opening() -> Lookup {
    Lookup {
        app_id: Some(AppId(3)),
        opening: Some(OpeningId(11)),
    }
}

fn shown(page: &Page) -> Vec<String> {
    page.rows
        .borrow()
        .iter()
        .filter(|row| row.card.get_visible())
        .map(|row| row.profile.key.clone())
        .collect()
}

#[track_caller]
fn wait_for(done: impl Fn() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "GTK did not reach expected state"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn mount(profiles: &Profiles, width: i32, height: i32) -> (gtk::Window, adw::ToolbarView) {
    let root = profiles.0.ui.test_root();
    common::panel_style(&root);
    root.set_content(Some(&profiles.root()));
    let window = gtk::Window::builder()
        .decorated(false)
        .default_width(width)
        .default_height(height)
        .child(&root)
        .build();
    window.present();
    wait_for(|| profiles.0.page.is_mapped() && profiles.0.page.width() > 0);
    (window, root)
}

fn empty_scans(ui: &Ui) {
    for freshness in [Freshness::Unknown, Freshness::Current] {
        for request in [
            None,
            Some(Lookup {
                opening: None,
                ..opening()
            }),
            Some(opening()),
        ] {
            let view = Profiles::new(ui.clone());
            let page = &view.0;
            let mut frame = sample();
            frame.snapshot.freshness = freshness;
            frame.snapshot.profiles.clear();
            let empty = Rc::new(frame);
            view.navigate(request.clone(), empty.clone());
            view.update(empty);
            assert_eq!(page.header.find.get_visible(), request.is_some());
            assert_eq!(page.header.search.get_visible(), request.is_some());
            assert_eq!(
                page.context.missing_key.get_visible(),
                request == Some(opening())
            );
            if request.is_some() {
                assert!(!page.context.reason.get_visible());
            }
            assert!(!page.header.count.get_visible() && !page.columns.get_visible());
            assert!(!page.list.get_visible() && !page.note.get_visible());
            assert_eq!(page.context.card.get_visible(), request.is_some());
            assert!(page.header.refresh.is_sensitive());
            assert_eq!(
                page.header.scan.has_css_class("vs-amber"),
                freshness == Freshness::Unknown
            );
            let frame = Rc::new(sample());
            view.update(frame.clone());
            assert!(page.header.find.get_visible() && page.header.search.get_visible());
            assert!(
                page.header.count.get_visible()
                    && page.list.get_visible()
                    && page.note.get_visible()
            );
            if request == Some(opening()) {
                assert!(page.header.search.text().is_empty());
                assert_eq!(shown(page), [NAME]);
            } else {
                assert_eq!(page.header.search.text(), "");
                assert_eq!(shown(page).len(), 4);
            }
            view.navigate(None, frame);
            assert_eq!(page.header.search.text(), "");
        }
    }
}

fn refresh_states(view: &Profiles, sent: &Cell<usize>) {
    let page = &view.0;
    let header = &page.header;
    let first = page.rows.borrow()[0].card.clone();
    header.refresh.emit_clicked(); // rejected
    assert!(header.refresh.is_sensitive());
    header.refresh.emit_clicked(); // accepted
    header.refresh.emit_clicked();
    assert_eq!(sent.get(), 2);
    assert!(!header.refresh.is_sensitive());
    let mut frame = sample();
    frame.scanning = true;
    frame.scan_status = "Refreshing…".into();
    view.update(Rc::new(frame.clone()));
    assert!(!header.refresh.is_sensitive());
    assert!(header.scan.has_css_class("vs-muted"));
    assert_eq!(header.status.text(), "Refreshing…");
    frame.scanning = false;
    frame.snapshot.freshness = Freshness::Stale;
    frame.profile_diagnostic = Some("Unsupported type".into());
    view.update(Rc::new(frame.clone()));
    assert!(header.refresh.is_sensitive());
    assert!(header.scan.has_css_class("vs-amber"));
    assert_eq!(shown(page).len(), 4);
    frame.snapshot.freshness = Freshness::Current;
    let second = &mut frame.snapshot.profiles[1];
    second.gain = None;
    second.mute = Some(true);
    second.values = ["Unknown", "On", "Unknown"].map(String::from);
    let mut shared = setting("media.role:Notification");
    shared.shared = true;
    shared.source = "Shared · Sender unknown".into();
    shared.mute = None;
    shared.channels = Some(vec![0., 1.]);
    shared.values = ["0×", "Unknown", "0 · 1"].map(String::from);
    frame.snapshot.profiles.push(shared.clone());
    view.update(Rc::new(frame.clone()));
    assert!(header.scan.has_css_class("vs-amber"));
    {
        let rows = page.rows.borrow();
        assert_eq!(rows[0].card, first);
        for (index, icon, label) in [
            (0, "audio-volume-high-symbolic", "Off"),
            (1, "audio-volume-muted-symbolic", "On"),
        ] {
            let row = &rows[index];
            let image = row
                .mute
                .first_child()
                .unwrap()
                .downcast::<gtk::Image>()
                .unwrap();
            assert_eq!(image.icon_name().as_deref(), Some(icon));
            assert_eq!(image.accessible_role(), gtk::AccessibleRole::Presentation);
            assert_eq!(row.values[4].text(), label);
            assert_eq!(row.values[3].next_sibling().is_some(), index == 0);
        }
        let row = rows.last().unwrap();
        assert_eq!(
            row.mute.first_child().as_ref(),
            Some(row.values[4].upcast_ref::<gtk::Widget>())
        );
        for layout in [Layout::Wide, Layout::Stacked, Layout::Vertical] {
            row.arrange(layout);
            assert_eq!(row.values[1].text(), shared.source);
            for (label, value) in row.values[3..].iter().zip(&shared.values) {
                assert_eq!(label.text().as_str(), value);
            }
        }
    }
    frame.profile_diagnostic = None;
    view.update(Rc::new(frame));
    assert!(header.scan.has_css_class("vs-accent"));
}

fn zen(view: &Profiles) {
    const ZEN: &str = "application.name:Zen";
    const APP: &str = "application.id:app.zen_browser.zen";
    let mut frame = sample();
    let app = &mut frame.snapshot.apps[0];
    app.origin.title = "From Zen".into();
    app.origin.multiple = false;
    app.origin.keys = vec![ZEN.into(), APP.into()];
    app.origin.initial_query = ZEN.into();
    app.origin.exact_reasons = [
        (ZEN.into(), "Same name".into()),
        (APP.into(), "Same ID".into()),
    ]
    .into();
    let mut media = setting("media.name:Zen");
    media.gain = None;
    media.channels = Some(vec![0., 1.]);
    media.values = ["Unknown", "Unknown", "0 · 1"].map(String::from);
    media.mute = None;
    let page = &view.0;
    for (before, name, id) in [(true, 0.25, 0.5), (false, 0.75, 0.)] {
        frame.snapshot.profiles = vec![setting(ZEN), setting(APP), media.clone()];
        frame.snapshot.profiles[0].channels = Some(vec![1., 0.5]);
        frame.snapshot.profiles[0].values[2] = "1 · 0.5".into();
        frame.snapshot.profiles[1].mute = None;
        frame.snapshot.profiles[1].values[1] = "Unknown".into();
        for (profile, amount) in frame.snapshot.profiles.iter_mut().zip([name, id]) {
            profile.gain = Some(amount);
            profile.values[0] = format!("{amount}×");
        }
        view.update(Rc::new(frame.clone()));
        if before {
            view.navigate(
                Some(Lookup {
                    opening: None,
                    ..opening()
                }),
                Rc::new(frame.clone()),
            );
        } else {
            assert_eq!(shown(page), [APP]);
        }
        for (index, expected, amount) in [(0, ZEN, name), (1, APP, id)] {
            page.context.buttons.borrow()[index].1.emit_clicked();
            assert_eq!(shown(page), [expected]);
            assert!(page.header.search.text().is_empty());
            assert_eq!(page.context.active.borrow().as_deref(), Some(expected));
            assert_eq!(
                page.rows.borrow()[index].values[3].text(),
                format!("{amount}×")
            );
        }
    }
    let entry = &page.header.search;
    entry.set_text(" ZÉN ");
    assert!(page.context.active.borrow().is_none());
    assert!(
        page.context
            .buttons
            .borrow()
            .iter()
            .all(|(_, button)| !button.is_active())
    );
    assert!(page.hint.text().contains("does not prove"));
    assert_eq!(shown(page), [ZEN, APP, "media.name:Zen"]);
    assert_eq!(page.rows.borrow()[2].values[5].text(), "0 · 1");
    frame
        .snapshot
        .profiles
        .push(setting("application.name:Zen Labs"));
    view.update(Rc::new(frame));
    entry.set_text(ZEN);
    assert_eq!(shown(page), [ZEN, "application.name:Zen Labs"]);
    assert!(page.context.active.borrow().is_none());
    page.context.buttons.borrow()[0].1.emit_clicked();
    assert_eq!(shown(page), [ZEN]);
    assert!(entry.text().is_empty());
    assert_eq!(
        page.hint.text(),
        "Levels follow file order. Channel positions are unknown."
    );
    entry.emit_by_name::<()>("stop-search", &[]);
    assert_eq!(shown(page).len(), 4);
    assert!(page.context.active.borrow().is_none());
}

#[test]
#[ignore = "requires an isolated GTK display"]
fn search_and_refresh() {
    gtk::test_synced(|| {
        adw::init().unwrap();
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        let ui = Ui::for_test(Lang::new("en").unwrap(), move |intent| {
            assert!(matches!(intent, Intent::Refresh));
            count.set(count.get() + 1);
            count.get() > 1
        });
        empty_scans(&ui);
        let view = Profiles::new(ui);
        let page = &view.0;
        let entry = &page.header.search;
        let mut frame = sample();
        view.update(Rc::new(frame.clone()));
        refresh_states(&view, &sent);
        view.update(Rc::new(frame.clone()));
        let (window, _root) = mount(&view, 620, 270);
        entry.set_text("tele");
        assert_eq!(shown(page).len(), 3);
        let position = page.scroll.vadjustment();
        wait_for(|| position.upper() - position.page_size() > 50.0);
        entry.grab_focus();
        entry.select_region(1, 3);
        settle();
        position.set_value(45.);
        view.remember_focus();
        view.navigate(Some(opening()), Rc::new(frame.clone()));
        assert_ne!(page.scroll.vadjustment(), position);
        assert_eq!(shown(page), [NAME]);
        assert_eq!(page.context.buttons.borrow().len(), 2);
        page.context.buttons.borrow()[1].1.emit_clicked();
        assert_eq!(shown(page), [ID]);
        assert_eq!(page.context.reason.text(), "Same ID");
        page.context.all.emit_clicked();
        assert!(entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN));
        assert_eq!(shown(page).len(), 4);
        assert_eq!(page.context.reason.text(), "Free search");
        wait_for(|| page.context.card.is_mapped() && page.context.card.width() > 0);
        view.navigate(None, Rc::new(frame.clone()));
        view.restore_focus();
        wait_for(|| !page.context.card.is_mapped() && page.scroll.vadjustment() == position);
        settle();
        assert_eq!(position.value(), 45.);
        assert_eq!(entry.text(), "tele");
        assert_eq!(entry.selection_bounds(), Some((1, 3)));
        assert!(entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN));
        assert_eq!(shown(page).len(), 3);
        // The same row can stay focused across a direct return while
        // the user selects a different substring in the lookup.
        let key = page.rows.borrow()[0].values[2].clone();
        assert!(key.grab_focus());
        settle();
        key.select_region(0, 5);
        settle();
        view.remember_focus();
        view.navigate(Some(opening()), Rc::new(frame.clone()));
        key.select_region(6, 9);
        settle();
        assert_eq!(key.selection_bounds(), Some((6, 9)));
        view.navigate(None, Rc::new(frame.clone()));
        view.restore_focus();
        settle();
        assert!(key.has_focus());
        assert_eq!(key.selection_bounds(), Some((0, 5)));
        view.navigate(Some(opening()), Rc::new(frame.clone()));
        frame.snapshot.profiles.remove(0);
        let app = &mut frame.snapshot.apps[0];
        let origin = app.open.as_mut().unwrap()[0].origin.as_mut().unwrap();
        origin.initial_query = ID.into();
        origin
            .exact_reasons
            .insert(NAME.into(), "No exact match".into());
        view.update(Rc::new(frame.clone()));
        assert!(entry.text().is_empty());
        assert!(page.context.buttons.borrow()[0].1.is_active());
        assert_eq!(page.context.reason.text(), "No exact match");
        assert!(shown(page).is_empty());
        assert!(!page.header.count.get_visible());
        let missing = &page.context.missing_key;
        assert!(missing.is_mapped() && missing.is_selectable());
        assert_eq!(missing.text(), NAME);
        assert!(missing.grab_focus());
        settle();
        missing.select_region(0, -1);
        settle();
        assert_copy(&window, missing, NAME);
        entry.grab_focus();
        entry.set_text("unmatched");
        assert!(page.header.count.is_mapped());
        assert_eq!(
            page.header.count.text(),
            "No visible settings match this search."
        );
        assert!(!missing.is_mapped());
        page.context.buttons.borrow()[0].1.emit_clicked();
        frame.snapshot.apps[0].open = Some(vec![]);
        view.update(Rc::new(frame.clone()));
        assert_eq!(entry.text(), "");
        assert!(!page.context.choices.get_visible());
        assert!(page.context.reason.text().contains("No name or ID"));
        assert_eq!(shown(page).len(), 3);
        let mut frame = sample();
        view.update(Rc::new(frame.clone()));
        entry.set_text(" Tele ");
        frame.snapshot.apps.clear();
        view.update(Rc::new(frame.clone()));
        assert_eq!(entry.text(), " Tele ");
        assert_eq!(shown(page).len(), 3);
        assert!(page.context.title.text().contains("unavailable"));
        frame.history_failed = true;
        view.update(Rc::new(frame));
        assert!(shown(page).is_empty());
        assert!(!entry.get_visible());
        assert_eq!(
            page.context.reason.text(),
            "No visible settings to compare."
        );
        zen(&view);
        entry.emit_by_name::<()>("stop-search", &[]);
        assert_eq!(entry.text(), "");
        window.destroy();
    });
}

thread_local! {
    pub(super) static LAST_DRAW: Cell<Option<(f64,bool,f64)>> = const {Cell::new(None)};
}

fn settle() {
    // Wait for allocations on both sides of the queued grid reflow.
    let start = Instant::now();
    wait_for(|| start.elapsed() >= Duration::from_millis(110));
}

fn assert_copy(window: &gtk::Window, key: &gtk::Label, expected: &str) {
    assert_eq!(
        GtkWindowExt::focus(window).as_ref(),
        Some(key.upcast_ref::<gtk::Widget>())
    );
    assert_eq!(
        key.selection_bounds(),
        Some((0, expected.chars().count() as i32))
    );
    let clipboard = key.clipboard();
    clipboard.set_text("previous");
    key.emit_copy_clipboard();
    let copied = glib::MainContext::default()
        .block_on(clipboard.read_text_future())
        .unwrap();
    assert_eq!(copied.as_deref(), Some(expected));
}

fn palette_and_search(
    view: &Profiles,
    window: &gtk::Window,
    root: &adw::ToolbarView,
    frame: Rc<Update>,
) {
    let page = &view.0;
    page.header.search.set_text("tele");
    assert_eq!(page.header.count.text(), "3 réglages visibles");
    view.navigate(Some(opening()), frame.clone());
    wait_for(|| page.columns.is_mapped() && page.columns.width() > 0);
    let key = page.rows.borrow()[0].values[2].clone();
    let parent = key.parent();
    GtkWindowExt::set_focus(window, Some(&key));
    key.select_region(2, 11);
    settle();
    let position = page.scroll.vadjustment();
    position.set_value(position.upper() - position.page_size());
    let offset = position.value();
    assert!(offset > 0.);
    for dark in [false, true] {
        for contrast in [false, true] {
            common::palette(root, dark, contrast);
            for terminal in [true, false] {
                LAST_DRAW.set(None);
                common::terminal(root, terminal);
                wait_for(|| LAST_DRAW.get() == Some((0., terminal, 1.5)));
                assert!(page.columns.is_mapped());
                assert_eq!(key.parent(), parent);
                assert_eq!(
                    GtkWindowExt::focus(window).as_ref(),
                    Some(key.upcast_ref::<gtk::Widget>())
                );
                assert_eq!(key.selection_bounds(), Some((2, 11)));
                assert_eq!(position.value(), offset);
                assert!(page.header.search.text().is_empty());
                assert_eq!(shown(page), [NAME]);
                assert!(page.context.buttons.borrow()[0].1.is_active());
                assert_eq!(page.header.count.text(), "1 réglage visible");
                let hint = page
                    .note
                    .last_child()
                    .unwrap()
                    .downcast::<gtk::Label>()
                    .unwrap();
                assert!(!hint.text().contains("ne suffit pas"));
                assert!(
                    hint.text()
                        .contains("Les niveaux suivent l’ordre du fichier.")
                );
            }
        }
    }
    view.navigate(None, frame);
    assert_eq!(page.header.search.text(), "tele");
    assert_eq!(page.scroll.vadjustment(), page.global_position);
}

fn check_grid(view: &Profiles, window: &gtk::Window, mut frame: Update) {
    let page = &view.0;
    page.header.search.set_text("");
    let labels = page.rows.borrow()[0].values.clone();
    let key = &labels[2];
    GtkWindowExt::set_focus(window, Some(key));
    key.select_region(1, 13);
    for (width, wide) in [(360, false), (1100, true)] {
        window.set_default_size(width, 540);
        wait_for(|| {
            window.width() == width
                && page.columns.is_mapped() == wide
                && page.rows.borrow()[0].captions[0].is_mapped() != wide
        });
        let row = &page.rows.borrow()[0];
        assert_eq!(row.values, labels);
        assert!(
            labels
                .iter()
                .all(|label| label.is_selectable() && label.is_mapped())
        );
        assert_eq!(
            GtkWindowExt::focus(window).as_ref(),
            Some(key.upcast_ref::<gtk::Widget>())
        );
        assert_eq!(key.selection_bounds(), Some((1, 13)));
        assert_eq!(key.text(), NAME);
        assert!(row.about.is_mapped());
        let why = row
            .about
            .popover()
            .unwrap()
            .child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(why.text(), row.profile.why);
    }
    let reading = &mut frame.snapshot.profiles[1];
    reading.gain = Some(1e-30);
    reading.values[0] = format!("0.{}1×", "0".repeat(29));
    view.update(Rc::new(frame));
    wait_for(|| page.rows.borrow()[0].captions[0].is_mapped());
    assert!(!page.columns.is_mapped());
    assert_eq!(page.rows.borrow()[0].values, labels);
    assert_eq!(key.selection_bounds(), Some((1, 13)));
    page.header.search.set_text("tele");
    wait_for(|| page.columns.is_mapped());
}

#[test]
#[ignore = "requires an isolated GTK display"]
fn resize_copy_and_theme() {
    gtk::test_synced(|| {
        adw::init().unwrap();
        gtk::Settings::default()
            .unwrap()
            .set_gtk_font_name(Some("Adwaita Sans 11"));
        let view = Profiles::new(Ui::for_test(Lang::new("fr").unwrap(), |_| false));
        let page = &view.0;
        view.update(Rc::new(sample()));
        let (window, root) = mount(&view, 1100, 270);
        palette_and_search(&view, &window, &root, Rc::new(sample()));
        check_grid(&view, &window, sample());

        const KEY: &str = "application.id:org.ardour.Ardour";
        let mut ardour = setting(KEY);
        ardour.source = "Associé · Ardour".into();
        ardour.linked = true;
        ardour.values = ["1,25×", "Désactivée", "Inconnus"].map(String::from);
        ardour.gain = Some(1.25);
        let mut frame = sample();
        frame.snapshot.profiles.insert(0, ardour);
        view.update(Rc::new(frame));
        page.header.search.set_text("Ardour");
        assert_eq!(shown(page), [KEY]);
        common::palette(&root, false, false);
        wait_for(|| page.columns.is_mapped());
        window.set_default_size(910, 540);
        wait_for(|| window.width() == 910);
        settle();
        assert!(page.columns.is_mapped());
        let settings = window.settings();
        settings.set_gtk_font_name(Some("Adwaita Sans 16.5"));
        wait_for(|| !page.columns.is_mapped());
        let labels = page.rows.borrow()[0].values.clone();
        GtkWindowExt::set_focus(&window, Some(&labels[0]));
        labels[0].select_region(0, -1);
        assert_copy(&window, &labels[0], "org.ardour.Ardour");
        let key = &labels[2];
        GtkWindowExt::set_focus(&window, Some(key));
        key.select_region(0, -1);
        for (width, layout) in [
            (1240, Layout::Wide),
            (680, Layout::Stacked),
            (350, Layout::Vertical),
            (680, Layout::Stacked),
            (1240, Layout::Wide),
        ] {
            window.set_default_size(width, 530);
            wait_for(|| window.width() == width && page.layout.get() == layout);
            settle();
            assert_eq!(page.layout.get(), layout);
            assert_eq!(page.columns.is_mapped(), layout == Layout::Wide);
            assert_eq!(page.rows.borrow()[0].values, labels);
            let adjustment = page.scroll.hadjustment();
            assert_eq!(adjustment.upper(), adjustment.page_size());
            assert_eq!(labels[5].layout().line_count(), 1);
            assert_copy(&window, key, KEY);
        }
        // Cross several thresholds without letting each resize settle.
        for widths in [[680, 1240, 680, 350], [680, 350, 680, 1240]] {
            for width in widths {
                window.set_default_size(width, 530);
                wait_for(|| window.width() == width);
            }
            settle();
            assert_copy(&window, key, KEY);
        }

        // Request focus from *inside* the first actual reflow. Wait only
        // for each change of layout, not for deferred restoration to run.
        let moved = Rc::new(Cell::new(false));
        let action = moved.clone();
        let entry = page.header.search.clone();
        let handler = page.columns.connect_visible_notify(move |columns| {
            if !columns.get_visible() && !action.get() {
                action.set(entry.grab_focus());
            }
        });
        for (width, layout) in [
            (680, Layout::Stacked),
            (350, Layout::Vertical),
            (1240, Layout::Wide),
            (350, Layout::Vertical),
        ] {
            window.set_default_size(width, 400);
            wait_for(|| window.width() == width && page.layout.get() == layout);
            assert!(moved.get());
        }
        page.columns.disconnect(handler);
        settle();
        assert!(
            page.header
                .search
                .state_flags()
                .contains(gtk::StateFlags::FOCUS_WITHIN)
        );
        let bounds = page.header.search.compute_bounds(&page.scroll).unwrap();
        assert!(bounds.y() >= 0. && bounds.y() + bounds.height() <= page.scroll.height() as f32);
        window.destroy();
    });
}
