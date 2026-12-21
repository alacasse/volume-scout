"""Check the source catalog without relying on a previous build or audio server."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import gains


class LocalizationTests(unittest.TestCase):
    def test_gain_uses_numeric_locale_and_preserves_small_values(self):
        with patch("locale.localeconv", return_value={"decimal_point": ","}):
            self.assertEqual(gains.format_gain(0.000061), "0,000061")
            self.assertEqual(gains.format_gain(0.25), "0,25")
            self.assertEqual(gains.format_gain(1), "1")

    @unittest.skipUnless(shutil.which("msgfmt"), "requires GNU gettext")
    def test_language_preferences_and_english_fallback(self):
        source = Path(__file__).resolve().parent.parent / "po/fr.po"
        with tempfile.TemporaryDirectory() as directory:
            catalog = Path(directory) / "fr/LC_MESSAGES/volume-scout.mo"
            catalog.parent.mkdir(parents=True)
            subprocess.run(["msgfmt", "--check", "-o", catalog, source], check=True)
            for languages, expected in (
                (["fr_CA", "fr", "C"], "Remettre à 1"),
                (["de", "fr", "C"], "Remettre à 1"),
                (["en_CA", "en", "fr", "C"], "Reset to 1"),
                (["de", "C"], "Reset to 1"),
                (["C"], "Reset to 1"),
            ):
                with self.subTest(languages=languages):
                    tr = gains.translations(languages, directory).gettext
                    self.assertEqual(tr("Reset to 1"), expected)


if __name__ == "__main__":
    unittest.main()
