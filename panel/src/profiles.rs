//! Read-only projection of the catalog's last complete, filtered profile scan.
mod lookup;
#[cfg(test)]
mod tests;

use crate::{
    i18n::Lang,
    model::{App, Snapshot},
};
use glib::Unichar;
use lookup::Origin;
pub(crate) use lookup::{typed_key, visible};
#[cfg(test)]
use serde_json::{Value, json};
use volume_scout_core::{
    ApplicationId, IdentityId, PlaybackId, ProfileKey, ProfileScope, ProfileStatus, SavedProfile,
};
use volume_scout_panel_contract::{self as wire, ProfileKind};

pub(crate) fn lookup_origin(
    lang: Lang,
    data: &Snapshot,
    history_failed: bool,
    app: Option<ApplicationId>,
    opening: Option<PlaybackId>,
) -> wire::Origin {
    let origin = Origin::resolve(lang, data, app, opening);
    let profiles = visible(data, history_failed);
    let available = !profiles.is_empty();
    // Exact criteria preserve case, accents and whitespace. Their order follows
    // the member criteria, independently of the order of saved profiles.
    let keys: Vec<_> = origin.keys.iter().map(typed_key).collect();
    let mut reasons = std::collections::BTreeMap::new();
    for (typed, key) in keys.iter().zip(&origin.keys) {
        let found = profiles.iter().any(|(profile, _)| profile.key == *key);
        reasons.insert(
            typed.clone(),
            origin.explanation(lang, Some(key), available, found).into(),
        );
    }
    wire::Origin {
        keys,
        multiple: origin.multiple,
        initial_query: origin.initial_query(profiles),
        reason: origin.explanation(lang, None, available, false).into(),
        exact_reasons: reasons,
        title: origin.title,
    }
}

pub(crate) fn profile_rows(
    lang: Lang,
    data: &Snapshot,
    history_failed: bool,
) -> Vec<wire::Profile> {
    visible(data, history_failed)
        .iter()
        .map(|(profile, owner)| {
            let key = typed_key(&profile.key);
            let (kind, value) = match &profile.key {
                ProfileKey::AppId(s) => (ProfileKind::AppId, s.as_str()),
                ProfileKey::AppName(s) => (ProfileKind::AppName, s.as_str()),
                ProfileKey::SharedNotification => (ProfileKind::SharedNotification, "Notification"),
                ProfileKey::MediaName(s) => (ProfileKind::MediaName, s.as_str()),
                ProfileKey::MediaRole(s) => (ProfileKind::MediaRole, s.as_str()),
                ProfileKey::NodeName(s) => (ProfileKind::NodeName, s.as_str()),
            };
            let scope = profile.scope.map(|scope| match scope {
                ProfileScope::Dedicated => wire::ProfileScope::Dedicated,
                ProfileScope::Shared => wire::ProfileScope::Shared,
            });
            let (name, why) = description(lang, &profile.key);
            let source = attribution(lang, profile, *owner, &data.apps);
            let search = normalized(&format!("{name} {key} {source} {why}"));
            wire::Profile {
                key,
                kind,
                value: value.into(),
                scope,
                identity: owner.map(|id| wire::IdentityId(id.0)),
                gain: profile.gain,
                mute: profile.mute,
                channels: profile.channels.clone(),
                name: name.into(),
                why: why.into(),
                source,
                shared: shared(profile),
                linked: owner.is_some(),
                values: values(lang, profile),
                search,
            }
        })
        .collect()
}

pub(crate) fn scan_status(lang: Lang, data: &Snapshot, hidden: bool, scanning: bool) -> String {
    let message = if hidden {
        lang.tr(
            "Settings hidden. Restart after fixing the history file so hidden keys can be checked.",
        )
    } else {
        match data.freshness {
            ProfileStatus::Unknown => lang.tr("No complete scan available"),
            ProfileStatus::Stale => lang.tr("Outdated · Showing the last complete scan"),
            ProfileStatus::Current => lang.ctx("scan", "Last complete scan"),
        }
    };
    let mut parts = Vec::new();
    if scanning {
        parts.push(lang.tr("Refreshing…"));
    }
    parts.push(message);
    if !hidden && data.freshness != ProfileStatus::Unknown && data.profiles.is_empty() {
        parts.push(lang.tr("No visible settings"));
    }
    parts.join(" · ")
}

fn shared(profile: &SavedProfile) -> bool {
    profile.scope == Some(ProfileScope::Shared) || profile.key == ProfileKey::SharedNotification
}

fn attribution(
    lang: Lang,
    profile: &SavedProfile,
    owner: Option<IdentityId>,
    apps: &[App],
) -> String {
    if shared(profile) {
        lang.tr("Shared · Sender unknown").into()
    } else if let Some(id) = owner {
        match apps
            .iter()
            .find(|app| app.members.iter().any(|m| m.identity.id == id))
        {
            Some(app) if !app.label.trim().is_empty() => lang.format(
                lang.tr("Linked · {app}"),
                &[("app", app.label.replace('\0', "�"))],
            ),
            _ => lang.tr("Linked").to_owned(),
        }
    } else {
        lang.tr("Unattributed").into()
    }
}

fn description(lang: Lang, key: &ProfileKey) -> (&str, &'static str) {
    match key {
        ProfileKey::AppName(s) => (s, lang.tr("Another application can have the same name.")),
        ProfileKey::AppId(s) => (
            s,
            lang.tr("An application ID alone does not prove which playback used this setting."),
        ),
        ProfileKey::SharedNotification => (
            lang.tr("Notifications"),
            lang.tr("Several applications can send these sounds."),
        ),
        ProfileKey::MediaRole(s) => (
            s,
            lang.tr("A role describes a use, such as music. It does not identify the application."),
        ),
        ProfileKey::MediaName(s) => (s, lang.tr("A media name alone cannot identify its source.")),
        ProfileKey::NodeName(s) => (
            s,
            lang.tr("The audio node name does not identify the application."),
        ),
    }
}

fn values(lang: Lang, profile: &SavedProfile) -> [String; 3] {
    let mute = match profile.mute {
        Some(true) => lang.ctx("mute", "On"),
        Some(false) => lang.ctx("mute", "Off"),
        None => lang.ctx("mute", "Unknown"),
    };
    let levels = match &profile.channels {
        Some(levels) => levels
            .iter()
            .map(|&v| lang.exact_level(v))
            .collect::<Vec<_>>()
            .join(" · "),
        None => lang.ctx("channels", "Unknown").into(),
    };
    [lang.exact_factor(profile.gain), mute.into(), levels]
}

fn normalized(text: &str) -> String {
    glib::normalize(text.trim().to_lowercase(), glib::NormalizeMode::Default)
        .chars()
        .filter(|c| !c.is_mark())
        .collect()
}

// Existing wire assertions exercise the serialized shape as well as the projection.
#[cfg(test)]
fn origin(
    lang: Lang,
    data: &Snapshot,
    hidden: bool,
    app: Option<ApplicationId>,
    opening: Option<PlaybackId>,
) -> Value {
    json!(lookup_origin(lang, data, hidden, app, opening))
}

#[cfg(test)]
fn profiles(lang: Lang, data: &Snapshot, hidden: bool) -> Value {
    json!(profile_rows(lang, data, hidden))
}
