# `sims-antics-verify`: Live-Out Temps Audit: `Main` and Guards Pinned, Never-False Call Edges

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Verifier:** `crates/sims-antics-verify/src/verify/iff/live_out.rs`
    (`compute_live_out_temps`) and the engine-named tree list in `temp_effects.rs`.
  - **Tests:** `sims-antics-verify` `tests/integration/live_out_audit.rs` (new) and
    `frame_wins.rs` (section 7). In `sims-antics-lift`
    `tests/integration/v2_15_zero_temp_phase2/`, one assertion in `review.rs` (section 3.3)
    and one in `masking.rs` (section 2.3) now expect `Different`. The coordinator approved
    both edits. Nothing under `sims-antics-lift/src/` changes.
- **Not in scope:** `sims-vm`, the compiler, the lift, the lint, `docs/roadmap.md`, and the
  fault-exit rule (a fault still observes all 8 temps).
- **Builds on:** the dead live-out temp masking of
  [`20261201-antics-zero-temp-phase2.md`](20261201-antics-zero-temp-phase2.md) (section 2.2), and
  the fault-exit decision of
  [`20261207-antics-v3-1-wave5d1-lean-tcb-frame.md`](20261207-antics-v3-1-wave5d1-lean-tcb-frame.md)
  (section 3).

Every source in the tests and in this document is synthetic.

## 1. Summary

In behavioral mode, `compute_live_out_temps` gives each private tree a mask: the temps that
code may read after the tree returns normally. The checker compares only those temps at a
normal return. This audit asked which entry points could get a smaller mask than `0xFF`, and
then measured what that would gain.

| Target | Outcome |
| --- | --- |
| `Main` (`OBJD`/`OBJf` slot 1) | **Fixed, was unsound** (section 3). It was seeded with its own `live_in`. A return from `Main` is a fault, and the fault's recovery passes the temps to callbacks. It now pins `0xFF`. |
| Every other `OBJD`/`OBJf` callback slot | **Stays `0xFF`** (section 2.1). |
| `TTAB` actions | **Stays `0xFF`** (section 2.2). |
| `TTAB` guards | **Fixed, was unsound** (section 2.3). They were seeded with the guards' and paired actions' `live_in`, but three readers see a guard's temps before the scan puts them back. Every guard now pins `0xFF`. |
| Trees `sims-vm` runs by name | **Fixed, two names were missing** (section 2.4): `missing animation tree` and `show situation info` now pin `0xFF`. |
| A call to a private tree that never returns `false` | **Kept** (section 4): the call's false edge is dead. |
| Primitives that cannot fault (Play Sound 23, Stop All Sounds 48) | **Not widened** (section 5): it would unmask nothing in the corpus. |

Measured over the 1,186 install IFFs and the 1,191 `v109-8d/beh` sources (section 6):
- Before this change, 8 of 26,397 private trees have a mask below `0xFF`. After it, 95 do.
- The never-false edges loosen 87 masks (in 53 files). Pinning `Main`, the guards and the
  two engine names tightens none.
- In 25 trees, 55 of the corpus's 5,925 `#[temp(k)]` pins now sit on a dead temp.
- Little more can be unmasked soundly. Even unsound upper bounds free 28 pins (if faults observed
  no temps) or 772 (if every entry point were seeded with 0) of the corpus's 5,925 pins.

## 2. Entry points that stay `0xFF`

### 2.1 `OBJD` and `OBJf` callbacks

A callback runs synchronously on top of whatever the object's thread holds. Its arguments
are the object's temps, and nothing restores the temps afterwards:
- `sims-vm/src/visits.rs:93` `callback` calls `callback_with`.
- `:142` copies `object.temps`.
- `:201` calls the tree with the temps as its arguments.

So the temps a callback leaves can reach all of these:
- the code it interrupted;
- the next callback's arguments;
- another object reading them through scope 13, "stack object's temps"
  (`memory.rs:485-487`);
- a save file.

Run Functional Tree pushes a callback's tree onto the running object's own stack
(`primitives/run_functional_tree.rs:27-28`, `:64`). The callbacks are run from many places,
for example:
- Init: `factory.rs:225`.
- RoomsChanged: `load.rs:360`.
- Cancelled: `forget.rs:184`.
- Reset: `removal.rs:735` `reset`.
- Also placement, buy mode and routing.

None of them restores the temps. Every action and condition of every slot therefore keeps
`0xFF`. The conditions are not run with temps as arguments by `callback_with` (`:138` takes
`f.action`). They stay pinned anyway, as the conservative reading of the slot table.

### 2.2 `TTAB` actions

Idle For Input pushes the chosen action onto the person's stack
(`primitives/idle.rs`). When the action returns, the person's own code runs on with the
temps the action left. An action keeps `0xFF`.

### 2.3 `TTAB` guards (fixed: every guard pins `0xFF`)

An autonomy or pie-menu scan saves the person's temps before it runs the guards and puts
them back afterwards (`autonomy.rs:593`, `:1085-1091`, `:1204`, `:1401`;
`primitives/idle.rs:162`; `orders.rs:357`, `:396`). The old seed assumed that, before the
restore, only the file's other guards and the paired action could read a guard's temps. It
was the union of every guard's `live_in` and the paired action's `live_in`.

The independent review found three more readers, and `sims-vm` confirms each:

1. **The Cancelled callback.** Idle For Input starts the front queued action like this
   (`primitives/idle.rs:137-163`):
   1. It saves the person's temps.
   2. It runs the action's guard on them (`check_chosen`, `autonomy.rs:1447`).
   3. If the guard fails, or the action cannot be pushed, it runs the target's Cancelled
      callback (function 4, `cancel_queued_action`, `:213`).
   4. Only after that does it put the temps back (`:162`).

   The callback runs with the person as its stack object, and through scope 13
   (`memory.rs:485-487`) it reads the temps the guard left. It may call library trees or
   Run Tree By Name, so the verifier cannot follow what it reads.
2. **A pie menu's offer to join.** The pie menu runs the joined interaction's guard with
   another person as the caller (`orders.rs:502-548`, `caller: target as i16`). The joined
   person's temps are saved only when its slot is empty (`check_chosen`,
   `autonomy.rs:1490`), so that person keeps the temps the guard left.
3. **Other files' guards.** One autonomy scan runs the guards of every object before it puts
   the temps back (`autonomy.rs:1085-1204`). The pie menu's tile listing does the same
   (`orders.rs:352-401`). A guard in another file can read a temp this file's guard left.
   The phase 2 decision ([`20261201-antics-zero-temp-phase2.md`](20261201-antics-zero-temp-phase2.md))
   disclosed this as an assumption. Pinning the guards removes it.

A rule that pinned only the files naming a Cancelled callback would cover reader 1 alone.
Pinning every guard covers all three, and it costs no mask in the corpus (section 6). So
every guard now pins `0xFF`, and the guard-seeding code is gone.

Run-at-once (`primitives/in_way.rs:714`, `:777-788`) runs the paired action before the
restore, and every action already pins `0xFF`.

### 2.4 Trees `sims-vm` runs by name

`sims-vm` runs some trees by their label, matched exactly and then ignoring case
(`program/lookup.rs:369`). Every such tree pins `0xFF`. The list was missing two names:
- `missing animation tree`: Animate Sim runs it (`primitives/animate.rs:121`).
- `show situation info`: the event owner's icon runs it (`boot/types.rs:718`).

Both are now in `ENGINE_NAMED_TREES`. The corpus trees with these names already had a
mask of `0xFF`, so adding them changes no corpus mask.

### 2.5 Disclosed assumption: queued actions come from the table

A queued action carries its own tree ID, and Idle For Input pushes that ID after the guard
passes. The verifier pins the trees the file's `TTAB` names as actions. It assumes that
every queued action's tree is one of them. That holds for the actions `sims-vm` builds:
- the pie menu copies the entry's action (`orders.rs:343`, `:572`);
- Find Best Action copies the record's action (`primitives/found_action.rs:94`).

Files A and B share the same `TTAB`, which the structure check confirms. A queue entry that
names some other tree, for example from a save made against an edited table, is outside what
the check covers. The same holds for a `pick` caller that supplies its own action
(`orders.rs:265-292`).

## 3. `Main` was unsound, and now pins `0xFF`

### 3.1 What a return from `Main` does

`Main` is the bottom frame of the object's thread. When a turn returns from it, the turn
loop turns the return into fault 0x3e9 (`tick/ticks.rs:47-51`), exactly as it treats any
other fault:
- **Strict mode:** stops with the fault, which leaves the temps on the object.
- **Play mode:** `recover` (`tick/ticks.rs:400`) runs in this order:
  1. **`drop_references` (`forget.rs:78`).** Each person lets go of the object. For each
     queued action that names the object, `filter_queue` runs the object's Cancelled callback
     (`forget.rs:184`), whose arguments are the object's temps (`visits.rs:142`).
  2. **`reset` (`removal.rs:735`).** It runs the Reset callback, again with the temps as its
     arguments, and then restarts the thread at `Main` with the temps unchanged. A person
     goes through `reset_person` instead (`tick/ticks.rs:418-424`), which also runs Reset
     (`people.rs:1588-1591`). An object with no Reset tree is rebuilt
     (`removal.rs:753-765`).
  3. **`install_main` (`tick/ticks.rs:432`).** Where the reset fails, this restarts `Main` and
     keeps the temps.

### 3.2 The old seed

[`20261201-antics-zero-temp-phase2.md`](20261201-antics-zero-temp-phase2.md) (section 2.2)
seeded `live_out[Main]` with `live_in[Main]`, on the reading that a return only restarts
`Main`. That covers step 3 only:
- the Cancelled and Reset callbacks of steps 1 and 2 can read any temp `Main` left;
- strict mode's fault observes all of them.

`Main` also had no local caller but was exempt from the rule that pins such a tree. This
change removes that exemption and the seed. `Main` now pins `0xFF` like every other slot.

### 3.3 The lift test it changes

Case 3 of `iff_lockout_data_and_unwritten_local_reads_pin_live_out_temps`
(`sims-antics-lift` `review.rs`) runs as follows:
1. `Main` calls a helper that writes `temp[0] = 7` in file A and `temp[0] = 0` in file B.
2. `Main` writes and then reads `local[0]`.
3. `Main` returns `true`.

The test expected `Equivalent`. In `sims-vm` the return is fault 0x3e9 with different
temps, so the test now expects `Different`. The property it was written for still holds: a
written local cannot fault in `check_local`. `live_out_audit` covers that property with a
`TTAB` action as the caller (`a_written_local_cannot_fault_after_a_call`).

## 4. Kept: a call to a never-false tree has no false edge

`never_false_trees` (`callees.rs`) is already used by the behavioral check. It computes the
private, non-indexed trees that never reach the false exit:
- A call enters such a tree at node 0 (`interpreter/frames.rs:636` `entry_node`).
- A return branches the caller on the returned value (`interpreter/step.rs:409` `branch`).

So a call to one of these trees returns `true` or faults. `compute_live_out_temps` now
treats such a call like an always-true primitive:
- the call's false target is not live after it;
- the false target's liveness does not reach the callee's `live_out`.

A fault still observes every temp. The callee's own check compares all 8 temps at its
fault exits, and its `live_in` holds every temp a fault inside it can see. Without this, pinning `Main` would also have failed two `sims-antics-lift`
tests that call a never-false helper from a node whose false edge leads to `Main`'s return.

## 5. Not widened: primitives that cannot fault

Every primitive other than Expression (2) and Random Number (8) gives `0xFF` as its
`live_in`, because it may fault.

Most primitives can fault through `step`, which refuses to run on an object whose animator
is unsettled. The exceptions are the primitives in `reads_no_animator`
(`placement/redraw.rs:102-108`): 0, 2, 8, 17, 23, 28, 29, 31, 48, and 6 when `ops[1] == 1`.

Of those, Play Sound (23) and Stop All Sounds (48) cannot fault, so they could pass liveness
through. Measured, that frees no pin and changes no mask in the corpus. A temp is held live
by a fault in a library or helper callee, not by these primitives. Section 6 gives the
numbers, and the rule was left as it was.

## 6. Measurements

The scratch tool runs `compute_live_out_temps` on every IFF of the install with the
install's global and semi-global libraries audited. It then counts `#[temp(k)]` pins in the
private trees of the 1,191 `v109-8d/beh` sources (5,925 pins).

| Variant | Trees whose mask changes | Pins freed |
| --- | --- | --- |
| Before (`origin/main`) | 8 of 26,397 below `0xFF` | — |
| **This change** | **87 looser, 0 tighter** (95 below `0xFF`) | **55** (in 25 trees) |
| Play Sound / Stop All Sounds do not fault (sound, not adopted) | 0 | 0 |
| Unsound bound: faults observe no temps | 128 | 28 |
| Unsound bound: every entry point seeded with 0 | 7,985 | 772 |

Each pin's tree was sorted by the root that holds its mask at `0xFF`:

| Root | Pins |
| --- | --- |
| Helper reached from a pinned root | 2,347 |
| `TTAB` action | 1,818 |
| No local caller | 752 |
| Not matched to an install tree | 342 |
| Named, indexed or old-format tree | 231 |
| `Main` | 204 |
| Callback | 166 |
| Unaudited library caller | 43 |
| `TTAB` guard | 22 |

The rows other than "This change" are measured against `origin/main`. The root table also
describes `origin/main`.

Pinning every guard (section 2.3) and the two engine names (section 2.4) changes no corpus
mask. The 95 trees below `0xFF` are the same with and without them.

The old `Main` seed masked nothing in the corpus, because every corpus `Main` already had a
`live_in` of `0xFF`. So the fix costs no mask there.

The freed pins are helpers that end in `return true` (or a loop that never returns). They
are called from a node whose false edge leads to code that reads the temps, or to a pinned
return. For example, an object's height helper is followed on its true edge by a helper
that returns its result in `temp[1]`, and then by a write to `temp[0]`.

## 7. Tests

`sims-antics-verify` `live_out_audit` builds a helper that writes `temp[0] = 7` in file A and
`temp[0] = 0` in file B. Each test checks the masks and the whole-file verdict:

- **Control:** a `TTAB` action calling the helper and then overwriting `temp[0]`.
  Equivalent.
- **`Main`:** `Main` calling the helper, through `OBJD` and through `OBJf`. Different, mask
  `0xFF`.
- **`OBJD` slots:** each of the 30 slots. Different, mask `0xFF`.
- **`OBJf` entries:** each of the 30 entries, as action and as condition. Different, mask
  `0xFF`.
- **`TTAB` action:** Different, mask `0xFF`.
- **`TTAB` guards:** a guard calling the helper, whose paired action overwrites `temp[0]`:
  alone, with a Cancelled callback, and with a joining index. Different, guard and helper
  masks `0xFF`.
- **Engine names:** the control with a middle tree labelled `missing animation tree` or
  `Show Situation Info` between the action and the helper. Different, mask `0xFF`. An
  unnamed middle tree stays Equivalent.
- **Never-false callee:**
  - an action reading `temp[0]` only on the helper's false edge: Equivalent;
  - the same action with a helper that can return `false`: not Equivalent.
- **Locals:** a written local after an action's call: Equivalent. An unwritten one:
  Different.

`frame_wins::a_semi_global_interaction_tables_action_pins_its_temps` had `Main` as the caller
in its control case (the helper's write dead at `Main`'s return). Its control now uses the
interaction's action as the caller, overwriting the temp after the call. The case's point is
unchanged: the semi-global table naming the helper still pins it.

In `sims-antics-lift` `masking.rs`, case 3a (a guard whose paired action overwrites the temp)
now expects `Different` in behavioral mode as well as strict mode.
