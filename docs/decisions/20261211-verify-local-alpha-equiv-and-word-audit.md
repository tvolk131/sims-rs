# `sims-antics-verify`: Slot-Agnostic Local Operands, and an Audit of Numeric Engine Words

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Verifier:** `sims-antics-verify` `verify/live/state.rs` (`local_names`,
    `renamable_local_positions`, `only_renamable_operands_name`, `caption_reads_locals`,
    `reads_unlisted_locals`, `yield_word`, `unlisted_frame_writes`, `may_yield`,
    `may_be_main`, `waits_for_notify`), `verify/live/primitives.rs` (the primitive event and
    the symbols of its frame writes), `verify/live/check.rs` (when the whole tree may be
    renamed, and a tree's entry node), `verify/lockstep.rs` (word 0 at a yield, and the entry
    node),
    `verify/live/interner.rs` (`FrameVal::Locals`, `LocalName`, `renamed_write`) and
    `verify/live/difference.rs`.
  - **Tests:** `sims-antics-verify` `tests/integration/local_names.rs` (new) and the unit tests
    in `verify/live/state.rs`. Two `sims-antics-lift` pilot tests
    (`tests/integration/equiv_pilot_upgrades.rs`) keep a value in `local[0]` across a yield.
    That is sound only outside `Main` (section 3.4), so they now say the tree is not `Main`.
    This is an approved exception to the scope; the lift's code does not change.
  - **Audit:** section 5 is read-only. It names nothing. It records findings for the
    engine-word wave that follows.
- **Not in scope:** `sims-antics`, the lift's code, the lint and `sims-vm`. No corpus file changes.
- **Builds on:** the behavioral relation
  ([`20261123-verifier-behavioral-mode.md`](20261123-verifier-behavioral-mode.md)), the
  whole-tree local renaming in `sims-antics` `analysis/rename.rs`, and the by-value local reads
  of `Explorer::value_read_locals`.

Every tree in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Rename locals across unknown `$Local` text | **Refused, unsound** (section 2): a player-typed name can put a `$Local:N` token in the text. |
| Slot-agnostic primitive events | **Kept** (section 3): sound, and strictly more general than whole-tree renaming. Every `beh` tree stays proven. 11 `beh` files get a more idiomatic lift; 20 lose idiom where an unsound proof is withdrawn (section 4.3). |
| The 10 strict inconclusive trees + 1 omitted | **Not a verifier gap** (section 4.3): settled lift gaps in one file. |
| Frame reads and writes the frame-use table does not list | **Fixed** (section 3.4). Five gaps: Set To Next mode 6 with no parameters reads `local[0]`; a Special Effect caption may read any local; Notify and wake write a sleeping frame's `param[0]`; Create New Object Instance writes word 0 of a new object's `Main` at its first yield; and Notify may look at a `Main` tree's node 0 before it runs. Eight false proofs predate this change. A ninth came with the first draft. |
| Numeric engine words | **Audited** (section 5): 3 words are worth naming, 9 already have a name the lifter does not use yet, and 11 should not be named (one of them borderline). |

## 2. Refused: renaming locals that unknown text may read

The brief's premise was that the `$Local` inconclusive cases are locals the two trees keep in
different slots, which a sound alpha-renaming could equate. A probe of the lift's trial checks
showed what they are. On a 40-object sample, 120 of the 501 inconclusive trial checks stop at
a `$Local` event. Every one of them is a Dialog or Action String whose strings the checker does not
know (`FrameVal::AllLocals`). None has strings that are known (`TextLocals`).

Renaming there is unsound, and the checker is right to compare every local by number:

- `sims-vm` formats text in a fixed pass order (`primitives/dialog/text.rs` `format_text`). It
  substitutes family and object names **before** the `$Local` pass.
- A catalog name prefers the player-typed name (`text.rs` `catalog_name`). So a name the player
  types, such as `$Local:3`, becomes a token that the `$Local` pass then fills in with local 3.
- So when the strings are not known, the text may read **any** local by number. Two trees that
  differ only by which slot holds a value can then show different text.

A second premise was also wrong. Locals do not start at zero. `sims-vm` starts them with whatever
an earlier frame left in frame storage (`interpreter/frames.rs`). `$Local:N` also leaves the
token as written when N is at least the local count (`dialog/passes.rs`). Both facts make the
slot number observable.

The existing behavior stays: `AllLocals` compares every local by number, and the renaming
refuses a tree with unknown text.

## 3. Kept: primitive events that do not record slot numbers

### 3.1 The gap

Whole-tree renaming (`rename::candidates`) permutes clean slots. It is all or nothing. A tree
with unknown text, an unmodeled primitive, a call that reads its arguments from the following
nodes, or kind 4 is not renamed at all. And a permutation must be found by its heuristics.
Wherever renaming does not apply, a primitive event recorded the local numbers its operands
spell. The probe showed slot bytes as the first difference: Animate's event local in one slot
against another, Get Direction To's destination, and cut-point classes that then disagreed.
There was a second effect. A primitive's frame write made a symbol keyed by the slot
(`SymKey::FrameMaybe(prefix, scope, slot, old)`). So the same store into two slots made two
different values, and every later read told them apart.

### 3.2 The rule

Under the behavioral relation, for a built-in primitive (`Explorer::local_names`):

- **Which operands.** Those that name a local the renaming follows: `local_operands`, plus
  Animate's event local with flag 0x20. Generic operands the event already records by value,
  whatever scope spells them (`value_operands`), are left out. Without that, a local on one
  side against a parameter or literal on the other would no longer compare by value.
- **When it applies.** No other operand may name one of those slots. The check moves the
  in-frame slots to fresh numbers twice, at bases 100 and 110. It then requires that
  `primitive_frame_uses` and `primitive_frame_writes` move exactly those uses and nothing else
  (`only_renamable_operands_name`). This is the same test `rename::renamed` makes for a whole
  tree. It guards against the operand tables drifting apart. A primitive that may read every
  local (`AllLocals`, `WholeFrame`) is excluded, and so is a Special Effect that names a
  caption. Local 0 for Set To Next mode 6 in a frame with no parameters is also excluded
  (section 3.4).
- **What the event records.** A `FrameVal::Locals` entry, in operand order. Each operand is one
  of:
  - `Read`: an in-frame local the primitive only reads. Its frame read shows `BY_VALUE` with
    its value.
  - `Written(k)`: an in-frame local the primitive may write, first named by operand `k`. Its
    frame read and destination show `BY_VALUE`, and the pattern records which operands share
    it.
  - `Exact(n)`: a local outside the frame, or any local when the check fails. It keeps its
    number. The VM traps or reaches past the frame by an amount the number decides.

  The event's operand bytes for these operands are 0. Read-only locals that
  `value_read_locals` already showed by value stay `Read` either way.
- **The written value.** The new value's symbol is
  `FrameMaybe(prefix, 25, renamed_write(k), old)`. That is the operand that first names the
  slot, never the slot. `renamed_write(k)` is negative, so it never equals an in-frame slot
  that another write keys by number.
- **Mismatches.** A `Locals` difference is only ever `Possible`. That makes the pair
  inconclusive, never different.

### 3.3 Why it is sound

The relation does not observe frame storage. A built-in primitive acts on an in-frame local
only through its slot. It reads the value there, and it may store a value there. Across a
yield, nothing but the running tree writes its locals, with one exception: an object's
`Main` may have `local[0]` written while it waits (section 3.4), and the checker keeps that
slot's number there. Notify Out of Idle writes only parameters. So two runs of one event,
from equal histories, with equal `Locals` entries and equal frame values, behave the same:

- **Equal reads.** Every value the primitive reads is in the event.
- **Equal aliasing between reads and stores.** Equal `Written(k)` patterns mean that a read
  sees the store in one run exactly when it does in the other. Two reads of one slot behave the
  same as reads of two slots that hold equal values.
- **Equal stores.** The stored value depends on the event, its history and the outcome, which
  `prefix` names, and on the slot's old value, which the symbol records. It does not depend on
  where the slot is. Two runs that store it in different slots hold equal symbols afterwards.
  Each later read of the slot finds the same value, and the comparison of that read decides
  the rest.

A local's starting value stays keyed by slot (`SymKey::InitLocal`). So a read of a slot that
may still hold what an earlier frame left there is never equated across slots. Unknown text and
unmodeled primitives still compare every local by number.

The integration tests check both directions:

- **Proved:**
  - an event local or a draw kept in another slot where the tree may not be renamed;
  - swapped draws when the same draw is read;
  - a loop that carries an event local in another slot, through the cut-point proof;
  - the same aliasing in other slots.
- **Not proved:**
  - a read of a slot the event did not go to;
  - a slot the event may leave unwritten;
  - text that may read the slot after the write;
  - a local outside the frame (against another one outside, or one inside);
  - swapped draws when the other draw is read;
  - a destination that aliases a read operand, against one that does not;
  - a loop that tests a slot other than the event's;
  - the reads in section 3.4, at the event and through whole-tree renaming.
- **Strict mode** still tells the slots apart.

### 3.4 Fixed after review: frame reads and writes the table does not list

Four reviews found frame words that the frame-use table (`sims-antics`
`analysis/frames.rs`) does not list. Both the event and whole-tree renaming trust that table.

- **Set To Next mode 6.** Mode 6 compares against word 0 of frame storage, which is
  parameters followed by locals (`set_to_next.rs`). With no parameters, that word is
  `local[0]`. The table lists only `param[0]`, which is outside such a frame.
- **Special Effect with a caption.** When the effect shows, the VM formats caption entry
  `ops[5]` (1-based; 0 is none) through the text formatter (`special_effect.rs`, `caption`).
  The text's `$Local` tokens may read any local. The table lists only the duration local.
- **Sleep and Idle for Input.** While a frame waits at either one, Notify Stack Object out of
  Idle clears its `param[0]` (`notify.rs`). Waking a sleeping object stores the time it had
  left there (`memory.rs`, `wake`). This happens whichever parameter the Sleep names. The
  table lists only the named one.
- **Create New Object Instance into `Main`.** With flag 0x02 or 0x10, Create writes word 0 of
  the new object's bottom frame: `param[0]`, or `local[0]` when there are no parameters
  (`create.rs`). It does so after the object's first turn (`factory.rs`). A turn ends only
  at a yield or when `Main` returns, because running out of budget faults. So a `Main` tree
  may find word 0 changed after any node that yields, including a call, and after Special
  Effect's own yield, before it reads its duration and caption.
- **Notify before `Main` runs.** `Main` is installed at node 0 before Init runs
  (`factory.rs`). Other objects also run before its first turn. Notify looks at the node
  a frame waits at, so it sees node 0. At a Sleep or Idle for Input, it writes `param[0]`,
  or faults when there is none.

The gaps produced these false `Equivalent` verdicts:

| Case | Where | Before this change |
| --- | --- | --- |
| Two trees set `local[0]` differently before the same mode-6 Set To Next | event | wrong in both relations |
| Two trees keep the same values in swapped slots before a mode-6 Set To Next; whole-tree renaming swaps them | renaming | wrong (behavioral) |
| The same, before a captioned Special Effect | renaming | wrong (behavioral) |
| An Animate event local in another slot before a captioned Special Effect | event | inconclusive; the first draft of this change made it wrong |
| `param[0]` copied before a Sleep on one parameter, against a copy made after it | event | wrong in both relations |
| A `Main` tree's Special Effect duration in `local[0]`, against `local[1]` holding the same value | event | wrong (behavioral) |
| A copy of a `Main` tree's `local[0]` made before a yield, against one made after it | event | wrong in both relations, and in the lockstep checker |
| The same in strict mode with `allow_locals_from_zero` set; the second draft honored it there | event | wrong in strict mode |
| `param[0]` copied before a Sleep, in the lockstep checker | lockstep | wrong |
| A `Main` tree that starts at a Sleep, against one that compares first, then sleeps | entry | wrong in both relations, and in the lockstep checker |

The table belongs to `sims-antics`, so it stays as it is. The checker covers these words
instead:

- **At the event.**
  - Set To Next mode 6 with no parameters records `local[0]` by number, with its value
    (`Explorer::set_to_next_word0_local`). It never renames local 0 there.
  - A captioned Special Effect records every local by number (`FrameVal::AllLocals`,
    `caption_reads_locals`), in both relations. Its operands are not renamed.
  - Sleep and Idle for Input may also write `param[0]` (`unlisted_frame_writes`).
  - In a tree that may be `Main`, anything that may yield (`may_yield`: a call, or any
    built-in primitive except those that return their result directly) may write word 0
    (`yield_word`). With no parameters, such an event keeps `local[0]` by number and never
    reads it by value (`local_0_may_change_at`). Then a read after the primitive's own
    yield, such as Special Effect's duration, is compared on the same slot on both sides.
    That slot's new value is the same symbol on both sides.
- **At entry.** A tree that may be `Main` (in the lockstep checker, any tree) must agree on
  whether node 0 is a Sleep or Idle for Input (`waits_for_notify`). Otherwise the check is
  inconclusive.
- **The lockstep checker.** It does not know which trees are `Main`. So after any node that
  may yield, word 0 may be written, before the node's own stores. Where both sides hold the
  same value there, both get the same unknown value. Where they differ, both keep their
  values, which is one run that may happen, so a counterexample still stands. A proof
  through such a node becomes inconclusive instead. A `may` write that gave both sides one
  fresh value would erase that difference. An existing soundness test caught this in a
  draft.
- **Whole-tree renaming.** `check_bhav_live_equivalent` does not try renaming when either
  tree has one of those nodes (`reads_unlisted_locals`). That includes any node that may
  yield in a tree that may be `Main` and has no parameters. A renaming follows the operands
  that name locals, so it would move what those nodes read and write.

"May be `Main`" means that the behavioral relation's `allow_locals_from_zero` does not
rule it out (`may_be_main`). The behavioral lift and the file check set that option from
the files' `Main` entries. Strict mode ignores the option, as it documents, so in strict
mode every tree is treated as possibly `Main`. That is
conservative: both sides write word 0 with the same symbol, so only trees that move a
word-0 access across a yield lose a proof.

Each row has a test that fails before the fix:

- `set_to_next_mode_6_reads_local_0_in_a_frame_with_no_parameters`;
- `whole_tree_renaming_keeps_word_0_for_set_to_next_mode_6`;
- `a_special_effect_caption_reads_every_local_by_number`, which covers both the event and
  renaming. Without a caption, it checks that both are still proved;
- `a_sleep_may_change_param_0_whichever_parameter_it_names`;
- `a_main_tree_s_local_0_may_change_at_a_yield` and
  `a_copy_of_a_main_tree_s_local_0_depends_on_the_yield`, which also covers strict mode with
  the option set and the lockstep checker. Both check that a tree known not to be `Main` is
  still proved;
- `a_main_tree_starting_at_a_sleep_is_not_one_that_starts_elsewhere`.

The Sleep and copy tests also run the lockstep checker.

`a_set_to_next_cursor_in_word_0_keeps_its_number` guards the local-0 exclusion. The table
entries can be fixed in a `sims-antics` wave, so the renaming would see them too.

The review also checked the rest of `sims-vm`. No other primitive falls back from a
parameter to a local. Dialog and Action String are the only other built-in primitives that
format text, and the table lists them as `AllLocals`.

## 4. Measurements

### 4.1 Lift trial checks on the 40-object sample (behavioral)

These numbers are from the first draft, before the fixes in section 3.4. The full relift in
section 4.3 is from the final change.

| | Before | After |
| --- | --- | --- |
| Lift summary | 142 identical, 1,361 equivalent, 0 inconclusive | same |
| `.antics` output | — | byte-identical |
| Proofs that needed whole-tree renaming | 84 | 47 (37 are now proved as written) |
| Inconclusive trial checks | 501 | 502 |
| … of which stop at a `$Local` event | 120 | 165 |

There is one more inconclusive trial check. Before, a slot-byte mismatch called it
`different`. Now it gets past that event and stops at a later unknown-text event. The lift
rejects both. The `$Local` share grows by 45 because cut-point proofs that used to stop at a slot mismatch
now get further, and then stop at unknown text instead.

### 4.2 The guard-join probe

The probe joins every adjacent same-exit guard run in each `beh` file that has one, then
checks the joined file against the original. It covers 447 files, of which 379 build. It
gives no per-tree verdict change. The 21 `$Local` stops are all unknown text (section 2).

### 4.3 Full relift

The full relift covers 1,191 objects, both modes. Each was compared with the same run
before this change, which was lifted from `main` at the same commit.

| | Before | After |
| --- | --- | --- |
| `beh` lift summary | 2,401 identical + 23,805 equivalent = 26,206 proven, 0 inconclusive | same: 26,206 proven, 0 regressions |
| `strict` lift summary | 24,278 identical + 1,917 equivalent, 10 inconclusive, 1 omitted | same |
| `strict` `.antics` output | — | byte-identical |
| `beh` `.antics` output | — | 31 files change, 10 fewer lines (below) |
| `check-corpus` | 0 failures in each mode | same |

Two groups of `beh` files change. **11 files gain** forms the lift already had (40 fewer
lines). Their trial checks used to stop at a slot mismatch and now prove:

- 15 `#[slot(N)]` pins are dropped;
- 7 more `x = if c { a } else { b };` values;
- 1 `locals = N` attribute is dropped;
- 2 `unsafe { call_with_temps!(..) }` calls become typed calls;
- 1 counted `loop` becomes `for _ in 0..3`.

**20 files lose** idiom (30 more lines, 24 more `#[slot(N)]` pins, 3 counted `for` loops
back to `loop` with a decrement). Before, whole-tree renaming or a join proved these trees
without regard to a frame read or write the table does not list (section 3.4). Those proofs
were unsound, so the lift now keeps the slots. Every tree is still proven.

- 7 files have a Special Effect with a caption: 13 pins, 22 lines and all 3 loops.
- 13 files have a tree that may be Main and keeps a value in `local[0]` across a yield. A
  slot pin stays (11 pins), or a `let x = v;` becomes a declaration before a guard and an
  assignment inside it, because the value may change at the yield.

Net against `main`:

- 3,301 → 3,310 `#[slot(` pins;
- 1,168 → 1,175 `= if` values;
- 5,498 → 5,496 `call_with_temps!`;
- 1,233 → 1,231 `for _` loops;
- 782,909 → 782,899 lines.

**Runtime.** On the 40-object sample, each object was lifted alone, base and new interleaved
four at a time. The total was 380.7 s before and 380.9 s after, so the change is runtime
neutral. Full relifts (beh and strict run together) took:

- 24:54 for `beh` and 18:48 for `strict` before the change;
- 27:52 and 20:57 for the first draft;
- 14:33 and 9:58 for the final change.

Back-to-back batch runs of the sample vary by 80–93 s for the same binary. So these
differences are machine noise, not a speed change in either direction.

The tests: 4 of the 5 that must prove fail on the checker before this change. The fifth
(swapped draws) already held through the Random Number model and stays as a guard.

The 10 inconclusive trees and the 1 omitted tree in `strict` are all in one person object's
file. They are settled lift gaps, not proof failures:

- a semi-global resource (GLOB 128) the rebuild does not reproduce byte for byte, so trees
  that may run outside code are checked as code only;
- a tree run by a name the file does not define;
- a format-0x8001 tree with 224 arguments, which has no v2 spelling.

None of them depends on local slots, and none can be fixed in the verifier.

## 5. Audit: numeric engine words

This is a read-only census of the most frequent unnamed numeric words in the lifted corpus,
checked against `sims-vm`. "Already named" means `.antics` has a spelling the lifter does not
emit yet for these sites. That is lifter work, not a new name.

### 5.1 Person words (`.person[N]`)

| Word | Engine meaning | Recommendation |
| --- | --- | --- |
| 28 | None. The engine never reads or writes it; scripts only. | Do not name. |
| 59 | None; scripts only. | Do not name. |
| 35 | None; scripts only. | Do not name. |
| 66 | None; scripts only. | Do not name. |
| 65 | Person kind (sex and species bits). | Already named (`gender_kind`, `kind`): lifter work. |
| 58 | Age. | Already named (`age` on handles). The neighbor record's age is a different field. Low priority. |
| 74 | A flags word: overhead marker and tint bits, voice, footsteps, portrait release. | **Candidate:** a bitflags word naming only the fixed bits the engine tests. |
| 9 | A generic 0–1000 scale. Read as an advertisement personality scale and by a sound query. | Do not name: there is no one meaning. |
| 76 | None; scripts only. | Do not name. |
| 75 | None; scripts only. | Do not name. |
| 32 | Visitor kind. | Already named (`visitor_kind`, `is_visitor`): lifter work. |
| 19 | Cleared by the engine when a foreground animation clip ends. Scripts give it the rest of its meaning. | Borderline. Do not name until the scripts' use is settled. |

### 5.2 Object data words (`.data[N]`)

| Word | Engine meaning | Recommendation |
| --- | --- | --- |
| 1 | Facing, eighths of a turn. | Already named (`facing`, a `Direction` enum): lifter typing. |
| 11 | Object id. | Already named (`id`): lifter work. |
| 29 | Room. | Already named (`room`): lifter work. |
| 25 | In-use lockout. | Already named (`in_use`): lifter work. |
| 2 | Container (read-only) on objects. 26 of 35 sites, though, are the neighborhood record's word 2 (a tutorial house number), which is a different table. | **Candidate (small):** name the neighborhood word separately; leave the object word as `container`. |
| 5 | Wall adjacency, relative to the facing. | Already named (`wall_adjacency`, bitflags): lifter work. |

### 5.3 Globals (`global[N]`)

| Word | Engine meaning | Recommendation |
| --- | --- | --- |
| 31 | Written only by a generic store; the engine never reads it. | Do not name. |
| 15 | Ambiguous: a game-context mode in some engine paths, a language in others. | Do not name until settled. |
| 26 | The tutorial flag, used the same way everywhere. | **Candidate:** name it in a `sims-antics` wave. Check for a clash with the existing tutorial builtins. |
| 9 | Selected family. | Already named (`selected_family`): lifter work. |
| 34 | The scratch-pointer word, with aliasing the verifier refuses to model (`Global 34`). | Do not name. |

Names already in place: the person and object-data tables are in `sims-antics`
`v2/lower/tree.rs`, the globals are in `v2/parser.rs`, and the lifter's own spellings are in
`sims-antics-lift` `engine_names.rs`. The earlier audits are
[`20261209-antics-v3-3-wave7a1-option-try-and-fields.md`](20261209-antics-v3-3-wave7a1-option-try-and-fields.md)
and
[`20261211-antics-v3-3-wave9a1-inventory-if-expr-words.md`](20261211-antics-v3-3-wave9a1-inventory-if-expr-words.md)
§4.
