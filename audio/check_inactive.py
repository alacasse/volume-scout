"""Compare inactive-profile correction on a disposable audio server only."""

import argparse
import errno
import json
import queue
import time
from contextlib import ExitStack
from pathlib import Path
import subprocess as sp
import tempfile
from types import MethodType, SimpleNamespace
from unittest.mock import patch

import gains
import repro
from check_rust import (
    CHANNELS,
    KEY,
    Probe,
    configure,
    node_for,
    nodes,
    observed,
    play,
    wait,
)


def saved(volume, channels=CHANNELS):
    def check():
        entry = gains.saved_profiles().get(KEY, {})
        if (
            entry.get("volume") == volume
            and entry.get("mute") is True
            and entry.get("channelVolumes") == channels
        ):
            return entry

    return wait(check, f"saved gain {volume}, mute and channels {channels}")


def stop(player, serial):
    player.terminate()
    player.wait(timeout=3)
    wait(
        lambda: all(
            int(n["info"]["props"]["object.serial"]) != serial for n in nodes(None)
        ),
        "player removal",
    )


def seed(stack, channels=CHANNELS):
    player, serial = play(stack, channels=len(channels))
    configure(serial, 0.25, True, channels)
    stop(player, serial)
    saved(0.25, channels)


def assert_stream(serial, volume):
    state = observed(serial)
    assert state["volume"] == volume, state
    assert state["mute"] is True and state["channelVolumes"] == CHANNELS, state
    assert state["channelMap"] == ["FL", "FR"], state
    return state


def no_target():
    return not list(nodes("ScoutBench"))


def python_restore(stack):
    core, manager = gains.connect_audio()
    stack.callback(core.disconnect)
    panel = SimpleNamespace(core=core, manager=manager, probe=None)
    for method in ("is_probe", "apply", "close_probe"):
        setattr(panel, method, MethodType(getattr(gains.Panel, method), panel))
    panel.message = lambda text: None
    panel.refresh = lambda: None
    stack.callback(panel.close_probe)
    with patch.object(gains, "is_ducking", return_value=False):
        gains.Panel.restore(panel, None, KEY, None)
        assert panel.probe is not None
        wait(lambda: panel.probe is None, "Python silent stream cleanup")
    wait(no_target, "Python temporary stream removal")


def check(stack, binary, control):
    witness, peer = play(stack, name="ScoutWitness")
    configure(peer, 0.5, False, [0.75, 0.25])
    peer_before = observed(peer)
    seed(stack)
    if control:
        player, serial = play(stack)
        assert_stream(serial, 0.25)
        assert observed(peer) == peer_before
        stop(player, serial)
        saved(0.25)
        print(
            "CONTROL: no correction; saved and reopened at 0.25, mute, channels and witness preserved"
        )
        return

    inspect = Probe(stack, binary, "--inspect")
    inspect.send(f"prepare {KEY}")
    inspect.expect("rejected", reason="read-only")
    assert no_target()
    saved(0.25)
    inspect.send("quit")
    assert inspect.child.wait(timeout=3) == 0
    print("PASS: inspect refuses inactive correction without a temporary stream")

    results = {}
    for writer in ("Rust", "Python"):
        if writer == "Rust":
            probe = Probe(stack, binary, "--inactive")
            probe.send(f"prepare {KEY}")
            serial = probe.expect("prepared")["serial"]
            assert_stream(serial, 0.25)
            probe.send("apply")
            probe.expect("requested", serial)
            probe.expect("closed", serial)
            probe.send("quit")
            assert probe.child.wait(timeout=3) == 0
        else:
            seed(stack)
            python_restore(stack)
        wait(no_target, f"{writer} temporary stream cleanup")
        remembered = saved(1)
        player, serial = play(stack)
        reopened = assert_stream(serial, 1)
        fields = ("volume", "mute", "channelVolumes", "channelMap")
        results[writer] = {k: remembered[k] for k in fields}
        assert results[writer] == {k: reopened[k] for k in fields}
        stop(player, serial)

        assert observed(peer) == peer_before
        stop(witness, peer)
        witness, peer = play(stack, name="ScoutWitness")
        previous = peer_before
        peer_before = observed(peer)
        witness_saved = gains.saved_profiles()["application.name:ScoutWitness"]
        for field in fields:
            assert previous[field] == peer_before[field] == witness_saved[field]
        print(
            f"PASS: {writer} inactive 0.25 -> 1; saved/reopened gain, mute, asymmetric channels, witness and cleanup"
        )
    assert results["Rust"] == results["Python"], results

    seed(stack)
    competitor, serial = play(stack)
    before = observed(serial)
    early = Probe(stack, binary, "--inspect")
    early.send("profiles")
    rows = early.expect("profiles")["rows"]
    selected = [row for row in rows if row["key"] == KEY]
    assert len(selected) == 1 and selected[0]["source"] == "live", selected
    assert selected[0]["serial"] == serial and selected[0]["volume"] == 0.25
    early.send("quit")
    assert early.child.wait(timeout=3) == 0
    print("PASS: immediate inspect includes the already-open stream")
    probe = Probe(stack, binary, "--inactive")
    # Intentionally queue immediately: discovery must precede the decision.
    probe.send(f"prepare {KEY}")
    probe.expect("rejected", reason="busy")
    assert observed(serial) == before and observed(peer) == peer_before
    assert len(list(nodes("ScoutBench"))) == 1
    probe.send("quit")
    assert probe.child.wait(timeout=3) == 0
    stop(competitor, serial)
    print("PASS: already-open competitor rejected even with command queued at startup")

    seed(stack)
    probe = Probe(stack, binary, "--inactive")
    probe.send(f"prepare {KEY}")
    temporary = probe.expect("prepared")["serial"]
    assert_stream(temporary, 0.25)
    competitor, serial = play(stack)
    before = observed(serial)
    probe.state(serial, 0.25)
    probe.send("apply")
    probe.expect("rejected", reason="busy")
    wait(
        lambda: len(list(nodes("ScoutBench"))) == 1, "aborted temporary stream removal"
    )
    assert observed(serial) == before and observed(peer) == peer_before
    stop(competitor, serial)
    saved(0.25)
    print(
        "PASS: competitor arriving during operation refused, temporary cleaned, no gain change"
    )

    probe.send(f"prepare {KEY}")
    temporary = probe.expect("prepared")["serial"]
    competitor, serial = play(stack)
    probe.state(serial, 0.25)
    stop(competitor, serial)
    probe.expect("removed", serial)
    probe.send("apply")
    probe.expect("rejected", reason="busy")
    wait(no_target, "transient competitor abort cleanup")
    saved(0.25)
    assert observed(peer) == peer_before
    print("PASS: disappearing competitor still aborts correction")

    # Drop only the disposable player's node. Even a new stream with the
    # same name, label, binary and levels must not inherit the pending write.
    probe.send(f"prepare {KEY}")
    temporary = probe.expect("prepared")["serial"]
    target = node_for(temporary)
    props = target["info"]["props"]
    assert props["application.name"] == "ScoutBench"
    assert props["media.name"] == "Volume Scout probe"
    assert props["application.process.binary"] == "pacat"
    sp.run(["pw-cli", "destroy", str(target["id"])], check=True, timeout=3)
    probe.expect("removed", temporary)
    replacement, serial = play(stack, "--stream-name=Volume Scout probe")
    assert serial != temporary
    probe.state(serial, 0.25)
    before = observed(serial)
    probe.send("apply")
    probe.expect("rejected", reason="changed")
    assert observed(serial) == before and observed(peer) == peer_before
    stop(replacement, serial)
    saved(0.25)
    print("PASS: same-label replacement cannot inherit the prepared write")

    notification, serial = play(
        stack, "--property=media.role=Notification", name="ScoutNotification"
    )
    configure(serial, 0.125, True, CHANNELS)
    stop(notification, serial)
    state_path = Path.home() / "wireplumber/stream-properties"
    wait(
        lambda: "Output/Audio:media.role:Notification=" in state_path.read_text(),
        "shared role saved",
    )
    notification_state = next(
        line
        for line in state_path.read_text().splitlines()
        if line.startswith("Output/Audio:media.role:Notification=")
    )
    for key in ("media.role:Notification", "application.name:Wrong"):
        probe.send(f"prepare {key}")
        probe.expect("rejected", reason="key")
        assert no_target()
    saved(0.25)
    assert notification_state in state_path.read_text().splitlines()
    print("PASS: shared Notification and outside-target keys rejected")
    probe.send(f"prepare {KEY}")
    probe.expect("prepared")
    probe.send("quit")
    assert probe.child.wait(timeout=3) == 0
    wait(no_target, "quit during prepared operation cleanup")
    saved(0.25)
    print(
        "PASS: quit during preparation cleans the temporary stream without correction"
    )

    # Last: a real four-channel saved profile, never a hand-edited state fixture.
    multi = [0.125, 0.5, 0.25, 0.75]
    seed(stack, multi)
    assert not gains.can_probe(KEY, gains.saved_profiles()[KEY])
    probe = Probe(stack, binary, "--inactive")
    probe.send(f"prepare {KEY}")
    probe.expect("rejected", reason="layout")
    assert no_target()
    saved(0.25, multi)
    assert observed(peer) == peer_before
    probe.send("quit")
    assert probe.child.wait(timeout=3) == 0
    print(
        "PASS: actual multichannel profile rejected, saved state and witness preserved"
    )


def validate_interrupted(trace, serial, pid):
    """Validate all events, including events an expect-style reader would discard."""
    expected = [
        dict(event="prepared", serial=serial),
        dict(event="armed", serial=serial, pid=pid),
        dict(event="attempt", serial=serial),
        dict(event="requested", serial=serial),
        dict(event="disconnected", id=0, res=-errno.EPIPE),
        dict(event="reaped", serial=serial, pid=pid, calls=1),
        dict(event="unconfirmed", serial=serial, reason="disconnected"),
    ]
    initial = dict(
        event="state", serial=serial, key=KEY, volume=0.25, mute=True, channels=CHANNELS
    )
    last_state = None
    actual = []
    for event in trace:
        if event["event"] == "state":
            # A new player can report defaults before WirePlumber restores it.
            assert event["key"] == KEY and event["serial"] == serial, trace
            if actual:
                assert actual[-1]["event"] in ("prepared", "armed"), trace
                assert event == initial, trace
            last_state = event
        elif event["event"] == "removed":
            assert expected[3] in actual, trace
            assert event == dict(event="removed", serial=serial), trace
        else:
            if event["event"] == "prepared":
                assert last_state == initial, trace
            actual.append(event)
    assert actual == expected, (actual, expected)


def interrupted(stack, binary, server):
    _, peer = play(stack, name="ScoutWitness")
    configure(peer, 0.5, False, [0.75, 0.25])
    peer_before = observed(peer)
    seed(stack)
    errors = stack.enter_context(tempfile.TemporaryFile(mode="w+t"))
    probe = Probe(stack, binary, "--inactive", "--interrupt-test", stderr=errors)
    trace = []
    deadline = time.monotonic() + 15

    def receive(kind=None):
        while True:
            remaining = deadline - time.monotonic()
            assert remaining > 0, ("trace deadline", trace)
            try:
                line = probe.lines.get(timeout=remaining)
            except queue.Empty:
                raise AssertionError(("trace deadline", trace))
            if line is None:
                assert kind is None, ("premature EOF", kind, trace)
                return None
            event = json.loads(line)
            trace.append(event)
            if kind is None or event["event"] == kind:
                return event

    probe.send(f"prepare {KEY}")
    serial = receive("prepared")["serial"]
    assert_stream(serial, 0.25)
    probe.send(f"hold {serial}")
    armed = receive("armed")
    pid = armed["pid"]
    assert armed["serial"] == serial
    assert int(node_for(serial)["info"]["props"]["application.process.id"]) == pid
    assert Path(f"/proc/{pid}").exists()
    assert observed(peer) == peer_before
    probe.send("apply")
    assert receive("requested")["serial"] == serial
    peer_now = observed(peer)
    assert peer_now == peer_before, peer_now
    assert peer_now["volume"] == 0.5 and peer_now["mute"] is False, peer_now
    assert peer_now["channelVolumes"] == [0.75, 0.25], peer_now
    assert peer_now["channelMap"] == ["FL", "FR"], peer_now
    assert server.poll() is None
    server.terminate()
    server_status = server.wait(timeout=3)
    while receive() is not None:
        pass
    print(json.dumps(trace), flush=True)
    assert server_status == 0, server_status
    assert probe.child.wait(timeout=3) == 1, trace
    errors.seek(0)
    stderr = errors.read()
    assert stderr.splitlines()[-1:] == ['Error: "PipeWire disconnected"'], stderr
    validate_interrupted(trace, serial, pid)
    assert not Path(f"/proc/{pid}").exists(), ("temporary player survived", pid)
    print(
        "PASS: interrupted inactive correction; witness at 0.5, one attempt, "
        "disconnected, reaped, unconfirmed, controlled exit"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=lambda p: Path(p).resolve(strict=True))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--interrupted", action="store_true")
    mode.add_argument(
        "--control", action="store_true", help="Run only the uncorrected control"
    )
    args = parser.parse_args()
    if not __debug__:
        parser.error("assertions required")
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        server = repro.session(stack, Path(folder), False)
        if args.interrupted:
            interrupted(stack, args.binary, server)
        else:
            check(stack, args.binary, args.control)


if __name__ == "__main__":
    main()
