# Volume Scout

A playback stream can have both channels at 100% and still have a gain
of `0.25`. PipeWire's `Props.volume` scales the signal separately from
channel levels and mute. WirePlumber may also remember a different gain
for the next opening.

Volume Scout is a set of Rust libraries for tracking these values by
application. Callers supply files and ordered playback events. There is
no desktop application, native audio backend or active protection rule
in this repository. The libraries never connect to an audio server or
change playback.

| Package | Use it to |
| --- | --- |
| [`volume-scout-core`](core/src/lib.rs) | Recognize applications, group identities and track playbacks, favorites and requested gains in memory. |
| [`volume-scout-config`](config/src/lib.rs) | Load, validate and explicitly save [TOML preferences](docs/configuration.md). |
| [`volume-scout-observer`](observer/src/lib.rs) | Read history and saved profiles and feed playback events to the catalog. |

## Try the catalog

With Python 3, a Rust 2024 toolchain, rustfmt, Clippy and a linker, run
the offline catalog checks from the repository root.

```sh
tools/check core
```

Each package has its own Cargo manifest and lockfile. For an example of
using all three, see the [profile tests](observer/tests/profiles.rs).
They show how a saved gain can change while the live readings, history
and requested gain stay the same. No GTK or audio session is required.

[Architecture](docs/architecture.md) · [Example preferences](docs/config.example.toml) ·
[Testing](docs/testing.md) · [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
