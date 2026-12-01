# `.antics`: Zero-`temp` Phase 1 — Compiler Additions and Lifter Passes

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/{ast,parser,specialize,lint,decompile,mod}.rs`
  - `crates/sims-antics/src/v2/lower/{ast_facts,builtins,callable,expr,match_lower,object,stmt,tree,trees}.rs`
  - `crates/sims-antics/src/v2/zero_temp.rs` (new Phase 1 zero-`temp` lifter module)
  - `crates/sims-antics/tests/integration/{main,v2_compiler,v2_14_zero_temp_phase1}.rs`
  - **Explicitly untouched:** `crates/sims-antics/src/verify/live.rs` and
    `crates/sims-antics/src/verify/iff.rs` (zero verifier modifications in Phase 1).
- **Track:** Track 8 `.antics` v2 ergonomics & zero-`temp` lifting (Phase 1 of 2).
- **Builds on:**
  [`20261130-antics-syntax-self-impl-object-state.md`](20261130-antics-syntax-self-impl-object-state.md) (#597).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Even after the Rust-idiomatic syntax cuts in #589, #593, and #597, lifted `.antics` v2 sources still
contained tens of thousands of explicit `temp[0..=7]` register assignments and reads outside
`raw { }` blocks (`40,163` non-raw `temp[N]` tokens in behavioral mode and `33,222` in strict mode
across the 1,191-object corpus). The largest sources of unnecessary `temp[N]` noise fell into two
clear groups:

1. **Missing high-level language & compiler affordances** where authors and the lifter had no
   zero-local way to express a common idiom without manually staging `temp[N]`:
   - `run_tree_by_name(...)` and `generic_call(...)` pass arguments through `temp[0..N]`, but had no
     structured `args: [...]` syntax.
   - `manage_inventory(...)` consumes `temp[0..=3]` for `owner`, `count`, `index`, and `neighbor`
     depending on `op`/`flags`, but had no named-argument syntax.
   - `random(n)` lacked value-expression ergonomics (with shadowing, type checking, and statement
     diagnostics) and emitted a redundant zero-init local.
   - Single-argument call staging (`f(a + b)`), `temp[k] = if/match { ... }`, and `#[ret(temp = k)]`
     expression returns allocated scratch locals even when `temp[k]` could be targeted in place.
   - Read-only `#[temp(k)]` parameters on private trees always copied into a frame local, blocking
     byte-identical lifting on `locals = 0` helpers.
2. **Untapped lifting opportunities** that require **zero verifier changes**:
   - **Stage 1 (byte-identical, active in both `strict` and `behavioral` modes):** folding
     `run_tree_by_name` / `generic_call` `args: [...]`, `manage_inventory` named args, `extern` and
     private `#[temp(k)]` / positional parameter inference and call-site folding, `#[ret(temp = k)]`
     value-returning helpers, `distance_to(...)` condition folding, and `temp[k] = if/match`
     expression folding — kept only when recompiled IFF bytes are 100% identical with zero new lint
     findings.
   - **Stage 2 (behavioral equivalence, `behavioral` mode only):** intra-tree backward liveness on
     `temp[0..8]` (treating tree exits conservatively as `live_out = 0xFF`) to eliminate provably
     dead intra-tree `temp[k]` live ranges via `random(n)` folding, single-use expression inlining,
     multi-use `let tmp_k = ...;` promotion, `stack_obj` hoisting across temp staging, out-of-order
     builtin `args: [...]` folding, and dead all-literal positional `pass_temps` folding — gated on
     the existing verifier (`verify/live.rs`, untouched) with zero verdict regressions and zero new
     lint diagnostics.

Keeping Phase 1 strictly independent of verifier changes establishes a clean, auditable baseline and
produces an exact quantitative breakdown of remaining `temp[N]` uses to guide Phase 2.

## 2. Compiler Additions

1. **Structured builtin `temp` arguments (`lower/builtins.rs`, `parser.rs`, `ast.rs`):**
   - Added `V2Expr::Array(Span, Vec<V2Expr>)` (`[e0, e1, ...]`) across parser, AST, specialization,
     `ast_facts`, and lint visitors.
   - `run_tree_by_name(..., args: [e0, e1, ...])` and `generic_call(routine, args: [e0, e1, ...])`
     accept up to 8 positional `temp[0..N]` arguments.
   - `manage_inventory(...)` accepts named `owner:` (`temp[0]`), `count:` (`temp[1]`),
     `index:` (`temp[2]`), and `neighbor:` (`temp[3]`) arguments, validating op/flag compatibility
     and unknown-argument diagnostics.
   - Shared `stage_builtin_temp_pairs` handles swap/rotation cycles (`[temp[1], temp[0]]`),
     left-to-right operand evaluation order (snapshotting earlier faulting/trapping operands before
     later impure/clobbering expressions), and zero-local single-pair in-place staging when
     `!self.copy_staging()`.
2. **Zero-local read-only `#[temp(k)]` parameter aliasing (`lower/object.rs`, `lower/trees.rs`,
   `lower/callable.rs`, `lower/stmt.rs`):**
   - Private standalone `#[bhav]` parameters marked `#[temp(k)]` that are read-only and never
     clobbered before their last read alias `temp[k]` directly (`option_alias`), allocating zero
     frame locals and preserving `locals = 0` frames byte-identically; clobbered or mutated params
     automatically snapshot to a local.
3. **In-place single-arg / `temp[k] = if/match` / `#[ret(temp = k)]` staging (`lower/callable.rs`,
   `lower/stmt.rs`, `lower/match_lower.rs`):**
   - Gated cleanly on `!self.copy_staging()` and recording `self.staged_in_place = true` so objects
     requiring copy-staging layout preservation keep exact layout-preserving behavior.
   - `emit_temp_moves` returns early on empty move lists so 0-arg calls do not spuriously set
     `staged_in_place = true`.
   - `#[ret(temp = k)]` elides redundant `temp[k] := temp[k]` self-stores only when
     `!self.copy_staging() && abi.in_place && !self.env.reads_global_34`.
   - `lower_match_bool_arm` guards `is_bool_shape` against faulting/trapping arms when targeting a
     `temp[k]` destination so `temp[k]` is never zeroed before a potentially-faulting read.
4. **`random(n)` value expression (`lower/expr.rs`, `lower/stmt.rs`):**
   - Guarded against user-defined function shadowing, type-checked to `i16`-like ranges, rejects bad
     arity/named arguments and bare statement-position `random(n);` with a clear diagnostic pointing
     to `random_into(...)`, and allocates an uninitialized local (`let dst; random(dst, n)`).
5. **`&self` alias & primitive enforcement hardening (`lower/tree.rs`, `lower/callable.rs`):**
   - Extended `expr_may_alias_self` through `If`, `Match`, and `AsI16`.
   - Enforced `stack_obj_may_be_self` consistently in `ObjectSelf` as well as `SimOnObject` across
     `expr_may_alias_self`, `ro_sim_calls`, and `check_prim_self_effect`.

## 3. Lifter Architecture (`zero_temp.rs`, `decompile.rs`)

- **Stage 1 (`polish_zero_temp`, strict & behavioral):** runs byte-identical token-span rewrites
  guarded by `TrialBudgetGuard` (`trial_exhausted()` checked before each sub-pass) and verified
  against `r.iff_bytes == recompiled.iff_bytes` with zero added lint warnings:
  1. Builtin temp-arg folding (`run_tree_by_name`, `generic_call`, `manage_inventory`).
  2. Call-site argument folding for `std::globals`, `extern`, and private trees.
  3. `extern` and private `#[bhav]` parameter inference (`#[temp(k)]` and positional `args = 1..=8`)
     plus call-site folding.
  4. Value-returning `#[ret(temp = k)]` lifting + call-site folding (`dst = f()?;`, `if f()? ...`,
     `if let Some(v) = f()`, `let Some(v) = f() else { ... };`).
  5. `distance_to(...)` condition folding and `temp[k] = if/match` expression folding.
- **Stage 2 (`behavioral_temp_edits`, behavioral mode only):** runs backward dataflow liveness on
  `temp[0..8]` with conservative `exit_live = 0xFF`, conservative `is_temp_independent_builtin`
  (excluding `create_object`, `set_headline`, `find_best_object`, `reach`, `dialog`, `distance_to`),
  loop-header `for` iterator and `#[temp(N)]` counter tracking, and chunked verifier validation via
  existing `check_tree` (accepting rewrites only when every verdict is preserved and zero new lint
  diagnostics are introduced).

## 4. Verification

- **Hard guardrail:** `git diff f0c49fb46..HEAD -- crates/sims-antics/src/verify/` is **empty**
  (`verify/live.rs` and `verify/iff.rs` untouched).
- **Unit, CLI, & integration tests:**
  - `cargo test --release -p sims-antics`: **1,746 passed** (218 unit + 2 bin + 1,526 integration,
    including new `v2_14_zero_temp_phase1` with Round 1 & Round 2 regressions), 0 failed.
  - `cargo test --release --workspace --exclude sims-antics`: **0 failures** across all other
    workspace crates.
  - `cargo fmt --all -- --check`, `cargo check -p sims-antics --no-default-features`,
    `cargo clippy --workspace --all-targets -- -D warnings`: all pass with 0 warnings.
- **`open-pack/` parity vs `f0c49fb46` (#597):**
  - **65/65 files SHA-256 identical** (FAR/IFF/WAV output unchanged).
  - `sims-antics fmt --check open-pack`: exit 0.
  - `sims-antics lint --deny-warnings open-pack`: **0 warnings**.
  - `sims-antics test open-pack`: **156/156 passed**.
- **Independent review rounds:**
  - **Round 1 (`claude-opus-5-5`, high effort — 1 High, 2 Medium, 6 Low, plus 3 pre-filter compiler
    clues from `gpt-6.2-sol`; fixed in `35b806dc6`):** gated all in-place staging paths and
    `#[ret(temp = k)]` self-store elision on `!self.copy_staging()` (with `staged_in_place = true`,
    `abi.in_place && !reads_global_34`, and early return on empty `emit_temp_moves`); removed dead
    unconditional `random(...)` branch so guarded `lower_random_expr` runs + added statement-position
    diagnostic; preserved operand evaluation order for faulting earlier args in
    `stage_builtin_temp_pairs`; guarded `is_bool_shape` against faulting/trapping arms; extended
    `expr_may_alias_self` (`If`/`Match`/`AsI16`) and `ObjectSelf` `stack_obj_may_be_self` tracking;
    tightened `is_temp_independent_builtin`, `rev_pairs` lookup, `'label:` walk-back, `K::RawBlock`
    comment skipping, empty-range overlap dedup, and `trial_exhausted()` checks.
  - **Round 2 (`claude-opus-5-5`, high effort — 0 High, 3 Medium, 9 Low; fixed in `5ed8500a0` and
    `e17595ef5`):** enforced `stack_obj_may_be_self` for `MutatesStackObj` primitives in
    `ObjectSelf` `check_prim_self_effect` (M1), excluded `distance_to` from
    `is_temp_independent_builtin` (M2), tracked `for` iterator range bounds and `#[temp(N)]`
    counters in lifter liveness and unknown temp effect checks (M3), and synced `decompile.rs`
    `analyze_emitted_tree` (`ObjectSelf` `stack_obj_may_be_self` mutations, primitives, and
    `context = inherit` `stack_obj` edges) and `lower/tree.rs` (`self.data[11]` alias parity with
    `self.id`) so full-corpus relifting has zero `raw { }` or lint regressions.
- **Full 1,191-object relift (behavioral & strict, 26,206 trees each, vs `f0c49fb46` baseline):**

| Metric | Behavioral (baseline -> Phase 1) | Strict (baseline -> Phase 1) |
| --- | --- | --- |
| Objects lifted / errors | 1,191 / 0 | 1,191 / 0 |
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (0 diffs) | 4,807 / 2,739 / 18,659 / 1 / **0** (0 diffs) |
| `raw { }` blocks | 2,705 -> **2,705** (0 regressions) | 13,190 -> **13,190** (0 regressions) |
| Non-raw `temp[N]` tokens | 40,163 -> **33,083** (**-7,080**, **-17.63%**) | 33,222 -> **27,452** (**-5,770**, **-17.37%**) |
| Non-raw `temp[N]` lines | 39,610 -> **32,585** (-7,025) | 32,759 -> **27,044** (-5,715) |
| In-raw `temp[N]` tokens | 2,031 -> 2,031 (0 change) | 9,638 -> 9,638 (0 change) |
| Files containing non-raw `temp[N]` | 1,068 -> **987** (**81** newly temp-free) | 1,037 -> **938** (**99** newly temp-free) |
| `sims-antics fmt --check` | 1,191 / 1,191 canonical (exit 0) | 1,191 / 1,191 canonical (exit 0) |
| Standalone `sims-antics check` | 1,191 / 1,191 ok (0 failures) | 1,191 / 1,191 ok (0 failures) |
| `sims-antics lint --json` | 1,087 -> **1,076** (**-11**, 0 regressions) | 1,071 -> **1,071** (0 regressions) |

  Across the 1,191 behavioral lifted objects, Phase 1 exercises `1,118` `#[temp(k)]` parameters,
  `533` `run_tree_by_name(..., args: [...])` calls, `466` `manage_inventory` named temp arguments
  (`owner:`/`count:`/`index:`/`neighbor:`), `283` `generic_call(..., args: [...])` calls, `225`
  `#[ret(temp = k)]` value-returning functions, `17` `temp[k] = if ...` expressions, and `7`
  promoted `let tmp_k = ...;` locals (in strict mode: `1,062`, `501`, `396`, `204`, `177`, and `5`,
  respectively).
- **Repository hygiene & temp cleanliness:**
  - `python3 scripts/check_repository.py --history HEAD`: **0 violations**.
  - `$TMPDIR`: **0 leaked `sims-antics` temporary files**.

## 5. Remaining `temp[N]` Breakdown & Phase 2 Guidance

Because Phase 1 kept `verify/live.rs` and `verify/iff.rs` completely untouched, the remaining
`33,083` behavioral non-raw `temp[N]` tokens (`27,452` strict) cleanly reveal the exact bottlenecks
for Phase 2:

### By register index

| Register | Behavioral remaining | Strict remaining |
| --- | ---: | ---: |
| `temp[0]` | 25,182 (76.1%) | 21,538 (78.5%) |
| `temp[1]` | 4,585 (13.9%) | 3,476 (12.7%) |
| `temp[2]` | 1,880 (5.7%) | 1,338 (4.9%) |
| `temp[3]` | 1,280 (3.9%) | 961 (3.5%) |
| `temp[4..=7]` | 156 (0.5%) | 139 (0.5%) |
| **Total** | **33,083** | **27,452** |

### By frame kind

| Frame kind | Behavioral (baseline -> Phase 1) | Strict (baseline -> Phase 1) |
| --- | ---: | ---: |
| `locals > 0` (`#[bhav]` / handlers) | 32,070 -> **26,544** | 25,815 -> **21,412** |
| `locals = 0` (`#[bhav]`) | 7,884 -> **6,343** | 7,230 -> **5,872** |
| Lifecycle hooks (`impl Object`) | 209 -> **196** | 177 -> **168** |

### By syntactic category (Phase 2 roadmap priorities)

| Category | Behavioral | Strict | Primary Phase 2 unlock |
| --- | ---: | ---: | --- |
| `other_temp_assign` | 10,114 | 8,562 | Dead live-out `temp[N]` masking in `verify/live.rs` (trees that write scratch `temp[N]` never read by any caller) + cross-object/entry-point caller liveness |
| `temp_in_branch_cond` | 5,791 | 5,119 | Dead live-out masking + promoting dead `temp[k]` live ranges across branches/loops into `let` locals |
| `pre_private_call_temp_write` | 3,255 | 2,037 | Mixed-ABI private callers, copy-staging-aware `#[temp(k)]` folding, and cross-tree caller ABI inference |
| `temp_read_in_assign` | 3,110 | 2,611 | Dead live-out masking + `let` local promotion + `#[ret(temp = k)]` return folding |
| `temp_compound_mut` | 2,691 | 2,054 | Dead live-out masking + `let` promotion for multi-step `temp[k] += ...` scratch accumulators |
| `random_into_temp` | 2,226 | 1,738 | Symbolic `RandomNumber` destination equivalence in `verify/live.rs` (enabling `random(n)` expression lifting in `behavioral` mode) |
| `other_temp_read` | 1,641 | 1,627 | Dead live-out masking + `let` local promotion |
| `pre_return_temp_write` | 1,431 | 1,533 | Multi-exit `#[ret(temp = k)]` lifting + `return Some(temp[0])` elision when non-layout-sensitive |
| `relationship_value_temp` | 908 | 834 | Symbolic `Relationship` output-destination modeling in `verify/live.rs` + expression-form `relationship(...)` |
| `pre_extern_temp_write` | 729 | 503 | Expanded `extern` multi-temp ABI inference & copy-staging-safe call folding |
| `pre_stack_obj_temp_write` | 414 | 351 | Expanded `stack_obj` hoisting across temp staging + dead live-out masking |
| `pre_builtin_temp_write` | 340 | 250 | Builtin temp-arg syntax for additional primitives (`create_object`, `set_headline`, `find_best_object`, `dialog`) |
| `temp_as_call_arg` | 241 | 233 | Follow-on from dead live-out masking & `let` promotion |
| `distance_to_temp` | 192 | 0 | Symbolic `GetDistanceTo` destination modeling in `verify/live.rs` |

Three clear Phase 2 levers account for the vast majority of the remaining `33,083` behavioral tokens:

1. **Dead live-out `temp[N]` masking in `verify/live.rs` (highest leverage):** Phase 1's Stage 2
   liveness must conservatively treat all 8 `temp[0..=7]` as live at every tree exit because the
   current verifier compares final `temp[0..=7]` unconditionally. Masking provably unread live-out
   temps (per inter-procedural call graph inside an object and known engine entry points) unlocks
   the bulk of `other_temp_assign`, `temp_in_branch_cond`, `temp_read_in_assign`,
   `temp_compound_mut`, and `other_temp_read` (`~23k` tokens).
2. **Symbolic `RandomNumber`, `Relationship`, and `GetDistanceTo` destination modeling in
   `verify/live.rs` (`~3.3k` tokens):** today the verifier treats these primitives' destination
   operand (`temp[k]` vs `local[m]`) as opaque, which kept `random(n)` at 0 corpus lifts in
   Phase 1 despite full compiler support.
3. **Inter-procedural & copy-staging-aware ABI lifting (`~5.4k` tokens):** extending `#[temp(k)]`,
   `#[ret(temp = k)]`, and builtin arg folding across `pre_private_call_temp_write`,
   `pre_return_temp_write`, `pre_extern_temp_write`, and remaining primitives.

## 6. Reopening Criteria

- Reopen Stage 1/2 heuristics or compiler in-place staging rules if Phase 2 adds verifier support
  for dead live-out `temp[N]` masking, symbolic `random`/`relationship` equivalence, or cross-tree
  caller-ABI inference.
- Reopen `random(n)` local coalescing if a future lowering pass eliminates the copy local in
  `let r = random(n);` while preserving `copy_staging` and `open-pack/` parity.
