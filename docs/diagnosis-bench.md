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
  python3 -I bench/run.py --self-test
  python3 -I bench/run.py --self-test --case diagnosis
  python3 -I bench/run.py --diagnose "$out/debug/volume-scout-diagnose"
)
```

The first self-test checks the existing graph and relay. The second
exercises the settings on two synthetic stereo playbacks with the same
application identity. Only the driver changes their settings. After each
action it compares two independent `pw-dump` snapshots with the expected
controls, nodes, ports and links. Both playbacks must keep their identities.
The unchanged playback is a control. A failed witness invalidates the trial.

The last command runs five captures. It checks a gain change, a ceiling
round trip at constant gain, a disconnect, idle expiry and a 1,024-byte
quota. For the disconnect, the driver confirms a change, closes both
directions of the relay, then confirms the physical return on the private
server. The report must end at the loss with the last observed value.
For the quota, the driver keeps the writer connected until the client exits
to avoid registry activity during shutdown. The retained prefix must be
readable and the tail uncertain.

The driver requires a live `ready` line before reproduction. Both stereo
openings must report availability of gain, ceiling, mute, channel levels
and channel positions. It checks `map` independently of `channels`.
It also requires a private file
within the byte limit and an `end` line after finalization. It compares two
offline summaries byte for byte, checks readings for each local opening,
and reads each cited interval again with inclusive bounds. It also checks
rejection of a truncated copy. The server supplies decimal SPA channel
positions for these stereo inputs. These checks concern reported settings.
They establish neither audibility nor the author of a change.

## Supervise an interactive trial

Run the self-tests above first. Use a fresh trusted binary and a private
scratch directory for the supervisor. Choose one trial number from 1
through 3 per session. Use a new witness path each time.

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
4. After `end`, send `read` for the summary. Use `read --opening N` or
   `read --opening N --from R --to S` with numbers from this run. Verify
   all references and limits before reporting a conclusion.
5. Send `quit`. The supervisor check runs privately after reproduction.
   The sandbox and capture disappear on exit. The supervisor log remains
   until its owner removes it.

The supervisor should verify the exit status, the final trial marker with
`reproduced True`, the observations and the participant's own read requests
before the supervisor check. Compare those with the conversation, including
the order of consent, readiness, the user reply and the participant's
conclusion. A passing driver alone cannot establish that a client waited
for the user or interpreted the report correctly.
