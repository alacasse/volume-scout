use crate::{
    BUSY, Config, FAILED, Result, UNKNOWN,
    files::{Files, token},
    protocol::{self, Event},
    tools::{Operation, Range},
};
use rmcp::model::RequestId;
use serde_json::{Value, json};
use std::{collections::VecDeque, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::{Child, Command},
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until},
};

const RETENTION: Duration = Duration::from_secs(600);
const GRACE: Duration = Duration::from_secs(3);
const STATUS_LIMIT: u64 = 64 * 1024;

type Reply = oneshot::Sender<Result<Value>>;
pub struct Call {
    pub id: RequestId,
    pub op: Operation,
    pub reply: Reply,
}
pub enum Request {
    Call(Call),
    Cancel(RequestId),
}

struct Owner {
    config: Config,
    rx: mpsc::Receiver<Request>,
    shutdown: mpsc::Receiver<()>,
    closing: bool,
    launches: VecDeque<Instant>,
}

impl Owner {
    async fn next(&mut self) -> Option<Request> {
        if self.closing {
            return None;
        }
        let request = tokio::select! {
            biased;
            _ = self.shutdown.recv() => None,
            req = self.rx.recv() => req,
        };
        self.closing = request.is_none();
        request
    }

    fn command(&mut self, operation: &str) -> Result<Command> {
        let now = Instant::now();
        self.launches
            .retain(|at| now.duration_since(*at) < Duration::from_secs(1));
        if self.launches.len() >= 16 {
            return Err("rate_limited");
        }
        self.launches.push_back(now);
        let mut command = Command::new(&self.config.cli);
        command
            .arg(operation)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Ok(command)
    }
}

pub async fn run(config: Config, rx: mpsc::Receiver<Request>, shutdown: mpsc::Receiver<()>) {
    let mut owner = Owner {
        config,
        rx,
        shutdown,
        closing: false,
        launches: VecDeque::new(),
    };
    let mut failure = None;
    while let Some(request) = owner.next().await {
        let Request::Call(call) = request else {
            continue;
        };
        if call.reply.is_closed() {
            continue;
        }
        match call.op {
            Operation::Start { seconds, bytes } => {
                let result = owner.command("capture").and_then(|command| {
                    let id = token()?;
                    let files = Files::create(&owner.config.root)?;
                    Ok((id, files, command))
                });
                let (id, files, mut command) = match result {
                    Ok(parts) => parts,
                    Err(code) => {
                        let _ = call.reply.send(Err(code));
                        continue;
                    }
                };
                let mut session = Session {
                    id,
                    files,
                    origin: call.id,
                    start: Some(call.reply),
                    finish: None,
                    discard: None,
                    abandoned: false,
                };
                command
                    .arg("--socket")
                    .arg(&owner.config.socket)
                    .arg("--output")
                    .arg(session.files.output())
                    .arg("--duration")
                    .arg(seconds.to_string())
                    .arg("--max-bytes")
                    .arg(bytes.to_string())
                    .arg("--stop-file")
                    .arg(session.files.marker());
                let result = session
                    .record(&mut owner, command, Duration::from_secs(seconds), bytes)
                    .await;
                if let Ok(reason) = &result
                    && !session.abandoned
                {
                    let expires = Instant::now() + RETENTION;
                    session.finalized(reason, expires);
                    session.retain(&mut owner, reason, expires).await;
                }
                let cleanup = session.files.cleanup();
                let error = cleanup.err().unwrap_or(FAILED);
                failure = (result.is_err() && !session.abandoned).then_some((session.id, error));
                for reply in [session.start, session.finish].into_iter().flatten() {
                    let _ = reply.send(Err(error));
                }
                if let Some(reply) = session.discard {
                    let _ = reply.send(cleanup.map(|_| json!({"discarded":true})));
                }
            }
            Operation::Finish(id) | Operation::Read(id, _) | Operation::Discard(id) => {
                let code = match &failure {
                    Some((failed, code)) if id == *failed => *code,
                    _ => UNKNOWN,
                };
                let _ = call.reply.send(Err(code));
            }
        }
    }
}

struct Session {
    id: String,
    files: Files,
    origin: RequestId,
    start: Option<Reply>,
    finish: Option<Reply>,
    discard: Option<Reply>,
    abandoned: bool,
}

fn finished(reason: &str, expires: Instant) -> Value {
    json!({"reason":reason,"retention_remaining_ms":expires.saturating_duration_since(Instant::now()).as_millis()})
}

impl Session {
    // Handle control messages even when a child isn't producing output.
    fn control(&mut self, req: Option<Request>, finalized: bool) -> Option<Call> {
        match req {
            None => self.abandoned = true,
            Some(Request::Cancel(id)) => {
                if id == self.origin {
                    self.abandoned = true;
                }
            }
            Some(Request::Call(call)) => {
                let code = match &call.op {
                    Operation::Start { .. } => BUSY,
                    Operation::Finish(id) | Operation::Discard(id) | Operation::Read(id, _)
                        if id != &self.id =>
                    {
                        UNKNOWN
                    }
                    Operation::Discard(_) => {
                        self.discard = Some(call.reply);
                        self.abandoned = true;
                        return None;
                    }
                    Operation::Read(..) if !finalized => "not_finalized",
                    Operation::Finish(_) if !finalized && self.finish.is_some() => BUSY,
                    _ => return Some(call),
                };
                let _ = call.reply.send(Err(code));
            }
        }
        None
    }

    async fn record(
        &mut self,
        owner: &mut Owner,
        mut command: Command,
        duration: Duration,
        bytes: u64,
    ) -> Result<String> {
        let mut child = command.spawn().map_err(|_| FAILED)?;
        let result = self.observe(owner, &mut child, duration).await;
        if result.is_err() {
            let _ = child.kill().await;
        }
        // Only a valid end followed by a successful exit attributes the
        // exclusive file creation to our child. A failed create_new can
        // leave an unrelated regular file with exactly the expected mode.
        let reason = result?;
        self.files.remember_output(bytes)?;
        Ok(reason)
    }

    async fn observe(
        &mut self,
        owner: &mut Owner,
        child: &mut Child,
        duration: Duration,
    ) -> Result<String> {
        let started = Instant::now();
        let until = started + duration;
        let mut deadline = until.min(started + Duration::from_secs(5)) + GRACE;
        let mut pipe = BufReader::new(child.stdout.take().ok_or(FAILED)?.take(STATUS_LIMIT));
        let mut line = Vec::new();
        let mut ready = false;
        let mut reason = None;
        let mut eof = false;
        loop {
            tokio::select! {
                biased;
                _ = sleep_until(deadline) => return Err(FAILED),
                _ = async { if let Some(reply) = &mut self.start { reply.closed().await; } },
                    if self.start.is_some() && !self.abandoned => {
                    self.abandoned = true;
                    if self.finish.is_none() { self.files.stop()?; }
                    deadline = deadline.min(Instant::now() + GRACE);
                }
                status = child.wait(), if eof => {
                    if !status.is_ok_and(|s| s.success()) { return Err(FAILED); }
                    return reason.ok_or(FAILED);
                }
                count = pipe.read_until(b'\n', &mut line), if !eof => {
                    if count.map_err(|_| FAILED)? == 0 {
                        if reason.is_none() || pipe.get_ref().limit() == 0 { return Err(FAILED); }
                        eof = true;
                        continue;
                    }
                    if line.last() != Some(&b'\n') || reason.is_some() { return Err(FAILED); }
                    match serde_json::from_slice(&line).map_err(|_| FAILED)? {
                        Event::Ready { openings } if !ready && protocol::available(&openings) => {
                            ready = true;
                            if !self.abandoned && self.finish.is_none() {
                                deadline = until + GRACE;
                                let remaining = until.saturating_duration_since(Instant::now()).as_millis();
                                if remaining > 0 && child.try_wait().map_err(|_| FAILED)?.is_none() {
                                    let value = json!({"capture_id":self.id,"state":"ready","remaining_ms":remaining,"openings":openings});
                                    if self.start.take().ok_or(FAILED)?.send(Ok(value)).is_err() {
                                        self.abandoned = true;
                                        self.files.stop()?;
                                        deadline = deadline.min(Instant::now() + GRACE);
                                    }
                                }
                            }
                        }
                        Event::End { reason: end } if protocol::reason_valid(&end) => {
                            reason = Some(end);
                            deadline = deadline.min(Instant::now() + GRACE);
                        }
                        _ => return Err(FAILED),
                    }
                    line.clear();
                }
                req = owner.next(), if !self.abandoned => {
                    let stopping = self.finish.is_some();
                    if let Some(call) = self.control(req, false) {
                        self.finish = Some(call.reply);
                    }
                    if !stopping && (self.abandoned || self.finish.is_some()) && reason.is_none() {
                        self.files.stop()?;
                        deadline = deadline.min(Instant::now() + GRACE);
                    }
                }
            }
        }
    }

    fn finalized(&mut self, reason: &str, expires: Instant) {
        if let Some(reply) = self.start.take() {
            self.abandoned = reply
                .send(Ok(
                    json!({"capture_id":self.id,"state":"ended","reason":reason}),
                ))
                .is_err();
        }
        if let Some(reply) = self.finish.take() {
            let _ = reply.send(Ok(finished(reason, expires)));
        }
    }

    async fn retain(&mut self, owner: &mut Owner, reason: &str, expires: Instant) {
        while !self.abandoned {
            let request = tokio::select! {
                biased;
                _ = sleep_until(expires) => return,
                req = owner.next() => req,
            };
            if Instant::now() >= expires {
                if let Some(Request::Call(call)) = request {
                    let _ = call.reply.send(Err(UNKNOWN));
                }
                return;
            }
            let Some(call) = self.control(request, true) else {
                continue;
            };
            match call.op {
                Operation::Finish(_) => {
                    let _ = call.reply.send(Ok(finished(reason, expires)));
                }
                Operation::Read(_, range) => {
                    let mut reply = call.reply;
                    let result = self.read(owner, reason, expires, range, &mut reply).await;
                    let _ = reply.send(result);
                }
                _ => unreachable!(),
            }
        }
    }

    async fn read(
        &mut self,
        owner: &mut Owner,
        reason: &str,
        expires: Instant,
        range: Option<Range>,
        reply: &mut Reply,
    ) -> Result<Value> {
        if reply.is_closed() {
            return Err("cancelled");
        }
        if !self.files.readable() {
            return Err(FAILED);
        }
        let mut command = owner.command("read")?;
        command.arg("--input").arg(self.files.output());
        if let Some(r) = range {
            command
                .arg("--opening")
                .arg(r.opening.to_string())
                .arg("--from")
                .arg(r.from.to_string())
                .arg("--to")
                .arg(r.to.to_string());
        }
        let mut child = command.spawn().map_err(|_| FAILED)?;
        let deadline = Instant::now() + Duration::from_secs(16);
        let mut output = Vec::new();
        let result = {
            let collect = async {
                let mut pipe = child
                    .stdout
                    .take()
                    .ok_or(FAILED)?
                    .take(protocol::REPORT_LIMIT as u64 + 1);
                pipe.read_to_end(&mut output).await.map_err(|_| FAILED)?;
                if output.len() > protocol::REPORT_LIMIT {
                    return Err("report_too_large");
                }
                if !child.wait().await.is_ok_and(|s| s.success()) {
                    return Err(FAILED);
                }
                Ok(())
            };
            tokio::pin!(collect);
            loop {
                tokio::select! {
                    biased;
                    _ = sleep_until(expires) => break Err(UNKNOWN),
                    _ = sleep_until(deadline) => break Err(FAILED),
                    _ = reply.closed() => break Err("cancelled"),
                    result = &mut collect => break result,
                    req = owner.next() => {
                        if let Some(call) = self.control(req, true) {
                            let result = match call.op {
                                Operation::Finish(_) => Ok(finished(reason, expires)),
                                _ => Err(BUSY),
                            };
                            let _ = call.reply.send(result);
                        }
                        if self.abandoned { break Err(UNKNOWN); }
                    }
                }
            }
        };
        if let Err(code) = result {
            let _ = child.kill().await;
            return Err(code);
        }
        let report = protocol::report(&output, range, reason)?;
        if Instant::now() >= expires {
            return Err(UNKNOWN);
        }
        if !self.files.readable() {
            return Err(FAILED);
        }
        Ok(report)
    }
}
