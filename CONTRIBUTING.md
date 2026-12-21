# Contributing to Volume Scout

Start with the [installation guide](docs/installation.md) and the
[description of stream identity and saved state](docs/architecture.md).
The panel runs independently of the optional [Codex rule](docs/protection.md).
You can develop and test the panel without installing the rule.

## Reproduce a problem

Include your distribution, PipeWire and WirePlumber versions, whether the
rule was enabled, what you expected and what happened. Say whether the
stream was still open, had closed or had just reopened. Distinguish the
observed gain from the intended value. Mention mute and channel levels
when relevant.

Please share only the relevant, anonymized values. Full audio graph dumps,
history files and screenshots can reveal other applications and local paths.

## Check a change

From the public root, run the checks below as a regular user. The
[testing guide](docs/testing.md#public-checks) lists the Fedora SDK,
Rust tools, Python GI libraries, gettext, locales and Bubblewrap requirements.
Nothing needs to be installed in your desktop audio session.

```sh
tools/check list
tools/check static
tools/check rust
tools/check panel
tools/check correction
tools/check parity
tools/check control
tools/check audio
tools/check interrupted
```

Check the file list against your proposed change. Update the explicit list
in [tools/check](tools/check) for new inputs. Run the checks again from a
clean export before sharing results. Expect 15 Python tests, 13 Rust probe
tests and 39 Rust application tests. Each successful check after `list`
ends with an `OK` line.
Report the uncorrected **0.25** observation separately from the audio
comparisons. A missing prerequisite or refused namespace leaves the
affected check incomplete. Keep isolation enabled when troubleshooting.

For detector changes, also run the separate [diskless VM check](docs/testing.md#normal-dictation-detector).
The GTK bench simulates detector results. Never run the ignored detector test
directly on the host.

Check that channel levels, mute and unrelated streams are preserved. Describe
the observable change and the scenarios you ran in your pull request.
Mention any skipped checks and update affected guides. Contributors using
coding agents can also consult [AGENTS.md](AGENTS.md).

The root Cargo package builds the GTK preview. Keep its lockfile
and tests separate from `rust-probe/`. Use `SCOUT_NO_RULE=1 tools/check audio` to exercise the Python panel with an explicit synthetic Codex ID and no rule. The [Rust panel check](docs/testing.md#read-only-rust-panel)
uses a private bus and display because both panels share `local.GainsAudio`.
Never run the integration drivers directly on your desktop.

## Translate the panel

Wrap complete English UI messages in `tr(...)` in `audio/gains.py` or `src/ui.rs`. Keep
named placeholders such as `{serial}` in the translation. Edit
[`po/fr.po`](po/fr.po) or add a `po/<language>.po` catalog. Translate the
launcher comment and keywords separately in the [desktop template](audio/local.GainsAudio.desktop.in).
Keep the name Volume Scout and the desktop ID unchanged. Rebuild with
`make translations` and follow the [language checks](docs/testing.md#history-and-localization).
