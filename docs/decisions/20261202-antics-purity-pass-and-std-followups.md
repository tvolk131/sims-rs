# `sims-antics`: Purity Lints and `std` Idiom Follow-Ups

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Two purity lints, `direct_temp_access` and `raw_stack_obj`, with allow-directive support:
    `crates/sims-antics/src/v2/lint.rs`.
  - `std::rel` non-creating reads (`try_daily`, `try_lifetime`, `try_daily_to_me`,
    `try_lifetime_to_me`), their definite-init semantics and the `prefer_std_rel` lint:
    `crates/sims-antics/src/v2/std/rel.antics`, `crates/sims-antics/src/v2/lint.rs`,
    `crates/sims-antics/src/v2/lower/{env,mod}.rs`.
  - `prefer_std_sim` on the stack object's neighbor record and on local, loop and Sim handles:
    `crates/sims-antics/src/v2/lint.rs`, `crates/sims-antics/src/v2/lower/inline.rs`.
  - `prefer_std_rng` on draws into temps: `crates/sims-antics/src/v2/lint.rs`.
  - The age-0 classification helpers `is_child_native` and `is_adult_native`:
    `crates/sims-antics/src/v2/std/sim.antics`.
  - The lifter's lint-count gates leave the purity rules out, and the lifter spells
    `prefer_std_rel`: `crates/sims-antics/src/v2/decompile.rs`.
  - Tests: `crates/sims-antics/tests/integration/v2_20_purity_pass_and_std_followups.rs`.
- **Track:** Track 8 `.antics` v2 language, `std` and lifter.
- **Builds on:**
  [`20261202-antics-std-expansion-and-idiom-lints.md`](20261202-antics-std-expansion-and-idiom-lints.md)
  (#663). This record supersedes that one's "Why there is no `std::rel` lint" and "Handles not
  covered" sections, and its open age-0 P2.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

- **Purity:** Hand-written code should name objects and scratch values through the typed
  surface: handles, locals and `std` helpers. Two advisory lints report the raw VM registers
  outside `raw { }`.
- **`std::rel`:** It gains non-creating reads that return whether the row exists. A lint spells
  the matching `Rel::` chains with them.
- **`prefer_std_sim`:** It now reaches the handles the predicates can read in place.
- **`prefer_std_rng`:** It offers temp draws to the checker.
- **Age 0:** It gets explicit helpers for the engine's own classification, and the
  tree-spelled ones stay as they are.

## 2. Purity lints

| Rule | Reports | Fix |
| --- | --- | --- |
| `direct_temp_access` | Each `temp[N]` (or bare `temp`) named outside `raw { }`, as read or written | None (advisory) |
| `raw_stack_obj` | Each `stack_obj` named outside `raw { }`: a cursor write (`stack_obj := x`, a `&mut stack_obj` argument) or a read through it (`stack_obj.age`, `is_child(stack_obj)`) | None (advisory) |

- **Spans:** The span is the register name itself (`temp`, `stack_obj`), not the statement.
  The message names the place (`temp[3]`) and says whether it is read or written. The help
  names the typed alternative (a local, an out-parameter, a handle binding, a `std` helper) or
  `raw { }`.
- **Not reported:**
  - A `raw { }` block, which the walk never enters.
  - Code inlined from `std::*`: a `std` helper that uses a temp internally reports nothing at
    the caller. Only the caller's own argument text is checked. A user helper's temp is
    reported at its own line in the helper.
  - A name bound by `let temp`, which hides the register.
- **Allow directives:** `// antics-lint: allow(direct_temp_access)` silences the rule on the
  next line. `//! antics-lint: allow(direct_temp_access, raw_stack_obj)` at file level silences
  it for the file. Both use the same mechanism as every other rule.
- **Lifter:** Lifted code keeps an original's temps and cursor moves wherever no typed form is
  proven, so the purity rules are reported but never gate a lift. The lifter's spelling passes
  (`lint_spellings`, the lint-count checks of `flip_negations`, `std_rng_idioms` and the
  per-file gate) filter them out before comparing counts. This record gives the purity counts
  as a separate figure and measures existing-lint deltas without them.
- **open-pack:** It names no `temp` or `stack_obj` outside `raw { }`. `lint --deny-warnings`
  stays at 0 without new allow directives.

## 3. `std::rel` try helpers and `prefer_std_rel`

| Helper | Chain it inlines |
| --- | --- |
| `try_daily(&mut v)` | `Rel::from_me().try_get(&mut *v)` |
| `try_lifetime(&mut v)` | `Rel::from_me().column(RelColumn::Lifetime).try_get(&mut *v)` |
| `try_daily_to_me(&mut v)` | `Rel::to_me().try_get(&mut *v)` |
| `try_lifetime_to_me(&mut v)` | `Rel::to_me().column(RelColumn::Lifetime).try_get(&mut *v)` |

Each is one Relationship node with flag 1, the same bytes as the chain.

- **Definite init:** A call that surely names the `std` helper writes its `&mut` argument
  only on the true branch and never reads it, as `try_get` does. A call surely names the
  helper when it is imported from `std::rel` unaliased (or by a `std::rel` glob) and no
  declaration, user-module glob or other import provides the same name. So
  `if try_daily(&mut v) { use(v) }` checks, and a read of `v` after an unguarded call is an
  error. A user function of the same name gets no such treatment: it is an ordinary call.
- **The lint:** `prefer_std_rel` matches `Rel::from_me()` / `Rel::to_me()`, optionally with
  `.column(0 | 1 | RelColumn::Daily | RelColumn::Lifetime)`, ending in `.try_get(&mut X)`.
  It rewrites the chain to the helper call with the argument text unchanged, and adds or
  merges the `use std::rel::...` import. `MachineApplicable`: each trial must build the same
  bytes.
- **Not matched:**
  - `get()`, which creates a missing row;
  - `neighborhood()` and other constructors, type arguments, and non-constant columns;
  - a shadowed helper name.
- **Why this reverses the #663 decision:** #663 found no safe rewrite because the reads go
  into temps and are mostly `try_get`. A `try_get` helper keeps the false branch, and taking
  the `&mut` argument text as written means temps stay temps. The rewrite is a spelling with
  identical bytes, not a dataflow change.

## 4. `prefer_std_sim` on more handles

#663 matched only `me`, `stack_obj` and Sim handles. Two more forms now inline in place and
build the bytes of the hand-written test.

- **Neighbor record:** `stack_obj.neighbor.age < 18` is `is_child(stack_obj.neighbor)`.
  - The in-place binding takes `stack_obj.neighbor` only when every use of the parameter in
    the helper's body is a field that has a neighbor cell (`age` for the age helpers).
  - `is_hidden(stack_obj.neighbor)` has no neighbor word, so it is a build error, not a cursor
    copy.
  - The lint matches only an unbound `stack_obj`.
- **Local, loop and Sim-binding handles:** `for o in ..` and `if let Some(o) = ..` handles are
  matched. Their predicate already builds the same cursor copy the hand-written test builds.

## 5. `prefer_std_rng` on temps

A draw into `temp[N]` that the code in view leaves unread after the test is now a candidate.
As before, the lifter keeps a rewrite only where the tree's check proves it.

- **Corpus:** There are 1,001 temp draw-then-test shapes in 294 behavioral files.
  - In a 42-file sample, the rule proposed 104 temp candidates, and the checker kept none.
  - The reasons were 99 checker path or loop limits, 15 temps observed at final live-out (TTAB
    and callback trees pin every temp), and 1 temp read by a callee.
  - The full v47 lift keeps no temp rewrite.
- **Why the checker cannot prove these:** The behavioral verifier observes temps at faults (all
  8), at primitives with temp read masks, at calls, and at the tree's live-out. That model is
  sound, since callers and callbacks can read temps. No sound narrower model was found:
  - TTAB and callback trees have unknown readers;
  - faults expose every temp;
  - the cut-point bisimulation runs out of budget on the loop bodies most draws sit in.
- **Outcome:** The rule stays a `MaybeIncorrect` suggestion for hand-written code, where an
  author knows the temp is dead.

## 6. Age 0

The engine's own code treats an age word of 0 (never set) as an adult. This covers the
interaction menu and autonomy (`sims-vm` `autonomy.rs`, native checks 0x458443 to 0x45848a) and
travel (`travel/eligibility.rs`, 0x459d23). The trees' own compares treat 0 as a child.

- **Kept as written:** `is_child` and `is_adult` stay the trees' single compares, so the
  byte-identical lint can spell them.
- **New helpers:** `is_child_native` (`age != 0 && age < 18`) and `is_adult_native`
  (`age == 0 || age >= 18`) match the engine. The doc comments of both pairs name the
  difference.
- **VM regression spec:** A `.antics` test runs all four helpers on ages 0, 1, 17, 18 and 40
  through `sims-antics test`. Age 0 is `is_child` true, `is_child_native` false, `is_adult`
  false and `is_adult_native` true.
- **No lint:** The corpus spells the native form (`!(x.age == 0) && x.age < 18`) at only 1
  site per mode, too few for one.

## 7. Metrics: v47 compared with v46 (1,191 objects)

All lifts use the `cd-complete-collection` install. Lint counts compare each version's linter
on its own output, with the purity rules excluded.

| | v46 | v47 |
| --- | --- | --- |
| Strict lift | 1191/1191, 0 failed: 4807 identical, 2739 equivalent, 18659 inconclusive, 1 omitted, 0 different | the same |
| Behavioral lift | 1191/1191, 0 failed: 1153 identical, 6393 equivalent, 18659 inconclusive, 1 omitted, 0 different | the same |
| `raw { }` blocks (strict / beh) | 13190 / 2687 | 13190 / 2687, no file up |
| Lint, strict (existing rules) | 287 | 286 (`prefer_if_let` 5 → 4), 0 errors, no file up |
| Lint, beh (existing rules) | 65 | 65, no per-rule change, 0 errors, no file up |
| Pending on today's linter | `prefer_std_rel` 402 strict / 496 beh, `prefer_std_sim` 24 / 29 | 0 / 0 |
| `fmt --check` / standalone `check` | 1191 / 1191 | 1191 / 1191 |

Purity counts are the same in v46 and v47. Lifts keep every temp and cursor move they found.

| | `direct_temp_access` | `raw_stack_obj` |
| --- | --- | --- |
| Strict | 27,028 (9,533 read, 17,495 written) | 74,603 (51,902 read, 22,701 written) |
| Behavioral | 32,199 (10,780 read, 21,419 written) | 98,188 (69,169 read, 29,019 written) |

`std` call sites in v47:

- **Strict:** 610 → 1,036.
  - `std::rel`, imported by 194 files: `try_daily` 136, `try_daily_to_me` 189, `try_lifetime`
    30, `try_lifetime_to_me` 47.
  - `std::sim`, imported by 260 files: `is_child` 193 → 217 (24 neighbor sites); the others
    are unchanged.
- **Behavioral:** 700 → 1,226.
  - `std::rel`, imported by 207 files: `try_daily` 150, `try_daily_to_me` 201, `try_lifetime`
    98, `try_lifetime_to_me` 47.
  - `std::sim`, imported by 267 files: `is_child` 231 → 260 (29 neighbor sites); the others
    are unchanged.
  - `std::math`: `chance_percent` 0 → 1. One file's `random(100) < 20` is now
    `chance_percent(20)`. The built bytes are identical (same SHA-256).
- **Files changed:** 207 strict and 219 behavioral.

Notes on the comparison:

- **Strict `prefer_if_let`, 5 → 4:** Today's linter reports 4 on the v46 files too, so the
  difference comes from the linter, not the lift.
- **Left as written:**
  - **Behavioral:** 7 `p.age < 18` and 2 `p.kind > 1` sit in compound `&&` loop conditions,
    where the byte trial refuses the rewrite. One `sim.age >= 18` and one `sim.age < 18` are
    also left.
  - **Strict:** 5 `stack_obj.neighbor.age < 18`, 4 `sim.age < 18` and 1 `stack_obj.age >= 18`
    are left.
  - The compound conditions are byte-trial refusals; the rest are left where the lifter's
    trial or check did not keep the rewrite.
- **Corpus `lint --fix --dry-run`:** On v47 it is idempotent apart from one
  `collapsible_else_if` that v46 also has with the v46 binary.
- **open-pack:** 7/7. `build` gives 65/65 files SHA-256-identical to
  `cache/track8/v41/pack-final`, and `check`, `fmt --check`, `lint --deny-warnings` (0),
  `lint --fix --dry-run` (0), `verify` and `test` (156/156) all pass. open-pack has no temp,
  cursor, `Rel` or age candidates, so no file changed.

## 8. What would reopen this

- **Temps:** A verifier that knows a tree's readers (no TTAB or callback entry, no fault path
  past the draw) could prove temp draws dead and let the lifter keep temp `prefer_std_rng`
  rewrites.
- **Compound conditions:** A per-operand byte trial would let `prefer_std_sim` take the
  `&&`-chained loop tests.
- **Purity in lifts:** Typed spellings for the cursor moves of `for`/`if let` searches (a
  lifter pass that binds `stack_obj` to a handle across a whole search loop) would start
  bringing the `raw_stack_obj` count down.

## 9. Review notes

Pending.
