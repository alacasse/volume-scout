//! Run each ignored case in a fresh process on the private display.
use super::*;
use crate::{
    common::{palette, selection_bounds, terminal},
    window::Page,
};
use gtk::gdk;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::Instant,
};
use wire::{Action, AppId, OpeningId, Request, Update};

fn settle() {
    let main = glib::MainLoop::new(None, false);
    let done = main.clone();
    glib::timeout_add_local_once(Duration::from_millis(160), move || done.quit());
    main.run();
}

fn start(demo: bool, id: &str) -> (Rc<Panel>, BufReader<UnixStream>) {
    start_with_language(demo, id, "system")
}

fn start_with_language(demo: bool, id: &str, choice: &str) -> (Rc<Panel>, BufReader<UnixStream>) {
    adw::init().unwrap();
    let app = application().unwrap();
    let mut startup: wire::Startup = serde_json::from_str(
        r#"{
        "appearance":"system","language":"system","lang":"en","editable":true,
        "languages":[{"id":"en","name":"English"},{"id":"fr","name":"Français"}],
        "version":"1.2.3","license":"MIT","error":null
    }"#,
    )
    .unwrap();
    startup.lang = id.into();
    startup.language = choice.into();
    let (local, peer) = UnixStream::pair().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let session = session::Session::connect(
        startup,
        demo,
        BufReader::new(local.try_clone().unwrap()),
        local,
    )
    .unwrap();
    let panel = Panel::new(&app, session, i18n::Lang::new(id).unwrap());
    panel.window.present();
    settle();
    (panel, BufReader::new(peer))
}

fn frame() -> Update {
    serde_json::from_str(r#"{
        "status":"ready","status_text":"Ready","status_detail":"Details","warnings":"","startup_errors":"",
        "history_failed":false,"profile_warning":false,"editable":true,"saves":0,"save_error":null,
        "scanning":false,"can_add_studio":true,"scan_status":"","recent":[],
        "snapshot":{"freshness":"unknown","apps":[],"history":[],"profiles":[],
            "unattributed_group":{"opening_terms":[],"summary":"","differences":"",
                "highlights":[],"search":"","orders":[],"identical":[],"measurements":[],
                "titles":["","","","","","","",""]}}
    }"#).unwrap()
}

fn update(panel: &Panel, frame: &Update) {
    panel.session.borrow_mut().frame = Some(Rc::new(frame.clone()));
    panel.updated();
}

fn request(peer: &mut BufReader<UnixStream>) -> Request {
    let mut text = String::new();
    peer.read_line(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn find<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>, name: &str) -> Option<T> {
    let mut child = root.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if (name.is_empty() || widget.widget_name() == name) && widget.is::<T>() {
            return widget.downcast().ok();
        }
        if let Some(found) = find(&widget, name) {
            return Some(found);
        }
    }
    None
}

fn journal() -> Intent {
    Intent::Journal(Journal {
        app_id: AppId(4),
        name: "Zen".into(),
        opening: Some(OpeningId(11)),
    })
}

#[test]
#[ignore = "private GTK display"]
fn navigation_and_diagnostics() {
    let (panel, mut peer) = start(true, "fr");
    let ui = &panel.ui;
    ui.send(Intent::Profiles);
    ui.send(journal());
    settle();
    assert_eq!(panel.page.get(), Page::Home);
    let origin = find::<gtk::ToggleButton>(&panel.home.root(), "home-main").unwrap();
    origin.grab_focus();
    let mut data = frame();
    data.warnings = "file\0name".into();
    data.profile_diagnostic = Some("Skipped".into());
    data.profile_warning = true;
    update(&panel, &data);
    settle();
    assert_eq!(panel.page.get(), Page::History);
    assert_eq!(
        RootExt::focus(&panel.window).as_ref(),
        Some(panel.nav.back.upcast_ref())
    );
    assert_eq!(panel.errors.text.text(), "file�name");
    assert!(panel.errors.text.is_selectable());
    assert!(panel.profile.row.has_css_class("vs-amber"));
    assert!(panel.stack.is_sensitive());
    let alt = gdk::ModifierType::ALT_MASK;
    assert!(navigation::navigate_key(ui, gdk::Key::Left, alt));
    settle();
    assert_eq!(
        RootExt::focus(&panel.window).as_ref(),
        Some(origin.upcast_ref())
    );
    assert!(!navigation::navigate_key(ui, gdk::Key::Left, alt));
    for (key, page) in [
        (gdk::Key::_2, Page::History),
        (gdk::Key::_3, Page::Profiles),
        (gdk::Key::_1, Page::Home),
    ] {
        assert!(navigation::navigate_key(
            ui,
            key,
            gdk::ModifierType::CONTROL_MASK
        ));
        settle();
        assert_eq!(panel.page.get(), page);
    }
    ui.send(journal());
    settle();
    panel.nav.tabs[1].emit_clicked();
    settle();
    assert!(!panel.nav.back.is_visible());
    assert_eq!(panel.page.get(), Page::History);
    data.profile_warning = false;
    data.editable = false;
    update(&panel, &data);
    assert!(panel.profile.row.has_css_class("vs-failure"));
    assert!(!ui.send(Intent::Favorite(AppId(7), true)));
    update(&panel, &frame());
    assert!(!panel.notices.is_visible());
    assert!(ui.send(Intent::Favorite(AppId(7), true)));
    update(&panel, &frame());
    assert!(!ui.send(Intent::Favorite(AppId(7), false)));
    assert_eq!(panel.nav.subtitle.text(), "Enregistrement des favoris…");
    assert_eq!(
        request(&mut peer),
        Request::Favorite {
            v: 1,
            app: AppId(7),
            value: true
        }
    );
    drop(peer);
    wait_for(&panel, || panel.session.borrow().failed.is_some());
    assert!(
        panel
            .errors
            .text
            .text()
            .contains("La session du panneau est interrompue ou incompatible.")
    );
    assert!(!panel.stack.is_sensitive());
    assert!(panel.nav.tabs.iter().all(|tab| !tab.is_sensitive()));
    assert!(!ui.send(Intent::Refresh));
    panel.window.destroy();
}

#[test]
#[ignore = "private GTK display"]
fn first_settings_visit_preserves_keyboard_intent() {
    let (panel, _peer) = start(true, "fr");
    let mut data = frame();
    update(&panel, &data);
    settle();
    let refresh = find::<gtk::Button>(&panel.stack, "profiles-refresh").unwrap();
    assert!(!refresh.is_sensitive());
    let key = |k| {
        assert!(navigation::navigate_key(
            &panel.ui,
            k,
            gdk::ModifierType::CONTROL_MASK
        ));
        settle();
    };
    key(gdk::Key::_3);
    let focus = RootExt::focus(&panel.window).unwrap();
    assert!(
        focus.is::<gtk::ScrolledWindow>(),
        "unexpected first focus {focus:?}"
    );
    assert!(refresh.is_sensitive());
    refresh.grab_focus();
    update(&panel, &data);
    assert!(refresh.has_focus());
    key(gdk::Key::_1);
    data.scanning = true;
    update(&panel, &data);
    assert!(!refresh.is_sensitive());
    panel.window.destroy();
}

fn wait_for(panel: &Panel, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
        panel.tick();
    }
}

#[test]
#[ignore = "private GTK display"]
fn measured_navigation_and_palette() {
    let (panel, _peer) = start(true, "fr");
    let mut data = frame();
    data.warnings = "Read only".into();
    update(&panel, &data);
    let captions = panel.nav.tabs.each_ref().map(|button| {
        button
            .child()
            .unwrap()
            .last_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
    });
    let title = captions[0].text();
    panel.window.set_visible(false);
    captions[0].set_text("Example long translated name for the first page of this application");
    let nav = panel.nav.tabs[0].parent().unwrap().parent().unwrap();
    let width = common::natural(&nav);
    panel.window.present();
    for delta in [-40, 50, -40] {
        panel.window.set_default_size(width + delta, 600);
        settle();
        assert_eq!(panel.nav.header.has_css_class("vs-compact"), delta < 0);
        assert_eq!(captions[0].layout().line_count(), 1);
    }
    captions[0].set_text(&title);
    panel.window.set_default_size(370, 710);
    settle();
    panel
        .nav
        .header
        .settings()
        .set_gtk_font_name(Some("Adwaita Sans 16.5"));
    settle();
    assert!(panel.window.surface().unwrap().width() <= 370);
    assert_eq!(
        captions.each_ref().map(|text| text.layout().line_count()),
        [1, 1, 2]
    );
    panel.ui.send(journal());
    settle();
    let text = &panel.errors.text;
    text.grab_focus();
    text.select_region(1, 5);
    let range = selection_bounds(text);
    panel.nav.tabs[1].grab_focus();
    text.select_region(0, 0);
    // Process the X11 selection-clear event from the deliberate deselection
    // before starting the independent palette-change scenario.
    settle();
    common::restore_focus(text, range);
    assert_eq!(selection_bounds(text), Some((1, 5)));
    settle();
    assert_eq!(selection_bounds(text), Some((1, 5)));
    let geometry = || {
        panel
            .nav
            .tabs
            .each_ref()
            .map(|tab| (tab.width(), tab.height()))
    };
    let initial = geometry();
    for (dark, hc, segmented) in [
        (false, false, false),
        (true, false, false),
        (true, false, true),
        (false, true, true),
        (true, true, false),
    ] {
        palette(&panel.root, dark, hc);
        terminal(&panel.root, segmented);
        settle();
        assert_eq!(panel.root.has_css_class("vs-dark"), dark);
        assert_eq!(panel.root.has_css_class("vs-high-contrast"), hc);
        assert_eq!(panel.ui.segmented(), segmented);
        assert_eq!(geometry(), initial);
        assert_eq!(panel.page.get(), Page::History);
        assert!(panel.nav.back.is_visible());
        assert_eq!(
            RootExt::focus(&panel.window).as_ref(),
            Some(text.upcast_ref())
        );
        assert_eq!(selection_bounds(text), Some((1, 5)));
    }
    panel.window.destroy();
}

fn open(panel: &Panel, name: &str) -> gtk::Widget {
    WidgetExt::activate_action(&panel.window, &format!("win.{name}"), None).unwrap();
    settle();
    panel.dialogs.active.borrow().clone().unwrap()
}

fn close(dialog: &gtk::Widget) {
    if let Some(window) = dialog.downcast_ref::<gtk::Window>() {
        window.close();
    }
    #[cfg(feature = "adw-1-5")]
    if let Some(sheet) = dialog.downcast_ref::<adw::Dialog>() {
        sheet.close();
    }
    for _ in 0..3 {
        settle();
    }
}

#[test]
#[ignore = "private GTK display"]
fn dialogs_and_identity() {
    let (panel, _peer) = start(true, "en");
    let app = panel.window.application().unwrap();
    assert_eq!(app.application_id().as_deref(), Some(APP_ID));
    assert!(app.flags().contains(gio::ApplicationFlags::NON_UNIQUE));
    assert_eq!(gtk::Window::default_icon_name().as_deref(), Some(APP_ID));
    let theme = gtk::IconTheme::for_display(&WidgetExt::display(&panel.window));
    let icon = theme.lookup_icon(
        APP_ID,
        &[],
        128,
        1,
        gtk::TextDirection::None,
        gtk::IconLookupFlags::empty(),
    );
    assert!(
        icon.file()
            .unwrap()
            .uri()
            .ends_with("icons/hicolor/scalable/apps/io.github.alacasse.VolumeScout.svg")
    );
    for name in ["preferences", "shortcuts", "about"] {
        let dialog = open(&panel, name);
        if let Some(window) = dialog.downcast_ref::<gtk::Window>() {
            assert!(window.is_modal());
        }
        if name == "about" {
            assert_eq!(dialog.property::<String>("application-icon"), APP_ID);
            assert_eq!(dialog.property::<String>("version"), "1.2.3");
            assert_eq!(
                dialog.property::<gtk::License>("license-type"),
                gtk::License::MitX11
            );
        } else if name == "preferences" {
            let rows = panel.dialogs.rows.borrow().clone().unwrap();
            rows.language.set_selected(2);
            for (i, scheme) in [
                (1, adw::ColorScheme::ForceLight),
                (2, adw::ColorScheme::ForceDark),
                (0, adw::ColorScheme::Default),
            ] {
                rows.appearance.set_selected(i);
                assert_eq!(adw::StyleManager::default().color_scheme(), scheme);
                assert_eq!(panel.session.borrow().language, "fr");
                assert_eq!(panel.ui.tr.id(), "en");
            }
            assert!(panel.session.borrow().poll_due());
            assert!(panel.dialogs.restart.borrow().is_none());
        }
        close(&dialog);
        assert!(!panel.dialogs.opened());
    }
    panel.window.destroy();
}

fn reply(peer: &mut BufReader<UnixStream>, change: impl FnOnce(&mut wire::Reply)) {
    let mut reply = wire::Reply {
        v: 1,
        lang: "en".into(),
        demo: false,
        ok: true,
        error: None,
        quit: false,
        pending: false,
        update: None,
        next_lang: None,
    };
    change(&mut reply);
    writeln!(peer.get_mut(), "{}", serde_json::to_string(&reply).unwrap()).unwrap();
}

#[test]
#[ignore = "private GTK display"]
fn refresh_button_tracks_the_session_across_navigation() {
    let (panel, mut peer) = start(false, "en");
    update(&panel, &frame());
    let key = |key| {
        assert!(navigation::navigate_key(
            &panel.ui,
            key,
            gdk::ModifierType::CONTROL_MASK
        ));
        settle();
    };
    key(gdk::Key::_3);
    let button = find::<gtk::Button>(&panel.stack, "profiles-refresh").unwrap();
    assert!(button.is_sensitive());
    let poll = Request::Poll { v: 1 };
    panel.tick();
    assert_eq!(request(&mut peer), poll);
    button.emit_clicked();
    assert!(!button.is_sensitive());
    let mut previous = frame();
    previous.scan_status = "Earlier poll".into();
    reply(&mut peer, |r| r.update = Some(previous));
    wait_for(&panel, || {
        panel.session.borrow().frame.as_ref().unwrap().scan_status == "Earlier poll"
    });
    assert!(!button.is_sensitive());
    assert_eq!(request(&mut peer), Request::Refresh { v: 1 });
    reply(&mut peer, |_| {});
    // Use the preferences acknowledgement as a barrier after the null reply.
    assert!(panel.session.borrow_mut().choose("light", "system"));
    assert!(matches!(request(&mut peer), Request::Preferences { .. }));
    reply(&mut peer, |r| r.next_lang = Some("en".into()));
    wait_for(&panel, || !panel.session.borrow().pending());
    key(gdk::Key::_1);
    key(gdk::Key::_3);
    assert!(!button.is_sensitive());
    button.emit_clicked();
    assert_eq!(request(&mut peer), poll);
    let mut busy = frame();
    busy.scanning = true;
    reply(&mut peer, |r| r.update = Some(busy));
    wait_for(&panel, || {
        panel.session.borrow().frame.as_ref().unwrap().scanning
    });
    assert!(!button.is_sensitive());
    assert_eq!(request(&mut peer), poll);
    let mut done = frame();
    done.profile_diagnostic = Some("Read failed".into());
    reply(&mut peer, |r| r.update = Some(done));
    wait_for(&panel, || button.is_sensitive());
    assert_eq!(panel.profile.text.text(), "Read failed");

    assert_eq!(request(&mut peer), poll);
    button.emit_clicked();
    reply(&mut peer, |_| {});
    assert_eq!(request(&mut peer), Request::Refresh { v: 1 });
    reply(&mut peer, |r| {
        r.ok = false;
        r.error = Some("Rejected".into());
    });
    wait_for(&panel, || panel.errors.text.text() == "Rejected");
    settle();
    assert!(button.is_sensitive());
    assert_eq!(panel.errors.text.text(), "Rejected");
    assert_eq!(panel.profile.text.text(), "Read failed");
    panel.window.destroy();
}

#[test]
#[ignore = "private GTK display"]
fn unavailable_language_rollback() {
    let (panel, mut peer) = start_with_language(false, "en", "zz");
    let dialog = open(&panel, "preferences");
    let rows = panel.dialogs.rows.borrow().clone().unwrap();
    assert_eq!(rows.language.selected(), 3);
    rows.language.set_selected(2);
    assert!(matches!(request(&mut peer),Request::Preferences{language,..} if language=="fr"));
    close(&dialog);
    open(&panel, "preferences");
    let rows = panel.dialogs.rows.borrow().clone().unwrap();
    assert_eq!(rows.language.selected(), 2);
    reply(&mut peer, |r| {
        r.ok = false;
        r.error = Some("Conflict".into());
    });
    wait_for(&panel, || !panel.session.borrow().pending());
    assert_eq!(rows.language.selected(), 3);
    assert_eq!(
        rows.language
            .selected_item()
            .and_downcast::<gtk::StringObject>()
            .unwrap()
            .string(),
        "Unavailable (zz)"
    );
    assert_eq!(request(&mut peer), Request::Poll { v: 1 });
    reply(&mut peer, |_| {});
    rows.appearance.set_selected(2);
    assert_eq!(
        request(&mut peer),
        Request::Preferences {
            v: 1,
            appearance: "dark".into(),
            language: "zz".into()
        }
    );
    panel.window.destroy();
}

// Exercise the same button signal as a click, synchronously, without giving
// GTK an opportunity to paint an updated alert between receive and click.
fn restart_button(widget: &gtk::Widget) -> Option<gtk::Button> {
    if let Some(button) = widget.downcast_ref::<gtk::Button>()
        && button.label().as_deref() == Some("Restart Now")
    {
        return Some(button.clone());
    }
    let mut child = widget.first_child();
    while let Some(w) = child {
        if let Some(found) = restart_button(&w) {
            return Some(found);
        }
        child = w.next_sibling();
    }
    None
}

fn event(sequence: u64) -> wire::Event {
    let mut event:wire::Event=serde_json::from_str(r##"{
        "received":290,"opening":11,"app":4,"label":"Zen","gain":[0.5,1.0],
        "settings":{"mute":false,"channels":false,"map":false,"tracking":false},
        "record":{"time":"12:00","playback":"#11","title":"Zen","change":"Gain",
            "filters":[true,false,false,false,false,false,false],"details":"Gain","search":"Zen #11"}
    }"##).unwrap();
    event.received = wire::ReceptionId(sequence);
    event.record.time = format!("12:{sequence}");
    event
}

#[test]
#[ignore = "private GTK display"]
fn restart_warning() {
    let (panel, mut peer) = start(false, "en");
    let mut data = frame();
    data.snapshot.history.push(wire::HistoryEntry {
        index: 0,
        title: "Zen".into(),
        key: "Test".into(),
        gain: None,
        mute: None,
        record: event(1).record,
    });
    panel.ui.send(journal());
    update(&panel, &data);
    settle();
    let list = find::<gtk::ListBox>(&panel.stack, "history-list").unwrap();
    let search = find::<gtk::SearchEntry>(&panel.stack, "history-search").unwrap();
    assert_eq!(search.text(), "#11");
    search.set_text("#999");
    settle();
    settle();
    let dialog = open(&panel, "preferences");
    let rows = panel.dialogs.rows.borrow().clone().unwrap();
    rows.language.set_selected(2);
    assert!(panel.dialogs.restart.borrow().is_none());
    assert!(matches!(request(&mut peer),Request::Preferences{language,..} if language=="fr"));
    reply(&mut peer, |r| r.next_lang = Some("fr".into()));
    wait_for(&panel, || panel.dialogs.restart.borrow().is_some());
    settle();
    let alert = panel.dialogs.restart.borrow().clone().unwrap();
    assert_eq!(alert.default_response().as_deref(), Some("later"));
    assert_eq!(alert.close_response(), "later");
    assert!(!alert.body().contains("journal"));
    let button = restart_button(alert.upcast_ref()).unwrap();
    // The first event is hidden by the query. The prompt is already open.
    data.recent = vec![event(290)];
    assert_eq!(request(&mut peer), Request::Poll { v: 1 });
    reply(&mut peer, |r| r.update = Some(data.clone()));
    wait_for(&panel, || alert.body().contains("journal"));
    assert!(list.selected_row().is_none());
    button.emit_clicked();
    assert_eq!(request(&mut peer), Request::Poll { v: 1 });
    reply(&mut peer, |_| {});
    assert_eq!(
        request(&mut peer),
        Request::Restart {
            v: 1,
            warned: false
        }
    );
    reply(&mut peer, |r| r.update = Some(data.clone()));
    wait_for(&panel, || panel.dialogs.restart.borrow().is_some());
    settle();
    settle();
    let confirmation = panel.dialogs.restart.borrow().clone().unwrap();
    assert_ne!(alert, confirmation);
    assert!(confirmation.body().contains("journal"));
    restart_button(confirmation.upcast_ref())
        .unwrap()
        .emit_clicked();
    assert_eq!(request(&mut peer), Request::Poll { v: 1 });
    reply(&mut peer, |_| {});
    assert_eq!(request(&mut peer), Request::Restart { v: 1, warned: true });
    reply(&mut peer, |r| {
        r.ok = false;
        r.error = Some("Could not restart".into());
    });
    wait_for(&panel, || !panel.session.borrow().restarting);
    assert!(panel.window.is_sensitive());
    assert_eq!(panel.session.borrow().language, "fr");
    assert_eq!(panel.ui.tr.id(), "en");
    close(&dialog);
    search.set_text("#11");
    data.recent.insert(0, event(291));
    update(&panel, &data);
    settle();
    settle();
    let gain = find::<gtk::ToggleButton>(&panel.stack, "history-filter-gain").unwrap();
    gain.set_active(true);
    settle();
    list.select_row(Some(&list.row_at_index(1).unwrap()));
    let dialog = open(&panel, "preferences");
    panel.dialogs.offer_restart(&panel);
    settle();
    data.recent.insert(0, event(292));
    update(&panel, &data);
    let alert = panel.dialogs.restart.borrow().clone().unwrap();
    close(alert.upcast_ref());
    close(&dialog);
    assert_eq!(panel.page.get(), Page::History);
    assert_eq!(search.text(), "#11");
    assert!(gain.is_active());
    assert_eq!(list.selected_row().unwrap().index(), 2);
    assert_eq!(request(&mut peer), Request::Poll { v: 1 });
    panel.window.destroy();
}

#[test]
#[ignore = "private GTK display"]
fn demo_controls() {
    let (panel, mut peer) = start(true, "en");
    let demo = panel.demo.as_ref().unwrap();
    let ctrl = gdk::ModifierType::CONTROL_MASK;
    let mut data = frame();
    data.can_add_studio = false;
    update(&panel, &data);
    assert!(!demo.studio.get_visible());
    demo::key_pressed(&panel.ui, gdk::Key::s, ctrl);
    data.can_add_studio = true;
    update(&panel, &data);
    assert!(demo.studio.get_visible());
    demo.menu.popup();
    settle();
    demo.studio.emit_clicked();
    assert!(!demo.studio.get_visible());
    demo::key_pressed(&panel.ui, gdk::Key::s, ctrl);
    let commands = [
        (gdk::Key::e, Action::Zen),
        (gdk::Key::g, Action::Gain),
        (gdk::Key::p, Action::Ceiling),
        (gdk::Key::l, Action::Links),
        (gdk::Key::i, Action::Tracking),
        (gdk::Key::o, Action::Connection),
    ];
    for (key, _) in commands {
        assert!(!demo::key_pressed(
            &panel.ui,
            key,
            gdk::ModifierType::empty()
        ));
        assert!(demo::key_pressed(&panel.ui, key, ctrl));
    }
    for action in std::iter::once(Action::Studio).chain(commands.map(|(_, action)| action)) {
        assert_eq!(request(&mut peer), Request::Demo { v: 1, action });
        writeln!(peer.get_mut(),r#"{{"v":1,"lang":"en","demo":true,"ok":true,"error":null,"quit":false,"pending":false,"update":null}}"#).unwrap();
    }
    let style = find::<gtk::CheckButton>(&demo.menu.popover().unwrap(), "").unwrap();
    style.set_active(true);
    assert!(panel.ui.segmented());
    style.set_active(false);
    assert!(!panel.ui.segmented());
    panel.window.destroy();
}
