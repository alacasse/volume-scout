//! One foreground capture or one offline inspection.
mod capture;
mod format;
mod read;

use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Resource, getrlimit, setrlimit};

type Result<T> = std::result::Result<T, &'static str>;
const USAGE: &str = "volume-scout-diagnose capture --socket ABSOLUTE_SOCKET --output NEW_FILE --duration SECONDS [--max-bytes N] [--stop-file ABSOLUTE_PATH]
volume-scout-diagnose read --input FILE [--opening N [--from R --to S]]";

struct Capture {
    socket: PathBuf,
    output: PathBuf,
    duration: Duration,
    max_bytes: usize,
    stop_file: Option<PathBuf>,
}

#[derive(Default)]
struct Selection {
    opening: Option<u64>,
    range: Option<std::ops::RangeInclusive<u64>>,
}

enum Command {
    Capture(Capture),
    Read(PathBuf, Selection),
}

fn number(value: OsString) -> Result<u64> {
    let s = value.to_str().ok_or(USAGE)?;
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(USAGE);
    }
    s.parse().ok().filter(|n| *n != 0).ok_or(USAGE)
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command> {
    let op = args.next().ok_or(USAGE)?;
    let mut options = std::collections::BTreeMap::new();
    while let Some(key) = args.next() {
        let value = args.next().ok_or(USAGE)?;
        if value.is_empty() || options.insert(key, value).is_some() {
            return Err(USAGE);
        }
    }
    let mut take = |key: &str| options.remove(std::ffi::OsStr::new(key));
    let command = match op.to_str() {
        Some("capture") => {
            let socket = PathBuf::from(take("--socket").ok_or(USAGE)?);
            let output = PathBuf::from(take("--output").ok_or(USAGE)?);
            let duration = number(take("--duration").ok_or(USAGE)?)?;
            let max_bytes = take("--max-bytes")
                .map(number)
                .transpose()?
                .unwrap_or(4 << 20);
            let stop_file = take("--stop-file").map(PathBuf::from);
            if !socket.is_absolute()
                || stop_file
                    .as_ref()
                    .is_some_and(|p| !p.is_absolute() || p == &output)
                || duration > 300
                || !(1024..=format::MAX_BYTES).contains(&max_bytes)
            {
                return Err(USAGE);
            }
            Command::Capture(Capture {
                socket,
                output,
                duration: Duration::from_secs(duration),
                max_bytes: max_bytes as usize,
                stop_file,
            })
        }
        Some("read") => {
            let path = take("--input").ok_or(USAGE)?.into();
            let opening = take("--opening").map(number).transpose()?;
            let range = match (take("--from"), take("--to")) {
                (None, None) => None,
                (Some(a), Some(b)) if opening.is_some() => {
                    let range = number(a)?..=number(b)?;
                    if range.is_empty() {
                        return Err(USAGE);
                    }
                    Some(range)
                }
                _ => return Err(USAGE),
            };
            Command::Read(path, Selection { opening, range })
        }
        _ => return Err(USAGE),
    };
    if !options.is_empty() {
        return Err(USAGE);
    }
    Ok(command)
}

fn run(stderr: &mut File) -> Result<()> {
    let command = parse(env::args_os().skip(1))?;
    // Native libraries may print paths, labels or diagnostics independently.
    // Keep both protocol descriptors private to this client.
    let stdout = File::from(rustix::io::dup(io::stdout()).map_err(|_| "stdout unavailable")?);
    let null = File::options()
        .write(true)
        .open("/dev/null")
        .map_err(|_| "cannot isolate output")?;
    rustix::stdio::dup2_stdout(&null)
        .and_then(|_| rustix::stdio::dup2_stderr(&null))
        .map_err(|_| "cannot isolate output")?;
    for (resource, bytes) in [(Resource::As, 512 << 20), (Resource::Core, 0)] {
        let mut limit = getrlimit(resource);
        limit.current = Some(limit.current.unwrap_or(bytes).min(bytes));
        setrlimit(resource, limit).map_err(|_| "cannot set process limits")?;
    }
    // Bound even a stuck native dispatch, teardown or file operation.
    // Only successful discovery extends the initial watchdog deadline.
    let (discovered, signal) = mpsc::channel();
    let total = match &command {
        Command::Capture(options) => options.duration + Duration::from_secs(3),
        Command::Read(..) => Duration::from_secs(15),
    };
    let initial = if matches!(command, Command::Capture(_)) {
        total.min(Duration::from_secs(8))
    } else {
        total
    };
    let start = Instant::now();
    let mut diagnostic = stderr.try_clone().map_err(|_| "stderr unavailable")?;
    thread::Builder::new()
        .spawn(move || {
            let limit = if signal.recv_timeout(initial).is_ok() {
                total
            } else {
                initial
            };
            thread::sleep(limit.saturating_sub(start.elapsed()));
            // A diagnostic pipe can itself be full.
            let _ = thread::Builder::new().spawn(move || {
                let _ = writeln!(diagnostic, "operation timed out");
            });
            thread::sleep(Duration::from_millis(10));
            std::process::exit(1);
        })
        .map_err(|_| "cannot start watchdog")?;
    match command {
        Command::Capture(options) => capture::run(options, stdout, discovered),
        Command::Read(path, selection) => read::run(&path, selection, stdout),
    }
}

fn main() -> ExitCode {
    if env::args_os().skip(1).eq(["--help"]) {
        let _ = writeln!(io::stdout(), "{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Ok(mut stderr) = rustix::io::dup(io::stderr()).map(File::from) else {
        return ExitCode::FAILURE;
    };
    match run(&mut stderr) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(stderr, "{message}");
            ExitCode::FAILURE
        }
    }
}
