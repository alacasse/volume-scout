//! Exercise the executable without a display, audio server or user files.
use std::{
    fs::{self, File},
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Output},
};

const EXAMPLE: &str = r#"{"version":1,"epoch":1}
{"received":1,"elapsed_ms":1,"event":{"open":1}}
{"received":2,"elapsed_ms":2,"event":{"reading":[1,{"gain":0.0,"ceiling":10.0,"mute":false,"channels":null,"map":null,"invalid":false}]}}
{"received":3,"elapsed_ms":3,"event":"ready"}
{"received":4,"elapsed_ms":4,"event":{"reading":[1,{"gain":null,"ceiling":0.5,"mute":null,"channels":[1.0],"map":["3"],"invalid":true}]}}
{"records":4,"end":{"reason":"stop","elapsed_ms":10,"last_received":4,"tail_uncertain":true,"break_received":null}}
"#;

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_volume-scout-diagnose"))
}

fn read(path: &Path, flags: &[&str]) -> Output {
    command()
        .args(["read", "--input"])
        .arg(path)
        .args(flags)
        .output()
        .unwrap()
}

fn failure(out: Output) {
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(!error.is_empty());
    assert!(!error.contains("secret"));
}

#[test]
fn repeatable_offline_output_and_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret");
    fs::write(&path, EXAMPLE).unwrap();
    let first = read(&path, &[]);
    assert!(first.status.success());
    assert!(first.stderr.is_empty());
    assert_eq!(first.stdout, read(&path, &[]).stdout);
    let summary: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(
        summary["changes"][0]["interrupted"],
        serde_json::json!(["gain", "mute"])
    );
    let detail = read(&path, &["--opening", "1", "--from", "4", "--to", "4"]);
    let details: serde_json::Value = serde_json::from_slice(&detail.stdout).unwrap();
    assert_eq!(details["readings"][0]["before"], 2);
    assert_eq!(details["readings"][0]["invalid"], true);
    assert_eq!(details["readings"][0]["map"][0], "3");
    for args in [
        &["--opening", "0"][..],
        &["--opening", "2"],
        &["--from", "2", "--to", "4"],
        &["--opening", "1", "--from", "4", "--to", "1"],
        &["--opening", "1", "--to", "4"],
        &["--opening", "1", "--opening", "1"],
        &["--socket", "secret"],
    ] {
        failure(read(&path, args));
    }
}

#[test]
fn reject_truncation_invalid_records_and_oversize_even_outside_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret");
    for invalid in [
        EXAMPLE[..EXAMPLE.len() - 1].to_string(),
        EXAMPLE.split("{\"records\"").next().unwrap().to_string(),
        EXAMPLE.replace("\"version\":1", "\"version\":2"),
        EXAMPLE.replace("\"epoch\":1", "\"epoch\":0"),
        EXAMPLE.replace("\"records\":4", "\"records\":3"),
        EXAMPLE.replace("\"received\":4", "\"received\":2"),
        EXAMPLE.replace("\"elapsed_ms\":4", "\"elapsed_ms\":2"),
        EXAMPLE.replace("\"last_received\":4", "\"last_received\":2"),
        EXAMPLE.replace("\"tail_uncertain\":true", "\"tail_uncertain\":false"),
        EXAMPLE.replace("\"stop\"", "\"lost\""),
        EXAMPLE.replace("\"stop\"", "\"secret\""),
        EXAMPLE.replace("\"ready\"", "{\"close\":1}"),
        EXAMPLE.replace("\"ready\"", "{\"open\":1}"),
        EXAMPLE.replace("\"gain\":null,", ""),
        EXAMPLE.replace("\"gain\":null", "\"gain\":-1.0"),
        EXAMPLE.replace("\"gain\":null", "\"gain\":1e9999"),
        EXAMPLE.replace("[1.0]", "[1.0,2.0]"),
        EXAMPLE.replace("[\"3\"]", "[\"secret\"]"),
        EXAMPLE.replace("\"3\"", &format!("\"{}\"", "1".repeat(4096))),
        format!("{EXAMPLE}{EXAMPLE}"),
    ] {
        fs::write(&path, invalid).unwrap();
        failure(read(&path, &["--opening", "1", "--from", "2", "--to", "2"]));
    }
    let link = dir.path().join("link");
    fs::write(&path, EXAMPLE).unwrap();
    symlink(&path, &link).unwrap();
    failure(read(&link, &[]));
    File::create(&path).unwrap().set_len((8 << 20) + 1).unwrap();
    failure(read(&path, &[]));
    failure(read(dir.path(), &[]));
}

#[test]
fn capture_requires_explicit_bounds_and_new_files() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("secret-output");
    let socket = dir.path().join("secret-absent");
    let stop = dir.path().join("secret-stop");
    let capture = || {
        let mut cmd = command();
        cmd.args(["capture", "--output"]).arg(&output);
        cmd
    };
    failure(capture().args(["--duration", "1"]).output().unwrap());
    failure(
        capture()
            .args(["--duration", "1", "--socket", "relative"])
            .output()
            .unwrap(),
    );
    for args in [
        &["--duration", "0"][..],
        &["--duration", "301"],
        &["--duration", "1", "--max-bytes", "1023"],
        &["--duration", "1", "--max-bytes", "8388609"],
        &["--duration", "1", "--stop-file", "relative"],
    ] {
        let mut cmd = capture();
        cmd.arg("--socket").arg(&socket);
        let out = cmd.args(args).output().unwrap();
        assert!(out.stderr.starts_with(b"volume-scout-diagnose capture"));
        failure(out);
    }
    let alias = command()
        .current_dir(dir.path())
        .args([
            "capture",
            "--duration",
            "1",
            "--output",
            "secret-output",
            "--stop-file",
        ])
        .arg(&output)
        .arg("--socket")
        .arg(&socket)
        .output()
        .unwrap();
    assert_eq!(alias.stderr, b"output and stop file must be distinct\n");
    failure(alias);
    let valid = || {
        let mut cmd = capture();
        cmd.args(["--duration", "1", "--socket"])
            .arg(&socket)
            .arg("--stop-file")
            .arg(&stop);
        cmd
    };
    let absent = valid().output().unwrap();
    assert_eq!(absent.stderr, b"socket connection failed\n");
    failure(absent);
    assert!(!output.exists());
    fs::write(&stop, b"secret").unwrap();
    failure(valid().output().unwrap());
    assert!(!output.exists());
    assert_eq!(fs::read(&stop).unwrap(), b"secret");
    fs::write(&output, b"secret").unwrap();
    failure(valid().output().unwrap());
    assert_eq!(fs::read(&output).unwrap(), b"secret");
}
