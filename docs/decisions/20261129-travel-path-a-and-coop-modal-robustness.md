# Travel Path A, save-safe trips, the family recheck, and co-op modal and marker robustness

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/world.rs`, `neighbors.rs`, `neighborhood_store.rs`
  - `crates/sims-vm/src/boot.rs`, `boot/save.rs`, `lifecycle.rs`, `travel.rs`, `interpreter.rs`, `removal.rs`, `primitives/create.rs`, `coop.rs`
  - `crates/sims-vm/tests/integration/neighborhood_lifecycle.rs`, `travel.rs`, `scenario1.rs`
  - `crates/sims-net/src/protocol.rs`, `session/state.rs`, `tests/integration/lockstep_memory.rs`
  - `crates/sims-game/src/game/coop_shell.rs`, `dialogs.rs`, `pointer.rs`, `ticking.rs`, `build_mode.rs`
  - `crates/sims-game/tests/integration/coop_modals_and_travel.rs` (new, in the merged integration binary)
- **Track:** Game parity wave, lane 2.
- **Resolves residuals of:**
  - [20261128-magic-town-portal-capture-parity.md](20261128-magic-town-portal-capture-parity.md): "Path A" and "A resumed trip's arrival".
  - [20261129-motive-provenance-and-coop-soak.md](20261129-motive-provenance-and-coop-soak.md): the family flags, family 0's friends and `data[2]` recheck; the request lost on a save and reload; "A frame that only looks like the asking one"; the co-op marker's door parts.
  - [20261127-coop-non-modal-dialogs-and-sell-refund.md](20261127-coop-non-modal-dialogs-and-sell-refund.md): the late answer to a prompt asked again; no timer for a modal co-op dialog.

Format changes, each read back from the version before:

- `Saved` goes from format 11 to 12.
- The travel envelope goes from version 6 to 7.
- The co-op protocol goes from 4 to 5.

Every strict pin is unchanged: `TICK_43200`, `GOTH_DAY_STREAMS`, `OLD_TOWN_69*`, `IMPORTED_69*`, the Scenario 1 pins (with new ones added), `coop_soak` with `skipped == 0`, and all 12 `SIMS_RATCHET` scenes.

## Decision 1: Path A, the vacant zoned lot's load

When a lot load finds a zoned lot with no family, the original takes the branch at `0x4f1ba3..0x4f1c2d`, read from the disassembly:

1. `0x4f1bc7` and `0x4f1bd4`: normal speed, then unpause.
2. `0x4f1be5` and `0x4f1bea`: enable the edit budget and clear family 0's funds.
3. `0x4f1bf9`: the funds setter sees the edit budget and leaves the simulator funds alone.
4. `0x4f1c09` flags an interface refresh, and `0x4f1c18` cleans up the lot.
5. `0x4f1c28`: hours 10, minutes 0, and the time of day recalculated.

Then the shared tail (`0x4f2520` -> `0x4ce44f`) opens the Buy panel.

`lifecycle::apply_vacant_zoned_load` does this. It runs from four places:

- the file load;
- a lot's first entry and its reopening;
- the arrival at a zoned destination with no family;
- the trip home to a vacant home.

An unzoned destination takes the separate dispatch at `0x4f1c32` and keeps the old edit boot state.

**Family 0's funds.** Family 0's funds (+0x118) are a FAMI field saved with the neighborhood. `World::family_zero_funds` (`#[serde(skip)]`) holds the live value, and the neighborhood write-back stores it. A trip home to a vacant home commits it too: the return's neighborhood record was put together before the home lot loaded, so the commit copies the live value in (`a_vacant_trip_home_clears_family_zeros_stored_funds`). The house load selects family 0 with no funds (`0x428328..0x42833b`) before the vacant branch re-enables the edit budget.

**The trip home.** `0x4fc5f2..0x4fc6c4` sets arrival flags from the target house and its zoning:

- An ordinary residential home gets none.
- Houses 21–30, 40–49 and 81–99, and zoning 2, can set a flag even on a request to go home (`0x45a826`).
- An aborted departure never loaded another lot.

So the return takes the vacant branch only for:

- a game trip with home family 0;
- outside those house ranges;
- on a lot not zoned 2.

Routine 17 resolves its target from the caller's family (`0x45a2bb`). No native capture shows a return to an empty family, so this branch is pinned by the disassembly and by tests:

- `vacant_zoned_load_sets_the_clock_and_edit_budget_and_cleans_up`
- `vacant_zoned_lots_clean_up_on_file_load_first_entry_and_reopening`
- `occupied_zoned_lot_keeps_its_clock_and_loads_residents`
- `a_trip_to_a_zoned_downtown_lot_uses_the_arrival_branch`

This is the 10:00 that #522 item 1 traced to "the other route".

## Decision 2: a pending trip survives a save and reload (`Saved` format 12)

The house file does not hold the pending trip request. Before, a lot saved and reloaded between the request and the departure lost the request and its `TripTail`, and that return emulated the caller's tail.

- **The new fields.** `Saved` format 12 holds `trip_request` and `trip_request_tail`. `hydrate_world_aux` copies them back into the world. `TripRequest` and `TripTail` now derive `Serialize` and `Deserialize`.
- **Migration.** Format 11 is `SavedV11`, and `migrate_v11_to_v12` gives it no request.
- **Saves that carry out the trip clear the request.** `Saved::drop_trip_request` clears both fields in:
  - the frozen home of a departure;
  - the "saving cleared lot" save in `lifecycle.rs`.

  So a reload never asks again for a trip already taken. The `lifecycle.rs` drop is a guard: no test reaches a vacated lot with a request pending.
- **A trip declined in co-op stays declined in a save.** In co-op the world changes only through the lockstep, so `Game::decline_trip` only marks the request declined, and every peer's world keeps it. The mark is now on the `Lot` (`Lot::set_declined_trip`). `Lot::save` and `save_without_buy_cursor`, which every save to keep goes through (Save & Leave, a host's mid-session save), drop a still-pending declined request from the save copy, with the tokens routine 17 wrote for it, as `Lot::cancel_trip_request` does. A reload therefore does not carry out the refused trip. The co-op snapshot and fork (`save_for_coop`) keep it, as every peer's world does. A restore clears the mark, as `Game::restore` cleared it before.
- **Tests:**
  - `format_12_keeps_a_pending_trip_request_and_11_migrates_to_none`
  - `a_trip_request_and_its_tail_survive_a_save_and_reload`
  - `a_trip_declined_in_coop_is_dropped_once_the_lot_plays_alone`, which now also checks that a save left out the declined trip and its tokens and that a joining peer's snapshot keeps it.

`Saved` is part of the co-op snapshot, so the protocol bumps (Decision 6).

## Decision 3: a `TripTail` ends when its frame leaves the stack

`TripTail` matched a frame by depth and tree. A tree that asked, returned and ran again at the same depth looked like the asking one. A frame holds no identity, and the port should not invent one, so the tail is now dropped as soon as the asking frame goes.

`World::forget_trip_tail_below(object, depth)` drops the tail when `object` is the caller and the stack shrinks to below the tail's depth. It runs from:

- `pop_frame` and `clear_frames`;
- the four removal sites in `removal.rs`;
- the visitor clear in `create.rs`;
- the two direct purges of an orphaned person: `lifecycle::purge_orphaned_person` on a lot's load and `strip_person_for_travel_deferred` on a trip (`purging_the_asker_forgets_its_trip_tail`). A request saved in format 12 can outlive its caller's record, and the ID can be given to another person running the same tree.

A frame pushed and popped above the asking frame keeps the tail. A later run of the same tree at the same depth does not bring it back, even though `held_by` would match. This is pinned by `a_trip_tail_is_forgotten_when_its_frame_leaves_the_stack`.

The residual "a tail held by a frame outside the asking one does not count" is unchanged.

## Decision 4: a resumed trip arrives as the departure did (envelope version 7)

A resumed trip to a lot never edited rebuilt its arrival from C runtime state 1 and the saved tick, not from the departure's inputs.

The envelope now ends with `departure_inputs: Option<ArrivalInputs>`, recorded at the departure and at each trip on. It holds:

- the host clock reading;
- the C runtime random state;
- the skeleton files loaded (the `GameThread` of the lot left).

A resume feeds them back to the arrival only while the neighborhood is still at the revision the leg committed (`baseline.revision`), so the destination is as the leg read it. The resume's own check compares two reads made after the departure, so it does not show that. After any other commit (an edit to the destination, say) the resume starts the game thread afresh, as before, and records `None`, so a later resume makes the same arrival. Versions 1 to 6 decode with `None`.

- `active_trip_crash_resume_and_abort_recovery` now checks that the resumed lot's `crt_rng`, `skeleton_files` and `hash()` equal the uninterrupted arrival's.
- `a_resume_after_a_later_commit_starts_the_game_thread_afresh` saves the neighborhood again before the resume, and checks that a second resume repeats the first.

## Decision 5: the family recheck after Scenario 1's trip home

These were checked against the recording's `after-return.tar` neighborhood. `scenario1.rs` now asserts:

- equal `Neighborhood.data`;
- family 0's friends of 2 and `data[2]` of 0;
- native family 5's flags of 25;
- for every family, equal house, budget, architecture value, friends, members and flags apart from bit 3.

- **`data[2]` is the tutorial's lot.** The neighborhood save writes it only while global 26 is set (`0x4252cc`). The trip does not touch it, so the return merge and the abort no longer override it.
- **Family 0's friends.** The native save writes every live family's friend count: the cached one, or one out of date recounted from the visit's relationships. Every family starts out of date, and a script that reads a count refreshes it. On a lot with no family of its own, family 0 holds the travelers, so its count is theirs. `carry_visit_friend_counts` leaves the household's count to the merge, and for each other live family:
  - with no other commit since the departure, it takes the count the visit wrote;
  - when another writer changed the neighborhood during the trip, it recounts every live family from the merged relationships, over its merged roster, once `drop_members_who_left` has merged the rosters. Equal cached counts on both sides can hide changes on both sides, so it does not skip them. Family 0 is recounted over the visit's roster (the travelers), which the latest's family 0 need not list.

  `the_visit_carries_every_live_familys_friend_count` covers this.
- **Flags 25 against 17: not ported.** The flags are at family +0x138, and they differ only in bit 3.
  - SaveCurrentHouse (`0x428762`) clears bit 3.
  - The web page export `0x4e2e4c` sets bits 3 and 4 (`or 0x18`). Save-and-leave (`0x4f26cf`) calls it when option byte `0x6f2628+5` is set.
  - The only reader of bit 3 is that export's loop (`0x4e2da8`).

  So the bit is a side effect of a feature the port does not have, and no simulation reads it. The pin masks it (`FAMILY_FLAG_BIT_3`).

**A visitor on lot 22 now leaves.** Two semi-global person trees (4102 and 4114) read data word 2. With the native 0 instead of the old home house, a visitor leaves lot 22 in the first frames after a trip on from lot 21. It stops on the existing unported animator refresh (`0x58da12`). `go_home_from_a_second_downtown_lot_asks_for_the_trip_home_in_time` allows that one fault, from a visitor, and only that one. It allows one fault in the whole test. It still requires every other frame to be a full pass and the cab sign's Go Home to ask in time.

**Unpack directories.** The Scenario 1 test unpacks its tars into a directory that `Unpacked` removes on drop. Before, each run left about 150 MB behind in `$TMPDIR`.

## Decision 6: co-op prompt identity, the host's 40 s timer, and marker door parts

**Protocol 5.** This is for `Saved` format 12, the new command and the prompt table in the fingerprint. Hellos of protocols 3 and 4 have this one's shape, so they decode and the version check refuses them.

### A monotonic prompt identity

`CoopVmContext` keeps a `NonModalPrompts` table:

- `last: u64`, a counter;
- `shown: BTreeMap<u16, ([u8; 8], u64)>`, the caller's shown operands and their prompt id.

It is synced after each completed tick, at attach, and at the end of every batch with no tick (paused, or waiting on a dialog):

- a caller showing new operands, or showing again after an answer, takes the next id;
- `answered(caller)` ends the prompt.

Without the sync at the end of a batch with no tick, a caller's next shown record had no prompt until the game went on. A paused game could not answer it (`a_callers_next_non_modal_prompt_can_be_answered_while_paused`). An answer later in the same batch to the prompt just ended still finds none.

The table is in the fingerprint tail and is appended after the co-op snapshot envelope. A snapshot without it rebuilds it from the world.

The new command is `Command::AnswerNonModalPrompt { prompt, caller, operands, answer }` (tag 15).

- An answer whose `prompt` is not the caller's current one is ignored as `DialogAlreadyAnswered` on every peer. So an answer that arrives after its caller asked the same prompt again answers nothing.
- The game sends it from `answer_non_modal`, using `Lot::coop_non_modal_prompt`.
- The old `AnswerNonModalDialog` stays in the protocol: the fuzzer builds it.

A blocking dialog already has its `DialogId` (`AnswerBlockingDialog`).

### The host's 40 s timer

The timer runs only on the host, so one timer answers for the session. It runs for a blocking dialog and for a non-modal one while the lot takes the answer. When it runs out it presses the last button through the normal answer path: `AnswerBlockingDialog` or `AnswerNonModalPrompt`. The first answer in the host's tick order wins on every peer.

- The widget, and so its timer (`0x436c89`), is made when the dialog opens, not at the next frame drawn. The host's timer runs whether or not it draws.
- A snapshot restore makes the widget for a dialog already open. No dialog-open report comes for it, and a peer promoted to host must still answer it (`a_peer_promoted_with_a_restored_dialog_open_answers_it_on_time`).
- A snapshot restore first drops the text the HUD read for each shown non-modal dialog (`forget_non_modal_text`) and takes the restored character names, so the widget's text is read from the restored world. Before, a record with the same caller and operands kept the text read before the restore (`a_joining_peer_draws_the_hosts_non_modal_text_not_the_one_it_read`).
- A timer that runs out into a send that fails, because the host's queue is full, runs again (`the_hosts_timer_runs_again_after_a_full_queue_refuses_its_answer`).
- An answer from any peer closes the widget and its timer everywhere (`clear_vm_dialog`). The caller's next identical prompt starts the whole 40 s, as after a press (`0x523825`).

### The co-op marker's door parts

`cutaway_tool` falls back to the co-op marker (`coop_buy_preview`) when no object is held. It uses the same door test as outside co-op: OBJD +0x8a is exactly 1. `Game::coop_marker_part_tiles` (hidden, for the tests) works out each part's tile from the shared world without changing it:

- **A new purchase** uses its group factory's tile order, lead first. This is copied from `Interpreter::try_group_plan`.
- **A moved object** uses its existing chain from the lead. A tile whose lead is gone, which a decoded lot can hold, gives no parts (`the_co_op_marker_has_no_parts_for_a_tile_whose_lead_is_gone`).
- **Each part's offset** is the difference of the group places, turned to the facing (`Interpreter::update_offsets`). The held part stands at the position.

### Tests

The new `coop_modals_and_travel.rs` covers:

- a late answer to a modal dialog asked again;
- a late answer to a non-modal prompt asked again;
- a caller's next non-modal prompt answered while paused;
- a joining peer's non-modal text read from the snapshot;
- a timer that runs again after a full queue refused its answer;
- a peer promoted to host with a restored dialog open;
- the host's timer answering a blocking dialog on every peer;
- an answer that cancels the host's timer and leaves none for the next dialog;
- the marker's tiles against single-player's held chain, and no parts for a tile whose lead is gone.

`a_late_answer_does_not_reach_the_same_prompt_asked_again` covers the table in `sims-vm`.

The open pack's catalog has no door, so the marker test compares the double bed's parts. The bed has no turn step, so the test gives it one by save, patch and restore.

## Residuals, not fixed here

- **Web page export.** It is not ported, so the native family flags keep bit 3 after a save-and-leave with the export option on, and the port's do not. Nothing in the simulation reads it.
- **A doubled answer.** When a host press and the host's timer fall in the same frame, a second answer can go out. It is ignored as already answered.
- **A reused object id.** Suppose an object is deleted and its id reused, and the new object shows the same operands before the next sync. The new prompt can then keep the old id, and an answer to the old prompt reaches it. Every peer does the same, so the peers do not part.
- **The return to an empty family** follows the disassembly. No native capture shows it.
- **A person's animator refresh on leaving the lot (`0x58da12`)** is still unported. The visitor on lot 22 above reaches it.
- **Family 0's funds in a `Saved` alone.** `family_zero_funds` is not in `Saved`. A lot restored from its bytes reads it back from the neighborhood, so a cleared value that was never written to the neighborhood is lost.
- **The vacated lot's drop.** The `lifecycle.rs` drop of a pending request is untested.

What would reopen this:

- a recording of a vacant home's trip home whose clock is not 10:00;
- a native read of family flag bit 3 outside the web export.
