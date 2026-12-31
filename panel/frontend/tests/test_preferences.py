"""Private panel settings and their interactions with window lifetime."""

import os
from itertools import product
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from frontend.preferences import Choices, Preferences, defaults
from frontend.protocol import Session


class PreferencesTests(unittest.TestCase):
    def setUp(self):
        self.start_session()

    def start_session(self):
        self.panel = SimpleNamespace(lang="en", demo=False, saving=False, failed=False,
                                     frame={"saves": 0, "scanning": False}, refresh_pending=False,
                                     window=Mock(), update=Mock(), dialogs=Mock())
        self.writes = []
        self.session = Session(self.panel, SimpleNamespace(send=self.writes.append))
        self.prefs = self.panel.preferences = Preferences(defaults(), False, self.session.send, Mock())

    def receive(self, error=None, **fields):
        request = self.writes.pop(0)
        reply = dict(lang="en", demo=False, ok=error is None, quit=False, error=error,
                     pending=False, update=None)
        if request["op"] == "preferences" and error is None:
            reply["next_lang"] = "en" if request["language"] == "system" else request["language"]
        self.session.receive(request, {**reply, **fields})

    def test_last_change_waits_for_confirmation(self):
        self.prefs.choose("dark", "system")
        self.prefs.choose("light", "system")
        self.prefs.choose("system", "fr")
        self.session.close(self.panel.window)
        self.assertEqual(self.writes, [dict(v=1, op="preferences", appearance="dark", language="system")])
        self.receive()
        self.assertEqual(self.prefs.confirmed, Choices("dark", "system"))
        self.assertEqual(self.writes, [dict(v=1, op="preferences", appearance="system", language="fr")])
        self.receive()
        self.assertEqual(self.writes, [dict(v=1, op="quit")])
        self.assertEqual(self.prefs.confirmed, Choices("system", "fr"))
        self.assertEqual(self.panel.lang, "en")

    def test_failure_rolls_back_and_cancels_close(self):
        self.prefs.choose("light", "fr")
        self.receive()
        self.prefs.choose("dark", "en")
        self.session.close(self.panel.window)
        self.receive("Reload")
        self.assertEqual(self.prefs.current, Choices("light", "fr"))
        self.assertEqual(self.prefs.error, "Reload")
        self.assertEqual(self.writes, [])
        self.assertFalse(self.session.close_after_save)

    def test_prompt_only_after_final_effective_language_change(self):
        offer = self.panel.dialogs.offer_restart
        self.prefs.choose("system", "fr")
        self.prefs.choose("dark", "system")
        self.receive()
        self.receive()
        self.prefs.choose("dark", "en")
        self.receive()
        self.prefs.choose("light", "fr")
        self.receive("Write failed")
        offer.assert_not_called()
        self.prefs.choose("light", "fr")
        self.prefs.choose("dark", "fr")
        self.receive()
        offer.assert_not_called()
        self.receive()
        offer.assert_called_once_with(self.session.restart)
        self.prefs.choose("light", "fr")
        self.receive()
        offer.assert_called_once()
        self.assertEqual(self.prefs.confirmed, Choices("light", "fr"))
        self.assertEqual(self.panel.lang, "en")
        self.prefs.choose("light", "system")
        self.prefs.languages["qaa"] = "Test"
        self.receive(next_lang="qaa")
        self.assertEqual(offer.call_count, 2)

    def test_restart_waits_for_favorite_and_rechecks_unseen_events(self):
        self.panel.saving = True
        self.session.send(dict(v=1, op="favorite", app=9, value=True))
        self.prefs.choose("dark", "fr")
        self.receive(pending=True)
        self.receive(pending=True)
        offer = self.panel.dialogs.offer_restart
        offer.assert_not_called()
        self.session.poll()
        self.receive(update={"saves": 1, "save_error": None})
        offer.assert_called_once()
        self.session.restart(False)
        self.session.restart(False)
        self.session.close(self.panel.window)
        self.assertEqual(self.writes, [dict(v=1, op="restart", warned=False)])
        self.receive(update={"recent": [1]})
        self.panel.update.assert_called_with({"recent": [1]})
        self.assertEqual(offer.call_count, 2)
        self.panel.window.destroy.assert_not_called()
        self.session.restart(True)
        self.assertEqual(self.writes, [dict(v=1, op="restart", warned=True)])
        self.receive(quit=True)
        self.panel.window.destroy.assert_called_once()

    def test_favorite_failure_suppresses_prompt_in_either_order(self):
        for delayed in (True, False):
            with self.subTest(delayed=delayed):
                self.panel.saving = True
                self.session.send(dict(v=1, op="favorite", app=9, value=True))
                self.prefs.choose("dark", "fr")
                failure = {"saves": 1, "save_error": "Favorite failed"}
                self.receive(pending=delayed, update=None if delayed else failure)
                self.receive(pending=delayed)
                if delayed:
                    self.session.poll()
                    self.receive(update=failure)
                self.panel.dialogs.offer_restart.assert_not_called()
                self.assertEqual(self.prefs.confirmed.language, "fr")
                self.assertFalse(self.panel.saving)
                self.prefs.choose("light", "fr")
                self.receive()
                self.panel.dialogs.offer_restart.assert_not_called()
                self.prefs.choose("light", "en")
                self.receive()

    def test_save_outcomes_are_independent_even_when_closing(self):
        for delayed, close, star_failure, prefs_failure in product((False, True), repeat=4):
            with self.subTest(delayed=delayed, close=close, star=star_failure, prefs=prefs_failure):
                self.start_session()
                self.panel.saving = True
                self.session.send(dict(v=1, op="favorite", app=4, value=True))
                self.prefs.choose("dark", "fr")
                if close:
                    self.session.close(self.panel.window)
                self.session.restart(False)
                result = dict(saves=1, save_error="Conflict" if star_failure else None)
                self.receive(pending=delayed, update=None if delayed else result)
                self.panel.dialogs.offer_restart.assert_not_called()
                self.receive("Invalid" if prefs_failure else None)
                if delayed:
                    self.assertTrue(self.panel.saving)
                    self.panel.dialogs.offer_restart.assert_not_called()
                    self.session.poll()
                    self.receive(update=result)
                self.assertFalse(self.panel.saving)
                self.assertIsNone(self.prefs.pending)
                self.assertEqual(self.prefs.confirmed.language, "system" if prefs_failure else "fr")
                self.assertEqual(self.prefs.error, "Invalid" if prefs_failure else None)
                self.panel.update.assert_called_with(result)
                success = not star_failure and not prefs_failure
                self.assertEqual(self.panel.dialogs.offer_restart.called, success and not close)
                self.assertEqual(self.writes, [dict(v=1, op="quit")] if success and close else [])
                if success and close:
                    self.receive(quit=True)
                    self.panel.window.destroy.assert_called_once()
                else:
                    self.panel.window.destroy.assert_not_called()

    def test_restart_frame_finishes_an_accepted_refresh(self):
        refresh = dict(v=1, op="refresh")
        self.prefs.choose("dark", "fr")
        self.receive()
        for failure in (None, "Restart failed"):
            self.session.poll()
            self.assertTrue(self.session.send(refresh))
            self.session.restart(False)
            self.receive(update={"scanning": False})
            self.assertTrue(self.panel.refresh_pending)
            self.receive()
            self.assertTrue(self.panel.refresh_pending)
            self.receive(failure, update={"scanning": False, "recent": [1]})
            self.assertFalse(self.panel.refresh_pending)
            self.assertFalse(self.session.quitting)
            self.assertEqual(self.writes, [])

    def test_failed_restart_keeps_observing(self):
        self.prefs.choose("dark", "fr")
        self.receive()
        self.session.restart(False)
        self.receive("Launch failed")
        self.panel.window.destroy.assert_not_called()
        self.panel.dialogs.set_restarting.assert_called_with(False)
        self.assertEqual(self.prefs.error, "Launch failed")
        self.assertEqual(self.prefs.confirmed, Choices("dark", "fr"))
        self.session.poll()
        self.assertEqual(self.writes, [dict(v=1, op="poll")])

    def test_demo_read_only_and_unavailable_language(self):
        demo = Preferences(defaults(), True, self.session.send, Mock())
        demo.choose("dark", "fr")
        self.assertEqual(demo.confirmed, Choices("dark", "fr"))
        readonly = Preferences(dict(defaults(), editable=False, error="Invalid"), False,
                               self.session.send, Mock())
        readonly.choose("dark", "en")
        self.assertEqual(readonly.current, Choices("system", "system"))
        self.assertEqual(self.writes, [])
        missing = Preferences(dict(defaults(), language="zz", error="Missing"), False,
                              self.session.send, Mock())
        missing.choose("light", "zz")
        self.assertEqual(self.writes[0]["language"], "zz")
        missing.finish(None, "en")
        self.assertEqual(missing.error, "Missing")

    def test_preference_reply_cannot_finish_a_favorite(self):
        self.panel.saving = True
        self.session.send(dict(v=1, op="favorite", app=4, value=False))
        self.prefs.choose("dark", "fr")
        self.session.close(self.panel.window)
        self.receive(pending=True)
        self.receive(pending=True)
        self.assertTrue(self.panel.saving)
        self.assertEqual(self.writes, [])
        self.session.poll()
        self.receive(update={"saves": 1, "save_error": None})
        self.assertEqual(self.writes, [dict(v=1, op="quit")])


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class DialogTests(unittest.TestCase):
    def setUp(self):
        from frontend import window
        window.Adw.init()
        self.ui = window
        self.manager = window.Adw.StyleManager.get_default()
        self.addCleanup(self.manager.set_color_scheme, self.manager.get_color_scheme())
        self.requests = []
        self.panel = window.Panel(None, "en", True, self.requests.append,
                                  dict(defaults(), version="1.2.3", license="MIT"))
        self.addCleanup(self.panel.window.destroy)
        self.panel.window.present()

    def test_desktop_identity_and_bundled_icon(self):
        app = self.ui._application()
        name = "io.github.alacasse.VolumeScout"
        self.assertEqual(app.get_application_id(), name)
        self.assertTrue(app.get_flags() & self.ui.Gio.ApplicationFlags.NON_UNIQUE)
        gtk = self.ui.Gtk
        self.assertEqual(gtk.Window.get_default_icon_name(), name)
        theme = gtk.IconTheme.get_for_display(self.panel.window.get_display())
        icon = theme.lookup_icon(name, None, 128, 1, gtk.TextDirection.NONE, gtk.IconLookupFlags(0))
        expected = Path(self.ui.__file__).parent / "icons/hicolor/scalable/apps" / (name + ".svg")
        self.assertEqual(icon.get_file().get_path(), str(expected))

    def test_native_and_legacy_dialogs(self):
        from frontend import dialogs
        for legacy in (False, True):
            with self.subTest(legacy=legacy):
                types = self.ui.Adw
                if legacy:
                    types = SimpleNamespace(PreferencesWindow=types.PreferencesWindow,
                                            AboutWindow=types.AboutWindow,
                                            ComboRow=types.ComboRow, PreferencesPage=types.PreferencesPage,
                                            PreferencesGroup=types.PreferencesGroup)
                with patch.object(dialogs, "Adw", types):
                    for name in ("preferences", "shortcuts", "about"):
                        self.panel.window.activate_action("win." + name, None)
                        dialog = self.panel.dialogs.active
                        self.assertIsNotNone(dialog)
                        if legacy:
                            self.assertTrue(dialog.get_modal())
                        if name == "about":
                            self.assertEqual(dialog.get_application_icon(), "io.github.alacasse.VolumeScout")
                            self.assertEqual(dialog.get_version(), "1.2.3")
                            self.assertEqual(dialog.get_license_type(), self.ui.Gtk.License.MIT_X11)
                        if name == "preferences":
                            self.assertEqual(set(self.panel.dialogs.rows), {"appearance", "language"})
                        dialog.close()
                        loop = self.ui.GLib.MainLoop()
                        self.ui.GLib.timeout_add(400, loop.quit)
                        loop.run()
                        self.assertIsNone(self.panel.dialogs.active)

    def test_theme_changes_are_live_and_language_waits(self):
        panel = self.panel
        panel.dialogs.open("preferences")
        language, ids = panel.dialogs.rows["language"]
        language.set_selected(ids.index("fr"))
        self.assertEqual(panel.lang, "en")
        self.assertEqual(panel.preferences.current.language, "fr")
        row, ids = panel.dialogs.rows["appearance"]
        for choice, scheme in (("light", "FORCE_LIGHT"), ("dark", "FORCE_DARK"), ("system", "DEFAULT")):
            row.set_selected(ids.index(choice))
            self.assertEqual(self.manager.get_color_scheme(), getattr(self.ui.Adw.ColorScheme, scheme))
            self.assertEqual(panel.preferences.current.language, "fr")
        self.assertEqual(self.requests, [])
        self.assertIsNone(panel.dialogs.restart_dialog)
        panel.dialogs.active.close()

    def test_restart_dialog_tracks_all_events_and_close_is_later(self):
        from frontend import dialogs
        for legacy in (False, True):
            with self.subTest(legacy=legacy):
                panel = self.ui.Panel(None, "fr", False, Mock())
                self.addCleanup(panel.window.destroy)
                panel.window.present()
                types = self.ui.Adw
                panel.dialogs.open("preferences")
                restart = Mock()
                panel.frame = {"snapshot": {"history": [1]}, "recent": []}
                if legacy:
                    types = SimpleNamespace(MessageDialog=types.MessageDialog)
                with patch.object(dialogs, "Adw", types):
                    panel.dialogs.offer_restart(restart)
                    alert = panel.dialogs.restart_dialog
                    self.assertEqual(alert.get_default_response(), "later")
                    self.assertEqual(alert.get_close_response(), "later")
                    self.assertEqual(alert.get_response_label("later"), "Plus tard")
                    self.assertEqual(alert.get_response_label("restart"), "Redémarrer maintenant")
                    self.assertNotIn("Journal", alert.get_body())
                    panel.frame["recent"] = [1]
                    panel.dialogs.update_restart()
                    self.assertIn("Journal", alert.get_body())
                    panel.frame["recent"] = []
                    panel.dialogs.update_restart()
                    self.assertNotIn("Journal", alert.get_body())
                    alert.close()
                    loop = self.ui.GLib.MainLoop()
                    self.ui.GLib.timeout_add(400, loop.quit)
                    loop.run()
                    restart.assert_not_called()
                    self.assertIsNone(panel.dialogs.restart_dialog)
                    self.assertIsNotNone(panel.dialogs.active)
                    panel.dialogs.active.close()

    def test_rollback_restores_unavailable_language_in_reopened_preferences(self):
        requests = []
        panel = self.ui.Panel(None, "en", False, lambda r: requests.append(r) or True,
                              dict(defaults(), language="zz", error="Unavailable"))
        self.addCleanup(panel.window.destroy)
        panel.window.present()
        panel.dialogs.open("preferences")
        row, ids = panel.dialogs.rows["language"]
        row.set_selected(ids.index("fr"))
        panel.dialogs.active.close()
        loop = self.ui.GLib.MainLoop()
        self.ui.GLib.timeout_add(400, loop.quit)
        loop.run()
        panel.dialogs.open("preferences")
        row, ids = panel.dialogs.rows["language"]
        self.assertEqual(ids[row.get_selected()], "fr")
        panel.preferences.finish("Conflict", None)
        self.assertEqual(row.get_selected_item().get_string(), "Unavailable (zz)")
        appearance, ids = panel.dialogs.rows["appearance"]
        appearance.set_selected(ids.index("dark"))
        self.assertEqual(requests[-1], dict(v=1, op="preferences", appearance="dark", language="zz"))
        panel.fail("Session lost")
        self.assertFalse(appearance.is_sensitive())
        self.assertFalse(row.is_sensitive())
        self.assertEqual(panel.dialogs.notice.get_text(), "Session lost")
        panel.dialogs.active.close()

    def test_unpainted_warning_is_not_consent_to_discard_the_journal(self):
        panel = self.ui.Panel(None, "en", False, Mock())
        self.addCleanup(panel.window.destroy)
        panel.window.present()
        panel.frame = {"recent": []}
        restart = Mock()
        panel.dialogs.offer_restart(restart)
        first = panel.dialogs.restart_dialog
        panel.frame["recent"] = [1]
        panel.dialogs.update_restart()
        self.assertIn("journal", first.get_body())
        first.emit("response", "restart")
        restart.assert_called_once_with(False)
        first.close()
        panel.dialogs.offer_restart(restart)
        second = panel.dialogs.restart_dialog
        loop = self.ui.GLib.MainLoop()
        self.ui.GLib.timeout_add(400, loop.quit)
        loop.run()
        panel.dialogs.update_restart()
        second.emit("response", "restart")
        restart.assert_called_with(True)
        second.close()
