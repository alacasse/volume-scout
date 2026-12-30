"""Offline installer checks with disposable sources, build tools and user data."""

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
            target.parent.mkdir(exist_ok=True)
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
        self.assertIn(f'Exec="{self.root / PANEL}"', self.desktop.read_text().splitlines())
        self.assertEqual(self.icon.read_bytes(),
                         (self.root / "frontend/icons/hicolor/scalable/apps" / self.icon.name).read_bytes())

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

        self.env.update(VERSION="two", FAIL_BUILD="cli")
        (self.sources / SKILL).write_bytes(first + b"\nNew version\n")
        css = Path("frontend/home.css")
        old_css = (self.root / css).read_bytes()
        (self.sources / "panel" / css).write_bytes(old_css + b"\n/* New */\n")
        self.assertIn("synthetic build failure", self.install(fail=True).stderr)
        self.check_version("one", first)
        self.assertEqual((self.root / css).read_bytes(), old_css)

        del self.env["FAIL_BUILD"]
        self.install()
        self.check_version("two", (self.sources / SKILL).read_bytes())
        for file in (css, "frontend/__main__.py", "po/LINGUAS.json", "po/fr/panel-ui.po"):
            self.assertEqual((self.root / file).read_bytes(),
                             (self.sources / "panel" / file).read_bytes())
        shutil.rmtree(self.sources)
        self.invoke(self.root / "uninstall")
        for path in (self.root, self.desktop, self.icon):
            self.assertFalse(path.exists(), path)
        for path in personal:
            self.assertEqual(path.read_text(), "personal")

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
        for path in (self.desktop, self.icon, self.root / PANEL, self.root / CLI):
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
        for file in (PANEL, CLI, SKILL, "uninstall"):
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
