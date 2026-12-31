"""One explicit GNU gettext catalog for the lifetime of the window."""

import gettext
import io
import json
from pathlib import Path
import re
import subprocess


RESOURCES = Path(__file__).resolve().parents[1] / "po"


def inventory():
    return json.loads((RESOURCES / "LINGUAS.json").read_text(encoding="utf-8"))


class Translator:
    def __init__(self, lang, resources=RESOURCES):
        self.lang = lang
        if lang == "en":
            self.catalog = gettext.NullTranslations()
        else:
            if len(lang) > 63 or not re.fullmatch(r"[A-Za-z]{2,3}(?:[-_][A-Za-z0-9]{1,8})*", lang):
                raise ValueError("Invalid catalog ID")
            # Keep the checkout read-only. No .mo cache, cwd or user search path.
            compiled = subprocess.check_output([
                "/usr/bin/msgfmt", "--check", "--check-format", "-o", "-",
                str(resources / lang / "panel-ui.po"),
            ])
            self.catalog = gettext.GNUTranslations(io.BytesIO(compiled))

    def __call__(self, message, *, context=None, **values):
        text = (self.catalog.pgettext(context, message) if context
                else self.catalog.gettext(message))
        return text.format(**values) if values else text

    def plural(self, singular, plural, n, *, context=None, **values):
        text = (self.catalog.npgettext(context, singular, plural, n) if context
                else self.catalog.ngettext(singular, plural, n))
        return text.format(n=n, **values)

    def decimal(self, text):
        # Retain precision, scientific notation and trailing significant digits.
        return text.replace(".", self(".", context="decimal separator"))
