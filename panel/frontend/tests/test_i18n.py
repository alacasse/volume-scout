"""Catalog coverage and formatting without importing GTK."""

import ast
from pathlib import Path
from string import Formatter
import tempfile
import unittest

from frontend.i18n import Translator, inventory


def messages():
    for path in Path(__file__).resolve().parents[1].glob("*.py"):
        for call in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
            if not isinstance(call, ast.Call):
                continue
            method = ast.unparse(call.func).split(".")[-1]
            if method not in ("tr", "plural"):
                continue
            arguments = {kw.arg: kw.value for kw in call.keywords}
            context = arguments.pop("context", None)
            prefix = (ast.literal_eval(context) + "\x04") if context else ""
            forms = [ast.literal_eval(call.args[0])]
            if method == "plural":
                forms.append(ast.literal_eval(call.args[1]))
                arguments["n"] = None
            yield path.name, prefix, forms, set(arguments)


def fields(message):
    return {name for _, name, _, _ in Formatter().parse(message) if name is not None}


class CatalogTests(unittest.TestCase):
    def test_catalog_format_and_coverage(self):
        sources = list(messages())
        for locale in inventory():
            if locale["id"] == "en":
                continue
            tr = Translator(locale["id"])
            # Check all translated plural forms, including those not
            # selected by small counts in the demo.
            catalog = tr.catalog._catalog
            count = int(tr.catalog.info()["plural-forms"].split(";")[0].split("=")[1])
            for module, prefix, forms, arguments in sources:
                with self.subTest(module=module, message=forms[0], lang=tr.lang):
                    key = prefix + forms[0]
                    keys = [key] if len(forms) == 1 else [(key, i) for i in range(count)]
                    expected = fields(forms[0])
                    self.assertLessEqual(expected, arguments)
                    for form in forms:
                        self.assertEqual(fields(form), expected)
                    for item in keys:
                        if tr.lang == "fr":
                            self.assertIn(item, catalog)
                        if item in catalog:
                            self.assertEqual(fields(catalog[item]), expected)

    def test_contexts_substitutions_and_fallback(self):
        fr, en = Translator("fr"), Translator("en")
        for code in ("", "system", "../fr", "fr.UTF-8", "fr/", "fr_"):
            with self.assertRaises(ValueError):
                Translator(code)
        self.assertEqual(fr("Unknown", context="mute"), "Inconnue")
        self.assertEqual(fr("Unknown", context="levels"), "Inconnus")
        self.assertEqual(fr("Home", context="other"), "Home")
        self.assertEqual(fr("Home"), "Accueil")
        self.assertEqual(en("Home"), "Home")
        self.assertEqual(fr.decimal("1.000e-9"), "1,000e-9")
        self.assertEqual(fr.plural("{n} thing", "{n} things", 0), "0 things")
        self.assertEqual(fr.plural("{n} hidden", "{n} hidden", 0), "0 masqué")
        self.assertEqual(fr.plural("{n} hidden", "{n} hidden", 2), "2 masqués")
        self.assertEqual(fr.plural("{count} event", "{count} events", 2, count="1/2"),
                         "1/2 événements")
        self.assertEqual(fr("{name} {value} (before)", name="A {value} {{", value=42),
                         "A {value} {{ 42 (avant)")

    def test_resource_only_language_and_plural_rules(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory) / "zz"
            folder.mkdir()
            (folder / "panel-ui.po").write_text(r'''msgid ""
msgstr ""
"Project-Id-Version: test\n"
"PO-Revision-Date: 2026-01-01 00:00+0000\n"
"Last-Translator: Test\n"
"Language-Team: Test\n"
"Language: zz\n"
"MIME-Version: 1.0\n"
"Content-Type: text/plain; charset=UTF-8\n"
"Content-Transfer-Encoding: 8bit\n"
"Plural-Forms: nplurals=3; plural=(n == 1 ? 0 : n == 2 ? 1 : 2);\n"

msgid "Home"
msgstr "Example long translated name for this window's first page"

msgctxt "decimal separator"
msgid "."
msgstr ","

#, python-brace-format
msgctxt "card"
msgid "{n} playback"
msgid_plural "{n} playbacks"
msgstr[0] "one {n}"
msgstr[1] "pair {n}"
msgstr[2] "many {n}"
''', encoding="utf-8")
            tr = Translator("zz", Path(directory))
            self.assertEqual(tr.plural("{n} playback", "{n} playbacks", 2), "2 playbacks")
            self.assertTrue(tr("Home").startswith("Example long"))
            self.assertEqual(tr("Not translated"), "Not translated")
            self.assertEqual(tr.decimal("1.000e-9"), "1,000e-9")
            self.assertEqual(
                [tr.plural("{n} playback", "{n} playbacks", n, context="card") for n in (0, 1, 2, 9)],
                ["many 0", "one 1", "pair 2", "many 9"],
            )
