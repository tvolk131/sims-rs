# `sims-antics`: `std::{sim, time, rel, rng}` and Shared `std` Idiom Lints

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Four new plain `.antics` standard-library modules, registered like the other seven:
    `crates/sims-antics/src/v2/std/{sim,time,rel,rng}.antics`,
    `crates/sims-antics/src/v2/loader.rs` (`STD_MODULES`, `std_module_source`),
    `crates/sims-antics/src/v2/decompile.rs` (reserved tree names).
  - Inlining a `std` predicate on `me`, a Sim handle or `stack_obj` in place (so
    `is_child(stack_obj)` builds the one compare node the inline test does):
    `crates/sims-antics/src/v2/lower/inline.rs`, `crates/sims-antics/src/v2/lower/specialize.rs`.
  - Three idiom lints with `MachineApplicable` fixes (`prefer_std_sim`, `prefer_std_time`,
    `prefer_std_rng`), merging of a new `use` into a same-module one, and
    `lint_v2_behavioral_idioms`: `crates/sims-antics/src/v2/lint.rs`.
  - The lifter applies them through the same lint code, with no second copy of the patterns:
    `crates/sims-antics/src/v2/decompile.rs` (`lint_spellings`, `std_rng_idioms`,
    `unpin_tree_locals`).
  - Tests: `crates/sims-antics/tests/integration/v2_19_std_expansion_and_idiom_lints.rs`.
- **Track:** Track 8 `.antics` v2 language, `std` and lifter.
- **Builds on:**
  [`20261201-antics-explicit-bool-and-init-strictness.md`](20261201-antics-explicit-bool-and-init-strictness.md)
  (#651),
  [`20261201-antics-builders-and-mut-out-params.md`](20261201-antics-builders-and-mut-out-params.md)
  (`std::prelude`),
  [`20261201-antics-structured-autofix-and-lint-fix.md`](20261201-antics-structured-autofix-and-lint-fix.md)
  (`lint --fix`), and
  [`20261125-antics-v2-typed-std.md`](20261125-antics-v2-typed-std.md).

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

The standard library gains four modules of ordinary `.antics` code. They have no compiler
special cases: each `pub fn` is inlined at its call site like any other and builds the nodes
its body spells.

Three lints spell the matching low-level tests as calls to these modules. `lint` reports
them, `lint --fix` applies them, and the lifter uses the same lint code to spell its output.

## 2. The modules

| Module | Items | Bytes |
| --- | --- | --- |
| `std::sim` | `is_child`, `is_adult` (age, person data 58, below or at least 18); `is_pet` (kind, person data 65, above 1); `is_person` (definition word 9 is `ObjectType::Person`); `is_visitor` / `is_resident` (visitor kind, person data 32, above 0 / 0); `is_hidden` (`ObjectFlags::Hidden`) | One compare node each. `stack_obj` is read in place. So is `me` or a Sim handle, wherever every field the helper reads means the same on a Sim as on an object (not `kind` or `object_type`, which a Sim handle does not name). `self` and any other handle are copied first, as every foreign handle is: `self.<field>` names the object's states, not the person words. Only `std` helpers read a handle in place this way. A user's helper resolves its names exactly as before (for example, a parameter named like a BCON table, or a field borrowed through the parameter). |
| `std::time` | `TICKS_PER_MINUTE` (30) and `TICKS_PER_HOUR` (1800); `is_day` / `is_dusk` / `is_night` / `is_dawn` (`world.time_of_day` is 0 / 1 / 2 / 3); `is_between_hours(start, end)` (`world.hour` from `start` to `end`, both included); `sleep_minutes(m)` and `sleep_hours(h)` | A tick is two game seconds (`sims-vm` `tick.rs`). Each predicate is one compare node, and `is_between_hours` is two. A sleep is a multiply into a local followed by one Idle node. The product wraps as an `i16`, so more than 1092 minutes or 18 hours wraps. A wrapping hour range holds no hour; the doc comment shows how to negate one. |
| `std::rel` | `daily()`, `lifetime()` (`me` toward `stack_obj`); `daily_to_me()`, `lifetime_to_me()`; `adjust_mutual(delta)` and `adjust_mutual_lifetime(delta)` (both directions, `me`'s first); `is_friend(threshold)` (each direction has a row whose daily value is at least `threshold`) | One Relationship node per read or write. The VM does not clamp, so sums wrap as `i16`s. A plain read or write of a missing row creates it (zeros) first, so `daily()` and the others read 0 there. `is_friend` reads with `try_get` (flag 1), `me`'s direction first: a missing row is no friend, and nothing is created, as in the engine's own friend count. |
| `std::rng` | `next(n)`, `range(lo, hi)`, `one_in(n)`, `coin_flip()`, `jitter(base, spread)` | One Random Number node per draw, into a local of the helper's own, in call order. As a condition, `one_in(n)` (and `std::math::chance_percent`) is the draw plus one compare, the bytes of a hand-written draw into a fresh local that is tested at once. |

The other modules (`std::{motives, flags, math, budget, prelude}`) get no additions. The
corpus survey found no new idiom common enough to justify one. The percent-roll predicate
already exists as `std::math::chance_percent`, and the rng lint uses it.

## 3. The lints

All three are `Warning` with a `MachineApplicable` fix. They add their `use std::<module>::<name>;`
import, merged into an existing plain import of the same module (`use std::sim::{is_child,
is_pet};`) and never duplicated. A file that is fixed once reports nothing a second time.

- **Imports:** Existing `use` lines keep their order, because the loader binds imports in
  order: a glob skips a name an earlier line bound, and a later explicit import of a name a
  glob bound is a duplicate. A new name is merged into the module's first plain import in
  place, and other new lines go after the block. `lint`'s byte trials insert imports the same
  way as the exported fix (`apply_fix_plan_raw`), so a proposed fix is exactly the text that
  was built.
- **Names that shadow a helper:** The file's own functions, trees and templates' members take a
  bare call before any import. A helper so named is never proposed, even where its `std`
  import is present.
- **`prefer_std_sim` and `prefer_std_time`:** Byte-identical (`SameBytes`), proposed by plain
  `lint`, and applied by `lint --fix` and by both lift modes.
  - **Matches:** age `< 18` / `>= 18`, kind `> 1`, object type `== 2`, visitor kind `> 0` /
    `== 0`, and time of day `== 0..=3`. The handle must be the running Sim (`me`, unless `me` is
    rebound or BCON-typed), a `Sim` parameter, or `stack_obj`. A parent `!(...)` becomes
    `!helper(..)`.
  - **No rewrite** when the helper's name is taken: by a member, a binding, a constant, a
    template, a non-`std` import, or another glob that provides it. A `raw { }` block is never
    rewritten.
- **`prefer_std_rng`:** Builds different bytes, so plain `lint` never reports it.
  - `lint_v2_behavioral_idioms` returns it with a `MaybeIncorrect` fix: a candidate, which only
    a behavioral lift (`lift --v2 --behavioral`) applies, where its proof holds. The shape
    check cannot see frame words read through a helper the body calls; the proof can.
  - **Shape:** `let c: i16;`, then `random(&mut c, R)[?];` with the `if` on the next line. The
    `if` tests `c == 0` / `c != 0` / `!(c == 0)` (giving `one_in(R)`, `coin_flip()` for 2, and
    their negations), or `c < p` / `c >= p` with `R == 100` (giving `chance_percent(p)`). The
    helper reads `p` before the draw, so `p` must be a literal, a plain name or `self.<state>`,
    which can neither fault nor draw.
  - **Nothing else reads the cell:** every other mention must be a write (`c = ..`, or another
    draw), so the drawn value is dead after the test on every path and around any loop. A body
    with a `raw { }` block, or one that names `local[N]` (which may alias the cell's frame
    word), is skipped.
  - **The `let`** goes with the draw when nothing else names the cell. A `#[slot(N)]` local
    keeps its `let`, so it is rewritten only where the body names it elsewhere.

### Why the rng rule is behavioral and local-only

`one_in(n)` draws into a fresh local of the helper's own. The original wrote another frame
word, or a temp.

- **Frame words:** The behavioral verifier does not compare frame storage, so a dead local
  draw is provably the same run.
- **Temps:** Temps are observed at every primitive event, because a caller or callback may read
  them. A draw into a temp is therefore never dead to the checker. Rewriting temps made every
  candidate `Inconclusive` in the pilot, so the rule leaves temps alone.

The lifter keeps a rewrite only where the tree's check proves it.

- **Steps:**
  - Group the fixes by tree.
  - Drop the tree's `locals = N` pin, since the helper's local is one more than the tree
    declares.
  - Bisect each tree's fixes within the same build budget as `flip_negations` (12 builds).
  - Keep a tree only if it is still `Equivalent` or `Identical`. A tree reported `Identical`
    keeps a rewrite only if it stays `Identical`.
  - Keep the whole pass only if no lint count rises and the final check of every tree equals
    the check before the pass.
- **Inconclusive candidates:** The Random Number primitive also sets the scratch-pointer state
  (`primitives/random.rs`), so some candidates stay `Inconclusive` and are left as written.

### Why there is no `std::rel` lint

*Superseded by [`20261202-antics-purity-pass-and-std-followups.md`](20261202-antics-purity-pass-and-std-followups.md): its `try_*` helpers and the `prefer_std_rel` lint.*

Out of the context of the rest of a tree, none of the 2,099 `Rel::` uses in the strict lifts is
a safe rewrite.

- **Reads into temps:** The reads go through temps, as in `Rel::to_me().get(&mut temp[N])`, and
  temps are observed, as described above.
- **`try_get` reads:** Most reads are `try_get`, whose false branch (no row) the helpers hide.
- **Raw blocks:** 442 of the Relationship calls are in `raw { }` blocks with explicit
  transitions.

The rel helpers are for new code.

### Handles not covered

*Superseded by [`20261202-antics-purity-pass-and-std-followups.md`](20261202-antics-purity-pass-and-std-followups.md): `prefer_std_sim` on `stack_obj.neighbor` and on local, loop and Sim-binding handles.*

The predicate lints match only the handles they can prove are read in place. A neighbor or
other foreign handle reads through the cursor, so its rewrite is not byte-identical.
`neighbor.age < 18` and similar tests on such handles stay as written. The survey counted 29
`neighbor` and 9 other local-handle sites.

## 4. Metrics: v46 compared with v45 (1,191 objects)

All lifts use the `cd-complete-collection` install.

| | v45 | v46 |
| --- | --- | --- |
| Strict lift | 1191/1191, 0 failed: 4807 identical, 2739 equivalent, 18659 inconclusive, 1 omitted, 0 different | the same |
| Behavioral lift | 1191/1191, 0 failed: 1153 identical, 6393 equivalent, 18659 inconclusive, 1 omitted, 0 different | the same |
| `raw { }` blocks (strict / beh) | 13190 / 2687 | 13190 / 2687, no file up |
| Lint, strict (today's linter on both) | 897 (`prefer_std_sim` 549, `prefer_std_time` 61, other 287) | 287 (0 `prefer_std_*`), 0 errors, no file up |
| Lint, beh (today's linter on both) | 723 (`prefer_std_sim` 583, `prefer_std_time` 77, other 63) | 65 (0 `prefer_std_*`), 0 errors, no file up against the committed baseline |
| `fmt --check` / standalone `check` | 1191 / 1191 | 1191 / 1191 |

`std` call sites in v46:

- **Strict:** 610 in total.
  - `std::sim`, imported by 246 files: `is_person` 208, `is_child` 193, `is_adult` 80,
    `is_visitor` 42, `is_pet` 26.
  - `std::time`, imported by 42 files: `is_day` 40, `is_night` 15, `is_dusk` 6.
- **Behavioral:** 700 in total.
  - `std::sim`, imported by 253 files: `is_child` 231, `is_person` 206, `is_adult` 82,
    `is_visitor` 42, `is_pet` 26.
  - `std::time`, imported by 42 files: `is_day` 56, `is_night` 15, `is_dusk` 6.
  - `std::rng`, imported by 30 files: `coin_flip` 24, `one_in` 12. These are the draws whose
    trees still prove after the rewrite; `chance_percent` is 0.

Every `prefer_std_*` finding that today's linter makes on v45 is taken up in v46.

Notes on the comparison:

- **Two more behavioral findings:** Both are `prefer_method_syntax` in one file. The lines read
  the same in v45, where `lint`'s per-file trial budget ran out on the `prefer_std_*` findings
  before it reached them. The committed v45 baseline counts them too.
- **`unused_decl`:** The committed v45 lint baseline (`verify_*_lint.json`) also counts 698
  `unused_decl` findings in strict (844 in beh). Today's linter reports none on the v45 files either, so
  that difference comes from the linter, not the lift.
- **open-pack:** 7/7. `build` gives 65/65 files SHA-256-identical to the v41 baseline, and
  `check`, `fmt --check`, `lint --deny-warnings` (0), `lint --fix --dry-run` (0), `verify` and
  `test` (156/156) all pass.

## 5. What would reopen this

- **Temps:** A verifier that can prove a temp dead past a primitive (no caller or callback reads
  it) would let `prefer_std_rng` take temp draws, which are most of the corpus's draws.
- **Foreign handles:** Reading them in place without the cursor copy would let the predicate
  lints cover `neighbor` and local handles.
- **`std::rel`:** A `try_get` form in `std::rel` (`Option<i16>`) could make the relationship
  reads in lifted code a lint target.

## 6. Review notes

Two cross-model review rounds (GPT-6.2 Sol, high effort). Every P0 and P1 was fixed and has a
regression test in `v2_19_std_expansion_and_idiom_lints.rs`.

- **Round 1:**
  - **P0:** `std::sim` on `self` read a same-named state.
  - **P1:** The Sim-handle binding broke `is_person(sim)` and user helpers.
  - **P1:** The rng lint accepted a draw still live on one path, or read through `local[N]`.
  - **P1:** An existing import let a member of the same name through.
  - **P1:** Import sorting could reorder globs, and trials inserted imports differently from
    the exported fix.
  - **P1:** `is_friend` made missing rows.
- **Round 2:**
  - **P1:** In-place handle reads changed name resolution in user helpers (BCON-named
    parameters, borrowed fields): now `std`-only.
  - **P1:** `is_child(self)` failed to build without a clashing state: `self` is always
    copied for `std`.
  - **P1:** The rng fix claimed `MachineApplicable`: it is now `MaybeIncorrect`, with
    threshold operands restricted.
- **Open (P2), resolved in [`20261202-antics-purity-pass-and-std-followups.md`](20261202-antics-purity-pass-and-std-followups.md)** (`is_child_native`, `is_adult_native`): The `std::sim` age predicates are the single threshold compares lifted code
  spells (`age < 18`, `age >= 18`). They are not the VM's own classifications:
  - autonomy leaves age 0 out of children (`sims-vm` `autonomy.rs`);
  - travel counts an age-0 human as an adult (`travel/eligibility.rs`).

  A Sim with age word 0 is therefore `is_child` here. The doc comments name the threshold.
  Helpers that match the VM classifications would be different code (two compares), and the
  byte-identical lint could not spell existing compares with them, so they are left for a
  later need.
