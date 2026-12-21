# Working on Volume Scout

Read [the architecture](docs/architecture.md) for how the panel identifies
streams and saved profiles. Follow [the contributor guide](CONTRIBUTING.md)
and update the relevant public guides when behavior changes. Write public
documentation in English. The prototype UI is in French.

## Boundaries

- The panel in `audio/gains.py` runs independently of the optional WirePlumber
  rule. Keep the existing desktop ID, profile identifiers and history readable
  across upgrades. A checkout is separate from any installed copies.
- Keep playback gain (`Props.volume`) separate from channel levels and mute.
  A low gain may be deliberate. Preserve routing, device settings, microphones,
  other streams and intentional ducking. Never broaden the fixed Codex target
  to every application by default.
- Distinguish live streams, saved profiles and last observations. Recheck
  identity at write time. A profile key can be shared. Forgetting an entry
  hides it until a new live stream appears and leaves WirePlumber state intact.
- Use disposable audio servers and synthetic streams for testing. Do not
  install hooks, restart the desktop audio session or change a user's settings
  as part of a build or test. Keep personal paths, desktop state, captures,
  private logs and the external dictation helper out of the repository.

## Checks

Run `python3 -B -m unittest discover -s audio -v` from the repository root.
For panel or protection changes, follow [the integration checks](docs/testing.md).
Report which scenarios ran and any missing prerequisites. Keep the unprotected
control separate from passing tests. Verify gain, mute and channels on the
reopened stream and the unaffected client when changing the hook.
