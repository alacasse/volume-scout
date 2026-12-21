# How Volume Scout reads and resets playback gain

The [panel](../audio/gains.py) and the optional [WirePlumber rule](protection.md)
have independent lifetimes. The panel stops observing when the window closes.
WirePlumber can keep applying the rule at stream creation.

## Where a gain comes from

1. The panel subscribes to PipeWire nodes through Wp, refreshes on new playback
   streams and polls every 600 ms. It reads `Props.volume` and `mute`. Two open
   streams can share a profile but have different serial numbers and gains.
2. It reads WirePlumber's `stream-properties` under
   `$XDG_STATE_HOME/wireplumber/` (default `~/.local/state/wireplumber/`).
   It recognizes playback profiles keyed by application ID or name. Other
   keys, including `media.role:Notification`, are outside this parser.
3. Open streams take precedence over disk state. For an inactive row the
   panel uses a saved gain when available, then falls back to its own
   [local history](usage.md#local-history). History keeps one latest
   entry per key and list order. An unreadable history is left untouched.
4. A live reset rechecks the profile and object serial before requesting
   `Props.volume = 1`. A closed reset uses a temporary silent `pacat` stream
   with the profile identity, then lets WirePlumber save the change. Only
   name-based profiles and the dedicated Codex ID qualify, assuming stereo
   when layout fields are missing. The panel never edits the WirePlumber
   state file. A successful request still needs a readback.

For example, dictation can lower a stream from `1` to `0.25`. If the stream
closes, the helper can lose its restoration target. WirePlumber can then
reuse `0.25` on the next opening. A saved value alone cannot establish the
original gain, the writer or the user's intent. The prototype detects a
specific helper command line with `pgrep`. A different helper path or command
can go undetected.
