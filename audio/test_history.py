"""Persistence checks without connecting to the audio server."""

import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from gains import History


class HistoryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name) / "history.json"
        self.history = History(self.path)

    def observe(self, key="application.name:Zen", title="Zen", volume=0.8, mute=False):
        self.history.observe(key, title, volume, mute)

    def test_roundtrip_keeps_inactive_apps_and_latest_values(self):
        self.observe()
        self.observe(volume=0.6, mute=True)
        self.history.save()
        loaded = History(self.path)
        self.assertEqual(
            loaded.known,
            {"application.name:Zen": {"title": "Zen", "volume": 0.6, "mute": True}},
        )

    def test_discoveries_and_updates_preserve_order_after_restart(self):
        keys = [
            "application.name:Zen",
            "application.name:Chromium",
            "application.id:local.codex.playback",
        ]
        for key in keys:
            self.observe(key, key)
        self.observe(keys[0], "Zen updated")
        self.history.save()
        self.assertEqual(list(History(self.path).known), keys)

    def test_forgotten_app_ignores_saved_profile_but_returns_when_live(self):
        zen = "application.name:Zen"
        chromium = "application.name:Chromium"
        self.observe()
        self.observe(chromium, "Chromium", volume=0.4)
        self.history.forget(zen)
        self.history.save()
        self.history = History(self.path)
        self.history.observe(zen, "Zen", 1.0, False, live=False)
        self.assertNotIn(zen, self.history.known)
        self.assertIn(zen, self.history.forgotten)
        self.history.save()
        self.history = History(self.path)
        self.assertNotIn(zen, self.history.known)
        self.history.observe(zen, "Zen", 0.6, True, live=True)
        self.assertEqual(list(self.history.known), [chromium, zen])
        self.assertNotIn(zen, self.history.forgotten)
        self.history.save()
        loaded = History(self.path)
        self.assertEqual(
            loaded.known[zen], {"title": "Zen", "volume": 0.6, "mute": True}
        )
        self.assertEqual(
            loaded.known[chromium], {"title": "Chromium", "volume": 0.4, "mute": False}
        )

    def test_chromium_and_codex_are_independent(self):
        chromium = "application.name:Chromium"
        codex = "application.id:local.codex.playback"
        self.observe(chromium, "Chromium")
        self.observe(codex, "Codex")
        self.history.forget(codex)
        self.history.observe(codex, "Codex", 1.0, False, live=False)
        self.assertIn(chromium, self.history.known)
        self.assertNotIn(codex, self.history.known)
        self.observe(codex, "Codex")
        self.assertIn(chromium, self.history.known)
        self.assertIn(codex, self.history.known)

    def test_unchanged_observation_does_not_rewrite_file(self):
        self.observe()
        self.history.save()
        before = self.path.stat().st_mtime_ns
        self.observe()
        self.history.save()
        self.assertEqual(self.path.stat().st_mtime_ns, before)

    def test_save_failure_is_reported_and_can_be_retried(self):
        self.observe()
        with patch("pathlib.Path.mkdir", side_effect=OSError("unwritable")):
            with self.assertRaises(OSError):
                self.history.save()
        self.history.save()
        self.assertIn("application.name:Zen", History(self.path).known)


if __name__ == "__main__":
    unittest.main()
