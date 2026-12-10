# `sims-antics-lint` / `sims-antics-lift`: `.antics` v3.3 Wave 7E-2: Duplicated `else`s, Same Arms and Narrowed Contexts

*Decided 2026-12-09.*

- **Status:** Accepted
- **Builds on:** [Wave 7D-2](20261209-antics-v3-3-wave7d2-common-tail-and-collapsible-if.md)
  (common tails, `collapsible_if`) and
  [Wave 7E-1](20261209-antics-v3-3-wave7e1-let-chains-and-capabilities.md) (Rust 2024 `let`
  chains; a `SetToNext` step leaves its runner read-only).
- **Scope:** the linter and the lifter only.
  - Lint: two new rules in `same_branches.rs`, `collapsible_duplicate_else` and
    `collapsible_same_arms`. They are proposed with the common-tail rules
    (`COMMON_TAIL_RULES`: `lint_v2_common_tails`, `lint_v2_common_tail_candidates`) and are
    not counted by `gates_lift_rewrites`. A lift-only mode, `lint_v2_narrow_contexts`
    (`LintMode::NarrowContexts`), proposes the rule `narrow_contexts`
    (`explicit_contexts.rs`).
  - Lift: `Model::final_common_tails` (`decompile/polish.rs`) runs the two joins with the
    common tails. A new pass, `Model::narrow_contexts`, runs near the end of the ladder
    (`decompile/ladder.rs`), after `let_branch_inits` and before `with_needed_mut`.
  - `sims-antics`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** as in Wave 7D-2. Strict keeps a rewrite only where the object builds the same
  bytes. Behavioral keeps one only where its tree is proven equivalent, every verdict stands
  as it did, and no gated lint rule reports more.

## 1. Problem

The lift often writes one branch twice. Here a nested `if` repeats its parent's `else`:

```rust
if globals::is_lot_a_studio_lot() {
    if obj.attr[31] == 1 {
        obj.attr[27] = 1;
    } else {
        return false;
    }
} else {
    return false;
}
```

Here adjacent arms of a chain repeat each other:

```rust
if self.attr_1 == BuildingStates::E1 {
    self.interaction_build_build_all(sim)?;
} else if self.attr_1 == BuildingStates::E2 {
    self.interaction_build_build_all(sim)?;
}
```

A reader wants each branch once:

```rust
if globals::is_lot_a_studio_lot() && obj.attr[31] == 1 {
    obj.attr[27] = 1;
} else {
    return false;
}

if self.attr_1 == BuildingStates::E1 || self.attr_1 == BuildingStates::E2 {
    self.interaction_build_build_all(sim)?;
}
```

The lift also declares a tree's contexts (`me: &mut Actor`, `lot: &mut Lot`, `&mut self`)
before the passes that drop raw writes (cursor handles, temp bindings, engine names). A
context it declared `&mut` may end up only read.

## 2. Decision

### 2.1 `collapsible_duplicate_else`

`if A { if B { T } else { E } } else { E }` becomes `if A && B { T } else { E }`. The two
run `E` on the same paths: when `A` fails, and when `A` holds and `B` fails. `B` is still
tested only after `A` holds. A deeper nest whose every level ends in the same `else` joins
all its tests at once. The two `else`s are the same when their tokens are: the inner one sits
in the outer's branch, where a plain test binds nothing, so its names mean what the outer's
do.

An `if let` level joins as a Rust 2024 `let` chain link (Wave 7E-1):

```rust
if can_bring_sims(me, lot) {
    if let Some(val) = need_neighbors(me, lot) {
        slot_0 = val;
    } else {
        slot_0 = 0;
    }
} else {
    slot_0 = 0;
}
// becomes
if can_bring_sims(me, lot) && let Some(val) = need_neighbors(me, lot) {
    slot_0 = val;
} else {
    slot_0 = 0;
}
```

A chain's `else` runs where any link fails and sees none of its bindings. An inner `else`
copy sits inside the branches of the `if let`s above it, where a binding would shadow the
name the outer copy reads, so a join is refused where the `else` names any binding of an
`if let` level. A link that reads an earlier binding (`if let Some(v) = f() && v > 2`) reads
it as the nested test did.

Left alone:

| Case | Why |
|---|---|
| An `else` naming a binding of an `if let` level | the copies would read different names |
| An `if let` with a typed pattern, a `try_lock` guard, or an `&&` / `\|\|` scrutinee | not a chain link (a chain refuses `try_lock`; it reads a scrutinee up to the next `&&`) |
| A test that is already a `let` chain | the parser spells it as nested `if`s whose spans are not `if` tokens |
| A test holding a block, `if`, `match`, closure or `run_functional` call | not a plain `bool` test |
| A join longer than 100 characters | a longer line reads worse than the two branches |
| An `else` that opens a guard (`on_drop`, `try_lock`), in a statement or an expression's block; any chain inside a guard scope | nothing moves within or across a guard's scope |
| A comment in the dropped copy or between the tests | it would be lost |
| A raw block and a `//` / `/*` in the deleted text | the comment check reads a `.air` block's text (`# "` opens a string to it) |

An operand whose top level is `||` is written in parentheses, `(a || b) && c`, which a `let`
chain also needs (Rust 2024 takes no top-level `||` in a chain). The lexer reads whether the
text already is one group, so a parenthesis in a string never counts.

### 2.2 `collapsible_same_arms`

Adjacent arms of an `if` / `else if` chain with token-identical branches join with `||`:
`if a { E } else if b { E } else ..` becomes `if a || b { E } else ..`. `b` is tested only
where `a` fails, and `E` runs where either holds, as before. A run of three or more joins
at once, and an arm after the run stays. Arms written `else { if .. }` are a block, not a
chain. An `if let` arm, an arm whose test is a `let` chain (`a || b && let ..` is no chain),
or an arm whose braces cannot be read, ends a run without hiding
the plain arms before or after it. A chain headed by an `if let` is checked too. The other
refusals are those of 2.1. `||` binds loosest, so no operand needs parentheses.

### 2.3 Wiring

Both rules are secondary proposals in a tier of their own (`trials.rs`): they are built
after every other proposal, the other secondary ones (`collapsible_if`,
`collapsible_else_if`, ..) included, so they never take a trial build another rule needs.
This matters to the lift: its rewrites are gated on the counts the full lint reports for the
gated rules, and a join that took a build those rules needed would change the counts. An
early draft shared their tier, and one strict file lost 13 typed temp calls (its
`#[temp(..)]` extern declaration was refused on a count). The test
`joins_never_crowd_another_finding_out_of_the_trial_budget` holds 30 failing joins ahead of a
`collapsible_if` that builds.

The two joins run only in the lift's final common-tail rounds (`final_common_tails`, after the
typed pass-through calls): the earlier hoist rounds (`final_gated_fixes`) leave them out.

1. **Byte-checked rounds** (both modes). `lint_v2_common_tails` now also applies the two
   joins.
2. **Behavioral rounds** (at most 4). The untried candidates go to `behavioral_fixes_gated`
   and are kept per tree where the proof holds. Both rules may grow in the gate: a hoist
   can expose a join, and the next round settles it.

`gates_lift_rewrites` does not count either rule, so the earlier behavioral passes
(`label_blocks`, `same_exit_guards`, ...) are never refused because a chain they rewrite
repeats a branch. The 7D-2 lesson (a widened rule refused labelled-block rewrites) applies
here too.

The outer-covers-inner filter of the trials (`trials.rs`) now covers
`collapsible_duplicate_else` as it does `collapsible_if`. The outermost nest joins every
level, so an inner proposal is dropped.

### 2.4 `collapsible_if` with `let` chain links

The 7D-2 rule `collapsible_if` (`if a { if b { X } }`, no `else`) now takes an `if let` level
as a chain link: `if a { if let Some(v) = f() { X } }` becomes
`if a && let Some(v) = f() { X }`, and `if let Some(v) = f() { if b { X } }` becomes
`if let Some(v) = f() && b { X }`. Without `else` the parser spells a chain as the nest itself,
so both build the same bytes in both modes. The link conditions of 2.1 apply. Once written,
a chain is not proposed again: its inner links carry their test's span, not an `if` token.

### 2.5 `narrow_contexts`

Lowering already records each unit's write needs (`context_needs`): the contexts its body
writes, its callees' declared signatures counted, to a fixed point. The pass rewrites:

- each `name: &mut Actor / Sim / Lot / World / Neighborhood / Advert` whose context the
  unit does not write as `&`. A narrowed callee lets its callers narrow in the next round.
- `&mut self` as `&self` where the body:
  - names no `self`, `Self`, `stack_obj` or raw block;
  - calls none of `destroy_self`, `set_graphic` or `set_dynamic_sprite`;
  - calls no tree of the object that may write it (`&mut self`, a `&mut` Actor, or an
    inherited runner), save one narrowed with it;
  - if the tree has no `sim` or `me` of its own (it runs as the object), writes no runner.

The contexts and the receiver are two proposals, each kept only where the object builds the
same bytes. Contexts and receivers cost no byte, so a kept proposal is one that compiles
under the compiler's own `&self` checks. A refused receiver never holds back the contexts.
The pass runs in the lift only (4 rounds, at most 16 gated builds each). `lint` never
reports it: an author's `&mut` may be meant for a later write.

The brief's example, `need_neighbors`, steps a `SetToNext` cursor and nothing else on its
runner. Wave 7E-1 made such a step leave the runner read-only (lowering had counted it as a
runner write), so `context_needs` no longer lists the runner for it and the pass writes
`me: &Actor` with no lift-side change. The same holds for every tree whose only runner
"write" was such a step (Wave 7E-1 counted 522 behavioral and 453 strict declarations); see
section 3 for the counts this relift wrote.

## 3. Results

A full relift of the 1,191 objects, v98-7d (Wave 7D-2) to v99-7e, at 2026-12-09.

**Verdicts.** Behavioral: 26,206 of 26,206 trees proven, 2,394 identical and 23,812
equivalent, 0 inconclusive, 0 omitted, 0 different. Strict: 24,278 identical, 1,917
equivalent, 10 inconclusive, 1 omitted, 0 different, as in v98-7d. `check-corpus` on both
corpora and on `open-pack/objects`: 0 check failures, 0 unformatted, 0 files with lint
errors, 0 files `lint --fix` would change.

**Shapes left** (a scan for a nested `if` repeating its parent's `else`, and for adjacent
arms with identical branches):

| Shape | Beh v98 | Beh v99 | Strict v98 | Strict v99 |
|---|---:|---:|---:|---:|
| Duplicated `else` | 315 | 99 | 206 | 134 |
| Identical adjacent arms | 149 | 91 | 131 | 131 |
| `let` chains written | 0 | 3 | 0 | 2 |

Strict keeps a join only where the object builds the same bytes. Joining two arms writes
their branch once, which never builds the same bytes, so strict keeps none.

**Idioms and contexts** (counts over each corpus):

| Count | Beh v98 | Beh v99 | Strict v98 | Strict v99 |
|---|---:|---:|---:|---:|
| `if` tests with `&&` | 5,200 | 5,333 | 3,718 | 3,821 |
| `if` tests with `\|\|` | 3,784 | 3,848 | 2,622 | 2,606 |
| `else {` | 20,160 | 19,879 | 25,965 | 25,851 |
| `else if` | 9,612 | 9,469 | 6,528 | 6,472 |
| `&mut self` | 13,363 | 13,205 | 14,559 | 14,398 |
| `me: &mut Actor` | 8,630 | 8,284 | 4,469 | 4,170 |
| `: &mut Sim` | 7,853 | 7,509 | 7,241 | 6,977 |
| `for obj in SetToNext::` | 803 | 803 | 660 | 660 |
| `.on(` | 3,398 | 3,398 | 2,224 | 2,219 |
| `let x = if` | 207 | 208 | 23 | 23 |
| `let x = match` | 56 | 56 | 5 | 5 |
| `#[slot(N)]` | 3,372 | 3,372 | 18,428 | 18,428 |
| `raw {}` | 804 | 803 | 11,283 | 11,283 |
| Labelled blocks | 898 | 898 | 1,150 | 1,150 |
| `Option` trees | 405 | 405 | 260 | 260 |
| `call_with_temps!` | 5,569 | 5,564 | 2,229 | 2,229 |
| Lines | 847,231 | 845,009 | 964,835 | 964,147 |

`narrow_contexts` narrowed 158 + 161 receivers, 346 + 299 `me` and 344 + 264 `sim`
declarations (behavioral + strict). The `lot`, `world`, neighborhood and advert counts did
not move.

No file lost an idiom the floors count. The few drops in the table (`.on(` in strict,
`call_with_temps!` in behavioral) are a duplicated `else` written once: the copy that held
the call is gone, and the call is still made on the same paths.

**`open-pack/`.** It builds byte-identical to v98-7d, its 604 tests pass, and `verify`
reports no violation.

## 4. Review

Two review rounds. Every finding was fixed and has a test.

**Round 1** (before the `let` chain links): seven findings.

| Finding | Fix |
|---|---|
| clippy `while_let_loop`; a broken doc link | fixed |
| A receiver narrowed in a tree that runs as the object and writes its runner | refused (`runs_as_self`) |
| A parenthesis in a string read as the test's group | `wrapped` reads with the lexer |
| A `//` after a raw block hidden from the comment check | `raw_hides_comment` refuses |
| An `if let` head, or an unreadable arm, hid the plain arms of its chain | they end a run only |
| A receiver proposed with the contexts | two proposals |
| A guard inside a returned expression block | `holds_guard` scans the tokens |

**Round 2** (the whole branch, `let` chain links included): three findings.

| Finding | Fix |
|---|---|
| The lift's early hoist rounds and its gate lints still built the joins, then dropped them, spending trial builds | `lint_v2_common_tail_hoists` and `lint_v2_source_for_lift` build no join |
| A test holding an `if` expression ended the arm scan, and a chain written alone in an `else { .. }` block was never scanned | an unreadable arm is a run boundary; each `else if` arm is read from its chain's first `if` |
| Lifecycle hooks (`run`, `init`, ..) kept `&mut self` | a hook narrows on the terms of a tree that runs as the object |

Found before the second round, by the relift: the joins shared the trial tier of the other
secondary proposals (section 2.3).

## 5. Residuals

- A loop whose branches `break` or `continue` lowers through a `__cond` temp, so its nests
  do not read as plain tests. Joining them would need the compiler to lower a test with a
  jump in it; this wave changes no compiler.
- A join longer than 100 characters is left alone (2.1).
- Shapes inside raw blocks and `#[stack_obj]` loops are not read.
- A `let` chain already written with an `else` (a labelled block in the parser) is not joined
  again, and an `else if` inside such a block is not scanned.
- Strict keeps no identical-arm join (section 3).
