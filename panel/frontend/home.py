"""Home page with a shared card list and two independent scroll positions."""

from .common import (
    Adw, Gtk, Notice, breakpoint, label, preserve_focus, scale_description,
    scale_help, setter,
)
from .home_cards import Cards


def _inventory_message(app, status):
    if status == "offline":
        return app.tr(
            "Connection unavailable. Application activity is unknown until the next complete inventory.",
        )
    if status == "missing_socket":
        return app.tr(
            "Cannot locate the PipeWire socket. Application activity is unknown until the next complete inventory.",
        )
    if status == "discovering":
        return app.tr(
            "Checking for playbacks. Application activity is unknown until the inventory is complete.",
        )
    return ""


class Home:
    def __init__(self, app):
        self.app = app
        page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9)
        self.root = Adw.BreakpointBin(
            child=page, vexpand=True, width_request=280, height_request=180,
        )
        inputs = Gtk.Grid(column_spacing=8, row_spacing=6, margin_top=12)
        heading = Gtk.Box(spacing=2)
        heading.append(Gtk.Label(label=app.tr("Applications"), css_classes=["vs-home-title"]))
        heading.append(scale_help(app))
        filters = Gtk.Box(halign=Gtk.Align.END, hexpand=True, css_classes=["vs-segments"])
        self.main = Gtk.ToggleButton(label=app.tr("Favorites & active"))
        self.main.get_child().set_wrap(True)
        self.main.get_child().set_justify(Gtk.Justification.CENTER)
        self.main.add_css_class("flat")
        self.main.set_active(True)
        self.all = Gtk.ToggleButton(
            label=app.tr("All", context="applications"),
            tooltip_text=app.tr("All applications"),
            group=self.main,
        )
        self.all.add_css_class("flat")
        filters.append(self.main)
        filters.append(self.all)
        self.search = Gtk.SearchEntry(
            placeholder_text=app.tr("Application, identity or playback #11"),
            visible=False, hexpand=True,
        )
        self.main.set_name("home-main")
        self.all.set_name("home-all")
        self.search.set_name("home-search")
        inputs.attach(heading, 0, 0, 1, 1)
        inputs.attach(self.search, 1, 0, 1, 1)
        inputs.attach(filters, 2, 0, 1, 1)
        page.append(inputs)
        self.inventory = Notice()
        self.inventory.row.set_accessible_role(Gtk.AccessibleRole.STATUS)
        self.inventory.row.set_visible(False)
        page.append(self.inventory.row)
        self.cards = Cards(app)
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_bottom=12)
        self.scale = label(scale_description(app))
        self.scale.add_css_class("vs-muted")
        content.append(self.scale)
        content.append(self.cards.root)
        self.scroll = Gtk.ScrolledWindow(vexpand=True, child=content)
        self._breakpoints(inputs, filters, content)
        preserve_focus(self.root, page)
        self.main_position = self.scroll.get_vadjustment()
        self.all_position = Gtk.Adjustment()
        page.append(self.scroll)

        self.all.connect("toggled", lambda _: app.refresh())
        self.search.connect("changed", self._search_changed)
        self.search.connect("stop-search", lambda entry: entry.set_text(""))

    def _breakpoints(self, inputs, filters, content):
        # Reflow the same entry in its grid to preserve focus and selection.
        layout = inputs.get_layout_manager()
        cell = layout.get_layout_child(self.search)
        controls = layout.get_layout_child(filters)
        rows = inputs, self.inventory.row, content
        for row in rows:
            row.set_margin_start(12)
            row.set_margin_end(12)
        short = self.app.tr("Gain 0–1.5× · Mark at 1× · Separate ceiling")
        for width, stacked in ((680, False), (430, True)):
            narrow = breakpoint(width)
            setter(narrow, controls, "column", int(not stacked))
            setter(narrow, controls, "row", int(stacked))
            if stacked:
                setter(narrow, filters, "halign", Gtk.Align.START)
                setter(narrow, self.scale, "xalign", 0.5)
                setter(narrow, self.scale, "justify", Gtk.Justification.CENTER)
            setter(narrow, cell, "row", 1 + int(stacked))
            setter(narrow, cell, "column", 0)
            setter(narrow, cell, "column-span", 2)
            for row in rows:
                setter(narrow, row, "margin-start", 6)
                setter(narrow, row, "margin-end", 6)
            setter(narrow, self.scale, "label", short)
            self.root.add_breakpoint(narrow)

    def _search_changed(self, entry):
        self.all_position.set_value(0)
        self.app.refresh()

    def navigate(self, request):
        # Home is always global. Returning to it keeps the existing view.
        pass

    def update(self, frame):
        message = _inventory_message(self.app, frame["status"])
        self.inventory.update(message, False)
        self.scale.set_visible(not message)
        show_all = self.all.get_active()
        position = self.all_position if show_all else self.main_position
        if self.scroll.get_vadjustment() != position:
            self.scroll.set_vadjustment(position)
            self.search.set_visible(show_all)
        self.cards.update(frame, show_all, self.search.get_text(), self.all if show_all else self.main)
