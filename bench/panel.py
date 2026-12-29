"""Private panel test. Compare pw-dump, worker receptions, GTK and the mapped inspector."""

from copy import deepcopy
import json
from pathlib import Path
from queue import Queue
import re
import subprocess
from threading import Thread
import time
from typing import NamedTuple

import links
from relay import Relay
from run import PANEL, client_command
from trace import require


class Edge(NamedTuple):
    link: int
    source: int
    output: int
    left: str
    node: int
    port: int
    right: str
    kind: str
    state: str


def decode(value):
    coverage, *items = value.split(";")
    edges = []
    for item in items:
        key, source, output, left, node, port, right, kind, state = item.split(",")
        edges.append(Edge(int(key), int(source), int(output), left, int(node), int(port),
                          right, kind, state))
    return coverage, tuple(sorted(edges))


def expected(graph, name):
    serial = graph.nodes[name].serial
    classes = {graph.nodes[k].serial: v for k, v in graph.extra.items()}
    coverage, edges = "Ready", []
    for e in graph.edges.values():
        if e["output_node"] != serial:
            continue
        cls = classes.get(e["input_node"])
        if cls == "Audio/Source/Virtual":
            coverage = "Partial"
            continue
        kind = "Intermediate" if cls == "Audio/Filter" else "Sink"
        edges.append(Edge(e["id"], serial, e["output_port"], e["output_channel"], e["input_node"],
                          e["input_port"], e["input_channel"], kind, "Active"))
    return coverage, tuple(sorted(edges))


def endpoints(view):
    return sorted((e.source, e.output, e.node, e.port) for e in view[1])


def check_removal(initial, changes, names):
    # One node withdrawal can remove both channels, or each can disappear
    # separately. Each recorded change must remove at least one port pair.
    remaining = set(endpoints(initial))
    for _, pid, before, after in changes:
        current = set(endpoints(after))
        require(names[pid] == "A" and before[0] == after[0] == "Ready"
                and endpoints(before) == sorted(remaining) and current < remaining
                and len(current) == len(after[1]),
                "unexpected reroute on removal")
        remaining = current
    require(not remaining, "missing removal")


def destination(edge, nodes):
    return ("Intermediate" if edge.kind == "Intermediate" else "Logical output") + " · " + nodes[edge.node]


def check_summary(label, view, nodes):
    require(("Partial view" in label) == (view[0] == "Partial"), f"wrong coverage: {label}")
    require(("No visible links" in label) == (not view[1] and view[0] == "Ready"),
            "wrong empty summary")
    for edge in view[1]:
        require(destination(edge, nodes) in label, f"missing destination: {label}")
    require(label.count("Logical output · ") + label.count("Intermediate · ") ==
            len({e.node for e in view[1]}), f"wrong destination count: {label}")


def check_opening(row, pid, received):
    clock, opening, title, caption, inspector, details = row
    require(re.fullmatch(r"(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d", clock)
            and opening == f"Playback #{pid}" and title == "Game"
            and inspector.startswith(f"Game  ·  {opening}|")
            and f"  {clock}" in details
            and f"Playback #{pid}  ·  Reception {received} " in details, f"wrong history key: {row}")
    return caption, inspector, details


def check_row(row, change, nodes):
    """Compare the actual GTK inspector with the matching reception and opening."""
    received, pid, before, after = change
    caption, inspector, details = check_opening(row, pid, received)
    # The inspector can also show an explanation below the selected event.
    body = inspector.partition("|")[2]
    require((body + "|").startswith(caption + "|"), f"wrong link inspector: {row}")
    if after[0] == "Partial":
        require("interrupted" in caption and "complete set of links is unknown" in details
                and "Before ·" not in details, "false change at interruption")
        return
    if before[0] == "Partial":
        require("resumed" in caption and "Before ·" not in details, "compared across interruption")
        views = [("Observed", after)]
    else:
        require(caption.split("|")[:2] == ["Links", f"{len(before[1])} → {len(after[1])}"],
                f"wrong caption: {row}")
        views = [("Before", before), ("After", after)]
    lines = details.split("|")
    pairs, wanted = [], []
    for side, view in views:
        summary = next(s for s in lines if s.startswith(side + " · "))
        check_summary(summary, view, nodes)
        for edge in view[1]:
            state = {"Unknown": "State unknown", "Init": "Initializing"}.get(edge.state, edge.state)
            wanted.append((side + " · " + destination(edge, nodes), edge.left, edge.right, state))
    heading = ""
    for line in lines:
        if line.startswith(("Before · ", "After · ", "Observed · ")):
            heading = line
        elif match := re.fullmatch(r"  (FL|FR) \[\d+\] → (FL|FR) \[\d+\]  ·  (.+)", line):
            pairs.append((heading, *match.groups()))
    require(sorted(pairs) == sorted(wanted), f"wrong channels or link states: {row}")


def check_history(rows, changes, nodes):
    require(changes and len(rows) == len(changes), "history length mismatch")
    breaks = {}
    for row, change in zip(reversed(rows), changes):
        check_row(row, change, nodes)
        received, pid, before, after = change
        if after[0] == "Partial":
            breaks[pid] = (received, None)
        elif before[0] == "Partial":
            start, _ = breaks[pid]
            require(f"Interrupted at reception {start}|" in row[-1], "wrong interruption number")
            breaks[pid] = (start, received)
        elif pid in breaks:
            start, end = breaks[pid]
            require(f"Observation interrupted at {start} · Resumed at {end}|" in row[-1]
                    and "After resumption" in row[3], "missing interruption context")
        else:
            require("After resumption" not in row[3], "unrelated interruption")


def check_rejections(rows, changes, nodes):
    # Mutate the captured synthetic inspector text, keeping valid rows as a control.
    bad = [rows[:-1], [rows[1], rows[0], *rows[2:]]]
    for old, new in [("Playback #", "Playback #0"), ("Reception ", "Reception 0"),
                     ("Active", "Paused"), ("FL [", "FR ["), ("headphones", "speakers"),
                     ("After resumption", "Unknown"), ("No visible links", "Partial view")]:
        variant = [[cell.replace(old, new) for cell in row] for row in rows]
        bad.append(variant)
    for i, variant in enumerate(bad):
        try:
            check_history(variant, changes, nodes)
        except ValueError:
            continue
        raise RuntimeError(f"accepted incorrect GTK history {i}")
    print(f"Rejected {len(bad)} faulty GTK histories.")


class Client:
    def __init__(self, stack, stop, initial):
        self.graph = initial
        self.nodes = {ref.serial: name for name, ref in initial.nodes.items()}
        self.cards = {}
        self.controls = {}
        self.comparisons = set()
        self.props = {}
        self.b_changes = False
        self.allow_partial = False
        self.relay = Relay()
        self.process = subprocess.Popen([*client_command(PANEL), "--ignored", "--exact",
                                         "bench::integrated", "--nocapture", "--test-threads=1"],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        stack.callback(stop, self.process)
        self.queue = Queue()
        Thread(target=self.read, daemon=True).start()
        self.relay.accept()
        self.names = {}
        self.views = {}
        self.frames = []
        self.changes = []
        self.rows = []
        self.member = None
        self.held = False
        self.received = 1  # Session::disconnected consumes one reception before connecting.
        self.published = 0
        self.last_node = None
        self.removed = set()
        self.closing = None
        self.active = set(links.LEVELS)

    def read(self):
        for line in self.process.stdout:
            print(line.rstrip(), flush=True)
            if "P1\t" in line:
                self.queue.put(line.rstrip("\n").split("P1\t", 1)[1].split("\t"))
        self.queue.put(["eof"])

    def command(self, name, ack):
        self.process.stdin.write(name + "\n")
        self.process.stdin.flush()
        self.wait(lambda event: event == ack)

    def history(self, field):
        self.command("filter-" + field, "filtered")
        self.rows = []
        self.command("inspect", "inspected")
        print(f"Journal {field}: {len(self.rows)} rows.", flush=True)
        return self.rows

    def check_controls(self, *, check_sort=False):
        # Each mode gets a GTK tick before its mapped labels are inspected.
        self.controls.clear()
        self.comparisons.clear()
        self.command("compare", "switched")
        if check_sort:
            self.command("sort-gain", "switched")
            self.command("reverse-gain", "ascending")
            self.command("sort-id", "descending")
        self.command("read-comparison", "switched")
        self.command("controls", "controls")

    def reception(self, epoch, number, change, *players):
        self.received += 1
        if match := re.fullmatch(r"Some\(Props\(Serial\((\d+)\), PlaybackId\((\d+)\)\)\)", change):
            serial, pid = match.groups()
            name = self.names[pid]
            require(self.graph.nodes[name].serial == int(serial), "wrong measurement source")
            self.props[name] = self.received
        if change.startswith("node:"):
            self.last_node = int(change.split(":")[1])
        if change.startswith("removed:"):
            self.removed.add(int(change.split(":")[1]))
        require(epoch == "2" and int(number) == self.received and change not in
                ("Some(Gap)", "Some(Lost)", "graph-gap"), "audio interrupted")
        if "Removed" in change:
            require(change == self.closing, f"unexpected close: {change}")
            self.closing = None
            self.active.remove("A")
        if not self.views and not players:
            return
        require(len(players) == len(self.active) and len(self.names) == 2, "missing opening")
        views = {}
        for player in players:
            pid, member, gain, ceiling, mute, channels, value = player.split(":")
            name = self.names[pid]
            if self.member is None:
                self.member = member
            require(member == self.member != "0" and name in self.active and name not in views,
                    "attribution changed")
            require((float(gain), int(mute), list(map(float, channels.split(",")))) ==
                    self.graph.levels[name] and float(ceiling) == self.graph.ceilings[name],
                    f"changed controls on {name}")
            view = views[name] = decode(value)
            for edge in view[1]:
                require(not self.removed.intersection((edge.link, edge.source, edge.output,
                                                       edge.node, edge.port)), "stale endpoint")
            before = self.views.get(name)
            if before and before[0] != "Discovering":
                require(view[0] == "Ready" or (self.allow_partial and name == "A"
                        and view[0] == "Partial"), f"lost coverage for {name}")
                if before[0] != view[0] or (view[0] == "Ready" and endpoints(before) != endpoints(view)):
                    self.changes.append((self.received, pid, before, view))
                if name == "B" and not self.b_changes:
                    require(before == view, "B changed")
        self.views = views

    def wait(self, condition):
        deadline = time.monotonic() + 6
        while True:
            event, *fields = self.queue.get(timeout=max(0, deadline - time.monotonic()))
            if event == "open":
                serial, pid = fields
                name, = [k for k in links.LEVELS if self.graph.nodes[k].serial == int(serial)]
                require(pid not in self.names and name not in self.names.values(), "duplicate opening")
                self.names[pid] = name
            elif event == "rx":
                self.reception(*fields)
            elif event == "published":
                self.published = int(fields[0])
            elif event == "gtk":
                require(not self.held, "GTK consumed while held")
                status, *views = fields
                if status == "Ready":
                    frame = {self.names[k]: decode(v) for k, v in (s.split(":") for s in views)}
                    require(len(views) == len(self.active) and frame.keys() == self.active,
                            "incomplete GTK frame")
                    self.frames.append(frame)
                else:
                    require(not self.frames, "GTK lost inventory")
            elif event in ("held", "released"):
                self.held = event == "held"
            elif event == "sources":
                report, = fields
                # A last reading can still refer to a closed opening. Only
                # the current playback blocks must follow the active set.
                blocks = [s for s in report.split("||") if s.startswith("Playback #")]
                require(len(blocks) == len(self.active), "wrong number of current sources")
                for pid, name in self.names.items():
                    if name in self.active:
                        gain, mute, (left, right) = self.graph.levels[name]
                        state = "Muted" if mute else "Unmuted"
                        require(f"Playback #{pid}   Gain {gain:g}   ·   {state}   ·   Mixing ceiling "
                                f"{self.graph.ceilings[name]:g}×|Channels  {left:g} · {right:g}" in blocks,
                                f"wrong source report for {name}: {blocks}")
            elif event in ("ascending", "descending"):
                order = [self.names[n.removeprefix("#")] for n in fields]
                wanted = sorted(self.active, key=lambda name: self.graph.levels[name][0],
                                reverse=event == "descending")
                require(order == wanted, f"wrong {event} gain order: {fields}")
            elif event == "comparison":
                heading, *values, path, count = fields
                name = self.names[heading.removeprefix("#")]
                gain, mute, (left, right) = self.graph.levels[name]
                require(heading.startswith("#") and name not in self.comparisons
                        and values == [f"{gain:g}×", f"{self.graph.ceilings[name]:g}×",
                                       "On" if mute else "Off", f"{left:g}", f"{right:g}",
                                       f"{left:g} · {right:g}", "Left · Right"],
                        f"wrong current comparison: {fields}")
                check_summary(path, self.views[name], self.nodes)
                require(count == f"Direct links · {len(expected(self.graph, name)[1])}",
                        f"wrong direct link count: {fields}")
                self.comparisons.add(name)
            elif event == "control":
                name = self.names[fields[0][1:]]
                _, mute, channels = self.graph.levels[name]
                require(name not in self.controls and fields[1:] ==
                        ["Muted" if mute else "Unmuted", *(f"{v:g}" for v in channels)],
                        f"wrong mapped controls: {fields}")
                self.controls[name] = fields[1:]
            elif event == "controls":
                require(self.controls.keys() == self.active, "missing mapped controls")
                require(self.comparisons == self.active, "missing current comparison")
            elif event == "card":
                name = self.names[fields[0][1:]]
                gain, mute, _ = self.graph.levels[name]
                require(name not in self.cards and fields[1:-1] ==
                        [f"{gain:g}×", f"{self.graph.ceilings[name]:g}×", "Muted" if mute else "Unmuted"],
                        f"duplicate card or wrong settings: {fields}")
                self.cards[name] = fields[-1]
            elif event == "cards":
                require(self.cards.keys() == self.active, "wrong mapped cards")
                for name, label in self.cards.items():
                    check_summary(label, self.views[name], self.nodes)
            elif event == "row":
                self.rows.append(fields)
            elif event == "empty":
                require(fields == ["Positions  0", "Settings tracking  0", "Links  0"],
                        f"wrong disabled filters: {fields}")
            else:
                require(event in ("opened", "filtered", "inspected", "home", "end", "resized", "switched"),
                        f"unexpected {event}")
            if condition(event):
                return

    def barrier(self, graph):
        target = {name: expected(graph, name) for name in links.LEVELS}
        self.wait(lambda e: self.views == target and (self.held or
                  (e == "gtk" and self.frames and self.frames[-1] == target)))
        print(f"Matched rx={self.received} GTK frames={len(self.frames)} held={self.held} "
              f"IDs={self.names} A={target['A']}", flush=True)
        self.graph = graph
        if not self.held:
            self.cards.clear()
            self.command("cards", "cards")

    def close_unlinked_player(self, app, stop, player):
        self.command("history", "opened")
        self.history("links")
        check_history(self.rows, self.changes, self.nodes)
        check_rejections(self.rows, self.changes, self.nodes)
        before = self.rows
        changes = self.changes.copy()
        require(self.views["A"] == ("Ready", ()), "wrong pre-close state")
        self.graph.confirm(app)

        # Keep the inspector open and consume the publication covering the
        # entire teardown, even if removal spans several worker updates.
        self.command("hold", "held")
        survivor = deepcopy(self.graph)
        serial = survivor.nodes.pop("A").serial
        gone = {serial, *(survivor.ports.pop(("A", ch)).serial for ch in links.CHANNELS)}
        survivor.serials -= gone
        del survivor.levels["A"], survivor.ceilings["A"]
        pid, = [k for k, v in self.names.items() if v == "A"]
        self.closing = f"Some(Removed(Serial({serial}), PlaybackId({pid})))"
        print(f"Closing unlinked A #{pid}, serial={serial}, rows={len(before)}.", flush=True)
        # Collect even an erroneous interruption so that we can compare
        # the actual displayed rows across closure before rejecting it.
        self.allow_partial = True
        stop(player)
        self.wait(lambda e: not self.closing and gone <= self.removed)
        last = self.received
        self.wait(lambda e: e == "published" and self.published >= last)
        survivor.confirm(app)
        self.graph = survivor
        self.command("release", "released")
        self.wait(lambda e: e == "gtk")
        require(self.frames[-1] == self.views == {"B": expected(survivor, "B")},
                "wrong survivor after close")
        self.rows = []
        self.command("inspect", "inspected")
        require(self.rows == before and self.changes == changes, "normal close changed link history")
        self.command("home", "home")
        self.cards.clear()
        self.command("cards", "cards")
        self.command("sources", "sources")
        print(f"Normal close: {len(before)} → {len(self.rows)} identical rows, "
              f"pw-dump and GTK: {self.views}, mapped cards: {self.cards}.", flush=True)

    def finish(self):
        self.command("quit", "end")
        self.process.stdin.close()
        require(self.process.wait(timeout=5) == 0 and self.queue.get(timeout=2) == ["eof"],
                "test failed or extra records")
        self.relay.close()
        check_history(self.rows, self.changes, self.nodes)
        print(f"Matched {len(self.rows)} displayed history rows against worker receptions.")


def default(name):
    key = "default.audio.sink"
    value = {"name": name}
    subprocess.run(["pw-metadata", "-n", "default", "0", key, json.dumps(value), "Spa:String:JSON"],
                   check=True, timeout=3)
    dump = json.loads(subprocess.check_output(["pw-dump"], timeout=3))
    records = [entry for obj in dump if obj["type"].endswith(":Metadata")
               and obj["props"]["metadata.name"] == "default" for entry in obj["metadata"]
               if entry["subject"] == 0 and entry["key"] == key]
    print("Default metadata:", records, flush=True)
    require(len(records) == 1 and records[0]["value"] == value, "default did not change")


def check_control_row(row, pid, field, previous, current, before, after):
    caption, inspector, details = check_opening(row, pid, current)
    require(f"Before {previous} · After {current} · Epoch 2" in details
            and f"|Before {previous}|Reception|After {current}|" in inspector,
            f"wrong reading references: {row}")
    a, b = before.levels["A"], after.levels["A"]
    if field == "channels":
        pairs = list(zip(("Left", "Right"), a[2], b[2], strict=True))
    elif field == "mute":
        pairs = [("Mute", "On" if a[1] else "Off", "On" if b[1] else "Off")]
    elif field == "ceiling":
        pairs = [("Ceiling", before.ceilings["A"], after.ceilings["A"])]
    else:
        pairs = [("Gain", a[0], b[0])]
    for label, old, new in pairs:
        trend = ""
        if field == "channels":
            trend = "↗ Up|" if new > old else "↘ Down|" if new < old else "Same|"
        if field == "mute":
            summary = "Mute turned " + new.lower()
        else:
            old, new = f"{old:g}×", f"{new:g}×"
            summary = f"{label} {old} → {new}"
        require(summary in caption and f"|{old}|{label}|{new}|{trend}" in f"{inspector}|",
                f"wrong visible {label} comparison: {row}")
    for side, received, graph in [("Before", previous, before), ("After", current, after)]:
        gain, mute, channels = graph.levels["A"]
        state = "Muted" if mute else "Unmuted"
        levels = " · ".join(f"{v:g}×" for v in channels)
        require(f"{side} · Reception {received}|Gain {gain:g}× · Ceiling {graph.ceilings['A']:g}×"
                f" · {state}|Channels  {levels}|Positions  3 · 4" in details, f"wrong {side}: {row}")


def control_cases(client, app):
    """Compare one real widget update and one inspector row per stimulus."""
    pid, = [k for k, name in client.names.items() if name == "A"]
    initial = client.graph
    client.check_controls(check_sort=True)
    rows = {}
    for field, low, original in [("gain", 0.125, 0.5), ("ceiling", 0.5, 10.0),
                                 ("mute", True, False), ("channels", [0.25, 0.5], [0.625, 0.75])]:
        rows[field] = []
        for value in (low, original):
            client.command("hold", "held")
            before = client.graph
            previous = client.props["A"]
            client.graph = links.control(app, before, field, value)
            client.wait(lambda e: e == "published" and client.published >= client.props["A"] > previous)
            rows[field].append((previous, client.props["A"], before, client.graph))
            client.command("release", "released")
            client.barrier(client.graph)
            client.check_controls()
            print(f"pw-dump and widgets match {field} at {client.props['A']}: "
                  f"{client.graph.levels}, ceilings={client.graph.ceilings}", flush=True)
    initial.confirm(app)
    require(not client.changes, "links changed with playback controls")
    client.command("history", "opened")
    displayed = []
    for field, steps in rows.items():
        filtered = client.history(field)
        require(len(filtered) == len(steps), f"incorrect number of {field} changes")
        for row, step in zip(reversed(filtered), steps):
            check_control_row(row, pid, field, *step)
            displayed.append(row)
    # Empty categories are disabled. Check their displayed counts, then
    # verify the full list contains exactly the expected changes.
    client.command("empty-filters", "empty")
    require(client.history("all") == displayed[::-1], "unexpected combined control history")
    client.rows = []
    client.command("home", "home")


def additional_cases(client, app):
    # Every node is a null sink. Vary only the declared media class so that
    # one input is an intermediate and another is outside the observed scope.
    graph = client.graph
    extra = {"filter": "Audio/Filter", "excluded": "Audio/Source/Virtual"}
    for name, kind in extra.items():
        links.null_node(name, kind)
    graph = links.witness(app, set(graph.links), graph, extra=extra)
    client.nodes.update({ref.serial: name for name, ref in graph.nodes.items()})
    client.graph = graph
    # The default itself has no graph notification. Drain through the
    # unrelated filter announcements before creating any link.
    client.wait(lambda event: client.last_node == graph.nodes["filter"].serial)
    client.barrier(graph)
    require(not client.changes, "default implied a relink")

    def toggle(src, dst, channel="FL"):
        old = client.graph
        start = len(client.changes)
        key = src, dst, channel
        if key in old.links:
            links.cli("destroy", old.links[key].global_id)
        else:
            links.link(old, *key)
        graph = links.witness(app, old.links.keys() ^ {key}, old)
        client.barrier(graph)
        before, after = expected(old, src), expected(graph, src)
        changes = [(client.names[pid], endpoints(a), endpoints(b))
                   for _, pid, a, b in client.changes[start:]]
        wanted = [] if before[0] == after[0] == "Partial" else [(src, endpoints(before), endpoints(after))]
        require(changes == wanted, f"unexpected steps for {key}: {changes}")

    print("Split stereo, then restore both speaker channels.", flush=True)
    toggle("A", "speakers")
    toggle("A", "headphones")
    toggle("A", "headphones")
    toggle("A", "speakers")
    print("Direct intermediate, with no inferred final destination.", flush=True)
    toggle("A", "filter")
    toggle("A", "filter")
    print("Only A becomes partial. Change B during the interruption.", flush=True)
    client.allow_partial = True
    start = len(client.changes)
    toggle("A", "excluded")
    client.b_changes = True
    toggle("B", "speakers")
    toggle("B", "speakers")
    client.b_changes = False
    toggle("A", "speakers")
    toggle("A", "excluded")
    client.allow_partial = False
    changes = [(client.names[pid], old[0], new[0]) for _, pid, old, new in client.changes[start:]]
    require(changes == [("A", "Ready", "Partial"), ("B", "Ready", "Ready"),
                        ("B", "Ready", "Ready"), ("A", "Partial", "Ready")],
            f"incorrect interruption trace: {changes}")
    toggle("A", "speakers")


def run(stack, app, config, stop, player_a):
    path = Path("/inputs/config/volume-scout/config.toml")
    path.parent.mkdir(parents=True)
    path.write_text(config)
    Path("/inputs/state").mkdir()
    initial = links.setup(app)
    default("speakers")
    client = Client(stack, stop, initial)
    client.barrier(initial)
    client.command("wide", "resized")
    client.relay.verify()
    client.command("sources", "sources")
    control_cases(client, app)
    default("headphones")
    initial.confirm(app)
    additional_cases(client, app)

    def move(old, new, overlap):
        graph = client.graph
        keys = set(graph.links)
        steps = []
        start = len(client.changes)
        for target in ([new, old] if overlap else [old, new]):
            for channel in links.CHANNELS:
                key = "A", target, channel
                if target == old:
                    links.cli("destroy", graph.links[key].global_id)
                    keys.remove(key)
                else:
                    links.link(graph, *key)
                    keys.add(key)
                steps.append(sorted((graph.nodes[src].serial, graph.ports[src, ch].serial,
                                     graph.nodes[dst].serial, graph.ports[dst, ch].serial)
                                    for src, dst, ch in keys if src == "A"))
                if not client.held:
                    client.barrier(links.witness(app, keys, client.graph))
        if client.held:
            client.barrier(links.witness(app, keys, graph, fast=True))
        actual = [(client.names[pid], endpoints(after)) for _, pid, _, after in client.changes[start:]]
        require(actual == [("A", ports) for ports in steps], f"wrong channel sequence: {actual}")

    print("Slow round trip: GTK consumes every channel step.", flush=True)
    move("speakers", "headphones", False)
    move("headphones", "speakers", True)
    client.command("hold", "held")
    start = len(client.frames)
    before = len(client.changes)
    print("Controlled round trip: only GTK consumption held.", flush=True)
    move("speakers", "headphones", True)
    move("headphones", "speakers", False)
    last = client.received
    client.wait(lambda e: e == "published" and client.published >= last)
    client.command("release", "released")
    client.wait(lambda e: e == "gtk")
    require(len(client.frames) == start + 1 and len(client.changes) == before + 8
            and client.frames[-1] == client.views
            and endpoints(client.frames[-2]["A"]) == endpoints(client.views["A"]),
            "missing round trip between consecutive GTK consumptions")
    print(f"Controlled round trip between GTK frames {start} and {start+1}", flush=True)
    client.cards.clear()
    client.command("cards", "cards")
    move("speakers", "headphones", True)
    graph = client.graph
    start = len(client.changes)
    links.cli("destroy", graph.nodes["headphones"].global_id)
    client.barrier(links.witness(app, {k for k in graph.links if k[0] == "B"}, graph, unplug=True))
    client.close_unlinked_player(app, stop, player_a)
    client.finish()
    require(graph.nodes["headphones"].serial in client.removed, "missing headphone removal")
    check_removal(expected(graph, "A"), client.changes[start:], client.names)
    client.graph.confirm(app)
    print("Integrated panel passed.")
