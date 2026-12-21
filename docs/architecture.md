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
The preview never writes either file. WirePlumber manages saved profiles.

[Session delivery](../src/session.rs) keeps one replaceable view and one
pending refresh. The audio loop checks for stop and completed reads between
dispatches with a 40 ms maximum idle wait. Closing the window cancels
the GLib receive task. Worker joins happen outside GTK dispatch. The
[isolated check](testing.md#read-only-rust-panel) exercises both loops.

### Manual reset in the Rust preview

Only a saved, unique application name with explicit mute, FL/FR and two
channel levels qualifies. An active name, incomplete scan, graph gap, unknown
identity, shared notification, ID or last observation cannot authorize a
write. The [model](../src/correction.rs) captures the exact saved entry,
including unrecognized fields, its observed revision, the connection and
an arrival counter. Two observations cannot reveal changes that the panel
never saw.

The GTK action reserves a ticket until the UI consumes the outcome. An
atomic transition decides cancellation versus dispatch. Intermediate views
can be skipped, but every subsequent view carries the result until another
gesture. A [worker](../src/local.rs) checks disk and the known dictation
process signature before launch and again before dispatch. Active, unavailable
or stale detection blocks correction. A sample expires at 250 ms. The normal
detector treats `pgrep` exit 1 as no visible match. A live process outside
its PID namespace can produce exactly that result, as can an unrecognized
signature. Neither check establishes full visibility or covers the entire
interval between checks. The [VM test](testing.md#normal-dictation-detector)
exercises the normal detector separately from the simulated GTK bench.

A separate supervisor launches a silent stereo `pacat` on the local Pulse
socket, checks the child handle and reaps it on teardown. The graph owner
reserves its operation-specific label before launch and excludes that stream
from display, history and playback tracking. It checks serial, name, PID,
binary, role, lack of ID and restored levels. These are local consistency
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
window starts at successful cleanup. A scan at or beyond that threshold
flags a delay if no earlier scan established the expected values. A later
match retains the warning. This measures when evidence became available to
the panel. It cannot date the actual disk write. The original 20-second
operation limit and five-second phase waits are independent. A missed
observation, delayed save or mismatch does not trigger another write. Closing the window ends
tracking. See the [isolated checks](testing.md#rust-manual-correction).
