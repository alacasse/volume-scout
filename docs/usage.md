# Using the panel

[Start Volume Scout](installation.md) and look for the affected application.
A displayed gain of `0.25` (or `0,25` depending on your number format) means
the stream's amplitude is multiplied by 0.25. A gain of 1 leaves it unchanged.

## Read the panel

| English | French | Meaning |
| --- | --- | --- |
| **Active · stream** | **Actif · flux** | An open playback stream, possibly silent. Each stream has its own row. |
| **Inactive · saved gain** | **Inactif · gain mémorisé** | WirePlumber saved this gain. The next stream may load it. |
| **Inactive · last observed gain** | **Inactif · dernier gain observé** | Only the panel's last observation is available. |
| **Muted** | **Son coupé** | A gain reset leaves mute in place. |

Use **Reset to 1** (**Remettre à 1**) only if you want unity gain. A low value may be intentional.
The button can make playback louder and offers no undo. It targets the
selected stream or opens a short silent stream for an eligible closed stereo
profile. Check the next playback to confirm the result. Shared profiles may
affect other apps. The panel disables resets while it detects the known
Codex dictation helper.

**Forget** (**Oublier**) hides an inactive entry until the panel sees it play again.

A **Muted** row needs a mute check in the desktop mixer. If an inactive
row only shows the last observed gain, wait for a new playback stream before
resetting it. A profile shared by multiple applications can change their next
playback. See [how the panel identifies profiles](architecture.md).

## Local history

Closing the window stops observation. The panel stores application names,
identifiers, latest gains, mute states and hidden entries locally in
`$XDG_STATE_HOME/gains-audio/history.json` (default
`~/.local/state/gains-audio/history.json`). It records no audio.

When you choose **Forget**, the saved WirePlumber profile stays intact.
The panel remembers to hide the entry across restarts until it observes
another live stream for that key.

## Rust preview on the isolated bench

The [preview](architecture.md#rust-preview) shares the local history and
desktop ID with Python. Close Rust before reopening the Python launcher.
Check **Live #** (**En direct #**) to select the right stream when names
repeat. **Profile key** (**Clé du profil**) shows which preference can affect
later playback. For example, a stream displayed as Codex / ChatGPT can still
use Chromium’s profile. The label does not establish that a rule is installed.

A live **Shared notification** (**Notification partagée**) needs explicit
confirmation within 30 seconds. Resetting it can also change another app’s
next notification. Cancel or close the dialog to leave it alone. A closed
role cannot identify a sender or be reset individually. Other shared names
and IDs can also affect future playback.

For **Saved profile** (**Profil mémorisé**), the preview can try an inactive
name or the dedicated Codex ID. The silent player must report matching
stereo levels and mute for all known fields. A last observation alone is
insufficient. A live action uses only the selected stream, even if it closes.

Read the request, fresh stream reading, profile after closure and next
playback separately. **Correction not confirmed** means the gain may already
have changed. A reading of 1 may still be followed by 0.25 after reopening.
These properties cannot establish perceived loudness or the first samples.

Use **Reconnect** after server loss. No correction is replayed. **Forget**
becomes available only after discovery confirms inactivity. Click again
after reconnection if you still want to hide a row. If the list cannot be
saved, changes are temporary. Use **Retry saving the list** after resolving
a write error. If the history is damaged or changed elsewhere, close the
panel and check that file before restarting. Do not edit WirePlumber state.
