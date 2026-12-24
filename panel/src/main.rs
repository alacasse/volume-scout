mod backend;
mod favorites;
mod i18n;
mod model;
mod ui;

use backend::Backend;
use gtk4::glib;
use i18n::Lang;
use libadwaita::{self as adw, prelude::*};
use std::{rc::Rc, time::Duration};

fn main() -> glib::ExitCode {
    glib::set_application_name("Volume Scout");
    let lang = Lang::current();
    if adw::init().is_err() {
        eprintln!("{}", lang.display_error());
        return glib::ExitCode::FAILURE;
    }
    let window = adw::Window::builder()
        .title("Volume Scout")
        .default_width(560)
        .default_height(620)
        .build();
    let main_loop = glib::MainLoop::new(None, false);
    let backend = Backend::start().map(Rc::new);
    let weak = backend.as_ref().ok().map(Rc::downgrade);
    let mut panel = ui::Panel::new(
        lang,
        Rc::new(move |command| {
            if let Some(worker) = weak.as_ref().and_then(|w| w.upgrade()) {
                worker.send(command);
            }
        }),
    );
    window.set_content(Some(&panel.root));
    let quit = main_loop.clone();
    let save = panel.save.clone();
    window.connect_close_request(move |_| {
        if !save.allow_close() {
            return glib::Propagation::Stop;
        }
        quit.quit();
        glib::Propagation::Proceed
    });
    let timer = match backend {
        Ok(ref worker) => {
            let worker = worker.clone();
            let window = window.clone();
            Some(glib::timeout_add_local(
                Duration::from_millis(40),
                move || {
                    panel.tick(worker.take());
                    if panel.save.should_close() {
                        window.close();
                    }
                    glib::ControlFlow::Continue
                },
            ))
        }
        Err(error) => {
            panel.failed(error);
            None
        }
    };
    window.present();
    main_loop.run();
    if let Some(timer) = timer {
        timer.remove();
    }
    // The last worker handle drops after leaving GTK, joining pending writes.
    glib::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;
