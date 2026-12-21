"""Exercise mapped Rust GTK labels on a disposable audio server and display."""

from contextlib import ExitStack
import json
import os
from pathlib import Path
import queue
import sys
import subprocess
import socket
import struct
import select
import threading
from unittest.mock import patch
import tempfile

import gains
import repro
from check_profiles import fingerprint, seed, STATE
from check_rust import Probe, CHANNELS, KEY, configure, nodes, observed, play, wait


class NativeTrace:
    """Forward the synthetic panel connection and inspect outgoing headers only."""

    def __init__(self, stack, home):
        self.home = home
        self.listener = stack.enter_context(socket.socket(socket.AF_UNIX))
        self.listener.bind(str(home / "panel-remote"))
        self.listener.listen(1)
        self.listener.settimeout(10)
        self.methods = []
        self.pending = bytearray()
        self.complete = False
        self.thread = threading.Thread(target=self.forward, daemon=True)
        self.thread.start()

    def forward(self):
        client, _ = self.listener.accept()
        with client, socket.socket(socket.AF_UNIX) as server:
            server.connect(str(self.home / "pipewire-0"))
            peers = {client: server, server: client}
            while peers:
                ready, _, _ = select.select(list(peers), [], [], 15)
                assert ready, "relay timeout"
                for source in ready:
                    target = peers[source]
                    chunk, fds, flags, _ = socket.recv_fds(source, 65536, 64)
                    try:
                        assert not flags & socket.MSG_CTRUNC
                        if not chunk:
                            target.shutdown(socket.SHUT_WR)
                            del peers[source]
                            continue
                        if source is client:
                            self.record(chunk)
                        sent = socket.send_fds(target, [chunk], fds) if fds else 0
                        target.sendall(chunk[sent:])
                    finally:
                        for fd in fds:
                            os.close(fd)
        self.complete = True

    def record(self, chunk):
        self.pending.extend(chunk)
        while len(self.pending) >= 16:
            obj, word, seq, _ = struct.unpack_from("=IIII", self.pending)
            end = 16 + (word & 0xFFFFFF)
            if len(self.pending) < end:
                break
            self.methods.append((obj, word >> 24, seq))
            del self.pending[:end]

    def check(self):
        self.thread.join(timeout=3)
        assert self.complete and not self.pending
        # Native v3 headers, core.h/client.h/node.h on the tested stack.
        # Core Hello, client properties, GetRegistry, two Syncs. After
        # discovery each of our five players needs one bind + subscribe.
        # Reject even a SetParam that would leave the observed gain unchanged.
        assert [seq for _, _, seq in self.methods] == list(range(15)), self.methods
        assert [(obj, op) for obj, op, _ in self.methods[:5]] == [
            (0, 1),
            (1, 2),
            (0, 5),
            (0, 2),
            (0, 2),
        ], self.methods
        for bind, sub in zip(self.methods[5::2], self.methods[6::2]):
            assert bind[:2] == (2, 1) and sub[0] >= 3 and sub[1] == 1, self.methods
        print("Read-only trace: 5 binds, 5 subscriptions, no SetParam or CreateObject")


class Panel(Probe):
    def expect_line(self, predicate, description):
        def match():
            try:
                line = self.lines.get_nowait()
            except queue.Empty:
                return False
            assert line is not None, f"Panel exited before {description}"
            if line.startswith("{"):
                self.latest = json.loads(line)
            return line if predicate(line) else False

        return wait(match, description)

    def view(self, predicate, description):
        def match(line):
            return line.startswith("{") and predicate(json.loads(line))

        self.expect_line(match, description)
        print(
            description + ": " + json.dumps(self.latest, ensure_ascii=False), flush=True
        )
        return self.latest


def run(binary, language):
    assert (
        os.environ.get("SCOUT_ISOLATED") == "1"
    ), "isolated harness required before connection"
    assert os.environ.get("GDK_BACKEND") == "broadway"
    assert os.environ.get("BROADWAY_DISPLAY"), "private Broadway required"
    runtime = os.environ["XDG_RUNTIME_DIR"]
    bus = os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    assert bus and "unix:" in bus, "private bus required"
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        home = Path(folder)
        server = repro.session(stack, home, False)
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = bus
        os.environ["XDG_RUNTIME_DIR"] = (
            runtime  # Broadway lives here. PipeWire has its own explicit directory.
        )
        os.environ["VOLUME_SCOUT_BENCH"] = "1"
        os.environ["LANGUAGE"] = "en_CA:fr" if language == "mixed" else ("fr" if language == "cross" else language)
        os.environ["LC_ALL"] = "en_CA.UTF-8" if language in ("en", "cross") else "fr_CA.UTF-8"
        seed(stack, home / STATE)
        history = home / "gains-audio/history.json"
        history.parent.mkdir()
        history.write_text(
            json.dumps(
                {
                    "known": {
                        "application.name:Earlier": {
                            "title": "Earlier",
                            "volume": 0.000061,
                            "mute": None,
                        },
                        "application.name:Hidden": {
                            "title": "Hidden",
                            "volume": 0.75,
                            "mute": False,
                        },
                    },
                    "forgotten": ["application.name:Hidden"],
                }
            )
        )
        # Prepopulate the saved keys so launch is a genuine no-op.
        initial = gains.History(history)
        for key, profile in gains.saved_profiles().items():
            initial.observe(key, gains.profile_title(key), profile["volume"], profile.get("mute"), live=False)
        initial.save()
        before_history = fingerprint(history)
        before_profile = fingerprint(home / STATE)
        trace = NativeTrace(stack, home)
        with patch.dict(os.environ, PIPEWIRE_REMOTE="panel-remote"):
            panel = Panel(stack, binary)
        panel.latest = None
        exercise(stack, server, panel, home, language, before_history, before_profile)
        trace.check()
        print(f"PASS: Rust panel {language}")


def exercise(stack, server, panel, home, language, before_history, before_profile):
    # Label predicates intentionally inspect mapped text, rather than a second model.
    decimal = "." if language in ("en", "cross") else ","
    if language == "cross":
        language = "fr"
    if language == "mixed":
        language = "en"

    def has(view, text):
        return text in json.dumps(view, ensure_ascii=False)

    def subtitle(source, value):
        return (
            source
            + " · gain "
            + (
                str(value)
                + (" · muted" if language == "en" else " · son coupé")
                + " · FL 0.125 · FR 0.5"
            ).replace(".", decimal)
        )

    saved = "Saved profile" if language == "en" else "Profil mémorisé"
    live = "Live #" if language == "en" else "En direct #"

    def scout(view):
        return [row for row in view["rows"] if row[0] == "ScoutBench"]

    first = panel.view(
        lambda v: scout(v) == [["ScoutBench", subtitle(saved, 0.25)]],
        "saved profile after late launch",
    )
    last = "Last observation" if language == "en" else "Dernière observation"
    unknown = "mute unknown" if language == "en" else "sourdine inconnue"
    assert first["rows"][0] == [
        "Earlier",
        f"{last} · gain 0{decimal}000061 · {unknown}",
    ], first
    assert not has(first, "Hidden"), first
    assert first["status"] == ("Connected" if language == "en" else "Connecté")
    assert len(first["rows"]) == 5
    shared = "Shared notification" if language == "en" else "Notification partagée"
    assert [shared, subtitle(saved, 0.0625)] in first["rows"], first
    assert fingerprint(history := home / "gains-audio/history.json") == before_history
    assert fingerprint(home / STATE) == before_profile
    assert not list(nodes(None)), "panel created playback stream"
    players = []
    for value in (0.5, 0.125):
        player, serial = play(stack)
        configure(serial, value, True, CHANNELS)
        players.append((player, serial))
    expected = [
        ["ScoutBench", subtitle(live + str(serial), value)]
        for (_, serial), value in zip(players, (0.5, 0.125))
    ]
    panel.view(
        lambda v: sorted(scout(v)) == sorted(expected), "distinct live stream gains"
    )
    assert len(set(s for _, s in players)) == 2
    assert len(list(nodes(None))) == 2
    snapshots = {s: observed(s) for _, s in players}
    for (serial, props), value in zip(snapshots.items(), (0.5, 0.125)):
        assert props["volume"] == value
        assert props["mute"] and props["channelVolumes"] == CHANNELS
        assert observed(serial) == props
    players[0][0].terminate()
    players[0][0].wait(timeout=3)
    panel.view(lambda v: scout(v) == [expected[1]], "remaining live stream")
    players[1][0].terminate()
    players[1][0].wait(timeout=3)
    wait(
        lambda: gains.saved_profiles().get(KEY, {}).get("volume") == 0.125,
        "updated saved profile",
    )
    panel.view(
        lambda v: scout(v) == [["ScoutBench", subtitle(saved, 0.125)]],
        "saved profile after close",
    )
    panel.send("stall")
    panel.expect_line(lambda line: line.strip() == "STALLED", "GTK stall")
    for value in (0.375, 0.625, 0.875):
        player, serial = play(stack, name="ScoutBurst")
        configure(serial, value, True, CHANNELS)
        panel.expect_line(
            lambda line: line.startswith(f"OBSERVED {serial} {value}"),
            "transient observation",
        )
        player.terminate()
        player.wait(timeout=3)
        panel.expect_line(
            lambda line: line.strip() == f"REMOVED {serial}", "transient removal"
        )
    panel.send("resume")
    panel.view(
        lambda v: any(
            ["ScoutBurst", subtitle(origin, 0.875)] in v["rows"]
            for origin in (last, saved)
        )
        or "gap" in v["status"]
        or "lacune" in v["status"],
        "last observation or explicit gap after GTK stall",
    )
    assert gains.History(history).known["application.name:Earlier"]["mute"] is None
    wait(
        lambda: gains.saved_profiles()
        .get("application.name:ScoutBurst", {})
        .get("volume")
        == 0.875,
        "final transient saved profile",
    )
    stable = fingerprint(home / STATE)
    assert not list(nodes(None))
    assert (
        subprocess.check_output(["pactl", "get-default-sink"], text=True).strip()
        == "TestSink"
    )
    server.terminate()
    assert server.wait(timeout=3) == 0
    panel.view(
        lambda v: v["status"]
        == (
            "Disconnected · live state unknown"
            if language == "en"
            else "Déconnecté · état du direct inconnu"
        ),
        "server disconnection",
    )
    panel.send("close")
    assert panel.child.wait(timeout=5) == 0
    stored = gains.History(history)
    assert stored.known[KEY]["volume"] == 0.125
    assert stored.known["application.name:ScoutBurst"]["volume"] == 0.875
    assert stored.forgotten == {"application.name:Hidden"}
    assert stored.known["application.name:Earlier"]["volume"] == 0.000061
    assert history.stat().st_mode & 0o777 == 0o600
    assert fingerprint(home / STATE) == stable


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 3 or sys.argv[2] not in ("fr", "en", "mixed", "cross"):
        sys.exit(
            "Usage: python3 -B audio/check_rust_panel.py BINARY fr|en|mixed|cross (assertions required)"
        )
    run(Path(sys.argv[1]).resolve(strict=True), sys.argv[2])
