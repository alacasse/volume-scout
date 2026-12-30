//! Synthetic peers only. No GTK, observation, preferences files or desktop.
use super::*;
use std::{
    ffi::OsString,
    io::Read,
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
use volume_scout_panel_contract as wire;

const POLL: Request = Request::Poll { v: 1 };
const QUIT: Request = Request::Quit { v: 1 };
const FAVORITE: Request = Request::Favorite {
    v: 1,
    app: AppId(4),
    value: true,
};

fn startup() -> Startup {
    serde_json::from_str(
        r#"{
        "appearance":"system","language":"system","lang":"en","editable":true,
        "languages":[{"id":"en","name":"English"},{"id":"fr","name":"Français"}],
        "version":"1","license":"MIT","error":null
    }"#,
    )
    .unwrap()
}

fn frame(saves: u64) -> Update {
    let mut frame: Update = serde_json::from_str(
        r#"{
        "status":"ready","status_text":"","status_detail":"","warnings":"","startup_errors":"",
        "history_failed":false,"profile_warning":false,"editable":true,"saves":0,"save_error":null,
        "scanning":false,"can_add_studio":true,"scan_status":"","recent":[],
        "snapshot":{"freshness":"unknown","apps":[],"history":[],"profiles":[],
            "unattributed_group":{"opening_terms":[],"summary":"","differences":"",
                "highlights":[],"search":"","orders":[],"identical":[],"measurements":[],
                "titles":["","","","","","","",""]}}
    }"#,
    )
    .unwrap();
    frame.saves = saves;
    frame
}

fn ok() -> Reply {
    Reply {
        v: 1,
        lang: "en".into(),
        demo: false,
        ok: true,
        error: None,
        pending: false,
        quit: false,
        update: None,
        next_lang: None,
    }
}

fn update(frame: Update) -> Reply {
    Reply {
        update: Some(frame),
        ..ok()
    }
}

fn reject() -> Reply {
    Reply {
        ok: false,
        error: Some("Rejected".into()),
        ..ok()
    }
}

fn preferences(appearance: &str, language: &str) -> Request {
    Request::Preferences {
        v: 1,
        appearance: appearance.into(),
        language: language.into(),
    }
}

fn saved(lang: &str) -> Reply {
    Reply {
        next_lang: Some(lang.into()),
        ..ok()
    }
}

struct Peer {
    rx: Receiver<Request>,
    tx: Sender<(Request, Reply)>,
}

impl Peer {
    fn new(startup: Startup, demo: bool) -> (Session, Self) {
        validate(&startup).unwrap();
        let (send, rx) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let mut session = Session::new(startup, demo, Channel { send, replies });
        session.frame = Some(Rc::new(frame(0)));
        (session, Self { rx, tx })
    }

    fn send(&self, request: Request, reply: Reply) {
        assert_eq!(self.rx.try_recv().unwrap(), request);
        self.tx.send((request, reply)).unwrap();
    }

    fn idle(&self) {
        assert_eq!(self.rx.try_recv(), Err(TryRecvError::Empty));
    }
}

#[test]
fn startup_requires_exact_args_and_valid_catalogs() {
    let data = serde_json::to_string(&startup()).unwrap();
    let parse =
        |args: &[&str]| transport::arguments(&args.iter().map(OsString::from).collect::<Vec<_>>());
    for args in [
        &[][..],
        &["--demo"],
        &["--preferences", "null"],
        &["--stdio", &data],
        &["--preferences", &data, "--demo"],
        &["--demo", "--demo", "--preferences", &data],
    ] {
        assert!(parse(args).is_err());
    }
    assert_eq!(
        parse(&["--preferences", &data]).unwrap(),
        (startup(), false)
    );
    assert_eq!(
        parse(&["--demo", "--preferences", &data]).unwrap(),
        (startup(), true)
    );
    for invalid in [
        Startup {
            lang: "xx".into(),
            ..startup()
        },
        Startup {
            language: "fr".into(),
            ..startup()
        },
        Startup {
            appearance: "sepia".into(),
            ..startup()
        },
        Startup {
            languages: vec![startup().languages[0].clone(); 2],
            ..startup()
        },
    ] {
        assert!(validate(&invalid).is_err());
    }
}

#[test]
fn ordered_pipe_waits_for_large_frame_and_preserves_state_on_null() {
    let (local, remote) = UnixStream::pair().unwrap();
    remote
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut input = BufReader::new(remote.try_clone().unwrap());
    let mut output = remote;
    let mut session = Session::connect(
        startup(),
        false,
        BufReader::new(local.try_clone().unwrap()),
        local,
    )
    .unwrap();
    session.poll();
    session.poll();
    session.close();
    assert!(!session.poll_due());
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), POLL);
    input.get_ref().set_nonblocking(true).unwrap();
    assert_eq!(
        input.read(&mut [0]).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    input.get_ref().set_nonblocking(false).unwrap();
    assert!(session.receive().is_empty());
    let mut large = frame(0);
    large.status_text = "Démo\n🎤".repeat(32768);
    writeln!(
        output,
        "{}",
        serde_json::to_string(&update(large.clone())).unwrap()
    )
    .unwrap();
    line.clear();
    input.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), QUIT);
    assert_eq!(session.receive(), [Event::Updated]);
    assert_eq!(session.frame.as_deref(), Some(&large));
    writeln!(
        output,
        "{}",
        serde_json::to_string(&Reply { quit: true, ..ok() }).unwrap()
    )
    .unwrap();
    assert_eq!(await_event(&mut session), [Event::Quit]);

    let (mut session, peer) = Peer::new(startup(), false);
    let old = session.frame.clone().unwrap();
    session.poll();
    peer.send(POLL, ok());
    assert!(session.receive().is_empty());
    assert!(Rc::ptr_eq(&old, session.frame.as_ref().unwrap()));
    assert!(session.poll_due());
}

fn await_event(session: &mut Session) -> Vec<Event> {
    for _ in 0..500 {
        let events = session.receive();
        if !events.is_empty() {
            return events;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("worker did not respond");
}

#[test]
fn eof_truncation_corruption_or_incompatible_reply_disables_actions() {
    let encode =
        |reply: Reply| format!("{}\n", serde_json::to_string(&reply).unwrap()).into_bytes();
    let mut truncated = encode(ok());
    truncated.pop();
    for bytes in [
        vec![],
        vec![255, 10],
        b"{}\n".to_vec(),
        truncated,
        encode(Reply { v: 2, ..ok() }),
        encode(Reply {
            lang: "fr".into(),
            ..ok()
        }),
        encode(Reply { demo: true, ..ok() }),
        encode(Reply { quit: true, ..ok() }),
        encode(reject()),
    ] {
        let mut session =
            Session::connect(startup(), false, io::Cursor::new(bytes), io::sink()).unwrap();
        session.poll();
        assert_eq!(await_event(&mut session), [Event::Failed]);
        assert!(session.failed.is_some());
        assert!(!session.poll_due() && !session.refresh() && !session.choose("dark", "fr"));
        session.close();
        assert_eq!(session.receive(), [Event::Quit]);
    }
}

#[test]
fn lost_session_uses_the_window_language() {
    for (lang, expected) in [
        ("en", "Lost or incompatible panel session"),
        (
            "fr",
            "La session du panneau est interrompue ou incompatible.",
        ),
    ] {
        let reply = Reply {
            lang: lang.into(),
            ..ok()
        };
        for bytes in [vec![], serde_json::to_vec(&reply).unwrap()] {
            let settings = Startup {
                lang: lang.into(),
                ..startup()
            };
            let mut session =
                Session::connect(settings, false, io::Cursor::new(bytes), io::sink()).unwrap();
            session.poll();
            assert_eq!(await_event(&mut session), [Event::Failed]);
            assert_eq!(session.failed.as_deref(), Some(expected));
        }
    }
}

#[test]
fn refresh_waits_for_a_post_acknowledgement_frame() {
    let (mut s, peer) = Peer::new(startup(), false);
    let refresh = Request::Refresh { v: 1 };
    s.poll();
    assert!(s.refresh());
    assert!(s.choose("dark", "system"));
    peer.send(POLL, update(frame(0)));
    assert_eq!(s.receive(), [Event::Updated]);
    assert!(!s.refresh());
    peer.send(refresh.clone(), ok());
    assert!(s.receive().is_empty());
    assert!(!s.refresh());
    peer.send(preferences("dark", "system"), saved("en"));
    assert_eq!(s.receive(), [Event::Preferences]);
    assert!(!s.refresh());
    s.poll();
    peer.send(POLL, ok());
    assert!(s.receive().is_empty());
    assert!(!s.refresh());
    // A fast scan can be complete before its first published frame.
    s.poll();
    peer.send(POLL, update(frame(0)));
    assert_eq!(s.receive(), [Event::Updated]);
    assert!(s.refresh());
    peer.send(refresh.clone(), reject());
    assert_eq!(s.receive(), [Event::Notice("Rejected".into())]);
    assert!(s.refresh());
    let mut busy = frame(0);
    busy.scanning = true;
    peer.send(refresh, update(busy));
    assert_eq!(s.receive(), [Event::Updated]);
    assert!(!s.refresh());
    s.poll();
    peer.send(POLL, update(frame(0)));
    assert_eq!(s.receive(), [Event::Updated]);
    assert!(s.refresh());
}

#[test]
fn prior_poll_cannot_acknowledge_favorite_and_refresh_can_complete_it() {
    let (mut s, peer) = Peer::new(startup(), false);
    s.poll();
    assert!(s.favorite(AppId(4), true));
    assert!(!s.favorite(AppId(3), false));
    s.close();
    peer.send(POLL, update(frame(0)));
    peer.send(
        FAVORITE,
        Reply {
            pending: true,
            ..ok()
        },
    );
    assert_eq!(s.receive(), [Event::Updated]);
    assert!(s.saving && !s.poll_due());
    assert!(s.receive().is_empty());
    assert!(s.saving && s.poll_due());
    assert!(s.refresh());
    assert!(!s.refresh());
    peer.send(Request::Refresh { v: 1 }, update(frame(1)));
    assert_eq!(s.receive(), [Event::Updated]);
    assert!(!s.saving);
    s.close();
    s.poll();
    peer.send(QUIT, Reply { quit: true, ..ok() });
    assert_eq!(s.receive(), [Event::Quit]);
    peer.idle();
}

#[test]
fn rejected_action_is_recoverable_missing_favorite_result_is_fatal() {
    let (mut s, peer) = Peer::new(startup(), false);
    assert!(s.favorite(AppId(4), true));
    s.close();
    peer.send(FAVORITE, reject());
    assert_eq!(
        s.receive(),
        [Event::Updated, Event::Notice("Rejected".into())]
    );
    assert!(!s.saving && s.poll_due());
    peer.idle();
    assert!(s.favorite(AppId(4), true));
    peer.send(FAVORITE, update(frame(0)));
    assert_eq!(s.receive(), [Event::Failed]);
    assert!(!s.favorite(AppId(4), true));
}

#[test]
fn missing_save_error_never_confirms_a_favorite_or_closes_the_window() {
    let input = serde_json::to_string(&update(frame(1))).unwrap();
    let missing = input.replace(r#""save_error":null,"#, "");
    assert_ne!(input, missing);
    let input = format!("{missing}\n");
    let mut s = Session::connect(startup(), false, io::Cursor::new(input), io::sink()).unwrap();
    s.frame = Some(Rc::new(frame(0)));
    assert!(s.favorite(AppId(4), true));
    s.close();
    assert_eq!(await_event(&mut s), [Event::Failed]);
    assert_eq!(s.frame.as_ref().unwrap().saves, 0);
    assert!(s.receive().is_empty());
}

#[test]
fn latest_pair_waits_for_confirmation_and_failure_restores_last_success() {
    for fail in [false, true] {
        let (mut s, peer) = Peer::new(startup(), false);
        assert!(s.choose("dark", "system"));
        assert!(s.choose("light", "system"));
        assert!(s.choose("system", "fr"));
        assert_eq!(s.appearance, "system");
        s.close();
        peer.send(preferences("dark", "system"), saved("en"));
        peer.idle();
        assert_eq!(s.receive(), [Event::Preferences]);
        assert!(s.pending());
        peer.send(
            preferences("system", "fr"),
            if fail { reject() } else { saved("fr") },
        );
        assert_eq!(s.receive(), [Event::Preferences]);
        assert!(!s.pending());
        if fail {
            assert_eq!((&*s.appearance, &*s.language), ("dark", "system"));
            assert_eq!(s.error.as_deref(), Some("Rejected"));
            peer.idle();
        } else {
            assert_eq!(s.next_lang, "fr");
            assert_eq!(s.startup.lang, "en");
            peer.send(QUIT, Reply { quit: true, ..ok() });
            assert_eq!(s.receive(), [Event::Quit]);
        }
    }
}

#[test]
fn simultaneous_writes_settle_independently_in_both_orders() {
    for delayed in [false, true] {
        for (fail_favorite, fail_preferences) in [(true, false), (false, true), (false, false)] {
            for close in [false, true] {
                let (mut s, peer) = Peer::new(startup(), false);
                assert!(s.favorite(AppId(4), true));
                assert!(s.choose("dark", "fr"));
                assert!(!s.restart(false));
                if close {
                    s.close();
                }
                let mut result = frame(1);
                if fail_favorite {
                    result.save_error = Some("Conflict".into());
                }
                peer.send(
                    FAVORITE,
                    if delayed {
                        Reply {
                            pending: true,
                            ..ok()
                        }
                    } else {
                        update(result.clone())
                    },
                );
                let mut events = s.receive();
                assert!(!events.contains(&Event::OfferRestart));
                // Preferences can never confirm a favorite, even if pending=false.
                peer.send(
                    preferences("dark", "fr"),
                    if fail_preferences {
                        reject()
                    } else {
                        saved("fr")
                    },
                );
                events.extend(s.receive());
                if delayed {
                    assert!(s.saving && s.poll_due());
                    assert!(!events.contains(&Event::OfferRestart));
                    s.poll();
                    peer.send(POLL, update(result));
                    events.extend(s.receive());
                }
                assert!(!s.saving && !s.pending());
                assert_eq!(s.language, if fail_preferences { "system" } else { "fr" });
                assert_eq!(s.error.is_some(), fail_preferences);
                assert_eq!(
                    s.frame.as_ref().unwrap().save_error.is_some(),
                    fail_favorite
                );
                let success = !fail_favorite && !fail_preferences;
                assert_eq!(events.contains(&Event::OfferRestart), success && !close);
                if success && close {
                    peer.send(QUIT, Reply { quit: true, ..ok() });
                    assert_eq!(s.receive(), [Event::Quit]);
                } else {
                    peer.idle();
                    assert!(s.poll_due());
                    // A later appearance change cannot replay a suppressed prompt.
                    s.choose("light", &s.language.clone());
                    peer.send(preferences("light", &s.language), saved(&s.next_lang));
                    assert_eq!(s.receive(), [Event::Preferences]);
                }
            }
        }
    }
}

#[test]
fn only_final_effective_language_prompts_and_later_keeps_polling() {
    let (mut s, peer) = Peer::new(startup(), false);
    s.choose("system", "fr");
    s.choose("dark", "system");
    peer.send(preferences("system", "fr"), saved("fr"));
    assert_eq!(s.receive(), [Event::Preferences]);
    peer.send(preferences("dark", "system"), saved("en"));
    assert_eq!(s.receive(), [Event::Preferences]);
    s.choose("light", "fr");
    s.choose("dark", "fr");
    peer.send(preferences("light", "fr"), saved("fr"));
    assert_eq!(s.receive(), [Event::Preferences]);
    peer.send(preferences("dark", "fr"), saved("fr"));
    assert_eq!(s.receive(), [Event::Preferences, Event::OfferRestart]);
    s.poll();
    peer.send(POLL, ok());
    assert!(s.receive().is_empty());
    assert_eq!((&*s.startup.lang, &*s.language), ("en", "fr"));
    s.choose("light", "fr");
    peer.send(preferences("light", "fr"), saved("fr"));
    assert_eq!(s.receive(), [Event::Preferences]);
}

#[test]
fn unseen_event_reprompts_failed_handover_recovers_and_retry_closes_on_ack() {
    let (mut s, peer) = Peer::new(startup(), false);
    assert!(s.choose("dark", "fr"));
    peer.send(preferences("dark", "fr"), saved("fr"));
    assert_eq!(s.receive(), [Event::Preferences, Event::OfferRestart]);
    assert!(s.frame.as_ref().unwrap().recent.is_empty());
    assert!(s.restart(false));
    s.close();
    assert!(!s.restart(false) && !s.poll_due());
    let mut latest = frame(0);
    latest.recent.push(
        serde_json::from_str(
            r#"{
        "received":9,"opening":1,"label":"Radio",
        "settings":{"mute":false,"channels":false,"map":false,"tracking":false},
        "record":{"time":"","playback":"","title":"","change":"","details":"","search":"",
                  "filters":[true,false,false,false,false,false,false]}}"#,
        )
        .unwrap(),
    );
    peer.send(
        Request::Restart {
            v: 1,
            warned: false,
        },
        update(latest),
    );
    assert_eq!(
        s.receive(),
        [Event::Restarting, Event::Updated, Event::OfferRestart]
    );
    let before = s.frame.clone().unwrap();
    assert_eq!(before.recent.len(), 1);
    assert!(s.restart(true));
    peer.send(Request::Restart { v: 1, warned: true }, reject());
    assert_eq!(s.receive(), [Event::Restarting, Event::Preferences]);
    assert!(!s.restarting && s.poll_due());
    assert_eq!(s.error.as_deref(), Some("Rejected"));
    assert_eq!(s.language, "fr");
    s.poll();
    peer.send(POLL, ok());
    assert!(s.receive().is_empty());
    assert!(Rc::ptr_eq(&before, s.frame.as_ref().unwrap()));
    assert!(s.restart(true));
    peer.send(
        Request::Restart { v: 1, warned: true },
        Reply { quit: true, ..ok() },
    );
    assert_eq!(s.receive(), [Event::Quit]);
    peer.idle();
}

#[test]
fn choices_respect_read_only_and_preserve_unavailable_language() {
    let (mut s, peer) = Peer::new(
        Startup {
            editable: false,
            ..startup()
        },
        false,
    );
    assert!(!s.choose("dark", "fr"));
    assert_eq!(s.appearance, "system");
    peer.idle();
    let (mut s, peer) = Peer::new(
        Startup {
            language: "zz".into(),
            error: Some("Missing".into()),
            ..startup()
        },
        false,
    );
    assert!(!s.choose("sepia", "zz") && !s.choose("dark", "qxx"));
    assert!(s.choose("light", "zz"));
    peer.send(preferences("light", "zz"), saved("en"));
    assert_eq!(s.receive(), [Event::Preferences]);
    assert_eq!(s.error.as_deref(), Some("Missing"));
    assert_eq!(s.language, "zz");
    assert!(s.choose("dark", "system"));
    peer.send(preferences("dark", "system"), saved("en"));
    assert_eq!(s.receive(), [Event::Preferences]);
    assert!(s.error.is_none());
}

#[test]
fn demo_is_per_window_and_delivers_each_frame_even_in_a_burst() {
    let (mut demo, peer) = Peer::new(startup(), true);
    let (mut live, other) = Peer::new(startup(), false);
    assert!(demo.choose("dark", "fr"));
    assert!(!demo.pending() && !demo.restart(false));
    peer.idle();
    assert_eq!(live.appearance, "system");
    assert!(demo.demo(Action::Studio));
    assert!(!demo.demo(Action::Studio));
    let mut next = frame(0);
    next.can_add_studio = false;
    for action in [
        Action::Studio,
        Action::Zen,
        Action::Gain,
        Action::Ceiling,
        Action::Links,
        Action::Tracking,
        Action::Connection,
    ] {
        assert!(!live.demo(action));
        if action != Action::Studio {
            assert!(demo.demo(action));
        }
        next.status_text = format!("{action:?}");
        if action == Action::Connection {
            next.status = wire::Status::Offline;
        }
        peer.send(
            Request::Demo { v: 1, action },
            Reply {
                demo: true,
                ..update(next.clone())
            },
        );
    }
    other.idle();
    for label in [
        "Studio",
        "Zen",
        "Gain",
        "Ceiling",
        "Links",
        "Tracking",
        "Connection",
    ] {
        assert_eq!(demo.receive(), [Event::Updated]);
        assert_eq!(demo.frame.as_ref().unwrap().status_text, label);
        assert!(!demo.can_add_studio());
    }
    assert!(demo.poll_due() && demo.refresh());
    assert!(demo.demo(Action::Connection));
    assert!(Peer::new(startup(), true).0.can_add_studio());
}
