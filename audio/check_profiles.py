"""Check late discovery and live precedence on a disposable WirePlumber server."""

from contextlib import ExitStack
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

import gains
import repro
from check_rust import CHANNELS, KEY, Probe, configure, nodes, observed, play, wait

ESCAPED = "Scout [Test] é"
APP_ID = "application.id:ScoutOther"
STATE = "wireplumber/stream-properties"


def fingerprint(path):
    info = path.stat()
    return info.st_ino, info.st_mtime_ns, path.read_bytes()


def rows(probe):
    probe.send("profiles")
    return probe.expect("profiles")["rows"]


def compare_saved(probe):
    expected = [
        dict(
            source="saved",
            key=key,
            volume=entry["volume"],
            mute=entry.get("mute"),
            channels=entry.get("channelVolumes"),
        )
        for key, entry in sorted(gains.saved_profiles().items())
    ]
    actual = rows(probe)
    assert actual == expected, (actual, expected)


def seed(stack, path):
    # The application under test starts only after all four clients have left.
    for name, options, gain in [
        ("ScoutBench", [], 0.25),
        (ESCAPED, [], 0.5),
        ("ScoutBench", ["--property=application.id=ScoutOther"], 0.125),
        ("ScoutBench", ["--property=media.role=Notification"], 0.0625),
    ]:
        player, serial = play(stack, *options, name=name)
        configure(serial, gain, True, CHANNELS)
        player.terminate()
        player.wait(timeout=3)
        wait(lambda: not list(nodes(None)), "all playback streams to close")

    def saved():
        return {
            key: value["volume"] for key, value in gains.saved_profiles().items()
        } == {
            KEY: 0.25,
            "application.name:" + ESCAPED: 0.5,
            APP_ID: 0.125,
        } and "Output/Audio:media.role:Notification=" in path.read_text()

    wait(saved, "WirePlumber profiles by name, ID and role")
    assert r"Scout\s\oTest\c\sé" in path.read_text()


def inspect(stack, binary, home):
    path = home / STATE
    seed(stack, path)
    original = fingerprint(path)
    probe = Probe(stack, binary, "--inspect")
    compare_saved(probe)
    assert fingerprint(path) == original and not list(nodes(None))
    print(
        "PASS: late launch, 3 saved profiles, escaped name, ID, shared role excluded, no file change"
    )

    # Freeze the actual file in a separate state directory so that a stale
    # saved value is deterministic even if WirePlumber saves immediately.
    fixture = home / "fixture"
    copy = fixture / STATE
    copy.parent.mkdir(parents=True)
    with patch.dict(os.environ, XDG_STATE_HOME=str(fixture)):
        frozen = Probe(stack, binary, "--inspect")
        compare_saved(frozen)
        assert not copy.exists()
        copy.write_bytes(
            original[2] + b"Output/Audio:application.name:Broken={bad json}\n"
        )
        before = fingerprint(copy)
        compare_saved(frozen)
        assert fingerprint(copy) == before
        print("PASS: absent file and malformed line, valid entries retained")

    core, manager = gains.connect_audio()
    stack.callback(core.disconnect)
    # Exercise the panel's row selection without a window or history writes.
    panel = SimpleNamespace(
        manager=manager,
        is_probe=lambda _: False,
        history=gains.History(None),
        read_only=True,
    )

    def check_live(expected):
        def python_rows():
            with patch.dict(os.environ, XDG_STATE_HOME=str(fixture)):
                entries = gains.Panel.entries(panel, True)
            return {
                int(row[2]): row[3] for row in entries if row[0] == KEY and row[2]
            } == expected

        wait(python_rows, "Python live rows")
        for client in (probe, frozen):
            selected = [row for row in rows(client) if row["key"] == KEY]
            assert all(row["source"] == "live" for row in selected), selected
            assert len(selected) == len(expected)
            assert {r["serial"]: r["volume"] for r in selected} == expected, selected
            for row in selected:
                assert row["mute"] and row["channels"] == CHANNELS

    players = []
    expected = {}
    for gain in (0.5, 0.125):
        player, serial = play(stack)
        players.append((player, serial))
        configure(serial, gain, True, CHANNELS)
        for client in (probe, frozen):
            client.state(serial, gain)
        expected[serial] = gain
        check_live(expected)

    live_before = {s: observed(s) for s in expected}
    for serial in expected:
        probe.send(f"reset {serial} {KEY}")
        probe.expect("rejected", reason="read-only")
    assert {s: observed(s) for s in expected} == live_before
    print("PASS: live gains 0.5 and 0.125 override saved 0.25, both resets refused")

    for player, serial in players:
        player.terminate()
        player.wait(timeout=3)
        for client in (probe, frozen):
            client.expect("removed", serial)
        del expected[serial]
        if expected:
            check_live(expected)
    wait(
        lambda: gains.saved_profiles().get(KEY, {}).get("volume") == 0.125,
        "updated shared profile",
    )
    compare_saved(probe)
    with patch.dict(os.environ, XDG_STATE_HOME=str(fixture)):
        compare_saved(frozen)
    assert fingerprint(copy) == before
    for client in (probe, frozen):
        client.send("quit")
        assert client.child.wait(timeout=3) == 0
    print("PASS: after both close, saved 0.125 on server vs 0.25 in unchanged fixture")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        sys.exit(
            "Usage: python3 -B audio/check_profiles.py PATH_TO_PROBE (assertions required)"
        )
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        repro.session(stack, Path(folder), False)
        inspect(stack, binary, Path(folder))
