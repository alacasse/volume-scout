"""Internal entry point. Only run through run.py."""
from contextlib import ExitStack
import json
from pathlib import Path
import subprocess
import sys
import time
import tomllib

import links
from run import LINK_CASES, RELAY, SERVER, REMOTE, check_inside, check_client, client_command
from relay import Relay, check_gate, check_rights
from trace import Trace, check_rejections, failure_reason, require

APP = "org.example.ScoutGame"

DAEMON = """
context.properties = { core.daemon = true core.name = scout-test }
context.spa-libs = { support.* = support/libspa-support %s }
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-access }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-metadata }
    %s
]
"""


def graph(dump):
    nodes = {}
    for obj in json.loads(dump):
        if obj["type"] != "PipeWire:Interface:Node":
            continue
        info = obj["info"]
        props = info["props"]
        require(props["media.class"] == "Stream/Output/Audio"
                and props["application.id"] == APP and props["application.name"] == "ScoutGame",
                f"unexpected graph node: {props}")
        serial = props["object.serial"]
        require(type(serial) is int and serial not in nodes, "invalid graph serial")
        levels, = info["params"]["Props"]
        nodes[serial] = (obj["id"], (levels["volume"], levels["mute"],
                                    levels["channelVolumes"] or None))
    return nodes


def witness(expected):
    deadline = time.monotonic() + 5
    previous = None
    while time.monotonic() < deadline:
        nodes = graph(subprocess.check_output(["pw-dump"], timeout=3))
        readings = {k: levels for k, (_, levels) in nodes.items()}
        if readings == expected and nodes == previous:
            return nodes
        previous = nodes
        time.sleep(.03)
    raise TimeoutError(f"expected graph {expected}, got {previous}")


def stop(process):
    if process.poll() is None:
        process.terminate()
    process.wait(timeout=3)
    for stream in (process.stdin, process.stdout):
        if stream:
            stream.close()


def start(stack, *, direct=False, metadata=False):
    extra = (links.AUDIO_LIBS, links.MODULES) if direct else ("", "")
    config = DAEMON % extra
    if metadata:
        config += "context.objects = [ { factory = metadata args = { metadata.name = default } } ]"
    Path("daemon.conf").write_text(config)
    daemon = subprocess.Popen(["pipewire", "-c", "/tmp/daemon.conf"])
    stack.callback(stop, daemon)
    deadline = time.monotonic() + 5
    while not Path(SERVER, REMOTE).is_socket():
        require(daemon.poll() is None and time.monotonic() < deadline, "private daemon failed")
        time.sleep(.02)
    witness({})


def set_gain(nodes, serial, gain, extra=""):
    require(0 <= gain <= 1, "unsafe test value")
    subprocess.run(["pw-cli", "set-param", str(nodes[serial][0]), "Props",
                    f"{{ volume: {gain} {extra} }}"], stdout=subprocess.DEVNULL, check=True, timeout=3)


def launch_player(stack, count):
    player = subprocess.Popen([
        "pw-cat", "-p", "--channels", str(count), "--raw", "--target", "0", "-P",
        f"{{ application.id = {APP} application.name = ScoutGame }}", "-",
    ], stdin=subprocess.PIPE)
    stack.callback(stop, player)
    return player


def open_stream(stack, expected, level, channels, mute=False):
    player = launch_player(stack, len(channels))
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline and player.poll() is None:
        nodes = graph(subprocess.check_output(["pw-dump"], timeout=3))
        new = nodes.keys() - expected.keys()
        if new:
            serial, = new
            set_gain(nodes, serial, level,
                     f"channelVolumes: {channels} mute: {str(mute).lower()}")
            expected[serial] = (level, mute, channels)
            witness(expected)
            return serial, player
        time.sleep(.02)
    raise RuntimeError("failed to open synthetic playback")


KEY = f"application.id:{APP}"
CONFIG, HISTORY, PROFILES = (Path("/inputs", name) for name in
                             ("config.toml", "history.json", "stream-properties"))
TOML = f"""version = 1
[protection]
suspended = false
[applications.game]
name = "Game"
protected = true
gain = 0.8
[[applications.game.identities]]
app_id = "{APP}"
"""


def fixtures():
    CONFIG.write_text(TOML)
    HISTORY.write_text(json.dumps({"known": {KEY: {"title": "Game", "volume": 0.4,
                                                    "mute": None}}, "forgotten": []}))
    return (json.loads(HISTORY.read_text())["known"][KEY]["volume"],
            tomllib.loads(CONFIG.read_text())["applications"]["game"]["gain"])


def inject(gain):
    print(f"Injecting profile {gain} (synthetic file, no WirePlumber)", flush=True)
    prefix = f"Output/Audio:{KEY}="
    PROFILES.write_text(prefix + json.dumps({"volume": gain}) + "\n")
    key, data = PROFILES.read_text().split("=", 1)
    require(key + "=" == prefix, "incorrect injected profile")
    return json.loads(data)["volume"]


def snapshot(expected):
    return {k: levels for k, (_, levels) in witness(expected).items()}


def probe(expected):
    # Exercise the real protocol independently of the product.
    relay = Relay()
    proc = subprocess.Popen(client_command("/usr/bin/pw-dump"), stdout=subprocess.PIPE)
    relay.accept()
    out, _ = proc.communicate(timeout=5)
    require(proc.returncode == 0 and graph(out) == witness(expected), "relayed graph mismatch")
    relay.close()


def connect(stack, relay, history, requested, *, direct=False):
    args = ["--links"] if direct else []
    proc = subprocess.Popen([*client_command("/scout-bench"), CONFIG, HISTORY, PROFILES, *args],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    stack.callback(stop, proc)
    relay.accept()
    checker = links.LinkTrace if direct else Trace
    return checker(proc, history, requested)


def stereo_players(stack, *, metadata=False):
    start(stack, direct=True, metadata=metadata)
    players = {}
    with open("/dev/zero", "rb") as silence:
        for name in ("A", "B"):
            player = subprocess.Popen([
                "pw-cat", "-p", "--channels", "2", "--channel-map", "FL,FR", "--raw",
                "--target", "0", "-P", f"{{ application.id = {APP} application.name = ScoutGame "
                f"node.name = {name} adapter.auto-port-config = {{ mode = dsp position = preserve }} }}",
                "-",
            ], stdin=silence)
            stack.callback(stop, player)
            players[name] = player
    return players


def direct_links(stack, case, self_test):
    history, requested = fixtures()
    stereo_players(stack)
    steps = links.move(APP, case)
    initial = next(steps)
    if not self_test:
        relay = Relay()
        trace = connect(stack, relay, history, requested, direct=True)
        trace.initial(initial)
        relay.verify()
        initial.confirm(APP)
    previous = initial
    for current in steps:
        if self_test and "headphones" not in current.nodes:
            links.check_rejections(previous, current)
        if not self_test:
            trace.barrier(current)
            current.confirm(APP)
        previous = current
    if self_test:
        print(f"{case} driver passed. Product not exercised.")
        return
    trace.finish_links()
    relay.close()
    previous.confirm(APP)
    print(f"{case} passed.")


def scenario(stack, self_test):
    if self_test:
        check_rejections()
        check_gate()
    history, requested = fixtures()
    first_profile = inject(0.25)  # Present before startup, visible only on scan.
    start(stack)
    expected = {}
    a, first = open_stream(stack, expected, 0.5, [0.625])
    b, second = open_stream(stack, expected, 0.375, [0.25, 0.875], mute=True)
    initial = snapshot(expected)
    print(f"Open before connection: A={a}, B={b}, graph={initial}", flush=True)
    if self_test:
        probe(expected)
        trace = None
    else:
        relay = Relay()
        trace = connect(stack, relay, history, requested)
        trace.expect("ready", initial)
        relay.verify()
        require(snapshot(expected) == initial, "graph changed on connection")

    for serial, gain in [(b, 0.75), (a, 0.125)]:
        set_gain(witness(expected), serial, gain)
        expected[serial] = (gain, *expected[serial][1:])
        state = snapshot(expected)
        print(f"After gain change on {serial}: {state}", flush=True)
        if trace:
            trace.expect("props", state, serial=serial)
            require(snapshot(expected) == state, "graph changed after measurement")

    for serial, player in [(a, first), (b, second)]:
        require(player.poll() is None, "player exited early")
        stop(player)
        del expected[serial]
        state = snapshot(expected)
        print(f"After closing {serial}: {state}", flush=True)
        if trace:
            trace.expect("removed", state, serial=serial)
            require(snapshot(expected) == state, "graph changed on removal")

    if trace:
        trace.command("scan")
        trace.expect("scan", snapshot(expected), first_profile)
    profile = inject(1)
    if trace:
        trace.command("scan")
        trace.expect("scan", snapshot(expected), profile)

    if self_test:
        probe(expected)
        print("Private graph and relay checks passed. Product not exercised.")
        return
    relay.close()
    trace.expect("lost", None, profile)
    witness(expected)  # Cutting the relay must leave the server alive.
    relay = Relay()
    trace.command("reconnect")
    relay.accept()
    trace.expect("ready", snapshot(expected), profile, epoch=2)
    relay.verify()
    trace.finish(snapshot(expected), profile)
    relay.close()
    print("Observer scenario passed.")


def subscription(stack, case, relay):
    history, requested = fixtures()
    inject(0.25)
    start(stack)
    expected = {}
    a, first = open_stream(stack, expected, 0.5, [0.625])
    initial = witness(expected)
    print(f"{case} A serial={a}, graph (global ID, levels)={initial}", flush=True)
    trace = connect(stack, relay, history, requested)
    trace.expect("ready", expected)
    trace.anchor = a
    relay.verify()
    require(witness(expected) == initial, "A changed on connection")
    diagnostic = None
    if case != "C1":
        relay.arm()
        b, second = open_stream(stack, expected, 0.375, [0.25, 0.875], mute=True)
        both = witness(expected)
        print(f"{case} B serial={b}, graph={both}", flush=True)
        require(both[a] == initial[a], "A changed while opening B")
        trace.wait_relay(relay.wait_held, both[b][0])
        pending = {**expected, b: (None, None, None)}
        trace.expect("added", pending, serial=b)
        trace.expect("identified", pending, serial=b)
        trace.quiet()
        if case == "B0":
            relay.release()
            trace.expect("props", expected, serial=b)
            require(witness(expected) == both, "graph changed after subscribing")
        require(second.poll() is None, "B exited early")
        stop(second)
        del expected[b]
        trace.wait_relay(relay.wait_removed)
        trace.expect("removed", expected, serial=b)
        remaining = witness(expected)
        require(remaining == initial, "A changed on removal of B")
        print(f"{case} after removing B, graph={remaining}", flush=True)
        if case == "R1":
            relay.release()
        diagnostic = trace.wait_relay(relay.wait_done)
        print(f"{case} removal sync done, diagnostic={diagnostic}", flush=True)
        if case == "B0":
            require(diagnostic == "none", "unexpected diagnostic in control")
        else:
            require(diagnostic in {"exact", "other", "none"}, "unknown diagnostic")

    require(first.poll() is None and witness(expected) == initial, "A no longer stable")
    trace.quiet()
    set_gain(initial, a, 0.125)
    expected[a] = (0.125, False, [0.625])
    current = witness(expected)
    require(current[a][0] == initial[a][0], "A global ID changed")
    print(f"{case} fresh stimulus, graph={current}", flush=True)
    trace.expect("props", expected, serial=a)
    trace.finish(expected, None, epoch=1)
    relay.close()
    require(first.poll() is None and witness(expected) == current, "A changed at end")
    return diagnostic


def persistence(stack):
    start(stack)
    config = Path.home() / ".config/wireplumber/wireplumber.conf.d/bench.conf"
    config.parent.mkdir(parents=True)
    config.write_text("""override.context.modules = [
        { name = libpipewire-module-protocol-native }
        { name = libpipewire-module-metadata }
    ]
    wireplumber.settings = { node.stream.default-playback-volume = 0.375 }
    wireplumber.profiles = {
        bench = {
            metadata.sm-settings = required
            support.settings = required
            support.standard-event-source = required
            hooks.stream.state = required
        }
    }""")
    state = Path.home() / ".local/state/wireplumber/stream-properties"
    require(not state.exists(), "unexpected preexisting state")
    manager = subprocess.Popen(["wireplumber", "-p", "bench"])
    stack.callback(stop, manager)
    # No input state or pw-cli stimulus. Only the private manager knows
    # the sentinel. Wait for its node-added policy to reach this player.
    player = launch_player(stack, 2)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        require(manager.poll() is None and player.poll() is None, "private startup failed")
        nodes = graph(subprocess.check_output(["pw-dump"], timeout=3))
        if nodes:
            serial, = nodes
            if nodes[serial][1] == (1, False, [0.375, 0.375]):
                break
        time.sleep(.05)
    else:
        raise RuntimeError(f"no WirePlumber default channel levels before stimulus: {nodes}")
    expected = {serial: nodes[serial][1]}
    print(f"WirePlumber applied its private defaults before stimulus: {expected}")
    for gain in (0.25, 1):
        set_gain(witness(expected), serial, gain, "channelVolumes: [0.625, 0.875]")
        expected[serial] = (gain, False, [0.625, 0.875])
        live = snapshot(expected)[serial]
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            require(manager.poll() is None, "private WirePlumber exited")
            if state.exists():
                prefix = f"Output/Audio:{KEY}="
                rows = [line.removeprefix(prefix) for line in state.read_text().splitlines()
                        if line.startswith(prefix)]
                if len(rows) == 1:
                    saved = json.loads(rows[0])
                    if (saved["volume"], saved["mute"], saved["channelVolumes"]) == live:
                        print(f"WirePlumber saved {KEY}: {saved}")
                        break
            time.sleep(.1)
        else:
            raise RuntimeError(f"missing saved gain {gain}")
    print("Private WirePlumber persisted both gains. Product not exercised.")


if __name__ == "__main__":
    check_inside(SERVER, sys.argv[1:7])
    Path(RELAY).mkdir()
    Path("/inputs").mkdir()
    check_client()
    check_rights()
    diagnosis = sys.argv[7:8] == ["--diagnose"] or sys.argv[7:] == ["--self-test", "diagnosis"]
    print("Private namespaces, client mounts and SCM_RIGHTS verified.", flush=True,
          file=sys.stderr if diagnosis else sys.stdout)
    with ExitStack() as stack:
        if diagnosis:
            from diagnosis import run

            stereo_players(stack)
            run(stack, APP, stop, sys.argv[7:])
        elif sys.argv[7:] == ["--wireplumber"]:
            persistence(stack)
        elif sys.argv[7:] == ["--panel"]:
            import panel
            from run import start_display

            start_display(stack)
            players = stereo_players(stack, metadata=True)
            panel.run(stack, APP, TOML, stop, players["A"])
        elif sys.argv[-1] in LINK_CASES:
            direct_links(stack, sys.argv[-1], "--self-test" in sys.argv)
        elif sys.argv[7:] in (["C1"], ["B0"], ["R1"]):
            case = sys.argv[7]
            relay = None
            try:
                relay = Relay(race=case != "C1")
                diagnostic = subscription(stack, case, relay)
            except Exception as exc:
                sys.exit(f"{case} {failure_reason(exc, relay.abort if relay else None)}")
            if case == "R1" and diagnostic != "exact":
                print(f"R1 diagnostic not reproduced ({diagnostic}), A remained continuous.")
                sys.exit(3)
            print(f"{case} passed.")
        else:
            scenario(stack, sys.argv[7:] == ["--self-test"])
