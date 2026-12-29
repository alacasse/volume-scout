# Volume Scout

Volume Scout helps you investigate playback volume changes on Linux.
Use the [GTK 4 panel](#inspect-playback-in-the-panel) on its own, or
[investigate with your agent](#investigate-with-your-agent) without GTK.
Neither changes audio. Each observes its **own** session. The agent
cannot recover a change you saw earlier in the panel.

For example, a gain of 1 after a missing reading is a new reference,
not evidence of when the gain returned. See [five readings of one
playback](docs/observation-example.md) for what you can conclude.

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

The star saves a favorite in [preferences](docs/configuration.md).
The panel observes audio settings without changing them.

With the [panel prerequisites](docs/testing.md#prerequisites), build from
the repository root.

```sh
cargo build --locked --manifest-path panel/Cargo.toml
```

The desktop executable is `panel/target/debug/volume-scout-panel` with
Cargo's default target directory. Start it with fictional data first:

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
that output and link the playback to speakers again. Favorites stay in
memory. The demo does not open the PipeWire socket or load your profiles,
preferences or history.

Starting the executable **without** `--demo` reads the configured files
and connects to PipeWire. Use [package checks](docs/testing.md) for
testing without a desktop. See [using the panel](docs/architecture.md#using-the-panel)
for filters, file locations and connection behavior.

## Investigate with your agent

Build the [diagnostic CLI](cli/README.md) with the
[native prerequisites](docs/testing.md#prerequisites). This does not
start a capture or install anything for your agent.

```sh
cargo build --locked --manifest-path cli/Cargo.toml
```

Give your agent the [diagnostic skill](skills/volume-scout-diagnose/SKILL.md)
and the location of `cli/target/debug/volume-scout-diagnose`. Follow the
[diagnosis guide](docs/diagnosis.md) to agree on what to record locally
and which excerpts the agent may see. A capture can include settings for
other visible playbacks, but no audio samples. Wait for readiness before
reproducing the symptom. The CLI can also inspect a finished file offline.

| Package | Use it to |
| --- | --- |
| [`audio-engine`](audio-engine/src/lib.rs) | Track openings, direct links, node states, ordered measurements and inventory loss without I/O or product dependencies. |
| [`audio-pipewire`](audio-pipewire/src/lib.rs) | Supply playback events from a connected PipeWire socket without loading Volume Scout. |
| [`volume-scout-panel`](panel/src/main.rs) | Compare current playbacks, inspect changes and saved settings, and save favorites. |
| [`volume-scout-diagnose`](cli/src/main.rs) | Capture a bounded observation on request or inspect its readings offline. |
| [`volume-scout-core`](core/src/lib.rs) | Recognize applications, group identities and track playbacks, favorites and requested gains in memory. |
| [`volume-scout-config`](config/src/lib.rs) | Load, validate and explicitly save [TOML preferences](docs/configuration.md). |
| [`volume-scout-observer`](observer/src/lib.rs) | Read history and saved profiles and feed playback events to the catalog. |
| [`volume-scout-native`](native/src/lib.rs) | Follow playback streams on a supplied PipeWire socket and inspect the catalog after each change. |

## Try the catalog

With Python 3, a Rust 2024 toolchain, rustfmt, Clippy and a linker, run
the offline catalog checks from the repository root.

```sh
tools/check core
```

Each package has its own Cargo manifest and lockfile. For an example of
using the catalog with the observer, see the [profile tests](observer/tests/profiles.rs).
They show how a saved gain can change while the live readings, history
and requested gain stay the same. No GTK or audio session is required.

For playback tracking alone, see the [standalone client](audio-pipewire/examples/minimal.rs).
It uses only the two audio libraries from this repository.

Run `tools/check all` for the engine, core, config and observer. With the PipeWire
development files, `tools/check audio-pipewire` checks the adapter and
`tools/check native` also builds the bench client and `tools/check cli`
checks diagnosis without GTK. None connects to an audio server.
The [isolated bench](docs/testing.md#isolated-pipewire-bench)
is a separate check that creates synthetic streams on a disposable server.

[Architecture](docs/architecture.md) · [Example preferences](docs/config.example.toml) ·
[Testing](docs/testing.md) · [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
