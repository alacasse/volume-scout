use super::*;
use crate::{Selection, read};
use audio_engine::{Epoch, Levels, Serial, StreamId};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt};
use volume_scout_observer::{Event as Input, Identity, LivePlaybacks};

fn stream(id: u64) -> StreamId {
    StreamId {
        epoch: Epoch(1),
        serial: Serial(id),
    }
}

struct Source {
    catalog: Catalog,
    live: LivePlaybacks,
    recorder: Recorder,
    received: u64,
}

impl Source {
    fn new(limit: usize) -> Self {
        let mut catalog = Catalog::new([]).unwrap();
        let live = LivePlaybacks::new(&mut catalog, Epoch(1));
        Self {
            catalog,
            live,
            recorder: Recorder::new(limit),
            received: 0,
        }
    }

    fn push(&mut self, input: Input) -> Option<Reason> {
        let t = self
            .live
            .apply(&mut self.catalog, Epoch(1), &input)
            .unwrap();
        self.received = t.received;
        // Match the native session's projection for these synthetic inputs.
        let visible = match input {
            Input::Props(s, _) | Input::Identified(s, _) => self.live.playback_id(s).is_some(),
            _ => true,
        };
        self.recorder.accept(
            &t,
            visible,
            |id| self.live.measurement(id).is_some(),
            Duration::from_millis(self.received),
            Duration::from_secs(300),
        )
    }

    fn add(&mut self, input: Input) {
        assert_eq!(self.push(input), None);
    }

    fn save(self, path: &Path, reason: Reason) {
        self.recorder.finish(path, reason, self.received).unwrap();
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

fn inspect(
    path: &Path,
    opening: Option<u64>,
    range: Option<std::ops::RangeInclusive<u64>>,
) -> Value {
    let mut file = tempfile::tempfile().unwrap();
    read::run(
        path,
        Selection { opening, range },
        file.try_clone().unwrap(),
    )
    .unwrap();
    std::io::Seek::rewind(&mut file).unwrap();
    serde_json::from_reader(file).unwrap()
}

fn labels(a: &str, b: &str) -> Option<Vec<String>> {
    Some(vec![a.to_string(), b.to_string()])
}

#[test]
fn common_example_discovery_through_reopening() {
    let mut source = Source::new(64 * 1024);
    let name = Identity::new(None, Some("Zen"), None, None);
    for n in 1..=4 {
        source.add(Input::Added(stream(n)));
        source.add(Input::Identified(stream(n), name.clone()));
    }
    let mut levels = Levels {
        gain: Some(1.),
        ceiling: Some(10.),
        mute: Some(false),
        channels: Some(vec![1., 1.]),
        map: labels("FL", "FR"),
        ..Levels::default()
    };
    source.add(Input::Props(stream(1), levels.clone()));
    source.add(Input::Props(
        stream(2),
        Levels {
            map: labels("FL", "FR"),
            ..Levels::default()
        },
    ));
    source.add(Input::Props(
        stream(4),
        Levels {
            channels: Some(vec![1., 1.]),
            ..Levels::default()
        },
    ));
    while source.received < 39 {
        source.add(Input::State(stream(1), audio_engine::NodeState::Running));
    }
    source.add(Input::Ready);
    let ready: Value = serde_json::from_slice(&source.recorder.signal()).unwrap();
    assert_eq!(
        ready["openings"],
        json!([
            {"opening":1,"gain":true,"ceiling":true,"mute":true,"channels":true,"map":true},
            {"opening":2,"gain":false,"ceiling":false,"mute":false,"channels":false,"map":true},
            {"opening":3,"gain":false,"ceiling":false,"mute":false,"channels":false,"map":false},
            {"opening":4,"gain":false,"ceiling":false,"mute":false,"channels":true,"map":false}
        ])
    );
    for n in 41..=54 {
        match n {
            42 => levels.gain = Some(0.25),
            43 => levels.mute = Some(true),
            44 => {
                source.add(Input::Props(
                    stream(3),
                    Levels {
                        ceiling: Some(0.5),
                        ..Levels::default()
                    },
                ));
                continue;
            }
            45 => {
                levels.gain = Some(1.);
                levels.mute = Some(false);
            }
            46 => levels.channels = Some(vec![0., 0.5]),
            47 => {
                levels.channels = Some(vec![0.5, 0.]);
                levels.map = labels("FR", "FL");
            }
            48 => levels.map = labels("FL", "FR"),
            49 => {
                levels.map = None;
                levels.channels = Some(vec![0., 0.]);
            }
            50 => levels.channels = Some(vec![0., 1.]),
            51 => levels.map = labels("FL", "FR"),
            52 => {
                levels.gain = Some(0.);
                levels.ceiling = Some(0.);
                levels.mute = Some(true);
                levels.channels = Some(vec![1., 0.]);
            }
            54 => levels.gain = Some(1.),
            _ => {}
        }
        source.add(Input::Props(stream(3), levels.clone()));
    }
    source.add(Input::Removed(stream(3)));
    source.add(Input::Added(stream(3)));
    source.add(Input::Props(
        stream(3),
        Levels {
            gain: Some(0.),
            ..Levels::default()
        },
    ));
    source.add(Input::Identified(stream(3), name));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture");
    source.save(&path, Reason::Stop);
    assert!(!fs::read_to_string(&path).unwrap().contains("Zen"));
    let report = inspect(&path, None, None);
    assert_eq!(
        report["openings"][2],
        json!({"opening":3,"opened":5,"closed":55,"first":41,"last":54,"count":14})
    );
    assert_eq!(report["openings"][0]["first"], 9);
    assert_eq!(report["ready"], 40);
    assert_eq!(report["end"]["last_received"], 57);
    let changes = report["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 12);
    assert!(changes.iter().all(|c| c["opening"] == 3));
    assert_eq!(changes[0]["changed"], json!(["gain"]));
    assert_eq!(changes[1]["changed"], json!(["mute"]));
    assert_eq!(changes[2]["changed"], json!(["ceiling"]));
    assert_eq!(
        changes[2]["interrupted"],
        json!(["gain", "mute", "channels", "map"])
    );
    assert_eq!(changes[3]["changed"], json!(["ceiling"]));
    assert_eq!(changes[3]["resumed"], changes[2]["interrupted"]);
    assert_eq!(changes[4]["changed"], json!(["channels"]));
    assert_eq!(changes[5]["changed"], json!(["channels", "map"]));
    assert_eq!(changes[6]["changed"], json!(["map"]));
    assert_eq!(changes[7]["interrupted"], json!(["map"]));
    assert_eq!(changes[8]["interrupted"], json!([]));
    assert_eq!(changes[9]["resumed"], json!(["map"]));
    assert_eq!(
        changes[10]["changed"],
        json!(["gain", "ceiling", "mute", "channels"])
    );
    assert_eq!(changes[11]["before"], 53);
    assert_eq!(changes[11]["received"], 54);
    let rows = inspect(&path, Some(3), Some(41..=45));
    let rows = rows["readings"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["gain"], 1.0);
    assert_eq!(rows[1]["gain"], 0.25);
    assert_eq!(rows[1]["channels"], rows[0]["channels"]);
    assert_eq!(rows[3]["gain"], Value::Null);
    assert_eq!(rows[4]["before"], 44);
    assert_eq!(
        inspect(&path, Some(3), Some(54..=54))["readings"][0]["before"],
        53
    );
    assert_eq!(
        inspect(&path, Some(5), None)["readings"][0]["before"],
        Value::Null
    );
}

#[test]
fn withdraw_before_and_after_ready_even_without_a_change() {
    let mut source = Source::new(16 * 1024);
    let identity = Identity::new(Some("private.id"), Some("Private"), None, None);
    for n in 1..=3 {
        source.add(Input::Added(stream(n)));
        source.add(Input::Props(
            stream(n),
            Levels {
                gain: Some(n as f64),
                ..Levels::default()
            },
        ));
    }
    source.add(Input::Identified(
        stream(2),
        identity.clone().reserved_player(),
    ));
    source.add(Input::Props(
        stream(1),
        Levels {
            mute: Some(false),
            ..Levels::default()
        },
    ));
    source.add(Input::Ready);
    assert_eq!(
        serde_json::from_slice::<Value>(&source.recorder.signal()).unwrap(),
        json!({
            "event":"ready", "openings":[
                {"opening":1,"gain":false,"mute":true,"ceiling":false,"channels":false,"map":false},
                {"opening":3,"gain":true,"mute":false,"ceiling":false,"channels":false,"map":false}
            ]
        })
    );
    source.add(Input::Props(
        stream(3),
        Levels {
            gain: Some(123.45),
            ..Levels::default()
        },
    ));
    source.add(Input::Identified(
        stream(3),
        identity.clone().reserved_player(),
    ));
    source.add(Input::Identified(stream(3), identity));
    source.add(Input::Props(stream(3), Levels::default()));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture");
    source.save(&path, Reason::Stop);
    let file = fs::read_to_string(&path).unwrap();
    for text in [
        "123.45",
        "Private",
        "private.id",
        "[3,",
        "[2,",
        "\"open\":2",
        "\"open\":3",
    ] {
        assert!(!file.contains(text));
    }
    let summary = inspect(&path, None, None);
    assert_eq!(summary["openings"].as_array().unwrap().len(), 1);
    assert_eq!(summary["end"]["last_received"], 8);
}

#[test]
fn breaks_do_not_manufacture_closures_or_ready() {
    for (event, reason) in [(Input::Lost, Reason::Lost), (Input::Gap, Reason::Gap)] {
        let mut source = Source::new(1024);
        source.add(Input::Added(stream(1)));
        source.add(Input::Props(stream(1), Levels::default()));
        assert_eq!(source.push(event), Some(reason));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture");
        source.save(&path, reason);
        let summary = inspect(&path, None, None);
        assert_eq!(summary["end"]["break_received"], 3);
        assert_eq!(summary["end"]["last_received"], 2);
        assert_eq!(summary["end"]["tail_uncertain"], true);
        assert_eq!(summary["openings"][0]["closed"], Value::Null);
        assert_eq!(summary["ready"], Value::Null);
    }
}

#[test]
fn quota_keeps_footer_and_never_overwrites() {
    let mut source = Source::new(1024);
    source.add(Input::Ready);
    source.add(Input::Added(stream(1)));
    loop {
        let result = source.push(Input::Props(stream(1), Levels::default()));
        if result.is_some() {
            assert_eq!(result, Some(Reason::Quota));
            break;
        }
    }
    let last = source.received - 1;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture");
    source.save(&path, Reason::Quota);
    let bytes = fs::read(&path).unwrap();
    assert!(bytes.len() <= 1024);
    let summary = inspect(&path, None, None);
    assert_eq!(summary["end"]["last_received"], last);
    assert_eq!(summary["end"]["reason"], "quota");
    assert!(Recorder::new(1024).finish(&path, Reason::Stop, 1).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn summary_omits_only_changes_and_detail_retains_every_measurement() {
    let mut source = Source::new(128 * 1024);
    source.add(Input::Added(stream(1)));
    for n in 0..133 {
        source.add(Input::Props(
            stream(1),
            Levels {
                gain: Some(n as f64),
                ..Levels::default()
            },
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture");
    source.save(&path, Reason::Stop);
    let summary = inspect(&path, None, None);
    assert_eq!(summary["omitted"], 4);
    assert_eq!(summary["changes"].as_array().unwrap().len(), 128);
    let readings = inspect(&path, Some(1), None);
    assert_eq!(readings["readings"].as_array().unwrap().len(), 133);
}

#[test]
fn broken_or_blocked_reader_cannot_hold_the_recorder() {
    use std::os::fd::OwnedFd;
    let (reader, writer) = io::pipe().unwrap();
    let file = File::from(OwnedFd::from(writer));
    let start = Instant::now();
    assert!(!notify(&file, vec![0; 2 << 20], Duration::from_millis(50)));
    assert!(!reader_lost(&file));
    drop(reader);
    assert!(reader_lost(&file));
    assert!(!notify(&file, vec![0], Duration::from_millis(50)));
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn discovery_and_duration_are_independent() {
    let s = Duration::from_secs;
    assert_eq!(expired(s(1), s(1), false), Some(Reason::Duration));
    assert_eq!(expired(s(5), s(60), false), Some(Reason::DiscoveryTimeout));
    assert_eq!(expired(s(5), s(60), true), None);
    assert_eq!(expired(s(60), s(60), true), Some(Reason::Duration));
}

#[test]
fn contradictory_identification_resets_only_the_affected_series() {
    let mut source = Source::new(8192);
    let original = Identity::new(None, Some("Zen"), Some("first"), None);
    let revised = Identity::new(None, Some("Zen"), Some("second"), None);
    let gain = |n, gain| {
        Input::Props(
            stream(n),
            Levels {
                gain: Some(gain),
                ..Levels::default()
            },
        )
    };
    for n in 1..=2 {
        source.add(Input::Added(stream(n)));
        source.add(Input::Identified(stream(n), original.clone()));
        source.add(gain(n, 1.));
    }
    source.add(Input::Identified(stream(1), revised.clone()));
    source.add(Input::Identified(stream(1), revised));
    source.add(Input::Identified(stream(2), original.clone()));
    source.add(Input::Ready);
    let ready: Value = serde_json::from_slice(&source.recorder.signal()).unwrap();
    assert_eq!(ready["openings"][0]["gain"], false);
    assert_eq!(ready["openings"][1]["gain"], true);
    source.add(gain(1, 0.25));
    source.add(gain(2, 0.25));
    // A second boundary has no subsequent reading to carry reset_before.
    source.add(Input::Identified(stream(1), original));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture");
    source.save(&path, Reason::Stop);
    let summary = inspect(&path, None, None);
    assert_eq!(summary["openings"][0]["last_reset"], 13);
    assert_eq!(summary["openings"][0]["last"], 11);
    assert_eq!(summary["changes"].as_array().unwrap().len(), 1);
    assert_eq!(summary["changes"][0]["opening"], 2);
    assert_eq!(summary["changes"][0]["before"], 6);
    let rows = inspect(&path, Some(1), None);
    assert_eq!(rows["readings"][0]["gain"], 1.);
    assert_eq!(rows["readings"][1]["before"], Value::Null);
    assert_eq!(rows["readings"][1]["reset_before"], 7);
    assert_eq!(rows["readings"][1]["changed"], json!([]));
}

#[test]
fn poll_at_deadline_can_withdraw_but_cannot_extend_evidence() {
    let mut source = Source::new(1024);
    source.add(Input::Added(stream(1)));
    source.add(Input::Props(stream(1), Levels::default()));
    let t = source
        .live
        .apply(
            &mut source.catalog,
            Epoch(1),
            &Input::Props(stream(1), Levels::default()),
        )
        .unwrap();
    for (elapsed, duration, expected) in [
        (1004, 1, Reason::Duration),
        (5000, 60, Reason::DiscoveryTimeout),
    ] {
        assert_eq!(
            source.recorder.accept(
                &t,
                true,
                |_| true,
                Duration::from_millis(elapsed),
                Duration::from_secs(duration)
            ),
            Some(expected)
        );
        assert_eq!(source.recorder.records.len(), 2);
    }
    let reserved = Identity::new(None, None, None, None).reserved_player();
    let t = source
        .live
        .apply(
            &mut source.catalog,
            Epoch(1),
            &Input::Identified(stream(1), reserved),
        )
        .unwrap();
    assert_eq!(
        source.recorder.accept(
            &t,
            false,
            |_| false,
            Duration::from_secs(1),
            Duration::from_secs(1)
        ),
        Some(Reason::Duration)
    );
    assert!(source.recorder.records.is_empty());
}
