"""Test des boutons GTK sur le serveur PipeWire isolé de repro.py."""

from contextlib import ExitStack
import locale
import os
from unittest.mock import patch
from pathlib import Path
import tempfile
import time

import gains
import repro
from gi.repository import Gio


def wait_for(condition):
    deadline = time.monotonic() + 4
    context = gains.GLib.MainContext.default()
    while not condition():
        if time.monotonic() > deadline:
            raise AssertionError("État du panneau inattendu")
        context.iteration(False)
        time.sleep(0.005)


def codex_player(stack):
    if os.environ.get("SCOUT_NO_RULE") != "1":
        return repro.play(stack)
    player = repro.start(stack, str(Path.home() / "ChatGPT"), "--raw", "--playback",
                         "--client-name=" + repro.CODEX, "--channels=2",
                         "--property=application.id=local.codex.playback", "/dev/zero")
    time.sleep(0.4)
    assert repro.stream_props()[1] == "ChatGPT"
    return player


def check(app, stack):
    music = repro.play(stack, repro.MUSIC, "pacat")
    player = codex_player(stack)
    repro.set_props("{volume: 0.25, mute: true, channelVolumes: [0.125,0.5]}")
    panel = gains.Panel(app)
    assert panel.get_title() == "Volume Scout"
    wait_for(lambda: len(panel.rows) == 2 and all(row.serial for row in panel.rows))
    order = list(panel.layout)
    codex = panel.rows[order.index(gains.CODEX)]
    assert codex.gain.get_label() == locale.localize("0.25")
    assert not codex.forget.get_sensitive()
    assert codex.reset.get_label() == gains.tr("Reset to 1")
    assert codex.forget.get_label() == gains.tr("Forget")
    assert codex.get_subtitle() == gains.tr("{detail} · Muted").format(
        detail=gains.tr("Active · stream {serial}").format(serial=codex.serial)
    )
    codex.reset.emit("clicked")
    wait_for(lambda: codex.gain.get_label() == "1")
    current = repro.stream_props()[2]
    assert current["mute"] and current["channelVolumes"] == [0.125, 0.5]
    repro.set_props("{volume: 0.25}")
    wait_for(lambda: gains.saved_profiles().get(gains.CODEX, {}).get("volume") == 0.25)
    player.terminate()
    player.wait(timeout=2)
    wait_for(lambda: codex.serial is None)
    assert order == panel.layout and codex.forget.get_sensitive()
    assert codex.reset.get_sensitive()
    codex.reset.emit("clicked")
    wait_for(lambda: panel.probe is None and codex.gain.get_label() == "1")
    assert gains.saved_profiles()[gains.CODEX]["volume"] == 1
    assert panel.layout == order
    print("OK — gain actif et inactif, canaux, mute, ordre")
    codex.forget.emit("clicked")
    assert panel.layout == [gains.MUSIC]
    panel.close()
    panel = gains.Panel(app)
    wait_for(lambda: panel.rows and panel.rows[0].serial)
    assert panel.layout == [gains.MUSIC] and gains.CODEX in gains.saved_profiles()
    codex_player(stack)
    wait_for(lambda: panel.layout == [gains.MUSIC, gains.CODEX])
    assert panel.rows[-1].serial and gains.CODEX not in panel.history.forgotten
    print("OK — oubli, réouverture et retour à la prochaine lecture")
    music.terminate()
    music.wait(timeout=2)
    wait_for(lambda: panel.rows[0].serial is None)
    panel.close()


def main():
    app = gains.Adw.Application(
        application_id="local.GainsAudio.Test", flags=Gio.ApplicationFlags.NON_UNIQUE
    )
    app.register()
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        repro.session(stack, Path(folder), os.environ.get("SCOUT_NO_RULE") != "1")
        stack.enter_context(patch.object(gains, "is_ducking", return_value=False))
        check(app, stack)


if __name__ == "__main__":
    main()
