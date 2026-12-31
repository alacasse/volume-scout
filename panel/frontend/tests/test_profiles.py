"""Saved settings search and scan state on synthetic protocol frames."""

import os
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from frontend.i18n import Translator
from frontend.profiles_lookup import (
    exact_key, matches, normalized, resolve_origin, scan_indicator, visible_profiles,
)


NAME = "application.name:Télé"
ID = "application.id:shared.id"


def setting(key):
    return dict(key=key, name=key.partition(":")[2], source="Unattributed",
                why="The key is not proof of ownership.", shared=False, linked=False,
                gain=0, mute=False, channels=None, values=["0×", "Off", "Unknown"],
                search=normalized(key))


def sample():
    origin = dict(title="From Player · #11", keys=[NAME, ID], initial_query=NAME,
                  reason="Free search", exact_reasons={NAME: "Same name", ID: "Same ID"})
    group = dict(origin, title="From Player", keys=[*origin["keys"], "application.name:Other"],
                 initial_query="", reason="Several identities")
    app = dict(id=3, label="Player", origin=group, open=[dict(id=11, origin=origin)])
    profiles = [setting(key) for key in (NAME, ID, "media.name:Télé", NAME + " 2")]
    snapshot = dict(apps=[app], unattributed=[], profiles=profiles, freshness="current")
    return dict(snapshot=snapshot, scanning=False, history_failed=False,
                scan_status="Last complete scan", profile_diagnostic=None)


english = Translator("en")


class LookupTests(unittest.TestCase):
    def test_translated_missing_origin(self):
        frame = sample()
        french = Translator("fr")
        lost = resolve_origin(frame, dict(app_id=12, opening=44), french)
        self.assertEqual(lost["title"], "Depuis une source indisponible · #44")
        self.assertEqual(lost["keys"], [])
        self.assertEqual(resolve_origin(frame, dict(app_id=12), french)["title"],
                         "Depuis une source indisponible")

    def test_only_the_current_opening_can_supply_its_criteria(self):
        frame = sample()
        app = frame["snapshot"]["apps"][0]
        request = dict(app_id=3, opening=11)
        group = resolve_origin(frame, dict(app_id=3), english)
        self.assertEqual(group["initial_query"], "")
        self.assertEqual(len(group["keys"]), 3)
        source = resolve_origin(frame, request, english)
        self.assertEqual(source["keys"], [NAME, ID])
        self.assertEqual(source["title"], "From Player · #11")
        for inventory in (None, [], [dict(id=1, origin=group)]):
            app["open"] = inventory
            lost = resolve_origin(frame, request, english)
            self.assertEqual(lost["keys"], [])
            self.assertEqual(lost["title"], source["title"])
        frame["snapshot"]["apps"] = []
        lost = resolve_origin(frame, request, english)
        self.assertEqual(lost["title"], "From unavailable source · #11")
        self.assertEqual(lost["keys"], [])

        unattributed = dict(title="From unattributed playback · #11", keys=[])
        frame["snapshot"]["unattributed"] = [dict(id=11, origin=unattributed)]
        self.assertEqual(resolve_origin(frame, request, english), unattributed)

    def test_exact_keys_are_distinct_from_free_search(self):
        frame = sample()
        source = resolve_origin(frame, dict(app_id=3, opening=11), english)
        exact = exact_key(source, NAME)
        self.assertEqual(exact, NAME)
        for key in ("application.name:télé", "application.name:Tele", NAME + " ", "media.name:Télé"):
            self.assertIsNone(exact_key(source, key))
            self.assertFalse(matches(setting(key), exact, ""))
            self.assertTrue(matches(setting(key), None, normalized(" TELe\u0301 ")))
        self.assertIsNone(exact_key(None, NAME))
        self.assertTrue(matches(setting(NAME), exact, "ignored"))

    def test_unknown_or_masked_scans_never_supply_rows(self):
        frame = sample()
        snapshot = frame["snapshot"]
        self.assertEqual(scan_indicator(frame)[0], "vs-accent")
        frame["scanning"] = True
        self.assertEqual(scan_indicator(frame)[0], "vs-muted")
        snapshot["freshness"] = "unknown"
        self.assertEqual(visible_profiles(frame), [])
        frame["scanning"] = False
        self.assertEqual(scan_indicator(frame)[0], "vs-amber")
        snapshot["freshness"] = "stale"
        self.assertEqual(scan_indicator(frame)[0], "vs-amber")
        self.assertEqual(visible_profiles(frame), snapshot["profiles"])
        snapshot["freshness"] = "current"
        frame["profile_diagnostic"] = "Unsupported type"
        self.assertEqual(scan_indicator(frame)[0], "vs-amber")
        self.assertEqual(visible_profiles(frame), snapshot["profiles"])
        frame.update(history_failed=True, profile_diagnostic=None)
        self.assertEqual(scan_indicator(frame)[0], "vs-amber")
        self.assertEqual(visible_profiles(frame), [])


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class ProfilesTests(unittest.TestCase):
    def setUp(self):
        from frontend.common import Adw
        from frontend.profiles import Profiles

        Adw.init()
        self.sent = []
        self.frame = sample()
        self.snapshot = self.frame["snapshot"]
        self.app = SimpleNamespace(root=Adw.ToolbarView(), frame=self.frame, tr=english,
                                   refresh_pending=False,
                                   send=lambda request: self.sent.append(request) or True)
        self.page = Profiles(self.app)
        self.page.update(self.frame)

    def shown(self):
        return [r.profile["key"] for r in self.page.rows if r.card.get_visible()]

    def test_empty_first_scan_then_visible_settings(self):
        from frontend.profiles import Profiles

        for freshness in ("current", "unknown"):
            for request in ({}, dict(app_id=3), dict(app_id=3, opening=11)):
                with self.subTest(freshness=freshness, request=request):
                    frame = sample()
                    snapshot = frame["snapshot"]
                    profiles = snapshot["profiles"]
                    snapshot.update(freshness=freshness, profiles=[])
                    self.app.frame = frame
                    page = Profiles(self.app)
                    if request:
                        page.navigate(request)
                    page.update(frame)
                    self.assertEqual(page.search.get_visible(), bool(request))
                    self.assertEqual(page.find.get_visible(), bool(request))
                    if request:
                        self.assertFalse(page.reason.get_visible())
                    self.assertEqual(page.missing_key.get_visible(), "opening" in request)
                    for widget in (page.count, page.columns, page.list, page.note):
                        self.assertFalse(widget.get_visible())
                    self.assertEqual(page.context.get_visible(), bool(request))
                    self.assertTrue(page.refresh.get_sensitive())
                    self.assertEqual(page.scan.has_css_class("vs-amber"), freshness == "unknown")

                    snapshot.update(freshness="current", profiles=profiles)
                    page.update(frame)
                    for widget in (page.find, page.search, page.count, page.list, page.note):
                        self.assertTrue(widget.get_visible())
                    expected = NAME if "opening" in request else None
                    self.assertEqual(page.active_key, expected)
                    self.assertEqual(page.search.get_text(), "")
                    shown = [row.profile["key"] for row in page.rows if row.card.get_visible()]
                    self.assertEqual(shown, [NAME] if expected else [p["key"] for p in profiles])
                    page.navigate({})
                    self.assertEqual(page.search.get_text(), "")

    def test_context_is_independent_of_global_search_and_scroll(self):
        page = self.page
        page.search.set_text("tele")
        self.assertEqual(len(self.shown()), 3)
        position = page.scroll.get_vadjustment()
        page.navigate(dict(app_id=3, opening=11))
        self.assertIsNot(page.scroll.get_vadjustment(), position)
        self.assertEqual(self.shown(), [NAME])
        page.buttons[ID].emit("clicked")
        self.assertEqual(self.shown(), [ID])
        self.assertEqual(page.reason.get_text(), "Same ID")
        page.all.emit("clicked")
        self.assertEqual(len(self.shown()), 4)
        self.assertEqual(page.reason.get_text(), "Free search")
        page.navigate({})
        self.assertIs(page.scroll.get_vadjustment(), position)
        self.assertEqual(page.search.get_text(), "tele")
        self.assertFalse(page.context.get_visible())
        self.assertEqual(len(self.shown()), 3)

    def test_exact_match_survives_a_missing_profile_but_not_a_closed_opening(self):
        page = self.page
        page.navigate(dict(app_id=3, opening=11))
        opening = self.snapshot["apps"][0]["open"][0]
        origin = opening["origin"]
        self.snapshot["profiles"].pop(0)
        opening["origin"] = dict(origin, initial_query=ID,
                                 exact_reasons={NAME: "No exact match", ID: "Same ID"})
        page.update(self.frame)
        self.assertEqual(page.search.get_text(), "")
        self.assertEqual(page.active_key, NAME)
        self.assertEqual(page.missing_key.get_text(), NAME)
        self.assertTrue(page.missing_key.get_selectable())
        self.assertTrue(page.missing_key.get_visible())
        self.assertFalse(page.count.get_visible())
        self.assertEqual(page.reason.get_text(), "No exact match")
        self.assertEqual(self.shown(), [])  # No substring match on Télé 2.
        self.snapshot["apps"][0]["open"] = []
        page.update(self.frame)
        self.assertEqual(page.search.get_text(), "")
        self.assertIsNone(page.active_key)
        self.assertFalse(page.missing_key.get_visible())
        self.assertFalse(page.choices.get_visible())
        self.assertIn("No name or ID", page.reason.get_text())
        self.assertEqual(len(self.shown()), 3)

    def test_free_search_survives_loss_of_source(self):
        self.page.navigate(dict(app_id=3, opening=11))
        self.page.search.set_text(" Tele ")
        self.snapshot["apps"] = []
        self.page.update(self.frame)
        self.assertEqual(self.page.search.get_text(), " Tele ")
        self.assertEqual(len(self.shown()), 3)
        self.assertIn("unavailable", self.page.title.get_text())
        self.frame["history_failed"] = True
        self.page.update(self.frame)
        self.assertEqual(self.shown(), [])
        self.assertFalse(self.page.search.get_visible())
        self.assertEqual(self.page.reason.get_text(), "No visible settings to compare.")

    def wait_for(self, condition):
        from frontend.common import GLib

        loop = GLib.MainLoop()
        deadline = GLib.get_monotonic_time() + 2_000_000

        def check():
            if condition() or GLib.get_monotonic_time() >= deadline:
                loop.quit()
                return GLib.SOURCE_REMOVE
            return GLib.SOURCE_CONTINUE

        GLib.timeout_add(10, check)
        loop.run()
        self.assertTrue(condition())

    def test_resize_preserves_selectable_labels(self):
        from frontend.common import Gtk, panel_style, selection_bounds

        page = self.page
        panel_style(self.app.root)
        self.app.root.set_content(page.root)
        window = Gtk.Window(child=self.app.root, decorated=False, default_width=1040, default_height=540)
        self.addCleanup(window.destroy)
        window.present()
        self.wait_for(page.columns.get_mapped)
        row = page.rows[0]
        labels = list(row.selectable)
        key = labels[2]
        window.set_focus(key)
        key.select_region(1, 13)
        for width, table in ((360, False), (1040, True)):
            window.set_default_size(width, 540)
            self.wait_for(lambda: page.columns.get_mapped() == table and
                          row.captions[0].get_mapped() != table)
            self.assertEqual(page.scroll.get_hadjustment().get_page_size(), width)
            self.assertEqual(row.selectable, labels)
            self.assertTrue(all(w.get_selectable() and w.get_mapped() for w in labels))
            self.assertIs(window.get_focus(), key)
            self.assertEqual(selection_bounds(key), (1, 13))
            self.assertEqual(key.get_text(), NAME)
            self.assertTrue(row.about.get_mapped())
            self.assertEqual(row.about.get_popover().get_child().get_text(), row.profile["why"])
            self.assertIn("does not prove", page.hint.get_text())

        # A longer reading can require stacking even with no window resize.
        setting = self.snapshot["profiles"][1]
        self.snapshot["profiles"][1] = dict(
            setting, gain=1e-30, values=["0." + "0" * 29 + "1×", "Off", "Unknown"],
        )
        page.update(self.frame)
        self.wait_for(row.captions[0].get_mapped)
        self.assertFalse(page.columns.get_mapped())
        self.assertIs(page.rows[0], row)
        self.assertEqual(selection_bounds(key), (1, 13))
        page.search.set_text("tele")
        self.wait_for(page.columns.get_mapped)

    def test_theme_switch_keeps_the_selected_key_and_search(self):
        from frontend.common import Gtk, draw_gain, panel_style, selection_bounds, set_demo_style
        from frontend.profiles import Profiles

        app = SimpleNamespace(root=Gtk.Box(), tr=Translator("fr"), frame=self.frame,
                              refresh_pending=False, send=self.app.send)
        panel_style(app.root)
        page = Profiles(app)
        page.update(self.frame)
        app.root.append(page.root)
        window = Gtk.Window(child=app.root, default_width=1000, default_height=270)
        self.addCleanup(window.destroy)
        window.present()
        page.search.set_text("tele")
        self.assertEqual(page.count.get_text(), "3 réglages visibles")
        page.navigate(dict(app_id=3, opening=11))
        row = page.rows[0]
        key = row.selectable[2]
        parent = key.get_parent()
        self.wait_for(lambda: page.columns.get_mapped() and page.columns.get_width() > 0)
        window.set_focus(key)
        key.select_region(2, 11)
        position = page.scroll.get_vadjustment()
        position.set_value(position.get_upper() - position.get_page_size())
        offset = position.get_value()
        self.assertGreater(offset, 0)
        for palette in ("vs-light", "vs-dark"):
            for contrast in ([], ["vs-high-contrast"]):
                app.root.set_css_classes(["vs-panel", palette, *contrast])
                for style in ("terminal", "standard"):
                    with patch("frontend.profiles_rows.draw_gain", wraps=draw_gain) as draw:
                        set_demo_style(app.root, style)
                        self.wait_for(lambda: draw.called)
                        self.assertEqual(draw.call_args.args[3], 0)
                        self.assertEqual(draw.call_args.kwargs.get("maximum", 1.5), 1.5)
                        self.assertEqual(draw.call_args.args[-1] is not None, style == "terminal")
                    self.assertTrue(page.columns.get_mapped())
                    self.assertIs(key.get_parent(), parent)
                    self.assertIs(window.get_focus(), key)
                    self.assertEqual(selection_bounds(key), (2, 11))
                    self.assertEqual(position.get_value(), offset)
                    self.assertEqual(page.search.get_text(), "")
                    self.assertEqual([r.profile["key"] for r in page.rows if r.card.get_visible()], [NAME])
                    self.assertTrue(page.buttons[NAME].get_active())
                    self.assertEqual(page.count.get_text(), "1 réglage visible")
                    self.assertNotIn("ne suffit pas", page.hint.get_text())
                    self.assertIn("positions des canaux", page.hint.get_text())
        page.navigate({})
        self.assertEqual(page.search.get_text(), "tele")
        self.assertIs(page.scroll.get_vadjustment(), page.global_position)

    def test_refresh_warnings_unknowns_and_shared_keys(self):
        from frontend.common import Gtk

        page = self.page
        page.refresh.emit("clicked")
        self.assertEqual(self.sent, [{"v": 1, "op": "refresh"}])
        self.assertFalse(page.refresh.get_sensitive())
        first = page.rows[0]
        self.frame.update(scanning=True, scan_status="Refreshing…")
        page.update(self.frame)
        self.assertIs(page.rows[0], first)
        self.assertFalse(page.refresh.get_sensitive())
        self.assertEqual(page.status.get_text(), "Refreshing…")
        shared = dict(setting("media.role:Notification"), shared=True, source="Shared · Sender unknown",
                      mute=None, channels=[0, 1], values=["0×", "Unknown", "0 · 1"])
        self.snapshot["profiles"][1] = dict(
            setting(ID), mute=True, gain=None, values=["Unknown", "On", "Unknown"],
        )
        self.snapshot["profiles"].append(shared)
        self.frame.update(scanning=False, profile_diagnostic="Unsupported type")
        page.update(self.frame)
        self.assertTrue(page.refresh.get_sensitive())
        self.assertTrue(page.scan.has_css_class("vs-amber"))
        self.assertIs(page.rows[0], first)
        for row, title, name in (
            (first, "Off", "audio-volume-high-symbolic"),
            (page.rows[1], "On", "audio-volume-muted-symbolic"),
        ):
            icon = row.state.get_first_child()
            self.assertEqual(icon.get_icon_name(), name)
            self.assertEqual(icon.get_accessible_role(), Gtk.AccessibleRole.PRESENTATION)
            self.assertEqual(row.state.get_last_child().get_text(), title)
        # An unknown saved mute state uses just its selectable text.
        self.assertIs(page.rows[-1].state.get_first_child(), page.rows[-1].selectable[4])
        from frontend.profiles_rows import STACKED, VERTICAL, WIDE
        for layout in (WIDE, STACKED, VERTICAL):
            page.rows[-1].layout(layout)
            _, link, _, gain, mute, levels = page.rows[-1].selectable
            self.assertEqual(link.get_text(), "Shared · Sender unknown")
            self.assertEqual([w.get_text() for w in (gain, mute, levels)], shared["values"])
        self.frame.update(profile_diagnostic=None)
        page.update(self.frame)
        self.assertTrue(page.scan.has_css_class("vs-accent"))

    def test_zen_exact_criterion_is_independent_of_pasted_text(self):
        from frontend.common import Gtk, selection_bounds

        name = "application.name:Zen"
        media = "media.name:Zen"
        prefix = name + " Labs"
        self.snapshot["profiles"] = [setting(k) for k in (name, media, prefix, ID)]
        opening = self.snapshot["apps"][0]["open"][0]
        opening["origin"] = dict(opening["origin"], keys=[name, ID], initial_query=name,
                                 exact_reasons={name: "Same name", ID: "Same ID"})
        page = self.page
        page.update(self.frame)
        page.navigate(dict(app_id=3, opening=11))
        window = Gtk.Window(child=page.root, default_width=800, default_height=550)
        self.addCleanup(window.destroy)
        window.present()
        self.wait_for(page.search.get_mapped)
        self.assertEqual(self.shown(), [name])
        self.assertTrue(page.buttons[name].get_active())
        self.assertEqual(page.search.get_text(), "")
        self.assertEqual(page.search.get_placeholder_text(), "Free search")
        self.assertNotIn("does not prove", page.hint.get_text())
        page.search.grab_focus()
        clipboard = page.search.get_clipboard()
        clipboard.set(name)
        page.search.get_delegate().emit("paste-clipboard")
        self.wait_for(lambda: page.search.get_text() == name)
        self.assertEqual(self.shown(), [name, prefix])
        self.assertFalse(page.buttons[name].get_active())
        page.buttons[name].emit("clicked")
        self.assertEqual(self.shown(), [name])
        self.assertEqual(page.search.get_text(), "")
        page.search.emit("stop-search")
        self.assertEqual(self.shown(), [name, media, prefix, ID])
        self.assertIsNone(page.active_key)
        page.search.set_text("Zen")
        self.assertEqual(self.shown(), [name, media, prefix])
        page.buttons[name].emit("clicked")
        label = page.rows[0].selectable[2]
        label.grab_focus()
        label.select_region(0, -1)
        self.snapshot["profiles"].pop(0)
        page.update(self.frame)
        missing = page.missing_key
        self.wait_for(lambda: missing.has_focus() and selection_bounds(missing) == (0, len(name)))
        self.assertFalse(page.count.get_mapped())
        clipboard.set("previous")
        missing.emit("copy-clipboard")
        copied = []
        clipboard.read_text_async(None, lambda cb, result: copied.append(cb.read_text_finish(result)))
        self.wait_for(lambda: copied)
        self.assertEqual(copied, [name])
        self.snapshot["profiles"].insert(0, setting(name))
        page.update(self.frame)
        label = page.rows[0].selectable[2]
        self.wait_for(lambda: label.has_focus() and selection_bounds(label) == (0, len(name)))
        self.assertFalse(missing.get_visible())
        page.all.emit("clicked")
        self.assertTrue(page.search.get_state_flags() & Gtk.StateFlags.FOCUS_WITHIN)
        self.assertIsNone(page.active_key)
        page.search.set_text("unknown term")
        self.assertEqual(page.count.get_text(), "No visible settings match this search.")
        self.assertTrue(page.count.get_mapped())
        page.all.emit("clicked")
        self.assertEqual(page.search.get_text(), "")
        self.assertEqual(len(self.shown()), 4)

    def test_global_selection_and_offset_survive_a_lookup_on_the_same_key(self):
        from frontend.common import GLib, Gtk, selection_bounds

        page = self.page
        window = Gtk.Window(child=page.root, default_width=620, default_height=270)
        self.addCleanup(window.destroy)
        window.present()
        page.search.set_text("tele")
        position = page.scroll.get_vadjustment()
        self.wait_for(lambda: position.get_upper() - position.get_page_size() > 50)

        def settle():
            loop = GLib.MainLoop()
            GLib.timeout_add(120, loop.quit)
            loop.run()

        for anchor, cursor in ((1, 3), (3, 1)):
            page.search.grab_focus()
            page.search.select_region(anchor, cursor)
            settle()
            position.set_value(45)
            page.remember_focus()
            page.navigate(dict(app_id=3, opening=11))
            page.buttons[ID].grab_focus()
            settle()
            page.navigate({})
            page.restore_focus()
            settle()
            self.wait_for(lambda: page.search.get_selection_bounds() == (1, 3))
            self.assertEqual(page.search.get_delegate().get_position(), cursor)
            self.assertEqual(position.get_value(), 45)
            self.assertEqual(page.search.get_text(), "tele")
        label = page.rows[0].selectable[2]
        label.grab_focus()
        label.select_region(0, 5)
        page.remember_focus()
        page.navigate(dict(app_id=3, opening=11))
        label.select_region(6, 9)
        self.assertEqual(selection_bounds(label), (6, 9))
        page.navigate({})
        page.restore_focus()
        self.wait_for(lambda: selection_bounds(label) == (0, 5))
        self.assertIs(window.get_focus(), label)

    def test_refresh_button_tracks_the_session_across_navigation(self):
        from frontend.protocol import Session
        from frontend.window import Panel

        sent = []
        panel = Panel(None, "en", False, lambda request: session.send(request))
        self.addCleanup(panel.window.destroy)
        session = Session(panel, SimpleNamespace(send=sent.append))
        panel.window.present()
        frame = dict(self.frame, saves=0, save_error=None, profile_warning=False,
                     warnings="", recent=[], status_text="Ready", status_detail="")
        frame["snapshot"]["history"] = []
        page = panel.pages["profiles"]
        panel.navigate("profiles")
        panel.update(frame)
        button = page.refresh
        self.assertTrue(button.is_sensitive())

        def receive(op, update=None, error=None):
            request = sent.pop(0)
            self.assertEqual(request, dict(v=1, op=op))
            session.receive(request, dict(demo=False, lang="en", pending=False, quit=False,
                                          update=update, ok=not error, error=error))

        def pending():
            self.assertFalse(button.is_sensitive())
            button.emit("clicked")
            self.assertFalse(button.is_sensitive())

        session.poll()
        button.emit("clicked")
        pending()
        panel.navigate("history")
        self.wait_for(lambda: panel.page == "history")
        receive("poll", dict(frame, scan_status="Earlier poll"))
        panel.navigate("profiles")
        self.wait_for(lambda: panel.page == "profiles")
        self.assertEqual(page.status.get_text(), "Earlier poll")
        pending()
        receive("refresh")
        pending()
        session.poll()
        receive("poll", dict(frame, scanning=True))
        pending()
        session.poll()
        receive("poll", dict(frame, profile_diagnostic="Read failed"))
        self.assertTrue(button.is_sensitive())
        self.assertEqual(panel.notices.profile.text.get_text(), "Read failed")
        button.emit("clicked")
        receive("refresh", frame)
        self.assertTrue(button.is_sensitive())
        self.assertFalse(panel.notices.profile.row.get_visible())
        button.emit("clicked")
        receive("refresh", error="Rejected")
        self.wait_for(button.is_sensitive)
        self.assertFalse(sent)
