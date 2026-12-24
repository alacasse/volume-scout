# Volume Scout

A playback stream can have both channels at 100% and still have a gain
of `0.25`. PipeWire's `Props.volume` scales the signal separately from
channel levels and mute. WirePlumber may also remember a different gain
for the next opening.

Volume Scout shows each application's open playbacks in a standalone
GTK 4 panel. Expand a row to compare gains, mute and channels with the
last reading for each identity. The panel observes audio without changing
it. The star saves a favorite in [preferences](docs/configuration.md).
There are no gain controls or protection management in this version.

With the [panel prerequisites](docs/testing.md#prerequisites), build from
the repository root.

```sh
cargo build --locked --manifest-path panel/Cargo.toml
```

The desktop executable is `panel/target/debug/volume-scout-panel` with
Cargo's default target directory. Starting it reads the configured files
and connects to PipeWire. Use [package checks](docs/testing.md) for
testing without a desktop. See [using the panel](docs/architecture.md#using-the-panel)
for filters, file locations and connection behavior.

| Package | Use it to |
| --- | --- |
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
using the first three, see the [profile tests](observer/tests/profiles.rs).
They show how a saved gain can change while the live readings, history
and requested gain stay the same. No GTK or audio session is required.

Run `tools/check all` for those three packages. With the PipeWire
development files, `tools/check native` also builds the bench client
without connecting to a server. The [isolated bench](docs/testing.md#isolated-pipewire-bench)
is a separate check that creates synthetic streams on a disposable server.

[Architecture](docs/architecture.md) · [Example preferences](docs/config.example.toml) ·
[Testing](docs/testing.md) · [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
