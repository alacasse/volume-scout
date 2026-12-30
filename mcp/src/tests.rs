use crate::{
    Config, Result, UNKNOWN,
    lifecycle::{self, Call, Request},
    protocol,
    tools::{self, Operation, Range},
};
use rmcp::model::{CallToolResult, RequestId};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tokio::{
    sync::{mpsc, oneshot},
    time,
};

#[test]
fn strict_arguments_and_ranges() {
    let parse = |name, value: Value| tools::parse(name, value.as_object().unwrap().clone());
    for (duration, bytes) in [(1, 1024), (300, 8_388_608)] {
        assert!(
            parse(
                "start_capture",
                json!({"duration_s":duration,"max_bytes":bytes})
            )
            .is_ok()
        );
    }
    for invalid in [
        json!(true),
        json!("1"),
        json!(null),
        json!(0),
        json!(-1),
        json!(1.0),
        json!(301),
    ] {
        assert!(parse("start_capture", json!({"duration_s":invalid})).is_err());
    }
    for bytes in [
        json!(1023),
        json!(8_388_609),
        json!(null),
        json!(1.1),
        json!("1024"),
    ] {
        assert!(parse("start_capture", json!({"duration_s":1,"max_bytes":bytes})).is_err());
    }
    for value in [
        json!({"opening":1}),
        json!({"from":1,"to":2}),
        json!({"opening":null,"from":1,"to":2}),
        json!({"opening":1,"from":2,"to":1}),
        json!({"opening":1,"from":0,"to":1}),
        json!({"opening":1,"from":1,"to":"1"}),
        json!({"input":"forbidden"}),
    ] {
        let mut args = value;
        args["capture_id"] = json!("0".repeat(32));
        assert!(parse("read_capture", args).is_err());
    }
}

#[test]
fn maximum_summary_preserves_references() {
    // Fill both CLI collections with maximum-width references, including
    // resets, all comparison fields and an omitted tail.
    let openings: Vec<_> = (1..=512).map(|id| {
        let base=10000+id*100;
        json!({"opening":id,"opened":base,"closed":base+99,"first":base+1,"last":base+98,"count":50,"last_reset":base+25})
    }).collect();
    let changes: Vec<_> = (1..=128)
        .map(|id| {
            let base = 10000 + id * 100;
            json!({"opening":id,"before":base+96,"received":base+98,
            "changed":["gain","ceiling","mute"],"interrupted":["channels"],"resumed":["map"]})
        })
        .collect();
    let report = json!({"version":1,"epoch":1,"ready":1,"openings":openings,
        "changes":changes,"omitted":10000,
        "end":{"reason":"lost","elapsed_ms":300000,"last_received":61298,"break_received":100000,"tail_uncertain":true}});
    let decoded = protocol::report(&serde_json::to_vec(&report).unwrap(), None, "lost").unwrap();
    let result = CallToolResult::structured(decoded);
    assert_eq!(result.structured_content.as_ref(), Some(&report));
    assert!(serde_json::to_vec(&result).unwrap().len() < 1024 * 1024);
}

#[test]
fn invalid_evidence_is_not_relayed() {
    let range = Some(Range {
        opening: 1,
        from: 7,
        to: 7,
    });
    let mut report = json!({"version":1,"epoch":1,"ready":2,
        "openings":[{"opening":1,"opened":1,"closed":null,"first":3,"last":7,"count":2}],
        "readings":[{"opening":1,"received":7,"before":3,"elapsed_ms":20,"gain":0.5,"mute":null,
            "channels":[0,0],"map":["3","4"],"invalid":false,"ceiling":null,
            "changed":["gain"],"interrupted":["mute"],"resumed":["channels"]}],
        "end":{"reason":"stop","elapsed_ms":21,"last_received":7,"break_received":null,"tail_uncertain":true}});
    let check = |v: &Value| protocol::report(&serde_json::to_vec(v).unwrap(), range, "stop");
    assert_eq!(check(&report).unwrap(), report);
    for (field, value) in [
        ("map", json!(["/private"])),
        ("received", json!(8)),
        ("opening", json!(2)),
        ("resumed", json!(["sensitive"])),
        ("gain", json!("sensitive")),
        ("extra", json!(true)),
    ] {
        let mut invalid = report.clone();
        invalid["readings"][0][field] = value;
        assert!(check(&invalid).is_err());
    }
    report["readings"][0]
        .as_object_mut()
        .unwrap()
        .remove("ceiling");
    assert!(check(&report).is_err());
}

struct Harness {
    dir: TempDir,
    root: PathBuf,
    tx: mpsc::Sender<Request>,
    shutdown: mpsc::Sender<()>,
    handle: tokio::task::JoinHandle<()>,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let cli = base.join("cli");
        fs::write(&cli, include_bytes!("../tests/fixture.py")).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let root = base.join("root");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(base.join("mode"), "ended").unwrap();
        let config = Config {
            cli,
            socket: base.join("absent socket"),
            root: root.clone(),
        };
        let (tx, rx) = mpsc::channel(8);
        let (shutdown, stop) = mpsc::channel(1);
        let handle = tokio::spawn(lifecycle::run(config, rx, stop));
        Self {
            dir,
            root,
            tx,
            shutdown,
            handle,
        }
    }

    fn send(&self, op: Operation) -> oneshot::Receiver<Result<Value>> {
        let (reply, receive) = oneshot::channel();
        let call = Call {
            op,
            id: RequestId::Number(1),
            reply,
        };
        self.tx.try_send(Request::Call(call)).unwrap();
        receive
    }

    // Keep the runtime runnable while the synthetic child executes. Tokio's
    // paused clock must advance only when the test explicitly advances it.
    async fn request(&self, op: Operation) -> Result<Value> {
        let mut response = self.send(op);
        spin_until(|| !response.is_empty()).await;
        response.try_recv().unwrap()
    }
    async fn start(&self) -> String {
        self.request(Operation::Start {
            seconds: 1,
            bytes: 4 << 20,
        })
        .await
        .unwrap()["capture_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    fn empty(&self) -> bool {
        self.root.read_dir().unwrap().next().is_none()
    }
    async fn close(self) {
        self.shutdown.try_send(()).unwrap();
        self.handle.await.unwrap();
    }
}

async fn spin_until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5));
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn expiry_without_a_request_interrupts_read() {
    let h = Harness::new();
    let id = h.start().await;
    assert!(!h.empty());
    time::advance(Duration::from_secs(600)).await;
    spin_until(|| h.empty()).await;
    assert!(!h.handle.is_finished());
    assert_eq!(h.request(Operation::Finish(id)).await, Err(UNKNOWN));

    let id = h.start().await;
    time::advance(Duration::from_secs(599)).await;
    assert_eq!(
        h.request(Operation::Finish(id.clone())).await.unwrap()["retention_remaining_ms"],
        1000
    );
    fs::write(h.dir.path().join("mode"), "blocked").unwrap();
    let response = h.send(Operation::Read(id.clone(), None));
    let pid = h.dir.path().join("read.pid");
    spin_until(|| fs::read_to_string(&pid).is_ok_and(|s| s.parse::<u32>().is_ok())).await;
    let child = PathBuf::from(format!("/proc/{}", fs::read_to_string(pid).unwrap()));
    assert!(child.exists());
    time::advance(Duration::from_secs(1)).await;
    spin_until(|| h.empty()).await;
    assert_eq!(response.await.unwrap(), Err(UNKNOWN));
    assert!(!child.exists());
    assert_eq!(h.request(Operation::Read(id, None)).await, Err(UNKNOWN));
    h.close().await;
}

#[tokio::test(start_paused = true)]
async fn rate_limit_does_not_block_cleanup() {
    let h = Harness::new();
    let id = h.start().await;
    fs::write(h.dir.path().join("mode"), "malformed").unwrap();
    for _ in 1..16 {
        assert_eq!(
            h.request(Operation::Read(id.clone(), None)).await,
            Err("capture_failed")
        );
    }
    assert_eq!(
        h.request(Operation::Read(id.clone(), None)).await,
        Err("rate_limited")
    );
    assert_eq!(
        h.request(Operation::Finish(id.clone())).await.unwrap()["reason"],
        "duration"
    );
    assert_eq!(
        h.request(Operation::Discard(id)).await.unwrap()["discarded"],
        true
    );
    assert!(h.empty());
    assert_eq!(
        h.request(Operation::Start {
            seconds: 1,
            bytes: 4 << 20
        })
        .await,
        Err("rate_limited")
    );
    time::advance(Duration::from_secs(1)).await;
    fs::write(h.dir.path().join("mode"), "ended").unwrap();
    h.start().await;
    h.close().await;
}
