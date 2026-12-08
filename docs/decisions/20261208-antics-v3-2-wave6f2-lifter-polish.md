# `sims-antics-lift`: `.antics` v3.2 Wave 6F-2: Lifter Branch Polish

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the lifter (`crates/sims-antics-lift/`): new `decompile/branch_polish.rs`,
  `decompile/{inline_selector, ladder, polish, spelling}.rs`, the new integration tests
  `tests/integration/v3_2_wave6f2_lifter_polish.rs`, and three existing integration tests
  whose expected text changes (§4.4). `sims-antics`, `sims-antics-lint`,
  `sims-antics-verify` and `open-pack/` are not changed.
- **Builds on:** [Wave 6F-1](20261208-antics-v3-2-wave6f1-compiler-let-mut-and-const-arg-match.md)
  (a `match` / `if` in a call's constant argument builds the per-arm bytes),
  [Wave 6A-2](20261207-antics-v3-2-wave6a2-open-pack-and-assert-lift.md) (`assert!` in the lift),
  [Wave 6D-Lift](20261208-antics-v3-2-wave6d-lift.md) (bare tails, `Mutex` lock fields).
- **Bound:** the lifted corpus keeps its proofs: behavioral 26,206 / 26,206 trees proven, and
  strict 26,195 / 26,206 with no tree lost and none different.

## 1. Problem

The v91-6c-types2 corpus (main at #911) still wrote several branch shapes longhand:

- a `match` whose `_` arm opened with `assert!(x == K);` on its own scrutinee, which is the
  arm `K` followed by a faulting `_` (54 sites behavioral, 51 strict);
- arms that differ in one constant argument of one call, which Wave 6F-1 lets the language
  write as one call with the branch inline, while the lift wrote the call in each arm;
- a guard `if C { return X; }` before one to three plain statements and the tail `X`, which
  reads better as `if !C { .. } X` when `!C` needs no new `!`;
- in behavioral mode, `if C { X } else { X }` on a pure `C` that the lint's
  `if_same_then_else` rewrite leaves (for example, when the test reads a state word that
  would then go unread);
- a `match` on an engine enum (`sim.route_side`) setting one value per arm, which an
  earlier wave folded into `let v = match ..` and which no longer folded.

## 2. The passes

Every pass is a text rewrite, and every rewrite is kept only when a gate passes. Strict
mode keeps a rewrite only when the object builds the original bytes (`keep_joint` over
`same_bytes`). Behavioral mode keeps it only where the tree's proof holds, every reported
verdict stands as it did, and no lint rule reports more (`behavioral_fixes`).

### 2.1 Pass 1: an asserted default arm names its value (both modes)

`promoted_assert_arms` finds a `match x {` whose last arm is `_ => {` opening with
`assert!(x == K);` (or `K == x`). `K` must be a constant pattern (an integer or a
`Path::Variant`), and no earlier arm may cover it (`pattern_may_cover`: an equal constant,
or an arm that is not a list of constants). The arm becomes `K => { body }` (or `K => {}`)
followed by `_ => panic!(),`. It runs in `polish` after `match_chains` and before the inline
selectors, so the promoted arm takes part in pass 2.

A `match` nested in another's promoted arm overlaps it, so each round offers only the
outermost candidates (`outermost_disjoint`). The next round, up to
`PROMOTED_ASSERT_ROUNDS` (4), rediscovers the inner `match` in the promoted text. A refused
promotion is remembered by its text, so a `match` inside it can still go. Byte-gated in both modes: the
compiler's `match` with a faulting `_` emits the same test chain.

### 2.2 Pass 2: one constant argument's branch inline (both modes)

`inline_selector_spellings` already folded arms that differ in one operand of their first
statement into that statement with an inline `if` / `match`. Wave 6F-2 widens it:

- **A diverging arm.** An arm that is only `panic!();` takes no part in the
  anti-unification, and the selector writes it as `_ => panic!()` (or `else { panic!() }`).
  Wave 6F-1 lowers that arm as the statement's own fault exit.
- **An `if` head.** The hole may sit in the condition of an `if` that opens every arm, as
  a whole call argument (`if f(K) {` .. `}`, the rest of the arms shared).
- **One branch per call.** A statement that already holds an inline `if` / `match` is
  refused, so a call never takes two branching constant arguments.
- **The line cap measures what the formatter writes.** The formatter breaks an inline
  `match` one arm a line. The 100-column cap now checks the text before the selector, the
  text after it, the `match x {` head and each arm, each at the indentation the formatter
  gives it, instead of the selector written on one line. An assigned or returned `match`
  keeps its head on the statement's line (`x = match y {`), so there the text before the
  selector and the head are measured together.

The result is byte-gated as before. The fold covers statements, `if` conditions, `!` / `?`
operands, `return` values and method-call receivers' arguments, because the hole is any
whole argument of the first statement.

### 2.3 Pass 3: an early return before a short tail (both modes)

`tail_guard_folds` finds a guard `if C {` / `return X;` (or `return;`) / `}` at a body's
top level, followed by one to three plain statements (no `let`, block, label, attribute,
exit or comment) and then the tail `X` (for `return;`, the body's end). The body is a
function's, or an `unsafe { }` block that is a whole function body. It writes
`if !C { statements } X`.

`!C` comes from `negated_guard_cond`, which returns it only when it spells no more `!` than
`C` does. A condition holding a comment or a non-ASCII character is refused, so the
negation's byte scan never cuts a character:

| `C` | `!C` | Kept |
|---|---|---|
| `!a` | `a` | yes |
| `a != b` | `a == b` | yes |
| `a < b` / `<=` / `>` / `>=` | `a >= b` / `>` / `<=` / `<` | yes |
| `!a \|\| !b` | `a && b` | yes |
| `a > 1 \|\| b != 0` | `a <= 1 && b == 0` | yes |
| `a == b` | `a != b` | no |
| `a \|\| b` | `!a && !b` | no |
| `cond` / `f(x)` | `!cond` / `!f(x)` | no |

A lock's acquire (`if w != 0 { return; } w = V;`) keeps its guard, because the `Mutex` pass
names that shape (`acquires_lock`).

The pass runs twice:

- **Byte-gated, both modes** (`Model::tail_guards`), after the final `tail_expressions`. A
  fold builds the original bytes only where the compiler writes `if !C { S }` with the same
  test node and targets as `if C { return; } S`. That holds for dropping a `!`. It does not
  hold for a flipped comparison, whose operator byte differs.
- **Prover-gated, behavioral** (`Model::behavioral_tail_guards`), right after behavioral
  mode writes its tails. The guard's exit node goes, so the bytes differ, and each fold is
  kept per tree where its proof holds.

The lint's `short_same_exit_guard` rule, which behavioral mode already applies to `-> bool`
guards, is unchanged. It may still write `!c` for a call `c`. That rule belongs to
`sims-antics-lint`, which this wave does not touch.

### 2.4 Pass 4: a pure twin `if` is one arm (behavioral only)

`pure_twin_if_fixes` finds `if C {` .. `} else {` .. `}` whose two blocks are the same
lines, with no comment and no top-level `let`, attribute or label. It writes the block once,
one indent out. Twin `return;` blocks ending a void body are deleted. When nothing reads a
state `self.attr_N` once the fix applies (the surviving block included), the same fix marks
it unread, as the lift's struct writes one. Between used fields it is renamed `_pad_N`. As
the struct's last field it is left out, together with the pads just above it, because the
parser refuses a trailing pad. The fix is not offered with that edit when the struct would
be left with no field.

`pure_condition` accepts only literals, names, constant paths (a type's constant or an
enum's variant, `Tuning::E6`), `self` fields (not
`in_use`, whose read wakes the object), and `temp` / `local` / `param` words at a literal
index. These may be joined only by comparisons, `!`, `&&`, `||`, `+`, `-` and `*`. No call,
macro, other object's field, division or remainder, and no module path: an
`extern mod`'s global is read through memory and may fault. A `self` field counts only in the
object's own tree (`object_tree_at`: no `Sim` parameter, no `context = inherit`). In a tree
a Sim runs, `self` is the stack object, which may be missing, so its read may fault. This
mirrors the lint's `if_cond_is_pure`.

Strict mode keeps its test nodes, and the pass does not run there.

### 2.5 Pass 5: enum value matches fold again (both modes)

The root cause was the line cap (§2.2). A `match` on `sim.route_side` setting `slot_1` in
each arm anti-unifies to
`slot_1 = match sim.route_side { RouteSide::Right => 2, RouteSide::Back => 4, .. };`,
which is over 100 columns written on one line. The formatter never writes it that way: it
breaks the `match` one arm a line. With the cap measuring the broken form, the selector is
written, and the existing `let` folding gives `let mut slot_1 = match ..`. The integration
tests pin both the straight-line form and the in-a-loop form, which main still writes per
arm.

## 3. Results

The full 1,191-object relift (`cache/track8/v92-6f2/{beh,strict}`, `-j4`, `+1.99.0`) against
main at #912 (`base`) and the published v91-6c-types2 corpus:

| Verdicts | base | Wave 6F-2 |
|---|---:|---:|
| behavioral identical / equivalent | 2,449 / 23,757 | 2,401 / 23,805 |
| behavioral inconclusive / omitted / different | 0 / 0 / 0 | 0 / 0 / 0 |
| strict identical / equivalent | 24,278 / 1,917 | 24,278 / 1,917 |
| strict inconclusive / omitted / different | 10 / 1 / 0 | 10 / 1 / 0 |

Behavioral stays 26,206 / 26,206 proven: 48 trees move from identical to equivalent, as
pass 3 and pass 4 drop exit and test nodes. Strict stays 26,195 / 26,206, with no file
losing a verdict. `check-corpus` on both directories reports 0 check failures, 0 unformatted
files, 0 lint errors and 0 files `lint --fix` would change. Warnings fall in behavioral
mode (6,988 in 778 files to 6,977 in 774) and stay at 8,399 in strict mode.

| Metric | v91 beh | base beh | 6F-2 beh | v91 strict | base strict | 6F-2 strict |
|---|---:|---:|---:|---:|---:|---:|
| lines | 858,703 | 858,625 | 856,412 | 964,866 | 964,742 | 963,886 |
| `match` lines | 2,720 | 2,720 | 2,720 | 691 | 691 | 691 |
| `if` lines | 88,515 | 88,514 | 88,552 | 90,804 | 90,803 | 90,803 |
| `return` lines | 31,234 | 31,234 | 30,409 | 34,813 | 34,813 | 34,355 |
| `assert!` lines | 155 | 155 | 101 | 121 | 121 | 70 |
| asserted `_` arms (pass 1) | 54 | 54 | 0 | 51 | 51 | 0 |
| `_ => panic!()` arms (pass 1) | 0 | 0 | 54 | 0 | 0 | 51 |
| call arguments holding a branch (pass 2) | 441 | 460 | 575 | 269 | 295 | 336 |
| guards before a short tail (pass 3) | 1,100 | 1,100 | 493 | 990 | 990 | 517 |
| twin `if`s (pass 4) | 293 | 293 | 282 | 651 | 651 | 651 |
| `let .. = match` on a value (pass 5) | 22 | 22 | 51 | 0 | 0 | 0 |

Every asserted default arm is promoted in both modes. The `if` count grows slightly in
behavioral mode, because each folded guard keeps its `if` while its `return` goes. In strict
mode, 473 guards fold where the fold builds the original bytes (§2.3). The remaining twin
`if`s are those whose test pass 4 cannot prove pure (§2.4), or whose fold the proof or the
lint refuses. Strict mode writes no value `match` there, because the trees holding those
enum tests stay in `raw { }` blocks.

## 4. Tests

### 4.1 Unit (`decompile/branch_polish.rs`)

- `negation_never_adds_a_bang`: the table in §2.3.
- `purity_refuses_calls_other_objects_and_division`: §2.4, including the stack-object rule.
- `a_guard_before_a_short_tail_is_a_fold_candidate`: a fold, and no fold for a long tail,
  an `==` test, a lock's acquire, or a guard inside a loop.
- `negation_refuses_comments_and_non_ascii`, `purity_refuses_module_paths`.
- `nested_asserted_defaults_promote_outermost_first`: two rounds, and the inner `match`
  promoted when the outer is refused.
- `a_twin_fix_marks_only_unread_fields_unread`: the rename, the trailing field (and its
  pads) left out, and a field the surviving block writes kept.

### 4.2 Unit (`decompile/inline_selector.rs`)

- `an_assigned_match_head_fits_on_the_statements_line`: the line-cap boundary of an
  assigned `match` head.

### 4.3 Integration (`tests/integration/v3_2_wave6f2_lifter_polish.rs`)

All on the synthetic probe (GUID 0x7E00_0001):

- an asserted default arm folded into an animation's argument, and one that names its value
  without a fold; nested asserted defaults, both named;
- an `if` chain on one constant argument;
- two branching arguments (clip and flags) left as arms;
- the early return before a short tail: `-> bool`, void, and De Morgan with flipped
  comparisons;
- no fold where the negation adds a `!` (`==`, a call), in both modes;
- a pure twin `if` pruned in behavioral mode only; twin `return;` blocks ending a body; a
  twin on the stack object (a Sim tree), an impure test (another tree's call) and a module
  global keep their test; a twin on the last field, or on a field the block writes, folds;
- an enum value `match` as `let .. = match`, straight-line and inside a loop.

### 4.4 Expectations changed

Three integration tests expected the behavioral early-return form of a test that ends a void
body: `v2_lift_wave2::definition_and_job_cells_lift_by_name`,
`v3_1_wave4b::the_lift_names_a_draw_read_by_a_branch` and
`v3_stage2_allocators_and_quarantine::lifted_behavioral_sources_quarantine_their_registers`.
The lift now writes the source's own `if` there. In the second test the strict lift also
drops `!(..)` byte for byte. The `Mutex` tests of Wave 6D-Lift pass unchanged, thanks to the
lock exclusion.

## 5. Consequences

- The lift writes fewer `return`s, `assert!`s and duplicated arms, with every rewrite under
  the same byte or proof gate as before.
- Strict mode gains few tail-guard folds, because a flipped comparison changes the
  operator byte. Behavioral mode carries most of pass 3.
- `short_same_exit_guard` (lint) and pass 3 overlap on `-> bool` guards. The lint rule
  runs first and may add a `!` for a call test. Aligning it with the no-new-`!` rule is a
  lint change, left for a later wave.
