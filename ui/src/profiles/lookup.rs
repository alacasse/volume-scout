//! Interpret the current projection only. Criteria come from the requested
//! source, independently of which settings are visible in the latest scan.
use crate::{
    Lookup,
    i18n::Lang,
    wire::{Freshness, Origin, Profile, Update},
};
use glib::Unichar;

pub(super) fn visible(frame: &Update) -> &[Profile] {
    if frame.history_failed || frame.snapshot.freshness == Freshness::Unknown {
        &[]
    } else {
        &frame.snapshot.profiles
    }
}

pub(super) fn indicator(frame: &Update) -> (&'static str, &'static str) {
    let freshness = frame.snapshot.freshness;
    if frame.history_failed
        || frame.profile_diagnostic.is_some()
        || freshness == Freshness::Stale
        || (freshness == Freshness::Unknown && !frame.scanning)
    {
        ("vs-amber", "dialog-warning-symbolic")
    } else if frame.scanning {
        ("vs-muted", "view-refresh-symbolic")
    } else {
        ("vs-accent", "object-select-symbolic")
    }
}

pub(super) fn resolve(frame: &Update, request: &Lookup, tr: Lang) -> Origin {
    let snapshot = &frame.snapshot;
    let app = snapshot
        .apps
        .iter()
        .find(|app| Some(app.id) == request.app_id);
    let title = if let Some(opening) = request.opening {
        let inventory = match app {
            Some(app) => &app.open,
            None => &snapshot.unattributed,
        };
        if let Some(origin) = inventory
            .iter()
            .flatten()
            .find(|p| p.id == opening)
            .and_then(|p| p.origin.as_ref())
        {
            return origin.clone();
        }
        // Keep the source visible after closure, without reusing the
        // application's wider set of criteria or another opening's keys.
        match app {
            Some(app) => tr.fmt(
                "From {source} · #{opening}",
                &[
                    ("source", &app.label.replace('\0', "�")),
                    ("opening", &opening),
                ],
            ),
            None => tr.fmt(
                "From unavailable source · #{opening}",
                &[("opening", &opening)],
            ),
        }
    } else if let Some(app) = app {
        return app.origin.clone();
    } else {
        tr.tr("From unavailable source").into()
    };

    let reason = if visible(frame).is_empty() {
        tr.tr("No visible settings to compare.")
    } else {
        tr.tr("No name or ID available for this source. Search all visible settings.")
    };
    Origin {
        title,
        keys: Vec::new(),
        multiple: false,
        initial_query: String::new(),
        reason: reason.into(),
        exact_reasons: Default::default(),
    }
}

pub(super) fn exact<'a>(origin: Option<&Origin>, query: &'a str) -> Option<&'a str> {
    origin?.keys.iter().any(|key| key == query).then_some(query)
}

pub(super) fn normalized(query: &str) -> String {
    glib::normalize(query.trim().to_lowercase(), glib::NormalizeMode::Default)
        .chars()
        .filter(|c| !c.is_mark())
        .collect()
}

pub(super) fn matches(profile: &Profile, exact: Option<&str>, text: &str) -> bool {
    match exact {
        Some(key) => profile.key == key,
        None => profile.search.contains(text),
    }
}
