"""Literal v1 messages, independent of GTK, the backend and the filesystem."""

import unittest

from frontend.tests.frames import update
from frontend.wire import validate_reply, validate_startup


POLL = {"v": 1, "op": "poll"}


def reply(**changes):
    return dict(v=1, lang="fr", demo=True, ok=True, pending=False,
                error=None, update=None, quit=False) | changes


class WireTests(unittest.TestCase):
    def test_saved_language_can_outlive_a_catalog(self):
        languages = [dict(id="en", name="English"), dict(id="pt-BR", name="Português")]
        settings = dict(lang="en", language="fr", languages=languages, appearance="dark",
                        editable=True, error="Unavailable", version="1", license="MIT")
        validate_startup(settings, False)
        validate_startup(settings | dict(language="system", error=None), True)
        for field in settings:
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate_startup({k: v for k, v in settings.items() if k != field}, False)
        for change in (dict(lang="fr"), dict(language="pt-BR"), dict(editable=1),
                       dict(appearance="sepia"), dict(languages=languages * 2),
                       dict(languages=languages + [dict(id="../fr", name="French")]),
                       dict(languages=languages + [dict(id="fr", name=" ")])):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_startup(settings | change, False)

    def test_idle_and_save_acknowledgements_require_explicit_null(self):
        validate_reply(reply(), POLL)
        for field in reply():
            message = reply()
            del message[field]
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate_reply(message, POLL)
        for frame in (update(), update(save_error="Write failed")):
            validate_reply(reply(update=frame), POLL)
        incomplete = update()
        del incomplete["save_error"]
        for message in (list(reply().values()), reply(v=True), reply(v=2), reply(pending=1),
                        reply(error="Failure"), reply(ok=False), reply(update=[]),
                        reply(update=incomplete), reply(update=update(saves=False)),
                        reply(update=update(status="disconnected")),
                        reply(update=update(status_detail="\udc00"))):
            with self.subTest(message=message), self.assertRaises(ValueError):
                validate_reply(message, POLL)

    def test_only_successful_preferences_report_the_next_language(self):
        preferences = dict(v=1, op="preferences", language="en", appearance="light")
        validate_reply(reply(next_lang="en", pending=True), preferences)
        validate_reply(reply(ok=False, error="Failure"), preferences)
        for message in (reply(), reply(next_lang=""), reply(next_lang="en", update=update()),
                        reply(next_lang="en", ok=False, error="Failure")):
            with self.assertRaises(ValueError):
                validate_reply(message, preferences)
        with self.assertRaises(ValueError):
            validate_reply(reply(next_lang="en"), POLL)

    def test_optional_readings_preserve_zero_false_and_unknown(self):
        opening = dict(id=2**64 - 1, gain=0, mute=False, channels=[1.0, 0.0],
                       connections=dict(coverage="ready", destinations=[]))
        frame = update()
        frame["snapshot"]["unattributed"] = [opening]
        validate_reply(reply(update=frame), POLL)
        self.assertEqual(opening["id"], 2**64 - 1)
        self.assertEqual(opening["gain"], 0)
        self.assertIs(opening["mute"], False)
        self.assertIsNone(opening["ceiling"])
        for change in (dict(id=True), dict(id=-1), dict(id=2**64), dict(id=4.0),
                       dict(gain=float("inf")), dict(gain=10**400), dict(gain=False),
                       dict(channels=[0, float("nan")]), dict(mute=0),
                       dict(connections=dict(coverage="missing", destinations=[]))):
            frame["snapshot"]["unattributed"] = [opening | change]
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_reply(reply(update=frame), POLL)

    def test_fixed_width_measurements_and_nested_fact_variants(self):
        frame = update()
        group = frame["snapshot"]["unattributed_group"]
        facts = dict(muted=True, count=2, nodes=["a"], inputs=[["a", "b"]],
                     links=[["a", "b", None, "R", 255]], levels=[0, 0.5])
        row = dict(id=1, cells=[""] * 8, known=[False] * 8, complete=False,
                   facts=[facts] + [{}] * 7, gain_text="", ceiling_text="", mute_text="",
                   channel_detail="", connection_summary="", links="", coverage_text="",
                   destinations=[])
        group["measurements"] = [row]
        validate_reply(reply(update=frame), POLL)
        for change in (dict(known=[False] * 7), dict(cells=[None] * 8),
                       dict(facts=[dict(item={})] * 8),
                       dict(facts=[dict(item=[["a", "b", None, None, 256]])] * 8)):
            group["measurements"] = [row | change]
            with self.assertRaises(ValueError):
                validate_reply(reply(update=frame), POLL)

    def test_history_pairs_are_tagged_and_typed(self):
        pair = {"name": "Ceiling", "from": "1", "to": "2", "setting": "ceiling", "values": None}
        evidence = dict(main=[], notes=[], title="", missing_fields=[], identical_fields=[],
                        baseline_fields=[], missing=[], identical=[], baseline=[], tracking=[],
                        explanation="", pairs=[pair],
                        receipt=dict(previous=1, event=2, connection=3, date="now",
                                     supplemental=[], gap=False))
        record = dict(time="", playback="", title="", change="", filters=[True] * 7,
                      details="", search="", comparison=evidence)
        event = dict(received=2, opening=1, label="", record=record,
                     settings=dict(mute=False, channels=False, map=False, tracking=False))
        frame = update(recent=[event])
        validate_reply(reply(update=frame), POLL)
        for setting, values in (("mute", [1, 0]), ("gain", [None, 1]), ("ceiling", [1, 2])):
            evidence["pairs"] = [pair | dict(setting=setting, values=values)]
            with self.subTest(setting=setting), self.assertRaises(ValueError):
                validate_reply(reply(update=frame), POLL)
