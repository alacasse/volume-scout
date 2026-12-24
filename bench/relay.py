"""One connection per listener. Forward native protocol bytes and file descriptors."""

import errno
import os
from pathlib import Path
from select import select
import socket
from struct import pack, unpack, unpack_from
from threading import Condition, Thread
from time import monotonic

from run import RELAY, REMOTE, SERVER


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def send(target, data, fds):
    # A partial write transfers ancillary data with the first byte, exactly once.
    sent = socket.send_fds(target, [data], fds) if fds else target.send(data)
    require(sent, "relay write failed")
    target.sendall(data[sent:])
    return sent


def pump(source, target):
    # Linux allows up to 253 descriptors per SCM_RIGHTS message.
    while True:
        data, fds, flags, _ = socket.recv_fds(source, 65536, 253)
        try:
            if flags & (socket.MSG_CTRUNC | socket.MSG_TRUNC):
                raise RuntimeError("truncated relay message")
            if not data:
                return
            sent = send(target, data, fds)
        finally:
            for fd in fds:
                os.close(fd)
        yield sent


def check_rights():
    sender, source = socket.socketpair()
    target, receiver = socket.socketpair()
    with sender, source, target, receiver:
        receiver.settimeout(2)
        with open("/dev/null", "rb") as marker:
            socket.send_fds(sender, [b"test"], [marker.fileno()])
            next(pump(source, target))
            data, fds, flags, _ = socket.recv_fds(receiver, 4, 1)
            try:
                if (data != b"test" or flags or len(fds) != 1
                        or not os.path.samestat(os.fstat(fds[0]), os.fstat(marker.fileno()))):
                    raise RuntimeError("SCM_RIGHTS relay failed")
            finally:
                for fd in fds:
                    os.close(fd)


# PipeWire 1.6.12, src/modules/module-protocol-native/{connection,protocol-native}.c.
# Only decode the messages needed by the two-playback experiment.
NONE, ID, INT, LONG, STRING, ARRAY, STRUCT = 1, 3, 4, 5, 8, 13, 14
ASYNC = 1 << 30
PROPS = pack("=III", 4, ID, 2)  # one SPA_PARAM_Props in an array of IDs


def pods(data):
    offset = 0
    while offset < len(data):
        require(offset + 8 <= len(data), "short SPA header")
        size, kind = unpack_from("=II", data, offset)
        start = offset + 8
        offset = start + ((size + 7) & ~7)
        require(offset <= len(data), "short SPA value")
        yield kind, data[start:start + size]


def fields(data, *types):
    # A second Struct (registry generation footer) is outside the method body.
    parts = list(pods(data))
    require(len(parts) in (1, 2) and all(t == STRUCT for t, _ in parts),
            "expected native Struct and optional footer")
    values = list(pods(parts[0][1]))
    require(tuple(t for t, _ in values) == types, f"expected SPA field types {types}")
    result = []
    for kind, value in values:
        if kind in (INT, ID):
            require(len(value) == 4, "invalid SPA integer")
            value, = unpack("=i", value)
        elif kind == STRING:
            require(value.endswith(b"\0") and b"\0" not in value[:-1], "invalid SPA string")
            value = value[:-1].decode()
        result.append(value)
    return tuple(result)


class Gate:
    def __init__(self):
        self.changed = Condition()
        self.failure = None
        self.registry = self.global_id = self.proxy = None
        self.nodes = {}
        self.armed = self.info = self.held = self.removed = False
        self.released = self.flushing = self.done = False
        self.subscription = self.sync = None
        self.error = None

    def wait(self, name):
        with self.changed:
            if not self.changed.wait_for(lambda: self.failure or getattr(self, name), 5):
                raise TimeoutError(f"relay did not reach {name}")
            if self.failure:
                raise RuntimeError(f"relay failed waiting for {name}") from self.failure

    def request(self, obj, op, seq, data):
        if (obj, op) == (0, 5):  # Core.get_registry
            require(self.registry is None, "second registry")
            _, self.registry = fields(data, INT, INT)
            require(self.registry > 1, "invalid registry proxy")
        elif (obj, op) == (self.registry, 1):  # Registry.bind
            global_id, interface, _, proxy = fields(data, INT, STRING, INT, INT)
            require(interface == "PipeWire:Interface:Node" and proxy > 1
                    and proxy != self.registry and proxy not in self.nodes.values()
                    and global_id not in self.nodes, "unexpected node binding")
            self.nodes[global_id] = proxy
            if self.armed:
                require(self.proxy is None, "multiple binds after arm")
                self.global_id, self.proxy = global_id, proxy
        elif self.armed and obj == self.proxy:
            require(self.info and op == 1 and self.subscription is None
                    and fields(data, ARRAY) == (PROPS,), "expected first B Props subscription")
            self.subscription = seq
            return True
        elif self.armed and (obj, op) == (0, 2):  # Core.sync
            # After Ready only removal of a tracked opening issues a sync.
            require(self.removed and self.sync is None and seq != self.subscription
                    and fields(data, INT, INT) == (0, ASYNC | seq), "unexpected removal sync")
            self.sync = ASYNC | seq
        return False

    def event(self, obj, op, data):
        if not self.armed:
            return
        if (obj, op) == (self.proxy, 0):  # Node.info
            info = fields(data, INT, INT, INT, LONG, INT, INT, ID, NONE,
                          STRUCT, STRUCT)
            require(info[0] == self.global_id, "wrong B node info")
            self.info = True
        elif (obj, op) == (self.proxy, 1):
            require(self.flushing and not self.removed, "unexpected B parameter reply")
        elif (obj, op) == (self.registry, 1):  # Registry.global_remove
            global_id, = fields(data, INT)
            if global_id in self.nodes:
                require(global_id == self.global_id and self.held and not self.removed,
                        "unexpected tracked removal")
                self.removed = True
        elif (obj, op) == (0, 3):  # Core.error
            require(self.flushing and self.removed and self.error is None and not self.done,
                    "unexpected Core.error")
            self.error = fields(data, INT, INT, INT, STRING)
        elif (obj, op) == (0, 1):  # Core.done
            require(self.flushing and self.sync is not None and not self.done
                    and fields(data, INT, INT) == (0, self.sync), "unexpected Core.done")
            self.done = True

    def result(self):
        if self.error is None:
            return "none"
        expected = (0, self.subscription, -errno.ENOENT, f"unknown resource {self.proxy} op:1")
        return "exact" if self.error == expected else "other"


class ClientEOF(RuntimeError):
    """The client closed its stream, possibly before emitting gap or lost."""


def transfer(client_side, operation, *args):
    # Either pump can observe a client disconnect first. Only a read
    # from or a write to the client can establish that the client closed.
    try:
        return operation(*args)
    except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError) as exc:
        if client_side:
            raise ClientEOF(f"client disconnected: {exc}") from exc
        raise


def framed(source, target, gate, direction):
    # recvmsg boundaries have no significance. PipeWire batches descriptors
    # ahead of the frames that consume them, in header n_fds order.
    data = bytearray()
    fds = []
    held_bytes = held_fds = 0
    try:
        while True:
            if held_bytes:
                with gate.changed:
                    gate.flushing = gate.released
                if gate.flushing:
                    forward(target, data, fds, held_bytes, held_fds)
                    held_bytes = held_fds = 0
                    yield
                    continue
                require(monotonic() < deadline, "release timed out")
            if len(data) >= held_bytes + 16:
                obj, word, seq, count = unpack_from("=IIII", data, held_bytes)
                end = held_bytes + 16 + (word & 0xffffff)
                require(count <= 1024 and seq < ASYNC, "invalid native header")
                if len(data) >= end:
                    require(len(fds) >= held_fds + count, "missing relay descriptors")
                    body = bytes(data[held_bytes + 16:end])
                    with gate.changed:
                        if direction:
                            gate.event(obj, word >> 24, body)
                        elif gate.request(obj, word >> 24, seq, body):
                            gate.held = True
                            deadline = monotonic() + 5
                        gate.changed.notify_all()
                    if not direction and gate.held and not gate.flushing:
                        held_bytes = end
                        held_fds += count
                    else:
                        transfer(direction == 1, forward, target, data, fds, end, count)
                        yield
                    continue
            # Keep reading the sync while held, and wake on release even
            # if the client has no more requests.
            if held_bytes and not select([source], [], [], .01)[0]:
                continue
            chunk, received, flags, _ = transfer(direction == 0, socket.recv_fds, source, 65536, 253)
            fds.extend(received)
            require(not flags & (socket.MSG_CTRUNC | socket.MSG_TRUNC), "truncated relay message")
            if not chunk:
                if not direction and held_bytes and len(data) == held_bytes and len(fds) == held_fds:
                    raise ClientEOF("client disconnected with unreleased queue")
                require(not data and not fds, "incomplete native frame or unreleased queue")
                return
            data.extend(chunk)
            require(len(data) <= 17 << 20 and len(fds) <= 1024, "relay queue limit exceeded")
    finally:
        for fd in fds:
            os.close(fd)


def forward(target, data, fds, size, count):
    # PipeWire's receiver accepts 28 descriptors per ancillary message.
    while count > 28:
        require(size > 4, "oversized descriptor batch")
        send(target, data[:4], fds[:28])
        del data[:4]
        size -= 4
        for fd in fds[:28]:
            os.close(fd)
        del fds[:28]
        count -= 28
    send(target, data[:size], fds[:count])
    del data[:size]
    for fd in fds[:count]:
        os.close(fd)
    del fds[:count]


class Relay:
    def __init__(self, race=False):
        self.gate = Gate() if race else None
        self.path = Path(RELAY, REMOTE)
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(str(self.path))
        self.listener.listen(1)
        self.listener.settimeout(5)
        self.ends = []
        self.threads = []
        self.errors = []
        self.abort = None
        self.traffic = [False, False]
        self.closing = False

    def arm(self):
        gate = self.gate
        with gate.changed:
            require(not gate.armed and len(gate.nodes) == 1, "expected A alone before arming")
            gate.armed = True

    def wait_held(self, global_id):
        gate = self.gate
        gate.wait("held")
        require(type(global_id) is int and global_id == gate.global_id,
                f"held global {gate.global_id}, expected {global_id}")
        print(f"Held Props global={gate.global_id} proxy={gate.proxy} seq={gate.subscription}")

    def wait_removed(self):
        self.gate.wait("removed")
        print(f"Registry.global_remove global={self.gate.global_id}")

    def release(self):
        gate = self.gate
        with gate.changed:
            require(gate.held and not gate.released, "no held subscription to release")
            gate.released = True

    def wait_done(self):
        gate = self.gate
        gate.wait("done")
        result = gate.result()
        print(f"Core.done sync={gate.sync} proxy={gate.proxy} seq={gate.subscription} "
              f"Core.error={gate.error!r} result={result}")
        return result

    def accept(self):
        client, _ = self.listener.accept()
        self.listener.close()
        self.path.unlink()
        server = socket.socket(socket.AF_UNIX)
        self.ends = [client, server]
        server.connect(f"{SERVER}/{REMOTE}")
        for direction in range(2):
            thread = Thread(target=self._forward, args=(direction,), daemon=True)
            thread.start()
            self.threads.append(thread)

    def _forward(self, direction):
        source, target = self.ends[direction], self.ends[1 - direction]
        try:
            stream = (framed(source, target, self.gate, direction) if self.gate
                      else pump(source, target))
            for _ in stream:
                self.traffic[direction] = True
            if self.gate and not self.closing and not self.gate.done:
                if not direction:
                    raise ClientEOF("client disconnected before removal sync")
                raise RuntimeError("server disconnected before removal sync")
            target.shutdown(socket.SHUT_WR)
        except Exception as exc:
            if not self.closing or not isinstance(exc, OSError):
                self.errors.append(exc)
                if self.gate:
                    with self.gate.changed:
                        # Shutting down both sockets can wake the other pump
                        # with a second error. Preserve the initiating cause.
                        if self.gate.failure is None:
                            self.gate.failure = exc
                            if not isinstance(exc, ClientEOF):
                                self.abort = exc
                        self.gate.changed.notify_all()
                    for sock in self.ends:
                        sock.shutdown(socket.SHUT_RDWR)

    def verify(self):
        if self.errors or not all(self.traffic):
            raise RuntimeError(f"relay failed: traffic={self.traffic}, errors={self.errors}")

    def close(self):
        self.closing = True
        self.listener.close()
        self.path.unlink(missing_ok=True)
        for sock in self.ends:
            sock.shutdown(socket.SHUT_RDWR)
        for thread in self.threads:
            thread.join(2)
            if thread.is_alive():
                raise RuntimeError("relay did not stop")
        for sock in self.ends:
            sock.close()
        self.verify()


def check_gate():
    """Exercise both byte streams without a PipeWire server."""
    def pod(kind, value):
        return pack("=II", len(value), kind) + value + bytes(-len(value) % 8)

    def integer(value):
        return pod(INT, pack("=i", value))

    def frame(obj, op, seq, body, count=0):
        return pack("=IIII", obj, (op << 24) | len(body), seq, count) + body

    def reject(method, *args):
        try:
            method(*args)
        except RuntimeError:
            return
        raise RuntimeError(f"gate accepted invalid {method.__name__}")

    gate = Gate()
    gate.request(0, 5, 3, pod(STRUCT, integer(3) + integer(2)))
    gate.armed = True
    bind = integer(43) + pod(STRING, b"PipeWire:Interface:Node\0") + integer(3) + integer(4)
    gate.request(2, 1, 7, pod(STRUCT, bind))
    props = pod(STRUCT, pod(ARRAY, pack("=III", 4, 3, 2))) + pod(STRUCT, b"")
    reject(gate.request, 4, 1, 8, props)
    info = (integer(0) * 2 + pod(LONG, bytes(8)) + integer(0) * 2
            + pod(ID, bytes(4)) + pod(NONE, b"") + pod(STRUCT, integer(0)) * 2)
    reject(gate.event, 4, 0, pod(STRUCT, integer(44) + info))
    gate.event(4, 0, pod(STRUCT, integer(43) + info))
    reject(gate.request, 4, 1, 8, pod(STRUCT, pod(ARRAY, pack("=III", 4, 3, 1))))
    reject(gate.request, 4, 1, 8, props[:-1])
    require(not gate.request(3, 1, 8, props), "held another proxy")

    prefix = frame(0, 3, 8, pod(STRUCT, integer(0) * 2))
    held = frame(4, 1, 9, props)
    tail = frame(1, 2, 10, pod(STRUCT, b""), 1)
    removed = frame(2, 1, 100, pod(STRUCT, integer(43)))
    sync = pod(STRUCT, integer(0) + integer(ASYNC | 11))
    barrier = frame(0, 2, 11, sync)
    client, source = socket.socketpair()
    target, server = socket.socketpair()
    with client, source, target, server, open("/dev/null", "rb") as marker:
        for sock in (client, source, target, server):
            sock.settimeout(2)
        outgoing = framed(source, target, gate, 0)
        incoming = framed(target, source, gate, 1)
        send(client, prefix + held[:7], [marker.fileno()])
        next(outgoing)
        data, fds, _, _ = socket.recv_fds(server, 4096, 1)
        try:
            require(data == prefix and not fds, "leaked held bytes or rights")
        finally:
            for fd in fds:
                os.close(fd)
        client.sendall(held[7:] + tail)
        thread = Thread(target=next, args=(outgoing,), daemon=True)
        thread.start()
        try:
            gate.wait("held")
            require(gate.subscription == 9, "wrong held sequence")
            reject(gate.request, 4, 1, 10, props)
            reject(gate.request, 0, 2, 11, sync)
            gate.event(0, 4, pod(STRUCT, integer(4)))
            gate.event(2, 1, pod(STRUCT, integer(44)))
            require(not gate.removed, "false removal")
            server.sendall(removed)
            next(incoming)
            require(gate.removed and client.recv(4096) == removed, "blocked reverse traffic")
            client.sendall(barrier)
            gate.wait("sync")
            reject(gate.event, 0, 1, sync)
            require(not select([server], [], [], 0)[0], "released early")
        finally:
            with gate.changed:
                gate.released = True
            thread.join(2)
            require(not thread.is_alive(), "held pump did not resume")
        data, fds, flags, _ = socket.recv_fds(server, 4096, 2)
        try:
            require(data == held + tail + barrier and not flags and len(fds) == 1
                    and os.path.samestat(os.fstat(fds[0]), os.fstat(marker.fileno())),
                    "queue bytes or rights changed")
        finally:
            for fd in fds:
                os.close(fd)
        message = b"unknown resource 4 op:1\0"
        for seq, diagnostic, result in [(8, message, "other"), (9, message + b"x", "invalid"),
                                        (9, message[:-1] + b" \0", "other"), (9, message, "exact")]:
            gate.error = None
            body = integer(0) + integer(seq) + integer(-2) + pod(STRING, diagnostic)
            if result == "invalid":
                reject(gate.event, 0, 3, pod(STRUCT, body))
            else:
                gate.event(0, 3, pod(STRUCT, body))
                require(gate.result() == result, "incorrect diagnostic classification")
        reject(gate.event, 0, 3, pod(STRUCT, body))
        reject(gate.event, 0, 1, pod(STRUCT, integer(0) + integer(11)))
        gate.event(0, 1, sync)
        require(gate.done and gate.result() == "exact", "missing removal proof")
        outgoing.close()
        incoming.close()

    # Exercise both pumps. The second EOF is a consequence of the first
    # shutdown, not evidence of a second, independent failure.
    for cause in ("rejected", "client EOF", "client write"):
        relay = Relay(race=True)
        client, upstream = socket.socketpair()
        downstream, server = socket.socketpair()
        with relay.listener, client, upstream, downstream, server:
            relay.path.unlink()
            relay.ends = [upstream, downstream]
            relay.gate.armed = True
            upstream.settimeout(2)
            downstream.settimeout(2)
            if cause == "rejected":
                server.sendall(frame(0, 3, 9, pod(STRUCT, body)))
            elif cause == "client EOF":
                client.shutdown(socket.SHUT_WR)
            else:
                client.close()
                server.sendall(frame(0, 4, 9, pod(STRUCT, integer(4))))
            first = 0 if cause == "client EOF" else 1
            relay._forward(first)
            relay._forward(1 - first)
            if cause == "rejected":
                require(relay.abort is relay.gate.failure and str(relay.abort) == "unexpected Core.error",
                        "missing relay abort")
            else:
                require(relay.abort is None and isinstance(relay.gate.failure, ClientEOF),
                        f"{cause} misclassified as relay abort")
