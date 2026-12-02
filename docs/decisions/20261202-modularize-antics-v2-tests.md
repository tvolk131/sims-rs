# Split `sims-antics`' three largest v2 integration test files into topic modules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/tests/integration/v2_compiler.rs`, `v2_lint.rs` and `v2_15_zero_temp_phase2.rs`;
  - their new modules in `v2_compiler/`, `v2_lint/` and `v2_15_zero_temp_phase2/`.

This change only moves code. No test, assertion, fixture, helper body or string changed. `tests/integration/main.rs`, `tests/integration/common.rs`, the other `v2_*.rs` files, `crates/sims-antics/src/` and every other crate are untouched.

## Context

These were the three largest files in the `integration` test binary:

| File | Lines | Tests |
| --- | --- | --- |
| `v2_compiler.rs` | 9,928 | 52 |
| `v2_lint.rs` | 2,607 | 111 |
| `v2_15_zero_temp_phase2.rs` | 2,411 | 17 |

Each was a run of shared helpers followed by tests that were added in batches (tiers, review rounds, PRs), one topic after another.

## Decision

Each file is now a root plus one module per topic. `main.rs` already declares `mod v2_compiler;` and the others, so `mod x;` in a root resolves to `tests/integration/<root>/x.rs` and `main.rs` needs no change.

Each root keeps, byte for byte:

- its module doc and imports;
- the shared helpers and constants that come before the first test.

It gains the `mod` declarations and, for the raised items, one `use` per defining module: 3 declarations covering 7 items (see below). Each module starts with a one-line `//!` doc and `use super::*;`, then its items in their original order. Every item moved as one piece; no item was cut. The tables give each file's size after `cargo fmt`, and every new file is under 800 lines.

### `v2_compiler.rs` (9,928 → 769 lines)

The root keeps `DIALOG_DONE`, `SIM_GUID`, the `MOTIVE_*` and `SKILL_COOKING` constants, `TMP_SEQ`, `CleanupDir`, `cli_bin`, `list_dir`, `load_iff_into_vm`, `make_lot_array`, `make_sim_object` and `V2VmFixture` with its impl.

| Module | Lines | Tests | Holds |
| --- | --- | --- | --- |
| `spans_and_semantics` | 421 | 2 | span error diagnostics, LIFO `defer`, short-circuit operators, `mut` reference helpers |
| `prototypes` | 777 | 2 | the end-to-end prototype sources and multi-tile objects |
| `cli_pack` | 176 | 1 | the on-disk v2 pack through the CLI |
| `sol_r1` | 671 | 2 | review round 1 regressions |
| `sol_r2` | 371 | 2 | review round 2 regressions and symlinked paths |
| `open_pack` | 666 | 2 | the on-disk `open-pack/` as pure v2, const-argument helper inlining |
| `tiers_1_2` | 781 | 6 | compact slots, lock clauses, templates, value returns, skills |
| `tiers_1_2_review` | 547 | 1 | tiers 1 and 2 review regressions |
| `tier3` | 732 | 7 | `match`, enums and bitflags, placement, guards, lifecycle hooks |
| `tier3_review` | 482 | 4 | tier 3 review round 1 |
| `tier3_review_diagnostics` | 479 | 2 | tier 3 review diagnostics and round 2 |
| `interop` | 672 | 4 | `extern mod`, `extern bcon`, sparse states, standalone trees |
| `readability` | 687 | 3 | loops, ranges, consts, fields, zero-`raw` builtins |
| `range_edges` | 334 | 3 | range edges, folded loops, stack-object saves, shadowed builtins |
| `pr_e` | 552 | 5 | expression `match`, coalescing, zero-`raw` gaps, multi-variant IFFs |
| `pr_e_review` | 241 | 2 | review fixes for the above |
| `pr_f` | 642 | 4 | `if` expressions, or-patterns, decompiler gaps |

### `v2_lint.rs` (2,607 → 83 lines)

The root keeps the source builders and lint helpers: `obj`, `tree`, `sim_tree`, `lint`, `of`, `one`, `none` and `line_of`.

| Module | Lines | Tests | Holds |
| --- | --- | --- | --- |
| `rules` | 436 | 18 | the rule table, enum wildcards, dropped results, loops that never yield, `self` |
| `locals` | 370 | 12 | unused and uninitialized locals, BCON entries, string tokens that read locals |
| `raw` | 385 | 15 | `raw` blocks: bare calls, directives, parameters, consts |
| `style` | 398 | 21 | tree size, bool-returning `if`s, equality chains, native primitives, negations |
| `directives_cli` | 313 | 9 | allow directives, diagnostics output, the open pack, the `lint` CLI |
| `consts` | 284 | 11 | shadowed and unused consts, externs, indexed cells, suggested names |
| `syntax` | 369 | 25 | `raw` syntax, `me` fields and bindings, errors `check` must reject |

Each single-line `// --- <rule> ----` section comment moved with the test it heads, so every module after `rules` starts at its section comment.

### `v2_15_zero_temp_phase2.rs` (2,411 → 341 lines)

The root keeps its module doc, the operand and opcode constants, and the instruction, chunk, option and assertion builders (`expr` through `check_fmt_and_lint`).

| Module | Lines | Tests | Holds |
| --- | --- | --- | --- |
| `masking` | 512 | 5 | dead live-out temp masking, fault exits, whole-file liveness and entry points |
| `events` | 394 | 2 | `allow_locals_from_zero` and per-event temp observation |
| `symbolic` | 406 | 3 | symbolic `RandomNumber`, `GetDistanceTo` and `Relationship` |
| `lifter` | 223 | 2 | the Phase 2 lifter end to end |
| `review` | 556 | 5 | deleted chunks, caller faults, lockout data, review regressions |

### Visibility

A private item that a module defines and another module of the same file uses became `pub(super)`, and the root imports it with `use <module>::<item>;` (or `use <module>::{…};`) so the other modules reach it through `use super::*;`. Its reach is the old file's module, as before. There are 7 raises, all used across modules:

- `v2_compiler/prototypes.rs`: the constants `COMMON_HELPERS_V2`, `REST_TEMPLATE_V2`, `CAMP_COT_V2`, `RETRO_TV_V2` and `FLOOR_LAMP_V2`, which `cli_pack` reuses;
- `v2_compiler/pr_e.rs`: `fn bhav_locals`, used by `pr_f`;
- `v2_lint/directives_cli.rs`: `fn scratch`, used by `rules`.

No helper left in a root needed a raise: a child module sees its parent's private items.

### Tests

Every test keeps its name and body and gains its topic segment, for example `v2_lint::rules::<name>` instead of `v2_lint::<name>`. No other test path changed.

## How it was checked

- **Token audit.** Each original file and its new files were lexed (raw strings, including multi-line `r#"…"#` sources, block comments and chars included) and cut into top-level items. The item multisets match, ignoring only whitespace and `pub(super)`: 113, 128 and 69 items. Every string literal matches byte for byte: 2,277, 974 and 139. The `#[test]` counts match: 52, 111 and 17.
- **Line audit.** Every non-blank original line appears again unchanged once `pub(super) ` is dropped, and the only new lines are the module docs, `use super::*;`, the `mod` declarations and the 3 root `use` declarations for the 7 raises. `rustfmt` forced no reflow: the raised constants and functions still fit their lines, and the root `use` lines are new.
- **Docs.** `cargo doc --release -p sims-antics --no-deps --document-private-items` gives the same 14 warnings before and after, with the same messages.
- **Release gate.** The gate ran on `main` (`2821e3371`) and on this branch, release builds only:
  - `cargo fmt --all -- --check`: clean;
  - `cargo check --release -p sims-antics --no-default-features`: clean;
  - `cargo test --release -p sims-antics --no-default-features --lib`: 181 passed;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: clean;
  - `cargo test --release -p sims-antics`: 1,904 passed, 0 failed, 0 ignored, on both `main` and the branch (229 + 7 + 1,668 + 0 doctests). The (name, result) multisets match once the 180 moved tests drop their topic segment. Neither run left anything in `$TMPDIR`.

  The `open-pack/` gates all pass:
  - `build`: 65 of 65 files SHA-256-identical to `main`'s build;
  - `check`, `fmt --check` and `verify`, with 0 violations;
  - `lint --deny-warnings`: 0;
  - `lint --fix --dry-run`: 0 files;
  - `test`: 156 of 156.

  `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** One read-only review round by GPT-6.2 Sol (high). It found no P0–P2 issues and independently confirmed the byte-level preservation, the 180 moved test names, the raises and the gate results. Its one P3, this ADR's count of the root `use` declarations, is fixed. A second round was not needed.

## What would reopen it

Nothing, unless a module grows past about 800 lines. Then split it the same way.
