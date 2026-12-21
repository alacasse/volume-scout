# How Volume Scout reads and resets playback gain

The [panel](../audio/gains.py) and the optional [WirePlumber rule](protection.md)
have independent lifetimes. The panel stops observing when the window closes.
WirePlumber can keep applying the rule at stream creation.

## Where a gain comes from

1. The panel subscribes to PipeWire nodes through Wp, refreshes on new playback
   streams and polls every 600 ms. It reads `Props.volume` and `mute`. Two open
   streams can share a profile but have different serial numbers and gains.
2. It reads WirePlumber's `stream-properties` under
   `$XDG_STATE_HOME/wireplumber/` (default `~/.local/state/wireplumber/`).
   It recognizes playback profiles keyed by application ID or name. Other
   keys, including `media.role:Notification`, are outside this parser.
3. Open streams take precedence over disk state. For an inactive row the
   panel uses a saved gain when available, then falls back to its own
   [local history](usage.md#local-history). History keeps one latest
   entry per key and list order. An unreadable history is left untouched.
4. A live reset rechecks the profile and object serial before requesting
   `Props.volume = 1`. A closed reset uses a temporary silent `pacat` stream
   with the profile identity, then lets WirePlumber save the change. Only
   name-based profiles and the dedicated Codex ID qualify, assuming stereo
   when layout fields are missing. The panel never edits the WirePlumber
   state file. A successful request still needs a readback.

For example, dictation can lower a stream from `1` to `0.25`. If the stream
closes, the helper can lose its restoration target. WirePlumber can then
reuse `0.25` on the next opening. A saved value alone cannot establish the
original gain, the writer or the user's intent. The prototype detects a
specific helper command line with `pgrep`. A different helper path or command
can go undetected.

## Standalone Rust catalog

The [in-memory library](../core/src/lib.rs) accepts restored preferences,
visible history, saved profiles and observed application properties independently.
Neither panel uses it yet. History preserves the panel's ordered keys,
titles, gains and mute values. A key can refer to several sources and a
value can come from a saved profile. The combined view links a record to a member
only when the caller confirms a distinct application ID and the ID alone
identifies that member unambiguously. Names and other unresolved keys stay
visible as separate historical entries. Historical facts supply no playback,
live measurement, profile or requested gain.

[Discovery](../CONTRIBUTING.md#add-history-and-discover-new-applications)
reuses a recognized identity or adds a separate application with default
settings. Only a complete playback snapshot changes known activity.
A new application enters preferences when customized. History stays out
of preferences and must be supplied again on restoration.

The [root Rust package](../Cargo.toml) depends on the catalog for its
[read-only history adapter](../src/storage.rs). The catalog itself uses
only the Rust standard library. Neither panel calls `volume_scout::load_history`.
Given an explicit path, the adapter uses `HistoryFile::at` to read the same
bounded JSON format as the Rust panel. It passes the visible entries to
`Catalog::replace_history` in their original order, after the reader has
filtered forgotten keys. Each entry requires a finite, nonnegative numeric
`volume`, which may exceed 1, and a boolean or null `mute`. Null means unknown.

Every stored application ID gets `AppIdScope::SharedOrUnknown`. Even a
single matching application in the catalog cannot establish that the ID
belongs to it. Imported records therefore appear as `HistoryOnly` rows.
A missing file supplies an empty history. An incomplete read or invalid
record leaves the previous history intact. Loading never changes the file,
applications, preferences or playback activity.

The [startup API](../src/startup.rs) builds a fresh catalog from the
[configuration adapter](configuration.md) and then loads history independently.
Missing files supply defaults. Invalid history leaves valid preferences intact.
Invalid preferences leave an empty set of applications available for discovery
and preserve usable history. The caller receives both results and must block
managed corrections on configuration failure. This instruction neither sets
suspension nor confirms that a rule stopped. Activity starts unknown in all
cases. Neither panel calls this API and startup writes no files.

The same startup history read supplies the forgotten keys. Missing history
and a valid empty list both allow profiles. Unreadable history leaves the
mask set unknown and hides saved rows without hiding favorites or playbacks.
A mask matches the exact key type and value. Profile refreshes and history
replacement cannot lift one. The tracker lifts a known mask in memory
when an open, nontechnical stream in the current epoch supplies the matching
application key. It uses `Identity.app` even if the restoration scope differs.
This neither attributes the stream nor updates history. A role alone cannot
lift a mask. An unknown mask set stays unknown.

The [profile adapter](../src/profiles.rs) reads one explicit path on demand.
It shares the bounded panel parser but accepts independently absent gain,
mute and channel levels. A present invalid value makes a scan incomplete.
The report retains parsed occurrences, original lines including unknown fields
and line diagnostics. The [catalog](../core/src/catalog/profiles.rs) keeps
profiles in file order separately from history, activity and preferences.
A complete scan replaces only profiles, including when the file is absent
or empty. Errors and decoded duplicates leave the last complete scan stale
or the state unknown if none succeeded. Partial data is diagnostic only.

Only an independently attested dedicated application ID that resolves to a
single member can link a profile. Excluded members still count. Disk data
cannot attest exclusive scope. Notification is shared, and a profile alone
never adds an application. Neither panel uses this catalog adapter.

The [playback adapter](../src/observation.rs) translates one backend reading
in memory. It passes the raw application ID, name and binary to the caller
for catalog recognition, even when the panel displays a different Codex key.
The playback starts unattributed. A Notification has shared restoration
scope even without a sender. An ID or name alone leaves scope unknown.
The adapter copies channel levels in backend order. The channel map stays
with the original reading. Neither panel calls this adapter yet.

The [ordered playback tracker](../src/live.rs) accepts backend events for
the startup catalog in memory. Neither panel feeds it yet. It retains
openings during discovery and publishes the complete inventory on `Ready`
and after each subsequent change. An open stream can be silent, unmeasured
or unattributed. New properties retry discovery. A reserved technical player
is withdrawn when identified. Inventory loss or disconnection makes activity
unknown until a new epoch completes discovery. Only a complete empty
inventory confirms that all streams are gone.

[Last live measurements](../core/src/catalog/live.rs) follow individual
members across openings and group edits. A valid gain, including zero,
carries its own mute and channel readings. Missing gain leaves the current
gain unknown and preserves the prior measurement. Late identification uses
the original reception order. Metadata replay, closure and profile scans
cannot promote an older value. Last live readings survive disconnection
in memory and stay out of history and exported preferences.

<a id="read-only-rust-preview"></a>

## Rust preview

The [root package](../Cargo.toml) runs on demand and shares the Python
desktop ID, profile keys and history location. GTK 4 and libadwaita own
the main thread. The [audio adapter](../src/audio.rs) owns PipeWire on a
second thread and binds only playback nodes. The registry ID indexes a
binding. A connection epoch and object serial identify a live row. Use
**Reconnect** after a disconnect. This creates a new epoch and discovers the
graph again. Old observations stay visible and no gesture is replayed.

The [model](../src/domain.rs) processes additions, identity, Props and
removals before publishing a view. A pending stream hides the saved row
even when its gain is unknown. The display key prefers the dedicated Codex
identity for Chromium with the ChatGPT binary, then application ID, then
name. The restoration scope comes from the raw properties. A Notification
role has shared scope and cannot identify the sender of a past alert.
A saved value takes precedence over a last observation after playback.
Disconnection leaves the last available data visible with an explicit
warning that live state is unknown.

The [reader](../src/storage.rs) loads history once, preserves insertion order
and honors hidden keys until new playback. It scans saved profiles initially,
after removals and about every 600 ms on a worker. The preamble and
`[stream-properties]` section are supported. Malformed or duplicate data
and observation gaps are flagged. Limits include 1 MiB per file, 256
entries per collection, 512 bytes per identity field and 64 channels.
Only WirePlumber writes saved profiles.

The Rust panel updates the same ordered `known` and `forgotten` history as
Python. Existing entries keep their positions. At initial discovery, new
entries start with Codex, Zen, YouTube Music Desktop App and Chromium when
present, then other streams and profiles. The first live stream per key
supplies the history value. When inactive, prefer a valid saved value and
keep the known title. A role alone never supplies an application history key.

A single worker writes changed snapshots, acknowledges the corresponding
revision and catches up to the latest snapshot. It creates a private temporary
file (0600) beside the destination and replaces it atomically. The application
directory is created with mode 0700. Invalid, ambiguous, unsupported or
oversized input blocks saving. The writer checks the loaded contents and
file identity again before replacement. A simultaneous external write in
the final check-to-rename interval cannot be excluded. Never run both panels
at once. Retry a failed save after fixing the cause. Reopen after resolving
external edits. Forgetting requires a fresh inactive row in the current
connection. It changes only the list, and saved profiles cannot revive a
forgotten key.

[Session delivery](../src/session.rs) keeps one replaceable view and one
pending refresh. The audio loop checks for stop and completed reads between
dispatches with a 40 ms maximum idle wait. Closing the window cancels
the GLib receive task. Worker joins happen outside GTK dispatch. The
[isolated check](testing.md#read-only-rust-panel) exercises both loops.

### Manual reset in the Rust preview

A live action captures the connection, serial, raw identity, displayed
application, restoration scope, levels and local revisions. Changes invalidate
the gesture even if the original values return. The adapter samples the
selected binding independently before dispatch. It never opens a player for
a live action. A removed or replaced stream requires a new gesture.
A live Notification also requires explicit consent within 30 seconds of
opening the dialog. The role alone never authorizes a correction.

For inactive resets the [model](../src/correction.rs) captures the exact saved
entry, including unknown fields, its observed revision, connection and arrival
counter. A unique application name or the dedicated `local.codex.playback`
ID qualifies. Known stereo fields must agree with FL/FR and two channels.
Omitted fields remain unknown until the temporary player reports complete
stereo values, including mute. The adapter checks every known field, pins
the observed levels and compares the fresh reply against those levels with
only gain changed to 1. An incomplete scan, ambiguous identity, graph gap,
competing stream or last observation alone cannot authorize an inactive reset.
Two observations cannot reveal changes the panel never saw.

The GTK action reserves a ticket until the UI consumes the outcome. An
atomic transition decides cancellation versus dispatch. Intermediate views
can be skipped, but every subsequent view carries the result until another
gesture. A [worker](../src/local.rs) checks the known dictation
process signature at admission and again before dispatch. Inactive actions
also require fresh disk checks at both stages. Active, unavailable
or stale detection blocks correction. A sample expires at 250 ms. The normal
detector treats `pgrep` exit 1 as no visible match. A live process outside
its PID namespace can produce exactly that result, as can an unrecognized
signature. Neither check establishes full visibility or covers the entire
interval between checks. The [VM test](testing.md#normal-dictation-detector)
exercises the normal detector separately from the simulated GTK bench.

For inactive actions a separate supervisor launches a silent stereo `pacat` on the local Pulse
socket, checks the child handle and reaps it on teardown. The graph owner
reserves its operation-specific label before launch and excludes that stream
from display, history and playback tracking. It checks serial, name, PID,
binary, role, expected ID or absence of an ID, and restored levels. These are local consistency
checks, not authentication. A competitor that comes and goes invalidates the
click. The [adapter](../src/reset.rs) requests only `Props.volume = 1` on
the original binding. There is no atomic lock against another writer.
Opening the player alone can cause WirePlumber to update a profile even if
no request follows.

After dispatch, a new registry on the same connection binds the same
serial and verifies its identity. A dedicated proxy issues one Props
enumeration without subscribing. Only a single complete reply on that
listener, with the original binding still valid, supplies the reading.
A core barrier delimits responses. Neither the barrier, sequence argument
nor the subscription cache proves the value. Missing proof leaves the
request unconfirmed. A different value is reported without retry.

After removal, the panel tracks the first compatible real playback and
scans admitted after cleanup separately. The five-second save observation
window starts at successful cleanup or observed removal of the live target. A scan at or beyond that threshold
flags a delay if no earlier scan established the expected values. A later
match retains the warning. This measures when evidence became available to
the panel. It cannot date the actual disk write. The original 20-second
operation limit and five-second phase waits are independent. A missed
observation, delayed save or mismatch does not trigger another write. Closing the window ends
tracking. See the [isolated checks](testing.md#rust-manual-correction).
