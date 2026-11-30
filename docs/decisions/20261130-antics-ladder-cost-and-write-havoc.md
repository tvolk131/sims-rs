# `.antics`: cost-aware callee context drops and non-aliasing write havoc

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/mod.rs` (thread-local RAII `TrialBudgetGuard`,
    `take_trial_build`, and `trial_exhausted`);
  - `crates/sims-antics/src/v2/lint.rs` (shared trial-budget charging across
    `lint_v2_sources` and `same_bytes`, plus `lint_v2_engine_fields` for
    `untyped_engine_field`-only verification);
  - `crates/sims-antics/src/v2/decompile.rs` (post-convergence cost-aware
    `try_drop_callee_inherit`, `finalize_core` / `strict_core_trees` /
    `finish_finalize_lift`, `run_ladder`'s one-round wait for callee-initiated
    `drop_inherit`, `Plan::reset_tree`, and `Plan::inherit_blocked`);
  - `crates/sims-antics/src/verify/live.rs` (`Explorer::havoc_after_write` for opaque
    `Expression` writes);
  - new `crates/sims-antics/tests/integration/v2_9_ladder_cost_and_loop_check.rs`.
- **Track:** Track 8 (compiler/verifier) and Track 9 (lifter), as one change.
- **Builds on:**
  [`20261130-antics-callee-inherit-and-pad4-assign.md`](20261130-antics-callee-inherit-and-pad4-assign.md)
  (#573). It resolves both open follow-ups from that entry: the 16 regressing strict
  objects caused by uncosted mid-ladder `drop_callee_inherit`, and the verifier's
  2,048-instruction limit on literal-bounded `inc_lt` loops containing opaque `Expression`
  writes.

Every source, name, GUID, and string in the tests is synthetic.

## 1. Cost-aware post-convergence `try_drop_callee_inherit`

**Problem.** In #573, `Plan::drop_callee_inherit` ran inside the main fallback ladder
right before `drop_wave3` in strict mode. That caused 16 strict objects in the full
1,191-object corpus to regress by 1 to 68 raw statements through two distinct mechanisms:

1. **Net-worse caller/callee trade-offs.** When a caller dropped a shared callee's
   `context = inherit` and subsequently proved, the ladder kept the drop with no measure
   of its cost across the callee and the callee's other callers. In the worst case (a
   single callee/caller pair), the caller shed 8 raw statements while the callee fell into
   79 raw statements in its own context. In multi-caller cases, dropping `inherit` forced
   other callers in the opposite context to emit raw `call` blocks whose total exceeded
   what the triggering caller saved.
2. **Mid-ladder collateral damage on tentative drops.** Even when a caller failed to prove
   a round later and gave `context = inherit` back to its callee, the callee had already
   compiled and verified one round without `inherit`. During that round the callee stepped
   down its own ladder (consuming its one-shot `layout_tried` for `keep_layout`, dropping
   wave-3 spellings, or copying tails), and restoring `inherit` did not undo that damage.

**Fix.** Remove `drop_callee_inherit` from the main ladder loop and run a cost-aware
pass, `try_drop_callee_inherit`, after `run_ladder` and `restore_idioms` converge (strict
mode only):

- **Clean baseline first (with callee `drop_inherit` wait).** `run_ladder` and
  `restore_idioms` settle every tree without any caller-initiated mid-ladder
  callee-context interference. No callee loses `keep_layout` or drops its own spellings
  due to a caller's tentative experiment. When an unproven callee drops its own
  `context = inherit` on its own ladder (Pass 2, strict mode), Pass 3 still pauses any
  unproven caller of that callee for one build round (at most once per `(caller, callee)`
  pair) before the caller drops its own wave-3 spellings, preserving #573's callee-wait
  benefit without caller-driven drops.
- **Targeted candidate selection.** A tree is considered degraded (`caller_degraded`) only
  when it failed its code proof (`unproven`, excluding settled resource/object/sound gaps),
  failed to stay idiomatic despite having a structured body (`t.body.is_some()`), dropped
  `context = inherit` during the ladder (`plan.inherit_dropped`), or still has raw
  statements after taking at least one spelling-dropping ladder step. Trees that proved at
  `Level::Idiomatic` with zero ladder drops cannot recover further statements by changing
  a callee's context.
- **Priority ordering & unified trial budget.** Candidate drop sets are the direct
  `inherit` callees of degraded callers, prioritized with singletons strictly ahead of
  per-caller multi-callee groups (`>= 2` direct inherit callees), favorable estimated net
  gain ahead of unfavorable estimates, and highest potential gain within each tier. The
  estimate only orders the queue; no candidate is hard-pruned before measurement so dead
  calls, already-raw calls, callee self-improvements, or byte-identity tiebreakers are
  never missed. One shared thread-local RAII budget (`v2::TrialBudgetGuard`) gates every
  compile across `Model::compile`, `Model::try_locals_needed`, and `lint::lint_v2_sources`
  / `same_bytes`: `CALLEE_INHERIT_BUILDS` (160 compiles initially), with a `+64` refund
  (`CALLEE_INHERIT_REFUND`, capped at 160 remaining) on each accepted improvement and a
  hard cumulative ceiling of `CALLEE_INHERIT_MAX_BUILDS` (512 compiles total across all
  trials and refunds). Any trial that exhausts the budget before finishing is rolled back
  cleanly and never accepted.
- **Localized reset and exact finalized report check.** `run_ladder` snapshots the first
  round that compiles cleanly (`first_compiled`) so trials never replay serial
  compile-error recovery rounds. Each trial blocks the candidate callee(s) via
  `Plan::inherit_blocked` (preventing `retry_extras` or `reset_tree` from re-enabling
  `inherit`), resets only the dropped callee(s) and degraded transitive callers back to
  that snapshot via `Plan::reset_tree` (exhaustively destructuring `Plan` so future fields
  cannot be missed), re-runs `run_ladder` sharing the verification cache (with any
  branch-order, tail-copy, level-change, or tree-wide drop step invalidating stale
  `Plan::restored` indices), and runs `restore_idioms_for` scoped to affected trees.
  Rather than using heuristic intermediate gates that could discard `type_engine_fields`
  proof recoveries or `polish_raw_builtins` gains, a trial skips finalization only if a
  non-omitted tree became omitted (`preserves_omissions`) or it is provably a no-op (every
  non-`drop_set` tree kept its exact text, pre-finalization checks and unproven lists match,
  and every `drop_set` tree is already `Idiomatic`, `0` raw statements, and `Identical`).
  Otherwise it evaluates the exact finalized strict `DecompiledTree` report via
  `finalize_core` (`pads_for_identity`, `read_locals_in_place`, and `type_engine_fields`
  backed by `lint_v2_engine_fields`) and `strict_core_trees` (`polish_raw_builtins` and
  `propagate_unproven_callees`). Cosmetic-only post-passes (`lint_spellings`, `polish`
  renames/cells/discards, `flag_methods`, `loop_allows`, `allow_kept_negations`, and
  `format_v2_source`) preserve `iff_bytes`, `checks`, and `style` in strict mode and run
  once at the end via `finish_finalize_lift` on the winning candidate.
- **Acceptance criterion (`is_report_improvement`).** Candidate and baseline are compared
  on their exact finalized `DecompiledTree` reports. A trial is accepted only if:
  1. no non-omitted tree becomes omitted or `Different`;
  2. no non-omitted tree regresses in `verdict_rank` (`Identical` > `Equivalent` >
     `Inconclusive`/`NotChecked` > `Different`/`Omitted`), catching `Equivalent ->
     Inconclusive` even for settled resource/lookup gaps outside the ladder's `unproven`
     list; and
  3. whole-object `report_cost` — `(omitted, different, unproven, raw_trees, raw_stmts,
     not_identical)` — strictly decreases lexicographically.

## 2. Non-aliasing write havoc for opaque `Expression` stores

**Problem.** In `verify/live.rs`, every opaque `Expression` store (`Loc::Opaque`, such as
`stack.attr[6] flag_clear temp[0]`) called `Explorer::havoc_shared`, clearing the entire
tracked cell store (`Cell::Temp(_)` and `Cell::Attr(_)`). A literal-bounded loop whose
counter lives in `temp[0]` (for example `temp[0] := 9; loop { stack.attr[6] flag_clear
temp[0]; if !inc_lt(&mut temp[0], 17) { break; } }`) lost `temp[0]`'s concrete value on
every iteration, turning an 8-iteration loop into an unbounded symbolic loop that hit
`max_steps` (2,048 instructions).

**Fix (`Explorer::havoc_after_write`).** Audit every memory scope in
`sims-vm/src/memory.rs` (`resolve` and `store`) and `sims-vm/src/primitives/expression.rs`:

- `Cell::Temp(_)` (`me.temps[0..8]`) can never be modified by an `Expression` write to
  stack attributes (`1`, `22`), object data (`3`, `4`), `stack_obj` (`10`), advertisements
  (`12`, `28`, `29`), motives (`14`, `15`, `17`), person data (`18`, `19`, `30`, `31`),
  dynamic sprites (`27`), or type attributes (`36`, `37`). None of these scopes alias
  `Object::temps` or invoke callbacks.
- `Cell::Attr(_)` (`me.attributes`) can never be modified by those same scopes excluding
  `1` and `22` (which alias `my.attr` when `stack_obj == me`), nor by temp scopes (`11`,
  `13`).
- `Global` (`6`, where global 3 invokes `PLACED` in co-op mode), `Neighbor` (`24`), and
  any unlisted scope retain full `havoc_shared`.
- Before advancing `state.epoch = state.prefix`, entries equal to the previous epoch's
  symbolic value (`SymKey::Cell(old_epoch, cell)`) are dropped so untouched cells never
  carry stale epoch symbols across the write. `state.scratch` still resets to
  `Scratch::Inherited` and `SymKey::StackObject(state.epoch)` is still invalidated.

**Finding on the clothing-rack callee (tree 4141) and caller (tree 4134).** With
`havoc_after_write`, direct path exploration finishes tree 4141 completely without hitting
the 2,048-instruction limit (proving behavioral equivalence directly in 128 paths / 262
steps, and returning the true strict verdict rather than a step-cap timeout). Tree 4141
remains `RawLabeled` in strict mode for an unrelated structural reason: the original has
two distinct `stack.attr[6] += local[0]` exit nodes (14 nodes total), while v2 merges them
into one (13 nodes) unless `keep_layout` is tried *after* `copy_tails` (currently
`layout_tried` is once per `(id, level)` before `copy_tails`). Moreover, even in
behavioral mode where tree 4141 already lifts idiomatically with 0 raw statements, caller
tree 4134's `if dialog(kind: 6, ..)` stays raw because tree 4134 runs in object context
while tree 4141 reads `sim.suit` (`my.person[8]`) and runs in Sim context. That is a
context/layout issue rather than a verifier loop limit, so we leave it out of scope here.

## Measurements

**Byte identity.** All 2,382 v2.8 lifts (`cache/track9/lift-v2-8-final-{beh,strict}`) build
the same bytes with this change and with `main` (`fa82c5837`). The open pack builds the same
bytes too.

**Relift.** All 1,191 objects of the v2.8 lift set, relifted from the installed game in both
strict (279.8 s, 12 workers, 0 errors) and behavioral (156.0 s, 0 errors) modes. Every
verification check holds: **0 `DIFFERENT`**, 0 verdict regressions, and identical counts of
`Identical` (4,808 strict / 1,153 behavioral), `Equivalent` (2,738 / 6,393), `Inconclusive`
(18,659 / 18,659), and `Omitted` (1 / 1) trees.

| Metric | pre-#573 (`ac3eb4e34`) | #573 (`fa82c5837`) | this change |
|---|---:|---:|---:|
| strict raw statements | 27,144 | 17,011 | **16,757** |
| strict raw trees | 1,166 | 1,165 | **1,164** |
| strict idiomatic trees | 25,039 | 25,040 | **25,041** |
| behavioral raw statements | 3,008 | 2,996 | **2,987** |
| behavioral raw trees | 4 | 4 | **4** |

- **Strict vs pre-#573:** 948 objects have fewer raw statements, 243 are unchanged, and **0
  are worse** (-10,387 raw statements, -2 raw trees overall).
- **All 16 #573 regressions eliminated:** Across those 16 objects, total strict raw
  statements go `269 -> 393 (#573) -> 220` (0 worse than pre-#573, and 11 strictly better
  than pre-#573). The three largest #573 regressions go `29 -> 97 -> 14`, `16 -> 42 -> 13`,
  and `35 -> 44 -> 31`.
- **Strict vs #573:** 73 objects improve, 1,114 are unchanged, and 4 have more raw
  statements than #573 while still improving substantially over pre-#573 (`531 -> 420 -> 514`
  on a 189-tree social object where the trial budget caps exploration, and three 51-tree
  appliance variants at `99 -> 85 -> 87` / `101 -> 87 -> 89`). Net change vs #573 is
  **-254 strict raw statements** and **-1 raw tree**.
- **Behavioral:** -9 raw statements vs #573 (-21 vs pre-#573), with 1 additional object
  improving (due to `havoc_after_write` resolving its loop without falling back) and 0
  objects worse.
