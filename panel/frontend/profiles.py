"""Read-only saved settings, independent global and contextual searches."""

from .common import (
    Adw, GLib, Gtk, accessible_label, natural, preserve_focus, restore_focus,
    reveal_focus, scroll, selection_bounds, text_width,
)
from .focus import selection_range
from .profiles_lookup import (
    exact_key, matches, normalized, resolve_origin, scan_indicator, visible_profiles,
)
from .profiles_rows import (
    Row, VERTICAL, WIDE, arrangement, column_titles, inset_box, limit_paragraph,
    secondary, text_label, vertical,
)


class Profiles:
    def __init__(self, app):
        self.app = app
        self.request = {}
        self.origin = None
        self.active_key = None
        self.global_focus = None
        self.buttons = {}
        self.rows = []
        self.layout = VERTICAL
        self.queued = False
        self.global_query = ""
        self.root = vertical()
        self.root.add_css_class("vs-profiles")
        self.page = vertical()
        self.tools = Gtk.Grid(column_spacing=14)
        self.page.append(self.tools)
        self._build_header()
        self._build_context()
        self._build_search()
        self.columns = column_titles(app.tr)
        self.page.append(self.columns)
        self.list = vertical()
        self.page.append(self.list)
        self.note = Gtk.Box(spacing=9)
        self.note.add_css_class("vs-hint")
        self.hint_icon = Gtk.Image(icon_name="help-about-symbolic", valign=Gtk.Align.START,
                                   accessible_role=Gtk.AccessibleRole.PRESENTATION)
        self.hint_icon.add_css_class("vs-muted")
        self.note.append(self.hint_icon)
        self.hint = secondary()
        limit_paragraph(self.hint)
        self.note.append(self.hint)
        self.page.append(self.note)

        # The search and explanations must scroll too, even with many criteria.
        self.scroll = scroll(self.page)
        # Let the viewport shrink below the previous grid's minimum request.
        # No horizontal scrollbar is needed after reflow.
        self.scroll.set_policy(Gtk.PolicyType.EXTERNAL, Gtk.PolicyType.AUTOMATIC)
        self.global_position = self.scroll.get_vadjustment()
        self.adaptive = Adw.BreakpointBin(child=self.scroll, vexpand=True,
                                          height_request=140, width_request=260)
        self.page.set_margin_start(0)
        self.page.set_margin_end(0)
        preserve_focus(self.adaptive, self.scroll)
        self.root.append(self.adaptive)
        self.page.connect("map", self._observe)
        self.page.connect("unmap", self._disconnect)
        self.scroll.get_hadjustment().connect("notify::page-size", self._queue_layout)
        # A first empty scan leaves both the origin and the row list unchanged.
        self._filter()

    def _build_header(self):
        tr = self.app.tr
        self.heading = text_label(tr("Saved settings"), "title-3", "vs-heading")
        self.heading.set_hexpand(True)
        self.tools.attach(self.heading, 0, 0, 1, 1)
        action = Gtk.Box(spacing=6)
        action.append(Gtk.Image(icon_name="view-refresh-symbolic"))
        self.refresh_text = text_label(tr("Refresh"))
        self.refresh_text.set_wrap(False)
        action.append(self.refresh_text)
        tooltip = tr("Refresh saved settings")
        self.refresh = Gtk.Button(child=action, sensitive=False, tooltip_text=tooltip,
                                  valign=Gtk.Align.CENTER, halign=Gtk.Align.END)
        self.refresh.add_css_class("vs-accent")
        self.refresh.add_css_class("vs-refresh")
        accessible_label(self.refresh, tooltip)
        self.refresh.connect("clicked", self._refresh)
        self.tools.attach(self.refresh, 2, 0, 1, 1)
        intro = text_label(tr(
            "Your audio system can reuse saved settings when playback starts. "
            "Several applications can share a setting.",
        ), "vs-intro")
        limit_paragraph(intro)
        self.tools.attach(intro, 0, 2, 3, 1)
        self.scan = Gtk.Box(spacing=8)
        self.scan.add_css_class("vs-scan")
        self.scan_icon = Gtk.Image(valign=Gtk.Align.START)
        self.status = text_label("", "vs-secondary")
        limit_paragraph(self.status)
        self.scan.append(self.scan_icon)
        self.scan_text = Gtk.Box(spacing=6, hexpand=True)
        self.scan_text.append(self.status)
        self.scan.append(self.scan_text)
        self.tools.attach(self.scan, 0, 3, 3, 1)

    def _build_context(self):
        self.context = vertical()
        self.context.add_css_class("card")
        self.context.add_css_class("vs-origin")
        self.context.set_visible(False)
        body = inset_box(Gtk.Orientation.VERTICAL)
        origin = Gtk.Box(spacing=6)
        self.title = text_label("", "vs-profile-name")
        self.title.set_hexpand(True)
        self.all = Gtk.Button(label=self.app.tr("All settings"),
                              valign=Gtk.Align.CENTER)
        self.all.get_child().set_wrap(True)
        for name in ("flat", "vs-accent", "vs-all"):
            self.all.add_css_class(name)
        self.all.connect("clicked", self._all_settings)
        origin.append(self.title)
        origin.append(self.all)
        body.append(origin)
        self.reason = secondary()
        limit_paragraph(self.reason)
        body.append(self.reason)
        self.choices = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, min_children_per_line=1,
                                   max_children_per_line=4, column_spacing=6, row_spacing=6,
                                   halign=Gtk.Align.START)
        self.choices.add_css_class("vs-criteria")
        body.append(self.choices)
        self.missing_key = text_label("", "vs-profile-key")
        self.missing_key.set_selectable(True)
        self.missing_key.set_visible(False)
        body.append(self.missing_key)
        self.context.append(body)
        self.tools.attach(self.context, 0, 4, 3, 1)

    def _build_search(self):
        tr = self.app.tr
        self.find = Gtk.Box(valign=Gtk.Align.CENTER)
        self.find.add_css_class("vs-find")
        self.search = Gtk.SearchEntry(
            placeholder_text=tr("Name, ID, role or key"), hexpand=True)
        accessible_label(self.search, tr("Search saved settings"))
        self.search.connect("stop-search", lambda _: self._choose(None))
        self.search.connect("changed", self._search_changed)
        self.find.append(self.search)
        self.count = secondary()
        self.count.set_hexpand(True)
        self.scan_text.append(self.count)
        self.tools.attach(self.find, 0, 1, 3, 1)

    def _observe(self, page):
        self.listeners = [
            page.get_settings().connect("notify::" + prop, self._queue_layout)
            for prop in ("gtk-font-name", "gtk-xft-dpi")
        ]
        self._queue_layout()

    def _disconnect(self, page):
        for listener in self.listeners:
            page.get_settings().disconnect(listener)

    def _queue_layout(self, *_):
        if self.page.get_mapped() and not self.queued:
            self.queued = True
            GLib.idle_add(self._layout)

    def _layout(self):
        self.queued = False
        width = self.scroll.get_hadjustment().get_page_size()
        if not self.page.get_mapped() or not width:
            return
        # Measure against the viewport. During a shrink the old grid can
        # still be wider than the space now available for the page.
        self._layout_header(width)
        # The column headings and records share 17px of padding per side.
        layout = arrangement(self.columns, self.rows, width - 34)
        if self.layout != layout:
            self.layout = layout
            self.columns.set_visible(self.list.get_visible() and layout == WIDE)
            for row in self.rows:
                row.layout(layout)

    def _layout_header(self, width):
        gap = self.tools.get_column_spacing()
        action = natural(self.refresh)
        if not self.refresh_text.get_visible():
            action += self.refresh.get_child().get_spacing() + text_width(self.refresh_text)
        title = natural(self.heading)
        self.refresh_text.set_visible(width >= title + 2 * gap + action)
        query = self.search.create_pango_layout(self.search.get_placeholder_text())
        # Include the search and clear icons, padding and the two grid gaps.
        entry = query.get_pixel_size()[0] + 60
        inline = width >= title + action + 2 * gap + entry
        cell = self.tools.get_layout_manager().get_layout_child(self.find)
        cell.set_column(int(inline))
        cell.set_column_span(1 if inline else 3)
        cell.set_row(0 if inline else 1)
        self.search.set_size_request(entry if inline else -1, -1)
        self.find.set_hexpand(not inline)
        self.scan_text.set_orientation(Gtk.Orientation.HORIZONTAL if inline else Gtk.Orientation.VERTICAL)
        self.count.set_xalign(1 if inline else 0)
        if inline:
            self.page.remove_css_class("vs-narrow")
        else:
            self.page.add_css_class("vs-narrow")

    def _refresh(self, button):
        if not button.is_sensitive():
            return
        button.set_sensitive(False)
        if not self.app.send({"v": 1, "op": "refresh"}):
            button.set_sensitive(True)

    def navigate(self, request):
        if request:
            if not self.request:
                self.global_query = self.search.get_text()
            self.scroll.set_vadjustment(Gtk.Adjustment())
            origin = resolve_origin(self.app.frame, request, self.app.tr)
            self._set_origin(origin)
            self._choose(exact_key(origin, origin["initial_query"]))
        elif self.request:
            self._set_origin(None)
            self.search.set_text(self.global_query)
            self._filter()
            self.scroll.set_vadjustment(self.global_position)
        self.request = request

    def _keys(self):
        for row in self.rows:
            yield row.selectable[2]
        yield self.missing_key

    def _focused_key(self):
        for label in self._keys():
            if label.has_focus():
                return label.get_text(), selection_range(label)
        return None

    def _restore_key(self, key, bounds):
        for label in self._keys():
            if label.get_mapped() and label.get_text() == key:
                break
        else:
            return
        if label.has_focus() and selection_range(label) == bounds:
            return
        restore_focus(label)
        label.select_region(0, 0)

        # X11 can still deliver loss of the previous primary selection.
        def reselect():
            if label.has_focus() and label.get_text() == key and not selection_bounds(label):
                label.select_region(*bounds)

        if bounds:
            GLib.idle_add(reselect)

    def remember_focus(self):
        # A lookup can reuse the very same entry and key labels.
        if self.request:
            return
        if self.search.get_state_flags() & Gtk.StateFlags.FOCUS_WITHIN:
            cursor = self.search.get_delegate().get_position()
            start, end = self.search.get_selection_bounds() or (cursor, cursor)
            anchor = end if cursor == start else start
            self.global_focus = None, (anchor, cursor)
        else:
            self.global_focus = self._focused_key()

    def restore_focus(self):
        saved, self.global_focus = self.global_focus, None
        if saved is None:
            return
        key, bounds = saved
        if key is not None:
            self._restore_key(key, bounds)
        elif self.search.get_mapped():
            entry = self.search
            expected = entry.get_text()
            restore_focus(entry.get_delegate())

            def reselect():
                if entry.get_state_flags() & Gtk.StateFlags.FOCUS_WITHIN and entry.get_text() == expected:
                    entry.select_region(*bounds)

            GLib.idle_add(reselect)

    def update(self, frame):
        self.refresh.set_sensitive(not self.app.refresh_pending and not frame["scanning"])
        if self.status.get_text() != frame["scan_status"]:
            self.status.set_text(frame["scan_status"])
        color, icon = scan_indicator(frame)
        if not self.scan.has_css_class(color):
            self.scan.set_css_classes(["vs-scan", color])
            self.scan_icon.set_from_icon_name(icon)
        origin = resolve_origin(frame, self.request, self.app.tr)
        profiles = visible_profiles(frame)
        changed = profiles != [row.profile for row in self.rows]
        if not changed and self.origin == origin:
            return
        focused = self._focused_key()
        if self.origin != origin:
            self._set_origin(origin)
        if changed:
            self._reconcile(profiles)
        self._filter()
        if focused:
            self._restore_key(*focused)

    def _reconcile(self, profiles):
        # Keep unaffected widgets (including selections) across a refresh.
        previous = {row.profile["key"]: row for row in self.rows}
        rows = []
        for profile in profiles:
            row = previous.get(profile["key"])
            if row is None or row.profile != profile:
                row = Row(self.app, profile)
                row.layout(self.layout)
                self.list.append(row.card)
            else:
                del previous[profile["key"]]
            self.list.reorder_child_after(row.card, rows[-1].card if rows else None)
            rows.append(row)
        for row in previous.values():
            # Move focus before unparenting a key that will be replaced.
            if row.card.get_mapped() and row.card.get_focus_child():
                self.scroll.grab_focus()
            self.list.remove(row.card)
        self.rows = rows

    def _set_origin(self, origin):
        self.origin = origin
        self.context.set_visible(origin is not None)
        if origin:
            self.title.set_text(origin["title"])
        keys = origin["keys"] if origin else []
        tr = self.app.tr
        hint = tr("Name, ID, role or key")
        self.search.set_placeholder_text(tr("Free search") if keys else hint)
        self.search.set_tooltip_text(hint if keys else None)
        accessible_label(self.search, tr("Free search. Typing clears the selected criterion.")
                         if keys else tr("Search saved settings"))
        if list(self.buttons) != keys:
            while child := self.choices.get_child_at_index(0):
                self.choices.remove(child)
            self.buttons.clear()
            for key in keys:
                self._add_choice(key)
        # A vanished source invalidates its exact query. A new scan that
        # merely loses the matching profile must still report no exact match.
        if self.active_key not in keys:
            self.active_key = None

    def _add_choice(self, key):
        kind, _, value = key.partition(":")
        tr = self.app.tr
        text = (tr("Name · {value}", value=value) if kind == "application.name"
                else tr("ID · {value}", value=value))
        title = text_label(text)
        title.set_max_width_chars(36)
        title.set_xalign(0.5)
        button = Gtk.ToggleButton(child=title, tooltip_text=text)
        accessible_label(button, text)
        button.connect("clicked", lambda _: self._choose(key))
        self.choices.append(button)
        button.get_parent().set_focusable(False)
        self.buttons[key] = button

    def _choose(self, key):
        # Clearing the text may emit changed synchronously or not at all.
        self.search.set_text("")
        self.active_key = key
        self._filter()

    def _all_settings(self, *_):
        self._choose(None)
        self.search.grab_focus()

    def _search_changed(self, entry):
        self.active_key = None
        self._filter()
        if entry.get_state_flags() & Gtk.StateFlags.FOCUS_WITHIN:
            reveal_focus(entry)

    def _filter(self):
        exact = self.active_key
        text = normalized(self.search.get_text())
        count = 0
        for row in self.rows:
            show = matches(row.profile, exact, text)
            row.card.set_visible(show)
            count += show
        available = bool(self.rows)
        searchable = available or bool(self.buttons)
        self.find.set_visible(searchable)
        self.search.set_visible(searchable)
        self.count.set_visible(available and (count > 0 or exact is None))
        self.columns.set_visible(count > 0 and self.layout == WIDE)
        self.note.set_visible(count > 0)
        self.list.set_visible(count > 0)
        self._queue_layout()
        tr = self.app.tr
        self.hint.set_text(
            tr("Levels follow file order. Channel positions are unknown.") if exact else
            tr("A matching name or ID does not prove the setting was applied. "
               "Levels follow file order. Channel positions are unknown.")
        )
        if count == 0:
            summary = tr("No visible settings match this search.")
        else:
            summary = tr.plural("{n} visible setting", "{n} visible settings", count)
        self.count.set_text(summary)
        if self.origin:
            selectable = bool(self.buttons)
            self.reason.set_visible(available)
            self.choices.set_visible(selectable)
            self.all.set_visible(selectable)
            self.reason.set_text(self.origin["exact_reasons"].get(exact, self.origin["reason"]))
            for key, button in self.buttons.items():
                button.set_active(key == exact)
        missing = exact if exact and not count else ""
        if self.missing_key.get_text() != missing:
            self.missing_key.set_text(missing)
        self.missing_key.set_visible(bool(missing))
