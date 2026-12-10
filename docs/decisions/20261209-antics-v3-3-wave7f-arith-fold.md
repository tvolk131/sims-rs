# `sims-antics-lift`: `.antics` v3.3 Wave 7F: Arithmetic Folds, Single-Use Bindings and Walk Commutes

*Decided 2026-12-09.*

- **Status:** Accepted
- **Builds on:** [Wave 7E-2](20261209-antics-v3-3-wave7e2-dup-else-and-or-arms.md)
  (duplicated `else`s, same arms, narrowed contexts) and the `cursor_walk` rule that writes a
  `SetToNext` step loop as `for obj in SetToNext::..`.
- **Scope:** the lifter only.
  - A new module, `decompile/arith_lets.rs`, adds two passes to the ladder
    (`decompile/ladder.rs`): `Model::arith_lets`, after `let_branch_inits` (then
    `mut_bindings` again where it changed the text), and `Model::walk_commutes`, just before
    the cursor passes (`cursor_walks`, `cursor_targets`, `mut_cursors`, now one function,
    `cursor_passes`, which the ladder may run twice; section 2.3).
  - `behavioral_fixes_gated` (`decompile/idioms.rs`) becomes a wrapper of
    `behavioral_fixes_accepting`, which takes one more per-tree test a kept fix must pass.
  - `let_branch_init.rs` shares its token reader (`Source`) and `lets_needing_mut`.
  - `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** as in Wave 7E-2. Strict keeps a rewrite only where the object builds the same
  bytes. Behavioral keeps one only where its tree is proven equivalent, every verdict stands
  as it did, and no gated lint rule reports more.

## 1. Problem

The lift writes arithmetic as the machine computes it, one step to a statement:

```rust
let mut slot_1 = 60;
slot_1 -= self.attr_2;
slot_1 /= Tuning::E0;
slot_1 -= 1;
```

A value computed only to be returned or stored is bound first:

```rust
let slot_0 = 4 - self.attr_2;
Some(slot_0)
```

A walk whose loop starts with a counter is left as a step loop, because the counter's
initialization sits between the cursor reset and the `while`:

```rust
stack_obj = 0;
let mut n = 0;
while SetToNext::person().step() {
    ..
}
```

A reader wants:

```rust
let slot_1 = (60 - self.attr_2) / Tuning::E0 - 1;

Some(4 - self.attr_2)

let mut n = 0;
for obj in SetToNext::person() {
    ..
}
```

## 2. Decision

### 2.1 Folds (both modes)

The compiler lowers a left-nested chain of arithmetic and bitwise operators over plain
operands straight into its destination (`lower_arith_into_dest`): `x = (a + b) * c` builds
`x := a; x += b; x *= c`, the nodes the statements built. So a fold usually builds the same
bytes and is checked by bytes in both modes.

`let mut x[: T] = a;` or `place = a;`, followed by adjacent compound assignments of the same
target, becomes one statement. The operands taken are atoms: a literal (`-1` included), a
constant path, or a place (a name, a field of one, an element at a constant or named
index). The expression is parenthesized where Rust would read it otherwise, and where either
operator is bitwise and they differ (`(a + 2) & 7`, which a reader may misread without them).

Left alone:

| Case | Why |
|---|---|
| An operand that is not an atom (`x += a * b`) | the compiler needs a scratch local for it |
| An operand naming the target (`x += x`) | the fold would read the new value |
| A field or element target with a non-constant later operand | a later read of a place may be the target itself |
| The cursor (`stack_obj`) | the walk passes read its writes |
| A comment between the statements | it would be lost |
| More than 2 parentheses, or a line over 100 characters | it reads worse than the statements |

The fold drops `mut` where no later write needs it (the rule `lets_needing_mut` reads, with
that fold alone applied), and `mut_bindings` then settles any `mut` a fold left needless
elsewhere. A `let` drops a `: i16` annotation; where that build is refused the fold is tried
again keeping it. Other annotations stay.

The compiler refuses some folds, and they stay as written (no behavioral fallback was
needed to find them):

- a `random(n)` base: it is drawn into a scratch local and copied (one more local, one more
  node);
- a `#[temp(k)]` binding or an assignment whose operand reads a foreign object's field: the
  compiler lowers it in place only where no read may fault;
- a division or remainder by a non-constant into a non-fresh destination (it may trap);
- a person, motive, data, global or scope cell, which the compiler never writes in two steps.

Each round may spend 24 trial builds. A fold is kept where the object still builds the bytes
it built and no lint rule that gates the lift's rewrites reports more.

### 2.2 Single-use bindings (behavioral)

A `let x = <chain>;` (no slot, no temp, at most 60 characters of value) followed at once by
`Some(x)`, `x` as the tail, `return Some(x);`, `return x;` or `place = x;`, with no later
mention of `x` in its block (a raw block naming `x`, its frame word or any `local[N]` counts
as one), moves its value into that use. Each one is a fix given to
`behavioral_fixes_accepting`, kept per tree where:

- the tree's proof holds, as in every behavioral pass; and
- the tree takes no more nodes and no more locals than before.

The second test keeps the pass from adding a scratch local. Storing into a cell the compiler
never writes in two steps (a person's field, an advert's word) takes a local of its own, which
takes the binding's place: the counts do not grow, and the rewrite is kept. A store whose
value it computes in place drops the copy node.

### 2.3 Walk commutes (behavioral)

`stack_obj = 0;` followed by pure initializations, then `while SetToNext::..step()`, has
the initializations moved above the reset. A pure initialization reads and writes nothing but
its own binding: `let [mut] x[: T] = <constant>;`, `let x: T;` or `x = <constant>;` (never the
cursor). The commute is proposed only where the `cursor_walk` rule (`lint_v2_cursor_walks`),
run on the commuted text, then writes that loop as a walk, and is kept where its tree's proof
holds. `cursor_walks` writes the walks right after.

A walk changes more than its loop. While a body has no walk, `mut_cursors` names its cursor
as a handle of its own (`#[stack_obj] mut obj`, `let mut obj: Object = 0;`), and the body's
other reads and moves of the cursor go through it. With a walk they stay raw, in `unsafe`,
and a tree's cursor parameter that loses its `mut` changes how its callers are written. An
early relift showed it: five files gained a walk and lost a handle, one of them 32 `unsafe`
blocks in the callers of one tree. So the ladder runs the cursor passes (`cursor_walks`,
`cursor_targets`, `mut_cursors`) with the commutes and, where any were kept, again without
them, and keeps the commutes only where the file reaches the cursor through no more
`unsafe` blocks and no more raw `stack_obj` words (`raw_cursor_uses`). The gate is per file:
the callers are where a cost shows.

A labelled loop (`'l: while ..`) commutes the same way, its label staying on the loop. All
the commutes of a file are applied together for the lint, and each is matched to the walk
whose first edit starts at its `stack_obj = 0;` in the commuted text.

## 3. Results

A full relift of the 1,191 objects, v99-7e (Wave 7E-2) to v100-7f, at 2026-12-09.

**Verdicts.** Behavioral: 26,206 of 26,206 trees proven, 2,394 identical and 23,812
equivalent, 0 inconclusive, 0 omitted, 0 different. Strict: 24,278 identical, 1,917
equivalent, 10 inconclusive, 1 omitted, 0 different. Both as in v99-7e. `check-corpus` on
both corpora and on `open-pack/objects`: 0 check failures, 0 unformatted, 0 files with lint
errors, 0 files `lint --fix` would change; the warning counts did not move.

**Shapes** (counts over each corpus; "`x = a; x op= b;`" is an assignment followed by
compound assignments of the same place):

| Count | Beh v99 | Beh v100 | Strict v99 | Strict v100 |
|---|---:|---:|---:|---:|
| `let mut x = a; x op= b;` | 1,544 | 706 | 537 | 409 |
| of them two or more `op=` | 419 | 202 | 120 | 93 |
| `x = a; x op= b;` | 758 | 402 | 1,305 | 660 |
| `let x = a op b;` | 269 | 1,034 | 236 | 364 |
| `Some(<arith>)` | 1 | 7 | 0 | 0 |
| `let mut obj: Object = 0;` | 574 | 566 | 564 | 564 |
| `for obj in SetToNext::` | 803 | 876 | 660 | 660 |
| `unsafe {` | 26,665 | 26,603 | 32,293 | 32,293 |
| Lines | 845,009 | 843,253 | 964,147 | 963,108 |

The brief's examples now read `Some(4 - slot_0)`, `advert.delta[7] = 60 - slot_0;` and
`sim.job_performance = 100 - slot_0;`.

What stays is what the compiler refuses to lower in place (2.1): `random(n)` bases,
`#[temp(k)]` bindings reading a foreign object's field, division by a non-constant, and
person or motive cells. Strict keeps fewer folds than behavioral: its `#[slot(N)]` lets are
assignments to a declared local, and the per-tree inlining is behavioral only.

**Floors.** Every other count the floors read did not move in either corpus: `.on(`,
`raw {}`, `#[slot(N)]`, `let x = if` / `match`, `&&` / `||` tests, `let` chains, labelled
blocks, `Option` trees, uninitialized `let`s, `#[temp(N)]`, `call_with_temps!` and the
context declarations. Per file, no count fell and no `raw {}`, `#[slot(N)]` or `unsafe` count
rose, but one: a behavioral file has one `unsafe` block more, where a walk's commute named
the cursor a handle (`let mut obj: Object = unsafe { stack_obj };`) and its later reads,
written `stack_obj` before, now read the handle.

**`open-pack/`.** It builds byte-identical to v99-7e, its 604 tests pass, and `verify`
reports no violation.

## 4. Review

One review round: three findings, each fixed with a test. It found no precedence or `mut`
error and no path that keeps a behavioral rewrite without its proof.

| Finding | Fix |
|---|---|
| A commute that changes its range's length (a blank line after the reset) shifts the walks after it, so matching walks by the original offsets could keep the wrong loop's commute | each commute's reset is placed in the commuted text, and a commute is kept only where a walk's first edit starts there |
| A raw block after the use could still read the binding (its frame word, or a `local[N]`), so the candidate was proposed and refused by the build | a raw block that names the binding, its frame word or any `local[N]` counts as a later mention |
| A labelled loop (`'l: while ..`) was never commuted, though the walk rule takes it | the label and its `:` may sit between the last initialization and the `while` |

Found by the relift, after the review: the walk commutes cost the cursor handles of five
files (section 2.3), now gated on the file's raw cursor uses.

Added with them: a ladder test (strict folds, only behavioral inlines) and a fold with
negative divisors (`self.a / -3 / 2 - -4`).

## 5. Residuals

- The folds the compiler refuses (2.1) stay as statements. Folding them would need the
  compiler to lower those chains in place; this wave changes no compiler.
- An inlined binding must be used by the very next statement. A pure statement between them
  ends the search.
- A commute moves only constant initializations. An initialization that reads a field may
  read what the walk's reset changes.
