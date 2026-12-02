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

Each is one Relationship node with flag 1, the same bytes as the chain, for any out place the
helper can borrow. An out place the chain writes but a `&mut` parameter cannot borrow
(`&mut stack_obj.type_attr[0]`) keeps the chain. The lint's byte trial refuses it.

- **Definite init:** A call to the `std` helper writes its `&mut` argument only on the true
  branch and never reads it, as `try_get` does. So `if try_daily(&mut v) { use(v) }` checks,
  and a read of `v` after an unguarded call is an error. Anything else is an ordinary call,
  whose `&mut` argument must be set first.
  - **Compiler:** It resolves the call as lowering does. It is the helper only when it
    resolves to the built-in declaration itself and the name at the call is that function's
    own. A module named `std::rel` that a resolver supplies in its place, or a root source of
    that name, declares ordinary functions.
  - **`lint`:** It cannot resolve modules, so it asks the same of the file's imports and of
    the body's scope.
    - The name must be imported from `std::rel` by name, unaliased, or by a `std::rel`
      glob, and no other named import may bring it.
    - A user module's glob drops only the names the `std::rel` glob brought, since a named
      import wins over a glob in the compiler's scopes too.
    - No function or tree in the body's scope may take the name first: the file's
      functions, the object's members, and the members of the template it extends (another
      file's, in a pack). A template the linted files do not declare may bring any name.
- **`RelColumn`:** The lint reads `RelColumn::Daily` and `::Lifetime` as columns only when
  `RelColumn` is surely `std::engine`'s. A file's own `RelColumn` names other columns, so its
  chains are no candidates, and they cannot use up the file's trial builds.
  - **Aliases:** An alias is an ordinary call to both: `use std::rel::try_daily as td`, and
    `use std::rel::try_lifetime as try_daily`, whose call names another helper.
  - **`unused_decl`:** A local only a helper writes is unused, as it is under the chain.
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
- **Local, loop and Sim-binding handles:** `let`, `for o in ..` and `if let Some(o) = ..`
  handles are matched. Their predicate already builds the same cursor copy the hand-written test builds.

## 5. `prefer_std_rng` on temps

A draw into `temp[N]` is now a candidate when the statements after the test, in its own block,
write the temp before any statement reads it. Enclosing blocks, loop back edges, callers,
callees and primitives are left to the checker. As before, the lifter keeps a rewrite only where
the tree's check proves it.

- **Corpus:** There are 1,001 temp draw-then-test shapes in 294 behavioral files.
  - In a 42-file sample, the rule proposed 104 temp candidates, and the checker kept none.
  - The logged blockers (a candidate can log more than one) were 99 checker path or loop
    limits, 15 temps observed at final live-out (TTAB and callback trees pin every temp) and
    1 temp read by a callee.
  - The full v47 lift keeps no temp rewrite.
- **Why the checker cannot prove these:** The behavioral verifier observes temps at faults (all
  8), at primitives with temp read masks, at calls, and at the tree's live-out. That model is
  sound, since callers and callbacks can read temps. No sound narrower model was found:
  - TTAB and callback trees have unknown readers;
  - faults expose every temp;
  - the cut-point bisimulation runs out of budget on the loop bodies most draws sit in.
- **Outcome:** The rule stays as in #663: offered only to behavioral lifts, through
  `lint_v2_behavioral_idioms`, and never reported by `lint`. The temp candidates are kept so
  that a checker able to prove them (see section 8) takes them without a lint change.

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

All lifts use the `cd-complete-collection` install. The figures are from the final binary, after
both review rounds. Lint counts leave the purity rules out.

| | v46 | v47 |
| --- | --- | --- |
| Strict lift | 1191/1191, 0 failed: 4807 identical, 2739 equivalent, 18659 inconclusive, 1 omitted, 0 different | the same |
| Behavioral lift | 1191/1191, 0 failed: 1153 identical, 6393 equivalent, 18659 inconclusive, 1 omitted, 0 different | the same |
| `raw { }` blocks (strict / beh) | 13190 / 2687 | 13190 / 2687, no file up |
| Lint, strict (existing rules, each version's linter) | 287 | 287, no per-rule change, 0 errors, no file up |
| Lint, beh (existing rules, each version's linter) | 65 | 65, no per-rule change, 0 errors, no file up |
| Pending on today's linter (strict / beh) | `prefer_std_rel` 371 / 411, `prefer_std_sim` 24 / 29 | 0 / 0 |
| `lint --fix --dry-run` fixes (strict / beh) | 616 / 72 | 616 / 74 |
| `fmt --check` / standalone `check` | 1191 / 1191 | 1191 / 1191 |

Purity counts are the same in v46 and v47. Lifts keep every temp and cursor move they found.

| | `direct_temp_access` | `raw_stack_obj` |
| --- | --- | --- |
| Strict | 27,028 (9,533 read, 17,495 written) | 74,603 (51,902 read, 22,701 written) |
| Behavioral | 32,199 (10,780 read, 21,419 written) | 98,188 (69,169 read, 29,019 written) |

`std` call sites in v47:

- **Strict:** 610 → 1,025.
  - `std::rel`, imported by 190 files: `try_daily` 130, `try_daily_to_me` 189, `try_lifetime`
    27, `try_lifetime_to_me` 45.
  - `std::sim`, imported by 260 files: `is_child` 193 → 217 (24 neighbor sites); the others
    are unchanged.
- **Behavioral:** 700 → 1,181.
  - `std::rel`, imported by 203 files: `try_daily` 147, `try_daily_to_me` 178, `try_lifetime`
    89, `try_lifetime_to_me` 37.
  - `std::sim`, imported by 267 files: `is_child` 231 → 260 (29 neighbor sites); the others
    are unchanged.
  - `std::math`: `chance_percent` 0 → 1. One file's `random(100) < 20` is now
    `chance_percent(20)`. The built bytes are identical (same SHA-256).
- **Files changed:** 205 strict and 218 behavioral.

Notes on the comparison:

- **Behavioral `collapsible_guard_chain`, 16 → 17 on today's linter:** The v46 linter reports the
  17th on the v46 file as well. Today's linter misses it there only because that file's
  pending `prefer_std_rel` findings use up the per-file trial budget first.
- **`lint --fix --dry-run`, beh 72 → 74:** One file has a condition with two `Rel` chains.
  `lint` does not report them in its single run, because the per-file budget ends first.
  `lint --fix` reaches them in a later pass. Every other fix the dry run finds is one that
  v46 has too.
- **Left as written:**
  - **Both modes:** 7 `p.age < 18` and 2 `p.kind > 1` sit in compound `&&` loop conditions,
    where the byte trial refuses the rewrite.
  - **Behavioral:** One `sim.age >= 18` and one `sim.age < 18`.
  - **Strict:** 5 `stack_obj.neighbor.age < 18`, 4 `sim.age < 18` and 1 `stack_obj.age >= 18`.
  - **`Rel` chains of the matched shape:** 59 in beh and 21 in strict. `lint` reports none of
    them, apart from the two above. Either the byte trial refuses them (an out place a
    helper cannot borrow, such as `&mut stack_obj.type_attr[0]`), or the file's budget ends
    first.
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

- **Round 1:** GPT-6.2 Sol stopped on a content filter, so the round ran on Claude Opus 5.5
  (high effort), per the fallback rule. It found no P0 or P1. Every unsoundness probe was
  rejected by the compiler. Fixed anyway, with regression tests in
  `v2_20_purity_pass_and_std_followups.rs`:
  - **P2:** `lint` and the compiler disagreed on a named `std::rel` import beside a user
    module's glob. `lint` warned on valid code and broke `--deny-warnings`.
  - **P2/P3:** An alias swapping two helpers (`try_lifetime as try_daily`) was accepted by the
    compiler as the helper its name spells. It was sound only because every try helper has
    the same out semantics. The compiler now requires the call's name to be the function's
    own.
  - **P3:** A local only a try helper writes escaped `unused_decl`.
  - **P2:** This record overstated `prefer_std_rng` as a `lint` suggestion (section 5), and
    named the wrong VM spec ages; the spec now covers 0, 1, 17, 18 and 40.
- **Round 2 (GPT-6.2 Sol, high effort):** One P0 and two P1s, all fixed, plus a P2. Each has a
  regression test.
  - **P0:** The compiler trusted the module name. A resolver's virtual `std::rel`, or a root
    source named `std::rel`, gave an ordinary function the out semantics, and an unset local
    was read. The out semantics now need the built-in declaration itself.
  - **P1:** A file's own `RelColumn` made chains look like candidates. Each one failed its
    byte trial and used up the budget, so `lint --fix` was not idempotent (40 fixes, then 20
    more).
  - **P1:** `lint` judged try-helper names file-wide. An extended template's helper was
    missed, and an unrelated template's was counted. The check now uses the body's scope.
  - **P2:** A body binding `temp` hid `temp[N]` from `direct_temp_access`, though lowering
    still reads the register. A Sim parameter named `temp` was reported. Both are fixed.
  - **P2:** Section 3 claimed byte identity for every out place. It now names the borrow
    limit.
- **Found while measuring:** In one strict file, `prefer_std_rel`'s byte trials used up the
  per-file budget before `untyped_engine_constant`'s. That file lost two `GenericRoutine`
  names, and `lint --fix --dry-run` showed 2 more fixes.
  - **Secondary proposal:** `prefer_std_rel` is now secondary, so its builds come after every
    other rule's, like the other restating spellings.
  - **Lifter passes:** The lifter gives the rule spelling passes of its own once the other
    spellings are written (`lint_spellings`), so it is not starved in return.
- **Open (P3):**
  - The purity lints label a compound assignment (`temp[0] += 1`) and a `&mut stack_obj`
    argument "written" only, though both also read.
  - `is_pet(stack_obj.neighbor)` fails with "unknown field 'stack_obj.neighbor' on an object
    handle", where the hand-written test says "unknown neighbor field".
  - Beside an aliased import of the same helper (`use std::rel::try_daily as td`),
    `prefer_std_rel` adds a second, unaliased import of it.
