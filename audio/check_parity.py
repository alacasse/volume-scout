"""Drive C3 GTK actions and compare graph, policy disk and Python rollback.

Run only through tools/isolated: the guard executes before any audio connection.
All playback is synthetic silence on TestSink; no host detector is invoked.
"""

from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

import gains
import repro
from check_correction import CorrectionPanel, PEER, verify
from check_profiles import STATE
from check_rust import CHANNELS, configure, nodes, observed, play, wait

CASES = (
    "live",
    "notify",
    "stale",
    "role",
    "codex",
    "forget",
    "live-loss",
    "corrupt",
    "retry",
    "omitted",
    "live-close",
)
WITNESS = "C3Witness"
NAME = "C3Twin"
NOTIFICATION = "media.role:Notification"
CODEX = "application.id:local.codex.playback"


def stop(player):
    player.terminate()
    assert player.wait(timeout=3) == 0


def profile(key):
    if key != NOTIFICATION:
        return gains.saved_profiles().get(key)
    # Python intentionally excludes role-only entries from its application API.
    # Inspect a read-only copy of the real policy writer's line instead.
    try:
        lines = (gains.state_home() / STATE).read_text().splitlines()
    except FileNotFoundError:
        return None
    prefix = "Output/Audio:" + key + "="
    rows = [
        json.loads(line[len(prefix) :]) for line in lines if line.startswith(prefix)
    ]
    assert len(rows) <= 1, rows
    return rows[0] if rows else None


def saved(key, gain, peer=False):
    wait(lambda: (profile(key) or {}).get("volume") == gain, "saved " + key)
    verify(profile(key), gain, peer)


def close_panel(panel, attempts=0, terminals=0, temporary=0):
    panel.send("close")
    assert panel.child.wait(timeout=5) == 0 and panel.eof.wait(2)
    counts = {
        tag: sum(line.startswith(tag + " ") for line in panel.transcript)
        for tag in ("ATTEMPT", "REQUESTED", "TERMINAL", "PREPARED", "REAPED")
    }
    assert counts["ATTEMPT"] == counts["REQUESTED"] == attempts, panel.transcript
    assert counts["TERMINAL"] == terminals, panel.transcript
    assert counts["PREPARED"] == counts["REAPED"] == temporary, panel.transcript
    for line in panel.transcript:
        if line.startswith("PREPARED "):
            pid = line.split()[2]
            assert f"REAPED {pid}" in panel.transcript
            assert not Path(f"/proc/{pid}").exists(), pid
    print("TRACE " + json.dumps(counts, sort_keys=True), flush=True)


def start_panel(stack, binary):
    panel = CorrectionPanel(stack, binary)
    panel.line("READY 1")
    panel.view(lambda v: v["status"] == "Connecté", "connected private panel")
    return panel


def row(panel, title, serial=None, source=None, gain=None):
    def matches(v):
        candidates = [detail for name, detail in v["rows"] if name == title]
        if serial is not None:
            candidates = [
                s for s in candidates if s.split(" · ")[0] == f"En direct #{serial}"
            ]
        if source is not None:
            candidates = [s for s in candidates if source in s]
        if gain is not None:
            text = f"{gain:.6f}".rstrip("0").rstrip(".").replace(".", ",")
            candidates = [s for s in candidates if f"gain {text} ·" in s]
        return bool(candidates)

    if "rows" in panel.latest and matches(panel.latest):
        return panel.latest
    return panel.view(matches, f"mapped {title} #{serial} {source} gain={gain}")


def click(panel, serial):
    panel.send(f"click-live {serial}")
    panel.line("CLICKED")


def dialog(panel, name, serial):
    panel.send("inspect")
    text = panel.expect_line(
        lambda line: line.startswith("{") and '"dialog"' in line,
        "mapped notification confirmation",
    )
    data = json.loads(text)
    assert name in data["detail"] and f"#{serial}" in data["detail"], data
    assert (
        "autre application" in data["detail"] and "30 secondes" in data["detail"]
    ), data


def response(panel, command):
    panel.send(command)
    panel.line("RESPONDED")


def terminal(panel, outcome="read-back"):
    panel.line("TERMINAL " + outcome)


def graph(witness, baseline, expected):
    assert observed(witness) == baseline
    serials = {int(n["info"]["props"]["object.serial"]) for n in nodes(None)}
    assert serials == {witness, *expected}, serials
    assert (
        subprocess.check_output(["pactl", "get-default-sink"], text=True).strip()
        == "TestSink"
    )


def create_saved(stack, name, gain, *options):
    player, serial = play(stack, *options, name=name)
    configure(serial, gain, True, CHANNELS)
    stop(player)
    wait(
        lambda: all(
            int(n["info"]["props"]["object.serial"]) != serial for n in nodes(None)
        ),
        "seed removal",
    )
    return serial


def live(stack, panel, witness, baseline, case):
    first, peer = play(stack, name=NAME)
    configure(peer, 0.5, False, PEER)
    second, target = play(stack, name=NAME)
    configure(target, 0.125, True, CHANNELS)
    before = observed(peer)
    row(panel, NAME, peer, gain=0.5)
    row(panel, NAME, target, gain=0.125)
    assert peer != target
    click(panel, target)
    panel.line(f"ATTEMPT {target}")
    panel.line(f"REQUESTED {target}")
    if case == "live-close":
        panel.send("close")
        assert panel.child.wait(timeout=5) == 0 and panel.eof.wait(2)
        assert [
            s
            for s in panel.transcript
            if s.startswith(("ATTEMPT ", "TERMINAL ", "PREPARED ", "READ "))
        ] == [f"ATTEMPT {target}", "TERMINAL unconfirmed"]
        assert observed(peer) == before
        stop(second)
        stop(first)
        return
    if case == "live-loss":
        stop(second)
        panel.line(f"REMOVED {target}")
        panel.send("modified")
        terminal(panel, "unconfirmed")
        panel.view(
            lambda v: "Correction non confirmée" in v["correction"],
            "unconfirmed removed live stream",
        )
        assert not any(line == f"READ {target}" for line in panel.transcript)
    else:
        panel.line(f"READ {target}")
        terminal(panel)
        verify(observed(target), 1)
        panel.view(
            lambda v: f"Relecture du flux en direct #{target}" in v["correction"],
            "correlated fresh live evidence",
        )
        assert observed(peer) == before
        graph(witness, baseline, [peer, target])
        stop(second)
        panel.line(f"REMOVED {target}")
        saved("application.name:" + NAME, 1)
        panel.view(
            lambda v: "Profil relu après fermeture : gain 1" in v["correction"],
            "live post-close profile",
        )
        reopened, serial = play(stack, name=NAME)
        wait(lambda: observed(serial).get("volume") == 1, "shared-name next playback")
        verify(observed(serial), 1)
        row(panel, NAME, serial, gain=1)
        assert observed(peer) == before
        stop(reopened)
        panel.line(f"REMOVED {serial}")
    assert observed(peer) == before
    graph(witness, baseline, [peer])
    stop(first)
    panel.line(f"REMOVED {peer}")
    close_panel(panel, attempts=1, terminals=1)


def notify(stack, panel, witness, baseline, case):
    player, serial = play(stack, "--property=media.role=Notification", name="AlertA")
    configure(serial, 0.125, True, CHANNELS)
    row(panel, "AlertA", serial, gain=0.125)
    click(panel, serial)
    dialog(panel, "AlertA", serial)
    if case in ("stale", "role"):
        stop(player)
        panel.line(f"REMOVED {serial}")
        role = "Music" if case == "role" else "Notification"
        replacement, current = play(
            stack, "--property=media.role=" + role, name="AlertA"
        )
        configure(current, 0.125, True, CHANNELS)
        view = row(panel, "AlertA", current, gain=0.125)
        detail = next(
            text
            for name, text in view["rows"]
            if name == "AlertA" and f"#{current} ·" in text
        )
        assert ("Notification partagée" in detail) == (role == "Notification")
        response(panel, "accept")
        terminal(panel, "not-sent")
        panel.send("inspect")
        panel.line("NO_DIALOG")
        assert observed(current)["volume"] == 0.125
        graph(witness, baseline, [current])
        panel.send("close")
        assert panel.child.wait(timeout=5) == 0 and panel.eof.wait(2)
        assert not any(
            line.startswith(("ATTEMPT ", "REQUESTED ", "PREPARED "))
            for line in panel.transcript
        )
        results = [line for line in panel.transcript if line.startswith("TERMINAL ")]
        assert results == ["TERMINAL not-sent"], results
        stop(replacement)
        return
    response(panel, "decline")
    verify(observed(serial), 0.125)
    click(panel, serial)
    dialog(panel, "AlertA", serial)
    response(panel, "dismiss")
    verify(observed(serial), 0.125)
    click(panel, serial)
    dialog(panel, "AlertA", serial)
    response(panel, "accept")
    panel.line(f"ATTEMPT {serial}")
    panel.line(f"REQUESTED {serial}")
    panel.line(f"READ {serial}")
    terminal(panel)
    verify(observed(serial), 1)
    graph(witness, baseline, [serial])
    stop(player)
    panel.line(f"REMOVED {serial}")
    saved(NOTIFICATION, 1)
    row(panel, "Notification partagée", source="Profil mémorisé", gain=1)
    panel.send("click Notification partagée")
    panel.line("CLICK_REFUSED")
    alert, next_serial = play(
        stack, "--property=media.role=Notification", name="AlertB"
    )
    wait(
        lambda: observed(next_serial).get("volume") == 1,
        "AlertB restored shared profile",
    )
    verify(observed(next_serial), 1)
    evidence = row(panel, "AlertB", next_serial, gain=1)
    assert f"Prochaine lecture réelle #{next_serial} : gain 1" in evidence["correction"]
    graph(witness, baseline, [next_serial])
    stop(alert)
    panel.line(f"REMOVED {next_serial}")
    close_panel(panel, attempts=1, terminals=1)


def codex(stack, binary, witness, baseline, omitted):
    create_saved(
        stack, "Dedicated", 0.125, "--property=application.id=local.codex.playback"
    )
    saved(CODEX, 0.125)
    create_saved(stack, "Chromium", 0.25)
    saved("application.name:Chromium", 0.25)
    if omitted:
        # Only the panel sees the detached parsing fixture. The policy
        # server, independent observer and next player keep their real state.
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        fixture = root / STATE
        fixture.parent.mkdir()
        prefix = "Output/Audio:" + CODEX + "="
        actual = gains.state_home() / STATE
        assert actual.resolve() != fixture.resolve()
        lines = actual.read_text().splitlines()
        assert sum(line.startswith(prefix) for line in lines) == 1
        fixture.write_text(
            "".join(
                (
                    prefix
                    + json.dumps({"volume": json.loads(line[len(prefix) :])["volume"]})
                    if line.startswith(prefix)
                    else line
                )
                + "\n"
                for line in lines
            )
        )
        before = fixture.read_bytes()
        with patch.dict(os.environ, XDG_STATE_HOME=str(root)):
            panel = start_panel(stack, binary)
        assert [
            "Codex / ChatGPT",
            "Profil mémorisé · gain 0,125 · sourdine inconnue",
        ] in panel.latest["rows"]
    else:
        panel = start_panel(stack, binary)
    row(panel, "Codex / ChatGPT", source="Profil mémorisé", gain=0.125)
    row(panel, "Chromium", source="Profil mémorisé", gain=0.25)
    panel.send("click Codex / ChatGPT")
    panel.line("CLICKED")
    prepared = panel.expect_line(
        lambda s: s.startswith("PREPARED "), "dedicated silent reader"
    )
    _, serial, _pid = prepared.split()
    verify(observed(int(serial)), 0.125)
    panel.send("proceed")
    panel.line(f"ATTEMPT {serial}")
    panel.line(f"REQUESTED {serial}")
    panel.line(f"READ {serial}")
    panel.send("finish")
    terminal(panel)
    saved(CODEX, 1)
    if omitted:
        assert fixture.read_bytes() == before
        panel.view(
            lambda v: "Profil relu après fermeture : gain 0,125" in v["correction"]
            and "Le profil mémorisé diffère" in v["correction"],
            "unchanged detached profile reported separately",
        )
    saved("application.name:Chromium", 0.25)
    dedicated, current = play(
        stack, "--property=application.id=local.codex.playback", name="Dedicated"
    )
    wait(lambda: observed(current).get("volume") == 1, "dedicated ID next playback")
    verify(observed(current), 1)
    browser, browser_serial = play(stack, name="Chromium")
    wait(
        lambda: observed(browser_serial).get("volume") == 0.25,
        "independent Chromium next playback",
    )
    verify(observed(browser_serial), 0.25)
    graph(witness, baseline, [current, browser_serial])
    stop(dedicated)
    stop(browser)
    close_panel(panel, attempts=1, terminals=1, temporary=1)


def forget(stack, binary, home, witness, baseline):
    key = "application.name:C3Forget"
    create_saved(stack, "C3Forget", 0.125)
    saved(key, 0.125)
    panel = start_panel(stack, binary)
    row(panel, "C3Forget", source="Profil mémorisé", gain=0.125)
    panel.send("forget C3Forget")
    panel.line("CLICKED")
    panel.view(
        lambda v: all(name != "C3Forget" for name, _ in v["rows"]), "locally forgotten"
    )
    history = home / "gains-audio/history.json"
    wait(
        lambda: key in json.loads(history.read_text())["forgotten"],
        "forgotten persisted",
    )
    saved(key, 0.125)
    close_panel(panel)
    panel = start_panel(stack, binary)
    assert all(name != "C3Forget" for name, _ in panel.latest["rows"])
    player, serial = play(stack, name="C3Forget")
    wait(lambda: observed(serial).get("volume") == 0.125, "forgotten profile survives")
    verify(observed(serial), 0.125)
    row(panel, "C3Forget", serial, gain=0.125)
    stop(player)
    panel.line(f"REMOVED {serial}")
    row(panel, "C3Forget", source="Profil mémorisé", gain=0.125)
    close_panel(panel)
    wait(
        lambda: key in json.loads(history.read_text())["known"]
        and key not in json.loads(history.read_text())["forgotten"],
        "revived entry persisted",
    )
    document = json.loads(history.read_text())
    assert key in document["known"] and key not in document["forgotten"]
    assert all(
        "volume-scout" not in k and "Probe" not in k for k in document["known"]
    ), document
    assert document["known"]["application.name:Earlier"]["mute"] is None
    assert history.stat().st_mode & 0o777 == 0o600
    # Rust is fully closed before constructing the genuine reference window.
    # Patch the detector before Panel.__init__, including initial refresh.
    with patch.object(gains, "is_ducking", return_value=False):
        app = gains.Adw.Application(application_id="local.GainsAudio")
        app.register(None)
        window = gains.Panel(app)
        window.present()
        wait(
            lambda: window.get_mapped()
            and any(r.get_title() == "C3Forget" for r in window.rows),
            "real Python rollback window",
        )
        assert window.history.known[key]["volume"] == 0.125
        assert list(window.history.known) == list(document["known"])
        window.refresh()
        window.history.save()
        assert json.loads(history.read_text()) == document
        window.close()
        window.core.disconnect()
        while gains.GLib.MainContext.default().iteration(False):
            pass
    graph(witness, baseline, [])
    print("ROLLBACK Python actual Panel read/write preserved Rust history", flush=True)


def storage_case(stack, binary, history, case):
    path = history.path
    if case == "corrupt":
        path.write_text('{"known":')
    else:
        path.parent.chmod(0o500)
    before = path.read_bytes()
    panel = CorrectionPanel(stack, binary)
    panel.line("READY 1")
    panel.view(
        lambda v: "Les changements sont temporaires" in v["status"],
        "history failure visible",
    )
    assert path.read_bytes() == before
    if case == "retry":
        path.parent.chmod(0o700)
        panel.send("retry")
        panel.view(lambda v: v["status"] == "Connecté", "save recovered")
        assert gains.History(path).known["application.name:" + WITNESS]["volume"] == 0.5
    close_panel(panel)
    if case == "corrupt":
        assert path.read_bytes() == before


def run(binary, case):
    assert os.environ.get("SCOUT_ISOLATED") == "1"
    assert Path("/proc/1/comm").read_text().strip() == "bwrap"
    assert os.environ.get("GDK_BACKEND") == "broadway" and os.environ.get(
        "BROADWAY_DISPLAY"
    )
    runtime = os.environ["XDG_RUNTIME_DIR"]
    bus = os.environ["DBUS_SESSION_BUS_ADDRESS"]
    assert bus.startswith("unix:")
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        home = Path(folder)
        repro.session(stack, home, False)
        os.environ.update(
            XDG_RUNTIME_DIR=runtime,
            DBUS_SESSION_BUS_ADDRESS=bus,
            VOLUME_SCOUT_BENCH="1",
            LANGUAGE="fr",
            LC_ALL="fr_CA.UTF-8",
            SCOUT_CASE=case,
        )
        # Genuine Python writer supplies the initial nullable, ordered fixture.
        history = gains.History(home / "gains-audio/history.json")
        history.observe(
            "application.name:Earlier", "Earlier", 0.000061, None, live=False
        )
        history.save()
        witness_player, witness = play(stack, name=WITNESS)
        configure(witness, 0.5, False, PEER)
        baseline = observed(witness)
        verify(baseline, 0.5, True)
        if case in ("retry", "corrupt"):
            storage_case(stack, binary, history, case)
        elif case in ("codex", "omitted"):
            codex(stack, binary, witness, baseline, case == "omitted")
        elif case == "forget":
            forget(stack, binary, home, witness, baseline)
        else:
            panel = start_panel(stack, binary)
            if case in ("live", "live-loss", "live-close"):
                live(stack, panel, witness, baseline, case)
            else:
                notify(stack, panel, witness, baseline, case)
        assert observed(witness) == baseline
        stop(witness_player)
        saved("application.name:" + WITNESS, 0.5, True)
        _, returned = play(stack, name=WITNESS)
        wait(lambda: observed(returned).get("volume") == 0.5, "witness next playback")
        verify(observed(returned), 0.5, True)
        graph(returned, observed(returned), [])
        print(f"PASS: parity {case}")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 3 or sys.argv[2] not in CASES:
        sys.exit("Usage: python3 -B audio/check_parity.py BINARY " + "|".join(CASES))
    run(Path(sys.argv[1]).resolve(strict=True), sys.argv[2])
