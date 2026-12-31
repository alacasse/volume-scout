"""No display, services or session files are needed for the transport tests."""

import io
import json
import os
import queue
from pathlib import Path
import subprocess
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock

from frontend.protocol import Channel, Session, exchange
from frontend.tests.frames import update


POLL = {"v": 1, "op": "poll"}
FAVORITE = {"v": 1, "op": "favorite", "app": 4, "value": True}
QUIT = {"v": 1, "op": "quit"}


def response(**changes):
    fields = dict(v=1, lang="fr", demo=True, ok=True, pending=False,
                  error=None, update=None, quit=False)
    return {**fields, **changes}


def encode(reply):
    return json.dumps(reply, ensure_ascii=False).encode("utf-8") + b"\n"


class ProtocolTests(unittest.TestCase):
    def test_bad_startup_stops_before_importing_gtk(self):
        from frontend.preferences import defaults

        frontend = Path(__file__).resolve().parents[1]
        settings = json.dumps(defaults())
        known = {item["id"] for item in defaults()["languages"]}
        missing = next(f"qaa-{i}" for i in range(len(known) + 1) if f"qaa-{i}" not in known)
        unknown = dict(defaults(), lang=missing, languages=[dict(id=missing, name="Missing")])
        with tempfile.TemporaryDirectory() as cwd:
            for args in ([], ["--demo"], ["--preferences", "null"], ["--stdio", settings],
                         ["--preferences", settings, "--demo"],
                         ["--demo", "--demo", "--preferences", settings],
                         ["--preferences", json.dumps(unknown)]):
                with self.subTest(args=args):
                    result = subprocess.run(
                        ["/usr/bin/python3", "-I", "-B", frontend, *args],
                        cwd=cwd, env={"HOME": cwd}, stdin=subprocess.DEVNULL,
                        capture_output=True, timeout=5)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertEqual(result.stdout, b"")
                    self.assertIn(b"Cannot start panel frontend", result.stderr)
                    self.assertNotIn(b"Traceback", result.stderr)

    def test_line_framing_and_strict_utf8(self):
        reply = response(update=update(status_text="Démo\n🎤", saves=0))
        writer = io.BytesIO()
        reader = io.BytesIO(encode(reply) + encode(response()))
        self.assertEqual(exchange(reader, writer, FAVORITE), reply)
        self.assertEqual(exchange(reader, writer, POLL), response())
        self.assertEqual([json.loads(line) for line in writer.getvalue().splitlines()],
                         [FAVORITE, POLL])
        self.assertTrue(writer.getvalue().endswith(b"\n"))
        for line in (b"", b"\xff\n", b"{}\n", encode(reply)[:-1],
                     encode(response(v=2)), encode(response(quit=True)),
                     encode(reply).replace(b'"v": 1', b'"v": 2, "v": 1'),
                     encode(response(pending=1)), encode(response(update=[]))):
            with self.subTest(line=line), self.assertRaises((ValueError, EOFError)):
                exchange(io.BytesIO(line), io.BytesIO(), POLL)

    def test_restart_requires_explicit_request_and_saved_language(self):
        restart = dict(v=1, op="restart", warned=False)
        preferences = dict(v=1, op="preferences", language="fr", appearance="dark")
        for request, reply in ((POLL, response(quit=True)), (preferences, response()),
                               (restart, response(quit=True, ok=False, error="Failure"))):
            with self.assertRaises(ValueError):
                exchange(io.BytesIO(encode(reply)), io.BytesIO(), request)
        for reply in (response(quit=True), response(), response(ok=False, error="Failure")):
            self.assertEqual(exchange(io.BytesIO(encode(reply)), io.BytesIO(), restart), reply)

    def test_one_outstanding_exchange_and_large_frames_on_pipes(self):
        def pipe():
            r, w = os.pipe()
            return os.fdopen(r, "rb", buffering=0), os.fdopen(w, "wb")

        reader, replies = pipe()
        requests, writer = pipe()
        delivered = queue.Queue()
        with reader, replies, requests, writer:
            channel = Channel(reader, writer, lambda *args: delivered.put(args), lang="fr", demo=True)
            channel.send(POLL)
            channel.send(QUIT)
            self.assertEqual(json.loads(requests.readline()), POLL)
            os.set_blocking(requests.fileno(), False)
            self.assertIsNone(requests.read(1))
            os.set_blocking(requests.fileno(), True)
            large = response(update=update(warnings="é" * 131072))
            replies.write(encode(large))
            replies.flush()
            self.assertEqual(delivered.get(timeout=5), (POLL, large))
            self.assertEqual(json.loads(requests.readline()), QUIT)
            ack = response(quit=True)
            replies.write(encode(ack))
            replies.flush()
            self.assertEqual(delivered.get(timeout=5), (QUIT, ack))

    def test_eof_stops_the_channel(self):
        delivered = queue.Queue()
        channel = Channel(io.BytesIO(), io.BytesIO(), lambda *args: delivered.put(args), lang="fr", demo=True)
        channel.send(POLL)
        self.assertEqual(delivered.get(timeout=2), (POLL, None))


class SessionTests(unittest.TestCase):
    def setUp(self):
        self.requests = []
        self.panel = SimpleNamespace(
            lang="fr", preferences=SimpleNamespace(pending=None, next_lang="fr"), demo=True, failed=False, saving=False,
            frame=update(saves=0), studio_pending=False, refresh_pending=False,
            update=lambda frame: setattr(self.panel, "frame", frame),
            action_failed=Mock(), window=Mock(), fail=Mock(), tr=lambda text: text,
        )
        self.session = Session(self.panel, SimpleNamespace(send=self.requests.append))

    def reply(self, **changes):
        self.session.receive(self.requests.pop(0), response(**changes))

    def save_and_close(self):
        self.session.poll()
        self.session.poll()
        self.assertTrue(self.session.send(FAVORITE))
        self.panel.saving = True
        self.assertTrue(self.session.close(self.panel.window))
        self.assertEqual(self.requests, [POLL, FAVORITE])
        # The earlier poll has pending=false, but cannot finish this save.
        self.reply(update=update(saves=0))
        self.assertEqual(self.requests, [FAVORITE])
        self.assertTrue(self.panel.saving)

    def test_close_waits_for_save_and_stays_open_on_failure(self):
        self.save_and_close()
        self.reply(pending=True)
        self.session.poll()
        self.reply(pending=True, update=update(saves=0))
        self.assertTrue(self.panel.saving)
        self.session.poll()
        self.reply(update={"saves": 1, "save_error": "Failed"})
        self.assertFalse(self.panel.saving)
        self.assertEqual(self.requests, [])
        self.panel.window.destroy.assert_not_called()
        self.session.send(FAVORITE)
        self.panel.saving = True
        self.reply(update={"saves": 2, "save_error": None})
        self.assertEqual(self.requests, [])

    def test_immediate_demo_result_then_quit_ack(self):
        self.save_and_close()
        self.reply(update={"saves": 1, "save_error": None})
        self.assertFalse(self.panel.saving)
        self.session.close(self.panel.window)
        self.session.poll()
        self.assertEqual(self.requests, [QUIT])
        self.panel.window.destroy.assert_not_called()
        self.reply(quit=True)
        self.panel.window.destroy.assert_called_once()

    def test_save_completion_can_arrive_on_a_refresh(self):
        self.save_and_close()
        self.reply(pending=True)
        self.session.send({"v": 1, "op": "refresh"})
        self.reply(update={"saves": 1, "save_error": None})
        self.assertEqual(self.requests, [QUIT])

    def test_rejected_favorite_does_not_close(self):
        self.save_and_close()
        self.reply(ok=False, error="Rejected")
        self.assertFalse(self.panel.saving)
        self.panel.action_failed.assert_called_once_with("Rejected")
        self.assertEqual(self.requests, [])

    def test_invalid_session_is_never_applied(self):
        for reply in (None, response(lang="en"), response(demo=False)):
            self.session.poll()
            self.panel.fail.reset_mock()
            self.session.receive(self.requests.pop(), reply)
            self.panel.fail.assert_called_once_with("Lost or incompatible panel session")
            self.panel.window.destroy.assert_not_called()

    def test_lost_save_never_confirms_or_waits_for_quit(self):
        self.save_and_close()
        self.reply(update=update(saves=0))
        self.panel.fail.assert_called_once_with("Lost or incompatible panel session")
        self.panel.failed = True
        self.assertFalse(self.session.close(self.panel.window))
        self.session.poll()
        self.assertFalse(self.session.send(FAVORITE))
        self.assertEqual(self.requests, [])

    def test_refresh_waits_for_frame_after_acceptance(self):
        refresh = {"v": 1, "op": "refresh"}
        self.session.poll()
        self.assertTrue(self.session.send(refresh))
        self.reply(update=update())
        self.assertFalse(self.session.send(refresh))
        self.reply()
        self.assertFalse(self.session.send(refresh))
        self.session.poll()
        self.reply(update=update(scanning=True))
        self.assertFalse(self.session.send(refresh))
        self.session.poll()
        self.reply(update=update())
        self.assertTrue(self.session.send(refresh))
        self.reply(update=update())
        self.assertTrue(self.session.send(refresh))
        self.reply(ok=False, error="Rejected")
        self.panel.action_failed.assert_called_once_with("Rejected")
        self.assertTrue(self.session.send(refresh))

    def test_studio_requires_an_available_demo_and_no_earlier_click(self):
        studio = {"v": 1, "op": "demo", "action": "studio"}
        self.assertFalse(self.session.send(studio))
        self.panel.frame = update(can_add_studio=True)
        self.panel.demo = False
        self.assertFalse(self.session.send(studio))
        self.panel.demo = True
        self.session.poll()
        self.assertTrue(self.session.send(studio))
        self.reply(update=update(can_add_studio=True))
        self.assertFalse(self.session.send(studio))
        self.reply(update=update())
        self.assertFalse(self.session.send(studio))
        self.assertEqual(self.requests, [])
