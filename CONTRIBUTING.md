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
tools/check core
tools/check config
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
clean export before sharing results. Expect 15 Python tests, 59 Rust core
tests, 19 configuration tests, 13 Rust probe tests and 73 Rust application
tests. Each successful check after `list` ends with an `OK` line.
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

### In-memory catalog

For the standalone [library](core/src/lib.rs), run `tools/check list` and
`tools/check core`. Exercise the public API in the [catalog](core/tests/catalog.rs),
[discovery](core/tests/discovery.rs), [live readings](core/tests/live.rs),
[recognition](core/tests/recognition.rs), [grouping](core/tests/grouping.rs),
[profiles](core/tests/profiles.rs),
[protection](core/tests/protection.rs), [preferences](core/tests/preferences.rs)
and [validation](core/tests/validation.rs) tests. The library uses only the
Rust standard library. It never connects to a panel or audio server,
accesses files or loads rules.

#### Recognize a playback

Use `Catalog::new` for sources already recognized by the caller. To match
raw audio properties, use `Catalog::with_criteria` with an ID, display
label and `Criteria` per identity. Keep inactive and excluded sources in
the catalog. Read the original requirements with `catalog.criteria(id)`
and `Criteria::properties`.

- `Criteria::new` requires at least one of `app_id`, `name` and `binary`.
  Every supplied value must be nonempty. Every requirement must match
  exactly, including case. Missing required properties fail the match.
  Unspecified properties are ignored and `*` is literal.
- `Criteria::suggest` prefers an application ID only when the caller knows
  it is distinct. Use `AppIdScope::SharedOrUnknown` for a game and launcher
  sharing an ID. The suggestion keeps the available audio name and binary
  together. Empty observations are ignored. The absence of another open
  playback cannot establish that an ID is distinct.
- The Codex signature takes precedence in suggestions. The two binary
  values `ChatGPT` and `ChatGPT (deleted)` are equivalent only when the
  criteria also require the name `Chromium`. An explicit ID requirement still
  applies. The dedicated profile ID `local.codex.playback` alone never
  supplies a suggestion.

Call `catalog.recognize(properties)` per opening. Two matching identities
give `Ambiguous` even in one group or when one match is more specific.
Only `Unique` returns an `IdentityId` through `attributed_identity()`.
`NoMatch`, `NameOnly` and `Ambiguous` leave `Playback::identity` unset.
Submit the complete snapshot with `replace_playbacks`. A profile, role,
PID or display title cannot establish the source. Neither recognition
nor a protection request authorizes an audio write.

#### Add history and discover new applications

After restoring preferences, call `catalog.replace_history(&visible)` with
the complete ordered list of visible `HistoryEntry` values. The caller
filters forgotten keys and supplies the stored title, optional gain and
optional mute. Use `HistoryKey::AppId(value, scope)` for `application.id` and
`HistoryKey::AppName` for `application.name`. Read the entries through
`catalog.history()`. A repeated, empty or NUL-containing key rejects the
whole update. Replacing history leaves applications and playbacks intact.

Use `catalog.entries()` for the combined list. Each application appears
once with historical records tagged by member. All unlinked records follow
as `HistoryOnly` rows in history order. Only supply `AppIdScope::Distinct`
when independent evidence establishes the ID's scope. The stored key does
not provide this evidence. A link requires that ID alone to resolve to a
single member. Links are recalculated after discovery and grouping.

For each opening, call `catalog.discover(label, properties, scope)` to
reuse a recognized member or add a new application. Use the returned
identity in the next complete playback snapshot. Discovery itself never
changes activity. A label is used only at creation. To star the discovery,
find its member in `applications()` and pass the application's ID to
`set_favorite`. It will survive preference export and restoration.

- An excluded member keeps its identity and exclusion. Missing properties
  that could complete a competing partial match block attribution. Within
  the same group, check every other member even if its fields are missing.
- A new application requires a suggestion stronger than a name. When
  criteria share a field and could match the same opening, discovery tries
  all nonempty observed properties together. If these still overlap, it
  refuses the addition. A binary alone cannot replace a requirement for
  that binary and a specific name.
- Different applications can use independent fields. A radio player known
  by ID can coexist with a game known by binary. An opening matching both
  is ambiguous.
- On either discovery error, keep the playback with no identity. Retry
  with more evidence. No existing criteria, choices or handles change.

#### Edit preferences and groups

Capture each application's `membership` when showing a choice. Changes to
members, protection settings or global suspension invalidate that selection
even if the old values return. Refresh the affected applications after an
edit. On a stale selection, show the updated choices before trying again.
Playback and favorite updates leave the selection valid.

- Use `set_protection` to check an application and `set_custom_gain` to
  choose a finite, nonnegative value or restore the default of 1 with
  `None`. Each setting is independent. Use `set_inheritance` to exclude a
  member or let it inherit again. Unchecking preserves gains and exclusions.
- Read `checked_applications()` regardless of activity or favorites. For
  each member, `app.protection.requested_gain(member.inheritance)` gives
  the request even during suspension. Check `suspended()` separately.
  `set_suspended(true)` leaves `targets()` empty. Resuming with `false`
  exposes the current identity and gain pairs. No measurement changes.
- Pass the identity and both memberships to `preview_group`. Show
  `current_request()` and `request_after` for both `Inherit` and `Exclude`,
  including during suspension. Pass the preview and explicit choice to
  `group`. The destination retains its ID and protection settings and
  keeps either star. A nonempty source retains its ID, star and preferences.
  The first remaining identity supplies its label unless explicitly renamed.
- Use `preview_separation` to offer `suggested_protection()`. Pass the
  preview, a favorite choice and `KeepRequest` or `Disable` to `separate`.
  Both choices carry over the current group's gain preference. The new
  application starts unchecked if the identity was excluded or the group
  was unchecked. Its single member inherits. Earlier settings from before
  grouping never return.

Both moves return the application receiving the identity. Read
`applications()` for the full result.

#### Transfer preferences in memory

Use `catalog.export_preferences()` for an owned snapshot of global suspension
and customized applications. Keep editing the catalog. A snapshot is detached
and contains no activity, measurements, profiles, revisions or local handles.

- A discovery gets an `Application.key` on its first favorite, protection,
  gain or inheritance change, explicit rename or grouping. Suspension alone
  leaves discoveries untouched. Returning to defaults retains the key.
  Keys such as `skyrim` and `skyrim-2` distinguish equal titles. Use
  `catalog.rename(id, label)` to override the display label. Renaming and
  moving members preserve each surviving application's key. Separation
  creates a new application with its own key.
- Construct `Preferences` with a list of `ApplicationPreference` values.
  Preserve member order, each `MemberPreference` label, inheritance and
  exact `Criteria`. Use `Criteria::new` to check required properties.
  An application label of `None` follows the first member. A custom gain
  of `Some(1.0)` remains explicit even when protection is off.
- Use `validation_errors()` on the snapshot for all independent diagnostics.
  Application and member positions start at zero. Duplicates point back to
  the first occurrence. `validate()`, export and restoration return the first
  error and never provide partial results. Export positions count only
  applications with a key, in `applications()` order. A customized source
  without criteria fails export with its key and local identity.
- Keys must be unique and nonblank. Each group needs at least one member.
  Repeated requirements (including equivalent Codex binaries) and the
  dedicated Codex profile ID alone are invalid. Distinct requirements can
  still overlap. Desired gains must be finite and within 0 through 1 for
  transfer. Larger nonnegative finite choices remain usable in memory.
  Measurements are unaffected.

Pass the snapshot to `Catalog::from_preferences`. Activity starts unknown.
Members remain available even without an open playback. Discard old handles
and selections, read the new applications and recognize each opening again.
Caller-assigned identity numbers are local and may overlap another catalog's
numbers. A persistent key never identifies a playback.

### Preferences file

Use `tools/check config` for the standalone [TOML adapter](config/src/lib.rs).
Keep the [public contract](docs/configuration.md) and the
[tested example](docs/config.example.toml) in sync. Test through the public
API with disposable paths. Keep file handling and TOML dependencies outside
the catalog. Run `tools/check core` independently.

### History file

Use `volume_scout::load_history(path, &mut catalog)` to load the existing
JSON file. Pass an explicit `&Path`. The [root adapter](src/storage.rs)
reuses the panel reader and calls `Catalog::replace_history` once with
the visible entries in file order. A missing file clears only history.
On error the previous catalog stays intact. The adapter never writes the file.

Keep JSON and file handling in the root package. It depends on `core/`
and requires the panel SDK to build. Run `cargo test --locked --test history`
for the [four file tests](tests/history.rs) and `tools/check rust` for the
full application and probe checks. Use synthetic files in temporary directories.

### Catalog startup

Call `volume_scout::load_catalog(config_path, history_path)` with two explicit
file paths. Inspect both results on [Startup](src/startup.rs). Keep the
loaded `Config` on success. On `LoadError::BlockManagedCorrections`, follow
the [client responsibilities](docs/configuration.md#client-responsibilities)
even when history also failed. Run `cargo test --locked --test startup`
for the [read-only startup cases](tests/startup.rs).

### Read saved profiles

Use the catalog returned by `load_catalog`. Startup takes visible history and
forgotten keys from one read. Check `catalog.profile_masks()` for a known set
(possibly empty) or `None` on failure. The standalone `load_history` API still
replaces only visible history. Never derive masks from missing history rows.

Pass an explicit path and the same `&mut catalog` to
`volume_scout::load_profiles`. Keep its [report](src/profiles.rs) for
diagnostics. Inspect I/O errors separately. Read `catalog.profile_status()`
and iterate `catalog.profiles()` for visible profiles and optional member IDs.
Neither the raw report nor `partial_profiles()` filters forgotten keys.
Run `cargo test --locked --test profiles` for the [file cases](tests/profiles.rs).

For in-memory use, call `restrict_profiles` with the startup exclusions and
`update_profiles` with a complete or partial `ProfileScan`. Supply
`ProfileScope::Dedicated` only with independent evidence. An excluded member
still participates in resolution. A link does not change its protection.

### Translate a playback

Keep one `volume_scout::PlaybackIds` per catalog. Call `id_for(stream)` for
each reading, `release(stream)` on close and `clear()` on disconnect. An
exhausted allocator returns `None` for new openings. Never restart it while
the catalog survives.

Use `PlaybackObservation::new(id, identity.as_ref(), &levels)` in the root
package. Pass its `properties` to the catalog, with
`PlaybackObservation::APP_ID_SCOPE` for discovery. Only the catalog can
provide the identity to assign to `playback.identity`. Check `invalid_levels`
for backend errors, invalid values or inconsistent channel counts. A bad
gain or channel vector becomes unknown independently of other measurements.
Run `cargo test --locked --test observation` for the public adapter cases.

### Follow ordered playback events

Create one [LivePlaybacks](src/live.rs) with
`LivePlaybacks::new(&mut startup.catalog, epoch)`. Pass that same catalog
to `audio_event(&mut startup.catalog, epoch, &event)` in backend order.
Use the producing epoch even for events without a stream ID. On reconnect
call `reconnect(&mut startup.catalog, new_epoch)` with a higher epoch.
Keep the tracker, including its playback allocator, across connections.

Feed the audio owner's events before presentation coalescing. Include the
reserved player's identity announcement so its pending opening can be
removed. Forward `Gap` only for stream inventory loss. A failed profile
read stays on the profile path, even when the panel uses the same event
name for both failures. Profile scans have no effect here.

An accepted identification clears only the mask matching `Identity.app`.
No reading or catalog member is required. Keep `unmask_live_application`
on this path. A role, stale event, unknown stream or technical player cannot
lift a mask. Unknown visibility stays unknown.

Read `catalog.last_live(member_id)` for the latest measured gain and the
other fields received with it. The tracker supplies the original Props
sequence to `Catalog::record_live`, including for delayed attribution.
Replacing an inventory alone records no measurement. Run
`cargo test --locked --test live` for the synthetic event sequences.

### Panel and probe

The root Cargo package builds the GTK preview. Keep its lockfile
and tests separate from `core/`, `config/` and `rust-probe/`. Use `SCOUT_NO_RULE=1 tools/check audio` to exercise the Python panel with an explicit synthetic Codex ID and no rule. The [Rust panel check](docs/testing.md#read-only-rust-panel)
uses a private bus and display because both panels share `local.GainsAudio`.
Never run the integration drivers directly on your desktop.

## Translate the panel

Wrap complete English UI messages in `tr(...)` in `audio/gains.py` or `src/ui.rs`. Keep
named placeholders such as `{serial}` in the translation. Edit
[`po/fr.po`](po/fr.po) or add a `po/<language>.po` catalog. Translate the
launcher comment and keywords separately in the [desktop template](audio/local.GainsAudio.desktop.in).
Keep the name Volume Scout and the desktop ID unchanged. Rebuild with
`make translations` and follow the [language checks](docs/testing.md#history-and-localization).
