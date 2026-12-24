//! Owned values crossing the worker/UI boundary. Only the catalog decides
//! ownership, visibility and the meaning of a missing observation.
use volume_scout_core::{
    Activity, ApplicationId, Catalog, Criteria, HistoryEntry, Identity, IdentityId, Playback,
    PlaybackId, ProfileStatus, Protection, SavedProfile,
};

#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub apps: Vec<App>,
    pub unattributed: Option<Vec<Playback>>,
    pub profiles: Vec<(SavedProfile, Option<IdentityId>)>,
    pub freshness: ProfileStatus,
    pub history: Vec<HistoryEntry>,
    pub suspended: bool,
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
