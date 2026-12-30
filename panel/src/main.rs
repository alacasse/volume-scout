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
use std::{
    ffi::OsString,
    io::{self, BufReader},
    path::{Path, PathBuf},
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

// Resolve once, including for language restarts. Never look for code in
// the working directory, or fall back to the checkout after installation.
fn resource_root() -> io::Result<PathBuf> {
    #[cfg(feature = "installed")]
    let root = std::env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| io::Error::other("Missing panel installation directory"))?
        .to_owned();
    #[cfg(not(feature = "installed"))]
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if !root.is_absolute() {
        return Err(io::Error::other("Expected an absolute panel resource path"));
    }
    Ok(root)
}

fn frontend_command(root: &Path, lang: Lang, demo: bool) -> io::Result<Command> {
    let frontend = root.join("frontend");
    if !frontend.join("__main__.py").is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "{} {}",
                lang.tr("Panel frontend missing."),
                frontend.display()
            ),
        ));
    }
    #[cfg(feature = "installed")]
    let mut command = Command::new("/usr/bin/python3");
    #[cfg(not(feature = "installed"))]
    let mut command = Command::new("python3");
    command.args(["-I", "-B"]).arg(frontend);
    if demo {
        command.arg("--demo");
    }
    Ok(command)
}

fn spawn(root: &Path, preferences: preferences::Preferences, demo: bool) -> io::Result<Window> {
    let lang = preferences.lang;
    let mut child = frontend_command(root, lang, demo)?
        .arg("--preferences")
        .arg(preferences.startup().to_string())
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
    fn replacement(root: &Path, expected: Lang) -> io::Result<Self> {
        let preferences = preferences::Preferences::open(root, false);
        if !preferences.can_restart_as(expected) {
            return Err(io::Error::other("Saved language no longer available"));
        }
        let mut next = spawn(root, preferences, false)?;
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
    let root = resource_root()?;
    let mut window = spawn(&root, preferences::Preferences::open(&root, demo), demo)?;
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
            next = Some(Window::replacement(&root, expected)?);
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
        let root = resource_root().unwrap();
        #[cfg(feature = "installed")]
        assert_eq!(
            root,
            std::env::current_exe().unwrap().ancestors().nth(2).unwrap()
        );
        #[cfg(not(feature = "installed"))]
        assert_eq!(root, Path::new(env!("CARGO_MANIFEST_DIR")));
    }

    #[test]
    fn frontend_and_catalogs_share_one_root_without_source_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Volume Scout");
        let frontend = root.join("frontend");
        let fr = root.join("po/fr");
        std::fs::create_dir_all(&frontend).unwrap();
        std::fs::create_dir_all(&fr).unwrap();
        let error = frontend_command(&root, i18n::EN, true).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let has_french = || {
            let startup = preferences::Preferences::open(&root, true).startup();
            startup["languages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|lang| lang["id"] == "fr")
        };
        assert!(!has_french());
        std::fs::write(fr.join("panel-ui.po"), "").unwrap();
        std::fs::write(fr.join("panel-rust.po"), "").unwrap();
        assert!(has_french());
        std::fs::write(frontend.join("__main__.py"), "").unwrap();
        let command = frontend_command(&root, i18n::FR, true).unwrap();
        #[cfg(feature = "installed")]
        assert_eq!(command.get_program(), "/usr/bin/python3");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                Path::new("-I"),
                Path::new("-B"),
                &frontend,
                Path::new("--demo")
            ]
        );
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
