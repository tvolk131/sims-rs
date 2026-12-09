# `sims-antics-verify`: `.antics` v3.3 Wave 5E-2: Verifier Speed and the Scratch-Pointer Audit

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the verifier (`crates/sims-antics-verify/`) only:
  - `verify/live/conditions.rs`: `PathCond`, `Facts::extension`, `Delta`;
  - the new `verify/memo.rs`, used by `verify/combined.rs`;
  - `verify/live.rs`, `live/explore.rs` and `live/bisim.rs`, which keep a path's condition
    as a `PathCond`;
  - `verify/live/values.rs` (`scratch_effect`, §2.5);
  - unit tests in `conditions.rs` and `memo.rs`, and one integration test in
    `tests/integration/live_equiv/live.rs`.

  `sims-antics`, `sims-antics-lift`, `sims-antics-lint`, `sims-vm` and `open-pack/` are not
  changed.
- **Builds on:** [Wave 6G-2](20261208-antics-v3-2-wave6g2-lifter-call-with-temps.md) §5,
  whose scratch-word demotion the verifier limits (§2.5 here).
- **Bound:** no verdict changes. On the benchmark below, every live check returns what it
  returned on main, and the lifted output is byte-identical to main's, behavioral and
  strict.

## 1. Problem

The benchmark is a 40-object lift at `-j4`, `+1.99.0`, on main at #917. It includes the six
heaviest objects of the lift corpus. Lifting it spends most of its verification time in the
live checker (`check_bhav_live_equivalent`):

| | calls | live-check time | Equivalent | Inconclusive |
|---|---:|---:|---:|---:|
| behavioral | 1,858 | 47.4 s | 1,629 | 229 |
| strict | 1,530 | 36.5 s | 231 | 1,299 |

Profiles (`sample`) of the live checker showed two costs:

- **Re-solving every path condition.** `Explorer::branch` asks `decide` whether the path's
  condition already settles each new branch. `decide` solved the whole condition again
  (`Facts::solve`), and that was 69% of the checker behavioral and 55% strict. On the
  heaviest object, a solved condition had 264 literals on average. So a path paid
  O(n²) to reach length n. The solver's maps (`BTreeMap` ranges and exclusion sets) made
  most of that allocation and freeing.
- **Asking again.** Strict lifting proves a tree against the original once per candidate
  rewrite of its object. 454 of the 1,530 strict calls repeat an earlier call's inputs
  exactly, and they cost 12.2 s. Behavioral has 4 such calls.

## 2. Decision

### 2.1 Incremental path-condition facts (`PathCond`)

A path's condition is now a `PathCond`. It keeps the literals, which are only ever
appended, and what solving a prefix of them found. `decide` brings that up to date literal by
literal, with `Facts::extension`, and solves the whole condition again only where the
extension cannot say exactly what a new solve would find.

`Facts::extension(literal)` returns the change one more literal makes, when it is certain. It
applies only when both of the following hold:

- no operator term is pinned (`Facts::leaf_pins`);
- the literal is `l < r` or `l == r` (not taken true between two symbols, which would join
  classes), and each side is a literal or a symbol whose class is an unpinned leaf.

Then the literal reads the same in every round of the solve. Every other literal reads in
each round as it did, and a class's range only narrows from round to round. So:

- an atom the facts already decide the literal's way changes nothing;
- a bound on one class that leaves it at least two values only narrows that class's range,
  and no round pins anything new;
- anything else that does not conflict joins the other atoms.

A flag test, a join of classes, an operator term or a pinned class on either side, a
conflict, or a range left with one value or none, returns `None`, and the condition is
solved again. The full argument is in `Facts::extension`'s documentation.

A unit test checks this against the full solve. It solves every prefix of 3,000 random
conditions, in three modes:

- over leaves, operator terms and small literals;
- over leaves only;
- mostly `leaf != c`, with long conditions that cross the delta bound of §2.2.

Each path follows the branch its condition allows, as an explored path does, and conditions
are forked and read at random points. The extended facts must print the same as the solved
ones. The test also asserts that the extension and the delta merge are both exercised.

### 2.2 Shared facts, per-path changes (`Delta`)

Copying the solved facts at every split was the next cost. A first version updated them in
place, behind `Rc::make_mut`, and clones and frees of the maps then took about 40% of the
checker. Now the paths of a split share the solved facts (`Rc<Facts>`). Each path keeps the
changes it has made since, in a small `Delta`, where a later entry stands over an earlier one
and over the facts. Past 32 changes they are folded into a new copy of the facts.

### 2.3 First-value index

`decide` first looks for the atom among the literals as written, and the first literal on it
wins. That was a linear scan of the whole condition at every branch. `PathCond::find`
answers from a shared index of each atom's first value, which covers the literals up to some
length, and scans only the literals after that. Past 32 unindexed literals, they are added to
a copy of the index. The unit test checks it against the scan.

### 2.4 Verdict memo (`memo.rs`)

`check_bhav_equivalent_combined` asks `memo::check_live_memoized` for the live verdict. The
memo is process-wide, behind a `Mutex`, and keyed by every input of the check:

- both trees, every field (`BhavChunk` has no `PartialEq`, so `same_chunk` compares
  `id`, `label`, `format`, `kind`, `args`, `locals`, `revision`, `trailing` and every
  instruction);
- both `LiveContext`s, whole (`==`);
- the `LiveOptions`, whole.

A hash of the trees, the options and the contexts' shape picks the candidates, and only an
entry whose key compares equal field for field is reused. The live checker reads no clock,
environment or global state, and iterates only ordered maps, so its verdict is a function of
these inputs. That holds across objects and threads too. Two objects share a verdict only when
they pass the same trees in the same contexts, so nothing an object assumes reaches another.

It keeps at most 2,048 verdicts and about 64 MiB of keys, estimated with each context's
printed size, and drops the oldest first. A key over 4 MiB is not kept. Contexts equal to one
of the newest 8 entries' are shared rather than copied. A poisoned lock turns the memo off.
The lookup does not hold the lock while checking.

### 2.5 Part B: the scratch-pointer check

Wave 6G-2 §5 found that the verifier refuses to delete a scratch word stored just before a
primitive or call, because the deleted `Expression` leaves the scratch-pointer state
`Expression` where the other tree leaves `Inherited`. The audit is against `sims-vm`
(`World::scratch_ptrs`, per object):

- Only two things read the state: an `Expression` with a Global 34 right operand
  (`expression.rs:34`, which traps without the SET bit, writes through the argument slot
  under `ARG_SLOT` and redirects under `EXPRESSION`), and `UI Effect` (`ui_effect.rs`,
  which needs the SET bit). Only removal and creation clear it, and saves record it
  (`save_restore.rs:198`).
- `Inherited` stands for any of `0`, `SET`, `SET|EXPRESSION`, `SET|ARG_SLOT` and
  `SET_TO_NEXT`. Each differs observably from `Expression`: the trap, the argument-slot
  write, or the redirect.

**The general relaxation is unsound, and is not made.** Under the default options:

- A call can fault before its tree's first node, when the frame push finds the stack full
  (`MAX_STACK`, `interpreter/frames.rs`). The object then keeps the state.
- The callee itself may read Global 34 first.
- A primitive that yields (Animate Sim 44, Idle 17, ...) lets the game save, and runs event
  trees in the object's own stack.
- Remove Object Instance 18 may clear the state.
- Any primitive's fault exit keeps the state, for the object's next Global 34 reader and
  the save.

Every one of these happens to the state as it is before the node, so the difference is
observable.

**The narrow relaxation is made.** `scratch_effect` already lists the primitives that
neither read nor change the state. It now also lists four that return `bool`, never yield,
run no tree, remove no object and leave `scratch_ptrs` alone:

- Change Suit/Accessory 6 (`change_suit.rs:41`);
- Set Balloon/Headline 41 (`headline.rs:126`, whose `wake` only sets a countdown and a
  Sleep's parameter);
- Notify Stack Object out of Idle 49 (`notify.rs:37`);
- Add/Change Action String 50 (`action_string.rs:80`, whose `format_text` takes the
  machine by shared reference).

The state before them is now compared only where it can show: after them, and at their
fault exits.

On the benchmark this changes no verdict. Each of these primitives can fault, and the lift
observes the state at fault exits (`observe_fault_scratch_pointer`), so the difference moves
to the fault exit. Where Action String follows, the next difference is the frame word itself,
which its `$Local` formatting may read. So the 6G-2 demotions stay blocked for reasons the
lift cannot remove. The relaxation shows only under `--ignore-fault-scratch-pointer`.

The new integration test `primitives_that_never_read_the_scratch_pointer_pass_its_state_on`
checks both directions:

- **Positive:** for 6, 23, 41, 49 and 50, a test before the primitive is `Equivalent` with
  the fault exit unobserved, and `Inconclusive` with it observed. Without the change in
  `scratch_effect`, the positive assertion fails.
- **Negative:** Remove 18, UI Effect 34, Animate Sim 44 and a call stay `Inconclusive`.

## 3. Results

TIMINGS

Live-check time, from timing each call on the benchmark (machine shared with other work, so
the per-call totals are noisy but in step with the profile):

| | main | branch |
|---|---:|---:|
| behavioral | 47.4 s | 18.1 s |
| strict | 36.5 s | 7.8 s |

Both runs return the same verdict and reason (first 90 characters) for every call. The
lifted directories and summaries are byte-identical to main's.

## 4. Rejected

- **A memo of solved facts by literal set.** Behavioral live time went from 47.4 s to
  77.7 s, with a 4.7% hit rate: conditions rarely repeat as sets, and keying them costs
  more than solving.
- **An identical-bytes fast path in the verifier.** Every caller already returns before the
  verifier for the same bytes in the same context: the lifter's `check_tree` (`Identical`)
  and `rebuild_equivalent`, and `compare_bhav` for `.iff` files. The same bytes in different
  contexts are not trivially equivalent.
- **A persistent (shared) literal list.** Copying the literals at a split is about 15% of
  the checker now. But every finished path needs its own `Vec` for its summary anyway, so
  this would save at most half of that.
- **Relaxing `Expression` against `Inherited` in general:** §2.5.

## 5. Tests

- `verify::live::conditions::tests::path_cond_extension_matches_full_solve` (§2.1 to §2.3).
- `verify::memo::tests`:
  - every input takes part in a match;
  - bounded eviction by count and by weight, and keys over the bound are not kept;
  - the hash is a function of the inputs;
  - contexts are shared.
- `live_equiv::live::primitives_that_never_read_the_scratch_pointer_pass_its_state_on`
  (§2.5).
- The existing `sims-antics-verify` and `sims-antics-lift` suites, including every
  counterexample and soundness test, pass unchanged.
