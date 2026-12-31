# How Volume Scout tracks playback gain

**Panel** — [Rust backend and Python GTK frontend](#panel-data-flow) ·
[Live playbacks](#current-playbacks) · [Saved settings](#sources-and-saved-settings) ·
[Journal](#journal-and-history)

**Diagnosis** — [Independent Rust CLI](#on-demand-diagnosis) ·
[Comparisons](#comparing-measurements) · [PipeWire session](#native-pipewire-session)

The [catalog](../core/src/lib.rs) is the in-memory model. The
[configuration library](../config/src/lib.rs) reads and saves preferences.
The [observer](../observer/src/lib.rs) reads files at explicit paths and
projects playback events onto the catalog. The optional [native backend](../native/src/lib.rs)
owns a PipeWire connection and feeds those events to the observer.
Only the caller selects the socket. No library writes to the graph.
The [panel](#using-the-panel) and [diagnostic CLI](#on-demand-diagnosis)
share these libraries, not a process, recording or playback ID space.

## Playback tracking without Volume Scout

The [engine](../audio-engine/src/lib.rs) tracks openings, not applications.
For an in-memory source, start with `Engine::new(epoch)`. Pass each event to
`apply(epoch, &event)` once. Share its returned transition and the engine's
current state before applying the next event. Two views can read the same
transition without competing for it. An ignored event returns `None`.

For example, two players named Chromium can open at 0.25 and 0.50. Each
has its own opening ID even if neither can be attributed to an application.
A repeated 0.25 is another reception. If both close before discovery ends,
the transitions still carry the readings and the closing IDs, even though
the first complete inventory is empty. Losing the connection does **not**
confirm inactivity. Reconnect with a higher epoch. An opening ID is
local to one engine, not a persistent identity.

The [PipeWire adapter](../audio-pipewire/src/lib.rs) accepts a connected
socket and a callback. Queue both audio events and sync replies in callback
order. Resolve a sync reply at its position in that queue, not ahead of
earlier audio events. The [minimal client](../audio-pipewire/examples/minimal.rs)
does not need a catalog, preferences, history or GTK. Volume Scout uses
the same adapter and engine, adding profile replies to its own queue.

## Mixing controls and node state

An open playback need not be running. A node state update does not
replace its measurements, and running does not prove that samples are
audible. The engine exposes the state independently of attribution.

The engine also tracks optional mixing controls: floor, ceiling,
volume lock, software mute and software channel levels. For example, a
playback may report a gain of 1 and two channel levels of 1 while its
`channelmix.max-volume` drops from 10 to 0.5. These are settings, not
signal measurements. A ceiling is not a multiplier. Software levels
can replace ordinary channel levels in the mixer; their presence alone
does not tell a client which set is in use.

The catalog projects the ceiling alongside the original playback
readings. A client interested in the other controls can read the
engine's ordered transitions without a catalog or GTK.

## Direct playback connections

Use `Engine::connections(opening_id)` to inspect the [visible graph](../audio-engine/src/graph.rs)
at the current reception. Use `LivePlaybacks::connections(playback_id)` or
`Session::connections(playback_id)` for the product view, which excludes
technical players. A missing opening is not an empty list of destinations.

Each link joins an output port to an input port. Two stereo links to
the same node give one destination with two links. Links to speakers and
headphones give two destinations, even if both nodes have the same label.
A sink is a logical output. If the next node is a filter, the direct
connection ends there. Neither the default output nor a requested target
establishes a link. Even an active link does not prove audible output.

The adapter resolves registry addresses to object incarnations. A
`GraphId` combines the connection epoch, object serial and generation.
Removing an endpoint invalidates the corresponding connections. Reusing
an address does not reconnect an old link. A disappearance can reflect
lost visibility rather than unplugging a device.

Graph events use the same reception sequence as playback measurements.
A single `Change::Graph` can affect several playbacks. Read the transition
and the new connections before polling again. A link can be visible
before its state is known. The order describes callbacks, not an atomic
move or a complete record of internal state changes.

When a single PipeWire registry removal closes a playback and removes
its observed node, the adapter emits two transitions in order. First
`Event::Removed(stream)` closes the opening and invalidates links to
its node. Then `Event::Graph(GraphEvent::Removed(node))` reports the
node removal once. This order keeps normal closure from appearing as
an interruption. If the graph independently loses the source while
the playback is still open, the partial view remains observable.

Check `Connections::coverage` for each opening. Only `Coverage::Ready`
with no destinations confirms that no direct link is visible for that
opening. During discovery or partial observation, known links remain
useful but may not be exhaustive.

For example, two playbacks of the same application can share a sink.
If the [adapter](../audio-pipewire/src/graph.rs) can identify the first
playback's output port but cannot resolve a link's destination, it emits
`GraphEvent::SourcePartial` for that playback node's `GraphId`. The second
playback can remain fully observable. Once all uncertainties for the
first source clear, `SourceReady` lifts that restriction. Reusing a node
address cannot transfer a restriction or a recovery to another opening.

Uncertainty that cannot be assigned to one source requires graph-wide
`Partial`. A graph-wide `Ready` leaves source restrictions in place.
Likewise, `SourceReady` cannot override discovery, graph-wide uncertainty
or missing endpoints. A graph-only `Gap` invalidates the graph until
reconnection. Playback readings remain available. Connection loss
invalidates both. The engine bounds the graph separately from the 256 openings:
16,384 current objects and 262,144 distinct object serials per epoch.
Exceeding either limit causes a graph-only gap.
The [isolated link scenarios](testing.md#direct-playback-links)
exercise both orders of adding and removing connections.

## Which gain?

Consider a game and its launcher grouped under one application. They share
an application ID but have different binaries.
The [profile tests](../observer/tests/profiles.rs) show
why the catalog keeps these values separate.

| Source | Example | Where to look |
| --- | --- | --- |
| Open playbacks | Game at `0.5`, launcher at `0.125` | Each opening in `Activity::Active` |
| Last live measurement | Each member retains its own reading after closure | `last_live(member_id)` |
| Saved profile | The shared ID's saved volume changes from `0.25` to `1` | `profiles()` and `profile_status()` |
| Imported history | An earlier entry for that ID reports `0.4` | `history()` |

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
| `config` | No saved applications | Report the [diagnostics](configuration.md#client-responsibilities) and disable favorite edits. Keep history and discovery available. |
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

The reader keeps `application.id`, `application.name`, `media.name`,
`node.name` and `media.role` as distinct key types. The Notification
role retains its shared key. Other roles, media names and node names
have no known owner. None of these keys creates an application or a
history record. A forgotten key can mask any recognized profile type.
An unknown type in the forgotten list makes profile visibility unknown.

- A complete scan replaces the profiles in file order and sets status to
  `Current`. An empty or missing file is a complete empty scan.
- A well-formed entry of an unsupported type produces a nonblocking
  `UnsupportedType` warning and is skipped. A type is one or more
  dot-separated segments of ASCII letters, digits, underscores or
  hyphens. Key, JSON and level validation, decoded duplicate detection
  and the 256-entry limit still apply. A scan with only such warnings
  replaces the previous snapshot with the recognized entries, possibly
  none. Check `scan.incomplete` for failure, even when `problems` is nonempty.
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
unambiguous resolution by that ID alone, even within a group.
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
   for measurements, `State` for node state and `Removed` on closure.
   For a reserved technical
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

Use `LivePlaybacks::apply` **instead of** `audio_event` when you also need
the ordered transition. The tracker projects the same engine inventory
onto the catalog, keeping attribution and pending readings separately.
For instance, identifying a reserved player withdraws it from the product
view without inventing a closure in the engine.

A valid live gain, including zero, carries mute and channels from that
same reading. Missing gain leaves the current gain unknown and preserves
the last measurement. When two openings belong to one member, the last
gain follows the original order of `Props`, even if identification comes
late. Closing streams, regrouping members and losing the connection do
not erase those readings. They stay in memory and out of exported preferences.

`last_ceiling(member_id)` returns the opening ID and value of the most
recent valid mixing ceiling independently. For example, a ceiling
received without a gain updates this pair but leaves `last_live` alone.
The two readings can come from different openings. Neither fills a
missing field in the current playback.

## Comparing measurements

Use one [ReadingSeries](../observer/src/comparison.rs) per opening in a
session. Supply successive complete measurements, including repetitions
and absent fields. A comparison retains the current reading and its
immediate predecessor, not the last *known* value of each field. An
unavailable gain can interrupt gain tracking while the ceiling continues
to change. The next known gain establishes a new baseline. See the
[worked example](observation-example.md).

Compare channel values in the order reported. A change to their positions
is separate: the same vector may now refer to different channels. Without
reliable positions, do not describe a change as specific to a speaker.
Discard the series on closure, a break in observation or a change of
attribution context. A graph-only gap does not invalidate measurements.

## Native PipeWire session

Pass the startup catalog and a connected Unix stream to
`volume_scout_native::Session::connect`. Drive the session on one thread.
Each `poll()` applies at most one change. On `Some(change)`, read
`epoch()` and `catalog()` **before the next poll** to see exactly what
that change did. A poll can return `None` during discovery or while
waiting for input. Keep polling. Even without a product change, check
`transition()`: a late identification as a reserved player can require
withdrawing earlier observations of the opening.

Use `Session::transition()` for the values of the audio event just
processed and `Session::engine()` for the corresponding raw inventory.
Read both before polling again. Two readers can borrow the same event.
An idle poll, ignored input or profile reply clears the transition.
The GTK snapshot is not a record of all events.

For a current product reading use `Session::measurement(playback_id)`
or `LivePlaybacks::measurement(playback_id)`. These return the original
reception number and validated fields, even if only channel positions
are available. They exclude reserved players and readings invalidated
by conflicting identification, even when the catalog still resolves
the same member. The raw engine may retain such a reading. A reading
during discovery does not establish attribution or a complete inventory.

The [connection](../audio-pipewire/src/connection.rs) follows visible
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

If a signal interrupts a local PipeWire loop wait (`-EINTR`), the
adapter returns control to the caller with the connection intact.
The caller can process queued events and check its deadlines. Other
negative iteration results cause `Lost`.

Errors reported by the PipeWire core, including `-EINTR`, cause `Lost`
with one narrow exception. The backend accepts
PipeWire 1.6.12's exact `-ENOENT` diagnostic `unknown resource <proxy> op:1`
once if it still holds that local proxy after removal and the
`subscribe_params` request has had no reply. [Synthetic tests](../audio-pipewire/src/tests.rs)
cover the classification. The [isolated bench](testing.md#removal-during-subscription)
holds a second playback's subscription across its removal and checks the
server diagnostic through the removal sync reply. It also requires a fresh
measurement of the surviving playback on the same connection. A successful
measurement alone cannot establish that the server sent this diagnostic.

The [decoder](../audio-pipewire/src/props.rs) reads volume, mute, channel levels,
channel map, software mute and software levels separately. It reads only
`channelmix.min-volume`, `channelmix.max-volume` and
`channelmix.lock-volumes` from the nested `params` structure.
An absent or empty map supplies no positions.
A malformed map or one that disagrees with the channel count invalidates
the channel levels. Valid gain and mute still apply.

One node can report several `Props` objects. Enumeration cursors do not
identify the mixer. The adapter ignores a filter object containing only
unrelated parameters. Each accepted mixing object replaces the measurement:
a ceiling-only reading does not borrow a gain from a previous callback.
If multiple objects report mixing controls, the client sees successive
readings, not a merged snapshot or proof that they belong to one control.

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

## On-demand diagnosis

The [CLI](../cli/README.md) opens a single connection to an explicit
socket. It does not read preferences, saved profiles, imported history or
the panel. Discovery can already contain measurements. The ready signal
reports inventory readiness and the availability of gain, ceiling, mute,
channel levels and positions for each visible opening, not the settings
themselves. A late product exclusion can still remove an opening from
the finished report. Only an explicit marker identifies a reserved
player. The native adapter does not infer one from application metadata.

The recorder keeps a bounded observation, not a dump of raw events.
It omits application names and stores no sender attribution. If conflicting
identification invalidates a reading, a reset ends that comparison without
closing the opening. The earlier anonymous measurements remain available.
Connection loss ends the capture rather than silently starting a new
epoch. The offline reader uses local opening and reception numbers.
Check the end reason and coverage **before** interpreting missing evidence.
A last measurement of 0.25 does not establish that the gain stayed low
after observation ended. Under the [agent instructions](../skills/volume-scout-diagnose/SKILL.md),
a request to diagnose a live symptom covers one short observation and
analysis in the same conversation. The agent explains what its tools
can reveal and respects narrower limits through the final comparison.

The foreground CLI keeps the readings in memory during observation.
It writes the private file at the end and reports the stop reason on
stdout after syncing the file. A client guiding a reproduction must
receive status while the command runs and keep the process available.
A failed status write can leave a valid file. After process exit, a
separate `read` command validates the finished file before selecting
readings. No component schedules deletion or shares the panel's journal.

## Using the panel

The three pages are **Home** (Ctrl+1), **History** (Ctrl+2) and
**Saved settings** (Ctrl+3). Use the back arrow or Alt+Left after opening
a journal or a saved setting search from a card. Press **F10** to open
the main menu. It includes **Preferences** (Ctrl+,), **Keyboard Shortcuts**
(Ctrl+?) and **About Volume Scout**.

Under **Preferences → Interface**, both choices follow the system by
default. **Appearance** changes immediately. Light and dark override
desktop color scheme changes for this window. High contrast still follows
the desktop in all three modes. **Language** stays fixed for the session.
After a saved change to a different effective language, **Later** (also
Escape or dismissing the prompt) keeps observing with the same filters
and selection. **Restart Now** opens a fresh session for this instance.
The prompt warns about losing this session’s journal whenever it contains
events, including hidden rows. Imported history stays on disk.

### Current playbacks

On **Home**, **Favorites & active** lists favorites and active applications
once each. Choose **All** to search known applications, including inactive
ones, by name or identity criteria. Enter `#11` to find the card containing that open
playback. Unattributed playbacks have their own card. The panel looks
for themed icons matching identity criteria and falls back to initials.

In **Playbacks**, gain gauges share a scale from 0 to 1.5× with a mark
at 1×. In a wide window, the cards share column widths so the marks
line up. As the window grows, both the gauges and the destination
descriptions gain space. The gauge cannot measure signal strength. Each opening has its
own gain, mixing ceiling, mute state and direct destinations. Select a
value and press **Ctrl+C** to copy it. If the row rounds a gain or ceiling,
open **Details** for the exact value. **Compare** already shows both exact
values in its cells.

Both views use the same **Details** drawer. Each channel gauge shows its
received index. For a confirmed front stereo pair, the left gauge shows
the left channel even if it arrived second. Without reliable positions,
the gauges stay in received order. The panel cannot infer a position from
a destination, saved profile or earlier measurement. When the exact levels
do not fit beside the gauges, select the line below them in received order.
Mono and multichannel readings also use a single selectable line.

Each drawer keeps its own direct links, ports, states and saved settings
search. For an attributed playback, its **Journal** button opens the
application journal filtered to that opening. A single reminder about
audibility appears below the playbacks while any drawer is visible.

**Differences** summarizes disagreements between known current readings
on an application's card. If one value differs and at least two others
agree, the summary can name the playback. Missing values and incomplete
destination lists do not count as disagreements. Unattributed playbacks
keep their identity warning and are never compared as an application.

In **Playbacks**, each row marks mute, zero gain and a zero mixing ceiling
independently. **Highlights** lists those facts by playback number from
the fourth row onward. When all gains are zero, the header already
reports that common gain. Highlights then lists only mute and zero
ceilings. Each distinct combination shows its first two numbers and
a count of any others (for example, #4, #5, +95). Each row keeps its own
indicators. The cutoff follows row order so scrolling and resizing keep
the list stable. A short window can hide an earlier row, and a tall one can show a
highlighted row alongside its reminder. **Compare** keeps its own summary
relative to the reference.

With several open playbacks, **Compare** uses the current snapshot.
Measurements may have arrived at different times. Choose a **Reference**
or pin a playback to keep it first while sorting the others. The
[comparison](../panel/src/cards/measurements.rs) uses the underlying
values, including the received order and the direct connections. Two
destinations with the same name can still be different nodes. Playback
numbers identify openings for the lifetime of the panel and do not
establish a difference in settings.

In a wide window, click a column heading to sort and click again to
reverse the order. Each table sizes its columns to the headings, controls
and readings. Short values take priority. **Levels**, **Positions** and
**Destination** share the remaining space, including in the pinned row
and collapsed groups. **Levels** shows the received levels in their original
order. **Destination** lists direct destinations. Hover over a value to
read the full text or use the row's chevron to open **Details**. In a
narrower window, each playback has its own field labels. Use **Sort by**
and the arrow beside it to change the order.

- **Group identical playbacks** combines complete matches. Expand a group
  to inspect its members. The pinned reference stays separate.
- **Isolate differences** hides only proven matches to the reference.
  A known difference can be shown even when another field is missing.
  A playback with insufficient evidence for either conclusion stays
  visible for inspection.
- If the reference disappears, select another explicitly. A different
  opening of the same application cannot silently take its place.

### Sources and saved settings

Open **Sources** once to see three cards per identity. Select any value
to copy it. Identity numbers are local to the application.

- **Identity** shows the recognition criteria. In a group, each identity
  lists its confirmed open playbacks, even those without a gain reading.
- **Last readings** gives the last gain and mixing ceiling independently.
  A shared playback number identifies the opening. The readings may have
  arrived at different times. An opening can still be open, already closed
  or of unknown activity after an inventory loss. A missing current gain
  stays unknown. Check **Details** for the mute state and channels. When
  the current playback no longer shows the same gain sample, **Sources**
  keeps the mute state and channel levels that came with that gain.
- **Saved settings** shows the scan status and each visible linked key
  with its gain, mute state and levels in file order.

Choose **Copy report…** to preview the current playbacks, technical
criteria and last readings together. Select text and press Ctrl+C, or
choose **Copy full report**. Opening the preview leaves the clipboard
unchanged. The preview follows updates while open. Press Escape or
Alt+Left to return to **Sources**.

**Find saved settings** uses the [available criteria](../panel/src/profiles/lookup.rs)
from **Sources**. Starting from a playback's **Details** narrows the
criteria to its identified member. Starting from an application with
several identities lets you choose a criterion. An exact match requires
the same key type and value. For example, a media name cannot match an
application name just because both say `Zen`. The active button shows
the exact criterion. The search field stays empty and ready for free text.
Typing or pasting any text, including the full key, switches to free
search. Select a criterion to clear the field and match exactly again.
**All settings** clears both filters and focuses the search field.

Copy the full key from the result. If the result disappears, the chosen
criterion stays active while the source still supplies it. Its key remains
selectable below the choices. Closing a playback removes its criteria.
A match cannot identify a sender or prove restoration. The attribution
on each row describes what the catalog knows about that setting.

**Saved settings** shows the last complete visible scan. The grid can use
the full window width. Select a key to copy it, including when the display
wraps it across several lines. Check whether
a profile is shared, unattributed or linked by the catalog. An inactive
card can show a saved gain only for a linked identity. Current file scans
cannot prove that link. A profile can have a known mute state or channel
levels even when its gain is unknown.

Use the refresh button to read the file again. An incomplete read marks
retained data as outdated. The panel shows the first blocking problem
or, if there is none, the first warning. A line diagnostic gives the
one-based line number and issue. A file read error instead gives the failure
category when available. Neither diagnostic includes file paths, keys
or payloads. A successful clean refresh clears the diagnostic.

### Journal and history

Choose **Journal** on an application card to inspect recent changes
for that catalog application ID. The same action on a playback also
fills in its exact opening number. In global **History**, **Window**
shows observations on attributed playbacks across applications.
**Imported** shows records read at startup. Each source keeps its own
search and selection. The application journal excludes imported records.

The window history retains up to 200 events **per category** for
gain, ceiling, mute, channel values, channel positions, setting tracking,
direct links and link tracking. Interruptions and resumptions share a
limit within each kind of tracking. Rapid channel changes cannot evict
a gain change. One reception changing several fields on an opening
appears once and can match several filters. If one category expires, the
row can still support another. Filter counts reflect the application
scope and search. A mixed event counts once in **All** and once in each
matching category. Choosing a filter does not split the event.

In **Journal** or **History** for this window, enter a playback number
such as `#1` by itself to match that opening exactly. Both the results
and the counts exclude `#11`. A number without `#` is a text search and
can also match a time or a reception number. Imported records have no
opening number here: their titles and keys are always searched as text.

**Journal** and **History → Window** use the same inspector for all seven
filters. The time belongs to the selected event. Compare **Before** and
**After** across a row, or read the labelled values in order when they
stack. Expand **Reception details** for the evidence behind that event.
Check **Home** for current settings.

For settings, the table compares the previous reading for this playback
with the event reading. It highlights changes, lists unchanged settings
once and separates missing information. A gain of 0× is a measurement.
An unknown gain has no measured level. When only the ceiling rises, the
gain and mute state stay in the unchanged section. Both gain bars in a
comparison use the same scale, up to the largest of 1.5× and the two
measurements. This keeps a rise from 2× to 3× visible.

When tracking stops or resumes for just one setting, the inspector title
names that setting. The note and table show which values are known on each
side of the gap. When several changes share the event, section headings
identify the interrupted or resumed readings within the comparison.

Use **Reception details** to identify the previous and event readings,
the local event date and the audio connection. The window numbers observations
across all playbacks in arrival order. A break in the line marks nonconsecutive
numbers. It does not indicate elapsed time or a loss of tracking. An identical
reading can become the next reference without appearing as a new event.

The disclosure adds only information missing from the table, such as position
codes in received order, a volume floor or lock, software mute and software
channel levels. A shared value appears once. When values differ, each is
labelled with its reading number, including any unknown value. If a change
expires from one category but another keeps the event, you can still inspect
the retained measurements without restoring the expired search or filter match.
For an unambiguous front left/right pair, compare each side across readings
even when the order reverses. Without a reliable mapping, a channel index
means only its position in the list.

New observations do not replace a selected event that remains in the
results. Use **Find selection** to bring the selected row back into view.
When the panes no longer fit side by side, use **List** or
**List & filters** to return to the events.

Choose **Settings tracking** to see when measurements stop and resume.
In either the application **Journal** or window **History**, choose
**Links** to inspect [direct connections](#direct-playback-connections).
Each destination groups the links added, removed and kept. The comparison
matches both nodes and both ports by identity. Two destinations can have
the same name. Moving a link to another port removes one path and adds
another, even if the channel names and total count stay the same.
Parallel links count separately. If two links share the same endpoints
and one remains, the inspector shows one removed and one kept.

For example, suppose playback #5 has one FL link to USB speakers and
reception 111 adds FR to the same destination. With **Reception details**
collapsed, the inspector names the speakers once, shows FR added and FL
kept, and reports unknown states if neither link has a known state.
An unchanged FL link needs just one **Kept** value. When a retained
link has different states in the two views, both states appear beside
their respective labels.

Now suppose playback #10 loses its last visible link at reception 318.
If the link was paused, read the change under its destination as follows.

| Visible links | Before | After |
| --- | --- | --- |
| Total | 1 | 0 |
| Right (FR) | Present · Paused | Removed |

**Paused** describes the old link. It says nothing about the state of
the playback or speakers. The empty view establishes only that no direct
link was visible. It cannot establish silence or a physical disconnection.

Expand **Reception details** to see the single event reading (No. 318),
the event date and `Removed · FR [1] → FR [2]`. Each port pair has a
role, even if there is only one. The arrow points from the playback
port to the destination port. The bracketed numbers identify
ports only within this comparison. The previous link view has no recorded
reception number. Reception 317 could concern another playback.

An interruption means the complete set of links is unknown. A resumption
shows the links observed when coverage returned. They form a new baseline.
An observed link may already have existed before the interruption.
Only a complete view with zero links establishes that no link was visible.
On resumption, the inspector shows the observed count for a nonempty
view and **No visible links** for an empty view. Expand **Reception
details** to select each pair of port numbers, including parallel links
on the same channel.
Where available, the disclosure includes interruption and resumption
reception numbers for context.

A gain event such as `0.5 → 0.125` tells you which playback changed,
not who changed it or which value is right. Closing the panel discards
these changes. It does not update the imported file.

### Live files and preferences

The launcher reads [interface preferences](configuration.md#panel-interface)
from `panel.toml` once per window. The [worker](../panel/src/backend.rs)
loads catalog preferences and history once at startup, then scans profiles.

- `panel.toml` and [`config.toml`](configuration.md#catalog-preferences)
  share the same directory under `XDG_CONFIG_HOME`.
- History is `gains-audio/history.json` and profiles are
  `wireplumber/stream-properties` under `XDG_STATE_HOME`, falling back to
  `$HOME/.local/state`.
- The socket is `PIPEWIRE_REMOTE` (default `pipewire-0`). Relative names
  resolve under `PIPEWIRE_RUNTIME_DIR` or `XDG_RUNTIME_DIR`.

The star previews a catalog export, saves it through the loaded
`config.toml` handle and updates the catalog only on success. An invalid
file blocks edits to that file alone. After correcting a file or encountering an
external edit, restart the panel to reload it. History and profiles are
read-only. If you close the window while saving, the panel waits for
the result and stays open on failure so you can read the diagnostic.

### Panel data flow

Each window has its own Rust backend and Python frontend. The
[launcher](../panel/src/main.rs) runs `/usr/bin/python3 -I -B` with the
absolute path of the `frontend/` directory, including on a language
restart. The [installer](../install.py) enables the backend's `installed`
feature so it finds `frontend/` and `po/` under the parent of `bin/`.
Development builds resolve both under the build-time panel source
directory. Neither launch depends on PATH or the working directory.
The two processes exchange UTF-8 JSON Lines v1 over anonymous pipes.
[Shared types](../panel-contract/src/lib.rs) define startup settings,
requests, replies and views without GTK or the audio engine. No shared
panel service or network listener is involved.

The GTK application ID, Wayland app ID, X11 window class, icon name
and [desktop entry](../README.md#add-the-desktop-launcher-optional)
share `io.github.alacasse.VolumeScout`. The frontend keeps
`G_APPLICATION_NON_UNIQUE` so launches and language restarts can overlap.
The UI adds its bundled icons to the GTK icon search path. The shell
needs its own entry and icon in the user's data directory to associate windows.

The launcher sends both stored choices, the available languages and the
effective language at startup. In system mode it uses GLib's language
order, trying regional variants before their base language and falling
back to English. The [catalog compiler](../tools/compile-catalogs.py) builds
the Rust messages. The [frontend](../panel/frontend/i18n.py) reads the
same inventory and compiles the selected widget translation in memory
with `/usr/bin/msgfmt`. The launcher supplies the effective language
before GTK starts. The [decoder](../panel/frontend/wire.py) checks the
protocol version. The session checks each reply against the window's
language and demo mode. The Journal uses field IDs and
the mute value (on, off or unknown) to interpret readings independently
of translated labels.

Before initializing GTK, the [UI](../panel/frontend/__main__.py)
duplicates the original stdout pipe for requests and redirects native
stdout to stderr. This keeps library diagnostics out of the protocol.
The [channel](../panel/frontend/protocol.py) writes to that private
descriptor and reads replies on stdin, one exchange at a time off the
GTK thread. The first poll starts observation or the demo. The
[window](../panel/frontend/window.py) checks
for updates every 40 ms when idle. A reply with a null update leaves
the previous snapshot in place. Actions can also return a new snapshot.
A profile refresh stays pending across pages. A poll sent before the
request cannot clear it. After acceptance, the first new snapshot, even
one in the same reply, tells the window whether scanning continues.
If the private channel closes unexpectedly or a reply is incompatible,
the window shows an error, disables actions and can still be closed.
A lost audio connection leaves the session running so it can reconnect.

When closing during a save, the frontend waits for the result before
requesting shutdown. The [backend](../panel/src/protocol.rs) refuses
to quit while a save is pending and drains queued work on EOF.

The frontend sends both interface choices in one `preferences` request.
It waits for confirmation before sending the latest pending choices.
The reply leaves the observation frame and any favorite result available
for the next poll. The backend's `pending` flag tracks favorites only.
After all pending saves succeed, the frontend compares the effective language
with the last choice and the window language. It keeps polling while the
prompt is open and checks the full `recent` list on each update. Before
accepting an unwarned `restart`, the backend asks the worker to publish
immediately. If an event has arrived, the window asks again with the
warning. A failed preference or concurrent favorite save leaves the
window open without a restart prompt.

Only the live window can request a restart. Its Rust launcher reloads
preferences, verifies the intended language and starts another
UI process. The replacement must send its initial poll within ten
seconds and the launcher must start a new worker and answer the poll
before it acknowledges shutdown to the old window. Startup failure
leaves the previous worker and pipes available. Other instances have
their own launchers.

Neither `--help` nor the private `--stdio` protocol mode opens `panel.toml`.
The latter can still start live observation unless paired with `--demo`.

One worker owns a disconnected session from startup, including during
socket failures. It retries every two seconds and abandons initial
discovery after ten seconds without a complete inventory. Loss makes
activity unknown until a new inventory is ready. The same session keeps
the catalog and last readings across attempts. Offline scans run on that
worker. Connected scans use the session's asynchronous reader. Both update
`Session::profile_diagnostic()` alongside the accepted scan. An expired
reply after reconnection changes neither the data nor the diagnostic.

The engine processes audio events in order. Graph observations do not
replace catalog measurements. The worker tracks
[changes](../panel/src/recent.rs) before updating GTK. It compares
[successive measurements](#comparing-measurements) for the same opening
and attributed identity in a complete inventory. A missing field breaks
continuity for that field only. Lost attribution or disconnection ends
the series. The first known value after a break establishes a new
baseline, not a change.

Path comparisons use port and node incarnations. A label change or link
negotiation alone leaves the path unchanged. Removing the old links first
can leave no visible link. Adding the new ones first can leave two
destinations. History preserves each observed step, even between GTK
frames. A reception and opening together identify one row.

The **Links** filter includes observation markers. The first complete
view establishes a baseline silently. If that opening then loses complete
coverage, history marks the interruption once. When coverage returns
under the same attribution, the resumption row shows the new baseline,
even if it matches the old one. No link change is inferred across the
break. Later link changes retain the reception numbers of the latest
interruption and resumption even when those rows are filtered out or
expire. Losing link coverage alone leaves setting comparisons
intact. Closing the opening, losing attribution or disconnecting ends
the comparison.

If a destination is later identified as a reserved technical player,
the panel also withdraws link comparisons and resumption views that
expose it. A subsequent safe view can establish a new baseline without
implying that a link to the hidden player disappeared. Retained link
changes keep enough information to correct the resumption number even
after a later interruption or expiry of the original marker.

The worker publishes the latest
[owned snapshot](../panel/src/model.rs) and typed diagnostics in one slot.
The [projection](../panel/src/projection.rs) gives the window stable
application handles, readings, comparison evidence, [localized
descriptions](../panel/src/i18n.rs) and the available actions. GTK can
skip intermediate frames. The [frontend](../panel/frontend/window.py) keeps cards
by application handle and manages navigation, filters, selection, focus
and scrolling. It builds GTK and libadwaita widgets and draws with Cairo.
The backend has no GTK dependency.

Each page adapts to the available space and its content. For example,
the window measures the translated tabs to decide when to stack their
icons above the labels. The [common helpers](../panel/frontend/common.py)
apply a light or dark palette to the root independently of high contrast.
In high contrast, the desktop supplies the accessible colors. Changing
appearance leaves the page widgets and their layout rules in place.

With [`--demo`](../panel/src/demo.rs), an in-memory source replaces
the worker. The same GTK views receive synthetic snapshots and handle
favorite and refresh actions without saving to disk. The demo frontend
keeps interface changes local to the window. **Demo → Terminal** previews
square corners, fine outlines and segmented gain gauges. Home and Saved
settings use a fixed 1.5× scale. The [inspector](#journal-and-history)
uses the same drawing code with a scale shared by the two readings.
The preview has no saved preference or backend command.
