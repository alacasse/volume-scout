"""Synthetic history projections. Only widget tests require private Xvfb."""

import os
from types import SimpleNamespace
import unittest

from frontend.history_records import Page, Row, reconcile
from frontend.history_rows import channel_summary, link_groups, link_heading
from frontend.i18n import Translator

french = Translator("fr")


def event(received, opening=11, app=1, title="Zen", fields=(1,), text="Gain"):
    return {
        "received": received,
        "opening": opening,
        "app": app,
        "record": {
            "time": "12:30:01",
            "title": title,
            "playback": f"Playback #{opening}",
            "filters": [n in fields for n in range(1, 8)],
            "change": text,
            "details": text,
            "links": dict(
                kind="interrupted", event=received, date="January 1, 2026",
                interrupted_at=received, resumed_at=None, before_count=None, after_count=None,
                destinations=[],
            ) if 3 in fields else None,
            "comparison": None,
            "imported": None,
            "order_by_rank": None,
            "search": f"{title} #{opening} reception {received} {text}".lower(),
        },
    }


def side(channel, output, target, state="unknown", text="État inconnu"):
    def port(number):
        return dict(label=f"{channel} [{number}]", number=number, channel=channel)

    return dict(output=port(output), input=port(target), state=state, state_text=text)


def stereo(replacement=False):
    fl = side("FL", 1, 2)
    if replacement:
        items = [
            dict(kind="added", before=None, after=side("FL", 1, 3), summary="FL ajoutée · État inconnu"),
            dict(kind="removed", before=fl, after=None, summary="FL retirée · État inconnu"),
        ]
    else:
        items = [
            dict(kind="added", before=None, after=side("FR", 3, 4), summary="FR ajoutée · État inconnu"),
            dict(kind="kept", before=fl, after=fl, summary="FL conservée · État inconnu"),
        ]
    name = "Sortie logique · USB Audio Speakers"
    group = dict(id=[1, 40, 1], before=name, after=name, occurrences=items)
    sample = event(111, 5, fields=(3,), text="Arbitrary\ntranslated\nrow caption")
    record = sample["record"]
    record["playback"] = "Flux #5"
    record["links"].update(
        kind="change", before_count=1, after_count=1 if replacement else 2, interrupted_at=None,
        date="29 décembre 2026", destinations=[group],
    )
    record["search"] += " " + " ".join(item["summary"].lower() for item in items)
    return sample


def labels(widget):
    from frontend.common import Gtk

    if isinstance(widget, Gtk.Label):
        yield widget
    child = widget.get_first_child()
    while child:
        yield from labels(child)
        child = child.get_next_sibling()


def imported():
    key = "application.name:Browser"
    return {
        "index": 0,
        "record": {
            "title": "Browser #11",
            "time": "",
            "filters": [False] * 7,
            "imported": {"key": key, "gain": "0×", "mute": "Mute unknown"},
            "change": "0×",
            "comparison": None,
            "links": None,
            "search": f"browser #11 {key}".lower(),
        },
    }


class HistoryTests(unittest.TestCase):
    def test_hash_number_matches_only_the_live_opening_in_scope_and_counts(self):
        overflow = "#" + "9" * 5000
        rows = reconcile([], [event(42, 1), event(42, 11, title="Zen #4 " + overflow)], french)
        for scope in (None, 1):
            page = Page(app=scope, category=1)
            for query in ("#1", " #01 "):
                page.query = query
                self.assertEqual(page.matching(rows), (2, [1, 1, 0, 0, 0, 0, 0, 0], rows[:1]))
            for query in ("#4", "#42", overflow):
                page.query = query
                self.assertEqual(page.matching(rows), (2, [0] * 8, []))
            for query in ("4", "ZEN", "Reception 42", "#"):
                page.query = query
                self.assertEqual(page.matching(rows)[2], rows)
        archive = [Row.imported(imported())]
        for query in ("#1", "application.name:browser"):
            self.assertEqual(Page(query=query).matching(archive)[2], archive)

    def test_journal_scope_and_header_follow_identity_not_just_opening_or_name(self):
        rows = reconcile([], [event(3), event(2, app=2), event(1, title="Other")], french)
        self.assertIsNone(Page(query="#11").common_identity(rows))
        page = Page(app=1)
        total, counts, shown = page.matching(rows)
        self.assertEqual((total, counts[0], shown), (2, 2, [rows[0], rows[2]]))
        self.assertIsNone(page.common_identity(shown))
        self.assertEqual(page.common_identity(shown[:1]), "Zen · Playback #11")
        self.assertIsNone(Page(query="Zen").common_identity(shown[:1]))

    def test_mixed_reception_counts_once_and_keeps_context_under_each_filter(self):
        rows = reconcile([], [event(52, fields=(1, 2, 4, 5)), event(51, fields=(7,))], french)
        for category in (1, 2, 4, 5):
            page = Page(query="#11", category=category)
            total, counts, shown = page.matching(rows)
            self.assertEqual((total, counts), (2, [2, 1, 1, 0, 1, 1, 0, 1]))
            self.assertIs(shown[0], rows[0])
            self.assertEqual(len(shown), 1)

    def test_structured_links_and_search_preserve_both_views(self):
        sample = event(318, 10, fields=(3,), title="Chromium")
        record = sample["record"]
        removed = dict(kind="removed", before=side("FR", 1, 2, "paused", "En pause"),
                       after=None, summary="Unrelated translation")
        name = "Sortie logique · USB"
        group = dict(before=name, after=None, occurrences=[removed])
        links = record["links"]
        links.update(kind="change", before_count=1, after_count=0, interrupted_at=None,
                     destinations=[group])
        record["search"] += " fr retirée · en pause"
        self.assertEqual(link_heading(french, links), ("La dernière liaison visible est retirée", []))
        self.assertEqual(list(next(link_groups(french, links))[2]), [
            ("removed", "Droite (FR)", "Présente · En pause", "Retirée", "Retirée · FR [1] → FR [2]")
        ])
        rows = reconcile([], [sample], french)
        for term in ("#10", "Nº 318", "FR retirée · En pause", "Présente · En pause", "Droite (FR)",
                     "Liaisons · 1 → 0", "Aucune liaison visible", "dernière liaison visible"):
            self.assertEqual(Page(query=term).matching(rows)[2], rows, term)
        self.assertNotIn("317", rows[0].search)
        added = dict(kind="added", before=None, after=side("FL", 3, 4))
        added["after"]["input"].update(label="FR [4]", channel="FR")
        links.update(after_count=1, destinations=[group, dict(before=None, after=name,
                                                              occurrences=[added])])
        self.assertEqual(link_heading(french, links)[0], "La liaison change de destination")
        old, new = link_groups(french, links)
        self.assertNotEqual(old[0], new[0])
        self.assertEqual(next(new[2])[1], "FL → FR")
        added["after"]["input"].update(label="Port [4]", channel=None)
        links["after_count"] = 2
        links["destinations"][1]["occurrences"].append(dict(kind="added", before=None,
                                                           after=side("FR", 5, 6)))
        self.assertEqual(link_heading(french, links)[0], "2 liaisons ajoutées · 1 liaison retirée")
        self.assertEqual(next(list(link_groups(french, links))[1][2])[1], "FL → Port [4]")

        # Link counts and both sides of each occurrence are optional in v1.
        links.update(before_count=None, destinations=[group])
        group["occurrences"] = [
            dict(kind="kept", before=None, after=None, summary=""),
            dict(kind="kept", before=removed["before"], after=None, summary=""),
            dict(kind="added", before=side("FL", 3, 4), after=None, summary=""),
            dict(kind="kept", before=None, after=side("FC", 5, 6), summary=""),
        ]
        sparse = reconcile([], [sample], french)
        self.assertNotIn("none", sparse[0].search)
        self.assertNotIn("total", sparse[0].search)
        self.assertEqual([item[1] for item in next(link_groups(french, links))[2]],
                         ["Droite (FR)", "Gauche (FL)", "FC"])

    def test_same_reception_can_amend_one_opening_without_affecting_another(self):
        other = event(52, 1)
        rows = reconcile([], [event(52, fields=(1, 2)), other], french)
        fresh = reconcile(rows, [event(52, fields=(2,), text="Ceiling"), other], french)
        self.assertIs(fresh[1], rows[1])
        self.assertIsNot(fresh[0], rows[0])
        page = Page(category=1, selected=(52, 11))
        shown = page.matching(fresh)[2]
        self.assertEqual(shown, fresh[1:])
        self.assertIsNone(page.selection(shown, fresh, False))
        self.assertEqual(page.selection(shown, fresh, True), 0)
        self.assertIsNone(page.selection(shown, shown, True))
        page.category = 0
        page.oldest_first = True
        self.assertEqual(page.selection(page.matching(fresh)[2], fresh, False), 1)

    def test_multi_channel_summary_includes_late_changes(self):
        rows = [
            ["Rang 1", "0×", "0×"],
            ["Rang 2", "1×", "1×"],
            ["Rang 3", "0×", "0×"],
            ["Rang 4", "1×", "0,5×"],
        ]
        self.assertEqual(channel_summary(rows, french), "Rang 4 1× → 0,5× · …")
        self.assertEqual(channel_summary(rows[:3], french), "Rang 1 0× · Rang 2 1× · …")
        rows[0][1] = "—"
        rows[2][2] = "—"
        self.assertEqual(channel_summary(rows, french), "Rang 1 0× · Rang 3 0× (avant) · …")

    def test_compact_captions_preserve_tracking_and_search(self):
        sample = event(52, fields=(1, 2, 4, 5))
        channels = [["Gauche", "0×", "1×"], ["Droite", "1×", "0×"]]
        sample["record"]["comparison"] = dict(
            main=["Gain et plafond à 0×", "Sourdine activée"],
            notes=[{"channels": channels}],
            mute_text="En sourdine",
            pairs=[{"setting": k} for k in ("gain", "ceiling", "mute")],
            channels=None,
        )
        rows = reconcile([], [sample], french)
        suffix = "\nGauche 0× → 1× · Droite 1× → 0×"
        self.assertEqual(rows[0].regular, "Gain et plafond à 0× · Sourdine activée" + suffix)
        self.assertEqual(rows[0].compact, "Gain et plafond à 0× · En sourdine" + suffix)
        for phrase in ("En sourdine", "Sourdine activée", "Droite 1× → 0×"):
            self.assertEqual(Page(query=phrase).matching(rows)[2], rows)

        order = event(48, fields=(6,))
        title = "Les niveaux changent de côté"
        order["record"]["comparison"] = dict(
            main=[title],
            notes=[{"channels": channels}],
            pairs=[],
            channels=dict(order={"same_sides": False}, title=title, rows=channels),
        )
        row = reconcile([], [order], french)[0]
        self.assertEqual(row.compact, title + "\nGauche 1× · Droite 0×")
        order["record"]["filters"][6] = True
        order["record"]["comparison"]["notes"].append("Suivi interrompu · Gain")
        row = reconcile([], [order], french)[0]
        self.assertIsNone(row.compact)
        self.assertIn("Suivi interrompu · Gain", row.regular)


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class HistoryWidgetTests(unittest.TestCase):
    def setUp(self):
        from frontend.common import Adw
        from frontend.history import History

        Adw.init()
        app = SimpleNamespace(root=Adw.ToolbarView(), tr=Translator("en"))
        self.root = app.root
        self.history = History(app)
        app.root.set_content(self.history.root)
        self.addCleanup(app.root.set_content, None)

    def update(self, *events):
        self.history.update(
            {
                "snapshot": {"history": [imported()]},
                "recent": list(events),
                "history_failed": False,
            }
        )

    def test_link_repair_replaces_open_disclosure_then_withdrawal_clears_it(self):
        from frontend.common import Adw, GLib, selection_bounds

        h = self.history
        other = event(304, 1, fields=(3,), text="Other")
        window = Adw.Window(content=self.root, default_width=900, default_height=300)
        self.addCleanup(window.destroy)

        def settle():
            loop = GLib.MainLoop()
            GLib.timeout_add(100, loop.quit)
            loop.run()

        def change(end):
            row = event(304, fields=(3,), text="Links")
            removed = dict(kind="removed", before=side("FL", 1, 2, "active", "Active"),
                           after=None, summary="FL removed · Active")
            group = dict(id=[1, 40, 1], before="Logical output · USB", after=None,
                         occurrences=[removed])
            row["record"]["links"].update(
                kind="change", before_count=1, after_count=0, interrupted_at=301, resumed_at=end,
                destinations=[group],
            )
            return row

        def select_ports():
            ports = next(w for w in labels(h.display.technical.get_child())
                         if w.get_name() == "history-link-ports")
            self.assertTrue(ports.grab_focus())
            ports.select_region(1, 6)
            settle()
            self.assertIs(window.get_focus(), ports)
            self.assertEqual(selection_bounds(ports), (1, 6))

        self.update(change(302), other)
        h.buttons[3].set_active(True)
        h.display.technical.set_expanded(True)
        window.present()
        settle()
        for end in (303, None):
            if end:
                select_ports()
            else:
                self.assertTrue(h.buttons[3].grab_focus())
            adjustment = h.reading.get_vadjustment()
            adjustment.set_value(35)
            self.assertEqual(adjustment.get_value(), 35)
            self.update(change(end), other)
            settle()
            self.assertIs(window.get_focus(), h.display.technical if end else h.buttons[3])
            self.assertEqual(adjustment.get_value(), 35)
            self.assertEqual(h.page.selected, (304, 11))
            self.assertTrue(h.display.technical.get_expanded())
            facts = list(labels(h.display.technical.get_child()))
            self.assertFalse(any(selection_bounds(w) for w in facts))
            text = [w.get_text() for w in facts]
            self.assertEqual(text[:4], ["No. 304", "Event reading", "Event date", "January 1, 2026"])
            self.assertEqual(text[-3:], ["Playback ports → destination ports",
                                         "Removed · FL [1] → FL [2]",
                                         "Port numbers apply only to this comparison."])
            self.assertEqual(text[4:-3], ["Observation interrupted at 301"] +
                             (["Resumed at 303"] if end else []))
            self.assertNotIn("resumed at 302", h.shown[0].search)
            self.assertEqual("resumed at 303" in h.shown[0].search, end is not None)
            self.assertEqual(h.buttons[3].get_label(), "Links  2")
        repaired = change(304)
        repaired["record"]["links"].update(kind="resumed", before_count=None, destinations=[])
        select_ports()
        self.update(repaired, other)
        settle()
        self.assertIs(window.get_focus(), h.display.technical)
        self.assertFalse(any(selection_bounds(w) for w in labels(h.display.technical.get_child())))
        self.assertEqual(h.page.selected, (304, 11))
        body = [w.get_text() for w in labels(h.display.body)]
        self.assertNotIn("Observed at resumption · 0", body)
        self.assertIn("Link tracking resumed", body)
        self.assertEqual(Page(query="Observed at resumption · 0").matching(h.recent)[2], h.shown[:1])
        self.assertIn("No visible links", body)
        self.assertNotIn("After resumption", body)
        self.assertTrue(h.display.technical.get_expanded())
        partial = change(305)
        partial["record"]["links"]["before_count"] = None
        self.update(partial, other)
        text = [w.get_text() for w in labels(h.display.body)]
        self.assertNotIn("None", text)
        self.assertNotIn("Total", text)
        self.assertIn("No visible links", text)

        self.check_parallel_states(other)
        self.update(other)
        self.assertIsNone(h.display.technical.get_child())
        self.assertIsNone(h.list.get_selected_row())
        self.assertFalse(h.inspector.get_visible())
        self.assertTrue(h.prompt.get_visible())
        self.assertEqual(h.summary.get_text(), "Selection unavailable. Select a row.")
        self.assertEqual(h.buttons[3].get_label(), "Links  1")
        h.list.select_row(h.list.get_row_at_index(0))
        self.assertEqual(h.page.selected, (304, 1))
        self.assertTrue(h.inspector.get_visible())
        body = [w.get_text() for w in labels(h.display.body)]
        self.assertIn("The complete set of links is unknown.", body)
        self.assertNotIn("No visible links", body)

    def check_parallel_states(self, other):
        h = self.history
        active = side("FL", 1, 2, "active", "Active")
        paused = side("FL", 3, 4, "paused", "Paused")
        for resumed in (True, False):
            first = dict(kind="observed", before=None, after=active, summary="FL observed · Active")
            second = dict(kind="observed", before=None, after=paused, summary="FL observed · Paused")
            name = "Logical output · USB"
            group = dict(id=[1, 40, 1], before=None, after=name, occurrences=[first, second])
            row = event(304, fields=(3,), text="Links")
            links = row["record"]["links"]
            links.update(kind="resumed", interrupted_at=301, resumed_at=304, after_count=2,
                         destinations=[group])
            if not resumed:
                links.update(kind="change", resumed_at=302, before_count=2, after_count=3)
                group["before"] = name
                first.update(kind="kept", before=active, summary="FL kept · Active")
                second.update(kind="kept", before=side("FL", 3, 4, "active", "Active"),
                              summary="FL kept · Active → Paused")
                group["occurrences"].insert(0, dict(
                    kind="added", before=None, after=side("FR", 5, 6, "active", "Active"),
                    summary="FR added · Active",
                ))
            self.update(row, other)
            port_labels = [w for w in labels(h.display.technical.get_child())
                           if w.get_name() == "history-link-ports"]
            ports = [w.get_text() for w in port_labels]
            expected = (["Observed · FL [1] → FL [2] · Active",
                         "Observed · FL [3] → FL [4] · Paused"] if resumed else
                        ["Added · FR [5] → FR [6]", "Kept · FL [1] → FL [2] · Active",
                         "Kept · FL [3] → FL [4] · Active → Paused"])
            self.assertEqual(ports, expected)
            if resumed:
                self.assertIn("Observed at resumption · 2", [w.get_text() for w in labels(h.display.body)])
            for label, pair in zip(port_labels, expected):
                self.assertTrue(label.get_selectable())
                self.assertEqual(Page(query=pair).matching(h.recent)[2], h.shown[:1])
            for crossed in ("FL [1] → FL [4]", "FL [3] → FL [2]"):
                self.assertFalse(Page(query=crossed).matching(h.recent)[2])
            self.assertFalse(Page(query="FL [1] → FL [2] · Paused").matching(h.recent)[2])
            self.assertTrue(h.display.technical.get_expanded())
            self.assertEqual(h.page.selected, (304, 11))

    def test_journal_scope_restores_window_and_import_independently(self):
        h = self.history
        events = [event(52, 11, fields=(3,)), event(51, 1, fields=(3,))]
        self.update(*events)
        h.search.set_text("#1")
        h.order.emit("clicked")
        h.import_button.set_active(True)
        h.search.set_text("Browser")
        self.assertEqual(h.page.selected, 0)
        self.assertFalse(h.order.get_visible())
        h.navigate({"app_id": 1, "name": "Zen", "opening": 11})
        self.update(event(53, fields=(3,)), *events)
        self.assertEqual(h.page.selected, (53, 11))
        self.assertEqual(h.search.get_text(), "#11")
        self.assertFalse(h.source.get_visible())
        h.navigate({})
        self.assertEqual(h.search.get_text(), "Browser")
        self.assertEqual(h.page.selected, 0)
        h.source.get_first_child().set_active(True)
        self.assertEqual(h.search.get_text(), "#1")
        self.assertEqual(h.page.selected, (51, 1))
        self.assertTrue(h.page.oldest_first)

    def test_only_a_single_tracking_transition_omits_its_subtitle(self):
        def transition(setting, resumed):
            verb = "resumed" if resumed else "interrupted"
            field = dict(id=setting, name=setting, value="1×", unknown="Unknown", mute=None)
            return dict(affected=[setting], fields=[field], resumed=resumed,
                        title=f"{setting} tracking {verb}", note=f"Evidence for {setting}")

        interrupted = transition("gain", False)
        resumed = transition("ceiling", True)
        multiple = dict(resumed, affected=["ceiling", "gain"],
                        fields=resumed["fields"] + interrupted["fields"])
        for filters, transitions, subtitles in (
            ((7,), [interrupted], []),
            ((7,), [resumed], []),
            ((1, 7), [resumed], [resumed["title"]]),
            ((7,), [interrupted, resumed], [interrupted["title"], resumed["title"]]),
            ((7,), [multiple], ["Tracking resumed for 2 settings"]),
        ):
            with self.subTest(filters=filters, subtitles=subtitles):
                row = event(52, fields=filters)
                gain = dict(name="Gain", setting="gain", values=[2, 3])
                gain.update({"from": "2×", "to": "3×"})
                row["record"]["comparison"] = dict(
                    title="Main title", pairs=[gain] if 1 in filters else [], main=["Change"],
                    channels=None, positions=None, notes=[], tracking=transitions, explanation="",
                    identical_fields=[], missing_fields=[], baseline_fields=[],
                    receipt=dict(previous=51, event=52, connection=1, date="January 1, 2026",
                                 supplemental=[], gap=False),
                )
                self.update(row)
                body = [w.get_text() for w in labels(self.history.display.body)]
                self.assertIn("Main title", body)
                self.assertEqual([text for text in body if "tracking" in text.lower()], subtitles)
                for item in transitions:
                    self.assertIn(item["note"], body)
                self.assertIn("Unknown", body)
                self.assertIn("1×", body)

    def test_hidden_withdrawal_clears_details_without_selecting_a_neighbour(self):
        from frontend.window import Panel, GLib

        panel = Panel(None, "en", False, lambda request: False)
        self.addCleanup(panel.window.destroy)
        panel.window.present()
        panel.navigate("history")
        frame = dict(
            snapshot=dict(history=[], freshness="current", profiles=[]),
            recent=[stereo(), event(111, 1, fields=(3,))], history_failed=False,
            saves=0, save_error=None, warnings="", profile_diagnostic=None,
            profile_warning=False, status_text="Ready", status_detail="",
            scanning=False, scan_status="Last complete scan",
        )
        panel.update(frame)
        history = panel.pages["history"]
        history.display.technical.set_expanded(True)
        self.assertEqual(history.page.selected, (111, 5))
        panel.navigate("profiles")
        panel.update(frame)
        refresh = panel.pages["profiles"].refresh
        self.assertTrue(refresh.grab_focus())
        panel.update(dict(frame, recent=frame["recent"][1:]))
        self.assertIsNone(history.list.get_selected_row())
        self.assertIsNone(history.display.technical.get_child())
        self.assertFalse(history.inspector.get_visible())
        self.assertIs(panel.window.get_focus(), refresh)
        panel.navigate("history")
        panel.update(dict(frame, recent=[event(112, 5, fields=(3,)), frame["recent"][1]]))
        loop = GLib.MainLoop()
        GLib.timeout_add(100, loop.quit)
        loop.run()
        self.assertIsNone(history.list.get_selected_row())
        self.assertFalse(history.inspector.get_visible())
        self.assertEqual(history.summary.get_text(), "Selection unavailable. Select a row.")

    def test_mute_and_tracking_ignore_translated_labels(self):
        from frontend.common import Gtk
        from frontend.history_inspector import _Matrix, _single, _tracking

        mute = dict(id="mute", name="Silenced?", value="Off", mute=True, unknown="???")
        grid = _Matrix(french, Gtk.Box())
        for enabled, icon in [(True, "audio-volume-muted-symbolic"),
                              (False, "audio-volume-high-symbolic"),
                              (None, "dialog-question-symbolic")]:
            _single(grid, dict(mute, mute=enabled), enabled is None)
            line = grid.grid.get_last_child()
            self.assertEqual(line.has_css_class("vs-h-muted"), bool(enabled))
            self.assertEqual(line.get_last_child().get_first_child().get_icon_name(), icon)
        _single(grid, dict(mute, id="gain", name="Mute", mute=None), False)
        self.assertIsInstance(grid.grid.get_last_child().get_first_child(), Gtk.Label)
        self.assertIsInstance(grid.grid.get_last_child().get_last_child().get_first_child(), Gtk.Label)

        channels = dict(id="channels", name="Mute", value="0×", mute=None, unknown="…")
        for resumed in (True, False):
            grid = _Matrix(french, Gtk.Box())
            body = grid.grid
            _tracking(
                french,
                grid,
                dict(
                    affected=["mute", "channels"], fields=[mute, channels], resumed=resumed, note=""
                ),
            )
            action = "repris" if resumed else "interrompu"
            self.assertEqual(body.get_first_child().get_text(), f"Suivi {action} pour 2 réglages")
            last = body.get_last_child()
            for row, field in [(last, channels), (last.get_prev_sibling(), mute)]:
                known, unknown = (14, 6) if resumed else (6, 14)
                self.assertEqual(next(labels(row.get_child_at(known, 0))).get_text(), field["value"])
                missing = next(labels(row.get_child_at(unknown, 0)))
                self.assertEqual(missing.get_text(), field["unknown"])
                self.assertTrue(missing.has_css_class("vs-h-missing"))
                self.assertTrue(row.has_css_class("vs-h-change"))

    def test_theme_keeps_filtered_row_and_disclosure(self):
        from frontend.common import Adw, GLib, panel_style, selection_bounds, set_demo_style
        from frontend.history import History

        h = self.history = History(SimpleNamespace(root=self.root, tr=french))
        self.root.set_content(h.root)
        panel_style(self.root)
        window = Adw.Window(content=self.root, default_width=930, default_height=620)
        self.addCleanup(window.destroy)
        window.present()

        def settle():
            loop = GLib.MainLoop()
            GLib.timeout_add(100, loop.quit)
            loop.run()

        for journal in (False, True):
            if journal:
                h.navigate(dict(app_id=1, name="Zen", opening=5))
            sample = stereo()
            self.update(event(112, 51, fields=(3,)), event(112, 5, fields=(3,)), sample)
            h.search.set_text("#5")
            h.buttons[3].set_active(True)
            self.assertEqual(len(h.shown), 2)
            row = h.list.get_row_at_index(1)
            h.list.select_row(row)
            child = row.get_child()
            h.display.technical.set_expanded(False)
            settle()
            facts = list(labels(h.display.body))
            shown = [w.get_text() for w in facts if w.get_mapped()]
            wide = shown[3] == "Avant"
            self.assertEqual(shown, [
                "Zen  ·  Flux #5", "1 liaison ajoutée", "Liaisons visibles",
                *(["Avant", "Après", "Total", "1", "2"] if wide
                  else ["Total", "Avant", "1", "Après", "2"]),
                "Sortie logique · USB Audio Speakers", "Droite (FR)",
                *(["Absente", "Ajoutée · État inconnu"] if wide
                  else ["Avant", "Absente", "Après", "Ajoutée · État inconnu"]),
                "Gauche (FL)", "Conservée · État inconnu",
            ])
            self.assertTrue(all(w.get_selectable() for w in facts
                                if w.get_name().startswith("history-link-")))
            self.assertEqual(h.display.technical.get_label(), "Détails de réception")
            details = h.display.technical.get_child()
            h.display.technical.set_expanded(True)
            settle()
            fields = list(labels(details))
            self.assertEqual([w.get_text() for w in fields], [
                "Nº 111", "Relevé de l’événement", "Date de l’événement", "29 décembre 2026",
                "Ports du flux → ports de la sortie",
                "Ajoutée · FR [3] → FR [4]", "Conservée · FL [1] → FL [2]",
                "Les numéros de ports sont propres à cette comparaison.",
            ])
            self.assertTrue(all(w.get_selectable() for w in fields))
            port = next(w for w in fields if w.get_name() == "history-link-ports")
            port.grab_focus()
            start = port.get_text().index("FR") + 1
            port.select_region(start, start + 5)
            for width in (620, 360, 930):
                window.set_default_size(width, 620)
                settle()
                self.assertIs(window.get_focus(), port)
                self.assertEqual(selection_bounds(port), (start, start + 5))
                self.assertEqual(h.page.selected, (111, 5))
                if width == 360:
                    self.assertIn("Avant", [w.get_text() for w in facts if w.get_mapped()])
            self.update(event(113, 5, fields=(3,)), event(112, 5, fields=(3,)), sample)
            settle()
            self.assertIs(window.get_focus(), port)
            self.assertEqual(selection_bounds(port), (start, start + 5))
            for style in ("terminal", "standard"):
                set_demo_style(self.root, style)
                for palette in ("vs-light", "vs-dark"):
                    self.root.remove_css_class("vs-light" if palette == "vs-dark" else "vs-dark")
                    self.root.add_css_class(palette)
                    self.root.add_css_class("vs-high-contrast")
                    settle()
                    self.root.remove_css_class("vs-high-contrast")
                    settle()
                    self.assertIs(h.list.get_selected_row(), row)
                    self.assertIs(row.get_child(), child)
                    self.assertEqual(h.page.selected, (111, 5))
                    self.assertEqual((h.page.category, h.page.query), (3, "#5"))
                    self.assertTrue(h.display.technical.get_expanded())
                    self.assertIs(h.display.technical.get_child(), details)
                    self.assertEqual(list(labels(h.display.body)), facts)
                    self.assertIs(window.get_focus(), port)
                    self.assertEqual(selection_bounds(port), (start, start + 5))

            self.update(stereo(replacement=True))
            body = list(labels(h.display.body))
            self.assertIn("La liaison change de port", [w.get_text() for w in body])
            total = next(w for w in body if w.get_name() == "history-link-total")
            self.assertFalse(total.get_parent().has_css_class("vs-h-change"))
            self.assertEqual([w.get_text() for w in body if w.get_name() in
                              ("history-link-added", "history-link-removed")],
                             ["FL [1] → FL [3]", "FL [1] → FL [2]"])
            self.assertEqual([w.get_text() for w in labels(h.display.technical.get_child())
                              if w.get_name() == "history-link-ports"], [
                "Ajoutée · FL [1] → FL [3]", "Retirée · FL [1] → FL [2]",
            ])
            for term in ("retirée · fl [1] → fl [2]", "Liaisons · 1 → 1 · Ports modifiés",
                         "La liaison change de port", "Réception 111 · 29 décembre 2026 · 12:30:01"):
                h.search.set_text(term)
                self.assertEqual(len(h.shown), 1)
            h.search.set_text("fr ajoutée")
            self.assertFalse(h.shown)

    def test_comparison_gauges_share_scale_and_style(self):
        from unittest.mock import patch
        from frontend import history_inspector
        from frontend.common import Adw, GLib, Gtk, draw_gain, panel_style, set_demo_style

        panel_style(self.root)
        window = Adw.Window(content=self.root, default_width=920, default_height=600)
        self.addCleanup(window.destroy)

        def settle(stacked=None):
            # The split can already be narrow while the comparison grid
            # still has its old columns. Wait for the captions to switch,
            # then for two matching allocations after the idle reflow.
            loop = GLib.MainLoop()
            previous = None
            ready = False

            def tick(*_):
                nonlocal previous, ready
                if stacked is not None:
                    captions = any(w.get_mapped() and w.has_css_class("caption")
                                   and w.get_text() == "Before" for w in labels(body))
                    if self.history.split.get_collapsed() != stacked or captions != stacked:
                        previous = None
                        return True
                current = body.get_width(), tuple(widths(body))
                ready = current == previous and current[0] > 0 and all(current[1])
                previous = current
                if ready:
                    loop.quit()
                return not ready

            handle = window.add_tick_callback(tick)
            timeout = GLib.timeout_add(3000, loop.quit)
            loop.run()
            if ready:
                GLib.source_remove(timeout)
            else:
                window.remove_tick_callback(handle)
                self.fail(f"Comparison did not settle: stacked={stacked}, allocation={previous}")

        def widths(widget):
            if widget.has_css_class("vs-h-track"):
                yield widget.get_first_child().get_width()
            child = widget.get_first_child()
            while child:
                yield from widths(child)
                child = child.get_next_sibling()

        sample = event(52, fields=(1, 4, 5))
        mute = {"name": "Sourdine", "setting": "mute", "values": [False, True],
                "from": "Désactivée", "to": "Activée"}
        gain = {"name": "Gain", "setting": "gain", "values": [2, 3], "from": "2×", "to": "3×"}
        comparison = dict(
            title="3 settings changed together", main=["Gain 2× → 3×"], notes=[],
            pairs=[gain, mute],
            channels=dict(order=None, by_side=True, trends=["same", "down"],
                          rows=[["Left", "1×", "1×"], ["Right", "1×", "0.5×"]],
                          levels=[[1, 1], [1, 0.5]]),
            positions=None, explanation="", tracking=[], baseline_fields=[],
            identical_fields=[], missing_fields=[],
            receipt=dict(previous=41, event=52, connection=2, date="January 1, 2026",
                         supplemental=[], gap=True),
        )
        sample["record"]["comparison"] = comparison
        self.update(sample)
        window.present()
        body = self.history.display.body
        for style in ("standard", "terminal"):
            with patch.object(history_inspector, "draw_gain", wraps=draw_gain) as draw:
                set_demo_style(self.root, style)
                settle()
            scales = {(call.args[3], call.kwargs["maximum"]) for call in draw.call_args_list}
            self.assertEqual(scales, {(2, 3), (3, 3), (1, 1.5), (0.5, 1.5)})
            for call in draw.call_args_list:
                self.assertEqual(call.args[7] is not None, style == "terminal")
                self.assertGreaterEqual(call.args[2], 20)

        # At a narrow width a shared channel must track the full width
        # of each stacked value. Otherwise a lower level can look longer.
        settings = Gtk.Settings.get_default()
        font = settings.get_property("gtk-font-name")
        self.addCleanup(settings.set_property, "gtk-font-name", font)
        settings.set_property("gtk-font-name", "Adwaita Sans 17")
        window.set_default_size(360, 720)
        self.history.split.set_show_content(True)
        settle(stacked=True)
        narrow = list(widths(body))
        self.assertEqual(len(narrow), 5)
        self.assertGreater(min(narrow), body.get_width() // 2)
        self.assertEqual(min(narrow), max(narrow))
        settings.set_property("gtk-font-name", font)
        window.set_default_size(1190, 720)
        settle(stacked=False)
        wide = list(widths(body))
        self.assertLess(max(wide), body.get_width() // 2)
        # GtkGrid distributes the remainder by whole pixels per column.
        self.assertLessEqual(max(wide) - min(wide), 7)

        sample = event(52, fields=(5,))
        sample["record"]["comparison"] = dict(comparison, title="Levels by side",
                                               main=["Levels by side"], pairs=[])
        self.update(sample)
        self.assertIn("Right · Level fell", [w.get_text() for w in labels(body)])
        self.assertTrue(Page(query="right · level fell").matching(self.history.recent)[2])

        permutation = event(52, fields=(4, 6))
        order = dict(before=[[0, 1], [1, 0.5]], after=[[1, 0.5], [0, 1]], same_sides=True)
        channels = dict(order=order, by_side=True, trends=["same", "same"],
                        rows=[["Left", "1×", "1×"], ["Right", "0.5×", "0.5×"]],
                        levels=[[1, 1], [0.5, 0.5]])
        permutation["record"].update(order_by_rank=False, comparison=dict(
            comparison, title="2 settings changed together", main=["Mute turned on"],
            pairs=[mute], channels=channels, positions=["FL · FR", "FR · FL"],
        ))
        self.update(permutation)
        for width, size in ((360, "Adwaita Sans 17"), (1190, font)):
            settings.set_property("gtk-font-name", size)
            window.set_default_size(width, 720)
            settle(stacked=width == 360)
            text = [w.get_text() for w in labels(body) if w.get_mapped()]
            after_heading = text[text.index("Received order · by side") + 1:]
            self.assertEqual([t for t in after_heading if t in ("Before", "After")],
                             ["Before", "After"] if width == 360 else [])

        # Diagram ranks, trends and levels need not cover the same rows.
        sparse = event(52, fields=(4, 6))
        sparse["record"].update(order_by_rank=False, comparison=dict(
            comparison, pairs=[mute], channels=dict(
                channels, order=dict(order, same_sides=False, after=[[2, 1], [0, 1]]),
                trends=["same"], levels=[],
            ),
        ))
        self.update(sparse)
        text = [w.get_text() for w in labels(body)]
        self.assertIn("1×  Left", text)
        self.assertIn("Same", text)
        self.assertIn("Right", text)
        self.assertEqual(list(widths(body)), [])

    def test_mixed_event_expiry_replaces_facts_and_filter_counts(self):
        from frontend.common import Adw, GLib, Gtk

        def labels(widget):
            if isinstance(widget, Gtk.Label):
                yield widget.get_text()
            child = widget.get_first_child()
            while child:
                yield from labels(child)
                child = child.get_next_sibling()

        def change(expired):
            sample = event(52, fields=(2,) if expired else (1, 2), text="Ceiling")
            pairs = [
                {"name": "Gain", "setting": "gain", "from": "1×", "to": "0×", "values": [1, 0]},
                {
                    "name": "Ceiling",
                    "setting": "ceiling",
                    "from": "10×",
                    "to": "0.5×",
                    "values": None,
                },
            ]
            extra = [{"name": "Gain", "previous": "1×", "event": "0×"}]
            sample["record"]["comparison"] = dict(
                title="Ceiling fell" if expired else "2 settings changed together",
                pairs=pairs[1:] if expired else pairs,
                channels=None,
                positions=None,
                main=["Ceiling 10× → 0.5×"] if expired else ["Gain 1× → 0×", "Ceiling 10× → 0.5×"],
                notes=[],
                explanation="",
                identical_fields=[],
                missing_fields=[],
                baseline_fields=[],
                tracking=[],
                receipt=dict(
                    previous=51,
                    event=52,
                    connection=1,
                    date="January 1, 2026",
                    supplemental=extra if expired else [],
                    gap=False,
                ),
            )
            return sample

        h = self.history
        self.update(change(False))
        h.display.technical.set_expanded(True)
        self.assertIn("Gain", list(labels(h.display.body)))
        self.assertNotIn("Gain", list(labels(h.display.technical.get_child())))
        self.update(change(True))
        self.assertEqual(h.page.selected, (52, 11))
        self.assertNotIn("Gain", list(labels(h.display.body)))
        self.assertIn("Gain", list(labels(h.display.technical.get_child())))
        self.assertEqual(h.buttons[1].get_label(), "Gain  0")
        self.assertFalse(h.buttons[1].get_sensitive())
        self.assertNotIn("gain", h.shown[0].search)
        self.update(change(False))
        h.buttons[1].set_active(True)
        self.update(change(True))
        self.assertFalse(h.shown)
        self.assertFalse(h.inspector.get_visible())
        self.assertIsNone(h.display.technical.get_child())
        h.buttons[2].set_active(True)
        self.assertTrue(h.inspector.get_visible())
        self.assertEqual(h.page.selected, (52, 11))

        # Measure the same retained ceiling event after each grid has been
        # allocated. Its labels must not depend on which filter was used.
        window = Adw.Window(content=self.root, default_width=1050, default_height=640)
        self.addCleanup(window.destroy)
        window.present()
        self.update(change(True), event(51, fields=(3,)))
        for width in (1050, 480, 1050):
            window.set_default_size(width, 640)
            expected = None
            for category in (2, 0, 2):
                h.buttons[category].set_active(True)
                if not category:
                    h.list.select_row(h.list.get_row_at_index(1))
                    h.list.select_row(h.list.get_row_at_index(0))
                h.split.set_show_content(True)
                loop = GLib.MainLoop()
                GLib.timeout_add(130, loop.quit)
                loop.run()
                self.assertEqual(h.page.selected, (52, 11))
                self.assertTrue(h.display.technical.get_expanded())
                self.assertTrue(h.display.body.get_mapped())
                actual = h.display.body.get_width(), list(labels(h.display.body))
                self.assertGreater(actual[0], 0)
                self.assertIn("Ceiling fell", actual[1])
                if expected is not None:
                    self.assertEqual(actual, expected)
                expected = actual


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class JournalRestartTests(unittest.TestCase):
    def test_later_preserves_zen_selection_and_restart_warns_even_when_filtered(self):
        from frontend.protocol import Session
        from frontend.window import Adw, GLib, Panel

        Adw.init()
        requests = []
        panel = Panel(None, "en", False, lambda request: session.send(request))
        session = Session(panel, SimpleNamespace(send=requests.append))
        self.addCleanup(panel.window.destroy)
        panel.window.present()
        panel.navigate("history", app_id=1, name="Zen", opening=11)
        frame = dict(
            snapshot={"history": [imported()]}, recent=[event(291), event(290)],
            history_failed=False, saves=0, save_error=None, warnings="", profile_diagnostic=None,
            profile_warning=False, status_text="Ready", status_detail="",
        )
        panel.update(frame)
        history = panel.pages["history"]
        history.buttons[1].set_active(True)
        history.list.select_row(history.list.get_row_at_index(1))
        panel.dialogs.open("preferences")
        row, ids = panel.dialogs.rows["language"]

        def choose(code, effective):
            row.set_selected(ids.index(code))
            self.assertIsNone(panel.dialogs.restart_dialog)
            session.receive(requests.pop(), dict(lang="en", demo=False, next_lang=effective,
                            quit=False, ok=True, update=None, pending=False, error=None))
            return panel.dialogs.restart_dialog

        alert = choose("fr", "fr")
        self.assertIn("journal", alert.get_body())
        panel.update(dict(frame, recent=[event(292), *frame["recent"]]))
        alert.close()
        loop = GLib.MainLoop()
        GLib.timeout_add(400, loop.quit)
        loop.run()
        self.assertEqual(panel.page, "history")
        self.assertEqual(history.search.get_text(), "#11")
        self.assertEqual(history.page.category, 1)
        self.assertEqual(history.page.selected, (290, 11))
        self.assertEqual(panel.preferences.confirmed.language, "fr")
        self.assertEqual(panel.lang, "en")
        self.assertFalse(requests)
        self.assertIsNone(choose("system", "en"))
        history.search.set_text("#999")
        self.assertFalse(history.shown)
        alert = choose("fr", "fr")
        self.assertIn("journal", alert.get_body())
        # A warning counts only once the dialog has painted it.
        loop = GLib.MainLoop()
        GLib.timeout_add(400, loop.quit)
        loop.run()
        self.assertTrue(alert.get_mapped())
        alert.emit("response", "restart")
        self.assertEqual(requests, [dict(v=1, op="restart", warned=True)])
