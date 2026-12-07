# `sims-antics-verify`: `.antics` v3.1 Wave 5D-1: Lean-TCB Behavioral Frame Wins

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the behavioral relation of the live checker (`LiveOptions::behavioral`) only.
  The strict relation's output is unchanged bit for bit.
  - **Stack object** (§2): `verify/live/{values,state,explore,bisim,difference,behavioral}.rs`
    and `verify/live.rs`.
  - **Private helper last result** (§4): `verify/iff/live_out.rs` (`live_out_analysis`,
    `LiveOutAnalysis`), `verify/iff/check.rs`, `verify/live/options.rs`
    (`LiveOptions::exit_last_result_dead`) and `verify/replay.rs`.
- **Tests:** `tests/integration/frame_wins.rs` (new, 7 tests, with a `sims-vm` differential
  harness).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261207-antics-v3-1-wave5a-sliced-lock-prover.md`](20261207-antics-v3-1-wave5a-sliced-lock-prover.md),
    which moved `live_equiv` into this crate.
- **Not touched:** `sims-antics`, `sims-antics-lift`, `sims-antics-lint` and `sims-vm`. Every
  `sims-vm` line cited here was read, not changed.

## 1. Problem

Under the behavioral relation, the live checker compares what code after a tree can see:
its exit, the temps live at its return, both objects' attributes and data, the globals, and
each side effect as an event. Four parts of the frame were still compared more strictly
than `sims-vm` lets anything observe them:

1. **The stack object** (scope 10, index 0). A write was an opaque `Write` event, so a
   dead write, or one moved past a read of the value it stores, made a tree inconclusive.
2. **Temps at a fault exit.** Every temp is compared at a fault, live or not.
3. **The last branch result at a normal return.** Compared for every tree.
4. **The scratch pointer at a normal return** (`observe_scratch_pointer`).

Each was audited against `sims-vm`. Items 1 and 3 are relaxed. Items 2 and 4 stay, for the
reasons in §3 and §5.

## 2. The stack object as a tracked frame cell

### 2.1 What `sims-vm` does with it

- Scope 10 index 0 reads the frame's `stack_object` (`memory.rs:781`). A write stores it
  in the top frame and cannot fail (`memory.rs:943`). Scope 10 with any other index traps
  0xf (`memory.rs:478–483`); that trap is unchanged.
- Code reads it implicitly through:
  - the stack-object scopes 1, 4, 13, 15, 16, 17, 19, 21, 22, 24 (via the neighbor field),
    27, 31, 32, 35, 37 and 38;
  - Global 3 in co-op, which resolves through it on read (`memory.rs:758–767`) and on write
    (`memory.rs:870–877`);
  - every primitive, which reads its own operands' stack-object scopes or the frame's
    stack object directly;
  - every call, whose callee frame starts with the caller's stack object.
- A normal return pops the frame (`interpreter/frames.rs:429–446`). The caller resumes
  with its own stack object. The popped header stays in frame storage as residue
  (`frames.rs:578`), which the behavioral relation already does not compare.
- A fault leaves the frame on the stack, so recovery can see it.

### 2.2 The model

`Cell::StackObj` joins the tracked cells (`Loc::Tracked` from `locate`, behavioral mode
only). Its value at the start of an epoch is `SymKey::StackObject(epoch)` (`epoch_key`), so
it is never an input to compare, and the strict relation keeps its opaque path.

- **Observed:**
  - in the snapshot of every event that can read it: a primitive, a call, a read or write
    in a stack-object scope or of Global 3 (`scope_reads_stack_obj`);
  - at a fault exit.
- **Not observed:** at a normal behavioral exit (`summarize`).
- **Havocked:**
  - by every primitive and call (`havoc_with_temp_mask` keeps only temps);
  - by an opaque write that havocs the store (`havoc_after_write`). A write of another
    tracked cell keeps it.

The distance and relationship models in `behavioral.rs` read the stack object through
`tracked` like any other cell.

## 3. Fault-exit temps stay observed

The coordinator asked to narrow the 0xFF fault-exit temp mask only if `sims-vm` proves it
sound. It does not:

- `tick/ticks.rs:400–433`: recovery drops references, then runs `reset_person` or
  `reset`, falling back to `install_main`, which keeps the temps.
- `removal.rs:735`: a reset runs the Reset callback, and `visits.rs:107–150`
  (`callback_with`) passes `me.temps` as its arguments.
- `primitives/idle.rs:158–162`: a TTAB action exit puts back the temps saved before the
  action, but Idle For Input re-runs after the return (`interpreter/step.rs`: a non-zero
  state with opcode 17, 27 or 45 goes back to Running).

So a fault exposes every temp to code this file does not control. The mask stays 0xFF.
`a_fault_exit_observes_every_temp` pins it: a write to `temp[5]` that is dead at a normal
return is still a difference before a fault, and `sims-vm` leaves different temps.

## 4. A private helper's last branch result at a normal return

### 4.1 Who reads it

`pop_frame` (`interpreter/frames.rs:429–446`) passes the thread's last branch result to
`release_use` (`object_uses.rs:135`). Then the return writes the returned value over it
(`interpreter/step.rs:431`). So at a normal return, the tree's own last branch result
reaches only `release_use`. That function:

- returns at once for an object that is not a person, or a person with no object uses;
- releases the last use when the stack is now one frame below the depth recorded for it,
  or below that depth;
- calls `end_action(last_result)` only when that release empties the use list.

A use is recorded by `count_use` (`object_uses.rs:87`) right after a push. Every caller
pushes a root:

| Caller | Tree pushed |
|---|---|
| `primitives/idle.rs:187`, `found_action.rs:106` | a TTAB action |
| `run_functional_tree.rs:96` | an OBJf function |
| `go_to_slot.rs:1230,1246,1278` | a door or seat function, or an engine-named routing tree |
| `go_to_slot.rs:1301` | an engine-named routing tree |
| `named_tree.rs:184` | a Run Tree By Name target |

### 4.2 The rule

A tree whose frame no use was counted for, and that is never pushed above a stale use, has
its last branch result overwritten unread. `live_out_analysis` now returns the root set it
already builds (`LiveOutAnalysis::roots`):

- pinned trees: OBJf functions, TTAB actions, `STR# 303` names, `Global.iff`'s `STR# 303`
  names, `ENGINE_NAMED_TREES`, `CT*` labels, trees library code calls and trees with no
  local caller;
- Main and the guards;
- every labelled tree, when the file runs Run Tree By Name on a table other than its own
  `STR# 303` (`open_named_call`).

A *private helper* is an own-file tree in neither side's root set. When either side's
analysis falls back to all-0xFF (`roots: None`), there are no helpers. For each helper,
`check.rs` sets `exit_last_result_dead`, and the summary and the replay both drop
`last_result` at a normal behavioral exit. A fault still compares it.

### 4.3 Assumptions

Each helper whose verdict depends on the rule gets one `IffEquivReport::assumptions` line:

- **No external Run Tree By Name.** Another object's or a library's string table could
  name the helper while this object is the stack object (`named_tree.rs:61–135` looks the
  tree up in the stack object's file). The temps analysis already assumes this.
- **A person's uses match its frames.** `create.rs:548` clears a faulted init-visitor's
  stack without releasing its uses. The scheduler resets that visitor
  (`tick/scheduler.rs:265–296`) once it is ready with an empty stack. Until then a stale
  use could sit above a later frame.

### 4.4 Tests

- `a_private_helpers_last_result_at_return_is_dead`: a helper ending in `temp[0] < 5`
  against `return true` is equivalent, with the assumption line, and still differs under
  the strict relation. In `sims-vm` both run the same from 200 random states.
- `a_root_trees_last_result_at_return_is_still_observed`: not equivalent when the helper
  is the TTAB action, when Main runs Run Tree By Name on the global table, or when the
  helper has no local caller.

## 5. The scratch pointer stays observed

`observe_scratch_pointer` was to be projected out at normal returns where nothing
reachable reads Global 34. The audit:

- `scratch_ptrs` belongs to the running object, not the frame. It persists across
  returns, and it is saved.
- It is read by an Expression's Global 34 operand (`expression.rs`) and by UI effect
  opcode 34 (`ui_effect.rs`).
- The engine runs trees by name on the running thread from many primitives:
  `animate.rs:584` (the missing-animation tree), `reach.rs:495`,
  `go_to_slot.rs:866,910,1327`, `create.rs:495`, `boot/interactions.rs:298` and
  `coop/command.rs:533`. Those trees can come from the global and semi-global files.
- A person's thread runs trees from other objects' files.

A sound version would need the trees reachable only from Main, a non-person object, a
whitelist of primitives that never run a tree, and a scan of the library closure for
Global 34 readers.

An upper bound priced it first: a build of origin/main with `observe_scratch_pointer`
off at every normal exit. That is unsound, and it is the most any sound version could
gain. Over the corpus (§6) it changed no verdict, and it removed 2 of 1,329 raw
statements, one each in two pool-table objects. That gain does not pay for the trusted
code a whitelist and a library scan would add, so the scratch pointer stays observed.
`the_scratch_pointer_stays_observed_at_return` pins it.

## 6. Corpus

Read-only `sims-antics lift --v2 --batch --behavioral --jobs 4` over the 1,191-object
manifest, before (origin/main 805357914) and after:

CORPUS_TABLE

## 7. Review

SOL_REVIEW
