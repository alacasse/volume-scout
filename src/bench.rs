//! Opt-in Broadway harness only. Inspect mapped labels, never model values.
//! Only the explicit stall command blocks GTK. PipeWire never waits for stdout.
use gtk4::{self as gtk, glib, prelude::*};
use std::{
    io::{self, Write},
    sync::OnceLock,
    thread,
};
static OUTPUT: OnceLock<async_channel::Sender<String>> = OnceLock::new();

pub fn start() -> Option<thread::JoinHandle<()>> {
    if !["VOLUME_SCOUT_BENCH", "SCOUT_ISOLATED"]
        .iter()
        .all(|k| std::env::var(k).as_deref() == Ok("1"))
    {
        return None;
    }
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
pub fn attach(window: &libadwaita::ApplicationWindow) {
    if OUTPUT.get().is_none() {
        return;
    }
    let weak = window.downgrade();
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
        if rx.recv().await.as_deref() == Ok("stall") {
            emit("STALLED".into());
            if rx.recv_blocking().as_deref() == Ok("resume") {
                let _ = rx.recv().await;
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
pub fn report(status: &gtk::Label, list: &gtk::ListBox) {
    if OUTPUT.get().is_none() || !status.is_mapped() {
        return;
    }
    let mut rows = vec![];
    while let Some(row) = list.row_at_index(rows.len() as i32) {
        let Some(group) = row.child() else { return };
        let Some(title) = group.first_child().and_then(read_label) else {
            return;
        };
        let Some(detail) = group.last_child().and_then(read_label) else {
            return;
        };
        rows.push([title, detail]);
    }
    emit(serde_json::json!({"status":status.text().as_str(),"rows":rows}).to_string());
}
