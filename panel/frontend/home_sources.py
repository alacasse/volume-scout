"""Identity, last measurements and linked profiles in the Sources drawer."""

from .common import Gtk, accessible_label, text_width
from .home_reading import exact_level
from .home_report import Report
from .home_widgets import lookup, section, show, wrapping
from .profiles_lookup import visible_profiles

H, V = Gtk.Orientation.HORIZONTAL, Gtk.Orientation.VERTICAL


def _value(parent, name):
    label = wrapping()
    label.set_name("source-" + name)
    label.set_selectable(True)
    parent.append(label)
    return label


def _pair(parent):
    row = Gtk.Box(homogeneous=True, spacing=10)
    parent.append(row)
    return row


class Field:
    def __init__(self, parent, caption, name):
        self.root = Gtk.Box(orientation=V, spacing=1)
        self.caption = wrapping(caption)
        self.caption.set_css_classes(["caption", "vs-muted"])
        self.root.append(self.caption)
        self.value = _value(self.root, name)
        parent.append(self.root)

    def set(self, text):
        self.root.set_visible(text is not None)
        show(self.value, text or "")
        if text:
            accessible_label(self.value, f"{self.caption.get_text()} · {self.value.get_text()}")


def _ordered(parent, rows, items, key, create):
    """Move widgets with their identity or key, retaining focus and selection."""
    previous = None
    present = set()
    for item in items:
        identity = item[key]
        present.add(identity)
        if identity not in rows:
            rows[identity] = create(item)
            parent.append(rows[identity].root)
        row = rows[identity]
        if row.root.get_prev_sibling() != previous:
            parent.reorder_child_after(row.root, previous)
        previous = row.root
        yield row, item
    for identity in rows.keys() - present:
        parent.remove(rows.pop(identity).root)


class Sources:
    def __init__(self, app, owner, drawer):
        self.app = app
        self.groups = Gtk.Box(orientation=V, spacing=12)
        drawer.append(self.groups)
        self.actions = Gtk.Box(orientation=V, spacing=8)
        self.search = lookup(app, owner, None)
        self.search.set_hexpand(True)
        self.actions.append(self.search)
        self.report = Report(app.tr)
        self.actions.append(self.report.button)
        drawer.append(self.actions)
        self.sections = {}

    def resize(self, width):
        # Long keys wrap inside a card and must not affect the breakpoint.
        wide = width >= 70 + 3 * text_width(self.actions, "0" * 23)
        self.actions.set_orientation(H if wide else V)
        for source in self.sections.values():
            source.arrange(wide)

    def update(self, owner, frame):
        self.report.update(owner["details"])
        rows = _ordered(self.groups, self.sections, owner["members"], "id",
                        lambda _: Source(self.app))
        for number, (source, member) in enumerate(rows, 1):
            source.arrange(self.actions.get_orientation() == H)
            source.update(number, member, owner, frame)


class Source:
    def __init__(self, app):
        self.app = app
        tr = app.tr
        self.root = Gtk.Box(orientation=V, spacing=9, css_classes=["vs-source-group"])
        identity, self.title = section("", "system-search-symbolic")
        self.title.set_selectable(True)
        self.root.append(identity)
        self.label = Field(identity, tr("Identity label"), "label")
        self.no_criteria = _value(identity, "no-criteria")
        self.name = Field(identity, tr("Name"), "name")
        self.binary = Field(identity, tr("Binary"), "binary")
        self.identifier = Field(identity, tr("Identifier"), "identifier")
        self.openings = Field(identity, tr("Open playbacks"), "openings")
        self.readings = Readings(app, self.root)
        settings, _ = section(tr("Saved settings"), "document-save-symbolic")
        self.root.append(settings)
        self.saved = Gtk.Box(orientation=V, spacing=9)
        settings.append(self.saved)
        self.profiles = {}
        self.empty = _value(settings, "empty")
        self.scan = _value(settings, "scan")
        self.scan.add_css_class("vs-muted")

    def arrange(self, wide):
        self.root.set_orientation(H if wide else V)
        self.root.set_homogeneous(wide)

    def update(self, number, member, owner, frame):
        tr = self.app.tr
        self.root.set_name(f"source-identity-{number}")
        show(self.title, tr("Identity #{number}", number=number))
        criteria = member["criteria"] or {}
        self.label.set(member["label"] if member["label"] not in criteria.values() else None)
        show(self.no_criteria, tr("No criteria available") if member["criteria"] is None else "")
        self.name.set(criteria.get("name"))
        self.binary.set(criteria.get("binary"))
        self.identifier.set(criteria.get("app_id"))
        ids = [tr("#{number}", number=p["id"]) for p in owner["open"] or ()
               if p["identity"] == member["id"]]
        self.openings.set(" · ".join(ids) if len(owner["members"]) > 1 and ids else None)
        self.readings.update(member, owner, frame["snapshot"])
        profiles = (p for p in visible_profiles(frame) if p["identity"] == member["id"])
        for row, profile in _ordered(self.saved, self.profiles, profiles, "key",
                                     lambda p: Saved(tr, p["key"])):
            row.update(profile["values"])
        self.saved.set_visible(bool(self.profiles))
        freshness = frame["snapshot"]["freshness"]
        known = not frame["history_failed"] and freshness != "unknown"
        show(self.empty, tr("No linked saved profile") if known and not self.profiles else "")
        if frame["history_failed"]:
            status = tr("Settings hidden because history could not be read.")
        elif freshness == "unknown":
            status = tr("No complete scan")
        elif freshness == "stale":
            status = tr("Outdated · Last complete scan")
        else:
            status = tr("Last complete scan")
        show(self.scan, status)


class Saved:
    def __init__(self, tr, key):
        self.root = Gtk.Box(orientation=V, spacing=5)
        self.key = _value(self.root, "key")
        show(self.key, key)
        pair = _pair(self.root)
        self.gain = Field(pair, tr("Gain"), "saved-gain")
        self.mute = Field(pair, tr("Mute"), "saved-mute")
        self.levels = Field(self.root, tr("Levels"), "levels")

    def update(self, values):
        self.gain.set(values[0])
        self.mute.set(values[1])
        self.levels.set(values[2])


def _origin(tr, data, opening):
    if data["unattributed"] is None:
        state = tr("activity unknown")
    elif (any(p["id"] == opening for p in data["unattributed"])
          or any(p["id"] == opening for a in data["apps"] for p in a["open"] or ())):
        state = tr("open")
    else:
        state = tr("closed")
    return tr("Playback #{number} · {state}", number=opening, state=state)


def _sample(playback):
    # The ceiling can change without a new gain sample.
    return tuple(playback[k] for k in ("id", "gain", "mute", "channels"))


class Readings:
    def __init__(self, app, parent):
        self.app = app
        tr = app.tr
        root, _ = section(tr("Last readings"), "document-open-recent-symbolic")
        parent.append(root)
        self.origin = _value(root, "origin")
        root.append(Gtk.Separator())
        values = _pair(root)
        self.gain = Field(values, tr("Gain"), "gain")
        self.ceiling = Field(values, tr("Ceiling"), "ceiling")
        self.gain.value.add_css_class("vs-source-factor")
        self.ceiling.value.add_css_class("vs-source-factor")
        self.gain_origin = _value(self.gain.root, "gain-origin")
        self.ceiling_origin = _value(self.ceiling.root, "ceiling-origin")
        self.extra = Gtk.Box(orientation=V, spacing=6)
        root.append(self.extra)
        self.extra.append(Gtk.Separator())
        pair = _pair(self.extra)
        self.mute = Field(pair, tr("Mute"), "mute")
        self.channels = Field(pair, tr("Channels"), "channels")

    def update(self, member, owner, data):
        tr = self.app.tr
        last = member["last"]
        gain = (last["id"], last["gain"]) if last and last["gain"] is not None else None
        ceiling = member["last_ceiling"]
        common = gain and ceiling and gain[0] == ceiling[0]
        show(self.origin, _origin(tr, data, gain[0]) if common else "")
        for field, source, reading in ((self.gain, self.gain_origin, gain),
                                       (self.ceiling, self.ceiling_origin, ceiling)):
            field.set(exact_level(self.app, reading[1]) + "×" if reading else tr("No reading"))
            show(source, _origin(tr, data, reading[0]) if reading and not common else "")

        retain = gain is not None and not any(
            _sample(p) == _sample(last) for p in owner["open"] or ()
        )
        self.extra.set_visible(retain)
        if retain:
            mute = last["mute"]
            state = tr("Unknown", context="mute") if mute is None else (
                tr("On", context="mute") if mute else tr("Off", context="mute")
            )
            self.mute.set(state)
            levels = last["channels"]
            self.channels.set(" · ".join(exact_level(self.app, n) for n in levels)
                              if levels else tr("Unknown", context="levels"))
