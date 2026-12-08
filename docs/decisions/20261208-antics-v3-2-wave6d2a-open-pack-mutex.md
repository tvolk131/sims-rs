# `open-pack`: `.antics` v3.2 Wave 6D-2A: `Mutex<()>`, `on_drop` and the Held-Entry Lock Proof

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** every object, template and spec in `open-pack/`, and the lock prover in
  `crates/sims-antics-verify/src/verify/{lock_state, lock_proof, lock_ops, safety}.rs` with its
  tests (`verify/tests/wave6d2a.rs`).
- **Builds on:** [Wave 6D-1](20261208-antics-v3-2-wave6d1-mutex-and-mir-drop.md), which added
  `Mutex<T>`, `try_lock`, `is_locked`, `on_drop` and `defuse`.
- **Leads to:** Wave 6D-2B, which deletes `#[interaction(.., lock = ..)]`, `with lock(..)` and
  `defer { .. }` from `sims-antics`. After this PR nothing in `open-pack/` uses them:
  `grep -rn "lock =\|with lock\|\bdefer\b" open-pack/` finds nothing.

## 1. Problem

Wave 6D-1 added the guard model, but `open-pack/` still used the three old forms: 43
interactions with `lock = self.<field>`, one `with lock` (the stove's `cook` functional) and
three `defer` blocks. Wave 6D-2B cannot delete the old forms until the pack stops using them.

The verifier also had a gap. Its lock prover starts every tracked lock word at 0, because the
guard says the word is free. A `try_lock` adds a second path, where the action finds the word
already held. The prover treated that path as unreachable, so it never checked the property the
path must keep: a Sim that finds a lock taken must not release it. The old `lock =` form broke
this property (§2.2).

## 2. Decision

### 2.1 Fields

Each locked `bool` field becomes `Mutex<()>`, in the same position:

- `occupied` on 21 objects;
- `partner_joined` on the stereo;
- `challenger_seated` on the chess table.

A `Mutex<()>` is one attribute word, 0 when free and 1 when held, so each object keeps its
attribute layout and the values that saved lots hold. The `occupied: false` lines in
`impl Default` go away, because a mutex takes no value there.

The floor lamp keeps `occupied: bool`. Nothing ever locks it, and the field only reserves the
slot.

### 2.2 Interactions

`lock =` used to wrap the whole run body in `with lock(self.f)`. That form set the word to 1
**before** `approach(sim)`, without testing it first. Its guard was `!self.f && <guard>`. Each
migrated interaction now:

- **drops `lock = self.f`** and takes the lock as the first statement of its action, so the
  lock is still taken before the Sim walks over:

  ```rust
  let Some(_guard) = self.occupied.try_lock() else {
      return false;
  };
  ```

- **tests the lock in its guard method.** An expression guard becomes
  `!self.f.is_locked() && <expr>`. A block guard (chess, stereo, easel, mirror) folds the test
  into its first `if`: `if self.f.is_locked() || <cond> { return false; }`.
- **gets its own guard method where it had none.** The guards of `Use Phone`,
  `Order Groceries` and `Freshen Up` used to be made up by `lock =`. They are now written out
  as `can_use_phone`, `can_order_groceries` and `can_freshen_up`, one method each. One shared
  method would merge their guard trees and renumber every later tree.

**One behaviour change, under contention only.** Suppose two Sims both pass the guard before
either one starts its action. Before, the second Sim set the held word to 1 again and shared
the object. When the first Sim left, it set the word to 0 while the second was still using the
object. Now the second Sim's `try_lock` fails, so it gives up and leaves the first Sim's lock
held. Five new specs pin this, one each for the toilet, the phone's service menu, the mirror's
`Freshen Up`, chess's `Join Chess` and the stereo's `Join Dance`. Each runs the action with the
word already 1 and expects `false` with the word still 1. All five fail on `origin/main`.

**The trash can's guard is split.** `can_dispose_trash` guarded both `Dispose Trash` and the
`dispose` functional. The old `lock =` added the occupancy test only to the interaction's
guard tree. Now the interaction keeps `can_dispose_trash`, which tests the lock, and the
functional gets `can_take_scraps` (`trash_count < MAX_TRASH`). So a plate's scraps still go into
a can someone is standing at.

**The stove's `cook` functional.** It used to read
`if !approach(sim) || self.occupied { return false; } with lock(self.occupied) { .. }`. It now
reads `if !approach(sim) { return false; }`, then the `try_lock` above, and then the old body
one level less indented. `try_lock` tests and takes the word with no yield in between, which
the separate test did by hand.

**Reads elsewhere** become `is_locked()`: the toggle template's `can_turn_off`, the front
door's lock and unlock guards, the counter's functionals, the phone's `may_sign_on` and
`may_quit`, and the dance and game state checks on the stereo and the chess table.

### 2.3 `defer` becomes `on_drop`

| Site | Now |
|---|---|
| `open-double-bed` `sleep_side` | `let _wake = on_drop(\|\| { .. });` |
| `open-cot` `nap_here` | `let _rumple = on_drop(\|\| { .. });` |
| `open-fridge` `cook_meal_here` | `let refund = on_drop(\|\| { self.stock += 1; credit_funds(MEAL_COST); });` .. `refund.defuse();` |

The fridge no longer needs its `let mut committed = false;` flag or the `if !committed` test.
Every early return still refunds. The path that serves the plate defuses the guard and emits
no refund code. The bed compiles to the same bytes as before.

### 2.4 `#[derive(Default)]` on the phone

`OpenWallPhone`'s `impl Default` set only zeros: `CallOutcome::None` is `= 0`, and the mutex
starts free. So the struct now derives `Default` instead. The other six `impl Default` blocks
set values other than zero and stay.

### 2.5 The held-entry lock proof

`collect_entry_tests` (in `lock_state.rs`) finds the words an action tree tests before taking
them. It looks for the shape `try_lock` compiles to. A gate is a test `if stack.attr[k] != 0`,
or the same test written as `== 0`, whose held edge gives up: nothing reachable from that edge
takes the word, meaning nothing stores anything but a literal `0` in it (an indexed
`stack.attr[param[i]]` store counts). Whatever the held branch does before it leaves is left to
the proof, including clearing the word.

A word counts when the tree reaches a gate from its entry, and every take of the word lies
behind one: no path from the entry reaches a take without passing a gate. These trees ask for no
held proof:

- a tree that can take the word untested, such as the legacy `lock =` / `with lock` shape,
  including a later test of a word the tree took and released;
- a tree whose test's held branch goes on to take the word anyway.

For each such word that is also a tracked lock, `verify_object_locks` runs the proof again.
`prove_interaction_lock_safety(.., held_entry: Some(k), ..)` starts with `stack.attr[k]` set to
`LockVal::NonZero`. That value stands for some unknown non-zero holder: the `1` of a
`Mutex<()>`, or the Sim a `Mutex<ObjectId>` names. The proof requires the word to stay surely
non-zero on every top-level exit. Inside the proof:

- A zero test of the word is decided by the non-zero value. Any other test of it, such as
  `== 2`, takes both edges.
- A bit view of the same word that is also tracked does not clear the held seed.
- A clear through a cursor that may name the target makes the word unknown. The release proof
  ignores such a clear, since it cannot leak a lock.

A failure is `LockProofFailure::ForeignRelease`. It is reported as `LockLeak` with the message
"occupancy lock stack.attr[k] held by another Sim at entry is released on reachable .. exit".

Each held-entry proof counts as one more lock invariant. `SafetyReport::held_locks_verified`
and `PackSafetyReport::total_held_locks_verified` give the count on its own. The proof uses the
same sliced and exact explorations, so the `#[cfg(test)]` cross-check of the slice covers it.

The new check applies only to trees that test the word themselves. A tree that takes a lock
without testing it first is not held to it, because nothing in it handles the held case. This
covers the trees the old `lock =` form made and the original game's objects. Bit locks
(`flag_test` / `flag_set`) get no held-entry proof. No `Mutex<T>` compiles to one. Like the existing
proof, the held-entry proof keeps the word fixed across a yield. It does not model another Sim
releasing the word while this one sleeps.

## 3. Consequences

- **Compiled output.** Only BHAV bodies change. `verify-equiv --all` against `origin/main`
  reports every TTAB, OBJD, STR#, SLOT, BCON and sprite resource of the 27 objects identical,
  so tree IDs, interaction tables and attribute layouts are unchanged. Init stores 0 into each
  mutex word ([6D-1 §2.4](20261208-antics-v3-2-wave6d1-mutex-and-mir-drop.md)). Each action
  gains its held test. Guards differ only in the branch result they leave behind. The double
  bed's file is byte-identical.
- **Verifier.** `sims-antics verify open-pack` reports 247 BHAVs and 0 violations, as before,
  with 99 lock invariants: the same 56 release invariants plus 43 held-entry invariants, one
  per locked interaction. The 46 per-interaction lock proofs are all still there, and the slice
  still proves each one (`wave5a`). Each grew by one state, the entry test.
  `verify/tests/wave6d2a.rs` covers:
  - the three `try_lock` forms, with `Mutex<()>` and `Mutex<ObjectId>`, proven in every mode;
  - `.air` trees that release a lock they found held, which every mode catches while the
    release proof alone passes them. The release happens in one of four ways: a clear at entry;
    a clear through a cursor that may name the target; a clear of holder `2`; or a held branch
    that clears the word before giving up;
  - the entry-test rules, including a test after the tree took the word, which asks for no held
    proof (as does a legacy `with lock` loop followed by a test of its word, in
    `sims-antics-lift`'s `tiers_1_2_review`);
  - a word tracked both whole and as a bit, which still proves;
  - the open-pack totals.
- **Saves.** The open-pack save slot key goes from `open-pack:v7:` to `open-pack:v8:`
  (`crates/sims-game/src/open_pack.rs`). A saved thread resumes at a node number of its tree,
  and the 43 locked actions and the fridge's cooking tree are numbered differently now. A lot
  saved from an earlier pack keeps its v7 slot, which the upgraded pack never reads.
- **Known regression: the fridge's fallback search.** When Find Best Object picks a foreign
  counter or stove, the fridge's `let Some(..) = find_best::<prep / cook>()` falls back to a free
  open-pack one, but only if the functional's guard is a simple attribute test.
  `summarize_functional_guard` (`crates/sims-antics/src/v2/lower/schema.rs`) recognises
  `!self.flag` on a `bool` field but not `!self.occupied.is_locked()`. So the counter's and the
  stove's guards now count as `Complex`, and the fallback is off: on a lot that mixes in a
  higher-scoring counter from another pack, the fridge stops instead of using a free open-pack
  one. An open-pack-only lot is unaffected. The fix belongs to the compiler: treat
  `self.m.is_locked()` on a `Mutex` field as the same attribute test (it is one word, 0 when
  free). A mixed-object spec should come with it.
- **Specs.** `sims-antics test open-pack/tests` passes 515 cases (508 existing plus 7 new). The
  new cases are the five contended ones in §2.2 and guard cases for `Use Phone` and
  `Order Groceries` on a busy line. `sims-antics lint` reports nothing on the pack, and
  `sims-antics fmt --check` passes.
- **Follow-ups.** Wave 6D-2B deletes the old forms from the compiler, and it should also teach
  the guard summary `is_locked()` (the regression above). After that the lifter can emit
  `try_lock` and `on_drop` too.
- **Reopen if** an object needs a Sim to share a locked object with the Sim that holds it (the
  old `lock =` sharing in §2.2), or a tree tests a lock word at entry for a reason other than
  taking it, so that the held-entry proof flags it wrongly.
