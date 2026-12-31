mod backend;
#[cfg(test)]
mod bench;
mod cards;
mod demo;
mod favorites;
mod history;
mod i18n;
mod model;
mod preferences;
mod profiles;
mod projection;
mod protocol;
mod recent;

use i18n::Lang;
use protocol::serve;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
#[cfg(any(feature = "installed", test))]
use std::path::Path;
use std::{
    ffi::OsString,
    io::{self, BufReader},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio},
};

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Live,
    Demo,
    Stdio { demo: bool },
    Help,
}

impl Mode {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        match (args.next(), args.next(), args.next()) {
            (None, None, None) => Some(Self::Live),
            (Some(arg), None, None) if arg == "--demo" => Some(Self::Demo),
            (Some(arg), None, None) if arg == "--help" || arg == "-h" => Some(Self::Help),
            (Some(arg), None, None) if arg == "--stdio" => Some(Self::Stdio { demo: false }),
            (Some(a), Some(b), None) if a == "--stdio" && b == "--demo" => {
                Some(Self::Stdio { demo: true })
            }
            _ => None,
        }
    }
}

fn usage(lang: Lang) -> &'static str {
    lang.tr("Usage: volume-scout-panel [--demo]\n  --demo  Use fictional data and keep favorites in memory.\n          Ctrl+S adds Studio with 22 playbacks.\n          Ctrl+E advances the Zen example. Ctrl+G changes the gain. Ctrl+P toggles the mixing ceiling between 10× and 0.5×.\n          Ctrl+L changes the first Chromium playback’s links.\n          Speakers → headphones → no visible links → speakers.\n          Ctrl+I switches the first Chromium playback between partial and complete link observation.\n          Ctrl+O disconnects or reconnects.")
}

struct Window {
    child: Child,
    input: BufReader<ChildStdout>,
    output: ChildStdin,
    session: protocol::Session,
    lang: Lang,
}

// Resolve both paths once. Language restarts reuse the same package,
// independently of the current directory or PATH.
struct Resources {
    root: PathBuf,
    frontend: PathBuf,
    locales: NativeLocales,
}

// Native gettext ignores LANGUAGE under C/POSIX. Probe the optional locale
// inventory before starting observation. Even a failed probe must never be
// retried during handover while the old worker is still observing.
#[derive(Default)]
struct NativeLocales {
    installed: String,
    all: Option<String>,
}

impl NativeLocales {
    fn detect() -> Self {
        let get = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        let all = get("LC_ALL");
        let messages = all
            .clone()
            .or_else(|| get("LC_MESSAGES"))
            .or_else(|| get("LANG"));
        if !matches!(
            messages.as_deref().unwrap_or("C").split('.').next(),
            Some("C" | "POSIX")
        ) {
            return Self::default();
        }
        let installed = Command::new("/usr/bin/locale")
            .arg("-a")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        Self { installed, all }
    }

    fn apply(&self, command: &mut Command, lang: Lang) {
        let language = lang.id().replace('-', "_");
        command.env("LANGUAGE", &language);
        if let Some(locale) = matching_locale(&language, &self.installed) {
            if let Some(all) = &self.all {
                command.env_remove("LC_ALL").env("LANG", all);
            }
            command.env("LC_MESSAGES", locale);
        }
    }
}

impl Resources {
    fn locate() -> io::Result<Self> {
        let executable = std::env::current_exe()?;
        #[cfg(feature = "installed")]
        let root = executable
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| io::Error::other("Missing panel installation directory"))?
            .to_owned();
        #[cfg(not(feature = "installed"))]
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        if !root.is_absolute() || !executable.is_absolute() {
            return Err(io::Error::other("Expected absolute panel resource paths"));
        }
        Ok(Self {
            frontend: root.join("frontend"),
            root,
            locales: NativeLocales::detect(),
        })
    }

    fn command(&self, lang: Lang, demo: bool) -> io::Result<Command> {
        if !self.frontend.join("__main__.py").is_file()
            || !self.frontend.join("__init__.py").is_file()
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{} {}",
                    lang.tr("Panel frontend missing."),
                    self.frontend.display()
                ),
            ));
        }
        let mut command = Command::new("/usr/bin/python3");
        command.args(["-I", "-B"]).arg(&self.frontend);
        if demo {
            command.arg("--demo");
        }
        self.locales.apply(&mut command, lang);
        Ok(command)
    }
}

fn matching_locale<'a>(language: &str, installed: &'a str) -> Option<&'a str> {
    installed
        .lines()
        .filter(|name| {
            let Some((base, encoding)) = name.split_once('.') else {
                return false;
            };
            encoding.replace('-', "").eq_ignore_ascii_case("utf8")
                && (base.eq_ignore_ascii_case(language)
                    || base
                        .split_once('_')
                        .is_some_and(|(id, _)| id.eq_ignore_ascii_case(language)))
        })
        .min_by_key(|name| {
            // Keep the reference defaults for the two bundled languages.
            let region = match language {
                "en" => "en_US",
                "fr" => "fr_FR",
                _ => language,
            };
            !name.split('.').next().unwrap().eq_ignore_ascii_case(region)
        })
}

fn spawn(
    resources: &Resources,
    preferences: preferences::Preferences,
    demo: bool,
) -> io::Result<Window> {
    let lang = preferences.lang;
    let mut child = resources
        .command(lang, demo)?
        .arg("--preferences")
        .arg(serde_json::to_string(&preferences.startup())?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let input = BufReader::new(child.stdout.take().unwrap());
    let output = child.stdin.take().unwrap();
    Ok(Window {
        child,
        input,
        output,
        lang,
        session: protocol::Session::window(preferences, demo),
    })
}

impl Window {
    fn replacement(resources: &Resources, expected: Lang) -> io::Result<Self> {
        let preferences = preferences::Preferences::open(&resources.root, false);
        if !preferences.can_restart_as(expected) {
            return Err(io::Error::other("Saved language no longer available"));
        }
        let mut next = spawn(resources, preferences, false)?;
        if let Err(error) = next.ready() {
            let _ = next.child.kill();
            let _ = next.child.wait();
            return Err(error);
        }
        Ok(next)
    }

    fn ready(&mut self) -> io::Result<()> {
        let timeout = Timespec {
            tv_sec: 10,
            tv_nsec: 0,
        };
        let mut fds = [PollFd::new(self.input.get_ref(), PollFlags::IN)];
        if poll(&mut fds, Some(&timeout))? == 0 {
            return Err(io::Error::other("Panel startup timed out"));
        }
        self.session.ready(&mut self.input, &mut self.output)
    }
}

fn launch(demo: bool) -> io::Result<()> {
    let resources = Resources::locate()?;
    let mut window = spawn(
        &resources,
        preferences::Preferences::open(&resources.root, demo),
        demo,
    )?;
    loop {
        let Window {
            mut child,
            input,
            output,
            session,
            lang,
        } = window;
        let mut next = None;
        // Hold this worker and its pipes until the replacement can observe.
        let result = protocol::run(session, input, output, |expected| {
            next = Some(Window::replacement(&resources, expected)?);
            Ok(())
        });
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait();
        if let Some(replacement) = next {
            // Even if the previous window lost its pipe, keep serving the
            // replacement that already started successfully.
            window = replacement;
            continue;
        }
        result?;
        let status = status?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "{} ({status})",
                lang.tr("Panel frontend failed")
            )));
        }
        return Ok(());
    }
}

fn main() -> ExitCode {
    let result = match Mode::parse(std::env::args_os().skip(1)) {
        None => {
            eprintln!("{}", usage(Lang::current()));
            return ExitCode::FAILURE;
        }
        Some(Mode::Help) => {
            println!("{}", usage(Lang::current()));
            return ExitCode::SUCCESS;
        }
        Some(Mode::Stdio { demo }) => serve(
            Lang::current(),
            demo,
            io::stdin().lock(),
            io::stdout().lock(),
        ),
        Some(mode) => launch(mode == Mode::Demo),
    };
    if let Err(error) = result {
        eprintln!("Volume Scout: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cli {
    use super::*;

    #[test]
    fn resource_location_matches_the_build() {
        let Resources { root, frontend, .. } = Resources::locate().unwrap();
        assert_eq!(frontend, root.join("frontend"));
        #[cfg(feature = "installed")]
        assert_eq!(
            root,
            std::env::current_exe().unwrap().ancestors().nth(2).unwrap()
        );
        #[cfg(not(feature = "installed"))]
        assert_eq!(root, Path::new(env!("CARGO_MANIFEST_DIR")));
    }

    #[test]
    fn missing_sibling_never_falls_back_to_a_source_or_path_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Volume Scout");
        let frontend = root.join("frontend");
        let resources = Resources {
            root: root.clone(),
            frontend: frontend.clone(),
            locales: NativeLocales::default(),
        };
        let fr = root.join("po/fr");
        std::fs::create_dir_all(&frontend).unwrap();
        std::fs::create_dir_all(&fr).unwrap();
        let error = resources.command(i18n::EN, true).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let has_french = || {
            let startup = preferences::Preferences::open(&root, true).startup();
            startup.languages.iter().any(|lang| lang.id == "fr")
        };
        assert!(!has_french());
        std::fs::write(fr.join("panel-ui.po"), "").unwrap();
        std::fs::write(fr.join("panel-rust.po"), "").unwrap();
        assert!(has_french());
        std::fs::write(frontend.join("__main__.py"), "").unwrap();
        assert!(resources.command(i18n::EN, true).is_err());
        std::fs::write(frontend.join("__init__.py"), "").unwrap();
        let command = resources.command(i18n::FR, true).unwrap();
        assert_eq!(command.get_program(), "/usr/bin/python3");
        let path = frontend.to_str().unwrap();
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-I", "-B", path, "--demo"]
        );
        let language = command
            .get_envs()
            .find(|(k, _)| *k == "LANGUAGE")
            .unwrap()
            .1;
        assert_eq!(language.unwrap(), "fr");
        let normal = resources.command(i18n::EN, false).unwrap();
        assert_eq!(normal.get_args().collect::<Vec<_>>(), ["-I", "-B", path]);
    }

    #[test]
    fn native_ui_locale_requires_an_installed_utf8_match() {
        let locales = "C.utf8\nfr_CA.utf8\nfr_FR.ISO-8859-1\nfr_FR.UTF-8\n";
        assert_eq!(matching_locale("fr", locales), Some("fr_FR.UTF-8"));
        assert_eq!(matching_locale("fr_CA", locales), Some("fr_CA.utf8"));
        assert_eq!(matching_locale("qaa", locales), None);

        // Initial launch and repeated handovers must use the same inventory,
        // including when the optional locale program was unavailable.
        let dir = tempfile::tempdir().unwrap();
        for file in ["__main__.py", "__init__.py"] {
            std::fs::write(dir.path().join(file), "").unwrap();
        }
        let mut resources = Resources {
            root: PathBuf::new(),
            frontend: dir.path().to_owned(),
            locales: NativeLocales {
                installed: "en_XA.utf8\nfr_XB.utf8\n".into(),
                all: Some("C.UTF-8".into()),
            },
        };
        for (lang, locale) in [
            (i18n::FR, "fr_XB.utf8"),
            (i18n::EN, "en_XA.utf8"),
            (i18n::FR, "fr_XB.utf8"),
        ] {
            let child = resources.command(lang, false).unwrap();
            let env = |key: &str| child.get_envs().find(|(k, _)| *k == key).unwrap().1;
            assert_eq!(env("LANGUAGE").unwrap(), lang.id());
            assert_eq!(env("LC_MESSAGES").unwrap(), locale);
            assert_eq!(env("LANG").unwrap(), "C.UTF-8");
            assert_eq!(env("LC_ALL"), None);
        }
        resources.locales.installed.clear();
        for lang in [i18n::FR, i18n::EN, i18n::FR] {
            let child = resources.command(lang, false).unwrap();
            assert_eq!(child.get_envs().count(), 1);
            let (key, value) = child.get_envs().next().unwrap();
            assert_eq!(key, "LANGUAGE");
            assert_eq!(value.unwrap(), lang.id());
        }
    }

    #[test]
    fn demo_help_lists_the_studio_and_playback_shortcuts_in_both_languages() {
        for lang in [crate::i18n::FR, crate::i18n::EN] {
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
    fn only_explicit_stdio_or_no_arguments_allow_live_observation() {
        let parse = |args: &[&str]| Mode::parse(args.iter().map(OsString::from));
        assert_eq!(parse(&[]), Some(Mode::Live));
        assert_eq!(parse(&["--demo"]), Some(Mode::Demo));
        assert_eq!(parse(&["--help"]), Some(Mode::Help));
        assert_eq!(parse(&["--stdio"]), Some(Mode::Stdio { demo: false }));
        assert_eq!(
            parse(&["--stdio", "--demo"]),
            Some(Mode::Stdio { demo: true })
        );
        assert_eq!(parse(&["--stdio", "--demo", "--other"]), None);
        assert_eq!(parse(&["--stdio", "--dem"]), None);
        assert_eq!(parse(&["--dem"]), None);
        assert_eq!(parse(&["--demo", "--other"]), None);
    }
}
