# Contributing to Volume Scout

For the panel, start with the [Rust and Python boundary](docs/architecture.md#panel-data-flow).
For audio and stored data, see the [code map](README.md#code-map).
Keep opening lifetimes, measurement validation and
inventory state in [audio-engine](audio-engine/src/lib.rs). Keep PipeWire
subscriptions, decoding and synchronization in [audio-pipewire](audio-pipewire/src/lib.rs).
Neither library depends on Volume Scout. Keep catalog decisions in [core](core/src/lib.rs),
TOML and safe saves in [config](config/src/lib.rs), and read-only adapters
in [observer](observer/src/lib.rs). The product [session](native/src/lib.rs)
owns the catalog and orders audio and profile replies. Keep panel data
and actions in the [Rust backend](panel/src/main.rs). Put widgets,
layout, drawing, theme rules and interaction state in the
[Python frontend](panel/frontend). Match the [wire format](panel/frontend/wire.py)
to the Rust types in
[panel-contract](panel-contract/src/lib.rs). Keep GTK out of the backend
and user data files, the application catalog and PipeWire out of the UI. Keep
capture limits, the private file format and offline queries in
[cli](cli/README.md). The [skill](skills/volume-scout-diagnose/SKILL.md)
guides consent, reproduction and evidence selection. Use the CLI for
validation and comparison. Never parse raw captures in the skill.
Each Rust package owns its manifest and lockfile. There is no root package
or Cargo workspace.

## Release preparation

The [source installer](README.md#install-on-linux) builds the Rust panel
and CLI and installs the Python frontend, translations and diagnostic
skill together. A source install does not establish binary package support.

| Area | Work to verify before recommending a release |
| --- | --- |
| Quality | Check stop requests during discovery and validate offline capture boundaries against the [CLI contract](cli/README.md). Include every package and the frontend in CI. |
| First use | Give actionable guidance when offline or idle. Make the installed skill discoverable from the panel, including after first use. |
| Distribution | Build and test Fedora RPM and Ubuntu DEB packages in GitHub Actions. Exercise the same DEB on Debian and Linux Mint before claiming support. Verify source instructions on Arch Linux. |
| Guided diagnosis | Review the skill’s permission prompts. In an [interactive trial](docs/testing.md#check-a-diagnosis-end-to-end), verify that an explicit diagnosis request covers routine observation and analysis without repeated approval. Check readiness, cancellation and requests to expand the scope. |
| Documentation | Show a volume change, a quick demo and both investigation paths. Check the instructions from a clean system. |
| Release | [Verify the candidate](docs/testing.md#verify-a-commit), test upgrades and removal, and identify the exact artifacts and versions tested in the release notes. |

Keep packaging separate from publication. Distribute the tested files
through GitHub Releases for manual updates. Report verified platforms
and remaining gaps with the revision and test results.

## Check a change

Run the [package checks](docs/testing.md) from the repository root. Update
[tools/check](tools/check) for new inputs, dependencies or test cases.
The [installer](install.py) also uses its `FRONTEND` inventory to select
the Python modules and assets to ship.
Keep the [preferences guide](docs/configuration.md) and its
[tested example](docs/config.example.toml) in sync. Write public guides
and code in English. See also [AGENTS.md](AGENTS.md).

Reproduce issues with synthetic events and temporary files. Include
the package, the smallest failing sequence, expected and actual results,
and checks run or skipped. For playback issues, include the order of
openings, measurements and closures. Report gain, channels and mute
separately. Omit personal paths, real history, captures and desktop state.
Never access a user's audio session or change settings to run a check.

Keep `tools/check all` independent of PipeWire headers and services.
Run `tools/check audio-pipewire` and `tools/check native` for backend changes,
`tools/check cli` for diagnosis and `tools/check panel-contract`,
`tools/check panel` and `tools/check ui` for the desktop client.
These targeted checks include local edits. To reproduce [CI](.github/workflows/ci.yml),
[verify a clean export of the commit](docs/testing.md#verify-a-commit) and run
`tools/check ci` there. It checks every Rust package, the headless frontend
and simulated installation.

Check both clients against the [same synthetic readings](docs/observation-example.md)
when changing [comparison rules](observer/src/comparison.rs). A successful
offline query does not prove a client saw readiness in time to guide
a reproduction. Use the [diagnosis bench](docs/diagnosis-bench.md)
to check that exchange. Report the [interactive trial](docs/testing.md#check-a-diagnosis-end-to-end)
separately from automated checks.
Register Rust tests in [tools/check](tools/check). List Python tests in
[the frontend runner](bench/frontend.py) under `HEADLESS` or `GRAPHICAL`.
Keep `bench::integrated` ignored, Rust hooks under `#[cfg(test)]` and GTK
instrumentation in [the external driver](bench/gtk.py). Run the graphical
tests only in the [isolated GTK bench](docs/testing.md#integrated-gtk-panel).
Keep the protocol for the
[bench client](native/examples/scout-bench.rs) in the example. The
[Python driver](bench/run.py) checks its output against independent graph
and file evidence. Run it only through the [isolated bench](docs/testing.md#isolated-pipewire-bench).
If isolation fails, stop the test.
Keep injected profile fixtures separate from the
[private WirePlumber check](docs/testing.md#private-wireplumber-persistence),
which runs without the product.

## Add a panel translation

English is the source language. The launcher and the language selector
share [one inventory](panel/po/LINGUAS.json). Adding a translation takes
only resource changes.

1. Add an entry with a stable locale `id` and a `name` written in that
   language. The panel saves the ID, so keep it stable across releases.
2. Under `panel/po/<id>/`, supply `panel-ui.po` for widgets and
   `panel-rust.po` for backend messages. Use the [French catalogs](panel/po/fr) as
   examples. Set the language and plural rules for the new locale.
   Translate complete messages, including diagnostics and accessible
   names. Preserve named placeholders and message contexts.
3. Check that `tools/check list` includes both files, rebuild the panel
   and run `tools/check panel` and `tools/check ui`. In the [isolated GTK bench](docs/testing.md#integrated-gtk-panel),
   check a selection across two launches with disposable settings,
   including both a widget and a Rust diagnostic.

The [catalog compiler](tools/compile-catalogs.py) builds the backend
messages with Python and GNU gettext. The [frontend](panel/frontend/i18n.py)
loads the selected widget translation into memory at startup using
`/usr/bin/msgfmt` and Python gettext. Keep both PO files installed. The launcher
uses them to check which translations are available when a window opens.
Keep decisions about data in typed fields, so translating a label cannot
change how a reading is interpreted.

## Recognize a playback

Use `Catalog::new` for identities already recognized by a caller, or
`Catalog::with_criteria` to match audio properties. An application can
group several identities. Each identity can have several open playbacks.

- `Criteria::new` requires at least one of `app_id`, `name` and `binary`.
  All supplied properties must be nonempty and match exactly, including
  case. An asterisk is literal. Unspecified properties are ignored.
- `Criteria::suggest` prefers a known distinct ID, otherwise the available
  name and binary together. Use `AppIdScope::SharedOrUnknown` unless
  independent evidence establishes exclusivity. Even a single open
  playback can share its ID with another application.
- The Codex signature takes precedence in suggestions. Only with the name
  `Chromium` are `ChatGPT` and `ChatGPT (deleted)` equivalent binaries.
  An explicit ID requirement still applies. The profile key
  `local.codex.playback` alone is insufficient.
- Use `matching_identities` for direct candidates and `resolve` for a
  nonmutating attribution decision. Only `Ok(Some(id))` assigns a member.
  This does not identify who changed the volume.
  A criterion consisting solely of the historical Codex profile ID or a
  match with a possible competing identity can yield `Recognition::Unconfirmed`.
  Only `Recognition::Unique` yields an ID via `attributed_identity()`.
  Two matching identities are ambiguous, even in the same group or if
  one is more specific. A name alone cannot establish the sender.

Keep software-specific recognition in the [compiled additions](core/src/compatibility.rs).
The [Codex signature](core/src/compatibility/codex.rs) participates in
matching, suggestions, preference validation and history visibility.
Register additions together. Check overlap against existing criteria,
including incomplete observations. Preserve the meaning of existing
criteria and profile keys.

Use `catalog.discover(label, properties, scope)` to reuse a member or
add a new application with default settings. Missing evidence for a
competing match can block discovery, even within a single group.
When suggested criteria overlap on shared fields, discovery tries all
observed properties together and rejects unresolved overlaps. Keep the
opening unattributed on error and retry as more evidence arrives.
Discovery alone leaves activity unchanged.

## Supply observations

Prefer the [ordered tracker](docs/architecture.md#ordered-playback-events)
for event sequences. For direct connections, follow the
[graph contract](docs/architecture.md#direct-playback-connections).
Send graph facts through the same ordered tracker. Scope a link observation
failure to a playback node only when the source is established. Check
coverage for each opening before comparing its links. Never use a global
port address as a persistent identifier or treat an incomplete graph
as an empty one.

For a single reading, use
`PlaybackObservation::new(id, identity.as_ref(), &levels)`. Its
`properties` contain raw evidence for discovery with
`PlaybackObservation::APP_ID_SCOPE`. The playback starts unattributed.
Check `invalid_levels` for malformed values or inconsistent channel counts.
Gain and channel levels must be finite and nonnegative. A channel vector
must have 1 to 64 entries and match the map length when supplied. Invalid
gain and invalid channels are discarded independently. Channels keep
backend order. The map stays in the original `Levels`. Validate software
channels separately against the same map. Preserve a valid ceiling even
when the gain is missing. A node state update is not a measurement.

When managing openings directly, keep one `PlaybackIds` per catalog. Use
`id_for(stream)` on each reading, `release(stream)` on close and `clear()`
on disconnect. Exhaustion returns `None` for a new opening. Never recycle
an ID. Pass complete snapshots to `replace_playbacks`. Use `None` for
lost visibility and `Some(vec![])` for a confirmed empty inventory.
Use `record_live` for a member's last gain and last mixing ceiling;
each follows its own most recent valid observation. Preserve the
original reception number across delayed attribution and reconnects.

For direct catalog updates, pass all visible entries in order to
`replace_history`. An empty, repeated or NUL-containing key rejects the
update. Apply startup exclusions with `restrict_profiles` and supply
complete or partial scans to `update_profiles`. Reserve
`ProfileScope::Dedicated` for independently established ownership.

## Edit preferences and groups

Use `applications()` for the full catalog and `active_or_favorite()` for
a filtered view. With unknown activity, only favorites qualify. To save
a star, [preview the edit](panel/src/favorites.rs) with `preview_favorite`,
save the snapshot and call `set_favorite` only after the save succeeds.
Serialize these steps so the catalog cannot change between them.

Capture each application's `membership` before presenting a group edit.
If membership changes, even temporarily, refresh the selection and
preview again. Playback updates and star changes leave membership valid.

- Call `preview_group(identity, source, destination)`, then `group(preview)`.
  The destination is starred if either application was starred. A nonempty
  source keeps its ID and star. An empty source disappears.
- Call `preview_separation(identity, source)`, then `separate(preview, favorite)`.
  The new application gets its own star choice. The remaining application
  keeps its ID and star. A sole member cannot be separated.

In both cases, open playbacks move with their identity. Customizing a
discovery by starring, renaming or grouping it assigns a persistent key.
Removing the star keeps the key. `export_preferences()` includes only
keyed applications. Preserve member order, labels and recognition criteria.
Export requires criteria for every saved member. Use `validation_errors()`
for all independent diagnostics. Validation, export and restoration are atomic.

After `Catalog::from_preferences`, discard old handles and selections,
supply history and profiles again and rediscover open playbacks.
Persistent keys identify applications across saves, never openings.
