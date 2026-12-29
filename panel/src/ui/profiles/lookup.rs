//! Only identity criteria shown in Sources can start an exact lookup.
//! A matching key does not establish a link to a catalog member.
use crate::{i18n::Lang, model::Snapshot};
use volume_scout_core::{
    ApplicationId, IdentityId, PlaybackId, ProfileKey, ProfileStatus, SavedProfile,
};

type Visible = (SavedProfile, Option<IdentityId>);

pub(super) fn visible(snapshot: &Snapshot, history_failed: bool) -> &[Visible] {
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
    multiple: bool,
}

impl Origin {
    pub fn resolve(
        lang: Lang,
        snapshot: &Snapshot,
        app: Option<ApplicationId>,
        opening: Option<PlaybackId>,
    ) -> Self {
        let app = snapshot.apps.iter().find(|a| Some(a.id) == app);
        let source = match app {
            Some(a) => &a.label,
            None if opening
                .is_some_and(|id| snapshot.unattributed.iter().flatten().any(|p| p.id == id)) =>
            {
                lang.tr("unattributed playback", "le flux non attribué")
            }
            None => lang.tr("unavailable source", "une source indisponible"),
        };
        let source = source.replace('\0', "�");
        let mut title = format!("{} {source}", lang.tr("From", "Depuis"));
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
                // Profile keys reject NULs. Truncating a criterion for GTK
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

    pub fn exact(&self, query: &str) -> Option<&ProfileKey> {
        self.keys.iter().find(|k| typed_key(k) == query)
    }

    pub fn explanation(
        &self,
        lang: Lang,
        exact: Option<&ProfileKey>,
        available: bool,
        found: bool,
    ) -> &'static str {
        if !available {
            return lang.tr(
                "No visible settings to compare.",
                "Aucun réglage visible à comparer.",
            );
        }
        if self.keys.is_empty() {
            return lang.tr(
                "No name or ID available for this source. Search all visible settings.",
                "Aucun nom ou identifiant disponible pour cette source. La recherche porte sur tous les réglages visibles.",
            );
        }
        match exact {
            Some(_) if !found => lang.tr(
                "No visible setting matches this exact criterion.",
                "Aucun réglage visible ne reprend exactement ce critère.",
            ),
            Some(ProfileKey::AppName(_)) => lang.tr(
                "Same application name as in Sources. We cannot tell whether this setting was used or who changed it.",
                "Même nom d’application que dans Sources. On ignore si ce réglage a été utilisé et qui l’a modifié.",
            ),
            Some(_) => lang.tr(
                "Same application ID as in Sources. We cannot tell whether this setting was used or who changed it.",
                "Même identifiant d’application que dans Sources. On ignore si ce réglage a été utilisé et qui l’a modifié.",
            ),
            None if self.multiple => lang.tr(
                "Free search. This application has several identities. Choose a criterion from Sources for an exact match.",
                "Recherche libre. Cette application regroupe plusieurs identités. Choisissez un critère de Sources pour une correspondance exacte.",
            ),
            None => lang.tr(
                "Free search across all visible settings. Choose a criterion for an exact match.",
                "Recherche libre dans tous les réglages visibles. Choisissez un critère pour une correspondance exacte.",
            ),
        }
    }
}

pub(super) fn typed_key(key: &ProfileKey) -> String {
    match key {
        ProfileKey::AppId(value) => format!("application.id:{value}"),
        ProfileKey::AppName(value) => format!("application.name:{value}"),
        ProfileKey::MediaName(value) => format!("media.name:{value}"),
        ProfileKey::MediaRole(value) => format!("media.role:{value}"),
        ProfileKey::NodeName(value) => format!("node.name:{value}"),
        ProfileKey::SharedNotification => "media.role:Notification".into(),
    }
}
