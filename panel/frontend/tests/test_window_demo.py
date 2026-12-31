"""Demo menu checks for an isolated graphical session."""

import os
from types import SimpleNamespace
import unittest


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class DemoTests(unittest.TestCase):
    def setUp(self):
        from frontend.common import Adw
        from frontend.demo import install
        from frontend.i18n import Translator

        Adw.init()
        self.window = Adw.Window()
        self.addCleanup(self.window.destroy)
        self.requests = []

        def send(request):
            self.requests.append(request)
            return True

        app = SimpleNamespace(window=self.window, studio_pending=False, tr=Translator("fr"), send=send,
                              dialogs=SimpleNamespace(active=None))
        self.menu = install(app)

    def test_demo_controls(self):
        from frontend.common import Gdk, Gtk

        self.menu.update({"can_add_studio": True})
        self.assertEqual(self.menu.get_label(), "Démo")
        self.assertEqual(self.menu.studio.get_label(), "Ajouter Studio · 22 flux (Ctrl+S)")
        control = Gdk.ModifierType.CONTROL_MASK
        for widget in (self.window, self.menu.get_popover()):
            keys = next(
                c for c in widget.observe_controllers()
                if isinstance(c, Gtk.EventControllerKey)
                and c.get_propagation_phase() == Gtk.PropagationPhase.CAPTURE
            )
            self.assertFalse(keys.emit("key-pressed", Gdk.KEY_e, 0, control | Gdk.ModifierType.SHIFT_MASK))
            self.assertFalse(keys.emit("key-pressed", Gdk.KEY_x, 0, control))
            self.assertFalse(keys.emit("key-pressed", Gdk.KEY_s, 0, Gdk.ModifierType(0)))
            self.assertEqual(self.requests, [])
            for letter in "Egplios":
                self.assertTrue(keys.emit("key-pressed", ord(letter), 0, control))
            self.assertEqual(self.requests, [
                {"v": 1, "op": "demo", "action": name}
                for name in ("zen", "gain", "ceiling", "links", "tracking", "connection", "studio")
            ])
            self.assertFalse(self.menu.studio.get_visible())
            self.requests.clear()
            self.menu.update({"can_add_studio": True})

    def test_studio_availability(self):
        self.assertFalse(self.menu.studio.get_visible())
        for available in (True, False, True):
            self.menu.update({"can_add_studio": available})
            self.assertEqual(self.menu.studio.get_visible(), available)
        self.menu.studio.emit("clicked")
        self.assertEqual(self.requests, [{"v": 1, "op": "demo", "action": "studio"}])
        self.assertFalse(self.menu.studio.get_visible())
