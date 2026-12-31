//! Only identity criteria shown in Sources can start an exact lookup.
//! A matching key does not establish a link to a catalog member.
use crate::{i18n::Lang, model::Snapshot};
use volume_scout_core::{
    ApplicationId, IdentityId, PlaybackId, ProfileKey, ProfileStatus, SavedProfile,
};

type Visible = (SavedProfile, Option<IdentityId>);

pub(crate) fn visible(snapshot: &Snapshot, history_failed: bool) -> &[Visible] {
    if history_failed || snapshot.freshness == ProfileStatus::Unknown {
        &[]
    } else {
        &snapshot.profiles
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Origin {
    pub title: String,
    pub keys: Vec<ProfileKey>,
    pub(super) multiple: bool,
}

impl Origin {
    pub fn resolve(
        lang: Lang,
        snapshot: &Snapshot,
        app: Option<ApplicationId>,
        opening: Option<PlaybackId>,
    ) -> Self {
        let app = snapshot.apps.iter().find(|a| Some(a.id) == app);
        let mut title = match app {
            Some(a) => lang.format(
                lang.tr("From {source}"),
                &[("source", a.label.replace('\0', "�"))],
            ),
            None if opening
                .is_some_and(|id| snapshot.unattributed.iter().flatten().any(|p| p.id == id)) =>
            {
                lang.tr("From unattributed playback").to_owned()
            }
            None => lang.tr("From unavailable source").to_owned(),
        };
        if let Some(id) = opening {
            title.push_str(&format!(" · #{}", id.0));
        }

        let mut keys = Vec::new();
        let mut multiple = false;
        if let Some(app) = app {
            let members = match opening {
                Some(id) => {
                    let identity = app
                        .open
                        .iter()
                        .flatten()
                        .find(|p| p.id == id)
                        .and_then(|p| p.identity);
                    app.members
                        .iter()
                        .find(|m| Some(m.identity.id) == identity)
                        .map_or(&[][..], std::slice::from_ref)
                }
                None => &app.members[..],
            };
            multiple = members.len() > 1;
            for criteria in members.iter().filter_map(|m| m.criteria.as_ref()) {
                let props = criteria.properties();
                // Profile keys reject NULs. Truncating a criterion
                // could instead select a different, valid key.
                let valid = |s: &&str| !s.contains('\0');
                for key in [
                    props
                        .name
                        .filter(valid)
                        .map(|s| ProfileKey::AppName(s.into())),
                    props
                        .app_id
                        .filter(valid)
                        .map(|s| ProfileKey::AppId(s.into())),
                ]
                .into_iter()
                .flatten()
                {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
        }
        Self {
            title,
            keys,
            multiple,
        }
    }

    pub fn initial_query(&self, profiles: &[Visible]) -> String {
        if self.multiple {
            return String::new();
        }
        self.keys
            .iter()
            .find(|&k| profiles.iter().any(|(p, _)| p.key == *k))
            .or(self.keys.first())
            .map(typed_key)
            .unwrap_or_default()
    }

    pub fn explanation(
        &self,
        lang: Lang,
        exact: Option<&ProfileKey>,
        available: bool,
        found: bool,
    ) -> &'static str {
        if !available {
            return lang.tr("No visible settings to compare.");
        }
        if self.keys.is_empty() {
            return lang
                .tr("No name or ID available for this source. Search all visible settings.");
        }
        match exact {
            Some(_) if !found => lang.tr("No visible setting matches this exact criterion."),
            Some(ProfileKey::AppName(_)) => lang.tr("Same application name as in Sources. We cannot tell whether this setting was used or who changed it."),
            Some(_) => lang.tr("Same application ID as in Sources. We cannot tell whether this setting was used or who changed it."),
            None if self.multiple => lang.tr("Free search. This application has several identities. Choose a criterion from Sources for an exact match."),
            None => lang.tr("Free search across all visible settings. Choose a criterion for an exact match."),
        }
    }
}

pub(crate) fn typed_key(key: &ProfileKey) -> String {
    match key {
        ProfileKey::AppId(value) => format!("application.id:{value}"),
        ProfileKey::AppName(value) => format!("application.name:{value}"),
        ProfileKey::MediaName(value) => format!("media.name:{value}"),
        ProfileKey::MediaRole(value) => format!("media.role:{value}"),
        ProfileKey::NodeName(value) => format!("node.name:{value}"),
        ProfileKey::SharedNotification => "media.role:Notification".into(),
    }
}
