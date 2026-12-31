"""Live, selectable preview of the backend's report for one application."""

from .common import Gdk, Gtk, accessible_label
from .home_selection import selection_offsets
from .home_widgets import wrapping


def _button(title, name):
    text = wrapping(title)
    text.set_xalign(0.5)
    button = Gtk.Button(child=text, name=name)
    accessible_label(button, title)
    return button


class Report:
    def __init__(self, tr):
        self.tr = tr
        self.text = ""
        self.view = None
        self.button = _button(tr("Copy report…"), "source-report")
        self.button.add_css_class("flat")
        self.button.connect("clicked", self._present)

    def update(self, text):
        text = text.replace("\0", "�")
        old, self.text = self.text, text
        if old == text or self.view is None:
            return
        buffer = self.view.get_buffer()
        anchor = buffer.get_iter_at_mark(buffer.get_selection_bound()).get_offset()
        cursor = buffer.props.cursor_position
        moved = selection_offsets(old, text, anchor, cursor, report=True)
        if moved is None:
            buffer.set_text(text)
            return

        # Keep PRIMARY owned throughout the update. Otherwise a delayed X11
        # notification for the old selection can clear the new one.
        split = buffer.get_start_iter()
        buffer.insert(split, text)
        anchor, cursor = moved
        buffer.select_range(buffer.get_iter_at_offset(cursor), buffer.get_iter_at_offset(anchor))
        buffer.delete(split, buffer.get_end_iter())
        self.view.scroll_mark_onscreen(buffer.get_insert())

    def close(self):
        if self.view is not None:
            self.view.get_root().close()

    def _closed(self, window):
        self.view = None
        if self.button.get_mapped():
            self.button.grab_focus()
        return False

    def _key(self, controller, key, code, modifiers):
        if key == Gdk.KEY_Escape or (key == Gdk.KEY_Left and modifiers & Gdk.ModifierType.ALT_MASK):
            self.close()
            return True
        return False

    def _present(self, button):
        parent = button.get_root()
        if not isinstance(parent, Gtk.Window):
            return
        title = self.tr("Sources report")
        body = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        window = Gtk.Window(
            title=title, transient_for=parent, modal=True, destroy_with_parent=True, child=body,
            default_width=max(280, min(parent.get_width(), 720)),
            default_height=max(200, min(parent.get_height(), 520)),
        )
        self.view = Gtk.TextView(
            name="home-report", editable=False, accepts_tab=False, wrap_mode=Gtk.WrapMode.WORD_CHAR,
            left_margin=14, right_margin=14, top_margin=12, bottom_margin=12,
        )
        accessible_label(self.view, title)
        buffer = self.view.get_buffer()
        buffer.set_enable_undo(False)
        buffer.set_text(self.text)
        buffer.place_cursor(buffer.get_start_iter())
        body.append(Gtk.ScrolledWindow(
            hscrollbar_policy=Gtk.PolicyType.NEVER, vexpand=True, child=self.view,
        ))
        controls = Gtk.Box(spacing=8, margin_start=10, margin_end=10, margin_bottom=10)
        back = _button(self.tr("Back to Sources"), "report-back")
        back.connect("clicked", lambda _: self.close())
        controls.append(back)
        copy = _button(self.tr("Copy full report"), "report-copy")
        copy.add_css_class("suggested-action")
        copy.set_hexpand(True)
        copy.connect("clicked", lambda widget: widget.get_clipboard().set(self.text))
        controls.append(copy)
        body.append(controls)
        keys = Gtk.EventControllerKey()
        keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        keys.connect("key-pressed", self._key)
        window.add_controller(keys)
        window.connect("close-request", self._closed)
        window.present()
        self.view.grab_focus()
