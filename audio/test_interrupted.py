"""Negative controls for the complete interruption trace validator."""

import errno
import unittest

from check_inactive import validate_interrupted


class InterruptedTraceTests(unittest.TestCase):
    def setUp(self):
        initial = dict(event="state", serial=7, key="application.name:ScoutBench",
                       volume=0.25, mute=True, channels=[0.125, 0.5])
        self.trace = [
            dict(initial, volume=1, mute=False, channels=[]),
            initial,
            dict(event="prepared", serial=7),
            dict(event="armed", serial=7, pid=123),
            dict(event="attempt", serial=7),
            dict(event="requested", serial=7),
            dict(event="disconnected", id=0, res=-errno.EPIPE),
            dict(event="reaped", serial=7, pid=123, calls=1),
            dict(event="unconfirmed", serial=7, reason="disconnected"),
        ]

    def test_complete_trace(self):
        validate_interrupted(self.trace, 7, 123)

    def assert_invalid(self):
        with self.assertRaises(AssertionError):
            validate_interrupted(self.trace, 7, 123)

    def test_premature_confirmation_rejected(self):
        self.trace.insert(-3, dict(event="closed", serial=7))
        self.assert_invalid()

    def test_double_terminal_rejected(self):
        self.trace.append(self.trace[-1].copy())
        self.assert_invalid()

    def test_premature_state_confirmation_rejected(self):
        self.trace.insert(-3, dict(self.trace[1], volume=1))
        self.assert_invalid()

    def test_second_attempt_rejected(self):
        self.trace.insert(-3, dict(event="attempt", serial=7))
        self.assert_invalid()

    def test_unrelated_failure_rejected(self):
        for index, fields in [
            (-3, {"id": 15}), (-3, {"res": -errno.EIO}),
            (-2, {"calls": 2}), (-2, {"pid": 124}), (-1, {"serial": 8}), (-1, {"reason": "timeout"}),
        ]:
            with self.subTest(fields=fields):
                original = self.trace[index]
                self.trace[index] = dict(original, **fields)
                self.assert_invalid()
                self.trace[index] = original
