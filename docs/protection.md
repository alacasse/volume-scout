# Optional Codex playback rule

The background component is a WirePlumber extension. The system's
`wireplumber.service` loads two user files. Volume Scout supplies neither a
replacement for WirePlumber nor a separate systemd unit.

**Use this rule only if you want matching streams to open at gain 1.**
It can make a deliberately quiet stream louder. For other targets or
uncertain identities, use the [panel](../README.md) for inspection.

## What runs

| Source | Responsibility |
| --- | --- |
| [90-codex-gain.conf](../audio/90-codex-gain.conf) | Requests the optional Lua component and sets `application.id` to `local.codex.playback` for matching streams. This normally separates their saved state from Chromium. |
| [codex-gain.lua](../audio/codex-gain.lua) | Registers `node/codex-gain` after `node/restore-stream`. On a matching new node, writes only `Props.volume = 1.0`. |

Both match `Stream/Output/Audio` named `Chromium` from the binary `ChatGPT`
or `ChatGPT (deleted)`. A new separate profile can start with default channel
and mute settings. After that, WirePlumber remembers them independently.
The hook never checks for dictation or a user-selected gain. It does not
monitor later changes on an open stream. Closing the panel leaves it active.

**Shared profiles matter.** WirePlumber can prioritize a role such as
`Notification` over the app ID. Changing the gain can affect
another app's next notification. The panel can label a live
stream **Codex / ChatGPT** by binary alone, even without this configuration.
Neither that label nor the existence of a separate profile proves that the
hook loaded.

## Inspect or try the rule

Start with the [isolated tests](testing.md). The following paths correspond
to the tested WirePlumber 0.5 user layout. Run these read-only checks from
the repository root on a systemd desktop to compare an existing setup.

```sh
config="${XDG_CONFIG_HOME:-$HOME/.config}/wireplumber/wireplumber.conf.d"
scripts="${XDG_DATA_HOME:-$HOME/.local/share}/wireplumber/scripts"
systemctl --user show wireplumber.service -p ActiveState -p SubState
cmp audio/90-codex-gain.conf "$config/90-codex-gain.conf"
cmp audio/codex-gain.lua "$scripts/codex-gain.lua"
```

A missing file means that copy was not found there. If a file differs,
inspect the local changes first. A configuration without a working Lua
script can separate the profile while leaving its low gain untouched.

For a **fresh user installation** with neither file present, use the paths
above. Create both directories if needed. Copy `audio/codex-gain.lua` to
`$scripts/` first, then `audio/90-codex-gain.conf` to `$config/`. Keep
existing installations and unrelated fragments intact. Start a new login
session to load the files. Restarting WirePlumber mid-session can interrupt
playback.

Check the next matching stream after dictation ends. A closed profile can
still read `0.25` until playback resumes and the saved state catches up.
Compare the reopened stream's gain, mute and channels with the expected
values. A running service and matching files alone cannot establish that
the hook ran.

To disable the rule, move its configuration fragment outside the configuration
directory and start a new session. This also removes the identity override,
so the shared Chromium settings may apply again. For full removal, move the
Lua file out of the scripts directory too. Restore any previous pair you
backed up. Leave saved profiles and panel history alone. Removing the rule
does not undo past gain changes.
