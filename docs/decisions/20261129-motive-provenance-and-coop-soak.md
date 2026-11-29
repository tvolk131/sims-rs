# Trip provenance for the frozen tail, a co-op determinism soak, and the #519/#520 `sims-game` wiring

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/world.rs`
  - `crates/sims-vm/src/travel.rs`, `boot.rs`, `primitives/generic.rs`, `tests/integration/scenario1.rs`, `Cargo.toml` (test-only dependencies)
  - `crates/sims-vm/src/boot.rs` (`Lot::neighborhood_revision`), `crates/sims-game/src/**` (the #519/#520 follow-ups)
  - `crates/sims-game/tests/integration/coop_soak.rs` (in the merged integration binary, #447/#448, not a binary of its own)
- **Track:** Game parity wave.
- **Supersedes in part:** [20261128-magic-town-portal-capture-parity.md](20261128-magic-town-portal-capture-parity.md): its residual "The return model, what is left", and its "A frozen traveler keeps its date" (which never took effect).

The travel envelope goes from version 5 to 6. Versions 1 to 5 are still read. No snapshot or store format changes. Every strict pin is unchanged: `TICK_43200`, `GOTH_DAY_STREAMS`, `OLD_TOWN_69*`, `IMPORTED_69*`, and all 12 `SIMS_RATCHET` scenes with no floor lowered.

New public items are additions: `World::trip_request_tail`, `TripTail`, `Lot::set_trip_request_from_tree` and `Lot::neighborhood_revision`. `World` gains a field. Every `World` literal outside `sims-sim` spreads `..World::empty()`, so nothing else needed editing.

## Decision 1: where the trip was asked is recorded, and the frozen tail does its own work

Natively, the tree that asks for a trip (Generic Sims Call 17 in a frame, 0x45a22d) is still on the caller's stack when the departure saves the house. The trip home reloads the house, and the rest of that tree runs on the home lot. The Go Downtown plugin's routines 23 and 21 read the traveler's saved-state tokens back; routines 20 and 21 then do the same for the companion. In #526 the port began to keep the frozen stack, so that tail runs here too. But the return could not tell such a request from one an API wrote with no tree behind it, so it always did the tail's token work itself first:

- it erased the tokens,
- it gave the traveler the trip's live motives,
- and it took the kind-3 token.

The tail that ran afterwards then found nothing to restore. Its routine 20 could take a second kind-3 token where the caller held more than one, and bring home a second companion.

**The provenance.** `World::trip_request_tail` is the frame that wrote the pending `trip_request` (`TripTail`: its depth in the caller's stack and its tree).

- Generic Sims Call 17's `request_trip_from_temps` records the frame running it.
- `Lot::set_trip_request` (the API) records none.
- `Lot::set_trip_request_from_tree` records the caller's running frame, for a test or host replaying a recorded tree's request.
- It is cleared wherever the request goes: departure, cancel, return and travel-on.
- It is `#[serde(skip)]` like the request, which the house file does not hold either.

A tree can go on after the call and finish before the shell carries the request out. So the departure counts a tail only while the caller's stack still holds a frame of that tree at that depth (`TripTail::held_by`).

It is a `World` field, not a `TripRequest` field. `TripRequest` is written as a struct literal outside the owning crates: `sims-game`'s ratchet test, its game tests and its phone test. A new field would break them all.

**Envelope version 6.** After the departure tokens, the envelope holds `departure_tail: Option<u32>`: the caller's GUID when the flag was set, otherwise `None`. A trip on to another destination carries it forward, because the home lot is still the departure's frozen one. Versions 1 to 5 decode with `None`, so their returns keep emulating, as before. The envelope unit test covers:

- the round trip with and without a tail;
- a version-6 envelope without its tail being corrupt;
- the same bytes read as version 5.

**The tail traveler.** The return lets the tail run when all of these hold:

- a trip home is pending, and the departure's recorded caller is the person who asked for it. Routines 23 and 21 read the running person's inventory, so only then are the tokens routine 17 wrote again the ones the tail reads;
- that caller is a household member among the trip's travelers. The frozen lot holds it by construction, because the departure found the frame there. Its home object is not asked: a family hop that made the traveler again on the way leaves none, yet the reconcile still keeps the frozen person by GUID;
- the caller is still a member of the home family.

Inside `reconcile_frozen_home_lot`, the tail still has to outlive the purge. A frozen thread the purge resets has lost the tree: for example, it used a person deleted while the household was away. When that happens to the tail traveler, the return does what it can of the tail's work there: the traveler gets the trip's live motives and its saved-state tokens are cleared. Its kind-3 token and companion stay, as for a caller with no tail on the home lot.

When it runs:

- the tokens routine 17 wrote again stay for the tail (the same `rewritten` set a non-homecoming caller keeps);
- the token, kind-3 and companion emulation is skipped;
- `reconcile_frozen_home_lot(…, tail_traveler)` leaves that one traveler, frozen, with the motives the house file holds (`apply_traveler_live_state` with `keep_motives`), until the tail's routine 21 reads back the ones the trip home saved. Every other traveler gets the trip's live motives as before.

All of these behave as before:

- a traveler made anew;
- an API ask;
- a trip home someone else asked for;
- an older envelope;
- an abort (which passes `None`).

**What the return commits.** The return's checked transaction writes the neighborhood with the tokens routine 17 wrote again still in the caller's inventory. The tail consumes them on the live home lot afterwards, and the store sees that at the next save. This matches the original as understood: routine 17 runs before the trip home saves the neighborhood, and the tail runs after the reload. It is not traced. The emulation used to commit the consumed state instead.

**The date.** #526 meant a frozen traveler to keep its person word 77, since that word is not among the fields its record gives back (0x423827). It never did, because `apply_traveler_live_state` zeroes the word itself, after the block that meant to keep it. The word is now read before that call and written back after it, for frozen travelers. The redundant "made anew has no date" block went with that.

**What it verifies.** `scenario1.rs` replays the Magic Town round trip through seg1s update 408. Its trip request is the hole's tree's, so it uses `set_trip_request_from_tree`. Beyond the per-update tick, streams and object count, it now checks the traveler's (object 18) motives, bit for bit, against each of the 196 full states the recording holds up to update 408, and counts the states it checked. A full-state sweep (globals, frames, object data, temps, person data, motives) leaves only these differences:

- **Motive 13 at update 1, people 18, 29 and 36** (the recording 6.667, ours 7.333). The test skips that one value. Motive 13 is the room score (`tick_person` step 5, 0x45cef4), which for someone outdoors is the lot's outdoor score. Natively, all three people tick at update 1 (person word 27 counts up), yet they keep the departure's 6.667 (20/3) and take 7.333 (22/3) only at update 2. In ours, the frozen house already holds outdoor sum 22 and score 7.333, and the load's recount (every room, in `before_frame` at the end of the load) leaves them unchanged. So natively the outdoor sum goes from 20 to 22 between the first person tick and the second. Ours has 22 from the start. Not established.
- **Person 29's word 45 from update 380** (the recording 51, ours 52). Word 45 is the head countdown (`head.rs`, 0x590768), and it counts down once per animator clock. Between updates 370 and 380 the lot ticks twice. The recording counts 54 → 51, three steps; ours counts 54 → 52. A third step needs a refresh with a new clock. One candidate is the drawn person's refresh that the port does not model (the byte at virtual function 0x6c, `placement.rs`), but nothing in the recording names it, so this is documented, not fixed.
- **Global 18 at updates 28 to 31**: host timing, as recorded in #526.

## Decision 2: a two-peer co-op determinism soak

`crates/sims-game/tests/coop_soak.rs` drives two peers through the same command stream and compares their `World` snapshots byte for byte at checkpoints. It runs in CI on the open pack and has an install-backed variant. It found no desync, so nothing in the sim changed for it.

**Setup.** One host and one peer run in one process over `MemoryMesh`, with `fingerprint_interval: 1`.

**What it drives, in four phases:**

- Seeded random play:
  - player orders (pie menu → `SimActionPick`), cancels, selection changes and camera rotations;
  - Normal, Fast and Ultra speed, and pause and unpause;
  - blocking modal answers from the host, from the peer, and from both at once with different buttons, where the first answer wins;
  - a non-modal dialog answered from both sides (`Command::AnswerNonModalDialog`).
- The peer leaves and rejoins, then more play.
- A save/load cycle:
  - the host saves in co-op, and the peer's save is refused;
  - play goes on, then the host leaves and calls `restore_from`;
  - the restored tick and world bytes must equal the save.
- A second session: the host hosts again and the peer joins, the host's 40 s timer answers a non-modal dialog, then more play.

Co-op v1 is home-lot only: `coop_preflight_check` refuses other lots, and trips are declined during co-op. So the lot-cycle leg is a save/load cycle, not a trip.

**What it checks.**

- **Every lockstep batch:** the peer's `World::encode` bytes must equal the host's for the same tick. At interval 1 the automatic resync would otherwise hide a desync.
- **Checkpoints every 50 ticks:**
  - the tick, `World::encode`, `Saved::encode` (which checks `SNAPSHOT_FORMAT`) and `coop_world_hash` must match;
  - drift must be zero on both sides;
  - no snapshot may be restored that the test did not expect.

No field is excluded.

**What stops the checks going vacuous.**

- **Skipped batches are counted.** Each batch the per-batch check does not see is counted, and at most 8 may be skipped: the batches the host's timer phase runs in its one `advance` call. Fingerprints and the checkpoints' zero-drift and no-resync assertions still cover those. Every played batch must be compared.
- **A control proves the per-batch check fires.** In the control, the peer picks a menu entry alone. The warm-up before that pick has to pass, and the panic it then catches must carry the per-batch check's label. So the control proves that check catches a real divergence, not a later one.
- **Minimum counts.** The test asserts minimum counts of ticks, checkpoints, dialogs, joins and cycles, so a refactor cannot quietly shrink what it covers.

**Where it runs.**

- `open_pack_two_peer_soak_stays_byte_identical` runs in CI, in about 3 s.
- `install_goth_two_peer_soak_stays_byte_identical` uses the Goth house and is skipped without `SIMS_INSTALL`.
- `SIMS_COOP_SOAK_SEED` and `SIMS_COOP_SOAK_STRETCH` allow long local runs.

About 40,000 soak ticks stayed byte-identical: 6 open-pack seeds of 6,050 ticks each, and Goth runs of 4,550 and 2 × 2,450.

**Known gaps.**

- **Open-pack objects are unscheduled.** Every house object is built with registry flags 0, so the scheduler (0x46d553) runs none of them, in single-player too. The test sets READY | IN_PARTIAL itself until the open-pack house builder does.
- **No blocking dialogs on Goth.** Random play there raised none, so blocking-dialog coverage comes from the open pack.
- **Hash cost.** `coop_world_hash` costs about 1.5–2 ms per tick on a 260 KB world at interval 1.

## Decision 3: the #519 and #520 follow-ups in `sims-game`

**#519, outfit rows a tick leaves uncommitted.** The neighborhood shell binds the game to its store and to where the lot is: home, or a visit with its trip (`Game::bind_outfit_store`, on every open, trip, return and travel-on). After each tick, `commit_tick_outfits` checks whether `has_uncommitted_outfit_edits` is true. If it is, it commits with `commit_outfit_edits` at home, or with `commit_visit_outfit_edits` on a visit. A failure shows as a note. It does nothing in two cases:

- for a co-op guest (`coop_blocks_local_save`);
- after a restore changed the world.

After a home commit, the shell's neighborhood revision becomes the one the lot now holds (`Lot::neighborhood_revision`), so the save fence sees it. A commit can advance the revision without writing a character file, by only cleaning an older row out of the saved lot. So the count of files written does not decide this. The shell's store is now an `Arc<NeighborhoodStore>`, shared with the game.

**#520, presentation.** All in `sims-game`:

- **The pointed person.** `People::set_pointed` gets the person under the pointer or the open pie menu, and a change redraws.
- **The level fade.** The lot redraws while `level_fading`.
- **The cutaway tool.** `Focus::tool` follows the pointer in cutaway: a pointer move redraws.
- **The cutaway masks.** A terrain edit, undo or redo sets `masks_built_at = None`, so the masks are rebuilt.

Limits:

- A Save Manager recovery or in-place restore still persists outfit rows at save time.
- The co-op placement marker supplies no held door parts.

## Residuals, not fixed here

- Motive 13 at update 1, and person 29's word 45 from update 380 (above).
- The family flags (17, not 25), family 0's friends and Neighborhood data[2] after the trip home were not rechecked, as in #526.
- A request a host replays from a recorded tree has to say so (`set_trip_request_from_tree`). The record is not in the house file, so a lot saved and reloaded between the request and the departure loses it, and that return emulates.
- **A frame that only looks like the asking one.** `TripTail` matches a frame by depth and tree. If a tree asks, returns, and the same tree runs again at the same depth before the departure, the second run counts as the asking one, and the return leaves the tokens for a tail that is not there. A frame holds no identity to tell them apart.
- A tail held by a frame outside the asking one does not count. Example: the asking subtree returned, but its caller tree still runs and would call routines 23 and 21. That return emulates, as before.

What would reopen this: a recording where an API-style ask has a tree behind it, or a native trip home whose tail does not restore the tokens.
