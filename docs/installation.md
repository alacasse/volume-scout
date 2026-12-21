# Run Volume Scout

This is a Linux desktop prototype tested on Fedora 45 with PipeWire 1.6.12
and WirePlumber 0.5.19. The window and launcher are named **Volume Scout**.
You can use the panel without Codex or the optional protection rule.

On a Fedora desktop already running PipeWire, WirePlumber and
`pipewire-pulse`, install any missing runtime dependencies and run from the
repository root as your regular user.

```sh
sudo dnf install python3 python3-gobject-base gtk4 libadwaita wireplumber-libs procps-ng pulseaudio-utils make gettext
make translations
python3 audio/gains.py
```

The panel uses PyGObject with GTK 4, libadwaita and Wp 0.5, plus `pgrep`
for dictation detection and `pacat` for closed profiles.

## Language

Run `make translations` once per checkout and after translation updates.
It uses GNU gettext to build the French catalog under `build/locale/`.
Keep that directory with the checkout. The panel uses English if no
matching catalog is available. The decimal separator follows your regional
number format independently of the interface language.

To try French or English for one launch, close the existing window and run
`LANGUAGE=fr python3 audio/gains.py` or `LANGUAGE=en python3 audio/gains.py`.
This leaves your desktop preferences unchanged.

## Desktop launcher

If you already have a Gains audio launcher, keep it until you decide which
checkout should open. Both versions use the same application ID and history.
Close the existing window before testing a different checkout.

For a new launcher, copy [the template](../audio/local.GainsAudio.desktop.in)
to `~/.local/share/applications/local.GainsAudio.desktop` (use
`$XDG_DATA_HOME/applications/` if configured). Replace `@GAINS_PY@` with the
absolute path to `audio/gains.py`, keeping the quotes. A checkout under
`/opt/volume-scout` would use this line.

```ini
Exec=/usr/bin/python3 "/opt/volume-scout/audio/gains.py"
```

Search for **Volume Scout** in the desktop menu. Update the path if you move
the checkout. Removing this launcher leaves the history and rule intact.

See [Using the panel](usage.md) for the controls. The [optional WirePlumber
rule](protection.md) has its own installation and removal steps.
