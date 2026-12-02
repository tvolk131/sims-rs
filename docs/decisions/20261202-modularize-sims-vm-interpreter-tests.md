# Split the `sims-vm` interpreter tests `ui_effect`, `tick` and `animate` into topic submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** three files in `crates/sims-vm/tests/interpreter/`, and the new `ui_effect/`, `tick/` and `animate/` directories beside them:
  - `ui_effect.rs`;
  - `tick.rs`;
  - `animate.rs`.

This change only moves tests. No test logic, assertion, fixture or expectation changed, and nothing in `crates/sims-vm/src/` changed. The test binary is still `interpreter`.

## Context

The three largest files in the `interpreter` test binary held 15,942 lines:

| File | Lines on `main` | Tests |
| --- | --- | --- |
| `ui_effect.rs` | 8,338 | 32 |
| `tick.rs` | 4,305 | 74 |
| `animate.rs` | 3,299 | 76 |

Unrelated parity work kept touching the same files.

## Decision

Each file is now a slim root plus topic submodules in a directory of the same name. Each root keeps:

- its module docs and imports;
- the fixtures most modules share;
- the `mod` lines and re-exports.

Every submodule starts with `use super::*;`. The tests and helpers moved byte for byte. Within each module they keep their order on `main`, except the four topic moves listed under `animate`: those tests sit at the end of their new module, so in `tick::play_mode` the reselection test now comes before the daily rollover test.

### `ui_effect` (58-line root: `UI_EFFECT`, `run_ui_effect`)

| Module | Lines | Tests | Topic |
| --- | --- | --- | --- |
| `portraits` | 537 | 4 | mode 0's fallthrough, `BMP_` 2002 caching, off-lot renders, the shared writeback |
| `modes` | 391 | 5 | mode 1's variable scopes and people, mode 2, the guards on modes 0 to 2 |
| `new_character` | 924 | 1 | Make New Character's wardrobe and head binding |
| `dialogs` | 484 | 3 | dialog reloads, live appearance and skeleton load order |
| `person_data` | 516 | 1 | person data invalidation, catalog dialogs, indexed suits |
| `rounds_16_17` | 969 | 2 | rounds 16 and 17 |
| `round_18` | 534 | 1 | round 18 |
| `round_19` | 687 | 1 | round 19 |
| `rounds_20_21` | 979 | 2 | rounds 20 and 21 |
| `rounds_22_23` | 800 | 2 | rounds 22 and 23 |
| `rounds_24_26` | 516 | 3 | rounds 24 to 26 |
| `rounds_27_29` | 726 | 3 | rounds 27 to 29 |
| `puts_and_faults` | 280 | 4 | portrait puts, the travel splash dismissal, kept runs' names, tile faults |

`new_character`'s single test is 919 lines long. The round tests are 72 to 683 lines each, so they are grouped by round number.

### `tick` (95-line root)

The root keeps `dialog`, `tuning`, `lot`, `update`, `answers` and `asking`. Other test files call `tuning` as `crate::tick::tuning`.

| Module | Lines | Tests | Topic |
| --- | --- | --- | --- |
| `dialogs` | 300 | 9 | the Dialog primitive |
| `clock` | 463 | 13 | the scheduler's pass, the clock, the day turn |
| `passes` | 375 | 15 | threads, lockouts, queued removals, the registry, a person's tick |
| `play_mode` | 518 | 11 | play mode's error recovery, daily rollover and reselection faults, the scheduler cursor, sound events |
| `special_dialogs` | 847 | 8 | special dialogs and panels |
| `forced_removal` | 799 | 8 | play mode's forced removals |
| `non_modal` | 311 | 6 | non-modal and presented dialogs, orphaned dialogs |
| `removal_repairs` | 640 | 4 | removal scrubbing and repairs |

### `animate` (137-line root)

The root keeps:

- `CLIP`, `SKILL`, `HUNDRED` and `TICKS`;
- `animate`, `sim_animates`, `turn` and `unsupported`;
- `playing_an_event`, which `animator_tick` and `take_off` share. It was in the take-off run on `main` and now sits at the end of the root.

| Module | Lines | Tests | Topic |
| --- | --- | --- | --- |
| `animate_and_look` | 766 | 22 | Animate Sim's clips, events and slots; Look Towards |
| `animator_tick` | 728 | 15 | the animator tick, the carry layer, the skin, accessories |
| `routes` | 681 | 15 | following a route, runs, turning, where a route ends |
| `draws_and_postures` | 301 | 7 | drawing the animator, posture base clips |
| `take_off` | 373 | 15 | a person taking itself off the lot |
| `fallbacks` | 345 | 2 | person-only opcodes on other objects, missing clips |

`routes` and `take_off` each also take one later run from the end of the original file:

- `routes` takes the route-end tests (`facing_along` through `a_route_ending_where_the_person_does_not_fit_…`);
- `take_off` takes `the_removal_after_taking_itself_off_refreshes_the_animator_again`.

Four tests moved to the module of their topic rather than staying with their neighbours on `main`:

- `play_mode_reselection_fault_reconciles_global_3_with_selected_sim` and `play_mode_survives_daily_rollover_faults_while_strict_mode_fails` went to `tick::play_mode`;
- `a_person_queued_for_removal_after_a_partial_pass_fails_loudly` went to `tick::passes`;
- `the_skins_update_notes_the_bones_its_layers_move` went to `animate::animator_tick`.

### Visibility and paths

Six helpers used by more than one module are `pub(super)`, and the root imports them with plain `use`:

- `tick`'s `play_update` and `update_with_panels`;
- `animate`'s `sim_definition`, `layer`, `flat_lot` and `name_standing_clip`.

`clip_sounds.rs` and `walk_states.rs` import `animate`'s `pub(crate)` helpers. Those helpers moved into `animator_tick` and `routes`, and `animate.rs` re-exports them with `pub(crate) use`. Every `crate::animate::X` and `crate::tick::tuning` path is unchanged:

- `standing`, `tick`, `track` and `tuning`;
- `facing_along`, `name_clip` and `routed`.

## How it was checked

- **Byte check.** No original line is lost or changed: every non-blank line of the three originals reappears unchanged. The comparison removes only the `pub(super) ` prefixes. The added lines are all module headers, `mod` lines, `use super::*;`, imports and re-exports. rustfmt reflowed nothing.
- **Token check.** Every original range was found again. Each root's lines that were not moved match `main` once the inserted declarations are taken out, except `playing_an_event`, which was appended to the `animate` root.
- **Paths.** The `pub` and `pub(crate)` names at the three roots and at `main.rs` are the same before and after.
- **Tests.** The release test list for `sims-vm` has 1,618 entries on both sides. Exactly 182 paths changed, all in the `interpreter` binary: 32 in `ui_effect`, 74 in `tick` and 76 in `animate`. Each changed path maps back to its original once its one added segment is dropped (for example `ui_effect::modes::<name>`).
- **Release gate, on `main` and on this branch:**
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - `cargo test --release -p sims-vm --test interpreter` and `cargo test --release -p sims-vm`, with the private captures unset and set. The `interpreter` binary gives 1,103 passed, 0 failed, 0 ignored, and the whole crate gives 1,612 passed, 0 failed, 6 ignored, the same as `main` in all four runs. The test-name and status multisets match `main` once the added segment is dropped;
  - no files left in `$TMPDIR`;
  - `scripts/check_repository.py --history HEAD`: 0 violations.

## Review

There were two read-only review rounds with a second model, and neither found a P0 or P1.

- Round 1 raised four P2 placement findings, all applied: the moves of the reselection, daily rollover, partial-pass and bone tests, and `playing_an_event` in the `animate` root.
- Round 2 raised two P2 inaccuracies in this ADR and one P3, all fixed.

No residuals remain.

## What would reopen it

Nothing, unless a module grows past about 1,000 lines. New `ui_effect` rounds should go in a new `rounds_*` module.
