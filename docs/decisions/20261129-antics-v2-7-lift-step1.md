# `lift --v2` v2.7 step 1A: settled gaps after the code proof, a kept `stack_obj` save, raw literal comparisons, `for` cursors read by a `local:` field

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/decompile.rs`
  - new `tests/integration/v2_7_lift_step1.rs` (plus its `main.rs` line)
  - `tests/integration/v2_5_lift_locals.rs`: the temporary #515 lint filter goes
  - no edits to `ast.rs`, the parsers, `lower/**`, `fmt.rs`, `lint.rs`, `verify.rs`,
    `open-pack/` or `docs/roadmap.md`
- **Track:** Track 9 (`lift --v2`), `.antics` v2.7 step 1A
- **Builds on:**
  - [`20261127-antics-v2-6-lift-finale.md`](20261127-antics-v2-6-lift-finale.md) (#517: the
    baseline `lift-v2-6-final-*`);
  - the v2.7 parity census (2026-11-28, reported to the coordinator), which sorted the 612
    behavioral raw-fallback trees by cause and measured each change below in scratch copies.

As before, nothing changes what is claimed about a tree. Every tree is rebuilt and checked,
strict or `--behavioral`. A tree is idiomatic only when its code is proven Identical or
Equivalent, and a tree that a change breaks falls back.

## Context

The census found 53 of the 612 behavioral raw-fallback trees structured (the other 559 are
CFGs the structurer gives up on, which step 1B's labelled `break`/`continue` addresses):

| cause | trees |
|---|---:|
| a `STR#` table the rebuilt object does not reproduce, checked before the code proof | 23 |
| a hoisted `stack_obj` save dropped while a loop still restores from it | 18 |
| a comparison of two literals, which v2 folds away | 8 |
| Global 34 scratch-pointer redirection the checker does not model | 2 |
| a `for` loop whose body reads its cursor through a `local:` field (seen as a locals shortfall) | 1 |
| a kind-4 indexed tree whose rebuild appends a node | 1 |

## Decision 1: sound and `STR#` gaps are settled after the code proof

`check_tree` used to return Inconclusive for a sound gap (a Play Sound Event whose FWAV event
the rebuilt object names differently) or a string gap (a Show String, Set Action String,
private Dialog or Run Tree By Name reading a `STR#` table the rebuilt object does not
reproduce) before it compared code. A tree with such a gap was never proven, so it walked
the whole fallback chain to raw, and was no more proven there.

Both gaps now sit with `object_gap` in `Model::settled_gap`, which `check_all` applies only
to a tree whose code is proven:

- Like `object_gap`, both are members of the object: the FWAV events (`sound` members) and
  the `strings` tables, each written from the object's chunks. No spelling of a tree changes
  them, so no fallback could close the gap.
- The tree keeps its spelling, and its check is Inconclusive with the same reason as
  before. No new proof is claimed: report totals of identical, equivalent and inconclusive
  do not move.
- A tree whose code is not proven is unproven as before, and walks the chain.

## Decision 2: a hoisted `stack_obj` save is written when a loop still restores from it

`hoisted_self_save` finds a tree whose first statement saves `stack_obj` only for `for`
loops to restore from. The translator then leaves the save to v2, which writes its own for a
`for` loop. When a loop restoring from the save is not written as a `for`, its restore still
reads the local, and nothing saved it:

- the zero-local `for` (PR F) is an extra idiom, so a tree written without the extras keeps
  the loop a `while`;
- a loop the plan writes raw keeps its restore as raw text.

The translator now counts the `for` loops that consumed a hoisted restore. When that count
is not the loops `hoisted_self_save` saw, the tree goes in `Generated::saves_dropped`. The
first step of the unproven chain, `Plan::keep_save`, then writes the tree's first statement
from then on (`saves_kept`). The step is tried once per tree, and the checker still decides.

A kept save is written as its own statement, before the rest of the body is translated.
Otherwise the first loop, when its cursor is a numbered local, would take the save as its
own `for` save. v2 would then write that save into a slot of the loop's own, and a later
loop restoring from the kept local would read a word nothing wrote. The checker would refuse
such a round, so this costs a spelling, not a proof (review round 1).

## Decision 3: comparisons of two literals go raw when a round writing one is not proven

The original's Expression node for `1 < 2` runs: it sets the branch result and may leave the
scratch pointer as a later node reads it. v2 folds a literal condition away
(`try_fold_literal_cond`), so the rebuilt tree has no node there. The translator notes a tree
that writes such a comparison (`Generated::literal_compares`). `Plan::keep_literal_compares`
writes those comparisons raw from then on (`literal_compares_raw`). It runs after the
idiom-dropping steps and before `other_order`, so a tree that proves with the fold keeps it.
A `match` on a literal compares literals in each arm's test, so it is noted the same way, and
a tree in `literal_compares_raw` writes it as its `if` chain (review round 2).

## Decision 4: a `for` loop's body may not read its cursor through a `local:` field

`for_each_core` refuses a loop whose body names the cursor or saved local: v2 gives a `for`
loop its own cursor slot. It looked only at operands (`stmt_operands`), not at the frame
locals a primitive reads through its other fields. So one behavioral tree's body read the
cursor as `relationship(.., local: 1)`. Its `for` moved the
cursor to another slot, and the checker found the paths apart: Set To Next wrote local 4,
where the original wrote local 1.

That was the census's "locals shortfall" tree. The idiomatic round was not proven, so
`fix_locals` froze its header at the original's locals. The plain level, which names two
more words, then could not build, and the tree went raw.

`stmt_frame_locals` now lists the frame locals a statement may read besides its operands,
following the verifier's `primitive_frame_uses`:

- `local:` fields, each under the mode or flags that read it: a relationship's (directions
  2 and 3), an animation's events (flag `0x20`), Set To Next's (mode 9), Find Location's
  (flag 1), Create Object's (modes 8 and 9), Set Headline's (kind 7, index 2), Push
  Interaction's icon (flag 1), and Make New Character's three;
- Special Effect's duration under flag `0x20`, Push Interaction's object under flag 2;
- operands held outside `stmt_operands` (Get Distance To, Find Best Object, UI Effect,
  Test Sim Interacting With, Set To Next's destination, Get Direction To, a relationship's
  value, Set Motive Change).

A Dialog, a Set Action String and a raw op may read any local, so a body holding one is never
a `for`. The loop is then written as the `while` it is, and the tree is proven idiomatic.

The gates follow the verifier's `primitive_frame_uses`. A field the mode does not read parses
as local 0, which is where a hoisted save usually lives; counted as a read, it took the loop
out of the save's count, and the tree went raw in strict mode (review round 2).

## Decision 5: the #515 filter goes

`v2_5_lift_locals` filtered out the `manual_raw_has_builtin` advice for raw `local[N]`
stores. #517 writes those stores natively, and every fixture now lints clean under #515's
linter, so the filter is dropped.

## Results

Full corpus, 1,192 candidates, base `lift-v2-6-final-*` (#517), new
`cache/track9/lift-v2-7-step1-*`:

| | behavioral before | behavioral after | strict before | strict after |
|---|---:|---:|---:|---:|
| trees | 26,206 | 26,206 | 26,206 | 26,206 |
| identical | 1,143 | 1,143 | 4,735 | 4,735 |
| equivalent | 6,401 | 6,401 | 2,809 | 2,809 |
| inconclusive | 18,661 | 18,661 | 18,661 | 18,661 |
| DIFFERENT | 0 | 0 | 0 | 0 |
| idiomatic | 25,593 (97.66%) | 25,643 (97.85%) | 24,461 (93.34%) | 24,511 (93.53%) |
| raw-fallback trees | 612 | 562 | 1,744 | 1,694 |
| inline raw statements | 10,397 | 10,453 | 31,575 | 31,678 |
| errors / timeouts | 0 | 0 | 0 | 0 |
| `fmt --check` dirty | 0 | 0 | 0 | 0 |

- No object loses an identical, proven or idiomatic tree in either mode.
- Inline raw rises by 56 (behavioral) and 103 (strict) because 50 whole raw trees became
  idiomatic: their literal comparisons, and statements around the restored save, stay raw.
- In a 49-object subset holding the 53 structured trees, the gap, save and literal steps
  recovered 23 + 18 + 8 = 49 trees, and Decision 4 the 50th.

## Left for later

- **2 Global 34 trees** (Track 8): the checker needs a model of the scratch-pointer
  redirection, or the trees need byte-identical pins.
- **1 kind-4 indexed tree** (Track 8): the rebuild appends a `return true` node (12 entries
  for 11), so an out-of-range index would run differently. The string gap hid that until
  this step; the tree stays raw and Inconclusive.
- **559 unstructured trees** (step 1B): labelled `break`/`continue` and node splitting.
