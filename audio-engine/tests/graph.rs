use audio_engine::{
    Connections, Coverage, Direction, Endpoint, Engine, Epoch, Event, GraphEvent as G, GraphId,
    Identity, Inventory, Levels, Link, LinkState, Node, NodeKind, OpeningId, Port, Serial,
    StreamId,
};

const EPOCH: Epoch = Epoch(1);

fn id(serial: u64) -> GraphId {
    GraphId {
        epoch: EPOCH,
        serial: Serial(serial),
        generation: 1,
    }
}

fn next(old: GraphId) -> GraphId {
    GraphId {
        generation: old.generation + 1,
        ..old
    }
}

fn stream(n: u64) -> StreamId {
    StreamId {
        epoch: EPOCH,
        serial: Serial(n),
    }
}

fn node(n: GraphId, kind: NodeKind) -> G {
    G::Node(Node {
        id: n,
        stream: (kind == NodeKind::Playback).then_some(StreamId {
            epoch: n.epoch,
            serial: n.serial,
        }),
        kind,
        name: Some("Same label".into()),
    })
}

fn port(p: GraphId, n: GraphId, direction: Direction, channel: Option<&str>) -> G {
    G::Port(Port {
        id: p,
        node: n,
        direction,
        channel: channel.map(str::to_owned),
    })
}

fn link(n: u64, source: u64, out: u64, target: u64, input: u64) -> Link {
    Link {
        id: id(n),
        output: Endpoint {
            node: id(source),
            port: id(out),
        },
        input: Endpoint {
            node: id(target),
            port: id(input),
        },
    }
}

fn graph(engine: &mut Engine, events: impl IntoIterator<Item = G>) {
    for event in events {
        let before = engine.received();
        let raw = Event::Graph(event);
        let change = engine.apply(engine.epoch(), &raw).unwrap();
        assert_eq!(change.opening, None);
        assert_eq!(change.received, before + 1);
        assert_eq!(change.epoch, engine.epoch());
        assert_eq!(change.event, raw);
    }
}

fn open(engine: &mut Engine, n: u64) -> OpeningId {
    let s = stream(n);
    let opening = engine
        .apply(EPOCH, &Event::Added(s))
        .unwrap()
        .opening
        .unwrap();
    let identity = Identity::new(Some("same.id"), Some("Player"), Some("player"), None);
    engine
        .apply(EPOCH, &Event::Identified(s, identity))
        .unwrap();
    let levels = Levels {
        gain: Some(0.25 * n as f64),
        ceiling: Some(10.0),
        ..Levels::default()
    };
    engine.apply(EPOCH, &Event::Props(s, levels)).unwrap();
    graph(engine, [node(id(n), NodeKind::Playback)]);
    opening
}

fn stereo(engine: &mut Engine, n: u64, direction: Direction) {
    graph(
        engine,
        [
            port(id(n * 10), id(n), direction, Some("FL")),
            port(id(n * 10 + 1), id(n), direction, Some("FR")),
        ],
    );
}

fn pair(base: u64, from: u64, to: u64) -> [G; 2] {
    [0, 1].map(|i| G::Link(link(base + i, from, from * 10 + i, to, to * 10 + i)))
}

fn targets(view: &Connections) -> Vec<GraphId> {
    view.destinations.iter().map(|d| d.node.id).collect()
}

#[test]
fn moving_only_one_stereo_opening_preserves_the_other_in_both_orders() {
    for add_first in [true, false] {
        let mut engine = Engine::new(EPOCH);
        let a = open(&mut engine, 1);
        let b = open(&mut engine, 2);
        for source in [1, 2] {
            stereo(&mut engine, source, Direction::Output);
        }
        for sink in [3, 4] {
            graph(&mut engine, [node(id(sink), NodeKind::Sink)]);
            stereo(&mut engine, sink, Direction::Input);
        }
        graph(&mut engine, pair(100, 1, 3));
        graph(&mut engine, pair(110, 2, 3));
        engine.apply(EPOCH, &Event::Ready).unwrap();
        assert_eq!(
            engine.connections(a).unwrap().coverage,
            Coverage::Discovering
        );
        graph(
            &mut engine,
            [
                G::Ready,
                G::State(id(100), LinkState::Active),
                G::State(id(101), LinkState::Paused),
            ],
        );
        let before = engine.openings().to_vec();
        let speakers = engine.connections(a).unwrap();
        assert_eq!(speakers.coverage, Coverage::Ready);
        assert_eq!(targets(&speakers), [id(3)]);
        let links = &speakers.destinations[0].links;
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].output.channel.as_deref(), Some("FL"));
        assert_eq!(links[1].input.channel.as_deref(), Some("FR"));
        assert_eq!(
            (links[0].state, links[1].state),
            (LinkState::Active, LinkState::Paused)
        );
        let untouched = engine.connections(b).unwrap();
        assert_eq!(targets(&untouched), [id(3)]);
        assert_eq!(untouched.destinations[0].links.len(), 2);
        let disconnect = [G::Removed(id(100)), G::Removed(id(101))];
        if add_first {
            graph(&mut engine, pair(120, 1, 4));
            let overlap = engine.connections(a).unwrap();
            assert_eq!(targets(&overlap), [id(3), id(4)]);
            assert_eq!(overlap.destinations[1].links[0].state, LinkState::Unknown);
            graph(&mut engine, disconnect);
        } else {
            graph(&mut engine, disconnect);
            let between = engine.connections(a).unwrap();
            assert_eq!(between.coverage, Coverage::Ready);
            assert!(between.destinations.is_empty());
            graph(&mut engine, pair(120, 1, 4));
        }
        assert_eq!(targets(&engine.connections(a).unwrap()), [id(4)]);
        graph(&mut engine, [G::Removed(id(4))]);
        let unplugged = engine.connections(a).unwrap();
        assert_eq!(unplugged.coverage, Coverage::Ready);
        assert!(unplugged.destinations.is_empty());
        assert_eq!(engine.connections(b).unwrap(), untouched);
        graph(&mut engine, [G::Removed(id(120)), G::Removed(id(121))]);
        let detached = engine.connections(a).unwrap();
        assert_eq!(detached.coverage, Coverage::Ready);
        assert!(detached.destinations.is_empty());
        assert_eq!(engine.connections(b).unwrap(), untouched);
        assert_eq!(engine.openings(), before);
    }
}

#[test]
fn unresolved_link_resolves_only_to_matching_direct_ports_and_keeps_its_state() {
    let mut engine = Engine::new(EPOCH);
    let a = open(&mut engine, 1);
    let edge = link(100, 1, 10, 3, 30);
    graph(
        &mut engine,
        [G::Link(edge), G::Ready, G::State(edge.id, LinkState::Error)],
    );
    assert_eq!(engine.inventory(), Inventory::Discovering);
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Partial);
    graph(
        &mut engine,
        [
            port(id(30), id(3), Direction::Input, None),
            port(id(10), id(1), Direction::Output, Some("MONO")),
        ],
    );
    assert!(engine.connections(a).unwrap().destinations.is_empty());
    graph(
        &mut engine,
        [
            node(id(3), NodeKind::Intermediate),
            port(id(31), id(3), Direction::Output, None),
            node(id(4), NodeKind::Sink),
            port(id(40), id(4), Direction::Input, None),
            G::Link(link(101, 3, 31, 4, 40)),
        ],
    );
    let view = engine.connections(a).unwrap();
    assert_eq!(view.coverage, Coverage::Ready);
    assert_eq!(targets(&view), [id(3)]);
    let destination = &view.destinations[0];
    assert_eq!(destination.node.kind, NodeKind::Intermediate);
    let direct = &destination.links[0];
    assert_eq!(direct.state, LinkState::Error);
    assert_eq!(direct.output.channel.as_deref(), Some("MONO"));
    assert_eq!(direct.input.channel, None);
    let received = engine.received();
    for duplicate in [
        G::Link(edge),
        node(id(3), NodeKind::Intermediate),
        port(id(30), id(3), Direction::Input, None),
    ] {
        assert_eq!(engine.apply(EPOCH, &Event::Graph(duplicate)), None);
    }
    assert_eq!(engine.received(), received);
    assert_eq!(engine.connections(a).unwrap(), view);
    graph(&mut engine, [G::Partial]);
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Partial);
    assert_eq!(
        engine.connections(a).unwrap().destinations,
        view.destinations
    );
    graph(&mut engine, [G::Ready]);
    assert_eq!(engine.connections(a).unwrap(), view);
}

#[test]
fn malformed_endpoints_do_not_manufacture_a_connection_or_confirm_absence() {
    let mut engine = Engine::new(EPOCH);
    let a = open(&mut engine, 1);
    graph(
        &mut engine,
        [
            node(id(3), NodeKind::Unknown),
            node(id(4), NodeKind::Sink),
            port(id(10), id(1), Direction::Output, None),
            port(id(30), id(3), Direction::Output, None),
            port(id(40), id(4), Direction::Input, None),
            G::Link(link(100, 1, 10, 3, 30)),
            G::Link(link(101, 1, 10, 3, 40)),
            G::Ready,
        ],
    );
    let view = engine.connections(a).unwrap();
    assert_eq!(view.coverage, Coverage::Partial);
    assert!(view.destinations.is_empty());
    graph(&mut engine, [G::Link(link(102, 1, 10, 4, 40))]);
    let partial = engine.connections(a).unwrap();
    assert_eq!(partial.coverage, Coverage::Partial);
    assert_eq!(targets(&partial), [id(4)]);
    graph(&mut engine, [G::Removed(id(100)), G::Removed(id(101))]);
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Ready);
}

#[test]
fn shared_endpoint_removal_is_visible_once_for_each_opening_before_link_removals() {
    for removed in [id(3), id(30)] {
        let mut engine = Engine::new(EPOCH);
        let a = open(&mut engine, 1);
        let b = open(&mut engine, 2);
        graph(
            &mut engine,
            [
                node(id(3), NodeKind::Sink),
                port(id(30), id(3), Direction::Input, None),
                port(id(10), id(1), Direction::Output, None),
                port(id(20), id(2), Direction::Output, None),
                G::Link(link(100, 1, 10, 3, 30)),
                G::Link(link(101, 2, 20, 3, 30)),
                G::Ready,
            ],
        );
        for source in [a, b] {
            assert_eq!(targets(&engine.connections(source).unwrap()), [id(3)]);
        }
        graph(&mut engine, [G::Removed(removed)]);
        let empty = Connections {
            coverage: Coverage::Ready,
            destinations: vec![],
        };
        for source in [a, b] {
            assert_eq!(engine.connections(source).unwrap(), empty);
        }
        let replacement = if removed == id(3) {
            node(next(removed), NodeKind::Sink)
        } else {
            port(next(removed), id(3), Direction::Input, None)
        };
        graph(&mut engine, [replacement]);
        for stale in [G::State(id(100), LinkState::Active), G::Removed(removed)] {
            assert_eq!(engine.apply(EPOCH, &Event::Graph(stale)), None);
        }
        for source in [a, b] {
            assert_eq!(engine.connections(source).unwrap(), empty);
        }
        graph(&mut engine, [G::Removed(id(100)), G::Removed(id(101))]);
        for source in [a, b] {
            assert_eq!(engine.connections(source).unwrap(), empty);
        }
    }
}

#[test]
fn stream_and_link_reuse_never_transfer_observations_to_a_successor() {
    let mut engine = Engine::new(EPOCH);
    let first = open(&mut engine, 1);
    let old = link(100, 1, 10, 3, 30);
    graph(
        &mut engine,
        [
            node(id(3), NodeKind::Sink),
            port(id(30), id(3), Direction::Input, None),
            port(id(10), id(1), Direction::Output, None),
            G::Link(old),
            G::State(old.id, LinkState::Active),
            G::Ready,
        ],
    );
    assert_eq!(targets(&engine.connections(first).unwrap()), [id(3)]);
    engine.apply(EPOCH, &Event::Removed(stream(1))).unwrap();
    let second = engine
        .apply(EPOCH, &Event::Added(stream(1)))
        .unwrap()
        .opening
        .unwrap();
    assert_ne!(first, second);
    assert_eq!(engine.connections(first), None);
    assert_eq!(
        engine.connections(second).unwrap().coverage,
        Coverage::Partial
    );
    let stale_node = node(id(1), NodeKind::Playback);
    assert_eq!(engine.apply(EPOCH, &Event::Graph(stale_node)), None);
    graph(
        &mut engine,
        [
            node(next(id(1)), NodeKind::Playback),
            port(next(id(10)), next(id(1)), Direction::Output, None),
        ],
    );
    assert!(engine.connections(second).unwrap().destinations.is_empty());
    let new_link = Link {
        id: next(old.id),
        output: Endpoint {
            node: next(id(1)),
            port: next(id(10)),
        },
        ..old
    };
    graph(&mut engine, [G::Removed(old.id), G::Link(new_link)]);
    for outdated in [
        G::State(old.id, LinkState::Error),
        G::Link(old),
        G::Removed(old.id),
        G::Removed(id(10)),
        G::Removed(id(1)),
    ] {
        assert_eq!(engine.apply(EPOCH, &Event::Graph(outdated)), None);
    }
    let view = engine.connections(second).unwrap();
    assert_eq!(view.coverage, Coverage::Ready);
    assert_eq!(view.destinations[0].links[0].state, LinkState::Unknown);
    assert_eq!(view.destinations[0].links[0].link, new_link);
    graph(&mut engine, [G::Removed(new_link.output.port)]);
    let after = engine.connections(second).unwrap();
    assert_eq!(after.coverage, Coverage::Ready);
    assert!(after.destinations.is_empty());
}

#[test]
fn graph_loss_is_independent_but_common_loss_revokes_every_opening() {
    for failure in [G::Gap, node(id(1), NodeKind::Unknown)] {
        let mut engine = Engine::new(EPOCH);
        let a = open(&mut engine, 1);
        engine.apply(EPOCH, &Event::Ready).unwrap();
        graph(&mut engine, [G::Ready]);
        let before = engine.openings().to_vec();
        let lost = engine.apply(EPOCH, &Event::Graph(failure)).unwrap();
        assert_eq!(lost.event, Event::Graph(G::Gap));
        assert_eq!(lost.opening, None);
        assert_eq!(engine.inventory(), Inventory::Ready);
        assert_eq!(engine.openings(), before);
        assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Lost);
        assert_eq!(engine.apply(EPOCH, &Event::Graph(G::Ready)), None);
        engine
            .apply(EPOCH, &Event::Props(stream(1), Levels::default()))
            .unwrap();
        assert_eq!(
            engine.openings()[0]
                .measurement
                .as_ref()
                .unwrap()
                .levels
                .gain,
            None
        );
        engine.apply(EPOCH, &Event::Lost).unwrap();
        assert_eq!(engine.connections(a), None);
        let epoch = Epoch(2);
        assert!(engine.reconnect(epoch));
        let new = StreamId { epoch, ..stream(1) };
        let b = engine
            .apply(epoch, &Event::Added(new))
            .unwrap()
            .opening
            .unwrap();
        assert_eq!(
            engine.connections(b).unwrap().coverage,
            Coverage::Discovering
        );
        assert_eq!(engine.apply(EPOCH, &Event::Graph(G::Gap)), None);
        assert_eq!(
            engine.apply(epoch, &Event::Graph(node(id(1), NodeKind::Playback))),
            None
        );
        let incarnation = GraphId { epoch, ..id(1) };
        graph(
            &mut engine,
            [node(incarnation, NodeKind::Playback), G::Ready],
        );
        assert_eq!(engine.connections(b).unwrap().coverage, Coverage::Ready);
        engine.apply(epoch, &Event::Gap).unwrap();
        assert_eq!(engine.connections(b), None);
    }
}

#[test]
fn a_late_source_node_cannot_claim_preexisting_links_for_a_reopened_stream() {
    for port_first in [true, false] {
        let mut engine = Engine::new(EPOCH);
        engine.apply(EPOCH, &Event::Added(stream(1))).unwrap();
        graph(
            &mut engine,
            [
                node(id(3), NodeKind::Sink),
                port(id(30), id(3), Direction::Input, None),
            ],
        );
        let output = port(id(10), id(1), Direction::Output, None);
        let edge = G::Link(link(100, 1, 10, 3, 30));
        let (early, late) = if port_first {
            (output, edge)
        } else {
            (edge, output)
        };
        graph(&mut engine, [early, G::Ready]);
        engine.apply(EPOCH, &Event::Removed(stream(1))).unwrap();
        let new = engine
            .apply(EPOCH, &Event::Added(stream(1)))
            .unwrap()
            .opening
            .unwrap();
        graph(&mut engine, [late]);
        let stale = Event::Graph(node(id(1), NodeKind::Playback));
        assert_eq!(engine.apply(EPOCH, &stale), None);
        let missing = engine.connections(new).unwrap();
        assert!(missing.destinations.is_empty());
        assert_eq!(missing.coverage, Coverage::Partial);
        graph(&mut engine, [node(next(id(1)), NodeKind::Playback)]);
        let known = engine.connections(new).unwrap();
        assert_eq!(known.coverage, Coverage::Ready);
        assert!(known.destinations.is_empty());
    }
}

#[test]
fn contradictory_source_port_never_confirms_an_empty_inventory() {
    let mut engine = Engine::new(EPOCH);
    let a = open(&mut engine, 1);
    graph(
        &mut engine,
        [
            port(id(10), id(1), Direction::Output, None),
            node(id(3), NodeKind::Sink),
            port(id(30), id(3), Direction::Input, None),
            G::Link(link(100, 2, 10, 3, 30)),
            G::Ready,
        ],
    );
    let view = engine.connections(a).unwrap();
    assert_eq!(view.coverage, Coverage::Partial);
    assert!(view.destinations.is_empty());
}

#[test]
fn node_announced_between_openings_stays_stale_when_replayed() {
    let mut engine = Engine::new(EPOCH);
    engine.apply(EPOCH, &Event::Added(stream(1))).unwrap();
    engine.apply(EPOCH, &Event::Removed(stream(1))).unwrap();
    let late = Event::Graph(node(id(1), NodeKind::Playback));
    let before = engine.received();
    assert_eq!(engine.apply(EPOCH, &late), None);
    assert_eq!(engine.received(), before);
    let new = engine
        .apply(EPOCH, &Event::Added(stream(1)))
        .unwrap()
        .opening
        .unwrap();
    assert_eq!(engine.apply(EPOCH, &late), None);
    graph(
        &mut engine,
        [
            port(id(10), id(1), Direction::Output, None),
            node(id(3), NodeKind::Sink),
            port(id(30), id(3), Direction::Input, None),
            G::Link(link(100, 1, 10, 3, 30)),
            G::Ready,
        ],
    );
    let view = engine.connections(new).unwrap();
    assert_eq!(view.coverage, Coverage::Partial);
    assert!(view.destinations.is_empty());
}

#[test]
fn source_coverage_is_bound_to_a_playback_incarnation_and_never_overrides_global_loss() {
    let mut engine = Engine::new(EPOCH);
    let a = open(&mut engine, 1);
    let b = open(&mut engine, 2);
    engine.apply(EPOCH, &Event::Ready).unwrap();
    let original = engine.openings().to_vec();
    graph(&mut engine, [G::SourcePartial(id(1))]);
    assert_eq!(
        engine.connections(b).unwrap().coverage,
        Coverage::Discovering
    );
    graph(&mut engine, [G::Ready]);
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Partial);
    assert_eq!(engine.connections(b).unwrap().coverage, Coverage::Ready);
    graph(&mut engine, [G::Partial, G::SourceReady(id(1))]);
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Partial);
    assert_eq!(engine.connections(b).unwrap().coverage, Coverage::Partial);
    graph(&mut engine, [G::SourcePartial(id(1)), G::Ready]);
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Partial);
    graph(
        &mut engine,
        [G::Removed(id(1)), node(next(id(1)), NodeKind::Playback)],
    );
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Ready);
    let stale = G::SourcePartial(id(1));
    assert!(engine.apply(EPOCH, &Event::Graph(stale)).is_none());
    graph(&mut engine, [G::SourcePartial(next(id(1)))]);
    assert!(
        engine
            .apply(EPOCH, &Event::Graph(G::SourceReady(id(1))))
            .is_none()
    );
    assert_eq!(engine.connections(a).unwrap().coverage, Coverage::Partial);
    graph(&mut engine, [G::Gap]);
    assert!(
        engine
            .apply(EPOCH, &Event::Graph(G::SourceReady(next(id(1)))))
            .is_none()
    );
    assert_eq!(engine.connections(b).unwrap().coverage, Coverage::Lost);
    assert_eq!(engine.openings(), original);
    assert_eq!(engine.inventory(), Inventory::Ready);
}

#[test]
fn late_node_removal_is_reported_once_without_extending_a_closed_opening() {
    let mut engine = Engine::new(EPOCH);
    let first = open(&mut engine, 1);
    let other = open(&mut engine, 2);
    let edge = link(100, 2, 20, 1, 11);
    graph(
        &mut engine,
        [
            port(id(20), id(2), Direction::Output, None),
            port(id(11), id(1), Direction::Input, None),
            G::Link(edge),
            G::Ready,
        ],
    );
    assert_eq!(targets(&engine.connections(other).unwrap()), [id(1)]);
    engine.apply(EPOCH, &Event::Removed(stream(1))).unwrap();
    assert!(engine.connections(first).is_none());
    // An opening can itself be a destination. Its closure invalidates
    // the relation immediately, even before the explicit node removal.
    let after = engine.connections(other).unwrap();
    assert!(after.destinations.is_empty());
    assert_eq!(after.coverage, Coverage::Ready);
    assert!(
        engine
            .apply(EPOCH, &Event::Graph(G::State(edge.id, LinkState::Active)))
            .is_none()
    );
    graph(&mut engine, [G::Removed(id(1))]);
    assert_eq!(engine.connections(other).unwrap(), after);
    assert!(
        engine
            .apply(EPOCH, &Event::Graph(G::Removed(id(1))))
            .is_none()
    );

    // A distinct graph removal before closure remains observable.
    graph(&mut engine, [G::Removed(id(2))]);
    assert_eq!(
        engine.connections(other).unwrap().coverage,
        Coverage::Partial
    );
    engine.apply(EPOCH, &Event::Removed(stream(2))).unwrap();
    assert!(
        engine
            .apply(EPOCH, &Event::Graph(G::Removed(id(2))))
            .is_none()
    );
}
