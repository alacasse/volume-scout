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
from run import PANEL, client_command, namespaces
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


def decode(value, *, ordered=False):
    coverage, *items = value.split(";")
    edges = []
    for item in items:
        key, source, output, left, node, port, right, kind, state = item.split(",")
        edges.append(Edge(int(key), int(source), int(output), left, int(node), int(port),
                          right, kind, state))
    return coverage, tuple(edges if ordered else sorted(edges))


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


def check_opening(row, pid):
    clock, opening, title, caption, inspector, details = row
    require(re.fullmatch(r"(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d", clock)
            and opening == f"Playback #{pid}" and title == "Game"
            and inspector.startswith(f"Game  ·  {opening}|"), f"wrong history key: {row}")
    return caption, inspector, details


def sides(before, after, stacked):
    return ["Before", before, "After", after] if stacked else [before, after]


def link_table(before, after, nodes, stacked):
    """Derive the table and disclosure from the worker's ordered port observations."""
    ports = {}

    def state(item):
        return {"Unknown": "State unknown", "Init": "Initializing"}.get(item.state, item.state)

    def paths(edges):
        result = {}
        for edge in edges:
            key = edge.node, edge.source, edge.output, edge.port
            # The private graph uses distinct port pairs with matching channel codes.
            require(key not in result and edge.left == edge.right, "unexpected bench wiring")
            result[key] = edge
            for serial in (edge.output, edge.port):
                ports.setdefault(serial, len(ports) + 1)
        return result

    resumed = before[0] == "Partial"
    old = paths(() if resumed else before[1])
    new = paths(after[1])
    added = new.keys() - old.keys()
    removed = old.keys() - new.keys()
    kept = old.keys() & new.keys()
    groups = {}
    for role, keys in [("Observed" if resumed else "Added", added),
                       ("Removed", removed), ("Kept", kept)]:
        for key in sorted(keys):
            groups.setdefault(key[0], []).append((role, key, new.get(key) or old[key]))

    if resumed:
        visible = ["Link tracking resumed"]
        if new:
            visible.append(f"Observed at resumption · {len(new)}")
    else:
        if len(old) == 1 and not new:
            title = "Last visible link removed"
        elif len(old) == len(new) == 1:
            title = "Link changed port" if len(groups) == 1 else "Link changed destination"
        else:
            title = " · ".join(f"{n} link{'s' if n != 1 else ''} {role}"
                               for n, role in [(len(added), "added"), (len(removed), "removed")] if n)
        visible = [title]
        visible.extend(["Visible links"] if stacked else ["Visible links", "Before", "After"])
        visible.extend(["Total", *sides(str(len(old)), str(len(new)), stacked)])

    details = ["Playback ports → destination ports"] if groups else []
    for index, node in enumerate(sorted(groups), 1):
        entries = groups[node]
        _, _, first = entries[0]
        name = destination(first, nodes)
        if len(groups) > 1:
            name = f"{index}. {name}"
            details.append(f"Destination {index}")
        visible.append(name)
        channels = [edge.left for _, _, edge in entries]
        roles = [(role, edge.left) for role, _, edge in entries]
        for role, key, edge in entries:
            pair = f"{edge.left} [{ports[edge.output]}] → {edge.right} [{ports[edge.port]}]"
            channel = {"FL": "Left (FL)", "FR": "Right (FR)"}[edge.left]
            if channels.count(edge.left) > 1:
                channel = pair
            pair = f"{role} · {pair}"
            if roles.count((role, edge.left)) > 1:
                status = state(edge)
                if key in kept and state(old[key]) != status:
                    status = f"{state(old[key])} → {status}"
                pair += f" · {status}"
            details.append(pair)
            right = "Removed" if key in removed else f"{role} · {state(edge)}"
            if resumed or (key in kept and old[key].state == edge.state):
                visible.extend([channel, right])
            else:
                left = "Absent" if key in added else f"Present · {state(old[key])}"
                visible.extend([channel, *sides(left, right, stacked)])
    if not new:
        visible.append("No visible links")
    if groups:
        details.append("Port numbers apply only to this comparison.")
    return visible, details


def check_row(row, change, nodes, previous_break):
    """Match every collapsed fact and expanded label to the same worker reception."""
    received, pid, before, after = change
    caption, inspector, details = check_opening(row, pid)
    number, reading, label, date, *extra = details.split("|")
    require([number, reading, label] == [f"No.\u00a0{received}", "Event reading", "Event date"]
            and re.fullmatch(r"[A-Z][a-z]+ [0-9]{1,2}, [0-9]{4}", date),
            f"wrong link reception: {row}")
    references = []
    if after[0] == "Partial":
        expected = "Link tracking|interrupted"
        visible = ["Link tracking interrupted", "The complete set of links is unknown."]
    else:
        stacked = "|Visible links|Before|After|" not in inspector
        visible, ports = link_table(before, after, nodes, stacked)
        if before[0] == "Partial":
            expected = "Link tracking|resumed"
        else:
            delta = f"{len(before[1])} → {len(after[1])}"
            expected = "Links|Ports changed" if len(before[1]) == len(after[1]) else f"Links|{delta}"
            if previous_break:
                expected += "|After resumption"
                visible.insert(1, "After resumption")
        if previous_break:
            start, end = previous_break
            references.append(f"Observation interrupted at {start}")
            if end is not None:
                references.append(f"Resumed at {end}")
        references.extend(ports)
    visible.append("Only direct links are shown. They do not establish audibility or a physical connection.")
    require(caption == expected, f"wrong link caption: {row}")
    require(inspector.partition("|")[2].split("|") == visible,
            f"wrong folded link inspector: {row}, expected {visible}")
    require(extra == references, f"wrong link references or ports: {row}, expected {references}")


def check_history(rows, changes, nodes):
    require(changes and len(rows) == len(changes), "history length mismatch")
    breaks = {}
    for row, change in zip(reversed(rows), changes, strict=True):
        received, pid, before, after = change
        check_row(row, change, nodes, breaks.get(pid))
        if after[0] == "Partial":
            breaks[pid] = (received, None)
        elif before[0] == "Partial":
            start, _ = breaks[pid]
            breaks[pid] = (start, received)


def reject_history(rows, changes, nodes, reason):
    try:
        check_history(rows, changes, nodes)
    except ValueError:
        return
    raise RuntimeError(f"accepted incorrect GTK history: {reason}")


def check_round_trip(rows, changes, nodes, start):
    # These are the newest eight changes. Identical endpoints would also
    # result from suppressing the entire trip or replaying the earlier one.
    require(len(changes) == start + 8 and start >= 8, "missing controlled trip")
    check_history(rows, changes, nodes)
    reject_history(rows[8:], changes, nodes, "coalesced round trip")
    reject_history(rows[8:16] + rows[8:], changes, nodes, "replayed slow round trip")
    reject_history(rows[:3] + rows[4:5] + rows[3:4] + rows[5:], changes, nodes,
                   "reordered turnaround")
    print("Matched all eight held changes in GTK and rejected three faulty round trips.", flush=True)


def check_pairings():
    # The private graph uses one port per channel per destination. Exercise
    # the checker separately with two FL paths, only one of which pauses.
    a = Edge(1, 20, 21, "FL", 30, 31, "FL", "Sink", "Active")
    b = a._replace(link=2, output=22, port=32)
    c = a._replace(link=3, output=23, port=33, left="FR", right="FR", state="Paused")
    changes = [(318, "10", ("Ready", (a, b, c)), ("Ready", (b._replace(state="Paused"), a)))]
    nodes = {30: "speakers"}
    row = [
        "20:17:29", "Playback #10", "Game", "Links|3 → 2",
        "Game  ·  Playback #10|1 link removed|Visible links|Before|After|Total|3|2|"
        "Logical output · speakers|Right (FR)|Present · Paused|Removed|"
        "FL [1] → FL [2]|Kept · Active|"
        "FL [3] → FL [4]|Present · Active|Kept · Paused|"
        "Only direct links are shown. They do not establish audibility or a physical connection.",
        "No.\u00a0318|Event reading|Event date|December 29, 2026|Playback ports → destination ports|"
        "Removed · FR [5] → FR [6]|Kept · FL [1] → FL [2] · Active|"
        "Kept · FL [3] → FL [4] · Active → Paused|"
        "Port numbers apply only to this comparison.",
    ]
    check_history([row], changes, nodes)
    mutations = [
        (4, "Present · Paused|Removed", "Present|Removed · Paused"),
        (4, "Present · Active|Kept · Paused", "Present · Paused|Kept · Active"),
        (4, "Kept · Active|FL [3] → FL [4]|Present · Active|Kept · Paused",
            "Present · Active|Kept · Paused|FL [3] → FL [4]|Kept · Active"),
        (5, "No.\u00a0318", "No.\u00a0317|Previous reading for this playback|No.\u00a0318"),
        (5, "Removed · FR", "Added · FR"),
        (5, "Active → Paused", "Paused → Active"),
        (5, "Active|Kept · FL [3] → FL [4] · Active → Paused",
            "Active → Paused|Kept · FL [3] → FL [4] · Active"),
    ]
    for column, old, new in mutations:
        altered = row.copy()
        altered[column] = row[column].replace(old, new)
        reject_history([altered], changes, nodes, old)
    # Cross the two inputs while preserving all port numbers and states.
    for column in (4, 5):
        altered = row.copy()
        swapped = {"FL [2]": "FL [4]", "FL [4]": "FL [2]"}
        altered[column] = re.sub(r"FL \[[24]\]", lambda m: swapped[m[0]], row[column])
        reject_history([altered], changes, nodes, "swapped inputs")
    print(f"Rejected {len(mutations) + 2} faulty synthetic link comparisons.")


def check_rejections(rows, changes, nodes):
    # Mutate the captured synthetic inspector text, keeping valid rows as a control.
    reject_history(rows[:-1], changes, nodes, "missing event")
    reject_history([rows[1], rows[0], *rows[2:]], changes, nodes, "event order")
    # A correct technical transcript must not conceal an incorrect summary.
    bad = [row[:4] + [row[4].replace("headphones", "speakers"), row[5]] for row in rows]
    reject_history(bad, changes, nodes, "folded destination")
    mutations = [
        ("Playback #", "Playback #0"), ("No.\u00a0", "No.\u00a00"),
        ("Active", "Paused"), ("FL [", "FR ["), ("headphones", "speakers"),
        ("After resumption", "Unknown"), ("No visible links", "Partial view"),
        ("[1]", "[99]"), ("Added ·", "Kept ·"), ("|Removed|", "|Kept|"),
        ("Observed ·", "Added ·"), ("Kept ·", "Added ·"),
        ("Observation interrupted at ", "Observation interrupted at 0"),
        ("Resumed at ", "Resumed at 0"), ("Destination 2", "Destination 1"),
        ("The complete set of links is unknown.", "Total|0"),
        ("Present · Active", "Present · Paused"),
    ]
    for old, new in mutations:
        variant = [[cell.replace(old, new) for cell in row] for row in rows]
        reject_history(variant, changes, nodes, old)
    swapped = deepcopy(rows)
    reverse = {"Before": "After", "After": "Before"}
    for row in swapped:
        row[4] = "|".join(reverse.get(label, label) for label in row[4].split("|"))
    reject_history(swapped, changes, nodes, "inverted comparison")
    print(f"Rejected {4 + len(mutations)} faulty GTK histories.")


class Client:
    STARTUP_TIMEOUT = 20

    def __init__(self, stack, stop, initial):
        self.graph = initial
        self.nodes = {ref.serial: name for name, ref in initial.nodes.items()}
        self.cards = {}
        self.controls = {}
        self.comparisons = set()
        self.props = {}
        self.last_settings = {}
        self.b_changes = False
        self.allow_partial = False
        self.relay = Relay()
        self.process = subprocess.Popen([*client_command(PANEL), "-I", "-B",
                                         "/bench/gtk.py", *namespaces()],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        stack.callback(stop, self.process)
        self.queue = Queue()
        Thread(target=self.read, daemon=True).start()
        # The first poll starts the worker. GTK may build its private font
        # cache before that poll, so allow the same wait as for the first view.
        self.relay.listener.settimeout(self.STARTUP_TIMEOUT)
        self.relay.accept()
        self.names = {}
        self.views = {}
        self.history_views = {}
        self.frames = []
        self.taken = None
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
            self.command("grow-comparison", "resized")
        self.command("read-comparison", "switched")
        self.command("controls", "controls")

    def reception(self, epoch, number, change, *players):
        self.received += 1
        if match := re.fullmatch(r"Some\(Props\(Serial\((\d+)\), PlaybackId\((\d+)\)\)\)", change):
            serial, pid = match.groups()
            name = self.names[pid]
            require(self.graph.nodes[name].serial == int(serial), "wrong measurement source")
            self.props[name] = self.received
            self.last_settings[name] = (self.graph.levels[name], self.graph.ceilings[name])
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
            # The graph comparison ignores enumeration order. The local port
            # numbers in the inspector follow the worker's first encounter.
            observed = decode(value, ordered=True)
            view = views[name] = (observed[0], tuple(sorted(observed[1])))
            for edge in view[1]:
                require(not self.removed.intersection((edge.link, edge.source, edge.output,
                                                       edge.node, edge.port)), "stale endpoint")
            before = self.views.get(name)
            if before and before[0] != "Discovering":
                require(view[0] == "Ready" or (self.allow_partial and name == "A"
                        and view[0] == "Partial"), f"lost coverage for {name}")
                if before[0] != view[0] or (view[0] == "Ready" and endpoints(before) != endpoints(view)):
                    self.changes.append((self.received, pid, self.history_views[name], observed))
                if name == "B" and not self.b_changes:
                    require(before == view, "B changed")
            self.history_views[name] = observed
        self.views = views

    def wait(self, condition, *, timeout=6):
        deadline = time.monotonic() + timeout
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
            elif event == "taken":
                require(not self.held and self.taken is None, "unexpected worker consumption")
                self.taken = sorted(fields)
            elif event == "gtk":
                require(not self.held, "GTK consumed while held")
                require(self.taken == sorted(fields), "GTK frame differs from worker snapshot")
                self.taken = None
                status, *views = fields
                if status == "Ready":
                    frame = {self.names[k]: decode(v) for k, v in (s.split(":") for s in views)}
                    require(len(views) == len(self.active) and frame.keys() == self.active,
                            "incomplete GTK frame")
                    self.frames.append(frame)
                else:
                    require(not self.frames, "GTK lost inventory")
            elif event in ("held", "released"):
                require(self.taken is None and (event == "released") == self.held,
                        "unexpected poll gate transition")
                self.held = event == "held"
            elif event == "sources":
                values, report = fields
                # The last Props reception need not belong to the survivor.
                name = max(self.props, key=self.props.get)
                pid, = (pid for pid, player in self.names.items() if player == name)
                (gain, mute, (left, right)), ceiling = self.last_settings[name]
                state = "open" if name in self.active else "closed"
                expected_values = {
                    "source-identifier": "org.example.ScoutGame",
                    "source-origin": f"Playback #{pid} · {state}",
                    "source-gain": f"{gain:g}×",
                    "source-ceiling": f"{ceiling:g}×",
                }
                if state == "closed":
                    expected_values.update({"source-mute": "On" if mute else "Off",
                                            "source-channels": f"{left:g} · {right:g}"})
                displayed = json.loads(values)
                actual = {k: v for k, v in displayed if k not in
                          ("source-label", "source-scan", "source-empty")}
                require(actual == expected_values, f"wrong source cards: {displayed}")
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
                gain, mute, channels = self.graph.levels[name]
                require(name not in self.controls and fields[1:] ==
                        [f"{gain:g}×", f"{self.graph.ceilings[name]:g}×",
                         "Muted" if mute else "Unmuted", *(f"{v:g}" for v in channels)],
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
            elif event == "inspected":
                # Each opening and title is also checked against the worker
                # and the synthetic application in check_opening().
                identities = {(row[1], row[2]) for row in self.rows}
                expected_mode = "common" if len(identities) == 1 else "rows"
                require(fields == [expected_mode], f"wrong journal identity layout: {fields}")
                print(f"Journal identity: {expected_mode}, {len(self.rows)} rows.", flush=True)
            elif event == "empty":
                require(fields == ["Positions  0", "Settings tracking  0", "Links  0"],
                        f"wrong disabled filters: {fields}")
            else:
                require(event in ("opened", "filtered", "home", "ui-exited", "end", "resized", "switched"),
                        f"unexpected {event}")
            if condition(event):
                return

    def barrier(self, graph):
        target = {name: expected(graph, name) for name in links.LEVELS}
        # On first presentation GTK may still be building private font caches.
        self.wait(lambda e: self.views == target and (self.held or
                  (e == "gtk" and self.frames and self.frames[-1] == target)),
                  timeout=6 if self.frames else self.STARTUP_TIMEOUT)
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
        self.command("quit", "ui-exited")
        self.wait(lambda e: e == "end")
        require(self.taken is None, "unapplied worker snapshot")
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


SUPPLEMENT = ["Position codes in received order", "3 · 4", "Floor", "0×",
              "Volume lock", "Off", "Software mute", "Off", "Software channels", "1× · 1×"]


def check_supplement(graph):
    # These fields are constant in this scenario. Check them before the first
    # stimulus and after every write, independently of the panel and worker.
    player = graph.nodes["A"]
    dump = json.loads(subprocess.check_output(["pw-dump"], timeout=3))
    node, = [obj["info"] for obj in dump if obj["id"] == player.global_id]
    require(node["props"]["object.serial"] == player.serial, "wrong supplemental reading source")
    props, = node["params"]["Props"]
    params = props["params"]
    require(props["channelMap"] == ["FL", "FR"] and props["softMute"] is False
            and props["softVolumes"] == [1, 1]
            and params[params.index("channelmix.min-volume") + 1] == 0
            and params[params.index("channelmix.lock-volumes") + 1] is False,
            f"unexpected supplemental settings: {props}")


def check_readings(details, previous, current, epoch, dates, extra):
    """Match the entire mapped disclosure, including labels without a widget name."""
    require(current > previous, "invalid worker reading order")
    hint = "This window numbers observations for all playbacks in the order they arrive."
    if current != previous + 1:
        hint = "Why the gap? " + hint
    require(any(details == "|".join([
        f"No.\u00a0{previous}", "Previous reading for this playback",
        f"No.\u00a0{current}", "Event reading", hint, "Event date", day,
        "Audio connection", f"No.\u00a0{epoch}", "Origin of change", "Unknown", *extra,
    ]) for day in dates), f"wrong reception details: {details}")


def check_empty_supplement():
    # Chromium in the demo: all available settings already appear in the table.
    dates = ["December 29, 2026"]
    valid = ("No.\u00a0216|Previous reading for this playback|No.\u00a0281|Event reading|"
             "Why the gap? This window numbers observations for all playbacks in the order "
             "they arrive.|Event date|December 29, 2026|Audio connection|No.\u00a01|"
             "Origin of change|Unknown")
    check_readings(valid, 216, 281, 1, dates, [])
    for duplicate in ["Playback #4", "Before", "After", "Unmuted", "Gain|0.5×",
                      "Ceiling|10×|0.5×", "Mute|Off", "Channels|1× · 1×", "Positions|Unknown"]:
        try:
            check_readings(valid + "|" + duplicate, 216, 281, 1, dates, [])
        except ValueError:
            continue
        raise RuntimeError(f"accepted duplicate reception detail: {duplicate}")


def event_date():
    now = time.localtime()
    return time.strftime("%B", now) + f" {now.tm_mday}, {now.tm_year}"


def check_control_row(row, pid, field, previous, current, before, after, dates):
    caption, inspector, details = check_opening(row, pid)
    check_readings(details, previous, current, 2, dates, SUPPLEMENT)
    heading, header, table = inspector.partition("|Setting|")
    require(header and inspector.split("|").count("Setting") == 1,
            f"wrong comparison header: {row}")
    stacked = not table.startswith("Before|After|")
    table = table.removeprefix("Before|After|")
    expected = []
    a, b = before.levels["A"], after.levels["A"]
    if field == "channels":
        require(inspector.split("|").count("Channels") == 1 and table.startswith("Channels|Left|"),
                f"wrong channels header: {row}")
        pairs = list(zip(("Left", "Right"), a[2], b[2], strict=True))
        title = "Levels by side"
        changed = [pair for pair in pairs if pair[1] != pair[2]]
        if len(changed) == 1:
            name, old, new = changed[0]
            title = f"{name} · Level " + ("rose" if new > old else "fell")
        elif all(new > old for _, old, new in pairs):
            title = "Both levels rose"
        elif all(new < old for _, old, new in pairs):
            title = "Both levels fell"
        expected.append("Channels")
    elif field == "mute":
        pairs = [("Mute", "On" if a[1] else "Off", "On" if b[1] else "Off")]
        title = "Mute turned on" if b[1] else "Mute turned off"
    elif field == "ceiling":
        pairs = [("Ceiling", before.ceilings["A"], after.ceilings["A"])]
        title = "Ceiling rose" if after.ceilings["A"] > before.ceilings["A"] else "Ceiling fell"
    else:
        pairs = [("Gain", a[0], b[0])]
        title = "Gain rose" if b[0] > a[0] else "Gain fell"
    require(heading.partition("|")[2] == title, f"wrong comparison title: {row}")
    for label, old, new in pairs:
        expected.append(label)
        if field == "mute":
            summary = title
            expected.extend(sides(old, new, stacked))
        else:
            summary = f"{label} {old:g}× → {new:g}×"
            if field == "channels":
                trend = "↗ Up" if new > old else "↘ Down" if new < old else "Same"
                expected.append(trend)
            if field == "channels" and old == new:
                summary = f"{label} {old:g}×"
                expected.append(f"{old:g}×")
            else:
                expected.extend(sides(f"{old:g}×", f"{new:g}×", stacked))
        require(summary in caption, f"wrong {label} summary: {row}")
    expected.append("Unchanged settings")
    for key, label, value in [
        ("gain", "Gain", f"{b[0]:g}×"),
        ("ceiling", "Ceiling", f"{after.ceilings['A']:g}×"),
        ("mute", "Mute", "On" if b[1] else "Off"),
        ("channels", "Channels", " · ".join(f"{v:g}×" for v in b[2])),
        ("positions", "Positions", "Left · Right"),
    ]:
        if key != field:
            expected.extend([label, value])
    expected.append("These settings do not measure what you hear.")
    require(table == "|".join(expected), f"wrong visible settings: {row}")


def check_combined_controls(combined, displayed, pid):
    # The mapped grid can already have shared headings in one traversal
    # and still have per-value headings in the other. Validate each whole
    # table independently against the same readings, in newest-first order.
    require(len(combined) == len(displayed), "wrong combined control count")
    for row, (filtered, field, step) in zip(combined, reversed(displayed), strict=True):
        require(row[:4] == filtered[:4] and row[5:] == filtered[5:],
                f"wrong combined control event: {row}, expected {filtered}")
        check_control_row(row, pid, field, *step)


def control_cases(client, app):
    """Compare one real widget update and one inspector row per stimulus."""
    pid, = [k for k, name in client.names.items() if name == "A"]
    check_empty_supplement()
    check_pairings()
    initial = client.graph
    check_supplement(initial)
    client.check_controls(check_sort=True)
    rows = {}
    for field, low, original in [("gain", 0.125, 0.5), ("ceiling", 0.5, 10.0),
                                 ("mute", True, False), ("channels", [0.25, 0.5], [0.625, 0.75])]:
        rows[field] = []
        for value in (low, original):
            client.command("hold", "held")
            before = client.graph
            previous = client.props["A"]
            start = event_date()
            client.graph = links.control(app, before, field, value)
            client.wait(lambda e: e == "published" and client.published >= client.props["A"] > previous)
            rows[field].append((previous, client.props["A"], before, client.graph,
                                {start, event_date()}))
            check_supplement(client.graph)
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
            displayed.append((row, field, step))
    # Empty categories are disabled. Check their displayed counts, then
    # verify the full list contains exactly the expected changes.
    client.command("empty-filters", "empty")
    combined = client.history("all")
    check_combined_controls(combined, displayed, pid)
    for fault in ("missing", "order", "value", "inversion", "side"):
        altered = deepcopy(combined)
        if fault == "missing":
            altered.pop()
        elif fault == "order":
            altered[0], altered[1] = altered[1], altered[0]
        else:
            replacements = {
                "value": {"0.625×": "0.25×"},
                "inversion": {"Before": "After", "After": "Before"},
                "side": {"Left": "Right", "Right": "Left"},
            }[fault]
            altered[0][4] = "|".join(replacements.get(s, s) for s in altered[0][4].split("|"))
        try:
            check_combined_controls(altered, displayed, pid)
        except ValueError:
            continue
        raise RuntimeError(f"accepted incorrect combined control history: {fault}")
    print("Matched combined controls and rejected five faulty histories.", flush=True)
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
    client.command("history", "opened")
    check_round_trip(client.history("links"), client.changes, client.nodes, before)
    client.rows = []
    client.command("home", "home")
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
