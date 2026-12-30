//! Run the real Preferences action against a disposable additional catalog.
use super::{Session, optional, wire};
use adw::prelude::*;
use std::{
    env,
    io::{BufRead, BufReader, Write},
    io::{PipeReader, PipeWriter, pipe},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

#[cfg(feature = "adw-1-5")]
fn preferences(window: &adw::ApplicationWindow) -> Option<(adw::Dialog, String)> {
    let dialog = window.visible_dialog()?;
    let title = dialog.title().to_string();
    Some((dialog, title))
}

#[cfg(not(feature = "adw-1-5"))]
fn preferences(window: &adw::ApplicationWindow) -> Option<(gtk::Window, String)> {
    let dialog = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok())
        .find(|w| w.transient_for().as_ref() == Some(window.upcast_ref()))?;
    let title = dialog.title()?.to_string();
    Some((dialog, title))
}

fn serve(requests: PipeReader, mut peer: PipeWriter, selected: Arc<AtomicBool>) {
    let mut saved = false;
    let mut quit = false;
    for line in BufReader::new(requests).lines() {
        let request: wire::Request = serde_json::from_str(&line.unwrap()).unwrap();
        let mut reply = wire::Reply {
            v: 1,
            lang: "qaa".into(),
            demo: false,
            ok: true,
            error: None,
            pending: false,
            quit: false,
            update: None,
            next_lang: None,
        };
        match request {
            wire::Request::Poll { v: 1 } => {}
            wire::Request::Preferences {
                v: 1,
                appearance,
                language,
            } => {
                assert!(selected.load(Ordering::SeqCst), "save before selection");
                assert!(!saved);
                assert_eq!(appearance, "system");
                assert_eq!(language, "qaa");
                saved = true;
                reply.next_lang = Some(language);
            }
            wire::Request::Quit { v: 1 } => {
                assert!(saved);
                reply.quit = true;
                quit = true;
            }
            unexpected => panic!("unexpected request {unexpected:?}"),
        }
        writeln!(peer, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
        if quit {
            break;
        }
    }
    assert!(quit);
}

pub(super) fn check() {
    let startup: wire::Startup = serde_json::from_str(&env::var("BENCH_STARTUP").unwrap()).unwrap();
    let tr = crate::i18n::Lang::new(&startup.lang).unwrap();
    assert_eq!(
        tr.plural_fmt("{count} event", "{count} events", 2, &[("count", &2)]),
        "pair of 2"
    );
    let extra = startup
        .languages
        .iter()
        .find(|lang| lang.id == "qaa")
        .unwrap()
        .name
        .clone();
    let (requests, writer) = pipe().unwrap();
    let (reader, replies) = pipe().unwrap();
    let session = Session::connect(startup, false, BufReader::new(reader), writer).unwrap();
    let selected = Arc::new(AtomicBool::new(false));
    let gate = selected.clone();
    let responder = thread::spawn(move || serve(requests, replies, gate));
    let mut opened = false;
    glib::timeout_add_local(Duration::from_millis(40), move || {
        let Some(window) = gtk::Window::list_toplevels()
            .into_iter()
            .find_map(|w| w.downcast::<adw::ApplicationWindow>().ok())
        else {
            return glib::ControlFlow::Continue;
        };
        if !opened {
            gtk::prelude::WidgetExt::activate_action(&window, "win.preferences", None).unwrap();
            opened = true;
            return glib::ControlFlow::Continue;
        }
        let Some((dialog, title)) = preferences(&window) else {
            return glib::ControlFlow::Continue;
        };
        let Some(row) = optional::<adw::ComboRow>(&dialog, "language") else {
            return glib::ControlFlow::Continue;
        };
        assert_eq!(title, env::var("BENCH_TITLE").unwrap());
        let model = row.model().unwrap().downcast::<gtk::StringList>().unwrap();
        let index = (0..model.n_items())
            .find(|&i| model.string(i).as_deref() == Some(extra.as_str()))
            .unwrap();
        assert_ne!(row.selected(), index);
        selected.store(true, Ordering::SeqCst);
        row.set_selected(index);
        assert_eq!(row.selected(), index);
        dialog.close();
        window.close();
        glib::ControlFlow::Break
    });
    assert_eq!(crate::run(session), glib::ExitCode::SUCCESS);
    responder.join().unwrap();
    println!("Third language selected in GTK with its own plural rule and long title.");
}
