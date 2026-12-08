# `sims-antics-lift`: `.antics` v3.2 Wave 6D-Lift: Tails in `unsafe` and Before Footers, `Mutex` Lock Fields

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the lifter (`crates/sims-antics-lift/`): `decompile/tidy.rs`, new
  `decompile/tidy/mutexes.rs`, `decompile/ladder.rs`, and tests in
  `decompile/tests/{wave6b_lift, wave6d_lift}.rs` and
  `tests/integration/v3_2_wave6d_lift.rs`. `sims-antics`, `sims-antics-lint`,
  `sims-antics-verify`, `sims-vm` and `open-pack/` are not changed.
- **Builds on:** [Wave 6D-2B-Prep](20261208-antics-v3-2-wave6d2b-prep-compiler-polish.md)
  (tails in a final `unsafe { }` block, the `dead_nodes` footer on its own line),
  [Wave 6D-1](20261208-antics-v3-2-wave6d1-mutex-and-mir-drop.md) (`Mutex<T>` fields and
  guards), [Wave 6B-2](20261207-antics-v3-2-wave6b2-enums-and-names.md) (`#[rel_row]`), and
  [Wave 6B-Lift](20261207-antics-v3-2-wave6b-lift.md) (bare tails).
- **Bound:** the lifted corpus keeps its proofs: behavioral 26,206 / 26,206 trees proven, and
  strict 26,195 / 26,206 with no tree lost and none different.

## 1. Problem

Wave 6B-Lift writes a value tree's final `return X;` as the bare tail `X`. Two places kept
the `return` because the language did not allow a tail there yet:

- a strict body that the register quarantine wraps whole in `unsafe { }`;
- a body ending in a `dead_nodes { .. }` footer (the formatter wrote `true dead_nodes {`).

Wave 6D-2B-Prep lifted both limits. The v89-6c2 corpus (main at #906) still had them:
in strict mode 1,936 bodies ended `return ..;` before a footer, 953 ended in an `unsafe`
block whose last line was a `return`, and 323 more ended in an `if` / `else` chain before a
footer.

The brief also asked for three measurements, each with a lift where the corpus supports a
clean one: attribute words used as balanced locks (`Mutex<()>` / `Mutex<ObjectId>`),
relationship columns written as raw numbers (`#[rel_row]`), and leftover
`last_result_overwriters` uses in `decompile/`.

## 2. Tails in `unsafe` blocks and before footers (both modes)

`tail_edits` (`tidy.rs`) finds the tail of a value tree's body. Three changes:

- **A footer is passed over.** When the body's last item is a `dead_nodes {` block at the
  body's indentation, the tail is looked for in the item before it. This applies only at the
  body level, so a `dead_nodes` block nested inside a branch is not treated as a footer.
- **A final `unsafe {` block is entered.** If the body (or a chain branch) ends in a block
  that opens with the bare line `unsafe {`, its own last statement is the tail. This
  matches the parser's `tails_to_returns`, which reads a tail there since Wave 6D-2B-Prep. A
  `let x = unsafe {` block is not entered. Neither is an `unsafe` block that does not end
  the body: the parser refuses a tail there.
- **A diverging branch keeps its statement.** In a final `if` / `else` chain, a branch that
  ends in `panic!();`, `return error;`, or a `return ..;` that cannot be a tail keeps it.
  The other branches still take their tails: `if !wash() { panic!(); } else { true }`. A
  chain where every branch diverges, or where a branch ends in an ordinary statement, is
  left alone.

As before, the edits are grouped by function. A group is kept only when the whole file
builds the original bytes (`keep_joint`, at most 8 builds). The parser turns each tail back
into the `return` it replaced, so the trees keep their nodes in strict mode too. The ladder
then formats to a fixed point (`format_settled`). `check-corpus` re-checks that formatting
in both modes.

## 3. `Mutex` lock fields (both modes)

### 3.1 What EA objects do: measured

`cache/track8/v90-6d/locks.py` classifies every `i16` struct field of the v89-6c2 lifts by
its stores and reads. The `…` rows under a class can overlap.

| Field class | Strict | Behavioral |
|---|---:|---:|
| Struct fields | 4,136 | 4,262 |
| Written at all | 3,380 | 3,531 |
| Written only with 0 / 1 | 1,551 | 1,570 |
| … also read other than as a zero test | 464 | 536 |
| … cleared by a tree that never sets it (cross-tree unlock) | 620 | 548 |
| … set by a tree that never clears it | 278 | 289 |
| … only ever cleared | 135 | 144 |
| … set and cleared within one tree | **54** | **53** |
| Written only with 0 / an object ID | 49 | 48 |
| … read other than as a zero test | 16 | 16 |
| … set by a tree that never clears it | 32 | 32 |
| … cleared by a tree that never sets it | 1 | 0 |

None of the single-tree fields is a lock. A lock tests the word and leaves when it is
held, and not one of them does. They are busy flags, set without a test and cleared on some
exits but not others (for example a `?` exit that skips the clear), or state flags that the
test tree reads.

A second pass looked for the acquire shape itself: `if w != 0 { exit } w = v;`. It found 4
sites in strict mode and 11 in behavioral mode, in 7 objects:

- a death-state flag that stays set;
- two arcade cabinets whose holder word is copied into another attribute and released by
  another tree;
- an oven that stores a parameter (an ingredient slot), not a holder;
- `-1` stores in two sculptures.

None of them is a mutex. So the EA corpus has **0** fields that are honest `Mutex` locks.
This matches the brief's expectation: EA split acquire and release across trees, or used
multi-value states.

### 3.2 The pass: open-pack round trips

The compiler does build this shape. Since Wave 6D-2A, open-pack's seats, beds, the bookshelf
and others take `Mutex<()>` guards, and their builds lift back as raw lock code:

```rust
if self.attr_0 != 0 {
    return false;
}
self.attr_0 = 1;
..
self.attr_0 = 0;
true
```

`mutex_fields` (`tidy/mutexes.rs`) proposes one rewrite per struct field. Each proposal is
kept only when the object builds the original bytes (`Model::mutex_locks`, at most 8
builds; it runs just before the tails). A field is proposed only when all of these hold:

- **Acquire.** Each tree that sets the word does so once, as exactly
  `if self.f != 0 { EXIT } self.f = V;` (or `if !(self.f == 0)`). `EXIT` is one `return ..;`,
  `return;` or `panic!();` line. `V` is `1` in every tree (giving `Mutex<()>`), or a live object's ID
  `x.id` in every tree (giving `Mutex<ObjectId>` and `try_lock(x.id)`). A stored local, a
  number, or `stack_obj.id` is not a holder.
- **Release.** Every `self.f = 0;` in that tree lies inside the guard's scope, which runs
  from the acquire to the end of its block. These clears are deleted, because the guard's
  drop emits them. The byte check then proves they stood exactly where the drop puts them:
  before every exit, and nowhere else.
- **Lifecycle.** A clear outside a guard's scope is accepted only in `init` or `reset`,
  which clear every mutex word themselves (whether or not they also take the lock).
- **Reads.** Every other mention of the field is a zero test (`self.f != 0`, `== 0`,
  `!(..)`). Each one becomes `self.f.is_locked()` or `!self.f.is_locked()`. It is rewritten
  only where no tighter operator takes the field alone: `a + self.f != 0` is refused. A line
  that tests two lock fields takes both rewrites.
- **No other way to the word.** No mention through another receiver (`obj.f`), and no
  mention outside a tree. No numbered cell `attr[N]` (raw blocks included) whose index is
  the field's slot or is not a number. The slot is counted from the struct's field sizes.
  A `type_attr[N]` cell is the type's table, not an instance slot. No raw `scope(..)`
  operand anywhere in the file: one can name an attribute through a cursor (`scope(22, 0)`
  writes the stack object's slot 0, and the stack object may be `self`). No
  `impl Default`.

The byte check settles the rest. Releases that sit elsewhere, `?` exits without a clear, or
an Init that does not clear the word all change the bytes, and the proposal is dropped. A
proven rewrite therefore compiles to the original program.

One limit remains. A tree in *another* file (a global or semi-global) could still store into
this object's word by number. The lift cannot see that code. The `Mutex` type is a claim
about the code in this file only, and the byte proof does not depend on it.

When two fields are written in one file, each guard is named for its field
(`_attr_0_guard`), because two guards in one scope may not share a name.

**Result on open-pack.** The 27 objects' sources declare 23 `Mutex` fields in 21 objects.
Lifting each object's build gives back 12 in strict mode and 13 in behavioral mode:

| | Strict | Behavioral |
|---|---|---|
| Recovered in both | bench, bookshelf, cot, dining chair, dining table, front door, houseplant, mirror, sofa, toilet | same |
| Recovered in one mode | chess table (1 of 2), stereo (1 of 2) | easel, shower, tv |
| Refused | counter, mailbox, meal plate, stove, trash can, wall phone | counter, mailbox, meal plate, stove, trash can, wall phone, chess table, stereo |

The refusals are byte refusals or text the pass does not take; none is a wrong
acceptance. Two were checked by hand. The mailbox clears the word and then computes its tail
(`slot_0 != 0`). A guard computes the tail before it drops, so the store and the read
swap places. The
trash can's rewrite builds a different Init: the original stores another word first, and
the mutex's clear comes first in Init's prefix. Its build is right to differ.

One known refusal: the chess table's second lock
(`challenger_seated`) unlocks on two branches that join before the tail. Its build emits two
clears, and a guard emits one before the shared `return`, so the bytes differ. That refusal
is correct.

## 4. `#[rel_row]`: measured, not lifted

The lift already writes `RelColumn::Daily` / `Lifetime` / `Flags` (columns 0–2) where the
std enum names them. What is left are scripts' own columns, written as numbers:

| | Behavioral | Strict |
|---|---:|---:|
| `.column(3)` | 73 | 81 |
| `.column(4)` | 15 | 15 |
| Files | 27 | 27 |

Nothing in the object says what column 3 or 4 means: no label table, no name. Their use
differs from object to object. A per-file
`#[rel_row] enum Columns { Column3 = 3, Column4 = 4 }` would only restate the number, so
the lift writes no `#[rel_row]` enums. Naming these columns needs per-object knowledge, so
it is left to hand-written ports.

## 5. `last_result_overwriters`

Its one use in `decompile/` is in `cache.rs`, in the per-callee cache key
(`is_overwriter`). It is live: strict mode observes the last branch result, and the key must
change when the set of overwriting callees changes. Wave 5D-4 already excluded the key in
behavioral mode. Nothing is dead, so nothing is removed.

## 6. Scorecard

The full 1,191-object lift, v89-6c2 (main at #906) → v90-6d (this change). Lifts are in
`cache/track8/v90-6d/f3-{beh,strict}`, on main at #908. They are byte-identical to the
same lift before that rebase (`f2-*`). `score3.py` counts lines. Verdicts are the batch
totals, and `vcmp.py` compares them file by file.

| | Strict before | Strict after | Behavioral before | Behavioral after |
|---|---:|---:|---:|---:|
| Proven trees (of 26,206) | 26,195 | 26,195 | 26,206 | 26,206 |
| Identical / equivalent | 24,278 / 1,917 | 24,278 / 1,917 | 2,449 / 23,757 | 2,449 / 23,757 |
| Inconclusive / omitted / different | 10 / 1 / 0 | 10 / 1 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| Files with fewer proven trees | – | 0 | – | 0 |
| `return true;` / `return false;` lines | 29,580 | **25,679** | 24,571 | **24,539** |
| `return ..;` lines (any value) | 37,518 | **31,956** | 27,129 | **27,094** |
| Bare `true` / `false` tails | 11,546 | 15,447 | 13,686 | 13,718 |
| `Mutex<` fields / `try_lock(` / `is_locked()` | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| `#[rel_row]` / `.column(N)` | 0 / 96 | 0 / 96 | 0 / 88 | 0 / 88 |
| `unsafe` lines | 30,514 | 30,514 | 21,864 | 21,868 |
| `dead_nodes` footers | 3,425 | 3,425 | 3 | 3 |
| `check-corpus` failures / unformatted / lint errors | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| `check-corpus` warnings | 8,399 | 8,399 | 6,988 | 6,988 |
| Lift + check wall time | 9:57 | 10:06 | 11:16 | 12:05 |

Strict mode loses 5,562 `return` lines; 3,901 of them were `return true;` / `return false;`.
Behavioral mode changes little, because its proofs rarely need a whole-body quarantine or a
footer. Its `unsafe` count moves in 5 files: in 4 of them a quarantine that held the whole
body now covers only an `if` condition and one later block, which is one line more. Both
after-times were measured while a `cargo test` build ran alongside. The `Mutex` pass adds at most 8
builds, and only to an object that has a candidate field.

`Mutex` fields stay at 0 on the EA corpus, as §3.1 predicts. The open-pack round trip
(§3.2) is where they appear.

## 7. Review

One Sol round (GPT-6.2 Sol, high effort) audited commit d91c71e99: tails and footers,
`Mutex` soundness, and other bugs. It reproduced each claim against the compiler.

- **Tails:** no accepted rewrite changes control flow or breaks formatter idempotence. A
  footer opener carrying a comment (`dead_nodes { // note`) is not passed over, so its
  `return` stays. The lifter never writes that comment, so this is left as is.
- **Fixed, soundness:** a raw `relationship(.., value: scope(22, 0))` writes the stack
  object's slot 0, and the stack object can be `self`. The pass did not see it, so a
  lock field could be written as a `Mutex` while raw code still stored into its word. The
  bytes matched, but the type claimed something false. Any raw `scope(..)` operand now
  refuses every field in the file.
- **Fixed, missed lifts:**
  - `type_attr[0]` matched as an `attr[0]` cell and blocked a field.
  - An `init` / `reset` that clears the word and then takes the lock was refused.
  - A line testing two lock fields kept only one rewrite.
  - A unit tree's `return;` exit was not taken as an acquire's exit.

Each fix has a unit test in `decompile/tests/wave6d_lift.rs`. The `return;` exit also has a
compile round trip in `tests/integration/v3_2_wave6d_lift.rs`.

## 8. Consequences

- Strict bodies now end in tails inside quarantine blocks and before footers. A `return`
  stays only where a branch does not reach a tail (loops, `match` arms, raw blocks) or the
  byte check refuses one.
- The lifter recovers `Mutex` fields from builds of code written with them. On the EA corpus
  it writes none, and §3.1 records why.
- Follow-ups:
  - Behavioral mode could accept a lock rewrite whose unlocks join differently (the chess
    table) under an equivalence proof instead of byte identity.
  - Script relationship columns need names from per-object research before `#[rel_row]` can
    say anything.
