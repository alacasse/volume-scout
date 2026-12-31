"""Launch one isolated frontend directory on the backend's private pipes."""

import os
from pathlib import Path
import subprocess
import sys


def start(requests):
    args = sys.argv[1:]
    demo = args[:1] == ["--demo"]
    if demo:
        args.pop(0)
    if len(args) != 2 or args[0] != "--preferences":
        raise ValueError("Expected [--demo] --preferences JSON")

    # With -I, directory execution inserts only the directory itself.
    # Replace it with its absolute parent for package-relative imports.
    root = Path(__file__).resolve().parent
    if not (root / "__init__.py").is_file():
        raise ImportError("Incomplete panel frontend")
    sys.path[0] = str(root.parent)
    from frontend.i18n import inventory
    from frontend.wire import decode, validate_startup

    settings = decode(args[1])
    validate_startup(settings, demo)
    known = {item["id"] for item in inventory()}
    if any(item["id"] not in known for item in settings["languages"]):
        raise ValueError("Unknown panel translation")

    # The launcher has already selected LANGUAGE and the native locale.
    # Delay GTK until after the startup message and resources are checked.
    from frontend.window import run
    return run(demo=demo, writer=requests, settings=settings)


# GTK and GLib can write native diagnostics even during imports. The duplicate
# is non-inheritable, so descendants cannot keep the backend pipe open.
with os.fdopen(os.dup(1), "wb") as requests:
    os.dup2(2, 1)
    try:
        sys.exit(start(requests))
    except (ImportError, OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Volume Scout: Cannot start panel frontend: {error}")
