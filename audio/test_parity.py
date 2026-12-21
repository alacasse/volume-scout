"""Same detached profile set as the Rust domain contracts."""

from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

import gains


class Parity(TestCase):
    def test_reference_rows_and_probe_eligibility(self):
        with TemporaryDirectory() as tmp, patch.object(
            gains, "state_home", return_value=Path(tmp)
        ):
            copy = Path(tmp) / "wireplumber/stream-properties"
            copy.parent.mkdir()
            copy.write_bytes(Path("tests/profiles.txt").read_bytes())
            saved = gains.saved_profiles()
            self.assertEqual(
                [key for key, data in saved.items() if gains.can_probe(key, data)],
                [
                    "application.name:Bell",
                    gains.CODEX,
                    "application.name:Zen",
                    gains.CHROMIUM,
                ],
            )
            panel = SimpleNamespace(
                history=gains.History(None),
                read_only=True,
                manager=None,
                is_probe=lambda _: False,
            )
            streams = [
                (
                    {"application.name": "Bell", "object.serial": serial},
                    {"volume": gain, "mute": True},
                )
                for serial, gain in (("88", 0.5), ("99", 0.125))
            ]
            with patch.object(gains, "streams", return_value=streams), patch.object(
                gains, "prop", dict.get
            ):
                rows = gains.Panel.entries(panel, True)
            self.assertEqual(
                [row[1] for row in rows],
                [
                    "Codex / ChatGPT",
                    "Zen",
                    "Chromium",
                    "Bell",
                    "Bell",
                    "Other",
                    "Surround",
                ],
            )
            self.assertEqual(
                [r[2:4] for r in rows if r[2]], [("88", 0.5), ("99", 0.125)]
            )
            self.assertEqual(
                panel.history.known["application.name:Bell"]["volume"], 0.5
            )
