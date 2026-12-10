# `sims-antics-lift`: `.antics` v3.3 Wave 7G-2: `SetToNext::..first()` in the Lift

*Decided 2026-12-10.*

- **Status:** Accepted
- **Builds on:**
  - [Wave 7G-1](20261209-antics-v3-3-wave7g1-option-object.md): `SetToNext::X(..).first()`, `Some(mut o)` cursor handles, `first()?`, `.is_some()` / `.is_none()` tests and the statement attribute `#[stack_obj]`;
  - [Wave 7F](20261209-antics-v3-3-wave7f-arith-fold.md): the outcome gate on raw cursor uses.
- **Scope:** the lifter only.
  - A new module, `decompile/first_finds.rs`, adds one pass, `Model::first_finds`. The ladder (`decompile/ladder.rs`) runs it after the late lint fixes and the typed temp calls, before `final_common_tails`, `let_branch_inits` and `arith_lets`. `mut_bindings` runs again after `arith_lets` when either pass changed the text.
  - `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** as in Wave 7F. Strict keeps a rewrite only where the object builds the same bytes. Behavioral keeps one only where its tree is proven equivalent, every verdict stands as it did, and no gated lint rule reports more.

## 1. Problem

The lift writes "the first object of a kind" as the engine runs it: a cursor reset, then one
`SetToNext` step.

```rust
let mut obj: Object = 0;
if !SetToNext::guid(GUID).step(&mut obj) {
    return false;
}
obj.attr[2] = 1;
```

Where the cursor has no handle, the reset is a raw register write in a quarantine:

```rust
unsafe {
    stack_obj = 0;
}
if SetToNext::guid(GUID).step() {
    ..
}
```

v100-7f has 594 such `let mut obj: Object = 0;` handles in behavioral mode and 564 in strict, and 828 / 859 raw `stack_obj = 0;` resets. Wave 7G-1 gave the front end the same two nodes as one expression, `SetToNext::X(..).first()`, an `Option<Object>`. The lift did not write it yet.

## 2. Decision

### 2.1 The forms

The pass finds a reset and the statement right after it whose first operand is a step of the
reset's handle. That operand may sit under a `!`, or on the left of `&&` / `||`. Each site takes
the first of these forms that fits:

| Site | Written |
|---|---|
| `if S.step(&mut obj) [&& c] { .. obj .. }`, `obj` read only in the test after the step or in the block | `if let Some(obj) = S.first() [&& c] { .. }` (a `let` chain) |
| `if !S.step(&mut obj) { leave } .. obj ..`, `obj` read only after the statement | `let Some(obj) = S.first() else { leave };` |
| the same with `panic!()` (a tree's error exit) or `return None` (an `Option` helper) as the leave | `let obj = S.first()?;` |
| a test whose object nothing reads: an `if`, a `return`, a tail, a `let` value | `S.first().is_some()` / `.is_none()` |

`Some(mut obj)` (and `let Some(mut obj)`) is used where the handle is written or stepped again in
its scope. The `mut` is settled once the rounds are done: a later round may rewrite the inner
reset and step that needed it, and a `mut` left with no write is dropped where the bytes match.

The resets are:

- `let [mut] obj: Object = 0;`;
- `obj = 0;`, a handle declared before and reset again;
- `stack_obj = 0;`, alone or as the only statement of an `unsafe { }` block.

A reset by register takes only the test forms.

Each site is refused where its spelling would not compile or would read differently:

- the object is read after an `if let`'s block, in its `else`, or in a failed search's block;
- a binding sits under `||` (a `let` chain takes `&&` only);
- the `if !step` block does not leave;
- a comment sits between the reset and the step.

A `while` / `loop` over steps is a walk: `for obj in SetToNext::..` (Wave 7F's commutes) takes it,
never `first()`.

A later `let` of the same name ends the scope that the "read after" check scans, since the old
binding is dead there. The pass runs in up to three rounds: a site whose handle the next site
reads (`obj = 0;` and its step) becomes one once that site is written.

### 2.2 `#[stack_obj]`: proven unneeded in behavioral mode

At every handle site the step names its destination (`.step(&mut obj)`, the flag `0x80`). The
byte-identical spelling therefore pins the statement:

```rust
#[stack_obj]
let Some(obj) = SetToNext::guid(GUID).first() else {
    return false;
};
```

Behavioral mode first tries each site without the attribute. Its `first()` steps with the
default destination, which is also the cursor, so the bytes differ only in that flag.
`sims-antics-verify` proves the tree equivalent at 574 of the 648 behavioral sites (section 3).
The other 74 keep `#[stack_obj]` from the pinned round that follows, which is also the only
round in strict mode. A site reset by register that steps with `.step()` needs no attribute in
either mode.

### 2.3 Commutes above the reset (behavioral)

The Plain spelling also moves the pure statements between the reset and the step above the
reset. These are constant initializations, `let x: T;` and `#[slot(N)]` lets. The Wave 7G-1
survey counted 137 such sites.

Not moved:

- a declaration of an `Object` handle;
- a write to a name that may be a handle (`x: Object`, `Some(x)`, `for x in`), because a handle names the cursor;
- an uninitialized `let x: T;` that the target statement assigns, because `let_branch_inits` folds that into `let x = if ..;` after this pass. The first relift showed a fold lost there.

### 2.4 Gates

- **Pinned rounds:**
  - the object builds `recompiled`'s bytes;
  - no lint rule that gates lift rewrites reports more;
  - `narrow_contexts` proposes no fewer `&` contexts. The rule reads the attribute's `stack_obj` as a use of the object, and the first strict relift lost one `&self` there.
- **Quarantines:** an `unsafe { }` block that a site leaves naming no raw register is unwrapped in the same candidate (the `unused_unsafe` fix), so the lint gate sees no new finding.
- **Outcome:** as in Wave 7F, the whole pass is undone where the file reaches the cursor through more `unsafe` blocks or raw `stack_obj` words than before.

## 3. Results

A full relift of the 1,191 objects, v100-7f (Wave 7F) to v101-7g2, at 2026-12-10.

**Verdicts.** Both as in v100-7f.

- **Behavioral:** 26,206 of 26,206 trees proven, 2,394 identical and 23,812 equivalent, 0 inconclusive, 0 omitted, 0 different.
- **Strict:** 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different.

`check-corpus` on both corpora and on `open-pack/objects` found 0 check failures, 0 unformatted files, 0 files with lint errors and 0 files `lint --fix` would change. The warning counts did not move.

**Shapes.** A `#[stack_obj]` column counts sites with the attribute.

| Count | Beh v100 | Beh v101 | Strict v100 | Strict v101 |
|---|---:|---:|---:|---:|
| `let mut obj: Object = 0;` (any handle name) | 594 | 376 | 564 | 364 |
| `let obj: Object = 0;` | 4 | 4 | 0 | 0 |
| raw `stack_obj = 0;` | 828 | 676 | 859 | 753 |
| `if let Some(obj) = ..first()` plain / `#[stack_obj]` | 0 | 57 / 9 | 0 | 0 / 23 |
| `if let Some(mut obj) = ..first()` plain / `#[stack_obj]` | 0 | 18 / 13 | 0 | 0 / 7 |
| `let Some(obj) = ..first() else` plain / `#[stack_obj]` | 0 | 122 / 1 | 0 | 0 / 101 |
| `..first()?` | 0 | 0 | 0 | 0 |
| `.first().is_some()` plain / `#[stack_obj]` | 0 | 235 / 44 | 0 | 18 / 159 |
| `.first().is_none()` plain / `#[stack_obj]` | 0 | 142 / 7 | 0 | 0 / 189 |
| `let` chains | 3 | 9 | 2 | 9 |
| `unsafe {` | 26,603 | 26,534 | 32,293 | 32,233 |
| Lines | 843,253 | 842,541 | 963,108 | 962,970 |

**No `?` sites.** No search in the corpus leaves by `panic!()` or by a helper's `return None` when it fails. Every such leave is `return false` / `return` from a tree, which `?` does not spell.

**What stays.**
- **Walks:** `while` / `loop` over steps.
- **Searches that read the object after an `if let`'s block or in its `else`**, which no `Option` form spells without an `Option<Object>` local (Wave 7G-1 kept none).
- **`!S.step(&mut obj) || .. obj ..` tests.**
- **Sites with a call or a field read between the reset and the step.**
- **`stack_obj = 0;` before `find_best_object`**, which is not a `SetToNext` search.

**Floors.** No other count the floors read moved in either corpus:

- `for obj in SetToNext::`, `.on(`, `raw {}`, `#[slot(N)]`;
- `let x = a op b;`, `let x = if` / `match`;
- `&&` / `||`, uninitialized `let`s, `#[stack_obj] mut` parameters;
- the context declarations.

Per file, no count fell and no `raw {}`, `#[slot(N)]` or `unsafe` count rose.

**`open-pack/`.** It builds byte-identical to v100-7f, its 604 tests pass, and `verify` reports no violation.

## 4. Review

One review round: five findings, each fixed with a test. The reviewer found no runtime change that got past the byte check or the proof.

| Finding | Fix |
|---|---|
| A behavioral candidate in a quarantine (`unsafe { stack_obj = 0; n = 2; if !S.step(&mut stack_obj) .. }`) was refused for the `unused_unsafe` it left | each Plain candidate carries the unwrap of the block it empties, as one edit; the pinned rounds unwrap only blocks holding a kept site |
| A comment inside replaced text (in the step's arguments, before a `?` block, in `Some(mut /* .. */ obj)`) was dropped | a site, or a `mut` drop, whose replaced text holds a comment is refused |
| A write through parentheses (`(obj) = ..`, `&mut (obj)`) was not seen, so the candidate said `Some(obj)` and failed to build | both count as writes; a call's or pattern's parentheses (`Some(obj) =`) do not |
| An explicit empty `else {}` after a leaving block gave `let .. else { .. }; else {}` | an `if` with any `else` token is refused for `let .. else` |
| A later `let obj: Object = <value>;` that is not a reset counted as a read of the old handle | any later `let` of the name whose value does not read it ends the scope |

Found by the relifts, before the review:

- the attribute's `stack_obj` cost one `&self` (now gated on `narrow_contexts`);
- a commuted `let x: T;` cost one `let x = if` fold (no longer commuted);
- a stale outer `Some(mut obj)` after a later round (now settled).

## 5. Residuals

- **`#[stack_obj]` stays at the 74 behavioral sites where the proof did not hold without it, and at every strict handle site.** Its flag is the step's only byte difference, so an attribute-free strict spelling would need the front end to infer the destination. This wave changes no compiler.
- **A `#[stack_obj] mut obj: Object` parameter whose only writes were a reset and a step keeps its `mut`.** `needless_mut` settles `let`s only.
- **A search whose object is read after its `if` needs an `Option<Object>` local, or a handle declared before the `if`.** The first is out of 7G-1's scope. The second is what the lift writes today.
- **`if c && S.step(&mut obj)`, where the step is not the first operand, is not a site.**
