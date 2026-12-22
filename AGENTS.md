# Working on Volume Scout

Read the [architecture](docs/architecture.md) and [contributor guide](CONTRIBUTING.md).
Write code and public documentation in English. Update the relevant guides
when behavior changes.

## Boundaries

- Keep the three Rust packages independently buildable with their own
  lockfiles. Keep the catalog in `core/` free of I/O and dependencies.
  Put TOML persistence in `config/` and read-only file and event adapters
  in `observer/`. Keep checks independent of GTK and audio services.
- Preserve the distinction between current playback, last live measurement,
  saved profile, history and requested gain. A missing gain is unknown.
  Zero is valid. Keep `Props.volume` separate from mute and channel levels.
- Preserve profile keys and readable history across changes. A shared key
  cannot identify a sender. Keep uncertain openings unattributed and
  incomplete inventories unknown. Respect forgotten keys on profile reads.
- Protection is opt-in. A target expresses a preference. It grants no
  permission to change audio. A low gain or temporary ducking may be
  deliberate. Preserve routing, devices, microphones and unrelated streams.
- Use synthetic events and disposable files. Never access desktop audio,
  install hooks, restart services or change user settings during checks.
  Keep personal paths, captures, private logs and local state out of Git.

## Checks

Run `tools/check list`, `tools/check core`, `tools/check config` and
`tools/check observer` from the repository root. Follow the
[testing guide](docs/testing.md) for prerequisites and clean exports.
Report which checks ran, any missing prerequisites and any skipped scenarios.
