# Testing Volume Scout

## Public checks

Use a regular user and run from the public root. The reference environment
is Fedora 45 x86_64 with Rust and Cargo 1.100.1, PipeWire 1.6.12,
WirePlumber 0.5.19, GTK 4.24.2 and libadwaita 1.10.0. These are example
versions. No minimum Rust version has been established.

For `tools/check core` alone, use Python 3, a Rust 2024 toolchain with
Cargo, rustfmt, Clippy and a linker, and an executable temporary filesystem.
It runs offline without GTK, PipeWire, a crate cache or an audio session.
For `tools/check config`, also provide a Linux filesystem supporting advisory
directory locks and hard links, and registry access or a populated Cargo cache.
The full set of checks also requires the following tools.

- Provide Git for exports, Python 3, Bash, coreutils, Bubblewrap with
  unprivileged user, network, PID and mount namespaces, and an executable
  temporary filesystem. Use a compatible disposable VM if namespaces
  are disabled.
- Provide Cargo, rustc, the standard library, rustfmt, Clippy, a C compiler
  and linker, pkg-config, libclang with its resource headers and the
  development packages for PipeWire, GTK 4 and libadwaita, including
  transitive dependencies. Fedora packages include `rust`, `rust-std-static`,
  `cargo`, `rustfmt`, `clippy`, `gcc`, `pkgconf-pkg-config`, `clang-libs`,
  `pipewire-devel`, `gtk4-devel` and `libadwaita-devel`. Cargo needs registry
  access or a populated cache for the locked crates.
- Provide Make, GNU gettext with Rust extraction, desktop-file-utils and the
  [panel dependencies](installation.md), including PyGObject with Wp 0.5,
  Gtk 4.0 and Adw 1. The bench uses system tools under `/usr/bin`, including
  Python, `dbus-run-session`, `gdbus`, `gtk4-broadwayd`, `pgrep`, `pipewire`,
  `wireplumber` with the policy profile, `pipewire-pulse`, `pw-cli`,
  `pw-dump`, `pactl` and `pacat`. Fedora supplies the client tools in
  `pipewire-utils` and `pulseaudio-utils`. Provide both `fr_CA.UTF-8` and
  `en_CA.UTF-8`.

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

`list` writes one required path per line. All modes reject missing inputs
and symlinks, including linked parent directories. Other files are ignored.
Each check copies the listed working files to a fresh temporary tree. This
can include uncommitted changes. To verify a proposed public Git tree, review
its path list and modes first, then export that tree alone. For example,
for a commit containing all the inputs, run in Bash with a clean checkout

```bash
set -euo pipefail
out=$(mktemp -d)
tools/check list > "$out/inputs"
git ls-tree -r --name-only HEAD > "$out/tracked"
diff -u "$out/inputs" "$out/tracked"
git ls-tree -r HEAD | awk '$1 != "100644" && $1 != "100755" {print; bad=1} END {exit bad}'
mkdir "$out/src"
git archive HEAD | tar -x -C "$out/src"
cd "$out/src"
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

Only use this example when the reviewed list matches the whole tree.
An older commit may lack the tools or reference files. Keep generated
translations, previous binaries, local data and caches out of the export.
Remove the temporary export after inspection.

- `core` targets [core/Cargo.toml](../core/Cargo.toml) with its own lockfile
  and an empty temporary target. It checks formatting, rejects declared
  dependencies, builds and tests with `--frozen`, and denies Clippy warnings
  on all targets. Six [catalog tests](../core/tests/catalog.rs), seven
  [grouping tests](../core/tests/grouping.rs), nine
  [protection tests](../core/tests/protection.rs), nine
  [recognition tests](../core/tests/recognition.rs), three
  [preference tests](../core/tests/preferences.rs), five
  [validation tests](../core/tests/validation.rs), two
  [live measurement tests](../core/tests/live.rs), four
  [profile tests](../core/tests/profiles.rs) and 14
  [discovery tests](../core/tests/discovery.rs) must pass by name. The catalog
  tests cover independent playbacks, shared profiles and matching labels,
  favorites after closure, unknown activity and invalid references.
  The grouping tests move and separate identities, check activity across
  snapshots and verify each playback's source, measurements and restoration
  scope. They check both favorite choices and reject stale selections even
  after a member leaves and returns. The protection tests distinguish
  requested gains from measurements and targets during suspension. They
  cover gain validation, inactive checked applications, exclusions, edits
  before resuming, both grouping choices and separation with the current
  request. They reject stale previews and preference edits, including
  round trips. The recognition tests check exact requirements, missing
  properties, suggestions, homonyms, concurrent openings, Skyrim and its
  launcher, collisions with inactive or excluded identities and the two
  Codex binary spellings. The preference tests restore suspended Skyrim
  with an excluded launcher, resume, then separate the returning launcher.
  They check key stability, homonyms, explicit gains and fresh observations.
  Validation covers multiple simultaneous errors, duplicates, missing
  criteria, empty groups, profile-only evidence and out-of-range gains.
  Discovery checks historical keys, partial and ambiguous observations,
  handle collisions and repeated openings. It adds a player and a Skyrim
  homonym while suspended, verifies separate measurements and resumes
  only the game's request. A newly starred application survives a round trip.
  It checks historical links before and after discovery and collisions
  between independently discovered IDs and binaries in both orders.
  Live measurements require a known member and valid gain and retain
  reception order independently of inventory updates. Profile tests cover
  independent scope evidence, excluded candidates, typed masks and stale
  snapshots after partial scans. All 59 tests use supplied data in memory. They
  cannot verify live properties, persistence, rule loading or audio effects.
- `config` fetches the [adapter](../config/Cargo.toml) dependencies with
  `--locked`, then goes offline for formatting, frozen build, tests and
  Clippy with warnings denied. All eight [format tests](../config/tests/configuration.rs)
  and eleven [storage tests](../config/tests/storage.rs) must pass by name.
  They exercise the [example](config.example.toml), a Skyrim catalog round
  trip, rejection and reload, comments, external changes, private modes and
  size limits in disposable directories. No panel or audio session is involved.
- `static` reports tool and SDK versions, checks pkg-config flags and
  libclang loading, runs rustfmt on the preview and probe, checks the combined
  Python and Rust message catalog and named parameters,
  validates a rendered launcher, runs nine reference tests and six
  interruption trace tests in Python with assertions enabled and checks
  the bus, locales, tools and Broadway.
  Resolving versions alone does not verify the compiler flags.
- `rust` fetches with `--locked`, builds with `--frozen` into an empty target,
  repeats with `--locked`, requires seven reference tests and six Rust
  [operation tests](../rust-probe/src/outcome.rs) plus 73 application tests to pass,
  denies Clippy warnings on all targets and checks the feature tree,
  duplicate dependencies and metadata. Duplicate versions are diagnostic.
  The root package and the standalone probe have independent lockfiles and
  disposable targets. The Cargo download cache can be reused.
  Four of the application tests exercise the [JSON history adapter](../tests/history.rs)
  with temporary files. They check visible order, hidden keys, numeric gain,
  unknown mute, unchanged file contents and playback activity, empty history
  on a missing file and no partial replacement on error. Skyrim keeps its
  favorite status, requested gain of 0.8 and excluded launcher. A namesake
  and ambiguous history stay separate. These tests need the root package's
  GTK and PipeWire build dependencies but no display or audio session.
  Five [startup tests](../tests/startup.rs) combine preferences and history
  using explicit temporary paths. They verify unknown activity, independent
  failures, the instruction to block managed corrections on invalid preferences,
  and that startup leaves missing and existing files alone.
  Eight [profile adapter tests](../tests/profiles.rs) verify masks from startup,
  unknown visibility, duplicates, line diagnostics, limits, optional levels,
  read errors and empty scans. Changing the shared Skyrim profile leaves
  two live readings, history and exported preferences unchanged. The same
  catalog retains last readings through closure, disconnection and a partial
  scan in a new epoch. Only a current identified opening can unmask its
  application key. Tests distinguish names, IDs and notification scope.
  Seven [playback adapter tests](../tests/observation.rs) use synthetic
  identities, levels and stream IDs to check raw properties, homonyms,
  notification scope, missing or invalid measurements and distinct openings
  across reconnects. A unit test also exercises ID exhaustion.
  Six [live event tests](../tests/live.rs) replay ordered synthetic events
  from startup through discovery, simultaneous Skyrim playbacks, closure,
  inventory gaps and reconnection. They cover stale epochs, late attribution,
  missing measurements, profile read failures, an excluded launcher and
  a namesake. A unit test checks reserved player filtering after early Props.
- `panel` builds the root application and runs the [Rust GTK cases](#read-only-rust-panel)
  without loading a rule or clicking a correction button.
- `correction` exercises the [manual Rust reset](#rust-manual-correction)
  on separate private servers without the rule.
- `control` builds the probe afresh and runs only the
  [inactive control](#correct-an-inactive-stereo-profile). Require
  `CONTROL: no correction; saved and reopened at 0.25` with preserved mute,
  channels and witness before interpreting any comparisons.
- `audio` rebuilds the probe and runs `check_rust.py`, `check_profiles.py`
  and `check_inactive.py` on separate servers. It builds translations and
  runs `check_panel.py` once per Canadian locale. Only the Python GTK cases load
  the two test rule files by default. Use `SCOUT_NO_RULE=1 tools/check audio`
  to supply the dedicated ID on the synthetic player instead, with no rule.
  Both modes simulate the dictation check in the Python panel. No case launches the external dictation program.
- `interrupted` rebuilds the probe for a separate
  [server loss during correction](#interrupt-an-inactive-correction).
  Require one attempt and one unconfirmed result.

A successful suite ends with `OK` and its name. A missing required test,
failed command, timeout or unavailable prerequisite produces a nonzero exit.
Independent checks can still run after a failure. Keep output local and
redact paths before sharing logs.

### Isolation and scope

[The wrapper](../tools/isolated) starts each case with a cleared environment
inside a new Bubblewrap namespace. The system trees and selected inputs are
read-only. The bench uses private temporary storage, HOME, XDG directories,
a session bus and private socket paths. It masks session service activation
and uses in-memory settings. Graphical checks wait for a private Broadway
display. Each audio driver starts its own servers, verifies the virtual
stereo `TestSink` and uses synthetic playback. The outer deadline is 120
seconds per case. A refused namespace must fail before any driver starts.
There is no host-session fallback.

The sections below explain the individual checks. **Use the commands above
for isolation.** The driver commands below describe what runs inside the
bench and do not create the outer namespace on their own. The separate
optional dictation regression is outside these suites. These checks do
not exercise real devices, measure audio samples or establish how a desktop
session behaves.

## History and localization

```sh
python3 -B -m unittest discover -s audio -v
```

[Six tests](../audio/test_history.py) cover latest values, ordering, forgetting
and rediscovery, separate identities, unchanged files and failed saves.
Importing the panel requires its GI libraries even without an audio server.
The [localization tests](../audio/test_localization.py) check gain formatting,
language preferences and fallback. The catalog test needs GNU gettext's
`msgfmt`. To check the shared French catalog against both panels, run

```sh
tools/check static
```

## GTK and playback

The wrapper supplies the private display and both Canadian locales.

```sh
make translations
LANGUAGE=fr LC_ALL=fr_CA.UTF-8 python3 -B audio/check_panel.py
LANGUAGE=en LC_ALL=en_CA.UTF-8 python3 -B audio/check_panel.py
```

These commands assume both Canadian locales are available (`locale -a`).

[The GTK check](../audio/check_panel.py) uses silent players and exercises
the actual buttons. It verifies active and closed resets, the live stream's
mute and asymmetric channels, list order, hiding an entry across a panel
restart and its return on new playback. It does not need the Codex helper.

## Read-only Rust panel

Run `tools/check panel` from the public root. The normal build is
`cargo build --locked`. The check also builds with `--frozen --features bench`
and compiles `build/locale/fr/LC_MESSAGES/volume-scout.mo`. Launch from the
public root inside the bench so the preview can find the catalog. The default
build has no test protocol. The Python launcher and hook are independent.

The [driver](../audio/check_rust_panel.py) expects one `PASS: Rust panel` line
per case with suffix `fr`, `en`, `mixed` or `cross`, then the suite prints `OK panel`.
Each case uses a new namespace, private Broadway display and bus, TestSink
and a server without the rule. Mixed preferences select English before
French with French numeric formatting. The cross case uses French messages and English numbers. A history fixture includes an unknown
mute state, gain 0.000061 and a hidden entry.

1. Close synthetic players before launching the window. Read the mapped GTK
   labels, including a muted saved 0.25 with FL 0.125 and FR 0.5, the last
   observation and a shared notification with no inferred sender.
2. Check both live serials at 0.5 and 0.125 against the graph. Require one
   remaining stream after the first closes and the updated saved 0.125
   after both close.
3. Stall the GTK thread by handshake. Observe three short players through
   Props and removal on the PipeWire thread. Resume GTK and require the
   final 0.875 or an explicit gap. Stop the private server by handle, check
   that live state becomes unknown and close the window cleanly.
4. Compare history and profile bytes, inode and modification time across
   quiet intervals. WirePlumber can legitimately save the driver's changes.
   Verify TestSink and the playback population. A private Unix socket relay
   checks the panel's entire outgoing native message sequence, including
   five binds and five subscriptions. Unexpected requests, missing headers
   or incomplete teardown fail the case. The exact sequence depends on the
   tested PipeWire version. Review protocol changes before updating it.

The harness inspects actual mapped label text. It does not check pixel layout,
measure audio samples or test a desktop launcher. The deterministic tests
also exercise pending gains, identity changes and bounded delivery. A fake
profile reader exercises the same admission, cancellation and terminal
result handling used for background scans. A separate GLib test closes a
subscription with a view already queued. No correction button is pressed in this suite.

## Rust parity

Run `tools/check parity` for the [GTK driver](../audio/check_parity.py).
Each case uses its own private stack without the rule and requires exactly
one matching PASS line. All use a separate 0.5 witness with asymmetric
channels and check its next playback.

- `live` selects the second of two same-name streams, verifies the other
  stays unchanged and checks the shared profile after reopening. `live-loss`
  removes the target after the request. `live-close` closes the window then.
  Both require one unconfirmed outcome.
- `notify` cancels, dismisses and accepts the AlertA prompt, then checks
  AlertB. `stale` replaces the target while the dialog is open. `role`
  replaces it with the same name and Music role. Neither may dispatch.
- `codex` checks the dedicated ID separately from Chromium. `omitted` gives
  the panel a detached copy with only gain for that ID. Inspect the real
  silent player, actual policy state and next stream independently. The
  panel must report the stale copy as divergent. This simulates missing
  fields at the reader, without forcing a policy writer to produce them.
- `forget` runs the Python writer, Rust panel, Rust restart and Python
  reference window in sequence. `corrupt` and `retry` check mapped warnings,
  unchanged damaged data and recovery from an unwritable directory.
- The [shared profiles](../tests/profiles.txt) also drive Python and Rust
  contract tests. Model tests cover role and level changes that revert,
  consent expiry, serial reuse, delayed save acknowledgements and all eight
  combinations of omitted mute, map and channel levels.

## Rust manual correction

Run `tools/check correction`. Each [driver case](../audio/check_correction.py)
runs with a fresh private bus, Broadway display and synthetic audio stack.
The wrapper checks each exact `PASS: correction <case>` line. The final
line is `OK correction`. Use only the wrapper. The bench feature provides
mapped widget inspection, a simulated veto and phase gates. The default
build has none of those controls.

- **happy** starts after the alert closes. The driver activates the mapped
  GTK button, inspects the silent player at 0.25, then releases dispatch.
  The bench queues a native subscription on a second binding immediately
  before SetParam on the same connection with no dispatch in between.
  Its first callback must deliver the old 0.25 after the request and
  before the independent read.
  The separate unsubscribed proxy must read 1. Inspect that live value
  independently before releasing cleanup. Require a post-close profile at 1
  on disk and in the window before playing again. Check the new serial and
  its observed gain in both GTK and the graph.
- Require target mute and FL/FR 0.125 and 0.5 throughout. Check the unmuted
  witness at 0.5 with FL/FR 0.75 and 0.25 while live, on disk and after
  reopening. Check TestSink, preservation of the earlier history record, exclusion of technical players and child exit.
- **voluntary** keeps 0.5 without a click. **refusals** checks that an ID,
  closed shared notification and history-only row have no reset. The active witness cannot be forgotten.
  **race** introduces and removes a second client before releasing the
  prepared player. **cancel** and **close** interrupt preparation.
  **veto-active**, **veto-stale** and **veto-unknown** block admission.
  **veto-final**, **veto-final-stale** and **veto-final-unknown** block
  the second check after preparation. Require zero attempts, one refusal,
  no replay and, for the latter three, a reaped player.
- **diverge** uses a separate client to set 0.375 after the request and
  before the fresh read. Require that discrepancy through reopening with
  no retry. **before**, **after** and **read-loss** stop the private core
  at preparation, after dispatch with the read held, or after acquiring the
  read. Require respectively zero attempts, one unconfirmed attempt and
  one retained read. Require one terminal result, then reap the original
  services and restart PipeWire, WirePlumber policy and Pulse on the same
  private state. On generation two, compare saved rows, two new streams and
  mapped labels with the independent disk observations. Require the exact
  non-default witness levels, both streams routed to TestSink and no other
  playback. The prior correction evidence must stay unchanged through
  playback. A restored gain cannot establish whether an interrupted request
  took effect on the first server.

The 16 cases use synthetic playback. Model tests separately inject monotonic
time for a seven-second preparation with immediate save, scans before
cleanup, failed cleanup, the five-second boundary, missing or differing
values and a later match. They also inject stale events after serial reuse.
These tests measure neither native save latency nor the first audio frames.

## Normal dictation detector

Run this **separate** qualification from a clean public export on Fedora
x86-64 with the Rust prerequisites above and a populated locked Cargo
cache. Provide QEMU with TCG and PC firmware, cpio, ldd, procps-ng,
util-linux and a trusted, readable kernel with initramfs, devtmpfs, serial
console and PID/mount namespaces built in. For example, with a suitable
distribution kernel and an empty temporary Cargo target, run

```sh
tools/veto-vm "/boot/vmlinuz-$(uname -r)"
```

The [runner](../tools/veto-vm) compiles the library tests with no features,
checks Cargo's feature list and boots a fresh RAM-only guest. It supplies
only the test executable, guest init, inert fixtures, pgrep, unshare and
system libraries. No host initrd, disk, shared folder, network adapter,
audio device or external helper is supplied. The ignored [test](../src/local_vm_tests.rs)
requires a guest boot token. Never invoke that test directly on the host.
A missing prerequisite or evidence line leaves this check incomplete.

Require `Library test features: []`, the individual guest observations and
`OK veto-vm`. The normal worker samples at both stages. The guest starts
without a matching process, then launches a supervised inert child and a
second inert process with the exact helper argv. A visible match vetoes
dispatch and admission. The test closes the lease and verifies reaping.
Missing pgrep yields unknown. A clear sample at age 250 ms is rejected.

**Known limitation.** A nested PID namespace with its own procfs sees no
match even while the outer guest detects the same fixture before and after.
Exit 1 cannot distinguish these cases. Passing this test reproduces that
blind spot. The guest has no audio stack or saved profile. The separate GTK
cases above exercise actual cancellation, attempt counts and teardown using
simulated vetoes. Neither suite establishes desktop-wide visibility.

## Experimental Rust audio probe

The [probe](../rust-probe/src/main.rs) is a bench-only PipeWire client.
The panel does not load it. Use the same audio tools and Python dependencies
as the GTK check. No window, installed hook or dictation helper is needed.
To build it on Fedora, provide Rust and Cargo (tested with 1.100.1), a C
compiler, pkg-config, libclang and the PipeWire development headers.
The corresponding packages include `rust`, `cargo`, `gcc`, `pkgconf-pkg-config`,
`clang-libs` and `pipewire-devel`.

```sh
cargo build --locked --manifest-path rust-probe/Cargo.toml
cargo test --locked --manifest-path rust-probe/Cargo.toml
python3 -B audio/check_rust.py rust-probe/target/debug/volume-scout-probe
```

Run the binary through the [driver](../audio/check_rust.py). It creates
a disposable server and silent players named `ScoutBench`. The probe opens
the temporary socket explicitly and permits writes only to the ordinary
name-based test profile. It uses the last known profile and serial to
select a bound node. A request and a subsequent observation are separate
events. The driver also checks the result with `pw-dump`.

The uncorrected control should reopen at 0.25. The driver then checks
rejection of a stale serial and a wrong key, compares Rust and Python
resets from 0.25 to 1 and reopens the stream after each. It checks mute,
channel levels, an unaffected live peer and a read-only application ID.
The last check deliberately stops the private server. A connection error
from the second probe followed by a passing server-loss check is expected.

### Inspect saved profiles after playback ends

Use the same build and dependencies for this separate read-only check.

```sh
python3 -B audio/check_profiles.py rust-probe/target/debug/volume-scout-probe
```

The [driver](../audio/check_profiles.py) creates four silent streams and
closes them before starting the probe with `--inspect`. It compares the
[Rust parser](../rust-probe/src/profiles.rs) with the panel's Python reader
for names, escaped characters and application IDs. The shared
`media.role:Notification` entry is excluded from the application rows.
The driver checks the file's contents, inode and modification time at
startup. A separate temporary directory tests a missing file, malformed
JSON and a saved gain deliberately kept at 0.25.

The probe rereads the file on each `profiles` request. After it observes
two new streams with the same key, the test expects two live gains (0.5
and 0.125) instead of the saved row. It checks that reset requests are
rejected, the remaining stream stays visible when its peer closes and the
saved row returns after both close. Only the driver configures test streams.

### Correct an inactive stereo profile

Build the same probe first. Run the uncorrected control separately.

```sh
python3 -B audio/check_inactive.py rust-probe/target/debug/volume-scout-probe --control
```

The [driver](../audio/check_inactive.py) closes a muted stereo player at
0.25 with left and right levels of 0.125 and 0.5. The saved gain and the
next playback should both be 0.25. Run the comparison on a fresh server.

```sh
python3 -B audio/check_inactive.py rust-probe/target/debug/volume-scout-probe
```

The [inactive mode](../rust-probe/src/inactive.rs) accepts only
`application.name:ScoutBench` at 0.25 with explicit stereo fields. The
probe synchronizes registry and node discovery before handling commands.
`prepare` opens a silent `pacat` on the private Pulse socket. Once it
reports `prepared`, the driver can introduce a competitor. On `apply`,
the probe checks the saved profile again, synchronizes with PipeWire and
rechecks the bound node's serial, key, child PID, binary, stream label,
layout and levels before requesting only `Props.volume = 1`. It waits
for live readback and stops the child. Only WirePlumber saves the change.

The driver runs the panel's Python restore and apply methods without a
window, with dictation detection stubbed off. For each implementation,
check for 1 on disk and on a new stream, unchanged mute and channels,
and an independent witness at 0.5, unmuted, with levels of 0.75 and 0.25.
It checks the witness live, on disk and after reopening.

The refusal cases cover inspection mode, an already open or newly observed
competitor (even one that leaves), a replacement player, a shared
Notification key, a wrong name and a four-channel profile. The replacement
test removes the disposable player's node. A `Stream error: Entity killed`
message from that player is expected. Quitting while prepared should leave
no temporary player or correction.

These checks do not make the final identity check and write atomic. They
do not exercise protection or measure audio samples.

### Interrupt an inactive correction

Run `tools/check interrupted` from the public root. Inside the isolated
bench this runs `check_inactive.py` with `--interrupted`. The probe accepts
the extra handshake only with `--inactive --interrupt-test`. The ordinary
inactive protocol still goes directly from `prepared` to `apply`.

1. Prepare the same muted stereo ScoutBench profile at 0.25 (FL 0.125,
   FR 0.5). A newly opened player can report defaults first. Check the
   restored state at `prepared` and verify it independently with `pw-dump`.
2. Send `hold <serial>`, check `armed` and the temporary player's PID, then
   send `apply`. The barrier takes effect at the write, after the usual
   eligibility checks. The node callback withholds both subscribed and
   enumerated Props for this proxy. The loop keeps processing core errors.
3. After `attempt` and `requested`, check the independent witness at 0.5,
   unmuted, with FL 0.75 and FR 0.25. Terminate only the private PipeWire
   process by its handle. Require a core disconnect (ID 0, `-EPIPE`),
   `reaped` for that PID with one call counted at `set_param`, then exactly
   one `unconfirmed` for the prepared serial with reason `disconnected`.
4. The driver reads the full event stream through EOF under a 15-second
   deadline. It checks the player's disappearance, the server's clean
   exit and the probe's disconnect diagnostic and exit code 1 before
   reporting success. A timeout, early confirmation, second result or
   forced driver cleanup fails the check. The trace validator has
   [negative tests](../audio/test_interrupted.py).

This establishes what the probe knew at disconnect. The server may have
applied the request. On a healthy run, `closed` means the probe observed
the expected live levels and reaped the player. The callback combines
subscription and enumeration events, so it cannot attribute every observation
to a specific request. A readback survives a later interruption. Disk state
and the next playback require separate checks on a healthy server. The
interrupted probe exits, so the test makes no claim about reconnecting.

## Optional dictation regression

Only [the reproduction scenarios](../audio/repro.py) below require the
external executable `/usr/lib/chatgpt/resources/native/dictation-ducking`.
It ships separately with the tested desktop application. Skip this section
if it is unavailable. The players are copies of `pacat` with simulated names.

Run the unprotected control separately.

```sh
python3 -B audio/repro.py --baseline
```

On the affected stack both gains start at 1 and drop to 0.25. After closing
and reopening the simulated Codex stream, the control **fails as expected**
with `(0.25, 1.0)` instead of `(1, 1)` for Codex and music. An unrelated
exception is not a reproduction. A passing control means the original failure
was not observed.

```sh
python3 -B audio/repro.py --mode close
python3 -B audio/repro.py --mode keep
python3 -B audio/repro.py --mode replace
```

With the rule loaded, all three should pass. The stream closes and reopens
after dictation, stays open, or is replaced during dictation, respectively.
Both final gains should be 1. The script then reopens a muted Codex stream
with asymmetric channels and checks that another Chromium client retains
its own `0.0625` gain, channel levels and unmuted state.

Messages about the missing private session bus and optional portal components
are expected. A socket bind failure, missing `TestSink`, Lua load failure or
unexpected gain invalidates the run. Keep the private session intact when
troubleshooting. These checks sample properties and do not measure the
first audible frames.
