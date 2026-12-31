"""Fictional data controls, installed only in demo windows."""

from .common import Gdk, Gtk, set_demo_style


class DemoMenu(Gtk.MenuButton):
    def __init__(self, app):
        tr = app.tr
        grid = Gtk.Grid(
            row_spacing=8, column_spacing=16,
            margin_top=6, margin_bottom=6, margin_start=6, margin_end=6,
        )
        super().__init__(
            label=tr("Demo"),
            has_frame=False,
            tooltip_text=tr("Demo shortcuts"),
            popover=Gtk.Popover(child=grid),
        )
        self.add_css_class("vs-header-action")
        self.app = app
        heading = Gtk.Label(label=tr("Demo · Fictional data"))
        heading.add_css_class("heading")
        grid.attach(heading, 0, 0, 2, 1)

        shortcuts = shortcuts_for(tr)
        self.actions = {Gdk.KEY_s: "studio"}
        for row, (letter, action, description) in enumerate(shortcuts, 1):
            self.actions[ord(letter.lower())] = action
            key = Gtk.Label(label=tr("Ctrl+{key}", key=letter))
            key.add_css_class("monospace")
            grid.attach(key, 0, row, 1, 1)
            grid.attach(Gtk.Label(label=description, xalign=0), 1, row, 1, 1)

        self.studio = Gtk.Button(
            label=tr("Add Studio · 22 playbacks (Ctrl+S)"),
            visible=False,
        )
        caption = self.studio.get_child()
        caption.set_wrap(True)
        caption.set_max_width_chars(24)
        caption.set_justify(Gtk.Justification.CENTER)
        self.studio.add_css_class("suggested-action")
        self.studio.connect("clicked", lambda _: self._run("studio"))
        grid.attach(self.studio, 0, len(shortcuts) + 1, 2, 1)

        self.terminal = Gtk.CheckButton(label="Terminal")
        self.terminal.connect("toggled", self._style_changed)
        grid.attach(self.terminal, 0, len(shortcuts) + 2, 2, 1)

    def _style_changed(self, button):
        set_demo_style(self.app.root, "terminal" if button.get_active() else "standard")

    def update(self, frame):
        self.studio.set_visible(frame["can_add_studio"] and not self.app.studio_pending)

    def _run(self, action):
        if self.app.send({"v": 1, "op": "demo", "action": action}):
            if action == "studio" and self.studio.get_visible():
                self.popdown()
                self.studio.set_visible(False)

    def key_pressed(self, controller, key, code, modifiers):
        if self.app.dialogs.active:
            return False
        if modifiers & Gtk.accelerator_get_default_mod_mask() != Gdk.ModifierType.CONTROL_MASK:
            return False
        action = self.actions.get(Gdk.keyval_to_lower(key))
        if not action:
            return False
        self._run(action)
        return True


def install(app):
    menu = DemoMenu(app)
    # The popover has its own native surface and captures keyboard events.
    for widget in (app.window, menu.get_popover()):
        keys = Gtk.EventControllerKey()
        keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        keys.connect("key-pressed", menu.key_pressed)
        widget.add_controller(keys)
    return menu


def shortcuts_for(tr):
    return (
        ("E", "zen", tr("Advance Zen")),
        ("G", "gain", tr("Gain")),
        ("P", "ceiling", tr("Mixing ceiling")),
        ("L", "links", tr("Links")),
        ("I", "tracking", tr("Link tracking")),
        ("O", "connection", tr("Connection")),
    )
