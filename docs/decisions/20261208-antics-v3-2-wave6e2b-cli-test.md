# `sims-antics`: `.antics` v3.2 Wave 6E-2B: `sims-antics test` and `check --tests`

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `sims-antics` CLI only (`crates/sims-antics-lift/src/bin/sims-antics/`: the
  new `test_command.rs`, `check`'s `--tests` flag, usage text, CLI tests).
- **Builds on:** [Wave 6E-1](20261208-antics-v3-2-wave6e1-inline-tests.md) (the syntax and the
  test build) and [Wave 6E-2A](20261208-antics-v3-2-wave6e2a-inline-test-runner.md) (the
  runner, `run_compiled_inline_tests`).
- **Policy:** no compiler, runner or `open-pack/` change. No byte of any build changes.

## 1. Problem

The open-pack objects carry 89 inline `#[test] fn`s, but only Rust integration tests ran them.
`sims-antics test` ran `*.test.toml` files alone, and `sims-antics check` built the production
object, which only parses test bodies, so a broken test body passed `check`.

## 2. Decision

### 2.1 `sims-antics test [--filter <substr>] [--list] [--json] <path...>`

One command runs both kinds of test:

| Path | Runs |
|---|---|
| `x.antics` | the object's `#[test] fn`s; a file that declares no object is an error |
| `x.test.toml` | its cases, as before |
| a directory | both, walked recursively, sorted, symlinks skipped |

In a directory, a `.antics` file that declares no object (a pack's `common/` and
`templates/` modules) is skipped, since its code is tested through the objects that use it.
A module that declares `#[test] fn`s but no object is an error. A `.air` file that shares the
extension is skipped with a note, but only when it builds as `.air`. A file that is neither
(a v2 file cut short, which the v2 heuristic misses) is an error. A directory with neither
kind of file is an error. A file named twice, by any spelling, runs once. A file named on the
command line keeps the explicit-file rules even when a directory also finds it. A relative
input with a symlinked component (`alias/`, `alias/.`, `alias/x.antics`) is refused, as a
symlinked input and a symlinked directory entry are. So
`sims-antics test open-pack` runs every test of the pack (89 inline, 515 `.test.toml` cases
today), and `sims-antics test open-pack/objects` runs the inline ones.

Discovery parses each `.antics` file. It does not compile it, so `--list` is cheap. The run
then builds each file that has a test with its tests (`compile_v2_object_file_with_tests`)
and runs the selected ones (`run_compiled_inline_tests`, default options). A file with tests
is built even when `--filter` selects none of them, as `cargo test` builds the whole crate.
In the same way, a `*.test.toml` file's lot (its subject and fixtures) is built even when the
filter keeps none of its cases. A file with no tests is not built: `check` covers it.

A test's ID is `<file>::<name>`, with the file as given or found. `--filter` keeps the tests
whose ID contains the substring, so a file name selects all of its tests. It matches the raw
ID, which `--json` also reports. Text output escapes control characters in it. A value that
starts with `-` is taken as a forgotten value (`--filter --json` is an error), so a substring
that starts with `-` is written `--filter=<substr>`.

### 2.2 Output and exit codes

The output follows `cargo test`: `running N tests`, one `test <id> ... ok|FAILED` line each,
with `    ASSUME: ...` under a test whose pass rests on an assumption. A failed run then lists
the failed tests twice under `failures:`: first as a `---- <id> ----` block with one indented
line per mismatch (a `.test.toml` case prints each field's expected and actual value on its
own line), then by name. The run ends
with `test result: ok|FAILED. P passed; F failed; K filtered out`, plus
`; E file(s) could not run` when some file could not be read, built or run. Those files are
printed as `error: <file>: <message>`.

| Exit | When |
|---|---|
| 0 | every selected test passed, including when none was selected (a `--filter` that matches nothing also warns on stderr, in every output mode) |
| 1 | a test failed, or a file could not be read, parsed, built or run |
| 1 (with `error:`) | a usage error: an unknown flag, a missing path, a path that is neither kind of file |

Exit 0 on zero selected tests matches `cargo test`. A filter that matches nothing is more
likely a typo than a choice, so stderr says so, but the run does not fail.

`--list` prints `<id>: test` lines and `N tests`, like `cargo test -- --list`, without
building or running anything. A file that does not parse fails it.

`--json` prints one JSON document (schema `version: 1`) and nothing else on stdout, also when
an input cannot be found or read. Such an error has `file` and `kind` `null`. A usage error,
such as an unknown flag, is still printed to stderr alone, as `cargo` prints one.

```json
{"version":1,"mode":"run",
 "tests":[{"file":"…","name":"…","id":"…","kind":"inline"|"toml","should_panic":false,
           "passed":true,"reason":null,"failures":[],"steps":0,"turns":13,"assumptions":[]}],
 "errors":[{"file":"…","kind":"inline"|"toml","message":"…"}],
 "summary":{"total":1,"passed":1,"failed":0,"filtered_out":0,"errors":0,"ok":true}}
```

`steps` and `turns` are `null` for a `.test.toml` case. A case's `reason` joins its mismatch
lines with `; `, and `failures` lists them one per entry (an inline test's single reason, or
`[]` when it passed). With `--list`, `mode` is `"list"`, a test has only `file`, `name`, `id`,
`kind` and `should_panic`, and the summary has `listed`, `filtered_out`, `errors` and `ok`.
Strings escape `"`, `\` and every control character (C0, DEL and C1).

### 2.3 `sims-antics check --tests`

`check --tests <file.antics>` also builds the object with its tests and appends
`; N test(s) built` to the `OK:` line. `check --tests <pack_dir>` does this for every v2
object `pack.toml` lists, after the pack build, and appends
`; N test(s) built in M object(s)`. It picks each object's source as the pack build does: a
legacy `objects/<slug>/object.toml` comes first and has no tests. A test body that does not
build fails the check. Plain `check` is unchanged. `--tests` on a `.air` file is an error.
`--tests` after `--`, or as the value of `--pack`, is a path, not the flag.

## 3. Consequences

- The old `.test.toml`-only output (`PASS file: name` and `N passed, M failed`) is replaced
  by the `cargo test` format above. Nothing in the repository parsed it.
- The `.antics` loader refuses a path with a `..` component, so `test ../open-pack` fails
  for the inline files, as `check ../x.antics` already did.
