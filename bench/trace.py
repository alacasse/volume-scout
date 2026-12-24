"""Validate every line against the independent graph and file observations."""

from contextlib import contextmanager, redirect_stdout
import json
import os
import select
import time

FIELDS = set("seq epoch event serial id activity open last profile_status profile history requested".split())
STREAM_EVENTS = {"added", "identified", "props", "removed"}


class ContinuityError(ValueError):
    """A complete trace row contradicts continuity of the reference playback."""


def failure_reason(exc, abort):
    # A relay abort can itself produce a lost row on the client.
    if abort is not None:
        return f"invalid: relay aborted ({abort}), observation: {exc}"
    if isinstance(exc, ContinuityError):
        return f"continuity failure: {exc}"
    return f"invalid: {exc}"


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
    stream_events = STREAM_EVENTS
    discovery = {"added", "identified", "props"}

    def __init__(self, process, history, requested):
        self.process = process
        self.history = history
        self.requested = requested
        self.buffer = b""
        self.seq = 0
        self.ids = {}
        self.member = None
        self.last = None
        self.anchor = None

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
        if self.anchor is not None:
            pid = self.ids[self.anchor]
            opened = row["open"]
            if (row["event"] in {"gap", "lost", "ready"} or row["epoch"] != 1
                    or row["activity"] != "active" or not isinstance(opened, list)
                    or not any(p["id"] == pid and p["member"] == self.member for p in opened)
                    or (row["serial"] == self.anchor and row["id"] != pid)):
                raise ContinuityError(f"A ({self.anchor}, {pid}) interrupted: {row}")
        return row

    def quiet(self):
        if self.buffer or select.select([self.process.stdout], [], [], 0)[0]:
            row = self.read(time.monotonic() + 5)
            raise ValueError(f"unexpected trace before stimulus: {row}")

    def wait_relay(self, wait, *args):
        try:
            return wait(*args)
        except (RuntimeError, OSError) as exc:
            # The client can disconnect before writing its gap/lost row.
            # Keep both observations without inferring which side failed first.
            detail = f"{wait.__name__}: {exc}"
            if exc.__cause__:
                detail += f" ({exc.__cause__})"
            deadline = time.monotonic() + 1
            try:
                while time.monotonic() < deadline:
                    self.read(deadline)
            except ContinuityError as interrupted:
                raise ContinuityError(f"{detail}, {interrupted}") from exc
            except (ValueError, OSError, KeyError, TypeError) as trace_error:
                detail += f", trace: {trace_error}"
            raise RuntimeError(detail) from exc

    def check_playback(self, actual, serial, levels, pending=False):
        require(isinstance(actual, dict), f"missing playback for {serial}")
        if self.member is None:
            self.member = actual["member"]
        gain, mute, channels = levels
        member = None if pending else self.member
        if not (opaque(self.member) and actual["member"] == member
                and actual["id"] == self.ids[serial] and number(actual["gain"], gain)
                and actual["mute"] is mute and actual["channels"] == channels):
            error = ContinuityError if serial == self.anchor else ValueError
            raise error(f"expected serial {serial} member {member!r} levels {levels}, got {actual}")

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
                pending = row["event"] == "added" and serial == row["serial"]
                self.check_playback(by_id.get(self.ids[serial]), serial, levels, pending)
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
            if cause in self.stream_events:
                require(type(key) is int and opaque(pid), f"missing stream IDs: {row}")
                if cause == "added" and (initial or event == "added"):
                    require(key in graph and key not in self.ids and pid not in self.ids.values(),
                            f"duplicate or foreign opening: {row}")
                    self.ids[key] = pid
                require(self.ids.get(key) == pid, f"changed stream ID: {row}")
            else:
                require(key is None and pid is None, f"unexpected stream IDs: {row}")
            if initial and cause in self.discovery:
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
            print(f"trace {self.seq} epoch {epoch} {event} serial={serial} id={pid} "
                  f"activity={row['activity']} open={row['open']} last={row['last']} "
                  f"profile={profile}", flush=True)
            return row

    def finish(self, graph, profile, epoch=2):
        self.command("quit")
        self.expect("end", graph, profile, epoch=epoch)
        self.check_exit()

    def check_exit(self):
        self.process.stdin.close()
        require(self.process.wait(timeout=5) == 0, "observer exited unsuccessfully")
        require(not self.buffer and not self.process.stdout.read(1), "data after end")


@contextmanager
def synthetic(records, code=0, checker=Trace):
    import io
    from tempfile import TemporaryFile
    from types import SimpleNamespace

    with TemporaryFile() as stream, redirect_stdout(io.StringIO()):
        for row in records:
            stream.write(json.dumps(row).encode() + b"\n")
        stream.seek(0)
        process = SimpleNamespace(stdout=stream, stdin=io.BytesIO(), wait=lambda timeout: code)
        yield checker(process, 0.4, 0.8)


def check_rejections():
    """Exercise framing and identity checks without a product executable."""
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
        with synthetic([*rows, final, removed_a, removed_b, lost, again, *tail], code) as trace:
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

    alone = dict(ready, seq=4, open=[a], last=a)
    unknown = dict(b, gain=None, mute=None, channels=None)
    added = dict(alone, event="added", serial=20, id="20", open=[a, dict(unknown, member=None)])
    identified = dict(added, event="identified", open=[a, unknown])
    measured = dict(identified, event="props", open=[a, b], last=b)
    removed = dict(alone, event="removed", serial=20, id="20")
    fresh = dict(a, gain=0.125)
    change = dict(alone, event="props", serial=10, id="10", open=[fresh], last=fresh)
    done = dict(change, event="end", serial=None, id=None)

    def subscription(records, control=False, wait=None):
        initial = {10: levels[10]}
        pending = {**initial, 20: (None, None, None)}
        final = {10: (0.125, False, [0.625])}
        with synthetic(dict(row, seq=i) for i, row in
                       enumerate([*rows[:3], alone, *records], 1)) as trace:
            trace.expect("ready", initial)
            trace.anchor = 10
            trace.expect("added", pending, serial=20)
            trace.expect("identified", pending, serial=20)
            if control:
                trace.expect("props", levels, serial=20)
            trace.expect("removed", initial, serial=20)
            if wait:
                trace.wait_relay(wait)
            trace.expect("props", final, serial=10)
            trace.finish(final, None, epoch=1)

    race = [added, identified, removed, change, done]
    control = [added, identified, measured, dict(removed, last=b), change, done]
    subscription(race)
    subscription(control, control=True)
    mutations = [
        (0, dict(added, open=[added["open"][1]])),
        (0, dict(added, id="10")),
        (1, dict(identified, open=[dict(a, member="other"), unknown])),
        (1, dict(identified, open=[dict(a, id="new"), unknown])),
        (1, dict(identified, open=[a, b])),
        (2, dict(removed, serial=10, id="10")),
        (2, dict(removed, last=b)),
        (3, dict(change, epoch=2)),
        (3, dict(change, open=[a], last=a)),
        (3, dict(change, last=a)),
        (3, dict(change, open=[dict(fresh, mute=True)])),
        (3, dict(change, open=[dict(fresh, channels=None)])),
        (4, dict(done, open=[])),
    ]
    bad = [(race[:i] + [row] + race[i+1:], False) for i, row in mutations]
    bad.extend([(race, True), (control, False), (race[:-1], False)])
    for event in ("lost", "gap", "ready"):
        bad.append(([*race[:3], dict(alone, event=event), change, done], False))
    for index, (records, is_control) in enumerate(bad):
        try:
            subscription(records, is_control)
        except ValueError:
            continue
        raise RuntimeError(f"invalid subscription trace {index} accepted")
    print(f"C0 rejected {len(bad)} faulty subscription traces.")

    def disconnected():
        raise RuntimeError("missing sync")

    for event in ("gap", "lost"):
        interruption = dict(alone, event=event, activity="unknown", open=None)
        for waiting in (False, True):
            try:
                if waiting:
                    subscription([*race[:3], interruption], wait=disconnected)
                else:
                    subscription([added, identified, interruption], control=True)
            except ContinuityError as exc:
                spontaneous = failure_reason(exc, None)
                require(spontaneous.startswith("continuity failure:") and event in spontaneous
                        and (not waiting or "missing sync" in spontaneous), "missing interruption")
                rejected = failure_reason(exc, RuntimeError("unexpected Core.error"))
                require(rejected.startswith("invalid:") and event in rejected
                        and "unexpected Core.error" in rejected, "missing relay rejection")
            else:
                raise RuntimeError(f"missed {event} during subscription")
    print("C0 distinguished relay aborts from spontaneous gap/lost during Props and sync waits.")
