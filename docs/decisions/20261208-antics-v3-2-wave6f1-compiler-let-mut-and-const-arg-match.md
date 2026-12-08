# `sims-antics`: `.antics` v3.2 Wave 6F-1: The Compiler Enforces `let mut`, and a `match` in a Constant Argument

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 compiler (`crates/sims-antics/src/v2/{ast, analysis,
  analysis/mutability, cursor, mod, specialize, parser/{loops, stmts}, lower/{mod, tree,
  stmt, stmt/const_branch, stmt/combinators, stmt/dispatch, builders/anim}}.rs`), the linter
  (`crates/sims-antics-lint/src/{lib, mut_bindings, let_init, temp_binding}.rs`), the lift
  (`crates/sims-antics-lift/src/decompile/{polish, ladder, mut_cursors}.rs`), and tests in
  `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`.
- **Builds on:** [v2.35 Phase 1B](20261204-antics-v2-35-behavioral-polish-phase1b.md), which
  added the `missing_mut` and `needless_mut` lints, and
  [Wave 6C](20261207-antics-v3-2-wave6c-mut-cursors.md), which made a cursor handle's `mut`
  the compiler's.
- **Policy:** no source that builds today builds different bytes. The open-pack objects and
  every v78 output that still builds stay byte-identical. Two kinds of source that built are
  refused:
  - a `let` without the `mut` it needs (every v78 output this wave refuses);
  - a builtin or builder call with two branching constant arguments
    (`Headline::new(match .., if ..)`), which `split_inline_operand` used to split into a
    nest of arms without saying so (§2.4). No v78 or open-pack source has one.

## 1. Problem

**`mut` was advice.** Apart from a cursor handle, the compiler ignored `mut`. A `let`
that the body wrote after it held a value built with or without `mut`, so
`let x = 0; x += 1;` compiled. The `missing_mut` lint asked for the `mut` only where it could
see every write. It stood aside for numbered frame writes, raw blocks, closures and the
like, so 475 behavioral and 351 strict lifted `let`s kept no `mut` (v2.35). The
`.set_bit(b)` / `.clear_bit(b)` flag methods were missing from the lint's in-place writes.

**A branch could not choose a constant.** An argument the engine reads as a constant (an
animation, a sound, a slot, a GUID, a tree table, a headline kind, an inline helper's
`const` parameter) had to be a literal or a constant. The lowering already split a builtin
or builder *statement* whose argument was a `match` ending in `_` (or an `if` chain) with
only constant arms (`split_inline_operand`). It did not split:
- a branch with a diverging arm (`_ => panic!()`, `_ => { return false; }`);
- a call in an `if` condition, under `!`, `&&` or a comparison, or as a `return` value;
- a method on an object (`stack_obj.play_sound(..)`);
- an inline helper's `const` parameter (`self.set_to(match n { .. })`).

It also split two branching arguments into a nest of arms, without saying so.

## 2. Decision

### 2.1 The compiler refuses a write that needs `mut`

`Let`, `LetUninit`, and the `#[temp]`, `#[param]` and `#[slot]` lets record `is_mut`
(formerly `mut_handle`, which recorded only a cursor handle's). `analysis/mutability.rs`
holds the one rule that both the compiler and the lint read. A binding needs `mut` when
the body does any of these:
- passes it as `&mut` where it may already hold a value;
- writes it in place with a flag method: `.set`, `.clear`, `.set_all`, `.clear_all`,
  `.set_bit`, `.clear_bit`. The parser spells the last two as `FlagSet` / `FlagClear`
  assignments, and the rule reads those as flag methods;
- compound-assigns it (`x += 1`);
- assigns it where it may already hold a value. That is anywhere after `let x = v;` or a
  `#[param(N)] let`. For a deferred `let x: i16;`, it is an assignment that some path reaches
  after an earlier one: a second assignment, or one a loop comes back round to.

A deferred `let` set once on each path needs no `mut`. Neither does one set by an
out-parameter (`random(&mut x, 4)` on a deferred `x`).

A closure (an `on_drop` glue, an iterator test) runs its body whenever it runs, and the
rule walks that body as it runs:
- a write there that needs `mut` whatever the binding holds as the body starts needs it:
  a compound or in-place write, or a second assignment (`on_drop(|| { x = 1; x = 2; })`);
- a first assignment or `&mut` needs it where the binding may hold a value when the closure
  is made;
- a first assignment to a binding not yet set there gives no verdict, since the closure may
  run before or after another write.

A guard's `on_drop` glue also runs where its scope ends, after the scope's own writes.

The rule reads the source as Rust's borrow checker does:
- names, not frame words: a write to `temp[0]` is not a write of a binding;
- every path the syntax has, with no constant folded: `while false { x = 1; } x = 2;`
  needs `mut`, as Rust's E0384 says;
- a `&mut` out-argument writes on every path through its call, whatever the call answers:
  `if r.try_get(&mut x) { .. } else { x = 1; }` needs `mut`.

A pattern binding (`let Some(x) = ..`, `if let Some(x)`, a tuple `let`, a `for` or `match`
binding) has no `mut` to say in the grammar, so the rule covers `let` bindings alone.

The compiler accepts a `let` it cannot judge:
- a raw `->` or `goto` edge in the body may land anywhere, so no `let` of that body is
  judged;
- a `match` expression arm that binds the name again opens a scope the walk does not
  follow;
- a `raw { }` block whose code names the binding may write it. Its comments and strings
  name nothing, and only a whole word `goto` is an edge.

A write the rule cannot judge does not hide a later one that needs `mut` whatever it did:
`let x: i16; on_drop(|| { x = 1; }); x = 2; x = 3;` is refused at `x = 3`. A later `let`
(or `for`, `match` arm, `if let`, guard or closure parameter) of the same name shadows the
binding for its scope.

The check runs once per body in `cursor::desugar_body_in`, the chokepoint every tree,
hook, interaction, functional, helper `fn` and `#[test] fn` passes through. The error
points at the write:

```text
15:9: cannot mutate immutable local 'x' (a compound assignment writes it): declare it 'let mut x' (its 'let' is at 14:9)
```

The lift's intermediate builds (under `LiftSyntaxGuard`) skip the check, because the lift
settles each `mut` itself (§2.3). `mut` does not change the bytes: a binding gets the same
frame word either way.

### 2.2 The lint

`missing_mut` is retired, since the compiler's error replaces it. `needless_mut` stays and
reads the same rule (`needs_mut`). Its fix drops a `mut` the compiler does not need, and the
fix is trial-built. `writes_in_place` covers `.set_bit` / `.clear_bit`. The lift's rewrite
gate (`gates_lift_rewrites`) now exempts only `needless_mut`.

### 2.3 The lift

A rewrite may leave a `let` written after it holds a value. The final passes put the `mut`
back before the strict build:
- `polish::with_needed_mut` reads the compiler's violations (`file_mutability_violations`)
  and inserts `mut` after each `let` they name. It finds the name by the token's byte range
  (`lexer::tokenize_byte_ranges`), since a span's column counts a comment's bytes but a
  string's characters;
- the `mut` polish pass then drops the needless ones (`needless_mut` fixes, trial-built).

No lifted `let` is mutated without `mut`. The lift test fixtures that wrote such a `let` now
say `mut`.

### 2.4 A `match` / `if` in a constant argument

`Anim::new(match slot_1 { 0 => 3, 1 => 7, _ => panic!() }).flags(f).play();` is the call in
each arm:
`match slot_1 { 0 => { Anim::new(3).flags(f).play(); } 1 => { .. } _ => { panic!(); } }`.
It builds that form's bytes, with no temp or local of its own (`lower/stmt/const_branch.rs`).

- **Where.** The call can be a statement (`call;`, `call?;`, `assert!(call);`, and
  `let _ = call;`, which is a statement). It can be a test in an `if` condition: the
  condition itself, or an operand of `!`, `&&`, `||` or a comparison. It can be a
  `return` value. In a condition or a `return`, the call becomes a `match` / `if`
  *expression* whose arms are the call.
- **When.** Only where the statement does not build as written.
  - A branch in an argument of a tree, or of an inline helper's parameter that is not
    `const`, is a runtime value. That call is never distributed, and keeps its own bytes.
  - Any other site's statement is lowered as written on a copy of the lowerer, and the copy
    is kept when it builds. A call that builds as written (a builtin argument the engine
    takes at run time) therefore keeps its own bytes, and costs one lowering. That holds
    however deep the helpers it inlines nest such calls of their own: a chain of 16
    helpers that each pass a runtime branch on lowers each call once, not 2^16 times.
  - When the statement fails, the call is distributed. For an `if`, only when its condition
    alone fails: an error in its bodies stands as it is. In a condition with several such
    calls, the call distributed is the one the error is in, which is the last that starts at
    or before the error.
- **The rule.**
  - One argument of the call is a branch. This counts the constructor, every builder
    method and the terminal method.
  - Its arms, through `else if` and nested branches, are pure values or leave
    (`panic!()`, `return`, or a block that leaves on every path).
  - At least one arm is a value, so some arm makes the call and the call is checked.
  - Every `match` in the branch covers every value: a `_` arm, or every variant of a closed
    enum. The call as written runs on every path, and a statement `match` would fall
    through a value it misses.
  - An arm that leaves stands only where the call is a statement or the whole `return`
    value. A `return` then becomes the statement form,
    `match s { P => { return call(v); } _ => { panic!(); } }`. In a condition, the test
    would move ahead of the operands that come before the call (`a && call(..)`), so it is
    refused.
  - The call's other arguments and its receiver are pure: literals, names, paths, and
    fields, indexes, operators and tuples of those. An argument may also be `&mut` of a pure
    place. Each arm evaluates them again, after the test.
  - With an arm that leaves, they also read nothing that may fault: no index, dereference,
    division, remainder or field of another object than `self`. The call as written
    evaluates them before the test, and that arm skips them
    (`self.early(1 / self.m, match n { 0 => 7, _ => { return; } })` is refused).
  - The scrutinee and the `if` conditions are pure. The test runs before the arguments to
    its left, which the call as written evaluates first.
  - No arm names a local that the call writes (`f(match s { .. => x }, &mut x)`).
- **Refusals.** A refusal keeps the error the call has as written, then adds the rule it
  breaks and where:
  - two or more branching arguments: *"the call has 2 branching arguments, and puts itself
    in the arms of one: write the 'match' around the call (at 34:56)"*;
  - a `match` that misses a value: *"end it with a '_' arm"*;
  - every arm leaves: *"no arm makes the call: write the 'match' as a statement"*;
  - with an arm that leaves, an argument or receiver that may fault;
  - an argument, receiver, test or arm with an effect (a call, `?`, a closure or a block):
    *"bind it to a local first"*;
  - an arm that leaves, in a condition or under an operator in a `return`;
  - an arm that names a local the call writes.

  - **Evaluation order.** The distributed form runs the test before the call's other
    arguments, where the call as written runs the arguments to the test's left first. The
    rules keep that from being observed: the arguments and the test have no effect, and
    with an arm that leaves no argument may fault. A fault in a test or in an argument
    every arm still evaluates (`1 / self.m` with no arm that leaves) happens either way,
    though at a different node.

  Keeping the as-written error matters when it is not about the constant. For example,
  `stack_obj.wall_placement.set(if change(other) > 0 { .. } else { .. })` still reports that
  the argument may move the cursor the receiver reads. When a call distributes but its arms
  still fail (`Anim::new(match ..).flags(self.m)`), the error stands as the first arm's call
  reports it (*"Anim flags must be a compile-time constant"*), without the rule's text.
- **The existing split.** `split_inline_operand` keeps splitting a builtin or builder
  statement whose *one* branching argument is a `match` ending in `_` (or an `if` chain)
  with only constant arms. The v78 corpus has 1,226 such splits, all with one branch. A
  statement with two branches is no longer split into a nest. It goes to the new rule,
  which refuses it where the call does not build as written. No v78 or open-pack source has
  one.

`fmt` leaves the inline form as written and settles in one pass. The form lints clean:
`prefer_animate_shorthand`'s fix to `animate(match ..)` builds the same bytes, since
`animate`'s clip is a constant position too.

## 3. Verification

- **Parity.** The open-pack objects and FAR are byte-identical (81 PACK hashes). Of 2,383
  v78 files (strict4 and beh4), 2,029 build byte-identical to `origin/main`, with 0
  differences. The other 354 (177 strict, 177 behavioral) are refused, each for a `let`
  without the `mut` it needs (§4).
- **Tests.**
  - `sims-antics` `v3_2_wave6f1_let_mut`: each kind of write is refused at the write with
    the error's text and position, and builds once `mut` is added. A deferred `let` set once
    per path, an out-parameter init and a shadowing `let` build. A raw edge gives no verdict.
    Since the review, it also checks:
    - a closure's second assignment is refused;
    - a closure write the rule cannot place does not hide a later reassignment;
    - a raw block's comment names nothing;
    - a word that holds `goto` is no edge.
  - `sims-antics` `v3_2_wave6f1_const_branch`: 24 inline / hand-written pairs build the same
    bytes. They cover `Anim`, `play_sound`, `stack_obj.play_sound`, `Headline`, `route_to`,
    `Snap::to`, `SetToNext::guid`, `CreateObject::new`, `SpecialEffect`, `RunTreeByName`,
    `ChangeSuit::wear`, `FindLocation`, a builder method's argument, nested branches,
    diverging arms, `?`, `assert!`, `if` conditions and `return`, and inline helpers'
    `const` parameters. The file also checks each refusal, that a run-time argument keeps
    its bytes, that an error the branch does not cause still stands, and that `fmt` settles
    in one pass. Since the review (§3.1), it also checks:
    - a `match` that misses a value, and a branch whose every arm leaves, are refused;
    - with an arm that leaves, an argument that may fault is refused, and one that cannot
      fault distributes;
    - a condition distributes the call that fails as written, not the first call that holds
      a branch;
    - a 14-deep chain of helpers that each pass a runtime branch on builds as written, and a
      16-deep one fails at the depth limit within the budget.
  - `sims-antics-lint` `v3_2_wave6f1_lint`: `missing_mut` is gone, a flag method needs the
    `mut` `needless_mut` reads, the `needless_mut` fix builds the same, and the inline form
    formats once and lints clean.
  - `sims-antics-verify` `inline_tests::const_branch`: on `sims-vm`, each arm passes its
    constant (statement, `assert!`, `if`, `return`), and a diverging arm diverges only when
    taken.
  - `sims-antics-lift`: all integration tests pass. A unit test puts `mut` on the name
    after a multibyte comment. The fixtures that mutated a
    `let` without `mut` now say `mut`, and the `needless_mut` cases compile their sources.
- **Open pack.** No open-pack `let` lacked its `mut`, so no open-pack source changed. `sims-antics
  test open-pack` passes 604/604, and `verify open-pack` proves 99 lock invariants over 27
  objects and 247 BHAVs, with 0 violations.
- **Fresh lifts.** 35 objects were lifted in both modes: the Wave 6C-Types-2 sample, plus
  `DiningChairs` and `Recliners`.
  - Both modes lift 35/35, with 0 failed and 0 different. Behavioral: 124 identical and
    1,545 equivalent. Strict: 1,580 identical and 89 equivalent.
  - `check-corpus` compiles every file with the strict compiler: 0 check failures,
    0 unformatted, 0 lint errors and 0 pending fixes.
  - Against the Wave 6C-Types-2 lift of the same 34 objects, the only text change is
    `mut`. Behavioral adds 38 and drops 24 (deferred `let`s set once per path). Strict
    adds 48 and drops 18.

### 3.1 Review

One review round audited the `let mut` flow, the distribution rule, and whether `fmt` and the
lint agree with the compiler. Each finding below is fixed and has a regression test.

- **The distribution.**
  - An arm that leaves skipped an earlier argument that faults (`1 / self.m`). The rule now
    needs such arguments to read nothing that may fault.
  - A `match` that missed a value distributed to a statement `match` that falls through.
    Now every `match` must cover every value.
  - A branch whose every arm leaves erased the call and its error. Now at least one arm is a
    value.
  - A trial build, then the real one, at each level of nested helpers lowered a 16-deep
    chain 2^16 times. Now the statement is lowered once, on a copy of the lowerer kept when
    it builds, and a failing build spends a per-tree budget. That copy also drops whatever a
    failed build recorded, which the discarded trial had leaked: statement marks, staging
    and narrow-callee facts, and the object's notes.
  - In a condition, the first call with a branch was distributed, not the one that failed.
- **The `let mut` flow.**
  - A closure write the rule could not judge hid a later proven reassignment. Now the walk
    goes on.
  - A closure's own second assignment was not judged. Now its body is walked as it runs.
  - A raw block's comment that named the binding hid its writes. Now only its code counts.
  - Any word that held `goto` counted as an edge. Now only the word `goto` does.
- **The lift.** `with_needed_mut` misplaced `mut` after a multibyte comment, since a
  span's column is no byte offset. Now it uses token byte ranges.
- **Kept, and documented in §2.1.**
  - The rule reads every syntactic path, with no constant folded.
  - An out-argument writes on every path through its call.
  - Pattern bindings have no `mut` to say.

## 4. Consequences

- A `let` written after it holds a value must say `mut`, as in Rust. The 354 v78 files the
  compiler now refuses are older lifts written before the lift put the `mut` back (§2.3). A
  relift writes the `mut`.
- `missing_mut` is gone from `LINT_RULES`. An `antics-lint: allow(missing_mut)` comment now
  draws `unknown_lint_rule`. No source in the repository has one.
- Every statement whose call holds a `match` / `if` in an argument that is not a runtime
  parameter, and that the existing split did not take, is lowered on a copy of the
  lowerer. That copy is kept when it builds. The cost is one clone of the lowerer's state
  per such statement, not a second lowering. No v78 or open-pack statement is distributed
  by the new rule.
- Two branching arguments in one builtin call, which the split used to nest silently, are
  refused where the call does not build as written.
