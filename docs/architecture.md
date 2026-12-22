# How Volume Scout tracks playback gain

The [catalog](../core/src/lib.rs) is the in-memory model. The
[configuration library](../config/src/lib.rs) reads and saves preferences.
The [observer](../observer/src/lib.rs) reads files at explicit paths and
translates events supplied by its caller. The optional [native backend](../native/src/lib.rs)
owns a PipeWire connection and feeds those events to the observer.
Only the caller selects the socket. No library writes to the graph.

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

## Native PipeWire session

Pass the startup catalog and a connected Unix stream to
`volume_scout_native::Session::connect`. Drive the session on one thread.
Each `poll()` applies at most one change. On `Some(change)`, read
`epoch()` and `catalog()` **before the next poll** to see exactly what
that change did. A poll can return `None` during discovery or while
waiting for input. Keep polling.

The [connection](../native/src/connection.rs) follows visible
`Stream/Output/Audio` nodes. Discovery waits for three matching PipeWire
sync replies in order. The first covers the registry, the second covers
bindings to the initial nodes and the third covers subscriptions to their
`Props`. The backend waits for node information before subscribing so a
node that disappears during binding receives no premature request.
`Ready` means the visible inventory is complete. It says nothing about
hidden nodes. An opening can count even when identity or gain is unknown.

An unavailable, unsupported or denied `Props` read on a bound node
clears the current measurement. The opening and last live reading survive.
An error that leaves inventory coverage uncertain, such as a failed
registry sync or a failed bind to a still-visible node, causes `Gap`.
A missing or stale proxy error for an already removed opening can be
ignored while its removal is being synchronized.

Core errors cause `Lost` with one narrow exception. The backend accepts
PipeWire 1.6.12's exact `-ENOENT` diagnostic `unknown resource <proxy> op:1`
once if it still holds that local proxy after removal and the
`subscribe_params` request has had no reply. [Synthetic tests](../native/src/tests.rs)
cover this race. It has not been reproduced on a running server.

The [decoder](../native/src/props.rs) reads volume, mute, channel levels
and channel map separately. An absent or empty map supplies no positions.
A malformed map or one that disagrees with the channel count invalidates
the channel levels. Valid gain and mute still apply.

Stream changes pair PipeWire's `object.serial` with an opaque playback ID.
For example, after `Removed` the opening is absent from the current
inventory, but the change still carries both identifiers. On `Gap` or
`Lost`, activity becomes unknown. Use `reconnect` with a new socket to
start another epoch on the same catalog.

No profile is read at connection time. Request `scan(path)` explicitly.
The worker calls `read_profiles` away from the catalog owner. Only a
matching result from the current connection can reach `apply_profiles`,
which uses the masks in effect when the result arrives. A read error
updates freshness and leaves the playback inventory alone. A second scan
returns `WouldBlock` while a read is outstanding. Keep polling even after
reconnecting so a late reply can release the slot without changing the
new epoch's profiles.
