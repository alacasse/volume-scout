"""One ordered exchange at a time on the window's private pipes."""

import json
import queue
import threading


def exchange(reader, writer, request):
    writer.write(json.dumps(request, allow_nan=False).encode("utf-8") + b"\n")
    writer.flush()
    line = reader.readline()
    if not line.endswith(b"\n"):
        raise EOFError("Missing or truncated panel reply")
    reply = json.loads(line.decode("utf-8"))
    if not (
        isinstance(reply, dict) and type(reply.get("v")) is int and reply["v"] == 1
        and isinstance(reply.get("lang"), str) and reply["lang"]
        and all(isinstance(reply.get(key), bool) for key in ("demo", "ok", "pending", "quit"))
        and "error" in reply and "update" in reply
        and (reply["error"] is None if reply["ok"] else isinstance(reply["error"], str))
        and (reply["update"] is None or isinstance(reply["update"], dict))
        and (request["op"] != "preferences" or not reply["ok"]
             or (isinstance(reply.get("next_lang"), str) and reply["next_lang"]))
        and (not reply["quit"] or (reply["ok"] and request["op"] in ("quit", "restart")))
        and (request["op"] != "quit" or reply["quit"] == reply["ok"])
    ):
        raise ValueError("Invalid panel reply")
    return reply


class Channel:
    """Read and decode whole frames away from GTK, including large histories."""

    def __init__(self, reader, writer, deliver):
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
            except (OSError, EOFError, ValueError, KeyError, RecursionError):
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
        self.close_after_save = False
        self.quitting = False
        self.last_language = panel.lang
        self.save_failed = False

    def poll(self):
        if not self.outstanding and not self.quitting and not self.panel.failed:
            self.send({"v": 1, "op": "poll"})
        return True

    def send(self, request):
        if self.quitting:
            return False
        if request["op"] == "favorite":
            self.awaiting_favorite = True
        self.outstanding += 1
        self.channel.send(request)
        return True

    def restart(self, warned):
        panel = self.panel
        if panel.demo or panel.saving or panel.preferences.pending or self.quitting:
            return
        self.send({"v": 1, "op": "restart", "warned": warned})
        self.quitting = True
        panel.dialogs.set_restarting(True)

    def close(self, window):
        if self.panel.saving or self.panel.preferences.pending:
            self.close_after_save = True
        elif not self.quitting:
            self.send({"v": 1, "op": "quit"})
            self.quitting = True
        return True

    def receive(self, request, reply):
        self.outstanding -= 1
        panel = self.panel
        if reply is None or reply["demo"] != panel.demo or reply["lang"] != panel.lang:
            raise ValueError("Lost or incompatible panel session")
        if reply["quit"]:
            panel.window.destroy()
            return
        op = request["op"]
        if op == "preferences":
            if reply["update"] is not None:
                raise ValueError("Unexpected update in preferences reply")
            panel.preferences.finish(reply["error"], reply.get("next_lang"))
            self._after_save(reply["ok"])
            return
        if op == "restart":
            self.quitting = False
            panel.dialogs.set_restarting(False)
            if reply["update"] is not None:
                panel.update(reply["update"])
            if reply["ok"]:
                # A first event arrived before the backend saw our choice.
                panel.dialogs.offer_restart(self.restart)
            else:
                panel.preferences.error = reply["error"]
                panel.preferences.changed()
            return
        if op == "favorite":
            self.awaiting_favorite = False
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
            panel.notices.show(reply["error"])
            return

        # A poll may already have been in flight at click time. Its
        # pending=false says nothing about the queued favorite. After the
        # favorite reply, completion can arrive on any subsequent request.
        frame = reply["update"]
        complete = panel.saving and not self.awaiting_favorite and not reply["pending"]
        if complete:
            if frame is None or frame["saves"] == panel.frame["saves"]:
                raise ValueError("Missing favorite result")
            panel.saving = False
        if frame is not None:
            panel.update(frame)
        if complete:
            self._after_save(frame["save_error"] is None)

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
            self.close(panel.window)
        elif not failed and not panel.demo and self.last_language not in (previous, panel.lang):
            panel.dialogs.offer_restart(self.restart)
