"""Synthetic controls and an independent pw-dump witness for the diagnosis bench."""

from contextlib import redirect_stdout
import json
import os
from pathlib import Path
import re
import select
import socket
import stat
import subprocess
import sys
import time

import links
from relay import Relay
from run import DIAGNOSE, PYTHON, RELAY, REMOTE, namespaces, readonly, sandbox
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

    def stimulate(self, trial, disconnect, wait_for_exit):
        self.confirm("ready")
        if trial == "quota":
            self.set("gain", 0.125)
            # Keep the writer connected and defer the next pw-dump until
            # the client exits. Registry churn while it closes can reset
            # the relay with unrelated unread messages.
            self.set("gain", 0.5, after_write=wait_for_exit)
        elif trial != "duration":
            self.reproduce(trial, disconnect)

    def restore(self):
        if self.current.levels != self.initial.levels:
            self.set("gain", 0.5)
        self.initial.confirm(self.app)


def mounts(operation):
    # Only capture sees the relay and can write to the private directory.
    args = [*sandbox(RELAY), *readonly(DIAGNOSE)]
    if operation == "capture":
        args.extend([*readonly(RELAY), "--bind", str(DIRECTORY), str(DIRECTORY)])
    elif operation == "read":
        args.extend(readonly(DIRECTORY))
    else:
        raise ValueError("expected capture or read")
    return args


def command(operation):
    return [*mounts(operation), "--", DIAGNOSE, operation]


def check_mounts():
    """Probe both CLI sandboxes before starting the private audio server."""
    DIRECTORY.mkdir(mode=0o700)
    probe = """
import os, runpy, sys
from pathlib import Path
operation, directory, relay = sys.argv[1:4]
relay = Path(relay)
runpy.run_path('/bench/run.py')['check_inside'](str(relay.parent), sys.argv[4:])
capture = operation == 'capture'
readonly = bool(os.statvfs(directory).f_flag & os.ST_RDONLY)
if readonly == capture or os.listdir(relay.parent) != ([relay.name] if capture else []):
    raise RuntimeError(f'wrong CLI mounts for {operation}')
marker = Path(directory) / 'probe'
if capture:
    if not relay.is_socket() or not os.statvfs(relay.parent).f_flag & os.ST_RDONLY:
        raise RuntimeError('expected a private relay on a read-only mount')
    marker.touch(exist_ok=False)
elif marker.read_bytes() != b'':
    raise RuntimeError('unexpected capture directory marker')
"""
    # A non-listening socket stands in for the relay. Only the probes need Python.
    with socket.socket(socket.AF_UNIX) as marker:
        marker.bind(SOCKET)
        for operation in ("capture", "read"):
            subprocess.run([*mounts(operation), *readonly(PYTHON), *readonly("/bench/run.py"),
                            "--", PYTHON, "-ISB", "-c", probe, operation, DIRECTORY, SOCKET,
                            *namespaces()], stdin=subprocess.DEVNULL, check=True, timeout=5)
    Path(SOCKET).unlink()
    (DIRECTORY / "probe").unlink()
    log("CLI capture and read mounts verified")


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


def ready_openings(record):
    ids = {o["opening"] for o in record["openings"]}
    fields = {"gain", "ceiling", "mute", "channels", "map"}
    require(len(record["openings"]) == len(ids) == 2 and
            all(type(o["opening"]) is int and o["opening"] > 0 and
                set(o) == fields | {"opening"} and all(o[key] is True for key in fields)
                for o in record["openings"]), "missing initial readings")
    return ids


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
        self.openings = ready_openings(record)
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
    """Privately check the CLI summary and every citation against the witness."""
    data = read()
    require(data == read(), "unstable summary")
    summary = json.loads(data)
    end = summary["end"]
    require(summary["version"] == summary["epoch"] == 1 and summary["ready"]
            and end["reason"] == capture.reason and end["tail_uncertain"] is True,
            "incorrect summary or termination")
    ids = {o["opening"] for o in summary["openings"]}
    require(ids == capture.openings and len(summary["openings"]) == 2
            and summary["omitted"] == 0, "inventory mismatch")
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
    receptions = set()
    for opening in summary["openings"]:
        number = opening["opening"]
        selection = ["--opening", str(number)]
        report = json.loads(read(*selection))
        require(report["openings"] == [opening] and "last_reset" not in opening
                and all(report[key] == summary[key] for key in ("version", "epoch", "ready", "end"))
                and "changes" not in report and "omitted" not in report, "wrong detail metadata")
        detail = report["readings"]
        require(detail and opening["closed"] is None and opening["count"] == len(detail)
                and opening["opened"] < opening["first"] == detail[0]["received"] < summary["ready"]
                and opening["last"] == detail[-1]["received"], "missing or misindexed readings")
        name, = [k for k, steps in expected.items() if steps[0]["gain"] == detail[0]["gain"]]
        steps = expected.pop(name)
        actual = []
        for i, row in enumerate(detail):
            received = row["received"]
            before = detail[i - 1]["received"] if i else None
            require(type(received) is int and received not in receptions
                    and row["opening"] == number and row["before"] == before
                    and (before is None or received > before) and not row["invalid"]
                    and row["map"] == ["3", "4"] and not row["interrupted"]
                    and not row["resumed"] and "reset_before" not in row,
                    "wrong reading or comparison")
            receptions.add(received)
            current = {key: row[key] for key in steps[0]}
            changed = bool(actual and current != actual[-1])
            require(row["changed"] == ([field] if changed else []), "incorrect change")
            if not actual or changed:
                actual.append(current)
            if changed:
                require(received > summary["ready"], "stimulus reported before readiness")
                changes.append(dict(opening=number, before=before, received=received,
                                    changed=[field], interrupted=[], resumed=[]))
                window = json.loads(read(*selection, "--from", str(before), "--to", str(received)))
                require(window == {**report, "readings": detail[i-1:i+1]}, "unverifiable citation")
        require(actual == steps, f"report disagrees with witness on {name}: {actual}")
        log("verified", name, "opening", number, "received",
            [(r["received"], r["gain"], r["ceiling"]) for r in detail])
    changes.sort(key=lambda change: change["received"])
    latest = max(receptions)
    require(summary["changes"] == changes and end["last_received"] == latest, "wrong summary")
    if trial == "3":
        require(end["break_received"] > latest, "missing loss boundary")
    else:
        require(end["break_received"] is None, "unexpected loss boundary")


TRIALS = (("1", "stop"), ("2", "stop"), ("3", "lost"),
          ("duration", "duration"), ("quota", "quota"))


def automatic(stack, stop, witness):
    for trial, reason in TRIALS:
        limited = trial == "quota"
        capture = Capture(stack, stop, 2 if trial == "duration" else 20,
                          1024 if limited else 4194304)
        witness.stimulate(trial, capture.disconnect, lambda: capture.process.wait(timeout=4))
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
        witness.restore()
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
