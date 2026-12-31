"""Run the Rust UI entry point and widget tests on the bench's private display."""

import json
import os
from pathlib import Path
import runpy
import subprocess
import sys


# Also checked by tools/check ui, without opening a display. Each test gets
# a fresh GTK main thread. The driver separately runs the two bench tests.
GRAPHICAL = """
focus::tests::rapid_reflows_keep_first_selection_until_tab_or_click
focus::tests::restoring_offscreen_selection_respects_manual_scroll
history::tests::links_and_reflow
history::tests::navigation_and_expiry
history::tests::settings_and_reflow
home::tests::cards_and_sources
home::tests::independent_sources
home::tests::linked_source_keys_and_visibility
home::tests::playback_details
home::tests::repeated_marker_selection
home::tests::source_report_copy_and_return
home::tests::studio
profiles::tests::resize_copy_and_theme
profiles::tests::search_and_refresh
tests::demo_controls
tests::dialogs_and_identity
tests::first_settings_visit_preserves_keyboard_intent
tests::measured_navigation_and_palette
tests::navigation_and_diagnostics
tests::refresh_button_tracks_the_session_across_navigation
tests::restart_warning
tests::unavailable_language_rollback
""".split()


def check_entry_point(lang):
    # Match the launcher's private startup settings. A second poll proves
    # the production UI accepted the first reply without corrupting stdout.
    languages = json.loads(Path("/po/LINGUAS.json").read_text(encoding="utf-8"))
    settings = dict(appearance="system", language="system", lang=lang, languages=languages,
                    version="1.0.0", license="MIT", error=None, editable=True)
    command = ["/volume-scout-ui", "--demo", "--preferences", json.dumps(settings)]
    with subprocess.Popen(command, env=dict(os.environ, LANGUAGE=lang),
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        try:
            for _ in range(2):
                if json.loads(child.stdout.readline()) != {"v": 1, "op": "poll"}:
                    raise RuntimeError("unexpected demo request on stdout")
                reply = dict(v=1, lang=lang, demo=True, ok=True, error=None,
                             pending=False, quit=False, update=None)
                child.stdin.write(json.dumps(reply).encode("utf-8") + b"\n")
                child.stdin.flush()
            print("Demo entry point exchanged JSON from", os.getcwd(), lang, flush=True)
        finally:
            child.terminate()


def main():
    runpy.run_path("/bench/run.py")["check_inside"]("/run/relay", sys.argv[1:], panel=True)
    for lang in ("en", "fr"):
        check_entry_point(lang)
    runpy.run_path("/bench/preferences.py")["check_selector"]()
    for case in GRAPHICAL:
        result = subprocess.run(["/ui-test", "--ignored", "--exact", case, "--format", "pretty"],
                                stdout=subprocess.PIPE, text=True, timeout=20)
        print(result.stdout, end="", flush=True)
        result.check_returncode()
        if f"test {case} ... ok" not in result.stdout.splitlines():
            sys.exit(f"Missing or skipped GTK test: {case}")


if __name__ == "__main__":
    main()
