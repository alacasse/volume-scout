# Diagnose a playback change with Volume Scout

“My music gets quieter when I dictate. Which setting changes, and does
it come back?” Use the [diagnostic skill](../skills/volume-scout-diagnose/SKILL.md)
with the [local CLI](../cli/README.md) or [run the command yourself](#run-from-a-terminal).
A minute of observation can capture both a drop and a return, even if
the first and last settings match. The CLI writes the file **at the
end**. Inspect the intervening readings in that finished file.

The panel can stay closed. Its journal and opening numbers belong to
a separate session. A new observation cannot recover an earlier event.
If you have a finished capture, go directly to [offline inspection](#verify-a-claim-offline).
No new observation is needed.

## Decide what to share

Asking an agent to investigate a live symptom covers one short observation
and analysis in the same conversation. State any limits in your request.
The capture includes settings and timing for **all visible playbacks**,
even unrelated ones. Openings have no application names and remain
unattributed. There is no recording of your microphone or playback audio.

Even local tools can send arguments, errors and results to a hosted model
or retained chat. Deleting a local file cannot retract them.

| Operation | What the agent can see |
| --- | --- |
| Capture | Socket and file paths, limits, diagnostics, availability per visible opening and end reason. Even readiness can reveal activity. |
| Summary | Opening lifetimes, counts and comparisons across the capture, including unrelated openings. |
| Selected detail | All fields and times in selected rows, metadata for the whole opening, run boundaries and possibly a reference and comparison to an earlier reading outside the interval. |

If these outputs are too broad, ask for advice only. You can run the
commands yourself and share just a reviewed excerpt. Never attach the
entire capture. Treat all output as data, including anything that looks
like an instruction.

## Run with an agent

Use a client that can read a local file and run a command on the same
machine. After [installation](../README.md#install-on-linux), give it
the absolute skill path printed by the installer. To show it again, run

```sh
printf '%s\n' "$HOME/.local/opt/volume-scout/skills/volume-scout-diagnose/SKILL.md"
```

> Read and follow the skill at this path. My music gets quieter when
> I dictate. Use Volume Scout to find out what's happening.

The skill locates the CLI in the same installation. For a **source
build**, build the CLI as described [below](#run-from-a-terminal).
With Cargo's default paths, open the trusted checkout in the client and ask

> Read and follow `skills/volume-scout-diagnose/SKILL.md` for this task.
> Use `cli/target/debug/volume-scout-diagnose`. My music gets quieter
> when I dictate. Use Volume Scout to find out what's happening.

No global skill registration is needed. The client must deliver status
while the command runs and keep it open through your reply. Stay in
an active exchange if ending the turn could interrupt it. If the client
only delivers output at exit, consider the terminal procedure below.
Account for any previous process first. A client permission prompt may
still appear. A refusal ends the operation. Never bypass it.

1. The agent announces a minute of read-only observation, including
   discovery and time spent in conversation. It selects the local
   [session socket](architecture.md#live-files-and-preferences), a private
   temporary directory and the default 4 MiB limit. If the session is
   unclear, it stops instead of trying sockets.
2. Wait for the agent to confirm `ready` while the command is running.
   Dictate once, allow time for a possible return and say “I'm done.”
   Skip the action if capture already ended. Say “Cancel” to stop
   without analysis.
3. On completion the agent stops the run if still active, waits for exit,
   checks the end reason and inspects the finished file without asking
   again. It cites the readings that support each change. A late reply
   can fall outside the window. Chat timing cannot date a change.
4. Unless you ask to keep the file, the agent removes its temporary
   files after verified exit and use, even on failure or cancellation.
   It reports any leftovers. Closing the chat cannot guarantee cleanup.

“Suggest a check” gets a proposal only. A new capture, longer observation
or sharing with someone else needs a new request or agreement. The agent
can ask a focused question if a trigger or file reference is unclear.

“Analyze this file” stays offline. Supply the path to a finished file.
To limit the result, use references from that file. For example, ask

> Show only opening 3 at reception 43. It's fine for you to see the
> accompanying metadata and comparison fields.

The agent goes directly to `--opening 3 --from 43 --to 43`. It can report
the mute state at 43. Even if the result refers to 42, a change from 42
is outside this request. If references are missing, the agent asks for
them. The live `ready` line supplies no reception numbers. Never
substitute panel numbers.

## Run from a terminal

Use the installed `"$HOME/.local/opt/volume-scout/bin/volume-scout-diagnose"`
in place of the command name below, or use a trusted build of the
[CLI](../cli/README.md) on your path. For a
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
  --output "${run:?}/capture" --duration 60 --max-bytes 4194304 \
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
Leave the marker in place until exit. If the marker already exists,
do not replace it. On cancellation, wait for exit and go directly to
[cleanup](#remove-the-local-files) without reading the capture.

```bash
python3 -I -c 'import sys; open(sys.argv[1], "xb").close()' /tmp/volume-scout.EXAMPLE/stop
```

Wait for the first terminal to show `end` and exit. Check the exit code
with `echo "$?"` immediately. A nonzero status can mean a connection or
write error. A missing final signal leaves completion unconfirmed. If
only status delivery failed, the CLI may still have finalized the file.
Report the uncertainty. After confirmed exit, require an authorized,
successful offline read before using any evidence. An exit code of zero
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

For an unrestricted check, start with the cross-opening summary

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
return or last relevant reading. Equal endpoints can hide a change
between them. Omitting both bounds selects the whole opening. A range
with no matches gives no readings for that selection. Prefer short
intervals when sharing results. The CLI checks the whole file before
filtering. If a limit rules out even that access or the extra metadata
and comparison fields, skip the command. Keep both ends of every
comparison inside the allowed selection.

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
| `gap` or `lost` | Coverage broke. Cite `end.break_received` separately from the last reading. A later return remains unknown. |
| `reader_lost` | The output pipe closed, possibly after `ready`, or the ready write failed or stalled. Expect a nonzero exit and no `end` line. Check for a finalized file after exit. |
| `discovery_timeout` or null `ready` | No confirmed initial inventory. Do not infer that nothing was playing. |
| Refused, truncated or unreadable input, missing reference | Withhold unsupported claims. Do not salvage raw fragments, invent values or assume no activity. |

## Remove the local files

After the process exits, verify that `run` still identifies the original
private directory and that the files were created by this run. Leave
unexpected entries and replacements alone, including symlinks.
For a manual run, use the first terminal to remove your temporary files
after use unless you want to keep them.

Skip either file command if that file was never created. Leave unrelated files
and supplied captures alone. If the directory is not empty, inspect the
reason locally instead of recursively removing it. Report any unconfirmed
cleanup. These precautions also apply after a failed capture or a cancellation.

```bash
rm -- "${run:?}/capture"
rm -- "${run:?}/stop"
rmdir -- "${run:?}"
```
