# `sims-antics-verify`: `.antics` v3.1 Wave 5D-4: Behavioral Mode Ignores the Last Branch Result

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the behavioral relation of the live checker (`LiveOptions::behavioral`) only.
  The strict relation's output is unchanged bit for bit.
  - `verify/live/options.rs`: `LiveOptions::observes_last_result` and
    `LiveOptions::observes_fault_last_result` (new); `exit_last_result_dead` (removed).
  - Every site that read the two knobs now asks the helpers instead:
    `verify/live/{explore,primitives,behavioral,expressions}.rs`, `verify/combined.rs` and
    `verify/replay.rs`.
  - `verify/iff/{check,live_out,callees}.rs` and `verify/iff.rs`: the private-helper
    machinery of Wave 5D-1 §4 is gone.
- **Tests:**
  - `sims-antics-verify`: `tests/integration/frame_wins.rs` (three Wave 5D-1 tests replaced, two added).
  - `sims-antics-lift`: 9 existing test files updated (§7).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261207-antics-v3-1-wave5d1-lean-tcb-frame.md`](20261207-antics-v3-1-wave5d1-lean-tcb-frame.md).
    This ADR supersedes its §4 (a private helper's last branch result at a normal return).
- **Not touched:** `sims-antics`, `sims-antics-lint`, `sims-antics-lift/src`, `sims-vm` and
  `open-pack`. Every `sims-vm` line cited here was read, not changed.

## 1. Problem

Every branch writes `me.last_result` (`interpreter/step.rs:250`, `:264`), and every return
writes it again (`step.rs:431`). The two spellings below therefore differ only in the
last branch result they leave behind:

```text
if !(slot == 0) { return false; }      if slot != 0 { return false; }
```

Before this wave, the behavioral relation compared `last_result`:

- at every normal exit, except a Wave 5D-1 "private helper's" exit;
- at every fault;
- at every opaque primitive or call event.

So the flip was proved only inside a private helper, and only when no event or fault
followed the test. That one comparison blocked about 9,605 `if !(<cmp>)` rewrites in the
lifted corpus. It also carried a large piece of trusted code: the root-set analysis of
Wave 5D-1 §4, its open Run Tree By Name rule, and three assumptions on every helper.

## 2. Who reads the last branch result in `sims-vm`

Every read of `last_result` falls into one of three groups.

**A. Reads after a return wrote it.** These see the returned value written at
`step.rs:431` (0x474da0). That value is the `return` statement itself, which every
relation compares.

- Run Tree By Name takes the branch of its tree's result (`step.rs:159–168`). It reads
  only once `RAN_TREE` is set, which happens after the pushed tree returned.
- Go To Routing Slot reads it after the door, seat or routing tree it pushed has returned
  (`primitives/go_to_slot.rs:648`, `:700`, `:726`).

**B. Reads before the return overwrites it.** Each of these reaches only one place: bit
0x20 of the person's *last action* flags (`person.last.flags`, person +0xacc in Sims.exe).

| Read | Path |
|---|---|
| `interpreter/frames.rs:384`, `:443` (`pop_frame`) | `release_use` → `end_action` → `set_action` → `object_uses.rs:253` |
| `primitives/found_action.rs:107` | `set_action` → `object_uses.rs:253` |
| `primitives/idle.rs:188` | `set_action` → `object_uses.rs:253` |
| `forget.rs:141` | `end_action` → `object_uses.rs:253` |
| `people.rs:1598` (person reset, 0x45eab3) | `people.rs:1616` |

`set_action` is 0x45e6cd. It copies the running action into `person.last` and sets that
copy's bit 0x20 to the result (0x45e6f0).

`visits.rs:347–352` and `:389–394` keep `last_result` across a rebuild
(`machine.reset` plus `install_main`). The fresh Main frame starts with the old value. It
can reach that value only through the group B rows above, because Main's first branch or
return writes over it.

**C. Not gameplay.**

- `raise_action_serial` reads only the action's `uid`.
- `both_ways.rs:334` and `:395` sit in `step_both_ways`.
  - **What it does.** While a person's animator refresh is pending, a step that reads an
    animator runs on two copies of the lot, one per animator. Sims.exe has no such step;
    the original has one animator, decided by whether the house view drew the person. If
    the two copies differ anywhere, including in `last_result` and the bits of
    `person.last`, the step fails with `Trap::unsupported`. That is the port declining a
    question it cannot settle, not game behavior.
  - **What the review found.** This comparison can tell two behaviorally equivalent
    trees apart (§10). Take an Animate Sim whose two outcomes both go to `return true`,
    and the same Animate Sim whose outcomes go on to an Expression that is always true.
    Where the copies take different outcomes, the first tree returns within the step on
    both copies, but the second keeps each copy's own branch result, so the port refuses
    the second tree's step. A use released by the returning frame can make the port
    refuse even the first tree, because bit 0x20 is written from the branch result before
    the return overwrites it.
  - **It is not new to this wave.** The comparison also covers every temp and parameter
    of the frame that stays on the stack. Popped frames and dead temps are already outside
    the behavioral relation, and they split the same way. An Animate Sim that stores its
    event in a parameter refuses on a step that goes on to a node, but not on one that
    returns and pops the frame. This
    point follows from reading `same_object` and `same_frame`; no probe has run it.
  - **Decision.** A port refusal is outside the behavioral relation, as it was before
    this wave. `frame_wins.rs` pins the pair above:
    `an_animation_whose_outcomes_join_is_proved_only_by_the_behavioral_relation`. §9
    lists the follow-up for the `sims-vm` track.

**Who reads `person.last.flags`.** No `sims-vm`, `sims-sim` or `sims-game` code reads
`person.last.flags`:

- `forget.rs:134–137`, `lifecycle/residents.rs` and `removal.rs` compare only
  `last.target`, `last.caller` and `last.icon`.
- `set_action` replaces `last` whole.

## 3. Who reads it in Sims.exe

The `last` action lives at person +0xa8c..+0xacf, and its flags word is at +0xacc. A
capstone linear sweep of the shipped image (838,010 instructions) finds exactly nine
instructions with a displacement in that range. They fall in five functions:

| Instructions | Function |
|---|---|
| 0x459381, 0x4595c3 | the person constructor (`lea` of the action and its member, then the action constructor 0x41ed43) |
| 0x45d019 | the person stream: `lea ecx,[esi+0xa8c]; call 0x41f1c5`, the interaction stream also used for the running action at +0xa48 |
| 0x45e6dc | `set_action` (0x45e6cd), which writes bit 0x20 |
| 0x45ebfb, 0x45ec0c, 0x45ec2c, 0x45ec32 | the person reset (0x45eab3), which writes bit 0x20 the same way |
| 0x46bf82 | the developer log writer |

The coordinator's scan (828,595 instructions) found the same nine.

Two of these functions read the word:

- **The developer log writer at 0x46bf82** does `mov eax,[edi+0xacc]; shr eax,5; and al,1;
  mov [esi+0x38],al`. That byte goes into a log record, which 0x46b8e5 then writes out
  (0x46b9c2). The byte is a column of the debug log and nothing else.
- **The interaction stream 0x41f1c5** copies the whole flags word (+0x40) through the
  stream object. At version ≥ 0x3e it does so in one call (0x41f269–0x41f270). Older
  versions read bits 0x04, 0x20, 0x08, 0x10 and 0x02 one by one. So bit 0x20 of the last
  action reaches a saved lot and comes back on load. After a load, the only reader is
  still the log writer.

## 4. Decision

The behavioral relation does not observe the last branch result anywhere: not at a normal
exit, not at a fault, and not at an event.

```rust
pub fn observes_last_result(&self) -> bool { self.observe_last_result && !self.behavioral }
pub fn observes_fault_last_result(&self) -> bool { self.observe_fault_last_result && !self.behavioral }
```

`LiveOptions::behavioral()` still sets both knobs to `true`. The helpers mask them, in the
same way `observes_residue` masks `observe_residue`. Every former reader of the knobs now
calls a helper:

- **The exit summary** (`explore.rs`) drops `last_result` at a normal return and at a
  fault.
- **The replay** (`replay.rs`): a replayed run always returns, so it uses
  `observes_last_result`.
- **Primitive events and call events** (`primitives.rs:285`, and the three sites in
  `behavioral.rs`) no longer carry the result. That includes a call that may fault.
- **The Global 3 write** (`expressions.rs:127`) also stops carrying it.
- **The lockstep fast path** (`combined.rs`) builds its `EquivOptions` from
  `observes_last_result`, so it never compares `last_result` under the behavioral
  relation.

### 4.1 What this removes from the TCB

The following Wave 5D-1 §4 pieces are removed:

- `LiveOptions::exit_last_result_dead`;
- `LiveOutAnalysis`, its `roots`, and `open_named_call` (`iff/live_out.rs` is back to
  returning the temp masks only);
- the private-helper set in `iff/check.rs`;
- the three "is a private helper" assumptions (§4.3 of that ADR).

A behavioral verdict no longer depends on which trees are roots.

These stay:

- `compute_live_out_temps` and the semi-global interaction table audit in `iff/library.rs`
  (`library_private_callers_from_iff`). They decide which temps are live at a return, and
  temps are still compared.
- `last_result_overwriters` and `overwrites_last_result_first` in `iff/live_out.rs`. The
  lifter (`sims-antics-lift/src/decompile/cache.rs`) uses them. They matter only to strict
  runs with `--ignore-fault-last-result`, so a later lift wave can drop them from the
  behavioral path.
- The fault-last-result assumption line in `check.rs`. It is now printed only for a strict
  run that turned the knob off.

### 4.2 The tradeoff

A behaviorally equivalent rewrite may change:

1. **bit 0x20 of a person's last action flags** (`person.last.flags & 0x20`), in memory and
   therefore in a saved lot (§3);
2. **the result column of the developer log** written at 0x46bf82.

Nothing in the game branches on either one. This is the same kind of difference the
behavioral relation already permits for:

- popped frame residue (`observes_residue`);
- dead temps (`compute_live_out_temps`);
- a dead stack object (Wave 5D-1 §2).

The strict relation (`LiveOptions::default()`) is unchanged and still bit-exact.
`--ignore-fault-last-result` still means what it meant before.

## 5. Soundness argument

Take two trees that the behavioral relation calls equivalent, run from the same state.
They take the same branch at every event, call the same callees with the same arguments,
and return the same value with the same live temps and the same heap. Group A reads (§2)
see the returned value, and that value is equal. Group B reads feed only bit 0x20 of
`person.last.flags`, and §2 and §3 show that only the log writer and the lot stream read
that bit. Group C reads are not gameplay. So no gameplay-visible state differs.

Three model assumptions carry this argument:

- **The `sims-vm` audit is complete.** Every `last_result` reader is listed in §2. A new
  reader added to `sims-vm` must be checked against this ADR.
  `rg "last_result" crates/sims-vm/src` is the audit.
- **No reader hides behind a block copy.** The Sims.exe scan finds displacement reads. A
  block copy of the whole person would not show up. The stream 0x41f1c5 is the one copy
  found, and it was read instruction by instruction.
- **The debug log and the saved bit are not gameplay.** The log is a developer output, and
  no code reads the saved bit back except to log it.
- **Port refusals are outside the relation.** `sims-vm` may refuse a step with
  `Trap::unsupported` (for example in `step_both_ways`, §2 C) where the original has no
  such step. Two equivalent trees can differ in whether they hit such a refusal. This was
  already true for popped frames and dead temps.

## 6. Tests

`crates/sims-antics-verify/tests/integration/frame_wins.rs`:

- `behavioral_mode_ignores_the_last_result_a_negated_test_leaves`. This proves
  `if !(temp[2] == 0) { return false; }` ≡ `if temp[2] != 0 { return false; }`, and the
  same pair with both branches going on, before each of these tails:
  - Play Sound;
  - Idle;
  - Gosub Found Action;
  - a private call;
  - a division by zero.

  Under each relation the pair comes out as follows:

  | Relation | Verdict |
  |---|---|
  | behavioral | Equivalent |
  | strict | not Equivalent |
  | strict with only faults ignored | not Equivalent |
  | strict with both knobs off | Equivalent |

  The last row shows that `last_result` is the only difference. The test also pins that
  `LiveOptions::behavioral()` keeps both knobs on while both helpers return `false`.
- `every_entry_tree_flips_a_negated_guard_under_the_behavioral_relation`. This runs the
  whole-file checker on a TTAB action, Main, a global Run Tree By Name target, a tree with
  no caller, and a private helper:
  - behavioral is Equivalent with no last-result assumption;
  - strict is never Equivalent, and its reason names the last branch result.
- `the_flip_changes_only_a_faulted_runs_last_result_in_the_vm`. A `sims-vm` differential
  over 200 seeds shows that the two spellings differ only in `last_result`, and only on a
  fault.
- `an_animation_whose_outcomes_join_is_proved_only_by_the_behavioral_relation`: the
  review's pair from §2 C. It is behaviorally Equivalent and strictly not, with the scratch
  pointer ignored on both sides.
- `a_semi_global_interaction_tables_action_pins_its_temps`. This keeps the semi-global
  audit covered now that its last-result half is gone.

These replace `a_private_helpers_last_result_at_return_is_dead`,
`a_root_trees_last_result_at_return_is_still_observed` and
`a_semi_global_interaction_tables_action_is_a_root`, which pinned the root-set rule.

## 7. Lift tests

The lifter picks spellings with the verifier. A behavioral lift now flips a guard before
an exit, so nine `sims-antics-lift` integration test files changed. Each change keeps the
strict expectation on `LiveOptions::default()` and adds or updates the behavioral one:

- `equiv_round2.rs`, `behavioral_equiv.rs` and `equiv_pilot_upgrades.rs` assert strict
  rejection and behavioral equivalence of the same pairs.
  `scratch_pointer_and_last_result_stay_observed` is now `scratch_pointer_stays_observed`.
- `v2_10_readability_guards_and_engine_words.rs`, `v2_lift_wave2.rs`, `v3_1_wave4b.rs`
  and `v2_21_ergonomics_lints_and_if_expr.rs`: the behavioral lift writes `!=` / `<=`
  guards instead of `!(…)`. The strict lift keeps `!(…)` and still round-trips byte for
  byte.
- `v3_stage2_allocators_and_quarantine.rs` checks byte equality on the strict lift.
  Because neither lift produces an `else if` chain now, its quarantine test runs the lint
  quarantine fix directly.
- `v2_34_behavioral_polish.rs` pins a lift-polish regression, `} else { if … }` where it
  was `} else if … {`. It is noted for the lift track (§9).

## 8. Corpus

The corpus is the 1,191-object install manifest, lifted with `lift --v2 --batch
--behavioral --jobs 4`. Both binaries are release builds: one from `origin/main`, one
from this change.

| | before | after |
|---|---:|---:|
| identical | 1,125 | 886 |
| equivalent | 6,556 | 6,795 |
| inconclusive | 18,525 | 18,525 |
| omitted | 0 | 0 |
| different | 0 | 0 |
| failed / with counterexamples | 0 / 0 | 0 / 0 |
| `if !(` in the lifted sources | 9,597 | 96 |
| `!(` anywhere | 17,599 | 4,443 |
| `raw {` blocks | 1,211 | 1,143 |
| wall time | 12 m 49 s | 9 m 38 s |

The 239 trees that move from identical to equivalent now flip a guard. Their bytes
change, and the checker proves them. No tree became inconclusive or different. The 96 `if !(`
that remain were not checked one by one. The last branch result no longer keeps any of
them; something else, such as the scratch pointer or an inconclusive tree, must.

## 9. Follow-ups

For the `sims-vm` track:

- `step_both_ways` refuses a step when the two lot copies differ only in `last_result` or
  `person.last.flags & 0x20` (§2 C). Nothing in the game branches on either. The port
  could keep the first copy, as it does for every other part of the lot that matches,
  instead of refusing. The same reasoning applies to popped frame residue and dead temps,
  but those need a liveness fact that the port does not have.

For the lift track:

- `last_result_overwriters` and `overwrites_last_result_first` are dead on the behavioral
  path and can leave it.
- `v2_34_behavioral_polish.rs`: the `else if` merge should see through the flipped guard.
- Lints that keep `!(…)` before an exit because of the last branch result could be
  revisited for behaviorally checked files.

## 10. Review

One external review round on the Rust code; §3 was out of its scope.

**Blocker: `step_both_ways` can refuse one of two trees the behavioral relation proves
equivalent.** The reviewer reproduced this in `sims-vm` with an Animate Sim whose two
copies take different outcomes.

- Tree A sends both outcomes to `return true` and runs.
- Tree B sends both through an always-true Expression first, and the port refuses it.

The earlier §2 C said this could not happen without a node or result difference, and that
was wrong.

- **Resolution:** §2 C now records the refusal and why it is a port limit that popped
  frames and dead temps already share. §5 adds the port-refusal assumption, §9 adds the
  `sims-vm` follow-up, and `frame_wins.rs` pins the pair.
- **Not changed:** no behavioral observation was reinstated. The only way to restore
  symmetry inside the verifier would be to model the port's both-ways comparison, and
  that compares state the original never exposes.

**Should-fix: a `person.last.flags` write the audit did not list for the both-ways
step.** A use released by the returning frame writes bit 0x20 from the outcome before the
return overwrites `last_result`, so the two copies differ there and the port refuses.
Resolution: the same port refusal, described in §2 C.

**Nits:** two lift test names described the old behavior. They are now
`behavioral_flips_every_negation_strict_keeps` and
`fault_last_result_is_compared_only_by_the_strict_relation`.

**Clean:**

- Strict mode: every changed call site keeps the old predicates and the old
  assumption-line behavior.
- Temp masks: the same merge, semi-global pinning and all-live fallbacks.
- No Rust reference to the removed private-helper mechanism remains.
