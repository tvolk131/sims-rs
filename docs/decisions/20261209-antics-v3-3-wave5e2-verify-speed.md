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
- **Bound:** the speedups change no verdict. The scratch-pointer relaxation (§2.5) can only
  turn `Inconclusive` into `Equivalent` where the VM proves it. On the benchmark below, every
  live check returns what it returned on main, and the lifted output is byte-identical to
  main's, behavioral and strict.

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

It keeps at most 2,048 verdicts and at most 64 MiB of keys, and drops the oldest first. A
context's weight is eight times its printed length. Every element of its maps, sets and
vectors prints as at least two characters, and is stored in at most 56 bytes, since B-tree
nodes are at least half full. A new key that would add over 4 MiB is not kept.

A context equal to one of the newest 8 entries' contexts is shared rather than copied. It is
weighed once while any entry uses it, and its weight is freed with the last entry that
uses it.

The lock is held only for the lookup, the search for contexts to share, and the insert. The
check itself, copying the key and weighing new contexts all happen outside it. A poisoned
lock turns the memo off.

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

Under the default options, the state before them still shows at their fault exits. So the
relaxation applies where both trees enter the primitive in the same state, and only one
sets it again after. That is the case where one tree has a test after the primitive that
the other leaves out.

The 6G-2 demotion is the other case: the scratch word's test before the primitive is deleted.
The two trees then enter in different states, and each of these primitives can fault, so the
lift's `observe_fault_scratch_pointer` still sees the difference there. Where Action String
follows, the next difference is the frame word itself, which its `$Local` formatting may
read. So the 6G-2 demotions stay blocked for reasons the verifier cannot remove, and on the
benchmark the relaxation changes no verdict. Without the fault exit observed
(`--ignore-fault-scratch-pointer`), it covers the demotion case too.

The new integration test `primitives_that_never_read_the_scratch_pointer_pass_its_state_on`
checks both directions:

- **Positive:** for 6, 23, 41, 49 and 50:
  - a test before the primitive in one tree only is `Equivalent` with the fault exit
    unobserved, and `Inconclusive` with it observed;
  - a test after the primitive in one tree only, both testing before it, is `Equivalent`
    under the default behavioral options.

  Without the change in `scratch_effect`, the positive assertions fail.
- **Negative:** Remove 18, UI Effect 34, Animate Sim 44 and a call stay `Inconclusive`.

## 3. Results

The benchmark was run three times, main and the branch back to back each time, with the
`sims-antics` release binary at `-j4`. The third round used the final branch, after review.
The machine was shared with other work (load average 60 to 170), so wall times are noisy;
user CPU is steadier.

| benchmark | main wall | branch wall | main user | branch user |
|---|---:|---:|---:|---:|
| behavioral, round 1 | 97.7 s | 87.3 s | 135.5 s | 110.2 s |
| behavioral, round 2 | 67.0 s | 54.7 s | 126.6 s | 100.7 s |
| behavioral, round 3 | 66.7 s | 56.8 s | 130.7 s | 102.7 s |
| **behavioral, mean** | **77.1 s** | **66.3 s (−14%)** | **130.9 s** | **104.5 s (−20%)** |
| strict, round 1 | 57.8 s | 36.0 s | 100.1 s | 80.1 s |
| strict, round 2 | 42.9 s | 44.7 s | 97.6 s | 83.6 s |
| strict, round 3 | 45.0 s | 39.1 s | 103.0 s | 88.8 s |
| **strict, mean** | **48.6 s** | **39.9 s (−18%)** | **100.2 s** | **84.2 s (−16%)** |

In every round, the branch's lifted directories and its summary log are byte-identical to
main's, behavioral and strict (`diff -rq`, `cmp`).

The open pack is too small for the changes to show (10 runs each, mean):

| command | main wall | branch wall | main user | branch user |
|---|---:|---:|---:|---:|
| `sims-antics verify open-pack` (99/99) | 0.32 s | 0.36 s | 0.26 s | 0.26 s |
| `sims-antics test open-pack` (604/604) | 1.08 s | 1.03 s | 0.77 s | 0.74 s |

Time in the live checker alone, summed over its calls, from a build (not committed) that
timed each call. It is noisy like the rest, but in step with the profiles:

| | main | branch |
|---|---:|---:|
| behavioral | 47.4 s | 18.1 s |
| strict | 36.5 s | 7.8 s |

The instrumented builds returned the same verdict and reason (first 90 characters) for every
call as main.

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
  It keeps up to four sibling branches alive, each with literals of its own, and switches
  between them. Each one's literals, index and facts are checked again at the end, so
  nothing one branch adds may reach the others.
- `verify::memo::tests`:
  - every input takes part in a match;
  - bounded eviction by count and by weight, and keys over the bound are not kept;
  - a shared context is weighed once, its weight is freed with its last entry, and a
    context's weight covers what it stores;
  - the hash is a function of the inputs;
  - contexts are shared.
- `live_equiv::live::primitives_that_never_read_the_scratch_pointer_pass_its_state_on`
  (§2.5).
- The existing `sims-antics-verify` and `sims-antics-lift` suites, including every
  counterexample and soundness test, pass unchanged.
