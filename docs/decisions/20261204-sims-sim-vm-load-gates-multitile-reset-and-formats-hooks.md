# sims-sim and sims-vm: the selection's load gates, the tile cursor's reset order, and the #764 follow-ups

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/load.rs` (`Household`, `CONTROLLER`,
    `World::finish_selection`), its callers in
    `crates/sims-vm/src/boot/loading.rs` (with the family lookup, now
    `sims_content::Neighborhood::family_loaded_into`) and
    `crates/sims-vm/tests/integration/resize/visits.rs`, and
    `crates/sims-sim/tests/integration/load.rs`
  - `crates/sims-vm/src/buy/held.rs` (`create_tile_cursor`, new
    `reset_tile_cursor`) and `crates/sims-vm/src/buy/tests.rs`
  - `crates/sims-content/src/animations.rs` (`Channel::first_translation`),
    `crates/sims-vm/src/animator/turns.rs` (`root_displacement`,
    `last_position`) and the tests that build a `Channel`
  - `crates/sims-content/src/{neighborhood,family_import}.rs`
    (`ObjectTypes::parse_chunk`) and their integration tests
  - `crates/sims-vm/src/load.rs` (`Interpreter::read_types` doc only)
- **Follows:**
  - open items 4 and 5 of
    `20261204-legacy-sims-vm-rescan-and-item8-audit.md` (#773): the load
    gates at `0x428041` and the tile cursor's reset order at `0x423175`;
  - the Residuals of
    `20261203-sims-formats-rsmp-labels-stored-indices-bones-objt.md`
    (#764) owned by sims-content and sims-vm.

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`) from the disassembly only.
The tile cursor's trees were read from the installed Complete Collection.
This ADR claims no new live-capture coverage. `Saved::FORMAT` (18),
`PROTOCOL_VERSION` (12), `ALBUM_FORMAT` (2) and `ratchet.txt` are
unchanged, and the ratchet's 28 scenes all stay `ok`.

## 1. The selection refuses only what 1.91 would do: Changed

`World::finish_selection` (the end of load step 15, `0x428041`) used to
refuse a load whenever global 26 was set, and whenever the family
record's flag 4 was set. 1.91 gates both more narrowly, so these refusals
also caught loads it completes without making anything or resetting
anything.

**The family record.** `0x425d95` looks up the family of the house
(`[ebp+8]`): the first record whose house (`+0x110`) or secondary house
(`+0x13c`) is that house (`0x425dc4`, `0x425dcc`), in the order of the
family list, which the neighborhood read sorts by descending family
number, then descending ID (`0x425209`). With no house or no such family,
the first record with ID 0 is taken instead (`0x42827c..0x42829c`). The
boot load used to match the house field only, in ID order. It now
matches both in 1.91's order, after dropping the families the load
deleted (`Neighborhood::family_loaded_into`, pinned by
`a_lot_load_takes_the_first_family_of_either_house`). In the shipped
neighborhoods every secondary house is 0 and no two families share a
house, so the family selected there does not change. The same record
also feeds the selection of step 12, as in 1.91. Before the objects are visited,
the record's flag 4 is noted in `[ebp-0x12]`
(`(+0x138 >> 2) & 1`, `0x4282a2..0x4282b1`), and global 9 becomes its
ID (`+0x10c`, `0x42830d`). `Household` gains that ID as `family`.

**The controller (`0x42842e..0x428473`).** A controller object, GUID
`0xC3249A1D` (now `sims_sim::load::CONTROLLER`), is made (`0x440b2d`)
only when all of these hold, tested in this order:

1. The 32-bit word at `0x6e4aa8` is 0. It is 0 in the program's data,
   and only an interface command writes it (`0x4f9d38` in `0x4f925d`). Nothing in
   the port sets it, so `Household::controller_suppressed` is false at
   every caller. It is kept so the gate is complete.
2. The neighborhood's data word 1 (`+0x12a`, the word after `+0x128`;
   `World::neighborhood_data[1]`) is below 3, compared signed (`jge`). GSC
   `0x429c7d` writes it (`0x429e82`).
3. Global 26 (`[sim+0x44]`) is not 0.
4. The type has no first instance (`0x4408d4`). That call looks the
   definition up (`0x43ac10`) and then the type's instance list
   (`0x445857`). If there is no list, it makes one by scanning the object
   table in ID order for objects of that definition. With no definition,
   `0x445857` reads through a null pointer (`0x4572af`).
5. The definition exists (`0x43ac10` again, `0x42845e`).

The port now refuses only when 1.91 would make the controller (all five
hold), or would crash (1 to 3 hold with no definition,
`Household::controller_defined`). When 1 to 3 hold and a controller is
already on the lot, the load goes through. The instance list the check
makes is written (`World::instances`, the lot's objects of that GUID in ID
order), but only after every other refusal has passed, so a refused load
still writes nothing.

**The reset (`0x428478..0x42848b`).** The budget, statistics, globals and
lot are reset (`0x42848d`) only when the house number, the family
record's ID and the noted flag 4 are all non-zero. The port refuses only
then. A flag-4 record selected for house 0, or the ID-0 record taken when
the house has no family, now loads.

What still fails is unchanged in kind: making the controller, a missing
definition, the reset, and the deletions of steps 1 and 5 are not ported.
`the_selection_refuses_only_the_controller_and_reset_1_91_would_do` pins
every boundary:

- data word 1 at 2, -1 and `i16::MIN` is refused, and at 3, 4 and
  `i16::MAX` passes with no list made;
- a suppressed controller passes, and so does global 26 at 0 with no
  definition;
- a missing definition is refused;
- with controllers 9 and 7 on the lot, the load passes and makes the list
  [7, 9];
- an existing list [9] is kept, and an existing empty list is refused;
- the reset is refused only with house, family and flag 4 all set;
- a refused reset writes no list.

## 2. The tile cursor is built, then reset once, as 1.91 does: Changed

#773 had this right: `0x4215e6` calls `+0x40(1)` once, on the first cursor
tile (`0x42172c`). The loop after it (`0x42172f..0x42174a`) only searches,
from that tile along the list, for the cursor tile whose wrapped object
(`+0x1ac`, then `+0xf0`) is the held object's ID (`[ebp+0xc]`): its
branch back (`0x42174a`) lands past the call. The cursor's vtable is
`0x666b8c`, and its `+0x40` is `0x42231d`.

The port's order was wrong in another way: it reset each tile as it was
built. In order, `0x4215e6` now:

1. Builds and registers every cursor tile before resetting any
   (`0x421afb`, `0x4434cd`, vtable `+0x3c` = `0x4630d4` → `0x422872`).
   There is one tile per tile of the held group, from its lead along its
   list, and the first is the cursor's lead.
2. Resets the cursor once (`Interpreter::reset_tile_cursor`): a single
   tile with 0 (`0x4217eb`), a multi-tile cursor on its lead with 1.
   Each reset (`0x42231d` → `0x423175`) does these steps in order:
   1. It resets each tile in turn (`0x431be1`). The cursor's definition
      word 10 is 0 (`0x431d64`), so that reset also runs the tile's Init
      (`0x422d46`), its first turn when the argument is set (vtable
      `+0x14`, `0x4521f7`), and the refresh of flags 2 and 8
      (`0x4457ef`).
   2. It copies the held group's offsets (`+0x88` = `0x42238d`).
   3. It runs each tile's Init, first turn and flag refresh again
      (`0x4231ba..0x42321b`).
   4. It copies the rotation step and facing (`0x42234a..0x422371`).
3. Returns the cursor tile that wraps the held object.

So the reset runs Init twice on each tile. A multi-tile cursor's tiles
each get two first turns. A single tile gets none, and its Main stays
unstarted, as before.

The installed cursor's Init only writes constants. Its Main loops on one
call to the global sleep tree (280) with 1000, and that tree is the Sleep
primitive alone. So the first turn leaves each tile asleep in Main with
999 ticks handed to the scheduler, and the second finds it there. Neither
tree draws a random number or reads the held object. The extra runs
change only the cursor's own thread, countdown and flags. The ratchet
confirms that nothing on screen moves.

`a_multi_tile_cursor_resets_its_group_once_whichever_tile_is_held` pins
the order. Its synthetic cursor's Init adds 1 to a global and its Main
adds 100. For a held lead, second tile and third tile, it checks:

- one reset (306 in all) and the sums each tile kept (304/101, 305/202,
  306/303);
- the Sleep countdown;
- the registration order;
- the offsets;
- the tile returned.

`a_single_tile_cursor_runs_init_twice_and_no_first_turn` pins the
single-tile path.

Not modeled, and unchanged:

- the held object's pickup (`+0x6c` with 0, `0x422ff5`), which 1.91 runs
  between steps 1 and 2 and the port's callers run after the cursor is
  made;
- the wrapped group's own offset refresh inside `0x42238d` (its `+0x88`),
  and the found tile's `+0x88` after the search (`0x421750`), which copy
  offsets that are already current;
- the redraw (`0x434101`) and the copied highlight bits (`0x4320da`),
  which are presentation.

The port also still copies each held tile's place in its group onto its
cursor tile. `0x42238d` copies only the offset (`+0x1a0..+0x1a8`).

## 3. The #764 follow-ups: Changed

- **A root motion with no positions** no longer fails. 1.91 reads the
  first-position index as the file stores it (motion `+0x24`, `0x5968d4`)
  whatever the motion's flag says, and `0x596b60` adds it unchecked.
  `sims_content::Channel` now keeps it as `first_translation`, read
  through `read_bcf_with_stored_indices`. `root_displacement` uses it in
  place of `Channel::translation`. Clip equality compares the first root
  motion's stored index alongside its frame count, because that is the
  only stored index the simulation reads. The position read is the
  last frame's, at the stored index plus the frame count less 1. When
  that index is off the clip's positions, a negative one included, the
  read still fails.
- **The house and family readers** call
  `ObjectTypes::parse_chunk(bytes, Iff::resource_flags(chunk))`, so a
  big-endian type table (no flag 0x10) reads as 1.91 reads it.
  `a_big_endian_type_table_reads_as_the_original_reads_it` loads one, and
  checks that the same bytes flagged 0x10 are refused.
  - The synthetic house and family files in the integration tests now
    flag their type tables 0x10, as every shipped one is.
  - The install sweep reads each table the same way.
- **The floor-category reader** already calls `Iff::resource_label_bytes`
  (`surfaces.rs`). Nothing more was needed.
- **`Interpreter::read_types`'s doc** (F1) now describes the parser as it
  is. It stops at the zero GUID and lays versions 1 and 2 out as 1.91
  does. It reads byte-swapped tables. Its kept boundaries are the ones on
  `ObjectTypes`.

## Residuals

| Owner | What |
|-------|------|
| sims-sim | Making the controller (`0x440b2d`), the reset (`0x42848d`) and the deletions of steps 1 and 5 are still refused, now only where 1.91 does them. |
| sims-vm | The pickup order, the offset refreshes, and the place-in-group copy of section 2. |
| sims-vm | The stored-neighborhood entry (`lifecycle/residents.rs`, `finish_selection_for_lifecycle`) runs the move-in reset but has no controller gate. Where 1.91 would make the controller (section 1), that path opens the lot without it. |

What would reopen this: a capture of 1.91 loading a lot with global 26
set and data word 1 below 3, or one with a flag-4 family record. Either
would pin the paths that are still refused. Another would be a cursor
definition whose Init or Main reads or writes anything beyond its own
data.

## Verification

- `cargo test --release -p sims-sim -p sims-vm -p sims-content`, with
  `SIMS_*` unset and with `SIMS_INSTALL` set.
- `SIMS_INSTALL=… SIMS_RATCHET=… cargo test --release -p sims-game --test
  ratchet`: 28 scenes `ok`, `ratchet.txt` untouched.
- `cargo clippy --release --workspace --all-targets -- -D warnings`,
  `cargo fmt --check`, and the three rustdoc `-D warnings` builds.
