# Volume Scout

**One app is barely audible, but the mixer says 100%?** Volume Scout shows
the playback gain that PipeWire applies separately from the channel sliders.
It can also find saved gains after an app has stopped playing, even if you
opened Volume Scout after the sound ended.

For example, a short alert can finish with both channels at 100% and a gain
of `0.25`. If WirePlumber saves that value, the next alert may start at a
quarter of the signal amplitude. For supported profiles, you can reset that
gain before the next alert without turning up your speakers.

## Try it

Volume Scout follows your desktop language at startup. The panel is available
in English and French. It runs on a PipeWire desktop with WirePlumber 0.5. Once the
[dependencies](docs/installation.md) are installed, run this from the
repository root as your regular user.

```sh
make translations
python3 audio/gains.py
```

Use **Reset to 1** (**Remettre à 1**) only when you want unity gain. A low gain can be
intentional, and a reset can make playback louder. The panel works without
Codex or a background extension.

- [Install dependencies and add a desktop launcher](docs/installation.md)
- [Read the panel, reset gain and manage local history](docs/usage.md)

## Optional Codex protection

The [WirePlumber configuration](audio/90-codex-gain.conf) and
[Lua hook](audio/codex-gain.lua) run inside WirePlumber, even with the panel
closed. They reset matching Codex playback streams to **1 on opening**.
This can override an intentional lower gain. The panel never installs them.
Read the [scope, shared-profile risks and removal instructions](docs/protection.md)
before using them.

## Development

The [Rust preview](docs/architecture.md#rust-preview) can request unity gain
for a selected live stream or an eligible saved stereo profile. It shares
local history with Python. Close one panel before opening the other.
Run [`tools/check parity`](docs/testing.md#rust-parity) for the GTK actions,
history and return to Python, `tools/check panel`
for observation alone and [`tools/check correction`](docs/testing.md#rust-manual-correction)
to exercise the button on private synthetic streams.
Python remains the reference and the desktop launcher is unchanged.

- [TOML preferences for the standalone Rust library](docs/configuration.md)
- [How the panel works](docs/architecture.md)
- [Run the tests and reproduce the failure](docs/testing.md)
- [Compare the experimental Rust client with Python on a disposable audio server](docs/testing.md#experimental-rust-audio-probe)
- [Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
