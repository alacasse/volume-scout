//! One request in flight. Only the observer owns a worker. Serialization and
//! pipe backpressure cannot hold its latest-frame lock or block observation.
use crate::{
    backend::{Backend, Command, StartError, Update},
    demo::{Action, Demo},
    i18n::Lang,
    preferences::Preferences,
    projection::Applications,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufWriter, Read, Write};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Poll {
        v: u8,
    },
    Favorite {
        v: u8,
        app: u64,
        value: bool,
    },
    Refresh {
        v: u8,
    },
    Demo {
        v: u8,
        action: Action,
    },
    Preferences {
        v: u8,
        appearance: String,
        language: String,
    },
    Restart {
        v: u8,
        warned: bool,
    },
    Quit {
        v: u8,
    },
}

enum Source {
    Live(Backend),
    Demo(Box<Demo>),
}

impl Source {
    fn send(&mut self, command: Command) -> bool {
        match self {
            Self::Live(worker) => worker.send(command),
            Self::Demo(demo) => {
                demo.send(command);
                true
            }
        }
    }

    fn take(&mut self) -> Option<Update> {
        match self {
            Self::Live(worker) => worker.take(),
            Self::Demo(demo) => demo.take(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    NextFrame,
    PreferencesSaved(Lang),
    Restart { next: Lang, warned: bool },
    Quit,
}

pub(crate) struct Session {
    has_events: bool,
    preferences: Option<Preferences>,
    lang: Lang,
    demo: bool,
    source: Option<Source>,
    apps: Applications,
    saves: u64,
    pending: bool,
    editable: bool,
}

impl Session {
    fn new(lang: Lang, demo: bool) -> Self {
        Self {
            has_events: false,
            preferences: None,
            lang,
            demo,
            source: None,
            apps: Applications::default(),
            saves: 0,
            pending: false,
            editable: false,
        }
    }

    pub fn window(preferences: Preferences, demo: bool) -> Self {
        let mut session = Self::new(preferences.lang, demo);
        session.preferences = Some(preferences);
        session
    }

    fn apply(&mut self, request: Request) -> Result<Outcome, &'static str> {
        let lang = self.lang;
        let busy = lang.tr("Saving favorites…");
        let invalid = lang.tr("Invalid panel request.");
        let accepted = match request {
            Request::Quit { v: 1 } => {
                return if self.pending {
                    Err(busy)
                } else {
                    Ok(Outcome::Quit)
                };
            }
            Request::Restart { v: 1, warned } if !self.demo => {
                if self.pending {
                    return Err(busy);
                }
                let next = self.preferences.as_ref().ok_or(invalid)?.next_lang();
                if next == lang {
                    return Err(invalid);
                }
                if !warned
                    && let Some(Source::Live(worker)) = &self.source
                    && !worker.publish_now()
                {
                    return Err(lang.tr(
                        "Could not restart Volume Scout. Your current session is still open.",
                    ));
                }
                return Ok(Outcome::Restart { next, warned });
            }
            Request::Preferences {
                v: 1,
                appearance,
                language,
            } => {
                let preferences = self.preferences.as_mut().ok_or(invalid)?;
                preferences.save(&appearance, &language)?;
                // Acknowledge only this operation. Even if a worker completed
                // a favorite during the write, the next poll owns its result.
                return Ok(Outcome::PreferencesSaved(preferences.next_lang()));
            }
            Request::Poll { v: 1 } => {
                if self.source.is_none() {
                    self.source = Some(if self.demo {
                        Source::Demo(Box::new(Demo::new(lang)))
                    } else {
                        Source::Live(Backend::start().map_err(|e| lang.startup(e))?)
                    });
                }
                true
            }
            Request::Favorite { v: 1, app, value } => {
                if !self.editable {
                    return Err(lang.tr("Favorites cannot be edited."));
                }
                if self.pending {
                    return Err(busy);
                }
                let id = self.apps.resolve(app).ok_or(invalid)?;
                self.pending = self
                    .source
                    .as_mut()
                    .ok_or(invalid)?
                    .send(Command::Favorite(id, value));
                self.pending
            }
            Request::Refresh { v: 1 } => {
                self.source.as_mut().ok_or(invalid)?.send(Command::Refresh)
            }
            Request::Demo { v: 1, action } => {
                let Some(Source::Demo(demo)) = &mut self.source else {
                    return Err(invalid);
                };
                demo.apply(action);
                true
            }
            _ => return Err(invalid),
        };
        if !accepted || matches!(&self.source, Some(Source::Live(worker)) if worker.stopped()) {
            self.pending = false;
            return Err(lang.startup(StartError::Spawn));
        }
        Ok(Outcome::NextFrame)
    }

    #[cfg(test)]
    fn reply(&mut self, line: &[u8]) -> Value {
        self.reply_with(line, |_| panic!("unexpected restart"))
    }

    fn reply_with(&mut self, line: &[u8], restart: impl FnOnce(Lang) -> io::Result<()>) -> Value {
        let lang = self.lang;
        let result = serde_json::from_slice(line)
            .map_err(|_| lang.tr("Invalid panel request."))
            .and_then(|request| self.apply(request));
        let mut reply = json!({
            "v":1, "lang":lang.id(), "demo":self.demo,
            "ok":result.is_ok(), "error":result.err(), "quit":result == Ok(Outcome::Quit),
            "pending":self.pending, "update":null,
        });
        if let Ok(Outcome::PreferencesSaved(next)) = result {
            reply["next_lang"] = next.id().into();
        }
        // An unacknowledged first event may already be queued in the
        // worker or on the pipe when the user clicks Restart.
        if matches!(
            result,
            Ok(Outcome::NextFrame | Outcome::Restart { warned: false, .. })
        ) && let Some(source) = self.source.as_mut()
        {
            let frame = source.take();
            #[cfg(test)]
            crate::bench::consume(frame.as_ref());
            if let Some(frame) = frame {
                if self.saves != frame.saves {
                    self.pending = false;
                    self.saves = frame.saves;
                }
                self.has_events = !frame.recent.is_empty();
                self.editable = frame.editable;
                let studio = matches!(source, Source::Demo(demo) if demo.can_add_studio());
                reply["update"] = self.apps.update(lang, &frame, self.demo, studio);
                reply["pending"] = self.pending.into();
            }
        }
        if let Ok(Outcome::Restart { next, warned }) = result {
            if !warned && self.has_events {
                // The frontend will show the warning and ask again.
                return reply;
            }
            if let Err(error) = restart(next) {
                eprintln!("Volume Scout: {error}");
                reply["ok"] = false.into();
                reply["error"] = lang
                    .tr("Could not restart Volume Scout. Your current session is still open.")
                    .into();
            } else {
                reply["quit"] = true.into();
            }
        }
        reply
    }

    // The first request is a single small write from the new GTK window.
    // Reject EOF, invalid startup output or worker failure before handover.
    pub fn ready(&mut self, input: &mut impl BufRead, output: &mut impl Write) -> io::Result<()> {
        let bytes = input.fill_buf()?;
        let Some(end) = bytes.iter().position(|&b| b == b'\n') else {
            return Err(io::Error::other("Missing initial panel request"));
        };
        if !matches!(
            serde_json::from_slice(&bytes[..end]),
            Ok(Request::Poll { v: 1 })
        ) {
            return Err(io::Error::other("Invalid initial panel request"));
        }
        let reply = self.reply_with(&bytes[..end], |_| unreachable!());
        input.consume(end + 1);
        if reply["ok"] != true {
            return Err(io::Error::other("Cannot start panel observation"));
        }
        writeln!(output, "{reply}")?;
        output.flush()
    }
}

pub(crate) fn serve(
    lang: Lang,
    demo: bool,
    input: impl BufRead,
    output: impl Write,
) -> io::Result<()> {
    run(Session::new(lang, demo), input, output, |_| unreachable!())
}

pub(crate) fn run(
    mut session: Session,
    mut input: impl BufRead,
    output: impl Write,
    mut restart: impl FnMut(Lang) -> io::Result<()>,
) -> io::Result<()> {
    let mut output = BufWriter::new(output);
    // Requests are tiny and never carry a snapshot. Discard an oversized
    // line in place so its tail cannot become a second command.
    const LIMIT: u64 = 4096;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = input.by_ref().take(LIMIT).read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if !line.ends_with(b"\n") {
            // Never process a partially written action on abrupt EOF.
            if size as u64 == LIMIT {
                input.skip_until(b'\n')?;
            }
            line.clear();
        }
        let reply = session.reply_with(&line, &mut restart);
        serde_json::to_writer(&mut output, &reply)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if reply["quit"] == true {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::tests::{disconnected, isolated};
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };

    const PREFERENCES: &[u8] = br#"{"v":1,"op":"preferences","appearance":"dark","language":"fr"}"#;
    const RESTART: &[u8] = br#"{"v":1,"op":"restart","warned":false}"#;
    const WARNED: &[u8] = br#"{"v":1,"op":"restart","warned":true}"#;
    const POLL: &[u8] = br#"{"v":1,"op":"poll"}"#;
    const QUIT: &[u8] = br#"{"v":1,"op":"quit"}"#;
    const FAVORITE: &[u8] = br#"{"v":1,"op":"favorite","app":1,"value":false}"#;

    #[test]
    fn malformed_requests_never_start_observation_or_consume_the_next_line() {
        let mut requests = vec![b' '; 4096];
        requests.extend_from_slice(POLL);
        requests.extend_from_slice(b"\n\xff\n");
        for line in [
            r#"{"v":2,"op":"poll"}"#,
            r#"{"v":1,"op":"poll","also":true}"#,
            r#"{"op":"poll"}"#,
            r#"{"v":1,"op":"demo","action":"unknown"}"#,
            r#"{"v":1,"op":"favorite","app":1,"value":0}"#,
            r#"{"v":1,"op":"poll"}"#,
            r#"{"v":1,"op":"poll"}"#,
            r#"{"v":1,"op":"quit"}"#,
            r#"{"v":1,"op":"poll"}"#,
        ] {
            requests.extend_from_slice(line.as_bytes());
            requests.push(b'\n');
        }
        let mut bytes = Vec::new();
        serve(crate::i18n::FR, true, &requests[..], &mut bytes).unwrap();
        let output = String::from_utf8(bytes).unwrap();
        let replies: Vec<Value> = output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(replies.len(), 10);
        for r in &replies[..7] {
            assert_eq!(r["ok"], false);
            assert!(r["error"].is_string() && r["update"].is_null());
        }
        assert_eq!(replies[7]["lang"], "fr");
        assert_eq!(replies[7]["update"]["status_text"], "Données fictives");
        assert!(replies[8]["update"].is_null());
        assert_eq!(replies[9]["quit"], true);
    }

    #[test]
    fn demo_exposes_exact_receptions_and_keeps_shared_keys_unattributed() {
        let mut session = Session::new(crate::i18n::EN, true);
        let reply = session.reply(POLL);
        let frame = &reply["update"];
        let rows = frame["recent"].as_array().unwrap();
        assert_eq!(rows.len(), 200);
        assert!(
            rows.windows(2)
                .all(|w| w[0]["received"].as_u64() > w[1]["received"].as_u64())
        );
        let event = rows.iter().find(|e| e["received"] == 52).unwrap();
        let receipt = &event["record"]["comparison"]["receipt"];
        assert_eq!(receipt["previous"], 49);
        assert_eq!(receipt["event"], 52);
        assert_eq!(event["opening"], 1);
        assert_eq!(event["gain"], json!([0.125, 1.0]));
        let profiles = frame["snapshot"]["profiles"].as_array().unwrap();
        let shared = profiles
            .iter()
            .find(|p| p["kind"] == "shared_notification")
            .unwrap();
        assert!(shared["identity"].is_null());
        assert_eq!(shared["shared"], true);
        let mut response = Value::Null;
        for _ in 0..11 {
            response = session.reply(br#"{"v":1,"op":"demo","action":"zen"}"#);
        }
        let event = &response["update"]["recent"][0];
        assert_eq!(event["opening"], 11);
        assert_eq!(event["received"], 291);
        assert_eq!(event["comparison"]["before"]["received"], 290);
        let levels = &event["comparison"]["after"]["levels"];
        assert_eq!(levels["gain"], 0.0);
        assert_eq!(levels["ceiling"], 0.0);
        assert_eq!(levels["mute"], true);
        assert!(levels["floor"].is_null());
        assert_eq!(
            event["record"]["filters"],
            json!([true, true, false, true, true, false, false])
        );
    }

    #[test]
    fn demo_favorites_finish_in_one_reply_and_reconnect_keeps_handles() {
        let mut session = Session::new(crate::i18n::FR, true);
        let initial = session.reply(POLL);
        let first = &initial["update"]["snapshot"]["apps"][0];
        assert_eq!(first["favorite"], true);
        let result = session.reply(FAVORITE);
        assert_eq!(result["pending"], false);
        assert_eq!(result["update"]["saves"], 1);
        assert_eq!(result["update"]["snapshot"]["apps"][0]["favorite"], false);
        let toggle = br#"{"v":1,"op":"demo","action":"connection"}"#;
        let lost = session.reply(toggle);
        assert_eq!(lost["update"]["status"], "offline");
        let offline = &lost["update"]["snapshot"]["apps"][0];
        assert!(offline["open"].is_null());
        assert!(offline["members"][0]["last"]["gain"].is_number());
        assert!(offline["members"][0]["last"]["connections"].is_null());
        let back = session.reply(toggle);
        let current = &back["update"]["snapshot"]["apps"][0];
        assert_eq!(first["id"], current["id"]);
        assert_ne!(first["open"][0]["id"], current["open"][0]["id"]);
        assert_eq!(current["favorite"], false);
        let busy = session.reply(br#"{"op":"refresh","v":1}"#);
        assert_eq!(busy["update"]["scanning"], true);
        assert_eq!(session.reply(POLL)["update"]["scanning"], false);
        assert_eq!(session.reply(QUIT)["quit"], true);
    }

    fn next_frame(session: &mut Session) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let response = session.reply(POLL);
            assert_eq!(response["ok"], true);
            if !response["update"].is_null() && response["pending"] == false {
                return response;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn failed_favorite_is_reported_before_quit_even_after_an_external_edit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".config/volume-scout/config.toml");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file,"version = 1\n[applications.radio]\nname = 'Radio'\nfavorite = true\n[[applications.radio.identities]]\nbinary = 'radio'\n").unwrap();
        let mut session = Session::new(crate::i18n::EN, false);
        session.source = Some(Source::Live(isolated(dir.path())));
        let first = next_frame(&mut session);
        assert_eq!(first["update"]["editable"], true);
        assert_eq!(first["update"]["snapshot"]["apps"][0]["favorite"], true);
        fs::write(&file, "version = 2").unwrap();
        let path = dir.path().join("panel.toml");
        session.preferences = Some(Preferences::new(
            Some(volume_scout_config::PanelConfig::load(&path)),
            crate::i18n::inventory().collect(),
            ["en"],
        ));
        // Split acceptance from consumption to exercise the close race
        // deterministically even on a fast temporary filesystem.
        assert_eq!(
            session.apply(serde_json::from_slice(FAVORITE).unwrap()),
            Ok(Outcome::NextFrame)
        );
        let ack = session.reply(PREFERENCES);
        assert_eq!(ack["lang"], "en");
        assert_eq!(ack["next_lang"], "fr");
        assert_eq!(session.reply(RESTART)["ok"], false);
        assert!(ack["ok"] == true && ack["pending"] == true && ack["update"].is_null());
        fs::write(&path, "version = 2").unwrap();
        let failed = session.reply(PREFERENCES);
        assert!(failed["ok"] == false && failed["pending"] == true && failed["update"].is_null());
        assert!(failed["error"].as_str().unwrap().contains("Reopen"));
        assert_eq!(session.reply(QUIT)["quit"], false);
        assert_eq!(session.reply(FAVORITE)["ok"], false);
        let completion = next_frame(&mut session);
        let update = &completion["update"];
        assert_eq!(update["saves"], 1);
        assert!(update["save_error"].as_str().unwrap().contains("Restart"));
        assert_eq!(update["snapshot"]["apps"][0]["favorite"], true);
        assert_eq!(session.reply(POLL)["pending"], false);
        assert_eq!(session.reply(QUIT)["quit"], true);
        assert_eq!(fs::read_to_string(file).unwrap(), "version = 2");
    }

    #[test]
    fn stdio_and_demo_reject_preference_writes_without_starting_an_observer() {
        for demo in [true, false] {
            let mut session = Session::new(crate::i18n::EN, demo);
            assert_eq!(session.reply(RESTART)["ok"], false);
            let reply = session.reply(PREFERENCES);
            assert!(reply["ok"] == false && reply["update"].is_null());
            assert!(session.source.is_none());
        }
    }

    #[test]
    fn restart_rechecks_queued_and_in_flight_events_and_recovers_from_failure() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("panel.toml");
        let prefs = Preferences::new(
            Some(volume_scout_config::PanelConfig::load(&file)),
            crate::i18n::inventory().collect(),
            ["en_GB"],
        );
        let mut session = Session::window(prefs, false);
        assert_eq!(session.reply(RESTART)["ok"], false);
        assert_eq!(session.reply(PREFERENCES)["next_lang"], "fr");
        session.source = Some(Source::Live(disconnected()));
        assert_eq!(session.reply(RESTART)["ok"], false);
        // Supply synthetic frames without starting a live observer.
        session.source = Some(Source::Demo(Box::new(Demo::new(session.lang))));
        let first = session.reply(RESTART);
        assert_eq!(first["quit"], false);
        assert!(!first["update"]["recent"].as_array().unwrap().is_empty());
        let in_flight = session.reply(RESTART);
        assert!(in_flight["quit"] == false && in_flight["update"].is_null());
        let failed = session.reply_with(WARNED, |_| Err(io::Error::other("startup failed")));
        assert!(failed["quit"] == false && failed["ok"] == false);
        assert!(failed["error"].as_str().unwrap().contains("still open"));
        assert_eq!(session.reply(POLL)["ok"], true);
        let system = br#"{"v":1,"op":"preferences","appearance":"light","language":"system"}"#;
        assert_eq!(session.reply(system)["next_lang"], "en");
        assert_eq!(session.reply(WARNED)["ok"], false);
        assert_eq!(session.reply(PREFERENCES)["next_lang"], "fr");
        let success = session.reply_with(WARNED, |next| {
            assert_eq!(next, crate::i18n::FR);
            Ok(())
        });
        assert!(success["quit"] == true && success["ok"] == true);
    }

    #[test]
    fn a_rejected_favorite_never_leaves_the_window_waiting() {
        let mut session = Session::new(crate::i18n::EN, false);
        assert_eq!(session.reply(FAVORITE)["ok"], false);
        let frame = Demo::new(crate::i18n::EN).take().unwrap();
        session.apps.update(crate::i18n::EN, &frame, false, false);
        session.source = Some(Source::Live(disconnected()));
        session.editable = true;
        let result = session.reply(FAVORITE);
        assert_eq!(result["ok"], false);
        assert_eq!(result["pending"], false);
        assert!(result["error"].is_string());
        assert_eq!(session.reply(QUIT)["quit"], true);
    }
}
