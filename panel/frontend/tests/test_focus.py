"""Exercise breakpoint ordering and manual scrolling on an isolated display."""

import os
from types import SimpleNamespace
from unittest.mock import patch
import unittest


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class FocusTests(unittest.TestCase):
    def setUp(self):
        from frontend.common import Adw, Gtk, preserve_focus

        Adw.init()
        self.window = Gtk.Window(default_width=320, default_height=160)
        self.addCleanup(self.window.destroy)
        self.page = Adw.BreakpointBin()
        self.page.set_size_request(240, 100)
        self.fallback = Gtk.Button(label="Fallback")
        self.key = Gtk.Label(label="Réglage Ardour — exact", selectable=True)
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        content.append(self.fallback)
        content.append(self.key)
        content.append(Gtk.Box(height_request=900))
        self.viewport = Gtk.Viewport(child=content, scroll_to_focus=True)
        self.scroll = Gtk.ScrolledWindow(child=self.viewport)
        self.page.set_child(self.scroll)
        self.window.set_child(self.page)
        controllers = self.window.observe_controllers()
        existing = list(controllers)
        preserve_focus(self.page, self.scroll)
        self.window.present()
        self.settle()
        self.controls = {
            type(c): c for c in controllers
            if c not in existing and c.get_propagation_phase() == Gtk.PropagationPhase.CAPTURE
        }

    def settle(self):
        from frontend.common import GLib

        loop = GLib.MainLoop()
        GLib.timeout_add(120, loop.quit)
        loop.run()
        self.assertTrue(self.key.get_mapped())

    def reflow(self):
        # Reproduce the bin's signal order without relying on compositor timing.
        self.scroll.unmap()
        self.page.notify("current-breakpoint")
        self.scroll.map()
        self.fallback.grab_focus()

    def test_rapid_reflows_preserve_first_range_and_active_end(self):
        from frontend.common import GLib, Gtk, restore_focus, selection_bounds

        from frontend import focus

        # GTK 4.10 and 4.12 expose the sorted bounds only.
        self.key.select_region(15, 1)
        with patch.object(focus, "Gtk", SimpleNamespace(Label=Gtk.Label)):
            self.assertEqual(focus.selection_range(self.key), (1, 15))

        for bounds in [(1, 15), (15, 1)]:
            with self.subTest(bounds=bounds):
                restore_focus(self.key, bounds)
                self.settle()
                self.reflow()
                self.key.select_region(0, 0)
                self.reflow()
                self.assertIs(self.window.get_focus(), self.fallback)
                # GTK can release the old primary selection after remapping.
                GLib.idle_add(self.key.select_region, 0, 0, priority=GLib.PRIORITY_HIGH_IDLE)
                self.settle()
                self.assertIs(self.window.get_focus(), self.key)
                self.assertEqual(selection_bounds(self.key), (1, 15))
                if hasattr(Gtk, "AccessibleText"):
                    self.key.emit("move-cursor", Gtk.MovementStep.LOGICAL_POSITIONS, 1, True)
                    expected = (2, 15) if bounds[1] == 1 else (1, 16)
                    self.assertEqual(selection_bounds(self.key), expected)

        # Re-entering a focusable label on remap may select the whole
        # destination even though the user explicitly cleared its range.
        self.key.select_region(0, 0)
        self.reflow()
        self.key.grab_focus()
        self.key.select_region(0, -1)
        self.settle()
        self.assertIs(self.window.get_focus(), self.key)
        self.assertIsNone(selection_bounds(self.key))

    def test_explicit_input_cancels_pending_focus_and_reveal(self):
        from frontend.common import Gdk, GLib, Gtk, restore_focus

        # In the absence of input the previously visible key should follow
        # the reflow. Exercise the same deferred reveal as the cases below.
        position = self.scroll.get_vadjustment()
        restore_focus(self.key, (1, 15))
        self.settle()
        self.window.get_surface().notify("width")
        position.set_value(500)
        self.settle()
        self.assertLess(position.get_value(), 500)

        # A second breakpoint can remap the page just as the first one
        # settles. The page may have no focus until the restoring idle.
        def next_layout(*_):
            self.reflow()
            self.window.set_focus(None)
            GLib.idle_add(position.set_value, 500, priority=GLib.PRIORITY_DEFAULT_IDLE + 2)
            return GLib.SOURCE_REMOVE

        def schedule_reflow():
            self.page.add_tick_callback(next_layout)
            return GLib.SOURCE_REMOVE

        def first_layout(*_):
            GLib.idle_add(schedule_reflow, priority=GLib.PRIORITY_DEFAULT_IDLE + 2)
            return GLib.SOURCE_REMOVE

        self.window.get_surface().notify("width")
        self.page.add_tick_callback(first_layout)
        self.settle()
        self.assertIs(self.window.get_focus(), self.key)
        self.assertLess(position.get_value(), 500)

        for controller, signal, *args in [
            (Gtk.EventControllerKey, "key-pressed", Gdk.KEY_Right, 0, Gdk.ModifierType(0)),
            (Gtk.GestureClick, "pressed", 1, 4.0, 4.0),
            (Gtk.EventControllerScroll, "scroll", 0.0, 1.0),
        ]:
            with self.subTest(signal=signal):
                position.set_value(0)
                restore_focus(self.key, (1, 15))
                self.settle()
                self.window.get_surface().notify("width")
                self.reflow()
                self.reflow()
                # A later action also wins over a deferred traversal.
                self.assertTrue(self.controls[Gtk.EventControllerKey].emit(
                    "key-pressed", Gdk.KEY_Tab, 0, Gdk.ModifierType(0)))
                self.assertFalse(self.controls[controller].emit(signal, *args))
                position.set_value(500)
                self.settle()
                self.assertIs(self.window.get_focus(), self.fallback)
                self.assertEqual(position.get_value(), 500)

    def test_tab_traverses_from_original_label_on_each_side_of_remap(self):
        from frontend.common import Gdk, Gtk, restore_focus

        before, after = Gtk.Button(label="Before"), Gtk.Button(label="After")
        content = self.key.get_parent()
        content.insert_child_after(before, self.fallback)
        content.insert_child_after(after, self.key)
        keys = self.controls[Gtk.EventControllerKey]
        shift = Gdk.ModifierType.SHIFT_MASK
        for mapped in (False, True):
            for backwards in (False, True):
                with self.subTest(mapped=mapped, backwards=backwards):
                    restore_focus(self.key, (1, 15))
                    self.settle()
                    self.scroll.unmap()
                    self.page.notify("current-breakpoint")
                    if mapped:
                        self.scroll.map()
                        self.fallback.grab_focus()
                    if backwards:
                        self.assertFalse(keys.emit(
                            "key-pressed", Gdk.KEY_Shift_L, 0, Gdk.ModifierType(0)))
                    key = Gdk.KEY_ISO_Left_Tab if backwards else Gdk.KEY_Tab
                    self.assertTrue(keys.emit(
                        "key-pressed", key, 0, shift if backwards else Gdk.ModifierType(0)))
                    if not mapped:
                        self.scroll.map()
                    self.settle()
                    self.assertIs(self.window.get_focus(), before if backwards else after)

        # Focus may already be restored while a neighbour is still
        # being moved. Traverse using its final allocation.
        restore_focus(self.key, (1, 15))
        self.settle()
        self.window.get_surface().notify("width")
        after.set_visible(False)
        self.assertTrue(keys.emit("key-pressed", Gdk.KEY_Tab, 0, Gdk.ModifierType(0)))
        after.set_visible(True)
        self.settle()
        self.assertIs(self.window.get_focus(), after)

    def test_queued_tabs_keep_order_until_an_explicit_click(self):
        from frontend.common import Gdk, Gtk, restore_focus

        first, second = Gtk.Button(label="First"), Gtk.Button(label="Second")
        content = self.key.get_parent()
        content.insert_child_after(first, self.key)
        content.insert_child_after(second, first)
        keys = self.controls[Gtk.EventControllerKey]
        moves = []
        self.window.connect("move-focus", lambda _, direction: moves.append(direction))
        forward = Gtk.DirectionType.TAB_FORWARD
        back = Gtk.DirectionType.TAB_BACKWARD
        for reverse, click, expected, target in [
            (False, False, [forward, forward], second),
            (True, False, [forward, back], self.key),
            (False, True, [], self.fallback),
        ]:
            with self.subTest(reverse=reverse, click=click):
                restore_focus(self.key, (1, 15))
                self.settle()
                self.reflow()
                moves.clear()
                self.assertTrue(keys.emit("key-pressed", Gdk.KEY_Tab, 0, Gdk.ModifierType(0)))
                if reverse:
                    self.assertFalse(keys.emit(
                        "key-pressed", Gdk.KEY_Shift_L, 0, Gdk.ModifierType(0)))
                key = Gdk.KEY_ISO_Left_Tab if reverse else Gdk.KEY_Tab
                modifiers = Gdk.ModifierType.SHIFT_MASK if reverse else Gdk.ModifierType(0)
                self.assertTrue(keys.emit("key-pressed", key, 0, modifiers))
                if click:
                    self.controls[Gtk.GestureClick].emit("pressed", 1, 4.0, 4.0)
                self.settle()
                self.assertEqual(moves, expected)
                self.assertIs(self.window.get_focus(), target)

    def test_manual_scroll_survives_restoration_until_explicit_reveal(self):
        from frontend.common import restore_focus, reveal_focus, selection_bounds

        position = self.scroll.get_vadjustment()
        position.set_value(500)
        self.settle()
        restore_focus(self.key, (1, 10))
        self.settle()
        self.assertEqual(selection_bounds(self.key), (1, 10))
        self.assertEqual(position.get_value(), 500)
        self.assertTrue(self.viewport.get_scroll_to_focus())
        reveal_focus(self.key)
        self.assertLess(position.get_value(), 500)
