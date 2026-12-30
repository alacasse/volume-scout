//! Literal v1 messages are independent of the sender's serializer.
use serde_json::{Value, json};
use volume_scout_panel_contract::{
    Action, AppId, Fact, OpeningId, Playback, Reply, Request, Setting, Startup, VERSION,
};

#[test]
fn startup_preserves_both_the_saved_choice_and_the_effective_language() {
    let input = json!({
        "lang":"en", "appearance":"system", "language":"fr",
        "languages":[{"id":"en","name":"English"},{"id":"pt-BR","name":"Português"}],
        "editable":true, "error":"Unavailable", "version":"0.1.0", "license":"MIT"
    });
    let startup: Startup = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(startup.lang, "en");
    assert_eq!(startup.language, "fr");
    assert_eq!(startup.languages[1].id, "pt-BR");
    assert_eq!(json!(startup), input);
    let mut missing = input;
    missing.as_object_mut().unwrap().remove("error");
    assert!(serde_json::from_value::<Startup>(missing).is_err());
}

#[test]
fn actions_use_the_v1_spelling_and_integer_handles_without_precision_loss() {
    let action = Request::Favorite {
        v: VERSION,
        app: AppId(u64::MAX),
        value: false,
    };
    let bytes = br#"{"op":"favorite","v":1,"app":18446744073709551615,"value":false}"#;
    assert_eq!(serde_json::from_slice::<Request>(bytes).unwrap(), action);
    assert_eq!(
        json!(action),
        serde_json::from_slice::<Value>(bytes).unwrap()
    );
    for (name, action) in [
        ("zen", Action::Zen),
        ("studio", Action::Studio),
        ("gain", Action::Gain),
        ("ceiling", Action::Ceiling),
        ("links", Action::Links),
        ("tracking", Action::Tracking),
        ("connection", Action::Connection),
    ] {
        assert_eq!(
            json!(Request::Demo { v: VERSION, action }),
            json!({"op":"demo","v":1,"action":name})
        );
    }
    for invalid in [
        json!({"op":"poll","v":1,"app":7}),
        json!({"op":"refresh"}),
        json!({"op":"favorite","v":1,"app":-1,"value":false}),
        json!({"op":"favorite","v":1,"app":true,"value":false}),
        json!({"op":"demo","v":1,"action":"terminal"}),
        json!({"op":"restart","v":1,"warned":1}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
}

fn idle() -> Value {
    json!({"v":1,"lang":"fr","demo":false,"ok":true,"error":null,
        "pending":true,"quit":false,"update":null})
}

#[test]
fn explicit_null_is_a_valid_idle_frame_but_missing_fields_are_not() {
    let input = idle();
    let reply: Reply = serde_json::from_value(input.clone()).unwrap();
    let poll = Request::Poll { v: VERSION };
    assert!(reply.valid_for(&poll, "fr", false));
    assert_eq!(json!(reply), input);
    for key in input.as_object().unwrap().keys() {
        let mut truncated = input.clone();
        truncated.as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<Reply>(truncated).is_err(), "{key}");
    }
    for (key, value) in [
        ("v", json!(true)),
        ("pending", json!(1)),
        ("update", json!([])),
        ("update", json!({})),
    ] {
        let mut invalid = input.clone();
        invalid[key] = value;
        assert!(serde_json::from_value::<Reply>(invalid).is_err());
    }
    for (key, value) in [
        ("v", json!(2)),
        ("demo", json!(true)),
        ("lang", json!("en")),
        ("ok", json!(false)),
        ("error", json!("error")),
        ("quit", json!(true)),
    ] {
        let mut invalid = input.clone();
        invalid[key] = value;
        let invalid: Reply = serde_json::from_value(invalid).unwrap();
        assert!(!invalid.valid_for(&poll, "fr", false));
    }
}

#[test]
fn preference_acknowledgement_is_distinct_from_saves_and_restart() {
    let preferences = Request::Preferences {
        v: VERSION,
        language: "en".into(),
        appearance: "dark".into(),
    };
    let poll = Request::Poll { v: VERSION };
    let restart = Request::Restart {
        v: VERSION,
        warned: false,
    };
    let quit = Request::Quit { v: VERSION };
    let mut reply: Reply = serde_json::from_value(idle()).unwrap();
    let valid = |reply: &Reply, req: &Request| reply.valid_for(req, "fr", false);
    assert!(!valid(&reply, &preferences));
    reply.next_lang = Some(String::new());
    assert!(!valid(&reply, &preferences));
    reply.next_lang = Some("en".into());
    assert!(valid(&reply, &preferences));
    assert!(!valid(&reply, &poll));
    reply.pending = false;
    reply.next_lang = None;
    assert!(valid(&reply, &restart));
    assert!(!valid(&reply, &quit));
    reply.quit = true;
    assert!(valid(&reply, &restart) && valid(&reply, &quit));
    reply.ok = false;
    reply.error = Some("Failure".into());
    assert!(!valid(&reply, &restart));
    reply.quit = false;
    assert!(valid(&reply, &restart) && valid(&reply, &preferences));
}

#[test]
fn known_zero_unknown_and_empty_destinations_are_independent() {
    let input = json!({"id":11,"identity":null,"gain":0.0,"ceiling":null,"mute":false,
        "channels":[1.0,0.0],"positions":null,"origin":null,
        "connections":{"coverage":"ready","destinations":[]}});
    let playback: Playback = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(playback.id, OpeningId(11));
    assert_eq!(playback.gain, Some(0.0));
    assert_eq!(playback.ceiling, None);
    assert_eq!(playback.mute, Some(false));
    assert!(
        playback
            .connections
            .as_ref()
            .unwrap()
            .destinations
            .is_empty()
    );
    assert_eq!(json!(playback), input);
    assert_eq!(
        json!(Setting::Ceiling(())),
        json!({"setting":"ceiling","values":null})
    );
    assert!(serde_json::from_value::<Fact>(json!({"bogus":true})).is_err());
}

#[test]
fn positional_arrays_cannot_impersonate_panel_objects() {
    let line = br#"[1,"fr",false,true,null,false,false,null,null]"#;
    assert!(serde_json::from_slice::<Reply>(line).is_err());
    let settings = json!(["system", "system", "en", [], null, true, "1", "MIT"]);
    assert!(serde_json::from_value::<Startup>(settings).is_err());
    let mut reply = idle();
    let snapshot = json!({"freshness":"unknown","apps":[],"history":[],"profiles":[],
        "unattributed":null,"unattributed_group":{"opening_terms":[],"summary":"",
        "differences":"","highlights":[],"search":"","orders":[],"identical":[],
        "titles":["","","","","","","",""],"measurements":[]}});
    reply["update"] = json!([
        "ready",
        "",
        "",
        "",
        "",
        false,
        null,
        null,
        false,
        true,
        1,
        false,
        false,
        "",
        snapshot,
        []
    ]);
    assert!(serde_json::from_value::<Reply>(reply.clone()).is_err());
    reply["update"] = json!({"status":"ready","status_text":"","status_detail":"","warnings":"",
        "startup_errors":"","history_failed":false,"profile_warning":false,"profile_diagnostic":null,
        "editable":true,"saves":1,"scanning":false,"can_add_studio":false,"scan_status":"",
        "snapshot":snapshot,"recent":[]});
    reply["pending"] = json!(false);
    assert!(serde_json::from_value::<Reply>(reply.clone()).is_err());
    reply["update"]["save_error"] = Value::Null;
    assert!(serde_json::from_value::<Reply>(reply).is_ok());
}
