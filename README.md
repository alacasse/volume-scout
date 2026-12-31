# Volume Scout

Volume Scout helps you investigate playback volume changes on Linux.
Use the [GTK 4 panel](#inspect-playback-in-the-panel) on its own, or
[investigate with your agent](#investigate-with-your-agent) without GTK.
Neither changes audio. Each observes its **own** session. The agent
cannot recover a change you saw earlier in the panel.

For example, a gain of 1 after a missing reading is a new reference,
not evidence of when the gain returned. See [five readings of one
playback](docs/observation-example.md) for what you can conclude.

[Install from source](#install-on-linux) · [Use the panel](#inspect-playback-in-the-panel) ·
[Use your agent](#investigate-with-your-agent) · [Code map](#code-map) ·
[Release preparation](CONTRIBUTING.md#release-preparation)

## Install on Linux

This builds the desktop app and diagnostic CLI for your account. You
can delete the sources after installation. You need a Linux desktop
with PipeWire for live observation. Installing does not start observation
or change your assistant's settings.

**1. Get the prerequisites.** On Fedora Workstation, the system packages
for a source build with Rust 1.92 or later are:

```sh
sudo dnf install git cargo rust gcc pkgconf-pkg-config clang-devel \
  pipewire-devel glib2-devel gettext python3-gobject python3-cairo gtk4 libadwaita
```

Only the system package step needs administrator privileges. On other
distributions see the [build and runtime requirements](docs/testing.md#prerequisites).
Keep Python 3.11+ at `/usr/bin/python3`, PyGObject with Cairo bindings,
pycairo, GTK 4.10+, libadwaita 1.4+, SVG support, GNU gettext
(`/usr/bin/msgfmt`) and the GLib and PipeWire runtime libraries installed.
The diagnostic CLI works independently of Python and GTK.

**2. Get the source.** [Download the ZIP](https://github.com/alacasse/volume-scout/archive/refs/heads/main.zip)
and open a terminal in the extracted folder, or use Git:

```sh
git clone https://github.com/alacasse/volume-scout.git
cd volume-scout
```

**3. Install and open.** Run as your regular user. Cargo downloads
the locked dependencies on the first build.

```sh
/usr/bin/python3 -I install.py install --desktop
```

Open **Volume Scout** from your applications menu. To try fictional
data without connecting to audio, run:

```sh
"$HOME/.local/opt/volume-scout/bin/volume-scout-panel" --demo
```

Omit `--desktop` to skip the menu entry and icon. Use the same command
above without `--demo` to open the live panel directly. The installer
prints the [agent skill path](#investigate-with-your-agent) too.

**Update.** Close Volume Scout and run the installer from a fresh copy
of the new version. If your previous version used a standalone UI
binary, install the Python and gettext prerequisites above first.
The installer replaces the app, CLI and skill together, keeping
your existing launcher choice. Use the same account and `XDG_DATA_HOME`.
Keep the installation directory separate from your sources and personal
files. The installer refuses unexpected or edited files and requires
real directories and Linux filesystem support for atomic directory exchange.
If you previously registered a [development launcher](#add-the-desktop-launcher-optional),
remove that registration first after verifying it belongs to your build.

**Uninstall.** Close the app and run the installed removal tool, even
if you no longer have the sources. Preferences, favorites and diagnostic
captures are preserved.

```sh
"$HOME/.local/opt/volume-scout/uninstall"
```

## Inspect playback in the panel

A playback stream can have both channels at 100% and still have a gain
of `0.25`. PipeWire's `Props.volume` scales the signal separately from
channel levels and mute. WirePlumber may also remember a different gain
for the next opening.

On **Home**, open **Details** on a playback to check its channels and
[direct connections](docs/architecture.md#direct-playback-connections).
A ceiling can change while the gain and both channel settings stay at 1.

- **What differs right now?** Choose **Compare** on an application with
  several open playbacks. Pin one as the reference to highlight differences
  in gain, ceiling, mute, channels and destinations.
- **What changed?** Open **Journal** for the application or for one
  playback. Use **History** to search across applications or inspect
  imported records. A number such as `#11` identifies one opening.
- **What might the system reuse?** Choose **Find saved settings** from
  a playback's **Details** or the application's **Sources**. A matching
  name or ID alone cannot show whether the system applied that setting.

Star an application to keep it on **Home** even when it has no open
playbacks. Removing the star keeps the group and its identities in
[`config.toml`](docs/configuration.md#catalog-preferences). Look under
**All** to find it again. If an older file contains unknown keys,
[keep your favorites](docs/configuration.md#keep-favorites-from-an-older-file)
by editing a copy before reopening the panel.

Press **F10** for the main menu, including **Preferences** (**Ctrl+,**),
**Keyboard Shortcuts** and **About Volume Scout**. Under **Interface**,
appearance and language follow the system by default. Choose light or
dark to switch immediately. After a language change, choose **Later**
to keep observing or **Restart Now** to open a new session in that
language. Restarting clears this window’s journal and preserves imported
history.
The panel saves [these choices](docs/configuration.md#panel-interface)
separately from favorites.

### Run from a development checkout

With the [panel prerequisites](docs/testing.md#prerequisites), build from
the repository root.

```sh
cargo build --locked --manifest-path panel/Cargo.toml --target-dir panel/target
```

The launcher runs the [frontend](panel/frontend) with
`/usr/bin/python3 -I -B`. Keep that directory and the
[translation resources](panel/po) at their build-time paths. After editing
Python, CSS or a widget translation, close the demo and run the command
below again. Rebuild after moving the checkout or changing Rust code,
the language inventory or backend translations.

```sh
panel/target/debug/volume-scout-panel --demo
```

Open **Demo** in the title bar for the keyboard shortcuts and the button
to add Studio. Press **Ctrl+E** four times and open Zen's **Journal**. On
one of its four playbacks, look for a gain drop, a mute change, then
two ceiling changes across a break in gain tracking. Reception numbers
are local to your run. Press **Ctrl+E** nine more times and select the
latest gain change. The gain is back at 1, but mute is still on and the
ceiling is still zero. These settings do not tell you what was audible.

Return to **Home** and press **Ctrl+S** to add Studio with 22 playbacks.
Choose **Compare** and pin a reference. In a wide window, click **Gain**
twice to try both sort orders. In a narrower window, use **Sort by**.
Try **Isolate differences**. Playbacks with missing readings stay visible
so you can check them.

Press **Ctrl+G** to change a playback's gain,
**Ctrl+P** to change only its mixing ceiling or **Ctrl+O**
to simulate losing and regaining the connection. Press **Ctrl+L** in
successive steps to move one Chromium playback to headphones, remove
that output and link the playback to speakers again. Favorites and
interface choices stay in memory, so a language choice will not carry
over to another demo. The demo does not open the PipeWire socket or load
your profiles, preferences or history.

Starting the executable **without** `--demo` reads the configured files
and connects to PipeWire. Use [package checks](docs/testing.md) for
testing without a desktop. See [using the panel](docs/architecture.md#using-the-panel)
for filters, file locations and connection behavior.

### Add the desktop launcher (optional)

These commands are for **development builds only**. If you installed
with `install.py`, manage the launcher with that installer instead.

The window and **About Volume Scout** load the magnifying glass from
[the frontend](panel/frontend/icons/hicolor/scalable/apps/io.github.alacasse.VolumeScout.svg),
including in the demo. For the desktop to match windows to that icon in
the taskbar and overview, register the normal panel after building it.
From the repository root, using the debug build above, run

```sh
python3 -I panel/desktop.py install panel/target/debug/volume-scout-panel
```

This writes or replaces two files under `$XDG_DATA_HOME` (default
`~/.local/share`). Building and running the panel never register it.

- `applications/io.github.alacasse.VolumeScout.desktop`
- `icons/hicolor/scalable/apps/io.github.alacasse.VolumeScout.svg`

The launcher opens the live panel. Keep the checkout and the executable in
place. You can pass a different build path, including spaces. Avoid
`%`, `=`, tabs and line breaks in the executable path. After moving the
checkout, rebuild and register again. Reopen the panel and refresh any
old pinned shortcut if the desktop still shows a cached icon. Window
grouping and icon display depend on the shell.

To remove those two files and keep the build and preferences, run
`python3 -I panel/desktop.py remove` with the same XDG settings.

## Investigate with your agent

Give your assistant the skill path printed at installation.
To display it again, run

```sh
printf '%s\n' "$HOME/.local/opt/volume-scout/skills/volume-scout-diagnose/SKILL.md"
```

> Read and follow the skill at that path. My music gets quieter when
> I dictate. Use Volume Scout to find out what's happening.

That request covers one observation and analysis in this conversation.
The assistant needs local file and command access and live status through
your reply. It explains the check and handles setup. Your client may
still ask for access. The [diagnosis guide](docs/diagnosis.md) explains
what the assistant can see, how to limit a request and how to use a
source build.

Wait for the assistant's cue. Dictate once, allow time for a possible
return and say “I'm done.” The one-minute limit includes discovery
and your reply. Timing and settings for all visible playbacks can reach
the model, including unrelated activity. No audio samples are recorded.

The assistant stops the observation, checks the finished file and reports
what changed and what remains unknown. Say “Cancel” to stop without
analysis. By default the assistant cleans up its temporary files after
exit and reports any leftovers. Local cleanup cannot erase chat logs.

You can also [run the CLI yourself](docs/diagnosis.md#run-from-a-terminal)
or [inspect an existing capture offline](docs/diagnosis.md#verify-a-claim-offline)
without an agent or the panel.

## Code map

Each window runs a Rust backend and a separate Python GTK frontend.
They exchange [JSON Lines over pipes](docs/architecture.md#panel-data-flow).
Change the interface in [`panel/frontend/`](panel/frontend), then relaunch
the [development build](#run-from-a-development-checkout). Python and CSS
edits do not require a Rust rebuild.

For a change, start with [AGENTS.md](AGENTS.md) and the
[contributor guide](CONTRIBUTING.md#check-a-change).

| Package | Use it to |
| --- | --- |
| [`audio-engine`](audio-engine/src/lib.rs) | Track openings, direct links, node states, ordered measurements and inventory loss without I/O or product dependencies. |
| [`audio-pipewire`](audio-pipewire/src/lib.rs) | Supply playback events from a connected PipeWire socket without loading Volume Scout. |
| [`volume-scout-panel`](panel/src/main.rs) | Launch the frontend, observe playback, prepare views and validate actions such as saving a favorite. |
| [`volume-scout-panel-contract`](panel-contract/src/lib.rs) | Define the Rust messages exchanged with the [Python frontend](panel/frontend/wire.py). |
| [`volume-scout-diagnose`](cli/src/main.rs) | Capture a bounded observation on request or inspect its readings offline. |
| [`volume-scout-core`](core/src/lib.rs) | Recognize applications, group identities and track playbacks and favorites in memory. |
| [`volume-scout-config`](config/src/lib.rs) | Load, validate and explicitly save [TOML preferences](docs/configuration.md). |
| [`volume-scout-observer`](observer/src/lib.rs) | Read history and saved profiles and feed playback events to the catalog. |
| [`volume-scout-native`](native/src/lib.rs) | Follow playback streams on a supplied PipeWire socket and inspect the catalog after each change. |

## Try the catalog

With Python 3, a Rust 2024 toolchain, rustfmt, Clippy and a linker, run
the offline catalog checks from the repository root.

```sh
tools/check core
```

Each Rust package has its own Cargo manifest and lockfile. For an example of
using the catalog with the observer, see the [profile tests](observer/tests/profiles.rs).
They show how a saved gain can change while the live readings, history
and favorites stay the same. No GTK or audio session is required.

For playback tracking alone, see the [standalone client](audio-pipewire/examples/minimal.rs).
It uses only the two audio libraries from this repository.

Run `tools/check all` for the engine, core, config and observer.
With PipeWire development files, `tools/check audio-pipewire` checks the
adapter, `tools/check native` also builds the bench client and
`tools/check cli` checks diagnosis without GTK. Run `tools/check panel-contract`
for the shared message types. With GLib development files and GNU
gettext, `tools/check panel` checks the backend and launcher. With Python 3.11+ and
GNU gettext, `tools/check ui` runs the headless frontend tests without
Cargo, GTK or the PipeWire SDK.
None connects to an audio server.
The [isolated bench](docs/testing.md#isolated-pipewire-bench)
is a separate check that creates synthetic streams on a disposable server.

[Architecture](docs/architecture.md) · [Example preferences](docs/config.example.toml) ·
[Testing](docs/testing.md) · [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
