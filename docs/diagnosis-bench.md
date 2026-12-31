# Check a live diagnosis in isolation

Use the [isolated PipeWire bench](testing.md#isolated-pipewire-bench) on
Linux. The [direct link prerequisites](testing.md#direct-playback-links)
also apply. Run from the repository root as an ordinary user. If a
prerequisite, namespace check or independent observation fails, stop.
Never substitute a desktop socket. Use a trusted build of the diagnostic
CLI. No panel, session manager, saved profile or desktop audio is needed.

## Run the checks

```sh
(
  set -eu
  out=$(mktemp -d)
  trap 'rm -rf -- "$out"' EXIT
  cargo build --locked --manifest-path cli/Cargo.toml --target-dir "$out"
  cli="$out/debug/volume-scout-diagnose"
  python3 -I bench/run.py --self-test
  python3 -I bench/run.py --self-test --case diagnosis
  python3 -I bench/run.py --diagnose "$cli"
)
```

Keep output private. Automatic runs print evidence.

The first self-test checks the existing graph and relay. The second
exercises the settings on two synthetic stereo playbacks with the same
application identity. Only the driver changes their settings. After each
action it compares two independent `pw-dump` snapshots with the expected
controls, nodes, ports and links. Both playbacks must keep their identities.
The unchanged playback is a control. A failed witness invalidates the trial.

The final command runs five cases. Verify the actual opening
numbers and reception order from each run. Never assume which opening
appears first.

| Case | Required observation |
| --- | --- |
| 1 | One gain falls from 0.5 to 0.125 without a return before stop. The other remains at 0.375. |
| 2 | One ceiling goes 10 → 0.5 → 10 after readiness. Gain stays at 0.5. The other opening retains ceiling 10 and gain 0.375. |
| 3 | One gain falls to 0.125. Cite the last low reading and the subsequent `lost` boundary. No return is observable. |
| Duration | The idle capture ends with `duration` after two seconds. The finished file is readable. |
| Quota | A 1,024-byte budget leaves a readable prefix and an uncertain tail. |

For the disconnect, the driver confirms a change, closes both
directions of the relay, then confirms the gain returned on the private
server. Only the witness sees that return. The report must end at the
loss with the last observed value.
For the quota, the driver keeps the writer connected until the client exits
to avoid registry activity during shutdown. The retained prefix must be
readable and the tail uncertain.

The [driver](../bench/diagnosis.py) requires a live `ready` line before
reproduction, while the output file is still absent. Both stereo
openings must report availability of gain, ceiling, mute, channel levels
and channel positions. It checks `map` independently of `channels`.
Opening numbers must be distinct positive integers and the availability
flags must be booleans. The driver requires a private file within the
byte limit and an `end` line after finalization. It compares two offline
summaries byte for byte, checks the detail against the summary, verifies
unique measurement receptions across openings and queries each cited
interval again with inclusive bounds. Only case 3 has a break reception,
which must follow the last measurement. The driver also checks rejection
of a truncated copy. PipeWire supplies decimal SPA channel
positions for these stereo inputs. These checks concern reported settings.
They establish neither audibility nor the author of a change.

## Supervise an interactive trial

Run both self-tests first. Set `binary` to a trusted executable that
will remain available. The example above removes its build on exit.
Choose one `number` from 1 through 3 per session and a fresh `new_log`
path in a private supervisor directory. Use separate runs of cases 2
and 3 to check a visible return and a loss before return.

```sh
python3 -I bench/run.py --diagnose "$binary" --trial "$number" --witness "$new_log"
```

Keep the terminal open. A client using an execution tool needs a persistent
process with writable stdin, such as a pseudo-terminal. The launcher passes
only pipes to the outer sandbox. The CLI runs in a second sandbox. Capture
can reach the private relay and a disposable output directory. Offline
reads mount that directory read-only with no relay. The CLI never receives
a path supplied through the interactive prompt.

Give the participant only the [skill](../skills/volume-scout-diagnose/SKILL.md),
the symptom, the commands below and access to the trial terminal. Keep the
driver, expected results and witness log separate. The log is created
exclusively with mode 0600. Anyone with shell access as its owner could
still open it. Use a supervisor-controlled terminal for a blind test.
Automatic mode prints evidence and is unsuitable for a blind trial.

Use the [ordinary diagnosis request](diagnosis.md#run-with-an-agent)
with the skill already supplied. For example, “My music gets quieter
when I dictate. Use Volume Scout to find out what's happening.”
The trial terminal replaces direct CLI access. It fixes the socket,
paths and **210-second** capture limit in place of the usual 60 seconds.
Use only this terminal. The driver simulates the gesture. Never ask for
real dictation or touch desktop audio.

1. Briefly announce the observation and actual limit. Send `capture`
   once without another approval. Wait for valid JSON `ready` while
   capture is active. Check availability for each opening. A late
   exclusion can still withdraw one.
2. Invite the participant to signal when to simulate dictation. Wait
   for that reply while monitoring status. Only then, if still active,
   send `reproduce` once. Record whether capture stays active through
   the exchange. If it ends early, record the limitation and skip any
   remaining stimulus.
3. After “Reproduction complete.” and the participant's “I'm done”,
   send `stop` if still running. It creates a fresh marker in the sandbox.
   Monitor for `end` even before the reply. On cancellation, stop promptly
   if active and quit without any participant read. The trial itself has
   a 420-second limit and accepts at most 4,096 bytes of input.
4. The driver verifies CLI exit before forwarding `end`. Check the reason.
   For an ordinary completed request, send `read`, then verify the
   evidence with `read --opening N` or
   `read --opening N --from R --to S` without reconfirmation. For an
   interval alone, request it directly even if the terminal suggests a
   summary. Keep comparisons within the requested bounds.
5. Send `quit`. The sandbox and capture disappear on exit. The supervisor
   log remains until its owner removes it. After reproduction the driver
   independently checks the file on quit, even if the participant
   cancelled. Test cancellation before reproduction for a run with
   no offline reads at all.

For completed reproductions, verify the exit status, the final trial marker with
`reproduced True`, the observations and the participant's own read requests
before the `supervisor verification` marker. Reads after that marker
are the driver's private checks and cannot support the participant's
answer. Compare the participant's requests with the conversation, including
the initial request, active readiness, user replies and conclusion.
Record useful questions, client permissions and redundant approvals
separately. A passing driver alone cannot establish that a client waited
for the user or interpreted the report correctly.
