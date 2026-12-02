# `sims-antics`: Compile-Time Noun Builders, Unified `&mut` Out-Params, Zero Named Call Arguments, and `std::prelude` Verbs

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - Zero named call arguments (`name: value`) in parser, AST, formatter, and lowering:
    `crates/sims-antics/src/v2/ast.rs`,
    `crates/sims-antics/src/v2/parser.rs`,
    `crates/sims-antics/src/v2/fmt.rs`,
    `crates/sims-antics/src/v2/lower/`
  - 19 compile-time noun builders, unified `&mut` out-parameters, positional simple builtins,
    loop/handler cursor fixpoint soundness, and `std::prelude` convenience verbs:
    `crates/sims-antics/src/v2/lower/builders.rs`,
    `crates/sims-antics/src/v2/lower/builtins.rs`,
    `crates/sims-antics/src/v2/lower/callable.rs`,
    `crates/sims-antics/src/v2/lower/consteval.rs`,
    `crates/sims-antics/src/v2/lower/stmt.rs`,
    `crates/sims-antics/src/v2/lower/scope.rs`,
    `crates/sims-antics/src/v2/lower/tree.rs`,
    `crates/sims-antics/src/v2/lower/mod.rs`
  - Expanded standard library (`11` new `std::engine` enums, `10` new `std::flags` bitflags, and
    auto-imported `std::prelude` convenience verbs `animate`, `route_to`, `snap`):
    `crates/sims-antics/src/v2/std/engine.antics`,
    `crates/sims-antics/src/v2/std/flags.antics`,
    `crates/sims-antics/src/v2/std/prelude.antics`,
    `crates/sims-antics/src/v2/std_lib.rs`
  - Definite-initialization lint (`CondWrite` 3-state lattice, `Event::{Write, GuardWrite,
    MayWrite}`, unassigned `break` tracking, closed enum & full `i16` range exhaustiveness) and
    `3` `SameBytes` `MachineApplicable` `LintFix` rules (`prefer_animate_shorthand`,
    `prefer_route_to_shorthand`, `prefer_snap_shorthand`):
    `crates/sims-antics/src/v2/lint.rs`
  - Decompiler & lifter emission onto noun builders, `&mut` out-params, and `std::prelude`
    shorthands:
    `crates/sims-antics/src/v2/decompile.rs`,
    `crates/sims-antics/src/v2/decompile_zero_temp.rs`
  - Clean migration of `open-pack/` (25 `.antics` files across 20 objects, templates, and libs)
    and full test suite (`52` updated integration modules + dedicated
    `crates/sims-antics/tests/integration/v2_17_builders_and_mut_out_params.rs`)
- **Track:** Track 8 `.antics` v2 language & stdlib ergonomics.
- **Builds on:**
  [`20261130-antics-syntax-mod-bcon-strings-bits.md`](20261130-antics-syntax-mod-bcon-strings-bits.md) (#589),
  [`20261130-antics-syntax-sound-slot-const-for.md`](20261130-antics-syntax-sound-slot-const-for.md) (#593),
  [`20261130-antics-syntax-self-impl-object-state.md`](20261130-antics-syntax-self-impl-object-state.md),
  [`20261201-antics-zero-temp-phase1.md`](20261201-antics-zero-temp-phase1.md) (#602),
  [`20261201-antics-zero-temp-phase2.md`](20261201-antics-zero-temp-phase2.md),
  [`20261201-antics-lifter-speed.md`](20261201-antics-lifter-speed.md) (#620),
  and [`20261201-antics-structured-autofix-and-lint-fix.md`](20261201-antics-structured-autofix-and-lint-fix.md) (#624).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Earlier Track 8 passes brought `.antics` v2 close to idiomatic Rust (`mod`, `use`, `self` / `impl`,
typed engine enums and bitflags, zero-temp lowering, structured `LintFix`), but multi-option VM
primitives still leaned on Python-style named call arguments (`animate_sim(clip: ..., flags: ...,
events: ...)`, `relationship(lhs: ..., rhs: ..., out: ...)`), creating three problems:

1. **Un-Rust-like call syntax:** Named arguments (`name: value`) existed solely for builtin
   primitives, splitting the grammar between positional user functions and keyword-argument
   builtins.
2. **Inconsistent output-parameter spelling:** Some primitives wrote through `out: x`, others
   returned via `temp[0]`, and others mutated a bare identifier without `&mut`, hiding writes from
   readers and weakening definite-initialization and `&self` immutability checks.
3. **Opaque numeric option words:** Flag masks and sub-mode codes on primitives such as animation,
   routing, snapping, dialog, inventory, and relationship operations remained raw integers instead
   of typed enums/bitflags with discoverable builder methods.

This decision removes named call arguments completely from `.antics` v2 and replaces them with
zero-cost compile-time noun builders, unified `&mut` out-parameters, typed `std::engine` /
`std::flags` types, and auto-imported `std::prelude` convenience verbs for the three most common
one-argument actions.

## 2. Architecture

### 2.1 Zero Named Call Arguments

- Call argument syntax (`foo(a, b)`) is strictly positional throughout `.antics` v2; `name: value`
  in call position is a hard parse error.
- Struct/declarative syntax (`#[attr(key = val)]`, `Slot { field: val }`, `object` header
  properties, `interaction { ... }`, and `raw { ... }`) is unchanged.
- Simple builtins with 1–2 operands use positional calls with `&mut` out-parameters where they
  write a target (e.g. `random(&mut roll, 5)?`, `inc_lt(&mut n, limit)`, `dec_gt(&mut n, floor)`,
  `idle(30)?`, `look_towards(LookMode::Head)`).

### 2.2 19 Compile-Time Noun Builders (`v2/lower/builders.rs`)

Multi-option primitives lower from pure compile-time method chains (`Noun::ctor(...).mod(...).term(...)`)
with **zero runtime allocations, zero extra BHAV nodes, and zero temp overhead**:

| Category | Noun Builders (19 total) |
| --- | --- |
| Animation & effects | `Anim`, `PlaySound`, `Headline`, `SpecialEffect`, `ChangeSuit` |
| Routing & positioning | `Route`, `Snap`, `GoToRelative`, `FindLocation`, `Reach`, `Distance` |
| Objects & iteration | `CreateObject`, `SetToNext`, `PushInteraction`, `RunTreeByName`, `Inventory` |
| State, UI & debug | `Rel`, `Dialog`, `Breakpoint` |

Each builder validates modifier ordering, duplicate/conflicting options (e.g. `Rel::legacy()`
rejects an explicit `.local(...)`), and `&self` / cursor-alias immutability before emitting the
exact same `.air` primitive opcode and operands.

### 2.3 Unified `&mut` Out-Parameters & Borrow Safety

- Every output-writing primitive and builder terminal takes an explicit `&mut place` argument
  (e.g. `Anim::new(clip).step(&mut ev)`, `Rel::from_me().try_get(&mut val)`,
  `SetToNext::all().step(&mut cursor)`, `Distance::to(target).get()` / `.store(&mut dist)`,
  `random(&mut x, n)?`, `inc_lt(&mut i, max)`).
- Lowering enforces `&self` immutability across `&mut` out-parameters and cursor mutations:
  - Snapshots unstable handles/indices before evaluating arguments that could alias or clobber
    `stack_obj` or `temp[0]` (e.g. `Distance::store`).
  - Tracks `break`/`continue` cursor facts (`break_stack_obj_may_be_self`,
    `break_cursor_moved_here`, `continue_*`) on `ScopeFrame`, separating dead folded branches
    (`check_discarded` / `checking_dead`) from live second-iteration loop fixpoint rechecks
    (`check_loop_recheck`) across `while`, object/range `for`, and `Anim::play_events` handlers,
    including `for ... else` exhaustion/break separation and `while`-condition exit cursor state.

### 2.4 Standard Library Expansion & `std::prelude` Verbs

- **`std::engine` (`11` new enums):** `AnimTable`, `RelLocation`, `RelFacing`, `RelColumn`,
  `CreateMode`, `LookMode`, `BurnMode`, `Species`, `DialogKind`, `NamedTreeMode`, `InventoryOp`.
- **`std::flags` (`10` new bitflags):** `AnimFlags`, `RouteFlags`, `SnapFlags`, `GoToRelFlags`,
  `FindBestFlags`, `FindLocationFlags`, `CreateFlags`, `RemoveFlags`, `BurnFlags`,
  `SpecialEffectFlags`.
- **`std::prelude` (auto-imported into every `.antics` v2 file):**
  - `animate(clip)` -> `Anim::new(clip).play()`
  - `route_to(slot)` -> `Route::to(slot).run()`
  - `snap(slot)` -> `Snap::to(slot).run()`
  - User-defined functions shadow prelude verbs cleanly, while receiver-taking `#[bhav]` methods
    do not shadow bare prelude calls.
- **`3` `SameBytes` `MachineApplicable` `LintFix` rules** (`prefer_animate_shorthand`,
  `prefer_route_to_shorthand`, `prefer_snap_shorthand`) rewrite single-option builder chains to
  their prelude shorthands whenever compiled bytes are identical and no user function shadows the
  name.

### 2.5 Definite-Initialization Lint (`v2/lint.rs`)

- Single-pass bottom-up `expr_events` with a 3-state `CondWrite::{Unreachable, Written, Unknown}`
  lattice and in-place `FlagWrites` mutation (eliminating exponential/quadratic re-walks on
  deeply nested short-circuit chains and stored flags).
- Models conditional out-writes accurately: `Rel::try_get(&mut x)` writes on `true`,
  `Anim::step(&mut x)` writes on `false`, `Anim::play(&mut x)` / `.play_events(&mut x, ..)` do
  not assume a write after completion (an already-playing clip can finish with zero events), and
  `SetToNext::step(&mut cursor)` / `inc_lt(&mut x, n)` / `dec_gt(&mut x, n)` read before writing.
- Separates `Event::Write`, `Event::GuardWrite`, and `Event::MayWrite` with unassigned `break`
  target tracking (`UnwrittenBreaks`), `summarize_events`, branch isolation on `V2Stmt::IfLetSome`,
  definite-vs-may split on `V2Stmt::Defer`, and exhaustiveness for closed user enums and full
  `i16::MIN..=i16::MAX` ranges, while preserving `uninitialized_local_read`'s existing may-init
  contract (`v2_lint.rs`) with zero corpus lint regressions.

## 3. Validation & 1,191-Object Corpus Metrics

Measured on macOS arm64 (`--release`, 12 workers via `sims-antics lift --v2 --batch --jobs 12`;
baseline = `v43/final-{beh,strict}` from PR #624):

### 3.1 Full 1,191-Object Corpus (`--batch --jobs 12`)

| Mode | Wall Time | Lifted / Errors / `Different` | Verdicts (`Id / Eq / Inc / Om / Diff`) | `raw { }` Blocks (`v43 -> v44`) | Total Lint Warnings (`0` reg) | `fmt --check` & Standalone `check` | Legacy Named Call Args |
| --- | ---: | --- | --- | --- | ---: | --- | ---: |
| Behavioral (`--behavioral`) | `225.98s` | `1,191 / 0 / 0` | `1,153 / 6,393 / 18,659 / 1 / 0` | `2,705 -> 2,687` (`-18`, `0` reg) | `909` (`0` errors, `0` `uninitialized_local_read`) | `1,191 / 1,191` ok | `0` |
| Strict | `217.82s` | `1,191 / 0 / 0` | `4,807 / 2,739 / 18,659 / 1 / 0` | `13,190 -> 13,190` (`+0`, `0` reg) | `985` (`0` errors) | `1,191 / 1,191` ok | `0` |

### 3.2 Corpus Adoption Across All 19 Noun Builders, `&mut` Out-Params, and Prelude Shorthands

- **Behavioral corpus (`1,191` objects):**
  - **`49,816` builder chains** exercising **19/19 nouns**:
    `Anim` (`15,038`), `SetToNext` (`6,346`), `ChangeSuit` (`5,913`), `Inventory` (`3,275`),
    `Rel` (`2,544`), `RunTreeByName` (`2,538`), `Dialog` (`2,206`), `GoToRelative` (`1,947`),
    `Route` (`1,878`), `CreateObject` (`1,858`), `PlaySound` (`1,499`), `PushInteraction` (`1,439`),
    `Headline` (`1,406`), `FindLocation` (`544`), `Snap` (`458`), `SpecialEffect` (`312`),
    `Breakpoint` (`299`), `Distance` (`193`), `Reach` (`123`).
  - **`6,567` `std::prelude` shorthands** (`animate`: `5,620`, `route_to`: `522`, `snap`: `425`).
  - **`22,500` non-`self` `&mut` out-parameters**; `temp[]` references reduced `34,171 -> 34,100`
    (`-71`).
- **Strict corpus (`1,191` objects):**
  - **`35,758` builder chains** across **19/19 nouns**, **`13,162` `std::prelude` shorthands**
    (`animate`: `11,584`, `route_to`: `956`, `snap`: `622`), and **`17,792` non-`self` `&mut`
    out-parameters**.

### 3.3 `open-pack/` 7-Gate Verification & Workspace Gates

- **`open-pack/` (`25` `.antics` files, `20` objects, `114` BHAVs):**
  - `sims-antics build open-pack`: **`65/65` output files SHA-256 identical** to the `v41/pack-final`
    golden.
  - `sims-antics check open-pack`: pass.
  - `sims-antics fmt --check open-pack`: pass.
  - `sims-antics lint --deny-warnings open-pack`: `0` warnings, `0` errors.
  - `sims-antics lint --fix --dry-run open-pack`: `0` pending fixes.
  - `sims-antics verify open-pack`: `0` violations across `28` lock invariants.
  - `sims-antics test open-pack`: **`156/156` specs passed**.
- **Crate & workspace `--release` verification:**
  - `cargo fmt --all -- --check`: clean.
  - `cargo check --release -p sims-antics --no-default-features` &
    `cargo test --release -p sims-antics --bin sims-antics --no-default-features`: pass.
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: `0` warnings.
  - `cargo test --release -p sims-antics`: `229` unit + `1,569` integration tests passed (`0`
    failed), plus full `cargo test --release --workspace` green.
  - `python3 scripts/check_repository.py --history HEAD`: `0` violations.

## 4. Independent Cross-Model Review Summary

Seven independent read-only cross-model review rounds (`gpt-6.2-sol`, `reasoningEffort: high`) were
run against the implementation and every fix commit, driving targeted regression tests in
`crates/sims-antics/tests/integration/v2_17_builders_and_mut_out_params.rs`:

- **Round 1 (`d80b9390c` -> `5e7fcc130`):** Fixed unstable `&mut` destination snapshots in
  `Distance`, `Rel::flags()` validation, builder borrow checks, and positional builtin edge cases.
- **Round 2 (`5e7fcc130` -> `6c12b97ae`):** Fixed `Anim::play_events` loop cursor fixpoint
  recheck, `Rel`/`Anim` definite-init lint, receiver-method vs `std::prelude` resolution, 2-arg
  `random(&mut x, n)` in bool value position, and `Rel::legacy()` rejecting explicit `.local()`.
- **Round 3 (`6c12b97ae` -> `8007104a8`):** Added `ScopeFrame` `break`/`continue` cursor tracking,
  3-state `CondWrite` lattice, flag invalidation across `&&`/`||`/closures/loops, and removed the
  unsound `anim_play_always_writes` assumption.
- **Round 4 (`8007104a8` -> `fc5428a73`):** Isolated discarded-branch jump facts, added `ForEach`
  loop jump cursor joins, unified `expr_events` into a single bottom-up pass, isolated `match`/
  `for`/`block` writes, and skipped dead short-circuit RHS checks.
- **Round 5 (`fc5428a73` -> `080b8a62b`):** Preserved nested-scope jump facts during loop
  rechecks, separated `for ... else` exhaustion from `break` cursor states, mutated `FlagWrites`
  in-place, added `UnwrittenBreaks` + `Event::GuardWrite` tracking, and added closed enum /
  no-break `for ... else` definite-init support.
- **Round 6 (`080b8a62b` -> `c9cde84b2`):** Added `check_loop_recheck` capturing second-iteration
  `break`/`continue` cursor facts across all 5 loop forms, promoted `TreeLowerer::stmts_always_leave`
  with exhaustive `match`/labelled `block` support, added `summarize_events`, isolated
  `V2Stmt::IfLetSome`, split `V2Stmt::Defer` definite-vs-may writes, and restored first-iteration
  `then`-branch loop read warnings.
- **Round 7 (`c9cde84b2` -> `e70b6bc91`):** Separated `checking_dead` from `checking_discarded` so
  live loop rechecks execute nested loop rechecks and preserve pre-existing `self_alias_locals`
  widening, captured `while`-condition exit cursor state in pass 1 and rechecks, ignored deferred
  reads before unconditional deferred writes in `V2Stmt::Defer`, and added full `i16::MIN..=i16::MAX`
  range exhaustiveness to both lowering and lint.

## 5. Reopening Criteria

Revisit this design only if:
- A new VM primitive with optional modifiers is added and needs a builder noun or modifier method
  in `v2/lower/builders.rs`.
- Follow-up Track 8 work promotes `uninitialized_local_read` from may-init to strict definite-init
  (including `let mut` initialization strictness), which is intentionally scoped to the next PR.
