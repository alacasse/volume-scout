"""Resolve a saved-settings search within a single backend snapshot."""

import unicodedata


def visible_profiles(frame):
    snapshot = frame["snapshot"]
    if frame["history_failed"] or snapshot["freshness"] == "unknown":
        return []
    return snapshot["profiles"]


def scan_indicator(frame):
    # The window displays the actual diagnostic. Even a nonblocking line
    # warning should be visible on the retained scan.
    freshness = frame["snapshot"]["freshness"]
    if (frame["history_failed"] or frame["profile_diagnostic"] is not None
            or freshness == "stale" or (freshness == "unknown" and not frame["scanning"])):
        return "vs-amber", "dialog-warning-symbolic"
    if frame["scanning"]:
        return "vs-muted", "view-refresh-symbolic"
    return "vs-accent", "object-select-symbolic"


def resolve_origin(frame, request, tr):
    """Use only the requested opening's criteria, never a sibling's."""
    if not request:
        return None
    snapshot = frame["snapshot"]
    app_id = request.get("app_id")
    opening = request.get("opening")
    app = next((a for a in snapshot["apps"] if a["id"] == app_id), None)
    if app is not None and opening is None:
        return app["origin"]
    playbacks = app["open"] if app else snapshot["unattributed"]
    if opening is not None:
        for playback in playbacks or ():
            if playback["id"] == opening and playback["origin"] is not None:
                return playback["origin"]

    # The selected opening or application may have disappeared between
    # frames. Retain context but offer no exact match.
    if app:
        source = app["label"].replace("\0", "�")
        title = tr("From {source} · #{opening}", source=source, opening=opening)
    elif opening is not None:
        title = tr("From unavailable source · #{opening}", opening=opening)
    else:
        title = tr("From unavailable source")
    reason = (tr("No name or ID available for this source. Search all visible settings.")
              if visible_profiles(frame) else tr("No visible settings to compare."))
    return dict(title=title, keys=[], initial_query="", reason=reason, exact_reasons={})


def exact_key(origin, query):
    if origin and query in origin["keys"]:
        return query
    return None


def normalized(query):
    """Use the same decomposition as the backend's free-search index."""
    text = unicodedata.normalize("NFD", query.strip().lower())
    return "".join(c for c in text if not unicodedata.category(c).startswith("M"))


def matches(profile, exact, text):
    if exact is not None:
        return profile["key"] == exact
    return text in profile["search"]
