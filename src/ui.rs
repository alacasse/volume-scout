//! GTK owns the window, localized strings and one cancellable receive task.
use crate::{domain::*, session};
use gettext::Catalog;
use gtk4::{self as gtk, glib};
use libadwaita::{self as adw, prelude::*};
use std::{cell::RefCell, rc::Rc, thread};

fn french<'a>(languages: impl Iterator<Item = &'a str>) -> bool {
    languages
        .take_while(|s| !matches!(*s, "en" | "C"))
        .any(|s| s == "fr")
}
struct Locale {
    catalog: Catalog,
    decimal: String,
}
impl Locale {
    fn load() -> Self {
        let names = glib::language_names();
        let catalog = if french(names.iter().map(|s| s.as_str())) {
            std::fs::File::open("build/locale/fr/LC_MESSAGES/volume-scout.mo")
                .ok()
                .and_then(|file| Catalog::parse(file).ok())
        } else {
            None
        };
        let decimal = num_format::SystemLocale::default()
            .map(|l| l.decimal().to_owned())
            .unwrap_or_else(|_| ".".into());
        Self {
            catalog: catalog.unwrap_or_else(Catalog::empty),
            decimal,
        }
    }
    fn number(&self, n: f64) -> String {
        format!("{n:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .replace('.', &self.decimal)
    }
    fn text(&self, row: &Row) -> (String, String) {
        let tr = |s| self.catalog.gettext(s);
        let title = match (row.shared, row.anonymous) {
            (true, true) => tr("Shared notification"),
            (false, true) => tr("Unknown application"),
            _ => &row.title,
        };
        let mut parts = vec![match row.origin {
            Origin::Live(id) | Origin::Pending(id) => {
                tr("Live #{serial}").replace("{serial}", &id.serial.0.to_string())
            }
            Origin::Saved => tr("Saved profile").into(),
            Origin::LastObserved => tr("Last observation").into(),
        }];
        if row.shared && !row.anonymous {
            parts.push(tr("Shared notification").into())
        }
        parts.push(match row.levels.gain {
            Some(n) => tr("gain {value}").replace("{value}", &self.number(n)),
            None => tr("gain unknown").into(),
        });
        parts.push(
            match row.levels.mute {
                Some(true) => tr("muted"),
                Some(false) => tr("unmuted"),
                None => tr("mute unknown"),
            }
            .into(),
        );
        if let Some(channels) = &row.levels.channels {
            for (index, n) in channels.iter().enumerate() {
                let channel = row
                    .levels
                    .map
                    .as_ref()
                    .and_then(|m| m.get(index))
                    .cloned()
                    .unwrap_or_else(|| format!("#{}", index + 1));
                parts.push(format!("{} {}", channel, self.number(*n)));
            }
        }
        (
            title.replace('\0', "�"),
            parts.join(" · ").replace('\0', "�"),
        )
    }
    fn status(&self, view: &View) -> String {
        let tr = |s| self.catalog.gettext(s);
        let mut text = match view.connection {
            Connection::Discovering => tr("Discovering streams…"),
            Connection::Ready => tr("Connected"),
            Connection::Disconnected => tr("Disconnected · live state unknown"),
        }
        .to_owned();
        if view.gap {
            text.push_str(tr(" · observation gap"))
        }
        text
    }
}

fn label(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .wrap(true)
        .xalign(0.)
        .selectable(true)
        .build()
}
// The close path cancels a queued delivery as well as future publications.
struct Subscription {
    receiver: async_channel::Receiver<View>,
    task: glib::JoinHandle<()>,
}
impl Subscription {
    fn start(
        receiver: async_channel::Receiver<View>,
        mut render: impl FnMut(View) -> bool + 'static,
    ) -> Self {
        let input = receiver.clone();
        let task = glib::spawn_future_local(async move {
            let mut last = None;
            while let Ok(view) = input.recv().await {
                if last.is_some_and(|revision| revision >= view.revision) {
                    continue;
                }
                last = Some(view.revision);
                if !render(view) {
                    break;
                }
                glib::timeout_future(std::time::Duration::from_millis(16)).await;
            }
        });
        Self { receiver, task }
    }
    fn stop(&self) {
        self.receiver.close();
        self.task.abort();
    }
}

fn panel(app: &adw::Application, locale: Rc<Locale>) -> (Rc<Subscription>, thread::JoinHandle<()>) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Volume Scout")
        .default_width(670)
        .default_height(610)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&adw::HeaderBar::new());
    let tr = |s| locale.catalog.gettext(s);
    let status = label(tr("Discovering streams…"));
    status.set_margin_start(24);
    status.set_margin_end(24);
    body.append(&status);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .margin_start(24)
        .margin_end(24)
        .margin_bottom(24)
        .build();
    list.add_css_class("boxed-list");
    list.set_placeholder(Some(&label(tr(
        "Applications will appear when they open a playback stream.",
    ))));
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&list)
        .build();
    body.append(&scroll);
    window.set_content(Some(&body));
    window.present();
    #[cfg(feature = "bench")]
    crate::bench::attach(&window);
    let (tx, rx) = session::views();

    let weak_list = list.downgrade();
    let weak_status = status.downgrade();
    let subscription = Subscription::start(rx, move |view| {
        let (Some(list), Some(status)) = (weak_list.upgrade(), weak_status.upgrade()) else {
            return false;
        };
        status.set_text(&locale.status(&view));
        while let Some(child) = list.row_at_index(0) {
            list.remove(&child)
        }
        for row in &view.rows {
            let (title, detail) = locale.text(row);
            let group = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .margin_start(16)
                .margin_end(16)
                .margin_top(10)
                .margin_bottom(10)
                .build();
            let name = label(&title);
            name.add_css_class("heading");
            group.append(&name);
            let subtitle = label(&detail);
            subtitle.add_css_class("dim-label");
            group.append(&subtitle);
            list.append(&group);
        }
        #[cfg(feature = "bench")]
        crate::bench::report(&status, &list);
        true
    });
    let subscription = Rc::new(subscription);
    let stop = subscription.clone();
    window.connect_close_request(move |_| {
        stop.stop();
        glib::Propagation::Proceed
    });
    (subscription, thread::spawn(move || session::run(tx)))
}

pub fn run() -> glib::ExitCode {
    let locale = Rc::new(Locale::load());
    let app = adw::Application::builder()
        .application_id("local.GainsAudio")
        .build();
    let worker = Rc::new(RefCell::new(None));
    let started = worker.clone();
    #[cfg(feature = "bench")]
    let writer = crate::bench::start();
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present()
        } else if started.borrow().is_none() {
            *started.borrow_mut() = Some(panel(app, locale.clone()))
        }
    });
    let result = app.run();
    let failed = worker
        .borrow_mut()
        .take()
        .is_some_and(|(subscription, worker)| {
            subscription.stop();
            worker.join().is_err()
        });
    #[cfg(feature = "bench")]
    crate::bench::finish(writer);
    if failed {
        glib::ExitCode::FAILURE
    } else {
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closing_with_queued_view_detaches_renderer() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (tx, rx) = session::views();
                let rendered = Rc::new(std::cell::Cell::new(0));
                let callbacks = rendered.clone();
                let sub = Subscription::start(rx, move |_| {
                    callbacks.set(callbacks.get() + 1);
                    true
                });
                context.iteration(false); // Register an idle receiver before waking it.
                let model = Model::new(Epoch(1), History::default(), Scan::default());
                tx.force_send(model.view()).unwrap();
                sub.stop();
                while context.iteration(false) {}
                assert_eq!(rendered.get(), 0);
                assert!(tx.force_send(model.view()).is_err());
            })
            .unwrap();
    }
    #[test]
    fn language_order_and_small_gain() {
        assert!(!french(["en_CA", "en", "fr"].into_iter()));
        assert!(!french(["de", "C", "fr"].into_iter()));
        assert!(french(["de", "fr_CA", "fr", "C"].into_iter()));
        let locale = Locale {
            catalog: Catalog::empty(),
            decimal: ",".into(),
        };
        assert_eq!(locale.number(0.000061), "0,000061");
        assert_eq!(locale.number(1.25), "1,25");
        assert_eq!(locale.number(0.), "0");
    }
}
