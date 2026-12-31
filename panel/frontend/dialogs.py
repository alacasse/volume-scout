"""Window actions and native dialogs, with GTK 4.10 / Adwaita 1.4 fallbacks."""

from xml.etree import ElementTree as ET

from . import APP_ID
from .common import Adw, Gio, GLib, Gtk, accessible_label, label
from .demo import shortcuts_for


def _shortcuts(app):
    tr = app.tr
    yield tr("Navigation"), [
        ("<Control>1", tr("Home")), ("<Control>2", tr("History")),
        ("<Control>3", tr("Saved settings")), ("<Alt>Left", tr("Back to Home")),
        ("<Control>f", tr("Find in History")), ("Escape", tr("Return to the event list")),
        ("F10", tr("Main Menu")), ("<Control>comma", tr("Preferences")),
        ("<Control>question", tr("Keyboard Shortcuts")),
    ]
    if app.demo:
        yield tr("Demo"), [
            ("<Control>s", tr("Add Studio")),
            *(("<Control>" + key.lower(), text) for key, _, text in shortcuts_for(tr)),
        ]


def _legacy_shortcuts(app):
    # The public add_section/add_group methods only arrived in GTK 4.14.
    def child(parent, name, **props):
        node = ET.SubElement(ET.SubElement(parent, "child"), "object", {"class": name})
        for prop, value in props.items():
            ET.SubElement(node, "property", name=prop).text = value
        return node

    root = ET.Element("interface")
    window = ET.SubElement(root, "object", {"class": "GtkShortcutsWindow", "id": "keys"})
    section = child(window, "GtkShortcutsSection")
    for name, rows in _shortcuts(app):
        group = child(section, "GtkShortcutsGroup", title=name)
        for accel, title in rows:
            child(group, "GtkShortcutsShortcut", title=title, accelerator=accel)
    return Gtk.Builder.new_from_string(ET.tostring(root, encoding="unicode"), -1).get_object("keys")


class Dialogs:
    def __init__(self, app):
        self.app = app
        self.active = None
        self.restart_dialog = None
        self.rows = {}
        menu = Gio.Menu()
        tr = app.tr
        for action, title in (
            ("preferences", tr("Preferences")),
            ("shortcuts", tr("Keyboard Shortcuts")),
            ("about", tr("About Volume Scout")),
        ):
            command = Gio.SimpleAction.new(action, None)
            command.connect("activate", lambda cmd, _: self.open(cmd.get_name()))
            app.window.add_action(command)
            menu.append(title, "win." + action)
        application = app.window.get_application()
        if application:
            application.set_accels_for_action("win.preferences", ["<Control>comma"])
            application.set_accels_for_action("win.shortcuts", ["<Control>question"])
        self.button = Gtk.MenuButton(
            icon_name="open-menu-symbolic", menu_model=menu, primary=True,
            tooltip_text=tr("Main Menu"), has_frame=False,
        )
        accessible_label(self.button, tr("Main Menu"))
        self.button.add_css_class("vs-header-action")
        app.header.pack_end(self.button)

    def open(self, name):
        if self.active or self.restart_dialog:
            return
        self.button.popdown()
        # Dialogs are embedded in the active window since libadwaita 1.5,
        # shortcuts since 1.8. Older releases use transient modal windows.
        dialog = getattr(self, "_" + name)()
        self.active = dialog
        if isinstance(dialog, Gtk.Window):
            dialog.set_transient_for(self.app.window)
            dialog.set_destroy_with_parent(True)
            dialog.set_modal(True)
            dialog.connect("unmap", self._closed)
            dialog.present()
        else:
            window = self.app.window
            surface = window.get_surface()

            def fit(*_):
                # A solid client-side border occupies five pixels per side.
                # Reserve the full 360px for the native Adwaita sheet.
                if surface.get_width() < 370:
                    window.add_css_class("vs-narrow-dialog")
                else:
                    window.remove_css_class("vs-narrow-dialog")

            def closed(*_):
                surface.disconnect(handler)
                window.remove_css_class("vs-narrow-dialog")
                self._closed()

            fit()
            handler = surface.connect("notify::width", fit)
            dialog.connect("unmap", closed)
            dialog.present(window)

    def _closed(self, *_):
        self.active = None
        self.rows.clear()

    def set_restarting(self, busy):
        self.app.window.set_sensitive(not busy)
        if isinstance(self.active, Gtk.Window):
            self.active.set_sensitive(not busy)
        if not busy and self.rows:
            self.rows["language"][0].grab_focus()

    def offer_restart(self, restart):
        if self.restart_dialog or self.app.demo:
            return
        tr = self.app.tr
        cls = getattr(Adw, "AlertDialog", Adw.MessageDialog)
        dialog = cls(heading=tr("Restart Volume Scout?"))
        dialog.add_css_class("vs-restart")
        dialog.add_response("later", tr("Later"))
        dialog.add_response("restart", tr("Restart Now"))
        dialog.set_default_response("later")
        dialog.set_close_response("later")
        self.restart_dialog = dialog
        self.update_restart()

        def respond(_, response):
            if self.restart_dialog is not dialog:
                return
            self.restart_dialog = None
            if response == "restart":
                restart(self.warned)

        dialog.connect("response", respond)
        if isinstance(dialog, Gtk.Window):
            parent = self.active if isinstance(self.active, Gtk.Window) else self.app.window
            dialog.set_transient_for(parent)
            dialog.set_destroy_with_parent(True)
            dialog.set_modal(True)
            dialog.present()
        else:
            dialog.present(self.app.window)

    def update_restart(self):
        if not self.restart_dialog:
            return
        tr = self.app.tr
        body = tr("Language changes take effect the next time you open Volume Scout.")
        recent = bool(self.app.frame and self.app.frame["recent"])
        if recent:
            body += "\n\n" + tr(
                "Restarting will clear this session’s journal events. Imported history will be preserved."
            )
        dialog = self.restart_dialog
        if body == dialog.get_body():
            return
        dialog.set_body(body)
        self.warned = False
        if recent:
            # A click already queued before the warning is painted must
            # still trigger confirmation when the backend sees events.
            def painted():
                if (self.restart_dialog is dialog and dialog.get_mapped()
                        and dialog.get_body() == body):
                    self.warned = True

            def tick(*_):
                GLib.idle_add(painted)
                return GLib.SOURCE_REMOVE

            dialog.add_tick_callback(tick)

    def _about(self):
        options = self.app.settings
        cls = getattr(Adw, "AboutDialog", Adw.AboutWindow)
        dialog = cls(application_name="Volume Scout", application_icon=APP_ID,
                     version=options["version"])
        if options["license"] == "MIT":
            dialog.set_license_type(Gtk.License.MIT_X11)
        else:
            dialog.set_license(options["license"])
        return dialog

    def _shortcuts(self):
        if not hasattr(Adw, "ShortcutsDialog"):
            return _legacy_shortcuts(self.app)
        dialog = Adw.ShortcutsDialog()
        for name, rows in _shortcuts(self.app):
            section = Adw.ShortcutsSection.new(name)
            for accel, title in rows:
                section.add(Adw.ShortcutsItem.new(title, accel))
            dialog.add(section)
        return dialog

    def _preferences(self):
        prefs = self.app.preferences
        tr = self.app.tr
        cls = getattr(Adw, "PreferencesDialog", Adw.PreferencesWindow)
        dialog = cls(title=tr("Preferences"), search_enabled=False)
        page = Adw.PreferencesPage()
        dialog.add(page)
        group = Adw.PreferencesGroup(title=tr("Interface"))
        page.add(group)
        system = tr("Follow System")
        languages = {"system": system, **prefs.languages}
        code = prefs.current.language
        if code not in languages:
            languages[code] = tr("Unavailable ({code})", code=code)
        for field, title, choices in (
            ("appearance", tr("Appearance"), {"system": system, "light": tr("Light"), "dark": tr("Dark")}),
            ("language", tr("Language"), languages),
        ):
            row = Adw.ComboRow(title=title, sensitive=prefs.editable, use_subtitle=True, use_markup=False)
            row.set_model(Gtk.StringList.new(list(choices.values())))
            if field == "language":
                note = (
                    tr("In the demo, this choice is temporary. The current language stays the same.")
                    if self.app.demo else
                    tr("Language changes take effect the next time you open Volume Scout.")
                )
                row.update_property([Gtk.AccessibleProperty.DESCRIPTION], [note])
            group.add(row)
            self.rows[field] = row, list(choices)
        explanation = label(note)
        explanation.add_css_class("dim-label")
        explanation.add_css_class("caption")
        explanation.set_margin_top(6)
        group.add(explanation)
        self.notice = label()
        self.notice.set_selectable(True)
        self.notice.add_css_class("error")
        group.add(self.notice)
        self.sync()
        for row, _ in self.rows.values():
            row.connect("notify::selected", self._selected)
        return dialog

    def sync(self):
        if not self.rows:
            return
        self.syncing = True
        prefs = self.app.preferences
        for field, (row, ids) in self.rows.items():
            row.set_sensitive(prefs.editable)
            choice = getattr(prefs.current, field)
            # Preferences may have reopened while a write was pending.
            # Keep an unavailable saved language selectable on rollback.
            if field == "language" and choice not in ids:
                ids.append(choice)
                row.get_model().append(self.app.tr("Unavailable ({code})", code=choice))
            row.set_selected(ids.index(choice))
        error = self.app.failed or prefs.error
        self.notice.set_text(error or "")
        self.notice.set_visible(bool(error))
        self.syncing = False

    def _selected(self, *_):
        if self.rows and not self.syncing:
            self.app.preferences.choose(**{
                field: ids[row.get_selected()] for field, (row, ids) in self.rows.items()
            })
            self.sync()
