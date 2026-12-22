"""One connection per listener. Forward native protocol bytes and file descriptors."""

import os
from pathlib import Path
import socket
from threading import Thread

from run import RELAY, REMOTE, SERVER


def pump(source, target):
    # Linux allows up to 253 descriptors per SCM_RIGHTS message. A partial
    # sendmsg transfers the ancillary data with the first byte, exactly once.
    while True:
        data, fds, flags, _ = socket.recv_fds(source, 65536, 253)
        try:
            if flags & (socket.MSG_CTRUNC | socket.MSG_TRUNC):
                raise RuntimeError("truncated relay message")
            if not data:
                return
            sent = socket.send_fds(target, [data], fds) if fds else target.send(data)
            if not sent:
                raise RuntimeError("relay write failed")
            target.sendall(data[sent:])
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


class Relay:
    def __init__(self):
        self.path = Path(RELAY, REMOTE)
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(str(self.path))
        self.listener.listen(1)
        self.listener.settimeout(5)
        self.ends = []
        self.threads = []
        self.errors = []
        self.traffic = [False, False]
        self.closing = False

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
            for _ in pump(source, target):
                self.traffic[direction] = True
            target.shutdown(socket.SHUT_WR)
        except Exception as exc:
            if not self.closing or not isinstance(exc, OSError):
                self.errors.append(exc)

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
