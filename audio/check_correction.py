"""Drive the mapped Reset button and independently inspect graph and disk."""

from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading

import gains
import repro
from check_profiles import STATE, fingerprint, seed
from check_rust import KEY, CHANNELS, configure, nodes, observed, play, wait
from check_rust_panel import Panel

LOSSES = ("before", "after", "read-loss")
VETOES = ("veto-active", "veto-unknown", "veto-stale", "veto-final")
CASES = (
    *LOSSES,
    *VETOES,
    "happy",
    "voluntary",
    "race",
    "close",
    "cancel",
    "diverge",
    "refusals",
)
WITNESS = "C2Witness"
PEER = [0.75, 0.25]


class CorrectionPanel(Panel):
    def __init__(self, stack, binary):
        self.transcript = []
        self.eof = threading.Event()
        super().__init__(stack, binary)

    def read(self):
        for line in self.child.stdout:
            self.transcript.append(line.strip())
            self.lines.put(line)
        self.lines.put(None)
        self.eof.set()

    def line(self, text):
        self.expect_line(lambda line: line.strip() == text, text)

    def finish(self, case):
        if case != "close":
            self.send("close")
        assert self.child.wait(timeout=5) == 0 and self.eof.wait(2)

        def count(tag):
            return sum(line.startswith(tag + " ") for line in self.transcript)

        called = case in ("happy", "after", "read-loss", "diverge")
        assert count("ATTEMPT") == count("REQUESTED") == int(called), self.transcript
        assert count("READ") == int(called and case != "after"), self.transcript
        assert count("TERMINAL") == int(
            case not in ("voluntary", "refusals")
        ), self.transcript
        player = case not in ("voluntary", "refusals", *VETOES[:3])
        assert count("PREPARED") == count("REAPED") == int(player), self.transcript
        if player:
            prepared = next(
                line for line in self.transcript if line.startswith("PREPARED ")
            )
            _, serial, pid = prepared.split()
            assert (
                f"REAPED {pid}" in self.transcript and not Path(f"/proc/{pid}").exists()
            )
            for line in self.transcript:
                if line.startswith("{"):
                    assert not any(
                        f"#{serial} " in detail
                        for _, detail in json.loads(line)["rows"]
                    )
        print(
            " / ".join(
                line
                for line in self.transcript
                if line.split()[0]
                in (
                    "READY",
                    "CORE_LOST",
                    "PREPARED",
                    "ATTEMPT",
                    "REQUESTED",
                    "QUEUED",
                    "READ",
                    "REAPED",
                    "TERMINAL",
                )
            )
        )


def verify(props, gain, peer=False):
    assert props["volume"] == gain and props["mute"] is (not peer), props
    assert props["channelMap"] == ["FL", "FR"], props
    assert props["channelVolumes"] == (PEER if peer else CHANNELS), props


def disconnect(stack, home, panel, server, case):
    server.terminate()
    assert server.wait(timeout=3) == 0
    terminal, message = {
        "before": ("not-sent", "Correction non envoyée"),
        "after": ("unconfirmed", "Correction non confirmée"),
        "read-loss": ("read-back", "Relecture fraîche du flux temporaire acquise"),
    }[case]
    panel.line("CORE_LOST 1")
    panel.line("TERMINAL " + terminal)
    panel.view(
        lambda v: "Déconnecté" in v["status"] and message in v["correction"],
        "private server loss",
    )
    # Only the core is needed to prove discovery on a second connection.
    repro.start(stack, "pipewire")
    wait(lambda: (home / "pipewire-0").exists(), "replacement private socket")
    panel.send("reconnect")
    panel.line("READY 2")
    panel.view(
        lambda v: v["status"] == "Connecté" and message in v["correction"],
        "new connection, old result retained",
    )
    assert not list(nodes(None))


def exercise(stack, home, server, panel, case, witness, baseline):
    panel.line("READY 1")

    def displayed(v):
        return any(
            r[0] == "ScoutBench" and "Profil mémorisé" in r[1] for r in v["rows"]
        )

    panel.view(displayed, "inactive saved target")
    if case == "refusals":
        for name in ("Notification partagée", "ScoutOther", "Earlier", WITNESS):
            panel.send("click " + name)
            panel.line("CLICK_REFUSED")
        assert len(list(nodes(None))) == 1
        return
    if case == "voluntary":
        assert len(list(nodes(None))) == 1
        return
    panel.send("click ScoutBench")
    panel.line("CLICKED")
    if case in VETOES:
        panel.line("TERMINAL not-sent")
        panel.view(lambda v: "Veto de dictée" in v["correction"], "veto visible")
        return
    prepared = panel.expect_line(
        lambda line: line.startswith("PREPARED "), "temporary player validated"
    )
    _, temporary, child = prepared.split()
    temporary = int(temporary)
    verify(observed(temporary), 0.25)
    assert observed(witness) == baseline
    if case == "race":
        rival, serial = play(stack)
        configure(serial, 0.25, True, CHANNELS)
        panel.expect_line(
            lambda line: line.startswith(f"OBSERVED {serial} "), "concurrent arrival"
        )
        rival.terminate()
        rival.wait(timeout=3)
        panel.line(f"REMOVED {serial}")
    if case == "close":
        panel.send("close")
        return
    if case != "before":
        panel.send("cancel" if case == "cancel" else "proceed")
    if case in ("race", "cancel"):
        panel.line("TERMINAL not-sent")
        return
    if case != "before":
        panel.line(f"ATTEMPT {temporary}")
        panel.line(f"REQUESTED {temporary}")
    if case == "read-loss":
        panel.line(f"READ {temporary}")
    if case in LOSSES:
        disconnect(stack, home, panel, server, case)
        return
    value = 1
    if case == "happy":
        panel.line(f"QUEUED {temporary} 0.25")
    else:
        # An independent writer changes the live stream between request and read.
        wait(lambda: observed(temporary)["volume"] == 1, "first requested gain")
        value = 0.375
        configure(temporary, value, True, CHANNELS)
        panel.send("modified")
    panel.line(f"READ {temporary}")
    verify(observed(temporary), value)
    assert observed(witness) == baseline
    panel.send("finish")
    panel.line(f"REAPED {child}")
    panel.line("TERMINAL read-back")
    wait(
        lambda: gains.saved_profiles().get(KEY, {}).get("volume") == value,
        "corrected disk profile",
    )
    verify(gains.saved_profiles()[KEY], value)
    details = details_for(value)

    def confirmed(v):
        text = v["correction"]
        return all(
            part in text
            for part in (
                "Demande pour ScoutBench : gain 1",
                f"Gain demandé à 1 sur le flux temporaire #{temporary}",
                f"Relecture du flux temporaire #{temporary} : {details}",
                f"Profil relu après fermeture : {details}",
                "Prochaine lecture réelle : pas encore observée",
            )
        ) and (value == 1 or "diffèrent de la demande" in text)

    panel.view(confirmed, "mapped temporary and saved observations")


def details_for(value):
    return f"gain {value} · son coupé · FL 0,125 · FR 0,5".replace(".", ",")


def reopen(stack, panel, case, witness_player, witness, baseline):
    expected = {"voluntary": 0.5, "happy": 1, "diverge": 0.375}.get(case, 0.25)
    verify(gains.saved_profiles()[KEY], expected)
    player, serial = play(stack)
    wait(lambda: observed(serial).get("volume") == expected, "real reopened gain")
    verify(observed(serial), expected)
    assert observed(witness) == baseline

    def real(v):
        if not any(
            title == "ScoutBench" and f"#{serial} · {details_for(expected)}" in detail
            for title, detail in v["rows"]
        ):
            return False
        return (
            case not in ("happy", "diverge")
            or f"Prochaine lecture réelle #{serial} : {details_for(expected)}"
            in v["correction"]
        )

    panel.view(real, "real playback mapped")
    player.terminate()
    player.wait(timeout=3)
    witness_player.terminate()
    witness_player.wait(timeout=3)
    key = "application.name:" + WITNESS
    wait(
        lambda: gains.saved_profiles().get(key, {}).get("volume") == 0.5,
        "witness disk profile",
    )
    verify(gains.saved_profiles()[key], 0.5, True)
    _, serial = play(stack, name=WITNESS)
    wait(lambda: observed(serial).get("volume") == 0.5, "witness reopened")
    verify(observed(serial), 0.5, True)
    wait(lambda: len(list(nodes(None))) == 1, "only witness remains")


def run(binary, case):
    assert os.environ.get("SCOUT_ISOLATED") == "1"
    assert Path("/proc/1/comm").read_text().strip() == "bwrap"
    assert os.environ["GDK_BACKEND"] == "broadway" and os.environ["BROADWAY_DISPLAY"]
    runtime = os.environ["XDG_RUNTIME_DIR"]
    bus = os.environ["DBUS_SESSION_BUS_ADDRESS"]
    assert bus.startswith("unix:")
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        home = Path(folder)
        server = repro.session(stack, home, False)
        os.environ.update(
            XDG_RUNTIME_DIR=runtime,
            DBUS_SESSION_BUS_ADDRESS=bus,
            VOLUME_SCOUT_BENCH="1",
            LANGUAGE="fr",
            LC_ALL="fr_CA.UTF-8",
            SCOUT_CASE=case,
        )
        seed(stack, home / STATE)
        history = home / "gains-audio/history.json"
        history.parent.mkdir()
        history.write_text(
            json.dumps(
                {
                    "known": {
                        "application.name:Earlier": {
                            "title": "Earlier",
                            "volume": 0.125,
                            "mute": False,
                        }
                    },
                    "forgotten": [],
                }
            )
        )
        original = fingerprint(history)
        witness_player, witness = play(stack, name=WITNESS)
        configure(witness, 0.5, False, PEER)
        baseline = observed(witness)
        verify(baseline, 0.5, True)
        verify(gains.saved_profiles()[KEY], 0.25)
        if case == "voluntary":
            player, serial = play(stack)
            configure(serial, 0.5, True, CHANNELS)
            player.terminate()
            player.wait(timeout=3)
            wait(
                lambda: gains.saved_profiles().get(KEY, {}).get("volume") == 0.5,
                "voluntary gain",
            )
        panel = CorrectionPanel(stack, binary)
        exercise(stack, home, server, panel, case, witness, baseline)
        if case not in LOSSES:
            assert observed(witness) == baseline
            if case != "close":
                reopen(stack, panel, case, witness_player, witness, baseline)
            assert (
                subprocess.check_output(
                    ["pactl", "get-default-sink"], text=True
                ).strip()
                == "TestSink"
            )
        panel.finish(case)
        assert fingerprint(history) == original
        print(f"PASS: correction {case}")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 3 or sys.argv[2] not in CASES:
        sys.exit(
            "Usage: python3 -B audio/check_correction.py BINARY " + "|".join(CASES)
        )
    run(Path(sys.argv[1]).resolve(strict=True), sys.argv[2])
