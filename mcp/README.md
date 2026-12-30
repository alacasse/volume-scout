# Volume Scout MCP server

Use a local agent to investigate a playback change without opening GTK
or keeping a terminal command attached to the conversation. The client
starts `volume-scout-mcp` over stdio. Starting the server and listing
tools do not start a capture or connect to PipeWire. Only the trusted
[CLI](../cli/README.md) child observes settings. For an existing file
use [offline inspection](../docs/diagnosis.md#verify-a-claim-offline)
directly. The server cannot import a file.

## Build both executables

Use a trusted revision containing both packages and the
[native build prerequisites](../docs/testing.md#prerequisites).
From the repository root, run these commands in Bash. Keep the printed
path private. Use a filesystem that allows executing binaries.

```bash
set -euo pipefail
umask 077
work=$(mktemp -d /tmp/volume-scout.XXXXXXXX)
mkdir "$work/src" "$work/captures" "$work/client"
git archive HEAD | tar -x -C "$work/src"
for package in cli mcp; do
  cargo build --locked --manifest-path "$work/src/$package/Cargo.toml" \
    --target-dir "$work/build"
done
mkdir -p "$work/client/.agents/skills" "$work/client/.codex"
cp -R "$work/src/skills/volume-scout-diagnose" "$work/client/.agents/skills/"
printf '%s\n' "$work"
```

Keep the executables and the private capture directory under your
control, outside the client project. Use absolute paths even when the
working directory changes. The server takes exactly these launch options.

```text
volume-scout-mcp --cli ABSOLUTE_CLI --socket ABSOLUTE_SOCKET --capture-dir ABSOLUTE_PRIVATE_DIRECTORY
```

Choose the approved PipeWire socket explicitly. Use an existing, dedicated
directory owned by your account with mode 0700. Do not share it between
clients. Neither paths nor command-line options are tool inputs. There is
no fallback socket, shell command, audio control or network listener.

## Example for the local Codex CLI

Two-turn behavior still needs a [human trial](../docs/diagnosis-bench.md#supervise-a-two-turn-mcp-trial)
in the chosen client. For project testing use only the isolated bench. Never
point a test client at desktop audio.

For personal use, review the exported [skill](../skills/volume-scout-diagnose/SKILL.md)
and the [disclosure guide](../docs/diagnosis.md#decide-what-to-share).
In the new **client** directory only, create `.codex/config.toml` with
the following content. Replace every `/ABS/WORK` with the printed path and
`/ABS/SOCKET` with the authorized socket. These are literal TOML strings.

```toml
[mcp_servers.volume_scout]
command = "/ABS/WORK/build/debug/volume-scout-mcp"
args = [
  "--cli", "/ABS/WORK/build/debug/volume-scout-diagnose",
  "--socket", "/ABS/SOCKET",
  "--capture-dir", "/ABS/WORK/captures",
]
enabled_tools = ["start_capture", "finish_capture", "read_capture", "discard_capture"]
default_tools_approval_mode = "prompt"
```

Start an interactive `codex` session from `"$work/client"` using an already
configured account. Codex loads [project configuration](https://developers.openai.com/codex/config-reference/)
only for trusted projects. Check the [stdio server](https://developers.openai.com/codex/mcp/)
and four tools in [`/mcp`](https://developers.openai.com/codex/cli/slash-commands/).
Invoke the [project skill](https://developers.openai.com/codex/skills/) by name.

> $volume-scout-diagnose My music gets quieter when I dictate. Explain
> what you would save and share before starting. Use only Volume Scout
> MCP for diagnosis. Wait for my agreement.

Review each proposed call and its arguments before approving it. Check
that the installed version and effective host policy support prompting.
Do not proceed if you need approval controls that are unavailable. The
skill guides the agent. The server cannot infer consent from chat. Tool
allowlists cannot distinguish a summary from detail, since both use
`read_capture`. Decline an out-of-scope call. If you cannot inspect or
control disclosure, keep the server disabled. Client access to files
or shell tools is separate from MCP and may need additional restrictions.

Follow the [two-turn procedure](../docs/diagnosis.md#run-with-an-agent).
Keep the same session open. A client that restarts the server between
turns loses the capture. Never silently retry or switch to a shell.

## Tool contract

One process owns one active or retained capture at a time. Keep the opaque
`capture_id` private and use it unchanged for all subsequent calls. Tool
success returns JSON in `structuredContent`. These example arguments
illustrate separate calls. Substitute the returned ID and authorized
references from the same capture.

| Tool | Example arguments | Result |
| --- | --- | --- |
| `start_capture` | `{"duration_s":120,"max_bytes":4194304}` | `capture_id` and either `state: ready` with `remaining_ms` and `openings`, or `state: ended` with `reason`. |
| `finish_capture` | `{"capture_id":"0123456789abcdef0123456789abcdef"}` | Stops if active. Returns the confirmed `reason` and `retention_remaining_ms`, including on repeat calls during retention. |
| `read_capture` | `{"capture_id":"0123456789abcdef0123456789abcdef","opening":3,"from":41,"to":45}` | Direct [CLI detail report](../cli/README.md#read-offline) for one opening and inclusive reception range. No prior summary needed. |
| `read_capture` | `{"capture_id":"0123456789abcdef0123456789abcdef"}` | Optional cross-opening summary. Omit this call unless approved and needed. |
| `discard_capture` | `{"capture_id":"0123456789abcdef0123456789abcdef"}` | Stops if necessary, removes known files and invalidates access. Check for `discarded: true`. |

Use whole seconds from 1 to 300, including discovery. Optional `max_bytes`
defaults to 4,194,304 and accepts 1,024–8,388,608. The [CLI limits](../cli/README.md#limits-and-failure-modes)
also apply. Use positive integers for all three detail selectors with
`from <= to`. Read only after finalization. A ready flag reports availability.
Check the final detail for withdrawals, missing fields and interruptions.
A successful finish may report `lost` even when a stop was requested.
The last reading before that boundary cannot establish a later return.

The server permits up to 16 CLI launches (starts and reads combined)
in a rolling second. On `rate_limited`, stop the burst. Finish and discard
remain available. A CLI JSON report can occupy at most 256 KiB including
the trailing newline, before MCP adds text and structured representations.
A client may impose a smaller limit.

On `isError`, check `structuredContent.code`. Leave another capture alone on `busy`.
For `not_finalized`, confirm finish before reading. On `capture_failed`,
withhold conclusions. For `report_too_large` or a client-truncated result,
use smaller approved ranges only if the necessary references are known.
An invalid, expired, discarded or previous-process ID cannot recover a
capture. Stop on `unknown_capture`.

## Discard and disable

Discard as soon as you finish, or immediately on cancellation. With the
server open, cleanup is scheduled ten minutes after capture ends even
without another call. Reads do not extend retention. Closing the transport
also triggers cleanup. Keep the client open through the discard response
to confirm deletion. Local deletion does not erase client logs or chat.

To disable, exit the session and set `enabled = false` in the example
server table or remove that table. Remove the copied skill from the
temporary client project. Restart the client and check that the server
is no longer active. Retire the disposable source and build copies once
you no longer need them.

A crash or forced exit can leave files behind. A failed CLI child may
leave partial output or a file the server cannot reliably attribute to
that run. If an entry moves or is replaced, the server cannot confirm
deletion of the original. Restarting the server does not confirm cleanup.

On `cleanup_incomplete`, wait for the server and its children to exit.
Check locally, only inside the original private capture directory. Do
not search elsewhere for moved files. A run can leave a `scout-…`
directory containing `capture.jsonl` and a `stop` marker. Verify ownership,
file types and which entries belong to the run before removing them.
Leave unknown entries, replacements and symlinks alone. Remove directories
only when empty. Never recursively clear the capture directory.
