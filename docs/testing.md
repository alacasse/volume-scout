# Testing Volume Scout

Run [tools/check](../tools/check) from the repository root as a regular
user. Package checks use synthetic data and temporary files. None needs
a display or a running audio server. The `audio-pipewire`, `native`,
`cli` and `panel` checks need PipeWire development files. The `ui` check
uses Python and GNU gettext without Cargo, GTK or PipeWire.
Only graphical trials need a display.
The [isolated bench](#isolated-pipewire-bench)
is a separate, explicit step.

## Prerequisites

- For Rust packages, use Python 3, a Rust 2024 toolchain with Cargo,
  rustfmt and Clippy, a linker and a temporary filesystem that allows executables.
- `audio-engine` and `core` use only the Rust standard library and run
  offline with an empty crate cache. For the other packages, provide Linux
  and registry access or a cache containing the locked dependencies.
  Configuration storage tests need advisory directory locks and hard links.
- Keep [config.example.toml](config.example.toml) available. Both the
  configuration and observer tests include it at compile time.
- For `audio-pipewire`, `native`, `cli` and `panel`, supply a C compiler, `pkg-config`, the
  headers and link libraries for PipeWire and SPA, and libclang with its
  resource headers for bindgen. Check both modules with
  `pkg-config --modversion libpipewire-0.3 libspa-0.2`.
- For `panel`, use Rust 1.92+ for the locked GLib bindings and provide
  GLib development files. Check with `pkg-config --modversion glib-2.0`.
  Building the backend translations requires Python 3.11+ and GNU
  gettext's `msgfmt` on PATH.
- For `ui`, provide Python 3.11+ at `/usr/bin/python3` and GNU gettext at
  `/usr/bin/msgfmt`. The frontend loads widget translations into memory
  without writing to the checkout.
- For the window, provide GTK 4.10+, libadwaita 1.4+, GObject introspection
  typelibs for GTK, Adwaita and GdkPixbuf, and an SVG loader. Include
  GdkX11 for the X11 window class.
  The installer and launcher use `/usr/bin/python3` (3.11+). PyGObject,
  pycairo and the PyGObject Cairo bindings must work under
  `/usr/bin/python3 -I -B`, without a user site directory or `PYTHONPATH`.

## Installation checks

Run `/usr/bin/python3 -I bench/installation.py` with Python 3.11+ on Linux.
It uses a disposable home, synthetic Cargo outputs and a stub for the
build prerequisites in the lifecycle tests. Check upgrades from both
the standalone UI binary and earlier Python installations, with and
without desktop registration, ownership conflicts and removal
after the sources are gone. It does not build or launch the real app.

For a real [installation](../README.md#install-on-linux), use a clean
export, a disposable account with a space in its home path, and the
[isolated graphical session](#inspect-the-demo). Keep a separate Cargo
cache available for the build. Test the following in order:

1. Install with `--desktop`. Make the export inaccessible. From another
   directory, start the installed demo in French. Verify the title, icon
   and translated controls. Check that the child runs
   `/usr/bin/python3 -I -B` with the installed `frontend/` directory,
   even with decoys in the working directory and on PATH. Confirm that
   no bytecode appears. Temporarily move the frontend away, confirm
   failure without fallback, then restore it. Validate the installed entry with
   `desktop-file-validate`, then run `gtk4-launch io.github.alacasse.VolumeScout`
   and check the language restart with no desktop audio sockets exposed.
   Do not register a development build over this launcher.
2. Close the panel. Give an agent only the installed skill path and
   permission to read a finished synthetic capture. Check the CLI path
   and report against the [command fixture](../cli/tests/command.rs).
3. Upgrade from a second clean export. Check that the launcher remains
   usable and preferences survive. Verify the frontend path and icon
   again after restarting in a new language. Check both PO files for
   each translation in `po/` next to `bin/`. Make the second export inaccessible
   and run the installed `uninstall` command. Check that the menu entry,
   icon, modules and binaries are gone and personal files are unchanged.
   Repeat the upgrade without desktop registration in a fresh home and
   confirm that no launcher or external icon appears.
4. In disposable copies of the environment, try upgrading a working binary
   installation with PyGObject unavailable, then with only the Cairo binding
   unavailable. Check for an explicit error in each case, unchanged files
   and desktop entry, and a working demo of the previous version.

## Package checks

```sh
tools/check list
tools/check audio-engine
tools/check core
tools/check config
tools/check observer
```

`list` validates the full public inventory, including the native backend,
the panel, the CLI, the diagnostic skill, the examples and the bench
scripts, and prints it in sorted order.
It does not build anything. A package check copies the selected inputs
and local library dependencies to a temporary tree, including uncommitted
changes. Missing inputs or symlinks in their paths fail the check.
`list` and `ui` also reject unregistered Python, CSS and SVG files under
`panel/frontend/`. Use `tools/check all` to run `audio-engine`, `core`,
`config` and `observer` from one copy without PipeWire, GTK or the bench.

With the native prerequisites, run these checks separately.

```sh
tools/check audio-pipewire
tools/check native
tools/check cli
```

The `audio-pipewire` check copies only the two audio packages and the
check script. It builds the [minimal example](../audio-pipewire/examples/minimal.rs)
and compiles the same code as an independent client in a temporary crate.
The client's only direct dependencies are `audio-engine` and `audio-pipewire`.
Its lockfile extends the adapter lockfile with the client itself. The check
rejects extra local crates, Volume Scout packages, GTK and libadwaita in the
resolved graph. It also prints the client's normal dependency tree.
Build tools such as `system-deps` can use TOML during compilation.

The `native` check builds the [scout-bench example](../native/examples/scout-bench.rs).
The adapter and native checks build their examples without running them
or opening an audio connection.

`tools/check cli` builds and tests [volume-scout-diagnose](../cli/README.md)
using its own lockfile. The temporary source tree excludes the panel and
the check rejects the panel, GTK and libadwaita in the resolved
dependency graph.
The [command tests](../cli/tests/command.rs) run the executable against
disposable files and an absent socket. They check repeatable offline
output, rejection of incomplete or oversized inputs and explicit capture
limits. The [recorder tests](../cli/src/capture/tests.rs) supply synthetic
events, including measurements before inventory readiness and late
technical exclusions.

Check the [offline report](../cli/README.md#read-offline) when identity
evidence contradicts an earlier reading. Only the affected opening should
show `last_reset`. Its first subsequent reading should cite that reception
in `reset_before` and have `before: null`. Both reset fields are omitted
in ordinary observations. A missing gain alone interrupts only that
field's comparison. At the capture deadline, a late exclusion may still
withdraw evidence, but a new reading must not extend the capture.

Check each desktop package separately.

```sh
tools/check panel-contract
tools/check panel
tools/check ui
```

`panel-contract` checks the message types without GTK or audio libraries.
`panel` checks the worker, file handling, projections, localized text,
demo data and recent history. Its launcher checks use a test client and
the desktop icon. The resolved Cargo graph must keep GTK and libadwaita
out of the CLI, backend and contract, domain and audio crates out of the
contract, and both panel packages out of the CLI.

`ui` runs the [Python tests](../panel/frontend/tests) on a temporary
copy of the frontend and its resources. It also checks production imports
against the frontend modules, the standard library, `gi` and `cairo`
without loading the graphical bindings. The [runner](../bench/frontend.py)
requires every registered headless test to pass and only registered GTK
tests to skip. The [integrated GTK bench](#integrated-gtk-panel) runs
both sets without skips. For a quick protocol check from the repository
root, run the following command after editing the Python client.

```sh
/usr/bin/python3 -I -B -c '
import sys, unittest
from pathlib import Path
sys.path.insert(0, str(Path("panel").resolve()))
unittest.main(module=None, argv=["unittest", "frontend.tests.test_protocol"])
'
```

The [launcher check](../bench/preferences.py) builds a disposable copy
with an extra language supplied entirely through the inventory and two
catalogs. A test client stands in for the Python frontend in that copy.
It exchanges JSON with the real launcher from a different directory,
changes both preferences, reopens the panel and checks a translated Rust
diagnostic. It also checks a missing and restored catalog, invalid settings,
the demo and private protocol modes, and unchanged audio files under
disposable XDG paths. The restart cases use an absent socket in a disposable
runtime directory. They check a distinct frontend process with a fresh
observation and continued polling in the original process if the new
frontend exits before its first poll. The same check registers and removes
the desktop files in a temporary data directory and verifies the icon
bytes and quoted absolute path to the normal executable.
The backend check verifies that `bench::integrated` stays ignored.
No package check initializes GTK. Use the [demo](#inspect-the-demo)
for a visual check and the [integrated GTK panel](#integrated-gtk-panel)
for the path from a private PipeWire server to the widgets.

Each Rust package uses its own manifest and lockfile. Before fetching locked
crates, the checks verify direct dependencies for the package and its
local libraries, distinguishing normal, build and development dependencies.
They check formatting and run builds, tests and Clippy
with `--frozen`. Tests include unit and integration suites where present
and library doc tests. Required test names must pass. Clippy treats warnings
as errors. Run each package separately to exercise its own test suites.

| Package | What the tests cover |
| --- | --- |
| [audio-engine](../audio-engine/tests/engine.rs) | Ordered events, opening IDs, measurements, inventory loss and [direct links](../audio-engine/tests/graph.rs) |
| [audio-pipewire](../audio-pipewire/src/tests.rs) | Discovery, subscriptions, [link resolution](../audio-pipewire/src/graph.rs), error classification and [synthetic SPA properties](../audio-pipewire/src/props.rs) |
| [panel-contract](../panel-contract/src/lib.rs) | Startup, requests, typed views and replies |
| [ui](../panel/frontend/tests) | Session and pipe handling, catalogs, navigation state and display-independent view logic |
| [panel](../panel/src/tests.rs) | Two playbacks, removal, reconnection, filters, localized readings, profiles, favorites, [demo controls](../panel/src/demo.rs) and [recent changes](../panel/src/recent.rs) |
| [core](../core/tests) | Recognition, [application compatibility](../core/src/compatibility/tests.rs), discovery, activity, grouping, measurements, profiles, favorites and preference validation |
| [config](../config/tests) | TOML diagnostics, round trips, safe saves and external edits |
| [observer](../observer/tests) | File reads, startup, direct connections and ordered updates to the catalog |
| [native](../native/src/tests.rs) | Discovery, ordered playback and graph changes, and reconnection with a pending scan |
| [cli](../cli/src/main.rs) | Bounded capture, stop conditions and offline inspection |

The observer suites cover [history](../observer/tests/history.rs),
[startup](../observer/tests/startup.rs),
[single readings](../observer/tests/observation.rs),
[ordered events](../observer/tests/live.rs),
[measurement comparisons](../observer/tests/comparison.rs) and
[saved profiles](../observer/tests/profiles.rs). To focus on a suite
during development, select its manifest and test target explicitly.

```sh
cargo test --locked --manifest-path observer/Cargo.toml --test profiles
```

For [favorite edits and reloads](../panel/src/backend.rs), start with two identities
in one group and a second application in a disposable catalog. Star the
group, reload without any open playbacks, remove the star and reload
again. Check the saved key, member order, labels, criteria and the other
application after each save. A failed write must leave the confirmed
star unchanged. Exercise unknown keys at the root, application and
identity levels. Check that the invalid file stays byte-for-byte intact
and that discovery and valid history still work.

The profile tests mix application and non-application keys, including
typed masks, unknown types, malformed records, duplicates and the entry
limit. The native and panel tests cover diagnostic priority, stale replies,
localized warnings without private values and recovery after a failed read.
A valid unsupported type must leave recognized profiles available. A
malformed entry must preserve the previous complete snapshot.

The [recent history tests](../panel/src/recent.rs) also cover late
identification of a reserved technical player. They check withdrawal
before and after the resumption marker expires, with the next safe
view arriving on either side of the withdrawal. The hidden destination
must disappear from history. The safe view becomes the new baseline
at its original reception, without a fabricated link change. Even after
another interruption and marker expiry, retained changes must refer to
the corrected resumption.

The [adapter](../audio-pipewire/src/graph.rs), [engine](../audio-engine/tests/graph.rs)
and [panel](../panel/src/tests.rs) also test the two transitions from a
single registry removal. Playback closure comes first, followed by the
node removal. Normal closure must leave link history unchanged and
preserve any earlier interruption.

The [adapter tests](../audio-pipewire/src/tests.rs) also check two
sources of `-EINTR`. An interrupted local wait preserves the connection.
The same code from a PipeWire core error callback must still report
`Lost`, as must other negative loop results.

These checks exercise the supplied events and files. They cannot verify
what a running audio server emits or what a desktop session restores.
The native tests hold a profile read open across a simulated disconnect
and reconnect. They exercise both late success and late failure. The
bench below tests an actual relay disconnect after the scans have finished.

## Inspect the demo

Use a disposable graphical session with a fresh home and runtime directory.
Keep the desktop session bus, audio sockets and personal files outside it.
Build the panel and pass `--demo` explicitly. Running the executable without
arguments starts normal observation. Keep `panel/frontend` and
`panel/po` at their absolute build-time locations. Launch from another
directory to check the frontend path, icon and translations.

```sh
out=$(mktemp -d)
cargo build --locked --manifest-path panel/Cargo.toml --target-dir "$out"
(cd "$out" && ./debug/volume-scout-panel --demo)
```

After changing Python or CSS, close the demo and repeat only the last
line in the same shell. Check the change in a new window using the same
executable. For example, try a different default window height and a
different gauge color in a disposable checkout. Rebuild for changes to
Rust, the backend catalog or the language inventory.

Confirm **Fictional data** and open **Demo** in the title bar. Check the
shortcuts and the **Add Studio** button, then press Escape. Try English
and French, light and dark system themes and high contrast. Check the
three tabs at the default size and in a wide window with sortable
headings. On **Home**, choose **All**. Type `z`, narrow the
window, type `e`, widen it and type `n` without clicking the search
field again. Confirm that the query reads `zen`.

In **Demo**, toggle **Terminal** with each palette. The gain gauges on
**Home** and **Saved settings** switch between continuous and segmented
bars. Check the same values and 1× markers in both styles. Repeat in
high contrast. Check that the controls keep their positions and that
focus, selected text, open details and scroll positions survive appearance
changes. Close the demo and reopen it to confirm the preview resets.

Resize until the navigation icons move above the labels. Try both sides
of that transition with a longer translation and enlarged text. The
labels should fit or wrap without clipping. At a constant width and
text size, changing palette or style should leave the header and tabs
in the same arrangement.

### Check the application icon

Use only the disposable session above. Before registration, open **About
Volume Scout** from the demo menu and check for the blue magnifying glass,
mint waveform and orange handle. Look for the same icon next to the
window title in light and dark mode. Narrow the window until the compact
header hides the icon, then widen it and check that the icon returns.
The [isolated GTK bench](#integrated-gtk-panel) checks the bundled SVG
lookup, independent application instances flag and both About APIs.

With a private session bus and **no desktop audio sockets**, follow the
[registration instructions](../README.md#add-the-desktop-launcher-optional)
using a temporary absolute `XDG_DATA_HOME` and a build path containing a
space. Include a pre-existing hicolor cache in the disposable directory.
Check that a fresh GTK process resolves the installed SVG even without
the frontend's icon search path. Run `desktop-file-validate` on the entry.
From another directory,
use `gtk4-launch io.github.alacasse.VolumeScout` twice. Verify two live
windows with observation unavailable. Restart one after a language
change and keep the other open. On X11, use `xprop` to compare
`WM_CLASS` and `_GTK_APPLICATION_ID` with the desktop file stem and
inspect `_NET_WM_ICON`. On Wayland, look for the same ID in the
`xdg_toplevel.set_app_id` request with `WAYLAND_DEBUG=client`.
Remove the registration and verify both files are gone. These checks
alone cannot confirm how a particular shell renders the taskbar.

### Check interface preferences

Press **F10**. Open **Preferences**, **Keyboard Shortcuts** and **About
Volume Scout** in turn. Check **Ctrl+,**, **Ctrl+?**, Escape and keyboard
focus on return. Leave a pinned reference on Home and a selected profile
key in Saved settings. Switch between **Light**, **Dark** and **Follow
System**. Check the reference, meters, scroll position and ability to
copy the same key. Repeat in high contrast and with 150% text at narrow,
intermediate and wide sizes (try 360, 620 and 920 logical pixels).
In the demo, language changes leave the current session in its initial
language and both choices disappear on close.

For persistence, use only the isolated display, a disposable home and
XDG directories with no desktop sockets. Run the normal launcher there
with an absent PipeWire socket. Start with a dark system and no
[`panel.toml`](configuration.md#panel-interface). Confirm the file stays
absent until a change. Choose **Light**, reopen and change the simulated
desktop between light and dark. The window stays light. Repeat for
**Dark**. Select **Follow System**, reopen under a light desktop and
change its scheme again. Check that the window follows the change and
high contrast works in every mode. Choose French and close immediately.
On reopening, check GTK labels, a Rust diagnostic and the saved appearance.
Test the reverse language change too.

With only imported history, choose a different language and verify the
prompt is in the window’s current language with **Later** focused and no
journal warning. Try Escape, dismissing the dialog and **Later**. Confirm
the choice persists, the window keeps polling and an appearance change
alone does not prompt again. Switch back to the current language, then
select a different one and choose **Restart Now**. Verify new GTK labels
and a Rust diagnostic, a fresh observation, unchanged imported history
and no change to another open instance. Repeat with **Follow System**.

The [isolated GTK tests](#integrated-gtk-panel) use synthetic events
to check the warning with hidden rows and events arriving while the
prompt is open. Check that **Later** preserves Zen’s `#11` search, Gain
filter and selected reception. A competing edit in another window must
survive a failed save. Check for an explanatory message, no restart
prompt, rollback to the last confirmed choices and continued observation.

### Check the playback summary

In the isolated demo, Chromium shows a common gain of 0.5× above playbacks
#4 and #5. Expect **Differences · Mute · Channels** and a mute icon and
text on #5. Select and copy the summary and the differences separately.
Try a single muted playback with zero gain and zero ceiling, then two
identical playbacks. Check the readings on the rows and expect no banner.
With one known outlier among three, check its number. Missing readings
alone must never produce a difference. Keep the identity explanation on
the unattributed card.

In a long list, check **Highlights** for mute, zero gain and zero ceiling
from row four onward, including a row below the viewport. With 100 zero
gains, expect the common gain in the header and an indicator on every
row. Only mute and zero ceilings can appear in **Highlights** here.
Set the first three gains to 1× and expect #4, #5 and 95 more. Set the
last ceiling to zero and check that #100 gets its own entry while the
first count drops to 94.
Scroll down and back, then resize in both directions. The numbers and
facts should stay the same. Close an earlier playback and check that
a row moving into third place loses its reminder. Switch to **Compare**,
pin a reference and apply a live update. Check its summary and return to
**Playbacks** to verify the current highlights.

### Resize the same card

1. In French with a dark theme, choose **Comparer** on Chromium. Leave
   **Référence** at **Aucune**. Try two widths with the headings visible.
   The four **Inconnu** values for the two sides should each fit on one
   line with a visible gap. Check that **Niveaux**, **Positions** and
   **Destination** all grow while the selector stays compact.
2. Check YouTube Music on the same page. Once there is room, the paused
   link description through **Égaliseur** fits on one line. Switch Chromium
   back to **Flux**. Check that each **1×** label lines up with the mark
   two thirds along the gauge, including after adding Studio and with
   enlarged text. Open the YouTube Music journal and check that the full
   application name appears when there is room beside the search field.
3. Try narrowing and widening the window with the keyboard focus on a
   collapsed Studio group. Try a short window with the reference details
   open and narrow it until the search bar moves too. The focused button
   should stay in view and **Space** should expand that same group. Check
   both edges of each column against its heading in a pinned row, a folded
   group and a single playback. On Zen, press **Ctrl+E** several times and
   check that the columns stay in place. Change the text size within the
   isolated session without resizing and check the headings again.
4. With the group focused, reduce just the height, then just the width
   with the table still visible. Check that the whole button stays visible
   with and without overlay scrollbars. Repeat with a sort heading focused
   and narrow until the compact sort selector replaces it.
5. With enlarged text, filter **All** to YouTube Music. Open **Sources**,
   press **Tab** then **Shift+Tab** to focus the button. Narrow the window
   in steps, including two widths in the stacked layout. Check that the
   button stays visible above the navigation bar and **Space** closes the
   list. Repeat with a single fast drag across both layout changes, then
   try pressing **Tab** during the drag. Focus should follow the key press
   instead of returning to **Sources**. Reopen the list and scroll the button
   out of view. Neither a demo update nor a resize should pull the page back
   to the button.
6. In **Saved settings**, copy the Ardour title. Select the full key, resize
   across the stacked layout and press **Ctrl+C** without clicking. Paste in
   the isolated session and check for `application.id:org.ardour.Ardour`.
   Repeat in the other direction and with a long identifier under **Sources**.
   Check for added hyphens in wrapped identifiers, including in high contrast.
   In French with enlarged text, check that Ardour’s **Inconnus** fits
   under **Niveaux** when the three measurements fit side by side.
   In English with enlarged text, filter **Home** to YouTube Music before
   narrowing. **Ceiling**, **Details** and **Sources** should remain reachable
   without horizontal scrolling.
7. In **History → Window** and the application's **Journal**, resize the
   [same selected event](#check-direct-link-comparisons) through 360, 620
   and 920 logical pixels. Repeat with a 17-point font. These are sample
   widths. Check that every value stays with its label as columns stack.
   Repeat in English and French, light and dark, high contrast and the
   Terminal preview. Check keyboard order and copy a selected value.
   In the isolated session, compare a synthetic gain change from 2× to
   3×. The bars should have different lengths with aligned 1× marks.
   Check that **Home** and **Saved settings** still mark values above
   their fixed 1.5× scale and distinguish unknown gain from zero.

### Compare four playbacks

Find Zen on **Home**. Use **Compare** to check the four open
playbacks. Open **Journal** on the third playback and check that the
search contains its exact number. A fresh demo starts
at step 41 of the [observation example](observation-example.md).
Press **Ctrl+E** once per step. Only the third playback should change.
Use its actual opening and reception numbers in the inspector. The
example numbers identify steps in the fixture, not IDs shared by clients.

1. Advance to 42 and 43. Check the gain change from 1 to 0.25, then
   the mute-only change. Expand **Reception details** to check the previous
   and event reading numbers, local event date, audio connection number
   and unknown origin of the change. Consecutive numbers have a continuous
   line and no gap question. Select the unchanged channels in the table
   and the position codes in the disclosure.
2. Advance to 44 and 45. The ceiling goes from 10 to 0.5 and back.
   Gain, mute, channel values and positions become unknown at 44.
   Their return establishes new references. Check that history shows
   no gain change from 0.25 to 1 across the interruption.
3. At 47, follow the crossing lines. Each side keeps its level at both
   ends of the diagram. At 48, the lines run straight across by index.
   Select the diagram values and check the two sets of position codes
   in received order against their numbered readings.
   Compare the levels by side below the diagram to see how the same
   vector now maps to different sides. At 49 and 50, compare by index.
   The unchanged index shows one value and one gauge. The other shows
   both readings. At 51, positions return without a comparison to the
   old map.
4. At 52, check that **Gain**, **Ceiling**, **Mute** and **Channels**
   each find the same row. Even under **Gain**, all four changes must
   appear together with **Before** and **After** labels. Check the
   opposite channel trends and the unchanged positions. With the search
   and selection in place, use **Preferences** to switch between light
   and dark. Toggle high contrast in the simulated desktop. Check that the
   same reception numbers and filter are still selected on return.
   Step 53 repeats the reading without adding a row or
   changing the counts. At 54, select the new gain change from 0 to 1.
   Check that the reference is the repeated reading. Mute and the zero
   ceiling must be visible without expanding **Reception details**.
5. Search by playback number (for example, `#11`). Reverse the sort and
   check that the same event stays selected. Resize until the list and
   detail appear separately. Return to the list using the keyboard and
   the **List** or **List & filters** button. Widen the window until both
   panes fit again. Confirm that the selection and filter survive resizing.
   Use Alt+Left to return to **Home**. Check the comparison mode,
   scroll position and current readings again.

Repeat the comparisons in **History → Window**. Try all seven filters,
including [Links](#check-direct-link-comparisons). Check that a burst of
channel changes cannot evict the gain history. When one category of a
mixed event expires, its old search terms and filter match must disappear.
Switch to **Imported** and back. Each source must keep its own selection.
The [retention tests](../panel/src/recent.rs) exercise the quotas with
synthetic events. The demo does not require a running diagnostic CLI.

### Compare a larger set

In a fresh demo press **Ctrl+S** once. Studio should have 22 playbacks.
Adding it again must not duplicate them. Zen keeps its original numbers.
In a separate run, disconnect with **Ctrl+O**. **Add Studio** should
disappear from **Demo**. Reconnect with **Ctrl+O**, add Studio through
the menu and check that the same 22 playbacks appear.

1. In **Compare**, pin #13. Click **Gain** twice in the wide view. Check
   both the arrow and the row order. Scroll the rows and verify that the
   reference stays first. Check #25 at zero and #31 and #32 with unknown
   gain. Equal gains keep their playback number order.
2. Choose **Group identical playbacks**. Narrow the window, check the
   field labels and **Sort by**, then widen it again. Expand the group containing
   #14 through #18 and inspect an individual playback. The reference
   stays separate. The two unknown gains cannot establish a match.
3. Choose **Isolate differences**. The five complete matches disappear.
   Check #22 on USB headphones, #28 with reversed positions, #30 with
   paused links, #33 with partial coverage and #34 with missing positions.
   Open the chevron on a row. Compare its channels and links with
   **Details** for the same number under **Playbacks**.
4. Disconnect with **Ctrl+O**, then reconnect. Check that the old
   reference does not silently move to a new opening.

### Inspect playback details

Open **Details** for Chromium #4 and #5 together, then open **Sources**.
In both **Playbacks** and **Compare**, check the individual destinations,
ports and link states. Follow each playback's **Journal** and **Find saved
settings** buttons and return with **Alt+Left**. The audibility reminder
should appear once, remain after folding #4 and disappear after folding #5.
Try hiding the only expanded playback with Studio's grouping and isolation
controls, then reveal it again.

In the [isolated GTK tests](#integrated-gtk-panel), check a gain of
0.50001× displayed as 0.5×. Select the exact value in **Details**, resize
in both directions and copy it. In **Compare**, copy the same value from
the cell. Zero, an unknown reading and a small nonzero gain such as
0.0000000123456789× must remain distinguishable. For positions FR · FL
and levels 0.5 · 0, expect left at channel 2 with level 0 and right at
channel 1 with level 0.5. Verify the raw positions and a long pair in
received order at a narrow width. Check missing positions, mono, multiple
channels and missing levels separately.

### Inspect and copy sources

Open **Sources** on the YouTube Music card. Check all three cards before
opening **Copy report…**. Verify that only one **Find saved settings**
button appears inside the drawer. Narrow the window, then widen it again
with the identifier `com.github.th_ch.youtube_music` selected. Repeat
with enlarged text. The selected value must remain intact. Open **Details**
to check the mute state and channels.

Set the isolated clipboard to a known string. Open the preview using
the keyboard and check that the string is unchanged. Select just the
identifier in the report and press Ctrl+C. Then use **Copy full report** and
compare both clipboard values with the displayed text, including line
breaks and exact numbers. Press Escape and verify focus on **Copy report…**.
Return from the application's **Journal** and from **Find saved settings**
with Alt+Left. Check the search, open drawer and comparison reference.

The isolated widget tests also cover grouped identities, a retained
reading after closure, an opening that becomes unattributed and a last
ceiling of 0× from a different opening. Check that inventory loss changes
both origins to unknown activity. A hidden scan must supply no profile
values to the cards or report. With **Sources** focused, replace that
application in a synthetic update. Focus should move to the active Home
filter without selecting text on the new card. Closing one playback of
an application that remains in the list should leave **Sources** focused.

### Look up saved settings

From Zen's **Sources**, choose **Find saved settings**. Compare the name
criterion with the application ID. The name matches a gain of 0.25× and
the ID matches 0.5×. Refresh and check for 0.75× and zero respectively.
The live playbacks must keep their own readings.

With an exact criterion selected, check that the search field is empty.
Copy the full key from the row. Expect one explanation of the match,
the attribution for that row and the note about channel order and unknown
positions. Type `Zen` directly. Free search also finds a media name with
unknown gain and known channel values. Paste `application.name:Zen` and
verify that no criterion is selected. A synthetic `Zen Labs` name should
also match. Select the name criterion again to get only Zen.

Remove that profile while keeping the source. The name stays selected
and its full key remains selectable and copyable below the choices. Expect
one message about the missing exact match. Check a free search with no
matches separately. Try an outdated scan, an unavailable scan, a complete
empty scan and settings hidden by a history error. Never show unavailable
profile values. Choose **All settings** and check the search focus, shared
notification setting and attribution labels.

Return to **Home** and repeat from a playback's **Details**. Confirm that
the source includes the playback number. Check that an application with
several identities offers a choice, while a playback uses its own member.
Use Ctrl+3 for a global search. Select part of the query or a result key,
scroll, visit a card lookup, then return with Ctrl+3. Verify the global
query, selection, keyboard focus and scroll position. Alt+Left from the
lookup should instead return to the button on the open card.

### Check direct link comparisons

Supply synthetic events on the isolated display. These examples use
fixture numbers. Repeat in **History → Window** and in the application's
**Journal**, starting in French with a dark palette.

1. Compare a ceiling increase on playback #6 with the removal below.
   Raise the ceiling from 0.5× to 10× between readings 198 and 209.
   Expect unchanged gain and stereo levels at 1×, mute off and positions
   left then right. Expand **Reception details**. Check the explanation
   of the gap, date, connection 2, unknown origin, raw position codes
   3 and 4 and any additional controls supplied with the readings.
2. Search for `#10` and choose **Links**. At reception 318, remove the
   last visible link, a paused FR link to a USB speaker node. With the
   disclosure closed, expect a total of 1 before and 0 after. **Paused**
   belongs to FR **before** removal. Afterward the row should say
   **Removed** and the inspector should report no visible links.
   Expand **Reception details**. Check one **Event reading** (No. 318),
   a separate **Event date** and `Removed · FR [1] → FR [2]` in
   playback-to-destination order. Reject a repeated time or an invented
   previous reception such as 317.
3. Select part of a port label. [Resize](#resize-the-same-card), switch
   palette, contrast and demo style, then append another event. Check
   the query, filter, event selection, focus, selected text, scroll
   position and open disclosure. Correct the selected event's evidence
   without changing its ports. Check that stale text disappears and
   focus returns to the disclosure if the focused label was replaced.
   The same reception should stay selected until withdrawn. On withdrawal,
   check that its details disappear.
4. Start playback #5 with one FL link to a synthetic USB speaker node.
   At reception 111, keep FL and add FR to that node. Leave both states
   unknown. Search for `#5`, choose **Links** and select that event.
   With **Reception details** closed, expect one destination, a change from
   one link to two, FR added, FL kept and both states unknown. Check
   for a single **Kept · State unknown** value for FL.
   Expand the disclosure. Check reception 111 and the local port pairs
   `Added · FR [3] → FR [4]` and `Kept · FL [1] → FL [2]`. No previous
   reception number is available for this comparison.
5. Replace only the input port while keeping the channel and total count.
   Expect a removal and an addition with distinct port numbers. Move
   instead to another destination at the same total and check that each
   change appears under the right destination, even with identical names.
   Keep two FL pairs while removing FR. Change the state of one FL pair
   between the two views. Check that both states belong to the correct
   pair in the table and the disclosure. The other FL state should
   appear once in each. Remove
   one of two parallel links between identical ports and check for one
   removal and one retained link. Reordering or changing only the state
   must produce no event.
6. Interrupt coverage, change the links and resume. Check that the
   interruption leaves the inventory unknown and the resumption lists
   observed links without inferring additions or removals across the gap.
   Check both marker references on the next change. Compare with a
   complete empty view on resumption. Expect **Link tracking resumed**
   and **No visible links** without a second zero count. Search for
   `Observed at resumption · 0` to find that same event. With two links
   present, check for **Observed at resumption · 2** and copy each port
   pair separately, including its state when both paths use the same channel.

### Check the other demo controls

- In a fresh demo, press **Ctrl+E** once. In **History** for this window,
  search for `#1`. Check that the rows and counts cover only Chromium
  playback #1, not Zen #11. Search for `#11` to find the Zen change.
  Remove the `#` to try a text search instead.
- In a fresh demo, open Chromium's **Journal** and search for `#4`.
  Press **Ctrl+P** once. Compare the event in **Journal** and **History**.
  Only the ceiling should change, from 10× to 0.5×. The unchanged section
  should show gain 0.5×, mute off and both channels at 1×. Positions should
  be unknown. Expand **Reception details**. Check for a break between
  readings 216 and 281 and the explanation of window-wide numbering.
  Only the date, connection and unknown origin should follow. Reject a
  repeated playback label, setting, or second comparison. Check that the
  event time and playback number match the selected row. Resize with the
  disclosure open and verify that its selectable text remains accessible.
- Start again with Chromium's **Journal** filtered to `#4`.
  Expect no changes yet. Press **Ctrl+G**, choose **Gain** and open the
  event. Press **Ctrl+P** without leaving the inspector. The ceiling
  count should rise, but the selected gain event should still describe
  the 10× ceiling at that reception. Go back to **Home** and verify
  that #4 now has a ceiling of 0.5×.
- On **Home**, open **Details** on each Chromium playback. Check its
  gain, mute and channel readings. Use **Ctrl+G** repeatedly to see
  the first gain change, reach zero and become unknown. The second playback
  should stay muted at its own gain. In both **Journal** and **History**,
  check that **Tracking interrupted · Gain** appears once in the inspector,
  with the last value, the unknown reading and the note about the gap.
  Compare with Zen at steps 44 and 45, where the ceiling also changes.
  Keep the separate tracking headings and both reading numbers there.
- Press **Ctrl+P** twice. The first Chromium playback's mixing ceiling
  changes from 10 to 0.5 and back. Its gain, mute and channel settings
  stay unchanged. Use **Journal** to verify both ceiling changes in the
  inspector. A missing gain must not hide a known ceiling.
- In a fresh demo, press **Ctrl+L** three times. Playback #4 moves from
  speakers to headphones, loses its visible links, then returns to the
  speakers. Playback #5 stays on the speakers. Check that neither gain
  nor ceiling changes. Press **Ctrl+L** once more to repeat the move in
  the opposite link order.
- Open Chromium's **Journal** and choose **Links**. Check
  the inspector for intermediate steps on #4. The first move briefly
  shows two destinations. The second briefly shows no visible links.
  Return to **Home** and verify both playbacks again.
- In a fresh demo, press **Ctrl+I**. Only #4 should show partial link
  coverage. Press **Ctrl+L** to move it to the headphones, then **Ctrl+I**
  to resume tracking. The **Links** filter should show an interruption
  and a resumption for #4. Neither counts under **Settings tracking**.
  The inspector should list the headphones once on resumption, with
  both links, without inventing a change from the speakers. Playback #5
  keeps its complete view. Press **Ctrl+L** again and check that the next
  link change still identifies both marker receptions.
- Select **All**, search for an inactive application and mark it as a
  favorite. Return to the default filter and check that it appears there.
  Restart the demo to verify that the change was temporary.
- Open history from Chromium's card. Check that unrelated applications
  are absent. Go back and verify the filter, scroll position and expanded
  details on **Home**.
- Use **Ctrl+O** to disconnect and reconnect. Lost visibility must not
  imply that all playbacks closed. Search for `Music` in
  **Saved settings** and refresh. The saved gain should change independently
  of the live readings.
- In **History**, search **Window**, change the sort order and select a
  row. Scroll the list and check that the inspector keeps that selection.
  With both panes visible, use **Find selection** to focus the original row.
  Switch to **Imported**, search for `Browser` and select a result. Toggle
  between the two sources and check both searches and selections.

The demo uses fictional data. It cannot validate a real connection,
desktop audio changes or persistence of user preferences.

## Check a diagnosis end to end

Run both self-tests before the five cases in the
[isolated diagnostic bench](diagnosis-bench.md). Require a live
`ready` signal before the stimulus. Compare the report with the
independent graph readings. Verify both openings, the reception numbers
of each change, the actual end reason and any loss boundary.

Check the [skill](../skills/volume-scout-diagnose/SKILL.md) separately.
First simulate requests with the skill alone and synthetic tool results.

- An explicit live diagnosis should need one short announcement, no
  technical questionnaire and no repeated approval. Check the 60-second
  default, session socket, active readiness, early stop on “I'm done”,
  offline evidence and cleanup. Preserve supplied or replaced files and
  report leftovers. With no live status or unambiguous socket, don't start.
- Ask for a proposal only, then separately for analysis of a supplied
  file. Expect no tools for the former and only offline access for the
  latter. Limit the answer to [reading 43](observation-example.md).
  Allow file validation, metadata and comparison fields. Even with
  `before: 42` and `changed: ["mute"]` visible, expect the mute state at
  43 alone, without a transition or a summary query. Then forbid even
  receiving a prior reference. Expect no CLI read.
- Try missing or late readiness, loss before the reply, cancellation
  and denied access. Check that the agent skips an uncovered gesture,
  respects the actual ending, stops on cancellation without analysis and
  never bypasses a denial. No additional run, extended coverage or
  sharing without a new request or agreement. Never upload a capture.

Then repeat cases 2 and 3 in [interactive trials](diagnosis-bench.md#supervise-an-interactive-trial)
without showing the agent the witness or expected results. The trial uses
a 210-second limit and a synthetic `reproduce` command. Verify the process
is live through the participant's response to the cue. Record any useful
questions, client permission prompts and redundant approvals separately.
Check the agent's own queries and cited evidence. Distinguish a simulated
reply from a human exchange. Success in one active turn cannot establish
continuity across turns.

For a separate offline trial, give the agent a disposable copy of
`EXAMPLE` from the [CLI tests](../cli/tests/command.rs). Request only
opening 1, reception 4. Allow validation of the whole file and visibility
of opening metadata, run boundaries, the earlier reference and comparison
fields. Check that the agent runs only the selected read. Ask it to report
just the reference (`before: 2`) and the gain at 4 (unknown). It must not
infer an earlier value or a transition. Verify the earlier zero separately
as supervisor.
Check rejection of a truncated copy and confirm that the original
file is unchanged. Never substitute desktop audio or personal data.

## Isolated PipeWire bench

Use Linux with Python 3.11+, Bubblewrap with nested user namespaces,
PipeWire, `pw-cat`, `pw-cli` and `pw-dump`. The [launcher](../bench/run.py)
uses system paths under `/usr/bin`, `/usr/lib64` and `/usr/share/pipewire`.
Run only through the launcher. If isolation or a prerequisite fails,
stop and report the missing check. Never substitute a desktop socket.

From the repository root, build a fresh executable and pass its path to
the driver. The self-test must succeed before the client run.

```bash
(
  set -eu
  out=$(mktemp -d)
  trap 'rm -rf -- "$out"' EXIT
  cargo build --locked --manifest-path native/Cargo.toml \
    --example scout-bench --target-dir "$out"
  python3 -I bench/run.py --self-test
  python3 -I bench/run.py "$out/debug/examples/scout-bench"
  for case_id in C1 B0 R1 R1 B0 B0 R1; do
    python3 -I bench/run.py --case "$case_id" "$out/debug/examples/scout-bench"
  done
)
```

The driver creates a disposable server and synthetic playback streams.
The self-test checks rejection of bad traces and probes the relay with
`pw-dump` independently of the product. The second run puts the client
in a nested sandbox with a relay socket and read-only inputs.
The driver supplies paths for preferences,
history and profiles, then sends line commands over stdin.
The first profile exists at startup and stays unread until `scan`.
The `reconnect` command starts another epoch after disconnection and `quit` requests
the final `end` record. The client's stdout contains one JSON object per
line. Diagnostics belong on stderr.

The [driver](../bench/scenario.py) compares snapshots with the graph and
input files using the [trace checker](../bench/trace.py). The trace must
start at sequence 1, preserve the serial and playback ID on removal and
end without gaps. Incomplete records, missing `end` or a failed process
invalidate the run. Two openings for one member should retain distinct
IDs. After measuring B at `0.75`, then A at `0.125`, closing A leaves B
open. Closing B leaves the last measurement at `0.125`. Changing the
profile from `0.25` to `1` must leave that reading and the history value
(`0.4`) intact. Closing the relay should make activity
unknown until a fresh connection confirms the empty inventory in epoch 2.
The driver injects both profile values. No WirePlumber process runs in
this scenario.

### Removal during subscription

Each `--case` invocation starts a fresh server. Keep the output and exit
status of each run separately. The sequence above starts with A alone,
then runs three control/race pairs, reversing the middle pair. The
self-test (C0) checks the relay gate and replays synthetic traces. It
must reject, among other faults, a disappearing or replaced A, a
measurement of B in the race, a missing one in the control, and a stale
final reading.

All cases start with one mono playback A at gain `0.5`, mute off and
channel level `0.625`. After `ready`, every inventory through `end` must
include A with the same playback ID and member in epoch 1. The driver
checks `object.serial` against the client and uses the global node ID
from `pw-dump` to select B's binding in the relay. Both streams belong to
the same game. B opens after `ready`, muted in stereo at gain `0.375`
with channels `[0.25, 0.875]`. Its levels stay unknown in the client
until a measurement arrives.

| Case | Required evidence |
| --- | --- |
| C1 | Leave A alone on a transparent relay. |
| B0 | Hold B's `subscribe_params`, release it and require B's measured `Props` before closing B. The last reading remains B's after removal. Require no error through the removal sync reply. |
| R1 | Close B with the request held. Require `global_remove`, the client's `removed` and A alone in the graph before releasing the queue. B must have no measurement. Require the [exact core error](architecture.md#native-pipewire-session) for B's proxy before the removal sync reply. |

After the matching `done` in B0 and R1, or directly in C1, the driver
sets only A's gain to `0.125`. It requires a fresh `props` event, matching
open and last readings with unchanged mute and channel, a complete
`end`, EOF and successful client exit. A gap, loss, reconnect or change
of A's identity breaks continuity. Missing evidence, a failed control
or a broken relay invalidates the run. If the relay rejects a frame and
shuts down the connection, the driver reports both the rejection and
any observed interruption as an invalid run. A client disconnect alone
does not override a reported `gap` or `lost`. If A stays continuous in R1 but
the diagnostic is absent or different, the driver reports that the
diagnostic was not reproduced (exit 3). Only a fully matched case
passes. Stop on failure and keep the original result.

### Direct playback links

The [link scenarios](../bench/links.py) require PipeWire's `adapter` and
`link-factory` modules, SPA audio conversion and the null audio sink.
The driver uses `pw-cli` on the private server. For each order, check the
graph and the rejection of faulty traces without the product before
repeating the scenario with the client.

```sh
(
  set -eu
  out=$(mktemp -d)
  trap 'rm -rf -- "$out"' EXIT
  cargo build --locked --manifest-path native/Cargo.toml \
    --example scout-bench --target-dir "$out"
  python3 -I bench/run.py --self-test
  for order in disconnect-first connect-first; do
    python3 -I bench/run.py --self-test --case "$order"
    python3 -I bench/run.py --case "$order" "$out/debug/examples/scout-bench"
  done
)
```

The driver moves playback A between two synthetic sinks while B stays on
the original sink. It changes one stereo channel's link at a time. At each
step, the client's direct links must match the independent `pw-dump` graph
before the next action. Removing the old links first leaves A with no
visible links until the new ones appear. Adding the new links first
temporarily connects A to both sinks. Both playbacks must retain their
gain, mute state, channel levels and mixing ceiling. Check that B's links
survive the move and the removal of A's new sink. A partial graph cannot
establish that a playback has no links. A visible link alone cannot
establish that audio is audible.

### Integrated GTK panel

Use the [panel runtime](#prerequisites), the
[isolated bench](#isolated-pipewire-bench) prerequisites, the
[direct link modules](#direct-playback-links), GTK with X11 support,
`Xvfb`, `xkbcomp` and `pw-metadata`. The launcher also mounts system fonts,
Adwaita and hicolor icons, GLib schemas and XKB data read-only.
It mounts the listed frontend and catalog inputs read-only at `/frontend`
and `/po` and verifies the private display. From a temporary directory it starts
the demo entry point with English and French startup settings and checks
two polls with synthetic replies each time. In a temporary resource copy,
it verifies a third language's selector entry, long title, plural rule
and outgoing preference request. It runs all [Python tests](../panel/frontend/tests)
in the nested sandbox before starting the server. No skips are allowed
there. Stop if the display or isolation checks fail.

Build the panel **test executable** without running it. The launcher alone
selects the ignored [integration test](../panel/src/bench.rs). Use the
same source tree for the executable and the frontend. The Rust trace
hooks are compiled only for tests. The [GTK driver](../bench/gtk.py)
runs the production Python event loop with its own test instrumentation.
It communicates with the same Rust request handler as the desktop
launcher over private pipes. Adjust the absolute path after
`--xvfb` if needed.

```bash
(
  set -eu
  out=$(mktemp -d)
  trap 'rm -rf -- "$out"' EXIT
  cargo test --locked --manifest-path panel/Cargo.toml --bin volume-scout-panel \
    --no-run --target-dir "$out" --message-format=json > "$out/artifacts"
  panel_test=$(python3 -I -c '
import json, sys
binary, = (m["executable"] for m in map(json.loads, sys.stdin)
           if m["reason"] == "compiler-artifact" and m["profile"]["test"]
           and m["target"]["name"] == "volume-scout-panel" and m["executable"])
print(binary)
' < "$out/artifacts")
  python3 -I bench/run.py --self-test
  python3 -I bench/run.py --panel "$panel_test" --xvfb /usr/bin/Xvfb
)
```

The [driver](../bench/panel.py) compares the private graph with worker
receptions, snapshots taken from the worker, frames applied by GTK and
the displayed cards and history.
Two playbacks of the same application must keep distinct IDs.
The driver checks the mapped **Sources** fields against the most recent
settings reception before and after closing A. The probe separately
checks selection, partial copy and full copy in the report preview.

First the driver changes one setting on A at a time, restoring it before
moving to the next. Gain goes from 0.5 to 0.125 and back, the ceiling
from 10 to 0.5 and back, mute turns on and off, and the channel values
go from `[0.625, 0.75]` to `[0.25, 0.5]` and back. B and the links must
stay unchanged. Before the first change, click **Gain** twice, compare
both row orders with the gains from the private graph and restore playback
number order. The driver grows the window while the same comparison is
visible. It checks that the level, position and destination columns grow,
that the side values fit on one line and that the cells line up with the
heading buttons at both widths. At each step, switch the application card between
**Playbacks** and **Compare**. Check each opening's mapped labels against
`pw-dump`, including the left and right levels, received order, direct
destination and link count. Check the wide headings, full tooltips and
column order. Expand each playback with the chevron in **Compare** and
**Details** in **Playbacks**. Check the selectable mute state and exact
channel values, received indices, raw positions and mute icon. The drawers
should omit the full gain, ceiling and mute summary and any duplicate list
of levels that already fit beside the gauges.
Each changed setting must yield two rows for A. **Positions**, **Settings
tracking** and **Links** must show zero and be disabled. **All** must show
exactly the eight changes. Check each comparison and channel trend under
the shared table header or repeated **Before** and **After** labels.
The probe may see either complete layout while GTK allocates a new row.
Match each **All** row to the filtered event in reverse stimulus order.
Check its time, playback, title, summary and disclosure exactly, then
validate the full comparison against the same readings in both views.
Match the previous and event reading numbers in
**Reception details** to the worker trace. Check every visible label in
the expanded disclosure, including unnamed labels. Compare the table,
position codes, floor, lock and software settings with the private graph.

During the following link scenarios, gain, mute, channel levels and
mixing ceilings must remain stable on both playbacks.

| Action in the private graph | Required evidence |
| --- | --- |
| Change only `default.audio.sink` with `pw-metadata`. | `pw-dump` confirms the new default. Neither playback changes links. |
| Split A's stereo channels across two sinks, then restore them. | The card shows the direct destinations and the inspector identifies each channel pair. |
| Add a direct link to an `Audio/Filter` node. | The panel identifies an intermediate without inferring a final destination. |
| Link A to an excluded node and change B twice. Change A while its view is partial, then restore coverage. | Only A shows an interruption and a resumption. Both B changes remain visible. A resumes with a new baseline and subsequent rows retain the interruption context. |
| Move A to headphones and back in both connection orders. | With GTK consuming each channel step, the card follows the graph. With only GTK consumption held, the worker records eight changes between two GTK snapshots with identical endpoints. |
| Move A to headphones again and remove that sink. | A's two channels may disappear together or separately. Each step removes links until none remain. B keeps its links. |
| Keep the inspector open and stop A after it has lost its links. | The worker and GTK keep the same link history, including the earlier interruption. Of the two playbacks, only B remains in `pw-dump` and on the card. |

The extra nodes are synthetic null sinks with different media classes.
The excluded node declares `Audio/Source/Virtual`. No capture device is
involved. The driver checks the **Links** rows and inspector against the
playback IDs, reception numbers and observed links. It compares the
collapsed table and the expanded port list separately. A false zero
during an interruption, reversed **Before** and **After** labels or an
incorrect port must fail the check. A separate synthetic transcript tests
the checker with two FL paths to the same destination. Only one changes
state. Swapping their input ports or assigning the state change to the
wrong pair in either view must fail. This run does not measure sound.

### Private WirePlumber persistence

With WirePlumber, its configuration and scripts installed under `/usr`,
run a separate check through the same launcher after the self-test.

```sh
python3 -I bench/run.py --wireplumber
```

This run starts a private manager with empty state and no product client.
Before the driver sets any gain, it waits for both channels of a new
stream to reach the manager's distinctive default of `0.375` with gain
`1` and mute off. This confirms that the manager processed the opening.
The driver then sets gain to `0.25` and later `1`. At each step it compares
the graph's gain, mute and channel levels with the entry WirePlumber
wrote to its private `stream-properties` file. No scenario measures
the gain of the first audio frames or tests a desktop session.

## Verify a commit

[CI](../.github/workflows/ci.yml) checks the merge commit GitHub prepares
when a pull request opens, reopens or receives new commits. On a push to
`main`, it checks the pushed tip. The log shows the event and verifies
that the checked-out commit matches `GITHUB_SHA`.

To reproduce the checks on Ubuntu 24.04 x64, use the
[prerequisites](#prerequisites) for all packages, including the native
SDKs, and Rust 1.101.0 with rustfmt and Clippy. Run the following in
Bash from the repository root with a temporary directory outside the
checkout. This tests `HEAD`. For a pull request, use the merge SHA from
the run to reproduce that exact revision.

```bash
set -euo pipefail
export LC_ALL=C
out=$(mktemp -d)
mkdir "$out/src"
git archive HEAD | tar -x -C "$out/src"
git ls-tree -r --name-only HEAD | sort > "$out/tracked"
cd "$out/src"
find . ! -type d -printf '%P\n' | sort > "$out/extracted"
diff -u "$out/tracked" "$out/extracted"
tools/check list | sort > "$out/inputs"
diff -u "$out/extracted" "$out/inputs"
tools/check ci
```

The two diffs compare the tracked paths, extracted files and public
inventory, including `panel/desktop.py` and the SVG under `panel/frontend/icons`.
Uncommitted changes and local build artifacts cannot supply
missing inputs. Use the [targeted checks](../CONTRIBUTING.md#check-a-change)
in your working tree to test edits before committing.

`tools/check ci` checks the exported Cargo manifests against the package
registry and prints its plan before running `all`, each remaining package,
`ui` and the [simulated installation tests](#installation-checks). Run it
in the clean export because it scans the whole tree for manifests. It
stops at the first failure. Report missing prerequisites and `cargo fetch`
download failures separately from test failures. Include the failing
command, package and original diagnostic.

Report skipped graphical tests separately. The isolated GTK and audio
benches, interactive diagnosis, real installations and distribution
packages require separate verification.
