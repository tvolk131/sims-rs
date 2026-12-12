# `sims-antics-verify`: A Soundness Audit Against `sims-vm`, and a Differential Fuzzer

*Decided 2026-12-12.*

- **Status:** Accepted
- **Scope:**
  - **Lockstep checker:**
    - `verify.rs`: `ProductState::scratch`, `LockScratch`, and the entry word of a local.
    - `verify/lockstep.rs`: the scratch pointer after a silent step, commuting comparisons, an
      assignment's destination bounds, `rhs_cannot_fail` and `scratch_differs_at_fault`.
  - **Lock prover:**
    - `verify/primitives.rs`: `primitive_may_trap_in_lock_prover`.
    - `verify/lock_proof.rs`: Run Functional Tree, Run Tree By Name mode 1, the frames of
      private calls, and the temps after a foreign call.
    - `verify/lock_state.rs`: `resolve_functional_tree` and `may_depend_on_identity`.
    - `verify/lock_ops.rs` (the lock-word scan) and `verify/lock_slice.rs` (the sliced
      exploration) handle the same calls in the same way.
  - **Tests:**
    - `verify/tests/soundness_audit.rs` (new): 17 regression tests.
    - `tests/integration/vm_diff_fuzz.rs` with `vm_diff_fuzz/{pairs,vm}.rs` (new): the
      fuzzer.
- **Not in scope:** `sims-antics`, the lift, the lint and `sims-vm`. No corpus file changes.
  One finding outside the verifier is recorded for a later wave (section 6).
- **Builds on:**
  - the lockstep checker;
  - the live checker and its behavioral relation
    ([`20261123-verifier-behavioral-mode.md`](20261123-verifier-behavioral-mode.md));
  - the interaction lock prover and its slice.

Every tree in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Lockstep checker against `sims-vm` | **5 bugs fixed** (section 2). A seeded fuzzer found 146 false `Equivalent` verdicts in 30,000 seeds, all from the plain lockstep checker. A review found the fifth. After the fixes there are none in 60,000 seeds. |
| Live and combined checkers | **No false verdict seen** in 60,000 seeds under either relation (section 4). One known gap is left to the port (section 5). |
| Lock prover's failure model | **Rewritten per primitive** (section 3.1). Unlisted primitives no longer count as sure to succeed. Each listed primitive now models the native failures that its operands and state decide. |
| Lock prover's calls | **7 bugs fixed** (sections 3.2–3.5). Run Functional Tree was taken as a plain primitive. Run Tree By Name mode 1 mapped the target's own attributes to the actor. Foreign calls kept the temps. Private callees got parameters they do not have. |
| Differential fuzzer | **Added** (section 4): 200 seeds in 0.7 s under `cargo test`, and any number with `SIMS_VERIFY_FUZZ_SEEDS`. |
| Corpus (`v115-10d2`) | **Unchanged** (section 7): `beh` 26,206/26,206 proven, `strict` 0 different, and both trees are byte-identical to the baseline. |

## 2. The lockstep checker

The plain lockstep checker (`check_bhav_equivalent`) walks the two trees in step. Either side
may take a *silent step*: an `Expression` that writes only a temp or a local the other tree
does not observe. The checker also folds and commutes comparisons into a canonical form. Five
gaps let it call trees equivalent that `sims-vm` tells apart. Each has a regression test in
`verify/tests/soundness_audit.rs` that fails without its fix.

### 2.1 The scratch pointer after a silent step

`sims-vm` evaluates `Expression` in a fixed order (`primitives/expression.rs`):

1. It reads the right operand, which may fail.
2. It sets the thread's scratch pointer to the `Expression` node.
3. It resolves and writes the left operand.

Global 34, UI Effect, a callee and the caller can all read the scratch pointer. The world
snapshot carries it too.

A silent step is an `Expression` on one side only, so after one the two sides' scratch
pointers can differ. The checker did not track this. It now keeps a `LockScratch` for each
side in the product state:

- `Entry` at the start.
- `Expression` after a silent step on that side, or after a matched `Expression` or
  comparison.
- `Matched` after a matched primitive or call.

Two trees that reach an exit, a primitive or a call with different scratch states are
**Inconclusive**. A matched `Expression` on both sides sets both pointers, so the states
meet again there. Tests: `a_silent_step_before_an_exit_leaves_the_scratch_pointer_different`
and `a_silent_step_before_a_primitive_leaves_the_scratch_pointer_different`.

### 2.2 The scratch pointer at a failing right operand

The meeting point in section 2.1 holds only if the matched `Expression` gets past its read. A
right operand that fails stops the tree while the scratch pointers still differ. Each side's
pointer is then the one its silent step left. `scratch_differs_at_fault` now stops there
unless both right operands are sure reads (`rhs_cannot_fail`). A sure read is one of:

- a literal;
- a temp in `0..8`;
- a parameter inside the frame;
- the stack object;
- a local inside the frame that the tree has written.

A local the tree has not written may hold half of a pointer, which `sims-vm` does not read.
Tests: `a_failing_right_operand_after_a_silent_step_shows_the_scratch_pointer` and its positive
twin `a_sure_right_operand_after_a_silent_step_stays_equivalent`.

### 2.3 Commuting a comparison over a local that may fail

The checker turns `a < b` into `b > a`, and it folds a comparison whose answer it knows. Both
moves change which operand `sims-vm` reads first, or skip a read. A local the tree has not
written can fail to read (`interpreter/frames.rs`, an unknown pointer half). Which read fails
first decides whether the fault comes before or after the scratch pointer is set. A comparison
that reads such a local now keeps its operands as written. Test:
`a_comparison_over_an_unwritten_local_is_not_commuted`. It also checks that a local the tree
has written still commutes.

### 2.4 An assignment's destination past one frame only

Two trees can declare different numbers of parameters or locals. An assignment to `local[N]`
or `param[N]` can then land inside one frame and fail past the other (native error 8). The
checker compared only the values. Now, when the destination is inside one frame and outside
the other, it returns:

- a **Counterexample**, if both right operands are sure reads;
- **Inconclusive** otherwise, because a right operand that fails on both sides stops both
  trees before either destination is resolved.

Tests: `a_destination_inside_one_frame_only_differs` and
`a_destination_after_a_failing_right_operand_is_no_counterexample`.

### 2.5 A local's entry word

Locals do not start at zero. `sims-vm` starts each one with the frame-storage word where it
lands, `start + 8 + args + i` (`interpreter/frames.rs`). An earlier frame may have left that
word nonzero. The checker named an entry local by its index alone. So with different argument
counts, `local[0]` of the two trees was the same symbol, although it reads two different
words. It is now named by its frame word, `args + i`, as the live checker already did. Test:
`different_argument_counts_give_a_local_a_different_entry_word`.

### 2.6 What the live and combined checkers do

The live checker, strict and behavioral, keeps the scratch pointer and the entry words in its
own state. Sections 2.1, 2.2 and 2.5 do not apply to it. The combined checker runs lockstep
with silent steps turned off and then falls back to the live checker, so none of these paths
reach it. The fuzzer saw no false verdict from either (section 4).

## 3. The interaction lock prover

The prover shows that every path of an interaction that takes a lock word also lets it go. A
path that fails (`TARGET_ERROR`) while holding a tracked lock is a `LockLeak`. Its soundness
rests on two predicates: which primitives may fail, and which calls may write a lock word or
change what the interaction later reads.

### 3.1 Which primitives may fail

`primitive_may_trap_in_lock_prover` ended with `_ => false`, so any primitive it did not list
was sure to succeed. Several listed primitives were also narrower than `sims-vm`. The
predicate now follows one policy:

- **Native failures are modelled.** A failure is native when the original game has it and
  the operands and the prover's state decide it. Examples: an operand read past the frame, a
  missing stack object, an object of the wrong kind, an unknown mode.
- **Port gaps are not modelled.** `sims-vm` reports a path it does not port as `unsupported`
  or `invalid`. That is not the game's behavior, so it does not count as a failure.
- **Foreign code does not fail and does not write this object's lock words.** Foreign code is
  a global or semi-global call (an opcode of 256 or more that this object does not hold), or
  another object's functional tree. This assumption already stood. It is now written down
  next to the code. Foreign code does run on this thread, so it may change the temps
  (section 3.4).
- **Anything else may fail.** That covers a primitive with no arm, and also Burn and Find
  Location, which run other trees as they place objects.

The arms that changed:

| Primitive | Now may fail when |
| --- | --- |
| Burn, Find Location | always (they run placement trees, and each step can fail) |
| Idle For Input | the tree is synchronous, or its parameter slot is outside the frame |
| Go To Relative Position | the tree is synchronous (the actor is always a person) |
| Animate Sim | the tree is synchronous; flag 0x04 with a parameter outside the frame or another stack object; flag 0x20 with a local outside the frame; no flag 0x20 and no parameters |
| Go To Routing Slot | the tree is synchronous; another stack object; a source other than 0–2; source 0 with a parameter outside the frame |
| Set To Next | its destination is written and may fail, or its mode is unknown |
| Remove Object Instance | its mode is past 2 |
| Find Best Object | its origin is read from an operand |
| Alter Budget | its category is past 8, or its amount's read may fail |
| Dialog | it opens a special panel (kind 5 on), or it is synchronous and waits |
| Manage Inventory | flag 0x2000 reads the owner from a temp |
| Set Motive Change | an operand read may fail (it was a scope check only) |
| Find 5 Worst Motives | the target is not me, or the mode is past 2 |
| UI Effect | modes 0 and 1 (portrait lookup); mode 2 when its read may fail |

Dialog's text tokens fail natively only for an actor that is not a person, and an
interaction's actor always is one. Their other failures are port gaps.

A first draft treated every unlisted primitive, and every movement and animation primitive, as
able to fail. That broke 4 `sims-antics-verify` tests and the lift's open-pack lock
assertions: real interactions hold a lock across Animate or Go To Routing Slot. Those
primitives fail natively only in the cases listed above, so the precise arms keep those
proofs.

### 3.2 Run Functional Tree

`Run Functional Tree` (opcode 20) runs a callback tree of the stack object
(`run_functional_tree.rs`). The callback is the action of the function table entry that its
function names. It runs as a call on the actor's thread, with the temps as its arguments. The
prover took the primitive as opaque, so it never saw a callback that writes this object's lock
word. Test: `a_functional_tree_on_the_target_is_followed`.

The prover now resolves the callback in this object's table (`resolve_functional_tree`):

- Functions 0–7 and 9–14 map to fixed callback slots. Function 8 depends on the actor and is
  left unresolved. Any other function returns false.
- An `OBJD` without an `OBJf` names its callbacks in its own words, as `sims-vm` loads them
  (`program/loading.rs`). Test: `a_functional_tree_without_a_function_table_reads_the_definition`.
- Every `OBJD` of the object must name the same tree. An empty slot returns false. One
  private, non-empty tree is a call. Anything else is **Inconclusive**.

When the stack object may be another object:

- A literal stack object may name no object, which fails natively (0x15). Test:
  `a_functional_tree_on_a_missing_object_fails`.
- Both edges are followed as foreign code, with the temps forgotten (section 3.4).
- If the stack object may also be the initial target, the resolved call is followed too.

The lock-word scan (`lock_ops.rs`) and the sliced exploration (`lock_slice.rs`) resolve the
call the same way. In the slice's control-flow graph, the node has every edge the full
exploration may take: true, false, the error exit and the inconclusive sink. It also writes
every temp. So the slice stays an over-approximation of the full exploration.

### 3.3 Run Tree By Name, mode 1

Mode 1 runs the named tree **as the target** (`named_tree.rs`). The callee's own attributes
are then the target's, and the target need not be a person. The prover's frames map scope 0
to the actor, and several primitive arms assume the actor is a person. A call is now
**Inconclusive** when the callee, or a private tree it calls, does anything other than:

- an `Expression`, or a Random Number or Get Direction To, that does not write scope 0;
- Sleep, Show String, or the sound primitives.

The lock-word scan used to read such a callee as if it ran as the actor. An interaction whose
only lock write was the helper's `my.attr[0]` then found no lock to prove. The scan now marks
the call as dynamic, so the prover runs and reaches the same verdict. Tests:
`a_mode_1_named_tree_writing_its_own_attributes_is_not_proved`, which also checks that a
temps-only callee is still followed, and `a_mode_1_named_tree_is_not_scanned_as_the_actor`.

### 3.4 The temps after a foreign call

A global or semi-global call, or another object's callback, runs on this thread and may write
any temp. The prover kept the temps across such a call, so it could prove a release that
depends on a temp the call changed. Both return edges now forget every temp, and the slice
records the write. Tests: `a_foreign_functional_tree_may_change_the_temps` and
`a_global_call_may_change_the_temps`.

### 3.5 A private callee's parameters

A callee's frame holds exactly the arguments it declares (`interpreter/frames.rs`). The prover
gave every private callee at least four parameters, and a functional callback eight. So a
primitive in the callee that reads past its own arguments looked safe. Both calls now get
exactly `bhav_param_limit(callee)` parameters. The static pass also reports a literal
out-of-frame parameter, but the prover's verdict no longer depends on that. Test:
`a_functional_tree_reads_only_its_declared_arguments`.

### 3.6 What stays assumed

These assumptions are written down here and next to the code:

- Foreign code neither fails nor writes this object's lock words (section 3.1). One case is
  Find Best Object, whose candidates' condition trees are foreign code.
- A functional tree's stack object that is not a literal names an existing object. The prover
  does not record which objects exist. An object a tree has just found, with no yield
  between, does exist.
- Animate Sim without flag 0x04 takes its clip object as valid.
- Go To Routing Slot takes the slot as present.
- Port `unsupported` and `invalid` paths are not failures.

Some rules are known to be broader than they need to be, and may withdraw a sound proof:

- the scratch check at a matched primitive that overwrites the pointer before any read;
- commuting over an unwritten local after both sides have set the pointer;
- a mode-1 callee that writes an attribute that is not a tracked lock;
- Test Object Type on the initial target, which falls into the default arm;
- exploring every entry of an indexed (kind 4) callee when `temp[0]` is known.

## 4. The differential fuzzer

`tests/integration/vm_diff_fuzz.rs` checks each checker's `Equivalent` verdicts against
`sims-vm`. It does not use any corpus file.

- **Pairs** (`vm_diff_fuzz/pairs.rs`). A splitmix64 stream per seed builds a tree `A`:
  - expressions over temps, parameters, locals, my and the stack object's attributes, data
    words and temps, globals and the stack object itself, with boundary words (`i16::MIN`,
    `-1`, `0`, `1`, `i16::MAX`);
  - small counted loops, Sleep (which yields) and Random Number.

  Tree `B` is `A` after one to three rewrites that are meant to keep its behavior:
  renumbering, dummy nodes, negated or swapped comparisons, `x -= c` as `x += -c`, duplicated
  nodes and dead local writes. Some of them do not, as section 2 shows: a dummy comparison
  moves the scratch pointer. Three times in five, `B` also gets one small change that may not
  keep the behavior.
- **Runs** (`vm_diff_fuzz/vm.rs`). Each pair a checker calls `Equivalent` runs from 12 seeded
  starts. A start sets:
  - the stack object (me, another object or none);
  - temps, attributes, data words, globals and parameters;
  - frame-storage words, some of them half a pointer.

  From each start, both trees run twice:
  - as `run_tree`'s synchronous tree;
  - as a thread's only frame, over 6 turns, with the same writes by the rest of the lot
    between turns.

  The two runs must end the same way (the return value, or the fault). They must also leave
  the same world after every yield and at the end, as that checker's relation sees it. The
  behavioral relation leaves out frame storage, the stacks and the last result.

  A run that stops on the instruction budget, or on a path `sims-vm` does not port, is not
  compared. If only one tree's run stops that way, it is counted as *one-sided* and reported.
- **Knobs.**
  - `SIMS_VERIFY_FUZZ_SEEDS` sets the number of seeds (default 200).
  - `SIMS_VERIFY_FUZZ_START` sets the first seed (default 0).

  The default run takes 0.7 s in a debug build. It asserts that each checker proved at least
  one pair in twenty whose trees differ, with at least one run compared. So the fuzzer cannot
  pass by proving nothing, or by skipping every run.

Sweeps in a release build:

| Seeds | Before the fixes | After |
| --- | --- | --- |
| 0–29,999 | 146 false `Equivalent`s, all lockstep | 0 |
| 0–59,999 | – | 0, and no one-sided run |

The final code over seeds 0–59,999:

| Checker | Pairs proved | Changed pairs proved and run | Runs compared |
| --- | --- | --- | --- |
| Lockstep | 24,840 | 20,797 | 586,733 |
| Live, strict | 24,964 | 21,089 | 593,773 |
| Live, behavioral | 41,075 | 37,200 | 975,026 |
| Combined, strict | 25,024 | 21,095 | 594,637 |
| Combined, behavioral | 41,135 | 37,206 | 975,890 |

The fixes withdrew 390 lockstep proofs in the first 30,000 seeds, 146 of them false. This
count does not show whether the live and combined checkers prove the other 244.

What the fuzzer does not cover:

- primitives other than Expression, Sleep and Random Number;
- calls and callback tables (the program has one tree);
- pairs whose argument counts differ;
- BCON, motive, person, slot and neighbor operands;
- the sound and UI event streams (`sims-vm` turns them off here);
- the scheduler skipping a sleeping object, and another object waking it.

The lock prover's verdicts are not fuzzed. Its regression tests are the unit tests in
section 3.

## 5. A gap left to the port

`sims-vm` refuses to compare half of a pointer held in an unwritten local
(`interpreter/frames.rs`, `unsupported`). The one exception is a comparison against a literal
zero (`primitives/expression.rs`). So `local[3] == 0` and `local[3] == temp[0]` with
`temp[0] = 0` run differently in the port: one is false, the other is refused. The behavioral
live and combined checkers call them equivalent. Under the policy in section 3.1, a refusal by
the port is not the game's behavior, so this is not counted as a false verdict. The fuzzer
skips the refused run and counts it as one-sided.

## 6. A finding outside the verifier

The compiler's primitive table in `sims-antics` classes Find Location as writing only the
object that runs it. `sims-vm` moves the **stack object**, which may be another object. This
crate may not change the compiler, so the finding goes to the next compiler wave. The
verifier does not use that table for lock proofs, and section 3.1 already treats Find
Location as able to fail.

## 7. The corpus

Both full lifts of the 1,191-object corpus were run with the final binary, and their output was compared with `cache/track8/v115-10d2`:

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different |
| --- | --- | --- | --- | --- | --- |
| `beh` | 2,394 | 23,812 | 0 | 0 | 0 |
| `strict` | 24,278 | 1,917 | 10 | 1 | 0 |

These counts are the baseline's. `diff -rq` finds no file that differs in either tree, so no pin moved and no lifted file changed. `check-corpus` reports 0 failures in both trees, with the same warning counts as the baseline (6,935 for `beh`, 8,353 for `strict`).

Every verdict is unchanged, so no corpus proof relied on the unsound behaviour these fixes remove. This is inferred from the results; the call sites were not counted one by one. The removed behaviour is:

- a literal stack object for Run Functional Tree taken as sure to exist (section 3.2);
- a mode 1 named-tree callee scanned as if the actor ran it (section 3.3);
- temps assumed to survive a foreign or global call (section 3.4).

The fixes do not make the corpus results stronger; they only close holes. The tests in `soundness_audit.rs` and the fuzzer cover the paths that changed.
