# `sims-antics`: Genuine `void` Bare `fn`, Explicit `-> bool`, Hard Definite-Initialization, and `separate_let_init`

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - Genuine `void` bare `#[bhav] fn` / `impl Object` hooks, optional explicit `-> bool` return
    types, exhaustive boolean return checking, and call-site return-value enforcement:
    `crates/sims-antics/src/v2/ast.rs`,
    `crates/sims-antics/src/v2/parser.rs`,
    `crates/sims-antics/src/v2/lower/mod.rs`,
    `crates/sims-antics/src/v2/lower/env.rs`,
    `crates/sims-antics/src/v2/lower/schema.rs`,
    `crates/sims-antics/src/v2/lower/tree.rs`,
    `crates/sims-antics/src/v2/lower/trees.rs`,
    `crates/sims-antics/src/v2/lower/stmt.rs`,
    `crates/sims-antics/src/v2/lower/object.rs`
  - Hard compile-time definite-initialization enforcement across all executable bodies (with
    explicit escape hatches for `#[slot(N)]` pinned locals and `raw { }` `local[N]` reads) and
    verification of sound dead-store elision vs live `= 0` preservation on Sims 1 VM
    `frame_storage` reuse:
    `crates/sims-antics/src/v2/lower/tree.rs`,
    `crates/sims-antics/src/v2/lower/trees.rs`,
    `crates/sims-antics/src/v2/lower/object.rs`,
    `crates/sims-antics/src/v2/opt.rs`
  - `separate_let_init` `MachineApplicable` `SameBytes` lint + autofix and `GuardJump::ReturnVoid`:
    `crates/sims-antics/src/v2/lint.rs`
  - Decompiler & lifter emission of invariant `-> bool` signatures, `return;` normalization,
    `let _ = ...;` discards on `-> bool` private callees, `GuardJump::ReturnVoid` guard-chain
    collapsing, and `separate_let_init` folding:
    `crates/sims-antics/src/v2/decompile.rs`
  - Test suite migration (`48` updated integration modules, `test_runner`, `sims-game` open-pack
    integration test) and dedicated regression suite:
    `crates/sims-antics/tests/integration/v2_18_explicit_bool_and_init_strictness.rs`
- **Track:** Track 8 `.antics` v2 language & compiler strictness.
- **Builds on:**
  [`20261201-antics-builders-and-mut-out-params.md`](20261201-antics-builders-and-mut-out-params.md)
  (#639),
  [`20261201-antics-structured-autofix-and-lint-fix.md`](20261201-antics-structured-autofix-and-lint-fix.md)
  (#624),
  [`20261201-antics-zero-temp-phase2.md`](20261201-antics-zero-temp-phase2.md),
  and [`20261130-antics-syntax-self-impl-object-state.md`](20261130-antics-syntax-self-impl-object-state.md).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Before this change, `.antics` v2 carried two holdovers from BHAV assembly that weakened type
clarity and static safety:

1. **Implicit `bool` returns on bare `fn`:** Every `#[bhav] fn` and `impl Object` hook implicitly
   returned `bool` even when its signature omitted `-> bool`. Bare `fn` bodies could `return false;`,
   callers could branch on `if self.helper() { ... }` without any sign in `helper`'s signature that
   its boolean outcome was meaningful, and void trees still required `return true;` to return early.
2. **Warn-only definite initialization & split declarations:** Reading an uninitialized local was
   only a lint warning (`uninitialized_local_read`), not a compile error, while lifted and
   hand-written code frequently split declarations from immediate assignments (`let x: i16; x = 1;`).

At the same time, we investigated whether entry-level `let x: i16 = 0;` stores could be elided by
relying on VM frame initialization. Auditing `crates/sims-vm/src/interpreter.rs` proved that live
entry `= 0` elision is **unsound** in the Sims 1 VM (Section 2.3), so the compiler preserves live
`= 0` stores while relying on existing sound dead-store elision (`opt.rs::drop_dead_local_stores`)
when an initializer is overwritten before any read.

## 2. Architecture

### 2.1 Genuine `void` Bare `fn` & Explicit `-> bool`

- **Bare `fn` is `void`:**
  - `#[bhav] fn foo(...)` and `impl Object { fn init/run/load/reset/cleanup(&mut self) }` with no
    return type are genuinely `void`.
  - Inside a `void` body, bare `return;` is permitted (lowering to the BHAV `true` exit) while
    `return true;`, `return false;`, and `return expr;` are rejected at compile time.
  - At call sites, calling a `void` `#[bhav]` / hook inside a boolean context (`if`, `!`, `while`,
    `&&`, `||`, `?`, `let b = ...`, or `return self.void_fn()`) is a hard compile error. Bare
    statement calls (`self.void_fn();`) and discard bindings (`let _ = self.void_fn();`) remain
    valid.
  - In statement position, calling a `void` callee lowers directly as a statement; its BHAV `true`
    and `false` edges continue to the next statement (or fall through cleanly).
- **Explicit `-> bool`:**
  - `#[bhav] fn foo(...) -> bool` and optional `impl Object { fn load(&mut self) -> bool }` opt
    into a boolean return value.
  - Every reachable control-flow path in a `-> bool` body must explicitly return a boolean value
    (unless the body is marked `empty` / `no_trailing_return`; `raw { }` blocks do not satisfy the
    all-paths return check on their own without `no_trailing_return` or a trailing `return <bool>;`).
    Bare `return;` is rejected inside `-> bool` bodies.
  - Merged template + object lifecycle hooks (`init`/`load`/`reset`/`cleanup`) enforce `-> bool`
    consistency: if a template hook declares `-> bool`, the derived object hook must also declare
    `-> bool` and return a boolean value on all paths, and early bare `return;` is rejected across
    all merged blocks of a boolean lifecycle hook.
  - Callers may consume the boolean result in conditions, expressions, `?`, or discard it explicitly
    with `let _ = self.check();`.
  - Guard hooks (`TTAB` `it.test`, `OBJf` `cb.condition`) and `interaction` `guard { ... }` blocks
    remain boolean-valued.

### 2.2 Hard Compile-Time Definite-Initialization Enforcement

- Reading a local variable before it is definitely assigned on all paths is promoted from a
  lint warning to a hard compile error in `v2/lower/` across every executable body kind:
  - `#[bhav] fn` trees,
  - `impl Object` lifecycle hooks,
  - `interaction` `guard` and `action` blocks,
  - `functional` `prep` / `body` / `cleanup` / `fail` blocks, and
  - helper `fn` declarations (`FnDecl`).
- Two deliberate low-level escape hatches remain valid:
  - `#[slot(N)] let x: T;` pinned frame words (used when exact BHAV slot layout or raw-frame
    interoperability is required), and
  - `raw { ... }` blocks referencing `local[N]` directly.
- Definite-init analysis runs on the lowered AST with the same sound 3-state condition/control-flow
  model (`Rel::try_get(&mut x)` writes on `true`, `Anim::step(&mut x)` writes on `false`,
  `SetToNext::step(&mut x)` / `inc_lt` / `dec_gt` read before writing, `Anim::play(&mut x)` does
  not guarantee a write, `match` exhaustiveness, loop/break isolation, and `defer` separation).

### 2.3 Soundness Finding: Why Live Entry `= 0` Elision Is Unsound in the Sims 1 VM

Auditing `crates/sims-vm/src/interpreter.rs` (`push_frame`) showed that pushing a new BHAV frame
copies words from the thread's `frame_storage` buffer rather than zero-initializing local slots.
If a prior sibling call left a non-zero value in `frame_storage[k]`, a subsequent call whose
`let x: i16 = 0;` store was elided would observe that stale non-zero value instead of `0`.

Accordingly:
- **Live `= 0` stores are NEVER elided** (verified end-to-end against `sims-vm` with polluted
  `frame_storage` in `v2_18_explicit_bool_and_init_strictness::live_zero_init_survives_polluted_frame_storage_in_sims_vm`).
- **Dead `= 0` stores** (written at declaration and unconditionally overwritten before any read)
  continue to be soundly eliminated by `opt.rs::drop_dead_local_stores`, preserving zero overhead
  for patterns such as `let mut roll: i16 = 0; random(&mut roll, 5)?;`.

### 2.4 `separate_let_init` Lint & Autofix (`v2/lint.rs`)

- Added a lint rule `separate_let_init` that detects an uninitialized `let [mut] x: T;`
  immediately followed by `x = expr;` in the same block and suggests rewriting it to
  `let [mut] x: T = expr;`.
- Marks the fix `Applicability::MachineApplicable` (`SameBytes`) only when `expr` is guaranteed to
  preserve compiled IFF bytes (simple atoms/places, left-associative arithmetic on simple atoms, or
  `job_data` with simple args), and `Applicability::MaybeIncorrect` when lowering order could alter
  local slot indices or take a `lower_let`-only path (e.g. `let x: bool; x = self.check();`).
- Guards against unsound rewrites: skips when `expr` references `x`, when a `#[slot(N)]` binding's
  initializer reads `local[..]`, or when comments lie between the declaration and assignment
  (emitting the diagnostic without an autofix in the comment case so comments are never dropped).
- Wired into both `sims-antics lint --fix` and `v2/decompile.rs::lint_spellings`.

### 2.5 Decompiler & Lifter Invariant `-> bool` Signatures (`v2/decompile.rs`)

- `Model::build` pre-populates `guard_tree_ids` with every private tree whose original BHAV can
  return `false` (`on_true == 0xFF || on_false == 0xFF`) or whose private call sites branch on its
  outcome (`on_true != on_false`), in addition to `TTAB` `it.test` and `OBJf` `cb.condition`
  guards.
- Pre-populating from the invariant original BHAV ensures a tree's signature (`fn f()` vs
  `fn f() -> bool`) never flips mid-way through `run_ladder` or `restore_idioms` rounds, which
  otherwise invalidated cached `plan.pins` signatures and caused strict-mode `raw { }` fallback.
- Post-rendering normalization rewrites standalone `return true;` in `void` trees to `return;` and
  bare statement calls to `-> bool` private callees to `let _ = ...;`.
- Added `GuardJump::ReturnVoid` (`return;`) to both `v2/decompile.rs::guard_jump_of` and
  `v2/lint.rs::guard_jump` so guard-chain collapsing continues to match bare `return;` in `void`
  trees.

## 3. Validation & 1,191-Object Corpus Metrics

Measured on macOS arm64 (`--release`, 12 workers via `sims-antics lift --v2 --batch --jobs 12`;
baseline = `v44` from PR #639):

### 3.1 Full 1,191-Object Corpus (`v45` vs `v44`)

| Mode | Lifted / Errors / `Different` | Verdicts (`Id / Eq / Inc / Om / Diff`) | `raw { }` Blocks (`v44 -> v45`) | Explicit `-> bool` Decls (`v44 -> v45`) | Separate `let x; x =` (`v44 -> v45`) | Total Lint Warnings (`0` reg) | `fmt --check` & Standalone `check` |
| --- | --- | --- | --- | --- | --- | ---: | --- |
| Behavioral (`--behavioral`) | `1,191 / 0 / 0` | `1,153 / 6,393 / 18,659 / 1 / 0` | `2,687 -> 2,687` (`+0`, `0` reg) | `0 -> 18,246` (`+18,246`) | `2,413 -> 0` (`-2,413`) | `909 -> 909` (`+0`, `0` errors) | `1,191 / 1,191` ok |
| Strict | `1,191 / 0 / 0` | `4,807 / 2,739 / 18,659 / 1 / 0` | `13,190 -> 13,190` (`+0`, `0` reg) | `0 -> 18,330` (`+18,330`) | `2,249 -> 0` (`-2,249`) | `985 -> 985` (`+0`, `0` errors) | `1,191 / 1,191` ok |

- `0` legacy named call args outside `raw { }` across both modes.
- Folded `let slot_N: T = ...`: `0 -> 2,398` (behavioral) and `0 -> 2,234` (strict).

### 3.2 `open-pack/` 7-Gate Verification & Workspace Gates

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
    `cargo test --release -p sims-antics --no-default-features --lib`: pass.
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: `0` warnings.
  - `cargo test --release --workspace`: all unit and integration tests passed (`0` failed).
  - `python3 scripts/check_repository.py --history HEAD`: `0` violations.

## 4. Independent Cross-Model Review Summary

- **Round 1 (`gpt-6.2-sol`, `high`):** Reported 3 P1, 4 P2, and 1 P3 findings — all fixed with
  regression tests in `v2_18_explicit_bool_and_init_strictness`:
  - **P1 (raw jumps & comments):** Replaced token-substring `RawAir` write credit with structured
    `RawBypass` tracking (`analyze_raw_air_jumps`) so raw comments cannot initialize locals and
    uninitialized raw jumps cannot skip subsequent writes.
  - **P1 (LIFO `defer` order):** Replaced single-slot `deferred_read`/`deferred_def_write` with a
    registration-ordered `defers` stack evaluated in LIFO order (`effective_defer_read`).
  - **P1 (shadowed `for` / `if let Some` / closure bindings):** Shadowed outer `name` inside
    `ForEach` bodies, `IfLetSome` `then_body`, and `Closure` bodies while preserving unwritten
    `break` / `defer` / `raw_bypass` propagation.
  - **P2 (imported helper namespace):** Restricted `lower_resolved_module_on_stack` definite-init
    validation to each helper's defining module (`def_mod == mod_id`).
  - **P2 (merged lifecycle hook `-> bool` consistency):** Rejected derived void hooks on templates
    declaring `-> bool` and enforced `TreeReturnMode::Bool` across all merged blocks of a boolean
    lifecycle hook.
  - **P2 (literal `if true` / `if false` conditions):** Honored `pure_const_bool_lit` in
    `stmts_always_return` and `stmt_leaves_any` and `CondWrite::Unreachable` in `V2Stmt::If`.
  - **P2 (`separate_let_init` byte-identity):** Gated `Applicability::MachineApplicable` on
    `separate_let_init_same_bytes` so byte-changing folds (such as `let x: bool; x = self.check();`)
    are marked `Applicability::MaybeIncorrect`.
  - **P3 (ADR accuracy):** Aligned Section 2.1 with compiler behavior on `let _ = self.void_fn();`
    and `raw { }` trees inside `-> bool`.
- **Round 2 (final verification — `claude-opus-5-5`, `high`):** Verified 6/8 Round 1 fixes and
  identified 2 remaining P1 edge cases + 1 P3 doc polish — all fixed with regression tests in
  `v2_18_explicit_bool_and_init_strictness`:
  - **F1 (P1 — stale flag facts in `defer` bodies):** Invalidated flags mutated by subsequent
    statements and newer `defer` blocks (`list[i + 1..]`) before checking each `defer` body.
  - **F2 (P1 — bare labels & `raw(N)` jump targets):** Replaced byte scanning in
    `analyze_raw_air_jumps` with the `.air` parser (`crate::parser::parse_module`) inspecting
    `Stmt::Label` and `Target::{Label, Node, Raw}` directly (with conservative fallback on parse
    failure), covering `@label`, bare `label:`, `raw(N)`, and numeric targets uniformly.
  - **F3 (P3 — ADR wording):** Aligned Round 1 & Round 2 summary with the `.air`-parser-backed
    `analyze_raw_air_jumps` fix.
