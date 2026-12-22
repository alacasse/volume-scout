"""Validate every line against the independent graph and file observations."""

import json
import os
import select
import time

FIELDS = set("seq epoch event serial id activity open last profile_status profile history requested".split())
STREAM_EVENTS = {"added", "identified", "props", "removed"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def opaque(value):
    return isinstance(value, str) and bool(value)


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate JSON key")
    return result


def number(value, expected):
    return (value is None if expected is None else
            type(value) in (float, int) and value == expected)


class Trace:
    def __init__(self, process, history, requested):
        self.process = process
        self.history = history
        self.requested = requested
        self.buffer = b""
        self.seq = 0
        self.ids = {}
        self.member = None
        self.last = None

    def command(self, action):
        self.process.stdin.write((action + "\n").encode())
        self.process.stdin.flush()

    def read(self, deadline):
        while b"\n" not in self.buffer:
            remaining = deadline - time.monotonic()
            stream = self.process.stdout
            if remaining <= 0 or not select.select([stream], [], [], remaining)[0]:
                raise TimeoutError(f"missing trace after sequence {self.seq}")
            block = os.read(stream.fileno(), 65536)
            require(block, f"EOF before end after sequence {self.seq}")
            self.buffer += block
            require(len(self.buffer) <= 131072, "overlong trace")
        line, self.buffer = self.buffer.split(b"\n", 1)
        row = json.loads(line.decode(), object_pairs_hook=unique)
        require(isinstance(row, dict) and FIELDS <= row.keys(), f"incomplete row: {row}")
        self.seq += 1
        require(type(row["seq"]) is int and row["seq"] == self.seq,
                f"expected sequence {self.seq}, got {row}")
        return row

    def check_playback(self, actual, serial, levels):
        require(isinstance(actual, dict), f"missing playback for {serial}")
        if self.member is None:
            self.member = actual["member"]
        gain, mute, channels = levels
        require(opaque(self.member) and actual["member"] == self.member
                and actual["id"] == self.ids[serial] and number(actual["gain"], gain)
                and actual["mute"] is mute and actual["channels"] == channels,
                f"expected serial {serial} member {self.member!r} levels {levels}, got {actual}")

    def check_snapshot(self, row, graph, profile):
        require(number(row["history"], self.history) and number(row["requested"], self.requested)
                and number(row["profile"], profile)
                and row["profile_status"] == ("unknown" if profile is None else "current"),
                f"incorrect stored values: {row}")
        if graph is None:
            require(row["activity"] == "unknown" and row["open"] is None,
                    f"expected unknown inventory: {row}")
        else:
            opened = row["open"]
            require(row["activity"] == ("active" if graph else "inactive")
                    and isinstance(opened, list) and len(opened) == len(graph),
                    f"expected inventory {graph}: {row}")
            by_id = {p["id"]: p for p in opened}
            for serial, levels in graph.items():
                self.check_playback(by_id.get(self.ids[serial]), serial, levels)
        if self.last is None:
            require(row["last"] is None, f"unexpected last measurement: {row}")
        else:
            self.check_playback(row["last"], *self.last)

    def expect(self, event, graph, profile=None, serial=None, epoch=1):
        # Only initial discovery has variable order. Once ready, the driver
        # makes one change at a time and requires its own post-change snapshot.
        initial = event == "ready" and epoch == 1
        identified = set()
        measured = {}
        deadline = time.monotonic() + 5
        while True:
            row = self.read(deadline)
            cause, key, pid = row["event"], row["serial"], row["id"]
            require(type(row["epoch"]) is int and row["epoch"] == epoch,
                    f"expected epoch {epoch}: {row}")
            if cause in STREAM_EVENTS:
                require(type(key) is int and opaque(pid), f"missing stream IDs: {row}")
                if initial and cause == "added":
                    require(key in graph and key not in self.ids and pid not in self.ids.values(),
                            f"duplicate or foreign opening: {row}")
                    self.ids[key] = pid
                require(self.ids.get(key) == pid, f"changed stream ID: {row}")
            else:
                require(key is None and pid is None, f"unexpected stream IDs: {row}")
            if initial and cause in {"added", "identified", "props"}:
                if cause == "identified":
                    identified.add(key)
                if cause == "props":
                    measured[key] = self.seq
                eligible = identified & measured.keys()
                if eligible:
                    latest = max(eligible, key=measured.get)
                    self.last = (latest, graph[latest])
                self.check_snapshot(row, None, profile)
                continue
            require((cause, key) == (event, serial), f"expected {event} for {serial}: {row}")
            if initial:
                require(identified == measured.keys() == graph.keys(), "premature ready")
            if event == "props":
                self.last = (serial, graph[serial])
            self.check_snapshot(row, graph, profile)
            print(f"trace {self.seq} epoch {epoch} {event} serial={serial} "
                  f"activity={row['activity']} last={row['last']} profile={profile}", flush=True)
            return

    def finish(self, graph, profile):
        self.command("quit")
        self.expect("end", graph, profile, epoch=2)
        self.process.stdin.close()
        require(self.process.wait(timeout=5) == 0, "observer exited unsuccessfully")
        require(not self.buffer and not self.process.stdout.read(1), "data after end")


def check_rejections():
    """Exercise framing and identity checks without a product executable."""
    import io
    from contextlib import redirect_stdout
    from tempfile import TemporaryFile
    from types import SimpleNamespace

    levels = {10: (0.5, False, [0.625]), 20: (0.75, True, [0.25, 0.875])}
    a, b = [dict(id=str(key), member="game", gain=gain, mute=mute, channels=channels)
            for key, (gain, mute, channels) in levels.items()]
    base = dict(epoch=1, activity="unknown", open=None, last=None, profile_status="unknown",
                profile=None, history=0.4, requested=0.8)
    rows = []
    for playback in (a, b):
        for event in ("added", "identified", "props"):
            if event == "props":
                base["last"] = playback
            rows.append(dict(base, seq=len(rows) + 1, event=event, serial=int(playback["id"]),
                             id=playback["id"]))
    ready = dict(base, seq=7, event="ready", serial=None, id=None, activity="active", open=[a, b])
    removed_a = dict(ready, seq=8, event="removed", serial=10, id="10", open=[b])
    removed_b = dict(ready, seq=9, event="removed", serial=20, id="20", open=[], activity="inactive")
    lost = dict(ready, seq=10, event="lost", activity="unknown", open=None)
    again = dict(ready, seq=11, epoch=2, activity="inactive", open=[])
    end = dict(again, seq=12, event="end")

    def replay(final, tail, code=0):
        with TemporaryFile() as stream, redirect_stdout(io.StringIO()):
            for row in [*rows, final, removed_a, removed_b, lost, again, *tail]:
                stream.write(json.dumps(row).encode() + b"\n")
            stream.seek(0)
            process = SimpleNamespace(stdout=stream, stdin=io.BytesIO(), wait=lambda timeout: code)
            trace = Trace(process, 0.4, 0.8)
            trace.expect("ready", levels)
            trace.expect("removed", {20: levels[20]}, serial=10)
            trace.expect("removed", {}, serial=20)
            trace.expect("lost", None)
            trace.expect("ready", {}, epoch=2)
            trace.finish({}, None)

    replay(ready, [end])
    faults = [
        (dict(ready, seq=8), [end], 0),
        ({k: v for k, v in ready.items() if k != "profile"}, [end], 0),
        (dict(ready, open=[a, a]), [end], 0),
        (dict(ready, open=[a, dict(b, member=None)]), [end], 0),
        (dict(ready, open=[dict(a, channels=None), b]), [end], 0),
        (dict(ready, last=a), [end], 0),
        (ready, [], 0),
        (ready, [dict(end, epoch=1)], 0),
        (ready, [end, end], 0),
        (ready, [end], 1),
    ]
    for index, fault in enumerate(faults):
        try:
            replay(*fault)
        except ValueError:
            continue
        raise RuntimeError(f"invalid trace {index} accepted")
    print(f"Rejected {len(faults)} faulty synthetic traces.")
