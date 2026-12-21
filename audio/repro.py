"""Test isolé du gain avec le helper fourni par Codex sous Fedora."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import time
from contextlib import ExitStack

HELPER = "/usr/lib/chatgpt/resources/native/dictation-ducking"
MUSIC = "YouTube Music Desktop App"
CODEX = "Chromium"
VIRTUAL = """context.properties = { module.raop = false }
context.objects = [ { factory = adapter args = {
  factory.name = support.null-audio-sink
  node.name = TestSink
  media.class = Audio/Sink
  audio.position = [ FL FR ]
} } ]
"""


def start(stack, *cmd):
    proc = sp.Popen(cmd, stdin=sp.PIPE)

    def close():
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=3)
        proc.stdin.close()

    stack.callback(close)
    return proc


def stream_props(name=CODEX):
    nodes = json.loads(sp.check_output(["pw-dump", "-N"], timeout=3))
    for node in nodes:
        info = node.get("info", {})
        props = info.get("props", {})
        if (
            props.get("media.class") == "Stream/Output/Audio"
            and props.get("application.name") == name
        ):
            params = next(x for x in info["params"]["Props"] if "volume" in x)
            return node["id"], props["application.process.binary"], params
    raise RuntimeError(f"Flux absent pour {name}")


def play(stack, name=CODEX, binary="ChatGPT"):
    # Seul le nom du processus est simulé. Tous les échantillons sont nuls.
    proc = start(
        stack,
        str(Path.home() / binary),
        "--raw",
        "--playback",
        "--client-name=" + name,
        "--channels=2",
        "/dev/zero",
    )
    time.sleep(0.4)
    assert stream_props(name)[1] == binary
    return proc


def session(stack, home, fixed):
    # Le helper hérite uniquement des sockets privés. Aucun périphérique réel
    # dans le profil « policy », aucun accès au bus de la session GNOME.
    os.environ.update(
        HOME=str(home),
        XDG_RUNTIME_DIR=str(home),
        XDG_STATE_HOME=str(home),
        XDG_CONFIG_HOME=str(home),
        XDG_DATA_HOME=str(home),
        PIPEWIRE_RUNTIME_DIR=str(home),
        PIPEWIRE_REMOTE="pipewire-0",
        PULSE_SERVER=f"unix:{home}/pulse/native",
        DBUS_SESSION_BUS_ADDRESS=f"unix:path={home}/no-bus",
    )
    conf = home / "pipewire/pipewire.conf.d"
    conf.mkdir(parents=True)
    (conf / "test.conf").write_text(VIRTUAL)
    for name in ("ChatGPT", "pacat"):
        shutil.copy("/usr/bin/pacat", home / name)
    if fixed:
        for subdir, name in [
            ("wireplumber.conf.d", "90-codex-gain.conf"),
            ("scripts", "codex-gain.lua"),
        ]:
            target = home / "wireplumber" / subdir
            target.mkdir(parents=True)
            shutil.copy(Path(__file__).with_name(name), target)

    server = start(stack, "pipewire")
    time.sleep(0.35)
    start(stack, "wireplumber", "-p", "policy")
    start(stack, "pipewire-pulse")
    time.sleep(0.75)
    assert (
        sp.check_output(["pactl", "get-default-sink"], text=True, timeout=3).strip()
        == "TestSink"
    )

    return server


def check_gains(label, codex, music):
    observed = (stream_props()[2]["volume"], stream_props(MUSIC)[2]["volume"])
    print(f"{label} — Codex {observed[0]}, musique {observed[1]}", flush=True)
    assert observed == (codex, music), f"Attendu {(codex, music)}, obtenu {observed}"


def set_props(value):
    sp.run(
        ["pw-cli", "set-param", str(stream_props()[0]), "Props", value],
        check=True,
        stdout=sp.DEVNULL,
        timeout=3,
    )
    time.sleep(0.35)


def scenario(stack, mode, baseline):
    play(stack, MUSIC, "pacat")
    # Préparer un autre client nommé Chromium avant de démarrer Codex.
    if not baseline:
        other = play(stack, CODEX, "pacat")
        set_props("{ volume: 0.0625, mute: false, channelVolumes: [ 0.5, 0.5 ] }")
        other.terminate()
        other.wait(timeout=2)
    stream = play(stack)
    check_gains("Avant", 1, 1)
    helper = start(stack, HELPER)
    time.sleep(0.5)
    check_gains("Dictée", 0.25, 0.25)
    if mode != "keep":
        stream.terminate()
        stream.wait(timeout=2)
        time.sleep(0.2)
    if mode == "replace":
        stream = play(stack)
        check_gains("Remplacement pendant la dictée", 0.25, 0.25)
    helper.stdin.close()
    assert helper.wait(timeout=3) == 0
    if mode == "close":
        stream = play(stack)
    time.sleep(0.2)
    check_gains("Après", 1, 1)

    if baseline:
        return
    set_props("{ volume: 0.000061, mute: true, channelVolumes: [ 0.125, 0.5 ] }")
    for binary, gain, muted, channels in (
        ("ChatGPT", 1, True, [0.125, 0.5]),
        ("pacat", 0.0625, False, [0.5, 0.5]),
        ("ChatGPT", 1, True, [0.125, 0.5]),
    ):
        stream.terminate()
        stream.wait(timeout=2)
        stream = play(stack, CODEX, binary)
        props = stream_props()[2]
        assert props["mute"] == muted and props["channelVolumes"] == channels, props
        assert props["volume"] == gain, props
        print(f"{binary} — gain {gain}, mute et canaux conservés")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--baseline",
        action="store_true",
        help="Sans règle, échec attendu en mode close",
    )
    parser.add_argument("--mode", choices=["close", "keep", "replace"], default="close")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        session(stack, Path(folder), not args.baseline)
        scenario(stack, args.mode, args.baseline)


if __name__ == "__main__":
    main()
