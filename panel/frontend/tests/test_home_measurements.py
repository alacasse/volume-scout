"""Synthetic playback summaries and selection anchors, independent of GTK."""

import unittest

from frontend.home_measurements import highlights, layout
from frontend.home_selection import selection_offsets
from frontend.i18n import Translator


class HighlightTests(unittest.TestCase):
    def test_fourth_playback_and_first_seen_combinations(self):
        tr = Translator("fr")
        ids = [7, 21, 39, 40, 46, 51, 58]
        entries = [
            dict(id=58, facts=["en sourdine", "plafond 0×"]),
            dict(id=39, facts=["gain 0×"]),
            dict(id=51, facts=["en sourdine"]),
            dict(id=40, facts=["en sourdine", "plafond 0×"]),
            dict(id=46, facts=["gain 0×"]),
        ]
        self.assertEqual(highlights([], ids, tr), "")
        for length in range(1, 4):
            self.assertEqual(highlights(entries, ids[:length], tr), "")
        first = "Repères  ·  #40\u00a0en sourdine, plafond 0×"
        self.assertEqual(highlights(entries, ids[:4], tr), first)
        self.assertEqual(
            highlights(entries, ids, tr),
            "Repères  ·  #40, #58\u00a0en sourdine, plafond 0×"
            "  ·  #46\u00a0gain 0×  ·  #51\u00a0en sourdine",
        )
        self.assertEqual(
            highlights(entries, ids[::-1], tr), first + "  ·  #39\u00a0gain 0×"
        )

    def test_only_last_playback_adds_a_zero_ceiling(self):
        tr = Translator("en")
        ids = list(range(1, 101))
        entries = [dict(id=i, facts=["gain 0×"]) for i in reversed(ids[3:])]
        self.assertEqual(highlights(entries, ids, tr), "Highlights  ·  #4, #5, +95\u00a0gain 0×")
        entries[0]["facts"].append("ceiling 0×")
        self.assertEqual(
            highlights(entries, ids, tr),
            "Highlights  ·  #4, #5, +94\u00a0gain 0×  ·  #100\u00a0gain 0×, ceiling 0×",
        )

    def test_missing_order_and_unclassified_rows_stay_visible(self):
        group = dict(
            measurements=[dict(id=i, facts=[{}] * 8) for i in (3, 2, 1)],
            orders=[[[1, 3, 2, 9], [9, 2, 3, 1]]],
            identical=[[1, 3]],
        )
        self.assertEqual(layout(group, 3, 0, True, True, True), ([[3], [2]], 0, 1, 1))
        self.assertEqual(layout(group, 9, 1, True, True, True), ([[1, 3], [2]], 0, 0, 0))


class SelectionTests(unittest.TestCase):
    def assert_selection(self, old, new, start, expected, text, *, report=False):
        for direction in (1, -1):
            offsets = (start, start + len(text))[::direction]
            result = selection_offsets(old, new, *offsets, report=report)
            self.assertEqual(result, (expected, expected + len(text))[::direction])
            self.assertEqual(new[min(result):max(result)], text)

    def test_repeated_gain_at_each_end(self):
        gain = "gain 0×"
        entries = [dict(id=25, facts=[gain]), dict(id=26, facts=[gain, "ceiling 0×"])]

        def banner():
            return highlights(entries, [13, 14, 15, 25, 26], Translator("en"))

        before = banner()
        entries[1]["facts"].insert(0, "muted")
        middle = banner()
        self.assert_selection(before, middle, before.index(gain), middle.index(gain), gain)
        entries[0]["facts"].insert(0, "muted")
        after = banner()
        self.assert_selection(middle, after, middle.rindex(gain), middle.rindex(gain) + 7, gain)

    def test_repeated_channel_line_between_changing_ceilings(self):
        line = "Canaux  1 · 1"

        def report(ceiling):
            return f"Plafond {ceiling}\n{line}\nDernière mesure\n{line}\nDernier plafond {ceiling}"

        old, new = report("10×"), report("0,75×")
        start = old.rindex(line)
        self.assert_selection(old, new, start, start + 2, line, report=True)
        self.assert_selection(old, new, start + 8, start + 10, "1 · 1", report=True)
        self.assertIsNone(selection_offsets(old, new, start, start + len(line)))
        for changed in ("\n" + new, new.replace("\nCanaux", "\n Canaux")):
            self.assertIsNone(
                selection_offsets(old, changed, start, start + len(line), report=True)
            )

    def test_unique_selection_moves_and_missing_selection_clears(self):
        self.assert_selection("a 0× b", "éà 0× c", 2, 3, "0×")
        self.assertIsNone(selection_offsets("a 0× b", "a 1× b", 2, 4))
        self.assertIsNone(selection_offsets("a", "abc", 1, 1))
