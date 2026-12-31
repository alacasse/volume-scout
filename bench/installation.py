"""Offline installer checks with disposable sources, build tools and user data."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


REPO = Path(__file__).resolve().parents[1]
APP = "io.github.alacasse.VolumeScout"
SKILL = Path("skills/volume-scout-diagnose/SKILL.md")
PANEL = Path("bin/volume-scout-panel")
ENTRY = Path("frontend/__main__.py")
ICON = Path("icons/hicolor/scalable/apps") / f"{APP}.svg"
CLI = Path("bin/volume-scout-diagnose")

# Keep the real parser, build invocation, staging and filesystem operations.
# Only the host dependency probe and compiler require a development machine.
INSTALL = """
from importlib.util import module_from_spec, spec_from_file_location
import sys

sys.argv.pop(0)
spec = spec_from_file_location("installer", sys.argv[0])
installer = module_from_spec(spec)
spec.loader.exec_module(installer)
installer.preflight = lambda: None

run = installer.subprocess.run

def commands(args, **kwargs):
    if args[0] == "/usr/bin/python3":
        assert args[1:4] == ["-I", "-B", "-c"]
        icon = args[-1]
        assert icon.is_file() and not icon.is_symlink()
        code = int(installer.os.environ.get("FAIL_PROBE") == "bindings")
        return installer.subprocess.CompletedProcess(args, code)
    if args[0] == "/usr/bin/msgfmt":
        assert kwargs["check"]
        if args[1:] == ["--version"]:
            return installer.subprocess.CompletedProcess(args, 0)
        assert "--check" in args and "--check-format" in args
        assert args[-1].name == "panel-ui.po" and args[-1].is_file()
        if installer.os.environ.get("FAIL_PROBE") == "catalog":
            raise installer.subprocess.CalledProcessError(1, args)
        return installer.subprocess.CompletedProcess(args, 0)
    return run(args, **kwargs)

installer.subprocess.run = commands
sys.exit(installer.main())
"""
CARGO = r"""#!/usr/bin/env python3
from pathlib import Path
import os, sys

args = sys.argv[1:]
assert args[0] == "build" and "--release" in args and "--locked" in args
package = Path(args[args.index("--manifest-path") + 1]).parent.name
assert ("--features" in args) == (package == "panel")
if package == "panel":
    assert args[args.index("--features") + 1] == "installed"
if package == os.environ.get("FAIL_BUILD"):
    sys.exit("synthetic build failure")
name = {"panel": "volume-scout-panel", "cli": "volume-scout-diagnose"}[package]
binary = Path(args[args.index("--target-dir") + 1]) / "release" / name
binary.parent.mkdir(parents=True, exist_ok=True)
binary.write_text('#!/bin/sh\n> "$HOME/launched"\n# ' + os.environ["VERSION"])
binary.chmod(0o755)
"""


class Installation(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.sources = self.base / "source tree"
        self.home = self.base / "user home"
        self.home.mkdir()
        self.root = self.home / ".local/opt/volume-scout"
        data = self.home / "custom data"
        self.desktop = data / "applications" / f"{APP}.desktop"
        self.icon = data / "icons/hicolor/scalable/apps" / f"{APP}.svg"
        self.env = {
            "HOME": str(self.home),
            "XDG_DATA_HOME": str(data),
            "PATH": f"{self.base}:/usr/bin",
            "VERSION": "one",
        }
        cargo = self.base / "cargo"
        (self.base / "python3").symlink_to(sys.executable)
        cargo.write_text(CARGO)
        cargo.chmod(0o755)
        for folder in ("panel/frontend", "panel/po", "skills"):
            shutil.copytree(REPO / folder, self.sources / folder,
                            ignore=shutil.ignore_patterns("__pycache__"))
        for file in ("install.py", "tools/check", "panel/desktop.py", "panel/Cargo.toml",
                     "panel/Cargo.lock", "cli/Cargo.toml", "cli/Cargo.lock"):
            target = self.sources / file
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(REPO / file, target)

    def invoke(self, *command, fail=False):
        result = subprocess.run(command, cwd=self.base, env=self.env,
                                capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode != 0, fail, result.stdout + result.stderr)
        self.assertFalse((self.home / "launched").exists())
        return result

    def install(self, *options, fail=False):
        return self.invoke(sys.executable, "-I", "-c", INSTALL,
                           self.sources / "install.py", "install", *options, fail=fail)

    def check_version(self, version, skill):
        for binary in (self.root / PANEL, self.root / CLI):
            self.assertTrue(os.access(binary, os.X_OK))
            self.assertTrue(binary.read_text().endswith(version))
        self.assertEqual((self.root / SKILL).read_bytes(), skill)
        self.assertEqual((self.root / ENTRY).read_bytes(),
                         (self.sources / "panel" / ENTRY).read_bytes())
        self.assertEqual((self.root / "frontend" / ICON).read_bytes(), self.icon.read_bytes())
        self.assertIn(f'Exec="{self.root / PANEL}"', self.desktop.read_text().splitlines())
        self.assertEqual(self.icon.read_bytes(),
                         (self.sources / "panel/frontend" / ICON).read_bytes())

    def test_upgrade_and_standalone_removal(self):
        config = self.home / ".config/volume-scout"
        config.mkdir(parents=True)
        personal = [config / "config.toml", config / "panel.toml", self.home / "capture.json"]
        for path in personal:
            path.write_text("personal")
        first = (self.sources / SKILL).read_bytes()
        result = self.install("--desktop")
        self.assertIn(str(self.root / SKILL), result.stdout)
        self.assertIn("--demo", result.stdout)
        self.check_version("one", first)

        self.env["VERSION"] = "two"
        (self.sources / SKILL).write_bytes(first + b"\nNew version\n")
        po = Path("po/fr/panel-ui.po")
        previous = (self.root / po).read_bytes()
        (self.sources / "panel" / po).write_bytes(previous + b"\n# New version\n")
        css = Path("frontend/home.css")
        original = (self.root / css).read_bytes()
        (self.sources / "panel" / css).write_bytes(original + b"\n/* New */\n")
        for package in ("panel", "cli"):
            self.env["FAIL_BUILD"] = package
            self.assertIn("synthetic build failure", self.install(fail=True).stderr)
            self.check_version("one", first)
            self.assertEqual((self.root / po).read_bytes(), previous)
            self.assertEqual((self.root / css).read_bytes(), original)

        del self.env["FAIL_BUILD"]
        (self.sources / "panel/frontend" / ICON).write_bytes(b"updated icon")
        self.install()
        self.check_version("two", (self.sources / SKILL).read_bytes())
        for file in (po, "po/LINGUAS.json", "po/fr/panel-rust.po", css):
            self.assertEqual((self.root / file).read_bytes(),
                             (self.sources / "panel" / file).read_bytes())
        shutil.rmtree(self.sources)
        self.invoke(self.root / "uninstall")
        for path in (self.root, self.desktop, self.icon):
            self.assertFalse(path.exists(), path)
        for path in personal:
            self.assertEqual(path.read_text(), "personal")

    def previous_layout(self, layout):
        # Recreate both previous manifest formats without historical builds.
        manifest = self.root / ".manifest.json"
        record = json.loads(manifest.read_text())
        files = record["files"]
        frontend = self.root / "frontend"
        if layout == "binary":
            (frontend / "icons").rename(self.root / "icons")
            files[str(ICON)] = files[f"frontend/{ICON}"]
            shutil.rmtree(frontend)
            for name in list(files):
                if name.startswith("frontend/"):
                    del files[name]
            old = Path("bin/volume-scout-ui")
        else:
            old = Path("frontend/obsolete.py")
        (self.root / old).write_bytes(b"original")
        files[str(old)] = hashlib.sha256(b"original").hexdigest()
        manifest.write_text(json.dumps(record))
        return self.root / old

    def test_upgrade_previous_layouts(self):
        for layout in ("binary", "directory"):
            for desktop in (False, True):
                with self.subTest(layout=layout, desktop=desktop):
                    self.env["VERSION"] = "one"
                    self.install(*(["--desktop"] if desktop else []))
                    old = self.previous_layout(layout)
                    old.write_bytes(b"user change")
                    self.env["VERSION"] = "two"
                    self.assertIn("modified file", self.install(fail=True).stderr)
                    self.assertEqual(old.read_bytes(), b"user change")
                    old.write_bytes(b"original")
                    self.install()
                    self.assertFalse(old.exists())
                    self.assertFalse((self.root / "icons").exists())
                    self.assertTrue((self.root / ENTRY).is_file())
                    self.assertTrue((self.root / PANEL).read_text().endswith("two"))
                    self.assertEqual(self.desktop.exists(), desktop)
                    self.assertEqual(self.icon.exists(), desktop)
                    self.invoke(self.root / "uninstall")
                    self.assertFalse(self.root.exists())

    def test_only_production_files_are_installed(self):
        frontend = self.sources / "panel/frontend"
        expected = {Path("frontend") / path.relative_to(frontend)
                    for path in frontend.rglob("*") if path.is_file()
                    and "tests" not in path.relative_to(frontend).parts
                    and path.suffix in (".py", ".css", ".svg")}
        (frontend / "extra.py").write_text("private")
        (frontend / "__pycache__").mkdir()
        (frontend / "__pycache__/window.pyc").write_bytes(b"stale")
        inventory = Path("po/LINGUAS.json")
        languages = json.loads((self.sources / "panel" / inventory).read_text())
        expected.update(Path("po", item["id"], name) for item in languages if item["id"] != "en"
                        for name in ("panel-ui.po", "panel-rust.po"))
        expected.update({inventory, PANEL, CLI, SKILL, Path("uninstall"), Path(".manifest.json")})
        (self.sources / "panel/po/extra.po").write_text("unregistered")
        self.install()
        actual = {p.relative_to(self.root) for p in self.root.rglob("*") if p.is_file()}
        self.assertEqual(actual, expected)
        for name in expected:
            if name.parts[0] in ("po", "frontend"):
                self.assertEqual((self.root / name).read_bytes(),
                                 (self.sources / "panel" / name).read_bytes())

    def test_failed_frontend_checks_precede_staging_and_desktop_changes(self):
        for probe in ("bindings", "catalog"):
            with self.subTest(probe=probe):
                self.env["FAIL_PROBE"] = probe
                self.install("--desktop", fail=True)
                self.assertFalse(self.root.parent.exists())
                self.assertFalse(self.desktop.exists())
                self.assertFalse(self.icon.exists())

    def test_rejects_linked_frontend_and_installation_directories(self):
        frontend = self.sources / "panel/frontend"
        real = self.base / "other"
        frontend.rename(real)
        frontend.symlink_to(real)
        self.assertIn("symlink", self.install(fail=True).stderr)
        frontend.unlink()
        real.rename(frontend)
        (self.home / ".local").symlink_to(self.base)
        self.assertIn("symbolic links", self.install(fail=True).stderr)
        self.assertFalse((self.base / "opt").exists())

    def test_rejects_non_regular_icon_before_loading_it(self):
        icon = self.sources / "panel/frontend" / ICON
        icon.unlink()
        os.mkfifo(icon)
        self.assertIn("missing regular file", self.install(fail=True).stderr)
        icon.unlink()
        icon.symlink_to(self.sources / SKILL)
        self.assertIn("symlink", self.install(fail=True).stderr)
        self.assertFalse(self.root.exists())

    def test_missing_catalog_preserves_binaries_and_launcher(self):
        self.install("--desktop")
        self.env["VERSION"] = "two"
        for name in ("panel-ui.po", "panel-rust.po"):
            with self.subTest(name=name):
                source = self.sources / "panel/po/fr" / name
                source.unlink()
                self.assertIn("missing regular file", self.install(fail=True).stderr)
                self.check_version("one", (self.sources / SKILL).read_bytes())
                shutil.copyfile(self.root / "po/fr" / name, source)

    def test_invalid_frontend_preserves_binaries_and_launcher(self):
        self.install("--desktop")
        self.env["VERSION"] = "two"
        (self.sources / "panel/frontend/window.py").write_text("def broken(\n")
        self.assertIn("Invalid frontend module", self.install(fail=True).stderr)
        self.check_version("one", (self.sources / SKILL).read_bytes())

    def test_missing_cargo_leaves_previous_version(self):
        self.install()
        self.env["PATH"] = str(self.base)
        (self.base / "cargo").unlink()
        result = self.invoke(sys.executable, "-I", self.sources / "install.py",
                             "install", fail=True)
        self.assertIn("cargo", result.stderr.lower())
        self.assertTrue((self.root / PANEL).read_text().endswith("one"))

    def test_desktop_changes_do_not_remove_user_files(self):
        self.install("--desktop")
        original = self.env["XDG_DATA_HOME"]
        self.env["XDG_DATA_HOME"] = str(self.home / "other data")
        self.invoke(self.root / "uninstall", fail=True)
        self.assertTrue(self.desktop.exists())
        self.assertTrue(self.icon.exists())
        self.env["XDG_DATA_HOME"] = original
        self.desktop.write_text("customized")
        self.assertIn("Refusing to overwrite", self.install(fail=True).stderr)
        self.invoke(self.root / "uninstall")
        self.assertEqual(self.desktop.read_text(), "customized")
        self.assertFalse(self.icon.exists())
        self.assertFalse(self.root.exists())

    def test_standalone_removal_does_not_run_installed_helpers(self):
        self.install("--desktop")
        shutil.rmtree(self.sources)
        helper = self.root / "desktop.py"
        helper.write_text("raise SystemExit('must not run')\n")
        self.invoke(self.root / "uninstall")
        self.assertTrue(helper.is_file())
        for path in (self.desktop, self.icon, self.root / PANEL, self.root / CLI, self.root / ENTRY):
            self.assertFalse(path.exists(), path)

    def test_without_desktop_and_source_removal_command(self):
        self.install()
        self.assertFalse(self.desktop.exists())
        self.assertFalse(self.icon.exists())
        unrelated = self.root / "notes.txt"
        unrelated.write_text("keep")
        self.install(fail=True)
        self.assertEqual(unrelated.read_text(), "keep")
        self.invoke(sys.executable, "-I", self.sources / "install.py", "uninstall")
        self.assertEqual(unrelated.read_text(), "keep")
        for file in (PANEL, ENTRY, CLI, SKILL, "uninstall"):
            self.assertFalse((self.root / file).exists(), file)

    def test_foreign_files_are_never_claimed(self):
        for path in (self.desktop, self.icon, self.root / "notes.txt"):
            with self.subTest(path=path):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("keep")
                self.install("--desktop", fail=True)
                self.assertEqual(path.read_text(), "keep")
                self.assertFalse((self.root / PANEL).exists())
                path.unlink()


if __name__ == "__main__":
    unittest.main()
