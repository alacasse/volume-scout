# Working on Volume Scout

The panel has two processes. **Rust** owns observation, state, persistence
and action validation. **Python** owns GTK 4, libadwaita and interaction.
The diagnostic CLI works independently with its own observation session.

## Start with the affected path

| Change | Read first |
| --- | --- |
| Widgets, layout, focus, theme | [Python frontend](panel/frontend/window.py) and [panel behavior](docs/architecture.md#using-the-panel) |
| Panel actions or data | [Rust backend](panel/src/backend.rs) and [data flow](docs/architecture.md#panel-data-flow). Keep [Rust types](panel-contract/src/lib.rs) and [Python decoding](panel/frontend/wire.py) in sync. |
| Playback, profiles, history | [Package map](README.md#code-map) and [event ordering](docs/architecture.md#ordered-playback-events) |
| Guided diagnosis | [CLI contract](cli/README.md), [skill](skills/volume-scout-diagnose/SKILL.md) and [diagnosis guide](docs/diagnosis.md) |
| Installation or release | [Installer](install.py), [installation checks](docs/testing.md#installation-checks) and [release preparation](CONTRIBUTING.md#release-preparation) |

Use the relevant sections of the [architecture](docs/architecture.md)
and [contributor guide](CONTRIBUTING.md). Write code and public docs in
English. Update the affected guides when behavior changes.

## Boundaries

- Keep Rust packages independently buildable with their own
  lockfiles. Keep the catalog in `core/` free of I/O and dependencies.
  Put TOML persistence in `config/` and read-only file and event adapters
  in `observer/`. Keep checks independent of GTK and audio services.
- Preserve the distinction between current playback, last live measurement,
  saved profile and history. A missing gain is unknown.
  Zero is valid. Keep `Props.volume` separate from mute and channel levels.
- Preserve profile keys and readable history across changes. A shared key
  cannot identify a sender. Keep uncertain openings unattributed and
  incomplete inventories unknown. Respect forgotten keys on profile reads.
- Keep inspection and diagnosis read-only with respect to audio. A low
  gain or temporary ducking may be deliberate. Preserve routing, devices,
  microphones and unrelated streams.
- Use synthetic events and disposable files. Never access desktop audio,
  install hooks, restart services or change user settings during checks.
  Keep personal paths, captures, private logs and local state out of Git.

## Checks

From the repository root run `tools/check list`, `tools/check audio-engine`,
`tools/check core`, `tools/check config` and `tools/check observer`.
Add the [checks for the
affected components](CONTRIBUTING.md#check-a-change). `tools/check all`
covers only four packages. `tools/check ui` is headless. Use the
[isolated bench](docs/testing.md#integrated-gtk-panel) for GTK tests.
Follow the [clean export procedure](docs/testing.md#verify-a-commit).
Report checks run, missing prerequisites and skipped scenarios.
