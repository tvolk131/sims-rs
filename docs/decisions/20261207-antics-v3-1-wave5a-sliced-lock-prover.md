# `sims-antics-verify`: `.antics` v3.1 Wave 5A: Relevance-Sliced Lock Prover

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Slice** (§2): `sims-antics-verify/src/verify/lock_slice.rs` (new).
  - **Prover** (§3): `verify/lock_proof.rs` (sliced/exact runs, trace arena),
    `verify/lock_ops.rs` (per-proof statistics), `verify/safety.rs` and `verify.rs`
    (`verify_object_safety_measuring_locks`, `SafetyReport::lock_proofs`, `LockProofStats`).
  - **Test move** (§5): `live_equiv` from `sims-antics-lift/tests/integration/` to
    `sims-antics-verify/tests/integration/`.
- **Tests:** `verify/tests/wave5a.rs` (new, 5 tests). Every existing lock unit test now runs
  through the slice, and each sliced proof is cross-checked against the exact exploration
  (§3.2).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261206-sims-antics-crate-split.md`](20261206-sims-antics-crate-split.md), which kept
    `live_equiv` in `sims-antics-lift` because some of its tests run the `sims-antics` command.
    §5 resolves that.
- **Not touched:**
  - `sims-antics/src/`, `open-pack/`, `sims-game` and `docs/roadmap.md`.
  - The `sims-antics` command. Its `verify` output on `open-pack/` is unchanged. In general,
    each verdict is either the exact prover's verdict or a proof the exact prover missed
    (§3.1).
  - The scoped-mutex heuristic that picks the tracked locks.

## 1. Problem

The lock prover (`prove_interaction_lock_safety`) checks that every exit of an interaction
releases each occupancy lock the interaction takes on its target. It does this with a
breadth-first walk over symbolic states:

- the frame stack, and in each frame the `param`, `local` and `stack_obj` values;
- the eight temps;
- the target's attributes;
- the set of locks held.

It gives up at `MAX_EXPLORED_STATES = 8192`.

Every slot is part of a state's identity, so a loop counter, an animation index or a motive
delta that never touches a lock still multiplies the states. In open-pack, the Cabinet
Stereo's Dance and JoinDance needed about 4,500 states each, and the Chess Table's PlayChess
needed 7,677. A slightly richer interaction goes past the limit and gets an `Inconclusive`
verdict, even when its locks are trivially balanced.

## 2. The relevance slice

`compute_lock_relevance(model, root_tree, tracked_locks)` runs once per interaction, before
the walk. It returns a `LockRelevance`:

- the target attributes to keep;
- the temps to keep;
- for each reachable tree, which `param[i]` and `local[i]` to keep.

Everything else is *projected*: `LockRelevance::project` widens each irrelevant temp, param,
local and saved caller temp to `Unknown`, and removes irrelevant attributes from the map. A
missing attribute reads as `Unknown`. The walk projects the initial state and every successor
before it looks the state up in `visited`. States that differ only in irrelevant slots
therefore collapse into one.

### 2.1 Roots

The analysis starts from these slots:

- `stack_obj`, always;
- each tracked lock attribute;
- every slot whose value decides whether an instruction traps. These are the index operands
  of opcode 2 (indirect reads and writes, and the index and trap operators of `rhs` ops 7–10,
  12 and 20), the destination index of opcodes 8 and 12, the condition operand of opcode 15,
  and the indexed operands of opcodes 26 and 31.

### 2.2 Closure

The analysis repeats three rules until nothing changes.

- **Data dependence.** If an instruction writes a relevant slot, its sources become relevant.
  - `node_writes` mirrors every write the prover's transfer functions perform: opcodes 0/17,
    2, 8/12, 11, 14/19/42, 24, 26, 28 mode 1, 31, 33, 36, 44 and 51.
  - An indirect write (`stack.attr[param[i]]`, `temp[temp[i]]`) writes `AnyAttr` or
    `AnyTemp`. That makes every attribute or temp a candidate, and it makes the index itself
    relevant.
  - Refining comparisons (opcode 2 ops 2 and 16, which narrow a slot on their true or false
    edge) count as writes of the slot they narrow.
- **Parameters.** Some calls fill a callee's parameters from temps: operand `0xFF`, and the
  named modes 0 and 2. When a callee's parameter is relevant, the temp that fills it becomes
  relevant too.
- **Control dependence.** A branch that decides whether a relevant node runs is itself
  relevant, transitively.
  - The analysis builds each tree's control dependence graph from postdominators, as
    CD(b) = ⋃ pdom(succ(b)) ∖ (pdom(b) ∖ {b}).
  - The CFG it uses is the *coarsest bisimulation quotient* of the tree. Instructions that
    perform the same relevant effect and lead to bisimilar successors become one node.
  - The exits of the root tree are merged into one node, and so are the exits of any callee
    whose return value does not matter. Without this, a tree that writes `attr := 0` before
    each of its several exits makes every branch "decide" which copy of the release runs.
    Privacy Shower's RepairShower kept about 2,100 states that way, and drops to 164 with
    the quotient.
  - A relevant call branch (one whose true and false edges lead to different relevant
    behaviour) marks its callee as *result matters*. That callee's exits are not merged, so
    its branches that pick `return true` or `return false` become relevant.

The analysis leaves error edges (`0xFD`, traps) out of the CFG. A trap ends the interaction
without reaching a lock exit, so it cannot leak. Whether a trap fires is a property the walk
must keep exact anyway, so the trap operands are roots (§2.1) rather than control
dependences.

## 3. Soundness

### 3.1 Why a sliced proof is a proof

The reference is the VM's concrete semantics, not the exact walk. γ maps a symbolic state to
the concrete VM states it stands for.

The exact walk is already an over-approximation of the VM:
- slots start `Unknown`;
- its loop widening turns a local's constant into `Unknown` once a node has been popped more
  than 12 times.

Projection is one more widening of the same kind. It sets slots to `Unknown`, the top of each
slot's lattice, so γ(π(s)) ⊇ γ(s).

Every transfer function accepts `Unknown` in every slot, because params, locals and temps
start out `Unknown` and attributes start out absent. On `Unknown`, each one either takes
every edge that a concrete value could take, or reports `Inconclusive`. So each successor of a
projected state covers every concrete successor of the states it stands for. By induction
over the walk, every concrete VM path is covered by some state the sliced walk stores.

The lock exit check reads only the held set and the tracked lock attributes. The slice never
projects either of them, nor `stack_obj`, `synchronous` or the frame stack's shape. So:

- if the sliced walk proves that every exit releases every lock, no VM run leaks it;
- if a VM run can reach an instruction the walk cannot model (an unresolved tree name, a
  dynamic tree, the call depth limit), the sliced walk reaches it and reports
  `Inconclusive`.

This argument does not use the relevance analysis at all. Relevance decides only how many
states collapse, which is precision. A wrong relevance set can only produce a spurious
`Leak` or `Inconclusive`, never a missed leak.

A sliced proof does not imply that the exact walk would prove the interaction too. The loop
widening counts pops per node, and the exact walk has more states per node, so it can widen
a counter that the sliced walk still holds as a constant.
`slice_keeps_a_counter_the_exact_widening_loses` is such a case:
- a counter runs from 100 to 110 beside a noise branch, and the lock is released only when
  the counter reads 110;
- the exact walk widens the counter and reports a leak on a path the VM never takes;
- the slice drops the noise and proves the lock.

A verdict can therefore move from a false `Leak` to a proof, never the other way.

`prove_interaction_lock_safety` runs the sliced walk first and returns its proof. If the
slice fails, it reruns the exact walk and reports that verdict, so no existing proof can
regress into a false alarm. Every reported leak comes with a trace from the exact walk, which
is the same trace as before this wave.

### 3.2 Test cross-check

Under `#[cfg(test)]`, the prover reruns the exact walk after every sliced proof. It asserts
that the exact walk ends in one of three ways:

- it proves the interaction too;
- it stops only at the state limit;
- it reports a leak after its loop widening dropped a constant (§3.1).

This puts every lock unit test (the negative ones included) through the slice. A sliced
proof of an interaction where the exact walk finds a leak without widening, or finds an
instruction it cannot model, would fail the test suite.

### 3.3 New tests

`verify/tests/wave5a.rs` adds five tests:

- **`rich_interaction_proves_in_few_states_under_the_slice`.** A "busy stereo" in `.antics`
  v2 has a 14-step `cancel_on_abort` dance loop that toggles six fields and takes `% 3`
  beats. The exact walk ends `Inconclusive` (more than 8,194 states visited). The sliced
  walk proves it in **48** states without falling back.
- **`took_lock_flag_is_kept_and_proves`.** A raw tree takes the lock only on one branch and
  records that in `local[0]` (`took_lock`). A later `if took_lock` guards the unlock. The
  test asserts what the slice keeps:
  - kept: `local[0]`, the lock attribute, and `attr[1]` (which decides whether the lock is
    taken);
  - dropped: a ten-step loop's counter, the attributes it flips (`attr[2]`, `attr[3]`), its
    copy local, and every temp.

  The tree then proves under the slice in fewer states than the exact walk.
- **`took_lock_flag_missed_on_one_path_is_caught`.** The same tree, except one path takes
  the lock without setting `took_lock`. The `SlicedOnly`, `Sliced` and `Exact` modes each
  report a `LockLeak` on `stack.attr[0]` whose path runs through that branch.
- **`slice_keeps_a_counter_the_exact_widening_loses`.** This is the case from §3.1. The exact
  walk reports the leak. The slice keeps the counter, drops the noise attribute, and proves
  the lock in `Sliced` mode, which the cross-check accepts.
- **`open_pack_lock_proofs_shrink_under_the_slice`.** This compiles `open-pack/` and
  measures every lock proof in both modes (§4). It asserts each proof succeeds by the slice
  alone, with no more states than the exact walk.

## 4. State counts on open-pack

`verify_object_safety_measuring_locks` runs both walks on every tracked interaction. Across
all 46 lock proofs, the sliced walk explores **5,856** states where the exact walk explored
**66,363**, 8.8% of the total. Every proof succeeds by the slice alone.

| Object | Interaction | Exact | Sliced |
| --- | --- | ---: | ---: |
| Cabinet Stereo | Dance | 4,593 | 245 |
| Cabinet Stereo | JoinDance | 4,541 | 280 |
| Chess Table | PlayChess | 7,677 | 199 |
| Chess Table | JoinChess | 3,767 | 233 |
| Retro Television | WatchTV | 6,009 | 106 |
| Retro Television | Repair | 2,541 | 164 |
| Studio Easel | Paint | 3,234 | 150 |
| Studio Easel | SellPainting | 125 | 55 |
| Hall Mirror | PracticeSpeech | 3,229 | 138 |
| Hall Mirror | FreshenUp | 418 | 68 |
| Privacy Shower | RepairShower | 2,581 | 164 |
| Privacy Shower | TakeShower | 1,349 | 67 |
| Double Bed | SleepLeft, SleepRight (each) | 2,009 | 848 |
| Double Bed | MakeBed | 282 | 158 |
| Wall Phone | CallAFriend | 1,655 | 85 |
| Wall Phone | UsePhone | 235 | 129 |
| Wall Phone | OrderGroceries | 197 | 114 |
| Timber Bookshelf | Study ×4 (each) | 1,614 | 89 |
| Timber Bookshelf | ReadNovel | 1,047 | 62 |
| Porcelain Toilet | RepairToilet | 1,605 | 71 |
| Porcelain Toilet | UseToilet | 701 | 70 |
| Porcelain Toilet | UnclogToilet | 237 | 65 |
| Hearth Stove | ScrubStove | 1,209 | 72 |
| Camp Cot | TakeANap | 957 | 57 |
| Camp Cot | FoldBlanket | 187 | 53 |
| Potted Fern | Water | 921 | 75 |
| Plush Sofa | TakeNap | 653 | 53 |
| Plush Sofa | Relax | 617 | 52 |
| Plush Sofa | ChatOnSofa | 593 | 53 |
| Oak Counter | WipeCounter | 652 | 63 |
| Pine Bench | Daydream | 581 | 52 |
| Pine Bench | SitAndRest | 545 | 51 |
| Dining Chair | Sit | 545 | 51 |
| Oak Front Door | KnockAndWelcome | 459 | 66 |
| Street Mailbox | GetMail | 447 | 54 |
| Street Mailbox | PayBills | 192 | 40 |
| Pedal Trash Can | EmptyTrash | 387 | 64 |
| Pedal Trash Can | DisposeTrash | 93 | 46 |
| Meal Plate | EatMeal | 265 | 61 |
| Meal Plate | CleanUp | 189 | 112 |
| Dining Table | SetTable, TidyTable (each) | 187 | 53 |

The Double Bed's two sleep interactions keep the most states (848 each). They are also
the only open-pack proofs over 300 states under the slice.

## 5. Other choices

- **Sets.** `clippy.toml` disallows `HashSet` and `HashMap`, so `visited` stays a
  `BTreeSet<LockState>`.
  - `Frontier::push` projects the state and checks `contains` before it clones, so the walk
    clones only new states.
  - Traces are no longer a `Vec<String>` cloned into every queued state. The walk keeps an
    arena of `(parent, Step)` entries, where `Step` is a small `Copy` value. It renders the
    old trace strings only when it reports a failure, and the strings are the same as
    before.
  - The analysis's per-tree bitsets are a small `Bits(Vec<u64>)`.
- **Order of the walks.** The sliced walk runs first because it usually proves. The exact
  walk runs only when the slice fails, or when measuring.

## 6. `live_equiv` moves to `sims-antics-verify`

The crate split kept the 86 `live_equiv` tests in `sims-antics-lift`, because 10 of them run
the `sims-antics` command. This wave moves the 76 tests that use only the library API to the
`sims-antics-verify` integration tests (`tests/integration/live_equiv.rs` and
`live_equiv/`):

| Submodule | Tests moved |
| --- | ---: |
| `live` | 12 |
| `review_round2` | 12 |
| `calls` | 13 |
| `whole_file` | 12 |
| `replay` | 9 |
| `enum_domains` | 8 |
| `param_domains` | 5 |
| `reach` | 5 |

`live` and `review_round2` moved whole. The other six submodules keep a file in
`sims-antics-lift/tests/integration/live_equiv/` that holds only the command tests:

| Submodule | Command tests left |
| --- | ---: |
| `reach` | 3 |
| `enum_domains` | 2 |
| `replay` | 2 |
| `calls` | 1 |
| `param_domains` | 1 |
| `whole_file` | 1 |

The fixtures both sides use are now `sims-antics-verify/tests/integration/live_equiv/helpers.rs`.
The lift copy includes them with `#[path]`, the same layering the split uses for `common` and
`equiv_helpers`, so no helper is copied.

## 7. Reopen if

- Some interaction gets an `Inconclusive` from the slice that the exact walk proves. The
  verdict is still correct, but it costs a second walk. A finer analysis, such as relevance
  per program point instead of per tree, would help.
- The prover gains a transfer function that does not accept `Unknown` in some slot. §3.1
  would then fail for that slot, and it would have to join the never-projected set.
