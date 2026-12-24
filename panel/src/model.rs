//! Owned values crossing the worker/UI boundary. Only the catalog decides
//! ownership, visibility and the meaning of a missing observation.
use std::collections::BTreeMap;
use volume_scout_core::{
    Activity, ApplicationId, Catalog, Criteria, HistoryEntry, Identity, IdentityId, Playback,
    PlaybackId, ProfileStatus, Protection, SavedProfile,
};
use volume_scout_observer::Connections;

#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub apps: Vec<App>,
    pub unattributed: Option<Vec<Playback>>,
    /// Missing observations are unknown. Only a ready graph can confirm no links.
    pub connections: BTreeMap<PlaybackId, Connections>,
    pub profiles: Vec<(SavedProfile, Option<IdentityId>)>,
    pub freshness: ProfileStatus,
    pub history: Vec<HistoryEntry>,
    pub suspended: bool,
}

impl Snapshot {
    /// Project only openings published by the product, including unattributed
    /// ones. Neither a prior reading nor a technical player is a current row.
    pub fn with_connections(mut self, get: impl Fn(PlaybackId) -> Option<Connections>) -> Self {
        self.connections = self
            .apps
            .iter()
            .flat_map(|app| app.open.iter().flatten())
            .chain(self.unattributed.iter().flatten())
            .filter_map(|p| get(p.id).map(|value| (p.id, value)))
            .collect();
        self
    }
}

#[derive(Debug, PartialEq)]
pub struct App {
    pub id: ApplicationId,
    pub label: String,
    pub favorite: bool,
    pub protection: Protection,
    pub members: Vec<Member>,
    /// None = missing inventory. Some(empty) = confirmed inactive.
    pub open: Option<Vec<Playback>>,
}

#[derive(Debug, PartialEq)]
pub struct Member {
    pub identity: Identity,
    pub last: Option<Playback>,
    /// Independent of the last gain. The two readings can belong to different openings.
    pub last_ceiling: Option<(PlaybackId, f64)>,
    pub criteria: Option<Criteria>,
}

impl From<&Catalog> for Snapshot {
    fn from(catalog: &Catalog) -> Self {
        let apps = catalog
            .applications()
            .map(|app| App {
                id: app.id,
                label: app.label.into(),
                favorite: app.favorite,
                protection: app.protection,
                members: app
                    .identities
                    .iter()
                    .map(|identity| Member {
                        identity: identity.clone(),
                        last: catalog.last_live(identity.id).cloned(),
                        last_ceiling: catalog.last_ceiling(identity.id),
                        criteria: catalog.criteria(identity.id).cloned(),
                    })
                    .collect(),
                open: match app.activity {
                    Activity::Unknown => None,
                    Activity::Inactive => Some(vec![]),
                    Activity::Active(open) => Some(open.to_vec()),
                },
            })
            .collect();
        Self {
            apps,
            unattributed: catalog.unattributed().map(<[_]>::to_vec),
            connections: BTreeMap::new(),
            profiles: catalog
                .profiles()
                .map(|(profile, id)| (profile.clone(), id))
                .collect(),
            freshness: catalog.profile_status(),
            history: catalog.history().to_vec(),
            suspended: catalog.suspended(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Main,
    All,
    Protection,
}

impl Filter {
    pub fn includes(self, app: &App) -> bool {
        match self {
            Self::Main => app.favorite || app.open.as_ref().is_some_and(|p| !p.is_empty()),
            Self::All => true,
            Self::Protection => app.protection.enabled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use volume_scout_observer::{Epoch, Event, Identity, LivePlaybacks, Serial, StreamId};

    #[test]
    fn graph_projection_queries_only_current_product_openings() {
        let mut catalog = Catalog::new([]).unwrap();
        let epoch = Epoch(1);
        let mut live = LivePlaybacks::new(&mut catalog, epoch);
        let stream = |n| StreamId {
            epoch,
            serial: Serial(n),
        };
        let (visible, reserved, closed) = (stream(1), stream(2), stream(3));
        for event in [
            Event::Added(visible),
            Event::Added(reserved),
            Event::Identified(
                reserved,
                Identity::new(None, Some("Probe"), None, None).reserved_player(),
            ),
            Event::Added(closed),
            Event::Removed(closed),
            Event::Ready,
        ] {
            live.audio_event(&mut catalog, epoch, &event);
        }
        let id = live.playback_id(visible).unwrap();
        let frame = Snapshot::from(&catalog).with_connections(|opening| {
            assert_eq!(opening, id);
            live.connections(opening)
        });
        assert_eq!(frame.connections.len(), 1);
        assert_eq!(frame.connections.get(&id), live.connections(id).as_ref());
        assert!(frame.with_connections(|_| None).connections.is_empty());
        live.audio_event(&mut catalog, epoch, &Event::Lost);
        let offline = Snapshot::from(&catalog).with_connections(|_| panic!("no open inventory"));
        assert!(offline.connections.is_empty());
    }
}
