# Volume Scout preferences, version 1

[`volume-scout-config`](../config/src/lib.rs) keeps two independent files in
`$XDG_CONFIG_HOME/volume-scout/`, falling back to `~/.config/volume-scout/`
when the variable is unset, empty or relative. Use UTF-8 TOML up to 1 MiB
per file. The smallest valid file in either case is `version = 1`.

## Panel interface

**Preferences → Interface** saves choices in [`panel.toml`](../config/src/panel.rs).
For example, to use a dark window with French text, the file would contain

```toml
version = 1
appearance = "dark"
language = "fr"
```

Both choices are optional and default to `"system"`. Use `"light"` or
`"dark"` to override the system appearance. For a specific language, use
its ID from [the language list](../panel/po/LINGUAS.json). If a translation
becomes unavailable, the panel warns you and follows the system language.
Changing appearance preserves the saved language ID.

A successful save that changes the effective language offers a restart.
**Later** keeps the choice for the next launch. **Restart Now** reloads
the file for a fresh observation in this instance. If the saved language
is no longer available or the new window cannot start, the current
session stays open.

Each window reads the file once. The first change creates it. An invalid
or unreadable file leaves inspection available with system defaults.
Correct the file and reopen the panel to edit the choices. If another
window changed it, reopen to load those changes before trying again.
Failed saves restore the last confirmed choices. The demo keeps both
choices in memory and never reads or writes this file.

## Catalog preferences

[`config.toml`](config.example.toml) stores applications, their identities
and favorites. Starring a group keeps it visible when no member is playing.
Removing the star keeps the group, its labels and its recognition criteria.
Neither action changes playback or saved audio profiles.

A missing file means no saved applications. The first save creates it.
An empty file is invalid.

### Fields

Keys are case-sensitive. An unknown or duplicate key at any level
invalidates the entire file. The panel reports the problem and leaves
the file untouched. You can still inspect playbacks and read valid
history, but you cannot save favorites until you fix the file and reopen
the panel.

| Location | Field | Meaning |
| --- | --- | --- |
| Root | `version` | Required integer 1 |
| `[applications.skyrim]` | `name` | Optional display string. Omitting it follows the first member's label |
| | `favorite` | Optional boolean. Defaults to `false`. Use `true` to star the group |
| `[[applications.skyrim.identities]]` | `app_id`, `name`, `binary` | Supply at least one nonempty string. Every supplied property is required |
| | `label` | Optional display string for this member. Defaults to the first available of `name`, `binary`, `app_id` |

Replace `skyrim` with a unique, nonblank persistent key. Quote a key
containing a dot, as in `[applications."org.example.Game"]`. Keep the key
when renaming a display label. Each application needs at least one
identity. Member order matters. An application can be offline.

The [catalog](../CONTRIBUTING.md#recognize-a-playback) checks exact criteria.
A name alone cannot identify a playback with certainty. The Codex
profile ID `local.codex.playback` alone is invalid. Duplicate criteria
are invalid even with equivalent Codex binary spellings.
Distinct criteria can still overlap and make recognition ambiguous.

### Keep favorites from an older file

If an older file still contains the fields below, the panel reports
**Unknown key**. Volume Scout does not convert the file automatically.

1. Close the panel, keep the original as a backup and edit a copy of
   `config.toml`. Keep `version = 1`.
2. Remove the root `[protection]` table and its `suspended` setting.
   If written as a dotted key, remove `protection.suspended`.
3. Remove `protected` and `gain` from each application and `excluded` from
   each identity. Keep application keys, names, `favorite` values and all
   identities in order, including their labels and matching fields.
4. Compare the copy with the [example](config.example.toml). Put the
   edited copy in place as `config.toml` and reopen the panel. Check
   **Favorites & active** for starred groups and **All** for the rest.

### Client responsibilities

1. Pass `XDG_CONFIG_HOME` and `HOME` to `config_path` in that order or
   supply a file path directly. The helper reads no environment variables
   and returns `None` if neither base path is absolute.
2. Use the [observer startup API](architecture.md#startup-and-history)
   to load preferences alongside history. Keep the successful `Config`
   for saving. For preferences alone, use `Config::load(path)` followed by
   `Catalog::from_preferences(config.preferences().clone())`.
3. `Config::load` returns `Result<Config, Vec<Diagnostic>>`. On error,
   report the diagnostics and keep observation available without saved
   catalog choices. Extra fields yield `Cause::UnknownKey` even if their
   value is `false`. A failed load provides no writable handle. Correct
   the file and load it again before saving.
4. After an edit, export with `catalog.export_preferences()`. If export
   succeeds, pass the snapshot to `config.save(&preferences)` on the mutable
   handle from the load. Report success only after the save returns
   `Ok(())`. On `Cause::Conflict`, reload and reconsider the edit. There
   is no automatic merge or watcher.

Each diagnostic carries the file, a property path when known, a cause and
an expected correction for localization. Array indices start at zero.
Source lines and character columns start at one. Invalid TOML can stop
parsing at the first error. The parser's syntax detail is supplemental
English text. A parsed document can yield several format and catalog
errors at once.

## Saving safely

For `config.toml`, a save validates the snapshot and checks that edited
TOML decodes to the same preferences. Ordinary edits retain comments
and formatting where possible. Structural changes can reformat tables.
Comments displaced by removals or rebuilding are kept at the end.
An unchanged private file keeps its bytes and inode.

Both files use the same [storage code](../config/src/storage.rs).
New directories use mode 0700. A save writes and syncs a private 0600
temporary file in the same directory. Adapter writers lock the directory,
check file identity and contents again and publish by atomic rename, or
by a non-overwriting hard link for first creation. A removed, newly
appeared or replaced file requires a reload. A symbolic link at the file
path is refused. Use a trusted configuration directory. An external editor
ignoring the lock can still write between the last check and rename.
