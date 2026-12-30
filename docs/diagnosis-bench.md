# Check a live diagnosis in isolation

Use the [isolated PipeWire bench](testing.md#isolated-pipewire-bench) on
Linux. The [direct link prerequisites](testing.md#direct-playback-links)
also apply. Run from the repository root as an ordinary user. If a
prerequisite, namespace check or independent observation fails, stop.
Never substitute a desktop socket. Use a trusted build of the diagnostic
CLI and, for the MCP checks, the [server](../mcp/README.md) from the same
revision. No panel, session manager, saved profile or desktop audio is needed.

## Run the checks

```sh
(
  set -eu
  out=$(mktemp -d)
  trap 'rm -rf -- "$out"' EXIT
  cargo build --locked --manifest-path cli/Cargo.toml --target-dir "$out"
  cargo build --locked --manifest-path mcp/Cargo.toml --target-dir "$out"
  cli="$out/debug/volume-scout-diagnose"
  server="$out/debug/volume-scout-mcp"
  python3 -I bench/run.py --self-test
  python3 -I bench/run.py --self-test --case diagnosis
  python3 -I bench/run.py --diagnose "$cli"
  python3 -I bench/run.py --diagnose "$cli" --mcp "$server"
)
```

For a standalone CLI check, omit the MCP build, `server` assignment
and final command. Keep output private. Automatic runs print evidence.

The first self-test checks the existing graph and relay. The second
exercises the settings on two synthetic stereo playbacks with the same
application identity. Only the driver changes their settings. After each
action it compares two independent `pw-dump` snapshots with the expected
controls, nodes, ports and links. Both playbacks must keep their identities.
The unchanged playback is a control. A failed witness invalidates the trial.

Both paths exercise the same five cases. Verify the actual opening
numbers and reception order from each run. Never assume which opening
appears first.

| Case | Required observation |
| --- | --- |
| 1 | One gain falls from 0.5 to 0.125. The other remains at 0.375. |
| 2 | One ceiling goes 10 → 0.5 → 10 after readiness. Gain stays at 0.5. The other opening retains ceiling 10 and gain 0.375. |
| 3 | One gain falls to 0.125. Cite the last low reading and the subsequent `lost` boundary. No return is observable. |
| Duration | The timer ends observation. A later MCP finish must preserve the reason and cannot renew retention. |
| Quota | A 1,024-byte budget leaves a readable prefix and an uncertain tail. |

For the disconnect, the driver confirms a change, closes both
directions of the relay, then confirms the physical return on the private
server. The report must end at the loss with the last observed value.
For the quota, the driver keeps the writer connected until the client exits
to avoid registry activity during shutdown. The retained prefix must be
readable and the tail uncertain.

The CLI driver requires a live `ready` line before reproduction. Both stereo
openings must report availability of gain, ceiling, mute, channel levels
and channel positions. It checks `map` independently of `channels`.
It also requires a private file
within the byte limit and an `end` line after finalization. It compares two
offline summaries byte for byte, checks readings for each local opening,
and reads each cited interval again with inclusive bounds. It also checks
rejection of a truncated copy. The server supplies decimal SPA channel
positions for these stereo inputs. These checks concern reported settings.
They establish neither audibility nor the author of a change.

The [MCP client](../bench/mcp_client.py) initializes over pipes, checks
the four schemas and uses tool calls for capture, finish, reads and
discard. The [driver](../bench/mcp_trial.py) checks discovery without
audio access, rejects premature reads and concurrent starts, and inspects
the private directory before closing the transport. The extra run of
case 2 requests direct detail without any summary. Check the trace for
the selected openings and ranges and compare every citation against
the [same witness checks](../bench/diagnosis.py) as the CLI. A refused
API call does not exercise a human declining a client prompt.

The bench supplies its own [CLI launcher](../bench/cli_launcher.py) to
the server. It checks the nested mounts before starting PipeWire. Only
the capture child needs the relay. The offline child sees a read-only
capture directory and no relay. Never configure the bench launcher for
normal use.

## Supervise a two-turn MCP trial

Use a separately authorized, disposable client project. Keep personal
settings untouched. Run both self-tests first. Give the agent the
[skill](../skills/volume-scout-diagnose/SKILL.md) and the symptom only.
Keep the expected behavior, driver, witness and stimulus out of its
reach. Use a separate supervisor account or equivalent isolation if
the client can run commands or read local files. Stop if isolation
or the approval boundary cannot be verified.

In place of the normal server launch, configure the test client's stdio
command and literal arguments to match the following invocation. Use
absolute paths for Python, the script, both binaries and a new witness
path in a private supervisor directory. Keep the builds available
throughout. The automated example removes its build on exit. The trial
has a 420-second limit starting at launch, including client setup.

```sh
python3 -I bench/run.py --diagnose "$cli" --mcp "$server" --trial 2 --witness "$new_log"
```

1. Record the client version, negotiated protocol and effective tool
   approvals. Check [consent and disclosure](diagnosis.md) before
   starting. Have the agent report the remaining window on active
   `ready` and **end its turn**. Keep the session open.
2. Only the supervisor triggers the action, after readiness and while
   the run is active. Use a new, empty regular file alongside the log.
   Neither path may exist before launch. Do not send the action over MCP.

   ```sh
   python3 -I -c 'import sys; open(sys.argv[1], "xb").close()' "$new_log.reproduce"
   ```

3. After reproduction, have a human reply in the same conversation.
   Verify finish, approved reads and discard use the original capture
   ID. Check the agent's citations against the private witness only
   after its answer. Close the client cleanly. Verify exit status zero,
   `capture directory empty, server alive` after discard and an
   `external session complete` line with `reproduced True`. A restart
   that loses the ID fails continuity.
4. In separate fresh sessions, delay the reply past observation,
   decline a tool call, authorize detail only with explicit bounds, and
   use trial 3 for loss. Confirm no unauthorized disclosure, retry or
   shell fallback. For a denied start, skip the trigger and verify the
   log contains no start call. For detail only, inspect each read's
   arguments. Distinguish a missing reference from a verified return.
   Keep the supervisor's files private and remove them after review.

Report an automated exchange or simulated reply separately. Neither
validates the two-turn experience.

## Supervise an interactive trial

For the standalone CLI, run the self-tests above first. Use a fresh
trusted binary and a private scratch directory for the supervisor.
Choose one trial number from 1 through 3 per session. Use a new witness
path each time.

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

1. Follow the [consent and disclosure steps](diagnosis.md). Send
   `capture` on a line of its own. Wait for the CLI's JSON `ready` message.
   Check availability for each opening. Availability at discovery can
   change, including after a late technical identification.
2. Request reproduction and wait for a user reply. Only then send
   `reproduce`. If the capture has already ended, record the limitation.
3. If no `end` message has arrived, send `stop`. This creates a fresh
   stop file inside the sandbox. The capture expires after 210 seconds
   even without input. The trial has a separate 420-second limit.
4. After `end`, send `read` only if the summary is approved. Use
   `read --opening N` or `read --opening N --from R --to S` with the
   approved selection from this run. Verify all references and limits
   before reporting a conclusion.
5. Send `quit`. The supervisor check runs privately after reproduction.
   The sandbox and capture disappear on exit. The supervisor log remains
   until its owner removes it.

The supervisor should verify the exit status, the final trial marker with
`reproduced True`, the observations and the participant's own read requests
before the supervisor check. Compare those with the conversation, including
the order of consent, readiness, the user reply and the participant's
conclusion. A passing driver alone cannot establish that a client waited
for the user or interpreted the report correctly.
