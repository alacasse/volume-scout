"""Application journal, live history and the independent startup import."""

from .common import (
    Adw,
    Gdk,
    Gtk,
    Pango,
    accessible_label,
    breakpoint,
    preserve_focus,
    restore_focus,
    setter,
)
from .focus import selection_range
from .history_inspector import Inspector
from .history_records import FILTERS, Page, Row, reconcile
from .history_rows import journal_row

H = Gtk.Orientation.HORIZONTAL
V = Gtk.Orientation.VERTICAL


class ScrollRestore:
    """A hidden pane can switch sources twice before its next allocation."""

    def __init__(self, window):
        self.window = window
        self.pending = None

    def saved(self):
        if self.pending is not None:
            return self.pending
        return self.window.get_vadjustment().get_value()

    def restore(self, offset):
        # Avoid a frame at the top when restoring a source. The next allocation
        # may still change the adjustment bounds, especially for hidden panes.
        self.window.get_vadjustment().set_value(offset)
        if self.pending is None:
            if not offset:
                return
            self.window.add_tick_callback(self._tick)
        self.pending = offset
        self.ready = False

    def _tick(self, window, clock):
        if not window.get_mapped():
            return True
        if not self.ready:
            self.ready = True
            return True
        if self.pending:
            window.get_vadjustment().set_value(self.pending)
        self.pending = None
        return False


def _wrap_button(button):
    child = button.get_child()
    if isinstance(child, Gtk.Label):
        child.set_wrap(True)
        child.set_justify(Gtk.Justification.CENTER)


class History:
    def __init__(self, app):
        self.tr = app.tr
        self.live = Page()
        self.archive = Page()
        self.page = self.live
        self.recent = []
        self.imported = None
        self.failed = False
        self.shown = []
        self.returning = False
        self.opening_journal = False
        self.restoring = False

        self.root = Gtk.Box(orientation=V, css_classes=["vs-history"])
        self._toolbar()
        self.display = Inspector(app)
        sidebar = Adw.NavigationPage.new(self._table(), self.tr("Events"))
        content = Adw.NavigationPage.new(self._detail(), self.tr("Details", context="event view"))
        self.split = Adw.NavigationSplitView(
            sidebar=sidebar,
            content=content,
            min_sidebar_width=290,
            max_sidebar_width=470,
            sidebar_width_fraction=0.4,
        )
        adaptive = Adw.BreakpointBin(
            child=self.split, vexpand=True, height_request=140, width_request=260
        )
        narrow = breakpoint(680)
        setter(narrow, self.split, "collapsed", True)
        adaptive.add_breakpoint(narrow)
        preserve_focus(adaptive, self.split)
        self.root.append(adaptive)
        self._selected_text = None
        self.split.connect("unmap", self._remember_text)
        self.split.connect("notify::collapsed", self._reflow)
        self.split.connect("notify::show-content", self._layout)
        sidebar.connect("shown", self._returned)
        keys = Gtk.EventControllerKey()
        keys.connect("key-pressed", self._key_pressed)
        self.root.add_controller(keys)
        self._switch()

    def _toolbar(self):
        tr = self.tr
        self.top = Gtk.Box(css_classes=["vs-h-tools"])
        self.title = Gtk.Box()
        self.scope = Gtk.Label(
            xalign=0,
            single_line_mode=True,
            ellipsize=Pango.EllipsizeMode.END,
            css_classes=["title-3"],
        )
        self.title.append(self.scope)
        self.source = Gtk.Box(css_classes=["vs-segments"])
        window = Gtk.ToggleButton(
            name="history-window",
            label=tr("Window"),
            active=True,
            css_classes=["flat"],
        )
        self.import_button = Gtk.ToggleButton(
            name="history-import",
            label=tr("Imported"),
            group=window,
            css_classes=["flat"],
        )
        self.import_button.connect("toggled", self._source_changed)
        self.source.append(window)
        self.source.append(self.import_button)
        self.title.append(self.source)
        self.top.append(self.title)
        self.search = Gtk.SearchEntry(name="history-search", hexpand=True)
        self.search.set_width_chars(4)
        self.search.connect("changed", self._search_changed)
        self.top.append(self.search)
        # Isolate the horizontal request until the split gets its first allocation.
        self.tools = Gtk.ScrolledWindow(
            hscrollbar_policy=Gtk.PolicyType.EXTERNAL,
            vscrollbar_policy=Gtk.PolicyType.NEVER, focusable=False, child=self.top
        )
        self.root.append(self.tools)
        self.filters = Gtk.FlowBox(
            selection_mode=Gtk.SelectionMode.NONE,
            min_children_per_line=2,
            max_children_per_line=8,
            css_classes=["vs-filters"],
        )
        self.filter_names = (
            tr("All"),
            tr("Gain"),
            tr("Ceiling"),
            tr("Links"),
            tr("Mute"),
            tr("Channels"),
            tr("Positions"),
            tr("Settings tracking"),
        )
        self.buttons = []
        for index, name in enumerate(FILTERS):
            button = Gtk.ToggleButton(
                name=f"history-filter-{name}", hexpand=True, css_classes=["flat"]
            )
            if index:
                button.set_group(self.buttons[0])
            else:
                button.set_active(True)
            button.connect("toggled", self._filter_changed, index)
            self.filters.append(button)
            button.get_parent().set_focusable(False)
            self.buttons.append(button)
        self.root.append(self.filters)
        # Keep the one-pixel rule out of FlowBox height calculations when
        # switching themes at an already allocated height.
        self.filter_rule = Gtk.Separator(orientation=H, css_classes=["vs-h-filter-rule"])
        self.root.append(self.filter_rule)

    def _table(self):
        self.info = Gtk.Box(spacing=6, css_classes=["vs-h-info"])
        self.common = Gtk.Label(
            name="history-common",
            xalign=0,
            hexpand=True,
            single_line_mode=True,
            ellipsize=Pango.EllipsizeMode.MIDDLE,
            css_classes=["vs-h-name"],
        )
        self.summary = Gtk.Label(xalign=0, css_classes=["caption", "vs-muted"])
        self.order = Gtk.Button(name="history-sort", css_classes=["flat", "caption"])
        self.order.connect("clicked", self._sort)
        self.info.append(self.common)
        self.info.append(self.summary)
        self.info.append(self.order)
        self.list = Gtk.ListBox(
            name="history-list",
            selection_mode=Gtk.SelectionMode.BROWSE,
            show_separators=False,
            css_classes=["vs-journal"],
        )
        self.list.connect("row-activated", self._activated)
        self.list.connect("row-selected", self._inspect)
        self.empty = Gtk.Label(wrap=True, css_classes=["dim-label"])
        self.reset = Gtk.Button(name="history-reset", halign=Gtk.Align.CENTER)
        self.reset.connect("clicked", self._reset)
        placeholder = Gtk.Box(
            orientation=V, spacing=10, valign=Gtk.Align.CENTER, margin_start=10, margin_end=10
        )
        placeholder.append(self.empty)
        placeholder.append(self.reset)
        self.list.set_placeholder(placeholder)
        self.scroll = Gtk.ScrolledWindow(
            vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER, child=self.list
        )
        self.list_restore = ScrollRestore(self.scroll)
        table = Gtk.Box(orientation=V, css_classes=["card", "vs-h-table"])
        table.append(self.info)
        table.append(Gtk.Separator(orientation=H))
        table.append(self.scroll)
        return table

    def _detail(self):
        tr = self.tr
        self.inspector = Gtk.Box(orientation=V)
        self.reading = Gtk.ScrolledWindow(
            vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER, child=self.display.root
        )
        self.detail_restore = ScrollRestore(self.reading)
        self.dock = Gtk.Box(spacing=6, css_classes=["vs-h-dock"])
        self.reveal = Gtk.Button(
            name="history-show-list", halign=Gtk.Align.START, css_classes=["flat"]
        )
        self.prev = Gtk.Button(icon_name="go-up-symbolic", tooltip_text=tr("Previous row"))
        self.next = Gtk.Button(icon_name="go-down-symbolic", tooltip_text=tr("Next row"))
        self.stamp = Gtk.Box()
        self.clock = Gtk.Label(name="history-event-time", css_classes=["vs-h-name", "numeric"])
        self.position = Gtk.Label(css_classes=["vs-muted"])
        self.stamp.append(self.clock)
        self.stamp.append(self.position)
        for widget in (self.reveal, self.stamp, self.prev, self.next):
            self.dock.append(widget)
        for button, offset in ((self.prev, -1), (self.reveal, 0), (self.next, 1)):
            button.connect("clicked", self._move, offset)
        self.inspector.append(self.dock)
        self.inspector.append(self.reading)
        self.display.technical.connect("notify::expanded", self._expanded)
        detail = Gtk.Box(orientation=V, css_classes=["vs-wash", "vs-h-detail"])
        detail.append(self.inspector)
        self.prompt = Gtk.Label(vexpand=True, css_classes=["dim-label"])
        detail.append(self.prompt)
        return detail

    def _save_offsets(self):
        self.page.offset = self.list_restore.saved()
        self.page.detail_offset = self.detail_restore.saved()

    def _source_changed(self, button):
        self._save_offsets()
        self.page = self.archive if button.get_active() else self.live
        self._switch()

    def _filter_changed(self, button, index):
        if button.get_active() and not self.restoring:
            self.page.category = index
            self._render(reset=True)

    def _search_changed(self, search):
        if not self.restoring:
            self.page.query = search.get_text()
            self._render(reset=True)

    def _sort(self, button):
        self.page.oldest_first = not self.page.oldest_first
        self._render(reset=True)

    def _reset(self, button):
        self.page.query = ""
        self.page.category = 0
        self.page.selected = None
        self.page.offset = self.page.detail_offset = 0
        self._switch()
        self.search.grab_focus()

    def _expanded(self, technical, spec):
        if technical.get_expanded():
            self.split.set_show_content(True)

    def _activated(self, widget, row):
        widget.select_row(row)
        self.split.set_show_content(True)

    def _returned(self, sidebar):
        # The target row may still be unmapped when Back is pressed.
        if self.returning:
            self.returning = False
            row = self.list.get_selected_row()
            if row:
                row.grab_focus()

    def _move(self, button, offset):
        row = self.list.get_selected_row()
        if row is None or not 0 <= row.get_index() + offset < len(self.shown):
            return
        target = self.list.get_row_at_index(row.get_index() + offset)
        self.list.select_row(target)
        if not offset:
            if self.split.get_collapsed():
                self.returning = True
                self.split.set_show_content(False)
            else:
                target.grab_focus()
        self._reveal_row(target)

    def _reveal_row(self, row, clock=None):
        if row.get_height() <= 0:
            return True
        if row.is_selected():
            y = row.get_allocation().y
            self.scroll.get_vadjustment().clamp_page(y, y + row.get_height())
        return False

    def _key_pressed(self, controller, key, code, mods):
        if key == Gdk.KEY_Escape and self.split.get_collapsed() and self.split.get_show_content():
            self.reveal.emit("clicked")
            return True
        if (
            Gdk.keyval_to_lower(key) == Gdk.KEY_f
            and mods & Gtk.accelerator_get_default_mod_mask() == Gdk.ModifierType.CONTROL_MASK
        ):
            self.split.set_show_content(False)
            self.search.grab_focus()
            return True
        return False

    def navigate(self, request):
        app_id = request.get("app_id")
        if app_id is None:
            self.opening_journal = False
            if self.page.app is not None:
                self.page = self.archive if self.import_button.get_active() else self.live
                self._switch()
            return
        self._save_offsets()
        opening = request.get("opening")
        self.page = Page(app=app_id, query="" if opening is None else f"#{opening}")
        title = self.tr("Journal · {name}", name=request["name"].replace("\0", "�"))
        self.scope.set_text(title)
        self.scope.set_tooltip_text(title)
        # Select from the incoming frame, never from the old hidden page.
        self.opening_journal = True

    def update(self, frame):
        first = self.imported is None
        if first:
            self.imported = [Row.imported(item) for item in frame["snapshot"]["history"]]
            self.failed = frame["history_failed"]
        recent = reconcile(self.recent, frame["recent"], self.tr)
        if not first and not self.opening_journal and self.recent == recent:
            return
        self.recent = recent
        if self.opening_journal:
            self.opening_journal = False
            self._switch()
            if self.list.get_selected_row():
                self.split.set_show_content(True)
        elif first or self.page is not self.archive:
            self._render()

    def _remember_text(self, split):
        # Collapsing the split selects the whole focused label before
        # BreakpointBin announces its new breakpoint to preserve_focus.
        root = split.get_root()
        target = root and root.get_focus()
        bounds = selection_range(target)
        self._selected_text = (target, bounds) if bounds and target.is_ancestor(split) else None

    def _reflow(self, split, spec):
        self._layout()
        if self._selected_text:
            target, bounds = self._selected_text
            self._selected_text = None
            if split.get_root() and split.get_root().get_focus() is target:
                target.select_region(*bounds)

    def _layout(self, *_):
        narrow = self.split.get_collapsed()
        orientation = V if narrow else H
        self.top.set_orientation(orientation)
        self.scope.set_hexpand(narrow)
        self.scope.set_max_width_chars(-1 if narrow else 48)
        self.stamp.set_orientation(orientation)
        self.stamp.set_spacing(0 if narrow else 8)
        self.stamp.set_hexpand(not narrow)
        self.position.set_xalign(0.5 if narrow else 0)
        self.reveal.set_hexpand(narrow)
        controls = not (narrow and self.split.get_show_content())
        self.tools.set_visible(controls)
        if narrow:
            self.root.add_css_class("vs-h-narrow")
        else:
            self.root.remove_css_class("vs-h-narrow")
        self.top.set_spacing(18 if not narrow else 8)
        self.title.set_spacing(16 if not narrow else 4)
        self.search.set_visible(controls)
        window_history = self.page is not self.archive
        self.filters.set_visible(controls and window_history)
        self.filter_rule.set_visible(controls and window_history)
        if narrow:
            title = self.tr("List & filters") if window_history else self.tr("List")
            self.reveal.set_label(title)
            self.reveal.set_tooltip_text(None)
            _wrap_button(self.reveal)
        else:
            title = self.tr("Find selection")
            self.reveal.set_icon_name("view-list-symbolic")
            self.reveal.set_tooltip_text(title)
        accessible_label(self.reveal, title)

    def _switch(self):
        scoped = self.page.app is not None
        imported = self.page is self.archive
        tr = self.tr
        self.source.set_visible(not scoped)
        if not scoped:
            self.scope.set_text(tr("History"))
            self.scope.set_tooltip_text(None)
        search = tr("Search titles or keys")
        self.search.set_tooltip_text(
            search if imported else tr("Search by time, text or exact playback number (#11)")
        )
        self.search.set_placeholder_text(search if imported else tr("Search or enter #11"))
        self.order.set_visible(not imported)
        self.split.set_show_content(False)
        self.restoring = True
        try:
            self.search.set_text(self.page.query)
            self.buttons[self.page.category].set_active(True)
        finally:
            self.restoring = False
        self._layout()
        self._render(reset=True, restore=True)

    def _describe(self, total, counts, shown, index):
        tr = self.tr
        imported = self.page is self.archive
        for i, (button, name, count) in enumerate(zip(self.buttons, self.filter_names, counts)):
            caption = f"{name}  {count}"
            if button.get_label() != caption:
                button.set_label(caption)
                _wrap_button(button)
            button.set_sensitive(i == 0 or count > 0 or i == self.page.category)
        self.order.set_label(
            tr("Oldest first ↑") if self.page.oldest_first else tr("Newest first ↓")
        )
        if imported:
            coverage = tr("Imported at startup · File order")
        else:
            coverage = tr("Identified playbacks · Up to 200 events per type")

        common = self.page.common_identity(shown)
        self.common.set_text(common or "")
        self.common.set_tooltip_text(common)
        self.common.set_visible(common is not None)
        self.summary.set_hexpand(common is None)
        self.summary.set_wrap(common is None or index is None)
        self.summary.set_tooltip_text(coverage)
        count = str(total) if len(shown) == total else f"{len(shown)} / {total}"
        if imported:
            self.summary_text = tr.plural("{count} entry", "{count} entries", total, count=count)
            self.summary_text += " · " + tr("File order")
        elif common:
            self.summary_text = count
        else:
            self.summary_text = tr.plural("{count} event", "{count} events", total, count=count)
        if index is None and shown:
            self.summary.set_text(tr("Selection unavailable. Select a row."))
        else:
            self.summary.set_text(self.summary_text)
        if imported and self.failed:
            text = tr("Could not read history")
        elif total:
            text = tr("No matches")
        elif self.page.app is not None:
            text = tr("No recent changes for this application")
        elif imported:
            text = tr("No visible imported records")
        else:
            text = tr("No changes observed yet")
        self.empty.set_text(text)
        self.reset.set_label(tr("Show all entries") if imported else tr("Show all changes"))
        self.reset.set_visible(bool(total and not shown))
        self.prompt.set_text(tr("Select an event") if shown else tr("No details available"))

    def _render(self, reset=False, restore=False):
        rows = (self.imported or []) if self.page is self.archive else self.recent
        total, counts, shown = self.page.matching(rows)
        index = self.page.selection(shown, rows, reset and not restore)
        self._describe(total, counts, shown, index)
        focused = self.list.get_focus_child() is not None
        if index is None:
            self.split.set_show_content(False)
            if self.root.get_mapped() and (focused or self.inspector.get_focus_child()):
                self.search.grab_focus()
            self.display.clear()
        self.inspector.set_visible(index is not None)
        self.prompt.set_visible(index is None)

        # Removing a focused row may temporarily select its neighbour.
        # Do not let that change the inspected reception.
        old, self.shown = self.shown, []
        keep = {} if reset else {row.key: row for row in shown}
        retained = set()
        for i in reversed(range(len(old))):
            row = old[i]
            if keep.get(row.key) is row:
                retained.add(row.key)
            else:
                self.list.remove(self.list.get_row_at_index(i))
        for i, row in enumerate(shown):
            if row.key not in retained:
                self.list.insert(journal_row(row, self.common, self.split), i)

        self.shown = shown
        if index is not None:
            selected = self.list.get_row_at_index(index)
            if self.list.get_selected_row() == selected:
                self._inspect(self.list, selected)
            else:
                self.list.select_row(selected)
            if focused and self.root.get_mapped() and shown[index].key not in retained:
                restore_focus(selected)
        else:
            self.list.unselect_all()
        if restore:
            self.list_restore.restore(self.page.offset)
            if index is not None:
                self.detail_restore.restore(self.page.detail_offset)
        elif reset:
            self.list_restore.restore(0)
            if index is not None:
                selected.add_tick_callback(self._reveal_row)

    def _inspect(self, widget, row):
        if row is None or not self.shown:
            return
        index = row.get_index()
        entry = self.shown[index]
        same_event = self.page.selected == entry.key
        self.page.selected = entry.key
        self.inspector.set_visible(True)
        self.prompt.set_visible(False)
        self.summary.set_text(self.summary_text)
        if self.display.show(entry.record) and not same_event:
            self.detail_restore.restore(0)
        time = entry.record["time"]
        self.clock.set_visible(bool(time))
        self.clock.set_text(time)
        self.position.set_text(f"{index + 1} / {len(self.shown)}")
        self.prev.set_sensitive(index > 0)
        self.next.set_sensitive(index + 1 < len(self.shown))
