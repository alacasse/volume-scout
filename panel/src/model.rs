//! Owned values crossing the worker/UI boundary. Only the catalog decides
//! ownership, visibility and the meaning of a missing observation.
use std::collections::BTreeMap;
use volume_scout_core::{
    Activity, ApplicationId, Catalog, Criteria, HistoryEntry, Identity, IdentityId, Playback,
    PlaybackId, ProfileStatus, Protection, SavedProfile,
};
use volume_scout_observer::Connections;

/// Resolve a complete front stereo pair in left/right order and indicate
/// whether its received order was reversed. SPA reports FL and FR as IDs 3 and 4.
pub(crate) fn stereo(channels: Option<&[f64]>, map: Option<&[String]>) -> Option<([f64; 2], bool)> {
    let [a, b] = channels? else { return None };
    let reversed = stereo_reversed(map?)?;
    Some((if reversed { [*b, *a] } else { [*a, *b] }, reversed))
}

/// The position order can be compared even when levels are missing.
pub(crate) fn stereo_reversed(map: &[String]) -> Option<bool> {
    let [first, second] = map else { return None };
    match (first.as_str(), second.as_str()) {
        ("FL" | "3", "FR" | "4") => Some(false),
        ("FR" | "4", "FL" | "3") => Some(true),
        _ => None,
    }
}

#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub apps: Vec<App>,
    pub unattributed: Option<Vec<Playback>>,
    /// Missing observations are unknown. Only a ready graph can confirm no links.
    pub connections: BTreeMap<PlaybackId, Connections>,
    /// Current channel labels in measurement order, never inferred from links.
    pub positions: BTreeMap<PlaybackId, Vec<String>>,
    pub profiles: Vec<(SavedProfile, Option<IdentityId>)>,
    pub freshness: ProfileStatus,
    pub history: Vec<HistoryEntry>,
    pub suspended: bool,
}

impl Snapshot {
    /// Project only openings published by the product, including unattributed
    /// ones. Neither a prior reading nor a technical player is a current row.
    fn visible_ids(&self) -> impl Iterator<Item = PlaybackId> + '_ {
        self.apps
            .iter()
            .flat_map(|app| app.open.iter().flatten())
            .chain(self.unattributed.iter().flatten())
            .map(|p| p.id)
    }

    pub fn with_connections(mut self, get: impl Fn(PlaybackId) -> Option<Connections>) -> Self {
        self.connections = self
            .visible_ids()
            .filter_map(|id| get(id).map(|value| (id, value)))
            .collect();
        self
    }

    pub fn with_positions<'a>(mut self, get: impl Fn(PlaybackId) -> Option<&'a [String]>) -> Self {
        self.positions = self
            .visible_ids()
            .filter_map(|id| get(id).map(|map| (id, map.to_vec())))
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
            positions: BTreeMap::new(),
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
    fn stereo_needs_one_left_and_one_right_for_the_same_two_values() {
        let levels = [0., 0.5];
        for left in ["3", "FL"] {
            for right in ["4", "FR"] {
                assert_eq!(
                    stereo(Some(&levels), Some(&[left.into(), right.into()])),
                    Some((levels, false))
                );
                assert_eq!(
                    stereo(Some(&levels), Some(&[right.into(), left.into()])),
                    Some(([0.5, 0.], true))
                );
            }
        }
        for pair in [
            ["3", "FL"],
            ["FR", "4"],
            ["FL", "FL"],
            ["0", "FR"],
            ["FL", ""],
        ] {
            assert!(stereo(Some(&levels), Some(&pair.map(String::from))).is_none());
        }
        let map = ["FL".into(), "FR".into()];
        assert!(stereo(Some(&levels), None).is_none());
        assert!(stereo(None, Some(&map)).is_none());
        assert!(stereo(Some(&levels[..1]), Some(&map)).is_none());
        assert!(stereo(Some(&levels), Some(&map[..1])).is_none());
        assert!(
            stereo(
                Some(&[1., 2., 3.]),
                Some(&["FL".into(), "FR".into(), "FC".into()])
            )
            .is_none()
        );
    }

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
        let map = ["FL".into(), "FR".into()];
        let frame = frame.with_positions(|opening| {
            assert_eq!(opening, id);
            Some(&map)
        });
        assert_eq!(frame.positions[&id], map);
        let frame = frame.with_positions(|_| None);
        assert!(frame.positions.is_empty());
        assert!(frame.with_connections(|_| None).connections.is_empty());
        live.audio_event(&mut catalog, epoch, &Event::Lost);
        let offline = Snapshot::from(&catalog)
            .with_connections(|_| panic!("no open inventory"))
            .with_positions(|_| panic!("no open inventory"));
        assert!(offline.connections.is_empty());
    }
}
