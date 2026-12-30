"""Launch the frontend directory with python3 -I -B."""

import json
import locale
import os
from pathlib import Path
import sys

# GLib debug output can write to native stdout even during GTK imports.
# Reserve the original pipe for the protocol and send all traces to stderr.
with os.fdopen(os.dup(1), "wb") as requests:
    os.dup2(2, 1)
    args = sys.argv[1:]
    demo = args[:1] == ["--demo"]
    if demo:
        args.pop(0)
    settings = None
    if args:
        if len(args) != 2 or args[0] != "--preferences":
            sys.exit(1)
        settings = json.loads(args[1])
        # Native GTK labels must use the same session language as the
        # backend. LANGUAGE is read by gettext during GTK initialization.
        lang = settings["lang"].replace("-", "_")
        os.environ["LANGUAGE"] = lang
        # gettext ignores LANGUAGE in the C locale. Enable native messages
        # there too when the chosen system locale is available. Only this
        # child process is affected, never the observation session.
        messages = (os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES")
                    or os.environ.get("LANG") or "C")
        if messages.split(".")[0] in ("C", "POSIX"):
            candidate = locale.normalize(lang).split(".")[0] + ".UTF-8"
            try:
                locale.setlocale(locale.LC_MESSAGES, candidate)
            except locale.Error:
                pass  # A panel catalog need not have a matching OS locale.
            else:
                if os.environ.get("LC_ALL"):
                    os.environ["LANG"] = os.environ.pop("LC_ALL")
                os.environ["LC_MESSAGES"] = candidate

    # Directory execution adds the package itself to sys.path. Use its
    # parent so all relative imports resolve to the same frontend package.
    sys.path[0] = str(Path(__file__).resolve().parent.parent)
    from frontend.window import run

    sys.exit(run(demo=demo, writer=requests, settings=settings))
