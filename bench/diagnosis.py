"""Synthetic controls and an independent pw-dump witness for the CLI bench."""

from contextlib import redirect_stdout
import json
import os
from pathlib import Path
import re
import select
import stat
import subprocess
import sys
import time

import links
from relay import Relay
from run import DIAGNOSE, RELAY, REMOTE, readonly, sandbox
from trace import require

SOCKET = f"{RELAY}/{REMOTE}"
DIRECTORY = Path("/capture")
OUTPUT = DIRECTORY / "session"
STOP = DIRECTORY / "stop"


def log(*values):
    print(time.monotonic_ns(), *values, file=sys.stderr, flush=True)


class Witness:
    def __init__(self, app):
        self.app = app
        with redirect_stdout(sys.stderr):
            self.initial = links.setup(app)
        self.current = self.initial
        require(self.initial.ceilings == {"A": 10, "B": 10}, "unexpected initial ceilings")
        self.confirm("initial")

    def confirm(self, label):
        self.current.confirm(self.app)
        log(label, "pw-dump", self.current.nodes, self.current.levels, self.current.ceilings)

    def set(self, field, value, **options):
        self.current = links.control(self.app, self.current, field, value, **options)
        self.confirm(field)

    def reproduce(self, trial, disconnect):
        self.confirm("before reproduction")
        if trial == "2":
            self.set("ceiling", 0.5)
            self.set("ceiling", 10.0)
        else:
            self.set("gain", 0.125)
            if trial == "3":
                disconnect()
                log("relay disconnected before return")
                self.set("gain", 0.5)
        self.confirm("after reproduction")


def command(operation):
    # Read runs with no mounted relay, even if the server still exists.
    args = [*sandbox(RELAY), *readonly(DIAGNOSE)]
    if operation == "capture":
        args.extend([*readonly(RELAY), "--bind", str(DIRECTORY), str(DIRECTORY)])
    else:
        args.extend(readonly(DIRECTORY))
    return [*args, "--", DIAGNOSE, operation]


def read(*filters, path=OUTPUT, invalid=False):
    result = subprocess.run([*command("read"), "--input", path, *filters],
                            stdin=subprocess.DEVNULL, capture_output=True, timeout=5)
    if invalid:
        require(result.returncode == 1 and not result.stdout
                and result.stderr.strip() == b"invalid, unsupported or incomplete capture",
                "missing CLI rejection of truncated input")
        log("truncated copy rejected")
        return
    result.check_returncode()
    log("read", filters, result.stdout.decode().strip())
    return result.stdout


class Capture:
    def __init__(self, stack, stop, duration, quota=4194304):
        self.quota = quota
        self.relay = Relay()
        args = [*command("capture"), "--socket", SOCKET, "--output", OUTPUT,
                "--duration", str(duration), "--stop-file", STOP, "--max-bytes", str(quota)]
        self.started = time.monotonic()
        self.process = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
        stack.callback(stop, self.process)
        self.relay.accept()
        ready, _, _ = select.select([self.process.stdout], [], [], 7)
        require(ready, "no live CLI reply")
        self.ready = self.process.stdout.readline()
        record = json.loads(self.ready)
        require(record["event"] == "ready" and self.running() and not OUTPUT.exists(),
                "no ready during capture or premature file")
        self.openings = {o["opening"] for o in record["openings"]}
        require(len(record["openings"]) == len(self.openings) == 2 and
                all(o == dict(opening=o["opening"], gain=True, ceiling=True, mute=True,
                              channels=True, map=True)
                    for o in record["openings"]), "missing initial readings")
        self.relay.verify()
        log("live", self.ready.decode().strip())

    def running(self):
        return self.process.poll() is None

    def disconnect(self):
        require(self.running(), "capture ended before loss")
        self.relay.close()
        self.relay = None

    def finish(self, request=False):
        if request:
            STOP.touch(exist_ok=False)
        require(self.process.wait(timeout=7) == 0, "CLI failed")
        self.wall_ms = int(1000 * (time.monotonic() - self.started))
        if self.relay:
            self.relay.close()
        result = self.process.stdout.read()
        record = json.loads(result)
        self.reason = record["reason"]
        require(record["event"] == "end", "no final event")
        info = OUTPUT.lstat()
        require(stat.S_ISREG(info.st_mode) and not info.st_mode & 0o077
                and 0 < info.st_size <= self.quota, "unsafe file or exceeded quota")
        log("finalized", info.st_size, "bytes", self.wall_ms, "wall ms", result.decode().strip())
        return result


def verify_report(capture, trial):
    """Cross-check every cited reception without assuming opening order."""
    data = read()
    require(data == read(), "unstable summary")
    summary = json.loads(data)
    end = summary["end"]
    require(summary["version"] == 1 and summary["ready"] and summary["omitted"] == 0
            and end["reason"] == capture.reason and end["tail_uncertain"] is True,
            "incorrect summary or termination")
    ids = {o["opening"] for o in summary["openings"]}
    require(ids == capture.openings and len(summary["openings"]) == 2, "inventory mismatch")
    if trial == "duration":
        require(2000 <= end["elapsed_ms"] <= capture.wall_ms < 5000, "wrong idle capture duration")
    expected = {
        name: [dict(gain=gain, ceiling=10, mute=mute, channels=channels)]
        for name, (gain, mute, channels) in links.LEVELS.items()
    }
    field = "ceiling" if trial == "2" else "gain"
    for value in {"1": [0.125], "2": [0.5, 10], "3": [0.125],
                  "duration": [], "quota": [0.125]}[trial]:
        expected["A"].append({**expected["A"][0], field: value})
    changes = []
    latest = 0
    for opening in summary["openings"]:
        number = opening["opening"]
        selection = ["--opening", str(number)]
        detail = json.loads(read(*selection))["readings"]
        require(detail and opening["closed"] is None and opening["count"] == len(detail)
                and opening["first"] == detail[0]["received"] <= summary["ready"]
                and opening["last"] == detail[-1]["received"], "missing or misindexed readings")
        name, = [k for k, steps in expected.items() if steps[0]["gain"] == detail[0]["gain"]]
        steps = expected.pop(name)
        actual = []
        for i, row in enumerate(detail):
            received = row["received"]
            before = detail[i - 1]["received"] if i else None
            require(row["opening"] == number and row["before"] == before
                    and (before is None or received > before) and not row["invalid"]
                    and row["map"] == ["3", "4"] and not row["interrupted"]
                    and not row["resumed"], "wrong reading or comparison")
            current = {key: row[key] for key in steps[0]}
            changed = bool(actual and current != actual[-1])
            require(row["changed"] == ([field] if changed else []), "incorrect change")
            if not actual or changed:
                actual.append(current)
            if changed:
                require(received > summary["ready"], "stimulus reported before readiness")
                changes.append(dict(opening=number, before=before, received=received,
                                    changed=[field], interrupted=[], resumed=[]))
                window = read(*selection, "--from", str(before), "--to", str(received))
                require(json.loads(window)["readings"] == detail[i-1:i+1], "unverifiable citation")
            latest = max(latest, received)
        require(actual == steps, f"CLI disagrees with witness on {name}: {actual}")
    require(summary["changes"] == changes and end["last_received"] == latest, "wrong summary")
    if trial == "3":
        require(end["break_received"] > latest, "missing loss boundary")


def automatic(stack, stop, witness):
    for trial, reason in [("1", "stop"), ("2", "stop"), ("3", "lost"),
                          ("duration", "duration"), ("quota", "quota")]:
        limited = trial == "quota"
        capture = Capture(stack, stop, 2 if trial == "duration" else 20,
                          1024 if limited else 4194304)
        witness.confirm("ready")
        if limited:
            witness.set("gain", 0.125)
            # Keep the writer connected and defer the next pw-dump until
            # the client exits. Registry churn while it closes can reset
            # the relay with unrelated unread messages.
            witness.set("gain", 0.5, after_write=lambda: capture.process.wait(timeout=4))
        elif trial != "duration":
            witness.reproduce(trial, capture.disconnect)
        capture.finish(request=reason == "stop")
        require(capture.reason == reason, f"expected {reason}, got {capture.reason}")
        verify_report(capture, trial)
        if trial == "1":
            broken = DIRECTORY / "incomplete"
            broken.write_bytes(OUTPUT.read_bytes()[:-12])
            broken.chmod(0o600)
            read(path=broken, invalid=True)
            broken.unlink()
        witness.confirm("after offline reads")
        OUTPUT.unlink()
        STOP.unlink(missing_ok=True)
        if witness.current.levels != witness.initial.levels:
            witness.set("gain", 0.5)
        witness.initial.confirm(witness.app)
        print(f"Diagnosis trial {trial} passed ({reason}).")


def emit(data):
    sys.stdout.buffer.write(data)
    sys.stdout.buffer.flush()


def interactive(stack, stop, witness, trial):
    capture = None
    reproduced = ended = False
    pending = b""
    print("Commands: capture | reproduce | stop | read [--opening N [--from R --to S]] | quit",
          flush=True)
    while True:
        if capture and not ended and not capture.running():
            emit(capture.finish())
            ended = True
        if b"\n" not in pending:
            if not select.select([sys.stdin], [], [], .1)[0]:
                continue
            chunk = os.read(0, 256)
            require(chunk and len(pending) < 256, "trial input closed or too long")
            pending += chunk
            continue
        line, pending = pending.split(b"\n", 1)
        line = line.decode("ascii").strip()
        if line == "capture" and not capture:
            capture = Capture(stack, stop, 210)
            witness.confirm("ready")
            require(not pending and not select.select([sys.stdin], [], [], 0)[0],
                    "unexpected input before ready")
            emit(capture.ready)
        elif line == "reproduce" and capture and not ended and not reproduced:
            require(capture.running(), "capture expired")
            witness.reproduce(trial, capture.disconnect)
            reproduced = True
            print("Reproduction complete.", flush=True)
            if not capture.relay:
                emit(capture.finish())
                ended = True
        elif line == "stop" and capture and not ended:
            emit(capture.finish(request=True))
            ended = True
        elif ended and re.fullmatch(r"read( --opening [0-9]+( --from [0-9]+ --to [0-9]+)?)?", line):
            selection = line.split()[1:]
            values = list(map(int, selection[1::2]))
            if (any(not 0 < n < 2**64 for n in values)
                    or (len(values) == 3 and values[1] > values[2])):
                print("Invalid selection. Check the summary and try again.", flush=True)
                continue
            try:
                emit(read(*selection))
            except subprocess.CalledProcessError as exc:
                if not selection or exc.returncode != 1 or exc.stderr.strip() != b"unknown opening":
                    raise
                log("read rejected", selection)
                print("Selection unavailable. Check the summary and try again.", flush=True)
        elif line == "quit":
            if capture and not ended:
                emit(capture.finish(request=True))
            if reproduced:
                require(capture.reason in (("lost",) if trial == "3" else ("duration", "stop")),
                        "unexpected end")
                log("supervisor verification")
                verify_report(capture, trial)
            witness.confirm("exit")
            log("trial complete", trial, "reproduced", reproduced)
            return
        else:
            print("Command unavailable.", flush=True)


def run(stack, app, stop, args):
    DIRECTORY.mkdir(mode=0o700)
    witness = Witness(app)
    if args[0] == "--self-test":
        witness.reproduce("1", None)
        witness.set("gain", 0.5)
        witness.reproduce("2", None)
        witness.set("mute", True)
        witness.set("mute", False)
        witness.set("channels", [0.25, 0.5])
        witness.set("channels", links.LEVELS["A"][2])
        print("Diagnosis witness passed. Product not exercised.")
    elif len(args) == 2:
        interactive(stack, stop, witness, args[1])
    else:
        automatic(stack, stop, witness)
