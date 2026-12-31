//! Facts shared by window clients. Handles are stable within this session,
//! unrelated to catalog order, profile keys and the labels used for search.
use crate::{
    backend::{ConnectionStatus, Update},
    cards, history,
    i18n::{Lang, diagnostics},
    model::{App, Filter, Member},
    profiles,
    recent::{Entry, Marker},
};
use std::{collections::BTreeMap, time::UNIX_EPOCH};
use volume_scout_core::{ApplicationId, HistoryKey, Playback, ProfileStatus};
use volume_scout_native::ProfileDiagnostic;
use volume_scout_observer::{
    Comparison, Connections, Coverage, FieldChange, GraphId, LinkState, NodeKind, Port, Reading,
};
use volume_scout_panel_contract::{
    self as wire, AppId, Freshness, IdentityId, OpeningId, ReceptionId, Status,
};

#[derive(Default)]
pub(crate) struct Applications {
    ids: BTreeMap<ApplicationId, AppId>,
    current: BTreeMap<AppId, ApplicationId>,
}

impl Applications {
    pub fn resolve(&self, id: AppId) -> Option<ApplicationId> {
        self.current.get(&id).copied()
    }

    fn handle(&mut self, id: ApplicationId) -> AppId {
        let next = self.ids.len() as u64 + 1;
        *self.ids.entry(id).or_insert(AppId(next))
    }

    pub fn update(&mut self, lang: Lang, frame: &Update, demo: bool, studio: bool) -> wire::Update {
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
                wire::HistoryEntry {
                    index,
                    title: e.title.clone(),
                    key,
                    gain: e.gain,
                    mute: e.mute,
                    record: history::imported(lang, index, e),
                }
            })
            .collect();
        let snapshot = wire::Snapshot {
            freshness: match data.freshness {
                ProfileStatus::Unknown => Freshness::Unknown,
                ProfileStatus::Current => Freshness::Current,
                ProfileStatus::Stale => Freshness::Stale,
            },
            apps,
            history,
            profiles: profiles::profile_rows(lang, data, frame.history_failed),
            unattributed: openings(lang, frame, None, data.unattributed.as_deref()),
            unattributed_group: cards::group(
                lang,
                None,
                data.unattributed.as_deref().unwrap_or_default(),
                data,
                frame.history_failed,
            ),
        };

        let (status, text) = match frame.status {
            ConnectionStatus::MissingSocket => {
                (Status::MissingSocket, lang.tr("Offline · Activity unknown"))
            }
            ConnectionStatus::Offline => (Status::Offline, lang.tr("Offline · Activity unknown")),
            ConnectionStatus::Discovering => (Status::Discovering, lang.tr("Finding playbacks…")),
            ConnectionStatus::Ready => (Status::Ready, lang.status(frame.status)),
        };
        let text = match (demo, frame.status) {
            (true, ConnectionStatus::Ready) => lang.tr("Fictional data"),
            (true, _) => lang.tr("Demo offline"),
            _ => text,
        };
        wire::Update {
            status,
            status_text: text.into(),
            status_detail: if demo {
                text
            } else {
                lang.status(frame.status)
            }
            .into(),
            warnings: lang.warnings(frame),
            startup_errors: diagnostics::describe(lang, &frame.startup_errors),
            history_failed: frame.history_failed,
            save_error: frame.save_error.as_ref().map(|e| e.describe(lang)),
            profile_diagnostic: frame.profile_diagnostic.map(|d| lang.profile_message(d)),
            profile_warning: matches!(frame.profile_diagnostic,Some(ProfileDiagnostic::Line(_, p)) if p.is_warning()),
            editable: frame.editable,
            saves: frame.saves,
            scanning: frame.scanning,
            can_add_studio: studio,
            scan_status: profiles::scan_status(lang, data, frame.history_failed, frame.scanning),
            snapshot,
            recent,
        }
    }
}

fn application(lang: Lang, frame: &Update, app: &App, id: AppId) -> wire::Application {
    let data = &frame.snapshot;
    let open = app.open.as_deref();
    wire::Application {
        id,
        label: app.label.clone(),
        favorite: app.favorite,
        main: Filter::Main.includes(app),
        app_summary: lang.app_summary(app, data, frame.history_failed),
        details: lang.details(app, data, frame.history_failed),
        origin: profiles::lookup_origin(lang, data, frame.history_failed, Some(app.id), None),
        members: app.members.iter().map(|m| member(lang, m, frame)).collect(),
        open: openings(lang, frame, Some(app.id), open),
        group: cards::group(
            lang,
            Some(app),
            open.unwrap_or_default(),
            data,
            frame.history_failed,
        ),
    }
}

fn member(lang: Lang, member: &Member, frame: &Update) -> wire::Member {
    let (criteria_text, last_readings, saved_text) =
        cards::source(lang, member, &frame.snapshot, frame.history_failed);
    wire::Member {
        id: IdentityId(member.identity.id.0),
        label: member.identity.label.clone(),
        criteria: member.criteria.as_ref().map(|c| {
            let p = c.properties();
            wire::Criteria {
                app_id: p.app_id.map(str::to_owned),
                name: p.name.map(str::to_owned),
                binary: p.binary.map(str::to_owned),
            }
        }),
        last: member.last.as_ref().map(playback),
        last_ceiling: member
            .last_ceiling
            .map(|(id, level)| (OpeningId(id.0), level)),
        criteria_text,
        last_readings,
        saved_text,
    }
}

fn playback(p: &Playback) -> wire::Playback {
    wire::Playback {
        id: OpeningId(p.id.0),
        identity: p.identity.map(|id| IdentityId(id.0)),
        gain: p.gain,
        ceiling: p.ceiling,
        mute: p.mute,
        channels: p.channels.clone(),
        positions: None,
        connections: None,
        origin: None,
    }
}

fn openings(
    lang: Lang,
    frame: &Update,
    app: Option<ApplicationId>,
    open: Option<&[Playback]>,
) -> Option<Vec<wire::Playback>> {
    let data = &frame.snapshot;
    Some(
        open?
            .iter()
            .map(|p| wire::Playback {
                origin: Some(profiles::lookup_origin(
                    lang,
                    data,
                    frame.history_failed,
                    app,
                    Some(p.id),
                )),
                positions: data.positions.get(&p.id).cloned(),
                connections: data
                    .connections
                    .get(&p.id)
                    .map(|view| connections(lang, view)),
                ..playback(p)
            })
            .collect(),
    )
}

pub(crate) fn graph_id(id: GraphId) -> [u64; 3] {
    [id.epoch.0, id.serial.0, id.generation]
}

pub(crate) fn state_id(state: LinkState) -> wire::LinkState {
    match state {
        LinkState::Unknown => wire::LinkState::Unknown,
        LinkState::Error => wire::LinkState::Error,
        LinkState::Unlinked => wire::LinkState::Unlinked,
        LinkState::Init => wire::LinkState::Init,
        LinkState::Negotiating => wire::LinkState::Negotiating,
        LinkState::Allocating => wire::LinkState::Allocating,
        LinkState::Paused => wire::LinkState::Paused,
        LinkState::Active => wire::LinkState::Active,
    }
}

fn port(p: &Port) -> wire::Port {
    wire::Port {
        id: graph_id(p.id),
        node: graph_id(p.node),
        channel: p.channel.clone(),
    }
}

fn connections(lang: Lang, view: &Connections) -> wire::Connections {
    let coverage = match view.coverage {
        Coverage::Discovering => wire::Coverage::Discovering,
        Coverage::Ready => wire::Coverage::Ready,
        Coverage::Partial => wire::Coverage::Partial,
        Coverage::Lost => wire::Coverage::Lost,
    };
    let destinations = view
        .destinations
        .iter()
        .map(|d| {
            let kind = match d.node.kind {
                NodeKind::Playback => wire::NodeKind::Playback,
                NodeKind::Sink => wire::NodeKind::Sink,
                NodeKind::Intermediate => wire::NodeKind::Intermediate,
                NodeKind::Unknown => wire::NodeKind::Unknown,
            };
            wire::Destination {
                node: wire::Node {
                    id: graph_id(d.node.id),
                    kind,
                    name: d.node.name.clone(),
                    label: lang.destination(d),
                },
                links: d
                    .links
                    .iter()
                    .map(|link| wire::Link {
                        id: graph_id(link.link.id),
                        output: port(&link.output),
                        input: port(&link.input),
                        state: state_id(link.state),
                        state_text: lang.link_state(link.state).into(),
                    })
                    .collect(),
            }
        })
        .collect();
    wire::Connections {
        coverage,
        destinations,
    }
}

fn event(lang: Lang, e: &Entry, app: Option<AppId>) -> wire::Event {
    let (marker, resumed) = match &e.marker {
        None => (None, None),
        Some(Marker::Interrupted) => (Some(wire::Marker::Interrupted), None),
        Some(Marker::Resumed(view)) => (Some(wire::Marker::Resumed), Some(connections(lang, view))),
    };
    wire::Event {
        received: ReceptionId(e.received),
        opening: OpeningId(e.opening.0),
        app,
        label: e.label.to_string(),
        at: e.at.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs()),
        gain: e.gain,
        ceiling: e.ceiling,
        settings: wire::Settings {
            mute: e.settings.mute,
            channels: e.settings.channels,
            map: e.settings.map,
            tracking: e.settings.tracking,
        },
        path: e
            .path
            .as_ref()
            .map(|(before, after)| [connections(lang, before), connections(lang, after)]),
        marker,
        resumed,
        interrupted_at: e.interrupted_at.map(ReceptionId),
        resumed_at: e.resumed_at.map(ReceptionId),
        comparison: e.comparison.as_deref().map(comparison),
        record: history::live(lang, e),
    }
}

fn change(value: FieldChange) -> wire::FieldChange {
    match value {
        FieldChange::Unknown => wire::FieldChange::Unknown,
        FieldChange::Baseline => wire::FieldChange::Baseline,
        FieldChange::Unchanged => wire::FieldChange::Unchanged,
        FieldChange::Changed => wire::FieldChange::Changed,
        FieldChange::Interrupted => wire::FieldChange::Interrupted,
        FieldChange::Resumed => wire::FieldChange::Resumed,
    }
}

fn comparison(c: &Comparison) -> wire::Comparison {
    wire::Comparison {
        before: c.before.as_deref().map(reading),
        after: reading(&c.after),
        gain: change(c.gain),
        ceiling: change(c.ceiling),
        mute: change(c.mute),
        channels: change(c.channels),
        map: change(c.map),
    }
}

fn reading(r: &Reading) -> wire::Reading {
    let l = &r.levels;
    wire::Reading {
        epoch: r.epoch.0,
        received: ReceptionId(r.received),
        opening: OpeningId(r.opening.0),
        levels: wire::Levels {
            gain: l.gain,
            ceiling: l.ceiling,
            mute: l.mute,
            channels: l.channels.clone(),
            map: l.map.clone(),
            floor: l.floor,
            locked: l.locked,
            soft_mute: l.soft_mute,
            soft_channels: l.soft_channels.clone(),
            invalid: l.invalid,
        },
    }
}
