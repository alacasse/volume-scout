use crate::profiles::lookup::normalized;
use crate::wire::{
    AppId, Application, Freshness, Group, OpeningId, Origin, Playback, Profile, ProfileKind,
    Snapshot, Status, Update,
};

pub(super) const NAME: &str = "application.name:Télé";
pub(super) const ID: &str = "application.id:shared.id";

pub(super) fn setting(key: &str) -> Profile {
    let (prefix, value) = key.split_once(':').unwrap();
    let kind = match prefix {
        "application.name" => ProfileKind::AppName,
        "application.id" => ProfileKind::AppId,
        "media.name" => ProfileKind::MediaName,
        "media.role" if value == "Notification" => ProfileKind::SharedNotification,
        "media.role" => ProfileKind::MediaRole,
        "node.name" => ProfileKind::NodeName,
        _ => panic!("Unexpected test key {key}"),
    };
    Profile {
        key: key.into(),
        kind,
        value: value.into(),
        scope: None,
        identity: None,
        gain: Some(0.0),
        mute: Some(false),
        channels: None,
        name: value.into(),
        why: "The key is not proof of ownership.".into(),
        source: "Unattributed".into(),
        shared: false,
        linked: false,
        values: ["0×", "Off", "Unknown"].map(String::from),
        search: normalized(key),
    }
}

fn empty_group() -> Group {
    Group {
        opening_terms: vec![],
        summary: String::new(),
        differences: String::new(),
        highlights: vec![],
        search: String::new(),
        orders: vec![],
        identical: vec![],
        titles: Default::default(),
        measurements: vec![],
        empty_text: None,
    }
}

pub(super) fn sample() -> Update {
    let source = Origin {
        title: "From Player · #11".into(),
        keys: vec![NAME.into(), ID.into()],
        multiple: false,
        initial_query: NAME.into(),
        reason: "Free search".into(),
        exact_reasons: [
            (NAME.into(), "Same name".into()),
            (ID.into(), "Same ID".into()),
        ]
        .into(),
    };
    let mut group = source.clone();
    group.title = "From Player".into();
    group.multiple = true;
    group.keys.push("application.name:Other".into());
    group.initial_query.clear();
    group.reason = "Several identities".into();
    let playback = Playback {
        id: OpeningId(11),
        identity: None,
        gain: None,
        ceiling: None,
        mute: None,
        channels: None,
        positions: None,
        connections: None,
        origin: Some(source),
    };
    let app = Application {
        id: AppId(3),
        label: "Player".into(),
        favorite: false,
        main: true,
        app_summary: String::new(),
        details: String::new(),
        origin: group,
        members: vec![],
        open: Some(vec![playback]),
        group: empty_group(),
    };
    Update {
        status: Status::Ready,
        status_text: String::new(),
        status_detail: String::new(),
        warnings: String::new(),
        startup_errors: String::new(),
        history_failed: false,
        save_error: None,
        profile_diagnostic: None,
        profile_warning: false,
        editable: true,
        saves: 0,
        scanning: false,
        can_add_studio: false,
        scan_status: "Last complete scan".into(),
        snapshot: Snapshot {
            freshness: Freshness::Current,
            apps: vec![app],
            history: vec![],
            profiles: vec![
                setting(NAME),
                setting(ID),
                setting("media.name:Télé"),
                setting(&format!("{NAME} 2")),
            ],
            unattributed: Some(vec![]),
            unattributed_group: empty_group(),
        },
        recent: vec![],
    }
}
