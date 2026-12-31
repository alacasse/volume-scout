"""One ordered exchange at a time on the window's private pipes."""

import json
import queue
import threading

from .wire import decode, validate_reply


def exchange(reader, writer, request):
    writer.write(json.dumps(request, allow_nan=False).encode("utf-8") + b"\n")
    writer.flush()
    line = reader.readline()
    if not line.endswith(b"\n"):
        raise EOFError("Missing or truncated panel reply")
    reply = decode(line.decode("utf-8"))
    validate_reply(reply, request)
    return reply


class Channel:
    """Read and decode whole frames away from GTK, including large histories."""

    def __init__(self, reader, writer, deliver, *, lang, demo):
        self._lang = lang
        self._demo = demo
        self._requests = queue.Queue()
        self._reader = reader
        self._writer = writer
        self._deliver = deliver
        threading.Thread(target=self._run, daemon=True).start()

    def send(self, request):
        self._requests.put(request)

    def _run(self):
        while True:
            request = self._requests.get()
            try:
                reply = exchange(self._reader, self._writer, request)
                if reply["lang"] != self._lang or reply["demo"] != self._demo:
                    raise ValueError("Incompatible panel session")
            except (OSError, EOFError, ValueError, KeyError, OverflowError, RecursionError):
                self._deliver(request, None)
                return
            self._deliver(request, reply)
            if reply["quit"]:
                return


class Session:
    """GTK-thread flow control. Polls never queue behind other requests."""

    def __init__(self, panel, channel):
        self.panel = panel
        self.channel = channel
        self.outstanding = 0
        self.awaiting_favorite = False
        self.awaiting_refresh = False
        self.close_after_save = False
        self.quitting = False
        self.last_language = panel.lang
        self.save_failed = False

    def poll(self):
        if not self.outstanding and not self.quitting and not self.panel.failed:
            self.send({"v": 1, "op": "poll"})
        return True

    def send(self, request):
        if self.quitting or self.panel.failed:
            return False
        if request["op"] == "demo":
            if not self.panel.demo:
                return False
            if request["action"] == "studio":
                if (self.panel.studio_pending or not self.panel.frame
                        or not self.panel.frame["can_add_studio"]):
                    return False
                self.panel.studio_pending = True
        if request["op"] == "refresh":
            if (self.panel.refresh_pending or not self.panel.frame
                    or self.panel.frame["scanning"]):
                return False
            self.panel.refresh_pending = self.awaiting_refresh = True
        if request["op"] == "favorite":
            self.awaiting_favorite = True
        self.outstanding += 1
        self.channel.send(request)
        return True

    def restart(self, warned):
        panel = self.panel
        if (panel.demo or panel.saving or panel.preferences.pending or self.quitting
                or panel.failed or panel.preferences.next_lang == panel.lang):
            return
        self.send({"v": 1, "op": "restart", "warned": warned})
        self.quitting = True
        panel.dialogs.set_restarting(True)

    def close(self, window):
        if self.panel.failed:
            # No peer remains to acknowledge a quit request.
            return False
        if self.panel.saving or self.panel.preferences.pending:
            self.close_after_save = True
        elif not self.quitting:
            self.send({"v": 1, "op": "quit"})
            self.quitting = True
        return True

    def receive(self, request, reply):
        self.outstanding -= 1
        panel = self.panel
        if panel.failed:
            return
        if reply is None or reply["demo"] != panel.demo or reply["lang"] != panel.lang:
            return self._lost()
        if reply["quit"]:
            panel.window.destroy()
            return
        op = request["op"]
        if op == "preferences":
            if (reply["update"] is not None or
                    (reply["ok"] and reply.get("next_lang") not in panel.preferences.languages)):
                return self._lost()
            panel.preferences.finish(reply["error"], reply.get("next_lang"))
            self._after_save(reply["ok"])
            return
        if op == "restart":
            self.quitting = False
            panel.dialogs.set_restarting(False)
            self._update(reply["update"])
            if reply["ok"]:
                # A first event arrived before the backend saw our choice.
                panel.dialogs.offer_restart(self.restart)
            else:
                panel.preferences.error = reply["error"]
                panel.preferences.changed()
            return
        if op == "favorite":
            self.awaiting_favorite = False
        if op == "refresh":
            self.awaiting_refresh = False
            panel.refresh_pending = reply["ok"]
        if op == "demo" and request["action"] == "studio":
            panel.studio_pending = False
        if not reply["ok"]:
            if op == "quit":
                self.quitting = False
            if op == "poll":
                panel.fail(reply["error"])
                return
            if op == "favorite":
                panel.saving = False
                self._after_save(False)
                panel.update(panel.frame)
            panel.action_failed(reply["error"])
            return

        # A poll may already have been in flight at click time. Its
        # pending=false says nothing about the queued favorite. After the
        # favorite reply, completion can arrive on any subsequent request.
        frame = reply["update"]
        complete = panel.saving and not self.awaiting_favorite and not reply["pending"]
        if complete:
            if frame is None or panel.frame is None or frame["saves"] == panel.frame["saves"]:
                return self._lost()
            panel.saving = False
        self._update(frame)
        if complete:
            self._after_save(frame["save_error"] is None)

    def _update(self, frame):
        if frame is not None:
            # Only a real frame at or after acceptance can end the pending
            # state. A failed restart may carry the first such frame.
            if not self.awaiting_refresh:
                self.panel.refresh_pending = False
            self.panel.update(frame)

    def _lost(self):
        self.panel.fail(self.panel.tr("Lost or incompatible panel session"))

    def _after_save(self, success):
        panel = self.panel
        if not success:
            self.close_after_save = False
            self.save_failed = True
        if panel.saving or panel.preferences.pending:
            return

        # Settle the whole burst, including any concurrent favorite. An
        # error must stay visible regardless of which reply arrived first.
        failed, self.save_failed = self.save_failed, False
        previous, self.last_language = self.last_language, panel.preferences.next_lang
        if self.close_after_save:
            self.close_after_save = False
            self.close(panel.window)
        elif not failed and not panel.demo and self.last_language not in (previous, panel.lang):
            panel.dialogs.offer_restart(self.restart)
