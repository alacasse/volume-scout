"""Compare Rust with the panel's audio functions on disposable playback streams."""

from contextlib import ExitStack
import json
from pathlib import Path
import queue
import subprocess as sp
import sys
import tempfile
import threading
import time

import gains
import repro

KEY = "application.name:ScoutBench"
CHANNELS = [0.125, 0.5]


def wait(check, description):
    deadline = time.monotonic() + 8
    context = gains.GLib.MainContext.default()
    while time.monotonic() < deadline:
        context.iteration(False)
        if result := check():
            return result
        time.sleep(0.01)
    raise AssertionError(f"Timed out waiting for {description}")


def nodes(name="ScoutBench"):
    for node in json.loads(sp.check_output(["pw-dump", "-N"], timeout=3)):
        props = node.get("info", {}).get("props", {})
        if props.get("media.class") == "Stream/Output/Audio" and (
            name is None or props.get("application.name") == name
        ):
            yield node


def play(stack, *options, name="ScoutBench", channels=2):
    player = repro.start(
        stack,
        str(Path.home() / "pacat"),
        "--raw",
        "--playback",
        "--client-name=" + name,
        f"--channels={channels}",
        *options,
        "/dev/zero",
    )

    def find_player():
        for node in nodes(name):
            props = node["info"]["props"]
            if int(props.get("application.process.id", -1)) == player.pid:
                return int(props["object.serial"])

    return player, wait(find_player, "new pacat serial")


def node_for(serial):
    return next(
        n for n in nodes(None) if int(n["info"]["props"]["object.serial"]) == serial
    )


def observed(serial):
    return next(p for p in node_for(serial)["info"]["params"]["Props"] if "volume" in p)


def configure(serial, volume, mute, channels):
    params = dict(volume=volume, mute=mute, channelVolumes=channels)
    sp.run(
        [
            "pw-cli",
            "set-param",
            str(node_for(serial)["id"]),
            "Props",
            json.dumps(params),
        ],
        check=True,
        stdout=sp.DEVNULL,
        timeout=3,
    )
    wait(lambda: params.items() <= observed(serial).items(), f"setup of {serial}")


class Probe:
    def __init__(self, stack, binary, *args, stderr=None):
        self.child = sp.Popen(
            [binary, *args], stdin=sp.PIPE, stdout=sp.PIPE, stderr=stderr, text=True
        )
        stack.callback(self.close)
        self.lines = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.child.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def close(self):
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait(timeout=3)
        self.child.stdin.close()
        self.child.stdout.close()

    def send(self, text):
        print(text, file=self.child.stdin, flush=True)

    def expect(self, kind, serial=None, **fields):
        wanted = dict(event=kind, **fields)
        if serial is not None:
            wanted["serial"] = serial

        def match():
            try:
                line = self.lines.get_nowait()
            except queue.Empty:
                return False
            if line is None:
                raise AssertionError(f"Probe exited before {wanted}")
            event = json.loads(line)
            if event["event"] in ("requested", "rejected"):
                assert event == wanted, (event, wanted)
            return event if wanted.items() <= event.items() else False

        return wait(match, wanted)

    def state(self, serial, volume, mute=True, channels=CHANNELS):
        self.expect(
            "state", serial, key=KEY, volume=volume, mute=mute, channels=channels
        )


def check(stack, binary):
    core, manager = gains.connect_audio()
    stack.callback(core.disconnect)
    probe = Probe(stack, binary)

    def python_node(serial, volume, key=KEY):
        for node, values in gains.streams(manager):
            if (
                int(gains.prop(node, "object.serial")) == serial
                and values["volume"] == volume
            ):
                assert gains.profile_key(node) == key
                return node

    _, peer = play(stack)
    configure(peer, 0.5, False, [0.75, 0.25])
    probe.state(peer, 0.5, False, [0.75, 0.25])
    peer_before = observed(peer)

    target, current = play(stack)
    assert current != peer
    configure(current, 0.25, True, CHANNELS)
    probe.state(current, 0.25)
    wait(lambda: python_node(current, 0.25), "Python observation")

    def reopen(player, serial, volume):
        player.terminate()
        player.wait(timeout=3)
        probe.expect("removed", serial)
        wait(
            lambda: gains.saved_profiles().get(KEY, {}).get("volume") == volume,
            f"saved gain {volume}",
        )
        player, new = play(stack)
        assert new not in (serial, peer)
        probe.state(new, volume)
        state = observed(new)
        assert (
            state["volume"] == volume
            and state["mute"]
            and state["channelVolumes"] == CHANNELS
        )
        assert observed(peer) == peer_before
        return player, new

    old = current
    target, current = reopen(target, current, 0.25)
    print(f"Control: no correction, {old} reopened as {current} at 0.25")
    before = observed(current)
    for serial, key in [(old, KEY), (current, "application.name:Wrong")]:
        probe.send(f"reset {serial} {key}")
        probe.expect("rejected", serial)
        assert observed(current) == before and observed(peer) == peer_before
    print("PASS: stale serial and mismatched profile rejected")

    changes = {}
    for writer in ("Rust", "Python"):
        if writer == "Python":
            configure(current, 0.25, True, CHANNELS)
            probe.state(current, 0.25)
            target, current = reopen(target, current, 0.25)
        wait(
            lambda: gains.saved_profiles().get(KEY, {}).get("volume") == 0.25,
            "low saved gain before correction",
        )
        node = wait(lambda: python_node(current, 0.25), "Python target identity")
        before = observed(current)
        assert before["volume"] == 0.25
        if writer == "Rust":
            probe.send(f"reset {current} {KEY}")
            probe.expect("requested", current)
        else:
            assert gains.reset_gain(node)
        probe.state(current, 1)
        wait(lambda: python_node(current, 1), "Python readback")
        after = observed(current)
        assert after["volume"] == 1
        changes[writer] = {
            k: (before.get(k), after.get(k))
            for k in before.keys() | after.keys()
            if before.get(k) != after.get(k)
        }
        print(writer, "observed changes", changes[writer])
        # On some streams PipeWire populates empty auxiliary arrays on the first write.
        for key, change in changes[writer].items():
            if key != "volume":
                assert key in ("softVolumes", "monitorVolumes") and change == (
                    [],
                    [1, 1],
                ), (key, change)
        assert observed(peer) == peer_before, (peer_before, observed(peer))
        target, current = reopen(target, current, 1)
        print(
            f"PASS: {writer} 0.25 -> 1, saved and reopened at 1, mute and channels preserved, peer at 0.5"
        )

    assert changes["Rust"] == changes["Python"], changes
    _, other = play(stack, "--property=application.id=ScoutOther")
    configure(other, 0.125, False, [0.5, 0.75])
    other_key = "application.id:ScoutOther"
    probe.expect(
        "state", other, key=other_key, volume=0.125, mute=False, channels=[0.5, 0.75]
    )
    wait(lambda: python_node(other, 0.125, other_key), "Python application ID")
    other_before = observed(other)
    for key in [KEY, other_key]:
        probe.send(f"reset {other} {key}")
        probe.expect("rejected", other)
    assert observed(other) == other_before and observed(peer) == peer_before
    print("PASS: same name with a distinct application ID is read-only")
    probe.send("quit")
    assert probe.child.wait(timeout=3) == 0
    print("PASS: clean exit")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        sys.exit(
            "Usage: python3 -B audio/check_rust.py PATH_TO_PROBE (assertions required)"
        )
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory() as folder, ExitStack() as clients:
        with ExitStack() as server:
            repro.session(server, Path(folder), False)
            with ExitStack() as streams:
                check(streams, binary)
            # Keep a second probe connected while the disposable server exits.
            disconnected = Probe(clients, binary)
            _, serial = play(server)
            configure(serial, 0.25, True, CHANNELS)
            disconnected.state(serial, 0.25)
        disconnected.expect("disconnected")
        assert disconnected.child.wait(timeout=3) == 1
        print("PASS: probe detected server loss and exited")
