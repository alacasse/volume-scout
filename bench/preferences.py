"""Exercise the real panel launcher in a disposable tree with an extra locale."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
from types import SimpleNamespace


if not __debug__:
    raise RuntimeError("Preference checks require Python assertions")


EXTRA = {"id": "qaa", "name": "Tést à rallonge"}
TITLE = "QAA · " + "Very long preferences title " * 4 + "!"
DIAGNOSTIC = "QAA · Invalid request"


def add_language(po):
    """Use the same resource-only language for both sides of the protocol."""
    inventory = po / "LINGUAS.json"
    languages = json.loads(inventory.read_text(encoding="utf-8"))
    assert EXTRA["id"] not in {entry["id"] for entry in languages}
    languages.append(EXTRA)
    inventory.write_text(json.dumps(languages, ensure_ascii=False), encoding="utf-8")
    extra = po / EXTRA["id"]
    extra.mkdir()
    header = r'''msgid ""
msgstr ""
"Project-Id-Version: test\n"
"PO-Revision-Date: 2026-01-01 00:00+0000\n"
"Last-Translator: Test\n"
"Language-Team: Test\n"
"Language: qaa\n"
"MIME-Version: 1.0\n"
"Content-Type: text/plain; charset=UTF-8\n"
"Content-Transfer-Encoding: 8bit\n"
"Plural-Forms: nplurals=2; plural=(n != 2);\n"

'''
    ui = f'''msgid "Preferences"
msgstr "{TITLE}"

#, python-brace-format
msgid "{{count}} event"
msgid_plural "{{count}} events"
msgstr[0] "pair of {{count}}"
msgstr[1] "other {{count}}"
'''
    rust = f'''msgid "Invalid panel request."
msgstr "{DIAGNOSTIC}"
'''
    (extra / "panel-ui.po").write_text(header + ui, encoding="utf-8")
    (extra / "panel-rust.po").write_text(header + rust, encoding="utf-8")
    return languages


def check_selector():
    """Run only after the bench has verified the nested display."""
    from frontend.common import Adw
    from frontend.dialogs import Dialogs
    from frontend.i18n import Translator
    from frontend.preferences import Preferences, defaults

    Adw.init()
    with tempfile.TemporaryDirectory() as tmp:
        po = shutil.copytree("/po", Path(tmp) / "po")
        settings = dict(defaults("qaa"), languages=add_language(po))
        tr = Translator("qaa", po)
        assert tr.plural("{count} event", "{count} events", 2, count=2) == "pair of 2"
        requests = []

        def send(request):
            requests.append(request)
            return True

        app = SimpleNamespace(window=Adw.ApplicationWindow(), header=Adw.HeaderBar(),
                              demo=False, failed=False, tr=tr, preferences=Preferences(settings, False, send, lambda: None))
        try:
            dialogs = Dialogs(app)
            app.window.present()
            assert app.window.activate_action("win.preferences", None)
            assert dialogs.active.get_title() == TITLE
            row, ids = dialogs.rows["language"]
            index = ids.index("qaa")
            assert row.get_model().get_string(index) == EXTRA["name"]
            assert not requests
            row.set_selected(index)
            assert requests == [change("system", "qaa")]
            dialogs.active.close()
            print("Third language selected in GTK with its own plural rule and long title.", flush=True)
        finally:
            app.window.destroy()


# This file is the entry point in the disposable copy only. It exercises the
# launch arguments and the two real protocol pipes without importing GTK.
CLIENT = '''
import json
import os
from pathlib import Path
import sys

assert sys.flags.isolated and sys.dont_write_bytecode
assert os.path.samefile(sys.executable, "/usr/bin/python3")
assert Path(sys.argv[0]).is_absolute() and Path(sys.argv[0]).name == "frontend"
args = sys.argv[1:]
demo = args[:1] == ["--demo"]
if demo:
    args.pop(0)
assert len(args) == 2 and args[0] == "--preferences"
settings = json.loads(args[1])
if "RESTART_TEST" in os.environ:
    import time

    def ask(op, **fields):
        print(json.dumps(dict(v=1, op=op, **fields)), flush=True)
        reply = json.loads(sys.stdin.readline())
        assert reply["lang"] == settings["lang"] and not reply["demo"]
        return reply

    lang = settings["lang"]
    assert lang in ("fr", "en")
    failure = os.environ["RESTART_TEST"] == "fail"
    if failure and lang == "fr":
        sys.exit(1)  # Failed startup before the first poll.
    for _ in range(200):
        frame = ask("poll")["update"]
        if frame:
            break
        time.sleep(.01)
    assert frame and not frame["recent"] and frame["saves"] == 0
    if lang == "en":
        saved = ask("preferences", appearance="dark", language="fr")
        assert saved["next_lang"] == "fr"
        reply = ask("restart", warned=False)
        if failure:
            assert not reply["quit"] and not reply["ok"] and reply["error"]
            assert ask("poll")["ok"] and ask("quit")["quit"]
        else:
            assert reply["ok"] and reply["quit"]
    else:
        assert settings["appearance"] == "dark" and ask("quit")["quit"]
    assert not sys.stdin.readline()
    Path(lang + ".pid").write_text(str(os.getpid()))
    sys.exit(0)

replies = []
for request in json.loads(os.environ["TEST_REQUESTS"]):
    print(json.dumps(request), flush=True)
    response = json.loads(sys.stdin.readline())
    assert response["v"] == 1 and response["lang"] == settings["lang"] and response["demo"] == demo
    replies.append(response)
assert replies[-1]["quit"] and not sys.stdin.readline()
Path("results.json").write_text(json.dumps([settings, replies]))
'''


def change(appearance, language):
    return dict(v=1, op="preferences", appearance=appearance, language=language)


def check_launches(root, executable, po, languages):
    config = root / "config/volume-scout"
    config.mkdir(parents=True)
    panel = config / "panel.toml"
    files = {config / "config.toml": "version = 1\n",
             root / "state/gains-audio/history.json": "[]",
             root / "state/wireplumber/stream-properties": "# untouched"}
    for path, text in files.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    before = {p: (p.stat().st_ino, p.read_bytes()) for p in files}
    env = dict(HOME=str(root), PATH=os.defpath, LANG="C.UTF-8", XDG_CONFIG_HOME=str(config.parent),
               XDG_STATE_HOME=str(root / "state"), XDG_RUNTIME_DIR=str(root),
               PIPEWIRE_RUNTIME_DIR=str(root), PIPEWIRE_REMOTE="absent")
    quit_request = dict(v=1, op="quit")
    poll = dict(v=1, op="poll")

    def launch(*requests, demo=False, locale="en"):
        result = root / "results.json"
        result.unlink(missing_ok=True)
        args = [executable] + (["--demo"] if demo else [])
        subprocess.run(args, cwd=root, env=dict(env, LANGUAGE=locale,
                       TEST_REQUESTS=json.dumps([*requests, quit_request])),
                       stdin=subprocess.DEVNULL, timeout=10, check=True)
        settings, replies = json.loads(result.read_text())
        assert settings["version"] and settings["license"] == "MIT"
        for request, reply in zip(requests, replies[:-1], strict=True):
            if request["op"] == "preferences":
                assert reply["update"] is None and not reply["quit"] and not reply["pending"]
                assert reply["ok"] == (reply["error"] is None)
        return settings, replies[:-1]

    settings, _ = launch(locale="fr:en")
    assert settings["lang"] == "fr" and settings["languages"] == languages
    assert settings["appearance"] == settings["language"] == "system"
    assert settings["editable"] and settings["error"] is None and not panel.exists()
    _, replies = launch(change("invalid", "fr"), change("dark", "xx-ABSENT"))
    assert not any(r["ok"] for r in replies) and not panel.exists()
    settings, replies = launch(change("dark", "system"), change("light", "qaa"))
    assert settings["lang"] == "en" and all(r["ok"] for r in replies)
    assert tomllib.loads(panel.read_text()) == dict(version=1, appearance="light", language="qaa")
    assert panel.stat().st_mode & 0o777 == 0o600
    settings, replies = launch(dict(v=1, op="invalid"), change("dark", "qaa"))
    assert settings["lang"] == settings["language"] == "qaa" and settings["appearance"] == "light"
    assert replies[0]["error"] == DIAGNOSTIC and replies[1]["ok"]
    saved = panel.read_bytes()
    help_text = subprocess.run([executable, "--help"], cwd=root, env=env, capture_output=True,
                               text=True, timeout=10, check=True).stdout
    assert help_text.startswith("Usage: volume-scout-panel [--demo]")
    settings, replies = launch(poll, change("light", "en"), demo=True)
    assert settings["lang"] == "en" and settings["appearance"] == settings["language"] == "system"
    assert replies[0]["update"] is not None and not replies[1]["ok"]
    for options in (["--stdio"], ["--stdio", "--demo"]):
        data = "".join(json.dumps(r) + "\n" for r in (change("light", "fr"), quit_request))
        result = subprocess.run([executable, *options], cwd=root, env=env, input=data,
                                capture_output=True, text=True, timeout=10, check=True)
        refuse, ack = map(json.loads, result.stdout.splitlines())
        assert refuse["lang"] == "en" and not refuse["ok"] and ack["quit"]
    assert panel.read_bytes() == saved

    # Remove just one domain after compilation. An appearance change must
    # keep the unavailable ID so it can work again after the catalog returns.
    ui = po / "qaa/panel-ui.po"
    ui.rename(ui.with_suffix(".away"))
    settings, replies = launch(change("light", "qaa"), locale="fr")
    assert settings["error"] and settings["lang"] == "fr" and settings["language"] == "qaa"
    assert EXTRA not in settings["languages"] and replies[0]["ok"]
    assert tomllib.loads(panel.read_text()) == dict(version=1, appearance="light", language="qaa")
    ui.with_suffix(".away").rename(ui)
    settings, _ = launch(locale="fr")
    assert settings["lang"] == "qaa" and settings["error"] is None
    # The normal launcher starts workers only against an absent socket in
    # this disposable directory. A failed child must leave polling usable.
    for case in ("fail", "restart"):
        launch(change("light", "en"))
        subprocess.run([executable], cwd=root, env=dict(env, RESTART_TEST=case),
                       stdin=subprocess.DEVNULL, timeout=15, check=True)
        assert tomllib.loads(panel.read_text()) == dict(version=1, appearance="dark", language="fr")
        original = (root / "en.pid").read_text()
        (root / "en.pid").unlink()
        if case == "fail":
            assert not (root / "fr.pid").exists()
        else:
            assert (root / "fr.pid").read_text() != original

    bad = b"version = 99\n"
    panel.write_bytes(bad)
    settings, replies = launch(change("dark", "system"))
    assert settings["error"] and not settings["editable"] and not replies[0]["ok"]
    assert panel.read_bytes() == bad
    assert before == {p: (p.stat().st_ino, p.read_bytes()) for p in files}
    print("Panel launch, isolated XDG saves, restart, failed startup, third language, missing catalog, demo and stdio passed.")


def check_desktop(root, executable):
    panel = Path.cwd() / "panel"
    name = "io.github.alacasse.VolumeScout"
    data = root / "XDG data"
    env = dict(PATH=os.defpath, HOME=str(root), XDG_DATA_HOME=str(data))
    # Exercise registration and cache invalidation without importing GTK.
    # The real dependency probe belongs to the installation check.
    command = [sys.executable, "-I", "-B", "-c", """
import runpy, sys
from unittest.mock import patch
sys.argv.pop(0)
main = runpy.run_path(sys.argv[0])["main"]
with patch.dict(main.__globals__, check_frontend=lambda icon: None):
    main()
""", str(panel / "desktop.py")]
    binary = root / "test build" / executable.name
    binary.parent.mkdir()
    shutil.copy(executable, binary)
    launcher = data / "applications" / (name + ".desktop")
    icon = Path("icons/hicolor/scalable/apps") / (name + ".svg")
    theme = data / "icons/hicolor"
    (data / icon).parent.mkdir(parents=True)
    # Make the cache newer than a plain touch, independent of test speed.
    cache = theme / "icon-theme.cache"
    cache.touch()
    cached = int(cache.stat().st_mtime) + 60
    os.utime(cache, (cached, cached))
    subprocess.run([*command, "install", binary.relative_to(root)], cwd=root, env=env, check=True)
    assert int(theme.stat().st_mtime) > cached
    lines = launcher.read_text(encoding="utf-8").splitlines()
    assert f'Exec="{binary}"' in lines
    assert f"StartupWMClass={name}" in lines and f"Icon={name}" in lines
    assert (data / icon).read_bytes() == (panel / "frontend" / icon).read_bytes()
    os.utime(theme, (1, 1))
    subprocess.run([*command, "remove"], cwd=root, env=env, check=True)
    assert int(theme.stat().st_mtime) > cached
    assert not launcher.exists() and not (data / icon).exists() and binary.exists()
    print("Desktop registration and removal passed with disposable XDG and build paths.")


def check(cargo, executable):
    # Called only from tools/check, after testing the unmodified input set.
    with tempfile.TemporaryDirectory(dir=Path.cwd().parent) as tmp:
        root = Path(tmp)
        check_desktop(root, executable)
        copy = root / "source"
        shutil.copytree(Path.cwd(), copy)
        panel = copy / "panel"
        po = panel / "po"
        languages = add_language(po)
        frontend = panel / "frontend"
        (frontend / "__main__.py").write_text(CLIENT)
        cargo(panel, "build", "--frozen")
        check_launches(root, executable, po, languages)
        assert not list(frontend.rglob("*.pyc"))
