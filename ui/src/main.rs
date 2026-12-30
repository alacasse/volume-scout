//! A single non-unique GTK window backed by a private panel session.
mod common;
mod demo;
mod dialogs;
mod focus;
mod gauge;
mod history;
mod home;
mod i18n;
mod navigation;
mod profiles;
mod session;
mod window;

#[cfg(test)]
mod bench;
#[cfg(test)]
mod tests;

use adw::prelude::*;
use gtk::gio;
use std::{rc::Rc, time::Duration};
use volume_scout_panel_contract as wire;
use window::{Intent, Journal, Lookup, Panel, Ui};

const APP_ID: &str = "io.github.alacasse.VolumeScout";

fn main() -> glib::ExitCode {
    match session::Session::start() {
        Ok(session) => run(session),
        Err(error) => {
            eprintln!("Volume Scout: {error}");
            glib::ExitCode::FAILURE
        }
    }
}

fn application() -> Result<adw::Application, glib::Error> {
    gio::resources_register_include!("icons.gresource")?;
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(None::<&gio::Cancellable>)?;
    let display = gtk::gdk::Display::default().expect("GTK initialized");
    gtk::IconTheme::for_display(&display)
        .add_resource_path("/io/github/alacasse/VolumeScout/icons/hicolor");
    gtk::Window::set_default_icon_name(APP_ID);
    Ok(app)
}

fn run(session: session::Session) -> glib::ExitCode {
    glib::set_prgname(Some(APP_ID));
    glib::set_application_name("Volume Scout");
    let Some(lang) = i18n::Lang::new(&session.startup.lang) else {
        eprintln!("Unknown language");
        return glib::ExitCode::FAILURE;
    };
    if gtk::init().is_err() {
        eprintln!("{}", lang.tr("Cannot open the display."));
        return glib::ExitCode::FAILURE;
    }
    let app = match application() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("Volume Scout: {error}");
            return glib::ExitCode::FAILURE;
        }
    };
    let panel = Panel::new(&app, session, lang);
    let weak = Rc::downgrade(&panel);
    app.connect_activate(move |_| {
        if let Some(panel) = weak.upgrade() {
            panel.window.present();
            panel.tick();
        }
    });
    let timer = glib::timeout_add_local(Duration::from_millis(40), move || {
        panel.tick();
        glib::ControlFlow::Continue
    });
    let result = app.run_with_args(&[APP_ID]);
    timer.remove();
    result
}
