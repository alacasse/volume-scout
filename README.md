# Volume Scout

A playback stream can have both channels at 100% and still have a gain
of `0.25`. PipeWire's `Props.volume` scales the signal separately from
channel levels and mute. WirePlumber may also remember a different gain
for the next opening.

Volume Scout is a set of Rust libraries for tracking these values by
application. Supply files and ordered events yourself, or use the native
backend to observe a PipeWire connection. The libraries never change
playback. There is no desktop application or active protection rule.

| Package | Use it to |
| --- | --- |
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
