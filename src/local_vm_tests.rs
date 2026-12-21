//! Only the non-bench lib test binary inside tools/veto-vm runs this test.
use super::*;
use std::{os::unix::process::CommandExt, time::Duration};

fn sample(checks: &Checks, last: bool) -> Veto {
    // Exercise the normal worker. There is deliberately no profile in the VM.
    let check = checks
        .request(&Target::fixture(), last)
        .unwrap()
        .recv_blocking()
        .unwrap();
    assert!(!check.disk);
    check.veto
}

#[test]
#[ignore = "requires the disposable guest built by tools/veto-vm"]
fn native_veto() {
    assert!(
        std::fs::read_to_string("/proc/cmdline")
            .unwrap()
            .split_whitespace()
            .any(|v| v == "scout_veto_vm=1")
    );
    println!(); // End the test harness prefix before evidence lines.
    let (checks, worker) = Checks::start();
    match std::env::var("SCOUT_VM_CASE").as_deref() {
        Ok("missing") => {
            assert!(!std::path::Path::new("/usr/bin/pgrep").exists());
            for last in [false, true] {
                let v = sample(&checks, last);
                assert!(matches!(v, Veto::Unknown) && !v.allows(Instant::now()));
            }
            println!("VM missing pgrep: unknown at both checks");
        }
        Ok("hidden") => {
            assert_eq!(std::process::id(), 1);
            for last in [false, true] {
                assert!(matches!(sample(&checks, last), Veto::Clear(_)));
            }
            println!("VM hidden: no match at both checks despite live fixture");
        }
        Ok("visible") => {
            for last in [false, true] {
                let v = sample(&checks, last);
                assert!(v.allows(Instant::now()));
                let Veto::Clear(t) = v else { unreachable!() };
                assert!(!v.allows(t + Duration::from_millis(250)));
            }
            println!("VM empty: fresh no-match at both checks, stale refused");
            // The guest supplies an inert process at the player path. No audio.
            let (players, supervisor) = Players::start();
            let lease = players
                .launch(Key::AppName("fixture".into()), "silent".into())
                .unwrap();
            let pid = lease.started.recv_blocking().unwrap();
            let mut fixture = Command::new("/pause")
                .arg0("python3")
                .arg("/usr/lib/chatgpt/resources/native/dictation-ducking")
                .spawn()
                .unwrap();
            let result = std::panic::catch_unwind(|| {
                for last in [true, false] {
                    let v = sample(&checks, last);
                    assert!(matches!(v, Veto::Active) && !v.allows(Instant::now()));
                }
                println!("VM visible: late and admission veto");
                assert_eq!(lease.check().unwrap().recv_blocking().unwrap(), pid);
                lease.live.close();
                assert!(lease.stopped.recv_blocking().unwrap());
                assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
                println!("VM supervised child reaped");
                // The outer process retains the fixture, the nested PID
                // namespace and its fresh procfs cannot see it.
                let status = Command::new("/usr/bin/unshare")
                    .args([
                        "--pid",
                        "--fork",
                        "--mount-proc",
                        "/test",
                        "--ignored",
                        "--exact",
                        "local::vm_tests::native_veto",
                        "--nocapture",
                    ])
                    .env("SCOUT_VM_CASE", "hidden")
                    .status()
                    .unwrap();
                assert!(status.success());
                assert!(matches!(sample(&checks, true), Veto::Active));
            });
            let _ = fixture.kill();
            fixture.wait().unwrap();
            drop(players);
            supervisor.join().unwrap();
            if let Err(payload) = result {
                std::panic::resume_unwind(payload);
            }
        }
        _ => panic!("missing VM case"),
    }
    drop(checks);
    worker.join().unwrap();
}
