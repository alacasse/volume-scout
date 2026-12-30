//! Drive the installed interface over real pipes from an unrelated directory.
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::{sleep, timeout},
};

const SERVER: &str = env!("CARGO_BIN_EXE_volume-scout-mcp");
const WAIT: Duration = Duration::from_secs(7);

async fn until(done: impl Fn() -> bool) {
    timeout(WAIT, async {
        while !done() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

struct Client {
    home: TempDir,
    root: PathBuf,
    child: Child,
    replies: Lines<BufReader<ChildStdout>>,
    sequence: u64,
}

impl Client {
    async fn new(mode: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let base = home.path();
        let root = base.join("private");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let cli = base.join("trusted cli");
        fs::write(&cli, include_bytes!("fixture.py")).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let mut child = Command::new(SERVER)
            .arg("--cli")
            .arg(cli)
            .arg("--socket")
            .arg(base.join("absent socket"))
            .arg("--capture-dir")
            .arg(&root)
            .current_dir(base)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let replies = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut client = Self {
            home,
            root,
            child,
            replies,
            sequence: 0,
        };
        client.mode(mode);
        let info = client.request("initialize", json!({"capabilities":{},"clientInfo":{"name":"test","version":"1"},"protocolVersion":"2025-11-25"})).await;
        assert_eq!(info["protocolVersion"], "2025-11-25");
        client
            .send(json!({"method":"notifications/initialized"}))
            .await;
        client
    }
    fn mode(&self, value: &str) {
        fs::write(self.home.path().join("mode"), value).unwrap();
    }
    fn empty(&self) -> bool {
        self.root.read_dir().unwrap().next().is_none()
    }
    fn folder(&self) -> PathBuf {
        self.root
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path()
    }
    async fn pid(&self, op: &str) -> PathBuf {
        let path = self.home.path().join(format!("{op}.pid"));
        until(|| fs::read_to_string(&path).is_ok_and(|s| s.parse::<u32>().is_ok())).await;
        PathBuf::from(format!("/proc/{}", fs::read_to_string(path).unwrap()))
    }
    async fn send(&mut self, mut frame: Value) {
        frame["jsonrpc"] = json!("2.0");
        let data = format!("{frame}\n");
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(data.as_bytes())
            .await
            .unwrap();
    }
    async fn receive(&mut self) -> Value {
        let line = timeout(WAIT, self.replies.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!line.contains("sensitive") && !line.contains("private synthetic"));
        assert!(!line.contains(self.home.path().to_str().unwrap()));
        serde_json::from_str(&line).unwrap()
    }
    async fn begin(&mut self, method: &str, params: Value) -> u64 {
        self.sequence += 1;
        self.send(json!({"id":self.sequence,"method":method,"params":params}))
            .await;
        self.sequence
    }
    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.begin(method, params).await;
        let response = self.receive().await;
        assert_eq!(response["id"], id, "{response}");
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }
    async fn call(&mut self, name: &str, args: Value) -> Value {
        let result = self
            .request("tools/call", json!({"name":name,"arguments":args}))
            .await;
        let data = &result["structuredContent"];
        assert!(data.is_object(), "{result}");
        assert_eq!(result["isError"], data.get("code").is_some());
        data.clone()
    }
    async fn start(&mut self) -> Value {
        let ready = self.call("start_capture", json!({"duration_s":30})).await;
        assert_eq!(ready["state"], "ready", "{ready}");
        assert_eq!(ready["openings"].as_array().unwrap().len(), 2);
        assert!((1..=30_000).contains(&ready["remaining_ms"].as_u64().unwrap()));
        assert_eq!(ready["capture_id"].as_str().unwrap().len(), 32);
        json!({"capture_id":ready["capture_id"]})
    }
    async fn close(mut self) {
        self.child.stdin.take();
        let output = timeout(WAIT, self.child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty() || output.stderr == b"cleanup_incomplete\n");
        assert!(self.root.read_dir().unwrap().next().is_none());
    }
}

fn detail(id: &Value) -> Value {
    json!({"capture_id":id["capture_id"],"opening":1,"from":6,"to":6})
}

#[tokio::test]
async fn discovery_validation_and_direct_detail() {
    let mut c = Client::new("normal").await;
    let tools = c.request("tools/list", json!({})).await;
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 4);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
    assert_eq!(
        c.call(
            "start_capture",
            json!({"duration_s":2,"socket":"sensitive"})
        )
        .await["code"],
        "invalid_arguments"
    );
    assert!(c.empty() && !c.home.path().join("capture.pid").exists());
    let id = c.start().await;
    assert_eq!(
        c.call("read_capture", id.clone()).await["code"],
        "not_finalized"
    );
    assert_eq!(
        c.call("start_capture", json!({"duration_s":5})).await["code"],
        "busy"
    );
    assert_eq!(
        c.call("finish_capture", json!({"capture_id":"0".repeat(32)}))
            .await["code"],
        "unknown_capture"
    );
    let end = c.call("finish_capture", id.clone()).await;
    assert_eq!(end["reason"], "lost");
    assert_eq!(end.as_object().unwrap().len(), 2);
    assert!(end["retention_remaining_ms"].as_u64().unwrap() <= 600000);
    let report = c.call("read_capture", detail(&id)).await;
    assert_eq!(report["openings"].as_array().unwrap().len(), 1);
    assert_eq!(report["readings"][0]["reset_before"], 5);
    assert_eq!(report["readings"][0]["gain"], 0);
    assert_eq!(report["end"]["break_received"], 7);
    assert!(report.get("changes").is_none());
    assert_eq!(
        c.call("discard_capture", id.clone()).await,
        json!({"discarded":true})
    );
    assert_eq!(
        c.call("read_capture", id.clone()).await["code"],
        "unknown_capture"
    );
    c.close().await;
    let mut restarted = Client::new("normal").await;
    assert_eq!(
        restarted.call("finish_capture", id).await["code"],
        "unknown_capture"
    );
    restarted.close().await;
}

#[tokio::test]
async fn cancel_before_and_after_ready_reclaims_slot() {
    let mut c = Client::new("early").await;
    for early in [true, false] {
        let request = if early {
            c.begin(
                "tools/call",
                json!({"name":"start_capture","arguments":{"duration_s":20}}),
            )
            .await
        } else {
            c.start().await;
            c.sequence
        };
        let pid = c.pid("capture").await;
        assert!(pid.exists());
        c.send(json!({"method":"notifications/cancelled","params":{"requestId":request}}))
            .await;
        until(|| c.empty() && !pid.exists()).await;
        c.mode("normal");
    }
    c.start().await;
    c.close().await;
}

#[tokio::test]
async fn end_before_ready_and_bad_exits() {
    let mut c = Client::new("ended").await;
    let end = c.call("start_capture", json!({"duration_s":1})).await;
    assert_eq!(end["state"], "ended");
    assert_eq!(end["reason"], "duration");
    let id = json!({"capture_id":end["capture_id"]});
    assert_eq!(
        c.call("finish_capture", id.clone()).await["reason"],
        "duration"
    );
    assert_eq!(c.call("discard_capture", id).await["discarded"], true);
    for mode in ["bad_ready", "stalled"] {
        c.mode(mode);
        assert_eq!(
            c.call("start_capture", json!({"duration_s":1})).await["code"],
            "capture_failed",
            "{mode}"
        );
        assert!(c.empty());
        assert!(!c.pid("capture").await.exists());
    }
    c.close().await;
}

#[tokio::test]
async fn blocked_reader_and_concurrent_calls() {
    let mut c = Client::new("normal").await;
    let id = c.start().await;
    c.call("finish_capture", id.clone()).await;
    c.mode("blocked");
    let pending = c
        .begin("tools/call", json!({"name":"read_capture","arguments":id}))
        .await;
    let pid = c.pid("read").await;
    assert_eq!(c.call("read_capture", id.clone()).await["code"], "busy");
    assert_eq!(c.call("finish_capture", id.clone()).await["reason"], "lost");
    let discard = c
        .begin(
            "tools/call",
            json!({"name":"discard_capture","arguments":id}),
        )
        .await;
    for _ in 0..2 {
        let frame = c.receive().await;
        if frame["id"] == pending {
            assert_eq!(frame["result"]["isError"], true);
        } else {
            assert_eq!(frame["id"], discard);
            assert_eq!(frame["result"]["structuredContent"]["discarded"], true);
        }
    }
    assert!(!pid.exists());
    c.close().await;
}

#[tokio::test]
async fn eof_and_signal_stop_active_child() {
    let mut c = Client::new("normal").await;
    c.start().await;
    let pid = c.pid("capture").await;
    c.close().await;
    assert!(!pid.exists());

    let mut c = Client::new("normal").await;
    c.start().await;
    let pid = c.pid("capture").await;
    let server = rustix::process::Pid::from_raw(c.child.id().unwrap() as i32).unwrap();
    rustix::process::kill_process(server, rustix::process::Signal::TERM).unwrap();
    assert!(
        timeout(WAIT, c.child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert!(!pid.exists() && c.empty());
}

#[tokio::test]
async fn substitutions_are_neither_read_nor_deleted() {
    for symlinked in [false, true] {
        let mut c = Client::new("normal").await;
        let id = c.start().await;
        c.call("finish_capture", id.clone()).await;
        let file = c.folder().join("capture.jsonl");
        fs::remove_file(&file).unwrap();
        let unrelated = c.folder().join("unrelated");
        fs::write(&unrelated, "preserve").unwrap();
        if symlinked {
            symlink(&unrelated, &file).unwrap();
        } else {
            fs::write(&file, "replacement").unwrap();
        }
        assert_eq!(
            c.call("read_capture", id.clone()).await["code"],
            "capture_failed"
        );
        assert!(!c.home.path().join("read.pid").exists());
        assert_eq!(
            c.call("discard_capture", id).await["code"],
            "cleanup_incomplete"
        );
        assert_eq!(fs::read_to_string(&unrelated).unwrap(), "preserve");
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            if symlinked { "preserve" } else { "replacement" }
        );
        let folder = c.folder();
        fs::remove_file(file).unwrap();
        fs::remove_file(unrelated).unwrap();
        fs::remove_dir(folder).unwrap();
        c.close().await;
    }
}

#[tokio::test]
async fn large_report_is_rejected_without_losing_capture() {
    let mut c = Client::new("normal").await;
    let id = c.start().await;
    c.call("finish_capture", id.clone()).await;
    for (mode, expected) in [
        ("large", "report_too_large"),
        ("malformed", "capture_failed"),
    ] {
        c.mode(mode);
        assert_eq!(c.call("read_capture", id.clone()).await["code"], expected);
    }
    c.mode("normal");
    assert_eq!(
        c.call("read_capture", detail(&id)).await["end"]["reason"],
        "lost"
    );
    c.close().await;
}

#[tokio::test]
async fn ambiguous_outputs_survive_failed_capture() {
    for mode in ["failed", "missing", "collision"] {
        let mut c = Client::new(mode).await;
        let expected = if mode == "collision" {
            // The CLI creates its file exclusively only at finalization.
            let id = c.start().await;
            let file = c.folder().join("capture.jsonl");
            fs::write(&file, "foreign").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(
                c.call("finish_capture", id.clone()).await["code"],
                "cleanup_incomplete"
            );
            assert_eq!(
                c.call("read_capture", id).await["code"],
                "cleanup_incomplete"
            );
            assert!(!c.home.path().join("read.pid").exists());
            "foreign"
        } else {
            assert_eq!(
                c.call("start_capture", json!({"duration_s":1})).await["code"],
                "cleanup_incomplete",
                "{mode}"
            );
            "private synthetic data"
        };
        let folder = c.folder();
        let file = folder.join("capture.jsonl");
        assert_eq!(fs::read_to_string(&file).unwrap(), expected);
        assert!(!c.pid("capture").await.exists());
        fs::remove_file(file).unwrap();
        fs::remove_dir(folder).unwrap();
        c.close().await;
    }
}

#[tokio::test]
async fn moving_a_known_entry_prevents_discard_confirmation() {
    for name in ["capture.jsonl", "stop"] {
        let mut c = Client::new("normal").await;
        let id = c.start().await;
        assert_eq!(c.call("finish_capture", id.clone()).await["reason"], "lost");
        let outside = c.home.path().join("moved");
        let original = c.folder().join(name);
        let bytes = fs::read(&original).unwrap();
        fs::rename(&original, &outside).unwrap();
        assert_eq!(
            c.call("discard_capture", id.clone()).await["code"],
            "cleanup_incomplete",
            "{name}"
        );
        assert_eq!(fs::read(outside).unwrap(), bytes);
        assert_eq!(c.call("read_capture", id).await["code"], "unknown_capture");
        c.close().await;
    }
}

#[tokio::test]
async fn simultaneous_stop_and_duration_preserve_the_actual_end() {
    let mut c = Client::new("deadline").await;
    let id = c.start().await;
    let end = c.call("finish_capture", id.clone()).await;
    assert_eq!(end["reason"], "duration");
    let again = c.call("finish_capture", id.clone()).await;
    assert_eq!(again["reason"], "duration");
    assert!(again["retention_remaining_ms"].as_u64() <= end["retention_remaining_ms"].as_u64());
    assert_eq!(c.call("discard_capture", id).await["discarded"], true);
    c.close().await;
}

#[tokio::test]
async fn eof_with_a_pending_call_reaps_the_child_without_waiting_for_a_reply() {
    for mode in ["early", "blocked"] {
        let mut c = Client::new(mode).await;
        let pid = if mode == "early" {
            c.begin(
                "tools/call",
                json!({"name":"start_capture","arguments":{"duration_s":30}}),
            )
            .await;
            c.pid("capture").await
        } else {
            let id = c.start().await;
            c.call("finish_capture", id.clone()).await;
            c.begin("tools/call", json!({"name":"read_capture","arguments":id}))
                .await;
            c.pid("read").await
        };
        assert!(pid.exists());
        timeout(Duration::from_secs(3), c.close()).await.unwrap();
        assert!(!pid.exists());
    }
}
