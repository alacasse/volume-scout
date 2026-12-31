"""Application cards retain their disclosures across filtering and updates."""

from .common import Adw, GObject, Gtk, accessible_label
from .home_comparison import Comparison
from .home_measurements import matches
from .home_sources import Sources
from .home_widgets import Columns, disclosure, show, wrapping


def _app_icon(root, owner, name):
    if owner is None:
        return Gtk.Image(icon_name="audio-x-generic-symbolic", pixel_size=36)
    theme = Gtk.IconTheme.get_for_display(root.get_display())
    for member in owner["members"]:
        criteria = member["criteria"]
        if criteria is None:
            continue
        for key in ("app_id", "binary", "name"):
            icon = criteria[key]
            if icon and "/" not in icon and "\0" not in icon and theme.has_icon(icon):
                return Gtk.Image(icon_name=icon, pixel_size=36)
    return Adw.Avatar.new(36, name, True)


class Card:
    def __init__(self, app, owner, columns):
        self.app = app
        self.root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, css_classes=["card"])
        self.root.set_name(f"home-card-{owner['id']}" if owner else "home-unattributed")
        self._header(owner)
        self._playbacks(owner, columns)
        if owner:
            self._drawer(owner)
            self.comparison.resize_sources = self.drawer.resize

    def _header(self, owner):
        app = self.app
        self.header = Gtk.Box(spacing=3, css_classes=["vs-app-head"])
        self.root.append(self.header)
        self.contents = Gtk.Box(spacing=9)
        self.header.append(self.contents)
        name = owner["label"] if owner else app.tr("Unattributed playbacks")
        name = name.translate(str.maketrans("\0\n\r", "   "))
        self.contents.append(_app_icon(self.root, owner, name))
        info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        title = wrapping(name)
        title.add_css_class("title-3")
        self.status = wrapping()
        self.status.set_name("home-status")
        self.status.set_selectable(True)
        self.status.set_halign(Gtk.Align.START)
        self.status.add_css_class("vs-muted")
        info.append(title)
        info.append(self.status)
        self.contents.append(info)

        actions = Gtk.Box(spacing=3, visible=owner is not None)
        self.header.append(actions)
        if owner is None:
            return
        self.app_id = owner["id"]
        face = Gtk.Box(spacing=5)
        face.append(Gtk.Image(icon_name="document-open-recent-symbolic"))
        face.append(Gtk.Label(label=app.tr("Journal")))
        tip = app.tr("Change journal · {name}", name=name)
        history = Gtk.Button(child=face, valign=Gtk.Align.CENTER, tooltip_text=tip)
        history.set_name("app-journal")
        history.add_css_class("suggested-action")
        accessible_label(history, tip)
        history.connect("clicked", lambda _: app.navigate(
            "history", app_id=self.app_id, name=name, opening=None
        ))
        actions.append(history)
        self.star = Gtk.Button(valign=Gtk.Align.CENTER, css_classes=["flat", "circular"])
        self.star.set_name("home-favorite")
        self.star.connect("clicked", self._favorite)
        actions.append(self.star)

    def _favorite(self, button):
        if button.get_sensitive() and not self.app.saving and self.app.send({
            "v": 1, "op": "favorite", "app": self.app_id, "value": not self.favorite,
        }):
            button.set_sensitive(False)

    def _playbacks(self, owner, columns):
        self.live = Gtk.Box(
            orientation=Gtk.Orientation.VERTICAL, spacing=3, visible=False,
            css_classes=["vs-app-live"],
        )
        self.root.append(self.live)
        digest = Gtk.Box(spacing=7, margin_bottom=4)
        digest.add_css_class("vs-digest")
        digest.add_css_class("vs-mint" if owner else "vs-lilac")
        digest.append(Gtk.Image(icon_name="dialog-information-symbolic"))
        self.differences = wrapping()
        self.differences.set_name("home-differences")
        self.differences.set_selectable(True)
        self.differences.set_hexpand(True)
        digest.append(self.differences)
        self.differences.bind_property("visible", digest, "visible", GObject.BindingFlags.SYNC_CREATE)
        explanation = self.app.tr(
            "Only known readings are compared. These settings do not establish audibility.",
        )
        self.differences.set_tooltip_text(explanation)
        self.differences.update_property([Gtk.AccessibleProperty.DESCRIPTION], [explanation])
        self.live.append(digest)
        self.comparison = Comparison(
            self.app, self.live, columns, self.header, self.contents, self.differences
        )

    def _drawer(self, owner):
        app = self.app
        actions = Gtk.Box(
            orientation=Gtk.Orientation.VERTICAL, spacing=6, visible=owner is not None,
            css_classes=["vs-app-foot"],
        )
        self.root.append(actions)
        controls = Gtk.Box(spacing=8)
        actions.append(controls)
        drawer = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9, css_classes=["vs-wash", "vs-drawer"])
        self.sources = disclosure(app.tr("Sources"), drawer, "view-list-symbolic")
        self.sources.set_name("home-sources")
        self.sources.set_tooltip_text(app.tr("Last readings, identities and sources"))
        self.sources.add_css_class("flat")
        self.sources.add_css_class("vs-accent")
        controls.append(self.sources)
        actions.append(drawer)
        self.drawer = Sources(app, owner, drawer)

    def update(self, owner, frame):
        self.favorite = owner["favorite"]
        self.star.set_sensitive(frame["editable"] and not self.app.saving)
        icon = "starred-symbolic" if self.favorite else "non-starred-symbolic"
        if self.star.get_icon_name() != icon:
            self.star.set_icon_name(icon)
            if self.favorite:
                tip = self.app.tr("Remove from favorites")
                self.star.add_css_class("vs-favorite")
            else:
                tip = self.app.tr("Add to favorites")
                self.star.remove_css_class("vs-favorite")
            self.star.set_tooltip_text(tip)
            accessible_label(self.star, tip)

        self.readings(owner, owner["open"] or [], owner["group"])
        for style in ("vs-amber", "vs-pill"):
            if owner["open"] is None:
                self.status.add_css_class(style)
            else:
                self.status.remove_css_class(style)

        self.drawer.update(owner, frame)

    def readings(self, owner, playbacks, group):
        show(self.status, group["summary"])
        show(self.differences, group["differences"])
        self.live.set_visible(bool(playbacks))
        self.comparison.update(owner, playbacks)


class Cards:
    def __init__(self, app):
        self.app = app
        self.root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, css_classes=["vs-cards"])
        self.empty = wrapping()
        self.empty.set_name("home-empty")
        self.empty.set_xalign(0.5)
        self.empty.set_margin_top(32)
        self.empty.add_css_class("vs-muted")
        self.root.append(self.empty)
        self.columns = Columns()
        self.rows = {}
        self.unattributed = Card(app, None, self.columns)
        self.unattributed.root.set_visible(False)
        self.root.append(self.unattributed.root)

    def update(self, frame, show_all, query, active_filter):
        data = frame["snapshot"]
        query = query.strip().lower() if show_all else ""
        unknown = data["unattributed"]
        group = data["unattributed_group"]
        visible = bool(unknown) and matches(group, query)
        self.unattributed.root.set_visible(visible)
        self.unattributed.readings(None, unknown or [], group)
        for key in self.rows.keys() - {owner["id"] for owner in data["apps"]}:
            old = self.rows.pop(key)
            old.drawer.report.close()
            if old.root.get_mapped() and old.root.get_focus_child():
                active_filter.grab_focus()
            self.root.remove(old.root)

        # Hide rather than recreate filtered cards. Application IDs, not
        # names or criteria, own favorite actions and disclosure state.
        for owner in data["apps"]:
            key = owner["id"]
            include = (show_all or owner["main"]) and matches(owner["group"], query)
            if not include and key not in self.rows:
                continue
            # Even a hidden card can lose its pinned reference or saved keys.
            visible |= include
            if key not in self.rows:
                card = Card(self.app, owner, self.columns)
                self.rows[key] = card
                self.root.append(card.root)
                self.root.reorder_child_after(self.unattributed.root, card.root)
            card = self.rows[key]
            card.root.set_visible(include)
            card.update(owner, frame)
        empty = group.get("empty_text")
        reason = "search" if query else "all" if show_all else "main"
        show(self.empty, empty[reason] if empty and not visible else "")
