# Volume Scout preferences, version 1

[`volume-scout-config`](../config/src/lib.rs) reads and writes
[these example preferences](config.example.toml). A protection request
records a choice. Saving it cannot install a rule, change playback,
update a saved profile or establish which rules are running.

Use `$XDG_CONFIG_HOME/volume-scout/config.toml`, falling back to
`~/.config/volume-scout/config.toml` when the variable is unset, empty or
relative. Use UTF-8 TOML up to 1 MiB. A missing file means no applications
and no targets. The first save creates it. The smallest valid file is
`version = 1`. An empty file is invalid.

## Fields

Keys are case-sensitive. Unknown or duplicate keys invalidate the document.
All flags are booleans and default to `false`. A quoted number or flag is a
string and fails validation.

| Location | Field | Meaning |
| --- | --- | --- |
| Root | `version` | Required integer 1 |
| `[protection]` | `suspended` | Suppress all managed targets while keeping individual choices |
| `[applications.skyrim]` | `name` | Optional display string. Omitting it follows the first member's label |
| | `favorite` | Star the application independently of protection |
| | `protected` | Request protection for inheriting members |
| | `gain` | Optional finite number from 0 through 1 inclusive. Integer and floating-point values are accepted. Omission uses 1 and remains distinct from an explicit 1 |
| `[[applications.skyrim.identities]]` | `app_id`, `name`, `binary` | Supply at least one nonempty string. Every supplied property is required |
| | `label` | Optional display string for this member. Defaults to the first available of `name`, `binary`, `app_id` |
| | `excluded` | Keep this member in the group but omit its protection request |

Replace `skyrim` with a unique, nonblank persistent key. Quote a key
containing a dot, as in `[applications."org.example.Game"]`. Keep the key
when renaming a display label. Each application needs at least one
identity. Member order matters. An application can be offline.

The [catalog](../CONTRIBUTING.md#recognize-a-playback) checks exact criteria.
A name alone cannot identify a playback with certainty. The Codex
profile ID `local.codex.playback` alone is invalid. Duplicate criteria
are invalid even for excluded members or equivalent Codex binary spellings.
Distinct criteria can still overlap and make recognition ambiguous.

## Client responsibilities

1. Pass `XDG_CONFIG_HOME` and `HOME` to `config_path` in that order or
   supply a file path directly. The helper reads no environment variables
   and returns `None` if neither base path is absolute.
2. Use the [observer startup API](architecture.md#startup-and-history)
   to load preferences alongside history. Keep the successful `Config`
   for saving. For preferences alone, use `Config::load(path)` followed by
   `Catalog::from_preferences(config.preferences().clone())`. In the example
   suspension leaves `targets()` empty. Calling `set_suspended(false)`
   requests 0.8 for the game and 1 for Codex. The launcher stays excluded.
3. On `LoadError::BlockManagedCorrections`, reject the whole configuration.
   Immediately display the diagnostics, prevent use of previous targets
   and keep observation available. If a client manages automatic corrections,
   it must request a stop while keeping manual controls available. Preserve
   the user's suspension choice. Only independent confirmation can establish
   that a rule stopped. Offer to correct the file and explicitly reload it.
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

A save validates the snapshot and checks that edited TOML decodes to the
same preferences. Ordinary edits retain comments and existing formatting
where possible. Structural changes can reformat tables. Comments displaced
by removals or rebuilding are kept at the end. An unchanged private file
keeps its bytes and inode.

New directories use mode 0700. A save writes and syncs a private 0600
temporary file in the same directory. Adapter writers lock the directory,
check file identity and contents again and publish by atomic rename, or
by a non-overwriting hard link for first creation. A removed, newly
appeared or replaced file requires a reload. A symbolic link at the file
path is refused. Use a trusted configuration directory. An external editor
ignoring the lock can still write between the last check and rename.
