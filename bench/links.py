"""Private two-sink graph. Only the driver edits it, one barrier at a time."""

from copy import deepcopy
from dataclasses import dataclass
import json
import subprocess
import time

from trace import Trace, require, synthetic

AUDIO_LIBS = """
    audio.convert.* = audioconvert/libspa-audioconvert
    audio.adapt = audioconvert/libspa-audioconvert
"""
MODULES = """
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
"""
CHANNELS = ("FL", "FR")
LEVELS = {"A": (0.5, False, [0.625, 0.75]), "B": (0.375, True, [0.25, 0.875])}


def cli(*args):
    subprocess.run(["pw-cli", *map(str, args)], stdout=subprocess.DEVNULL, check=True, timeout=3)


@dataclass(frozen=True)
class Ref:
    global_id: int
    serial: int


class Snapshot:
    """Resolve every link through the nodes and ports in the same pw-dump."""

    def confirm(self, app):
        require(vars(Snapshot(app, self.extra)) == vars(self), "graph changed while observing the barrier")

    def __init__(self, app, extra=None):
        self.extra = extra or {}
        self.nodes, self.ports, self.links = {}, {}, {}
        self.edges, self.levels, self.ceilings = {}, {}, {}
        objects = json.loads(subprocess.check_output(["pw-dump"], timeout=3))
        names, channels, self.serials = {}, {}, set()
        for kind in ("Node", "Port", "Link"):
            for obj in objects:
                if obj["type"] != "PipeWire:Interface:" + kind:
                    continue
                info = obj["info"]
                props = info["props"]
                ref = Ref(obj["id"], props["object.serial"])
                require(type(ref.serial) is int and ref.serial not in self.serials,
                        "invalid object serial")
                self.serials.add(ref.serial)
                if kind == "Node":
                    name = props["node.name"]
                    require(name not in self.nodes, "duplicate node")
                    self.nodes[name] = ref
                    names[ref.global_id] = name
                    if name in LEVELS:
                        require(props["media.class"] == "Stream/Output/Audio"
                                and props["application.id"] == app
                                and props["application.name"] == "ScoutGame", "unexpected player")
                        levels, = info["params"]["Props"]
                        self.levels[name] = (levels["volume"], levels["mute"], levels["channelVolumes"])
                        params = levels["params"]
                        self.ceilings[name] = params[params.index("channelmix.max-volume") + 1]
                    elif name in self.extra:
                        require(props["media.class"] == self.extra[name], "wrong test node class")
                    else:
                        require(name in ("speakers", "headphones")
                                and props["media.class"] == "Audio/Sink", "unexpected sink")
                elif kind == "Port":
                    name, channel = names[props["node.id"]], props["audio.channel"]
                    require(channel in CHANNELS and (name, channel) not in self.ports
                            and props["port.direction"] == ("out" if name in LEVELS else "in"),
                            "unexpected port")
                    require(props["port.id"] == CHANNELS.index(channel), "unexpected port index")
                    self.ports[name, channel] = ref
                    channels[ref.global_id] = channel
                else:
                    output, target = names[info["output-node-id"]], names[info["input-node-id"]]
                    source, sink = info["output-port-id"], info["input-port-id"]
                    channel = channels[source]
                    key = output, target, channel
                    require(key not in self.links and output in LEVELS and target not in LEVELS
                            and self.ports[output, channel].global_id == source
                            and self.ports[target, channel].global_id == sink, "miswired link")
                    self.links[key] = ref
                    self.edges[ref.serial] = dict(
                        id=ref.serial, state=info["state"],
                        output_node=self.nodes[output].serial, input_node=self.nodes[target].serial,
                        output_port=self.ports[output, channel].serial, output_channel=channel,
                        input_port=self.ports[target, channel].serial, input_channel=channels[sink])


def witness(app, expected, previous=None, unplug=False, setup=False, fast=False, extra=None):
    names = {"A", "B", "speakers"}
    if extra is None and previous:
        extra = previous.extra
    names.update(extra or {})
    if not unplug:
        names.add("headphones")
    deadline = time.monotonic() + 5
    prior = None
    while time.monotonic() < deadline:
        graph = Snapshot(app, extra)
        if previous and previous.levels == LEVELS:
            require(graph.levels == LEVELS and graph.ceilings == previous.ceilings,
                    "changed playback controls")
        if (graph.nodes.keys() == names and len(graph.ports) == 2 * len(names)
                and graph.links.keys() == expected
                and all(edge["state"] == "active" for edge in graph.edges.values())
                and (setup or graph.levels == LEVELS) and (fast or vars(graph) == prior)):
            if previous:
                for current, old in [(graph.nodes, previous.nodes), (graph.ports, previous.ports),
                                     (graph.links, previous.links)]:
                    require(all(current[k] == old[k] for k in current.keys() & old.keys()),
                            "replaced a surviving object")
                require(graph.ceilings == previous.ceilings, "changed ceiling")
            print(f"pw-dump: nodes={graph.nodes} ports={graph.ports} links={graph.links} levels={graph.levels} "
                  f"ceilings={graph.ceilings} edges={graph.edges}", flush=True)
            return graph
        prior = vars(graph)
        time.sleep(.03)
    raise TimeoutError(f"expected links {expected}, got {prior}")


def link(graph, source, target, channel):
    # create-link takes node-local port indexes. Verify the global endpoints independently.
    index = CHANNELS.index(channel)
    cli("create-link", graph.nodes[source].global_id, index, graph.nodes[target].global_id,
        index, "{ object.linger = true }")


def null_node(name, media_class):
    cli("create-node", "adapter", "{ factory.name = support.null-audio-sink "
        f'node.name = {name} media.class = {media_class} audio.position = "FL,FR" '
        "object.linger = true adapter.auto-port-config = { mode = dsp position = preserve } }")


def setup(app):
    for name in ("speakers", "headphones"):
        null_node(name, "Audio/Sink")
    graph = witness(app, set(), setup=True)
    expected = set()
    for source in LEVELS:
        for channel in CHANNELS:
            link(graph, source, "speakers", channel)
            expected.add((source, "speakers", channel))
    # Initial format negotiation can reset gain. Set the controls only after it finishes.
    graph = witness(app, expected, graph, setup=True)
    for name, (gain, mute, channels) in LEVELS.items():
        cli("set-param", graph.nodes[name].global_id, "Props",
            f"{{ volume: {gain} mute: {str(mute).lower()} channelVolumes: {channels} }}")
    return witness(app, expected, graph)


def control(app, previous, field, value, *, after_write=None):
    """Change one setting of A. Require two dumps with every other field unchanged."""
    expected = deepcopy(previous)
    if field == "ceiling":
        expected.ceilings["A"] = value
        props = f'params: [ "channelmix.max-volume" {value} ]'
    else:
        keys = {"gain": "volume", "mute": "mute", "channels": "channelVolumes"}
        levels = list(expected.levels["A"])
        levels[list(keys).index(field)] = value
        expected.levels["A"] = tuple(levels)
        props = f"{keys[field]}: {json.dumps(value)}"
    args = ["set-param", str(previous.nodes["A"].global_id), "Props", "{ " + props + " }"]
    if after_write:
        with subprocess.Popen(["pw-cli", "-m", *args], stdout=subprocess.DEVNULL,
                              stdin=subprocess.DEVNULL) as writer:
            try:
                after_write()
            finally:
                if writer.poll() is None:
                    writer.terminate()
    else:
        cli(*args)
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        graph = Snapshot(app)
        if vars(graph) == vars(expected):
            graph.confirm(app)
            return graph
        require(vars(graph) == vars(previous),
                f"unexpected change: {graph.levels} {graph.ceilings} {graph.edges}")
        time.sleep(.02)
    raise TimeoutError(f"no {field} stimulus")


def move(app, case):
    graph = setup(app)
    expected = set(graph.links)
    yield graph
    order = ["speakers", "headphones"]
    if case == "connect-first":
        order.reverse()
    for target in order:
        for channel in CHANNELS:
            key = "A", target, channel
            if target == "speakers":
                cli("destroy", graph.links[key].global_id)
                expected.remove(key)
            else:
                link(graph, *key)
                expected.add(key)
            graph = witness(app, expected, graph)
            yield graph
    cli("destroy", graph.nodes["headphones"].global_id)
    yield witness(app, {k for k in expected if k[0] == "B"}, graph, unplug=True)


def observed(row, ids, graph):
    """Flatten only after checking the grouping, ownership and coverage."""
    edges = {}
    ready = set()
    for name in LEVELS:
        node = graph.nodes[name].serial
        playback, = [p for p in row["open"] if p["id"] == ids[node]]
        require(playback["ceiling"] == graph.ceilings[name], f"changed ceiling for {name}")
        view = playback["connections"]
        require(view and view["coverage"] in {"discovering", "partial", "ready"},
                f"missing graph for {name}")
        if view["coverage"] == "ready":
            ready.add(name)
        seen = set()
        for dest in view["destinations"]:
            require(dest["kind"] == "sink" and dest["node"] not in seen and dest["links"],
                    f"misgrouped destination for {name}")
            seen.add(dest["node"])
            for edge in dest["links"]:
                require(edge["output_node"] == node and edge["input_node"] == dest["node"]
                        and edge["id"] not in edges, "duplicate or misplaced link")
                edges[edge["id"]] = edge
    return edges, ready


class LinkTrace(Trace):
    stream_events = Trace.stream_events | {"state"}
    discovery = Trace.discovery | {"graph", "state"}

    def read(self, deadline):
        row = super().read(deadline)
        print(json.dumps(row, separators=(",", ":")), flush=True)
        require(type(row["epoch"]) is int and row["epoch"] == 1, "changed epoch")
        if row["event"] == "end":
            require(row["received"] is None, "end counted as an audio event")
        else:
            require(type(row["received"]) is int and row["received"] == self.seq,
                    "missing or reordered transition")
        if row["event"] != "graph":
            require(row["removed"] is None, "unexpected graph removal")
        return row

    def initial(self, graph):
        self.levels = {graph.nodes[k].serial: v for k, v in graph.levels.items()}
        self.previous = graph
        row = self.expect("ready", self.levels)
        self.barrier(graph, row)

    def barrier(self, graph, row=None, finishing=False):
        # One action between barriers. Allow negotiation and channel-by-channel
        # removal, never an unrelated link, stale endpoint or interruption of B.
        deadline = time.monotonic() + 5
        old = self.previous
        allowed = old.edges | graph.edges
        retiring = old.serials - graph.serials
        new_links = graph.edges.keys() - old.edges.keys()
        discovered = set()
        initial = row is not None
        removed = set()
        while True:
            if row is None:
                row = self.read(deadline)
                event, serial = row["event"], row["serial"]
                if event in ("state", "props", "identified"):
                    require(serial in self.ids and self.ids[serial] == row["id"], "replaced playback")
                    if event == "props":
                        self.last = (serial, self.levels[serial])
                else:
                    require((event == "graph" or (finishing and event == "end"))
                            and serial is None and row["id"] is None, f"unexpected {event}")
                self.check_snapshot(row, self.levels, None)
            if row["removed"] is not None:
                require(row["removed"] in retiring - removed, "unexpected removal")
                removed.add(row["removed"])
            edges, ready = observed(row, self.ids, graph)
            require(initial or "B" in ready, "lost coverage of B")
            require(edges.keys() <= allowed.keys(), "foreign link")
            for key in (old.edges.keys() | discovered) - removed - edges.keys():
                edge = allowed[key]
                # A confirmed endpoint removal immediately withdraws its links,
                # even when the link objects themselves are still being retired.
                require(removed.intersection((edge["input_node"], edge["input_port"])),
                        "link disappeared before its own or its endpoint's removal")
            for key, edge in edges.items():
                require(not removed.intersection((key, edge["input_node"], edge["input_port"],
                                                   edge["output_node"], edge["output_port"])),
                        "link survived object removal")
                expected = allowed[key]
                require(edge == dict(expected, state=edge["state"]), "changed link endpoints")
                if key in new_links - discovered:
                    require(row["event"] == "graph" and edge["state"] == "unknown",
                            "new link did not start in unknown state")
                    discovered.add(key)
                if edge["output_node"] == graph.nodes["B"].serial:
                    require(edge == expected, "B changed link state")
            matched = ready == LEVELS.keys() and edges == graph.edges and removed == retiring
            if finishing:
                require(matched, "graph changed before end")
                if row["event"] == "end":
                    return
            elif matched:
                require(row["event"] in ("ready", "graph"), "missing graph transition")
                self.previous = graph
                print(f"Barrier {self.seq}: IDs={self.ids}, active links={sorted(edges)}", flush=True)
                return
            row = None

    def finish_links(self):
        self.command("quit")
        self.barrier(self.previous, finishing=True)
        self.check_exit()


def check_rejections(before, after):
    """Replay an unplug, including the partial view while link removals are pending."""
    ids = {before.nodes[name].serial: name for name in LEVELS}
    levels = {serial: LEVELS[name] for serial, name in ids.items()}
    removed = [before.nodes["headphones"].serial]
    removed.extend(sorted(before.serials - after.serials - set(removed)))
    a, b = [dict(id=name, member="game", gain=gain, mute=mute, channels=channels,
                 ceiling=after.ceilings[name], connections=dict(coverage="ready", destinations=[]))
            for name, (gain, mute, channels) in LEVELS.items()]
    b["connections"]["destinations"].append(dict(
        node=after.nodes["speakers"].serial, kind="sink", links=list(after.edges.values())))
    partial = dict(a, connections=dict(coverage="partial", destinations=[]))
    rows = [dict(seq=i, epoch=1, received=i, event="graph", removed=key, serial=None, id=None,
                 open=[a if i == len(removed) else partial, b], activity="active",
                 last=None, profile_status="unknown", profile=None, history=0.4, requested=0.8)
            for i, key in enumerate(removed, 1)]

    def replay(records):
        with synthetic(records, checker=LinkTrace) as trace:
            trace.previous, trace.ids, trace.levels = before, ids, levels
            trace.barrier(after)

    replay(rows)
    replay([dict(row, open=[a, b]) for row in rows])
    first, last = rows[0], rows[-1]
    dest, = b["connections"]["destinations"]
    left, right = dest["links"]
    bad = [dict(first, event="gap", removed=None), dict(first, epoch=2), dict(first, received=2),
           dict(first, removed=None), dict(first, removed=removed[1], open=[a, b]),
           dict(first, open=[dict(partial, id="new"), b]),
           dict(first, open=[dict(partial, ceiling=1), b]),
           dict(first, open=[partial, dict(b, gain=0.5)]),
           dict(first, open=[partial, dict(b, connections=a["connections"])])]
    for links in ([left], [left, left], [left, dict(right, input_port=left["input_port"])],
                  [left, dict(right, state="paused")]):
        view = dict(coverage="ready", destinations=[dict(dest, links=links)])
        bad.append(dict(first, open=[partial, dict(b, connections=view)]))
    cases = [[fault, *rows[1:]] for fault in bad]
    cases.append([*rows[:-1], dict(last, open=[partial, b])])
    for i, records in enumerate(cases):
        try:
            replay(records)
        except ValueError:
            continue
        raise RuntimeError(f"invalid link trace {i} accepted")
    print(f"Rejected {len(cases)} faulty link traces.")
