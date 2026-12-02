# Split the `sims-vm` interpreter tests `portrait`, `push` and `neighbors` into topic submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/tests/interpreter/{portrait, push, neighbors}.rs`
  and the new `portrait/`, `push/` and `neighbors/` directories beside them,
  plus one test filter in `docs/repository-workflow.md`. Nothing in
  `crates/sims-vm/src/` or `crates/sims-vm/tests/integration/` changed.

This change only moves tests. No test logic, assertion, fixture or
expectation changed. The test binary is still `interpreter`. Each moved test
gains one path segment, its topic module: `portrait::bmp_2002::…` instead of
`portrait::…`.

## Context

After the first interpreter split
([20261202-modularize-sims-vm-interpreter-tests](20261202-modularize-sims-vm-interpreter-tests.md)),
three files in the `interpreter` binary were still over 2,000 lines:

| File | Lines on `main` | Tests |
| --- | --- | --- |
| `portrait.rs` | 2,460 | 38 |
| `push.rs` | 2,347 | 50 |
| `neighbors.rs` | 2,141 | 56 |

Each mixed shared fixtures with several unrelated primitives' tests.

## Decision

Each file is now a slim root plus topic submodules in a directory of the same
name. Each root keeps its module docs, its imports, the fixtures most modules
share, the `mod` lines and the imports of helpers that one module defines and
another uses. No test stays in a root.

Every submodule starts with `use super::*;`. The tests and helpers moved
unchanged. Within each module they keep their relative order on `main`, so a
module that takes several runs of the original file holds them in file order.

### `portrait` (122-line root)

The root keeps `DIALOG`, `inform`, `rest`, `as_with_no_portrait`,
`inform_from`, `inform_hearing` and the `pub(crate)` `indoors_and_out`, which
`ui_effect::puts_and_faults` calls as `crate::portrait::indoors_and_out`.

| Module | Lines | Tests | Topic |
| --- | --- | --- | --- |
| `builds` | 384 | 7 | building the person a portrait shows and removing it; the builds the port refuses |
| `view_centre` | 441 | 7 | the view centre search and its callbacks, room marks and indicators, a failed build, the bounds-checked, unrotated pick |
| `dialog_text` | 646 | 9 | the text helpers, names, the neighbor token, the token passes, the loader's string order |
| `local_tokens` | 309 | 5 | the local, me, object and neighbor-local tokens |
| `bmp_2002` | 590 | 10 | clean and dirty builds with BMP 2002, the no-tile fallback, the temporary person's reset, a removal that faults on every tile |

`view_centre` also takes
`a_portrait_view_centre_pick_is_bounds_checked_and_unrotated`, which sat just
before the BMP 2002 run on `main`.

### `push` (126-line root)

The root keeps `TABLE`, `ACTION`, `entry`, `lot`, `push`, `queued`,
`menu_lot`, and the `pub(crate)` `with_test`, `action_string` and
`named_menu_lot`, which `dialog_tokens.rs` imports from `crate::push`.

| Module | Lines | Tests | Topic |
| --- | --- | --- | --- |
| `queue` | 327 | 12 | queuing an interaction: priority, icon, the front of the queue, a full queue, the player's orders |
| `idle_for_input` | 409 | 8 | Idle For Input starting the player's order, the check tree's temps and refusals, a queued join's check |
| `menus` | 347 | 11 | the pie menu's entries, picked actions, a pet's menu, the objects on the tile |
| `joining` | 541 | 6 | offering to join and picking the offer, each listed action rereading whether I am a visitor, a visitor's hotel key token |
| `entry_strings` | 303 | 4 | the entries a check tree names and the tokens in their strings |
| `at_once` | 327 | 9 | actions that run at once, and the trees that name nothing |

Several modules take tests from more than one run of the original file:

- `queue` takes two runs, split by the test moved to `at_once` and by the
  `queued` helper the root keeps;
- `idle_for_input` takes `idle_for_input_checks_a_queued_join_with_its_arguments`
  from among the run-at-once tests;
- `menus` takes the tile listing (`tile_lot` through
  `each_listing_on_the_tile_checks_again_for_a_pet`);
- `joining` takes `the_menu_clears_flag_0x80_and_skips_an_action_without_a_caller`,
  which highlights and picks a join offer, and the hotel key test
  `a_visitor_on_category_4_or_7_checks_the_hotel_key_inventory_token`;
- `at_once` takes `an_entry_pushed_by_another_object_runs_at_once_on_the_person`
  from among the queue tests, since it checks that the entry runs at once and
  the queue stays empty.

### `neighbors` (91-line root)

The root keeps `BUDGET`, `record`, `sim_runs`, `family`, `member` and the
`neighbors` fixture. `family` and `member` sat between the first tests on
`main`, and `neighbors` before the relationship tests.

| Module | Lines | Tests | Topic |
| --- | --- | --- | --- |
| `records` | 499 | 12 | scope 32's person data, scope 24's neighbor fields, Relationship between records |
| `inventory` | 450 | 10 | Manage Inventory |
| `idle_distance_direction` | 305 | 10 | Idle For Input, Get Distance To, Get Direction To |
| `tokens` | 338 | 12 | generic calls 21, 19 and 3 |
| `families` | 486 | 12 | generic calls 6, 4, 32 and 33: leaving and joining families, restoring and placing the active family's missing members |

`families` takes two runs: generic calls 6, 4 and 32 (`leave_family` through
`generic_call_32_skips_present_members_and_rejects_global_9_zero`), and the
end of the file from
`generic_call_32_creates_restores_and_places_missing_family_member`.

### Visibility and paths

A helper that one module defines and another uses became `pub(super)`, and
the root brings it in with a plain `use`. That gives it the reach it had as a
private item of the old file. There are 10:

- `portrait`: `person_data`, `text_dialog`, `name`, `name_widget`,
  `set_message`, `LAMP_NAMES` and `WIDGET_NAMES`;
- `push`: `temp_writing_check`;
- `neighbors`: `ANNE` and `token`.

No item became `pub` or `pub(crate)`, and every `pub(crate)` helper stays in
its root, so `crate::portrait::indoors_and_out` and
`crate::push::{action_string, named_menu_lot, with_test}` resolve as before.

`docs/repository-workflow.md` filtered the Manage Inventory tests as
`neighbors::manage_inventory`. It now names
`neighbors::inventory::manage_inventory`, which matches the same 10 tests.
Decision records are left as written. The one that cites a moved test,
[20261201-live-mode-pie-autonomy-queue-parity](20261201-live-mode-pie-autonomy-queue-parity.md),
names `push::a_picked_action_without_a_target_is_not_queued`. That test is
now `push::menus::a_picked_action_without_a_target_is_not_queued`.

## Verification

- **Verbatim.** Every test, helper, constant and doc comment of the three
  originals reappears in the new files: 66, 81 and 90 chunks, none missing.
  The comparison ignores whitespace and the `pub(super) ` prefixes. Every
  non-blank original line reappears unchanged except one: rustfmt wrapped the
  raised `text_dialog` signature and added a trailing comma. The only new text
  is the module headers, `use super::*;`, the `mod` lines, the root `use`
  lines and the 10 raises. The roots' module docs are byte-identical. The
  `#[test]` counts are unchanged: 38, 50 and 56.
- **Gates.** `cargo fmt --all -- --check` and
  `cargo clippy --release --workspace --all-targets -- -D warnings` pass.
  The repository check (`scripts/check_repository.py --history HEAD`)
  reports 0 violations. `cargo test --release -p sims-vm --test interpreter`
  and `cargo test --release -p sims-vm` were each run without the private
  install and captures and again with them. On the base commit `a8f727ae8`
  and on this change, `interpreter` gives 1,103 passed, 0 failed and
  0 ignored, and the whole crate 1,612 passed, 0 failed and 6 ignored, in all
  four runs. Every other binary has the same test-name and status multiset.
  In `interpreter`, the multiset is the same once the topic segment is dropped
  from the 144 moved tests' names. After rebasing onto `24619168a`, which
  renames tests only in the `integration` binary, the same gates pass with the
  same totals. No files are left in `$TMPDIR`.

## Review

There were two read-only review rounds with a second model (GPT-6.2 Sol,
high), and neither found a P0 or P1.

- Round 1 raised two P2s, both applied. The Manage Inventory filter in
  `docs/repository-workflow.md` would have matched no test. Two `push` tests
  belonged in other topics: the pushed-entry test now sits in `at_once`, and
  the flag 0x80 test in `joining`. Its two P3s, the `text_dialog` trailing
  comma and three module headers, are also fixed.
- Round 2 raised two P3s. The `queue` runs are now listed above. The
  historical ADR's test path is noted above instead of edited.

No residuals remain.

## Reopen if

A topic module needs to grow past about 1,000 lines.
