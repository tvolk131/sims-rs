# `sims-antics`: `.antics` v3.3 Wave 9A-1: Inventory Builder, In-Place `if` Values and Engine Words

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:** `v2/lower/stmt.rs` (`in_place_if_store`) and `v2/lower/stmt/dispatch.rs`
    (the in-place `if` and `match` paths of an assignment).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave9a1_in_place_if.rs` (new) and the
    unit test `in_place_if_stores_reach_only_cells_that_cannot_trap` in `v2/lower/stmt.rs`.
- **Not in scope:** the lift, the lint, the verifier, `sims-vm`, `docs/roadmap.md` and
  open-pack. No corpus file is rewritten. The lifter may write the wider in-place form where it
  builds the same bytes (section 6).
- **Builds on:** the in-place `if` of v2.21
  ([`20261202-antics-ergonomics-lints-and-if-expr.md`](20261202-antics-ergonomics-lints-and-if-expr.md)
  §6), the `InventoryFlags` discard of Wave 8A-1
  ([`20261210-antics-v3-3-wave8a1-spawn-option-flags-and-rel.md`](20261210-antics-v3-3-wave8a1-spawn-option-flags-and-rel.md)
  §3), the engine-word tables of Waves 7A-1 and 7B-1, and the `x = if` note of Wave 8B-1
  ([`20261210-antics-v3-3-wave8b1-control-flow-cleanup.md`](20261210-antics-v3-3-wave8b1-control-flow-cleanup.md)).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Typed `Inventory` builder | **Discarded** (section 2): no corpus site sets only the bits its operation reads. |
| `x = if c { a } else { b };` in place | **Kept, widened** (section 3): own data words, and `bool`, enum and bitflags places. In `beh`, 35 → 86 of 1,572 sites now build the same bytes as their `if` statement. |
| Unnamed engine words | **None named** (section 4): no slot has one verified meaning in `sims-vm`. |
| `while` false-edge reads | **Discarded** (section 5): 4 corpus sites, none reading a binding. |
| `let` + `op=` enum casts | **Already supported** (section 5): this is lifter work. |

## 2. Discarded: a typed `Inventory` builder

Manage Inventory (primitive 51) has a `u16` flags word. `sims-vm`
(`primitives/inventory.rs`) reads these fields from it:

| Bits | Field | Read by operations |
| --- | --- | --- |
| 0 (0x1) | match the GUID | 4 (Next) |
| 1 (0x2) | the count is in a temp | 0–2 (Add, Remove, RemoveAt) |
| 2–3 | the count's temp | 0–2 |
| 5–6 | the count-out temp | 3, 4 (Find, Next) |
| 8–9 | the index temp | 2, 4 |
| 11–12 | the place-out temp | 3, 4 |
| 13 (0x2000) | the owner is in temp 4 | all |
| 4, 7, 10, 14, 15 | reserved, never read | — |

The plan was typed modifiers per field (`.count_in(t)`, `.index_in(t)`, `.place_to(t)`,
`.match_guid()`), compiling to the same bytes, with `.flags(N)` kept only for reserved bits.
The census rules this out:

- `beh` has 3,447 Manage Inventory sites and `strict` 3,485, counting both the
  `Inventory::new(..)` builder and raw `manage_inventory(..)` calls.
- **No site** sets only fields its operation reads. The editor leaves values in the other
  operations' fields.
- Among the 3,430 single-line builder sites in `beh` (3,041 in `strict`):
  - after taking out the bits the operation reads, what is left is 0x901 (1,960 sites), 0x511
    (1,140), 0x880, 0x494, 0x884 or 0x900;
  - 1,978 `beh` sites (1,765 `strict`) set no reserved bit, but their unread bits are still
    fields of other operations.
- The most common builder words are:
  - Find with 0xD11 (954 sites; reserved bits 0x410);
  - Remove with 0x901 (798);
  - Add with 0x901 (458);
  - Add with 0x903 (358).

A spelling that builds the same bytes would have to name fields the operation never reads.
For example, an Add would need `.match_guid().index_in(1).place_to(1)`. That is longer than
`.flags(0x901)` and says something false about the call. As in Wave 8A-1, the builder stays as
it is.

## 3. Kept: wider in-place `if` and `match` values

`place op= if c { a } else { b };` (and `= match`) lowers each value straight into the place,
with no `__ifv` scratch copy. v2.21 allowed this only for an `i16` local, `temp[N]`,
`local[N]`, `param[N]` or `my.attr[N]` with a literal index. Two of its limits were narrower
than its reason:

- **Own data words.** A store to the running object's `my.data[N]` cannot trap, the same as a
  store to `my.attr[N]`, for every `N` below 64 but these:
  - Words 2, 3 and 11 (the container, its slot and the object's ID) trap on a changed value
    (`memory.rs` `store`).
  - Word 25 (the lockout): resolving it wakes the object (`memory.rs` `resolve` → `wake`),
    which faults when a parked frame points past its tree.

  The engine bounds the index at 72, and `sims-vm` creates 72 object data words
  (`factory.rs`). A smaller block is not ruled out (the VM's own fixtures use 64 words), so the
  rule stops at 63.

  The check reads the canonical cell (`canonical_air_cell`), so `my.cook_score` counts as
  `my.data[32]` and `my.id` as `my.data[11]`.
- **`bool`, enum and bitflags places.** These are plain words, like an `i16`. An object place
  stays excluded, because the cursor tracking follows it.

**A folded test on a new place keeps the scratch form.** This covers a folded `if` test
(`if 15 > 0 { .. }`) and a constant `match` scrutinee. On the places and types this wave adds,
such an assignment keeps the scratch form, as it did before. There it stores one value and
marks no staging.

As a staging, it would mark the tree `staged_in_place`. A tree with no other frame word then
comes out with an empty frame, and `finish` lowers the whole object again with copies. That
undoes every other staging in the object. Two corpus objects (a shower in `Deluxe` and one in
`ExpansionPack2`) would have changed bytes in an unrelated tree. A constructed object could
even push another tree past the instruction limit.

v2.21's `i16` places keep their in-place fold. A folded value that is an expression
(`z + 1`) stores in place there, with no scratch local. A first version of this wave sent
every folded test to the scratch form, which brought back the copies.

**Still excluded:**

- another object's words, including `self` in a tree a Sim runs, where `self` is the stack
  object;
- person words (a non-person object traps), motives and globals;
- `/=`, `%=` and flag operations;
- any call or block in the test or the values;
- every case where `copy_staging` holds.

**Known limits, shared with v2.21:**

- A Run Tree By Name call in mode 0 runs the tree on the caller. A caller with fewer
  attributes or data words than the tree's object then traps on the store, in either form. The
  in-place form leaves the test's result as the last result; the scratch form leaves the copy's
  `true`. This already held for v2.21's `my.attr[N]`. This wave extends it to `bool`, enum and
  bitflags attributes and to the data words above.
- The fallback when a tree's layout turns out observable is object-wide. One in-place store
  that leaves its tree's frame empty makes the whole object lower again with copies. Each new
  place widens that exposure. It changes no corpus object (section 7).

### Measurements

The experiment rewrote every corpus `if c { x op= a; } else { x op= b; }` chain (including
`else if` chains) to `x op= if c { a } else { b };`. It then compared the `expand` `.air` of
each rewritten file with that of the original.

| Corpus | Sites | Same bytes, before | Same bytes, now | Different | Type errors |
| --- | --- | --- | --- | --- | --- |
| `beh` | 1,572 | 35 | 86 | 1,436 | 50 |
| `strict` | 1,249 | 1 | 2 | 1,213 | 34 |

The 50 and 34 type errors are enum places given a bare number by the lifter.

**Why the share stays small.** Of the remaining `beh` sites:

- about 680 have a call in the test or a value;
- about 480 store to another object's word (the stack object, the Sim, a motive);
- about 270 are locals where the copy stays observable (`copy_staging`, or a frame the copy
  would leave empty).

`strict` writes its raw words differently, so almost none of its sites qualify.

An earlier prototype admitted every direct place. It reached 180 sites with 0 corpus diffs,
but it let stores to the stack object, the Sim and motives into the in-place path, and those
can trap. It was dropped for soundness.

Calls stay excluded. The trial lowering that reports diagnostics (`check_discarded`) does not
put back every fact the lowering tracks (the tree's `inherit_calls`, for one). A call may also
move the cursor that the tracking follows.

## 4. Engine words: none named

Each slot was checked against current `sims-vm`. A slot gets a name only for one meaning that
the engine code shows.

| Slot | Raw sites (`beh` / `strict`) | Engine use | Outcome |
| --- | --- | --- | --- |
| `person[28]` | 445 / 465 | None. `DAYS_PLAYED = 28` (`daily.rs`) is a **global**, not this word. | Skipped (script scratch, as in 7A-1). |
| `person[59]` | 271 / 277 | Only cleared (`people.rs`, the word lists at the person load and reset). | Skipped. |
| `person[35]` | 267 / 269 | Kept across a rebuild (`person_factory.rs` `KEPT = [32, 34, 35]`); no reader. | Skipped. |
| `person[66]` | 181 / 184 | None. | Skipped. |
| `person[65]` | 133 / 396 | Already `gender_kind` (an enum). The raw sites test bits or do arithmetic, which a strict enum refuses. | Already named; lifter typing. |
| `person[58]` | 86 / 106 | Already `age`. The raw sites read `neighbor.person[58]` (scope 32). `neighbor.age` is a different cell (scope 24, field 2). | Already named. |
| `person[74]` | 64 / 64 | A bit field: bits 0–1 for create (`primitives/create.rs`), bit 3 to silence footsteps (`footsteps.rs`), and a portrait release on write (`memory.rs`). No one meaning. | Skipped. |
| `person[9]` | 63 / 63 | Personality scale 13 of advertisements (`autonomy.rs` `PERSONALITY`). Kept in the neighborhood record on save and restored on attach (`people.rs` `persistent_fields`). Its gameplay meaning stays unnamed. | Skipped. |
| `data[1]` | 284 / 1,226 | Already `facing` (a `Direction`). The raw sites do arithmetic. | Already named; lifter typing. |
| `data[11]` | 114 / 2,050 | Already `id`. | Already named. |
| `data[29]` | 80 / 326 | Already `room`. | Already named. |
| `global[31]` | 107 / 149 | Only written by Generic Sims Call 14 (`primitives/generic.rs`); never read. | Skipped (as in 7A-1). |

The already-named rows are left to the lifter: the raw sites are typed reads it does not yet
write (an enum in arithmetic, a neighbour's person word), not missing names.

## 5. Optional targets

- **`while` false-edge reads.** A temp binding read on the false edge of a `while` test would
  need `test_edges` on the loop's entry and exit edges (`temp_bindings.rs`, `looped`). The
  corpus has 4 `while try_daily(&mut slot_0)` sites (HelpSystem and HDHelpSystem, in `beh` and
  `strict`), and none reads a binding. Discarded for now.
- **`let` + `op=` enum casts.** `(sim.facing as i16 + 4) % 8` and `sim.facing as i16 % 8`
  already build the same `.air` as `let mut s: i16 = sim.facing; s %= 8;`. The compiler needs
  nothing; the lifter can write the cast form.

## 6. For the lifter

- `x op= if c { a } else { b };` builds the same bytes as its `if` statement for:
  - a local, `temp[N]`, `local[N]` or `param[N]`;
  - the object's own `my.attr[N]`, or `my.data[N]` below 64 except words 2, 3, 11 and 25;
  - an `i16`, `bool`, enum or bitflags place;

  with no call in the test or the values, and outside `copy_staging`. Elsewhere, the lifter
  should keep the `if` statement.
- `= match` follows the same rule.
- On the new places, a folded test or constant scrutinee keeps the scratch form, so the `if`
  statement is the byte-exact spelling there.

## 7. Verification

- **Byte identity:** IFF, WAV, PACK and `.air` are identical to `main` for `v108-8c2/beh`,
  `v108-8c2/strict` and `open-pack/objects` (0 diffs).
- **Corpus checks:** `check-corpus` reports 0 failures on all three.
- **Tests:**
  - the new integration tests:
    - byte identity for data, enum, `bool`, bitflags and `match` places;
    - folded tests;
    - the scratch form for other objects' words, the guarded, lockout and high data words,
      calls and `/=`;
    - the two review regressions (section 8);
  - the unit test for the place rule;
  - fmt, workspace clippy, docs with and without private items, the `sims-antics`, lint,
    lift and verify tests, the 515 open-pack specs, and `check_repository.py --history`.

## 8. Review

GPT-6.2 Sol reviewed the first version. Its findings and what was done with each:

- **A folded test on an `i16` attribute lost its in-place fold.** A hundred
  `self.n = if 15 > 0 { z + 1 } else { 9 };` went past the instruction limit.
  - Fixed: only the new places skip a folded test.
  - Test: `a_folded_test_on_an_attribute_keeps_its_in_place_fold`.
- **A constant `match` scrutinee on a new place staged.** Alone in a tree, it left the frame
  empty, and the object-wide fallback pushed a second tree past the limit.
  - Fixed: the `match` path skips a constant scrutinee on the new places.
  - Test: `a_folded_match_on_a_new_place_does_not_unstage_other_trees`.
  - The `temp[N] = if ..` path before it can still stage a folded assignment. That path is
    v2.21's and unchanged.
- **Data words that fault.** Word 25 (`in_use`) wakes the object on resolve, and words 64–71
  are past a 64-word block. The first version also cited 88 words, which is the person block.
  - Fixed: the rule stops at 63 and leaves out word 25.
  - Tests: `guarded_lockout_and_high_data_words_keep_the_scratch_copy` and the unit test.
- **Typed attributes under Run Tree By Name mode 0.** Kept, and documented in section 3 as
  the limit v2.21's `my.attr[N]` already has.
- **The Inventory census missed raw `manage_inventory(..)` calls.** The totals are corrected;
  the conclusion holds.
- **`person[9]` is persisted.** Added to the table; still not named.
