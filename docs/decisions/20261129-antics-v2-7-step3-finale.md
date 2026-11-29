# `lift --v2` v2.7 Step 3: a labelled structurer with node splitting, #532's spellings, idioms given back statement by statement

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/structure_lift.rs` (the labelled structurer)
  - `crates/sims-antics/src/v2/decompile.rs` (labels in the translator, the spellings, the
    per-statement idiom switches and [`restore_idioms`], the size notes)
  - new `tests/integration/v2_7_step3.rs` (plus its `main.rs` line)
  - `tests/integration/v2_lift_wave2.rs`: one fixture kept its loop raw with a
    `breakpoint`, which is now written natively. It uses a primitive the lift still keeps
    raw instead.
  - No edits to `v2/lint.rs`, the compiler or lowering, `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 9 (`lift --v2`), `.antics` v2.7 Step 3
- **Builds on:**
  - [`20261129-antics-v2-7-compiler.md`](20261129-antics-v2-7-compiler.md) (#532: labelled
    loops and blocks, nesting 300, the native spellings);
  - [`20261129-antics-v2-7-lift-step1.md`](20261129-antics-v2-7-lift-step1.md) (#531: the
    baseline `lift-v2-7-step1-*`).

As before, nothing changes what is claimed about a tree. Every tree is rebuilt and checked,
in strict mode and in `--behavioral` mode. A tree is idiomatic only when its code is proven
Identical or Equivalent. A tree that a change breaks falls back.

## Decision 1: a labelled structurer after the clean one

`Model::build` tries the clean structurer (`lift_bhav_structured_in_node_order`) first. When
that structurer gives up, it now tries `lift_bhav_structured_labelled` before falling back
to the labeled CFG.

**Structuring.** The structuring is Ramsey's (*Beyond Relooper*, 2022), over the dominator
tree:

- A node that a back edge targets heads a `'l: while true { }`. A back edge to it is
  `continue 'l;`.
- A node with more than one forward predecessor closes a `'b: { }` that its immediate
  dominator opens. A forward edge to it is `break 'b;`.
- Every other node is written inline, in its predecessor's arm.

**Loop exits go outside the loop.** A loop holds only its natural loop: the nodes that reach
a back edge without leaving through the header. Its exits are the dominator-tree children
outside the natural loop. They become blocks around the loop.

A first version put every node the header dominates inside the loop, as Ramsey does. That
nested `animate` wait loops 24+ levels deep, and v2 then took about 10 s per compile round
(one object went from 2 s to more than 400 s). With natural loops, that object lifts in 1.8 s.

**Irreducible flow.** An irreducible graph is first made reducible by T1/T2 node splitting:

- The candidate chosen is the one with the fewest copies to make: `(preds − 1) × region size`.
- Its region is copied once for every predecessor but the first.
- The split graph may hold at most 245 nodes (`LABELLED_MAX_NODES`), the clean structurer's
  budget.

**Post-passes.** Each post-pass only removes text:

- A jump that falls through anyway is dropped.
- A block that nothing leaves is unwrapped.
- A block left by a single top-level `if c { break 'b; }` becomes `if !c { .. }`.
- A block whose breaks all sit in a tail loop is merged into the loop's breaks.
- `loop { if c { break; } .. }` becomes `while !c { .. }`.
- When both arms of an `if` are jumps, it is written `if/else`. This avoids lint's
  `redundant_bool_return` on `if c { return true; } return false;`.

**Labels.**

- Only a construct that a jump names gets a label, so no label goes unused.
- A `continue` to the innermost loop, with no block in between, is written bare.
- Nesting may go to 150 levels (`LABELLED_MAX_DEPTH`), under v2's limit of 300.

**In the translator.**

- `'l: while c`, `'l: loop` and `'b: { }` are written with their labels, and so are
  `break 'l;` and `continue 'l;`.
- A labelled construct is undone and written raw when a raw statement inside it jumps to its
  label, since labels do not cross `raw { }`. The translator rolls back the lines, ranges and
  counters it wrote, then calls `emit_raw`.
- No jump leaves an `animate` handler (a closure).

## Decision 2: #532's spellings, and the lift-only families

Each spelling sits under the wave 3 switch, so a tree that one of them breaks drops back.

| cell / form | spelling |
|---|---|
| scope 26 (BCON) with no name | `bcon[A]` |
| scope 21, words 0..=107 | `stack_obj.definition[N]` (the definition handle) |
| scope 22, argument `i` of the tree (not a handler's argument 0) | `stack_obj.attr[param[i]]` |
| scope 34, words 1..=15 | `neighborhood.data[N]` |
| scope 36 | `me.type_attr[N]` |
| Push Interaction with object or icon from locals | `object: local[N]`, `icon: local[M]`, `pad4: N` for an icon byte with flag 1 clear |
| Breakpoint with an invalid scope or padding | `breakpoint(invalid_scope: S, index: I, pad4..7:)` |
| scope 18 / scope 14 in object-context trees | `me.person[N]` / `me.motive[M]` |
| `return error;` in an `animate` handler with no enclosing cursor or `for` | `panic!();` and `f(..)?;` |

**Scope 35 is not spelled.** The #532 ADR (Decision 3, "lift-only families") says
`has_function[N] as i16` gives scope 35's word-valued comparisons. The compiler refuses it:
`'as i16' converts only a constant bool`. Scope 35's value compares stay raw. This step
reports the mismatch to Track 8 instead of working around it.

## Decision 3: idioms given back statement by statement

**The problem.** The fallback ladder turns an idiom switch off for a whole tree when the tree
does not build or is not proven:

- `drop_wave3`, `drop_wave2` (which also fixes the tree's locals), `drop_extras`;
- `keep_temps_raw`, for named temps calls.

The switch is never turned back on. The statement that broke may be one of many, or a later
step may have been the real fix.

The census on the 150 objects with the most inline raw found that about two thirds of their
raw statements (≈3,700 of 5,593) sit in trees with such a drop.

**The switches are now per statement.**

- The translator tracks the statement it is writing (`cur`, set per statement in `block`).
- The gates `extra()`, `wave2()`, `wave3()` and the named-temps test read the statement's own
  drops (`Plan::restored`) when it has any. Otherwise they read the tree's drops
  (`Plan::tree_drops`), as before. An `else if` condition reads the nested `if`'s, and the
  locals a builtin names are declared from its own statement's switches.
- A gate refused by the tree's switch notes the statement (`Generated::refused`).

**`restore_idioms`.** This step runs once the lift has converged:

- **Candidates.** Each proven, idiomatic tree with refused statements splits them into
  halves.
- **Rounds.** A round writes one part of each tree with no drops.
  - A part whose tree comes out no worse keeps it: same or better proof rank, and no more
    raw statements.
  - A part that does not is split again.
  - A single statement that still breaks tries smaller drop sets before keeping the tree's:
    wave 3; wave 3 and temps; wave 2, 3 and temps.
- **Build failures.** A build that fails proves nothing, so it undoes every part. The blamed
  tree's part splits (every part, when it blames no tree that has one); the others run again
  as they were. A part short of locals gets them instead, within the `frame_headroom` limit,
  and its round runs again.
- **Other trees.** If a tree with no part comes out worse, the round undoes every part.
- **Limits.** At most 24 builds (`RESTORE_BUILDS`).
- **The final check.** If the parts kept were never built together, one more build checks
  them. If any tree there is worse than at convergence, the converged plan and its results
  stand.

So the step can only keep a tree as it was or improve it.

**What it does not give back.** A named temps call copies the temps through frame locals.
The checker cannot prove the scratch-pointer state for those, so such statements keep their
drop. That is the right outcome.

## Decision 4: size notes match lint

- A labelled lift can build a tree past lint `frame_headroom`'s 200-node warning even though
  the original is within it, because node splitting copies nodes. Such a tree now gets its
  own `allow`: "the lifted control flow builds to this size". Five trees in the corpus
  (behavioral) need it, and none is past 251.
- The "original tree is this size" `allow` becomes a plain note where it would suppress
  nothing. This applies to one tree.

`loop_allows` does both, from the lint run it already makes.

## Results

Full sweeps of the 1,192 candidates:

- binary `cache/track9/bin/v27s3-final4`;
- outputs `cache/track9/lift-v2-7-final-{beh,strict}`;
- 12 workers, a 60 s timeout per object.

| | v2.6 final | step 1 | **step 3** |
|---|---:|---:|---:|
| **behavioral** identical / equivalent / inconclusive | 1,143 / 6,401 / 18,661 | 1,143 / 6,401 / 18,661 | 1,143 / 6,401 / 18,661 |
| DIFFERENT | 0 | 0 | **0** |
| idiomatic | 25,593 (97.66%) | 25,643 (97.85%) | **26,201 (99.98%)** |
| raw-fallback trees | 612 | 562 | **4** |
| inline raw statements | 10,397 | 10,453 | **4,616** |
| inline raw lines | | 53,178 | **48,198** |
| **strict** identical / equivalent | 4,735 / 2,809 | 4,735 / 2,809 | **4,803 / 2,741** |
| DIFFERENT | 0 | 0 | **0** |
| idiomatic | 24,461 (93.34%) | 24,511 (93.53%) | **25,039 (95.55%)** |
| raw-fallback trees | 1,744 | 1,694 | **1,166** |
| inline raw statements | 31,575 | 31,678 | **29,308** |

Across both modes and both baselines:

- **0** errors or timeouts (the slowest object took 48 s behavioral, 52 s strict);
- **0** `fmt --check`-dirty files;
- **0** objects that lose an identical, proven or idiomatic tree.

**Inline raw lines.** Strict inline raw lines rose (113,095 → 126,681) because 528 whole raw
trees became idiomatic trees that keep some inline raw. Their raw-fallback text, counted
before as raw-tree lines, is no longer counted as raw.

**The four behavioral raw-fallback trees:**

| tree | why |
|---|---|
| a kind-4 (indexed) tree | needs the deferred kind-4 form (Track 8) |
| two trees that read Global 34 | the verifier does not model the scratch pointer (Track 8, deferred in #532) |
| one 193-node irreducible tree | splitting it passes the 245-node budget |

**The strict raw-fallback trees** (1,166) are the existing strict node-layout gap. Of the
1,021 whose bodies the census script parsed:

- 979 lift cleanly (with no labels) in behavioral mode;
- 38 lift with labels;
- 4 are the raw trees above.

Strict compares node numbers and frame storage, and the pins cannot match these trees'
layout.

**Lint** (behavioral): 87 findings.

- 62 are `unbounded_loop_without_yield` on loops left by `break 'b;` or `return` inside a
  labelled block. Lint does not yet descend into `'b: { }` (Track 7; #532 Decision 4 notes
  the gap).
- The rest are of kinds already present at step 1: `manual_raw_has_builtin` 24 (67 at
  step 1) and `collapsible_if_chain` 1.

Strict has 289 findings:

- `manual_raw_has_builtin` 283 (275 at step 1);
- `unbounded_loop_without_yield` 6 (the same gap).

Step 1's one strict `frame_headroom` finding is gone.

## Gates

- `cargo fmt --all -- --check`
- `cargo clippy -p sims-antics --all-targets -- -D warnings`
- `cargo test --release -p sims-antics`
- open-pack:
  - the build is byte-identical to `cache/track9/openpack-v26-final`;
  - `lint --deny-warnings` and `fmt --check` are clean;
  - the spec runner passes 156 of 156;
- `scripts/check_repository.py --history HEAD`: 0 violations.

## Follow-ups

- **Track 8.** Either make `has_function[N] as i16` compile, or correct #532 Decision 3.
- **Track 8.** A callable name for lifecycle blocks. A call to one (`call 4103(temps)`)
  stays raw: about 200 statements in the behavioral corpus.
- **Track 7.** Lint should descend into labelled `'b: { }` blocks. That would end the 62
  behavioral (6 strict) `unbounded_loop_without_yield` false positives.
- **Track 9.** The strict node-layout gap, now the bulk of the strict raw-fallback trees.
- **Track 9.** `restore_idioms` stops at 24 builds. Objects with many dropped trees may have
  more to give back.
