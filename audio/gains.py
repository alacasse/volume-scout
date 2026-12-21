"""Inspecter les gains de lecture sans toucher aux sorties ni aux micros."""

import gettext
import json
import locale
import os
from pathlib import Path
import subprocess
import tempfile

import gi

gi.require_version("Wp", "0.5")
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Wp, GLib, Gtk, Adw

APP_NAME = "Volume Scout"
LOCALE_DIR = Path(__file__).resolve().parent.parent / "build/locale"


def translations(languages, directory=LOCALE_DIR):
    # English is the source language. Stop there even if a later preference
    # has a catalog (e.g. LANGUAGE=en_CA:fr).
    preferred = []
    for language in languages:
        if language in ("en", "C"):
            break
        preferred.append(language)
    return gettext.translation(
        "volume-scout", localedir=directory, languages=preferred, fallback=True
    )


tr = translations(GLib.get_language_names()).gettext


def format_gain(gain):
    return locale.localize(f"{gain:.6f}".rstrip("0").rstrip("."))


def items(iterator):
    while iterator:
        try:
            ok, obj = iterator.next()
        except TypeError as exc:
            # PyGObject tente de convertir le GValue vide en fin d’itération.
            if str(exc) == "Invalid type":
                return
            raise
        if not ok:
            return
        yield obj


def prop(node, key):
    return Wp.PipewireObject.get_property(node, key)


def streams(manager):
    for node in items(manager.new_iterator()):
        if prop(node, "media.class") != "Stream/Output/Audio":
            continue
        for params in items(node.enum_params_sync("Props")):
            values = {}
            for field in items(params.new_iterator()):
                ok, key, pod = field.get_property()
                if ok and key == "volume":
                    values[key] = pod.get_float()[1]
                if ok and key == "mute":
                    values[key] = pod.get_boolean()[1]
            if "volume" in values:
                yield node, values


def connect_audio():
    Wp.init(Wp.InitFlags.PIPEWIRE | Wp.InitFlags.SPA_TYPES)
    core = Wp.Core.new()
    om = Wp.ObjectManager.new()
    om.add_interest_full(Wp.ObjectInterest.new_type(Wp.Node))
    om.request_object_features(Wp.Node, Wp.OBJECT_FEATURES_ALL)
    core.install_object_manager(om)
    if not core.connect():
        raise RuntimeError(tr("PipeWire is unavailable."))
    return core, om


def reset_gain(node):
    builder = Wp.SpaPodBuilder.new_object("Spa:Pod:Object:Param:Props", "Props")
    builder.add_property("volume")
    builder.add_float(1.0)
    return node.set_param("Props", 0, builder.end())


CODEX = "application.id:local.codex.playback"
CHROMIUM = "application.name:Chromium"
MUSIC = "application.name:YouTube Music Desktop App"
PRIORITY = (CODEX, "application.name:Zen", MUSIC, CHROMIUM)


def state_home():
    return Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state")


class History:
    """L'ordre du dictionnaire conserve la position des applications entre les sessions."""

    def __init__(self, path):
        self.path = path
        self.dirty = False
        self.known = {}
        self.forgotten = set()
        if path is None:
            return
        try:
            data = json.loads(path.read_text())
        except FileNotFoundError:
            return
        if not isinstance(data, dict):
            raise ValueError("Historique invalide")
        if (
            not isinstance(data.get("known"), dict)
            or not isinstance(data.get("forgotten"), list)
            or not all(isinstance(k, str) for k in data["forgotten"])
        ):
            raise ValueError("Historique incomplet")
        for item in data["known"].values():
            if (
                not isinstance(item, dict)
                or not isinstance(item.get("title"), str)
                or not isinstance(item.get("volume"), (int, float))
                or "mute" not in item
            ):
                raise ValueError("Application invalide")
        self.known = data["known"]
        self.forgotten = set(data["forgotten"])
        for key in self.forgotten:
            self.known.pop(key, None)

    def observe(self, key, title, volume, mute, *, live=True):
        if key in self.forgotten:
            if not live:
                return
            self.forgotten.remove(key)
        entry = dict(title=title, volume=volume, mute=mute)
        if self.known.get(key) != entry:
            self.known[key] = entry
            self.dirty = True

    def forget(self, key):
        if key in self.known:
            del self.known[key]
            self.forgotten.add(key)
            self.dirty = True

    def save(self):
        if not self.dirty:
            return
        self.path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=self.path.parent) as folder:
            tmp = Path(folder) / "history.json"
            tmp.write_text(
                json.dumps(
                    dict(known=self.known, forgotten=sorted(self.forgotten)),
                    ensure_ascii=False,
                )
            )
            tmp.chmod(0o600)
            tmp.replace(self.path)
        self.dirty = False


def profile_key(node):
    name = prop(node, "application.name")
    if name == "Chromium" and prop(node, "application.process.binary") in (
        "ChatGPT",
        "ChatGPT (deleted)",
    ):
        return CODEX
    app_id = prop(node, "application.id")
    if app_id:
        return "application.id:" + app_id
    if name:
        return "application.name:" + name


def profile_title(key, name=None):
    if key == CODEX:
        return "Codex / ChatGPT"
    if key == CHROMIUM:
        return "Chromium"
    return name or key.partition(":")[2]


def saved_profiles():
    try:
        lines = (
            (state_home() / "wireplumber/stream-properties").read_text().splitlines()
        )
    except (OSError, UnicodeError):
        return {}
    result = {}
    for line in lines:
        key, _, raw = line.partition("=")
        if not key.startswith(
            ("Output/Audio:application.name:", "Output/Audio:application.id:")
        ):
            continue
        key = (
            key.removeprefix("Output/Audio:")
            .replace(r"\s", " ")
            .replace(r"\o", "[")
            .replace(r"\c", "]")
        )
        try:
            entry = json.loads(raw)
        except ValueError:
            continue
        if isinstance(entry, dict) and isinstance(entry.get("volume"), (int, float)):
            result[key] = entry
    return result


def can_probe(key, saved):
    if not saved or not (key == CODEX or key.startswith("application.name:")):
        return False
    # Ne pas modifier la disposition des canaux des profils multicanaux.
    return (
        saved.get("channelMap", ["FL", "FR"]) == ["FL", "FR"]
        and len(saved.get("channelVolumes", [1, 1])) == 2
    )


def is_ducking():
    return (
        subprocess.run(
            [
                "pgrep",
                "-f",
                "^python3 /usr/lib/chatgpt/resources/native/dictation-ducking$",
            ],
            stdout=subprocess.DEVNULL,
        ).returncode
        != 1
    )


class Panel(Adw.ApplicationWindow):
    def __init__(self, app):
        super().__init__(
            application=app, title=APP_NAME, default_width=670, default_height=610
        )
        self.core, self.manager = connect_audio()
        self.probe = None
        path = state_home() / "gains-audio/history.json"
        self.read_only = False
        try:
            self.history = History(path)
        except (ValueError, OSError):
            # Ne jamais remplacer un historique qu'on n'a pas pu lire.
            self.read_only = True
            self.history = History(None)
        self.layout = []
        self.snapshot = None
        self.error = False
        self.group = Adw.PreferencesGroup(title=tr("Applications"))
        self.note = Gtk.Label(wrap=True, xalign=0, css_classes=["dim-label"])
        self.toast = Adw.ToastOverlay()
        box = Gtk.Box(
            orientation=Gtk.Orientation.VERTICAL,
            spacing=16,
            margin_start=20,
            margin_end=20,
            margin_top=16,
            margin_bottom=20,
        )
        box.append(self.note)
        box.append(self.group)
        scroll = Gtk.ScrolledWindow(child=box, hscrollbar_policy=Gtk.PolicyType.NEVER)
        view = Adw.ToolbarView(content=scroll)
        view.add_top_bar(Adw.HeaderBar())
        self.toast.set_child(view)
        self.set_content(self.toast)
        self.rows = []
        self.added = self.manager.connect("object-added", self.stream_added)
        self.timer = GLib.timeout_add(600, self.refresh)
        self.connect("close-request", self.stop)
        self.refresh()

    def stop(self, *args):
        GLib.source_remove(self.timer)
        self.manager.disconnect(self.added)
        self.close_probe()
        return False

    def stream_added(self, manager, node):
        # Un son bref peut commencer et finir entre deux rafraîchissements.
        if prop(node, "media.class") == "Stream/Output/Audio" and not self.is_probe(
            node
        ):
            self.refresh()

    def close_probe(self):
        if self.probe:
            if self.probe.poll() is None:
                self.probe.terminate()
            self.probe.wait(timeout=2)
            self.probe = None

    def message(self, text):
        self.toast.add_toast(Adw.Toast(title=text, timeout=3))

    def forget(self, button, key):
        if any(profile_key(node) == key for node, _ in streams(self.manager)):
            self.message(tr("This application has an open stream again."))
            self.refresh()
            return
        self.history.forget(key)
        self.refresh()

    def restore(self, button, key, serial):
        if self.probe or is_ducking():
            self.message(tr("Wait for dictation to finish."))
            return
        if serial is not None:
            self.apply(key, serial)
            return
        # Laisser WirePlumber sauvegarder la correction via un bref flux
        # silencieux qui reprend l'identité du profil inactif.
        saved = saved_profiles().get(key)
        if not can_probe(key, saved) or any(
            profile_key(n) == key for n, _ in streams(self.manager)
        ):
            self.refresh()
            return
        identity = (
            ["--client-name=Chromium", "--property=application.id=local.codex.playback"]
            if key == CODEX
            else ["--client-name=" + key.partition(":")[2]]
        )
        try:
            self.probe = subprocess.Popen(
                [
                    "pacat",
                    "--playback",
                    "--raw",
                    "--channels=2",
                    *identity,
                    f"--stream-name={APP_NAME}",
                    "/dev/zero",
                ]
            )
        except OSError:
            self.message(tr("Could not open the silent stream."))
            return
        GLib.timeout_add(600, self.apply, key, None)

    def is_probe(self, node):
        return (
            self.probe is not None
            and self.probe.poll() is None
            and prop(node, "application.process.id") == str(self.probe.pid)
            and prop(node, "application.process.binary") == "pacat"
        )

    def apply(self, key, serial):
        if serial is None and not self.probe:
            return False
        matches = []
        if self.core.is_connected() and not is_ducking():
            for node, values in streams(self.manager):
                if profile_key(node) != key:
                    continue
                if serial is None:
                    if not self.is_probe(node):
                        continue
                elif prop(node, "object.serial") != serial:
                    continue
                matches.append((node, values))
        if (
            len(matches) == 1
            and matches[0][1]["volume"] != 1
            and reset_gain(matches[0][0])
        ):
            self.message(tr("Requested a gain of 1"))
        else:
            self.message(tr("No change. Check the stream and dictation status."))
        if self.probe:
            GLib.timeout_add(900, self.close_probe)
        return False

    def entries(self, connected):
        saved = saved_profiles()
        live = {}
        if connected:
            for node, values in streams(self.manager):
                key = profile_key(node)
                serial = prop(node, "object.serial")
                if not key or not serial or self.is_probe(node):
                    continue
                title = profile_title(key, prop(node, "application.name"))
                live.setdefault(key, []).append((serial, title, values))
        # Préférer les flux ouverts à la copie sur disque qui peut être en retard.
        # Le premier affichage place les applications courantes en haut.
        for key in dict.fromkeys((*PRIORITY, *live, *saved)):
            if key in live:
                _, title, values = live[key][0]
            elif key in saved:
                title = self.history.known.get(key, {}).get("title", profile_title(key))
                values = saved[key]
            else:
                continue
            self.history.observe(
                key, title, values["volume"], values.get("mute"), live=key in live
            )
        try:
            if not self.read_only:
                self.history.save()
            self.error = self.read_only
        except OSError:
            self.error = True
        entries = []
        for key, entry in self.history.known.items():
            if key in live:
                for serial, title, values in live[key]:
                    entries.append(
                        (
                            key,
                            title,
                            serial,
                            values["volume"],
                            values.get("mute"),
                            tr("Active · stream {serial}").format(serial=serial),
                            True,
                        )
                    )
            else:
                detail = (
                    tr("Inactive · saved gain")
                    if key in saved
                    else tr("Inactive · last observed gain")
                )
                entries.append(
                    (
                        key,
                        entry["title"],
                        None,
                        entry["volume"],
                        entry["mute"],
                        detail,
                        can_probe(key, saved.get(key)),
                    )
                )
        return entries

    def add_row(self, key):
        row = Adw.ActionRow(use_markup=False)
        row.gain = Gtk.Label(
            width_chars=9, xalign=1, css_classes=["numeric", "heading"]
        )
        row.reset = Gtk.Button(label=tr("Reset to 1"), valign=Gtk.Align.CENTER)
        row.reset.connect(
            "clicked", lambda button: self.restore(button, key, row.serial)
        )
        row.forget = Gtk.Button(
            label=tr("Forget"),
            valign=Gtk.Align.CENTER,
            css_classes=["flat"],
            tooltip_text=tr("Hide until the next audio stream"),
        )
        row.forget.connect("clicked", self.forget, key)
        for widget in (row.gain, row.reset, row.forget):
            row.add_suffix(widget)
        self.group.add(row)
        self.rows.append(row)

    def refresh(self):
        connected = self.core.is_connected()
        ducking = is_ducking()
        entries = self.entries(connected)
        state = (entries, ducking, connected, self.probe is not None, self.error)
        if self.snapshot == state:
            return True
        layout = [entry[0] for entry in entries]
        if layout != self.layout:
            for row in self.rows:
                self.group.remove(row)
            self.rows = []
            for key in layout:
                self.add_row(key)
            self.layout = layout
        for row, (key, title, serial, gain, mute, detail, can_reset) in zip(
            self.rows, entries
        ):
            row.serial = serial
            row.set_title(tr("Chromium (shared profile)") if key == CHROMIUM else title)
            row.set_subtitle(
                tr("{detail} · Muted").format(detail=detail) if mute else detail
            )
            row.gain.set_label(format_gain(gain))
            if gain < 1:
                row.gain.add_css_class("warning")
            else:
                row.gain.remove_css_class("warning")
            row.reset.set_sensitive(
                can_reset
                and connected
                and gain != 1
                and not ducking
                and self.probe is None
            )
            row.forget.set_sensitive(serial is None and self.probe is None)
        if self.error:
            text = tr("Could not save the list. Changes are temporary.")
        elif not connected:
            text = tr("PipeWire disconnected. Reopen Volume Scout.")
        elif ducking:
            text = tr(
                "Playback is quieter during dictation. You can adjust gains when dictation ends."
            )
        elif not entries:
            text = tr("Applications will appear when they open a playback stream.")
        else:
            text = tr(
                "A gain of 1 leaves the signal unchanged. Forgotten applications return on their next audio stream."
            )
        self.note.set_text(text)
        self.snapshot = state
        return True


def activate(app):
    window = app.get_active_window() or Panel(app)
    window.present()


if __name__ == "__main__":
    GLib.set_application_name(APP_NAME)
    app = Adw.Application(application_id="local.GainsAudio")
    app.connect("activate", activate)
    app.run()
