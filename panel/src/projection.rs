//! Facts shared by window clients. Handles are stable within this session,
//! unrelated to catalog order, profile keys and the labels used for search.
use crate::{
    backend::{ConnectionStatus, Update},
    cards, history,
    i18n::{Lang, diagnostics},
    model::{App, Filter, Member, Snapshot},
    profiles,
    recent::{Entry, Marker},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::UNIX_EPOCH};
use volume_scout_core::{ApplicationId, HistoryKey, Playback, ProfileStatus};
use volume_scout_native::ProfileDiagnostic;
use volume_scout_observer::{
    Comparison, Connections, Coverage, FieldChange, GraphId, LinkState, NodeKind, Port, Reading,
};

#[derive(Default)]
pub(crate) struct Applications {
    ids: BTreeMap<ApplicationId, u64>,
    current: BTreeMap<u64, ApplicationId>,
}

impl Applications {
    pub fn resolve(&self, id: u64) -> Option<ApplicationId> {
        self.current.get(&id).copied()
    }

    fn handle(&mut self, id: ApplicationId) -> u64 {
        let next = self.ids.len() as u64 + 1;
        *self.ids.entry(id).or_insert(next)
    }

    pub fn update(&mut self, lang: Lang, frame: &Update, demo: bool, studio: bool) -> Value {
        let data = &frame.snapshot;
        self.current.clear();
        let apps = data
            .apps
            .iter()
            .map(|app| {
                let id = self.handle(app.id);
                self.current.insert(id, app.id);
                application(lang, frame, app, id)
            })
            .collect();
        let recent = frame
            .recent
            .iter()
            .map(|e| event(lang, e, e.app.map(|id| self.handle(id))))
            .collect();
        let history = data
            .history
            .iter()
            .enumerate()
            .map(|(index, e)| {
                let key = match &e.key {
                    HistoryKey::AppId(id, _) => format!("application.id:{id}"),
                    HistoryKey::AppName(name) => format!("application.name:{name}"),
                };
                json!({"index":index, "title":e.title, "key":key, "gain":e.gain, "mute":e.mute,
                "record":history::imported(lang, index, e)})
            })
            .collect();
        let mut snapshot = json!({
            "freshness":match data.freshness {
                ProfileStatus::Unknown => "unknown",
                ProfileStatus::Current => "current",
                ProfileStatus::Stale => "stale",
            },
        });
        snapshot["apps"] = Value::Array(apps);
        snapshot["history"] = Value::Array(history);
        snapshot["profiles"] = profiles::profiles(lang, data, frame.history_failed);
        snapshot["unattributed"] = openings(lang, frame, None, data.unattributed.as_deref());
        snapshot["unattributed_group"] = cards::group(
            lang,
            None,
            data.unattributed.as_deref().unwrap_or_default(),
            data,
        );

        let (status, text) = match frame.status {
            ConnectionStatus::MissingSocket => {
                ("missing_socket", lang.tr("Offline · Activity unknown"))
            }
            ConnectionStatus::Offline => ("offline", lang.tr("Offline · Activity unknown")),
            ConnectionStatus::Discovering => ("discovering", lang.tr("Finding playbacks…")),
            ConnectionStatus::Ready => ("ready", lang.status(frame.status)),
        };
        let text = match (demo, frame.status) {
            (true, ConnectionStatus::Ready) => lang.tr("Fictional data"),
            (true, _) => lang.tr("Demo offline"),
            _ => text,
        };
        let mut result = json!({
            "status":status, "status_text":text,
            "status_detail":if demo { text } else { lang.status(frame.status) },
            "warnings":lang.warnings(frame), "startup_errors":diagnostics::describe(lang,&frame.startup_errors),
            "history_failed":frame.history_failed,
            "save_error":frame.save_error.as_ref().map(|e| e.describe(lang)),
            "profile_diagnostic":frame.profile_diagnostic.map(|d| lang.profile_message(d)),
            "profile_warning":matches!(frame.profile_diagnostic,Some(ProfileDiagnostic::Line(_, p)) if p.is_warning()),
            "editable":frame.editable, "saves":frame.saves, "scanning":frame.scanning,
            "can_add_studio":studio, "scan_status":profiles::scan_status(lang,data,frame.history_failed,frame.scanning),
        });
        result["snapshot"] = snapshot;
        result["recent"] = Value::Array(recent);
        result
    }
}

fn application(lang: Lang, frame: &Update, app: &App, id: u64) -> Value {
    let data = &frame.snapshot;
    let open = app.open.as_deref();
    let mut row = json!({
        "id":id, "label":app.label, "favorite":app.favorite, "main":Filter::Main.includes(app),
        "app_summary":lang.app_summary(app,data), "details":lang.details(app,data),
        "origin":profiles::origin(lang,data,frame.history_failed,Some(app.id),None),
    });
    row["members"] = app.members.iter().map(|m| member(lang, m, data)).collect();
    row["open"] = openings(lang, frame, Some(app.id), open);
    row["group"] = cards::group(lang, Some(app), open.unwrap_or_default(), data);
    row
}

fn member(lang: Lang, member: &Member, data: &Snapshot) -> Value {
    let mut row = cards::source(lang, member, data);
    row["id"] = member.identity.id.0.into();
    row["label"] = json!(member.identity.label);
    row["criteria"] = json!(member.criteria.as_ref().map(|c| {
        let p = c.properties();
        json!({"app_id":p.app_id, "name":p.name, "binary":p.binary})
    }));
    row["last"] = json!(member.last.as_ref().map(playback));
    row["last_ceiling"] = json!(member.last_ceiling.map(|(id, level)| (id.0, level)));
    row
}

fn playback(p: &Playback) -> Value {
    json!({"id":p.id.0,"identity":p.identity.map(|id|id.0),
        "gain":p.gain,"ceiling":p.ceiling,"mute":p.mute,"channels":p.channels,
        "positions":null,"connections":null,"origin":null})
}

fn openings(
    lang: Lang,
    frame: &Update,
    app: Option<ApplicationId>,
    open: Option<&[Playback]>,
) -> Value {
    let Some(open) = open else {
        return Value::Null;
    };
    let data = &frame.snapshot;
    open.iter()
        .map(|p| {
            let mut row = playback(p);
            row["origin"] = profiles::origin(lang, data, frame.history_failed, app, Some(p.id));
            row["positions"] = json!(data.positions.get(&p.id));
            if let Some(view) = data.connections.get(&p.id) {
                row["connections"] = connections(lang, view);
            }
            row
        })
        .collect()
}

pub(crate) fn graph_id(id: GraphId) -> [u64; 3] {
    [id.epoch.0, id.serial.0, id.generation]
}

pub(crate) fn state_id(state: LinkState) -> &'static str {
    match state {
        LinkState::Unknown => "unknown",
        LinkState::Error => "error",
        LinkState::Unlinked => "unlinked",
        LinkState::Init => "init",
        LinkState::Negotiating => "negotiating",
        LinkState::Allocating => "allocating",
        LinkState::Paused => "paused",
        LinkState::Active => "active",
    }
}

fn port(p: &Port) -> Value {
    json!({"id":graph_id(p.id), "node":graph_id(p.node), "channel":p.channel})
}

fn connections(lang: Lang, view: &Connections) -> Value {
    let coverage = match view.coverage {
        Coverage::Discovering => "discovering",
        Coverage::Ready => "ready",
        Coverage::Partial => "partial",
        Coverage::Lost => "lost",
    };
    let mut result = json!({"coverage":coverage});
    result["destinations"] = view.destinations.iter().map(|d| {
        let kind = match d.node.kind {
            NodeKind::Playback => "playback", NodeKind::Sink => "sink",
            NodeKind::Intermediate => "intermediate", NodeKind::Unknown => "unknown",
        };
        let mut dest = json!({"node":{"id":graph_id(d.node.id), "kind":kind, "name":d.node.name, "label":lang.destination(d)}});
        dest["links"] = d.links.iter().map(|link| {
            json!({"id":graph_id(link.link.id), "output":port(&link.output), "input":port(&link.input),
                "state":state_id(link.state),"state_text":lang.link_state(link.state)})
        }).collect();
        dest
    }).collect();
    result
}

fn event(lang: Lang, e: &Entry, app: Option<u64>) -> Value {
    let mut row = json!({
        "received":e.received,"opening":e.opening.0,"app":app,"label":&*e.label,
        "at":e.at.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs()),
        "gain":e.gain,"ceiling":e.ceiling,
        "settings":{"mute":e.settings.mute, "channels":e.settings.channels,
            "map":e.settings.map,"tracking":e.settings.tracking},
        "path":null,"marker":null,"resumed":null,
        "interrupted_at":e.interrupted_at,"resumed_at":e.resumed_at,
        "comparison":null,
    });
    if let Some((before, after)) = &e.path {
        row["path"] = Value::Array(vec![connections(lang, before), connections(lang, after)]);
    }
    match &e.marker {
        None => (),
        Some(Marker::Interrupted) => row["marker"] = "interrupted".into(),
        Some(Marker::Resumed(view)) => {
            row["marker"] = "resumed".into();
            row["resumed"] = connections(lang, view);
        }
    }
    if let Some(c) = &e.comparison {
        row["comparison"] = comparison(c);
    }
    row["record"] = history::live(lang, e);
    row
}

fn change(value: FieldChange) -> &'static str {
    match value {
        FieldChange::Unknown => "unknown",
        FieldChange::Baseline => "baseline",
        FieldChange::Unchanged => "unchanged",
        FieldChange::Changed => "changed",
        FieldChange::Interrupted => "interrupted",
        FieldChange::Resumed => "resumed",
    }
}

fn comparison(c: &Comparison) -> Value {
    json!({"before":c.before.as_deref().map(reading),"after":reading(&c.after),
        "gain":change(c.gain),"ceiling":change(c.ceiling),"mute":change(c.mute),
        "channels":change(c.channels),"map":change(c.map)})
}

fn reading(r: &Reading) -> Value {
    let l = &r.levels;
    json!({"epoch":r.epoch.0,"received":r.received,"opening":r.opening.0,
        "levels":{"gain":l.gain,"ceiling":l.ceiling,"mute":l.mute,
            "channels":l.channels,"map":l.map,"floor":l.floor,"locked":l.locked,
            "soft_mute":l.soft_mute,"soft_channels":l.soft_channels,"invalid":l.invalid}})
}
