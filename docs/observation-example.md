# What changed on playback 3?

Four playbacks have the same application label, Zen. Only playback 3
changes. These are synthetic observations in one session and one connection
epoch. The other three playbacks retain their own readings. The numbers
below are local reception numbers, not times or IDs shared between clients.

## Five readings of the same opening

A dash means the field was unavailable in that reading. Channel values
and positions are listed in the order received.

| Reception | Gain | Ceiling | Mute | Channel values | Positions |
| --- | ---: | ---: | --- | --- | --- |
| 41 | 1 | 10 | off | 1, 1 | FL, FR |
| 42 | 0.25 | 10 | off | 1, 1 | FL, FR |
| 43 | 0.25 | 10 | on | 1, 1 | FL, FR |
| 44 | — | 0.5 | — | — | — |
| 45 | 1 | 10 | off | 1, 1 | FL, FR |

Expected observations, whether or not a display refreshes between readings:

| Reception | Change supported by the readings | Continuity |
| --- | --- | --- |
| 41 | First reference for all five fields | No earlier value to compare |
| 42 | Gain 1 → 0.25 | Ceiling, mute, channel values and positions unchanged |
| 43 | Mute off → on | Gain, ceiling, channel values and positions unchanged |
| 44 | Ceiling 10 → 0.5 | Gain, mute, channel values and positions interrupted |
| 45 | Ceiling 0.5 → 10 | Gain, mute, channel values and positions resume with new references |

A reader inspecting 42 should be able to check both 41 and 42, including
the identical channels. At 43, mute changes on its own. At 45, the previous
reading is 44, even for fields that were missing then. The ceiling made two
observable changes even if both happened between frames. Neither a gain
increase nor an unmute can be dated to 45.

A defensible summary is “Playback 3 reported a gain of 1 at 41 and 0.25 at
42. Mute turned on at 43. At 45 gain was 1 again, but it was unavailable
at 44. The readings do not establish when it returned or why.” The values
describe settings. They do not measure audible output or identify the
writer. Successive readings need not describe a single internal control.

## Independent checks

Continue the same opening from 45. Keep every field at its previous value
unless the table explicitly replaces it. Supply each row as a complete
reading, including any missing values.

| Reception | Input | Expected observation |
| --- | --- | --- |
| 46 | Channels 0, 0.5 | Only the ordered vector changes. Zero is valid. |
| 47 | Positions FR, FL and channels 0.5, 0 | Both lists change. The reported FL and FR pairs are preserved under the permutation. |
| 48 | Positions FL, FR and channels 0.5, 0 | Only the position list changes. The same vector now has a different mapping. |
| 49 | Positions unavailable and channels 0, 0 | Vector changes and position tracking stops. Do not name a speaker. |
| 50 | Positions unavailable and channels 0, 1 | Vector changes again. No second interruption. |
| 51 | Positions FL, FR and channels 0, 1 | Positions resume. No vector change and no comparison to the map at 48. |
| 52 | Gain 0, ceiling 0, mute on and channels 1, 0 | Four changes at one reception. Positions stay FL, FR. |
| 53 | Exact repeat of 52 | No changes. This reading is still the next reference. |
| 54 | Gain 1 | Gain 0 → 1, with references 53 and 54. |

Compare the ordered lists separately. Never treat an index as a physical
speaker or infer a missing map from a prior reading. With unknown or
ambiguous labels, report only the vectors and the supplied labels.

## Where comparisons end

- If playback 3 closes at 55 and another playback called Zen opens at
  56, its first gain at 57 is a new reference even if the backend reused
  an address. No change joins 54 to 57.
- For a separate loss scenario, invalidate the inventory after 43. Do
  not connect later measurements to 43, even when the same label returns.
  A graph-only interruption affects link comparisons independently.
- If a field is absent from the start, its first known value establishes
  a reference. Only a previously known field can be interrupted or resume.
- Read every accepted measurement of the opening in order. Other openings
  and non-measurement events can account for intervening reception numbers.
  If a measurement may have been skipped, start a fresh comparison.
- Keep uncertain readings unattributed. Withdraw any readings found to
  belong to a reserved player. Apply the same boundaries when replaying
  an observation. Never join readings from independent sessions.

See [ordered playback events](architecture.md#ordered-playback-events)
and the [synthetic comparison tests](../observer/tests/comparison.rs).
