//! Opt-in Broadway harness only. Inspect mapped labels, never model values.
//! Only the explicit stall command blocks GTK. PipeWire never waits for stdout.
use gtk4::{self as gtk, glib, prelude::*};
use std::{
    cell::RefCell,
    io::{self, Write},
    rc::Rc,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
pub static MODIFIED: AtomicBool = AtomicBool::new(false);
pub static PROCEED: AtomicBool = AtomicBool::new(false);
pub static FINISH: AtomicBool = AtomicBool::new(false);
static CASE: OnceLock<String> = OnceLock::new();
pub fn case() -> &'static str {
    CASE.get().map_or("", String::as_str)
}
static OUTPUT: OnceLock<async_channel::Sender<String>> = OnceLock::new();

pub fn start() -> Option<thread::JoinHandle<()>> {
    if !["VOLUME_SCOUT_BENCH", "SCOUT_ISOLATED"]
        .iter()
        .all(|k| std::env::var(k).as_deref() == Ok("1"))
    {
        return None;
    }
    let _ = CASE.set(crate::local::scenario().unwrap_or_default());
    let (tx, rx) = async_channel::bounded(64);
    OUTPUT.set(tx).ok()?;
    Some(thread::spawn(move || {
        let mut out = io::stdout().lock();
        while let Ok(line) = rx.recv_blocking() {
            if writeln!(out, "{line}").is_err() {
                break;
            }
        }
    }))
}
pub fn finish(worker: Option<thread::JoinHandle<()>>) {
    if let Some(tx) = OUTPUT.get() {
        tx.close();
    }
    if let Some(handle) = worker {
        let _ = handle.join();
    }
}
pub fn emit(line: String) {
    if let Some(tx) = OUTPUT.get() {
        let _ = tx.try_send(line);
    }
}
pub fn attach(
    window: &libadwaita::ApplicationWindow,
    list: &gtk::ListBox,
    cancel: &gtk::Button,
    reconnect: &gtk::Button,
    retry: &gtk::Button,
    dialog: Rc<RefCell<Option<gtk::MessageDialog>>>,
) {
    if OUTPUT.get().is_none() {
        return;
    }
    let weak = window.downgrade();
    let weak_list = list.downgrade();
    let weak_cancel = cancel.downgrade();
    let weak_reconnect = reconnect.downgrade();
    let weak_retry = retry.downgrade();
    let (tx, rx) = async_channel::bounded(1);
    let reader = thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            let end = line == "close";
            if tx.send_blocking(line).is_err() || end {
                break;
            }
        }
    });
    glib::spawn_future_local(async move {
        while let Ok(command) = rx.recv().await {
            match command.as_str() {
                "stall" => {
                    emit("STALLED".into());
                    if rx.recv_blocking().as_deref() != Ok("resume") {
                        break;
                    }
                }
                "proceed" => {
                    PROCEED.store(true, Ordering::Release);
                }
                "modified" => MODIFIED.store(true, Ordering::Release),
                "finish" => {
                    FINISH.store(true, Ordering::Release);
                }
                "cancel" => {
                    if let Some(button) = weak_cancel.upgrade() {
                        button.emit_clicked();
                    }
                }
                "retry" => {
                    if let Some(button) = weak_retry.upgrade()
                        && button.is_mapped()
                        && button.is_sensitive()
                    {
                        button.emit_clicked();
                    }
                }
                "reconnect" => {
                    if let Some(button) = weak_reconnect.upgrade() {
                        button.emit_clicked();
                    }
                }
                "accept" | "decline" | "dismiss" => {
                    let prompt = dialog.borrow().clone();
                    if let Some(prompt) = prompt {
                        prompt.response(if command == "accept" {
                            gtk::ResponseType::Accept
                        } else if command == "decline" {
                            gtk::ResponseType::Cancel
                        } else {
                            gtk::ResponseType::DeleteEvent
                        });
                        emit("RESPONDED".into());
                    } else {
                        emit("NO_DIALOG".into());
                    }
                }
                "inspect" => {
                    if let Some(prompt) = dialog.borrow().as_ref() {
                        emit(serde_json::json!({"dialog": prompt.text().as_deref(), "detail":prompt.secondary_text().as_deref()}).to_string());
                    } else {
                        emit("NO_DIALOG".into());
                    }
                }
                "close" => break,
                command
                    if ["click ", "forget ", "click-live ", "click-row "]
                        .iter()
                        .any(|p| command.starts_with(p)) =>
                {
                    let Some((action, name)) = command.split_once(' ') else {
                        continue;
                    };
                    let mut clicked = false;
                    if let Some(list) = weak_list.upgrade() {
                        let mut index = 0;
                        while let Some(row) = list.row_at_index(index) {
                            let row_index = index;
                            index += 1;
                            let Some(group) = row.child() else { continue };
                            let title = group.first_child().and_then(read_label);
                            let detail = group
                                .first_child()
                                .and_then(|w| w.next_sibling())
                                .and_then(read_label);
                            let matches = match action {
                                "click-row" => name.parse::<i32>().ok() == Some(row_index),
                                "click-live" => detail.is_some_and(|s| {
                                    s.split('·')
                                        .next()
                                        .is_some_and(|s| s.trim().ends_with(&format!("#{name}")))
                                }),
                                _ => title.as_deref() == Some(name),
                            };
                            if !matches {
                                continue;
                            }
                            let mut child = group.first_child();
                            while let Some(widget) = child {
                                child = widget.next_sibling();
                                if let Ok(button) = widget.downcast::<gtk::Button>() {
                                    let expected = if action == "forget" {
                                        "forget"
                                    } else {
                                        "reset"
                                    };
                                    if button.widget_name() == expected
                                        && button.is_mapped()
                                        && button.is_sensitive()
                                    {
                                        button.emit_clicked();
                                        clicked = true;
                                        break;
                                    }
                                }
                            }
                            break;
                        }
                    }
                    emit(if clicked { "CLICKED" } else { "CLICK_REFUSED" }.into());
                }
                _ => {}
            }
        }
        if let Some(window) = weak.upgrade() {
            window.close()
        }
        drop(reader);
    });
}

fn read_label(widget: gtk::Widget) -> Option<String> {
    let label = widget.downcast::<gtk::Label>().ok()?;
    label.is_mapped().then(|| label.text().to_string())
}
pub fn report(status: &gtk::Label, list: &gtk::ListBox, correction: Option<&gtk::Label>) {
    if OUTPUT.get().is_none() || !status.is_mapped() {
        return;
    }
    let mut rows = vec![];
    while let Some(row) = list.row_at_index(rows.len() as i32) {
        let Some(group) = row.child() else { return };
        let Some(title) = group.first_child().and_then(read_label) else {
            return;
        };
        let Some(detail) = group
            .first_child()
            .and_then(|w| w.next_sibling())
            .and_then(read_label)
        else {
            return;
        };
        rows.push([title, detail]);
    }
    emit(serde_json::json!({"status":status.text().as_str(),"rows":rows,"correction":correction.map(|l| l.text().to_string())}).to_string());
}
