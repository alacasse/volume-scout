"""Home projections and rendering on synthetic data only."""

import gc
import os
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from frontend.home_measurements import allocate, changes, layout, matches
from frontend.i18n import Translator


def measurement(opening, gain, mute=False):
    values = [gain, 1, mute, None, None, None, None, None]
    facts = [{} if value is None else {"value": value} for value in values]
    return dict(id=opening, facts=facts, known=[bool(field) for field in facts])


def add_opening(playbacks, group):
    playbacks.append(dict(id=12, identity=None, gain=None, ceiling=0, mute=True, channels=None, positions=None))
    row = measurement(12, None, True)
    row["facts"][1] = {"value": 0}
    row.update(
        cells=["inconnu", "0×", "Activée", "Inconnu", "Inconnu", "Inconnus", "Inconnues",
               "Liaisons inconnues"],
        gain_text="inconnu", ceiling_text="0×", mute_text="Sourdine activée",
        complete=False, link_count=None,
        channel_detail="Positions · Inconnues", coverage_text="Liaisons inconnues",
        connection_summary="Liaisons inconnues", destinations=[], links="Liaisons inconnues",
    )
    group.update(opening_terms=["#12"], measurements=[row], summary="1 flux ouvert")


class MeasurementTests(unittest.TestCase):
    def test_exact_playback_search(self):
        group = dict(search="zen #1\nplayer", opening_terms=["#11"])
        self.assertTrue(matches(group, "#11"))
        self.assertTrue(matches(group, "play"))
        for query in ("#1", "#011", "#１１", "#" + "9" * 5000):
            self.assertFalse(matches(group, query))

    def test_short_columns_and_surplus(self):
        minimum = [61, 65, 80, 64, 64, 67, 71, 96]
        wanted = [61, 65, 80, 64, 64, 73, 107, 210]
        full = sum(wanted)
        self.assertEqual(allocate(minimum, wanted, full), wanted)
        wide = allocate(minimum, wanted, full + 301)
        self.assertEqual(sum(wide), full + 301)
        self.assertEqual(wide[:5], wanted[:5])
        self.assertTrue(all(wide[i] > wanted[i] for i in range(5, 8)))
        small = allocate(minimum, wanted[:-1] + [10000], full - 40)
        self.assertEqual(small, wanted[:-1] + [170])

    def test_partial_positions_and_links_compare_only_proven_facts(self):
        reference = measurement(1, 0)
        other = measurement(2, None)
        reference["facts"][6:] = [
            {"length": 2, "0": "FL", "1": "FR"},
            {"endpoints": [["n", "port"]], "state": 1},
        ]
        other["facts"][6:] = [
            {"length": 2, "1": "FR"},
            {"endpoints": [["n", "port"]], "from": "FL"},
        ]
        self.assertEqual(changes(other, None), [False] * 8)
        self.assertEqual(changes(other, reference), [False] * 8)
        other["facts"][6]["1"] = "FL"
        other["facts"][7]["state"] = 2
        self.assertEqual(changes(other, reference), [False] * 6 + [True, True])
        self.assertEqual(changes(reference, other), changes(other, reference))

        # All eight fields have the same contract, including nested values.
        for i in range(8):
            left = {"facts": [{} for _ in range(8)]}
            right = {"facts": [{} for _ in range(8)]}
            left["facts"][i] = {"a": 0, "b": [1, 2], "c": False}
            right["facts"][i] = {"a": 0, "b": [2, 1], "d": True}
            self.assertEqual(changes(left, right), [index == i for index in range(8)])

    def test_pin_and_isolation_follow_backend_order_and_matches(self):
        rows = [measurement(i, 1) for i in (1, 2, 3)]
        rows.extend([measurement(4, 0), measurement(5, None), measurement(6, None, True)])
        group = dict(
            measurements=rows, identical=[[1, 2, 3], [4], [5], [6]],
            orders=[[[1, 2, 3, 4, 5, 6], [6, 5, 4, 3, 2, 1]],
                    [[4, 1, 2, 3, 5, 6], [1, 2, 3, 4, 5, 6]]],
        )
        self.assertEqual(layout(group, 2, 1, False, True, False),
                         ([[2], [4], [1, 3], [5], [6]], 2, 1, 2))
        self.assertEqual(layout(group, 2, 1, True, True, True),
                         ([[2], [4], [5], [6]], 2, 1, 2))
        self.assertEqual(layout(group, None, 1, True, False, False)[0],
                         [[1], [2], [3], [4], [5], [6]])


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class HomeTests(unittest.TestCase):
    def setUp(self):
        from frontend.common import Adw
        from frontend.home import Home

        Adw.init()
        self.actions = []
        self.app = SimpleNamespace(
            tr=Translator("fr"), saving=False, refresh=self.refresh,
            send=lambda request: self.actions.append(request) or True,
            navigate=lambda page, **context: self.actions.append((page, context)),
        )
        self.home = Home(self.app)
        self.group = dict(
            opening_terms=[], summary="Inactive", search="radio", measurements=[],
            highlights=[], differences="", orders=[[[], []]], identical=[],
        )
        self.owner = dict(
            id=7, label="Radio", main=False, favorite=False, open=[], group=self.group,
            members=[dict(id=1, label="Radio", criteria=None, last_ceiling=None,
                          last=dict(id=9, gain=0, mute=False, channels=[1, 1]))],
            details="Identifiant = radio",
        )
        unattributed = dict(self.group, empty_text=dict(
            main="Aucun favori", all="Aucune application", search="Aucun résultat",
        ))
        self.app.frame = dict(status="ready", editable=True, history_failed=False, snapshot=dict(
            profiles=[], freshness="current",
            apps=[self.owner], unattributed=[], unattributed_group=unattributed,
        ))
        self.refresh()

    def refresh(self):
        self.home.update(self.app.frame)

    def add_pair(self, identical):
        add_opening(self.owner["open"], self.group)
        self.owner["open"].append(dict(self.owner["open"][0], id=13))
        row = self.group["measurements"][0]
        self.group["measurements"].append(dict(row, id=13))
        self.group.update(orders=[[[12, 13], [13, 12]]], identical=identical)
        self.refresh()

    def test_accessible_states_track_drawers_pin_and_playback_groups(self):
        from frontend.common import GObject, Gtk

        # The private display disables assistive services. Check the typed
        # values at the GTK boundary even when GTK discards the updates.
        updates = {}
        update_state = Gtk.Accessible.update_state

        def record(button, states, values):
            for key, value in zip(states, values):
                updates[button, key] = (value.g_type, value.get_value())
            update_state(button, states, values)

        def transitions(button, state=Gtk.AccessibleState.EXPANDED):
            for index, active in enumerate((False, True, False)):
                if index:
                    button.emit("clicked")
                self.assertEqual(updates.pop((button, state)), (GObject.TYPE_INT, int(active)))
                yield active

        with patch.object(Gtk.Accessible, "update_state", record):
            self.owner["main"] = True
            self.add_pair(identical=[[12, 13]])
            card = self.home.cards.rows[7]
            comparison = card.comparison
            row = comparison.rows[12]
            for button, drawer in (
                (card.sources, card.drawer.groups.get_parent()),
                (row.details, row.mirror_header.get_parent()),
            ):
                for expanded in transitions(button):
                    self.assertEqual(button.get_active(), expanded)
                    self.assertEqual(drawer.get_visible(), expanded)
                    arrow = button.get_child().get_last_child()
                    icon = "pan-up-symbolic" if expanded else "pan-down-symbolic"
                    self.assertEqual(arrow.get_icon_name(), icon)

            comparison.compare.set_active(True)
            for pinned in transitions(row.matrix.pin, Gtk.AccessibleState.PRESSED):
                self.assertEqual(comparison.pin, 12 if pinned else None)

            comparison.group.set_active(True)
            for expanded in transitions(row.matrix.pack):
                self.assertEqual(row.matrix.group_label.get_text()[0], "▴" if expanded else "▾")
                self.assertEqual(row.details.get_visible(), expanded)
                self.assertEqual(comparison.rows[13].tile.get_visible(), expanded)

    def test_filter_preserves_drawer_selection_and_scoped_actions(self):
        self.assertEqual(self.home.cards.empty.get_text(), "Aucun favori")
        self.home.all.set_active(True)
        card = self.home.cards.rows[7]
        card.sources.set_active(True)
        section = card.drawer.sections[1]
        section.label.value.select_region(1, 4)
        self.home.search.set_text("absent")
        self.assertFalse(card.root.get_visible())
        self.assertEqual(self.home.cards.empty.get_text(), "Aucun résultat")
        self.owner["details"] = "Nouveau · Identifiant = radio"
        self.home.search.set_text(" RADIO ")
        self.assertTrue(card.root.get_visible())
        self.assertTrue(card.sources.get_active())
        self.assertEqual(section.label.value.get_selection_bounds(), (True, 1, 4))
        self.assertEqual(section.readings.gain.value.get_text(), "0×")
        self.assertEqual(card.drawer.report.text, self.owner["details"])
        card.header.get_last_child().get_first_child().emit("clicked")
        card.drawer.search.emit("clicked")
        card.star.emit("clicked")
        card.star.emit("clicked")
        self.assertEqual(self.actions, [
            ("history", dict(app_id=7, name="Radio", opening=None)),
            ("profiles", dict(app_id=7, opening=None)),
            dict(v=1, op="favorite", app=7, value=True),
        ])
        self.owner.update(main=True, favorite=True)
        self.home.main.set_active(True)
        self.assertTrue(card.star.has_css_class("vs-favorite"))
        self.assertTrue(card.sources.get_active())

    def test_last_gain_context_is_independent_of_ceiling(self):
        self.owner["main"] = True
        add_opening(self.owner["open"], self.group)
        current = self.owner["open"][0]
        current.update(identity=1, gain=0.75, ceiling=None)
        row = self.group["measurements"][0]
        row.update(gain_text="0,75×", ceiling_text="inconnu")
        row["cells"][:2] = ["0,75×", "inconnu"]
        row["facts"][:2] = [{"value": 0.75}, {}]
        row["known"][:2] = [True, False]
        member = self.owner["members"][0]
        member.update(last=dict(current, ceiling=10), last_ceiling=[9, 0])
        self.refresh()
        card = self.home.cards.rows[7]
        card.sources.set_active(True)
        readings = card.drawer.sections[1].readings
        self.assertEqual(readings.gain.value.get_text(), "0,75×")
        self.assertEqual(readings.ceiling.value.get_text(), "0×")
        self.assertEqual(readings.gain_origin.get_text(), "Flux nº 12 · ouvert")
        self.assertEqual(readings.ceiling_origin.get_text(), "Flux nº 9 · fermé")
        self.assertFalse(readings.extra.get_visible())

        for field, index, value, text in (
            ("gain", 0, 0, "0×"), ("mute", 2, False, "Désactivée"),
            ("channels", 5, [0.5, 0], "0,5 · 0"),
        ):
            changed = dict(row, cells=row["cells"].copy(), facts=row["facts"].copy(),
                           known=row["known"].copy())
            changed["cells"][index] = text
            changed["known"][index] = True
            changed["facts"][index] = {"value": value}
            if field == "gain":
                changed["gain_text"] = text
            elif field == "mute":
                changed["mute_text"] = "Sourdine désactivée"
            self.owner["open"] = [dict(current, **{field: value})]
            self.group["measurements"] = [changed]
            self.refresh()
            self.assertTrue(readings.extra.get_visible(), field)
            self.assertEqual(readings.mute.value.get_text(), "Activée")
            self.assertEqual(readings.channels.value.get_text(), "Inconnus")
            if field == "channels":
                self.assertEqual(card.comparison.rows[12].received.get_text(), "0,5 · 0")

        self.owner["open"] = None
        self.group["measurements"] = []
        self.app.frame["snapshot"]["unattributed"] = None
        self.refresh()
        self.assertEqual(readings.gain_origin.get_text(), "Flux nº 12 · activité inconnue")
        self.assertEqual(readings.ceiling_origin.get_text(), "Flux nº 9 · activité inconnue")
        self.assertTrue(readings.extra.get_visible())

    def test_sources_follow_identity_and_profile_keys(self):
        self.owner["main"] = True
        members = self.owner["members"]
        members.append(dict(members[0], id=2, label="Radio 2"))
        data = self.app.frame["snapshot"]
        keys = ["application.id:org.z", "application.id:org.a"]
        data["profiles"] = [
            dict(key=key, identity=1, values=["0,99999×", "Désactivée", "0,5 · 0"])
            for key in keys
        ]
        self.refresh()
        card = self.home.cards.rows[7]
        card.sources.set_active(True)
        drawer = card.drawer
        source = drawer.sections[1]
        key = source.profiles[keys[0]].key
        key.select_region(14, 19)
        members.reverse()
        data["profiles"].reverse()
        data["freshness"] = "stale"
        self.refresh()
        self.assertIs(drawer.groups.get_last_child(), source.root)
        self.assertEqual(source.title.get_text(), "Identité nº 2")
        self.assertIs(source.saved.get_last_child(), key.get_parent())
        self.assertEqual(key.get_selection_bounds(), (True, 14, 19))
        self.assertEqual(key.get_text(), keys[0])
        self.assertEqual(source.profiles[keys[0]].levels.value.get_text(), "0,5 · 0")
        for failed, freshness in ((True, "current"), (False, "unknown")):
            self.app.frame["history_failed"] = failed
            data["freshness"] = freshness
            self.refresh()
            self.assertIsNone(source.saved.get_first_child())
            self.assertFalse(source.empty.get_visible())
            self.assertTrue(source.scan.get_visible())

    def test_live_report_preserves_second_line_and_direction(self):
        from frontend.common import Gtk

        self.owner["main"] = True
        self.app.root = Gtk.Box()
        self.app.root.append(self.home.root)
        window = Gtk.Window(child=self.app.root)
        self.addCleanup(window.destroy)
        line = "Canaux  1 · 1"
        text = f"Plafond 10×\n{line}\nDernière mesure\n{line}\nDernier plafond 10×"
        self.owner["details"] = text
        self.refresh()
        card = self.home.cards.rows[7]
        card.sources.set_active(True)
        report = card.drawer.report
        report.button.emit("clicked")
        self.addCleanup(report.close)
        buffer = report.view.get_buffer()
        for forward, change in ((True, "0,75×"), (False, "0×")):
            start = text.rindex(line)
            ends = (start, start + len(line))
            cursor, anchor = ends[::-1] if forward else ends
            buffer.select_range(buffer.get_iter_at_offset(cursor), buffer.get_iter_at_offset(anchor))
            text = self.owner["details"] = (
                f"Plafond {change}\n{line}\nDernière mesure\n{line}\nDernier plafond {change}"
            )
            self.refresh()
            self.assertEqual(buffer.props.text, text)
            a, b = buffer.get_selection_bounds()
            self.assertEqual(a.get_line(), 3)
            self.assertEqual((a.get_offset(), b.get_offset()),
                             (text.rindex(line), text.rindex(line) + len(line)))
            self.assertEqual(buffer.props.cursor_position, (b if forward else a).get_offset())

    def test_filtered_reference_is_not_reassigned(self):
        self.home.all.set_active(True)
        self.add_pair(identical=[[12, 13]])
        card = self.home.cards.rows[7]
        comparison = card.comparison
        comparison.compare.set_active(True)
        comparison.select(13)
        comparison.isolate.set_active(True)
        self.home.search.set_text("hidden")
        self.assertFalse(card.root.get_visible())
        # The sort order can also mention a measurement without an opening.
        self.group["measurements"].append(dict(self.group["measurements"][0], id=11))
        self.group["orders"][0][0].insert(0, 11)
        self.refresh()
        self.assertEqual(comparison.pin, 13)
        self.assertEqual(comparison.reference.get_selected(), 2)
        self.group["measurements"].pop()
        # The measurement can disappear before its opening or sort entry.
        reading = self.group["measurements"].pop()
        self.refresh()
        self.assertEqual(list(comparison.rows), [12])
        self.assertIsNone(comparison.pin)
        playback = self.owner["open"].pop()
        self.refresh()
        self.owner["open"].append(playback)
        self.group["measurements"].append(reading)
        self.refresh()
        self.home.search.set_text("radio")
        comparison.compare.set_active(True)
        self.assertIsNone(comparison.pin)
        self.assertEqual(comparison.reference.get_selected(), 0)
        self.assertFalse(comparison.isolate.get_active())
        self.assertFalse(comparison.isolate.get_sensitive())
        self.assertTrue(comparison.closed.get_visible())
        self.assertIn("13", comparison.closed.get_text())
        self.assertTrue(all(r.tile.get_visible() for r in comparison.rows.values()))

    def test_unknown_activity_and_saving_disable_independent_controls(self):
        group = self.app.frame["snapshot"]["unattributed_group"]
        self.assertTrue(self.home.cards.empty.get_visible())
        del group["empty_text"]
        for fields in ({}, {"empty_text": None}):
            with self.subTest(fields=fields):
                group.update(fields)
                self.refresh()
                self.assertFalse(self.home.cards.empty.get_visible())
        self.home.all.set_active(True)
        self.owner["open"] = None
        self.group["summary"] = "Activité inconnue"
        self.app.frame.update(status="offline", editable=False)
        self.refresh()
        card = self.home.cards.rows[7]
        self.assertTrue(card.status.has_css_class("vs-pill"))
        self.assertFalse(card.star.get_sensitive())
        self.assertIn("inconnue", self.home.inventory.text.get_text())
        self.assertFalse(self.home.scale.get_visible())
        self.owner["open"] = []
        self.app.frame.update(status="ready", editable=True)
        self.app.saving = True
        self.refresh()
        self.assertFalse(card.status.has_css_class("vs-pill"))
        self.assertTrue(self.home.scale.get_visible())
        self.assertFalse(card.star.get_sensitive())

    def test_unattributed_playback_has_no_journal_or_implicit_identity(self):
        unknown = self.app.frame["snapshot"]
        group = unknown["unattributed_group"]
        add_opening(unknown["unattributed"], group)
        playbacks, measurements = unknown["unattributed"], group["measurements"]
        for openings, rows in (([], measurements), (playbacks, [])):
            with self.subTest(openings=openings):
                unknown["unattributed"], group["measurements"] = openings, rows
                self.refresh()
                self.assertFalse(self.home.cards.unattributed.comparison.rows)
        unknown["unattributed"], group["measurements"] = playbacks, measurements
        group.update(
            differences="Aucune identité confirmée.", search="flux non attribués",
        )
        self.refresh()
        card = self.home.cards.unattributed
        self.assertTrue(card.root.get_visible())
        self.assertFalse(card.comparison.modes.get_visible())
        reading = card.comparison.rows[12]
        self.assertIsNone(reading.matrix.journal)
        self.assertEqual(reading.value.get_text(), "inconnu")
        self.assertEqual(reading.ceiling.get_text(), "0×")
        for mute, title, icon in (
            (True, "Sourdine activée", "audio-volume-muted-symbolic"),
            (None, "Sourdine inconnue", "dialog-question-symbolic"),
            (False, "Sourdine désactivée", "audio-volume-high-symbolic"),
        ):
            unknown["unattributed"][0]["mute"] = mute
            unknown["unattributed_group"]["measurements"][0].update(measurement(12, None, mute))
            self.refresh()
            self.assertEqual(reading.state.get_text(), title)
            self.assertEqual(reading.mute.get_icon_name(), icon)
            self.assertEqual(reading.mute.get_tooltip_text(), title)
            self.assertEqual(reading.mute.has_css_class("vs-amber"), mute is True)
        self.assertFalse(reading.pair.get_visible())
        reading.footer.get_last_child().emit("clicked")
        self.assertEqual(self.actions, [("profiles", dict(app_id=None, opening=12))])
        self.home.all.set_active(True)
        self.home.search.set_text("#1")
        self.assertFalse(card.root.get_visible())
        self.home.search.set_text("#12")
        self.assertTrue(card.root.get_visible())

    def test_closed_wide_playback_releases_its_widgets(self):
        self.owner["main"] = True
        add_opening(self.owner["open"], self.group)
        self.refresh()
        comparison = self.home.cards.rows[7].comparison
        comparison.wide = True
        comparison.render()
        row = comparison.rows[12]
        row.details.set_active(True)
        self.assertIs(row.details.get_parent(), row.levels)
        widgets = [w.weak_ref() for w in (row.levels, row.gauge, row.details, row.positions)]
        del row
        self.owner["open"].clear()
        self.group.update(opening_terms=[], measurements=[], summary="Inactive")
        self.refresh()
        gc.collect()
        self.assertNotIn(12, comparison.rows)
        self.assertEqual([widget() for widget in widgets], [None] * len(widgets))

    def test_comparison_plurals_and_channel_decimals(self):
        from frontend.home_reading import exact_level

        self.home.all.set_active(True)
        comparison = self.home.cards.rows[7].comparison
        for n, expected in enumerate(("masqué", "masqué", "masqués")):
            comparison._summary(12, 2, 1, n, True)
            self.assertEqual(comparison.summary.get_text(),
                             f"#12  ·  2 avec écart  ·  1 à vérifier  ·  {n} {expected}")
        comparison._summary(12, 0, 0, 2, False)
        self.assertTrue(comparison.summary.get_text().endswith("2 identiques"))
        self.assertEqual(exact_level(self.app, 0.00005), "0,00005")
        english = SimpleNamespace(tr=Translator("en"))
        self.assertEqual(exact_level(english, 0.00005), "0.00005")

    def test_live_theme_preserves_pin_and_redraws_meters(self):
        from frontend.common import Adw, GLib, Gtk, draw_gain, panel_style, set_demo_style

        self.app.root = Adw.ToolbarView(content=self.home.root)
        panel_style(self.app.root)
        window = Gtk.Window(child=self.app.root, default_width=920, default_height=420)
        self.addCleanup(window.destroy)
        style = Adw.StyleManager.get_for_display(window.get_display())
        self.addCleanup(style.set_color_scheme, style.get_color_scheme())
        self.home.all.set_active(True)
        self.home.search.set_text("radio")
        self.add_pair(identical=[[12], [13]])
        comparison = self.home.cards.rows[7].comparison
        comparison.compare.set_active(True)
        comparison.select(12)
        reading = comparison.rows[12]
        reading.details.set_active(True)

        def wait_for(condition):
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

        def settle_layout():
            # The comparison measures in an idle and GTK allocates the resulting
            # columns on the following frame.
            clock = window.get_frame_clock()
            frame = clock.get_frame_counter()
            window.queue_draw()
            wait_for(lambda: clock.get_frame_counter() > frame and not comparison.queued)

        light, dark = Adw.ColorScheme.FORCE_LIGHT, Adw.ColorScheme.FORCE_DARK
        style.set_color_scheme(light)
        window.present()
        wait_for(lambda: reading.positions.get_width() > 0 and not comparison.queued)
        settle_layout()
        reading.positions.grab_focus()
        reading.positions.select_region(0, 4)
        settle_layout()
        self.home.all_position.set_value(20)

        def geometry():
            return comparison.wide, comparison.parent.get_width(), reading.positions.get_width()

        original = geometry()
        for scheme, variant in ((dark, "standard"), (dark, "terminal"), (light, "terminal")):
            style.set_color_scheme(scheme)
            set_demo_style(self.app.root, variant)
            settle_layout()
            self.assertTrue(self.app.root.has_css_class("vs-dark" if scheme == dark else "vs-light"))
            self.assertEqual(geometry(), original)
            self.assertTrue(comparison.compare.get_active())
            self.assertEqual(comparison.pin, 12)
            self.assertTrue(reading.details.get_active())
            self.assertIs(window.get_focus(), reading.positions)
            self.assertEqual(reading.positions.get_selection_bounds(), (True, 0, 4))
            self.assertEqual(self.home.search.get_text(), "radio")
            self.assertEqual(self.home.all_position.get_value(), 20)

        with patch("frontend.home_reading.draw_gain", wraps=draw_gain) as draw:
            def next_track():
                wait_for(lambda: draw.called)
                self.assertEqual(draw.call_args.kwargs.get("maximum", 1.5), 1.5)
                accent, _, _, track = draw.call_args.args[-4:]
                if track is not None:
                    self.assertNotEqual(accent.to_string(), track.to_string())
                draw.reset_mock()
                return track

            comparison.normal.set_active(True)
            track = next_track()
            self.assertIsNotNone(track)
            if not style.get_high_contrast():
                self.assertEqual(track.to_string(), "rgb(199,204,202)")
            style.set_color_scheme(dark)
            self.assertIsNotNone(next_track())
            set_demo_style(self.app.root, "standard")
            self.assertIsNone(next_track())
            style.set_color_scheme(light)
            self.assertIsNone(next_track())

    def test_both_meters_show_zero_unknown_unity_and_overflow(self):
        from frontend.common import Gdk, cairo, draw_gain

        colors = [Gdk.RGBA() for _ in range(4)]
        for color, spec in zip(colors, ("#ff0000", "#00ff00", "#0000ff", "#c7ccca")):
            color.parse(spec)

        def pixel(gain, x, segmented, y=10, **scale):
            surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, 150, 20)
            track = colors[3] if segmented else None
            draw_gain(cairo.Context(surface), 150, 20, gain, *colors[:3], track, **scale)
            offset = surface.get_stride() * y + 4 * x
            return int.from_bytes(surface.get_data()[offset:offset + 4], sys.byteorder)

        for segmented in (False, True):
            self.assertEqual(pixel(0.5, 40, segmented), 0xffff0000)
            self.assertNotEqual(pixel(0.5, 60, segmented), 0xffff0000)
            self.assertEqual(pixel(None, 100, segmented), 0xff0000ff)
            self.assertEqual(pixel(1.25, 100, segmented), 0xff0000ff)
            self.assertEqual(pixel(1.25, 120, segmented), 0xff00ff00)
            self.assertEqual(pixel(2, 148, segmented), 0xff00ff00)
            self.assertNotEqual(pixel(None, 8, segmented), pixel(0, 8, segmented))
            self.assertEqual(pixel(0, 1, segmented), 0xffff0000)
            self.assertNotEqual(pixel(None, 1, segmented), 0xffff0000)
            # Only the fixed scale overflows. Sample the arrow above the bar.
            self.assertEqual(pixel(2, 145, segmented, y=5), 0xff00ff00)
            self.assertEqual(pixel(3, 145, segmented, y=5, maximum=3), 0)
            # At 3× full scale, 1× is at 50 px and 2× ends at 100 px.
            for gain in (2, 3):
                self.assertEqual(pixel(gain, 50, segmented, maximum=3), 0xff0000ff)
                self.assertEqual(pixel(gain, 80, segmented, maximum=3), 0xff00ff00)
            self.assertNotEqual(pixel(2, 120, segmented, maximum=3), 0xff00ff00)
            self.assertEqual(pixel(3, 120, segmented, maximum=3), 0xff00ff00)
        self.assertEqual(pixel(0.5, 44, True), 0)
        self.assertEqual(pixel(0.52, 51, True), 0xffff0000)
        self.assertEqual(pixel(0.52, 52, True), 0xffc7ccca)
