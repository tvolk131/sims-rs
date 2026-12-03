# People split light and the post-`Gtab` type check

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/lot/view.rs` and `lot/tests/lighting.rs`
  - `crates/sims-content/src/{neighborhood.rs, family_import.rs}`
  - `crates/sims-content/tests/integration/{neighborhood.rs, family_import.rs}`
- **Closes:** the `split_light` residual of
  `20261202-render-sim-core-191-residuals.md` (#710) and residual F7 of
  `20261202-formats-and-render-191-followups.md` (#718).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and all 28 ratchet scenes
stay byte-identical. No public API changes.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

## Decision 1: a person's split-tile light reads the view record

0x467482 lights an object on a tile that a diagonal wall splits. It turns
the wall cell into the view (0x467690 → 0x53bbf8 → 0x53bc11) and picks its
test from that record: the descending test when it has bit 0x10
(0x4675ab), the ascending test otherwise. #710 modelled the turn as
`sims_render::lot::view_segments` and made the lot renderer's
`first_half_holds` follow it.

`sims_people::lot::view::split_light` still picked the test by the parity
of the turned triangle. For a cell with one diagonal that is the same
thing. It is not the same for a cell whose view record lost its diagonal:
an `ASCENDING` wall beside any other segment, at rotations 1 to 3
(0x53bc11 stops its walk at 0x20, 0x53be39..0x53be4b).

`split_light` now reads the cell's segment byte from the lot's wall array
(`sims_sim::load::WALLS`: byte 0 of an 8-byte saved cell or a 14-byte
loaded cell) and calls `sims_render::lot::first_half_holds`, so people and
floors share one rule. Its copy of the fine-position turn and the triangle
test is gone. A level without a wall array of the shape the lot renderer
accepts (64 × 64, stride 8 or 14, length to match) reads as a cell with
no segments, which takes the ascending test, as a record with no diagonal
does.

On a lost-diagonal cell at rotations 1 and 3, the first half's turned
triangle is 2 or 4. The ascending test never gives either, so every point
takes the second half (0x467636..0x467642). At rotation 2 the ascending
test happens to part the cell where its diagonal would.

**Tests.** `a_person_on_a_lost_diagonal_tile_takes_the_second_half_at_odd_turns`
checks, at rotations 0 to 3:

- `ASCENDING | EAST`: the triangle 3 point gives 0.7, 0.6, 0.7, 0.6 and the
  triangle 1 point gives 0.6 at every rotation. The old parity rule gave
  0.7 for the triangle 3 point at every rotation.
- `DESCENDING | WEST` and `ASCENDING` alone follow the point at every
  rotation.
- The same cell gives the same light in the 14-byte layout.

`a_person_on_a_split_tile_takes_their_triangles_light` now sets the
diagonal its halves part. Before, its fixture had none, which only the old
parity rule tolerated (as with the render fixtures in #710). Its expected
values are unchanged.

**Why the ratchet does not move.** As #710 found, the wall tool refuses a
diagonal with anything else (0x53beb7), and none of the Complete
Collection's houses has such a cell. For every shipped cell the new rule
gives the old result.

## Decision 2: a type table that translation makes inconsistent is refused

1.91's type-table read (0x43a516) translates each GUID (0x43a6fb →
0x415751), looks up the definition (0x43ac10), and writes the entry's ID
into it (0x43a784). It compares no entry with another, so a GUID's last
entry decides its ID. The lot's ID table is then rebuilt in catalog order
(0x43de14..0x43de89). A translated GUID with no definition goes to the
missing-type list (0x43a711..0x43a775).

The port has two readers of the translated table:

- `Interpreter::read_types` (sims-vm) keys IDs by catalog place, so it
  resolves a repeated GUID as 1.91 does.
- `World::from_house` (sims-sim) maps every entry's ID in file order.

`ObjectTypes::parse` refuses a GUID with two IDs as stored, which keeps
the readers in step before translation. But `House::load` and the family
import then translate the GUIDs through the file's `Gtab`, which can make
two stored GUIDs one. Take stored `A` at ID 7 and `B` at 8, with `A`
translated to `B`. 1.91 and `read_types` name `B` by 8 only, while
`World::from_house` maps both 7 and 8 to `B`.

**Change.** A new crate-private `translate_types` in `neighborhood.rs`
translates every GUID and refuses a table in which one translated GUID has
two type IDs. Both callers use it:

- `House::load` reports `Error::Unsupported`, naming the file, both
  entries (place, stored GUID, ID) and the GUID they share.
- The family import's `import_lot` refuses the same way, after appending
  its own pairs. It checks `objt` #0, which it translates for its
  caller, and also the table `House::load` will read: the file's first
  `objt` chunk in file order, listed in the resource map or not, which
  need not be #0 and which the patch writer keeps. So it never writes a
  lot that `House::load` would refuse for a conflict, and a conflicting
  table that neither reads does not stop it.

This extends the parser's kept boundary past translation, so the two
readers name every defined type by the same ID. It does not model 1.91's
last-entry rule. An entry that repeats both its GUID and its
ID after translation is kept, as the parser keeps one before. An ID cannot
come to name two GUIDs: the parser gives each ID one stored GUID, and the
translation depends only on the GUID.

**Shipped content.** With `SIMS_INSTALL` set,
`no_shipped_type_table_names_a_guid_by_two_ids_after_its_guid_table`:

- scans every `objt` chunk of every `.iff` and `.fam` file in the install:
  849 tables, at most one a file, 10 of them in files with a `Gtab` #1,
  no conflict;
- loads every house of `UserData` to `UserData8` through `House::load`:
  597 load, and none of the 51 refused is refused for a conflict.

The import's own pairs map exported member GUIDs to GUIDs it draws. A
drawn GUID is checked against the catalog and the neighborhood's records,
not against the lot's type table. So a draw can equal another member's
exported GUID, and chained pairs could then make two entries one. The
import refuses such a lot rather than write it. The shipped imports that
`imports_and_writes_the_complete_collections_userdata2_patches` runs
pass the check.

**Tests (install-free).**

- `neighborhood::tests::a_translation_that_names_a_guid_by_two_ids_is_refused`
  covers a direct and a chained conflict, and the kept repeat.
- `a_guid_table_that_names_a_guid_by_two_type_ids_is_refused` covers a
  house, and checks that the same file with its `Gtab` under chunk ID 2
  loads.
- `family_import::a_guid_table_that_names_a_guid_by_two_type_ids_is_refused`
  covers the import, both in `objt` #0 and in an `objt` #1 placed
  ahead of it. A conflicting `objt` #1 after #0 does not stop the
  import.

`the_guid_table_translates_the_type_table` had exactly this conflict:
`0x7777` at ID 2 chained to `0x1111`, which it also listed at ID 3. That
entry is dropped from it and covered by the new refusal test.

## Residuals

- **`sims-render`'s `first_half_holds` doc** still says `split_light`
  differs from it for a lost-diagonal cell. That is no longer true, but
  the file is outside this entry's scope.
- **The parser refuses an ID with two stored GUIDs** even when the `Gtab`
  makes them one, which 1.91 reads. This is unchanged and unreached.
- **`House::load` reads the first `objt`, the import `objt` #0.** That
  split is unchanged; which one 1.91's house read (0x43dd76) takes is not
  traced here. No shipped file has more than one `objt` chunk, listed
  or not (the install scan asserts it).
- **F7's other gaps** are unchanged. A definition the save does not list
  can end up named by ID 0 in 1.91's rebuild. A translated GUID with no
  definition passes `World::from_house`. The VM's loads refuse it,
  unless the GUID is one marked for stripping (a deleted character),
  which the base-house and travel loads allow.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-people -p
  sims-content`, with and without `--document-private-items`: no warnings.
- `cargo test --release --no-fail-fast -p sims-people -p sims-content -p
  sims-sim -p sims-vm`, with every `SIMS_*` variable unset, then with
  `SIMS_INSTALL` and the scenario captures set. The Goth and Scenario
  hashes are unchanged.
- `SIMS_RATCHET`: 28/28 `ratchet: ok`, `ratchet.txt` unchanged.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
