"""Shared widgets for playback cards and their comparison tables."""

from .focus import selection_range
from .home_selection import selection_offsets
from .common import GLib, GObject, Gtk, Pango, accessible_label, label, selection_bounds


def wrapping(text=""):
    attrs = Pango.AttrList()
    attrs.insert(Pango.attr_insert_hyphens_new(False))
    widget = label(text)
    widget.set_attributes(attrs)
    widget.set_max_width_chars(48)
    return widget


def show(widget, text):
    """Keep a selected identifier when an update moves it within a report."""
    text = text.replace("\0", "�")
    old = widget.get_text()
    if old != text:
        bounds = selection_range(widget)
        moved = selection_offsets(old, text, *bounds) if bounds else None
        widget.set_text(text)
        if moved:
            # Wait for the old PRIMARY ownership notification on X11.
            def restore():
                if widget.has_focus() and widget.get_text() == text and not selection_bounds(widget):
                    widget.select_region(*moved)

            GLib.idle_add(restore)
    widget.set_visible(bool(text))


def move_to(widget, parent):
    previous = widget.get_parent()
    if previous is not None:
        previous.remove(widget)
    parent.append(widget)


def journal(app, owner, opening, compact):
    title = app.tr("Journal for playback #{opening}", opening=opening)
    button = Gtk.Button(tooltip_text=title, css_classes=["flat"])
    if compact:
        button.set_icon_name("document-open-recent-symbolic")
        button.set_name("compare-journal")
    else:
        button.set_label(title)
        button.get_child().set_wrap(True)
        button.get_child().set_justify(Gtk.Justification.CENTER)
        button.set_name("stream-journal")
    accessible_label(button, title)
    app_id, name = owner["id"], owner["label"]
    button.connect("clicked", lambda _: app.navigate(
        "history", app_id=app_id, name=name, opening=opening
    ))
    return button


def lookup(app, owner, opening):
    caption = wrapping(app.tr("Find saved settings"))
    caption.set_xalign(0.5)
    button = Gtk.Button(child=caption)
    button.set_name("stream-settings" if opening is not None else "source-settings")
    app_id = owner["id"] if owner is not None else None
    button.connect("clicked", lambda _: app.navigate(
        "profiles", app_id=app_id, opening=opening
    ))
    return button


def accessible_int_state(button, state, value):
    # GTK reads both EXPANDED (which can also be undefined) and PRESSED
    # (a tristate) with g_value_get_int, even for true and false.
    button.update_state([state], [GObject.Value(int, int(value))])


def disclosure(title, content, icon=None):
    face = Gtk.Box(spacing=5, halign=Gtk.Align.CENTER)
    if icon:
        face.append(Gtk.Image(icon_name=icon))
    face.append(Gtk.Label(label=title, css_classes=["heading"]))
    arrow = Gtk.Image()
    face.append(arrow)
    button = Gtk.ToggleButton(child=face)
    accessible_label(button, title)

    def toggle(control):
        expanded = control.get_active()
        content.set_visible(expanded)
        arrow.set_from_icon_name("pan-up-symbolic" if expanded else "pan-down-symbolic")
        accessible_int_state(control, Gtk.AccessibleState.EXPANDED, expanded)

    button.connect("toggled", toggle)
    toggle(button)
    return button


def section(title, icon):
    root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6, css_classes=["vs-section"])
    heading = Gtk.Box(spacing=6)
    heading.append(Gtk.Image(icon_name=icon, css_classes=["vs-accent"]))
    caption = wrapping(title)
    caption.add_css_class("heading")
    heading.append(caption)
    root.append(heading)
    return root, caption


def share_column(group, widget, line=None):
    """Filtered cards and cells moved to a second line must not set minima."""
    # A wide playback owns its cells. Their handlers must not retain that
    # parent (and the entire Details drawer) when the playback closes.
    line_ref = line.weak_ref() if line is not None else None
    joined = False

    def mapped(cell):
        nonlocal joined
        if line_ref is None or cell.get_parent() == line_ref():
            group.add_widget(cell)
            joined = True

    def unmapped(cell):
        nonlocal joined
        if joined:
            group.remove_widget(cell)
            joined = False

    widget.connect("map", mapped)
    widget.connect("unmap", unmapped)


class Columns:
    """Share natural widths so the unity marks line up across cards."""

    def __init__(self):
        self.id = Gtk.SizeGroup()
        self.gain = Gtk.SizeGroup()
        self.ceiling = Gtk.SizeGroup()
        self.mute = Gtk.SizeGroup()
        self.scale = Gtk.SizeGroup()
        self.state = Gtk.SizeGroup()
        self.destination = Gtk.SizeGroup()
        self.details = Gtk.SizeGroup()

    def legend(self, app):
        line = Gtk.Box(spacing=4, margin_bottom=3, css_classes=["vs-legend", "vs-muted", "heading"])

        def add(group, widget):
            share_column(group, widget)
            line.append(widget)

        add(self.id, Gtk.Label(label=app.tr("Playback")))
        # The midpoint of the last two thirds sits at the meter's 1× mark.
        scale = Gtk.Grid(column_homogeneous=True, hexpand=True)
        scale.attach(Gtk.Label(), 0, 0, 1, 1)
        scale.attach(Gtk.Label(label="1×", css_classes=["vs-accent"]), 1, 0, 2, 1)
        add(self.scale, scale)
        add(self.gain, Gtk.Label(label=app.tr("Gain")))
        add(self.ceiling, Gtk.Label(label=app.tr("Ceiling")))
        add(self.mute, Gtk.Label(width_request=16, margin_start=8))
        add(self.state, Gtk.Label(label=app.tr("Mute"), xalign=0))
        add(self.destination, Gtk.Label(label=app.tr("Destination"), xalign=0, hexpand=True))
        add(self.details, Gtk.Label(xalign=0))
        return line
