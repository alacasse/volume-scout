# Testing Volume Scout

Run [tools/check](../tools/check) from the repository root as a regular
user. Checks use synthetic data and temporary files. They require no
GTK, audio development libraries, display or running audio server.

## Prerequisites

- Use Python 3, a Rust 2024 toolchain with Cargo, rustfmt and Clippy, a
  linker and a temporary filesystem that allows executables.
- `core` uses only the Rust standard library and runs offline with an empty
  crate cache. For `config` and `observer`, provide Linux and registry access
  or a cache containing the locked dependencies. Configuration storage
  tests need advisory directory locks and hard links.
- Keep [config.example.toml](config.example.toml) available. Both the
  configuration and observer tests include it at compile time.

## Package checks

```sh
tools/check list
tools/check core
tools/check config
tools/check observer
```

`list` validates the public input paths and prints them in sorted order.
It does not build anything. A package check copies the selected inputs
and local library dependencies to a temporary tree, including uncommitted
changes. Missing inputs or symlinks in their paths fail the check. Extra
files are ignored. Use `tools/check all` to run all three package checks
from one copy of the full inventory.

Each package uses its own manifest and lockfile. The checks verify
dependencies, formatting, build, unit and integration tests, doc tests
and Clippy with warnings denied. Required test names must pass. Checking
a dependent package does not run its dependencies' test suites.

| Package | What the tests cover |
| --- | --- |
| [core](../core/tests) | Recognition, discovery, activity, grouping, measurements, profiles, protection choices and preference validation |
| [config](../config/tests) | TOML diagnostics, round trips, safe saves and external edits |
| [observer](../observer/tests) | File reads, startup and ordered events, with 30 integration scenarios plus internal checks |

The observer suites cover [history](../observer/tests/history.rs) (4),
[startup](../observer/tests/startup.rs) (5),
[single readings](../observer/tests/observation.rs) (7),
[ordered events](../observer/tests/live.rs) (6) and
[saved profiles](../observer/tests/profiles.rs) (8). To focus on a suite
during development, select its manifest and test target explicitly.

```sh
cargo test --locked --manifest-path observer/Cargo.toml --test profiles
```

These checks exercise the supplied events and files. They cannot verify
what a running audio server emits or what a desktop session restores.

## Verify a commit

Use Bash, Git, tar and diff to compare the public inventory with a clean
export. Run the checks inside the export so untracked files and local
build artifacts cannot supply missing inputs.

```bash
set -euo pipefail
out=$(mktemp -d)
mkdir "$out/src"
git archive HEAD | tar -x -C "$out/src"
git ls-tree -r --name-only HEAD | LC_ALL=C sort > "$out/tracked"
cd "$out/src"
tools/check list > "$out/inputs"
diff -u "$out/tracked" "$out/inputs"
tools/check all
```

Report failures and missing prerequisites separately from passing checks.
A focused test run covers only the selected suite.
