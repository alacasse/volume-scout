"""Shared GTK widgets, style and layout helpers."""

import pkgutil

import cairo
import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
gi.require_version("Adw", "1")
gi.require_foreign("cairo")
from gi.repository import Adw, Gdk, Gio, GLib, GObject, Gtk, Pango

from .focus import preserve_focus, restore_focus, reveal_focus, selection_bounds

__all__ = [
    "Adw", "Gdk", "Gio", "GLib", "GObject", "Gtk", "Pango", "cairo",
    "MAX_GAIN", "Notice", "accessible_label", "breakpoint", "condition",
    "draw_color", "draw_gain", "follow_layout",
    "inset", "label", "mute_icon_name", "natural", "panel_style", "preserve_focus", "restore_focus",
    "reveal_focus", "scale_description", "scale_help", "scroll", "segmented_gauge",
    "selection_bounds", "set_demo_style", "setter", "text_width",
]


def accessible_label(widget, text):
    widget.update_property([Gtk.AccessibleProperty.LABEL], [text])


def label(text=""):
    return Gtk.Label(label=text, xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)


def natural(widget):
    return widget.measure(Gtk.Orientation.HORIZONTAL, -1)[1]


def text_width(widget, text=None):
    """Measure unwrapped text in the widget's font, even for a hidden caption."""
    if text is None:
        text = widget.get_text()
    return widget.create_pango_layout(text).get_pixel_size()[0]


def mute_icon_name(mute: bool | None) -> str:
    if mute is None:
        return "dialog-question-symbolic"
    return "audio-volume-muted-symbolic" if mute else "audio-volume-high-symbolic"


def inset(box):
    box.set_margin_start(16)
    box.set_margin_end(16)
    box.set_margin_top(12)
    box.set_margin_bottom(16)


def scroll(box):
    inset(box)
    return Gtk.ScrolledWindow(
        hscrollbar_policy=Gtk.PolicyType.NEVER, vexpand=True, child=box
    )


MAX_GAIN = 1.5


def draw_color(cr, color, alpha=None):
    cr.set_source_rgba(color.red, color.green, color.blue, color.alpha if alpha is None else alpha)


def draw_gain(cr, width, height, gain, accent, extra, ink, track=None, *, maximum=MAX_GAIN):
    """Use the fixed scale unless comparing gains with a shared larger maximum."""
    segmented = track is not None
    y = height // 2
    unity = int(width / maximum + 0.5)
    thickness = 8 if segmented else 7
    top = y - thickness / 2

    def bar(end):
        if segmented:
            cr.rectangle(0, top, end, thickness)
            cr.fill()
        else:
            radius = min(end, thickness) / 2
            cr.set_line_width(2 * radius)
            cr.set_line_cap(cairo.LineCap.ROUND)
            cr.move_to(radius, y)
            cr.line_to(end - radius, y)
            cr.stroke()

    if segmented:
        # Clip continuous fills to divisions, keeping thirds exact at any width.
        count = min(10, max(1, width // 9)) * 3
        cr.save()
        start = 0
        for index in range(1, count + 1):
            end = int(index * width / count + 0.5)
            cr.rectangle(start, top, end - start - 1, thickness)
            start = end
        cr.clip()
        draw_color(cr, track)
    else:
        draw_color(cr, ink, 0.16)
    bar(width)
    if gain is not None and gain > 0:
        end = width * min(gain / maximum, 1)
        draw_color(cr, accent)
        bar(end)
        if end > unity:
            cr.save()
            cr.rectangle(unity, top, end - unity, thickness)
            cr.clip()
            draw_color(cr, extra)
            bar(end)
            cr.restore()
    if segmented:
        cr.restore()

    if gain is None:
        cr.save()
        cr.rectangle(0, y - 3, width, 6)
        cr.clip()
        draw_color(cr, ink, 0.45)
        cr.set_line_width(1.5)
        for x in range(0, width, 8):
            cr.move_to(x - 3, y + 3)
            cr.line_to(x + 3, y - 3)
        cr.stroke()
        cr.restore()
    elif gain == 0:
        draw_color(cr, accent)
        cr.rectangle(0, y - 4.5, 3, 9)
        cr.fill()
    elif gain > maximum:
        draw_color(cr, extra)
        cr.move_to(width - 5, y - 7)
        cr.line_to(width, y)
        cr.line_to(width - 5, y + 7)
        cr.fill()

    draw_color(cr, ink)
    half = 10 if segmented else 7
    cr.rectangle(unity - 1, y - half, 2, 2 * half)
    cr.fill()


def scale_description(app):
    return app.tr("Gain gauges run from 0 to 1.5× with a mark at 1×. The mixing ceiling is separate.")


def scale_help(app):
    scale = label(scale_description(app))
    scale.set_max_width_chars(32)
    title = app.tr("Reading gain gauges")
    button = Gtk.MenuButton(
        icon_name="help-about-symbolic", has_frame=False, tooltip_text=title,
        popover=Gtk.Popover(child=scale), valign=Gtk.Align.CENTER,
    )
    accessible_label(button, title)
    return button


class Notice:
    def __init__(self):
        self.row = Gtk.Box(spacing=8, css_classes=["vs-notice"])
        self.icon = Gtk.Image(valign=Gtk.Align.START)
        self.text = label()
        self.text.set_hexpand(True)
        # Let GTK choose initial focus without selecting the entire message.
        self.text.connect("map", self._mapped)
        self.row.append(self.icon)
        self.row.append(self.text)

    @staticmethod
    def _mapped(text):
        if not text.get_selectable():
            GLib.idle_add(text.set_selectable, True)

    def update(self, message, blocking):
        message = message.replace("\0", "�")
        self.row.set_visible(bool(message))
        changed = self.text.get_text() != message
        if changed:
            self.text.set_text(message)
        style = "vs-failure" if blocking else "vs-amber"
        if not self.row.has_css_class(style):
            self.row.set_css_classes(["vs-notice", style])
            self.icon.set_from_icon_name(
                "dialog-error-symbolic" if blocking else "dialog-warning-symbolic"
            )
        return changed


def condition(width):
    return Adw.BreakpointCondition.new_length(
        Adw.BreakpointConditionLengthType.MAX_WIDTH, width, Adw.LengthUnit.SP
    )


def breakpoint(width):
    return Adw.Breakpoint.new(condition(width))


def setter(bp, obj, property_name, value):
    spec = obj.find_property(property_name)
    bp.add_setter(obj, property_name, GObject.Value(spec.value_type, value))


def follow_layout(widget, callback):
    """Report the initial breakpoint and subsequent compactness changes."""
    compact = widget.has_css_class("vs-compact")

    def apply(*_):
        nonlocal compact
        current = widget.has_css_class("vs-compact")
        if current != compact:
            compact = current
            callback(compact)

    callback(compact)
    widget.connect("notify::css-classes", apply)


def _redraw(widget):
    if isinstance(widget, Gtk.DrawingArea):
        widget.queue_draw()
    child = widget.get_first_child()
    while child:
        _redraw(child)
        child = child.get_next_sibling()


def segmented_gauge(root):
    return root.has_css_class("vs-terminal")


def set_demo_style(root, name):
    if name == "terminal":
        root.add_css_class("vs-terminal")
    elif name == "standard":
        root.remove_css_class("vs-terminal")
    else:
        raise ValueError(name)
    _redraw(root)


def _apply_palette(root, style):
    classes = set(root.get_css_classes())
    updated = classes - {"vs-dark", "vs-light", "vs-high-contrast"}
    updated.add("vs-dark" if style.get_dark() else "vs-light")
    if style.get_high_contrast():
        updated.add("vs-high-contrast")
    if classes != updated:
        root.set_css_classes(sorted(updated))
        _redraw(root)


def panel_style(root):
    root.add_css_class("vs-panel")
    display = root.get_display()
    for name in ("common", "home", "history", "profiles"):
        provider = Gtk.CssProvider()
        data = pkgutil.get_data(__name__, name + ".css")
        if hasattr(provider, "load_from_string"):
            provider.load_from_string(data.decode("utf-8"))
        else:  # GTK 4.10
            provider.load_from_data(data)
        Gtk.StyleContext.add_provider_for_display(
            display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )

    manager = Adw.StyleManager.get_for_display(display)
    _apply_palette(root, manager)
    for prop in ("dark", "high-contrast"):
        manager.connect_object("notify::" + prop, lambda widget, _: _apply_palette(widget, manager), root)
