# Split `sims-antics`' verifier, live checker and whole-file checker into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/verify.rs`, `crates/sims-antics/src/verify/live.rs` and `crates/sims-antics/src/verify/iff.rs`;
  - their new modules in `verify/`, `verify/tests/`, `verify/live/` and `verify/iff/`.

This change only moves code. None of these changed:

- the static safety prover and the lock and cancel-safety proof;
- the lockstep and live equivalence checks;
- the whole-file `.iff` checks;
- any error or counterexample message;
- any test assertion.

The existing `verify/{domains,rename,replay,text}.rs`, `crates/sims-antics/src/v2/` and `crates/sims-antics/tests/` are untouched.

## Context

These were the three largest files under `crates/sims-antics/src/verify*`:

| File | Lines | Code | Tests |
| --- | --- | --- | --- |
| `verify.rs` | 7,768 | 5,927 | 1,841 (10 tests) |
| `verify/live.rs` | 5,109 | 5,109 | none |
| `verify/iff.rs` | 2,922 | 2,922 | none |

Each file mixed several separate jobs: the prover's parts, the checker's parts and their tests.

## Decision

Each file is now a root plus one module per job. Each root keeps:

- its module doc, byte for byte;
- its imports;
- the `mod` declarations and the re-exports;
- the types that several modules share.

A shared type stays in the root when other modules read its private fields or call its private methods. A child module can see its parent's private items, so those fields and methods needed no raise. The tables give each file's size after `cargo fmt`.

### `verify.rs` (7,768 → 571 lines)

The root keeps:

- the public result types, `SafetyCategory` through `EquivResult`;
- the field-shared prover and checker state, with their impls:
  - `ObjectModel`;
  - `LockVal`, `SymWord`, `SymFrame`, `LockState` and `TreeLockOps`;
  - `CanonOperand` and `CanonPred`;
  - `LocalEnv`, `SymInterner`, `ProductState` and `LockstepTrace`.

| Module | Lines | Holds |
| --- | --- | --- |
| `safety` | 439 | the object, pack and file safety entry points, resource links, call operands and frame limits |
| `node_consts` | 368 | reachable nodes, known primitives and scopes, and the constant sets that parameters and nodes may hold |
| `static_check` | 830 | `verify_bhav_static` (one 826-line function) |
| `lock_state` | 161 | lock keys, guard mutexes, named-tree lookups, mutated parameters |
| `lock_ops` | 437 | a tree's lock operations and the per-object lock check |
| `lock_proof` | 913 | `prove_interaction_lock_safety` (one 865-line function) and the expression evaluators |
| `primitives` | 204 | `is_always_true_instruction`, attribute counts, the primitives the lock prover treats as trapping |
| `canon` | 472 | canonical events and operands, compare canonicalization, operand pads |
| `equiv` | 173 | canonical assignments, silent steps, `check_bhav_equivalent*` |
| `lockstep` | 717 | `lockstep_traced` (one 665-line function) and inline call arguments |
| `frames` | 384 | each primitive's frame reads and writes |
| `combined` | 351 | `BHAV` extraction, call contexts, `check_bhav_equivalent_combined` |

The tests moved from `mod tests { … }` into `tests.rs` (9 lines) plus four topic files under `verify/tests/`:

| Topic | Lines | Tests |
| --- | --- | --- |
| `equivalence` | 235 | the two equivalence tests and the early-cancel lock leak |
| `rounds` | 404 | the round 1 and round 2 soundness regressions |
| `wave1` | 681 | the wave 1 round 1 and round 2 regressions |
| `wave2` | 508 | the wave 2 primitive models and its round 1 and round 2 regressions |

The three `// Part …` banners now head `safety`, `lock_state` and `primitives`. Part 1's banner used to sit above `ObjectModel`; it now sits above `verify_object_safety`, because `ObjectModel` stays in the root.

### `verify/live.rs` (5,109 → 618 lines)

The root keeps:

- `GUARANTEED_ATTRIBUTES` and the private constants `NEGATIVE_SQRT`, `INVALID_NODE`, `LAST_NODE`, `TEMP_COUNT` and `MAX_REPLAYS`. `BY_VALUE` moves to `interner`, and `MAX_PRODUCT_STATES` and `WIDEN_AFTER` move to `bisim`;
- the `pub(super)` items that `verify` and `verify::iff` reach: `MY_DATA_WORDS`, `MY_DATA_LOCKOUT`, `frame_dims` and `primitive_frame_writes`;
- the field-shared types `Outside`, `LiveEvent`, `Interner`, `Range`, `Outputs`, `FaultPoint`, `PathSummary`, `PathState`, `Explorer` and `ConflictIndex`. Their impls stay with them, except `Explorer`'s, which move to the modules below.

`LiveContext` and `LiveOptions` move to `context`, and the root re-exports them. All their fields were already `pub`.

| Module | Lines | Holds |
| --- | --- | --- |
| `context` | 279 | `LiveContext`, `LiveOptions`, `overwrites_last_result_first` |
| `values` | 339 | symbolic values, cells and keys, scratch effects, parameters written first, temp reads |
| `interner` | 116 | event kinds, frame values, prefix nodes |
| `conditions` | 139 | path-condition atoms, deciding conditions, feasibility |
| `paths` | 58 | exits, locations and steps |
| `explore` | 310 | `Explorer::new` to `step`: starting, walking and summarizing paths |
| `state` | 433 | `Explorer::locate` to `branch`: tracked reads and writes, havoc, guards, branches |
| `expressions` | 264 | `Explorer::expression` (opcode 2) |
| `behavioral` | 339 | safe tracked destinations and reads, and the behavioral random, distance and relationship models |
| `primitives` | 405 | `Explorer::primitive`, event operands, `mk_op` |
| `bisim` | 428 | cut-point bisimulation |
| `check` | 515 | `check_bhav_live_equivalent`, the as-written check, path comparison, witnesses |
| `routes` | 249 | route slots, decisive differences, `can_differ` |
| `difference` | 479 | the first difference: last results, stores, events |
| `describe` | 250 | node, condition and path descriptions, trace steps |

The 1,653-line `impl<'a> Explorer<'a>` (old line 1434) is cut into five `impl<'a> Explorer<'a> {` blocks, at `locate`, `expression`, `safe_tracked_dst` and `primitive`. The first three cuts follow the impl's own `// ----` section banners (Operands, Expression, Primitives and subroutine calls), and each banner moved with its section. The cut at `primitive` has no banner; it only splits the last section, which was over 600 lines.

### `verify/iff.rs` (2,922 → 284 lines)

The root keeps the public options and report types, `runs_from_own_file` and `not_run_from_file`.

| Module | Lines | Holds |
| --- | --- | --- |
| `check` | 531 | `check_iff_equivalent` and `domain_calls` |
| `library` | 262 | runnable nodes, inline call words, `par_map`, the library temp-effect and private-caller audits |
| `temp_effects` | 504 | definite locals, operands that cannot fault, callee temp effects, main callback trees |
| `live_out` | 523 | `compute_live_out_temps` |
| `callees` | 442 | dead arguments, last-result overwriters, `tree_reach`, `check_tree_with_callees` |
| `arity_tables` | 126 | arities and argless trees of a file or a library |
| `structure` | 306 | the single-file and structure preconditions, the chunk map, `compare_bhav` |

Every module is under 1,000 lines. The two over 800 lines, `static_check` and `lock_proof`, each hold one function of over 800 lines.

### Visibility and paths

- Every `pub` and `pub(crate)` item of the three files keeps its visibility. An item that moved to a module is re-exported from its root, and one that stayed in its root, such as `SafetyCategory` or `IffEquivOptions`, is still declared there. So every `crate::verify::…`, `crate::verify::live::…`, `crate::verify::iff::…` and `sims_antics::…` path is unchanged. The sets of `pub` and `pub(crate)` names in the three roots and `lib.rs` are identical before and after: 59, 9, 23 and 85.
- A private item that another module of the same file needs became `pub(super)`. Its reach is the old module, which is what the private item reached before. There are 98 item raises: 35 in `verify/`, 40 in `verify/live/` and 23 in `verify/iff/`.
- There are 29 method raises, all in `verify/live/`:
  - 27 `Explorer` methods: 26 called across the impl cuts, and `loop_heads`, which was already in its own impl (now in `bisim`) and is called from `check`;
  - `LiveOptions::observes_residue`;
  - `SymKey::is_leaf`.
- No struct field was raised. `verify/` and `verify/iff/` raised no methods.
- The four existing `pub(super)` items of `live.rs` stay in its root, so their reach is unchanged.
- `live/check.rs` names `super::rename::candidates`, `super::context_mismatch` and `super::domains::entry_regions`. `iff/callees.rs` and `iff/structure.rs` name `super::live::frame_dims`. Those code lines stay byte for byte. Each root imports the names, so `super::` reaches the same items: `use super::{context_mismatch, domains, rename};` in `live.rs` and `use super::live;` in `iff.rs`.

### Tests

The 10 `verify.rs` unit tests keep their names and bodies, and each gained a topic segment, for example `verify::tests::wave2::sol_wave2_r1_soundness_regressions`. No other test path changed.

## How it was checked

- **Token audit.** Each original file and its new files were lexed (raw strings, block comments and chars included) and cut into items and impl members. Then the item multisets were compared, ignoring only whitespace, `pub(super)` and trailing commas. Every string literal matches byte for byte: 432, 145 and 138. The only differences:
  - the new module docs, `mod` declarations, imports and re-exports, the `impl … {` / `}` lines at the cuts, and the two commented imports above;
  - Part 1's banner, which moved from `ObjectModel` to `verify_object_safety`;
  - one closure in `sol_wave2_r1_soundness_regressions`, `.filter(|v| { … })`. At the test's shallower indent rustfmt rewrites it as `.filter(|v| …)`: the same expression without the block braces. `cargo fmt --check` requires that form.
- **Line audit.** Every non-blank original line appears again (trimmed, `pub(super)` ignored), apart from rustfmt reflows:
  - 9 signatures that grew past the width with `pub(super)`;
  - 16 `compile_object_from_sources(…)` calls in the dedented tests that fit on fewer lines: 13 join the call and `.unwrap()` on one line, and 3 join the call's arguments and keep `.unwrap()` on the next;
  - the closure above.
- **Docs.** `cargo doc --release -p sims-antics --no-deps` gives the same warnings before and after, with and without `--document-private-items`: 12 and 13 warnings, with the same messages.
- **Release gate.** The gate ran on `main` (`1d5eb142a`) and on this branch, release builds only:
  - `cargo fmt --all -- --check`: clean;
  - `cargo check --release -p sims-antics --no-default-features`: clean;
  - `cargo test --release -p sims-antics --no-default-features --lib`: 181 passed;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: clean;
  - `cargo test --release -p sims-antics`: 1,844 passed, 0 failed, 0 ignored, on both `main` and the branch (229 + 7 + 1,608 + 0 doctests). The (name, result) multisets match once the 10 moved tests drop their topic segment. Neither run left anything in `$TMPDIR`.

  The `open-pack/` gates all pass:
  - `build`: 65 of 65 files SHA-256-identical to the v41 reference pack;
  - `check`, `fmt --check` and `verify`, with 28 lock invariants proven and 0 violations;
  - `lint --deny-warnings`: 0;
  - `lint --fix --dry-run`: 0 files;
  - `test`: 156 of 156.

  `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** Two read-only review rounds by GPT-6.2 Sol (high).
  - Round 1 found no P0–P2 issues. It flagged a P0 only because `origin/main` moved during the review; this branch is rebased on the new `main`. Its two P3 notes, on the ADR's line counts and on the `loop_heads` raise, are fixed.
  - Round 2 found no P0–P2 issues. Its four P3 notes, on the ADR's root inventory, the banner cuts, the re-export wording and the reflow count, are fixed.
  - After the gate, only this ADR's wording changed.

## What would reopen it

Nothing, unless a module grows past about 1,000 lines. Then split it the same way.
