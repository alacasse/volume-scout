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

The [preview](architecture.md#rust-preview) keeps history read-only. After
an alert ends, find its **Saved profile** (**Profil mémorisé**) by name.
Other applications may use that name. Choose **Reset to 1** only if that
shared change is intended. The button requires an inactive profile with
explicit stereo levels and mute. It never unmutes playback.

Read the request, temporary-stream reading, saved profile after closure and
next real playback separately. **Correction not confirmed** means the gain
may already have changed. Check the next playback before deciding whether
to act again. A saved gain alone cannot identify an alert or its cause.
Use **Reconnect** after server loss. The previous request stays in the
window without being sent again.
