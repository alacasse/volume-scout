#!/usr/bin/python3 -IS
"""Synthetic CLI peer. No socket operations. Gates and evidence live beside the copy."""
import json
import os
from pathlib import Path
import sys
import time

base = Path(__file__).parent
mode = (base / "mode").read_text()
op = sys.argv[1]
args = dict(zip(sys.argv[2::2], sys.argv[3::2], strict=True))
(base / (op + ".pid")).write_text(str(os.getpid()))
print("sensitive child diagnostic", file=sys.stderr)


def emit(**value):
    print(json.dumps(value), flush=True)


if op == "capture":
    assert args["--socket"] == str(base / "absent socket")
    assert set(args) == {"--output", "--stop-file", "--duration", "--max-bytes", "--socket"}
    assert args["--max-bytes"] == "4194304"
    stop = Path(args["--stop-file"])
    if mode == "early":
        deadline = time.monotonic() + 10
        while not stop.exists():
            assert time.monotonic() < deadline
            time.sleep(0.005)
        sys.exit(1)  # CLI can reject a marker before discovery.
    if mode == "bad_ready":
        emit(event="ready", openings=[{"opening": 1, "secret": "sensitive"}])
        sys.exit(1)
    if mode == "stalled":
        time.sleep(60)
    if mode not in {"ended", "failed", "missing"}:
        emit(event="ready", openings=[
            dict(opening=i, gain=True, ceiling=True, mute=False, channels=False, map=False)
            for i in (1, 2)])
        deadline = time.monotonic() + 10
        while not stop.exists():
            assert time.monotonic() < deadline
            time.sleep(0.005)
        assert stop.stat().st_mode & 0o777 == 0o600
    with os.fdopen(os.open(args["--output"], os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as f:
        f.write("private synthetic data")
    if mode != "missing":
        emit(event="end", reason="duration" if mode in {"ended", "deadline"} else "lost")
    sys.exit(int(mode == "failed"))

assert op == "read"
assert Path(args["--input"]).read_text() == "private synthetic data"
if mode == "blocked":
    time.sleep(60)
if mode == "large":
    print("x" * 262144)
    sys.exit(0)
if mode == "malformed":
    emit(secret="sensitive")
    sys.exit(0)
assert args.get("--opening") == "1" and args.get("--from") == "6" and args.get("--to") == "6"
emit(version=1, epoch=1, ready=3,
     openings=[dict(opening=1, opened=1, closed=None, first=4, last=6, count=2, last_reset=5)],
     readings=[dict(opening=1, received=6, before=None, reset_before=5, elapsed_ms=50,
                    gain=0, ceiling=None, mute=False, channels=None, map=["FL", "FR"],
                    invalid=False, changed=[], interrupted=[], resumed=[])],
     end=dict(reason="lost", elapsed_ms=100, last_received=6, break_received=7,
              tail_uncertain=True))
