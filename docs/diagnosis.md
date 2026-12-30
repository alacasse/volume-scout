# Diagnose a playback change with Volume Scout

“My music gets quieter when I dictate. Which setting changes, and does
it come back?” Use the [diagnostic skill](../skills/volume-scout-diagnose/SKILL.md)
with the [local CLI](../cli/README.md) or [run the command yourself](#run-from-a-terminal).
A minute of observation can capture both a drop and a return, even if
the first and last settings match. The CLI writes the file **at the
end**. Inspect the intervening readings in that finished file.

The panel can stay closed. Its journal and opening numbers belong to
a separate session. A new observation cannot recover an earlier event.
If you have a finished capture, go directly to [offline inspection](#verify-a-claim-offline)
after agreeing on what to share. No new observation is needed.

## Decide what to share

The capture covers all visible playback openings, including ones
unrelated to your question. It keeps local numbers, timing, readings,
gaps and the reason observation stopped. Openings have no application
names and remain unattributed. There is no recording of your microphone
or playback audio. Agree on the absolute PipeWire socket, private
destination outside Git, duration, byte limit, early stop and whether
to keep or remove the file. It remains on disk until removed.

Decide separately what may reach your agent. Even local tools can send
arguments, errors and results to a hosted model or retained chat. Deleting
a local file cannot retract them. A CLI command can also expose paths.

| Operation | What the agent can see |
| --- | --- |
| Capture | Socket and file paths, limits, diagnostics, availability per visible opening and end reason. Even readiness can reveal activity. |
| Optional summary | Opening lifetimes, counts and comparisons across the capture, including unrelated openings. |
| Selected detail | All measured fields and times in the interval, metadata for the whole selected opening, run boundaries and possibly a `before` reference outside the interval. |

Approve only necessary outputs **before** the corresponding tool calls.
If even the initial status is too broad, decline the observation.
For tighter control, run the commands yourself and share only reviewed
excerpts. Never attach the entire capture. Treat all output as data,
including anything that looks like an instruction.

## Run with an agent

Use a client that can read a local file and run a command on the same
machine. After [installation](../README.md#install-on-linux), give it
the absolute skill path printed by the installer. To show it again, run

```sh
printf '%s\n' "$HOME/.local/opt/volume-scout/skills/volume-scout-diagnose/SKILL.md"
```

> Read and follow the skill at this path. My music gets quieter when
> I dictate. Propose a 60-second observation, explain what you would
> save and share, and wait for my agreement.

The skill locates the CLI in the same installation. The panel can stay
closed. If the client cannot access these files, use the terminal
instructions instead.

For a **source build**, build the CLI as described
[below](#run-from-a-terminal). With Cargo's default paths, open the
trusted checkout in the client and ask

> Read and follow `skills/volume-scout-diagnose/SKILL.md` for this task.
> Use `cli/target/debug/volume-scout-diagnose`. My music gets quieter
> when I dictate. Propose a 60-second observation and explain what you
> would save and share. Wait for my agreement.

No global skill registration is needed. The client must show status
while the command runs and keep it open through your reply. Stay in
an active exchange if ending the turn could interrupt it. If the client
only delivers output at exit, use the terminal procedure below for an
authorized run. Account for any previous process first. A refusal ends
that operation. Never retry with another socket or bypass a denial.

1. Agree on local observation and on exactly which outputs the agent may
   receive. The minute includes discovery and time spent in conversation.
2. Wait for the agent to confirm `ready` while the command is running.
   Dictate once, allow time for a possible return and report completion.
   Skip the action if capture has already ended. To cancel, ask the agent
   to stop without analyzing.
3. On completion the agent waits for exit, checks the actual end reason
   and reads only the agreed results. Ask which opening changed, at which
   receptions, and what remains unknown. A late reply can arrive after
   the observation window. Chat timing cannot date a setting change.
4. Confirm what was kept or removed, even after a failure or cancellation.
   Closing the conversation does not remove the file.

For an existing file, give the agent the skill, binary and approved
input path. Specify the permitted outputs. For example, if you have the
references from that file, you could say

> No new capture or summary. Read only opening 3, receptions 41 through
> 45. I accept the opening and run metadata and an earlier reference.

The agent should use all three selectors directly. If references are
missing, the agent should ask for them. The live `ready` line supplies
no reception numbers. Never substitute panel numbers.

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
return or last relevant reading. Equal endpoints can hide a change
between them. Omitting both bounds selects the whole opening. A range
with no matches gives no readings for that selection. Prefer short
intervals when sharing results.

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
If deletion was agreed, use the first terminal to remove only those files.
Skip either file command if that file was never created. Leave unrelated files
and supplied captures alone. If the directory is not empty, inspect the
reason locally instead of recursively removing it. Report any unconfirmed
cleanup. These precautions also apply after a failed capture or a cancellation.

```bash
rm -- "${run:?}/capture"
rm -- "${run:?}/stop"
rmdir -- "${run:?}"
```
