"""Playback details, using synthetic current measurements in the isolated UI."""

import os
from types import SimpleNamespace
import unittest

from frontend.i18n import Translator


@unittest.skipUnless(os.environ.get("VOLUME_SCOUT_TEST_DISPLAY") == "1", "requires isolated Xvfb")
class DrawerTests(unittest.TestCase):
    def setUp(self):
        from frontend.common import Adw
        from frontend.home_comparison import Row
        from frontend.home_reading import Reading
        from frontend.home_widgets import Columns

        Adw.init()
        app = SimpleNamespace(tr=Translator("fr"))
        self.row = Reading(app, 4, Columns(), None, Row(app, 4, None))
        self.row.arrange(True, False)
        self.row.details.set_active(True)
        self.playback = dict(id=4, gain=0.50001, ceiling=0.999999, mute=False,
                             channels=[0.5, 0], positions=["FR", "FL"])
        self.measurement = dict(
            id=4, gain_text="0,5×", ceiling_text="<1×",
            cells=["0,50001×", "0,999999×", "Non", "0", "0,5", "0,5 · 0", "Droite · Gauche", "?"],
            known=[True] * 7 + [False], channel_detail="Positions · FR · FL",
            coverage_text="Liaisons inconnues", connection_summary="Liaisons inconnues",
            destinations=[], links="Liaisons inconnues",
        )
        self.row.update(self.playback, self.measurement)

    def test_exact_factors_only_when_rounded_in_playbacks(self):
        row = self.row
        self.assertEqual(row.value.get_text(), "0,5×")
        self.assertEqual(row.detail_gain.get_text(), "Gain · 0,50001×")
        self.assertEqual(row.detail_ceiling.get_text(), "Plafond · 0,999999×")
        for field in (row.detail_gain, row.detail_ceiling, row.state, row.destination):
            self.assertTrue(field.get_selectable())
        for wide in (False, True):
            row.arrange(wide, True)
            self.assertFalse(row.mirror_header.get_visible())
            row.arrange(wide, False)
            self.assertTrue(row.mirror_header.get_visible())

        self.playback.update(gain=1.23456789e-8, ceiling=0)
        self.measurement.update(gain_text="1,235e-8×", ceiling_text="0×")
        self.measurement["cells"][:2] = ["0,0000000123456789×", "0×"]
        row.update(self.playback, self.measurement)
        self.assertEqual(row.detail_gain.get_text(), "Gain · 0,0000000123456789×")
        self.assertFalse(row.detail_ceiling.get_visible())
        self.assertTrue(row.ceiling.has_css_class("vs-amber"))
        self.assertFalse(row.value.has_css_class("vs-amber"))

        self.playback.update(gain=0, ceiling=None)
        self.measurement.update(gain_text="0×", ceiling_text="inconnu")
        self.measurement["cells"][:2] = ["0×", "inconnu"]
        row.update(self.playback, self.measurement)
        self.assertFalse(row.mirror_header.get_visible())
        self.assertFalse(row.ceiling.has_css_class("vs-amber"))
        self.assertTrue(row.value.has_css_class("vs-amber"))

    def test_stereo_selection_defers_reflow_in_both_views(self):
        row = self.row
        for comparing, positions in ((False, ["FR", "FL"]), (True, ["4", "3"])):
            row.arrange(True, comparing)
            self.playback["positions"] = positions
            self.measurement["channel_detail"] = "Positions · " + " · ".join(positions)
            row.update(self.playback, self.measurement)
            row.fit_channels(2400)
            self.assertEqual(row.positions.get_text(), self.measurement["channel_detail"])
            self.assertEqual(row.first.text.get_text(), "Gauche · Can. 2 · 0")
            self.assertEqual(row.second.text.get_text(), "Droite · Can. 1 · 0,5")
            self.assertEqual((row.first.level, row.second.level), (0, 0.5))
            self.assertFalse(row.received.get_visible())

            row.first.text.select_region(6, 0)
            row.arrange(False, comparing)
            self.assertTrue(row.fit_channels(120))
            self.assertEqual(row.first.text.get_selection_bounds(), (True, 0, 6))
            self.assertFalse(row.received.get_visible())
            row.first.text.select_region(0, 0)
            self.assertFalse(row.fit_channels(120))
            self.assertEqual(row.first.text.get_text(), "Gauche · Can. 2")
            self.assertEqual(row.second.text.get_text(), "Droite · Can. 1")
            self.assertEqual(row.received.get_text(), "Niveaux reçus  0,5 · 0")
            self.assertTrue(row.received.get_selectable())

            row.received.select_region(0, 7)
            row.arrange(True, comparing)
            row.update(self.playback, self.measurement)
            self.assertTrue(row.fit_channels(2400))
            self.assertTrue(row.received.get_visible())
            self.assertEqual(row.received.get_selection_bounds(), (True, 0, 7))
            row.received.select_region(0, 0)
            self.assertFalse(row.fit_channels(2400))
            self.assertFalse(row.received.get_visible())

    def test_received_order_without_confirmed_stereo(self):
        row = self.row
        self.measurement["known"][3:5] = [False, False]
        self.playback.update(positions=["FR", "UNK"], channels=[0.00005, 0.123456789])
        self.measurement["channel_detail"] = "Positions · FR · UNK"
        self.measurement["cells"][5] = "0,00005 · 0,123456789"
        row.update(self.playback, self.measurement)
        row.fit_channels(2400)
        self.assertEqual(row.first.text.get_text(), "Can. 1 · 0,00005")
        self.assertEqual(row.second.text.get_text(), "Can. 2 · 0,123456789")
        self.assertFalse(row.first.bar.has_css_class("vs-left"))
        self.playback["positions"] = None
        self.measurement["channel_detail"] = "Positions · Inconnues"
        for channels, expected in (
            ([0.5], "0,5"), ([1, 0.5, 0, 0.123456], "1 · 0,5 · 0 · 0,123456"),
            (None, "Canaux inconnus"), ([], "Canaux inconnus"),
        ):
            self.playback["channels"] = channels
            self.measurement["cells"][5] = expected if channels else "Inconnus"
            row.update(self.playback, self.measurement)
            self.assertFalse(row.pair.get_visible())
            self.assertTrue(row.received.get_visible())
            self.assertEqual(row.received.get_text(), expected)
