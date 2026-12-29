mod backend;
#[cfg(test)]
mod bench;
mod demo;
mod favorites;
mod i18n;
mod model;
mod recent;
mod ui;

use backend::{Backend, Command, Update};
use gtk4::glib;
use i18n::Lang;
use libadwaita::{self as adw, prelude::*};
use std::{cell::RefCell, ffi::OsString, rc::Rc, time::Duration};

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Live,
    Demo,
    Help,
}

impl Mode {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        match (args.next(), args.next()) {
            (None, None) => Some(Self::Live),
            (Some(arg), None) if arg == "--demo" => Some(Self::Demo),
            (Some(arg), None) if arg == "--help" || arg == "-h" => Some(Self::Help),
            _ => None,
        }
    }
}

enum Source {
    Live(Backend),
    Demo(Rc<RefCell<demo::Demo>>),
}

impl Source {
    fn send(&self, command: Command) {
        match self {
            Self::Live(worker) => worker.send(command),
            Self::Demo(demo) => demo.borrow_mut().send(command),
        }
    }

    fn take(&self) -> Option<Update> {
        match self {
            Self::Live(worker) => worker.take(),
            Self::Demo(demo) => demo.borrow_mut().take(),
        }
    }
}

fn usage(lang: Lang) -> &'static str {
    lang.tr(
        "Usage: volume-scout-panel [--demo]\n  --demo  Use fictional data and keep favorites in memory.\n          Ctrl+S adds Studio with 22 playbacks.\n          Ctrl+E advances the Zen example. Ctrl+G changes the gain. Ctrl+P toggles the mixing ceiling between 10× and 0.5×.\n          Ctrl+L changes the first Chromium playback’s links.\n          Speakers → headphones → no visible links → speakers.\n          Ctrl+I switches the first Chromium playback between partial and complete link observation.\n          Ctrl+O disconnects or reconnects.",
        "Utilisation : volume-scout-panel [--demo]\n  --demo  Utiliser des données fictives et garder les favoris en mémoire.\n          Ctrl+S ajoute Studio avec 22 flux.\n          Ctrl+E avance l’exemple de Zen. Ctrl+G change le gain. Ctrl+P fait alterner le plafond de mixage entre 10× et 0,5×.\n          Ctrl+L change les liaisons de la première lecture de Chromium.\n          Haut-parleurs → casque → aucune liaison visible → haut-parleurs.\n          Ctrl+I alterne entre observation partielle et complète des liaisons de la première lecture de Chromium.\n          Ctrl+O coupe ou rétablit la connexion.",
    )
}

fn main() -> glib::ExitCode {
    glib::set_application_name("Volume Scout");
    let lang = Lang::current();
    #[cfg(not(test))]
    let mode = Mode::parse(std::env::args_os().skip(1));
    #[cfg(test)]
    let mode = Some(Mode::Live); // The test harness consumes its own arguments.
    let usage = usage(lang);
    let Some(mode) = mode else {
        eprintln!("{usage}");
        return glib::ExitCode::FAILURE;
    };
    if mode == Mode::Help {
        println!("{usage}");
        return glib::ExitCode::SUCCESS;
    }
    if adw::init().is_err() {
        eprintln!("{}", lang.display_error());
        return glib::ExitCode::FAILURE;
    }
    let window = adw::Window::builder()
        .title(if mode == Mode::Demo {
            lang.tr("Volume Scout — Demo", "Volume Scout — Démo")
        } else {
            "Volume Scout"
        })
        .default_width(920)
        .default_height(740)
        .build();
    let main_loop = glib::MainLoop::new(None, false);
    let backend = if mode == Mode::Demo {
        Ok(Source::Demo(Rc::new(RefCell::new(demo::Demo::new(lang)))))
    } else {
        Backend::start().map(Source::Live)
    }
    .map(Rc::new);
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
    window.add_controller(panel.navigation_keys());
    if let Ok(source) = &backend
        && let Source::Demo(state) = source.as_ref()
    {
        panel.set_demo();
        demo::attach(&window, &panel, lang, state.clone());
        panel.tick(source.take());
    }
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
                    #[cfg(test)]
                    if !bench::before_tick(&window) {
                        return glib::ControlFlow::Continue;
                    }
                    let update = worker.take();
                    #[cfg(test)]
                    bench::consume(update.as_ref());
                    panel.tick(update);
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

#[cfg(test)]
mod cli {
    use super::*;

    #[test]
    fn demo_help_lists_the_studio_and_playback_shortcuts_in_both_languages() {
        for lang in [Lang::Fr, Lang::En] {
            let help = usage(lang);
            for key in ["S", "E", "G", "P", "L", "I", "O"] {
                assert!(help.contains(&format!("Ctrl+{key}")));
            }
            assert!(help.lines().any(|line| line.contains("Ctrl+S")
                && line.contains("Studio")
                && line.contains("22")));
        }
    }

    #[test]
    fn only_an_empty_command_line_starts_live_observation() {
        let parse = |args: &[&str]| Mode::parse(args.iter().map(OsString::from));
        assert_eq!(parse(&[]), Some(Mode::Live));
        assert_eq!(parse(&["--demo"]), Some(Mode::Demo));
        assert_eq!(parse(&["--help"]), Some(Mode::Help));
        assert_eq!(parse(&["--dem"]), None);
        assert_eq!(parse(&["--demo", "--other"]), None);
    }
}
