#!/usr/bin/python3 -I
"""Build, update or remove Volume Scout for the current Linux user."""

import argparse
from contextlib import ExitStack, contextmanager
import ctypes
import fcntl
import hashlib
import json
import os
from pathlib import Path
import runpy
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time


HERE = Path(__file__).resolve().parent
ROOT = Path.home() / ".local/opt/volume-scout"
PANEL = Path("bin/volume-scout-panel")
CLI = Path("bin/volume-scout-diagnose")
SKILL = Path("skills/volume-scout-diagnose/SKILL.md")
MANIFEST = ".manifest.json"
APP_ID = "io.github.alacasse.VolumeScout"
THEME = Path("icons/hicolor")
ICON = THEME / "scalable/apps" / f"{APP_ID}.svg"
LAUNCHER = Path("applications") / f"{APP_ID}.desktop"


def helper(name):
    path = HERE / name
    if path.resolve() != path or not path.is_file():
        raise SystemExit(f"Expected a regular file without symbolic links: {path}")
    return runpy.run_path(str(path))


def preflight():
    # Check the interpreter the installed panel and uninstaller will use.
    if (not sys.flags.isolated or sys.prefix != sys.base_prefix
            or not os.path.samefile(sys.executable, "/usr/bin/python3")):
        raise ValueError("Run /usr/bin/python3 -I install.py install with your chosen options")
    if sys.version_info < (3, 11):
        raise ValueError("Volume Scout requires Python 3.11 or later")
    tools = ("cargo", "rustc", "cc", "pkg-config", "msgfmt", "/usr/bin/msgfmt")
    missing = [tool for tool in tools if not shutil.which(tool)]
    if missing:
        raise ValueError("Missing required tools: " + ", ".join(missing))
    subprocess.run(["pkg-config", "--print-errors", "--exists",
                    "libpipewire-0.3", "libspa-0.2", "glib-2.0"], check=True)
    try:
        import cairo
        import gi
        gi.disable_legacy_autoinit()
        gi.require_foreign("cairo")
        gi.require_version("GdkPixbuf", "2.0")
        gi.require_version("Gtk", "4.0")
        gi.require_version("Adw", "1")
        from gi.repository import Adw, GdkPixbuf, Gtk
    except (ImportError, ValueError) as error:
        raise ValueError(f"Missing GTK, libadwaita or Python bindings: {error}") from error
    if not any(fmt.get_name() == "svg" for fmt in GdkPixbuf.Pixbuf.get_formats()):
        raise ValueError("Missing SVG image loader")
    if Gtk.get_minor_version() < 10 or Adw.get_minor_version() < 4:
        raise ValueError("Volume Scout requires GTK 4.10+ and libadwaita 1.4+")


def prepare(stage, target):
    for package, binary in (("panel", PANEL), ("cli", CLI)):
        command = ["cargo", "build", "--locked", "--release",
                   "--manifest-path", HERE / package / "Cargo.toml", "--target-dir", target]
        if package == "panel":
            command.extend(["--features", "installed"])
        subprocess.run(command, cwd=HERE, check=True)
        built = target / "release" / binary.name
        if not os.access(built, os.X_OK):
            raise ValueError(f"Missing executable: {built}")
        (stage / binary.parent).mkdir(exist_ok=True)
        shutil.copy(built, stage / binary)

    inventory = helper("tools/check")
    resources = {f"panel/{name}" for name in inventory["LIBRARIES"]["panel"]
                 if name.startswith("frontend/")}
    resources.update(inventory["catalogs"](HERE))
    for name in sorted(resources | {str(SKILL)}):
        source = inventory["regular"](HERE, name)
        destination = stage / name.removeprefix("panel/")
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, destination)
    shutil.copyfile(__file__, stage / "uninstall")
    (stage / "uninstall").chmod(0o755)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def previous_install():
    manifest = ROOT / MANIFEST
    if ROOT.is_symlink() or manifest.is_symlink() or not manifest.is_file():
        raise ValueError(f"Refusing to replace an unrecognized installation: {ROOT}")
    record = json.loads(manifest.read_text(encoding="utf-8"))
    if not isinstance(record, dict) or not isinstance(record.get("files"), dict) or (
            not isinstance(record.get("desktop"), dict) or "uninstall" not in record["files"]):
        raise ValueError(f"Invalid Volume Scout manifest: {manifest}")
    return record


def installation_paths(directory):
    # Unlike rglob, fail on unreadable directories. Never descend through links.
    for path in directory.iterdir():
        if not path.is_symlink() and path.is_dir():
            yield from installation_paths(path)
        yield path


def managed_paths(files):
    directories = {parent for name in files for parent in Path(name).parents}
    for path in installation_paths(ROOT):
        name = path.relative_to(ROOT)
        if path == ROOT / MANIFEST:
            continue
        if not path.is_symlink():
            if path.is_dir() and name in directories:
                yield path, True
                continue
            if path.is_file() and str(name) in files and files[str(name)] == digest(path):
                yield path, True
                continue
        yield path, False


def publish(stage, updating):
    # Linux renameat2 exchanges the complete trees in one operation. Even
    # a killed update cannot leave ROOT missing between a backup and a move.
    at_fdcwd = -100
    rename_noreplace, rename_exchange = 1, 2
    rename = getattr(ctypes.CDLL(None, use_errno=True), "renameat2", None)
    if rename is None:
        raise ValueError("Installing Volume Scout requires Linux renameat2")
    flags = rename_exchange if updating else rename_noreplace
    if rename(at_fdcwd, os.fsencode(stage), at_fdcwd, os.fsencode(ROOT), flags):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), ROOT)


def desktop_base(previous):
    base = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    if not base.is_absolute() or base.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("XDG_DATA_HOME must be absolute and outside the installation")
    if previous and set(previous) != {str(base / ICON), str(base / LAUNCHER)}:
        raise ValueError("Use the original XDG_DATA_HOME to manage the desktop launcher")
    return base


def owned(path, hashes):
    return (path.resolve() == path and not path.is_symlink() and path.is_file()
            and hashes.get(str(path)) == digest(path))


def register(previous, stage, rollback):
    desktop = helper("panel/desktop.py")
    base = desktop_base(previous)
    assets = {base / ICON: (stage / "frontend" / ICON).read_bytes(),
              base / LAUNCHER: desktop["launcher_bytes"](ROOT / PANEL)}
    for path in assets:
        if path.resolve() != path or path.is_symlink() or (path.exists() and not owned(path, previous)):
            raise ValueError(f"Refusing to overwrite desktop file: {path}. "
                             "Back up custom files or remove a previous developer launcher first.")
    for path, data in assets.items():
        old = path.read_bytes() if path.exists() else None
        desktop["replace"](path, data)
        if old is None:
            rollback.callback(path.unlink, missing_ok=True)
        else:
            rollback.callback(desktop["replace"], path, old)
    desktop["refresh_theme"](base / desktop["THEME"])
    return {str(path): digest(path) for path in assets}


@contextmanager
def installation_lock():
    # ROOT itself is replaced on update, so lock its stable parent.
    fd = os.open(ROOT.parent, os.O_DIRECTORY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        os.close(fd)


def install(with_desktop):
    preflight()
    ROOT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT.parent) as tmp:
        stage = Path(tmp) / "new"
        stage.mkdir()
        prepare(stage, Path(tmp) / "build")
        files = {str(path.relative_to(stage)): digest(path)
                 for path in stage.rglob("*") if path.is_file()}
        with installation_lock():
            previous = {}
            updating = ROOT.exists() or ROOT.is_symlink()
            if updating:
                record = previous_install()
                for path, managed in managed_paths(record["files"]):
                    if not managed:
                        raise ValueError(f"Move this additional or modified file before updating: {path}")
                previous = record["desktop"]
            # Defer Ctrl+C through the short desktop and installation switch.
            mask = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT, signal.SIGTERM})
            try:
                with ExitStack() as rollback:
                    assets = register(previous, stage, rollback) if with_desktop or previous else {}
                    manifest = json.dumps({"files": files, "desktop": assets})
                    (stage / MANIFEST).write_text(manifest, encoding="utf-8")
                    publish(stage, updating)
                    rollback.pop_all()
            finally:
                signal.pthread_sigmask(signal.SIG_SETMASK, mask)
    print("Open:", shlex.quote(str(ROOT / PANEL)))
    print("Demo without audio:", shlex.quote(str(ROOT / PANEL)), "--demo")
    print("Agent skill:", ROOT / SKILL)
    print("Uninstall:", shlex.quote(str(ROOT / "uninstall")))
    if not assets:
        print("To add a desktop launcher and icon, run /usr/bin/python3 -I install.py install --desktop")


def uninstall():
    if not ROOT.exists() and not ROOT.is_symlink():
        print("Volume Scout is not installed.")
        return
    with installation_lock():
        remove_files(previous_install())


def refresh_after_removal(theme):
    # Keep the uninstaller standalone. As in panel/desktop.py, the theme
    # directory must be newer than the icon cache in whole seconds.
    try:
        cached = int((theme / "icon-theme.cache").stat().st_mtime)
    except FileNotFoundError:
        cached = 0
    now = time.time()
    os.utime(theme, (now, max(now, cached + 1)))


def remove_files(record):
    if record["desktop"]:
        base = desktop_base(record["desktop"])
        for path in (base / LAUNCHER, base / ICON):
            if owned(path, record["desktop"]):
                path.unlink()
                if path == base / ICON:
                    refresh_after_removal(base / THEME)
            elif path.exists() or path.is_symlink():
                print("Kept desktop file:", path)
    for path, managed in managed_paths(record["files"]):
        if not managed:
            continue
        if path.is_dir():
            if not any(path.iterdir()):
                path.rmdir()
        else:
            path.unlink()
    (ROOT / MANIFEST).unlink()
    if any(ROOT.iterdir()):
        print("Kept additional or modified files in", ROOT)
    else:
        ROOT.rmdir()
    print("Removed Volume Scout. Preferences and captures are unchanged.")


def main():
    if HERE != ROOT and HERE.is_relative_to(ROOT):
        raise ValueError("Keep the source tree outside the installation directory")
    if not ROOT.is_absolute() or ROOT.resolve() != ROOT:
        raise ValueError(f"Expected an absolute installation path without symbolic links: {ROOT}")
    parser = argparse.ArgumentParser(description=__doc__)
    if HERE == ROOT:
        parser.parse_args()
        uninstall()
        return
    actions = parser.add_subparsers(required=True, dest="action")
    actions.add_parser("install").add_argument("--desktop", action="store_true",
                                                help="add a desktop launcher and icon")
    actions.add_parser("uninstall")
    options = parser.parse_args()
    if options.action == "install":
        install(options.desktop)
    else:
        uninstall()


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
