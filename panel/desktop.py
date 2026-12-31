"""Register or remove the current user's Volume Scout desktop launcher."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time


APP_ID = "io.github.alacasse.VolumeScout"
THEME = Path("icons/hicolor")
ICON = THEME / "scalable/apps" / f"{APP_ID}.svg"


def entry(binary):
    binary = binary.resolve(strict=True)
    if binary.name != "volume-scout-panel" or not binary.is_file() or not os.access(binary, os.X_OK):
        raise ValueError("expected an executable volume-scout-panel")
    return launcher_bytes(binary)


def check_frontend(icon):
    # Probe the exact interpreter used by the backend. Keep GTK from
    # initializing a display, even if the installer has access to one.
    probe = """
import sys
if sys.version_info < (3, 11):
    sys.exit("Volume Scout requires Python 3.11 or later")
try:
    import gi
    gi.disable_legacy_autoinit()
except (ImportError, AttributeError) as error:
    sys.exit(f"Missing or incompatible PyGObject (gi): {error}")
try:
    from cairo import Context
except ImportError as error:
    sys.exit(f"Missing Pycairo: {error}")
try:
    gi.require_foreign("cairo")
except ImportError as error:
    sys.exit(f"Missing PyGObject Cairo integration: {error}")
try:
    gi.require_version("GdkPixbuf", "2.0")
    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, GdkPixbuf, GLib, Gtk
except (ImportError, ValueError) as error:
    sys.exit(f"Missing GTK, libadwaita or GdkPixbuf bindings: {error}")
if Gtk.get_minor_version() < 10 or Adw.get_minor_version() < 4:
    sys.exit("Volume Scout requires GTK 4.10+ and libadwaita 1.4+")
try:
    GdkPixbuf.Pixbuf.new_from_file_at_size(sys.argv[1], 48, 48)
except GLib.Error:
    sys.exit("Cannot load the application icon. Check the SVG image loader.")
"""
    result = subprocess.run(["/usr/bin/python3", "-I", "-B", "-c", probe, icon])
    if result.returncode:
        raise ValueError("Volume Scout frontend dependency check failed")
    subprocess.run(["/usr/bin/msgfmt", "--version"], stdout=subprocess.DEVNULL, check=True)


def launcher_bytes(binary):
    """Also support the final location of a staged executable."""
    path = str(binary)
    # GIO checks that the executable exists before expanding %% in Exec.
    if any(ch in path for ch in "%=\n\r\t"):
        raise ValueError("the executable path must not contain %, =, line breaks or tabs")
    # Quote one Exec argument, then escape backslashes for the key file.
    command = "".join("\\" + ch if ch in '"\\$`' else ch for ch in path)
    command = command.replace("\\", "\\\\")
    return f"""[Desktop Entry]
Type=Application
Name=Volume Scout
Exec="{command}"
Icon={APP_ID}
StartupWMClass={APP_ID}
Categories=AudioVideo;Audio;
Terminal=false
""".encode("utf-8")


def replace(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        staged = Path(tmp) / path.name
        staged.write_bytes(data)
        staged.replace(path)


def refresh_theme(theme):
    # GTK compares the theme root and its cache in whole seconds. A tie
    # still uses the old index, even if scalable/apps has changed.
    try:
        cached = int((theme / "icon-theme.cache").stat().st_mtime)
    except FileNotFoundError:
        cached = 0
    now = time.time()
    os.utime(theme, (now, max(now, cached + 1)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(required=True)
    actions.add_parser("install").add_argument("binary", type=Path)
    actions.add_parser("remove").set_defaults(binary=None)
    options = parser.parse_args()
    base = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    if not base.is_absolute():
        parser.error("XDG_DATA_HOME must be absolute")
    launcher = base / "applications" / f"{APP_ID}.desktop"
    icon = base / ICON
    if options.binary is None:
        launcher.unlink(missing_ok=True)
        try:
            icon.unlink()
        except FileNotFoundError:
            return
    else:
        desktop = entry(options.binary)
        frontend = Path(__file__).resolve().parent / "frontend"
        source = frontend / ICON
        for path in (frontend / "__main__.py", frontend / "__init__.py", source):
            if path.resolve() != path or not path.is_file():
                raise ValueError(f"Expected a regular file without symbolic links: {path}")
        check_frontend(source)
        replace(icon, source.read_bytes())
    refresh_theme(base / THEME)
    if options.binary is not None:
        replace(launcher, desktop)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
