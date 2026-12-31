# Volume Scout Diagnose

Use this Linux command to observe one reproduction and inspect its readings
offline. The command uses the [native session](../docs/architecture.md#native-pipewire-session)
and needs no GTK, daemon, panel, preferences, profiles or history. It never
requests an audio change.

See the [diagnosis guide](../docs/diagnosis.md) for a one-minute capture,
agent instructions and examples of checking a finished file.

## Build and check

From the repository root, use the [native build prerequisites](../docs/testing.md#prerequisites).
The binary links against PipeWire even for offline use. These commands
exercise synthetic events and disposable files without a server.

```sh
cargo build --locked --manifest-path cli/Cargo.toml
cargo test --locked --manifest-path cli/Cargo.toml
cli/target/debug/volume-scout-diagnose --help
```

## Capture with permission

An explicit request to diagnose a live symptom covers one short read-only
observation, temporary storage and ordinary analysis in the same conversation.
The [skill](../skills/volume-scout-diagnose/SKILL.md) announces the check,
selects the session socket and defaults to 60 seconds and 4 MiB. Respect
client permissions and any narrower request. Advice alone needs no command.
A request about an existing file stays offline.

A capture covers all visible playback openings and their reported settings
during the interval. It can reveal unrelated activity. It contains local
opening and reception numbers, elapsed milliseconds, inventory readiness,
closures, readings and the reason observation ended. No audio samples, raw
events, stream addresses, device names or sender identities are saved.
The CLI does not upload data. Explain that arguments, paths, errors and
results can reach a hosted model, including readiness and end signals.
Don't upload the file. Get agreement before extending the task or
sharing with anyone else.

Use a trusted private directory outside the repository. Supply a specific
absolute Unix socket path. There is no automatic socket lookup or retry.
The output must be new. The optional absolute stop path must also be new
and distinct. Use separate paths for stdout and stderr.

```text
volume-scout-diagnose capture --socket ABSOLUTE_SOCKET --output NEW_FILE --duration SECONDS [--max-bytes N] [--stop-file ABSOLUTE_PATH]
```

Keep stdout open and read it as JSON Lines while the command runs. For
example, a successful discovery and a subsequent manual stop could emit

```jsonl
{"event":"ready","openings":[{"opening":3,"gain":true,"ceiling":true,"mute":true,"channels":true,"map":true}]}
{"event":"end","reason":"stop"}
```

- Wait for the flushed `ready` line and check that the process is still
  running before reproducing the symptom. The booleans indicate availability
  at the latest reading of each visible opening. For example, `mute: true`
  means the mute state is known. `map` reports whether channel positions
  are available independently of the levels reported by `channels`.
  Either can be available alone. Discovery can succeed without any readings.
  A missing signal gives no evidence that activity was absent.
- The list is provisional. The client withdraws an entire opening, including
  earlier readings, when the product session excludes it, even after
  `ready`. It cannot retract a line the caller already saw. The current
  native adapter supplies no reserved-player marker of its own. Exclusion
  requires an explicit product signal. The CLI never guesses from a name.
  An identification still queued at shutdown cannot be observed.
- To stop early, create a regular file at the specified stop path and
  leave it there until the command exits. No signal is necessary. The CLI
  never creates or removes the marker. It checks before each poll and
  again when a poll returns a transition. If the marker is visible at
  that check, the CLI still withdraws any excluded opening, but records
  no new reading and sends no new `ready`. A deadline takes precedence,
  followed by a `gap` or `lost` already observed in that poll, then `stop`.
  The marker cannot cancel a write already in progress or make the CLI
  process queued events. With writable stdout, a stop or other ending
  before discovery emits only `end`.
- Wait for `end` and exit status 0 before relying on a completed run.
  Inspect the reason even on success. The file is created exclusively
  with mode 0600 (subject to umask) after observation and all processed
  withdrawals. It is flushed and synced before `end`. An error can leave
  no file or an incomplete file. On stdout failure a valid file can still
  exist. Diagnostics on stderr are separate from the JSON protocol.
- The CLI never deletes the file or marker. On refusal or cancellation,
  stop without analyzing. Otherwise, on completion stop promptly and read
  the finished file. After verified exit and use, the agent defaults to
  [removing its own temporary files](../docs/diagnosis.md#remove-the-local-files)
  even after failure. Respect requests to keep the file and always
  preserve supplied files.

## Read offline

For an unrestricted diagnosis, use the summary and verify claims with
detail. For a request limited to one opening or interval, go directly
to the corresponding filtered form with references from that file.
The CLI validates the whole file. Filtering limits returned readings.
Opening metadata, run boundaries, an earlier `before` reference and
comparisons with it may still be visible. If that exceeds the allowed
access or output, skip the call. Never base claims on excluded readings.

```text
volume-scout-diagnose read --input FILE
volume-scout-diagnose read --input FILE --opening 3
volume-scout-diagnose read --input FILE --opening 3 --from 41 --to 45
```

Each command prints one deterministic JSON object. Always check exit status.
An unknown opening, invalid arguments or a structurally incomplete file fails
without a report. Only regular files are supported. Symlinks at the final
path component are refused.

- `version` is 1. A file scopes one session with `epoch` 1. Never join
  opening numbers across files. `ready` gives the discovery reception or
  null. All references are local reception numbers. Gaps in numbering can
  include unrelated events.
- `openings` lists each retained `opening`, its `opened` and `closed`
  receptions, `first` and `last` measurement receptions and measurement
  `count`. A null closure means none was retained. A null first or last
  means no reading was retained. All openings remain unattributed.
  Optional `last_reset` gives the latest reception where contradictory
  identification invalidated an existing reference on that opening.
  Earlier rows remain anonymous. Check for a reset after the last reading
  before treating that reading as a current reference.
- The summary lists up to 128 `changes` in reception order with the
  `opening`, `before` and `received` references and three field lists
  `changed`, `interrupted` and `resumed`. `omitted` counts further such
  comparisons. First references and repeats are available in detail.
- Selecting an opening restricts `openings` and replaces `changes` and
  `omitted` with `readings`. The optional inclusive range selects rows
  after comparison. Each row includes the same references and field lists,
  `elapsed_ms` since command startup, `gain`, `ceiling`, `mute`, `channels`,
  `map` and `invalid`. A first reading has null `before`. A previous
  reference can precede the range. An empty range result establishes only
  that no retained reading matched.
- Null fields are unknown. Zero is valid. `invalid` flags a source error
  which can coexist with usable fields. Compare ordered vectors and
  positions separately. PipeWire positions are decimal SPA IDs represented
  as strings. After contradictory identification the first new reading
  includes `reset_before` with the boundary reception and has null
  `before`. Do not compare across that boundary. See the [worked example](../docs/observation-example.md).
  Multiple mixing objects can supply successive readings. These settings
  establish neither audibility nor the identity or intent of a writer.
- `end` always covers the whole capture. It gives `reason`, `elapsed_ms`,
  `last_received` (last retained measurement, possibly null) and
  `break_received` (only for `gap` or `lost`, otherwise null).
  `tail_uncertain` is always true. Pending callbacks may remain at any
  stop. A final low value cannot rule out a subsequent return.

## Limits and failure modes

| Reason | Meaning |
| --- | --- |
| `duration` | Total observation interval elapsed, including discovery. Choose 1–300 whole seconds. |
| `discovery_timeout` | No ready inventory within five seconds, if the duration allows it. |
| `stop` | The requested marker appeared. |
| `quota` | The next record would exceed the file budget, including 256 bytes reserved for the footer. Default 4 MiB, range 1,024–8,388,608 bytes. |
| `limit` | Reached a safety limit. At most 512 opening IDs, 32,768 records and 4,096 bytes per line. Stop at reception 100,000 or on unsupported field encoding. |
| `gap` / `lost` | Inventory invalidated or connection lost. No reconnect or inferred closures. |
| `reader_lost` | The output pipe closed or the ready write failed or stalled. Expect a nonzero exit and no end signal. |

Deadlines use a monotonic clock checked between polls. An idle poll waits up
to 10 ms. Each protocol write gets at most 500 ms. The process caps virtual
memory at 512 MiB or the inherited lower limit. A watchdog allows up to
three additional seconds beyond discovery or the total duration for stalled
operations and finalization. Offline reads have a 15-second watchdog. A
hard timeout or allocation failure can prevent finalization.

The private file uses canonical JSON Lines with a version header, ordered
records and a required footer. Rewriting or reformatting it can invalidate
it. The reader checks the entire bounded file, lifetimes, measurement
shapes, reception order, counts and final references before returning
evidence. Structural checks cannot authenticate the source or detect every
edit. Treat an incomplete or untrusted record as insufficient evidence.
