"""Rebuild the real UI translator with only disposable resource changes."""

import json
import os
from pathlib import Path
import subprocess
import tempfile


CATALOG = r'''msgid ""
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

msgctxt "card"
msgid "{n} playback"
msgid_plural "{n} playbacks"
msgstr[0] "one {n}"
msgstr[1] "pair {n}"
msgstr[2] "many {n}"
'''

CHECK = r'''
mod i18n;

fn main() {
    let lang = i18n::Lang::new("zz").unwrap();
    assert_eq!(lang.tr("Home"), "Example long translated name for this window's first page");
    assert_eq!(lang.tr("Not translated"), "Not translated");
    assert_eq!(lang.decimal("1.000e-9"), "1,000e-9");
    assert_eq!(lang.plural("{n} playback", "{n} playbacks", 2), "2 playbacks");
    assert_eq!(
        [0, 1, 2, 9].map(|n| lang.ctx_plural("card", "{n} playback", "{n} playbacks", n)),
        ["many 0", "one 1", "pair 2", "many 9"]
    );
}
'''


def check(root):
    compiler = Path("../tools/compile-catalogs.py").resolve(strict=True)
    po = root / "po"
    (po / "zz").mkdir(parents=True)
    catalog = po / "zz/panel-ui.po"
    english = {"id": "en", "name": "English"}
    extra = {"id": "zz", "name": "Test"}
    languages = [english, extra]

    def build(entries, error=None):
        (po / "LINGUAS.json").write_text(json.dumps(entries), encoding="utf-8")
        result = subprocess.run(
            ["python3", "-I", "-B", compiler, "ui", po, root],
            cwd=root, stderr=subprocess.PIPE, text=True,
        )
        if (error is None and result.returncode) or (
                error is not None and (not result.returncode or error not in result.stderr)):
            raise RuntimeError(f"Expected {error!r}, got {result.returncode}: {result.stderr}")

    build([extra], "Missing English")
    build([english, dict(extra, id="../zz")], "Invalid language")
    build([english, extra, dict(extra, id="ZZ")], "Duplicate language")
    build(languages, "panel-ui.po")
    catalog.write_text("invalid PO", encoding="utf-8")
    build(languages, "panel-ui.po")
    catalog.write_text(CATALOG.replace("many {n}", "many {missing}"), encoding="utf-8")
    build(languages, "Parameter mismatch")
    catalog.write_text(CATALOG, encoding="utf-8")
    build(languages)

    (root / "i18n.rs").write_bytes(Path("src/i18n.rs").read_bytes())
    (root / "main.rs").write_text(CHECK, encoding="utf-8")
    subprocess.run(
        ["rustc", "--edition=2024", "-Adead-code", "main.rs", "-o", "probe"],
        cwd=root, env=dict(os.environ, OUT_DIR=str(root)), check=True,
    )
    catalog.write_text("no longer readable as PO", encoding="utf-8")
    subprocess.run([root / "probe"], cwd=root, env={"PATH": ""}, check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory))
