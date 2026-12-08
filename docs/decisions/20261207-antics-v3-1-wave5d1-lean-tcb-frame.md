# `sims-antics-verify`: `.antics` v3.1 Wave 5D-1: Lean-TCB Behavioral Frame Wins

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the behavioral relation of the live checker (`LiveOptions::behavioral`) only.
  The strict relation's output is unchanged bit for bit.
  - **Stack object** (§2): `verify/live/{values,state,explore,bisim,difference,behavioral}.rs`
    and `verify/live.rs`.
  - **Private helper last result** (§4): `verify/iff/live_out.rs` (`live_out_analysis`,
    `LiveOutAnalysis`), `verify/iff/check.rs`, `verify/iff/library.rs` (semi-global
    interaction tables), `verify/live/options.rs`
    (`LiveOptions::exit_last_result_dead`) and `verify/replay.rs`.
- **Tests:** `tests/integration/frame_wins.rs` (new, 9 tests, with a `sims-vm` differential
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
  names, `ENGINE_NAMED_TREES`, `CT*` labels, trees library code calls, actions and guards
  of a semi-global interaction table, and trees with no local caller;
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
- **Saved queues name current actions.** Idle For Input pushes a saved queued action's tree
  and counts a use (`primitives/idle.rs:176–187`) after checking only the menu entry
  (`autonomy.rs:1462`). A save from another version of the object could name a tree that
  is no longer an action. A save made with either compared file names one of its actions,
  which are roots.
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
- `a_semi_global_interaction_tables_action_is_a_root`: an object can inherit the
  semi-global file's interaction table (`program/lookup.rs:233–237`), so the library audit
  (`library_private_callers_from_iff`) counts that table's private actions and guards as
  library calls. With it, the helper pair is no longer equivalent. Before this wave the same
  gap let the temps analysis mask an inherited action's temps.

### 4.5 What the behavioral relation leaves out

Two differences a lifted tree can make were already outside the behavioral relation. The
stack-object relaxation adds new instances of them:

- **Frame storage.** A popped frame's header, stack object included, stays in frame
  storage (`frames.rs:575`). A later frame pushed at the same offset starts its locals from
  those words (`frames.rs:408`), so a tree reading a local it never wrote can see a dead
  stack-object write, just as it can already see a dead local or parameter write. The
  behavioral relation does not compare frame storage.
- **Instruction counts.** Removing a dead write runs fewer instructions, which can change
  whether a tick or a synchronous run exhausts its budget (`interpreter/step.rs:51`,
  `tick/ticks.rs:37`). The behavioral relation does not compare step counts. Every dead
  temp or local write it already elides has the same effect.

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

| | Before | After | Scratch upper bound (§5) |
|---|---:|---:|---:|
| Trees | 26,206 | 26,206 | 26,206 |
| Identical | 2,797 | 2,798 | 2,797 |
| Equivalent | 23,313 | 23,312 | 23,313 |
| Inconclusive | 95 | 95 | 95 |
| Omitted | 1 | 1 | 1 |
| Different | 0 | 0 | 0 |
| Raw statements in idiomatic trees | 1,329 | 1,303 | 1,327 |
| Raw trees | 4 | 4 | 4 |

The after column was measured twice, before and after the review fix of §7 item 2, with
the same totals. All 1,191 objects lift with no failures and no counterexamples. The after run changes 13
objects, removing 26 raw statements. The largest gains are the pet socials (6 each), the
awnings (2 each), the NPC socials and a studio-lot controller (2 each), and four fences or
arches (1 each). One tabloid tree moves from equivalent to identical. The 95 inconclusive
trees did not move: every one of them runs code outside the file (library trees, callbacks
or callback tables), which this wave does not model.

## 7. Review

One GPT-6.2 Sol soundness audit of the change against `sims-vm` reported four findings,
each reproduced with a probe:

1. **A popped stack object read through a later frame's unwritten local.** Out of the
   relation (§4.5, frame storage). Documented.
2. **An inherited semi-global interaction table naming a private tree as its action.**
   Fixed: the library audit counts those actions and guards (§4.4). Regression test:
   `a_semi_global_interaction_tables_action_is_a_root`.
3. **A saved queued action naming a tree that is not a current action.** Made an explicit
   assumption on each helper line (§4.3). The test checks the line names it.
4. **A dead stack-object write changing whether a run exhausts its budget.** Out of the
   relation (§4.5, instruction counts). Documented.

The audit found no reader of the stack object missing from `scope_reads_stack_obj` or the
event snapshots, no missing havoc, and no strict-mode change.

CI then caught one more consumer of the old event (`sims-antics-lift`'s
`route_to_with_a_stack_object_the_path_constrains_is_not_different`). The Go To Routing
Slot witness (`verify/live/routes.rs`, `decisive_difference`) claimed a counterexample only
when no event ran before the primitive, so the world's stack object was the entry's. A
tracked stack-object write is no longer an event, so after `stack_obj := -1` it called an
own-slot/global-slot pair different, although the route fails on both sides. The witness
now also requires that the event's store leaves the stack object unwritten. Regression
test: `a_written_stack_object_rules_out_a_decisive_route_difference`. It only turns
counterexamples into inconclusive verdicts, and the corpus had none, so §6 is unchanged.
