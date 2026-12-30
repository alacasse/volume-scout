//! The private pipes belong to one worker. No GTK objects cross this boundary.
use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufRead, Write},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
use volume_scout_panel_contract::{Reply, Request, Startup};

pub(super) fn arguments(args: &[OsString]) -> io::Result<(Startup, bool)> {
    let (args, demo) = match args {
        [first, rest @ ..] if first == "--demo" => (rest, true),
        _ => (args, false),
    };
    if let [flag, data] = args
        && flag == "--preferences"
        && let Some(json) = data.to_str()
    {
        return Ok((serde_json::from_str(json)?, demo));
    }
    Err(io::Error::other("Expected [--demo] --preferences JSON"))
}

pub(super) fn requests() -> io::Result<File> {
    // Keep native GTK diagnostics (including startup traces) off the pipe.
    // Do not let processes started by GTK inherit the private descriptor.
    let pipe = rustix::io::fcntl_dupfd_cloexec(io::stdout(), 3)?;
    rustix::stdio::dup2_stdout(io::stderr())?;
    Ok(File::from(pipe))
}

pub(super) struct Channel {
    pub send: Sender<Request>,
    pub replies: Receiver<(Request, Reply)>,
}

impl Channel {
    pub fn open(
        lang: String,
        demo: bool,
        mut reader: impl BufRead + Send + 'static,
        mut writer: impl Write + Send + 'static,
    ) -> io::Result<Self> {
        let (send, requests) = mpsc::channel();
        let (deliver, replies) = mpsc::channel();
        thread::Builder::new()
            .name("panel-io".into())
            .spawn(move || {
                for request in requests {
                    let Ok(reply) = exchange(&mut reader, &mut writer, &request, &lang, demo)
                    else {
                        // Closing the delivery channel signals a failed exchange.
                        break;
                    };
                    let quit = reply.quit;
                    if deliver.send((request, reply)).is_err() || quit {
                        break;
                    }
                }
            })?;
        Ok(Self { send, replies })
    }
}

fn exchange(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    request: &Request,
    lang: &str,
    demo: bool,
) -> io::Result<Reply> {
    // The replacement launcher expects the initial poll in one small write.
    let mut bytes = serde_json::to_vec(request)?;
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()?;
    bytes.clear();
    reader.read_until(b'\n', &mut bytes)?;
    if bytes.last() != Some(&b'\n') {
        return Err(io::Error::other("Missing or truncated panel reply"));
    }
    let reply: Reply = serde_json::from_slice(&bytes)?;
    if !reply.valid_for(request, lang, demo) {
        return Err(io::Error::other("Incompatible panel reply"));
    }
    Ok(reply)
}
