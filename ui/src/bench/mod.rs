//! Test-only GTK driver. The Python supervisor owns the scenarios and
//! compares this trace against pw-dump and the separate worker trace.
mod history;
mod home;
mod selector;

use crate::{session::Session, wire};
use gtk::{Window, prelude::*};
use std::{
    cell::RefCell,
    env,
    fmt::Write,
    fs::{self, File},
    io::{self, BufReader},
    os::unix::fs::FileTypeExt,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
};

fn mapped<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>) -> Vec<T> {
    fn visit<T: IsA<gtk::Widget>>(root: &gtk::Widget, result: &mut Vec<T>) {
        let mut child = root.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.is_mapped() {
                if let Ok(item) = widget.clone().downcast::<T>() {
                    result.push(item);
                }
                visit(&widget, result);
            }
        }
    }
    let mut result = Vec::new();
    visit(root.as_ref(), &mut result);
    result
}

fn optional<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>, name: &str) -> Option<T> {
    let mut matches = mapped::<T>(root)
        .into_iter()
        .filter(|w| w.widget_name() == name);
    let first = matches.next();
    assert!(matches.next().is_none(), "duplicate mapped {name}");
    first
}

fn named<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>, name: &str) -> T {
    optional(root, name).unwrap_or_else(|| panic!("missing mapped {name}"))
}

fn label(root: &impl IsA<gtk::Widget>, name: &str) -> String {
    named::<gtk::Label>(root, name).text().into()
}

struct Driver {
    commands: Receiver<String>,
    held: bool,
}

thread_local! {
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
}

// The production timer calls this after rendering the previous reply,
// only when another poll is eligible. Holding never stops the GTK timer.
pub(crate) fn tick(window: &impl IsA<Window>) -> bool {
    let window = window.as_ref();
    let command = DRIVER.with_borrow_mut(|driver| {
        let driver = driver.as_mut()?;
        let command = driver.commands.try_recv().ok();
        match command.as_deref() {
            Some("hold") => {
                assert!(!driver.held);
                driver.held = true;
            }
            Some("release") => {
                assert!(driver.held);
                driver.held = false;
            }
            Some(_) => assert!(!driver.held),
            None => {}
        }
        Some((command, driver.held))
    });
    let Some((command, held)) = command else {
        return false;
    };
    match command.as_deref() {
        None => {}
        Some("hold") => println!("P1\theld"),
        Some("release") => println!("P1\treleased"),
        Some("quit") => window.close(),
        Some(name)
            if name.starts_with("filter-")
                || matches!(name, "history" | "inspect" | "empty-filters" | "home") =>
        {
            history::command(window, name)
        }
        Some(name) => home::command(window, name),
    }
    held
}

// Read the actual installed frame, including unattributed openings. Never
// consult the backend trace or derive the widget evidence from this frame.
pub(crate) fn applied(frame: &wire::Update) {
    if !DRIVER.with_borrow(Option::is_some) {
        return;
    }
    let data = &frame.snapshot;
    let mut line = format!("P1\tgtk\t{:?}", frame.status);
    for playback in data
        .apps
        .iter()
        .flat_map(|app| app.open.iter().flatten())
        .chain(data.unattributed.iter().flatten())
    {
        let Some(view) = &playback.connections else {
            continue;
        };
        write!(line, "\t{}:{:?}", playback.id, view.coverage).unwrap();
        for dest in &view.destinations {
            for link in &dest.links {
                assert_eq!(link.input.node, dest.node.id);
                write!(
                    line,
                    ";{},{},{},{},{},{},{},{:?},{:?}",
                    link.id[1],
                    link.output.node[1],
                    link.output.id[1],
                    link.output.channel.as_deref().unwrap_or("-"),
                    dest.node.id[1],
                    link.input.id[1],
                    link.input.channel.as_deref().unwrap_or("-"),
                    dest.node.kind,
                    link.state
                )
                .unwrap();
            }
        }
    }
    println!("{line}");
}

fn sandbox(executable: &str) {
    assert_eq!(env::current_exe().unwrap(), Path::new(executable));
    assert_eq!(env::var("PIPEWIRE_RUNTIME_DIR").unwrap(), "/run/relay");
    assert_eq!(env::var("PIPEWIRE_REMOTE").unwrap(), "scout-test");
    assert_eq!(env::var("DISPLAY").unwrap(), ":0");
    assert_eq!(env::var("GDK_BACKEND").unwrap(), "x11");
    assert_eq!(env::var("XDG_CONFIG_HOME").unwrap(), "/inputs/config");
    assert!(!Path::new("/dev/snd").exists());
}

fn pipe(name: &str, write: bool) -> File {
    let fd: u32 = env::var(name).unwrap().parse().unwrap();
    let path = format!("/proc/self/fd/{fd}");
    assert!(fs::metadata(&path).unwrap().file_type().is_fifo());
    File::options()
        .read(!write)
        .write(write)
        .open(path)
        .unwrap()
}

#[test]
#[ignore = "only through the isolated bench launcher"]
fn integrated() {
    sandbox("/ui-test");
    let startup = serde_json::from_str(&env::var("BENCH_STARTUP").unwrap()).unwrap();
    let replies = BufReader::new(pipe("BENCH_REPLY_FD", false));
    let session =
        Session::connect(startup, false, replies, pipe("BENCH_REQUEST_FD", true)).unwrap();
    let (send, commands) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin().lines() {
            if send.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    DRIVER.replace(Some(Driver {
        commands,
        held: false,
    }));
    assert_eq!(crate::run(session), glib::ExitCode::SUCCESS);
    println!("P1\tui-exited");
}

#[test]
#[ignore = "only through the isolated bench launcher with the additional catalog"]
fn selector() {
    sandbox("/ui-qaa-test");
    selector::check();
}
