"""Exercise the real MCP server on the private graph. Only this driver reproduces."""

import json
import os
from pathlib import Path
import select
import shutil
import stat
import subprocess
import sys
import time

from cli_launcher import DIRECTORY
from diagnosis import SOCKET, TRIALS, Witness, log, ready_openings, verify_report
from mcp_client import Client
from relay import Relay
from run import DIAGNOSE, MCP, PYTHON, RELAY, namespaces, readonly, sandbox
from trace import require

LAUNCHER = "/bench/cli_launcher.py"
COPY = Path("/tmp/cli_launcher.py")


def server_mounts():
    # No server socket, pw-cli or driver in the server sandbox. Its CLI
    # children get a third namespace with the same mounts as the CLI bench.
    return [*sandbox(RELAY), *readonly(RELAY), *readonly(MCP), *readonly(DIAGNOSE),
            *readonly("/usr/bin/bwrap"), *readonly(PYTHON), *readonly("/bench/run.py"),
            *readonly(COPY, LAUNCHER), "--bind", str(DIRECTORY), str(DIRECTORY),
            "--remount-ro", "/", "--"]


def prepare():
    DIRECTORY.mkdir(mode=0o700)
    shutil.copyfile(LAUNCHER, COPY)
    COPY.chmod(0o500)
    # Check all three mount sets before starting the private audio server.
    # The probe sees a sentinel in place of the not-yet-created relay socket.
    sentinel = Path(RELAY, "probe")
    sentinel.touch(exist_ok=False)
    subprocess.run([*server_mounts(), LAUNCHER, "check-mounts", *namespaces()],
                   stdin=subprocess.DEVNULL, check=True, timeout=5)
    sentinel.unlink()


def launch(stack, stop):
    process = subprocess.Popen([*server_mounts(), MCP, "--cli", LAUNCHER, "--socket", SOCKET,
                                "--capture-dir", DIRECTORY],
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    stack.callback(stop, process)
    return process


def empty(process):
    require(process.poll() is None and not list(DIRECTORY.iterdir()),
            "expected a live server and an empty capture directory")
    log("capture directory empty, server alive")


def private_session():
    folder, = DIRECTORY.iterdir()
    mode = folder.lstat().st_mode
    require(stat.S_ISDIR(mode) and stat.S_IMODE(mode) == 0o700, "unsafe capture directory")
    return folder


def live(relay):
    relay.verify()
    require(all(t.is_alive() for t in relay.threads) and not list(private_session().iterdir()),
            "capture already ended or file visible before reproduction")


def wait_for_exit(relay):
    relay.threads[0].join(4)
    require(not relay.threads[0].is_alive(), "capture did not disconnect on its own")
    relay.verify()


class Capture:
    def __init__(self, client, relay, trial):
        self.client = client
        self.relay = relay
        duration = 2 if trial == "duration" else 20
        args = {"duration_s": duration}
        if trial == "quota":
            args["max_bytes"] = 1024
        self.started = time.monotonic()
        ready = client.call("start_capture", args, after_send=relay.accept)
        require(set(ready) == {"capture_id", "state", "openings", "remaining_ms"}
                and ready["state"] == "ready" and 0 < ready["remaining_ms"] <= duration * 1000,
                "no active window")
        self.openings = ready_openings(ready)
        self.reference = {"capture_id": ready["capture_id"]}
        live(relay)
        self.folder = private_session()

    def disconnect(self):
        live(self.relay)
        self.relay.close()
        self.relay = None

    def finish(self, reason):
        result = self.client.call("finish_capture", self.reference)
        self.wall_ms = int(1000 * (time.monotonic() - self.started))
        self.reason = result["reason"]
        require(self.reason == reason and set(result) == {"reason", "retention_remaining_ms"}
                and 0 < result["retention_remaining_ms"] <= 600000, "unexpected capture end")
        if self.relay:
            self.relay.close()
        if reason == "duration":
            again = self.client.call("finish_capture", self.reference)
            require(again["reason"] == reason and
                    0 < again["retention_remaining_ms"] <= result["retention_remaining_ms"],
                    "finish restarted or renewed an expired capture")
        require(private_session() == self.folder, "session replaced")
        sizes = []
        for item in self.folder.iterdir():
            info = item.lstat()
            require(stat.S_ISREG(info.st_mode) and not info.st_mode & 0o077, "unsafe file")
            if info.st_size:
                sizes.append(info.st_size)
        require(len(sizes) == 1 and sizes[0] <= (1024 if reason == "quota" else 4194304),
                "missing file or quota exceeded")
        log("finalized", sizes[0], "bytes", self.wall_ms, "wall ms", reason)

    def detail(self, opening, first=1, last=100000):
        # The CLI caps receptions at 100,000. Both synthetic openings are
        # authorized in full, even when no summary has been requested.
        return self.client.call("read_capture", {
            **self.reference, "opening": opening, "from": first, "to": last,
        })


def automatic(stack, stop, witness, trial, reason, direct=False):
    log("trial", trial, "detail only" if direct else "summary and detail")
    relay = Relay()
    process = launch(stack, stop)
    client = Client(process, log)
    client.discover()
    empty(process)
    require(not select.select([relay.listener], [], [], 0)[0], "discovery connected to PipeWire")
    capture = Capture(client, relay, trial)
    if trial == "1":
        client.call("read_capture", capture.reference, error="not_finalized")
        client.call("start_capture", {"duration_s": 2}, error="busy")
    live(relay)
    witness.stimulate(trial, capture.disconnect, lambda: wait_for_exit(relay))
    if trial == "duration":
        wait_for_exit(relay)
    capture.finish(reason)
    summary = None if direct else client.call("read_capture", capture.reference)
    verify_report(capture, trial, capture.detail, summary)
    witness.confirm("after offline reads")
    discarded = client.call("discard_capture", capture.reference)
    require(discarded["discarded"] is True, "discard failed")
    empty(process)
    client.call("finish_capture", capture.reference, error="unknown_capture")
    client.close()
    witness.restore()
    print(f"MCP trial {trial} passed ({reason}{', direct detail only' if direct else ''}).")


def run(stack, app, stop, args):
    witness = Witness(app)
    if args:
        trial, control = args
        supervise(launch(stack, stop), witness, trial, int(control))
        return
    for trial, reason in TRIALS:
        automatic(stack, stop, witness, trial, reason)
    automatic(stack, stop, witness, "2", "stop", direct=True)


def supervise(process, witness, trial, control):
    """Relay a single external session verbatim. Never send an MCP request here."""
    relay = Relay()
    sources = [relay.listener, control, process.stdout, sys.stdin]
    pending = {process.stdout: b"", sys.stdin: b""}
    ready = reproduced = False
    while process.stdout in sources:
        for source in select.select(sources, [], [], 420)[0]:
            if source is relay.listener:
                sources.remove(source)
                relay.accept()
                continue
            if source == control:
                sources.remove(source)
                require(os.read(control, 1) == b"1" and ready, "supervisor trigger before ready")
                if relay.threads[0].is_alive():
                    live(relay)
                    witness.reproduce(trial, relay.close)
                    reproduced = True
                else:
                    log("supervisor trigger after capture ended")
                continue
            block = os.read(source.fileno(), 65536)
            if not block:
                require(not pending[source], "partial MCP line")
                sources.remove(source)
                if source is sys.stdin:
                    process.stdin.close()
                continue
            pending[source] += block
            require(len(pending[source]) <= 1048576, "oversized MCP line")
            while b"\n" in pending[source]:
                line, pending[source] = pending[source].split(b"\n", 1)
                message = json.loads(line)
                if source is sys.stdin:
                    if message.get("method") == "initialize":
                        log("external client", json.dumps(message["params"]["clientInfo"]))
                    elif message.get("method") == "tools/call":
                        params = message["params"]
                        log("external call", json.dumps(message["id"]), json.dumps(params["name"]),
                            json.dumps(params.get("arguments", {})))
                    target = process.stdin
                else:
                    result = message.get("result")
                    if isinstance(result, dict) and "protocolVersion" in result:
                        log("external protocol", result["protocolVersion"])
                    if isinstance(result, dict) and "structuredContent" in result:
                        data = result["structuredContent"]
                        log("external reply", json.dumps(message["id"]), json.dumps(data))
                        if data.get("state") == "ready":
                            ready_openings(data)
                            live(relay)
                            witness.confirm("ready")
                            ready = True
                        if data.get("discarded"):
                            empty(process)
                    target = sys.stdout.buffer
                target.write(line + b"\n")
                target.flush()
    require(process.wait(timeout=5) == 0 and not list(DIRECTORY.iterdir()),
            "MCP server failed or left capture files after EOF")
    if relay.threads and not relay.closing:
        relay.close()
    witness.confirm("exit")
    log("external session complete", trial, "reproduced", reproduced)
