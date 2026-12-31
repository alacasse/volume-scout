"""Comparison controls and layout for the same readings shown under Playbacks."""

from .common import (
    GLib, Gtk, Pango, accessible_label, natural, restore_focus, text_width,
)
from .focus import selection_range
from .home_measurements import allocate, changes, highlights, layout
from .home_reading import Reading, mute_state
from .home_widgets import accessible_int_state, journal, move_to, show, wrapping

H, V = Gtk.Orientation.HORIZONTAL, Gtk.Orientation.VERTICAL
NAMES = ("gain", "ceiling", "mute", "left", "right", "levels", "positions", "destination")
GAP = 9


def titles(tr):
    return (
        tr("Gain"), tr("Ceiling"), tr("Mute"),
        tr("Left"), tr("Right"),
        tr("Received levels"), tr("Positions"), tr("Destinations"),
    )


def selector(title, name, choices):
    line = Gtk.Box(spacing=8)
    line.append(Gtk.Label(label=title))
    dropdown = Gtk.DropDown.new_from_strings(choices)
    dropdown.set_name(name)
    dropdown.set_hexpand(True)
    accessible_label(dropdown, title)
    line.append(dropdown)
    return line, dropdown


def mode(title, icon, name):
    face = Gtk.Box(spacing=6, halign=Gtk.Align.CENTER)
    face.append(Gtk.Image.new_from_icon_name(icon))
    face.append(Gtk.Label(label=title))
    button = Gtk.ToggleButton(child=face, name=name, css_classes=["flat"])
    accessible_label(button, title)
    return button


class Comparison:
    def __init__(self, app, parent, columns, header, contents, differences):
        self.app = app
        self.parent = parent
        self.columns = columns
        self.header = header
        self.contents = contents
        self.differences = differences
        self.legend = columns.legend(app)
        self.wide = False
        self.width = 0
        self.pin = None
        self.syncing = False
        self.expanded = set()
        self.rows = {}
        self.measurements = {}
        self.ids = []
        self.listeners = []
        self.queued = False
        self.pending_levels = False
        self.resize_sources = None

        tr = app.tr
        self.markers = wrapping()
        self.markers.set_name("home-markers")
        self.markers.set_selectable(True)
        self.markers.set_margin_bottom(4)
        parent.append(self.markers)
        self.modes = Gtk.Box(homogeneous=True, margin_bottom=5, css_classes=["vs-segments"])
        self.normal = mode(tr("Playbacks"), "view-list-symbolic", "show-streams")
        self.normal.set_active(True)
        self.compare = mode(tr("Compare"), "view-grid-symbolic", "compare-now")
        self.compare.set_group(self.normal)
        self.modes.append(self.normal)
        self.modes.append(self.compare)
        parent.append(self.modes)
        self.closed = wrapping()
        self.closed.set_name("compare-closed")
        self.closed.set_accessible_role(Gtk.AccessibleRole.STATUS)
        self.closed.add_css_class("vs-amber")
        self.closed.set_visible(False)
        parent.append(self.closed)
        sorts = [tr("Playback"), *titles(tr)]
        self.titles = sorts.copy()
        self.titles[6] = tr("Levels")
        self.titles[8] = tr("Destination")
        self._controls(sorts)
        self._headings(sorts)
        parent.append(self.legend)

        # Only the body of a large wide table scrolls independently.
        self.pinned = Gtk.Box(orientation=V, css_classes=["vs-mint", "vs-reference"])
        parent.append(self.pinned)
        self.list = Gtk.Box(orientation=V)
        self.viewport = Gtk.ScrolledWindow(
            hscrollbar_policy=Gtk.PolicyType.NEVER, vscrollbar_policy=Gtk.PolicyType.NEVER,
            propagate_natural_height=True, child=self.list,
        )
        parent.append(self.viewport)
        self.detail_note = wrapping(tr("Link states and settings do not tell us what is audible."))
        self.detail_note.set_name("detail-note")
        self.detail_note.add_css_class("vs-muted")
        self.detail_note.set_visible(False)
        parent.append(self.detail_note)
        self.top = Gtk.Button(
            label=tr("↑  Comparison options"), css_classes=["flat"],
        )
        parent.append(self.top)
        self.top.connect("clicked", lambda _: self.compare.grab_focus())
        self.compare.connect("toggled", self.render)
        self.reverse.connect("toggled", self._reverse)
        self.sort.connect("notify::selected", self._sort)
        self.group.connect("toggled", self._group)
        self.isolate.connect("toggled", self.render)
        self.reference.connect("notify::selected", self._reference)
        header.connect("map", self._observe)
        header.connect("unmap", self._disconnect)

    def _controls(self, sorts):
        tr = self.app.tr
        self.controls = Gtk.Box(orientation=V, spacing=5, margin_bottom=6)
        line, self.reference = selector(tr("Reference"), "compare-reference", [])
        self.reference.set_hexpand(False)
        line.prepend(Gtk.Image.new_from_icon_name("view-pin-symbolic"))
        self.options = Gtk.Box(orientation=V, spacing=10)
        self.options.append(line)
        self.controls.append(self.options)
        self.sort_line, self.sort = selector(tr("Sort by"), "compare-sort", sorts)
        tip = tr("Reverse sort order")
        self.reverse = Gtk.ToggleButton(label="↑", name="compare-reverse", tooltip_text=tip)
        accessible_label(self.reverse, tip)
        self.sort_line.append(self.reverse)
        self.controls.append(self.sort_line)
        self.group = Gtk.CheckButton(
            label=tr("Group identical playbacks"),
            name="compare-group",
        )
        self.isolate = Gtk.CheckButton(
            label=tr("Isolate differences"), name="compare-isolate",
        )
        for option in (self.group, self.isolate):
            child = option.get_last_child()
            if isinstance(child, Gtk.Label):
                child.set_wrap(True)
            self.options.append(option)
        self.summary = wrapping()
        self.summary.set_css_classes(["vs-accent", "heading"])
        self.summary.set_name("compare-summary")
        self.controls.append(self.summary)
        self.note = wrapping()
        self.note.set_css_classes(["caption", "vs-muted"])
        self.note.set_text(tr(
            "One snapshot, readings may arrive at different times. Incomplete settings stay visible.",
        ))
        self.controls.append(self.note)
        self.parent.append(self.controls)

    def _headings(self, sorts):
        self.headings = Gtk.Box(
            spacing=GAP, name="compare-headings", css_classes=["vs-wash", "vs-muted"],
        )
        self.sort_labels = []
        self.id_width = Gtk.SizeGroup.new(Gtk.SizeGroupMode.HORIZONTAL)
        self.action_width = Gtk.SizeGroup.new(Gtk.SizeGroupMode.HORIZONTAL)
        for i, title in enumerate(sorts):
            name = "id" if i == 0 else NAMES[i - 1]
            label = Gtk.Label(label=self.titles[i], xalign=0)
            button = Gtk.Button(
                name=f"sort-{name}", child=label, css_classes=["flat", "caption-heading"],
                hexpand=i == len(NAMES), tooltip_text=title,
            )
            accessible_label(button, title)
            if i == 0:
                self.id_width.add_widget(button)
            button.connect("clicked", self._sort_heading, i)
            self.sort_labels.append(label)
            self.headings.append(button)
        self.spacer = Gtk.Box()
        self.action_width.add_widget(self.spacer)
        self.headings.append(self.spacer)
        self.parent.append(self.headings)

    def _sort_heading(self, button, index):
        if self.sort.get_selected() == index:
            self.reverse.set_active(not self.reverse.get_active())
        else:
            self.sort.set_selected(index)

    def _reverse(self, button):
        button.set_label("↓" if button.get_active() else "↑")
        self.render()

    def _sort(self, dropdown, prop):
        if self.reverse.get_active():
            self.reverse.set_active(False)
        else:
            self.render()

    def _group(self, button):
        self.expanded.clear()
        self.render()

    def _reference(self, dropdown, prop):
        if not self.syncing:
            index = dropdown.get_selected()
            self.select(self.ids[index - 1] if 0 < index <= len(self.ids) else None)

    def _observe(self, header):
        # A wide row's own minimum can exceed the available area while shrinking.
        scroll = header.get_ancestor(Gtk.ScrolledWindow)
        if not scroll:
            return
        self.page = scroll.get_hadjustment()
        primary = self.header.get_primary_clipboard()
        self.listeners.append((primary, primary.connect("changed", self._selection_changed)))
        for obj, prop in (
            (self.page, "page-size"), (self.viewport.get_hadjustment(), "page-size"),
            (self.app.root, "css-classes"), (self.viewport, "overlay-scrolling"),
            (header.get_settings(), "gtk-overlay-scrolling"),
            (header.get_settings(), "gtk-font-name"), (header.get_settings(), "gtk-xft-dpi"),
        ):
            self.listeners.append((obj, obj.connect(f"notify::{prop}", self._queue_resize)))
        self._queue_resize()

    def _selection_changed(self, clipboard):
        if self.pending_levels:
            self._queue_resize()

    def _disconnect(self, header):
        for obj, handler in self.listeners:
            obj.disconnect(handler)
        self.listeners.clear()

    def _queue_resize(self, *_):
        if not self.queued:
            self.queued = True
            GLib.idle_add(self._resize)

    def _resize(self):
        self.queued = False
        if not self.header.get_mapped():
            return
        page = self.page.get_page_size()
        if self.resize_sources:
            self.resize_sources(page)
        overflow = int(max(0, self.page.get_upper() - page))
        width = self.parent.get_width() - overflow
        stacked = page < 4 * text_width(self.header, "0123456789")
        self.header.set_orientation(V if stacked else H)
        if width <= 0 or not self.parent.get_mapped():
            return
        self.width = width
        identifier = self.legend.get_first_child()
        identifier.set_text("#" if stacked else self.titles[0])
        accessible_label(identifier, self.titles[0])
        wide = self._layout_widths()
        if wide == self.wide:
            return
        self.wide = wide
        root = self.parent.get_root()
        focus = root.get_focus()
        if focus and not (focus.is_ancestor(self.parent) or focus.is_ancestor(self.modes)):
            focus = None
        selection = selection_range(focus)
        if focus:
            # Avoid GTK falling back to a scroller when a focused child is detached.
            root.set_focus(None)
        if wide:
            move_to(self.modes, self.header)
            self.header.reorder_child_after(self.modes, self.contents)
        else:
            move_to(self.modes, self.parent)
            self.parent.reorder_child_after(self.modes, self.differences.get_parent())
        self.modes.set_margin_bottom(0 if wide else 5)
        self.modes.set_valign(Gtk.Align.CENTER)
        self.modes.set_margin_end(10 if wide else 0)
        self.options.set_orientation(H if wide else V)
        self.render()
        if focus:
            if not focus.get_mapped():
                if not wide and focus.is_ancestor(self.headings):
                    focus = self.sort
                elif wide and focus.is_ancestor(self.sort_line):
                    focus = self.sort_labels[self.sort.get_selected()].get_parent()
                elif focus == self.top:
                    focus = self.compare
                else:
                    return
            if isinstance(focus, Gtk.Label) and not selection:
                selection = (0, 0)
            restore_focus(focus, selection)

    def _layout_widths(self):
        if not self.rows:
            return False
        sample = self.rows[self.ids[0]]
        comparing = self.compare.get_active()
        tr = self.app.tr
        # A folded group can be first and lack visible actions.
        pin = next((
            natural(r.matrix.journal) for r in self.rows.values()
            if r.matrix.journal and r.matrix.journal.get_visible()
        ), 0)
        status = max(text_width(sample.matrix.status, text) for text in (
            tr("Reference"), tr("Identical"),
            tr("Different"), tr("Check"),
        ))
        first = self.sort_labels[0].get_parent()
        first.props.width_request = pin + sample.matrix.header.get_spacing() + status
        self.spacer.props.width_request = 2 * pin + 5
        scrollbar = 0
        if comparing and self.wide:
            scrollbar = max(0, self.viewport.get_width() - int(self.viewport.get_hadjustment().get_page_size()))
        self.pending_levels = False
        for row in self.rows.values():
            self.pending_levels |= row.fit_channels(self.width - scrollbar)
        self.headings.set_margin_end(scrollbar)
        self.pinned.set_margin_end(scrollbar)
        space = (self.width - scrollbar - first.measure(H, -1)[0]
                 - self.spacer.measure(H, -1)[0] - GAP * (len(NAMES) + 1))
        minimum = self._minimum_widths(sample.matrix.values)
        # Reserve scrollbar room even when folded to avoid a layout oscillation.
        reserve = 0
        if (comparing and len(self.rows) > 6
                and (not self.viewport.get_overlay_scrolling()
                     or not self.viewport.get_settings().props.gtk_overlay_scrolling)):
            reserve = self.viewport.get_vscrollbar().measure(H, -1)[0]
        if space - max(0, reserve - scrollbar) < sum(minimum):
            return False
        if comparing:
            self._comparison_widths(minimum, space)
        else:
            self._playback_widths(sample)
        return True

    def _minimum_widths(self, fields):
        tr = self.app.tr
        unknown = tr("Unknown", context="channel side")
        factor = tr("unknown")
        mute = max(
            (tr("Unknown", context="mute"), tr("Off", context="mute")),
            key=lambda text: text_width(fields[2], text),
        )
        short = (
            factor, factor, mute, unknown, unknown,
            tr("Unknown", context="levels"), tr("Unknown", context="positions"), tr("Destination"),
        )
        widths = [
            max(text_width(label, title + " ↑") + 2, text_width(field, value) + 3)
            for label, title, field, value in zip(self.sort_labels[1:], self.titles[1:], fields, short)
        ]
        widths[3] = widths[4] = max(widths[3:5])
        return widths

    def _playback_widths(self, sample):
        state = max(
            text_width(sample.state, mute_state(self.app, value)[1])
            for value in (None, True, False)
        ) + GAP
        fixed = state + self.legend.get_spacing() * 7
        columns = self.columns
        for group in (columns.id, columns.scale, columns.gain, columns.ceiling,
                      columns.mute, columns.details):
            fixed += next((natural(w) for w in group.get_widgets() if w.get_visible()), 0)
        available = max(0, self.width - fixed)
        for row in self.rows.values():
            row.state.props.width_request = state
            text = text_width(row.destination) + GAP
            row.destination.props.width_request = min(text, available)

    def _comparison_widths(self, minimum, space):
        wanted = minimum.copy()
        for row in self.rows.values():
            if not row.tile.get_visible():
                continue
            for i, label in enumerate(row.matrix.values):
                wanted[i] = max(wanted[i], text_width(label))
            count = row.matrix.count
            wanted[-1] = max(wanted[-1], text_width(count))
        wanted[3] = wanted[4] = max(wanted[3:5])
        for i, width in enumerate(allocate(minimum, wanted, space)):
            self.sort_labels[i + 1].get_parent().props.width_request = width
            for row in self.rows.values():
                if row.matrix.wide:
                    row.matrix.cells[i].props.width_request = width

    def select(self, opening):
        self.pin = opening
        self.viewport.get_vadjustment().set_value(0)
        self.closed.set_visible(False)
        if opening is None:
            self.isolate.set_active(False)
        self.render()

    def _toggle_pin(self, button, opening):
        self.select(None if self.pin == opening else opening)
        self.reference.grab_focus()

    def _toggle_pack(self, button, opening):
        focused = button.has_focus()
        members = self.rows[opening].matrix.members
        self.expanded.symmetric_difference_update([members])
        self.render()
        if focused:
            button.grab_focus()

    def update(self, owner, playbacks):
        self.syncing = True
        try:
            self.data = (owner["group"] if owner is not None
                         else self.app.frame["snapshot"]["unattributed_group"])
            # Sparse frames can supply just one half of an opening. Keep
            # references, comparison groups and markers on displayable rows.
            openings = {playback["id"] for playback in playbacks}
            self.measurements = {m["id"]: m for m in self.data["measurements"]
                                 if m["id"] in openings}
            if len(self.measurements) != len(self.data["measurements"]):
                self.data = dict(self.data, measurements=list(self.measurements.values()))
            comparable = owner is not None and len(playbacks) > 1
            self.modes.set_visible(comparable)
            if not comparable:
                self.normal.set_active(True)
            ids = sorted(self.measurements)
            show(self.markers, highlights(self.data["highlights"], ids, self.app.tr))
            if ids != self.ids:
                self._queue_resize()
                self.ids = ids
                tr = self.app.tr
                if self.pin is not None and self.pin not in self.measurements:
                    show(self.closed, tr(
                        "Reference #{opening} · No longer available.", opening=self.pin
                    ))
                    self.pin = None
                    self.isolate.set_active(False)
                choices = [tr("None", context="playback reference"), *(f"#{i}" for i in ids)]
                self.reference.set_model(Gtk.StringList.new(choices))
            for opening in self.rows.keys() - self.measurements.keys():
                tile = self.rows.pop(opening).tile
                tile.get_parent().remove(tile)
            for playback in playbacks:
                opening = playback["id"]
                if opening not in self.measurements:
                    continue
                if opening not in self.rows:
                    button = journal(self.app, owner, opening, True) if owner is not None else None
                    matrix = Row(self.app, opening, button)
                    row = Reading(self.app, opening, self.columns, owner, matrix)
                    self.id_width.add_widget(matrix.first)
                    self.action_width.add_widget(matrix.actions)
                    matrix.pin.connect("clicked", self._toggle_pin, opening)
                    matrix.pack.connect("clicked", self._toggle_pack, opening)
                    row.details.connect("toggled", self._drawer_changed)
                    self.list.append(row.tile)
                    self.rows[opening] = row
                self.rows[opening].update(playback, self.measurements[opening])
        finally:
            self.syncing = False
        self.render()

    def render(self, *_):
        if self.syncing:
            return
        self.syncing = True
        try:
            comparing = self.compare.get_active()
            self._render_controls(comparing)
            pin = self.pin if comparing else None
            if comparing:
                isolate = self.isolate.get_active()
                groups, changed, incomplete, same = layout(
                    self.data, pin, self.sort.get_selected(), self.reverse.get_active(),
                    self.group.get_active(), isolate,
                )
                self._summary(pin, changed, incomplete, same, isolate)
            else:
                groups = [[i] for i in self.ids]
            self._render_rows(groups, comparing, self.measurements.get(pin))
        finally:
            self.syncing = False
        if self.width > 0 and self.parent.get_mapped():
            self._layout_widths()

    def _render_controls(self, comparing):
        wide = self.wide
        self.controls.set_visible(comparing)
        self.headings.set_visible(wide and comparing)
        self.sort_line.set_visible(not wide)
        self.note.set_visible(not wide)
        self.differences.set_visible(not comparing and bool(self.differences.get_text()))
        self.markers.set_visible(not comparing and bool(self.markers.get_text()))
        child = self.legend.get_last_child()
        for _ in range(4):
            child.set_visible(wide)
            child = child.get_prev_sibling()
        if wide and comparing:
            for i, (title, label) in enumerate(zip(self.titles, self.sort_labels)):
                if i == self.sort.get_selected():
                    label.set_text(title + (" ↓" if self.reverse.get_active() else " ↑"))
                    label.add_css_class("vs-accent")
                else:
                    label.set_text(title)
                    label.remove_css_class("vs-accent")
        self.legend.set_visible(not comparing and bool(self.rows))
        self.isolate.set_sensitive(comparing and self.pin is not None)
        self.reference.set_selected(0 if self.pin is None else self.ids.index(self.pin) + 1)

    def _summary(self, pin, changed, incomplete, same, isolate):
        tr = self.app.tr
        if pin is None:
            show(self.summary, tr("Pin a reference to highlight differences."))
            return
        if isolate:
            matches = tr.plural("{n} hidden", "{n} hidden", same)
        else:
            matches = tr.plural("{n} identical", "{n} identical", same)
        show(self.summary, tr(
            "#{pin}  ·  {changed}  ·  {incomplete}  ·  {matches}",
            pin=pin, matches=matches,
            changed=tr.plural("{n} with differences", "{n} with differences", changed),
            incomplete=tr.plural("{n} to check", "{n} to check", incomplete),
        ))

    def _render_rows(self, groups, comparing, reference):
        fixed = self.wide and comparing and len(self.rows) > 6
        self.viewport.props.vscrollbar_policy = Gtk.PolicyType.AUTOMATIC if fixed else Gtk.PolicyType.NEVER
        # Reserve nine standard rows including the reference, shrinking for filtered sets.
        height = 320 if reference else 360
        limit = height if fixed else -1
        if self.viewport.get_max_content_height() != limit:
            self.viewport.set_min_content_height(-1)
            self.viewport.set_max_content_height(limit)
        visible = set()
        previous = None
        for ids in groups:
            key = tuple(sorted(ids))
            expanded = key in self.expanded
            for index, opening in enumerate(ids):
                if index and not expanded:
                    break
                row = self.rows[opening]
                tile = row.tile
                visible.add(opening)
                tile.set_visible(True)
                locked = fixed and opening == self.pin
                parent = self.pinned if locked else self.list
                if tile.get_parent() != parent:
                    move_to(tile, parent)
                if not locked:
                    if tile.get_prev_sibling() != previous:
                        self.list.reorder_child_after(tile, previous)
                    previous = tile
                row.matrix.arrange(self.wide, row.bottom)
                row.arrange(self.wide, comparing)
                group = index == 0 and len(ids) > 1
                row.individual.set_visible(not group or expanded)
                row.details.set_visible(not group or expanded)
                if comparing:
                    row.matrix.update(self.measurements[opening], reference, key if group else (), expanded)
        for opening in self.rows.keys() - visible:
            self.rows[opening].tile.set_visible(False)
        self.viewport.set_min_content_height(height if fixed and len(visible) >= 9 else -1)
        self._note()
        self.top.set_visible(comparing and not fixed and len(visible) > 2)
        self.expanded = {key for key in self.expanded if all(i in self.rows for i in key)}

    def _drawer_changed(self, button):
        self._note()
        self._queue_resize()

    def _note(self):
        self.detail_note.set_visible(any(
            row.tile.get_visible() and row.individual.get_visible() and row.details.get_active()
            for row in self.rows.values()
        ))


class Row:
    """Keep each selectable value alive when moving between the grid and table."""

    def __init__(self, app, opening, journal_button):
        self.tr = app.tr
        self.fields = titles(app.tr)
        self.wide = False
        self.members = ()
        self.journal = journal_button
        self.root = Gtk.Box(orientation=V, spacing=5)
        self.group_label = wrapping()
        self.group_label.add_css_class("heading")
        self.pack = Gtk.Button(name="compare-pack", child=self.group_label)
        self.root.append(self.pack)
        self.line = Gtk.Box(spacing=GAP)
        self.first = Gtk.Box(orientation=V, hexpand=False)
        self.actions = Gtk.Box(spacing=3)
        self.line.append(self.first)
        self.line.append(self.actions)
        self.root.append(self.line)
        self.header = Gtk.Box(spacing=3)
        self.pin = Gtk.Button(name="compare-pin", css_classes=["flat"])
        self.header.append(self.pin)
        self.identity = Gtk.Box(spacing=4, hexpand=True)
        self.identity.append(Gtk.Label(
            label=f"#{opening}", name="compare-id", selectable=True, css_classes=["heading"], xalign=0,
        ))
        self.header.append(self.identity)
        self.status = wrapping()
        self.status.add_css_class("caption-heading")
        self.status.set_hexpand(True)
        self.identity.append(self.status)
        if self.journal:
            self.journal.add_css_class("vs-accent")
            self.journal.set_halign(Gtk.Align.END)
            self.header.append(self.journal)
        self.root.append(self.header)
        self._build_cells()
        self.count = wrapping()
        self.count.add_css_class("caption")
        self.count.set_name("compare-links")
        self.count.set_hexpand(True)
        self.root.append(self.bands)

    def _build_cells(self):
        self.bands = Gtk.FlowBox(
            min_children_per_line=1, max_children_per_line=3, homogeneous=True,
            selection_mode=Gtk.SelectionMode.NONE, activate_on_single_click=False,
        )
        self.slots, self.cells, self.captions, self.values = [], [], [], []
        for i, name in enumerate(NAMES):
            if i % 3 == 0:
                # Only the band with both channel readings needs equal columns.
                grid = Gtk.Grid(column_homogeneous=i == 3, column_spacing=6)
                self.bands.append(Gtk.FlowBoxChild(width_request=238, child=grid, focusable=False))
            slot = Gtk.Box(orientation=V, hexpand=True)
            grid.attach(slot, i % 3, 0, 2 if name == "destination" else 1, 1)
            cell = Gtk.Box(orientation=V, spacing=1)
            caption = wrapping(self.fields[i])
            if name == "positions":
                caption.set_width_chars(10)
            caption.set_css_classes(["caption", "vs-muted"])
            value = wrapping()
            value.set_name(f"compare-{name}")
            if name == "mute":
                value.set_wrap_mode(Pango.WrapMode.WORD)
            value.set_selectable(True)
            value.set_max_width_chars(22)
            value.set_css_classes(["vs-cell", "vs-mark"])
            cell.append(caption)
            cell.append(value)
            slot.append(cell)
            self.slots.append(slot)
            self.cells.append(cell)
            self.captions.append(caption)
            self.values.append(value)

    def arrange(self, wide, bottom):
        self.line.set_visible(wide)
        if self.wide == wide:
            return
        self.wide = wide
        self.bands.set_visible(not wide)
        self.root.set_spacing(0 if wide else 5)
        self.identity.set_orientation(V if wide else H)
        self.identity.set_spacing(0 if wide else 4)
        self.header.set_hexpand(False)
        self.status.set_hexpand(not wide)
        self.identity.set_valign(Gtk.Align.CENTER)
        self.status.set_max_width_chars(1 if wide else 48)
        self.group_label.set_max_width_chars(1 if wide else 48)
        if wide:
            move_to(self.header, self.first)
        else:
            if self.pack.get_parent() == self.first:
                move_to(self.pack, self.root)
                self.root.reorder_child_after(self.pack, None)
            move_to(self.header, self.root)
            self.root.reorder_child_after(self.header, self.pack)
        for i, cell in enumerate(self.cells):
            cell.set_valign(Gtk.Align.CENTER)
            cell.set_hexpand(wide and i == len(NAMES) - 1)
            self.values[i].set_max_width_chars(1 if wide else 22)
            if wide:
                move_to(cell, self.line)
            else:
                cell.props.width_request = -1
                move_to(cell, self.slots[i])
        if wide:
            self.line.reorder_child_after(self.actions, self.cells[-1])
        self.count.set_hexpand(not wide)
        self.count.set_max_width_chars(1 if wide else 24)
        move_to(self.count, self.cells[-1] if wide else bottom)
        if self.journal:
            move_to(self.journal, self.actions if wide else self.header)

    def _group(self, group, expanded):
        self.members = group
        self.pack.set_visible(bool(group))
        collapsed = bool(group) and not expanded
        self.header.set_visible(not collapsed)
        target = self.first if self.wide and collapsed else self.root
        if self.pack.get_parent() != target:
            move_to(self.pack, target)
            target.reorder_child_after(self.pack, None)
        if self.journal:
            self.journal.set_visible(not collapsed)
        if group:
            if len(group) > 2 and group[-1] - group[0] == len(group) - 1:
                ids = f"#{group[0]} – #{group[-1]}"
            else:
                ids = ", ".join(f"#{i}" for i in group)
            arrow = "▴" if expanded else "▾"
            separator = "\n" if self.wide and collapsed else " · "
            count = self.tr.plural("{n} playback", "{n} playbacks", len(group))
            show(self.group_label, f"{arrow} {count}{separator}{ids}")
            accessible_label(self.pack, f"{count} · {ids}")
            accessible_int_state(self.pack, Gtk.AccessibleState.EXPANDED, expanded)

    def _pin(self, opening, pinned):
        tr = self.tr
        tip = (tr("Unpin reference · #{opening}", opening=opening) if pinned
               else tr("Pin reference · #{opening}", opening=opening))
        self.pin.set_tooltip_text(tip)
        accessible_label(self.pin, tip)
        state = Gtk.AccessibleTristate.TRUE if pinned else Gtk.AccessibleTristate.FALSE
        accessible_int_state(self.pin, Gtk.AccessibleState.PRESSED, state)
        if self.wide:
            self.pin.set_icon_name("edit-clear-symbolic" if pinned else "view-pin-symbolic")
        else:
            self.pin.set_label(tr("Unpin") if pinned else tr("Pin"))

    def update(self, measurement, reference, group, expanded):
        tr = self.tr
        pinned = reference is not None and reference["id"] == measurement["id"]
        different = changes(measurement, reference)
        self._group(group, expanded)
        self._pin(measurement["id"], pinned)
        if pinned:
            status, color = tr("Reference"), "vs-accent"
        elif reference is None:
            status, color = "", "vs-muted"
        elif any(different):
            status, color = tr("Different"), "vs-amber"
        elif not measurement["complete"] or not reference["complete"]:
            status, color = tr("Check"), "vs-lilac"
        else:
            status, color = tr("Identical"), "vs-muted"
        self.status.set_css_classes(["caption-heading", "vs-mark", color])
        show(self.status, status)
        for i, value in enumerate(self.values):
            caption = self.captions[i]
            caption.set_text(("≠ " if different[i] else "") + self.fields[i])
            classes = ["vs-cell"]
            if different[i]:
                classes.extend(["vs-mark", "vs-amber"])
            elif not measurement["known"][i]:
                classes.append("vs-muted")
            elif i == 0:
                classes.append("vs-accent")
            value.set_css_classes(classes)
            caption.set_visible(not self.wide)
            text = measurement["cells"][i]
            show(value, text)
            value.set_tooltip_text(text)
            accessible_label(value, f"{caption.get_text()} · {text}")
        count = measurement["link_count"]
        show(self.count, "" if count is None else tr("Direct links · {count}", count=count))
