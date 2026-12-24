# Testing Volume Scout

Run [tools/check](../tools/check) from the repository root as a regular
user. Package checks use synthetic data and temporary files. None needs
a display or a running audio server. Both `tools/check native` and
`tools/check panel` need PipeWire development files. Only the panel
check needs GTK. The [isolated bench](#isolated-pipewire-bench)
is a separate, explicit step.

## Prerequisites

- Use Python 3, a Rust 2024 toolchain with Cargo, rustfmt and Clippy, a
  linker and a temporary filesystem that allows executables.
- `core` uses only the Rust standard library and runs offline with an empty
  crate cache. For the other packages, provide Linux and registry access
  or a cache containing the locked dependencies. Configuration storage
  tests need advisory directory locks and hard links.
- Keep [config.example.toml](config.example.toml) available. Both the
  configuration and observer tests include it at compile time.
- For `native`, supply a C compiler, `pkg-config`, the headers and link
  libraries for PipeWire and SPA, and libclang with its resource headers
  for bindgen. Check both modules with
  `pkg-config --modversion libpipewire-0.3 libspa-0.2`.
- For `panel`, also provide GTK 4.10+ and libadwaita 1.4+ development
  files and a toolchain compatible with the locked gtk-rs dependencies.
  Check with `pkg-config --modversion gtk4 libadwaita-1`.

## Package checks

```sh
tools/check list
tools/check core
tools/check config
tools/check observer
```

`list` validates the full public inventory, including the native backend,
the panel, the example and the bench scripts, and prints it in sorted order.
It does not build anything. A package check copies the selected inputs
and local library dependencies to a temporary tree, including uncommitted
changes. Missing inputs or symlinks in their paths fail the check. Extra
files are ignored. Use `tools/check all` to run core, config and observer
from one copy without the native backend or bench.

With the native prerequisites, run this additional check.

```sh
tools/check native
```

It also builds the [scout-bench example](../native/examples/scout-bench.rs)
without running it. The temporary build is removed after the check.

With the panel prerequisites, run `tools/check panel`. It builds the
standalone executable and tests its worker, file handling, projections
and localized text without initializing GTK. This check uses an absent
socket in a disposable runtime directory. It does not test widgets or
start a PipeWire server.

Each package uses its own manifest and lockfile. The checks verify
dependencies, formatting, build, unit and integration tests where present, library doc tests
and Clippy with warnings denied. Required test names must pass. Checking
a dependent package does not run its dependencies' test suites.

| Package | What the tests cover |
| --- | --- |
| [panel](../panel/src/tests.rs) | Two playbacks, removal, loss and reconnection, filters, localized readings, profile ownership, offline refresh and safe favorites |
| [core](../core/tests) | Recognition, discovery, activity, grouping, measurements, profiles, protection choices and preference validation |
| [config](../config/tests) | TOML diagnostics, round trips, safe saves and external edits |
| [observer](../observer/tests) | File reads, startup and ordered events, with 33 integration scenarios plus internal checks |
| [native](../native/src/tests.rs) | Discovery, ordered changes, reconnection with a pending scan and [synthetic SPA properties](../native/src/props.rs) |

The observer suites cover [history](../observer/tests/history.rs) (4),
[startup](../observer/tests/startup.rs) (5),
[single readings](../observer/tests/observation.rs) (7),
[ordered events](../observer/tests/live.rs) (6) and
[saved profiles](../observer/tests/profiles.rs) (11). To focus on a suite
during development, select its manifest and test target explicitly.

```sh
cargo test --locked --manifest-path observer/Cargo.toml --test profiles
```

The profile tests mix application and non-application keys, including
typed masks, unknown types, malformed records, duplicates and the entry
limit. The native and panel tests cover diagnostic priority, stale replies,
localized warnings without private values and recovery after a failed read.
A valid unsupported type must leave recognized profiles available. A
malformed entry must preserve the previous complete snapshot.

These checks exercise the supplied events and files. They cannot verify
what a running audio server emits or what a desktop session restores.
The native tests hold a profile read open across a simulated disconnect
and reconnect. They exercise both late success and late failure. The
bench below tests an actual relay disconnect after the scans have finished.

## Isolated PipeWire bench

Use Linux with Python 3.11+, Bubblewrap with nested user namespaces,
PipeWire, `pw-cat`, `pw-cli` and `pw-dump`. The [launcher](../bench/run.py)
uses system paths under `/usr/bin`, `/usr/lib64` and `/usr/share/pipewire`.
Run only through the launcher. If isolation or a prerequisite fails,
stop and report the missing check. Never substitute a desktop socket.

From the repository root, build a fresh executable and pass its path to
the driver. The self-test must succeed before the client run.

```bash
(
  set -eu
  out=$(mktemp -d)
  trap 'rm -rf -- "$out"' EXIT
  cargo build --locked --manifest-path native/Cargo.toml \
    --example scout-bench --target-dir "$out"
  python3 -I bench/run.py --self-test
  python3 -I bench/run.py "$out/debug/examples/scout-bench"
  for case_id in C1 B0 R1 R1 B0 B0 R1; do
    python3 -I bench/run.py --case "$case_id" "$out/debug/examples/scout-bench"
  done
)
```

The driver creates a disposable server and synthetic playback streams.
The self-test checks rejection of bad traces and probes the relay with
`pw-dump` independently of the product. The second run puts the client
in a nested sandbox with a relay socket and read-only inputs.
The driver supplies paths for preferences,
history and profiles, then sends line commands over stdin.
The first profile exists at startup and stays unread until `scan`.
The `reconnect` command starts another epoch after disconnection and `quit` requests
the final `end` record. The client's stdout contains one JSON object per
line. Diagnostics belong on stderr.

The [driver](../bench/scenario.py) compares snapshots with the graph and
input files using the [trace checker](../bench/trace.py). The trace must
start at sequence 1, preserve the serial and playback ID on removal and
end without gaps. Incomplete records, missing `end` or a failed process
invalidate the run. Two openings for one member should retain distinct
IDs. After measuring B at `0.75`, then A at `0.125`, closing A leaves B
open. Closing B leaves the last measurement at `0.125`. Changing the
profile from `0.25` to `1` must leave that reading, history (`0.4`) and
the requested gain (`0.8`) intact. Closing the relay should make activity
unknown until a fresh connection confirms the empty inventory in epoch 2.
The driver injects both profile values. No WirePlumber process runs in
this scenario.

### Removal during subscription

Each `--case` invocation starts a fresh server. Keep the output and exit
status of each run separately. The sequence above starts with A alone,
then runs three control/race pairs, reversing the middle pair. The
self-test (C0) checks the relay gate and replays synthetic traces. It
must reject, among other faults, a disappearing or replaced A, a
measurement of B in the race, a missing one in the control, and a stale
final reading.

All cases start with one mono playback A at gain `0.5`, mute off and
channel level `0.625`. After `ready`, every inventory through `end` must
include A with the same playback ID and member in epoch 1. The driver
checks `object.serial` against the client and uses the global node ID
from `pw-dump` to select B's binding in the relay. Both streams belong to
the same game. B opens after `ready`, muted in stereo at gain `0.375`
with channels `[0.25, 0.875]`. Its levels stay unknown in the client
until a measurement arrives.

| Case | Required evidence |
| --- | --- |
| C1 | Leave A alone on a transparent relay. |
| B0 | Hold B's `subscribe_params`, release it and require B's measured `Props` before closing B. The last reading remains B's after removal. Require no error through the removal sync reply. |
| R1 | Close B with the request held. Require `global_remove`, the client's `removed` and A alone in the graph before releasing the queue. B must have no measurement. Require the [exact core error](architecture.md#native-pipewire-session) for B's proxy before the removal sync reply. |

After the matching `done` in B0 and R1, or directly in C1, the driver
sets only A's gain to `0.125`. It requires a fresh `props` event, matching
open and last readings with unchanged mute and channel, a complete
`end`, EOF and successful client exit. A gap, loss, reconnect or change
of A's identity breaks continuity. Missing evidence, a failed control
or a broken relay invalidates the run. If the relay rejects a frame and
shuts down the connection, the driver reports both the rejection and
any observed interruption as an invalid run. A client disconnect alone
does not override a reported `gap` or `lost`. If A stays continuous in R1 but
the diagnostic is absent or different, the driver reports that the
diagnostic was not reproduced (exit 3). Only a fully matched case
passes. Stop on failure and keep the original result.

### Private WirePlumber persistence

With WirePlumber, its configuration and scripts installed under `/usr`,
run a separate check through the same launcher after the self-test.

```sh
python3 -I bench/run.py --wireplumber
```

This run starts a private manager with empty state and no product client.
Before the driver sets any gain, it waits for both channels of a new
stream to reach the manager's distinctive default of `0.375` with gain
`1` and mute off. This confirms that the manager processed the opening.
The driver then sets gain to `0.25` and later `1`. At each step it compares
the graph's gain, mute and channel levels with the entry WirePlumber
wrote to its private `stream-properties` file. No scenario measures
the gain of the first audio frames or tests a desktop session.

## Verify a commit

Use Bash, Git, tar and diff to compare the public inventory with a clean
export. Run the checks inside the export so untracked files and local
build artifacts cannot supply missing inputs.

```bash
set -euo pipefail
out=$(mktemp -d)
mkdir "$out/src"
git archive HEAD | tar -x -C "$out/src"
git ls-tree -r --name-only HEAD | LC_ALL=C sort > "$out/tracked"
cd "$out/src"
tools/check list > "$out/inputs"
diff -u "$out/tracked" "$out/inputs"
tools/check all
```

For backend changes, also run `tools/check native` inside that export.
For desktop changes, run `tools/check panel` there as well.
Report the isolated bench separately from package checks.

Report failures and missing prerequisites separately from passing checks.
A focused test run covers only the selected suite.
