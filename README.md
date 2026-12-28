# Volume Scout

Volume Scout helps you investigate playback volume changes on Linux.
The standalone GTK 4 panel works today without an AI agent.

**Planned: a diagnostic skill for your own AI agent.** The agent should
be able to investigate without opening GTK. When you work together, you
should both be able to inspect the same playback and compare its readings
before and after a change. The skill and shared observations are not yet
available.

## Inspect playback in the panel

A playback stream can have both channels at 100% and still have a gain
of `0.25`. PipeWire's `Props.volume` scales the signal separately from
channel levels and mute. WirePlumber may also remember a different gain
for the next opening.

The panel shows each application's open playbacks. Compare gains,
mixing ceilings and mute states on each card.
A ceiling can change while the gain and both channel settings stay at 1.
Each playback also shows its [direct connections](docs/architecture.md#direct-playback-connections).
Two playbacks from the same application can use different outputs.
Expand the details to see channels, link states and the last readings for
each identity. Open **History** to inspect recent gain, ceiling and path
changes. The panel observes audio without changing it. The star saves a
favorite in [preferences](docs/configuration.md).
There are no gain controls or protection management in this version.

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

In the demo, press **Ctrl+G** to change a playback's gain,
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

| Package | Use it to |
| --- | --- |
| [`audio-engine`](audio-engine/src/lib.rs) | Track openings, direct links, node states, ordered measurements and inventory loss without I/O or product dependencies. |
| [`audio-pipewire`](audio-pipewire/src/lib.rs) | Supply playback events from a connected PipeWire socket without loading Volume Scout. |
| [`volume-scout-panel`](panel/src/main.rs) | Inspect live readings, saved profiles, history and choices. Save favorites. |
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
`tools/check native` also builds the bench client
without connecting to a server. The [isolated bench](docs/testing.md#isolated-pipewire-bench)
is a separate check that creates synthetic streams on a disposable server.

[Architecture](docs/architecture.md) · [Example preferences](docs/config.example.toml) ·
[Testing](docs/testing.md) · [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
