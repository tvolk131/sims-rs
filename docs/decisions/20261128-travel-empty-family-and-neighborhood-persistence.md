# Empty families, outfit rows written at the edit, the neighborhood open's save, and the routing history

*Decided 2026-11-28.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/travel.rs`, `lifecycle.rs`, `lifecycle/outfit_rows.rs`, `boot.rs`, `boot/save.rs`, `daily.rs`
  - `crates/sims-vm/src/neighborhood_open.rs`, `neighborhood_open/pools.rs`, `program.rs`
  - `crates/sims-sim/src/neighbors.rs`, `patch_import.rs`, `neighborhood_store.rs`, `neighborhood_save.rs`, `load.rs`, `world.rs`
- **Track:** Gap-closing wave, lane B.
- **Supersedes in part:**
  - [20261127-travel-roster-non-traveler-hops-and-pet-outfits.md](20261127-travel-roster-non-traveler-hops-and-pet-outfits.md): its "No member left" refusal, and what it says about when the clothing-list cache is cleared.
  - [20261127-outfit-editor-29-30-31-outfit-rows-in-character-files.md](20261127-outfit-editor-29-30-31-outfit-rows-in-character-files.md): its "Timing" and "Legacy rows per person" follow-ups.

No snapshot, store or travel-envelope format changes. Every strict pin is unchanged. New functions and methods are additions, and no signature changed. Three public structs that functions return gained fields: `OpenedPools`, `Opened` and `patch_import::Opened`. A struct literal or a pattern of one that lists every field has to name the new ones; nothing outside the tests of `sims-vm` and `sims-sim` writes one, and `sims-game`, `sims-ui` and `sims-net` compile unedited.

## Decision 1: the house load deletes a family with no members

Native, in the house load 0x428041:

| step | address | what it does |
| --- | --- | --- |
| reload | 0x424806 | reads the neighborhood again; a member without a record leaves its family |
| cleanup | 0x428071..0x4280b1 | each family with an ID and no members (0x41024e): house (+0x110) = 0, then 0x425efb deletes it |
| move-in | 0x4280b3 → 0x42731e | moves the waiting family in |
| selection | 0x42826b → 0x425d95 | selects the family living in the house; with none, family 0, with funds 0 (0x428328..0x42833b) |
| people | 0x4283cf, 0x428500 | deletes characters with person word 61 = 0 whose home (word 67) is another house, then former residents who became visitors |

The lot load (0x4f1ae9) with global 9 = 0 takes the vacant entry (0x4f1ba3). That the arrival flags are clear on a trip home is inferred, not traced.

The port now does the cleanup in each place a house load happens:

- **Lot boots** (`Lot::load_in`, `boot_from_saved_lot`, `boot_from_base_house`): `World::delete_empty_families` (new) deletes them and returns the IDs, where the boot failed through `drop_empty_families` (kept as it was). The house's family is looked up afterwards. So do the destination boots and the home lot's resume in `travel.rs`.
- **Move-in:** `StoredNeighborhood::remove_families_without_records` (new) runs first: an empty family, or one none of whose members has a record, neither counts as living in the house nor moves in (`FamilyEmpty`).
- **Saves:** a lot save, an eviction, a departure and a trip's merge run the same cleanup on what they write. They run it before the lot's records go in as well as after: the load deletes a family none of whose members has a record, then makes records for the members whose definitions are registered, so afterwards the family would look recorded. `write_back_world` itself still removes only families with no listed member, since a caller's world need not have read the records.
- **Neighborhood open:** the reload of house 0 deletes them too (`patch_import::Opened::removed_families`).
- **Trips:** `drop_members_who_left` runs on the merged neighborhood.
  - A member of another family who left it on the visited lot leaves its roster. Leave Family is 0x42601e; a move-in leaves the old family at 0x450fe8 before joining the new one at 0x450ffb. The lot's load gave each listed member its family word from the roster (0x425244), whatever the record said, so the record's word at the departure is not asked.
  - When another writer changed the neighborhood during the trip, the roster may be that writer's. Then only a member whose record named that family when the trip began goes. A member whose record named none (mode 0, or a Townie saved before the reload that writes the word) stays listed in that case: the trip's envelope holds no other family's roster to tell the two apart.
  - One who joined the household on the trip leaves every other roster either way.
  - Every family left empty is deleted, the household included. When another writer moved the family to another house meanwhile, or the family is on a trip of its own (+0x13c names the lot it visits), the return is refused as stale and nothing is written. The second can happen only in the port, which keeps more than one trip open in a neighborhood.

A trip home after every member left is no longer refused. The family record and its surname are gone, its money with them. The former members' records stay, with word 61 = 0. The home lot opens vacant: family 0, no funds, nobody selected, no residents. Another family can then move in.

A trip home whose caller is not a member of the household (it left the family on the lot, or is a date's companion) used to fail with "the caller … is not on the home lot" when it held a kind-3 token. It has no person at home to run routine 20's tail, so every token routine 17 wrote now stays, and the saved state with them.

Tests (install-backed unless noted):

- `a_trip_home_with_no_member_left_deletes_the_family`, which also moves another family in
- `a_former_member_can_ask_for_the_trip_home_of_a_family_with_no_member_left`
- `a_trip_home_a_former_member_asked_for_brings_the_members_home`
- `another_family_left_empty_on_a_trip_is_deleted_too`, `a_member_whose_record_named_no_family_leaves_it_on_a_trip`, `a_family_moved_during_a_trip_is_not_deleted_by_its_return`
- `a_family_without_records_does_not_come_back_with_a_trip`
- `a_family_whose_members_have_no_record_neither_moves_in_nor_outlives_a_save`
- `the_house_load_deletes_a_family_without_members`, `the_reload_deletes_a_family_left_with_no_members` (synthetic)

Two move-in tests in `neighborhood_lifecycle.rs` described families whose members had no records. Their fixtures now give each member one; no assertion changed.

## Decision 2: the return's MagiCoins come from the merged neighborhood

`ReturnReport::magic_coins_at_return` counted the household's inventories as the visited lot held them. It now counts those the home lot read from the merged neighborhood, after routine 20's tail. A token another writer gave a member during the trip counts, as it does on the lot. Test: `the_return_counts_magicoins_written_during_the_trip`.

## Decision 3: outfit rows can be written at the edit

Native. The outfit editor writes the person's character file at the edit:

1. 0x409315 (the editor's load) and 0x409492(1) (the commit, when 0x587aec finds the table changed) call 0x587bbd.
2. 0x587bbd calls 0x470256 and 0x46fd8b, which go through the file wrapper (vtable 0x667680, +0x74 and +0x7c) to 0x419fb9.
3. 0x419fb9 allocates the resource (0x41a3ec), writes it (0x412f50), and **flushes** (0x41317c → 0x5b9173). The first write retires the resource map and zeroes the header's map offset (0x419615, 0x41a3ac). The map is written again only at the close (0x4196c2), and a file without one is scanned chunk by chunk (0x419465).

So natively the edit is in the file at the edit. It survives a crash **and** a lot left without saving. The #508 ADR said a lot abandoned without saving loses the edit in both; that is wrong for the original.

The port's character files are in the store, and a tick has no store. So the write is a call the shell makes:

- `lifecycle::has_uncommitted_outfit_edits(&Lot)`: cheap, reads no store.
- `lifecycle::commit_outfit_edits(store, neighborhood_id, &mut Lot)`: for a lot entered from the store.
- `travel::commit_visit_outfit_edits(store, &TravelSession, &mut Lot)`: for the lot a trip visits.

Each writes the files and advances the neighborhood's revision in one transaction. The lot (or the trip's envelope) follows the new revision, so a later save or return goes on as before. Neither the `World` nor the linked code's profiles change, so hashes, replays and co-op peers are not affected, and a lot restored to an earlier save reads what it read then. What the commits wrote is kept beside them (`Lot::committed_outfits`, in no save), as the baseline the next commit compares against; `save_and_leave_lot` uses it too, where #508 wrote the rows into the profiles. A return and an abort note the frozen home lot's own rows they write there too, as the resumed lot was linked before they went in. A lot restored to a save from before an edit counts as having edited the row back.

Refusals, which write nothing:

- a lot entered from the store that another writer has passed (stale);
- a visit whose edit would replace a row that is neither what the visit loaded or last wrote nor the edit itself (stale): another writer changed it during the trip. Other writes beside a trip do not stop it.

The return and the trip on still write the visit's rows without that check, as #508 left them.

**Rows saved before #508.** In the same transaction, the rows written go out of the saves that would bring an older one back: the lot's own last save; for a visit, the frozen home lot, the travelers' departure states and the visited lot's last save. A return and a trip on clean the visited lot's last save too.

**Follow-up for the `sims-game` owner:** call them after a tick that leaves `has_uncommitted_outfit_edits` true. Until then the timing is as #508 left it.

Limits:

- A person of a type the install defines, or made on a lot, keeps its rows in the lot, as #508 says, and does not count as uncommitted.
- A person whose rows the store's files cannot take for another reason (an archive member, a GUID in two files, a table two people share) keeps `has_uncommitted_outfit_edits` true, so each call reads the files again and writes nothing.
- Characters made on a lot are still not written here.

Tests: `outfit_edits_can_be_committed_without_saving_the_lot`, `a_visits_outfit_edits_can_be_committed_before_the_trip_is`, `an_outfit_commit_leaves_what_the_lot_reads_after_a_restore`, `a_row_saved_earlier_does_not_undo_a_committed_edit`, `a_visits_outfit_commit_refuses_a_row_another_writer_changed`, `rows_saved_earlier_do_not_undo_a_visits_committed_edit`, `a_resumed_home_lot_knows_the_rows_the_trips_end_wrote`, `a_commit_moves_the_baseline_and_not_the_rows_the_lot_loaded`, `a_row_another_lot_wrote_since_is_a_conflict`.

## Decision 4: legacy home rows yield row by row

A frozen home lot from before #508 can hold a person's rows. A return or a trip on dropped all of them when the visited lot wrote any row of that person. `OutfitWrites::persisted` now records which rows the visited lot held, and only those are dropped. A returning traveler's rows go over the home lot's row by row too, where the traveler's whole set replaced them. This needs no format bump. Legacy rows in *other* saved lots can still shadow a newer file until those lots are saved once; that is the one-time migration #508 describes.

Tests: `a_frozen_home_lots_old_rows_yield_row_by_row`, `a_returning_traveler_keeps_the_home_lots_other_rows`, `only_the_rows_a_later_lot_held_supersede_an_earlier_lots`.

## Decision 5: the neighborhood open saves `Neighborhood.iff`

Native. The save 0x4252cc runs:

- after each import (0x429a92), just after the `.FAM` file is moved or deleted (0x429a82);
- at the end of the scan (0x42c1cd);
- in the pool workers: celebrities 0x42c50d, fans 0x42d4b6, Magic Town 0x42d906 and Townies 0x42af0d once they have made people, tourists 0x42b841 always;
- in the pool wrappers when they convert (0x42c641, 0x42d5ea, 0x42da3a, 0x42b0f5, 0x42b9db).

Each save replaces the file, so only the last is left. `open_neighborhood` writes that one into `output` (`Opened::neighborhood_file`), and writes none when the original would not save. What it needed:

| part | native | port |
| --- | --- | --- |
| friend counts | every family is stale after a reload, so the save recounts (0x42542e → 0x427bd7) | `opened_neighborhood_iff`, on a copy |
| TATT | one packed row per registered type-attribute record, in order, zeros too; words from the first record with the GUID (0x43e0f0, 0x43e169) | `saved_type_attributes` |
| names of records the reload made | the constructor takes the definition's file name without its extension (0x423807 → 0x457e0e) | `name_made_records`, by the definition each record was made for (`patch_import::Opened::made_from`), not by GUID |
| pool family names | `UIText.iff` STR# 211 #1, 271 #1, 271 #10, 272 #10; tourists draw from `Live.iff` STR# 160 and each string is used once (0x42b4a0..0x42b4df) | `FamilyTexts`, `open_neighborhood_naming_tourists` |

With the recorded GUIDs, pool people, tourist names and uninitialized bytes, the file is **byte-identical to the recorded one**.

**Only a copy is written.** An open that would save is refused, before anything is written, when `output` is the opened neighborhood itself or is anywhere inside the install. The test checks that the install's `Neighborhood.iff` and `Patch` folder are as they were.

**Order.** All the bytes are worked out before the first write. Each file of the imports and the pools is then written beside its place (`*.opening`) and put there by a rename, the file it replaces kept as `*.replaced` (a file that already has either name is refused at the start and left alone); `Neighborhood.iff` follows (through `NTemp.iff` and a rename). A failure up to there puts every file back. Then the backups go, and last the imported `.FAM` files are used up. No file is written through a link: the output's path is resolved first, `Houses` and `Characters` must be real folders in it, a file replaced must be a plain file, and a hard link's other name keeps its bytes. Another process changing the output during the open is not guarded against. The original uses up each `.FAM` file just before the save that records it. The port's order means a failure between the two leaves a spare `.FAM` file that no later open reads, not a lost family.

**Opening the copy again** imports nothing and saves nothing without a lot transition. With one, the tourist worker saves. That save differs from the first in word 61 of 63 records: the Townies and the tourists were made after the first open's reload and saved with 0, and the second reload writes their family IDs (0x424e89 → 0x425244). The third save equals the second byte for byte. No recording covers the second save.

A family the house load deletes takes its FAMh and its name with it, so a pool family made under the same ID in that open has neither.

Two items of this goal were already closed by #423, and the roadmap text is stale:

- using up the imported `.FAM` files;
- the import preview's guard for a member GUID that already has a record (`patch_import::count_magicoins`, test `the_preview_gets_an_inventory_for_a_member_who_has_a_record`).

Tests: `an_opened_neighborhood_matches_the_originals_import` (extended), `the_save_goes_only_into_a_copy_outside_the_install`, `the_files_of_an_open_go_out_together_or_not_at_all`, `a_made_record_names_the_definition_it_was_made_for`, `family_names_follow_the_imports_and_the_pools`, `an_opened_neighborhood_is_saved_with_its_friends_counted_again`, `type_attributes_are_saved_a_row_for_each_record`.

## Decision 6: the routing history gets a read-only accessor

Native. The object the application's first field points to holds six pairs of 32-bit counts, each a total at +0 and a routing count at +4:

| what | address |
| --- | --- |
| five earlier days | +0x38..+0x5c, the most recent first |
| today | +0x60 (total), +0x64 (routing) |
| sample | 0x4165e3, from the person tick (0x45ce5c): every tenth tick, a person who is not a visitor, not hidden and awake; routing when it has a route context (0x45c349) |
| day turn | signal 0xdc (0x41637f → 0x416453..0x41647b): a forward copy in place, so the most recent earlier day fills the four older ones; today moves in and is zeroed |
| reset | 0x4165f3: the five earlier days take the fill value (0x6e4a78) in both words, today 0; from a move-in (0x4284b4), an eviction (0x427669), a bulldoze (0x427b60) and an old HOUS model (0x4165d8) |
| file | HOUS 1 (0x416568): routing first, then total |
| Layout rating | 0x4166ee..0x41674f: wrapping sums over the six pairs; (total − 2 × routing) / max(total, 1), kept to 0..1, × 100, truncated |

All of it was already ported: `World::usage` (in the snapshot since #42), the sampler, the day turn, the resets, and `sims_ui::house::layout`, which the House panel shows. So nothing new is stored. This change adds only:

- `World::routing_history()` and `Lot::routing_history()`, read only;
- `HouseUsage::days()` (the six pairs in memory order) and `HouseUsage::totals()` (the wrapping sums);
- a corrected `HouseUsage` doc comment, which said the day turn was not ported and that nothing read the counts.

The roadmap's "the house panel's Layout (the routing history at lot +0x3c..+0x64)" is stale.

Tests: `the_house_model_gives_the_usage_counts` (extended), `the_routing_historys_sums_wrap`, `the_day_turn_shifts_the_routing_history`, `the_goth_house_steps_to_tick_33` (extended: nine samples in 33 ticks).

## Corrections to #514

- **The clothing-list cache (0x6e4890).** #514 said it is cleared at lot teardown and shared "within one lot session". Its only eraser is 0x40951c, called at 0x4e8c00 (in 0x4e8bcf) from 0x4ef9e8 (in 0x4ef9d3). 0x4ef9d3 is reached only through vtable 0x669880 +0x14, and it destroys and nulls the game object (0x6e48bc). That looks like application shutdown, so the cache appears to last for the **process**, across lots. Who calls the virtual slot is not established statically. Any port of the cache would have to outlive a lot.
- **"The same code for the other letters."** Only the `F` fill (0x4098f1) was read.
- **Not called out there:** the kind-3 rule also sends a travelling date's companion who is not a member, when the caller's token names it, through routine 20.

## Open items

- 0x428687 (0x4287b9..0x428809) deletes each neighborhood character whose record has words 61 and 67 both 0 and that no family lists. Not ported, so a former member's character file stays.
- The save on a live community lot (0x4f26cf → 0x4f272a) gives the lot's funds to the *selected* Sim's word-61 family. The port gives them to the household.
- A trip on led by a Sim of no family arrives alone with family 0 natively (0x4f1c87). The port refuses it.
- A vacant trip home keeps the frozen lot's clock and global 32, as `boot_from_saved_lot` does, and not the vacant entry's 10:00 and edit mode (0x4f1ba3).
- `evict` is unchanged.
- `return_home`'s own outfit writes do not pass over characters deleted during the trip (as before).
- The open's portraits (BMP_ 2002 to 2007, 0x4e8c5d).
- A type-attribute record without a row in the file is saved as 0. The original keeps what an earlier neighborhood of the same process left.
- Where the original lowers a made record's name is not traced; every recorded name is lowercase.
- A return or a trip on writes the visit's outfit rows over one another writer changed during the trip (as before).
- With another writer beside a trip, a member whose record named no family at the departure stays listed in a family it left on the visited lot (decision 1).

## Verification

- `TICK_43200`, `GOTH_DAY_STREAMS`, `OLD_TOWN_69*`, `IMPORTED_69*` and every other strict pin are unchanged.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo test --release -p sims-vm -p sims-sim` with `SIMS_INSTALL` and `SIMS_UD2_AFTER` set.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
