# Contributing to Volume Scout

Read the [architecture](docs/architecture.md) for the data flow from files
and playback events. Keep opening lifetimes, measurement validation and
inventory state in [audio-engine](audio-engine/src/lib.rs). Keep PipeWire
subscriptions, decoding and synchronization in [audio-pipewire](audio-pipewire/src/lib.rs).
Neither library depends on Volume Scout. Keep catalog decisions in [core](core/src/lib.rs),
TOML and safe saves in [config](config/src/lib.rs), and read-only adapters
in [observer](observer/src/lib.rs). The product [session](native/src/lib.rs)
owns the catalog and orders audio and profile replies. Keep the GTK
presentation and client actions in [panel](panel/src/main.rs). Keep
capture limits, the private file format and offline queries in
[cli](cli/README.md). The [skill](skills/volume-scout-diagnose/SKILL.md)
guides a user through diagnosis. It neither parses raw captures nor
requires the desktop client. Each package
owns its manifest and lockfile. There is no root package or Cargo workspace.

## Check a change

Run the [package checks](docs/testing.md) from the repository root. Update
[tools/check](tools/check) for new inputs, dependencies or test cases.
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
`tools/check cli` for diagnosis and `tools/check panel` for the desktop
client. Check both clients against the [same synthetic readings](docs/observation-example.md)
when changing [comparison rules](observer/src/comparison.rs). A successful
offline query does not prove a client saw readiness in time to guide
a reproduction. Use the [diagnosis bench](docs/diagnosis-bench.md)
to check that exchange. Keep `bench::integrated`
ignored and its hooks under `#[cfg(test)]`. Only the
[isolated GTK bench](docs/testing.md#integrated-gtk-panel) may run it.
Keep the protocol for the
[bench client](native/examples/scout-bench.rs) in the example. The
[Python driver](bench/run.py) checks its output against independent graph
and file evidence. Run it only through the [isolated bench](docs/testing.md#isolated-pipewire-bench).
If isolation fails, stop the test.
Keep injected profile fixtures separate from the
[private WirePlumber check](docs/testing.md#private-wireplumber-persistence),
which runs without the product.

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
  match with a possible excluded sibling can yield `Recognition::Unconfirmed`.
  Only `Recognition::Unique` yields an ID via `attributed_identity()`.
  Two matching identities are ambiguous, even in the same group or if
  one is more specific. A name alone cannot establish the sender.

Keep software-specific recognition in the [compiled additions](core/src/compatibility.rs).
The [Codex signature](core/src/compatibility/codex.rs) participates in
matching, suggestions, preference validation and history visibility.
Register additions together. Check overlap against existing criteria,
including exclusions and incomplete observations. Changing incident
detection must not change how existing criteria or profile keys are read.

Use `catalog.discover(label, properties, scope)` to reuse a member or
add a new application with default settings. Missing evidence for a
competing match can block discovery, including for an excluded sibling.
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
a filtered view. Use `checked_applications()` for protection choices even
when members are inactive or excluded. Favoriting has no effect on
protection.

Capture each application's `membership` before presenting an edit.
Membership, protection or suspension changes invalidate the selection
even if the old values return. Refresh stale choices before retrying.

- `set_protection`, `set_custom_gain` and `set_inheritance` control separate
  choices. Unchecking preserves gains and exclusions. `requested_gain`
  reflects a member's request even while `set_suspended(true)` makes
  `targets()` empty.
- Use `preview_group` to compare `current_request()` with `request_after`
  for both `Inherit` and `Exclude`. Pass the preview and choice to `group`.
  The destination keeps its settings and either application's favorite
  flag. A nonempty source retains its own settings.
- Use `preview_separation` and `suggested_protection()` before `separate`.
  Choose a favorite flag and either `KeepRequest` or `Disable`. Both carry
  over the current group's gain. The separated member inherits, starting
  unchecked if previously excluded or unchecked.

A discovery gets a persistent key on customization, including a rename
or grouping. Returning to defaults keeps it. Suspension alone creates
no keys. `export_preferences()` snapshots only keyed applications and
global suspension. Preserve member order, labels, criteria and inheritance.
Export requires criteria and gains in the range 0 through 1, even though
in-memory custom gains can be larger. Use `validation_errors()` for all
independent diagnostics. Validation, export and restoration are atomic.

After `Catalog::from_preferences`, discard old handles and selections,
supply history and profiles again and rediscover open playbacks.
Persistent keys identify applications across saves, never openings.
