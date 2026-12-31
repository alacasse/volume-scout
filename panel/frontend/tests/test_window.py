"""Window tests on a disposable display, with small stand-ins for page data."""

import os
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class WindowTests(unittest.TestCase):
    def setUp(self):
        from frontend import window

        window.Adw.init()
        self.ui = window
        self.requests = []
        pages = {
            name: SimpleNamespace(root=window.Gtk.Box(), navigate=Mock(), update=Mock(),
                                  remember_focus=Mock(), restore_focus=Mock())
            for name in ("home", "history", "profiles")
        }
        for name, page in pages.items():
            page.root.append(window.Gtk.Button(label=name))
        with patch.object(window, "_pages", return_value=pages):
            self.panel = window.Panel(None, "fr", True, self.send)
        self.addCleanup(self.panel.window.destroy)
        self.panel.window.present()
        self.frame = dict(
            status_text="Données fictives", status_detail="Aide", warnings="", editable=True,
            profile_diagnostic=None, profile_warning=False, can_add_studio=True,
            saves=0, save_error=None,
        )

    def send(self, request):
        self.requests.append(request)
        return True

    def flush(self):
        context = self.ui.GLib.MainContext.default()
        while context.pending():
            context.iteration(False)

    def settle(self):
        # Let GTK allocate the divider, apply the breakpoint and lay out
        # the header and tabs at their new natural heights.
        loop = self.ui.GLib.MainLoop()
        frames = 0

        def tick(*_):
            nonlocal frames
            frames += 1
            if frames == 4:
                loop.quit()
                return False
            return True

        self.panel.window.add_tick_callback(tick)
        timeout = self.ui.GLib.timeout_add(2000, loop.quit)
        loop.run()
        self.assertEqual(frames, 4)
        self.ui.GLib.source_remove(timeout)

    def test_palette_contrast_and_style_preserve_navigation_and_selection(self):
        from frontend.common import _apply_palette, follow_layout, segmented_gauge, selection_bounds

        panel = self.panel
        panel.update(dict(self.frame, warnings="Read only"))
        panel.navigate("history", app_id=4, name="Example", opening=5)
        panel.window.set_default_size(520, 600)
        self.settle()
        text = panel.notices.errors.text
        text.grab_focus()
        text.select_region(1, 5)
        tabs = list(panel.tabs.values())
        widgets = [panel.header, panel.subtitle, panel.menu, text, *tabs]
        changes = []
        follow_layout(panel.header, changes.append)

        def geometry():
            return [(w.get_width(), w.get_height()) for w in widgets]

        initial = geometry()
        for dark, contrast, terminal in (
            (False, False, False), (True, False, False), (True, False, True),
            (False, False, True), (False, True, True), (True, True, False),
        ):
            with self.subTest(dark=dark, contrast=contrast, terminal=terminal):
                style = Mock()
                style.get_dark.return_value = dark
                style.get_high_contrast.return_value = contrast
                _apply_palette(panel.root, style)
                panel.menu.terminal.set_active(terminal)
                self.settle()
                self.assertEqual(panel.root.has_css_class("vs-dark"), dark)
                self.assertEqual(panel.root.has_css_class("vs-light"), not dark)
                self.assertEqual(panel.root.has_css_class("vs-high-contrast"), contrast)
                self.assertEqual(segmented_gauge(panel.root), terminal)
                self.assertEqual(geometry(), initial)
                self.assertEqual(changes, [True])
                self.assertEqual(panel.page, "history")
                self.assertTrue(panel.back.get_visible())
                self.assertTrue(tabs[1].get_active())
                self.assertIs(panel.window.get_focus(), text)
                self.assertEqual(selection_bounds(text), (1, 5))
        self.assertEqual(self.requests, [])

    def test_long_tab_translation_drives_the_breakpoint_in_both_directions(self):
        panel = self.panel
        panel.window.set_visible(False)
        panel.update(self.frame)
        box = panel.tabs["home"].get_child()
        title = box.get_last_child()
        title.set_text("Example long translated name for the first page of this application")
        nav = panel.tabs["home"].get_parent().get_parent()
        horizontal = self.ui.Gtk.Orientation.HORIZONTAL
        width = nav.measure(horizontal, -1)[1]
        panel.window.set_default_size(width - 40, 600)
        panel.window.present()
        for delta in (-40, 50, -40):
            panel.window.set_default_size(width + delta, 600)
            self.settle()
            self.assertEqual(panel.header.has_css_class("vs-compact"), delta < 0)
            self.assertEqual(box.get_orientation() == horizontal, delta > 0)
            self.assertEqual(title.get_layout().get_line_count(), 1)
            self.assertIs(box.get_last_child(), title)

    def test_compact_tabs_keep_whole_words_with_large_text(self):
        panel = self.panel
        panel.window.set_default_size(370, 710)
        panel.update(self.frame)
        self.settle()
        settings = panel.header.get_settings()
        self.addCleanup(settings.set_property, "gtk-font-name", settings.get_property("gtk-font-name"))
        settings.set_property("gtk-font-name", "Adwaita Sans 16.5")
        self.settle()
        tabs = [button.get_child().get_last_child() for button in panel.tabs.values()]
        self.assertEqual([text.get_layout().get_line_count() for text in tabs], [1, 1, 2])
        self.assertLessEqual(panel.window.get_surface().get_width(), 370)

    def test_navigation_waits_for_data_and_applies_once_per_activation(self):
        panel = self.panel
        history = panel.pages["history"]
        scope = dict(app_id=4, name="Example", opening=11)
        panel.navigate("profiles")
        panel.navigate("history", **scope)
        self.flush()
        history.navigate.assert_not_called()
        panel.update(self.frame)
        self.assertEqual(panel.page, "history")
        self.assertTrue(panel.back.has_css_class("image-button"))
        self.assertIs(panel.window.get_focus(), panel.back)
        panel.update(self.frame)
        history.navigate.assert_called_once_with(scope)
        panel.tabs["history"].emit("clicked")
        self.flush()
        self.assertFalse(panel.back.get_visible())
        self.assertEqual(panel.page, "history")
        self.assertEqual(history.navigate.call_args.args, ({},))
        self.assertEqual(history.navigate.call_count, 2)

    def test_shortcuts_and_return_to_origin(self):
        panel = self.panel
        gdk = self.ui.Gdk
        panel.update(self.frame)
        origin = panel.pages["home"].root.get_first_child()
        origin.grab_focus()
        panel.navigate("profiles", app_id=None, opening=7)
        self.flush()
        self.assertIs(panel.window.get_focus(), panel.back)
        self.assertTrue(panel._key(None, gdk.KEY_Left, 0, gdk.ModifierType.ALT_MASK))
        self.flush()
        self.assertIs(panel.window.get_focus(), origin)
        self.assertFalse(panel._key(None, gdk.KEY_Left, 0, gdk.ModifierType.ALT_MASK))
        for digit, page in enumerate(("home", "history", "profiles"), 1):
            self.assertTrue(panel._key(None, ord(str(digit)), 0, gdk.ModifierType.CONTROL_MASK))
            self.flush()
            self.assertEqual(panel.page, page)

    def test_diagnostics_remain_selectable_and_warning_is_nonblocking(self):
        panel = self.panel
        panel.update(dict(self.frame, warnings="file\0name", profile_diagnostic="Skipped",
                          profile_warning=True))
        self.flush()
        self.assertEqual(panel.notices.errors.text.get_text(), "file�name")
        self.assertTrue(panel.notices.errors.text.get_selectable())
        self.assertTrue(panel.notices.profile.row.has_css_class("vs-amber"))
        self.assertTrue(panel.stack.get_sensitive())
        panel.update(dict(self.frame, profile_diagnostic="Cannot read"))
        self.assertTrue(panel.notices.profile.row.has_css_class("vs-failure"))
        panel.update(self.frame)
        self.assertFalse(panel.notices.root.get_visible())
        panel.fail("Failure")
        self.assertFalse(panel.stack.get_sensitive())
        self.assertFalse(any(button.get_sensitive() for button in panel.tabs.values()))
        self.assertFalse(panel.send({"v": 1, "op": "refresh"}))

    def test_favorite_blocks_duplicate_requests_and_keeps_saving_status(self):
        panel = self.panel
        request = {"v": 1, "op": "favorite", "app": 7, "value": True}
        panel.update(dict(self.frame, editable=False))
        self.assertFalse(panel.send(request))
        panel.update(self.frame)
        self.assertTrue(panel.send(request))
        panel.update(self.frame)
        self.assertFalse(panel.send(request))
        self.assertEqual(panel.subtitle.get_text(), "Enregistrement des favoris…")
        self.assertEqual(self.requests, [request])

    def test_label_selection_survives_focus_transfer(self):
        from frontend.common import restore_focus, selection_bounds

        panel = self.panel
        text = self.ui.label("application.name:Démo")
        text.set_selectable(True)
        panel.pages["home"].root.append(text)
        text.select_region(3, 19)
        saved = selection_bounds(text)
        self.assertEqual(saved, (3, 19))
        panel.tabs["history"].grab_focus()
        text.select_region(0, 0)
        restore_focus(text, saved)
        self.assertIs(panel.window.get_focus(), text)
        self.assertEqual(selection_bounds(text), saved)

    def test_only_visited_pages_receive_each_new_frame_while_hidden(self):
        panel = self.panel
        history = panel.pages["history"]
        profiles = panel.pages["profiles"]
        panel.update(self.frame)
        history.update.assert_not_called()
        profiles.update.assert_not_called()
        panel.navigate("history")
        self.flush()
        panel.navigate("home")
        self.flush()
        panel.update(dict(self.frame, recent=[]))
        panel.update(dict(self.frame, recent=[1]))
        self.assertEqual([call.args[0].get("recent") for call in history.update.call_args_list],
                         [None, [], [1]])
        profiles.update.assert_not_called()
