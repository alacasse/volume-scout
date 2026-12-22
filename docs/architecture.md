# How Volume Scout tracks playback gain

The [catalog](../core/src/lib.rs) is the in-memory model. The
[configuration library](../config/src/lib.rs) reads and saves preferences.
The [observer](../observer/src/lib.rs) reads files at explicit paths and
translates events supplied by its caller. It has no subscription, polling
loop or write path.

## Which gain?

Consider a game and its launcher grouped under one application. They share
an application ID but have different binaries. The launcher is excluded
from protection. The [profile tests](../observer/tests/profiles.rs) show
why the catalog keeps these values separate.

| Source | Example | Where to look |
| --- | --- | --- |
| Open playbacks | Game at `0.5`, launcher at `0.125` | Each opening in `Activity::Active` |
| Last live measurement | Each member retains its own reading after closure | `last_live(member_id)` |
| Saved profile | The shared ID's saved volume changes from `0.25` to `1` | `profiles()` and `profile_status()` |
| Imported history | An earlier entry for that ID reports `0.4` | `history()` |
| Requested gain | Only the game requests `0.8` | `targets()` |

Reading the updated profile changes only the saved state. A stored gain
cannot tell us who set it, whether it was intentional or which playback
used it. No library applies a gain.

## Startup and history

Call `volume_scout_observer::load_catalog(config_path, history_path)` with
two paths. Check both results on `Startup` and keep its catalog. Activity
starts unknown, even when both files load successfully. Supply UTF-8 files
of at most 1 MiB each, including for subsequent profile reads.

| Input | Missing | Unreadable or invalid |
| --- | --- | --- |
| `config` | Default preferences, no targets | Keep history and discovery available. [Block managed corrections](configuration.md#client-responsibilities). |
| `history` | Empty history and no hidden keys | Keep preferences. Hide saved profiles because the hidden keys are unknown. |

A single history read supplies visible entries and the keys in `forgotten`.
For example, this JSON preserves a gain with unknown mute.

```json
{
  "known": {
    "application.id:shared.game": {"title": "Game", "volume": 0.4, "mute": null}
  },
  "forgotten": ["application.name:Radio"]
}
```

History accepts up to 256 entries in each of `known` and `forgotten`.
Visible records use ordered `application.id:` and `application.name:` keys. Each
record needs a title, a finite nonnegative volume (possibly above 1) and
a boolean or null mute. The reader filters forgotten keys. To refresh
only visible history, use `load_history(path, &mut catalog)`. A missing
file clears history. A failed read preserves the previous entries. Neither
case changes startup exclusions.

## Saved profiles and visibility

Call `load_profiles(path, &mut catalog)` for each snapshot of WirePlumber's
`stream-properties`. A playback profile can contain gain, mute and channel
levels independently. A scan accepts up to 256 profile entries. For
example, this line supplies only gain.

```text
Output/Audio:application.id:shared.game={"volume":0.25}
```

- A complete scan replaces the profiles in file order and sets status to
  `Current`. An empty or missing file is a complete empty scan.
- Check I/O errors and the returned report. An invalid field or duplicate
  decoded key can make a successful read incomplete. A failed or partial
  scan leaves the last complete snapshot `Stale`, or the status `Unknown`
  if none succeeded. Activity is unaffected.
- Use `catalog.profiles()` for visible rows. The report retains occurrences,
  source lines, unknown fields and diagnostics. Both the report and
  `partial_profiles()` can expose hidden keys. Use them for diagnostics only.

A mask hides one exact key, including its type. A current, open,
nontechnical stream can lift a known mask in memory by supplying the same
application key, even before attribution or measurement. Its restoration
scope can differ. A role alone, stale event, profile refresh or history
reload cannot lift a mask. If `profile_masks()` is `None`, visibility
remains unknown and saved rows stay hidden. Favorites and playbacks remain
available.

A profile never creates an application. Linking history or a profile to a
member requires independent evidence of a distinct application ID and
unambiguous resolution by that ID alone. Excluded members count too.
File readers cannot establish exclusivity. Imported history therefore
appears as `HistoryOnly` in `entries()`. The Notification role is shared
even when the sender is unknown.

## Ordered playback events

Keep one [tracker](../observer/src/live.rs) and one catalog across
connections. An epoch identifies a connection. A stream serial identifies
a stream within it. Each opening gets its own playback ID.

1. Begin with `LivePlaybacks::new(&mut catalog, epoch)`. Pass each event to
   `audio_event(&mut catalog, epoch, &event)` in reception order, using the
   originating epoch even for events without a stream ID.
2. Send `Added` for each opening, `Identified` as evidence arrives, `Props`
   for measurements and `Removed` on closure. For a reserved technical
   player, pass `identity.reserved_player()` to `Identified` so the tracker
   withdraws the pending opening. A silent, unmeasured or unattributed
   opening still belongs in the inventory.
3. Send `Ready` when the initial inventory is complete. The tracker then
   publishes it and updates it on changes. Only a complete empty inventory
   confirms that all playbacks have closed.
4. Send `Gap` for lost inventory events or `Lost` for disconnection. Activity
   becomes unknown. A duplicate opening or exceeding 256 simultaneous
   openings also invalidates the inventory.
   Call `reconnect(&mut catalog, new_epoch)` with a higher
   epoch and repeat discovery. Old events are ignored. A profile read
   failure belongs on the profile path.

A valid live gain, including zero, carries mute and channels from that
same reading. Missing gain leaves the current gain unknown and preserves
the last measurement. When two openings belong to one member, the last
gain follows the original order of `Props`, even if identification comes
late. Closing streams, regrouping members and losing the connection do
not erase those readings. They stay in memory and out of exported preferences.
