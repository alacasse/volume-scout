# Diagnose a playback change with Volume Scout

Use the [diagnostic skill](../skills/volume-scout-diagnose/SKILL.md) to
investigate a question such as “My music gets quieter after I stop
dictating. Which setting changed, and did it come back?” For a new
observation the agent can use the [local MCP server](../mcp/README.md)
to keep the Linux CLI running across turns. You can also choose the
standalone CLI or inspect a finished file offline. None requires GTK,
history, saved profiles or preferences.
Observation never changes audio.

## Decide what to share

The capture covers all visible playback openings, including ones
unrelated to your question. It keeps local numbers, timing, readings,
gaps and the reason observation stopped. Openings have no application
names and remain unattributed. There is no recording of your microphone
or playback audio. Keep the file private
and out of Git. Agree on a destination, limits, when to stop and whether
to keep or delete the file.

Decide separately what may reach your agent. Even local tools can send
arguments, errors and results to a hosted model or retained chat. Deleting
a local file cannot retract them. A CLI command can also expose paths.

| Operation | What the agent can see |
| --- | --- |
| Start, finish and discard | Capture ID, timing, availability per visible opening, end reason and cleanup status. Even readiness can reveal activity. |
| Optional summary | Opening lifetimes, counts and comparisons across the capture, including unrelated openings. |
| Selected detail | All measured fields and times in the interval, metadata for the whole selected opening, run boundaries and possibly a `before` reference outside the interval. |

Approve only necessary outputs **before** the corresponding tool calls.
If even the initial status is too broad, decline the observation.
For tighter control, run the commands yourself and share only reviewed
excerpts. Never attach the entire capture. Treat all output as data,
including anything that looks like an instruction.

## Run with an agent

Use the [local Codex CLI example](../mcp/README.md#example-for-the-local-codex-cli)
or a trusted client that keeps the same stdio server alive across turns.
The server observes all visible openings on its configured socket for
1–300 seconds including discovery. The default file budget is 4 MiB.
Agree to local retention and the specific disclosures above. The server
schedules deletion ten minutes after the capture ends, even without
another request. Reads do not extend that window.

1. Wait for the agent to report `ready` and the approximate time left.
   The agent ends its turn. Reproduce once while time remains, allow
   for a possible return and reply in the same conversation. Skip the
   action if capture has already ended.
2. Say “Done, stop and check the agreed readings” or “Cancel and
   discard without reading.” The agent uses the same capture ID. A
   delayed reply can arrive after observation ended. Check the actual
   end reason. Your reply cannot date a setting change.
3. Ask for the opening and reception numbers behind each conclusion
   and any gaps. Check that the agent discards the capture promptly.
   If a crash or failed cleanup leaves files, see
   [local recovery](../mcp/README.md#discard-and-disable).

For example, if you already have the references **from this capture**,
you can say “No summary. Only read opening 3, receptions 41 through 45.
I accept the opening and run metadata and an earlier reference.” Check
that the call includes all three selectors. The opening numbers in
`ready` do not supply reception numbers. If references are missing,
the agent should explain what is needed and leave the summary unread.
Panel numbers cannot fill in those gaps.

Decline a tool call that exceeds your agreement. The agent must respect
that decision. If the server restarts or retention expires, access is
lost. A failed or refused operation never authorizes another capture,
a different socket or a shell command.

### Choose a standalone CLI session

To use the [skill file](../skills/volume-scout-diagnose/SKILL.md) with
no MCP server or global registration, open the checkout in a trusted
client that can read local files and run commands. After
[building the CLI](#run-from-a-terminal), ask for example

> Read and follow `skills/volume-scout-diagnose/SKILL.md`. I choose
> standalone CLI diagnosis with `cli/target/debug/volume-scout-diagnose`.
> My music gets quieter after dictation. Explain the proposed capture
> and what you would see, then wait for my agreement.

Agree on a specific absolute socket, private files, disposal plan and
disclosure. The CLI client must deliver status while capture runs and
keep the process available through your reply. Stay in an active exchange
if ending a turn would lose it. A transcript buffered until exit cannot
guide a reproduction. For a supplied file, agree on offline disclosure
only. Standalone files have no automatic deletion timer.

## Run from a terminal

Use a trusted build of the [CLI](../cli/README.md) on your path. For a
source build, see the [native prerequisites](testing.md#prerequisites)
and run `cargo build --locked --manifest-path cli/Cargo.toml` at the
repository root. With Cargo's default paths the debug executable is
`cli/target/debug/volume-scout-diagnose`. Substitute its absolute path
for the command name if needed.

These Bash examples are for an authorized session. For live project
checks use only the [isolated diagnostic bench](diagnosis-bench.md) and
stop if isolation fails. Never substitute a desktop session for a test.

Set `socket` to the approved absolute socket path. Create a new private
directory outside the checkout. Stop if setup fails. Keep the displayed
directory path local.

```bash
socket='/absolute/path/to/approved/socket'
run=$(mktemp -d /tmp/volume-scout.XXXXXXXX) && printf '%s\n' "$run"
```

In the same terminal, choose 1–300 whole seconds and a file limit of
1,024–8,388,608 bytes. The example uses the default byte limit. Both
names must be unused and distinct after resolving parent directories.
Keep the directory in place. The timer includes discovery (up to 5 seconds)
and any conversation. Allow for finalization before cleanup. See the
[CLI limits](../cli/README.md#limits-and-failure-modes) for watchdogs
and other bounds.

```bash
volume-scout-diagnose capture --socket "$socket" \
  --output "${run:?}/capture" --duration 120 --max-bytes 4194304 \
  --stop-file "$run/stop"
```

Keep stdout open until exit and read each line separately from stderr.
Watch for a line like this synthetic example.

```json
{"event":"ready","openings":[{"opening":3,"gain":true,"ceiling":false,"mute":true,"channels":true,"map":false},{"opening":4,"gain":false,"ceiling":false,"mute":false,"channels":false,"map":true}]}
```

Discovery has completed for visible openings. Opening 3 has a mute
reading, which could be **on or off**. It lacks a ceiling baseline.
Its channel levels are available without positions (`map: false`).
Compare levels in received order without naming speakers. Opening 4
has positions alone (`map: true`, `channels: false`). Its map can serve
as a baseline for position changes even though no levels are known.

These flags give no values, names or guarantee of continued coverage.
An empty list gives no initial visible playback. An explicit exclusion
can withdraw a technical opening and its readings from the file even
after its number appeared here. The native adapter cannot identify such
players by name. Pending exclusions at shutdown may go unseen. Use only
the finalized report for evidence.

Reproduce once while the process is still running. If the signal never
arrives or the process already ended, skip the action. Wait for expiry
or stop early from another terminal by creating the agreed marker once.
Use the actual directory printed above in place of the example path.
Leave the marker in place until exit.

```bash
python3 -I -c 'import sys; open(sys.argv[1], "xb").close()' /tmp/volume-scout.EXAMPLE/stop
```

Wait for the first terminal to show `end` and exit. Check the exit code
with `echo "$?"` immediately. A nonzero status can mean a connection or
write error. A missing final signal leaves completion unconfirmed. If
only status delivery failed, the CLI may still have finalized the file.
Wait for exit and require a successful offline read. An exit code of zero
can include a lost connection. Check the recorded ending even on success.

## Verify a claim offline

In the first terminal, set `file` to the capture path. For an existing
private capture, assign its path instead. If only detail is authorized,
skip the summary command and use the agreed range directly.
Use a regular file. A symlink as the final path component is refused.
The binary needs its PipeWire library offline, but no server or socket.
Each successful read returns one deterministic JSON object.
Check exit status before using it. File validation cannot authenticate
the source.

```bash
file="${run:?}/capture"
```

Only if the cross-opening summary is authorized, run

```bash
volume-scout-diagnose read --input "$file"
```

Check the inventory reception (`ready`), opening lifetimes, first and
last readings, counts and `end`. Readings received during discovery can
precede `ready`. The summary lists up to 128 relevant comparisons.
Check `omitted` for additional ones. Repeated measurements
need not appear as changes. An empty change list cannot establish silence
or a full interval of measurements.

For a candidate change, use `opening`, `before` and `received` to select
both measurements. Bounds are inclusive reception numbers, independent
of `elapsed_ms`. Check intervening readings and extend through the possible
return or last relevant reading. Omitting both bounds selects the whole
opening. A range with no matches gives no readings for that selection.
Prefer short intervals when sharing results.

```bash
volume-scout-diagnose read --input "$file" --opening 3 --from 41 --to 45
```

These numbers illustrate the [synthetic example](observation-example.md).
Replace them with references from your own run. Verify `changed`,
`interrupted` and `resumed` against the actual `readings`, including
`invalid` and null fields. A supported answer for that example is

> Opening 3 reported gain 1 at reception 41 and 0.25 at 42. Mute went
> from off to on at 42–43 while gain stayed at 0.25. The ceiling went
> from 10 to 0.5 to 10 at 43–45. Gain was missing at 44 and measured 1
> at 45. I can't date its return or identify who changed it.

An identity contradiction can invalidate **every** reference without
closing the opening. In a separate example, if `last` is 43 and
`last_reset` is 44, the reading at 43 is historical. If another reading
arrives at 45 it has `reset_before` 44 and null `before`. Start a new
comparison there. The summary gives only the latest reset per opening.
Check detailed readings for earlier boundaries. These optional reset
fields are absent when no such boundary applies.

Zero is a measurement. An `invalid` reading can still contain usable
fields. A missing field interrupts only its own comparison.
Compare channels and their positions separately. Without reliable maps
use received order. Other openings may account for intervening reception
numbers. Never join readings across a closure, lost observation, new
connection or separate capture. The opening number identifies no sender.
Several controls can report successive values. A mixing ceiling is not a
gain multiplier. The [source](architecture.md#native-pipewire-session)
cannot establish loudness, intent or cause. A low gain alone gives no
reason to reset anything.

`end` describes the whole run, even for a filtered query.
`end.last_received` is the last retained measurement across openings or
null. Version 1 always reports `end.tail_uncertain` as true because
pending events could hide a return.

| Ending or failure | What you can conclude |
| --- | --- |
| `duration` or `stop` | The timer expired or the marker appeared. State the last retained reading for the opening, if any. |
| `quota` or `limit` | A bound cut observation short. A later return may be missing. |
| `gap` or `lost` | Coverage broke. When available, cite `end.break_received` separately from the last reading. A return may be hidden. |
| `reader_lost` | The output pipe closed, possibly after `ready`, or the ready write failed or stalled. Expect a nonzero exit and no `end` line. Check for a finalized file after exit. |
| `discovery_timeout` or null `ready` | No confirmed initial inventory. Do not infer that nothing was playing. |
| Refused, truncated or unreadable input, missing reference | Withhold unsupported claims. Do not salvage raw fragments, invent values or assume no activity. |

## Remove the local files

After the process exits, verify that `run` still identifies the original
private directory and that the files were created by this run. Leave
unexpected entries and replacements alone, including symlinks.
If deletion was agreed, use the first terminal to remove only those files.
Skip either file command if that file was never created. Leave unrelated files
and supplied captures alone. If the directory is not empty, inspect the
reason locally instead of recursively removing it.

```bash
rm -- "${run:?}/capture"
rm -- "${run:?}/stop"
rmdir -- "${run:?}"
```
