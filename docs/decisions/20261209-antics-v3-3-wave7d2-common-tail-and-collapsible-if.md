# `sims-antics-lint` / `sims-antics-lift`: `.antics` v3.3 Wave 7D-2: Common Tails and Joined `if`s

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the linter and the lifter only.
  - Lint: `hoist_common_tail` (`common_tail.rs`) widened from a body's tail `return X;` to
    any shared one-line last statement, anywhere in a block. A new AST-only entry point,
    `lint_v2_common_tail_candidates` (`LintMode::CommonTailCandidates`), returns the
    untried `hoist_common_tail`, `collapsible_if` and `collapsible_else_if` fixes.
    `gates_lift_rewrites` no longer counts `hoist_common_tail`.
  - Lift: a new pass, `Model::final_common_tails` (`decompile/polish.rs`), called from
    `finish_finalize_lift` just before `let_branch_inits`. `behavioral_fixes_gated`
    (`decompile/idioms.rs`) is `behavioral_fixes_in` with rules the gate may let grow.
  - `sims-antics`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** strict keeps a rewrite only where the object builds the same bytes.
  Behavioral keeps one only where its tree is proven equivalent, every verdict stands as it
  did (a strict `Identical` tree stays `Identical`), and no gated lint rule reports more.

## 1. Problem

A lifted chain often ends every branch in the same statement, because the original wrote it
as two nodes:

```rust
if globals::with_selected_sim() {
    if sim.motive.mood >= Tuning::E16 {
        break;
    }
    self.attr_4 = 0;
} else {
    self.attr_4 = 0;
}
```

The reader wants the statement once, after the chain, and the `if` it leaves joined:

```rust
if globals::with_selected_sim() && sim.motive.mood >= Tuning::E16 {
    break;
}
self.attr_4 = 0;
```

`hoist_common_tail` covered only a body's last `return X;`. Lowering already builds a
shared tail as one node, so the hoist builds the same bytes for an unpinned tree. A tree
that keeps the original's layout (`keep_layout`, or a pinned `node_order`) has the two
copies as two nodes, and the hoist builds other bytes there: only a behavioral proof can
keep it.

## 2. Decision

### 2.1 `hoist_common_tail`, any shared last statement

A chain is an `if` / `else if` / `else` that ends in a non-empty `else`, or a `match` with a
`_` arm. Its tail `T` is a one-line statement that ends at least two branches: an
assignment, a call, `return ..;`, `break ..;`, `continue ..;`, `panic!()`, a one-line
`unsafe { .. }`, or (at a body's tail) the tail value. Every other branch must leave the
chain (`return`, `break`, `continue`, `panic!()`): no path through it reaches what follows.
The fix deletes `T` from each branch that ends in it and writes it once after the chain.
An `else` left empty is dropped; a `match` arm left empty is `{}`.

Left alone:

| Case | Why |
|---|---|
| `T` is a `let` or opens a block | its binding would outlive the branch |
| `T` names a binding a branch declares (`let`, guard, `if let`, a `match` arm's name) | after the chain the name is another binding, or none |
| `T` names a block `const` | the parser already put in the values, so a branch's `const` would change meaning after the move |
| `T` shares its line, or has a comment on its line or the line above it (`//`, `/* .. */`) | the comment would stay behind |
| A branch other than a `match` arm or the last `else` would be left empty | `if c {}` says nothing |
| A bare `return;` at a body's tail | that is a `needless_return` |
| The chain is inside a guard scope (`on_drop`, `try_lock`) | nothing moves across or within a guard's scope |
| The chain is an `else`'s only statement (`else if`, on one line or two) | what follows it is not what follows its branches; `collapsible_else_if` joins first |
| A test holds a block (`if unsafe { .. } == 1 {`) | its braces are not the branches'; the chain's `}` must end its line |

The lint reports a hoist only where its trial builds the same bytes, as a secondary
proposal (built after every other rule's, so it never takes a build another rule needs).
The walk checks every statement, not only a body's last.

### 2.2 The lift's common-tail rounds

`final_common_tails` runs in both modes:

1. **Byte-checked rounds.** `common_tails` (the lint's byte-checked `hoist_common_tail`,
   `collapsible_if` and `collapsible_else_if` fixes, outermost first), then `never_loops`
   where they changed the text. Strict mode stops here.
2. **Behavioral rounds** (at most 4). The untried candidates go to
   `behavioral_fixes_gated`, which groups them by tree, bisects, and keeps a tree's fixes
   only where its proof holds. A round ends with another byte-checked pass, so a hoist
   exposes a join and a join exposes the next hoist.

In these rounds `collapsible_if` and `collapsible_else_if` may grow in the gate: a hoist
leaves the join it exposes, and the next round settles it. The final text is still
rebuilt, every kept tree is re-proven, and every verdict must stand.

### 2.3 The lift gate

`gates_lift_rewrites` now passes `hoist_common_tail`. The earlier behavioral passes
(`label_blocks`, `same_exit_guards`, ...) rewrite chains whose branches may end alike. With
the widened rule, counting those findings as growth refused their rewrites: on a 41-object
sample, labelled blocks rose from 80 to 91. The late common-tail pass settles the shared
tails, so the gate need not.

## 3. Results

Full relift of all 1,191 objects, before (Wave 7C-2) and after (this wave). Counts are
lines or occurrences in the lifted sources. A "shared-tail chain" is an `} else {` whose last
statement is the one before it; a "`&&` test" is an `if` line holding `&&`.

| Metric | Behavioral before | Behavioral after | Strict before | Strict after |
|---|---:|---:|---:|---:|
| Proven trees | 26,206 / 26,206 | 26,206 / 26,206 | 26,195 | 26,195 |
| Identical / equivalent | 2,391 / 23,815 | 2,395 / 23,811 | 24,278 / 1,917 | 24,278 / 1,917 |
| Inconclusive / omitted / different | 0 / 0 / 0 | 0 / 0 / 0 | 10 / 1 / 0 | 10 / 1 / 0 |
| Total lines | 851,488 | 847,231 | 967,622 | 964,835 |
| `else` blocks | 20,622 | 20,160 | 26,136 | 25,965 |
| Shared-tail chains | 1,098 | 649 | 2,158 | 1,583 |
| `&&` tests | 5,084 | 5,200 | 3,643 | 3,718 |
| `else if` | 9,561 | 9,612 | 6,454 | 6,528 |
| `loop {` | 8,054 | 7,972 | 6,732 | 6,479 |
| `)?` | 29,775 | 29,376 | 22,294 | 22,277 |
| `unsafe` blocks | 26,957 | 26,695 | 32,355 | 32,297 |

So 449 behavioral and 575 strict shared-tail chains hoisted, and 116 behavioral and 75 strict
`if`s joined with `&&`. The `loop {` drop is `never_loops` dissolving a loop that only
existed to `break` to a shared tail. The `)?`, `assert!` (101 → 87) and `.on(` (one file)
drops are statements written once instead of in each branch.

Behavioral idiom floors:

| Idiom | Floor | After |
|---|---:|---:|
| `for obj in SetToNext::` | ≥ 803 | 803 |
| `.on(` | ≥ 3,397 | 3,398 |
| `let x = if` | ≥ 207 | 207 |
| `let x = match` | ≥ 56 | 56 |
| `#[slot(N)]` | ≤ 3,372 | 3,372 |
| `raw { }` | ≤ 804 | 804 |
| Labelled blocks | ≤ 898 | 898 |
| `Option` trees | ≥ 405 | 405 |

`check-corpus` on both modes and on `open-pack/objects`: 0 check failures, 0 unformatted,
0 lint errors, 0 files `lint --fix` would change. `open-pack` builds byte-identical to
`main`, passes 604 / 604 tests, and `verify` reports 0 violations.

## 4. Review

One review round found six issues, all fixed with tests:

- a two-line `else` / `if` read as a chain of its own;
- a tail naming a block `const`;
- a brace in a test read as the chain's;
- a block comment above a tail;
- a chain inside a guard scope;
- the join gate in the behavioral rounds.

The review also showed that two candidates that do not overlap can still conflict: the outer
`else`'s join removes braces, and the inner hoist inserts after its chain. The walk now
offers no hoist for an `else`'s only chain, so the candidates never pair them. `lint --fix`
re-verifies the whole batch, so it was already sound.

One older strict expectation changed on purpose: arms that share a tail
(`v2_3_lift_strict_leap`) now lift as an `else if` chain with the tail once after it, not
as a `loop` that each arm `break`s out of. The tree stays `Identical`.
