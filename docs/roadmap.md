# Roadmap

The current goal and how work toward it runs. `docs/vision.md` says what we
are building. This file says what we are building *next*, and when it counts
as done.

## Current goal: the simulation matches the original across what a real player does

The bar is the same as before: field for field against recordings of the
original run in the emulator, with every difference explained. What
widens is what is recorded: a whole game day, more houses, a player's
orders, every primitive the install uses, and an expansion-pack lot.

Done when, in strict mode (the default, unchanged):

- a recording of the Goth house through a full game day agrees with ours
  at every compared tick;
- three more base-game houses agree for their first 1000 ticks;
- recordings in which a player gives orders (scripted clicks and pie
  menu choices in the original) agree with ours given the same orders
  through the player-order API;
- every one of the 49 primitives the install's trees use (`sims census`)
  is ported, for the cases recordings or targeted scenarios reach;
- one expansion-pack lot agrees with recordings of the original.

### Steps

In this order; a step may interleave with the next while a recording is
pending. The integration track's hooks (play mode, player orders, sound
events, and what it asks for after them) come first.

1. **K = 1000 on the Goth house.** Done (#129, 2026-11-15): see the met
   goal below.
2. **A full game day on the Goth house**: midnight and the day's turn,
   both jobs, the carpool and the school bus, mail and bills, sleep.
   Measure the ticks a day takes rather than guess. Record the full
   state sparsely (every tenth update, and every update around events)
   and the random streams every update. Delete the captures and dumps it
   supersedes, and say which. Open: strict mode runs the whole day and
   the day's turn (#233, #244, #251). At the recording's saved
   full-state checkpoints the state matches through update 2810 apart
   from known exceptions, and from 2820 to 3340 apart from two modelled
   differences; the transient at 3350 is thought to come from a pointer-triggered
   pie listing (#258; the write was never captured). All three random
   streams match through update 4154 (#258). A replay with a frame
   schedule fitted to the recording matches the lot's and the C runtime's streams at sampled updates
   through 24715 (#264, #263, #273). #304
   (`docs/decisions/20261120-a-step-runs-both-ways-while-a-refresh-is-pending.md`)
   takes the fitted-frame run through the whole 43,200-tick day (running
   primitives both ways while an animator refresh is pending, porting
   dialog portrait builds with `World::portraits` at snapshot format 31,
   strict dialog formatter passes `0x44bf1a`, `0x46feac` string-table
   loading, and `--view-centre` / save format 3): the C runtime stream
   matches at every update through 43,200 and the lot stream through
   36,717. #310 (`docs/decisions/20261121-special-effect-message-0x10c-resets-speed.md`)
   ports Special Effect message `0x10c` resetting speed to `NORMAL` (760),
   closing the `globals[16]` divergence across updates 39,610–40,494.
   #317 (`docs/decisions/20261121-find-location-mode-5-uses-the-first-coordinate-first.md`)
   fixes the swapped `x`/`y` axes in Find Location For mode 5, pinning
   the raccoon wander target (`obj 37`) at `[648, 312, 1]` at fitted
   replay update 41,446 (matching the recording's update 41,445
   coordinates) and moving the default-frames 43,200 pin (`--answers 3,3
   --view-centre 32,32`) to
   `c3b7a6b9a8180d9e5e6463ba4e3638313cdec8d52bdaae28918bb05ce987e915`
   (was `00fbe950` in #304). #330 ports dialog portrait screen-centre pick
   (`0x4a7b58`, `0x434891`, `0x43491c`), dirty-slot gate, and no-tile
   fallback (`0x4e9706`, `0x4e938c`); #333 adds isolated `paused_ticks`
   for `0x46d553` counter-117 wakeup; #340 lands shared `0x4e92a8`
   portrait/dressing parity (`Saved::FORMAT = 8`, format-32 `TICK_43200`
   pin `df6eb544be87b93233011f355999ac9abb0c36dc5e914f2f7c0fe2f49967b19a`,
   `format_31_bytes` unchanged). Track 2's completed 44,200-update
   frame-watched recording (`goth-day-frame-20261121`, 0 gaps, 5,028
   `frame` rows) confirms the exact out-of-tick `Refresh(0)` write
   (`eip=0x58da4a`) on both `mort_clk` and `racc_clk` at update 40,330
   immediately following out-of-tick `frame` writes.
   Batch 26, #513 (`docs/decisions/20261127-goth-late-day-rng-parity.md`,
   no simulation change): replayed under the 1,512 frames that recording
   shows the original drew between updates (plus the one before update
   1), the lot and C runtime streams match at
   **every update, 1 to 44,200**. The five late lot-stream misses
   (36,718, 36,929, 37,058, 37,126, 37,215) came from the fitted
   schedule's phase 14; from 28,315 to 39,595 the original drew at phase
   25. The test `the_goth_day_under_the_frames_the_original_drew_keeps_its_streams`
   pins a SHA-256 of both streams (`GOTH_DAY_STREAMS`). The two runs of
   the original differ at 41,445 and 41,893; the port follows the
   frame-watched one, and why the other differs is not established.
   See Progress.
3. **1000 ticks on three more base-game houses**, picked for code the
   Goths do not reach (for example the Newbies and a family with
   children). Done (#221, #223, 2026-11-16): the Newbies, the Pleasants and the
   Roomies; all three were compared through update 1000 (the Newbies again on
   #223's branch); all three were compared again through 1000 after #258 and #264 moved
   the strict pins (#273). See Progress.
4. **Player orders.** Recordings of the original with the input track's
   scripted clicks and pie-menu choices, matched through
   `Interpreter::pie_menu`, `Interpreter::pick` and `Interpreter::order`.
   These also check the integration track's game.
   Batch 27, #523 (`docs/decisions/20261128-magic-town-portal-capture-parity.md`):
   Scenario 1, a portal round trip to Magic Town lot 96, matches the
   private recording (`goth-magic-town-portal-20261127`) at all 2,492
   lot-96 updates (tick, lot and global streams, C runtime stream,
   object count). The $5 cart buy and the Go Home request land at their
   recorded updates, and the return matches the recording's end: tick
   94439, both streams, C runtime state 968249527, budget 2537. The test
   `sims-vm/tests/integration/scenario1.rs` is gated on
   `SIMS_SCENARIO1_CAPTURE` and `SIMS_INSTALL`. Batch 28 (#526, #529):
   the test goes on past the return through home-lot update 408 (tick
   94811, both streams, C runtime state 968249527, 341 objects), and the
   traveler's motives match bit for bit over all 196 captured states.
   Batch 31, #546 (`docs/decisions/20261129-scenario2-downtown-and-outfit-parity.md`):
   Scenario 2, a date trip from the home lot to lot 21, on to lot 26
   (an outfit bought, a second outfit editor cancelled) and home by cab,
   matches the private recording on the tick, lot stream, C runtime
   stream and object count at every update. The global stream differs
   only where the original's interface draws from it (residuals 1 and
   2). The home lot matches in full from its entry through 52 updates.
   The test, `scenario2.rs`, is gated on `SIMS_SCENARIO2_CAPTURE` and
   `SIMS_INSTALL`. Batch 31, #549
   (`docs/decisions/20261129-scenario4-goth-night-parity.md`): Scenario
   4 goes on from Scenario 2's home lot into the night, through ticks
   101280 → 119145. The tick, lot stream and C runtime stream match at
   all 18,795 updates, and the 875 full dumps match except for one
   object word that a check sets (residual 3). The test, `scenario4.rs`,
   is gated on `SIMS_SCENARIO4_CAPTURE`. Batch 36, #564
   (`docs/decisions/20261130-scenario3-house69-pet-parity.md`): Scenario
   3 goes on from Scenario 4's game to lot 69, a Sim and a dog with
   visitors, through ticks 227244 → 239665 (31 segments). The entry
   state matches, the tick, lot, C runtime and global streams match at
   all 15,421 updates, and the 1,683 full dumps match except for three
   pinned residuals that no stream reads. The test, `scenario3.rs`, is
   gated on `SIMS_SCENARIO3_CAPTURE` (with the Scenario 4 and 2 captures
   and `SIMS_INSTALL`).
5. **All 52/52 primitives (0..=51) ported (#340, #366).** Make New Character
   (19) covers all remaining executable-defined modes (#243, #308: negative
   age, zero-count cleanup, and pet modes); Manage Inventory (51) covers
   all operations (#302); Find Location For (16) covers all modes (#313,
   #317); Create New Object Instance (42) covers all 15 modes and flags
   (#315); UI Effect (34, `0x44acff`) landed in #340, completing all 52
   SimAntics primitives (`0..=51`). #366 additionally ports non-residential
   `Find Best Interaction` (`0x45dd39`), `Generic Sims Call` routines `18`
   and `26`, Superstar memory operand scope `38` (`0x454304`), and
   destination-lot routing/`Snap` support, verifying 300-tick strict
   stepping across all five travel zones (Downtown, Vacation Island, Old
   Town, Studio Town, Magic Town). See Progress.
6. **One expansion-pack lot**, after steps 1 to 5. The plan (track 4, 2026-11-18): House 69 (Unleashed, the
   Charming family: one adult and one dog). The reference for the first
   6a comparison is House 69 in the shipped `UserData`; the
   fresh-import check uses House 69 in `UserData2`, whose pending
   `Patch/` family files are imported first. The import builds the
   people from templates and saves the exported GUIDs with a `Gtab`
   mapping to the new ones, which the house loader applies (#259). 6a:
   boot House 69 in strict mode and compare it with a 1000-tick
   recording. 6b: port the import. The original clones each person
   (0x4260e1) and draws new GUIDs from the clock and the C runtime's
   generator (0x4725d5). The check: the five rewritten house files,
   given the original's GUIDs and captured residue; then the strict
   boot state against a boot from the original's imported files. A community lot
   follows once travel is in. Track 2's UD1 House 69 recording (`house69-ud1-ticks-20261119`) is
   the first comparison's reference. The plan's decision file is
   `docs/decisions/20261118-expansion-lot-house-69.md`.
   Done for 6a: the GUID table is read and applied, the first
   neighborhood's Old Town homes load and House 69 boots in strict mode
   (#259); clip dress and undress events take the run to 1000 strict
   ticks with first-button answers (#261); the port marks the dog skeleton as read before the load, so House
   69's entry C runtime stream matches, and the compared state agrees
   through UD1 update 259 apart from two load differences (the 0x8000 frame-tree bit on four
   objects and object 2's last result), global 12 at update 3 and the
   dog's frame-arena word (#275); the original's exact read timing is
   unverified. #276 extends the comparison to update 490, where
   the capture ends, with the same four differences (global 12 at
   update 3 also differs between the original's own runs).
   Done for 6b: the family-file (.FAM) reader (#252; the original's
   per-file loader is 0x428f05 and its `Patch/` directory lookup
   0x42bd13); the import's data step (#257); the shared `Gtab` reader,
   translator and writer (#268); the standalone in-place IFF writer, covering reuse, splitting and
   close-time compaction (#269, used by the neighborhood import in #281); #270
   materializes all 28 mapped character IFFs; the outfit refresh (#274)
   matches all 35 `STR# 200` rows for each character, allowing trailing
   allocation residue; the outfit refresh and the in-memory import at
   neighborhood open after house 0's reload (#272) both landed in
   #268. Portrait rendering is open.
   Done for 6b part D (#281,
   `docs/decisions/20261120-opened-neighborhood-boots-in-memory.md`).
   `sims_vm::neighborhood_open::open_neighborhood` runs house 0's
   reload and the `Patch` import, writes the resulting files to a
   caller's output copy, and returns the neighborhood in memory for
   `Lot::load_in`. The House 69 boot test runs this path; the CLI and
   the game still use the ordinary load. Given the original's GUIDs
   and captured heap residue, the test matches all five rewritten
   house files byte for byte and the saved inventories. After copying
   in the original's pools, it boots to `IMPORTED_69`, the port's
   entry hash when booting from the original's files. Open: writing
   `Neighborhood.iff`, removing the imported `.FAM` files, the
   portraits, and the import preview, whose guard fails when a member
   GUID already has a record. (Batch 27: #519 saves `Neighborhood.iff`
   into the open's output copy, byte-identical to the recorded one with
   the recorded inputs; #423 had already closed the `.FAM` files and the
   preview guard. The portraits stay open.)
   In the original, the first three houseless pools fill during
   neighborhood setup after `Patch`; the other two fill from lot or
   toolbar callbacks. Track 4's replay matches the pool members' GUID
   low words and saved traits. Details are in the pools decision
   (`docs/decisions/20261120-neighborhood-open-fills-five-pools.md`,
   #276). Sol estimates the pools' port (6b part E) at 735–1,250
   lines; the pool people's exact files and looks are deferred.
   Decided 2026-11-20 (coordinator): 6a comes first; the pools follow
   as 6b part E, which uses recorded inputs; exact files and looks are
   deferred.
   Done for 6a, task 1 (#287): both UD2 boot tests boot from track
   2's second run (`ud2-import-20261119/after-run2`, recorded as
   `house69-ud2-ticks-20261120`). Both start the C runtime from
   state 1 advanced by a fitted 401,120 draws (`Lot::load_with` and
   `Lot::load_in_with`). The port's next 4,730 draws reach the
   recording's C runtime state at lot entry. The fit assumes the
   original's generator ran from state 1 without a reseed. The
   compared fields, relationships included, agree at entry and at
   every update through 1,000, apart from object 2's last result and
   object 274's frame-block word 77 at updates 112–157 (heap residue).
   The House 69 test boots from track 2's second-run files
   (`docs/decisions/20261120-ud2-house-69-boots-from-the-originals-import.md`);
   the neighborhood-open test reruns the import with that run's GUIDs
   and copies in its pools. The comparison skips unknown words between
   entry and update 1,000. At both endpoints it skips none, and only
   object 2's last result differs in the checked fields.
   `IMPORTED_69` and `IMPORTED_69_1000` pin our run. Deleting an
   object now erases the other objects' first relationship row toward
   it (0x441223 → 0x464fa2); Sol reports that the Goth recordings show
   the original erasing the same rows for objects 26, 24 and 262. That
   moved the strict pins at #287: `TICK_43200` moved from d26a6a16 to
   b67d0c13 (later `00fbe950` at format 31 in #304, and `c3b7a6b9` in
   #317), and `TICK_9906`, `TICK_20186`,
   `TICK_31478`, `NEWBIE_1802` and `NEWBIE_4052` moved with it. The
   coordinator's gate now boots UD2 from run 2
   (`SIMS_UD2_AFTER=cache/ud2-import-20261119/after-run2`).
   Done for 6a, task 2 (#291): UserData1's House 69 runs 1,000 updates
   against the original's recording (`house69-ud1-ticks-20261120`),
   replaying the frame-arena `0x8000` tree bits (`0x4746e4`) and dialog
   buttons (`0x46d9c4`, global 12).
   Done for 6b part E (#293,
   `docs/decisions/20261120-neighborhood-open-replays-five-pools.md`):
   opening a neighborhood fills its five houseless pools in memory
   (`0x42c1ea`, `0x42d193`, `0x42d5f2`, `0x42a98f`, `0x42b0fd`), and
   House 69 then boots to `IMPORTED_69` matching entry CRT
   `3,739,951,803`. #305
   (`docs/decisions/20261121-avatar-search-paths-and-animation-ndx.md`)
   closes #293's follow-up by aligning `People::load` and `pool_skeletons`
   with the original's startup avatar search paths (`GameData/Skins`
   eager `.cmx`/`.bcf` and `Animation.ndx`, lenient FAR mounting) and
   preserving leading BOM bytes in `sims_formats::strings::decode`.
   #308 initialized `Dialogs::default().declined = -1` (`0x43f72d`),
   updating the House 69 format-31 pins (`OLD_TOWN_69*`, `IMPORTED_69*`).
   Open for 6a/6b (writing `Neighborhood.iff` closed in Batch 27, #519;
   the `.FAM` files and the preview guard in #423): pool people's exact
   files/looks/portraits, unwritten frame words read as 0 rather than unknown, object
   385's footprint, dialog release latch (`0x5e45e1`–`0x5e45ed`) and
   live-window single-button dialog auto-answer (`0x436c76`) (#291),
   and the remaining unverified items below. (Skeletons loaded on first
   use (`0x5a03cd`), celebrity sex by ordinal (`0x42c6d7`) and the Townie
   specialty order (`0x42ac96`–`0x42acc1`), all from #293, were closed in
   #423. Both UD2 captures still need `adult` and `child` loaded before
   the pools, so `PoolInput::loaded_skeletons` stays a fitted input.)
   **Unverified:** the fitted 401,120 draws and the absence of a
   reseed (#287); the fitted CRT offsets and lot handoff (adult skeleton
   warmth, indicator draws, and no cache clear in between), which
   callback runs pools 4 and 5, when the rebuild
   before them runs, the 64 C runtime draws before the Townies whose
   caller is unknown, and the template scripts' draws on the game
   stream (#293); the lot information read's failure
   branch (0x4e261f), taken to succeed (#281); the FAMh record fields' meanings; how the original
   handles a truncated `Gtab`; the writer's compaction and replacement against a
   native save; the records the reload makes in a template
   neighborhood; the source of eight files in User00012–00047 with no
   GUID mapping; the per-update global-12 poll given batched idle
   updates (`0x46da70`–`0x46dac7`), the frame-arena `0x8000` tree bits
   (recorded residue, not ported), and object 2's last result (#291).

### Progress

- Step 1 is done.
- Step 4: the first player-order recording (track 2's goth-snack
  scenario) replayed through the window's input layer, once a press
  lists the menu again and reaching an entry checks it again. With #238
  the replay draws the recording's frames, and every motive matches.
  Through update 1000 it equals the original's state except for the
  comparisons
  before and after a frame at updates 33 and 891, Bella's local at
  updates 203 to 227, and Mortimer's data word 50 from 622 to 871 (see
  the decisions log). A live-mode frame lists the selected Sim's queue
  and clears flag 0x80 (0x4d28df, 0x41f167); the Goth day capture
  confirms it. The writer of Mortimer's data word 50 at update 622 is
  found: with the pointer on the plumb bob (object 383), the house view
  lists the bob's pie for the selected Sim, and a check in it sets the
  word (0x48ca2c → 0x48c834, then 0x452e8e). The bob's pixels now carry its own ID (#260), and since #278
  the pick notes the bob or a person only at the pointer's own pixel,
  with no reach around it. The replay still leaves the word at 0 until update 872:
  our bob passes about 26 pixels below the recording's parked pointer
  during the walk to the fridge, and the original's bob position at
  update 622 remains unverified in that run. The later snack-bob
  capture (below) has a screenshot from update 644; a pick watch is
  still needed to name the object listed after update 643 (0x48c834).
  The Sit order and the two-snack cancel order
  (`goth-cancel-order-20261116`) are replayed in the window (#267).
  #278 ports the original's two-stage pick (0x48c9be) and draws the
  snack, Sit and cancel replays on their recordings' frame schedules
  (`docs/decisions/20261119-pointer-pick-is-the-originals-sprite-pick.md`),
  which settles the wall case at cancel update 90. Choosing a pie
  entry now checks it again before the order is made, as the
  original's pie does at the release (0x5eb433 → 0x48df28, #290,
  `docs/decisions/20261120-choosing-a-pie-entry-checks-it-again.md`).
  In the compared words, the older cancel replay agrees at updates
  1–1300; the second entry check accounts for 257–259. Which button
  event caused that run's early second cancel remains open. Sit
  agrees through 260 apart from Bella's local at updates 203–227. Both
  comparisons skip unknown words. The cancel order recorded again
  with the listed object watched (`goth-cancel-pick-20261120`, #295,
  `docs/decisions/20261120-cancel-order-replayed-with-the-pick-watched.md`)
  replays in the window and agrees in the compared words at updates
  1–845 except for Bella's local at 203–227. In it the original listed
  nothing under the still pointer after either choice, both cancels
  take effect at the end of their releases, its listed-object writes
  all fall on frames, and ours lists the same objects at every move.
  The Sit cases ("under the
  still pointer" at 261 and 291, and "salesman vs bookcase" at 590)
  are open: the Sit recording with screenshots
  (`goth-sit-shots-20261120`) stopped at update 125 and needs
  recording again.
  Track 2's snack recording with plumb-bob screenshots
  (`goth-snack-bob-20261120`) replays in the window (#290). It agrees
  in the compared words at updates 1–800 except for Bella's local at
  203–227 and Mortimer's word 50 at 644–800. A listing after update
  643, under a still pointer, sets that word (0x452382); which object was listed remains
  unverified (trial listings of the bob or the salesman close it).
  Done (#311,
  `docs/decisions/20261121-pie-menu-chooses-on-release.md`): the window
  now chooses pie entries on left-button release (`0x5eb3d1`,
  `0x5eb433`), so pressing an entry and dragging off the pie (or out of
  the window) before releasing orders nothing. (Left out: right-button
  pie release `0x5eb4c0`, which remains camera drag, and pie window UI
  sound cues.)
  Track 2's harness also recognizes converted social interactions by
  action UID in `expect-queued` (#256).
  Pick reach (track 1, in progress, #290): the original's sprite pick
  also tests a 3D rectangle (+0x170) for people and the bob. That
  rectangle is Direct3D's `GetClipStatus` result, which Wine 8.0 (the
  harness) stubs to return the viewport. A whole-view trial closes the
  snack-bob 643, Talk 520 and Read 726 listings but finds too much
  elsewhere. A memory read of +0x160..+0x17f for Bella, Mortimer and
  the bob would settle it.
  **Unverified:** when the original draws frames before update 171, and
  which camera the original opens the Goths' house with.
  Track 2's harness now opens pie submenus such as Talk and picks
  entries by position (#247). The harness holds a press for three lot
  updates (#222). The held press opened the pie in
  `goth-snack-d50-watch-20261115`, `goth-talk-order-20261118` and
  `goth-read-order-20261118`. Talk and Read A Book now replay in the
  window (below). The recorded buy-mode purchase still needs a replay,
  and the work scenario still needs a recording.
  The Talk order replays in the window (#284,
  `docs/decisions/20261120-talk-order-replayed-in-the-window.md`). In
  the checked words it equals the recording after every update from 1
  to 1000 except three listings the original most likely made under
  the still pointer: Mortimer's word 50 at 521–810 and 881–925, and a
  local of tree 8333 at 568–588. Trial listings (the salesman after
  520 and 550, Bella after 880) close every difference but do not
  show that the original made them. Track 2 still needs write watches on
  the noted graphic and the house tool's current-object word at
  updates 85–100, 515–560 and 875–885, plus screenshots after 520, 550
  and 880. The original's press found
  Bella three rows below the lowest pixel of her feet in our frame.
  That reach is open, and the replay uses her lowest drawn pixel while
  the recorded point misses.
  The Read A Book order replays too (#286,
  `docs/decisions/20261120-read-order-replayed-in-the-window.md`). In
  the compared words it agrees through updates 1–900 except for
  Mortimer's word 50 at 727–900 and last result at 727–874, and
  Bella's three stale locals. Mortimer's two stale frame locals from
  187 match since the second check of a chosen entry was ported
  (#290). A trial salesman listing at 726 closes his word 50 and last
  result. Track 2 still needs pick watches at 85–100 and 720–730, and
  screenshots after 93 and 726.
  The recorded bookcase point (384, 250) picks the door in our view,
  so the replay uses a point seven pixels to its right (the "salesman
  vs bookcase" case).
- Step 3: three houses the Goths don't reach match their recordings through 1000 updates (the Newbies compared again through 1000 on
  #223's branch; #273 compared updates 1–1000 for all three after #258 and #264 moved
  the strict pins: the Roomies match in every compared field, the
  Newbies differ in global 12 at updates 1 and 3, and the Pleasants in
  the known load-time fields and person 241's frame local at updates
  669–928; the comparison excludes neighborhood records). The houses are the
  Newbies (`House07.iff`, `house07-ticks-20261115`; global 12 there is
  the interface's tutorial wait), the Pleasants (`House06.iff`,
  a family with children, #221) and the Roomies (`House10.iff`, two
  unrelated adults, #223: a tile with water is a room's tile only under
  an object with flag 0x1000, 0x482301). The earlier #221 and #223 comparisons also reported
  unset native words. **Unverified:** whether the Roomies' recording reaches a water tile under an object with flag
  0x1000; it matches either way.
- Step 5: Drop Onto (opcode 43, 0x44e96a, #212), Snap modes 0, 1 and 2
  (0x454a4b, 0x454a1d, 0x4549d1, #214), Find Location For mode 5
  (0x44b5a5, #218; swapped `x`/`y` axes fixed in #317, with fitted
  replay update 41,446 matching `goth-day-20261115`'s update 41,445
  wander target `[648, 312, 1]`), Find Location For mode 2
  (0x44b484, #313, completing all modes of opcode 16 plus multi-tile
  `Fits` refusal precedence `0x422ba9` and zero-inset footprint fast
  path `0x433d8e`), Manage Inventory operations 1, 2, 5, 6 and 7+
  (opcode 51, 0x4552f8, #302, including inventory-creation-before-zero-GUID
  order `0x455386`; the interface inventory dirty flag `0x4ceceb` with
  `0x4000000` remains unmodeled presentation), Make New Character negative age,
  zero-count cleanup and pet modes (opcode 19, 0x44ae08, #308, plus
  `0x43f72d` `Dialogs::default().declined = -1`), and Create New Object
  Instance remaining modes `1`, `7`, `10..=14`, `>14` and flags
  `0x02`/`0x40`/`0x08`/`0x20`/`0x80` plus factory-zero false branch
  (opcode 42, 0x44e0c8, #315) are ported. **Unverified:** no recording
  covers Drop Onto, Snap modes 1 or 2, Manage Inventory ops 1/2/5/6/7+,
  Make New Character's negative age/cleanup/pet modes, Find Location For
  mode 2, or Create New Object Instance's newly ported modes yet.
- Step 5: Reach (opcode 47, #229, 0x45c9ba) plays a clip picked by the
  slot's height. When the operands request a move, Reach attempts it at
  event 0 or, if that event never arrives, at the end of the clip. Burn
  (opcode 9, #235) places fire on a tile and spreads it to what catches
  (0x44d96f). Find 5 Worst Motives (opcode 33, #234) sorts eight motives
  with the C runtime's qsort (0x44d077). Make New Character (19) is
  ported for a person (#243, 0x44ae08): the clone, the made-type table
  (snapshot format 30), the body strings and the body and head draws.
  **Unverified** for it: the GUID's clock substitute, the file
  counter's starting value (0 in a new world), and the wardrobe's exact
  name list. Change Suit/Accessory (opcode 6, 0x45d962) keeps an
  unnamed accessory after a failed suit lookup (0x5a044d, #250) when
  every avatar file decoded; a miss after decoder errors still stops
  loudly, naming the files. Repeated misses append empty entries, which
  survive taking off the requested name and round-trip through saves.
  **Unverified:** a native recording of the branch, and that our
  lookup agrees with the original's registry and lazy loader. Alter
  Budget category 8, spent outside budget mode 1, adds the amount to
  the simulator's pointer to its neighborhood request queue
  (0x46d933), which the idle loop then reads (0x46dbf0). It stays
  unsupported until a native trace and a model of that access exist
  (#249). Next: Make New Character's suit order and body strings 1 and
  2 (which head and body the draws pick), its name (Dialog kind 3),
  and House09's coverage (negative age, zero-count cleanup, and pet
  modes are now ported in #308); UI Effect (34,
  Tutorial and Help System only); removing an ordinary one-tile object
  that holds another, removed at once or reset as it is deleted with
  no Reset tree, before the load has worked out the lot's rooms
  (`Machine::leave_lot`); the full reset of a person inside an object
  or off the lot (both branches; then verify against a recording, since
  the strict Goth day does not reach it); and the failing modes of the
  ported primitives. Once the rooms are ready, the lot's placement (0x433125)
  moves such an object and what it holds off the lot (#254). A fire that burns a person resets
  whoever uses what burns, and Burn moves a gathered person (0x44df25,
  0x45e7b2, 0x441039, #254). #255 traced the original's full reset of a person inside an object
  or off the lot (0x45e8dd, 0x45e977) and corrected the off-lot guard
  (a person being deleted skips the lot bounds test); both branches
  still stop as unsupported, since their animator refresh (0x58da12)
  can stay pending beyond the scheduler pass. The play-mode snack test no longer
  exercises Burn: #244 changed the run's path, and since #251 it
  reaches step 15799 without an error and with no fire at the end.
  Burn needs a replacement scenario on the real install.
  **Unverified:** Reach, Burn and Find 5 Worst Motives against a
  capture. The first
  recording with a meal should check Reach's clip choice and the step at
  which the object moves. The first with a kitchen fire should check
  where the fires go and the order they are made in, since that order
  decides object IDs. No recording reaches the walk-by portal's leave
  dialog yet, where Find 5 Worst Motives runs.
- The integration hooks are merged: play mode (#120), player orders
  (#121), sound events (#122), Idle For Input starting a queued action
  (#131), the pie menu and picking from it (#132), and Go To Routing
  Slot's parameter and global slots (#134), which a player's snack order
  reached.
- Strict mode on the Goth house runs the whole day, 43,200 ticks, from
  the load to 06:30:44 the next morning, with no stop (#233). The day
  turns at tick 31478. One tick is two game seconds, so a day is 43,200
  ticks (measured from the clock globals). The carpool makes the school
  bus at tick 2703 (the multi-tile factory is ported). The base layer is kept and the
  pose composed from it, and a person may take itself off the lot in
  its own tick. A multi-tile object may snap where it does not fit
  (0x454e82), and a group is deleted (0x440f37): at tick 3434 the car
  junk's 18 tiles go. At tick 3603 object 354 makes two neighbors'
  people off the lot (Create New Object Instance mode 6, flag 0x4) and
  removes them. At tick 3913 a seated person's route stands it up
  first; at tick 6756 a pet is made (the expansions installed allow
  pets) and walks, runs and turns at its own pace; an inventory count
  goes up at 7702 and a route with no door gives up at 9337. In a live
  run of the original Cassandra walks to the school bus at 8:06 AM,
  while ours keeps her on the bench, a gap in the simulation's timing
  (tracks 3 and 4's, not rendering). At tick 9907 object 5 walks the
  neighborhood's lots in order of distance (Set To Next mode 11). That
  is done, but over an empty list, not with a lot-position table: the
  neighborhood's table (+0x110) and lot order (+0x11c) are empty in
  every capture, and a write watch showed nothing fills them, so mode
  11 always takes the false branch. (These tick numbers are from the
  path before #244 and #251; the run now takes the original's path for
  longer, so later events fall at other ticks.) Track 2's Goth day
  recording (`goth-day-20261115`) now reaches at least update 24719 (a cat is made then). Snap mode 3 by a slot offset now
  follows the original's order (0x454b93, #244), and Set To Next mode 3
  follows a multi-tile group's links rather than the order its tiles
  were registered in (0x44ec79, #251). At the recording's saved
  full-state checkpoints the state matches through update 2810 apart
  from the earlier comparison's exceptions: the last bits of the head
  targets and neighborhood record 301. From 2820 through 3340 (every
  tenth update) it matches apart from two modelled differences:
  a frame local that overlays a code-owner pointer, and person word 37
  from memory the original never set. From 3340 to 3590 (every tenth update), of the fields compared only
  person 21's last result differs, at update 3350 (1 in the original,
  0 here), and from 3600 to 4150 those fields match apart from the
  modelled unknowns (#258); it
  is thought to come from a pie listing under the recording's parked
  pointer, which the strict replay has no pointer to drive (#258; the
  write was never captured). A new person now makes the lot work out again who is a
  visitor (signal 0xe2, 0x42a2b4, #258). The port marks the kat skeleton file as already read before the load;
  the original had read it by the first cat, and exactly when is
  unverified. This changed every strict pin from tick 33 (#264). With
  these, all three random streams match the recording through update
  4154 (#258), and a replay with a frame schedule fitted to the
  recording matches the lot's and the C runtime's streams at sampled updates
  through 24715 (#264, #273). The recording's frame timing drifts over the day and was not logged
  (`docs/decisions/20261118-goth-day-frame-schedule.md`); new
  comparison recordings should watch the draw guard (0x6f0f48). The
  global stream moves in bursts from 4155 to 4365 in the original only;
  they are the censor mosaic over a showering person, drawn in frames
  (0x4ac707 → 0x4ac301), so presentation rather than simulation. The
  vm2 recording `goth-rng-4155-20261118` settles it: its streams match
  the day recording at all 6,760 updates, and its RNG watch caught 147
  out-of-update draws from the mosaic in eight frames after updates
  4154, 4184, …, 4364, with 0x4ac89e in the call chain. Its frame watch
  separately recorded a draw frame after 5474. #273 and its boot test
  still call the attribution unverified. Each fix changed the run's path, and strict mode
  goes through the whole day again on the new one (#244, #251). Among
  the ports this needed: the one-tile turn (0x433f75), the wall tests
  (0x476f5a), the second take-off refresh, the full reset on letting go
  with flag 0x1000, Look Towards mode 1, and Create New Object Instance
  mode 0 with flag 0x8 (#244); an off-lot model matrix stands at height
  0 (0x45ee1d), a route whose stack object is lost fails (0x45ae8d), a
  route's end cancels the asked person's running action (0x45d617), and
  Create New Object Instance mode 3 (0x44e34c) (#251). At tick 17707 the
  neighbor controller offers a baby for adoption (a dialog of kind 1).
  The whole-day test answers No, so strict boots of the day use
  `--answers 3,3`. A reset person's playing clip is now removed at once (0x586b63,
  #263), so the replay passes 16112; Generic Sims Call routine 6's family-removal effects are ported (its
  Escape-key side effect in the original is unverified), and Remove
  Object Instance saves a removed person into its word-31 record
  (#273). #304
  (`docs/decisions/20261120-a-step-runs-both-ways-while-a-refresh-is-pending.md`)
  takes the fitted-frame replay past 24716 and through the full 43,200
  updates (running primitives both ways while an animator refresh is
  pending, porting dialog portrait builds at snapshot format 31, and
  adding `--view-centre`): CRT matches at every update through 43,200
  and the lot stream matches through 36,717 (with ±1-update frame-drift
  shifts at 11 later updates, matching again at 43,200). #310 closes
  the `globals[16]` speed divergence at updates 39,610–40,494
  (`0x10c`), and #317 fixes Find Location For mode 5's swapped axes,
  asserting `obj 37`'s wander target `[648, 312, 1]` at fitted replay
  update 41,446 (matching the recording's update 41,445) and moving the
  default-frames 43,200 pin to `c3b7a6b9`. Batch 26, #513: under the
  frames the frame-watched recording shows the original drew, the lot and
  C runtime streams match at every update from 1 to 44,200, with no
  simulation change. The five late lot-stream misses each came exactly
  one update early because of the fitted schedule's frame phase (14
  where the original drew at 25, from 28,315 to 39,595); 41,445 and
  41,893 are where the original's two runs differ, and the port follows
  the frame-watched one. A full-state comparison at the
  938 saved updates, with the day audit's masking, differs from 28,400
  to 44,200 only in the global stream (taken to be the censor mosaic)
  and at a mid-update dialog save at 40,495. Open for the early-day
  audit (no stream effect): object 21's `data[50]` (5,268 to 18,200,
  intermittent); global 11 at 12,986, 18,007 and 19,194; uninitialised
  locals at 368/400 and 19,400 to 19,436; the idle-speed switch (ours
  at 28,195, the original's between 28,200 and 28,317); and person word
  37, which the port marks unknown. Why the original's other run
  differs at 41,445 and 41,893 is not established; paint timing (an
  out-of-update animator refresh at 40,330) is a hypothesis, not proven.
  The screen-centre pick and the no-tile portrait branch were ported in
  #330.
  `placement::on_lot` still uses a
  fixed 64-tile bound where the original tests the lot's size
  (0x422632). Also open: the
  Newbies in strict mode from tick 4052; the Pleasants and the Roomies
  beyond their first 1,000 updates when longer track 2 recordings are
  available. Known gap: the lot statistics' sums, architecture
  prices (0x47b006) included, are ported in the interface (#271), but
  the simulation does not store them as the original does:
  `architecture_value` at the day's turn, and both values on entering
  Live mode (0x4cea9e → 0x416534), using `Values::read`'s sums. Also
  from #271: the `sims-vm` linker keys `STR#` and `OBJD` by ID alone
  (the original by ID plus high byte 0, 0x41bab1), and its
  `group_master` lacks the word-16 registration filter (0x43baba); the
  install has one such master.
- Of the base neighborhood's houses only the Goths' and the Newbies'
  (`House07.iff`) hold a family. Strict mode on the Newbie house runs to
  tick 4052; a route that gives up on a slot it may end near runs the
  Route failure feedback tree (tick 1473). Against the recording of the house (updates 0 to 1000, #223), every
  update's random streams, scheduler
  cursor, action serial, globals and objects, and each object's data,
  temps, attributes, frames and person data match, except the words the
  original left from memory it never set (person word 37, locals on half
  a pointer) and global 12 at updates 1 and 3 (the interface's tutorial
  wait). At tick 1803 object 290 makes two neighbors' people off the lot
  (Create New Object Instance mode 6, flag 0x4), unverified past update
  1000. The frame drawn after tick 4053 finds person 142's skin waiting
  for its update (0x590d26), which is not ported (person 140 before #258; unverified, since it is past the recording).
- Before #208's animator restore, the Pleasants (`House06.iff` as the
  original saved it after moving them in, with the Traveling Salesman on
  the lot) loaded to the state the first tick starts from: the end of
  the household selection works out again who is a visitor, and reading
  the people raises the action serial. That load equals the capture's
  but for one person's data word 50 and last result, which something in
  the original's load sets and which is not found yet. The load now
  restores a reset person's animator and the pose its saved layers left
  in the skin (0x5918ba, #208). No Pleasant's type changed since the
  save, so the load resets none of them, and their animators keep what
  the restore read: clips playing on from their saved phase, saved
  routing states and route contexts. The load makes the route contexts
  the save counts (0x460443), and a route's first run pops one that
  names no object and starts again (0x45ae71, #217). A person the load
  does not reset plays on from its saved layers (0x5918ba, #221), and
  the Pleasants match the capture through 1000 updates, apart from the
  recorded differences. Next: the timed events a restored layer reaches
  at the load's skin update, and a base layer with timed events.
  **Unverified:** the restored target point's height differs from the
  capture's in the last place (0x4187338d here, 0x4187338e there);
  nothing reads it before the next measurement writes it. A route
  started again from a loaded context: no capture reaches one. The load
  tree that sets person 243's word 50 and last result is still not
  found.
- The houses of UserData2 to 8 get past the neighborhood: the reload
  makes the records their template files lack. The version-63 houses
  read their arrays whole (Arry 11, 12, 111 and 112). Their floor
  and wall maps are renumbered through the game's pattern catalogs
  (`sims_content::Surfaces`, `World::renumber_surfaces`). UserData2's
  house 9 runs to tick 1021, with Snap (#214), the clash test (#215) and
  the pool's clip names for a person in a pool (0x59db44, #213). At tick
  1022 person 195 stops at the end of its path in the pool (0x58e83b;
  the walk's flag +0x290, 0x58edec and 0x58ef8e, is not kept). The houses
  with no family stop at the household selection. The community lots
  (UserData's houses 40 to 48) stop at load step 8 on the bare lot's
  room map: object 44's tree 0x1002 places object 45 with Find Location
  For mode 5 (#218), before `World::rebuild_rooms`. Four types grow
  their attribute arrays to the saved count (0x4342ae). Two objects that
  are not solid share a tile unless both stand against the same wall
  (0x433a7f). The templates' `Patch` families are not imported (see
  `docs/decisions/`). The walk tests person word 64 as it was when the
  animator's tick began (0x58dcaf, #237). This finishes the remaining
  work from #188, which closed as superseded by #233. The pool
  stop-under-way clip (state 7, clip 0x13, 0x58f010) is ported (#485).
  The walk's `+0x290` flag (set at 0x58edec, read at 0x58ef8e) remains
  open: `walking` stands in for it, with a trap for pets at 0x58ef8e. A
  track 2 House09 recording may show word 64 changing during placement
  in a walk. Next: the bare lot's room map at load step 8 needs evidence from the original (a harness trace or a recording of a
  community lot), and whether those lots are resized is unknown.
  **Unverified:** no capture covers house 9 yet; a person in a pool;
  the clash itself (error 0x16):
  no object yet has wall rules that let both sides be other than none
  outside a container.

## Met goal: a headless lot boot that matches the original

Met 2026-11-15 (#129). `sims boot <install> <house> --ticks N` loads a
base-game house, runs its setup scripts and N ticks with no window, and
prints a state hash that is the same on every run and on both CI
platforms. For the Goth house, our state after every one of ticks 1 to
608 equals the fourth capture of the original (full state after every
update), and after every one of ticks 600 to 1000 the fifth, in
everything compared, but for the last place of one head field that
nothing reads (see "Ticks 334 to 366").

How it was reached:

1. **Install detection and content lookup**: `sims install` detects a
   Complete Collection install and builds the object catalog.
2. **Lot loading**: a house file reads into `World`, with a state hash
   and REDB snapshots that survive a round trip bit for bit.
3. **The interpreter**: the load's 22 steps, then the ticks, run the
   original's trees. Unported paths fail loudly and name themselves.
4. **The comparison harness** (`tools/harness/`): the original under Wine
   in a QEMU guest, stopped at every lot update, saving the state at the
   entry of the first tick and after chosen updates, with write
   watchpoints (`--watch`) and memory images. The captures are private.
   Five runs of the Goth house were recorded; the first covered 1000 lot
   updates, tick counts 88445 to 89444. The first does not choose in
   tick 233 and the other four do; we follow those
   (`docs/decisions/`). With the install's own UserData, the C
   runtime's random stream and all 463 neighborhood records match too.
   The original first draws from the C runtime's stream in tick 6, 1,466
   times, when it makes a person; ours draws the same.
5. **Matching**: the sections below record, load step by load step and
   tick range by tick range, what each needed and what was found.

### Load sequence

What the original does between opening a house file and running the first
tick, in order, and how much of each step `sims boot` does. The met goal
needed every step: a step skipped or run out of order
changes the state the first tick sees.

The order and the addresses come from the old prototype's research on the
1.91 executable. Each step was checked there on its own, against the
original's code run in isolation. Steps 1 to 6 and 8 to 22 are also
checked against captures of the running original (see each step), and
three results of step 7 are (see step 7). Steps 16 to 22 were first read
off a trace of the running original and then from the original's code.

The original does not build a lot for a house. It keeps one lot for as long
as it runs and loads each house into it. So a load starts from whatever
that lot holds: at least the two indicator objects, which every load
creates (in step 13 when the first object comes back onto the lot, or
else in step 14 or 16). `sims boot` has no earlier load, so it starts
from an empty lot (`World::empty`) and creates the two indicators on it.
That starting lot is **unverified**; see the decision log.

| # | Step | Original | Status |
|---|------|----------|--------|
| 1 | Read the house's simulator state into the lot the game is holding, and its model's usage counts | `0x46cfb3`, `0x416568` | Done (`World::read_simulator`, `World::read_house_model`) |
| 2 | Set the globals the running game supplies | `0x46cdc6`, `0x46cfb3`, `0x415eff` | Done (`World::apply_context`) |
| 3 | Resize the held lot, which creates the lot-wide controllers | `0x415e20`, `0x442b9f` | Done for a bare lot that shrinks (`Interpreter::resize`) |
| 4 | Clear the family global | `0x415eff` | Done (`World::clear_family`) |
| 5 | Clear the lot: remove every object on it | `0x44279a`, `0x445f84`, `0x44123f`, `0x440eeb` | Done for objects that are off the lot (`Interpreter::clear`) |
| 6a | Read the house's lot arrays | `0x478599` | Done for house versions 53 to 62 (`World::read_arrays`) |
| 6b | Renumber the saved floor and wall IDs | `0x4a0e3b`, `0x4c5d35` | Done but for a pattern matched by colour (0x4a0bbd) (`World::renumber_surfaces`, `sims_content::Surfaces`) |
| 6c, 7 | Read the house's type table, marking the object types whose scripts changed since the save | `0x43dd76`, `0x43a516` | Done (`Interpreter::read_types`) |
| 6d | Clear the lot again | `0x445f84`, `0x44279a` | Done (step 5) |
| 6e | Construct the house's objects on the cleared lot and read their saved fields | `0x449c5e`, `0x43fe0a` | Done (`Interpreter::read_objects`); a person's graphics only as far as they draw random numbers |
| 8 | Reconcile the lot-wide controllers among the saved objects | `0x43fc02`, `0x442b9f` | Done (`Interpreter::reconcile_controllers`); removing a duplicate only if it is off the lot and no person refers to it |
| 9 | Repair the ground level's object grid | `0x443cb3` | Done (`World::repair_grid`) |
| 9a | Work out the lot's rooms from its walls | `0x479d9a` | Done (`World::rebuild_rooms`); not two crossing diagonal walls in one tile |
| 10 | Give every object its room and ask its function 7 | `0x442659`, `0x433bc5` | Done (`Interpreter::assign_rooms`); a person's room is not told it is occupied |
| 10a | Count the rooms: size, objects, light and score. Twice, with every room marked in between | `0x466c3c`, `0x467bb1`, `0x467e05`, `0x467980`, `0x466ba3`, `0x467094` | Done (`Interpreter::update_rooms`, `World::mark_all_rooms`, `Interpreter::update_pending_rooms`); an indoor room that is dark, has no lights and has people in it fails |
| 11 | Discard pending removals | `0x428679` | Done (`World::discard_removals`) |
| 12 | Select the household | `0x428041`, `0x46d8dc` | Done (`World::select_family`) |
| 13 | Visit every object in registration order | `0x43fc94`, `0x431e2e`, `0x459bf6` | Done (`Interpreter::visit_objects`); a person only if it is doing nothing. On the Goth house all 382 visits run |
| 14 | Create the indicator objects unless the lot has them | `0x445e4a` | Done (`Interpreter::ensure_indicators`) |
| 15 | Finish the household selection: delete people who do not belong, work out the visitors, update the lighting | `0x428041`, `0x42a2b4`, `0x4c4648` | Done for a lot whose people are all members of the household, where it changes nothing (`World::finish_selection`); the lighting is not modeled |
| 16 | Announce the loaded house: with no Sim selected, ask for the indicators again and clear global 3 | `0x428652`, `0x44302e`, `0x445e4a`, `0x46d2c2` | Done (`Interpreter::announce_house`) |
| 17 | Set the funds again | `0x4f1ae9`, `0x46d8dc` | Done (`Interpreter::select_resident`) |
| 18 | Select the family's first member: the Sim's selected mark, the first indicator into the Sim's slot, global 3 | `0x4e97dc`, `0x4e989b`, `0x445449`, `0x44664c` | Done for a lot where nobody is selected and the Sim has no date (`Interpreter::select_resident`) |
| 19 | Go to live mode: every room waits to be counted, the lot's statistics set global 37, then global 19 becomes 0 | `0x4cea5d`, `0x416534`, `0x416085`, `0x4ce44f` | Done (`Interpreter::go_live`); of the statistics only globals 23 and 37 |
| 20 | Count the family's friends | `0x4cfcdb`, `0x427219`, `0x427bd7` | Done (`Interpreter::before_frame`, `World::family_friends`); an empty lot counts nothing (unverified) |
| 21 | Count the rooms that wait | `0x467094`, `0x466c3c` | Done (`Interpreter::before_frame`) |
| 22 | The interface's wait check clears global 12 | `0x4764fe` | Done (`Interpreter::before_frame`) |

`sims boot` runs the steps in order and stops at the first thing that
cannot be done, so it never prints the hash of a state the original could
not be in. Steps 16 to 22 are driven by the original's interface, not by
its loader; what is ported is what they do to the simulation's state. The
first tick (`0x46d345`) comes after them.

#### The steps

**1. Simulator state.** The clock, the 32 or 64 saved globals, the
scheduler cursor, both game random streams and the budget replace the held
lot's. The objects on the lot, its size and the C runtime's random stream
are not in the house file and stay.

**2. Globals.** The simulator zeroes all 64 globals, then overlays the 32 or
64 saved words. It then sets the fields that belong to the running game:
global 15 (mode), 25 (kept from before the load), 29 (always 30), 30 (free
will), 20 (installed expansions) and 33 (hardware performance class). The
speed in global 16 is clamped to 0..1000 and copied to global 18 unless
that is negative. Global 32 (budget mode) is cleared. The saved family in
global 9 stays for now.

**3. Resize.** The house asks for a lot size in global 23, where 0 means
the full 64 tiles. If the held lot has another size, it is resized. The
resize rebuilds the lot's rooms, which writes the lot's indoor area to
global 27, and the object registry answers the rebuild by creating every
lot-wide controller the lot lacks. A lot that already has the size skips
all of this.

A lot-wide controller is an object definition of type 7 or 12 with a
nonzero global word. The original walks the whole catalog, in catalog
order, and makes each missing one through the ordinary object factory:
construct, register at the head of the registration list, stamp with the
lot's date, reset, install Main, run Init, give the object its first turn.
Each new object takes the lowest unused ID. The Complete Collection has 141
such definitions, and our catalog lists them in the order the original
creates them.

These controllers do not last. They run their Init and first turn on a lot
that holds only the two indicators, draw from the global random stream and
write globals and type attributes, and step 5 then removes them. What they
leave behind is what matters to the first tick.

For the Goth house this step is checked against a capture of the original
taken when the resize returns: the lot shrinks from 64 to 52 tiles, and all
141 controllers match the capture field for field, as do the globals, both
game random streams, the registration order and the two controllers
waiting for removal. The gated test
`the_goth_house_resize_creates_the_controllers` pins our state and says
what was compared.

Only this case is ported: a bare lot, shrinking, with every object off the
lot. Growing a lot, a lot with walls or floors, and objects standing on the
lot all fail with an error that says so. The bare lot's rooms are not
built: the lot has no rooms until step 9a works them out. In the trace the
bare lot has two, one for each level.

**4. Family.** Global 9 is cleared. It is set again in step 12.

**5. Clear.** Every object on the held lot is removed: first the two
indicators (`0x445f84`), then whatever heads the registration list until
the list is empty, which takes the controllers step 3 made. The list is
read again after each removal.

Removing an object (`0x44123f`) has two parts. The object leaves the lot
(`0x433125`). Then the registry deletes it (`0x440eeb`): it gives up the
ownership of interface events, every person drops their references to it,
it resets one last time, the objects it holds are removed, and it is
unlinked from the registration list and from its type's instance list. The
last reset (`0x431fbe`) runs the object's Reset tree if it has one, on top
of whatever its thread holds, and then restarts its thread at Main. An
object without a Reset tree just leaves the lot.

The IDs queued for removal stay queued until step 11, though their objects
are gone: the queue holds bare IDs, and whoever drains it skips an ID that
names no object. A type's instance list stays, empty. The clock, the lot's
size, the globals and the random streams do not change, unless a Reset
tree changes them.

For the Goth house this step is checked against a capture of the original
taken when the clear returns. Eighteen of the 141 controllers have a Reset
tree, and all run. Afterwards the lot has no objects, and the tick, the
size, the 64 globals, both game random streams, the two queued IDs, the
instance list and the indicator references all match the capture. The
gated test `the_goth_house_clear_removes_every_object` pins our state and
says what was compared.

Only this case is ported: an object that is off the lot, one tile, not a
person, holding nothing and held by nothing, with no callback for leaving
the lot, and that no person on the lot refers to (see step 8). Anything
else fails with an error that says so. The interface, the objects' graphics and the lot's rooms are not
modeled.

**6. House contents.** The original reads the rest of the house in five
parts, in this order. The order comes from the old prototype's reading of
the original's code between two captured moments of the Goth load: the end
of step 5 and the start of the object read.

*6a. Lot arrays.* Fourteen arrays replace the lot's: IDs 0, 4, 1, 2, 3, 8,
101, 102, 103, 108, 6, 7, 9 and 10, asked for in that order. Arrays 9 and
10 may be absent. A house of version 53 to 62 saves a floor cell as one
byte and a wall cell as 8. The lot holds a floor as a 16-bit ID and a wall
as 14 bytes, and the original widens the saved cells into the lot's own
arrays, for the cells inside the lot's size only. Other house versions
are not ported.

*6b. Floors and walls.* A saved floor or wall names a pattern beyond the
built-in ones by an ID that belongs to the save, and the house lists in
two maps which pattern file each ID means. The original maps the saved IDs
to the IDs of the patterns it has loaded and rewrites the cells inside the
lot's size. Only a house whose maps are empty is ported. There a floor ID
the map should have listed becomes 65535. A wall cell that would change
fails, because the original writes walls through a service that also
updates the neighbouring cells. A map with entries fails too: resolving
them needs the game's loaded patterns.

For the Goth house 6a and 6b are checked against a capture of the
original taken after both. The house's maps are empty and none of its
cells holds an ID the renumbering covers, so 6b changes nothing. Inside
the lot's 52 tiles the capture's terrain heights, floors, walls, object
grid, flags, pool and water equal ours. The capture does not hold arrays
4, 6 and 7, which are **unverified**. It does not hold the cells outside
the 52 tiles either. Those were compared later with the memory a trace
holds at the start of step 10: every such cell it holds equals ours, which
is all of them for the walls, the flags, the ground level's object grid,
the pool and the water. That comparison found one thing wrong. The ground
level's wall cells outside the lot's size are not zero in the original.
They hold a bare lot's cell (no segments, flags 0x0f, both styles 1),
which the held lot had before the load. A lot here has no arrays before
the load, so `World::read_arrays` now puts that cell there.
The gated test `the_goth_house_arrays_are_read_and_nothing_is_renumbered`
pins our arrays and says what was compared.

*6c. Type table.* See step 7, which the original does in the same pass.

*6d. Second clear.* The original clears the lot again. In a load from the
neighborhood the lot is already empty, so nothing happens.

*6e. Objects.* The original first constructs every object the file lists,
as the factory would, and registers each under its saved ID at the end of
the registration list, in the file's order. Then it reads each object's
saved fields into what the constructor made. What the constructor leaves
shows afterwards:

- An object has as many attributes as its definition asks for, never
  fewer than 8. The saved ones fill the front.
- It has a slot for its tile and one for each object it can hold. A
  person has five more. A save with fewer slots does not shrink that.
- A tile of a multi-tile object joins its lead tile's list, in the file's
  order.
- A person's constructor reads the file of its skeleton if the game has
  not read it yet, builds the skeleton, and attaches the person to its
  neighborhood record. If the record gives it no interests, it makes
  default interests and personality. All of that draws from the C
  runtime's random stream. The saved person data then replaces the
  defaults, so only the draws remain.

For the Goth house this step is checked against a capture of the original
taken when the object read returns. All 245 objects match the capture in
every field it holds, except one frame's tree ID on one object, which has
a bit set in the capture that the save does not have; the cause is not
known. The registration order, the globals, both game random streams and
the multi-tile links match too. The three people's constructors draw as
many random numbers as in the original: with the stream's state copied
from the capture's start of the load, it ends in the capture's state. The
gated test `the_goth_house_objects_are_constructed_and_read` pins our
state and says what was and was not compared.

Not ported, and failing with an error that says so: an object with
graphics of its own (definition byte `0xcc` bit 0), a person with no
neighborhood record, a skeleton that two files define, and saved
attributes beyond what the constructor allocates. A person's graphics,
animations and queue bookkeeping are not modeled beyond the random draws.

**7. Changed types.** As it reads each record of the type table, the
original compares the saved Init signature with the linked script's, and
if they are equal the Main signatures too. A type that differs is flagged
on its definition, and step 13 resets its objects. The flag belongs to the
running game: a type the table does not list keeps the flag an earlier
load gave it. The table itself, saved type ID to GUID, is rebuilt from the
definitions that a record named. In the Goth house 77 of 113 types are
flagged. A capture confirms three of them, the Goths' own types: the
original worked out an Init signature of 20 for each, as we do, flagged
them, and never worked out their Main signature. The other 110 are
**unverified**.

**8. Controllers again.** The same reconciliation as in step 3, now among
the saved objects. The original lists the objects whose definition has a
nonzero global word, in registration order, once. Then for each controller
definition, in catalog order, it keeps the first listed instance, removes
each later one at once (as step 5 removes an object), and creates the
controller through the factory if the list has none. A controller created
here runs its Init and first turn on a lot that holds the saved objects
and people.

For the Goth house this step and the next are checked against a capture
of the original taken when the function that does both returns. The house
saved 4 of the 141 controllers and no duplicate, so 137 are created. They
take the lowest unused IDs: the four gaps the house left, then 247 and up.
All 382 objects match the capture field for field, with the one exception
step 6e already had (a frame's tree ID on object 19). So do the
registration order, the globals, both game random streams and the removal
queue. No saved object changes, in the capture or here. The gated test
`the_goth_house_controllers_are_reconciled_and_the_grid_is_checked` pins
our state and says what was and was not compared.

Two of the new controllers ask to be removed, as two did in step 3. The
queue then holds four IDs: 42 and 44 from step 3, and 278 and 280. The
first two now name saved objects, which nobody asked to remove. Step 11
discards the queue before anything acts on it.

Removing a duplicate is ported for an object that is off the lot and that
no person refers to. A person refers to an object when it is using it, or
when its running, last or a queued action targets it or shows its icon.
The original tells every person about a deleted object, and a person that
does not refer to it changes nothing. A person that does must cancel
actions and unwind its thread; that is not ported and fails with an error
that names the person. No capture shows a duplicate being removed, so
that path is **unverified** against the running game.

**9. Grid repair.** The object grid of a level holds, for each tile, the
ID of the first object standing on it. The original walks the ground
level's grid inside the lot's size and clears every cell whose ID is
negative, names no object, or names an object that is not on that tile on
level 1. It does not look at the upper level or at cells outside the
size. Then it walks the objects and logs what it finds wrong with their
containers and tiles; that pass changes nothing and is not ported.

In the Goth house nothing is cleared, here and in the capture. The saved
grid does name eight objects that are elsewhere, all in cells outside the
lot's 52 tiles, which stay as they are. So no capture shows a cell being
cleared: that is **unverified** against the running game.

An earlier version of this table had "restore placement links" in this
step. The original does nothing of the kind here: the function that runs
steps 8 and 9 ends after the grid repair. The links are the grid and each
object's slots (slot 0 names the next object on its tile, the others the
objects it holds), and the object read of step 6e already filled them. A
controller created in step 8 has empty slots. The capture agrees for the
objects whose slots it holds.

**9a. Rooms.** The original works the lot's rooms out from its walls
whenever its architecture may have changed. In a load that is here: after
the objects are read and the controllers reconciled, the loader announces
that the lot changed, and the lot answers by rebuilding its rooms.

A room is a set of tiles that connect without crossing a wall. The tiles
inside the lot's size are scanned column by column, and a tile no room has
taken starts a new room, which spreads to its neighbours depth first. Only
the wall bits count, not the wall styles, so a fence divides rooms. A
diagonal wall cuts its tile into two triangles that may be in two rooms;
the map then marks the tile as split (-5). Upstairs a floor and a hole are
different rooms, and on the ground the edge of a pool divides rooms. The
ground level's rooms are numbered from 0 and the upper level's from 1024.
Each room keeps the list of its tiles in the order it reached them, and a
tile reached again while it waits is listed again. The original counts
with that list, repeats included, so it is kept as it is.

The same function rebuilds the tile flags. Every cell keeps only bits 8
and 0x20. A flood from the lot's corner marks the tiles outside every
enclosure; a wall of a fence style does not stop it. Then each level tile
inside the lot's border is marked as one that can be built on, upstairs
only where something below supports it. A room is outdoors if its first
whole tile is outside every enclosure. A room made only of triangles is
outdoors if it lists exactly one tile.

For the Goth house the result is checked against the trace at the entry of
step 10: 11 rooms where the bare lot had 2, with the same IDs and the same
number of listed tiles; the same listed tiles in the same order for the 8
rooms whose tile memory the trace holds; the same room for every tile of
the upper level in the 32 columns the trace holds; the same number of
split tiles (7); and the same tile flags in every cell of both levels. The
room of every tile of both levels was compared with the trace's memory at
the end of the load and was equal. Whether each room is outdoors was
compared at the entry of step 11, by when the original has worked it out
for all 11. An empty lot of 52 tiles partitions here into two rooms that
list 5,307 tiles each, as the trace's two rooms before the rebuild do.

Not ported, and failing with an error that says so: two diagonal walls
crossing in one tile, a wall that its neighbour does not mirror, an
enclosing diagonal wall on the border of the arrays, and more than 1,024
rooms on a level. Not modeled: two booleans about the upper level, the
roofs, and the redrawing.

**10. Rooms of objects.** When the rooms have been rebuilt, the object
registry runs two passes over the registration list. The first puts an
object whose level is 0 on level 1 and writes the room it stands in into
its data word 29. The second runs each object's function 7 tree, as a
callback on top of the object's thread.

The room of an object is the room of its tile. A tile on the lot's
outermost ring, or off the lot, is no room (-5). On a split tile the
original does not look up the triangle the object is in. It takes the room
of the next tile over, on the object's side of the diagonal.

In the Goth house 62 objects have a function 7 tree: the doors and the
windows. Each asks whether the room on its far side is outdoors and sets
how much light it lets in. Reading that is the one thing these trees need
that earlier steps did not: what a script can read about a room (whether
it is outdoors, its level, its area).

Checked against the trace at the return of step 10. The trace asks
function 7 of all 382 objects in registration order, and touches the
thread of the same 62 objects, in the same order, as have a tree here. No
data word changes in the trace, and none here: every room worked out here
is the room the house saved. All 382 objects, the globals, the random
streams and the arrays are equal afterwards. None of the house's objects
stands on a split tile, so that rule is **unverified** against the running
game; it follows the old prototype, which compared it with the original's
code run alone.

Not modeled: the first pass also tells the room a person stands in that
it is occupied, which lights it.

**10a. Room count.** After step 10 and before step 11 the original
updates its rooms. The update (`0x466c3c`) takes each room that is marked
as not counted, in ID order:

1. It notes the light the room shows.
2. It zeroes the room's counts and clears its mark.
3. It counts each listed tile: two half tiles for a tile, or one for a
   tile with a diagonal wall in an indoor room; how many of them have a
   floor covering; and how many walls can take a covering and how many
   have one.
4. It counts each object standing on the tile, with everything it holds.
   An object is skipped if its data word 34 is not 0 or its room word is
   negative. A person counts as a person. A light source (flag 0x400 of
   data word 40) that stands on the lot adds its data word 51 to the
   room's window light if it is a window, and to its lamp light
   otherwise. Data word 7 is the object's impact on the room's score.
5. It works out the room's light and score. Outdoors the light is the
   daylight, by the time of day in global 4. Indoors it is the lamp light
   plus the window light, per tile of area, the window light scaled by
   the daylight. The score of an indoor room adds up five parts: covered
   walls, covered floor, impact, light and area.
6. If the light the room shows now differs from the one noted, the room
   is announced as changed (signal 0xf1), and the lot answers by marking
   it as not counted again.

Then the lot's indoor area goes to global 27, and the outdoor rooms'
scores are added up into the lot's outdoor score. Last, the levels that
were counted stop waiting, whatever step 6 marked. So a room whose light
changed stays marked, with nothing waiting to count it, until something
marks a room of its level.

In a load the original does this twice. The first update follows step 10
(signal 0xf0). Every room is new and has no light, so every room's light
changes and every room is marked again. Then the end of the house read
announces that the lighting changed (signal 0xdd), which marks every room
and both levels (`0x466ba3`), and counts whatever waits (`0x467094`).
That second count changes no light and leaves every room counted.

The original's FPU runs the score arithmetic with single precision: each
operation's result is rounded to 24 bits. The trace shows it. One room's
score there is the sum of its parts rounded after each addition, three
units in the last place away from the sum rounded once.

For the Goth house everything the update writes was compared with the
trace at the entry of step 11, for all 11 rooms: the twelve counts, the
lights and people, the score and the light bit for bit, the marks, the
waiting levels, the lot's outdoor sum and score, and global 27 (204). All
equal. The trace has no stop between the two updates, so the state after
the first is not compared.

Whether an indoor room is lit because someone is in it (`0x468802`) was
ported later (`World::note_occupant`, `Room::shown_light`): a person
tells its room as it enters and leaves, and an outdoor room and a pool
ignore that. Not modeled, being presentation: the lights the update places in a room, the
lighting of the tiles, and the redrawing. The constant the daylight is
multiplied by is 1.0 in the trace and is taken to be 1.0: **unverified**.
A lot with a pool is **unverified**: this house has none.

**11. Removals.** The queue of objects waiting to be removed is emptied.
The objects stay. In the trace the queue holds four IDs before and none
after, and nothing else it holds changes; the same is true here, and the
state before and after equals the trace's.

**12. Household.** Global 9 takes the family's ID, global 10 the house
number, and the family's money becomes the lot's funds, split across
globals 13 and 14. The family's ID is the ID of its record in the
neighborhood file, not the number inside the record: the Goths are family
5 and their record says 6. The family also becomes the one the game has
selected, which gives the lot its magic history.

Checked against the trace when the funds setter returns: global 9 goes
from 0 to 5, global 13 and the funds from 2,515 to 2,542, the selected
family's ID is 5 and its six magic words are zero, and everything else
compared in step 10 is unchanged and equal. The house saved its own number
in global 10, so the trace does not show that write. A lot with no family
and a family record older than version 9 are **unverified**.

**13. Object visits.** For each object, in registration order:

1. A person takes its persistent fields from the neighborhood record
   (`0x4258a3`).
2. Its position is restored (`0x433e50`): an object on level 0 goes to
   level 1, and the object and everything it holds get their position,
   footprint and room again.
3. A non-person runs its Load function (2). A function whose tree is
   missing is skipped.
4. If its type changed: every person drops references to it (`0x444306`),
   then it resets (`0x431fbe`). An object with a Reset function (3) runs
   it and restarts Main. One without is rebuilt: taken off the lot, its
   storage reset (`0x431be1`), Init and a first turn run, and put back. A
   person has its own reset (`0x45e791`).
5. If its type changed, it runs Init.
6. Its scheduler flags are refreshed from data word 60 and its
   interaction table.
7. A person updates its cached room and reloads its motive curves.

*A person's fields.* The neighborhood file keeps a record for each person
with 256 person data words. The record's ID goes into the person's data
word 31. Then the words the record keeps for the person are copied from
it: 29 words for a record of revision 1 and more for each later revision,
48 at revision 10. They are the person's lasting traits: personality,
interests, skills, age, skin, gender, family, career. The record is the
first of the person's type.

*A person's reset*, for a person that is doing nothing:

1. Person data word 30 is cleared.
2. The appearance is reloaded from the body strings of the person's type:
   person data words 22 and 23 are cleared, and the gender (65), the age
   (58) and the skin tone (60) are read again.
3. The thread restarts at Main. Then the Reset function runs on top of
   it. (An object runs Reset first and restarts afterwards.)
4. Person data words 0, 40 and 59 and data words 34 and 9 are cleared,
   with the motive changes an action left running and person data words
   33, 71, 72 and 73.
5. Each queued action is dropped, and its target is asked function 4.

A person that is using an object, has a running action with a target, is
in the middle of a route, is inside another object or off the lot, or
has data word 73 set fails: the original does more for each, and none was
seen.

*The cached room and the motive curves* are not kept. The cached room
drives the room's lighting, which is not modeled. The curves turn a
motive's level into its share of the mood; nothing reads them until a
person's motives are updated in a tick. `curve_table` says which string
table they come from: the one the person's definition names, or the
global table 501 for an adult and 503 for a child.

Lot time does not advance, and no object's saved Main runs, during any of
this. The next object is read from the list after each visit, so an object
a visit creates, which goes to the head of the list, is not visited.

A visit that cannot be made fails, and `Interpreter::visit_objects` then
stops with the lot as the visit before left it. What the visits needed:

- *Taking an object off its tile and putting it back* (`0x433125`,
  `0x433340`; `placement.rs`). The lot keeps, for each tile, the first
  object on it (the object grid); each object's slot 0 names the next
  object on its tile and its other slots the objects it holds; and data
  words 26 and 14 name the object and slot that link to it. An object
  taken off is asked function 10 first, and the object behind it takes its
  place. An object put on a tile goes in front of whatever is there, and
  is then asked function 9, and function 6 if the walls around it are not
  what its data word 5 says. Whatever it sits in is asked function 9 too,
  and a seat beside the tile sets a flag on everything standing there. A
  multi-tile object moves as a group: all its tiles are asked function
  10, all leave; all are placed, all are asked function 9.
- *The lot's indicators.* When an object comes onto the lot from outside
  and the lot has no indicators, the original's interface creates them
  (`0x44752e`, `0x445e4a`). In a load that is the first rebuilt object
  that stands on the lot: visit 140 in the Goth house. Step 14 then finds
  them made.
- *The frame storage* (`World::frame_storage`). The original keeps a
  thread's frames in one block and never clears it, and a new frame's
  locals start as whatever an earlier frame left there. A Main tree
  restarted by a reset shows it: in the trace, object 12's new Main has
  one local that holds 280, the tree ID of the frame that used to lie
  there. A run of a callback writes an eight-word mark above the top
  frame first. A local that lands on half of a pointer cannot be read
  until it is written.
- *Graphics draws.* An object with graphics of its own draws 32 numbers
  from the C runtime's random stream when the factory makes it. The
  indicators are such objects. The two on the starting lot account for
  the stream's state at the start of the traced load: the initial state
  advanced by 64 draws. So the stream now equals the trace's at every
  stop of steps 3 to 13 without anything copied from the trace.
- *Primitives.* Notify Stack Object out of Idle, Relationship and Old
  Relationship (rows kept on the lot's objects), Create New Object
  Instance (off the lot), Run Tree By Name (pushed on the running
  thread), Set To Next modes 8 and 9 (the objects on a tile, and beside
  one), Refresh modes 1 and 2 (mark a room as not counted), and Generic
  Sims Call 10, 11 (the list of fires) and 43 (the family's magic
  history).

What the trace of the Goth load shows of this step:

- 382 visits. Function 2 is asked of the 379 objects that are not people.
  For 198 objects it is the only function asked. The three people are
  visits 202 to 204, and each is asked functions 3 and 0.
- 184 objects have a changed type. The 3 people and 23 others have a
  Reset tree. The other 158 are rebuilt; 148 of them stand on the lot and
  120 are tiles of a group.
- Two objects are created by a script (385 and 386), besides the two
  indicators (383 and 384). Seven controllers ask to be removed.
- When the step returns, 8 of the 11 rooms wait to be counted again.

Checked against the trace for all 382 visits. The trace has a full state
at the step's entry, in the middle of visit 140 where the indicators are
created, and at the step's return, and for every visit each call of "run
this object's function" (`0x422d46`). Equal: the object and the calls of
every one of the 382 visits, in order (1,781 calls); the whole state in
the middle of visit 140 and when the indicators' creation returns; and
the whole state at the step's return. That last one is all 386 objects
field for field, the three people's data, motives and actions, the 64
globals, the three random streams, the funds, the removal queue, the
registration order, the instance lists, the rooms waiting to be counted
and the lot arrays with the object grids. It is the first check of
everything that is not an object field after visit 140.

What the trace shows of a person's visit: words 46 to 55 of each person's
data change to the record's values, the thread is one new Main frame, the
last result is true, and the Reset and Init trees set seven motives. All
equal here, the motives bit for bit. Everything else the visit writes already holds
the value written in this house, so the trace shows it unchanged. See the
decision log.

One difference seen since step 6e is settled as harmless. Object 19's
second frame has tree ID 0x8118 in the trace and 0x118 here until its
visit, number 206. The visit makes the same calls here as in the trace
and replaces the thread, and afterwards the object is equal in every
field. What sets the bit is still not known.

**14. Indicators.** Two indicator objects are created through the factory
and hidden, unless the lot has them already. In the trace of the Goth
load the function is entered once more after the last visit and creates
nothing: the indicators were made in step 13. The state at its return and
at the return of step 13's function equals ours.

**15. The end of the household selection.** The function that selected
the household in step 12 (`0x428041`) goes on after the visits:

1. It deletes each person that belongs to no family and is on another
   lot's list.
2. In some game modes it creates a tutorial controller object (GUID
   `0xC3249A1D`) if global 26 is not 0.
3. If the family's record asks for it (flag 4), it resets the budget, the
   statistics, the globals and the lot.
4. It works out again which people are visitors (`0x42a2b4`).
5. It deletes each person that lived here before the visits and is now a
   visitor.
6. It updates the lot's lighting (`0x4c4648`).

None of 1 to 5 is ported. `World::finish_selection` fails if any of them
could do something: a person whose family is not the selected one or who
is marked as a visitor, global 26 set, or a family record with flag 4.
Otherwise it changes nothing. The order and the conditions are the old
prototype's, which compared them with the original's code run alone. In
the trace of the Goth load nothing we compare changes between the return
of step 13 and the return of the lighting update. The lighting is not
modeled.

**16. The house is announced.** The loader tells the rest of the game
that a house is loaded (signal `0xf6`). The object registry answers
(`0x44302e`): if no Sim is selected, it asks for the indicators again and
announces that nobody is selected (signal `0xe4` with 0), which the
simulator answers by clearing global 3 (`0x46d2c2`). A house saves the
selected Sim's ID in global 3 but not the Sim's selected mark, so after a
load nobody is selected and global 3 is cleared. In the trace the
indicators exist already, and global 3 goes from the saved 21 to 0.

**17 and 18. Funds and selection.** After a residential house is loaded,
the game's interface (the end of `0x4f1ae9`) sets the lot's funds from the
family's money again, which changes nothing, and then selects a Sim. The
rule: if a Sim is selected and belongs to a family (person data word 61
is not 0), it stays. Otherwise the game selects the family's first member
(`0x4e97dc`): the first object of that member's type. Looking that up
makes the type's instance list. Whether the Sim may be selected depends
on the lot (`0x4e989b`): on a residential lot only a Sim that lives there
(person data word 32 is 0); on lots 21 to 30 any Sim whose word 32 is not
2; on a community lot or lots 40 to 49 a Sim of the selected family or
one whose word 32 is not 2.

Selecting a Sim (`0x445449`) sets the Sim's selected mark, moves the
indicators for it (`0x44664c`), and announces the selection, which writes
the Sim's ID to global 3. Moving the indicators: the first indicator is
taken off the lot, then put into the Sim's slot 1. An object that leaves
the lot is asked function 10, and the registry is told. The registry
takes an indicator that left off the lot once more (`0x447d2b`,
`0x4481eb`), so the indicator is asked function 10 twice. Put into the
slot, it is asked function 9, and so is the Sim.

In the trace: an instance list is made for the type of person 21, global
3 becomes 21, person 21 gets the mark, and indicator 383's data words 2,
3, 14 and 26 become 21, 1, 2 and 21, with the person's room and position.
The callbacks are 383:10, 383:10, 383:9 and 21:9. All equal here. The
second 383:10 was found by running the original's selection code on the
trace's memory in an emulator, which showed its caller.

Ported for a lot where nobody is selected yet. Deselecting a Sim fails,
and so does a Sim with a date (the second indicator marks the date) and a
Sim whose slot 1 holds something. Three things belong to the interface
and are taken as the trace shows them, **unverified** otherwise: every
family member is on the interface's list of portraits; a process-wide
switch that lets any Sim be selected is off; and a slot of a person takes
an indicator.

**19. Live mode.** The mode changes (`0x4cea5d`). The lot's part
(`0x416534`) marks every room as not counted and works out the lot's
statistics (`0x416085`). Then the interface writes the mode, 0, to global
19. The statistics pass sets global 37 from the categories of the lot's
objects (data word 59), one bit for each kind of object, and global 23
to the lot's size. It also writes global 22, the value of the lot's
objects and architecture, and two flags of the family's record.
`World::update_statistics` leaves those fields alone.
`sims_ui::house::Values::read` computes both sums (#271), and wiring
them into Live mode is open. The Goth trace already held the saved
values, so it did not show the writes. In
the trace the three rooms that were counted are marked, global 37 goes
from 0 to 1, and global 19 from 3 to 0.

**20. Friends.** The interface's family panel shows the selected
family's friend count, which works the count out again: every family's
count is out of date from the neighborhood's read. In the capture the
Goth family's count is 0 and up to date, and every other family's is
out of date, as ours are.

**21. Rooms.** Before it draws a frame the game counts the rooms that
wait (`0x467094`), as in step 10a. All 11 rooms are counted. The five
outdoor rooms end counted. The six indoor rooms end marked again: their
light changed. At step 10a they were fully lit through their windows;
step 13 reset the windows, which cleared the light each lets in, so now
they are dark or lit by lamps only. This is what the earlier version of
this file could not explain. In the trace every count, light and score of
all 11 rooms equals ours, and so do the marks.

**22. Wait check.** The interface's wait check (`0x4764fe`) writes what
it found to global 12: the control a tutorial is waiting for, or 0. With
no interface it is 0. In the trace global 12 goes from 2009 to 0.

Then the trace stops at the entry of the first tick (`0x46d345`). No
object's thread runs, the tick count stays at 88,444, and no random
stream moves in any of steps 14 to 22. Our state after step 22 equals the
trace's there: all 386 objects, the people, the globals, the three random
streams, the funds, the removal queue, the instance lists, the rooms and
the lot arrays.

### The first tick

`crates/sims-vm/src/tick.rs` runs ticks. Each piece below was read from
the original's code. "Matches" means compared with a capture of the
original and found equal.

**One lot update** (`0x46d345`, `Interpreter::lot_update`):

1. The game's random stream is swapped for the lot's (`0x46f447`,
   `0x46f44d`), the scheduler makes a pass over the objects (`0x46d553`),
   and the stream is swapped back.
2. If the pass was a full one, global 6 (seconds) goes up by 2 and the
   tick count by 1. At 60 seconds global 5 (minutes) goes up and signal
   0xdb is sent. At 60 minutes the hour turns (global 0). At 24 hours
   the day turns (0x46d3e9, #233) and the update sends signal 0xdc in
   place of 0xdb.
3. The registry's pass at the end of the update (`0x4412d1`,
   `Interpreter::end_of_update`). It is not only the removals, as this
   file said before. In order: the dialogs (a new one is shown, and a
   modal one is answered there and then; a finished one is destroyed);
   the game's special panels, which no ported primitive asks for; after a
   full pass, the queued removals, oldest first (`Interpreter::remove_now`
   for each, `0x44123f`); and a check that a Sim of the household is
   selected (selecting another, `0x445501`, is not ported and fails).
4. Signal 0xdb goes to the game's eight subscribers. Only the interface
   takes it (a sound on the hour), so it changes nothing here.
5. If the hour turned and the time of day changes with it (`0x46d525`),
   global 4 takes the new one and the lot marks every room for counting
   (signal 0xdd). See "Ticks 878 to 900".

**One scheduler pass** (`0x46d553`, `Interpreter::scheduler_pass`). The
pass is partial if global 17 is not 0, or globals 19 and 10 both are not.
It goes by object ID from the cursor (or 1) to the highest ID at the
start. An object without flag 1 is skipped, and in a partial pass so is
one without flag 2. A countdown above 0 is counted down by 1; otherwise
the object is ticked with the tick count. A tick that returns false
stops the pass with the cursor kept; no ported primitive makes one
return false, so that fails loudly.

**An object's tick** (`0x4521f7`, `Interpreter::tick_object`): its thread
runs until it yields, and data word 25 counts down. A thread that returns
from its outermost frame (error 0x3e9) or runs past the instruction limit
(error 0x44d) fails loudly; the original's error handler is not ported.

**A person's tick** (`0x45cc8c`, `Interpreter::tick_person`): the object's
tick; every 60 ticks a decay of the motives (`0x420fb6`, in single
precision, with the mood); the room the person was last seen in, and
motive 13 from that room's score; person word 27 counted up; the motive
changes of the running action (`0x45cdb3`). Every tenth tick an awake
household member is counted in the house's usage counts (`0x4165e3`,
`HouseUsage::sample`): the day's total, and the day's routing count if
the person is in the middle of a route. The counts come from the house
file's model (HOUS 1, `0x416568`). This file said before that the person
asks the lot something there; it does not. The capture does not hold the
counts, so they are **unverified**; nothing ported reads them.

**Dialog** (primitive 36, `primitives/dialog.rs`, `0x451552`): the first
time it makes a record and yields. The registry shows the record at the
end of the update and the player's answer goes into it. The next time the
primitive reads the answer: the first button is the true branch, the
second and third the false one. The player is `sims_vm::Player`; `sims
boot` answers a one-button dialog with its button and a dialog with a
choice from `--answers`, and fails if none is left.

**Compared with the original.** A second run of the original on the same
install and house (private) holds the state at the entry of its second
lot update, which is the state after its first tick, and the states after
ticks 2 to 5. Our state after tick 1 equals it in: the tick count, the
lot's and the game's random streams, the scheduler cursor, the funds, all
64 globals, the removal queue, the registration order, the set of objects
(the nine removed are the same), and for each of the 377 objects its
GUID, data words, temps, attributes, scheduler word, last result, frames,
relationships, slot count, position and two marks; for the three people
their person data, motives and previous motives bit for bit, actions,
queues and objects in use. The C runtime's random stream is 52 draws
further on in that run, before and after every tick it holds; nothing in
tick 1 draws from it here. The likely cause is that run's game before its
load, but that is unverified. Not compared: rooms, lot arrays, dialog
records and the persons' tick state, which that capture does not hold in a
form we read.

**The neighborhood's people** (`crates/sims-sim/src/neighbors.rs`). A
*record* is the original's 628-byte entry for one person of the
neighborhood: an ID, the GUID of the person's type, 256 words of person
data, and relationship rows. The game reads them from the neighborhood
file (NBRS, `0x42feb2`) and rebuilds the family word of each when the
neighborhood reloads (`0x424806`), before any lot loads; the inventories
come from the NGBH chunk (`0x4254f6`). `World::read_neighbors` does both.
A script names a record by its place in the list plus one (`0x4256f4`).
What reads and writes them: Set To Next modes 5 and 7 (`0x425b15`),
expression scope 32 (a record's person data, `0x4537e3`), Relationship
with flag 2 or between two people (`0x44d17c`), and Manage Inventory
operation 3 (`0x4552f8`). After tick 1 all 463 records and the
inventories equal the capture's, when ours reads the same neighborhood
file as the capture's game; the install's file differs from that one in
five records (see `docs/decisions/`). One registry byte that a
relationship write sets is 1 in the capture and 0 here; what sets it
during the original's load is not known.

**Tick 2.** Object 16, a person, runs a tree of the people's semi-global
file that goes over the neighborhood's people and their relationships.
It then waits for input (Idle For Input, `0x45db94`), measures distances
(Get Distance To, `0x451f27`) and reaches Animate Sim (`0x58950b`). That
primitive starts a clip in the person's animator and asks it, each run,
for its events and whether the clip is done. The animator's tick
(`0x58dc72`) runs its clock, moves its speed, places a standing person
and advances the clip; `crates/sims-sim/src/animator.rs` says what of it
is kept and what is left out as presentation. The capture shows object
16 at the same node, with the same arguments and locals, after ticks 2
to 5: the clip does not end in that time, and here it is still playing
too. After tick 1 and where tick 2 stops, the three people's animators
equal the capture's in every field its memory pages hold.

Later in tick 2, object 364 makes object 262 again and puts it near
another object with Find Location For (`0x44b3c8`,
`primitives/find_location.rs`). That searches the lot in a square spiral
for a free tile in the same room, then anywhere (`0x4347f0`), tests the
tile with the object's place test (`0x433311`, through `0x4329c1`,
`0x476f5a`, `0x4337f6` and `0x476dbc`; `placement/find.rs`), and puts
the object there. It draws no random numbers. Then object 15 asks a
two-button dialog, answered with the second button (3), as the capture's
events show. The state after tick 2 equals the capture's, object 15's
frames included, so the dialog comes in tick 2; this file said ticks 3
to 5 before.

### Ticks 2 to 5

In tick 3, people 18 and 21 start a 999 ms clip of 30 frames, and 35
objects are removed. The script names the clip "-Rstand"; the
animation library holds only "-rstand". The library's lookup
(`0x5a27f2`) compares bytes exactly, yet the capture shows the original
playing "-rstand", so somewhere the case is ignored. Where is not found.
`Animations::clip` now falls back to the one name that differs only in
case, and fails if there are two. Ticks 4 and 5 count down and run the
same four objects.

**Compared with the original.** After each of ticks 2 to 5 our state
equals the capture's at the return of the same lot update, in every
field listed for tick 1, floats bit for bit; also the people's animators
(every field we keep that the capture's memory pages hold) and, read
from the neighborhood file the capture's game read, all 463 records, the
inventories and the registry byte that differed after tick 1. Not equal:
the C runtime's random stream, still 52 draws further on in the capture;
neither side drew from it in these ticks. Read from the install's
neighborhood file, five records and one inventory differ, as after tick
1, because the two files differ there.

### Ticks 6 to 13

In tick 6 object 382 makes a new person of type 0x44A86A6C where the
pedestrian portal (object 6) stands: Create New Object Instance mode 8
with flag 0x20 (`0x44e0c8`). The person path of the factory (`0x440b2d`
from `0x440d63`, `Interpreter::create_person`) gives it the lowest unused
ID, 259; builds its skeleton, drawing from the C runtime's stream;
attaches it to its neighborhood record; runs its construction reset
(`0x4598e8`), which runs its Init twice and its first update once; and
sets its price and ready flag. Mode 8 then gives it the record's
interests and personality (`0x425930`), the stack object's facing whole,
and places it with the place test of a person (`0x4337f6`, `0x433975`).
From tick 7 the person runs its own scripts and sleeps.

**Compared with the original.** After each of ticks 6 to 13 our state
equals the 1000-tick capture's in every field listed for tick 1, the C
runtime's stream included, and the four people's animators.

### Ticks 14 to 33

In tick 14 person 259 runs a tree of object 51 with Run Tree By Name,
which starts its use of that object (`0x45e59b`, `Machine::count_use`):
an entry in its list of objects in use and one more in object 51's data
word 62. In that tree it reaches Go To Routing Slot (primitive 45,
`0x45abce`, `primitives/go_to_slot.rs`), which is now ported for that
route:

- The route context (`0x48163e`) is pushed on the person's contexts
  (person `+0xaf0`, `sims_sim::route`).
- The places the person could stand are found (`0x48235a`,
  `0x483414`, `routing/slot.rs`).
- The route is planned (`0x45c38e`, `0x4823fa`, `routing/planner.rs`):
  the obstacles of the room's objects, the room's own rectangles
  (`0x4818af`, `routing/rooms.rs`), and the search over free rectangles
  (`0x469b26` to `0x46a8e1`, `routing/regions.rs`, `routing/search.rs`).
  The path has 11 points.
- The animator starts the route (`0x589c85`) and the thread waits while
  it is under way.

The animator then follows the path (state 9, `0x58e4e0`), finds that
the first point ahead is half a turn behind it (`0x58eb29`) and turns on
the spot with the posture's half-turn clip (states 3 and 4, `0x58df01`,
`0x58e045`). It is still turning after tick 33.

In tick 24 person 18's clip ends. The end of a clip in Animate Sim is
now ported (`0x589c25`): the animator stops playing, takes its state
from the posture (`0x592904`) and brings its base layer up to date
(`0x590430`). Starting the next clip clears the finished one from the
foreground slot at once (`0x586b63`).

**Compared with the original.** After each of ticks 14 to 33 our state
equals the 1000-tick capture's in every field listed for tick 1, the C
runtime's stream included, the four people's animators with their route
fields, and each person's number of route contexts. The context, the
planner's inputs, both of its searches and the path are not on the
capture's pages. They were compared with the original's own code run in
an emulator on a memory dump of the original at the entry of update 14,
and are equal. Person 259's word 37 is not compared: the original copies
it from memory it never wrote (`0x45c418`).

### Ticks 34 to 232

**What wrote person 259's direction.** A run of the original with a
hardware write watchpoint on the direction of person 259's animator
(`+0x88`) stopped outside the lot update, between updates 33 and 34, at
`0x584895`. The call chain was `0x45e36b` (the person's draw, virtual
function `0x20`), `0x4ab67d` and `0x4a945d` (the house view drawing its
objects), `0x4a8deb` (the house view's draw), `0x4d1bbb` and `0x4d0dea`
(`DDDSimsView::Draw()`), `0x5dcffe` (the main loop). It is the animator's
first draw (`0x590c05`): byte `+0xdb`, set when the animator is made, is
cleared, the position is unset (`0x589361`), and the animator is placed
again on its person's tile, facing the person's direction word, which is
0 (`0x592132`). The destination follows. This is presentation, but it
writes state the simulation reads, so `sims_vm::Interpreter::draw_frame`
models it (`frame.rs`).

A second run watched the house view's draw guard (`0x4d1b60` sets it,
`0x4d1be7` clears it). The view drew before the first update, after
updates 1, 2 and 3 (many times while a dialog waited), and after update
33; not after updates 4 to 32 or 34 to 45. The first frame drew people
16, 18 and 21, whose bytes `+0xd8` to `+0xdb` were already 0 before
update 1. Person 259, made in tick 6, was first drawn after update 33.
When the game draws is up to its main loop, not the simulation, so the
frame schedule is an input (`sims boot --frames`). Three later runs
drew before update 1, after updates 1, 2 and 3 (how many times differs
from run to run), after update 33 and after every 30th update from
there. The default follows them: `0,1,2,3,33+30`. Each frame counts
the rooms that wait (`0x4a8895`), so frames at other times give other
room values: the frame after tick 2 counts rooms 1 to 4, which a script
marked in that tick. Without the frame after 33, ticks 34 on differ.

**What wrote registry byte 0x12.** The watchpoint on the byte stopped at
`0x43fc8d`, in the end of the object read (`0x43fc02`), during the load,
going from 0 to 1 (`World::finish_object_read`). It stopped again at
`0x442521`, in the end of a full lot update (`0x4424cb`), going to 0 in
update 36: the update clears the byte when the tick count is a multiple
of 40. Both are simulation and are modeled.

**The walk.** After the first draw, person 259 turns again from
direction 0 and ends the turn in tick 47. It then heads for the point
ahead and walks (`0x58eb29` to `0x58f089`): the walk clip repeats in the
foreground (end mode 1, `0x597dca`); each tick moves the animator by the
clip's distance times 16/3, divided by the clip's duration at the
animator's speed counted in ticks of 42 milliseconds; the step is moved onto the path where that is nearer
(`0x48313e`, `0x45ed5f`), the person is put on the step's tile with the
place test, and its room is noted (`0x45e43d`). The path's segments are
followed (`0x58e57d`).

**Timed events.** From tick 46, clips reach their timed events
(`0x5912fd`, `clip_events.rs`): `xevt`, `interruptible`, the hands and
the censor words. Sounds are not modeled. `anchor` feeds only code
behind byte `0x6f6d70`, which nothing writes and which is 0 in a memory
capture of the running game, so it is not kept. `dress` and `undress`
fail. Animate Sim's clip 0 stops the foreground clip (`0x5897aa`).

**Compared with the original.** After each of ticks 34 to 100, and after
ticks 110, 120 and every tenth to 230, our state equals the capture's in
every field listed for tick 1, the four people's animators (walking flag
included) and each person's number of route contexts. The
`updates.jsonl` line is equal after every tick to 232.

**Not verified.** The state after ticks 101 to 109, 111 to 119 and so on
is not in the capture. That the draw's other writes (the pose, the draw
bounds, the screen rectangle, the skin's censor update) change nothing
the simulation reads. That nothing reads a layer's anchor fields but
the pose. Why the original drew no frame after updates 4 to 32 is not
known; it depends on the main loop's timing under the harness.

### Tick 233

**Find Best Interaction** (primitive 3, `0x45dd39`, `autonomy.rs`). Person
21 scores the interaction table entries of the lot's objects against its
motives, with its score curves, and picks one: six candidates, sorted with
the C runtime's `qsort`, then one draw from the lot's random stream. It
chooses menu entry 6 of object 132.

**Gosub Found Action** (primitive 30, `0x45a859`, `found_action.rs`). The
entry's action tree is pushed on the person's thread, the person starts
using the object, and the interaction becomes its running action
(`0x45e6cd`), with the first unique action number (`0x6e4904`, kept as
`World::action_serial`; snapshot format 15).

**Go To Relative Position** (primitive 27, `0x45c634`). The slot it routes
to is built from the operands (`relative_slot`), and the route's steps are
those of Go To Routing Slot. The object is in another room, so the route
goes through a door (step 2, `0x45afd0`).

**Compared with the original.** The second capture's watchpoints saw six
candidates, the choice of menu 6 (`0x45e28b`) and the action number go
from 0 to 1 (`0x41f15e`) in update 233. Ours does the same, and the
state after tick 233 equals the second, third and fourth captures'.
Find Best Interaction's steps were also compared with the original's
code run on a memory image at the entry of update 233.

**The first capture.** Its original did not choose in tick 233. Its one
draw from the lot's stream in ticks 233 and 234 comes in tick 234, and
after tick 240 person 21 runs tree `0x208a` and has no running action.
Its state after tick 230 equals ours as far as compared, and the
original's code run in an emulator on its memory from update 47 chooses
in 233. So something outside the lot updates, after update 47, changed
the outcome in that run only. What it was is not known (see
`docs/decisions/`). We follow the three runs that agree.

### Ticks 233 to 261

**Routing between rooms** (`routing/portals.rs`). A door (an object of
type 8 with a tree for function 15) is a portal from its room to the
room of its other side. Each portal holds a vector of costs (object
`+0x1ac`, saved with the house), one column per number handed out from a
pool that people and portals share (object data word 6, `0x46381a`). A
person's column holds the cost of reaching the target through each door
of its room (`0x463c83`); a portal's column holds its shortest distance
to every other portal (`0x46390f`). The route's step 2 (`0x45afd0`)
picks the cheapest door, notes the try (`0x463e43`; a second try marks
it failed, as does a door tree that returns false, `0x463e09`), and
pushes the door's tree on the person's thread. That tree walks the
person to the door and through it with Go To Routing Slot.

**Slots searched by distance** (`0x483598`). A slot with flags in its low
byte gives rows of places in each flagged direction. Each place is
classified (`0x481439`): outside the lot, another room, closed off by a
wall or an object (`0x4359ea`), on uneven ground, or free. The last
step of a route to a slot follows the slot's facing (`0x45c516` to
`0x45c5fb`). The planner now plans in a room indoors or upstairs (a
free rectangle costs 0 there), and searches without the width limit in
a room that is small or crowded.

**The end of a path** (`0x58e740`). For a person whose object data word
9 is set, the animator walks on toward the end point until it is near,
then stands. Standing with the route's end noted clears the walking
flag (`0x58f117`). The route then ends (`0x589d47`, `0x45b6ea`): the
person is put on its tile, turns along the path's last segment, and the
context is removed.

**Rooms and people.** A person whose room changes tells the old room it
left and the new room it is there (`0x468802`). A dark room with no
lamp then shows the light of a room with one (0.8, `0x4688bf`), so its
light changed and it waits to be counted again. In a load, each person's
visit notes its room too (`0x45e43d` at `0x459c22`). Each frame counts
the rooms that wait before it draws anything (`0x4a8895` at
`0x4a8b03`). Without that count, motive 13 of a person differed from
the capture after tick 260. Snapshot format 16 keeps the room's mark
and the animator's last step.

**Compared with the original.** After every one of ticks 1 to 261, our
state equals the fourth capture's in every field listed in
`the_goth_house_first_tick_matches_the_original`, the people's
animators, route contexts and paths, the doors' portal costs, and the
`updates.jsonl` line. Only the fourth capture holds the portal costs.
The second capture is equal after every tick it holds (to 240). The third
is equal but for global 12 after ticks 1 and 2 (17 there, 0 here and in
the second and fourth) and one local of object 18's seventh frame after
ticks 210 and 220 (16104 there, 0 here and in the fourth). Both differ
between the original's own runs.

**Not verified.** That the route context's word `+0x74`, which the
original leaves as the heap held it, is never read. That nothing
outside the compared fields depends on the frame schedule within
updates 1 and 2.

**Stops.** Tick 262 stopped here, at the end of a path with object
data word 9 clear (`0x58e8be`); see "Ticks 262 to 333".

### Ticks 262 to 333

**The end of a path with data word 9 clear** (`0x58e8be` to
`0x58eb03`). The person walks on and slows down, and a timer (animator
`+0x1c0`) says when it stops. With no timer set, the phase of the walk
clip picks the next footfall, and with it the stride that ends there.
Within that stride of the end, the timer is set to the time left to
the footfall, and the clip's weight fades to the share of the stride
left (`0x597a3e`; a layer's fade, `0x597e3c`, is now ported). A clip
that may not be interrupted and has not finished only marks the
motion as near its end. When the timer runs out, the person is put on
the end point, faces along the path's last segment, and stands. The
turn on the spot now takes every turn clip, not only the half turn
(`0x58f4ee` to `0x58f688`).

**The walk's strides.** The person's constructor (`0x58831d`) poses
the skeleton with the walk clip at each of the clip's two footfalls
(its `anchor` events) and keeps how far apart the feet are along one
axis (animator `+0x17c` and `+0x178`). We work them out the same way
when they are needed (`sims_sim::pose`, `Interpreter::strides`): the
skeleton's bones and the clip's samples are now read, and the pose is
taken in single precision, as the old prototype's 24-bit variants do.
Our strides equal the ones the original stored, bit for bit, for all
three people. Getting there needed a fix to the sample decoder: the
original decodes a sample's changes through a table it builds at
`0x5975d4`, each step rounded to single precision. Ours now builds the
same table; the old formula, in double precision, differed in the last
bits of most entries.

**Animate Sim names a clip from an object's own tables** (source 0,
`0x59dd6d`): string table 129, 130 for a child, and 131 or 132 when the
clip is for an interaction with a person of the other age.

**Look Towards, mode 0** (primitive 22, `0x45a98e`): the head follows
the stack object, through person data words 41 to 45 (`0x58a035`).
Modes 1 to 3 turn the person on the spot and are not ported.

**Snapshot format 17** keeps the motion's timer and each layer's fade.
The pins taken under format 16 still hold with them left out.

**Compared with the original.** After every one of ticks 1 to 333, our
state equals the fourth capture's in the same fields as before, now
with the timer and the fade, and the `updates.jsonl` line.

**Not verified.** The strides are worked out with the layer's time since
its last pose taken as 0 and the clip taken as looping. Neither is read
from the original; the results equal what it stored.

**Stops.** Tick 334: person 16's head follows its target (`0x5907c5`),
which needs the places of its bones in the current pose (`0x5904d2`).

### Ticks 334 to 366

**The head follows its target** (`0x590768`, `0x5907c5`). After Look
Towards, each animator tick turns a person's head a little towards
its target. Two angles are measured, seen from above, in eighths of a
turn: the head's own heading, from the top of the head (the HEAD
bone's "Top" anchor) to a point in front of it ("HeadFake"), and the
target's heading, from the top of the head to the target. The turn
moves by at most 0.2 towards their difference, and stops at 1.5 either
way; then the script's word 42 changes. With the follow off, the turn
shrinks by a fifth each tick. The angles are measured on the current
pose (`0x5904d2`): the pose the foreground clip gives at its phase,
with the head turned, placed in the lot by the person's direction and
position (`0x592132`). The person stands at the height of the ground
under it (`0x478dfe`): on a sloped tile, the height comes from the
tile's four corners, on one of the two triangles its diagonal makes.
`sims_sim::head` holds the arithmetic, and the animator now keeps the
head's fields (animator `+0x210` to `+0x224`).

**A walk that starts with a clip** (animator state 6, `0x58e125`).
Person 18 plays clip `0x13`, which carries it one clip's distance
straight ahead. The animator moves it along the clip until the clip's
phase reaches 0.95.

**Joining an interaction** (`0x41ee99`). When Find Best Interaction
looks at a person whose running interaction may be joined, it also
scores the joining entry of that interaction's object. The entry's
check tree runs with a second argument of 1. An entry whose join
interaction is missing is left out, as in the original.

**Run Tree By Name, mode 1** (`0x44ba26`). The tree runs to its end on
the stack object's own thread, with that object's temps, and its
result picks the branch. Mode 0, on the running object's own thread,
is not ported.

**When a place is refused, why** (`0x48158c`). The place test now tells
its refusals apart. A wall in the way answers 3. Another object in the
way answers 5 when it is a person and 1 otherwise, and the route keeps
which object it was (`+0x8c`). With no candidates, the planner gives up
(`0x482462`), and the route to a slot then clears its candidates
(`0x481898`).

**Snapshot format 18** keeps the head's fields. The pins taken under
format 17 still hold with them left out.

**Compared with the original.** After every one of ticks 334 to 366,
our state equals the fourth capture's in the same fields as before, now
with the head's fields, with one exception. Person 16's target height
(animator `+0x220`) is one unit in the last place lower in ours after
ticks 335, 336, 338 to 340, 342, 343 and 353. Why is **unknown**: the
height of the ground was checked exact, so the difference is likely in
the pose, whose bones the captures do not hold. Nothing in the
simulation reads that field; the headings use the other two.

**Not verified.** The sine, cosine and arc tangent come from libm in
double precision; the original's FPU instructions may round
differently at some inputs. Run Tree By Name mode 1 returns false when
the object's thread is in an error state; no object here is.

**Stops.** Tick 367: person 18's route to a slot finds no way, because
person 21 stands in it. Step 6 of the route tries again and asks the
person in the way to move (`0x45b066`, `0x45ba28`); it is not ported.
(Ported since; see "Ticks 367 to 367".)

### Ticks 367 to 367

**A route tries again** (route step 6, `0x45b066`). When the planner
finds no way, the route counts its tries in the context (`+0x58`). On
the first try it compares the person's place with the one it noted
(`+0x60`): a person that moved more than 8 units starts over from the
places to stand. On the second, it looks for a person in the way and
asks it to move. The third starts over once more; the fourth gives up
(step 16: the result becomes 1 and the route ends as failed).

**Asking a person in the way to move** (`0x45ba28`, `0x45bf2e`). The
other people near the route are the candidates. The route is planned
once leaving each candidate out; when none gives a way, it is planned
leaving nobody out, and the path is sampled once per unit of its longer
side. The first candidate whose footprint holds a sampled point is
asked, unless it is already asked to move or its own route waits on
someone. A marker object (`0x7c4`) is made where the asked person
stands, with a move slot of its own (`world.routing.slots`): to either
side of the way the asking person goes, 16 to 80 units away. The slot
search for that slot adds a random part to each score (slot flag
`0x2000`, `0x483b02`), one draw from the lot's stream per place in
range. The asked person is given an action on the marker (its
interaction 3, at the asking person's running priority), queued behind
every action of at least that priority (`0x45d20b`); the action's
number goes into the context (`+0x90`, snapshot format 19).

**Waiting for the person asked** (route step 14, `0x45b475`). The
asking person plays "route ask to move animation" with the asked
person as stack object, then "route waiting animation" for up to 100
ticks, then tries again. When a route ends, other routes waiting on
that person forget it, and the action it asked for is taken out of the
asked person's queue (`0x45b89b`, `0x45d5f8`).

**Look Towards turns on the spot** (modes 2 and 3, `0x45a9c1`). The
person's animator runs a route from its own place to its own place and
then to the stack object's place, or the place mirrored through its
own in mode 3. Mode 1, towards the camera, is ported too (#244).

**One pass per place in the slot search** (`0x483a5d`). The search's
loop over the standing place, the eight seats and the standing place
again scores each place once, at the first or the last index, whichever
weight is larger. We scored a refused place twice, which only showed
once each score drew a random number.

**Compared with the original.** After tick 367 our state equals the
fourth capture's in every field compared, including the lot's stream
(72 draws), the marker, person 21's queue and the action serial, with
the same head-height exception (now also after tick 367).

**Not verified.** Only the paths the Goth house takes are exercised:
the first try's place comparison, the second try asking, and step 14's
first push. Steps 14's waiting tree, the third and fourth tries, giving
up and the release at the end of a route are ported from the code but
not reached by tick 367; the capture shows them later (the waiting
tree from update 409, the route's end and the queue cleared at 489).

**Stops.** Tick 368: person 21's tree `0x1012` changes its suit (Change
Suit/Accessory, opcode 6), which is not ported. (Ported since; see
"Ticks 368 to 408".)

### Ticks 368 to 408

**Change Suit/Accessory** (opcode 6, `0x45d962`). In tick 368 person 21
takes a book from the bookcase, whose tree puts on the accessory named
by string 0 of its table 304, "suit-book101", lowered in ASCII. Putting
an accessory on (`0x58d88f`) takes off any of that name and adds one at
the end with an empty binding; taking it off (`0x58d919`) drops every
exact match. The suit form (operand 1 = 1) sets the suit (person word
8) and a variant (word 21), drawn from the active stream for suits from
8 on; the Goth house does not reach it.

**Compared with the original.** After every one of ticks 368 to 408 our
state equals the fourth capture's in every field compared, with the
same head-height exception. The capture shows person 21 wearing one
accessory from update 368 on; the entry itself is on a page the capture
lacks.

**Not verified.** The original keeps an accessory's name only when its
suit is found and binds to the skeleton (`0x583559`); otherwise the
entry stays with an empty name. Since #250 ours does the same on a
clean lookup miss, appending an empty accessory; a miss after avatar
decoder errors still stops loudly and names the failed files
(`People::suits`). That this matches the original's registry and lazy
loader is not verified. The suit
form and taking an accessory off are ported from the code but not
reached.

**Differs.** Tick 409, until fixed in "Ticks 409 to 416".

### Ticks 409 to 416

**The person vector.** In tick 409 person 18's route plays "route
waiting animation" (step 14). Its tree looks round the people in its
room (Set To Next mode 1, then a draw for each), and the original looked
at person 259 where ours looked at person 16. Set To Next walks the
original's person vector (`0x44efb4`), not the list of objects, and
person 259, made at run time, comes after the people the load read,
where it heads the object list. The world now keeps that vector
(`World::people`, snapshot format 20): the load's people in
registration order, each person made since at the end, and a removed
person out. Modes 1 and 12 walk it.

**Compared with the original.** After every one of ticks 409 to 416 our
state equals the fourth capture's in every field compared, with the
same head exception. The two orders draw the same number of times, so
the random streams agreed before the fix too; only the person looked at
differed.

**Not verified.** That a person made at run time joins the end of the
vector is read from the draws in tick 409, not from the code that adds
it, which was not found; nor is when in the making it joins. No capture
page holds the vector.

**Stops.** Tick 417: person 21 runs Find Best Object for Function
(opcode 14), which is not ported.

### Tick 417

**Find Best Object for Function** (opcode 14, `0x44f2bf`,
`find_best_object.rs`). Person 21's bookcase tree (0x1014) asks for the
best object for function 8. The primitive walks the lot's objects in
registration order and scores each that has an action for the
function's callback: its score (an attribute, or 50) less the
"functional distance attenuation" (3) times its distance, and at least
1. Room flags, a check tree per entry, and an origin other than the
running object narrow or change the walk. It picks object 174, the
stack object the fourth capture shows.

**Not verified.** The primitive against a capture of its own; tick 417
has not run to its end yet.

**Animate Sim on the carry slot** (flag 0x10 alone, `0x589683`;
`animate.rs`). The same tree then plays a clip on person 21's carry
slot. The clip starts there and repeats at priority 10, the carry mode
becomes 6 so the animator's tick leaves the slot alone, and the tree
takes the true branch at once to node 7, as the capture does. Clip 0
clears the slot. The animator keeps the carry layer (snapshot format
21) and updates it with the foreground layer in the skin's list order.

**Run Functional Tree** (opcode 20, `0x44f681`,
`run_functional_tree.rs`). Node 7 of the same tree runs object 174's
action for a function: the function names a callback in the stack
object's function table, and its action tree is pushed on the running
thread as a call, the way Run Tree By Name's mode 2 pushes, with the
running object's temps as its arguments and a person's use of the
object noted. Unlike Run Tree By Name, the frame keeps no state, so the
instruction takes the branch of the tree's result. Object 174's tree
8215 runs trees 4105 and 4112 of object 52, and the tick ends with the
same frames and object uses as the capture.

**K = 417.** Our state after tick 417 equals the fourth capture in
everything compared, but for the head field of "Ticks 334 to 366".

**Not verified.** The carry layer's fields: the capture holds that the
slot is filled, but not the page its layer is on.

**Then.** Tick 418 stopped where person 21's thread (tree 4113 of
object 52) routes with two people in the way; see "Ticks 418 to 436".

### Ticks 418 to 436

**Who is in the way, in the list's order** (`0x45ba28`, `in_way.rs`).
A trace of tick 418 shows door 52's tree 4105 going to Go To Routing
Slot (tree 4113) in our run. The capture's door 52 holds the same
graphic as ours, so the original takes that branch too. The route then
asks who is in the way of person 21, and two people qualify. The
candidates come from the lot's person vector (`[person +0xdc] +0x84`),
the one Set To Next walks, which the world already keeps as
`World::people`. So they are now taken in that order, and more than one
no longer fails. In tick 418 person 18 has a way but is not asked,
because 18's own route waits on person 21, and person 16 has no way.
Nobody is in the way, the route goes through, and the walk goes on to
door 92, as the capture shows.

**K = 436.** Our state after every tick from 418 to 436 equals the
fourth capture in everything compared, but for the head fields of
"Ticks 334 to 366".

**Then.** Tick 437 stopped where person 16's animator found its next
step blocked; see "Ticks 437 to 466".

### Ticks 437 to 466

**A blocked step** (`0x58eecb` to `0x58f682`, `animator.rs`). When the
person does not fit where the walk's step ends, the route's end
becomes 3 and the update goes to its tail; the person stays put. The
capture's animator holds 3 after tick 437.

**Route step 10, and step 16 on a later run** (`go_to_slot.rs`). In
tick 438 the route sees its animator stopped short and tries again
(step 10 to 6). It finds no way and nobody in the way, and gives up
(step 16). Giving up reads the context's copy of the slot record,
which every run sets (`0x45aec6`), not a null pointer as noted before.
Word 62 takes the planning's result, 13, and the walk goes on to door
87, as the capture shows.

**K = 466.** Our state after every tick from 437 to 466 equals the
fourth capture in everything compared, but for the head fields of
"Ticks 334 to 366".

**Then.** Tick 467 stopped at Get Direction To; see "Ticks 467 to
583".

### Ticks 467 to 583

**Get Direction To** (opcode 12, `0x452003`, `direction.rs`). The
direction from an object to the stack object, in eighths, from the
same function route slots use (`0x4520e9`). It takes the positions in
the native order, +0xf4 first, which is the second coordinate of ours.
In tick 467 person 21's tree 0x1017 looks for a door beside door 93
in a given direction. The direction to object 126 is 0, not the 6 it
wants, so the scan runs out and tree 0x100a draws a Random Number of
2. A capture with a write watch on the random state showed that draw
(return address `0x451edd`, person 21's thread). A first port with
the coordinates swapped found 126, skipped the draw, and left the lot
stream one draw behind with every object still equal.

**K = 583.** Our state after every tick from 467 to 583 equals the
fourth capture in everything compared, the three random streams
included, but for the head fields of "Ticks 334 to 366".

**Then.** Tick 584 stopped at Snap; see "Ticks 584 to 608".

### Ticks 584 to 608

**Snap** (opcode 46, `0x454976`, `snap.rs`). It puts a person straight
onto a place an object names, without walking. Mode 3 uses the stack
object's routing slot named by word 0. In tick 584 person 18's
tree 0x1011 snaps to slot 0 of object 207, one level up. The slot has no
offset and flag 0x800, which skips the placement's own checks of the
border, the room and the walls. The person runs the place test, is put
where 207 stands (level 2, room 1025) and keeps its facing. Its animator
is unset and places itself again. The original goes through floats
(times 3/16 and back times 16/3); for a zero offset and coordinates up
to 0x8000 that round trip keeps the position exactly. All five modes
are now ported. A nonzero routing-slot offset now follows the
original's order (0x454b93, #244), which fixed the tick-2515 mismatch.
Operand flag bit 0 still
fails loudly because the animator offset is unimplemented.

**The upper level's floor test** (`0x4330b7`). Above the ground, an
object without placement flag 0x200 needs a floor on its tile. It
was the step of the place test that kept a person off an upper level;
a person whose person word 84 has bit 0 still fails loudly there.

**K = 608.** Our state after every tick from 584 to 608 equals the
fourth capture in everything compared, the three random streams
included, but for the head fields of "Ticks 334 to 366".

**Stops.** Tick 609: object 260 is removed, and removing it needs the
lot's placement and callback services (the removal of an object that
stands on the lot). See "Ticks 609 to 690".

### Ticks 609 to 690

**The removal queue** (`0x442d70`, `remove.rs`). Remove Object Instance
queues an object as the original does: it skips one that is queued, or
whose holder (each container `capture` gives, up the chain) is queued,
then takes it off the lot through the object's own remove-from-lot
(virtual function 0x50, `Interpreter::take_off`, telling the registry),
and queues it. In tick 609 object 260 removes itself from its tile.
Only while the load has not worked the rooms out does an object leave
the narrower way of `Machine::leave_lot`, which the load was compared
through; it takes an object already off the lot with no callback for
leaving, works its footprint out again as the general way does, and
fails loudly for any other. A tile of a group may stand for its lead tile by
a test (0x42344e, its function table's entry 8) not decoded yet, and
fails loudly.

**No way in the planner's first search** (`0x482abc`). In a room of more
than 256 tiles the planner first searches without the width limit. When
that search finds no path, the context's result becomes 3 and the
planner answers false: the route to the slot drops its candidates and
answers 0. In tick 672 this happens to person 21, whose route then
finds person 16 in the way and asks it to move.

**A random choice of slot places** (`0x483c57`). When the search by
distance finds more places than the context's limit, it keeps a random
choice: the places with word +0xc first, then up to as many attempts as
the limit less those (a signed count; each attempt counts whether or not
it keeps a place, so fewer than the limit can be kept): a draw from the
active stream modulo the number found names a place, and the first from
there on not yet taken is kept, with no wrap past the last. A kept place's
score in the copy becomes 0, which is the mark of a taken place (so a
place that scored 0 is never chosen). Person 16, asked to move in tick
672, chooses this way.

**K = 690.** Our state after every tick from 600 to 690 equals the fifth
capture in everything compared, the three random streams included, but
for the head fields of "Ticks 334 to 366".

**Stops.** Tick 691: person 18 routes in a room upstairs (room 1025),
and the room's rectangles above the ground (`0x4818af`) are not ported.
See "Ticks 691 to 752".

### Ticks 691 to 752

**A room upstairs** (`0x4818af`, `routing/rooms.rs`). The room's
rectangles are worked out the same way on both levels: the room's ID
gives the level (`0x468756`), which picks the room map (`0x481926`) and
the walls (`0x4795c5`, array 102 upstairs), and the tile test
(`0x4821f3`) looks at the objects on that level. The ground's covering
counts only on level 1 (`0x4818e0`), as water does (`0x478f4a`). In tick
691 person 18 routes in room 1025, upstairs.

**K = 752.** Our state after every tick from 691 to 752 equals the fifth
capture in everything compared, the three random streams included, but
for the head fields of "Ticks 334 to 366".

**Stops.** Tick 753: person 21's pose has a carry layer (`0x5992b3`),
which the animator does not port. See "Ticks 753 to 871".

### Ticks 753 to 871

**A carry layer the head does not read** (`0x5992b3`, `head.rs`). A
person carrying something plays the script's carry clip as a layer of
priority 10. The pose is read only for the head: the bones from the
root to the head's anchors and the head itself. A carry layer whose clip
moves none of them leaves them as the foreground put them, so it is
passed over. One that moves such a bone, and a carry clip chosen with no
carry layer, still fail loudly. In tick 753, person 21 carries.

**Set Motive Change** (opcode 29, `0x45a16f`, `motive_change.rs`). It is
the person's own primitive. Flag bit 0 drops all of the person's motive
changes. Otherwise the motive must be 5 to 9, 14 or 15 (native error
0x1a), checked before the amount and the stop value are read. The
change goes on the end of the list: the motive, the amount per hour
times the float at `0x667408` (1/1800) for a change per tick, and the
stop value. The person's tick applies the list in order. Person 18 sets
one in tick 798.

**The head relaxes by a float 0.8** (`0x590886`). With the follow off,
the head's turn shrinks to 0.8 of itself each tick. The code multiplies
by a double (`0x672030`). The original's runs follow the product with
0.8 as a float in each of the five steps of the fifth capture where the
two differ (person 21, ticks 814 to 833), and no step anywhere follows
the double; see the decision.

**K = 871.** Our state after every tick from 753 to 871 equals the fifth
capture in everything compared, the three random streams included, but
for the head fields of "Ticks 334 to 366". Ticks 1 to 608 compare with
the fourth capture as before.

**Stops.** Tick 872: object 121 sets a balloon (Set Balloon/Headline,
opcode 41), which is not ported. See "Ticks 872 to 877".

### Ticks 872 to 877

**Set Balloon/Headline** (opcode 41, `0x44b724`, `headline.rs`). An
object's headlines are a list its construction fills: one for each SLOT
entry of kind 1 (`0x46e2d1`, from the base constructor), and one more
for a person (`0x459630`). Nothing in a house file restores one. The
primitive acts on the first headline of me or, with byte 0 bit 0, of the
stack object (native error 0x15 if there is none); an object with no
headline is left alone. A duration of 0 clears the headline. For a
headline that is showing, the VM keeps its priority and duration. Kind
7 mode 1 looks up a neighbor's catalog picture (0x44b862, #233). In
tick 872 object 121, a trash can, clears its headline.

**K = 877.** Our state after every tick from 872 to 877 equals the fifth
capture in everything compared, the three random streams included, but
for the head fields of "Ticks 334 to 366".

**Stops.** Tick 878: the hour turns (globals 0 and 5, the time of day,
the lighting, signals 0xf8 and 0xdd), which is not ported. See "Ticks
878 to 900".

### Ticks 878 to 900

**The hour turns** (`0x46d3cc` to `0x46d51d`, `tick.rs`). At 60 minutes
the minutes go back by 60 and global 0 (hours) goes up. At 24 hours the
day turns (#233). After the registry's pass and the clock signal (0xdb
on ordinary minute changes, 0xdc at midnight), the time of day for the new hour (`0x46d525`: night before 6, dawn
at 6, day from 7 to 17, dusk at 18, night from 19) is compared with
global 4. If it differs, global 4 takes it, the interface is told
(`0x4c4648`, the day or night look of the current mode's panel), and
signals 0xf8 (with 5) and 0xdd go out. The lot's subscriber has no case
for 0xf8; on 0xdd (`0x416446`, `0x466ba3`) it sets the brightest a lit
tile may be, which only the drawing reads (`0x6c741c`, `0x4b4525`), and
marks every room for counting and both levels as waiting. The next frame
draw counts them with the new daylight. What the other subscribers do
with 0xf8 and 0xdd is **unverified**. In tick 878 the clock goes from
6:59 to 7:00, but the save already holds day as the time of day (global
4 is 0 at 6:30, in the capture too), so no signal goes out: no room is
marked and the lawn does not grow. The first change of the time of day
is at 18:00.

**K = 900.** Our state after every tick from 878 to 900 equals the fifth
capture in everything compared, the three random streams included, but
for the head fields of "Ticks 334 to 366". Rooms marked by earlier
changes wait for the next frame draw, which in the fifth capture came
after tick 901 (see "Ticks 901 to 991"); the capture holds no rooms, and
the recount shows in what reads it, each person's room motive (taken
every tick) and global 27.

**Stops.** Tick 901: object 8 reads job data indexed by temps 0 and 1
(scope 33), which is not ported.

### Ticks 901 to 991

**Job data** (scope 33, `0x4531fb`, `memory.rs`). My temp 0 names a
career and temp 1 its level; for career -1 the level is 0. The career is
looked up by ID in the list at `0x6de848` (`0x404cb3`; none is native
error 0x39), and a field of the level read (`0x40362f`; no such level or
field is 0x3a), as a value with no word pointer, cut to a word. Field 0
is the number of levels, whatever the level; fields 1 to 21 are the
level's 21 numbers in another order, and field 22 whether its second
string is not empty (`job_field`). The list holds one career for each CARR
chunk of `work.iff`, in resource order, its ID the chunk's ID
sign-extended (`0x403e3f` to `0x403f1f`), with the levels the chunk holds
(`0x4035e7`); `Program::careers` now keeps the levels too. A
`Careers.txt` replaces the list through a loader that is not ported
(`0x4036e8`), and then the scope fails loudly.

**The frame after tick 901.** In the fifth capture person 16's room
motive goes from 19.29 to 36.94 in tick 902, the rooms waiting since
earlier changes (0, 1, 3 and 4 in ours) having been counted before it.
A frame drawn after tick 901 gives that; the default schedule's next
frame, after tick 903, gives it two ticks late. A frame after tick 601 instead gives a room motive in ticks 602 and
603 that the capture does not have, so the fifth capture still drew after
tick 603, and its schedule moved by two ticks somewhere between 603 and
901 (whether it also drew after tick 873 cannot be told: nothing waited).
When the game draws is its main loop's business, so this is the input,
not the simulation: comparisons with the fifth capture past tick 901 draw
`0,1,2,3,33+30,901`.

**K = 991.** With that frame, our state after every tick from 901 to 991
equals the fifth capture in everything compared, but for the head fields
of "Ticks 334 to 366".

**Routing slots are the SLOT entries of kind 3.** An object's routing
slot table (`+0x13c`) holds only its SLOT chunk's entries of kind 3, in
order, each numbered by its index in the chunk plus one (the parse at
construction, `0x46e2d1`, which sends kind 0 to the containers and kind
1 to the headlines). Go To Routing Slot and Snap named a slot by its
index in the whole chunk, which is the same for every object the Goth
house's routes reached before; they now count among the kind 3 entries
(`Program::routing_slot`). Object 174's routing slot 0 is its SLOT
entry 1, which snaps into the object.

**Snap's checks of the place** (`0x4550d8` to `0x4551e9`, `snap.rs`).
Without slot flag 0x800 the placement first checks the place: its tile
inside the lot's border (else placement error 1), the room its tile's
cell names the same as mine (object data word 29), and, when I stand
inside the border and elsewhere, the direction to it open from my tile
and the way back open from its tile (`0x4359ea`). A refusal takes the
false branch.

### Ticks 992 to 1000

**Snap into a container slot** (`0x454b19`, `snap.rs`). A routing slot
whose snap target is 0 or more puts me into that container slot of the
object. Scripts count an object's container slots from its saved slot 1
(slot 0 is its tile's chain), so one past the last is native error 0x20.
The place is the object's position and level, and the place test is the
one for a slot (`0x432d62` to `0x432fb8`, `fits_container` in
`placement/find.rs`), refusing at the first of these that fails:
neither object has data word 8 flag 4; the slot exists; it holds nothing
or me; in mode 2 (global 19) an object without flag 0x2000 needs a slot
at the centre, or a container with no other slot; the other slots at the
same height that hold something leave room (a centre slot's object needs
flag 0x2000, and so does mine for a centre slot); the container's data
word 28 is at least my data word 27; I am neither the container nor
anything around it; and my data word 4 has the bit for the slot's
height. Before these, the test's first steps on the ground run, without
the wall rules. A container slot off the object's centre (an offset
across that is not zero) would also move my animator offset
(`0x454ceb`), which is not kept, so it fails loudly. Snap's flag bit 2
tests for walls crossing the footprint at the container (0x45522c,
#233). A crossing wall takes the false branch.

**The base clips of postures 1 and 2** (`0x590497`). When a person's
posture becomes 1 or 2, the animator starts the posture's base clip:
clip 1 or 2 of the posture's clip names (posture 0's is clip 3). The
clip is looked up (`0x5904af`, `0x59dc32`); one that is not found, or
that has timed events (which the skin's update would play, `0x5992b3`),
fails loudly. Posture 0's clip is still not looked up, as before: the
captures always show its layer after a start.

**K = 1000.** In tick 992 person 21 sits: it snaps (tree 0x2017 node 5)
into container slot 0 of object 174 (GUID 0x24E25E86), its posture
becomes 1, and its base clip starts; it sits there through tick 1000.
Our state after every tick from 992 to 1000 equals the fifth capture in
everything compared, but for the head fields of "Ticks 334 to 366"
(the target height of persons 16, 18 and 21, one unit in the last place
lower). The fifth capture ends after tick 1000.

## Track: drawing people (`crates/sims-people`)

Draw the Sims from the original's files, posed by the simulation's
animator state, which the crate reads and never changes. Milestone: the
Goth family's three Sims drawn with correct meshes and skins, posed from
a skeleton, playing an idle and a walk clip in an offscreen render and a
small viewer, with one pose compared with a screenshot of the original.

Progress:

- Done: the person files are found by name across the base game and
  expansions; a saved person's appearance strings choose the meshes and
  skin textures; the skeleton is posed and the meshes skinned on the CPU;
  a software rasterizer draws them offscreen. The three Goths draw in
  their rest pose with the right meshes and textures (pinned by digest,
  gated on `SIMS_INSTALL`).
- Done: animation clips and their samples load by name; a clip is posed
  at the phase the simulation's foreground layer gives, over the
  posture's standing loop; a person is placed and turned from the
  animator's position and direction. The Goths stand and walk offscreen
  (pinned by digest).
- Done: a small viewer (`people-viewer`, behind the `viewer` feature)
  plays the house's people standing or walking, or draws them where a
  simulation snapshot has them; it can also write one frame to a PNG.
- Done: one pose compared with the original. Bella walking, seen from
  behind in the emulator, matches in meshes, textures, proportions and
  pose (see the decisions entry). Appearances are also found by their
  own names across every catalog.
- Done: the drawing is the original's image, not its mirror (Cassandra's
  pocket protector, seen from the front); bones compose exactly as the
  original's code does; the lot lies on the screen as the lot drawing has
  it. Catalogs load in the original's order, and the head turns as the
  simulation says.
- Done: the viewer runs a booted lot (`people-viewer --boot`, through
  `sims_vm::boot::Lot`) and draws its people after each tick, including
  people a script makes; it only reads the lot. A gated test runs the
  Goths' lot until a step stops it (or 3000 ticks) and draws everyone
  placed every 30 ticks, centred on the root bone, which a clip such as
  the stair climb carries away from the animator's position.
- Done: people in the lot renderer's view (`sims_people::People`,
  `View`). An app keeps one `People`, calls `update` with the live world
  each frame (new people and changed clothes are loaded, people who left
  are forgotten), then `draw` with the lot renderer's camera, any zoom
  and rotation, into any `raster::Target`, with a depth function shaped
  like the lot renderer's `Depth::point`. A person stands on the terrain
  under them. A gated test draws the Goths' lot's people at all four
  rotations every 30 ticks and checks each is drawn where the lot
  renderer projects them.
- Done: people drawn into the lot renderer's canvas, tested against the
  lot's depth (`People::draw_on_lot`). The game tests people against
  the depth from `sims_render::draw_lot`: walls, furniture in the lot
  pass and the floor above can hide them. `draw_held` then draws
  objects holding a person against the depth the people wrote (#279).
  A gated test draws each of
  the Goths' people alone over their lot every 120 ticks at four
  rotations and checks that something hides them at times, that their
  feet show in most views, and that nobody is hidden throughout.
- Done: people are lit by the original's standard light at their room's
  level (`Lighting::standard`, `sims_people::lot::level`): a person in
  full light is drawn at full light all over, as the original draws
  Mortimer on the porch in a screenshot, and one in a dim room shows the
  side towards the light, which stays behind the viewer as the view
  turns. Room lamps are ported since (#241); the level's fade and the
  night cap are not.
- Done: the plumb bob (`sims_people::bob`) over the person whose head
  slot holds it: the original's `head-arrow` mesh, three units over the
  head bone, spinning half a turn a second by a clock the app gives
  (`People::set_clock`), coloured by the person's mood and lit by the
  original's own light for it. A gated test checks it covers the pixels
  the original's does in a screenshot, within a pixel. The date and star
  bobs are not drawn, and only rotation 0 was compared.
- Done: a person on an upper level stands on the terrain under them, as
  the floor there does (0x592132, #206). Checked against the original
  at 7:29 AM, within a pixel or two. A person upstairs takes the view's
  level offset, (0.5, 9.300511, 0.5) model units per level, fixed in the
  view, read from the running original (0x5922d2, #236). Depth
  on an upper level is checked too (#211): for the Goths at 7:29, level
  2, walls down, Bella at the dollhouse and the coffin, easel and toy box
  match the original (mean error about 1 on the objects); Bella is off
  only by her animation frame and a lighting step.
- Over 7:29 to 8:11 AM the Goths are drawn as the original draws them
  (reading on the bench and sofa, sitting, Mortimer's lab coat, the
  bus). Eating and sleeping fall outside that span, and track 2's Goth
  day recording has no meal or sleep (below).
- Done: the standard light shines from the viewer's side, and a room's
  lamps light its people (0x4b4b04, #241). Not ported: the level's fade over 250 ms and the full-light flag
  (both ported for people in Batch 27, #520; `sims-game` still has to
  call them) (the 0.8 cap after dark is in since #266); the
  material colours are unread. A sprite's x and y offset move it on the
  screen, so a scooted chair sits under its Sim (0x437b7e, #248), and
  the eating pose matches the original with the chair scooted in.
- Track 2's Goth day recording has no table meal or bed sleep: in the
  original Bella cooks at 13:13 and starts a fire, and the household
  panics until 21:22; a live run of the original lit a fire again at
  8:55 PM (#248). The sleep pose matches the original's 12:24 AM
  screenshot (head on the pillow, under the covers); which side of the
  bed differs because the simulation picks differently. In the
  original Bella goes to bed at 11:57 PM; in ours a Sim is asleep at
  tick 33800.
- Done: a cut wall's trim takes its depth per pixel from its own depth
  sprite, and every trim is lit with the outdoor light, so furniture
  draws over walls-down trims and the trims darken at night
  (0x4c8b1f, 0x49ecbc, #262). Against the original's 12:24 AM screenshot, the share of aligned room
  pixels within 8 levels rose from 61.4% to 66.6%. The new trim depths
  are checked on screen only, not against the original's depth buffer; the diagonal cut trims drawn from the
  standing set (bits 0x50) still use the old flat depth. At tick 17707 the adoption prompt waits for an answer (17706 is the
  last tick before it). The window accepts a No pressed there, or
  `--answers 3,3` gives the answers in advance, as strict boots use.
  Track 5 also saw a run stop at tick 17827 on an unported text dialog
  (object 36, tree 0x1000, node 26, Dialog kind 3); which answer leads
  there is not established.
- Known simulation timing gap (tracks 3 and 4's, not rendering):
  Mortimer is about 25 ticks ahead of the original at the bookcase,
  Cassandra leaves for the bus at 8:06 in the original, and the meals
  fall at other times (ours has no 13:13 fire; chairs are scooted at
  ticks 14000 to 16000; a visitor eats at about
  14:40).
- Done: the lawn at night (#266). In the original's 12:24 AM
  screenshot, 98.9% of the aligned pixels that are green in the
  original are within eight levels. The 0.8 cap is implemented,
  including for people. Not ported: expansion lots 28–29, 40–42,
  46–48, 90–96 and 99 use other terrain presets, chosen by global 10
  (0x4c4648), with other sun angles. (Ported in Batch 27, #522,
  `docs/decisions/20261128-magic-town-visual-ratchet.md`: the ground is
  picked from the house number and time of day: grass, sand or snow
  (sand and snow each with an after-dark form), autumn, dim or blue. Each has its own end
  colours and palettes, and dim and blue set the sun-angle override
  that 0x49e45e reads. `GrassKey` and `Lot::exact_eq` include the house.
  Lot 96's fair frame went from 51.3% to 98.02%.) **Unverified:** that the panels
  have subscribed before the load's 0xdd goes out (the two daytime angles shade some slopes differently and render
  identically on the Goth lot; if the native panels miss the load's 0xdd, a save
  loaded after dark can keep the constructor's daytime angle until
  dawn); the pool fixtures'
  override at night; the 0.8 cap against a native screenshot of a room
  brighter than 0.8.
- Done: a person behind furniture, for objects that hold a person
  (#279, 0x4aacb9, 0x4aa1d7,
  `docs/decisions/20261120-objects-holding-a-person-draw-after-the-people.md`).
  As in the original, objects holding a person draw after the people:
  a frame draws the lot without them (`sims_render::draw_lot`), then
  the people, then those objects (`draw_held`) against the depth the
  people wrote, so the in-use bench's backrest blends over Mortimer at
  7:12 AM. Left over: about 5 pixels where our Mortimer mesh reaches
  slightly further behind the backrest than the original's; the
  time-out for recently changed objects is not ported. Open, cause
  unknown: at tick 1260 person 16 stands by the other bench in a
  different pose from the 7:12 AM screenshot, with either draw order.
  A native capture at tick 1260 agrees with ours on that animator's
  position and its foreground and carry phases. This still needs a
  frame of the original captured at the same tick.
- Done: Mortimer standing without his book (#282,
  `docs/decisions/20261120-mortimer-standing-without-his-book-matches-the-original.md`).
  At 8:05 AM (our tick 2854) the compared animator fields equal the
  original's, all five sampled interior colours are within 12 per
  channel, and neither game draws a book. Open, cause unknown:
  (+0.5, +0.5) was the best tested shift for Mortimer at 7:12 and 8:05
  and for Bella at 8:05, scored in each Sim's box (the 7:12
  whole-frame score stays around 1,400 for every shift). Next, test
  signed shifts in more frames, including two scrolls at one tick, or
  read where the original rasterizes a person's mesh.
- Next: a few cut-wall trims near the stairs that still differ in the
  night shot, and the light level's fade. (The marked edge-on diagonal
  strip is now ported in #297.) (Both closed in Batch 27, #520,
  `docs/decisions/20261128-cutaway-lighting-and-pet-animation-parity.md`:
  in a probe of the room the night shot shows, 7,092 pixels of the box
  differ, against 17,232, all objects or Sims that one run has and the
  other has not, or what shows through a window behind them; a person's level fades over 250 ms (`0x590ddb` to
  `0x590e13`), and `People::set_pointed` gives the pointed person full
  light. The pointed object's palette `+0x620` is not ported.)
- **Done: the screenshot ratchet** (#289, approved by the maintainer
  2026-11-20, `docs/decisions/20261120-screenshot-ratchet.md`).
  `crates/sims-game/tests/ratchet.rs` boots the Goth house once, draws
  eight scenes at their ticks and cameras, and compares each with a
  frozen screenshot of the original in 16-bit colour: near zoom at
  7:12 and 8:05 (#282's); at 8:16, far zoom at rotations 0 and 1,
  medium zoom at rotation 1, and near zoom walls down (rotation 3) and
  walls up (rotation 0); and far zoom at 9:53 PM.
  - The screenshots are private, under `cache/ratchet/`, never in the
    repository. A new capture needs a new hash and the reason in its
    PR.
  - The manifest, `crates/sims-game/tests/ratchet.txt`, holds no
    pixels: each scene's tick and camera, the screenshot's SHA-256
    (a mismatch fails), our frame's SHA-256, the rectangles left out
    with their reasons, and the floors.
  - Classes come from the frame at run time: `panel`, `people` and
    `objects` (from `Canvas::id_at`), `surface` (drawn by nobody:
    walls, floors, terrain, road) and `frame`. No class is exact yet;
    the floors equal today's shares, and `SIMS_RATCHET_UPDATE=1` only
    raises them. Lowering or removing a floor is a hand edit, with the
    reason in the PR.
  - Without `SIMS_RATCHET`, the test prints `ratchet: skipped: no
    assets` and passes; that is what CI sees. Any partial or wrong
    setting fails.
  - `scripts/check_repository.py` now rejects image files anywhere in
    the repository, by suffix or by content.
  - The 8:16 and night scenes come from a separate live run of the
    original (a "Go Here" pie stayed open, a kitchen fire by 9:53 PM).
    The three 8:16 scenes with people pixels agree at 0.74% to 1.60%,
    largely because the Sims stand and pose differently. The night
    scene leaves the house out and has no people score.
  - Differences the ratchet originally recorded: tree, bush and hedge
    edges at far zoom (fixed in #309), cut doorway wall stubs (fixed in
    #314), night off-lot void colour (fixed in #306 — `0x1a1a1a`
    charcoal, not pure black), and the panel clock/friends items (fixed
    in #312); still open: the road's dashes at rotation 1 and a counter
    at near zoom, walls down. (Batch 27, #520: the counter is the 1 s
    real-time "moving" state (`0x434101`, back at `0x4aaedd`), not
    modeled, which swaps the stool and the counter.)
  - Next: split `surface` by recording which pass drew each pixel
    (`id_at` cannot tell walls from floors or grass, or separate
    lighting); and a capture of the original that replays our run, so
    people and the night house can be compared without the run's
    drift.
  - Batch 27:
    - #520 raised 3 Goth floors and lowered none (`near-r2-0805` frame
      and objects, `near-r0-up-0816` surface).
    - #522 added trip scenes and the terrain presets.
    - #524 (`docs/decisions/20261128-magic-town-visual-ratchet.md`,
      Decision 4) replays the Magic Town recording in strict mode, with
      `recording = <name> <house>` and `streams = <tick> <lot> <global>
      <crt>` keys. The save archive at the departure is pinned by SHA-256
      in `SIMS_RATCHET`, unpacked into a temporary folder, and imported
      into its own save store. The recording's own preferences are used.
    - Every lot 96 floor rose, and none was lowered:

      | scene | frame | people |
      |---|---|---|
      | `lot96-fair-1016` | 99.37% | 65.11% |
      | `lot96-vendor-1031` | 99.12% | 38.25% |
      | `lot96-vendor-1046` | 98.94% | 25.95% |

      The vendor queue tab now matches, so its leave-out is gone. The
      ride stays left out: the original draws it brightened in that shot.
    - New `home-1002-after-portal` scene: frame 99.15%, with no `streams`
      (see the integration track's Next).
    - #524 leaves the 8 Goth scenes unchanged.
    - Open: walkers' walk-cycle frames on lot 96 differ, which looks like
      the original's real-time animation phase between updates.
  - Batch 28:
    - #527 locks `home-1002-after-portal` to the recording's streams and
      re-pins it (frame 99.45%, people 82.84%). Every recording scene now
      gives `streams`, and `matches_through` is gone.
    - #528 adds the pointer palette, the `TransientMoving` expiry and the
      person tints as APIs that nothing calls yet; the ratchet is
      unchanged (12 of 12 scenes).
  - Batch 29:
    - #537 raises the three lot 96 scenes' frame and panel floors (frame
      to 99.77%, 99.50% and 99.32%; panel to 99.71%, 99.45% and 99.23%).
      All 12 scenes are now at 99.32%–99.99% frame and 99.19%–99.99%
      panel.
    - #538 wires #528's APIs into the game. Still frames track no moving
      state, so the ratchet is unchanged.
  - Batch 31:
    - #547 adds Scenario 2's recording, taking the ratchet from 12 scenes
      to 16, and no floor is lowered. The new scenes are two on lot 21,
      one on lot 26 (paused) and the home lot after the return:

      | new scene | frame | panel |
      |---|---:|---:|
      | lot 21, near | 99.29% | 99.96% |
      | lot 21, near 2 | 98.53% | 98.95% |
      | lot 26, after the outfit | 99.28% | 99.31% |
      | home after the return | 99.76% | 99.25% |

    - The floor-up button now greys where the upper level is empty, so
      the three lot 96 scenes are re-pinned with higher floors (frame
      99.82%, 99.54% and 99.37%; panel 99.92%, 99.65% and 99.43%). The 8
      home-lot scenes and `home-1002-after-portal` are unchanged.
  - Batch 32:
    - #551 adds Scenario 4's night scenes, taking the ratchet from 16
      scenes to 21. No floor is lowered, and the 16 earlier scenes keep
      their hashes. The camera is the same in all five: medium zoom,
      rotation 0, cutaway, the strip open.

      | new scene | frame | panel |
      |---|---:|---:|
      | `night-interior-1` (paused) | 99.67% | 99.81% |
      | `pie-open-a` | 99.08% | 99.25% |
      | `panel-job` | 94.00% → 97.78% | 99.30% |
      | `panel-house` | 91.53% → 98.49% | 98.61% → 99.79% |
      | `panel-needs-exact` (paused) | 91.95% → 99.10% | 99.68% |

      The arrows show the effect of the scene's pointer path (the cutaway
      opens the rooms the pointer passed over) and of the house panel's
      room count.
    - #553 draws the portrait badges. Every badge in the five scenes that
      show one matches pixel for pixel, and their panel floors rise:

      | scene | panel |
      |---|---:|
      | `home-1002-after-portal` | 99.34% → 99.74% |
      | home after the return from a community lot | 99.25% → 99.63% |
      | `panel-job` | 99.30% → 99.41% |
      | `panel-house` | 99.79% → 99.91% |
      | `panel-needs-exact` | 99.68% → 99.79% |

      Their frame floors rise by 0.02 to 0.09 points. No other scene
      changed, and no floor was lowered.
  - Batch 33:
    - #556 replays the portrait press in the lot 26 outfit scene (`tip =`)
      and draws the original's tip balloon. That drops the scene's 559×127
      leave-out to a 53×14 one for the sign, and its floors rise: frame
      99.28% → 99.38%, panel 99.31% → 99.59%. The other 20 scenes are
      unchanged, and no floor was lowered.
    - `ratchet.rs` no longer needs `held_lists`: #552 carries the portal
      list.
  - Batch 35:
    - #561 pins the six running scenes whose captures carry the frame
      watch (`0x6f0f48`) to the last frame drawn before the shot, not a
      tick inside it. 27 floors rise and none falls in any of the 21
      scenes; paused scenes keep their ticks:

      | scene | frame tick | frame | people |
      |---|---|---:|---:|
      | `pie-open-a` | 116018 → 116015 | 99.08% → 99.13% | 76.91% → 94.05% |
      | `panel-job` | 116955 → 116932 | 97.81% → 99.01% | 0.00% → 21.76% |
      | `panel-house` | 117238 → 117209 | 98.51% → 98.88% | 0.00% → 99.79% |
      | lot 21, near | 249068 → 249067 | 99.29% → 99.87% | 65.76% → 99.09% |
      | lot 21, near 2 | 249189 → 249160 | 98.53% → 99.79% | 34.90% → 99.61% |
      | home after the return | 101275 → 101247 | 99.85% → 99.86% | – |

    - #561 leaves out the lot 26 flower display's box, which the original
      drew as the pointed object: objects 98.39% → 99.90%.
  - Batch 37:
    - #568 adds Scenario 3's seven paused scenes on lot 69, taking the
      ratchet from 21 scenes to 28. The 21 earlier scenes keep their
      hashes and floors, and every scene's three streams hold in strict
      mode:

      | new scene | frame | surface | objects | people | panel |
      |---|---:|---:|---:|---:|---:|
      | `pet-overview` | 99.87% | 99.91% | 99.86% | 55.59% | 99.99% |
      | `pet-dog-near-1` | 97.55% | 96.78% | 99.31% | 2.97% | 99.39% |
      | `pet-dog-near-3` | 97.65% | 96.77% | 99.23% | 98.73% | 99.38% |
      | `pet-kneel` | 99.56% | 99.89% | 99.00% | 74.68% | 99.66% |
      | `pet-kitchen` | 99.44% | 99.92% | 99.57% | 53.78% | 99.92% |
      | `pet-groceries` | 99.60% | 99.94% | 99.74% | 78.43% | 99.23% |
      | `pet-plate` | 99.37% | 99.93% | 98.91% | 63.97% | 99.33% |

      The dog standing (`pet-dog-near-3`, people 98.73%) shows the pet's
      skeleton, coat, lighting and depth match.
  - Batch 38:
    - #570 draws the money box over a person and writes the selected
      person's sign from the live panel. No floor is lowered in any of
      the 28 scenes, and the help window stays at 0 differing pixels:

      | scene | change |
      |---|---|
      | `lot96-vendor-1046` | frame 99.41% → 99.43%, surface 99.83% → 99.88%: the box matches pixel for pixel |
      | lot 26, after the outfit | the 53×14 leave-out over the sign is gone; shares unchanged |
      | `pet-groceries` | re-pinned hash; the box matches but falls inside the pause notice's left-out box |
  - Batch 39:
    - #574 runs the Needs panel's trend arrows on the interface's clock
      and replays the recorded frame schedules, panel presses and pie
      menu. Ten scenes raise floors, no floor drops, two more scenes
      (lot 21, near 2 and `pie-open-a`) take new hashes with the same
      shares, the other 16 scenes keep their hashes, and the help window
      stays at 0 differing pixels. Across the 17 scenes showing the
      Needs panel (136 scored needs), differing arrows drop from 60 to
      41:

      | scene | frame | panel |
      |---|---:|---:|
      | lot 21, near | 99.87% → 99.88% | 99.96% → 99.98% |
      | lot 26, after the outfit | 99.80% → 99.81% | 99.59% → 99.60% |
      | `night-interior-1` | 99.67% | 99.81% → 99.82% |
      | `panel-needs-exact` | 99.12% → 99.14% | 99.79% → 99.87% |
      | `pet-dog-near-1` | 97.55% → 97.56% | 99.39% → 99.44% |
      | `pet-dog-near-3` | 97.65% | 99.38% → 99.39% |
      | `pet-kneel` | 99.56% → 99.57% | 99.66% |
      | `pet-kitchen` | 99.44% | 99.92% → 99.94% |
      | `pet-groceries` | 99.60% → 99.61% | 99.23% → 99.28% |
      | `pet-plate` | 99.37% | 99.33% → 99.35% |
  - Batch 40:
    - #576 adds the pets' second need-bar set (`+0x134`), splits
      `cSimsFramework::OnIdle` (`0x604ae6` → `0x5d5e49`) pre-tick
      interface update from post-tick draw with latched `[esi + 0x194]`
      meters, ports `0x513c39` meter rounding and `f32` color mixing,
      and folds `OBJECT_COLUMN = 1` into `sims_render::object_screen`.
      16 scenes improve (>3,800 pixels total), five scenes reach
      100.00% panel match (`pet-dog-near-1`, `pet-dog-near-3`,
      `pet-kitchen`, `pet-plate`, and lot 26 after the outfit), eight of
      the twelve framed Needs-panel scenes reach 0 Needs-panel differing
      pixels (`night-interior-1`, `panel-needs-exact`, `pet-groceries`,
      and the five 100.00% scenes), surface/objects/people floors are
      unchanged across all 28 scenes, and the help window stays at 0
      differing pixels:

      | scene | frame | panel |
      |---|---:|---:|
      | `lot96-fair-1016` | 99.82% | 99.92% → 99.93% |
      | `lot96-vendor-1031` | 99.54% → 99.61% | 99.65% → 99.95% |
      | `lot96-vendor-1046` | 99.43% → 99.45% | 99.43% → 99.53% |
      | `home-1002-after-portal` | 99.53% → 99.55% | 99.74% → 99.82% |
      | lot 21, near | 99.88% → 99.87% | 99.98% → 99.97% |
      | lot 21, near 2 | 99.79% → 99.88% | 99.51% → 99.97% |
      | lot 26, after the outfit | 99.81% → 99.95% | 99.60% → 100.00% |
      | home after the return | 99.86% | 99.67% → 99.68% |
      | `night-interior-1` | 99.67% → 99.71% | 99.82% → 99.99% |
      | `pie-open-a` | 99.13% → 99.28% | 99.25% → 99.97% |
      | `panel-needs-exact` | 99.14% → 99.17% | 99.87% → 99.99% |
      | `pet-dog-near-1` | 97.56% → 97.68% | 99.44% → 100.00% |
      | `pet-dog-near-3` | 97.65% → 97.78% | 99.39% → 100.00% |
      | `pet-kneel` | 99.57% → 99.63% | 99.66% → 99.97% |
      | `pet-kitchen` | 99.44% → 99.45% | 99.94% → 100.00% |
      | `pet-groceries` | 99.61% → 99.66% | 99.28% → 99.51% |
      | `pet-plate` | 99.37% → 99.51% | 99.35% → 100.00% |

      Lot 21, near takes an intentional −0.01% floor adjustment (+9 px
      in one Energy arrow slot, `DARK_RED` vs `RED`; all 8 need meters
      match at 0 diff px) after fixing two cancelling bugs from the
      prior baseline (truncating meters toward zero and running
      `0x4ce390` on post-tick motives).
- Done: a person's base layer is the simulation's (`World::base_layers`):
  the posture's loop or a script's clip, at the phase the simulation
  advanced it to. Over the Goths' first 3,400 ticks a person is seated
  in 94 of 226 samples, which before were posed on the standing loop;
  a full-weight foreground clip hides the difference in all of them.
- Done (Batch 10 — D3D6 parity, CAF 3D turntable, pie transitions &
  animation interpolation):
  - **Direct3D 6 raster & lighting parity (#320, #326, #351):** matched
    D3D6 pixel centres & 5-6-5 texel modulation (`0x5cf263`, `0x49f0ae`,
    #320), parallel-point room lamps & 5-6-5 texel expansion (#326), and
    default `D3DCULL_CCW` back-face culling (`0x5ce911`–`0x5d3c69`, #351),
    raising `near-r2-0712-bench` `people` from `46.16%` to **`99.67%`**
    (and `frame` to `99.99%` with #359).
  - **Pie-menu 3D head & 400 ms transition animations (#334, #356):**
    matched `Sims.exe`'s pie-menu 3D head camera, lighting, circular
    backdrop (`#334`), and 400 ms pop-in / submenu glide /
    `sqrt(0.1 + 0.9 * t)` direction ease-out (`PieAnimState`, #356).
  - **Create-a-Family 3D turntable & portrait rasterizer (#345):**
    `cWin3DView` interactive Sim preview, CAF head/body catalog
    enumerator, and 3D `BMP_ 2002..=2007` portrait renderer (`99.8%`–`100.0%`
    parity vs `User00172.iff`).
  - **`cAnimLayer::Update` per-layer `interpolate` flag (#365):**
    ported `0x597f1b`–`0x597f38` layer interpolation under x87 24-bit
    precision (`Layer::interpolate`, `Clip::apply_with_interpolation`)
    with zero `World` serialization or Goth hash changes.

## Track: lot rendering (`crates/sims-render`)

Draw a lot from the house file and the game's art: terrain, floors, walls
and object sprites, at the three zooms and four rotations, in a window.
The crate reads the simulation's world and never changes it. Milestone:
the Goth house drawn in a window at every zoom and rotation, with floors,
walls (with cutaway) and objects, and one camera compared with a
screenshot of the original.

Progress:

- Done: the crate draws on the CPU into an image with a depth buffer,
  using the original's projection. Floors, grass, walls (with the shapes
  doors and windows cut into them) and object sprites draw at every zoom
  and rotation, with walls up, cut away or down. The Goth house renders
  are pinned by digest, gated on `SIMS_INSTALL`.
- Done: `sims-viewer` shows a house (or a world saved by `sims boot
  --snapshot`) in a window, with keys and the mouse for zoom, rotation,
  floor, the three wall modes and scrolling, and saves frames as PNGs.
- Done: one camera (far zoom, rotation 0, floor 1, cutaway) compared
  with a screenshot of the original. The projection and outdoor sprites
  match pixel for pixel, and two wall bugs it showed are fixed. See the
  decisions log for what still differs.
- Done: rooms darken by their light, as the original draws them; at the
  compared camera, exact non-grass matches rose from 34% to 42% (cutaway)
  and from 40% to 47% (walls up). Lamp pools and light levels other than
  the half-light floor are unverified.
- Done: the original's grass, shading and blades read from its code;
  open grass matches the original pixel for pixel at the compared
  camera, and exact matches over the whole screen rose from 18% to 84%
  (walls up). Other zooms and rotations are unverified.
- Done: the cutaway cuts the rooms the original looks at: the last
  three rooms the pointer passed over and the selected Sim's. Doors and
  windows hide with their walls by the same mask. At the compared
  camera, the house box rose from 61% to 66% exact (67% on a booted
  world).
- Done: the wood trim along the tops of standing and cut walls; at the
  compared camera the house box rose from 72% to 76% exact (walls up)
  and from 67% to 69% (cutaway).
- Done: two more cameras compared with the original. At medium zoom
  (rotation 0) open grass matches 96% and the house 74%; objects set
  into walls are a pixel or two off. At far zoom, rotation 3, the house
  lines up but the grass matches only 13%; why is not known yet.
- Done: the grass at other rotations. The sun no longer turns with the
  camera, as in the original. At far zoom, rotation 3, open grass rose
  from 13% to 99% exact, and the whole screen from 23% to 81%.
- Done: objects sit one pixel right of the point the camera projects
  them to, as in the original. At the three compared cameras the house
  box rose from 74% to 89% (medium zoom), 76% to 89% (far zoom,
  rotation 0) and 74% to 89% (far zoom, rotation 3).
- Done: objects held by others (lamps on end tables and counters, the
  sink in a counter) stand on their holder's slot. The lamps were drawn
  on the floor, inside their tables.
- Done: wall caps, as the original's corner records lay them: a narrow
  slice of wall closes each exposed wall end, and a cut wall meeting a
  standing one keeps a full-height stub with a trim edge. At the
  cutaway camera the house box rose from 84% to 86% exact; the walls-up
  cameras rose by up to half a point.
- Done: light levels use the original's colour tables, which shift blue
  by a step; at the compared cameras the house box rose by 0.7 to 1.3
  points (medium zoom 90.4%, cutaway 87.1%).
- Done: far zoom at rotations 1 and 2, and near zoom, compared with the
  original. The geometry lines up at all of them; the house box is
  56.2% to 90.4% exact. Most misses are one room the original lit
  brighter (the shots are from later in the morning) and the Sims; an
  edge-on diagonal wall's texels also differ.
- Done (was read, not ported): the original's strip on a marked edge-on
  diagonal (ported in #297; see below).
- Done: depth in the original's own values for grass, floors, walls,
  trims and objects, checked against the game's depth buffer in the tested views (99.1%
  medium, 99.7% far, 97.2% at rotation 3; cut-wall trims since #262
  are checked on screen only). Faint sprite edge pixels
  are left out as the original does, which fixes the door jamb. Every
  compared camera rose, by 0.7 to 3.4 points.
- Done: the API for drawing people over the lot. `Depth::point` gives
  a point between pixels its depth in the same space, `Canvas::put`
  draws one pixel by the sprite rule and `Camera::project_fine_f32`
  projects without rounding. Drawn this way after the lot, people are
  hidden by what is in front of them, as in the original, whose depth
  buffer holds the lot without its people. The game uses this API for
  its people pass, between `draw_lot` and `draw_held`. How the
  original gives a person's mesh its depth is unverified.
- Done: the bay's edge-on ends. The original draws an edge-on diagonal
  wall 300 nearer, anchored halfway along it (0x4c7be2, 0x4c4907), so
  the straight bay walls' side faces show in front of it. At near zoom
  both bay ends now show the shingles (61.2% to 61.7% exact); at
  medium zoom the depth at both ends is the original's.
- Done: the side an edge-on diagonal shows (#211). As the original does
  (0x53f6c1, 0x53d93a), it shows the side facing view (−1, 1), lifted
  1, 2 or 4 pixels at far, medium and near zoom (fitted at three
  cameras and two rotations). **Unverified:** where the lift comes from
  in the original (not read).
- Done: flat grass on the empty half of a split tile (#187); the Goths'
  porch matches the original there.
- Done: which object or person drew each pixel, for clicks.
  Objects name themselves, people their object ID, and terrain, floors
  and walls nobody. `Canvas::id_at` returns the ID from the last draw
  that wrote depth at that pixel, or `None` for an untagged draw. The
  game draws the lot with `draw_lot`, draws people and the bob with
  `People::draw_on_lot`, then snapshots the IDs before `draw_held`.
  The first stage of the pointer pick uses that snapshot. The sprite
  pick uses the lot depth and the canvas's drawn rectangles (see the
  pointer-pick entry under integration, #278).
- Done: the pools of light lit lamps throw on the floor, from the
  game's `lightMap.dat`, and lit lamps drawn in full light, as the
  original does. With the world at the screenshots' time, near zoom
  rose from 85.2% to 86.1% exact and far zoom at rotation 2 from 89.9%
  to 90.1%. Pools on walls (the file's wall tables) are read in part,
  not ported.
- Done: lamp pools on straight walls, from `lightMap.dat`'s wall
  tables (grass takes none in the original). Far zoom at rotation 2
  rose from 90.1% to 90.3% exact; of the pixels they change, 70% now
  match exactly and the rest are mostly a step off.
- Done: a floor tile split by a diagonal wall takes the blade count of
  the tile drawn before it, as the original carries it from tile to
  tile. Near zoom rose from 86.5% to 87.0% exact; of the 2,402 pixels it
  changes, 2,115 now match.
- Done: the soft shadows objects cast on the floor and grass under
  them, as the original works them out and draws them. Near zoom rose
  from 86.3% to 87.6% exact, and nine in ten of the pixels the shadows
  change match the original exactly.
- Done: a split floor's halves are cut straight along the corners' row
  or half a tile in, as the original's clip rectangle cuts them; the
  dashed row along a porch's diagonal edge is gone.
- Done: marked edge-on diagonal strip (#297,
  `docs/decisions/20261120-edge-on-strip-ported.md`): pattern 252 in
  shape 9, lined up top-left and lifted as the original offsets it
  (`0x53eb6d`, `0x4c7fdb`).
- Done: cutaway masks kept from the zoom they were built at (#301,
  `docs/decisions/20261120-kept-cutaway-masks.md`, `0x468203`,
  `0x4ab992`), forwarded into `sims-game`'s `View` via
  `Update::masks_rebuilt`.
- Done: off-lot void colour follows live globals 4 (`time_of_day`) and
  10 (`house`, with `0x14148c` for house 99 and `0x1a1a1a` at night,
  #306, `docs/decisions/20261121-off-lot-void-colour.md`, `0x4aa9bd`,
  `0x4aaa26`), lifting `night-far-r0-cut-2153` `frame` 88.48% → 98.00%
  and `surface` 88.41% → 99.78%.
- Done: SPR2 sprite alpha blending uses the original's 32×32×32 5-5-5
  lookup table (`0x6e5eac`, `0x49a315..0x49a41c`, `0x4bbab8`, #309,
  `docs/decisions/20261121-alpha-blend-table.md`), lifting `objects`
  across all 8 ratchet scenes to 94.39%–99.97%.
- Done: cut doorway wall stubs skipped (`0x53e9ce..0x53ea2b`) and
  mid-run wall ends capped (`0x53de05..0x53e77c`, #314,
  `docs/decisions/20261121-cut-door-walls-and-mid-run-caps.md`),
  lifting `surface` across all 8 ratchet scenes to 99.32%–99.78% (and
  combined with #312's panel fixes, 6 of 8 scenes are now 99.00%–99.54%
  `frame`, with the remaining two at 98.37% and 98.32%).
- Done (Batch 10 — Neighborhood maps, Build previews, surface ratchet
  & swimming pool/pond water):
  - **Lot surface & wall parity (#324, #328, #359):** swapped odd-rotation
    road centre-line dashes `10 <-> 11` (#324); clipped grass columns to
    the active viewport, projected sloped objects (`0x4a9dc7`/`0x478dfe`),
    and applied diagonal trim depth offsets (#328); ported sloped floor
    shadows (`0x4adac0`–`0x4c9e38`), back-to-front wall draw order
    (`0x54045b`–`0x44054c`), and diagonal mid-run trims (`0x53de05`–`0x53ca67`)
    in #359, raising 13 ratchet floors with 0 lowered (`near-r2-0712-bench`:
    **`frame 99.99%`, `surface 100.00%`, `objects 100.00%`, `people 99.67%`,
    `panel 99.99%`**; all 8 scenes `frame 99.49%`–`99.99%`, `surface
    99.70%`–`100.00%`, `objects 99.91%`–`100.00%`).
  - **Neighborhood map renderer & hit-tester (#341):** all 6 Complete
    Collection maps (Neighborhood, Unleashed, Downtown, Vacation Island,
    Studio Town, Magic Town; `178,134/178,134` = `100.00%` lot pixels).
  - **Build Mode Part 2 previews & exact diagonal roof clipping (#356,
    #365):** terrain overlay, pool/water digging preview with coping rim,
    all 18 `GameData/Roofs/*.bmp` textures, isometric roof previews
    (`Hip`/`Gable`/`Mansard`/`Flat`), and exact split-diagonal triangle
    clipping (#365).
  - **Swimming pool (`Arry 9`) & pond (`Arry 10`) water rendering (#365):**
    pixel-verified against `House02.iff` (`h02-g.png`) across the full
    pool bounding box, plus `House08`/`House28` ponds/decks and live
    `World -> Lot::from_world -> LotCache` invalidation.
  - **Performance (#336, #339, #349):** static lot cache, two-tier
    `LotCache` (4.6–6.9× faster animated misses), Retina blit speedup,
    and shared `BaseAssets` / `ArchivePool` parallel asset loading.
- Done (Batch 27, #520,
  `docs/decisions/20261128-cutaway-lighting-and-pet-animation-parity.md`):
  - **Cutaway.**
    - The `0x85` senders are listed: the terrain tool's release, terrain
      edits, undo and redo, the terrain handler for `0xbd` / `0xbe`, and a
      debug cheat, none of them in live play.
    - Rooms whose `+0x34` is 0 are documented, not modeled.
    - `Focus::tool` stands the far walls of a tile (`0x492c14`): for the
      wallpaper tool, the clipped far end of the lowered pointer's square
      (`0x4abfa8`); for a held door, each inside part replaces the kept
      one if it is farther along either view axis, with its level
      (`0x48810c`).
  - **Wall rows** keep what an earlier row left in pattern holes
    (`0x4c4907`, `0x4c4a77`, `0x4ba6bf`).
  - **Draw order.**
    - Static objects are drawn first, by tile walk and then link order.
    - Moving objects are drawn after them (`0x4aa1d7`): definition word
      101 bit 0, or a slot list that names an animated object.
    - An object whose holder is gone stands on its own (`0x4325b5`).
  - **Not modeled:**
    - the 1 s transient "moving" state;
    - the pointer palette `+0x620`;
    - material tints (`0x5a1a8f`);
    - night critters;
    - retired rooms' stale mask parts;
    - the wall buffer's contents at a level's start.
- Next (post-v1 polish): unmodeled cutaway mask triggers (`0x85` message
  senders; rooms with `+0x34 == 0`, #301) (Batch 27, #520, above: the
  senders are traced; `sims-game` resets `masks_built_at` on a terrain
  edit, undo and redo, and Batch 46, #604, ported `0x85`'s person
  refresh; retired rooms' stale mask parts stay unmodeled); unmodeled off-screen clear
  override (`view+0x17c`/`+0x182`) and 15-bit 5-5-5 display path
  (`0x49f087`, #306).

## Track: sound (`crates/sims-audio`)

Goal: the game's sound, from files to PCM, in `crates/sims-audio`. The
simulation never depends on it; its only link is the play-sound and
stop-sounds events.

- **Done: every sound file decodes.** XA (18,155 files), WAV (285) and
  MP3 (141) from loose files and FAR archives, by the paths the sound
  tables use. XA and WAV match FFmpeg bit for bit on every file. No UTK
  file exists in the install.
- **Done: the sound tables.** All 27 modules (HIT programs, HSM
  symbols, HOT tables) and the 4 FSC ambient scores parse. Every HIT
  program disassembles, and every entry point and branch resolves. The
  files' own loose ends (155 missing samples, among others) are counted
  in a gated test. The phone ring and a footstep trace to their samples.
- **Done: the HIT VM.** `Player` takes `SoundEvent`s and renders PCM.
  The phone ring and a soft footstep render their samples bit for bit,
  and every event definition in the install (4,494, module by module)
  runs without a bad or unported instruction. Sequence groups and fades
  follow the original's code. Scripts cannot hang or exhaust the player.
  Volume, pan, pitch and ducking follow the original's formulas, and
  the output is stereo. The `render_event` example writes events to a
  WAV file.
- **Done: event kinds.** Fades, television and radio stations (built
  from their directories, as the original does), sequenced hit lists,
  `radio_next_song` and the kill events follow the original's
  dispatcher. Of the 190 events that were not plays, 29 remain, counted
  in a gated test: music modes (21), ambience modes (5), the piano,
  pausing and reloading. 12 more name no track and do nothing.
- **Done: ambient scores.** The FSC scores play as the original's score
  player does: cells picked by weight in a window around a cursor that
  the camera and the hour move, on the score's beat. The ambience modes
  (52) and the ambience half of the music modes (36) are ported, so 24
  events remain.
- **Done: live playback.** The `play` example plays events (and the
  ambience) on the default output device, behind the `playback`
  feature (cpal), off by default; tests and CI build none of it.
- **Done: the ambience's inputs.** The simulation emits its sound
  requests (`Update::sounds`), and the game plays them. The camera
  value the ambience's row follows is ported (`ambience::view`, from
  0x570c3e: the share of the screen's tiles that are outdoors, read
  through `World::outside`), and the hour is the clock's.
- **Done: pause and unpause** (21 and 22): the sounds playing are held
  where they are, but for the interface's and the main music's, and the
  live ambience stops picking cells.
- **Done: what scripts ask about an object.** `getsrcdatafield` gets the
  original's answers (0x570e61: a person's voice, age, skills,
  personality and motive 3, the hour, the size of the object's room),
  read from the lot between ticks (`sims_game::sound::sources`).
- **Done: where a sound's objects are.** Kinds 1 and 30 set a track's
  volume and pan from where its objects are on the screen (0x5730b6,
  0x57473b, 0x570e09), which the game sends with the answers, from its
  camera.
- **Done: the music modes** (36). A change of mode starts and stops the
  music tracks as the original's sound manager does (0x575170): the
  buy, build and neighbourhood lists, the expansions', the credits', the
  river loops and the slow fade into live mode. `play_trk` hands on the
  caller's arguments and `source`, and `kill_trk` ends the whole track.
- **Done: the piano** (43). The piano track plays where its object is,
  replaces the piano's instances with its track object's own object,
  and the skill track starts with the object's skill (0x573e5a). A
  track's start now also sets its levels from its arguments, as the
  track's `args` field says (0x57db01). 2 events of kinds not ported
  remain, 103 and 104, which are debug commands.
- **Done: the camera move** (33). A camera move places every sound
  track again (0x574157, #245). Hour-change kind 33 (`0x46d4d3` →
  `0x4f66bc`) is now ported in #307 and single-voice track-object
  routing in #318. **Unverified:** which other view moves send kind 33
  in the original (five senders, not all read).
- **Done: a running track played again** (#280,
  `docs/decisions/20261120-a-running-track-played-again-is-refreshed.md`).
  As in the original, a track runs one thread at most. A replay
  refreshes the running track (0x57d9b2 to 0x57d9eb). If the pause
  holds it, the start lets it go (0x57d9f1 to 0x57da12). Otherwise it
  reads `interrupt` (55, 0x57da26) and restarts the track in place
  when that register is set. So the fountain (track 1346, which never
  sets it) no longer fills the player's threads, and the Goth sound
  test's 43,200-update cap (#273) is lifted. A let-go moves the
  track's wait deadline to now and puts it last for the next update
  (0x57dc63, 0x57dc9a); `Player::run` snapshots the tracks not held
  when a block starts (0x57cf8f to 0x57cfda); an object going places a
  track others still play again (0x574688 → 0x5746d9). (Group-off
  start rejection `0x57d969..0x57d9a5` is now ported in #307, and
  track-object `target` across a kill and a start `0x57e023..0x57e028`
  in #318.) **Unverified:** live verification of run-on past `end`;
  ducking across a restart; the same-update timing of a self-restart by
  `play_trk`.
- **Done: two of #280's three review follow-ups.** A camera move
  forgets what killed tracks kept once, not once per track it places
  (0x5746d9, #292; same sounds, same order). The unpause lets go of
  tracks in the order of the original's sound object registry, not by
  number (#294,
  `docs/decisions/20261120-unpause-follows-the-sound-registry.md`,
  `sims_audio::registry::Registry`). HOT patches and tracks with
  nonzero IDs, and all station patches, register in one SGI hash map
  (0x57b33b, 0x57b676, 0x574f0e, 0x57cdd5). New IDs go at the head of
  their bucket, and the map grows from 193 buckets through the prime
  table (0x5813bd, 0x5823a5). With the install, 21,809 table IDs and
  366 station patches give 24,593 buckets. The unpause walks by ID
  modulo the current bucket count (24,593 with this install), then by
  chain order (0x57cd56). **Unverified:** the order of the
  files within one directory, and of the download directories (here,
  by name); the station patch numbers (the original takes descending
  256-ID batches from 0x400000ff).
- **Done: third #280 follow-up (#299).** Tracks, patches, track data
  and hit lists take the last registration across modules in one
  registry (`0x573312`, `0x57ce70`, `0x57d261`); a kill and replay from
  another module keeps the track object's own descriptor (track 6403).
  **Unverified:** download ordering among themselves, whether a voice
  still plays a patch destroyed while queued (`0x57ff7e`), and station
  patch ID collisions (none exist in the install). **Not ported:**
  kind 53's patch slot (`0x57fcd2`), and kind 1 cleanup / kind 30
  placement for patch objects.
- **Done: kind 25, volume-nudge countdown, and day/night loop (#307,**
  `docs/decisions/20261121-kind-25-volume-nudge-and-day-night-loop.md`
  **).** Kind 25 (`SET_ACTIVE`, `0x573c64`, confirmed not sent at
  startup — only on `WM_ACTIVATEAPP` via `0x4f7608`), the `+0x114`
  100-update volume-nudge countdown (`0x573019`, `0x574701`), the day
  and night loop (`0x57492a`, `0x574978`: `nite_loop` / `BeachLoop` /
  Downtown skip), `0x575155` (`MainMusicLoop` let-go), group-off start
  rejection (`0x57d969..0x57d9a5`), hour-change kind 33 (`0x46d4d3` →
  `0x4f66bc`), and `sims-game` live-mode entry and pause/unpause
  forwarding (`0x4ce6d2`, `0x4ce5c5`, `0x4ce5d9`).
- **Done: `end` / `return` while a note plays fades out and runs on
  (#318,**
  `docs/decisions/20261121-end-while-a-note-plays-fades-and-runs-on.md`
  **).** `0x57e3ee` → `0x57edc8` → `0x57dca3` fades `EXTVOL` to 0 at
  speed 100, sets `kill_after_fade`, and continues at `next` in the same
  update (`0x57d8b3`, run-on still awaits live verification against a
  recording). Removed `Player::ended`, added persistent stopped-track
  register banks (`Player::stopped`) and single-voice `Target::Track`
  routing.
- **Done (Batch 10 — 20 ms timer, volume sliders, streaming music,
  radio, voices & ambience):**
  - **Volume sliders, focus auto-pause & 20 ms HIT timer (#325, #329):**
    ported kinds 37–39 (`FX`/`Music`/`Vox`), 20 ms periodic HIT/fade
    execution (`0x572fc3`), and focus kind 25 auto-pause.
  - **Streaming Mode Music (#344):** all 19 Complete Collection modes
    (Neighborhood, Buy, Build, Load, expansions) with zero-stall
    streaming.
  - **Streaming Stereo/TV Radio Stations (#347):** `File`-backed
    MP3/WAV/XA streaming across all 14 stereo + 8 TV stations plus
    custom MP3 discovery and spatial attenuation.
  - **Simlish Voice Bank Index & Resolver (#350):** discovers and plays
    base and expansion `.XA`/`.WAV` voice clips with `VoiceAgeGender`
    classification, deterministic selection, and pitch-shifted
    resampling.
  - **Environmental Lot & Expansion Ambience Mixer (#357):** seamless
    looping day/night and zone crossfades driven by `AmbienceZone`,
    `TimeOfDay`, `ZoomLevel`, `outdoor_percent`, and `VOLUME_STEPS`.
- **Next (post-v1 polish):** checking rendered audio waveforms directly
  against the running original.

## Track: recording tool input (`tools/harness`)

Drive the original from a script while it is captured: click objects,
choose pie-menu entries, enter and use build and buy modes, confirm each
input from guest memory, and record it with the lot update it falls in,
so our simulation can replay it. Milestone: a capture where a scripted
input makes a Goth Sim do a chosen interaction, confirmed from memory and
recorded with its update; then buy mode and placing one object.

Progress:

- Done: `capture.py --scenario` runs a scenario file (`tools/harness/input.py`,
  documented in the harness README). Input is xdotool in the guest; the
  game's state is only read. From a fresh boot, a scenario answered the six
  welcome dialogs, clicked the porch bench, chose Sit, and the pie menu's
  push of Sit on bench 173 for person 21 was recorded before lot update
  178. The full state after update 200 holds it as person 21's active
  action.
- Done: buy mode. From a fresh boot, a scenario entered buy mode (mode 2,
  read at update 174), took the $80 chair from Seating, put it on the lawn,
  and went back to live mode (mode 0 at update 1078). The new object (ID
  262) and the budget's fall from 2542 to 2462 were read at update 878.
- Done (#285): `tools/harness/capture.py --late-watch
  FROM[-TO],NAME=EXPR[:SIZE]` arms a write watch on the captured lot
  after update FROM−1, or at entry to update 1 when FROM is 1, and
  clears it at the end of TO when TO is given; it serves watches such
  as the RNG watch late in the Goth day. A watch row's `match` records
  what QEMU's stop shows (`named`, `one_of`, `changed`, `at`, or null
  when unmatched). The capture journals the pending trap
  in `status.json` so `--resume` can recognize it. `--resume` refuses
  a run without a baseline, avoids repeating a recorded dialog-show
  stop, and repairs a torn final log row.
  **Unverified:** a live QEMU takeover; the takeover paths were tested
  only against a fake gdbstub.
- Done (#335): added `drag` scenario step and Build Mode (`sim +0x36 = 1`).
  Completed the full Batch 10 Complete Collection 1.91 oracle capture
  suite (all private under `cache/`): `goth-build-wall-floor-20261121`
  (1,200/1,200), `goth-buy-move-sell-20261121` (1,200/1,200),
  `goth-day-frame-20261121` (44,200/44,200 with 5,028 `frame` rows +
  `racc_clk`/`mort_clk` late-watch catching `0x58da4a` at u40,330),
  `nb-save-movein-evict-20261121` (5 `UserData` snapshots + 20 PNGs),
  and `caf-create-family-20261121` (`User00172.iff`, `Neighborhood.iff`,
  `Export/Alice_7.FAM`, 9 PNGs). All Buy, Build, Read, and Sit+Read
  replays run in `sims-game/tests/goth.rs`.
- Done (Batch 27, #521): chained captures across lots.
  - **Chaining.**
    - `--end-on-leave` ends a run at the first lot-update entry on
      another lot (`left_lot`).
    - `--handoff-file F` ends a run at the next entry on its own lot
      (`handoff`).
    - In both cases QEMU keeps the guest stopped there, and
      `--from-stop` starts the next run at that stop; when it targets that
      lot, the stopped entry is its baseline.
    - Commands not yet started are withdrawn at a handoff.
  - **Shots.** `shot` rows record the tick and the camera before and
    after (zoom, rotation, origin, floor, `wall_mode`). `exact` is set
    only when neither moved. `shot-dialog` saves a modal dialog.
  - **`snapshot-userdata`** tars the guest's UserData and logs each
    file's SHA-256.
  - **`--around N`** saves in full the update that observes each
    scenario command or pie push and the next `N` updates.
  - Used end to end for Scenario 1: 19 chained segments, home lot →
    visited lot → home lot, with no update lost (one run taken over with
    `--resume`). The captures stay private under `cache/`.
- Done (Batch 41, #581): hardened scripted pie-menu reads and added
  4-rotation camera projection in `tools/harness/input.py` (387 harness
  tests passing):
  - **Half-built pie-menu retries (`Runner.poll_menu()`):** retries
    transient `MemoryError` reads on mid-build menus up to
    `MENU_SETTLE_UPDATES = 10` (logging `menu_unreadable` in
    `input.jsonl`) within outer wait budgets, validates empty vs
    malformed vectors, zeroed/empty labels and non-zero leaf action
    pointers (with second-window fallback in `read_pie()`), verifies
    full menu identity and decoded action in `press_entry()`, wakes via
    `UntilPush` on push + modal dialogs, and requires both window and
    entry-vector changes in `open_submenu()` for paged-parent and
    same-label submenus.
  - **Rotation-aware `project()`:** adds `LOT_TILES = 64`,
    `rotate_fine(a, b, rotation)` matching `0x407704` /
    `Camera::rotate_fine`, `VIEW_ROTATION` (`0x6f00dc`) in
    `read_view()`, and integer floor division (`// 16`) matching
    `Camera::project_fine` across all 4 rotations and 3 zooms.
  - Deferred: pause-pair counting / safety (so chained handoff segments
    that legitimately pause or unpause once are not broken).

## Track: the interface (`crates/sims-ui`)

Goal: the game's interface drawn from the original art: the live-mode
control panel, dialogs, pie menus, and later the other panels and the
catalogs. The art goes in the original's layout, adapted to any window
size. The crate only reads the simulation. Every click becomes a
`sims_ui::command::Command`, and the host decides what to do with it.
Drawing goes into a CPU frame, so `cargo test` needs no window.

- **Done: the interface's art.** `sims-formats` reads its BMP and TGA
  files and `sims-content` reads its resource tables (#62).
- **Done: the live control panel.** The cluster (modes, camera, speed,
  clock and funds) and the strip (portraits, mood bars, the gadget and
  the Needs panel) are drawn at any window size, from a loaded world.
  Measured against a screenshot of the original at 800×600; the
  numbers are in the decisions log. The Goths' panel is pinned by
  digest at 800×600 and 1280×720, gated on `SIMS_INSTALL`. `sims-viewer
  --hud` shows it over the lot. Camera buttons move the camera; the
  other commands are printed, since the simulation cannot take them yet.
- **Done: message dialogs.** The dialog a script's Dialog instruction
  shows (one, two or three buttons) is read from the record and the
  caller's string table and drawn with the original's fonts, icon and
  button art. Measured against two screenshots of the original
  ("Magic Town", "Studio Town"). Inside the frame they match except for
  5 pixels, and the button except for its white label under the pointer.
  The frame's corners are close but not exact. "Magic Town" is pinned by
  layout and digest, gated on `SIMS_INSTALL`. `sims-viewer --hud` shows a
  waiting dialog, and its answer is printed. The layout is the
  original's, read from the exe (#219): the width is searched for a
  dialog twice as wide as tall, the text goes beside and under the icon,
  and two or three buttons are spread evenly across the text. It gives
  the measured "Magic Town" exactly. The Yes/No "Help System" dialog
  (tick 2) is checked against the original's screen (#228): the layout
  matches at 800×600. After conversion to 5-6-5 color, the pixels match
  apart from the corners. (Batch 26, #516: the corners already match.
  The frame ring is pinned against the Help System capture, with 0 of
  16,656 RGB565 codes different; a 1-pixel shift gives 2,766.)
  **Unverified:**
  dialogs with three buttons; dialogs at other screen sizes; a button
  wider than 100 pixels for a long label; the width of a leftover line (the font's
  extra, 0x60b7e2, is taken as 0); a dialog bigger than the window; the
  title box being 4 pixels wider than its text, and where the text is
  first placed (both inferred, not read).
- **Done: text entry dialogs, the interface half** (dialog kind 3,
  #226): an entry field, 64 bytes long. **Unverified:** whether anything
  replaces the starting text before the dialog shows; the byte limit
  with double-byte encodings; the field's drawing against a screenshot.
  The caret, selection and paste were ported in Batch 26 (#516), as
  `cTSWinTextEdit2` does them: Shift and Ctrl caret and word moves
  with an anchored selection, overwrite mode per field, double-click word
  selection (`0x5f2c21`, medium confidence), and copy, cut and paste
  through the `0x5d7cf1` / `0x5f477b` cleaners. Which clipboard keys 1.91
  binds is the port's choice until checked on the harness. Outside macOS
  the clipboard is the process's own buffer. #511 routes keys to a
  non-modal kind-3 field.
- **Done: the pie menu.** `sims_ui::pie` lays out, hit-tests and draws
  the menu and groups an object's actions into submenus, ported from the
  original's menu window and object picker. The window and label boxes
  agree to the pixel with two menus read from the running original
  (gated on `SIMS_INSTALL`); the drawn look is not yet compared with a
  screenshot. The host keeps a `pie::Pie` and renders the head.
- **Done: the personality panel.** The Personality button opens the
  selected Sim's five trait bars (Neat, Outgoing, Active, Playful,
  Nice) in the subpanel, laid out as the original's bar maker does
  (0x51df31). The Goths' panel is pinned by digest, gated on
  `SIMS_INSTALL`; it is not yet compared with a screenshot. The sign of
  the zodiac shows at the panel's bottom left: the one saved in the
  person's data, or else the one nearest their traits (0x4841fc). In
  the window, the
  personality, needs, job and relationship panels show the selected
  Sim's live person data, motives, skills and relationship rows, and
  follow a press on another portrait; the needs are also checked to
  follow the ticks (`sims-game` tests
  `the_personality_panel_shows_the_selected_goths_traits`,
  `the_needs_panel_follows_the_selected_goths_motives`,
  `the_job_panel_shows_the_selected_sims_skills`, in house 7, whose
  Sims have skills,
  `the_relationship_panel_lists_who_the_selected_goth_knows`). The
  game's panel reads the relationships, while that panel is open, with
  the tuning's friendship threshold, and loads the faces of everyone in
  the neighborhood's records.
- **Done: the job panel's skills.** The Job button opens the selected
  Sim's six skill bars, with the labels of what the next level of
  their career needs underlined and a line marking how much (from
  `work.iff`, through `Snapshot::with_careers`, which the game and the
  viewer call), as the original's ordinary job panel draws them
  (0x5301ca). The Goths' panel is pinned by digest, gated on
  `SIMS_INSTALL`; it is not yet compared with a screenshot. Its left
  column shows the career's icon and the level's title (wrapped as the
  original's wrapped text wraps it, 0x60b620), the salary, the
  performance and the family friends the next level needs (0x530501,
  #209). **Unverified:** the left column against a screenshot; a child
  shown at school (level 0, no icon, an empty title) is what the code
  reads, not checked on the original's screen; the font-range check in
  the line fit (0x60b898).
- **Done: the relationship panel.** The Relationships button opens the
  people the selected Sim knows, five a page with arrows, each with the
  face for the lifetime relationship, the day's and the lifetime's
  numbers and bars, and the friends and love icons, filtered by the
  family, friends and everyone buttons, as the original lays them out
  (0x51db56) and draws them (0x52838f). The host fills the list with
  `Snapshot::with_relations`. The Goths' panel is pinned by digest,
  gated on `SIMS_INSTALL`; it is not yet compared with a screenshot.
  The Superstar button lists stars, and the panel leaves out whom the
  original leaves out (#224). The viewer's panel lists the selected
  Sim's acquaintances, with the friendship threshold read from the
  program (#225). **Unverified:** the look of the enabled Superstar
  button and the Superstar list (no screenshot); what a 6 in person
  data word 32 stands for; the viewer panel's look against the
  original's.
- **Done: houses opened through `sims_vm::boot::Lot`** in the sims-ui
  tests and the viewer, replacing their stand-in for steps 17 and 18
  (#220). **Unverified:** that the original's needs panel shows the
  load's whole-number motives, not the house file's fractions; this
  follows from the step-13 scripts and is not checked against a
  screenshot.
- **Done: the house panel** (#230), the first of the other live
  panels: Size, Yard, square feet, bedrooms, bathrooms and lot size.
  **Unverified:** the panel against a screenshot of the original; the
  labels' color, and how the labels sit in their boxes. Batch 32, #551:
  the facts now count every indoor room (`0x416622` reads word `+0x34`,
  not the recount mark `+0x70`). The `panel-house` ratchet scene matches
  the original's 1836 square feet, 2 bedrooms and 1 bathroom, at panel
  99.91% after #553.
- **Done: control-panel cluster layout, friends count, and 565 blend
  (#312,**
  `docs/decisions/20261121-control-panel-cluster-and-565-blend.md`
  **).** Closes the two screenshot-ratchet panel items from #289
  (explained `8:17` vs `8:16` as `House05.iff`'s `6:30:44` start time +
  `tick = 3189` landing at `8:17:02`, and ported the `"0"` family-friends
  counter `[esi + 0x1d0]` at `0x539219`/`0x4cfcdb`), plus exact cluster
  clock formatting/centering (`0x5fe51e`, `0x539ede`), paused/idle-return
  speed button highlight in `sims-game` and `sims-viewer` (`0x53b0d8`),
  `kHelpBtn` (`4993`, `0x538f41`), exact 16-bit 565 alpha blending
  (`0x49a315`, `0x4986c6`, `0x4999ea`), and 24-bit wrapping TGA
  un-premultiplication (`0x4deb3d`, `0x4fad5c`, `0x5dff82`). Panel match
  rates across all 8 ratchet scenes rise to **98.97%–99.88%**.
- **Next:** a screenshot of an open pie menu; the dialog's corners
  (closed in Batch 26: #516 found they already match, with no blend);
  whether frames should be cut to 16-bit
  color as the original's screen is; the simulation side of text entry
  dialogs (dialog kind 3 in `sims-vm`; the VM now takes kind-3 answers,
  including non-modal ones, #504 and #511) and where the
  original stores the entered text; the job panel's blinking
  performance and its tooltips; the house panel's Layout
  (closed: the routing history, six pairs at +0x38..+0x64, was already
  ported, #428 added the rating from it, and #519 adds the read-only
  `World::routing_history()` / `Lot::routing_history()` accessors); the
  needs panel's help
  balloons with their pictures, and the balloon's 250 ms fade; the
  selection refresh's turn of the interests and gifts into the needs
  when the selected object's +0x60e is above 1 (0x51ce13, #283); the
  viewer's zoning (#283); clicking `kHelpBtn` (`0x53aaad` → `0x50e8d3`)
  and its hover state, hiding money/friends when `[ecx + 4] == 1`
  (`0x53b2a4`, `0x4cfe18`), non-residential selected-Sim family lookup
  in `0x4cfcdb`, pause button blink, 15-bit 5-5-5 panel blend path, and
  skipping TGA un-premultiplication for Magicland mist overlays
  (`0x1655`..`0x1657`) (#312); the other live panels. (Batch 26, #516,
  closed the dialog's corners, the job panel's blinking performance
  (green `0x0647` every 333 ms below zero), the 250 ms fade for Options
  help balloons (a reopen during a fade-out turns it around silently,
  `0x50fad3`), the job panel's skill balloons (`0x53074c`), and the mist
  overlays' skipped un-premultiply (`[0x6c8c3c]` cleared at `0x54228f`).
  Batch 31, #548, closed `kHelpBtn`'s modal help window: it is drawn
  with the original's geometry (`0x50e8d3`), and the pause button shows
  steady red while the window is open. Batch 34, #558, drew its
  vertical scrollbar cells: it now matches the 1.91 capture at 100.000%,
  0 of 229,646 pixels differing.)
- **Done: the gadget buttons' checks** (#283,
  `docs/decisions/20261120-gadget-buttons-need-selected-sim-house-residential-lot.md`).
  As the original's press handler checks (0x51bbe6 to 0x51be75), all
  seven gadget buttons need a selected household Sim (the panel's
  +0xe8, read at 0x51bdf2). House also checks for a residential lot
  (0x51be03 → 0x40745f). Either House refusal plays `UI_error`
  (0x51be1a); the other six buttons are silent when nobody is
  selected (0x51be6e). The check is made at the press (`hud::check_press`); a
  refused press becomes `Command::Refused`. The panel follows the
  selection (`Controls::follow`, 0x51d06e): with nobody selected no
  panel is open, and the needs open when someone is selected again.
  `sims_vm::Lot::residential` reads the idle loop's zoning check.
  This corrects the house panel decision (#230), which said that
  panel shows with or without a selected Sim. **Unverified:** whether
  a selection change always sends the household notification (here
  the panel follows the selection each frame); that +0x60e above 1
  means a pet.
- **Done:** the house panel's Upkeep rating, read as the original
  scans (0x4452eb, 0x4168d4, #240), from OBJD words 37, 38 and 67
  counted after the version; the sign of the zodiac opens its
  help balloon on the personality panel (0x51bfb3, 0x50fc30, #246).
  **Unverified:** the Goths' Upkeep of 100 against a screenshot of the
  original; whether closing the strip hides the balloon in the
  original, as it does here. Not ported: the original closes the
  balloon on a press outside its rectangle (0x51f3e5) and on certain
  focus changes (0x51d312, 0x51d354).
- **Done: the house panel's Furnishings rating** (0x416851, #271,
  `docs/decisions/20261118-house-panel-furnishings.md`): the budget's
  architecture value over its objects' value, through the curve in
  `STR#` 505. The lot statistics' object and architecture sums
  (0x416085) are ported in `sims_ui::house::Values::read`, for the
  simulation to store (see step 2's known gap); the panel reads the
  world's budget. For the Goths both values equal track 2's capture
  of update 1 (14,660 and 15,277), and their Furnishings is 58. Next
  (content): register only an ID's high-byte-0 definition in the
  catalog, skip definitions with word 16 set, and support version 137
  (0x43ba84, 0x43bd90). The install has seven word-16 definitions,
  each with its own GUID, and no high-byte variants or version 137
  definitions. The port reads US English prices only (0x47028b) and
  lacks the `CST` fallback. `Curve::parse` can differ from the
  original on malformed points and on spans the original rounds to
  single precision. **Unverified:** the panel against a screenshot of
  the original; a resource map entry whose ID or high byte differs
  from its chunk header (none in the install).
- **Needs from `sims-sim` and `sims-vm`** (this track does not add them):
  - A command intake, for example `World::apply(&mut self, command:
    sims_sim::Command) -> Result<(), CommandError>`, run between ticks,
    taking: select a Sim (object ID), set the speed, pause or run, go
    to a mode, answer a dialog (caller, button), and choose a pie menu
    entry (Sim, object, interaction).
  - The household's member order kept in the world, for example
    `World::household(&self) -> &[u32]` (GUIDs), so the portraits do
    not need the neighborhood file.
  - The game speed, for example `World::speed(&self) -> u8`.
  - A way to leave a dialog waiting: `sims boot` answers each dialog as
    it is made, so no snapshot holds one for the viewer to show. For
    example, an answer policy in the boot runner that stops at the first
    dialog without an answer and leaves it at status 0. The intake then
    answers it.
  - The frame that ran the Dialog instruction, for example
    `Dialog::owner(&self) -> u16` (the code owner's type). Today the
    interface takes the caller's top stack frame, which is right only
    while the caller waits on the dialog.
  - Each Sim's current action and its icon, for the icons over the
    portraits.

## Track: integration (`crates/sims-game`)

Goal: a first human-playable Goth house. One window runs
`sims_vm::boot::Lot` at the original's tick rate and draws the lot
(`sims-render`), its people (`sims-people`) and the live-mode panel
(`sims-ui`); clicks on objects open pie menus that queue interactions;
the panel's speed, pause and camera buttons work; the simulation's sound
events play through `sims-audio`. Done when a human can launch it, click
the fridge or the bookshelf, and watch Mortimer go and do it, with sound,
for several minutes without the lot stopping. The crate joins the others
through their public interfaces only; the simulation never depends on it.

- **Done: the window.** `cargo run --release -p sims-game` boots the
  Goths' house (`SIMS_INSTALL`, `House05.iff`) and runs it in strict
  mode at the original's pace (below). The lot, its people (hidden by
  the walls, furniture and floors
  in front of them) and the panel over both are drawn every tick; the clock, funds and needs on the panel are the live
  world's. The panel's speed, pause and camera buttons work.
  The first error stops the lot, which stays on screen as it was with
  the failure across the top. `--play` runs it in play mode instead: an
  object whose tick fails is reset and the lot goes on, and each new
  error is printed and shown across the top for a while; only a failure
  play mode does not catch stops it. In play mode the Goths' house runs
  12,000 ticks (ten minutes at normal speed) without stopping, through
  about a dozen different caught errors. In strict mode it runs the
  whole day without stopping (#233); for where it now differs from the
  original, see Progress.
  `--png <file>
  --ticks N` draws one frame without a window.
- **Done: sound output.** The window plays `sims-audio`'s player on the
  default device (on macOS; elsewhere with the `sound` feature, so CI
  needs no audio library; `--mute` turns it off). A thread renders
  22,050 Hz stereo ahead of the device and the game never waits on it.
  The ambience follows the clock's hour (global 0), and the sound
  scripts' speed register follows the game's speed.
- **Done: the lot's sounds.** Each step's sound requests
  (`Update::sounds`) go to the player as the window wakes: a door opens,
  a book comes off the shelf, the fountain tinkles. `begin_route` and `end_route` have no event in the install's sound files and play nothing.
  In #273's longer Goth sound run, the fountain started a new
  track-1346 thread every 300 updates, reaching the 256-thread limit
  around update 74,700; #273 capped the test at 43,200 updates. Since
  #280 a running track played again is refreshed, not started twice,
  and restarts in place only when its `interrupt` register is set, so
  the test runs to the end of the recording again (see the sound
  track).
- **Done: the pie menu from the simulation's listing.** When the
  pointer first reaches an object or a person, the game lists the
  selected Sim's menu on it with `Lot::pie_menu`, which changes the lot
  as the original's listing does; a click opens it. The entries are
  those whose check passes, named as the check tree named them or else
  by the TTAs strings of the table they came from, with "*" before such
  an entry with flag 0x80; choosing one queues the offered action with
  `Lot::pick`. Where the simulation has
  not ported something the listing needs, the menu falls back to every
  entry of the table, queued by menu number, and the note across the
  top says why; any other failure shows no menu. Escape closes the menu.
  The menu is drawn as the original's pie, with `sims_ui::pie` (#157):
  the labels around the click, a name with a `/` in a submenu, at most
  12 shown; a test clicks the fridge and chooses Have A Snack from its
  pie. In its middle is the head of the Sim the menu is for, as posed
  now, drawn by `sims-people`'s rasterizer from in front (its camera,
  light and size are ours, not compared with the original's). The simulation lists the fridge itself: in the morning the house
  loads in, Have A Snack, Have Quick Breakfast, Have Breakfast and
  Serve Breakfast.
- **Done: a Sim doing what he is told.** Have A Snack queued on the
  fridge at tick 51 (the snack order, run 2026-11-15 on main d46c93ab,
  in play mode and in strict mode alike): Mortimer takes the order at
  tick 150, the fridge makes the snack (object 263) at tick 615, he
  takes it at 748, pays 5 at 820 and eats it (menu 2 on the snack) while
  his hunger goes from 94.5 to 100.0 (tick 936); at 1088 the snack goes
  off the lot and at 1136 it is deleted, and he is free again. He goes
  on to other things (object 71 at tick 1497, object 132 at 2292).
  The play-mode snack test (#235) lit fires before #244; on main it now
  runs to step 15799 without an error or a fire.
  Without an order, strict mode runs the whole day (#233).
- **Done: a player's order from the window, in play mode.** With
  `--play`, the pointer on the fridge lists its pie, a click opens it,
  and Have A Snack queues the action the listing offered. A Goth test
  drives this through the game's input layer: the action queued is the
  scripted order's, and from step 205 the lot is the scripted lot hash
  for hash through the snack's end at step 1136, with no error caught.
  (It was from step 150, when Mortimer takes the order, until #290's
  second check of the chosen entry; the snack's frames start with
  what that check left.)
- **Done: the speed and the pause.** The panel's speed buttons set the
  simulation's speed as the original's setter does (`0x46d697`, globals
  16 and 18, `sims_sim::speed`): 760, 924 and 994. The window ticks at
  the setter's period for that speed: 42, 14 and 2 ms. The pause button
  and space set global 17 (`0x46d813`, `0x46d83a`), and the lot goes on
  ticking with its clock standing, as the original's does: every pass is
  a partial one. The Goths' house runs 200 such ticks in strict mode.
  The idle loop's own speed is ported too (`0x46d9d6`,
  `World::idle_speed`). On a residential lot where nobody holds the
  speed (`0x442f9b`, presumably everyone away or asleep), it runs at
  1000 and keeps the speed to go back to in global 18. It goes back once
  someone holds it. The window follows: 1 ms a tick at 1000.
- **Done: selecting a Sim.** A press on a portrait selects that Sim
  (0x4cf9c4, 0x445449, between ticks), in strict mode as in play mode:
  the Sim selected before is deselected and its animator refreshed at
  the tick count (0x58da12 with 0, now ported), the indicators move,
  and the panel, the queue and the pie menus follow the new Sim. A
  second press on the selected Sim's portrait centres the view on her
  (0x434ced; the original's slide is left out). Both play `UI_click`.
  A Goth test switches to another Goth through the window and orders
  her a snack from the fridge's pie. She takes it (#233, whose test then ran through tick 509). At tick 455 Mortimer's route to a door
  already used by one of his routes fails normally (0x45b176). At tick 510 the Traveling Salesman is reset mid-walk; the reset
  removes his playing clip at once (0x586b63, #263), and the strict
  test runs through tick 540. The switch is recorded in
  `goth-switch-cancel-order-20261115`; comparing against that recording
  is open.
- Done: the two-stage pointer pick (0x48c9be, #278,
  `docs/decisions/20261119-pointer-pick-is-the-originals-sprite-pick.md`)
  replaces the two-pixel reach that #133 introduced and #260 kept.
  `pick::noted` takes a person or the bob on the shown level from the
  IDs saved after the people pass and before `draw_held` (#279), so a
  Sim behind the backrest of the bench they sit on is still picked.
  The original notes the last 3D draw that changed the depth at the
  pointer (0x5863eb, 0x590ebd). Otherwise `Lot::sprite_pick` (0x4aa713)
  starts from our lot depth or a ground-plane fallback and tests drawn
  rectangles on up to 21 tiles, the start tile included, with an
  eligible-object fallback on that tile. A tile of a multi-tile object
  is picked as itself, and the simulation sends its interactions on
  (0x435286). **Unverified:** which depth buffer the original reads,
  and when; our unprojection beyond the objects checked; the view's
  tile bounds; which level is taken where several fit; and the
  fallback on slopes. The original's sprite pick also tests the 3D
  rectangle at +0x170 for people and the bob (0x438f1b, #290); the
  rectangles the harness actually supplies remain unverified (see
  step 4's pick-reach work).
- **Done: answering a dialog from the window.** A dialog with a choice
  waits for the player: the lot stops before the tick that shows it,
  the dialog is drawn from the world as that tick left it, and a press
  on a button answers it and the tick runs again with the answer
  (`Lot::wait_for_answers`, `Lot::answer`). The Help System's dialog at
  tick 2, answered No from the window, gives the lot `--answers 3`
  gives, hash for hash, through tick 200. `--answers` still answers
  first, and `--png` answers No to the Help System by default.
- **Done: the panel follows the lot.** Every frame the panel reads the
  world as it is: the clock (globals 0 and 5), the household's funds,
  the portraits with the selected Sim's lit, and the selected Sim's mood
  bars and needs meters. A Goth test queues the snack and runs 850 ticks:
  the funds go from $2,542 to $2,537 when Mortimer pays, the clock moves,
  and the hunger meter is his hunger. The pointer on a portrait shows
  that person's first name (catalog strings, `OBJD` word 41) in a box
  over it; that box is ours (**unverified**).
- **Done: the action queue.** The selected Sim's running and queued
  actions show as icons in the top left, framed as the original frames
  them, and a press cancels one (`Lot::cancel`, 0x45d5f8) with the
  original's sound. An object's icon shows its type's catalog picture,
  from the thumbnail its file ships; the original's render of a missing
  thumbnail (0x4e57a6) is not ported. The icons do not slide into place.
- **Done in play mode: a second order, and cancelling either.** Through
  the window, the snack from the fridge's pie and then Water from a
  plant's: the water waits behind the snack, its icon second. A press on
  the water's icon takes it off. A press on the snack's icon while
  Mortimer eats cancels it: he puts the snack down in front of him (Drop,
  opcode 5, 0x454430, now ported) and goes to water the plant. A cancel
  while he walks no longer stops on 0x45b3eb (#233): the route stops at
  the walk's next step (0x58eeeb). On the way to the fridge he is free
  at step 183; with the snack he puts it down at (280, 456) and is free
  at step 913. **Unverified.** The walking cancel still awaits
  comparison with a recording.
- **Done: saving and going back to a save.** A lot saves between steps
  and restores into a lot loaded from the same house, stepping as the
  saved lot would (#231). In the window F5 saves the lot and F9 goes
  back to the save, one save per house, kept in a REDB file (#232).
  These saves are not the original's house file, and the original
  cannot open them. Restore checks the loaded-world hash. Changes to
  code or tuning that leave that hash unchanged go undetected.
  **Unverified.** Whether a restored lot steps the same way under
  changed code or tuning, and what happens to a long sound already
  playing when its object is gone after a restore. Next,
  if wanted: a save/load panel with named slots.
- **Done (Batch 10 — Complete Collection UI panels, Buy/Build, CAF,
  Neighborhood, Travel, Saves, Photo Album, Cheats & Co-op):**
  - **Live-mode subpanel & HUD parity (#322, #327, #331):** money
    visibility, non-residential friends, pause/ultra-speed blink, help
    button, pet Personality/Skills subpanels, GUID selection, Report
    Card, Superstar Fame subpanel, and live help balloons.
  - **Buy Mode & Build Mode Parts 1–2 UI (#332, #337, #342, #358):**
    catalogs, placement cursors, Hand tool, Walls/Floors/Wallpaper/Doors/
    Windows/Terrain/Water/Pool/Roof subtools, `GameData/Roofs/*.bmp`
    swatches, unified Undo/Redo, and narrow-viewport 4×3 reflow (`< 620 px`).
  - **Options panel & native interactive dialog chrome (#338):**
    `cWinOptions`, `cTSWinMsgBox`, `cTSWinGenDlg`, `cWinEditLotInfo`,
    `cTSWinTextEdit2`, `cTSWinBtn`.
  - **Neighborhood, Family Bin, Create-a-Family & Travel UI (#344, #346,
    #350, #353):** Neighborhood top bar & Family Bin (`cWinPickFamily`),
    Create-a-Family/Create-a-Sim (`sims-ui::caf`, 25-pt personality,
    live zodiac), 19-bitmap Loading Screen (`sims-ui::loading`), Travel
    Destination Chrome (`sims-ui::travel`), Travel Shop/Wardrobe/Pet/
    Magic Picker (`sims-ui::shop`), Save/Autosave Manager
    (`sims-ui::saves`), and `Ctrl+Shift+C` Cheat Console
    (`sims-ui::cheat_console`).
  - **Photo Album & Co-op Multiplayer UI (#347, #357):** `cWinPhotoAlbum`
    modal storybook viewer/editor (`sims-ui::album`) and Co-op Lobby &
    HUD Overlay (`sims-ui::coop`).
- **Done (Batch 10 — Playable v1 Complete Collection Application Shell,
  Persistence, Travel, Performance & Co-op Multiplayer):**
  - **Camera & input replays (#321, #323):** native portrait centring,
    multi-tile averaging, scroll limits, and Read / Sit+Read oracle replays.
  - **Buy Mode & Build Mode Parts 1–2 end-to-end (#332, #337, #342,
    #356, #358, #367):** catalog purchase, Hand tool move/sell/depreciation,
    walls, floors, wallpaper, doors/windows, plug-in `.flr`/`.wll`,
    terrain raise/lower/level/grass, ponds, swimming pools, roofs with
    `HOUS 0` baseline, live previews, and unified Build/Buy Undo/Redo
    verified against 1,200-update Buy and Build oracle replays.
  - **Performance Parts 1–3 & hybrid redraw pacing (#336, #339, #349,
    #354):** CoW `World` (22.9× clone speedup), 2.78× faster 43,200-tick
    VM run, two-tier `LotCache`, bounded `ArchivePool` + parallel asset
    load (`Game::open` initial `3,769 ms → 341 ms` **11.0×**, warm
    `2,497 ms → 311 ms` **8.0×**, `sims-game --test goth` **2.85×**),
    and `RedrawPacer` (display-refresh interactive / 60 FPS passive cap,
    eliminating Ultra-speed 100% CPU spin).
  - **Multi-neighborhood REDB persistence, migrations, autosave & CAF
    (#343, #352, #355, #364):** multi-neighborhood REDB store, lot
    lifecycle (import, Save & Leave, re-entry reconciliation, Move-In
    with Simoleons + MagiCoins, Evict, Bulldoze), explicit forward schema
    migrations (`NEIGHBORHOOD_FORMAT v1→v2→v3`, `Saved FORMAT v6→v7→v8`),
    crash-safe rotating `AutosaveStore`, atomic single-transaction CAF
    (`User%05d.iff` synthesis, `.FAM` export/import), `PhotoAlbumStore`,
    and persistent custom lot map thumbnails (`NEIGHBORHOOD_LOT_THUMBNAILS`).
  - **Away-From-Home Travel Destinations across all 5 expansion zones
    (#361, #363, #366, #367):** Downtown, Vacation Island, Old Town
    community, Studio Town, and Magic Town travel engine with `TRVL`
    crash-resume/abort recovery, 3-way neighborhood merge, community-lot
    Build/Buy editing, and live destination-lot VM stepping.
  - **Integration Waves 1–2 (#354, #362, #367):** playable default
    Neighborhood shell, startup `migrate_all()`, background CoW REDB
    save/autosave worker, `SaveManagerDialog`, end-to-end 3D CAF,
    `Ctrl/Cmd+Shift+C` Cheat Console, 400 ms pie transitions, streaming
    Mode Music / Radio / Ambience / Simlish Voices, native Loading
    Screen, Photo Album modal with lazy hydration, persistent map
    thumbnails, Travel Destinations shell, and Shop/Wardrobe picker.
  - **Co-op Multiplayer v1 end-to-end (#348, #360, #368):**
    `crates/sims-net` deterministic lockstep protocol + `iroh 1.5.0`
    QUIC P2P transport (`simscoop1...` tickets, `FileManifest`, chunked
    `"SCOP"` v2 snapshots, failover), per-player VM globals (`Global 3`,
    `camera_rotation`, Mode `Global 19`, multi-reason pause, throwaway
    pie menus, `Lot::apply_coop_batch`), and Wave 3 live Co-op shell
    (`IrohBridge`, `CoopLobbyDialog`, `CoopHudOverlay`, remote-player
    plumbobs, drift resync, CLI `--host`/`--join`, and 2-client E2E
    `MemoryMesh` + `IrohTransport` QUIC loopback tests; single-player
    bit-for-bit unchanged).
- **Done (Batch 11 — Playtest Polish, 0/1,833 Complete Collection Sweep,
  Special Panels & `sims-antics` Clean-Room Compiler):**
  - **Interactive UX polish & play-mode defaults (#370):** removed floating
    `CamViewAlbum` overlap from the Live Mode clock, gated maroon diagnostic
    top bars behind `--debug` (surfacing real errors via native modal OK
    dialogs), made interactive desktop launches default to graceful play
    mode (`--strict` opt-in; programmatic & `--png` unchanged), disabled
    synthetic yellow hover outlines during idle Neighborhood browsing, and
    added 5 Hz water ripples, 275 ms hover-card debounce, and 350 ms cubic
    ease-out portrait double-click camera pan.
  - **Neighborhood/CAF pixel parity, hover roof fade, native `cWinCamera` &
    UI pixel ratchets (#371):** removed the `Current.bmp` top-bar plate blit
    (**41,600 / 41,600 = 100.00% bit-exact** vs 1.91 `01-nb-clean.png`),
    lifted CAF Family (`96.18%`) and Create-a-Sim (`95.33%`) chrome parity,
    added 300 ms native hover roof cross-fade (`HoverFadeState`), built the
    authentic Complete Collection `cWinCamera` subpanel (`STR# 140`), added
    temporal fade/slide helpers (`BalloonFadeState` 250 ms, `DialogFadeState`,
    `QueueSlideState` 500 ms), and locked in automated 1.91 UI & hover pixel
    ratchets.
  - **Special `Dialog` kinds `5..=15`, `Saved::FORMAT = 9` & 0/1,833
    Complete Collection interactive object sweep (#373, #374):** ported all
    11 special `Dialog` panels (`5..=15`, fixing the Goth Magic Hole kind 13
    crash), paired `Generic Sims Call` routines `14` & `35`, co-op special
    panel lockstep (`COOP_SNAPSHOT_VERSION = 3`), and `Saved` v8->v9
    migration; swept 3,103 objects / 1,833 unique pie-menu interactions
    across 9 base + expansion lots and ported all 3 remaining root causes
    (`Idle For Input` declined-push cancel `0x45dc90`, Superstar star-marker
    pool `0x447a82`, `Animate Sim` global clip sources 1 & 2 `0x58944b`),
    achieving **0 / 1,833 `Trap::Unsupported`** hits across all 8 active lots
    while keeping the 43,200-tick Goth hash bit-exact.
  - **Live shell wiring (#376):** wired all special `Dialog` kinds `5..=15`
    (single-player destination travel including Magic Hole -> Magic Town,
    wardrobe/pet/neighbor/charm pickers, inline Spellbook/Cookbook modals,
    and co-op lockstep answers), native `cWinCamera` subpanel with snapshot
    size cropping, 300 ms Neighborhood hover roof cross-fade, and temporal
    UI animations cleanly into `sims-game`.
  - **Clean-room `sims-antics` compiler & `open-pack/` foundation (#372,
    #375):** added zero-external-dep `crates/sims-antics` (two-tier `.antics`
    DSL + `object.toml` compiler, checked `BHAV`/`OBJD`/`OBJf`/`BCON`/`STR#`/
    `TTAB`/`SLOT`/`PALT`/`SPR2`/`DGRP`/`FWAV`/`FAR` encoders, procedural
    isometric sprite & WAV generators, and CLI `check`/`build`) with
    **100% in-memory byte-for-byte round-trip parity across 1,255 Complete
    Collection IFFs / 28,690 BHAVs** (zero original bytes committed), plus
    10 original plain-text `open-pack/` objects (`0x7F00_0001..=0x7F00_0040`:
    bench, cot, basin, multi-tile double bed, fridge -> counter -> stove ->
    meal-plate cooking chain, interactive wall phone, and repairable privacy
    shower with guard trees) verified live in `sims-vm` with 0 traps.
- **Done (Batch 12 — Performance Part 4: Strictly Correctness-Neutral
  Speedups Across VM, Render, Startup, Audio & Storage):**
  - **Assets, audio, app event loop & cross-lot startup caching (#378):**
    streaming/zero-copy `Iff::scan_types`, cached `ArchivePool` lengths
    (`Catalog::build_with_pool` **1.55×**), zero-allocation real-time audio
    mixer (`render_stereo_into`, shared `Arc<SoundFiles>`, `Mixer::open`
    **1.63×**, **0 allocs/block**), exact `App::next_deadline` idle sleep
    (**0 wakeups/sec** vs 200/sec), dirty-gated `Arc<Snapshot>` sound feed,
    zero-clone co-op HUD selection override, parallel `NeighborhoodShell::open`
    (**1.83×** warm), cross-lot `InstallAssets` cache (`Game::from_loaded_lot`
    **2.01×**), and SHA-256-cached full save validation.
  - **VM hot loop, routing, paged CoW & REDB V2 storage (#379):**
    read-guarded `Frame::TREE_FLAG`, cached `Machine` active frame &
    `ProgramFast` tuning/duplicate-GUIDs, incremental `sync_top_frame`,
    16×16 spatial routing grid + exact-tie-break A\*, zero-alloc streaming
    `Sha256Flavor` `World::hash()` / `coop_world_hash()`, paged 64-entry
    `CowMap<u16, V>`, CoW `same_lot`, and compressed V2 REDB persistence
    (**>3–4× smaller** saves/albums/thumbnails, full V1 read compatibility)
    — taking the 43,200-tick Goth day from `2.84 s → 1.52 s` (**1.87×**
    wall clock, bit-exact hash `df6eb544...`).
  - **Sprite spans, multi-threaded bands, 3D people cache & neighborhood
    cache (#380):** precompiled active sprite row spans + hoisted `Light`
    LUTs, safe multi-threaded horizontal-band rasterization (`std::thread::scope`,
    0 differing pixels across 1/4/8 bands; uncached lot pans **3.15–6.98×**
    faster), 3D People scratch reuse & pose caching (**1.25×**), Neighborhood
    65,536-entry `brighten_565` LUT + static base-layer cache (**19.09×**
    faster hover fades, `6.00 ms → 0.31 ms`), and row-sliced UI `Frame::draw`
    (**3.84×**).
  - **Wave B `Canvas`/`Frame` compaction, zero-copy picking & fast present
    (#381):** compacted `Canvas` (`u32` color, `u16` depth, `u16` IDs — 8 vs
    11 B/px), zero-copy `LotCache::last_lot_depth`, sparse `<40 KB` per-Sim
    `people_ids` picking (0 `Game::under` mismatches), `memcpy` 1× blit
    (**2.49×**), pure-`u32` 2× blit, and `age() == 1` partial present —
    delivering a further **2.00×** steady `Game::render` (`1.369 → 0.683 ms`),
    **3.01×** uncached pan (`6.569 → 2.184 ms`), **−57.7%** steady-state
    memory traffic, and **−41.4%** resident buffer RAM with `8/8 ratchet: ok`
    and zero new crates.
- **Done (Batch 13 — Complete Collection Polish, Formal `sims-antics` Verifier
  & Dual-Mode Standalone `open-pack/` Boot, #383–#387):**
  - **UI polish, fast Save Manager, live 3D Try-On & paginated reference books
    (#383):** zero-decompress `AutosaveStore::list_saves_metadata` cutting Save
    Manager listing from `11.93–12.16 ms → 0.84 ms` (**14.2×** faster), live 3D
    Sim "Try On" preview (`sims_people::caf_preview`, ±45° rotation) in
    Wardrobe/Charm/Boutique/Studio shops, native 9-slice paginated
    `ReferenceBookDialog` for Spellbook/Cookbook (`Dialog` kinds `12`/`15` from
    `GameData/magic.iff`), Neighborhood top-bar secondary actions
    (`ToggleRezone`, `ImportFamily`, `OpenCredits`, `OpenWeb`), and exact caret
    blink deadlines.
  - **Formal `sims-antics` safety & trace-equivalence verifier + 20-object
    standalone `open-pack/` (#384):** pure-Rust static/symbolic safety prover
    (`sims-antics verify`, **20/20** `open-pack/` objects passing with **0
    violations**) and CFG product-graph trace-equivalence verifier
    (`sims-antics equiv`), in-memory structured high-level lifter proving
    **14,692 / 14,692 (100.0%)** real Complete Collection BHAVs `Equivalent`
    (**0 counterexamples, 0 inconclusive**, 0 bytes written to disk), plus 10
    new clean-room objects (20 total covering all 8 motives), procedural `.flr`
    floors & `.wll` walls, and starter cottage `House01.iff` + 2-Sim `Sunvale
    Household` + `Neighborhood.iff` validated end-to-end in `sims-vm` (**0
    traps**).
  - **Native VM live cheats, warm `VmInstallCache`, 600-tick deep expansion
    sweep & REDB v4 CAF surnames (#385):** `Lot::set_move_objects` /
    `add_funds` / `set_hour` preserving Buy/Build undo history, thread-safe
    `VmInstallCache` accelerating warm `House05` `enter_lot` **277.4 → 60.4 ms
    (4.59×)** base and **260.0 → 56.1 ms (4.63×)** saved at bit-identical
    `World::hash()`, 600-tick 6-lot deep expansion sweep (`2,591` objects,
    `1,239` entries) burning unsupported hits down **54 → 10** (**0**
    non-presentation unsupported, **98.9%** clean) via active-route-target
    deletion (`0x440fff`) and Scope 24 `family_flags` (`Saved` v10), native
    `StoredNeighborhood` v4 `family_surnames`, and `AutosaveStore` SHA-256
    validator fast paths.
  - **`sims-game` integration & dual-mode zero-asset standalone `open-pack/`
    boot (#386):** wired native `move_objects`/`rosebud`/`klapaucius`/`set_hour`
    cheats, `InstallAssets + VmInstallCache` caching (**2.33×** over
    `InstallAssets`-only; **~3.0×** vs uncached `enter_lot`), atomic single-txn
    REDB v4 CAF surname migration retiring `.caf-names.tsv` writes, single-hash
    SHA-256 autosave validation, and dual-mode standalone `open-pack/` boot
    (`--open-pack` or default when neither `<install>` nor `SIMS_INSTALL` is
    set, plus `--open-pack --png`) with clean-room procedural UI chrome & 5×7
    font (`Art::clean_room_procedural()`), directional 2D procedural Sims +
    plumb bob, and synthesized WAV playback (`7/7` CI tests passing without
    `SIMS_INSTALL`; Goth 43,200-tick hash `df6eb544...` and `8/8 ratchet: ok`
    unchanged).
  - **Stdout-only `sims-antics lift` CLI inspector (#387):** interactive
    `.iff`/`.far` inspector (`--list`, `--entry`, `--filter`, `--tree`, `--raw`,
    `--verify-equiv`) with strict stdout-only/FIFO-safe I/O, Windows-1252 case
    resolution, and byte-exact raw round-trip hardening (`49/49` tests passing).
- **Done (Batch 14 — Playtest UI Fixes, Play-Mode Recovery, UI Honesty Audit
  Wave 1, `.antics` v2 Tiers 1–3 & `.air` 49/49 Primitives, #389–#399):**
  - **Neighborhood resizing (#389):** an `800×600` minimum logical window,
    floor-rounded HiDPI scaling, and outer framing at any viewport size. The
    native `≤800×600` and `1024×768` paths stay bit-exact.
  - **Play-Mode recovery and `0x0a` deletion parity (#391):** fixes the Goth
    Play-Mode "Lot Stopped" crash (`object 383: missing object`). It ports the
    native indicator unregistration (`0x447d8b`), adds existence checks in the
    cancel walks, removal and placement, scrubs deleted IDs from routes, and
    makes `placement::Cursor` cycle-safe. Play Mode now recovers in place from
    end-of-update, midnight-rollover and grass-growth faults. A 50,000-tick
    Play-Mode Goth test crosses midnight. Strict mode is unchanged (43,200-tick
    hash `df6eb544…`).
  - **HUD and hotkeys (#392):** the widescreen mood gadget stays anchored, and
    the native `BackPatch.bmp` (`2036`) wedge removes the gray patch beside the
    Camera button. Also ports the `Sims.exe` 1.91 hotkeys and adds a strict
    text-input guard.
  - **Build/Buy/Travel fixes (#394):**
    - Build catalog: `OBJD` word-69 tool mapping and `CTSS` offsets.
    - Buy Mode: the 100 px `PanelBack.bmp` strip.
    - The 4-way Roof/Walls radio group.
    - Graphical destination-map pickers for VM `Dialog` kinds 5/7/8/11/13.
    - Widescreen balloon continuity.
  - **UI Honesty Audit Wave 1 (#397):**
    - Native Interests and Gifts panels.
    - All 5 commercial expansion Buy catalogs, plus all 20 `STR# 160` rating
      labels.
    - 9-slice `PopupInfoTiles.bmp` hover cards.
    - Options buttons no longer overlap.
    - `Destination::OldTown`.
    - Read-only `0x44bf1a` dialog token substitution, with the 1.91 icon modes.
    - Two `sims-vm` follow-ups are recorded in the ADR.
  - **`.antics` v2 (#390, #393, #395, #399):**
    - The `.antics` → `.air` → `.iff` two-layer compiler (#390).
    - All 20 `open-pack/` objects migrated to v2, retiring `object.toml` (#393).
    - Tier 1–2 language features (#395): defaults, declarative locks, template
      interaction inheritance, `fn -> i16`, named/default parameters, `Skill`
      indexing. These bring the pack to 1,410 lines, down 46.8% from v1.
    - Tier 3 (#399): `match dialog`, `enum`/`bitflags`, typed cross-object
      refs, autonomy guards, lifecycle hooks, compound expressions.
    - The pack has 0 safety violations throughout.
  - **`.air` expansion (#396, #398):**
    - Removed the all-or-nothing fallback cliff: unmodelled opcodes fall back
      to inline raw ops, and labelled-CFG decoding is added.
    - Strict padding by default, with `--relax-padding` to strip it.
    - All 49 of 49 Sims 1 primitives are named.
    - `while true`/`break`/`continue` loop structuring.
    - Optional symbol comments in the lift.
    - 28,690 / 28,690 BHAVs round-trip byte-exact and prove `Equivalent`.
    - Next: PR 3, a symbolic live-output equivalence verifier and
      `sims-antics verify-equiv`.
- **Done (Batch 15 — UI Honesty Wave 2, Harness Runtime Rebuild, Legacy
  Mining, Magic Town Arrivals, Native Destination Bar, #401–#409):**
  - **UI Honesty Audit Wave 2 (#401):** native special panels and shell
    dialogs. The UI oracle tour (`SIMS_UI_ORACLE`) is now a ratchet gate in
    `cargo test`, next to the pixel ratchet.
  - **Harness runtime (#403):** `build_runtime.sh` rebuilds the guest
    kernel and initramfs from the guest disk, restoring the emulator
    harness after the old runtime was lost.
  - **Legacy mining (#404):** all 10 `legacy/` crates were audited (ported,
    deliberately dropped, or still to mine), and `sims-kernel`,
    `sims-tools` and `sims-fixtures` were removed. Citations to deleted
    crates use the `legacy-final` tag. Per-crate deletion continues only
    after an audit shows nothing left to mine
    (`docs/decisions/20261123-legacy-crate-by-crate-cleanup.md`).
  - **Magic Town arrivals (#408):** ports Generic Sims Call 21 (`0x45098a`)
    and 3. The Magic Town ped marker's missing routine 21 had faulted every
    ~21 ticks and re-placed the arriving Sim (the user's "stuck and
    teleporting" report). The residual unported routines are tabled in the
    ADR.
  - **Native destination top bar (#409):** removes the invented lodging
    tabs, Vacancy badge, switcher and filter strip from the four
    destination neighborhoods (user report). Draws the native banner
    `5422` and the native buttons, with Magic Town's press-triggered Move
    In and Bulldoze, captured-press semantics, and per-destination credits
    music. A whole-frame shell pixel test guards against shell-drawn
    chrome.
  - **The maintainer's 2026-11-23 decisions:**
    - Hand-written `.antics` need only be proven *behaviourally* equivalent
      to shipped trees, not byte-identical. A Fridges pilot (hand-port
      `Fridges.iff`, prove each tree with `equiv` / `verify-equiv`) starts
      once #402 merges.
    - A one-table instruction-layout refactor of `sims-antics` follows
      #402 and #406. It merges only if clearly shorter and cleaner, with
      round-trip and equivalence verdicts unchanged; otherwise it is
      discarded.
    - The lost captures `goth-ticks-20261114-long` and `-to1000` are not
      re-recorded: `goth-day-20261115` and `goth-rng-4155-20261118` cover
      them.
- **Done (Batch 16 — travel through routine 17, saves and the Buy catalog,
  the `.antics` v2 toolchain, one test binary per crate, #402–#452):**
  - **Travel (`sims-vm`, `sims-game`):**
    - Arrivals:
      - Downtown arrivals bring back the companion (Generic Sims Call
        19, #411).
      - The traveler leads the destination's family and arrives off the
        lot, so the marker no longer snaps it back (#414).
      - A date's companion comes back home via routine 20 (#443).
    - Departures:
      - The phone's Go Downtown, and Generic Sims Calls 17, 20, 22, 23
        and 25 (Downtown townies), with departure tokens (#426).
      - Departure tokens for every destination, and Generic Sims Call 24
        (the outfit editor, #430).
    - The game shell:
      - It carries out the trips scripts ask for between ticks (#431).
      - Trip requests can be cancelled, the shell passes the picked
        transport and the answers, and a trip home goes through routine
        17 (#436).
      - Trip requests and `Neighborhood.iff` saves happen in the shell
        (#442).
      - Every shell trip uses the warm VM install cache, and Go
        Somewhere Else (`0x1016`) on a destination travels on (#452).
    - The VM's other fixes in #443:
      - destination-to-destination travel;
      - route-cache invalidation at go-live and on door moves;
      - the day turn's architecture value (+0xa4).
  - **The VM's legacy backlog (#407):**
    - community reseed, indicator star pools, named icons, sort, career
      titles and `cAverageHistory`;
    - co-op `PROTOCOL_VERSION` 2, so a protocol-1 `Hello` is turned away.
  - **Neighborhood saves (`sims-sim`, `sims-content`, `sims-vm`):**
    - Neighborhood open uses up the imported files, with preview
      inventories, pool rules and lazy skeletons (#423).
    - The `Neighborhood.iff` writer (0x4252cc) is byte for byte the same
      as recorded saves (#429).
    - Save inputs persist in REDB, the store saves through `NTemp.iff`,
      and FAMI #0 is read by chunk ID (#435).
    - A `.FAM` file's FAMh moves in with its family: the API came in
      #441, and #451 commits it in the same transaction as the `.FAM`
      Import and the Patch open.
    - The factory has a creation-depth guard, `MAX_CREATION_DEPTH = 16`
      (#451).
  - **Buy catalog (`sims-content`, `sims-ui`):**
    - Eligibility, CATS/CTSS text and category labels match the 1.91
      builder (#441).
    - `sims-ui` takes its listing and text from `Catalog::buy_entries`
      (#452).
  - **The interface (Track 1):**
    - Wave 3 of the UI honesty audit (#405): native catalog order,
      rendered thumbnails, choice dialogs, the album, roof arrows and the
      phone book.
    - Wave 4: the live subpanels at native parity with the Layout rating
      (#428), the needs-bar trend arrows and the native lot card (#437).
    - What a Sim holds is drawn at its hand, not its feet (#413), and
      checked at the hand in play (#442).
  - **The `.antics` v2 toolchain:**
    - The language (Track 8):
      - Maxis interop (#415);
      - PRs D–H (#418, #422, #427, #433, #440);
      - `lower/` split into modules over a typed MIR layer, byte for byte
        the same (#445);
      - the R3 lowering and MIR fixes (#450).
    - Tools (Track 9):
      - the canonical `fmt` and the validated `lift --v2` (#421);
      - `sims-antics lint` with 13 rules (#424);
      - three rounds of fixes keeping `fmt`, `lint` and `lift --v2` in
        step with the language (#432, #439, #444).
    - The equivalence verifier (Track 7):
      - live-output BHAV equivalence and whole-file `verify-equiv`
        (#402);
      - pad clauses (#417), library argless trees (#419), `--behavioral`
        (#420), and domains with a 2–7× speed-up (#425);
      - pilot upgrades (#434), then verifier rounds 2 and 3 (#438, #446);
      - #446 adds the `sims-antics test` runner, which runs unit tests
        on the live `sims-vm`.
    - Lift and the decoder:
      - `lift` resolves callee arities from the install catalog (#406);
      - private callees are named only for private callers (#412);
      - primitive argument parsing is deduplicated (#416). The
        one-table layout was rejected as not cleaner.
  - **Tests and determinism:**
    - A state-layer fuzzer in `sims-sim` (#441) and a tick-level fuzzer
      in `sims-vm` (#449). Both check warm forks and cold restores.
    - One integration test binary per crate:
      - `sims-sim`, `sims-audio`, `sims-content`, `sims-formats`,
        `sims-net` (#447);
      - `sims-game`, `sims-ui`, `sims-render`, `sims-people` (#448),
        where `sims-game` keeps `ratchet` and `ui_oracle_tour` as their
        own binaries; #448 also splits `game.rs` and `neighborhood.rs`
        into module folders;
      - `sims-vm` (#449), which keeps its asset-free `interpreter` tests
        as a second binary.
      - Test filters are now `--test integration <module>::<test>`.
  - **Legacy:**
    - `legacy/crates/sims-formats` was removed (#441), and so were
      `legacy/crates/sims-runtime` (#449) and `legacy/fixtures/suites`
      (#451).
    - What they held is under the `legacy-final` tag.
- **Done (Batch 17 — lot 22 Go Home, the `.antics` v2 Rust-like syntax
  and its lift, #453–#461):**
  - **Travel and saves (`sims-vm`, `sims-game`, #458):**
    - A store of the value an object data word (2, 3 or 11) already
      holds succeeds, as in the original. Lot 22's room tree no longer
      faults every pass, so its ticks run at full rate and the cab
      sign's Go Home asks after 2,110 frames (3,793 before).
    - The `sims-game` trip test now returns from lot 22 through the
      cab sign's Go Home, with no `return_from_destination` fallback. Its
      leftover scripted answer had been saying "No" to the cab dialog.
    - The tick fuzzer no longer picks objects parked off the lot, so
      strict seeds 0x64, 0x6c and 0x6b were harness artifacts. A strict
      sweep of 32 seeds (0x64–0x83) passes.
    - `caf::export_stored_family_fam` writes a family's FAMh into its
      Family Bin export (after FAMs, before CTSS #1000, as 0x410696
      does).
  - **Buy catalog (#454):** `BuyCatalog::load` reads each object file
    once again (`Catalog::buy_entries_visiting`). Load time falls from
    about 171 ms to 93 ms, below what it was before #452.
  - **The `.antics` v2 language (Track 8):**
    - PR I-1 (#453): Rust-like syntax. It adds `#[bhav] fn` attributes,
      expression-oriented `if`/`match` with tail returns, typed
      `world.*` and Sim fields, methods, and `use std::globals::*`.
      Every new spelling compiles to the same nodes as its long form.
    - PR I-2 (#461): the pilots' fixes.
      - One functional-kinds table matching the engine's RFT and FBO.
        This is a breaking rename; the old names fail with a hint.
      - `std::globals` merges with a local `extern mod globals`.
      - `stack_obj.run_functional` keeps a found cursor.
      - `me.*` works in `#[context(inherit)]` trees.
      - `sim.debit_funds`/`credit_funds` work as bool expressions.
      - Match arms can be a bare `break` or `continue`.
      - A tighter `$Me` rule for the entry save.
  - **Lift (Track 9):**
    - Corpus-driven fixes (#459): all 1,191 Complete Collection files
      lift with 0 timeouts. Idiomatic trees rise from 29.4% to 32.3%,
      lint findings fall from 268 to 7, and 1,101 files use
      `use std::globals::*`.
    - `lift --v2 --behavioral` (#460) is opt-in and checks trees under
      the verifier's behavioral relation. 96.5% of trees are idiomatic
      (32.3% strict), with 0 DIFFERENT. The default output is unchanged.
  - **Tests:** `sims-antics` builds one integration test binary, 30 → 1
    (#455), with features gated per module. Every workspace crate with
    integration tests now builds one `integration` binary. The exceptions
    are `sims-vm`'s `interpreter` and `sims-game`'s `ratchet` and
    `ui_oracle_tour`.
- **Done (Batch 18 — `.antics` v2.1 Waves 1 and 2: typed `std`, PR I-3
  and I-4, four lint waves and three lift waves; group arrivals,
  #463–#473):**
  - **Travel (`sims-vm`, #464):**
    - A `HouseholdGroup` trip to a Magic Town community lot (93–99) no
      longer snaps back. When the destination has a native arrival and
      its marker is on the lot, group travelers start off the lot at
      [-16, -16], as Family arrivals do, and the marker places each one
      exactly once. Lots 90–92 never snapped back.
    - Routine 17's kind-2, 7 and 8 tokens (saved motives, the arrival
      clock) have round-tripped since #426 and #430. A test now covers
      departure, arrival and return. (Batch 25, #501: the arrival now
      takes the clock tokens before routine 21.)
    - The lot shift (0x444991) is reached only from a developer cheat
      (index 6 of the table at 0x6c68d0, 0x4a557e), which the port does
      not have. 0x467436 empties
      planner rectangles the port never keeps. Neither needs a port.
  - **The `.antics` v2 language (Track 8):**
    - PR I-3 (#466): the expansion-pack gaps.
      - `remove_object(..)` / `x.remove()`;
      - `find_best_object(..)` as an `if` / `while` test;
      - `set_to_next(.., dest: x)`;
      - the read-only `object_type`, `sub_index`, `has_function[N]` and
        `job_field(F)`;
      - a source `stack_obj = saved;` before the exit is kept;
      - `global[CONST]` is no global-34 read unless the constant is 34.
    - Typed `std` (#468):
      - new `std::flags` (bitflags) and `std::engine` (enums) modules;
      - zero-cost `as i16` and `T::from_raw`;
      - one typed engine-word table with 13 new words, and
        `world.expansions`;
      - `std::globals` grows from 17 to 62 trees.
      Numbered and named id/room reads build identical bytes.
    - PR I-4 (#469):
      - the temp-indexed and neighbor scopes (27, 30, 31, 24, 32) and
        `fame`;
      - `padN` bytes, `reach`, `make_new_character`, and `drop_onto`
        parameters;
      - inherit trees calling Sim trees;
      - read-only helper parameters without a copy;
      - scoped `keep_layout`: a raw block of lowering-shaped text no
        longer pins the tree's layout;
      - three lowering fixes: the inline constant tail, the foreign read
        restore, and a partial write before a faulting read.
      New `std::math`, `std::motives` and `std::budget` modules, and
      open-pack's helpers delegate to `std::motives`.
  - **Lint (Track 7):**
    - #465: `shadowed_const`, `duplicate_std_global`,
      `untyped_engine_field`, and two errors gated on the real compiler
      (`raw_syntax`, `object_tree_me_field`). `unused_decl` is exact for
      constants, and one detector (`is_v2_source`) tells v2 from `.air`.
    - Wave 2 (#467): `set_to_next` destinations are read, BCON names in
      raw blocks count as reads, `manual_raw_has_builtin` knows PR I-3's
      forms, and there are new `stale_lint_allow` and `unreachable_code`
      warnings.
    - Wave 3 (#470): `untyped_engine_field` follows #468's words, and
      there are new `untyped_engine_constant`, `prefer_question_mark` and
      `prefer_method_syntax` warnings. Each such suggestion stands only
      when the edited file builds the same `.iff` bytes.
    - Wave 4 (#472):
      - a `use std::<module>::*;` import brings in the module's `pub fn`s;
      - `untyped_engine_field` names `fame` (person word 81);
      - `manual_raw_has_builtin` knows #469's spellings: `padN:` on
        `play_sound` and `clear_motive_changes`, `reach(.., slot:)`, and
        the scope 12, 24, 27, 30, 31 and 32 cells. Each is checked to
        lower to the raw statement's own node.
  - **Lift (Track 9):**
    - #463: inline raw statements fall from 7,580 to 3,657 (strict),
      every local is named, `bcon[N]` references fall from 36,235 to
      4,597, and files with `more_globals` from 862 to 105.
    - Wave 2 (#471): `?`, joined arms and shared tails, the #466
      spellings, and named temps calls in behavioral mode. In behavioral
      mode `?` rises from 1,218 to 31,286, raw blocks fall from 22,721 to
      13,167, lint findings from 761 to 117, and the slowest object from
      19 s to 10 s.
    - Wave 3 (#473):
      - lint wave 3's spellings (`untyped_engine_constant`,
        `prefer_method_syntax`, `prefer_question_mark`) fall to 0 in both
        modes, each kept only when the file builds the same bytes;
      - PR I-4's cells, `padN:` options, `reach(.., slot:)`,
        `make_new_character` and `drop_onto` slots;
      - `lift_source` tests assert lint-clean output under every rule.
      In behavioral mode inline raw statements fall from 17,165 to 14,553
      and lint findings from 25,591 to 266.
    - All three keep 0 DIFFERENT and 0 timeouts in both modes.
- **Done (Batch 19 — `.antics` v2.1 Rust-idiom polish, Steps 1–2, #474–#478):**
  - **The `.antics` v2 language (Track 8, #475):**
    - `panic!()` is the error exit. It builds the same bytes as
      `return error;`, but it is always the error exit, even when a
      binding named `error` is in scope.
    - `let _ = expr;` discards a value on purpose, and makes no local.
  - **Lint (Track 7):**
    - #474: a new `collapsible_else_if` warning reports `else { if .. }`
      when the block holds one `if` chain and nothing else. On the
      behavioral lift corpus it found 630, and every one collapses to
      identical `.air`.
    - #478: the rules read `panic!()` and `let _ = expr;`, and
      `unused_decl` counts `Table::entry` BCON reads. That fixes 17 false
      findings, and reports again 508 unread entries in tables read only
      by path.
  - **Lift (Track 9, #476):**
    - functions are named by label (`have_a_meal`, not `have_a_meal_4098`);
    - `else if`, `sim.motive[Motive::Hunger]`, and `Table::entry` for
      BCON reads;
    - braced `use` lines;
    - negated tests written the other way round where that is proven.
    Each form is kept only when the object builds the same bytes.
  - **Lift (Track 9, #477):** the error exit is written `panic!();`
    (5,584 sites), and a call whose result is unused `let _ = f();`
    (1,470 sites).
- **Done (Batch 20 — `.antics` v2.2 polish wave, #479–#482):**
  - **The `.antics` v2 language (Track 8):**
    - #480: bitflags list methods (`x.set_all([A, B])`, `clear_all`,
      `contains_all`, `contains_any`) build the same bytes as the union
      form. A call whose arguments are literals or bare temps passes them
      without copies where no node or frame identity is observable. A
      `#[ret(temp = N)] -> Option<T>` answer binds with `let v = f()?;`
      or `let Some(v) = f() else { .. };`.
    - #482: `wall_placement` (`WallPlacement`) and `world.expansions`
      (`Expansions`) are typed bitflags; their `i16` uses keep their
      bytes. `panic!()` is the only spelling of the error exit: a bare
      `return error;` returns a binding named `error`, and is refused
      without one.
  - **Lint (Track 7, #479):** `untyped_engine_field` names a Sim's
    numbered skills, traits and motives (`sim.skill.cooking`), and
    `prefer_method_syntax` suggests `.set` / `.clear` / `.contains` for
    the flag operators on typed words. Both are byte-checked, and are
    tried after every older proposal. `negated_comparison` stays quiet
    before an exit: the VM records the compare's own result there.
  - **Lift (Track 9, #481):** named motive and skill cells, and flag
    methods on typed words, in both modes; in behavioral mode, unpinned
    locals (19,087 → 14,127 `#[slot(N)] let`) and named arguments (953
    functions). Typed flag operators fall from 6,767 to 2,795
    (behavioral), with 0 DIFFERENT.
  - **Follow-ups:** all closed in Batch 21. #489 lowered flag methods on
    a `lot.objects()` loop handle through the direct cursor and added
    `if let Some(v) = f()`; the v2.3 Step 2 lint walks `if let` and
    suggests the loop-handle methods. Track 9
    re-measured the corpus after #482.
- **Done (Batch 21 — Gameplay & Visuals wave, `.antics` v2.3 Step 1 and
  open-pack, #484–#489):**
  - **Interface (Track C, #484,
    `docs/decisions/20261126-ui-buy-labels-family-export-dialog-presentation-currency.md`):**
    - The Buy catalog shows its native tooltips from `BuyLabels`, and
      commercial root rows hide the columns `BuyLabels::shown` drops.
    - Family Bin Export: a 5th Family Bin button writes
      `<saves>.userdata/<neighborhood>/Export/<Name>_<id>.FAM` atomically
      through `export_stored_family_fam`. The Import picker scans the
      export folder too, so an export imports back.
    - Dialogs: `dialog::Presentation { modal, anchored, hide_title, large }`
      from the Dialog operands. Non-modal dialogs get a `MinimizeBox`
      dismiss box and route their own presses; anchored ones sit in the
      top-right corner; large ones aim at a 1.2 aspect ratio; the tutorial
      controller's title is hidden.
    - `sims_ui::currency` ports `cTSLocale` (`0x6007df`) for every
      language; the household and neighborhood panels use it.
  - **Walking and sound (Track B, #485,
    `docs/decisions/20261126-walk-animator-states-and-footsteps.md`):**
    - Walk animator states 5, 7, 8 and 12, the stand state's turn / snap /
      sidestep choice, the sidestep (`0x58f321`, eight sectors) and the
      special stop (`0x58ef8e`). The pool stop-under-way clip is ported.
    - Clip sounds (`sound`, `selectedsound`, `deselectedsound`,
      `footstep`). Footsteps pick their surface from uncontained objects
      on the tile, the pool, then the floor's category (`0x5890a8`,
      `0x49fd95`), with `_noshoe`, snow and soft variants. Picking a
      sound writes nothing: the world hash and every strict pin are
      unchanged.
    - `sims-game` sign-extends sound emitter IDs (`movsx`).
    - #487: the Goth sound test allows the three event names the install's
      sound files lack (`voxdog_sit_beg_start`, `voxdog_cower_breathe`,
      `footstep_terrain_noshoe`). The original asks for them too and
      plays nothing.
  - **Rendering (Track A, #486,
    `docs/decisions/20261126-render-censor-held-order-walls-glide.md`):**
    - The censor mosaic (`0x4ac707` → `0x4ac301`, `sims-render/src/censor.rs`),
      with its random draws taken from a per-tick copy of the world's RNG,
      so drawing never changes the world.
    - Held objects are drawn just before their Sim (#442 follow-up).
    - Walls are drawn run by run in the original's graph order
      (`0x540619`); objects keep the depth order, with holder→slot
      grouping (`0x437c56`). The presenter's tile-key order was tried and
      dropped: it drew 6 ratchet pixels unlike the original.
    - House 99 zooms out no farther than zoom 2. The ground under a
      level-1 floor is hidden only when the tile and its four neighbours
      are floored and all four neighbours are water (`0x4af029`).
    - The camera glides linearly over 250 ms (`0x4c9a27`), not a 350 ms
      cubic ease. No ratchet floor changed.
  - **open-pack (Track 7, #488):** behavioral specs for all 20 objects
    (148 cases, 0 ASSUME lines). Fixes: room effects go through
    `room_impact` and a room recount (the old Room motive writes were
    overwritten every tick); meals are cancel-safe and lock the plate; the
    stove holds itself while cooking; skill gains stop at 1000.
  - **The `.antics` v2 language (Track 8, #489,
    `docs/decisions/20261126-antics-v2-3-step1-if-let-and-469-fixes.md`):**
    - `if let Some(v) = f() { .. } else { .. }` (with `else if let`
      chains) on `#[ret(temp = N)] -> Option<T>` trees, at the cost of
      `let Some(v) = f() else { .. }`.
    - Flag methods on `for o in lot.objects()` handles take the direct
      cursor lowering, so they build the operator's bytes.
    - Three #469 fixes: a constant leaf of a returned `&&` / `||` sets the
      last result; a functional may not call a Sim tree; a raw `if` whose
      arms may end alike keeps its layout.
  - **Lint (Track 7, v2.3 Step 2,
    `docs/decisions/20261126-antics-v2-3-step2-lint.md`):**
    - Every binding and flow rule reads `if let Some(v)`: its binding is
      scoped to the `then` block (`unused_decl`, `uninitialized_local_read`,
      the saved-`self` handles of `stack_obj_clobber_after_self`, the names
      that hide engine words), an `if let` whose branches all leave makes
      what follows `unreachable_code`, and `collapsible_else_if` collapses
      `else { if let .. }` and an `if let`'s `else { if .. }`.
    - `prefer_method_syntax` and `untyped_engine_constant` reach the flag
      words of a `for o in lot.objects()` handle, byte-checked as always.
    - `unused_decl` reports an `extern bcon` entry nothing reads. A raw
      `bcon[N]` at the entry's address counts as a read, as the lift names
      every entry it reads by number: 0 findings on both 1,191-object
      lift corpora (735 files declare 2,315 entries), and no other finding
      changed there.
  - **Lift (Track 9, final v2.2 corpus re-measure after #482, no PR):**
    typed flag operators on `wall_placement` and `world.expansions` went
    from 2,795 to 225 (behavioral) and from 248 to 0 (strict), with 0
    DIFFERENT and all five style lints at 0.
  - **Follow-ups:**
    - Interface: sims-vm still answers non-modal dialogs at once (Track B
      to stop that, with `Game::has_dialog` and an answer path treating a
      non-modal `Lot::asking` as non-blocking); the native 40-second
      auto-answer timer; the anchored placement is unverified against a
      capture; the Buy popup price should use `sims_ui::currency`; the HUD
      zoom-out button should use `Zoom::zoom_out_on(lot.house)`. (Batch
      25, #504, closed the non-modal presentation in single play, the 40 s
      timer and the Buy popup's currency. The anchored placement and the
      zoom-out button are still open.)
    - Walking and sound: sims-content should keep each floor pattern's
      category (footsteps on plug-in floors) and each motion's frame count
      (removing the `0x596b60` trap); co-op commands drop their sound
      buffers; travel, arrival and eviction run without a sound sink; the
      `+0x290` walking flag needs a pin rebaseline.
    - Rendering: slot-1 animated objects and the pet's own draw (closed
      in Batch 25, #502 and #506, not yet compared with a capture); the
      ground rule's global enable byte `0x6c724a`; the presenter's tile
      key for the 6 pixels; the original leaves out objects on the lot's
      outermost tiles; walls are turned once from rotation 0, not through
      each view change.
    - open-pack: the test runner should place `given.create` objects on
      the tile grid (or add `expect.objects`) (closed in Batch 23, #494); a real daily bill gate for
      the mailbox, if wanted. (The lamp is a light source since Batch 22.)
    - `.antics`: a lint rule suggesting `if let`; the lift writing `if f() { .. temp[N] .. }` as `if let`
      (Track 9); a language decision on what `self.x` means when `self`
      is rebound. (All three closed in Batch 23: #494, #493, #495.)
- **Done (Batch 22 — `.antics` v2.3 Step 2 and the lit lamp, #490, #491
  and Track 7's v2.3 Step 3):**
  - **The `.antics` v2 compiler (Track 8, #491,
    `docs/decisions/20261126-antics-v2-3-step2-node-order-and-shared-tails.md`):**
    strict-mode enablers for Track 9's lift.
    - `node_order = [..]` (on `#[bhav(..)]` and the `.air` header)
      renumbers a compiled tree; `sims_antics::node_order::match_node_order`
      finds the pin. Kind-4 trees keep the identity.
    - Opt-in `share_tails` merges nodes that run alike (node 0 stays the
      entry). It closes all 46 behavioral `frame_headroom` trees; the
      largest drops to 196 nodes.
    - `narrow_callees: [..]`: a rewritten tree calls inline only into
      callees listed as reading no more than four arguments from their
      frame. v2 lists a callee only when its frame is known (a
      same-library sibling, or a global or extern one whose declarations
      all agree; never a semi-global); a handwritten `.air` list is
      trusted as written.
    - `light` names object data word 51, the light the object gives.
    - Strict zero-copy temps: analysed, no change. #480 and MIR copy
      propagation already drop every copy that can be dropped.
  - **Lint (Track 7, #490,
    `docs/decisions/20261126-antics-v2-3-step2-lint.md`):** the Batch 21
    lint bullet above, after two review rounds. It also counts a raw read
    of a binding's frame word (`__v_name_N`), raw `bcon[T:E]`,
    `const[T,E]` and `scope(26, N)` reads, and judges `extern bcon`
    entries only when every object's template is in its own file.
  - **Lint and open-pack (Track 7, v2.3 Step 3):**
    - `untyped_engine_field` names `data[51]` `light` on `self`,
      `stack_obj` and handles, byte-checked like every object word.
    - The Open Floor Lamp is a light source. Its init sets `flags2`
      `LightSource`, and its switch sets `self.light` to 50 when lit and 0
      when dark, beside the room impact. A placed lamp adds 50 to its
      room's lamp light and lights the room; switched off it still counts
      as a light source, with no light, and the room goes darker
      (`open_pack_behavioral::a_lit_floor_lamp_lights_its_room`).
  - **Follow-ups:**
    - Track 9: write `node_order` and `share_tails` into the strict lift
      (running), leaving both off kind-4 trees and trees whose raw blocks
      call undeclared or semi-global callees inline.
    - Track 8: declare more global frames in `std` (IDs 334 and 425
      appear in refused trees); give v2 each object's `GLOB` link, so
      semi-global frames can be known; a partial-sharing mode, since the
      original shares only some tails.
    - Track 8: a v2 name for object data word 16 (meaning unknown). The
      original's light sources set it to 1 in their init. The lamp's own
      sprite already shows in full light (word 51 alone), but its floor
      pools and its light on nearby Sims need word 16 too (sims-render
      `lot.rs` `gives_light`). open-pack bans raw `data[N]`, so the lamp
      lights its room and glows, without pools or light on Sims, until the
      word has a name. (Closed in Batch 23: #495 named it `light_mode`, and
      the lamp sets it.)
- **Done (Batch 23 — `.antics` v2.4 and the fully lit lamp, #493–#496 and
  Track 7's v2.4 Step 2):**
  - **Lift (Track 9, #493,
    `docs/decisions/20261126-antics-v2-3-step3-lift-strict-leap.md`):**
    the strict leap. Unproven trees try a `node_order` pin (938 strict
    pins) or `share_tails` then a pin (297). Locals of plain trees and
    lifecycle blocks get names, `data[51]` is written `light`, and the
    `std::globals` `Option` calls are written `if let` / `let .. else`.
    Strict idiomatic trees went from 8,503 (32.4%) to 9,523 (36.3%), and
    behavioral `frame_headroom` from 46 to 2, with 0 DIFFERENT.
  - **Test runner and lint (Track 7, #494,
    `docs/decisions/20261126-antics-v2-4-runner-grid-and-if-let-lint.md`):**
    - `sims-antics test` places objects on a real tile grid, per file
      (`[lot] room = true`) or per case: an 8-by-8 counted room 1 and an
      outdoor room 2, with `place = [x, y]` and setup errors rather than
      fallbacks. `expect.room` checks room 1's score, light, lamp light,
      light sources, impact and object count; `expect.objects` counts a
      loaded object's instances and checks their attributes, data and
      temps. 156 specs pass (148 older ones unchanged).
    - `prefer_if_let` suggests `if let Some(v) = f()` /
      `let Some(v) = f() else { .. };` where code reads an `Option` tree's
      value as `temp[N]`, byte-checked.
  - **The `.antics` v2 compiler (Track 8, #495,
    `docs/decisions/20261126-antics-v2-4-light-mode-glob-option-alias-self.md`):**
    - `light_mode` names object data word 16. Light sources set it to 1,
      which the renderer asks for before it draws floor pools and light
      on Sims; the room count reads only word 51, `light`, which is also
      the on/off switch.
    - `semi_global: "Name";` writes the object's native `GLOB` link, and
      `extern "Lib" mod` tags a semi-global library's declarations, so a
      linked object's calls into narrow semi-global trees drop
      `wide_call` (failing closed on any doubt).
    - `std::globals` frames count for every object (256..=4095), whether
      or not the file imports it; each of the 64 declarations was checked
      against the original's tree headers, and 334 and 425 joined.
    - Option bindings read in place (`mir/option_alias.rs`): `if let` /
      `let .. else` read `temp[N]` directly, with no frame word, wherever
      nothing may write the temp first and no dropped word is observable.
    - `self` is never a binding (`let`, `for`, `if let`, `const`, every
      parameter), which settles what `self.x` means.
  - **Lift (Track 9, #496,
    `docs/decisions/20261126-antics-v2-4-lift-scope27-and-joins.md`):**
    - Raw blocks holding only sprite-flag cells, `remove_object` or
      `clear_motive_changes` are written as builtins:
      `manual_raw_has_builtin` 268 → 2 (behavioral), 3 → 1 (strict).
    - Shared-tail joins: both branches reaching one node are written
      once after a `loop { .. break; }`, kept only when it builds fewer
      nodes, with a per-tree fallback to copied tails.
    - Behavioral idiomatic trees 97.6% (25,580), 23.6k fewer lines and
      18.9k fewer raw lines; strict 36.5% (9,567); 0 DIFFERENT.
    - **Strict-gap census** of the 16,638 strict raw trees:
      - 9,669 of the 9,818 same-node-count trees with another CFG have
        the original's CFG once a statement that cannot fail has its dead
        false target ignored; only 6 differ for real.
      - In the bucket that matches the node count only after
        `share_tails` (4,467 trees), the census's exit count finds 3,949
        of 4,473 trees compiling fewer `false: error` exits than the
        original. That is a count of exits, not a CFG match.
      - The original compiler writes `false: error` for such statements;
        v2 writes `false: next`.
  - **Lint and open-pack (Track 7, v2.4 Step 2,
    `docs/decisions/20261126-antics-v2-4-step2-light-mode-lint-and-lit-lamp.md`):**
    - `untyped_engine_field` names `data[16]` `light_mode` on `self`,
      `stack_obj` and handles, byte-checked, and stays quiet when a state
      takes the name.
    - The Open Floor Lamp sets light mode 1 in its init: lit, it now
      passes the renderer's `gives_light`, so it is a local light for the
      floor-pool and Sim-light passes, besides the room light it gave
      since Batch 22; switched off, it keeps the mode and its light goes
      to 0. Older starter-lot saves are refused (no migration). A
      standalone game does not show the pools or the Sim light yet (see
      the follow-ups).
    - `untyped_engine_field` no longer lets a state silence `stack_obj`,
      which never names one; the trial build decides there. No lift
      finding changed.
    - The lint's `self`-binding branches, dead since #495, are gone.
    - `prefer_if_let` after #495, on the v2.4 lifts: behavioral 21 of 154
      proposals kept (was 16 of 148), now including two compound stores
      of `take_elapsed_periods`; strict 0 of 26. All byte-identical when
      applied, 0 false positives.
  - **Follow-ups:**
    - Track 8: a spelling for a statement's dead false target `error`
      (`dead_false = error`, per statement or as a tree's default), so
      `NodePin` can match most of the 9,669 census trees with the
      original's CFG, and possibly many of the 3,949 `share_tails` ones
      (closed in Batch 24, #498 and #499).
    - Track 8: the in-place option alias misses trees of the kept shape
      depending on root and header (`me` without a fixed header,
      `stack_obj`, `if let` on `me`): 62 behavioral `prefer_if_let`
      proposals wait on it. (Batch 25: #503 found nearly all of them in
      fixed-frame trees, and added an in-place retry for bindings whose
      copies would overflow the frame.)
    - Track 8: an import alias can still be named `self`
      (`use .. as self;`), a gap in #495's "self is never bound".
      (Closed in Batch 25, #503.)
    - Rendering, standalone: the lit lamp's floor pools need the pool
      maps worked out without `lightMap.dat` (`0x4bb5bc`, `0x4a38b6`),
      and its light on Sims needs the mesh renderer in open-pack mode
      (Sims are drawn procedurally there).
    - Track 7: `untyped_engine_field` checks every state of the file on
      `self` and on handles, which is coarser than needed; scope it to
      each receiver's own states.
    - Track 9 (`light_mode` and the semi-global links done in Batch 24,
      #499): write `data[16]` as `light_mode` (48 behavioral lint
      findings until then), emit `semi_global` / `extern "Lib" mod`,
      lift strict `if let`, rebaseline for the 334/425 names; the 179
      renumbered trees no pin reaches and the 560 unstructurable ones;
      count raw statements from the final bodies (`merge_arms`).
    - Track 7: `collapsible_if_chain` 2 → 4 in behavioral mode, on trees
      #496 made idiomatic.
    - `#382 -> bool` in `std::globals`, joint Track 8 and Track 9.
      (Closed in Batch 25: #503's `get_up() -> bool`.)
- **Done (Batch 24 — `.antics` v2.4 finale: dead false targets and the
  strict lift leap, #498, #499 and Track 7's v2.4 Step 3):**
  - **The `.antics` v2 compiler (Track 8, #498,
    `docs/decisions/20261126-antics-v2-4-dead-false-error.md`):**
    - `#[bhav(.., dead_false = error)]` (and `dead_false: error` in an
      `.air` header): a statement that cannot fail gets `false: error`,
      as the original compiler writes it, not `false: next`. The flag is
      opt-in, so it changes no existing source's bytes; it takes the same
      fail-closed wide-call checks as `share_tails` and `node_order`.
    - Census of the original: 99.87% of always-true nodes write
      `false: error`, and 21,601 of 21,797 trees (99.1%) write every one
      that way, so a tree-level flag is enough.
    - Pin helpers for the lift: `match_tree_pin` (predicts `dead_false`,
      `share_tails` and the node order from the bytes),
      `match_tree_pin_compiled` and `TreePin::bhav_fields()`.
    - In-place call staging now keeps the copying form when any tree of
      the object formats text that may name frame words (`$Local:N`),
      as #495's alias does. So an unflagged `locals = 0` tree whose call
      then needs copies is refused when a sibling formats such text
      ("declares 0 locals but requires at least 2"); neither open-pack
      nor the lifted corpus has one.
  - **Lift (Track 9, #499,
    `docs/decisions/20261126-antics-v2-4-lift-dead-false-and-v24-features.md`):**
    - Node pins come from `match_tree_pin`, so they include
      `dead_false = error`; 11,677 strict raw-fallback trees became v2
      code.
    - The lift writes `semi_global: "Name";` and
      `extern "Name" mod semi_globals`; semi-global trees not known to be
      narrow go in an untagged `semi_globals_wide` block (15 trees in 10
      files). Of the 476 files whose `GLOB` did not round-trip, 475 now
      link the same name (231 byte-identical, 244 in the other byte
      form); 1 has an empty name `semi_global:` cannot write.
      Inconclusive verdicts fall from 20,684 to 18,661 in both modes.
    - New spellings, each byte-gated: neighbour cells (scopes 24 and
      32), padded `play_sound`, literal `if` chains on one operand as
      `match`, and `data[16]` as `light_mode`.
    - Results (1,191 objects, 26,206 trees; 0 DIFFERENT, 0 errors or
      timeouts, 0 `fmt --check` dirty files in both modes):

      | | v2.3 | v2.4 step 1 | v2.4 final |
      |---|---|---|---|
      | strict idiomatic | 9,523 (36.3%) | 9,567 (36.5%) | **21,244 (81.1%)** |
      | strict raw-fallback | 16,682 | 16,638 | 4,961 |
      | strict identical / equivalent | 1,113 / 4,408 | 1,116 / 4,405 | **4,234 / 3,310** |
      | strict lint | 14 | 12 | 26 |
      | behavioral idiomatic | 25,308 (96.6%) | 25,580 (97.6%) | **25,590 (97.6%)** |
      | behavioral identical / equivalent | 870 / 4,651 | 889 / 4,632 | **1,143 / 6,401** |
      | behavioral lint | 347 | 86 | 9 |

      Behavioral `untyped_engine_field` fell from 48 to 0 and
      `duplicate_std_global` from 8 to 0; the five style rules stay at 0.
      Strict inline raw lines rise (7,662 → 100,604) because the newly
      idiomatic trees bring their raw blocks with them.
  - **Lint (Track 7, v2.4 Step 3):**
    - `dead_false` audit: the only table of known header fields is the
      parser's (`v2/attrs.rs`, and the `.air` parser), which #498 already
      extended; the formatter works on tokens and the lint reads headers
      through the parser. The one stale list, the rustdoc of
      `TreeMemberDecl::frame` in `v2/ast.rs`, now names every pin. A
      lint test pins that byte-checked rewrites (`untyped_engine_field`,
      `prefer_if_let`) still fire, and stay byte-identical, in a
      `dead_false = error` tree.
    - Corpus check on `lift-v2-4-final-{beh,strict}` (1,191 files each,
      no lint errors): exactly #499's numbers. Behavioral 9
      (`prefer_if_let` 6, `manual_raw_has_builtin` 2,
      `collapsible_if_chain` 1), strict 26
      (`manual_raw_has_builtin` 25, `frame_headroom` 1);
      `untyped_engine_field`, `duplicate_std_global` and the style rules
      at 0.
    - `prefer_if_let`: of 139 behavioral proposals, the trial build keeps
      6. Applied together, they build byte-identical FARs, pass
      `fmt --check` and leave no finding. On
      the strict corpus, 118 proposals (105 negated guards, 13 positive
      `if`s) reach the trial build and none is reported: no false
      positives on the newly idiomatic trees. Every one sits in a tree
      with a fixed `locals = N` header (92 also carry `node_order` and
      `dead_false` pins). The trial refuses them for other bytes or,
      where the binding needs a local the header does not declare, a
      build error.
  - **Follow-ups:**
    - Track 8: a keep-layout attribute, so the 25 strict
      `manual_raw_has_builtin` layout anchors (the last `scope` / `pad` /
      `local` raw block of a tree, which keeps the optimizer off) can be
      written as v2.
    - Track 9: the 6 behavioral `prefer_if_let` sites are free (a plain
      store into a local, folded by `forward_copies`; byte-identical when
      the lint's rewrite is applied), so the lift's `if let` pass, not
      lowering, is what misses them.
    - Track 8: an `Option` binding with no frame word where the value is
      read later (in `let .. else` and `if let`) would serve some of the
      118 strict and 133 dropped behavioral proposals. A binding read in
      place needs no local, even under `locals = 0`; only a rewrite that
      still copies the value into a local needs a free one in a strict
      tree's fixed `locals = N` frame.
    - Track 8: the 62 option-alias shapes that miss by root and header
      (Batch 23), and refusing `use .. as self;`.
    - Frame-width declarations for the 15 `semi_globals_wide` trees (10
      files), and links for the 27 files that call semi-globals without a
      `GLOB` chunk.
    - Not needed yet: a per-node dead-false marker for the 196 mixed
      trees. The one behavioral `collapsible_if_chain` whose `match`
      fails the byte gate stays.
  - (Batch 25 closed the keep-layout attribute (#503, #509), the 6
    behavioral `prefer_if_let` sites (#505), the fixed-frame retry for
    option bindings whose copies would overflow (#503), refusing `use .. as self;` (#503) and the 15
    `semi_globals_wide` widths (#503, #509). #505 counted 105 mixed
    dead-false trees, not 196.)
- **Done (Batch 25 — Wave 1 travel, Wave 2 playability and co-op, and
  `.antics` v2.5, #501–#509):**
  - **Travel (Wave 1, `sims-vm`, #501,
    `docs/decisions/20261126-arrival-clock-family-members-partial-hops.md`):**
    - A native arrival (`0x4f1ae9`) reads the clock itself. It takes
      member 0's first kind-2 hour and minute tokens from routine 17 and
      erases them in that order. When both are there, the clock is set
      (`0x46d86f`, ported once as `lifecycle::set_clock`, which the
      move-in reset now uses too). A group arrival reads nothing. A solo
      arrival on lot 99 then sets 12:00 whatever the tokens said.
      Destination lots start at routine 17's arrival time, not their saved
      clock. The clock tokens are gone before routine 21 runs; the tests
      that said they stayed pinned the port, not a capture.
    - A family arrival makes every member of the family in FAMI order
      (`0x4f2253`), not just the travelers. A member that did not travel
      is made from its record and joins the trip.
    - A hop (`0x4fc59c`) can leave travelers behind. Mode 0 takes the
      caller (and a traveling date's companion); mode 1 takes the
      caller's family members on the lot. The members who stay leave the
      session with their records flushed, are home where the home lot
      froze them, and a later family arrival makes them again.
    - Dropped from Next as already settled: #464 (Batch 18) fixed the
      household-group snap-back on lots 93–99, found that lots 90–92
      never snapped back, and found that the lot shift (`0x444991`) and
      `0x467436` need no port. A date's companion is made by the arrival
      marker's routine 19 (#411, #443), not by the departure.
  - **The outfit editor (Wave 1, #508,
    `docs/decisions/20261127-outfit-editor-29-30-31-outfit-rows-in-character-files.md`):**
    - Generic Sims Call routines 29 (`0x4501bd`), 30 (`0x450528`) and 31
      (`0x4503f2`) run the outfit editor on the stack object (a person,
      or native error 0x1c). Routine 30 commits with 1 (`0x45060c`): it
      runs the clothing check and writes the table if it changed. The old
      note that it commits with 0 was wrong. Routine 31 commits with 0,
      which restores the table the load left.
    - Edited outfit rows go into the person's character file, in the same
      checked REDB commit as the lot and neighborhood, at every commit
      that saves a lot: lot save, departure, abort, return and trip on,
      and saves through a staging store. Only rows that differ from what
      the lot loaded are written. Travelers whose files now hold their
      rows carry an empty set, and the visited lot's rows win at a
      return. So every other lot reads the edit from the file, as in the
      original (#430's follow-up closed). A person with no eligible store
      character file (types the install defines, files in FAR archives, a
      GUID two files define, a shared table) keeps its rows in the lot.
  - **Drawing what a Sim holds (Wave 2, Track A, #502 and #506,
    `docs/decisions/20261126-slot-one-animated-objects-and-pets.md`):**
    - Slot-1 animated objects: a type with VitaboyFlags bit 0 (OBJD word
      102) has its own graphic. The native animator tick places it at the
      bone slot 1 names; the port assumes the head bone. The suit picks the mode byte for byte (`0x5856d4`): the
      standard bob, the date bob and the star bob. The colour
      (`0x58603b`) swaps green and blue for the date bob and is yellow for
      the star bob.
    - The person draw takes only slots 0, 2, 3 and 4 (`0x459dc0`) and the
      slot walk skips people (`0x437c56`), so `sims_render` no longer
      draws what a person holds in slot 1 or past slot 4.
    - Pets and made characters go through the person path: skeleton files
      named with an underscore load, the empty-slot word (`0x6c0fd4`)
      names no part, and a character made on a lot reads as its template
      with its written rows over it (`Cast::rows_of`). Every pet attach
      point binds. Pets were not drawn at all before.
    - `sims-game` (#506): the 3D pick, the damage rectangles and the spin
      redraw ask `People::is_bob`, so they reach the date and star bobs
      too. The pet turntable loads bodies with `Body::load`.
    - Not compared with a capture: no recording shows the date or star bob,
      or a pet holding something.
  - **Dialogs, the Buy catalog and co-op (Wave 2B, Track C, #504,
    `docs/decisions/20261126-non-modal-dialogs-catalog-text-coop-build-id.md`):**
    - Play mode presents non-modal dialogs (`0x436da0`): the record stays
      shown, the player answers between updates (`0x4370be`,
      `Lot::answer_non_modal`), and a choice is shown again each tick its
      caller runs. Strict mode and co-op are unchanged.
    - The native 40 s auto-answer timer (`0x436c89`) presses the last
      button. Kinds 3 and 4 and dialogs anchored at the top right have
      none. A press on the dialog holds it and the release restarts it. A
      special panel, a shell modal or the co-op lobby in front holds it,
      and co-op runs no timer.
    - The Buy popup price uses `sims_ui::currency`.
    - CATS/CTSS settled: catalog text is read from the object's own file
      only (`0x457d3b`, `0x470256`); the semi-global serves only the TTAB
      lookup. The port already did this, and a test now pins it.
    - Co-op `Hello` carries a `BuildId`: the first 16 bytes of a SHA-256
      over the manifests and sources of the crates that decide a tick, the
      workspace `Cargo.toml` and `Cargo.lock`. A host refuses a different
      one with `RejectReason::BuildMismatch`; `PROTOCOL_VERSION` is 3. A peer's pick on a Sim or object parked off
      the lot at [-16, -16] is refused on every peer (#458's open point).
  - **The `.antics` v2 compiler (Track 8, #503,
    `docs/decisions/20261126-antics-v2-5-compiler.md`):**
    - `#[bhav(keep_layout)]` (`#[frame(keep_layout)]` on a lifecycle
      tree, `keep_layout: true` in `.air`) keeps the backend pass off a
      tree, as a raw layout anchor ending the body does. Opt-in.
    - Extern fns declare a callee's frame width with
      `#[frame(args = N | unknown)]`. A wide or unknown declaration vetoes
      a narrow one, and any literal call not proven narrow now keeps the
      layout (a gap that predated this step, with no file affected).
    - Option bindings are read in place where a fixed `locals = N` frame
      cannot hold their copies. This changes only sources the `.air`
      compiler would refuse.
    - `use .. as self;` is refused. Global 382 is
      `get_up() -> bool`.
  - **Lift (Track 9, #505 and #509,
    `docs/decisions/20261126-antics-v2-5-lift-locals-and-census.md`,
    `docs/decisions/20261127-antics-v2-5-lift-finale.md`):**
    - #505: after the lift converges, reads of an unnamed local are
      written as native `local[N]`, kept only where the object builds the
      same bytes (−578 strict and −430 behavioral raw statements). `if let`
      candidates in short trees are searched last, so the 6 behavioral
      `prefer_if_let` sites became `let .. else` (6 → 0). The 2 strict
      alarm trees stay raw: a native `if` merges their identical arms.
    - #505's strict-gap census of the 4,961 strict raw-fallback trees:
      **3,836** have a node in the original that no branch reaches, which
      v2 never emits and `match_tree_pin` cannot pin. 1,933 are the same
      graph and operands renumbered (1,920 of them differ only by those
      unreachable nodes), and 1,128 need partial `share_tails` (1,124 with
      unreachable nodes). Mixed dead-false trees: 105.
    - #509: `keep_layout` replaces all 25 strict and 2 behavioral layout
      anchors (`manual_raw_has_builtin` → 0 in both modes). The 15
      `semi_globals_wide` trees moved into `extern "Lib" mod semi_globals`
      with `#[frame(args = unknown)]` (10 blocks → 0).
    - Results (1,191 objects, 26,206 trees; 0 DIFFERENT, 0 errors or
      timeouts, 0 `fmt --check` dirty files in both modes):

      | | v2.4 final | v2.5 final |
      |---|---|---|
      | strict idiomatic | 21,244 (81.1%) | 21,244 (81.1%) |
      | strict inline raw statements | 25,087 | 24,484 |
      | strict `if let` / `let .. else` | 5 / 12 | 8 / 45 |
      | strict lint | 26 | **1** (`frame_headroom`) |
      | behavioral idiomatic | 25,590 (97.6%) | 25,590 (97.6%) |
      | behavioral inline raw statements | 12,326 | 11,894 |
      | behavioral `if let` / `let .. else` | 12 / 23 | 15 / 88 |
      | behavioral lint | 9 | **1** (`collapsible_if_chain`) |
  - **Lint (Track 7, #507,
    `docs/decisions/20261126-antics-v2-5-lint.md`):**
    - `duplicate_std_global` compares frame widths: a local
      `#[frame(args = 6 | unknown)]` declaration of a `std::globals` id is
      no longer a duplicate, since dropping it would change the bytes.
    - `manual_raw_has_builtin` gives byte-checked `keep_layout` advice
      when only the pinned native form builds the same bytes: 25/25 strict
      and 2/2 behavioral anchors.
    - A pack file's baseline is built from the text the linter read. The
      path checks still read and decode the file again.
    - `prefer_if_let` in fixed frames is verified: 68 behavioral and 36
      strict findings on the v2.4 corpora, all byte-identical when applied.
  - **Follow-ups:**
    - Travel: the strand when a marker's Find Location places nobody
      (#464); a hop whose party takes a Sim who is not a traveler; merging
      roster changes on a destination lot (a member who leaves the family)
      into the neighborhood.
    - Outfit rows: pet clothing in routines 29–31 and non-human clothing
      categories in routine 31; writing at the edit, so a crash before the
      next commit keeps it; per-row precedence for legacy home rows at a
      return or trip on; purging a deleted visitor's rows.
    - Dialogs: a co-op command for non-modal answers (co-op still answers
      them at once, with no timer); typing into a non-modal kind-3 field;
      the sell prompt's refund formatting; a test with a real non-modal
      dialog from an install; a non-modal record whose caller has no
      frame shows nothing.
    - Track 8: a writable `local[N]` that keeps the layout (3,722 strict
      and 2,762 behavioral raw writes); a way to keep an original's
      unreachable nodes (3,836 strict trees); a spelling that keeps
      identical `if` arms apart (the 2 alarm trees).
    - Track 7: split `read_v2_checked_file` so the lint can check a pack
      file's path without decoding it again.
  - (Batch 26 closed:
    - the roster merge and the hop that takes a non-traveler (#514);
    - pet and non-human clothing, and purging a deleted visitor's rows
      (#514);
    - the co-op non-modal command, kind-3 typing, the sell refund, and a
      Game-level non-modal test (#511; it runs on the open pack with
      patched records, not on an install);
    - all three Track 8 items (#512, #517);
    - the Track 7 split (#512's `check_v2_file`, used by #515).

    Still open: the strand when Find Location places nobody, writing
    outfit rows at the edit, per-row precedence for legacy home rows, a
    test with a real non-modal dialog from an install, and a non-modal
    record whose text cannot be read.)
- **Done (Batch 26 — `.antics` v2.6 and the parity and polish wave,
  #511–#517):**
  - **Co-op and dialogs (Wave 2B follow-up, #511,
    `docs/decisions/20261127-coop-non-modal-dialogs-and-sell-refund.md`):**
    - Co-op play presents non-modal dialogs (Dialog operand 7 bit 7).
    - An answer goes out as `sims_net::Command::AnswerNonModalDialog {
      caller, operands, answer }`, and `PROTOCOL_VERSION` is now 4.
    - Every peer applies the command between the same two ticks
      (`Lot::answer_non_modal_in_coop`):
      - the first answer in tick order wins;
      - an answer with stale operands, or one that comes after another,
        is ignored;
      - an answer the dialog does not offer is `Refused`;
      - an answer while a modal dialog is pending gets
        `IgnoredWhileDialogPending`.
    - The 40 s timer runs in co-op for non-modal dialogs only (gated on
      `Lot::takes_non_modal_answer`).
    - A non-modal kind-3 field takes characters, Backspace, the caret
      keys, Enter and Escape. A modal dialog, a Game-drawn modal and an
      open pie menu get the keys first.
    - The sell prompt's refund goes through the locale currency formatter
      (`0x50a343` → … → `0x6007df`): 6500 reads `$6,500`
      (`sims_ui::currency::simoleons`).
    - Game-level end-to-end tests (`tests/integration/non_modal_dialogs.rs`)
      run on the open pack with patched records, with no install.
  - **Travel and outfits (#514,
    `docs/decisions/20261127-travel-roster-non-traveler-hops-and-pet-outfits.md`):**
    - **Visited-lot roster.** The native trip handler (`0x4fc59c` →
      `0x428843` → `0x4286a0`) saves every family as the visited lot left
      it. Now:
      - the neighborhood merge takes the traveling household's members
        from the visited lot when they differ from those at departure;
      - membership is worked out again for the trip home and a trip on;
      - the MagiCoins reported on return count only current members.
    - **The home lot at the return.**
      - Former members are removed. Their records and outfit rows stay.
      - A Sim who joined the family during the trip but did not come home
        is made from their record (`0x4f2253`).
      - A trip in which everyone has left the family is refused before
        anything is written.
    - **A trip on can take Sims who did not travel.** `0x4fc59c` keeps no
      list of travelers, so who arrives is read from the neighborhood.
      - Each such Sim needs a neighbor record.
      - The trip is refused if that Sim was deleted, including after the
        trip's starting deletion epoch.
    - **Pet and unknown-gender clothing lists.** The list fill
      (`0x4098f1`) adds the sex step only for genders 0 and 1.
      - Routines 24, 29 and 30 no longer refuse pets, and routine 31 no
        longer refuses non-human clothing.
      - Unknown genders stay refused in 24, 29 and 30.
    - **Deleted visitors' rows.** `outfit_rows::drop_deleted_rows` runs at
      all three lot-load purge sites.
  - **UI and HUD parity (Wave parity lane C, #516,
    `docs/decisions/20261127-ui-hud-parity-polish.md`):**
    - Kind-3 text entry as `cTSWinTextEdit2` (see the interface track).
    - **Balloons.**
      - The job panel's skill labels open the fame skill balloons.
      - Options help balloons get the same 250 ms fade as Live ones.
      - A reopen during a fade-out turns it around silently.
      - A close (a press, Escape in Options, F10) starts the fade-out at
        once. An Options balloon goes without a fade when its panel leaves
        or collapses.
      - In co-op, Help is checked against the player's own selection.
    - **Job performance** blinks green every 333 ms while it is below
      zero.
    - **Tutorial marker.** A UI Effect highlight draws UI graphic 4980 (3
      cells at 6 fps, order 0, 1, 2, 1).
      - It sits centred, 3 px above the control (`0x5de13f`), in place of
        the yellow outline.
      - It hides on a clear, on Escape, and under modal windows, shell
        ones included (`Game::set_shell_modal`).
    - The mist overlays keep their stored colour.
    - The dialog corners are pinned at 0 of 16,656 codes different.
  - **Goth late day (#513,
    `docs/decisions/20261127-goth-late-day-rng-parity.md`):** both streams
    match at every update, 1 to 44,200, under the frames the original
    drew. No simulation change (see Steps, item 2).
  - **The `.antics` v2 compiler (Track 8, #512,
    `docs/decisions/20261127-antics-v2-6-compiler.md`):**
    - `local[N]` is writable: `=`, compound assignments,
      `dec_gt(&mut local[N], ..)` and `set_to_next(.., dest: local[N])`.
      A write keeps the tree's layout, as a read does.
    - `dead_nodes { N: op 0x.. (8 bytes) -> true: T, false: F; .. }` at
      the end of a tree body (`dead_nodes: [..]` in `.air`) puts an
      original's unreachable nodes back at their numbers. It is refused in
      kind 4 trees, at node 0, and beside a wide inline call.
    - Identical `if` arms need no new pin: `keep_layout` keeps them apart.
    - `v2::loader::check_v2_file` checks a path and returns the pack
      config without reading the file.
    - Fixed a `#[slot(N)]` binding whose value reads `local[N]`: it was
      built in place, and is now built in a temporary and stored last.
      The bug predates v2.6.
    - 19 `std::globals` names became clean-room descriptions, with ids
      and signatures unchanged.
  - **Lint (Track 7, #515,
    `docs/decisions/20261127-antics-v2-6-lint.md`):**
    - The linter checks a pack file's path with `check_v2_file` and builds
      only the text it read.
    - `manual_raw_has_builtin` spells raw `local[N]` lines natively. The
      finding stands only if the whole-block rewrite builds the same
      bytes, within the budget of 8 trials per file.
    - `dead_nodes` footers lint clean.
    - Lifecycle trees get `keep_layout` advice that names the header's
      line.
  - **Lift (Track 9, #517,
    `docs/decisions/20261127-antics-v2-6-lift-finale.md`):**
    - Pins carry the original's unreachable nodes as `dead_nodes` footers:
      3,214 strict trees now carry one.
    - `keep_layout` is tried before any idiom is dropped, for a tree at an
      idiomatic level written with a `#[bhav(..)]` header (lifecycle
      blocks included). The two strict alarm trees lift with a native
      `if`/`else`.
    - Stores to unnamed locals are written as `local[N]`, after the reads,
      and kept only where the object builds the same bytes.
    - #515's 181 strict and 67 behavioral local findings are gone.
    - The four deferred `std::globals` renames (271, 272, 273, 363) are
      done.
    - Results (1,191 objects, 26,206 trees per mode). Neither mode has a
      DIFFERENT tree, an error or timeout, or an `fmt --check`-dirty file.

      | | v2.5 final | v2.6 |
      |---|---|---|
      | strict idiomatic | 21,244 (81.1%) | **24,461 (93.3%)** |
      | strict raw-fallback trees | 4,961 | **1,744** |
      | strict `dead_nodes` / `keep_layout` trees | — / 25 | 3,214 / 161 |
      | strict native `local[N]` writes / reads | 0 / 743 | 1,377 / 968 |
      | strict inline raw statements | 24,484 | 31,575 (3,217 whole raw trees became native) |
      | behavioral idiomatic | 25,590 (97.6%) | 25,593 (97.7%) |
      | behavioral inline raw statements | 11,894 | **10,397** |
      | lint, v2.6's linter (strict / behavioral) | 48 / 8 | **1 / 1** |
  - **Follow-ups:**
    - Dialogs (#511):
      - a 40 s timer for modal co-op dialogs;
      - a prompt identity for co-op answers that arrive late;
      - per-record kind-3 text;
      - a fallback widget for a choice whose text cannot be read;
      - a late joiner reading a notice whose caller has gone on;
      - a test with a real non-modal dialog from an install.
    - Travel and outfits (#514):
      - the per-lot-session clothing-list cache (`0x6e4890`, which needs a
        `World` field and co-op sync);
      - the native cleanup of an empty family on lot load (`0x428071`), in
        place of refusing the trip;
      - counting the return's MagiCoin report from the merged neighborhood
        (pre-existing).
    - Interface (#516):
      - `kHelpBtn`'s modal help window;
      - the job panel's gadget balloons and the family-portrait balloon;
      - the neighborhood lot button's marker offset;
      - marker visibility timing;
      - the clipboard keys and the double-click reading, to check on the
        harness.
    - Goth day (#513): the early-day state audit (see Progress).
    - `.antics`:
      - Track 9: `set_to_next(.., dest: local[N])` in trees written
        without their extra idioms (101 strict and 81 behavioral);
        translator spellings for the raw statements that keep pinned
        trees raw (`my.data[11]` reads, inherit spellings); drop the
        local-findings filter in `v2_5_lift_locals.rs`.
      - Track 7: the advice for a raw `set_to_next(.., guid: G, dest:
        local[N])` block should name the GUID's constant; a joint trial
        per file for local blocks past the budget; local lines that use
        `my.attr[N]`, `global[N]` or `stack.<field>`.
      - Lifted files that call the four renamed `std::globals` trees by
        their old names must be lifted again.
  - (Batch 27, #519, closed the empty-family cleanup and the return's
    MagiCoin report, and corrected the clothing-list cache: it appears to
    last for the process, not one lot session.)
- **Done (Batch 27 — the gap-closing wave and Scenario 1 Magic Town
  parity, #519–#524):**
  - **Travel and the neighborhood (lane B, #519,
    `docs/decisions/20261128-travel-empty-family-and-neighborhood-persistence.md`):**
    - **Empty families.** The house load deletes a family with no members
      (`0x428071` → `0x425efb`). The port now does this at:
      - lot boots and move-in;
      - saves and evictions;
      - departures and returns;
      - the neighborhood open.

      A trip home after every member left is no longer refused. The
      family record, its surname and its money go, the former members'
      records stay, and the lot opens vacant.
    - **MagiCoins.** The return's report counts them from the merged
      neighborhood.
    - **Outfit rows at the edit.** The original writes and flushes the
      character file at the edit (`0x587bbd` → `0x419fb9` → `0x41317c`).
      `sims-vm` exposes this as calls for the shell to make:
      `lifecycle::has_uncommitted_outfit_edits`,
      `lifecycle::commit_outfit_edits` and
      `travel::commit_visit_outfit_edits`. `sims-game` does not call
      them yet.
    - **Legacy home rows** yield row by row at a return and a trip on.
    - **The neighborhood open saves `Neighborhood.iff`** into its output
      copy. It is byte-identical to the recorded file with the recorded
      inputs. Every file is written beside its place and renamed in; a
      failure up to `Neighborhood.iff` puts every file back (rollback
      failures are reported). After that the backups go, and the imported
      `.FAM` files are used up last. An open that would save
      is refused when the output is the opened neighborhood or lies
      inside the install.
    - **Routing history.** Read-only accessors: `World::routing_history()`,
      `Lot::routing_history()`, `HouseUsage::days()` and
      `HouseUsage::totals()`.
    - **Corrections to #514.**
      - The clothing-list cache (`0x6e4890`) appears to last for the
        process.
      - Only the `F` fill (`0x4098f1`) was read.
      - The kind-3 rule also covers a traveling date's companion who is
        not a member.
      - There are 11 install-backed travel tests, not 12.
  - **Rendering and people (lane A, #520,
    `docs/decisions/20261128-cutaway-lighting-and-pet-animation-parity.md`):**
    - The cutaway's tool mask (`Focus::tool`), wall rows that keep an
      earlier row's leftovers, and the static-then-moving draw order (see
      the rendering track).
    - A person's light level fades over 250 ms (`People::set_pointed`,
      `People::level_fading()`).
    - Pets' posture clips 3/1/2 (`0x590430`) come from the type's own
      table or the global ones (`0x59db2f`), read in the original
      loader's byte and language-run order.
    - The slot-1 bone is `HEAD`, verified (`0x459677`). The pie-menu head
      was re-read, with no change.
    - A hidden person shows nothing they hold.
    - The bob is gated by its own tile and level.
    - Poses are given on the lot's outermost tiles too.
    - Ratchet: 3 Goth floors raised, none lowered.
  - **Harness (#521):** chained captures across lots, shot camera
    metadata, `shot-dialog`, `snapshot-userdata` and `--around N` (see the
    harness track).
  - **Magic Town lot 96, visual (#522,
    `docs/decisions/20261128-magic-town-visual-ratchet.md`):**
    - The terrain presets (`0x4c4648`) are ported, with the sun override
      (see the drawing-people track).
    - Lot 96 scenes are added to the ratchet; the fair frame went from
      51.3% to 98.02%.
    - The vendor cart's pie head and backdrop match pixel for pixel.
  - **Scenario 1, the Magic Town portal round trip (#523,
    `docs/decisions/20261128-magic-town-portal-capture-parity.md`):**
    at every lot-96 update the tick, the lot, global and C runtime streams
    and the object count match the recording, and the return matches its
    end (tick, streams, C runtime state, budget, people); see Steps, item
    4. Object state outside that summary and the returning traveler's
    stack, tokens and family flags still differ (see Next).
    - **Lot setters** take the host clock, the C runtime stream and the
      trip request. A destination that is not zoned residential seeds
      both streams from the host clock when one is supplied (`0x46d0d3`).
    - **`travel::GameThread`** carries the C runtime stream and the set
      of skeleton and appearance files already read:
      - from home into the destination;
      - from the destination into the return;
      - into an edited destination.
    - **Arrival clean-up (`0x445cd7`)** runs on Vacation, zoned-2 and
      Magic Town lots, and never on Downtown or Studio Town.
      - People are removed.
      - Objects with word 98 = 1 get the raw reset (`0x431be1`).
      - Objects with word 98 = 2 are queued for removal.
      - A seated person with a horizontal animator offset can still fail
        the removal (documented).
    - **The return rereads the home house's people** for the C runtime
      stream: 7,168 draws in the recording, before the reconcile's purge.
    - Placeholders always reset on a visit (`0x431f39`).
    - **Timed events at a restored layer's first update (`0x5992b3`)**
      are handled (`xevt`, interruptible, hand and censor words), which
      fixes the load of the home house after the trip. Restored `dress`
      and `undress` events still fail.
    - **`sims-content`: clips defined differently by two packs.** The
      definition in the exact directory first on the original's search
      path wins (`0x59e864`, path built at `0x583800`). This fixes the
      strict-mode stop on lot 96 at tick 1001.
    - **Found, not applied:** the house read sets registration flag 1 for
      grown types (`0x44010d`). Applying it makes lot 21's 27 placeholders
      run, and two Downtown cab tests in `sims-game` then stop reaching
      the cab. It needs a Downtown recording.
    - The arrival hour is explained: 10:00 belongs to Path A, a zoned load
      outside a trip, which is not ported.
  - **Ratchet replays the recording (#524, same ADR as #522, Decision 4):**
    - The lot 96 scenes replay the Magic Town capture in strict mode, and
      every floor rose (frame 99.37% / 99.12% / 98.94%).
    - A new `home-1002-after-portal` scene (frame 99.15%).
    - See the drawing-people track's ratchet entry.
  - **Follow-ups:**
    - `sims-game` wiring:
      - call `commit_outfit_edits` (a lot entered from the store) or
        `commit_visit_outfit_edits` (a visit) after a tick that leaves
        `has_uncommitted_outfit_edits` true;
      - call `People::set_pointed` from the pointer and the open pie menu,
        and redraw while `People::level_fading()`;
      - set `Focus::tool` from the Build tool in hand;
      - set `masks_built_at = None` on a terrain edit, undo and redo.
    - `sims-vm`:
      - the home lot asks no Help System question at update 3 after the
        return; once it does, the post-trip scene takes the recording's
        streams (`94811 2695357782 3202590978 968249527`);
      - the grown-type registration flag;
      - Path A;
      - the return built the original's way (the traveler's stack, the
        kind-2 tokens, family flag 0x08);
      - the visit's reset moved to the raw form;
      - a resumed trip's inputs (a travel-envelope field);
      - #519's open items (see Next).
    - `sims-ui`:
      - grey out Buy and Build on a community lot;
      - the pie labels' drop shadow;
      - the need bars' trend arrows in the lot 96 shots: #437 draws them,
        but the HUD neither samples nor draws trends at presentation clock
        zero, which is what the ratchet's still frames use.
- **Done (Batch 28 — `.antics` v2.7 and the Scenario 1 home-lot wave,
  #526–#535):**
  - **Scenario 1, the home lot after the return (#526,
    `docs/decisions/20261128-magic-town-portal-capture-parity.md`, "The
    home lot after the return"):**
    - **The premise was wrong.** Both builds ask the same help prompt at
      update 3. The first real difference was the return model: the
      port reset the traveler's stack, so it drew the lot stream from an
      idle tree.
    - **A traveler the frozen lot holds stays as frozen** (stack, position,
      uses, date word 77, home word 67). Only a member the frozen lot lacks
      is made and placed at the curb.
    - **Selection is the house load's** (the end of `0x4f1ae9`):
      `announce_house`, then `select_resident`.
    - **Generic Sims Call 42 (`0x4513a0`)** selects through the portrait
      (`select_first_of_type`, shared with `select_resident`).
    - `scenario1.rs` matches every update summary through seg1s update 408
      (tick 94811, streams `2695357782 3202590978 968249527`, 341
      objects), with the six recorded dialogs answered as recorded.
  - **Ratchet, the home leg locked to the recording (#527, ADR Decision
    5 of `docs/decisions/20261128-magic-town-visual-ratchet.md`):**
    - The home leg answers its six recorded dialogs itself
      (`replay_dialogs(&[])`, with update and caller checked).
    - Every recording scene gives `streams`, and `matches_through` is
      gone.
    - `home-1002-after-portal` is stream-locked and re-pinned: frame
      99.15% → 99.45%, people 0 → 82.84%. 12 of 12 scenes pass, and no
      floor was lowered.
  - **Ratchet presentation layers (#528,
    `docs/decisions/20261129-ratchet-hover-moving-and-tints.md`):**
    - The pointer palette at `+0x620` (`canvas::tint_pointed`,
      `Highlights::pointed`), with multi-tile and dynamic groups.
    - `TransientMoving` expires 1000 ms after it is drawn, per root. A
      tree that holds a person never expires (floor guard `0x434702`).
    - `sims_people::tint`: the raw a/b/c flags with precedence a > c > b,
      the D3D vertex light and the SRCCOLOR blend.
    - These are additive APIs that nothing calls yet. The ratchet is
      unchanged (12 of 12).
  - **Trip provenance, a co-op soak and the `sims-game` wiring (#529,
    `docs/decisions/20261129-motive-provenance-and-coop-soak.md`):**
    - `World::trip_request_tail` (`TripTail`: depth and tree) is recorded
      by Generic Sims Call 17, and the travel envelope is v6
      (`departure_tail`; v1 to v5 still decode).
    - When the same person asked for both the departure and the return,
      the port no longer emulates the asking tree's tail: the frozen tail
      reads the saved-state tokens back and restores the traveler's
      motives itself. This closes #526's motive residual and its
      second-companion case.
      Motives match bit for bit over all 196 captured states.
    - A two-peer soak (`coop_soak.rs`) ran about 40,000 ticks with
      fingerprints every batch, saves, a rejoin and a re-host, and found
      no desync.
    - `sims-game` now makes the #519 and #520 calls:
      - `commit_outfit_edits` or `commit_visit_outfit_edits` after a tick
        that leaves edits uncommitted (`Game::bind_outfit_store`);
      - `People::set_pointed`, and a redraw while `level_fading`;
      - `Focus::tool` in cutaway;
      - `masks_built_at = None` on a terrain edit, undo and redo.
  - **The co-op soak's CI flake (#535, test only):** the timer phase
    called `advance` on the co-op host, which paces ticks by wall clock,
    so on a slow runner it ran batches the soak did not compare (10 over
    a limit of 8). That phase now runs no batch
    (`advance_while(40_000_001, 0, |_| false)`), and the soak asserts that
    every batch is compared (`skipped == 0`).
  - **`.antics` v2.7 (#530–#534):**
    - **Lint prep (Track 7, #530,
      `docs/decisions/20261129-antics-v2-7-lint-prep.md`):**
      - local-block advice names GUID constants;
      - more cells: `global[N]` → `world.<name>`, `my.attr` and `my.data`,
        `stack.<field>`;
      - joint rounds of one block per object;
      - byte-identical on the v2.6 corpus (strict 0 → 261 findings,
        behavioral 0 → 53).
    - **Lift step 1 (Track 9, #531,
      `docs/decisions/20261129-antics-v2-7-lift-step1.md`):**
      - sound and `STR#` gaps settle after the code proof;
      - kept `stack_obj` saves;
      - literal compares go raw;
      - `for` loops that read the cursor through frame locals are refused;
      - the #515 lint filter is gone;
      - raw trees fell from 612 to 562 behavioral and from 1,744 to 1,694
        strict.
    - **Compiler (Track 8, #532,
      `docs/decisions/20261129-antics-v2-7-compiler.md`):**
      - labelled loops and blocks, with `break 'l` and `continue 'l`,
        cleanups that cross frames, and refusals (E0695);
      - nesting raised from 64 to 300 (`deep_stack`);
      - native spellings for lifted raw code: `breakpoint` pads,
        `push_interaction` from locals, `bcon[A]`, and scopes 21, 22, 34
        and 36.
    - **Label lint (Track 7, #533,
      `docs/decisions/20261129-antics-v2-7-label-lint.md`):**
      - the linter follows labelled blocks, `break` and `continue`;
      - a new `unused_label` rule;
      - three older false positives fixed: `with lock` treated as a read,
        `while true cancel_on_abort`, and the clobber rule in trees that
        keep their entry object.
    - **Lift finale (Track 9, #534,
      `docs/decisions/20261129-antics-v2-7-step3-finale.md`):**
      - a labelled dominator-tree structurer with node splitting (a
        245-node budget);
      - #532's spellings;
      - idioms given back statement by statement (`restore_idioms`);
      - results, with 0 DIFFERENT, 0 errors, 0 fmt-dirty files and no
        regressions in either mode:

        | | idiomatic | raw-fallback trees | inline raw statements |
        |---|---:|---:|---:|
        | behavioral | 26,201 (99.98%) | 612 → 4 | 10,397 → 4,616 |
        | strict | 25,039 (95.55%) | 1,744 → 1,166 | 31,575 → 29,308 |
    - **Final corpus lint (Step 4B):** release `lint` on `aa6dd2acb` over
      the 1,191 final lifted files of each mode:
      - 0 errors, and `fmt --check` is clean in both modes;
      - #533 ends all 62 behavioral and 6 strict
        `unbounded_loop_without_yield` false positives;
      - 0 findings of `unused_label`, `unused_decl`,
        `uninitialized_local_read`, `stack_obj_clobber_after_self`,
        `unreachable_code` and `stale_lint_allow`.

      | rule | behavioral (pre-#533 → now) | strict (pre-#533 → now) |
      |---|---:|---:|
      | `untyped_engine_field` | 0 → 810 | 0 → 597 |
      | `untyped_engine_constant` | 0 → 365 | 0 → 258 |
      | `prefer_method_syntax` | 0 → 148 | 0 → 89 |
      | `manual_raw_has_builtin` | 24 → 24 | 283 → 283 |
      | `collapsible_if_chain` | 1 → 1 | 0 → 0 |
      | `prefer_question_mark` | 0 → 0 | 0 → 1 |
      | `unbounded_loop_without_yield` | 62 → 0 | 6 → 0 |
      | **total** | **87 → 1,348** | **289 → 1,228** |

      Every new finding is inside a labelled block or loop that the
      pre-#533 linter did not walk, and each is kept only because its
      suggestion builds the same nodes. They are suggestions the lift
      could not see when it ran, not false positives.
    - open-pack: `lint --deny-warnings` and `fmt --check` are clean, the
      build is byte-identical to the pre-#533 build, and the spec runner
      passes 161 of 161 (156 in `open-pack/tests` and 5 in the runner's
      own probe, which explains #534's count).
  - **Follow-ups:**
    - Track 9: lift again with #533's linter so the byte-gated suggestions
      inside labelled code are applied (1,323 behavioral and 945 strict
      findings).
    - The rest are listed under Next.
- **Done (Batch 29 — the game parity wave, #537–#539):**
  - **Community visits, pie labels and need trends (#537,
    `docs/decisions/20261129-community-hud-pie-shadow-and-trends.md`):**
    - During a community visit, the HUD's Buy and Build buttons use their
      disabled art cell. They still take pointer hits, but send no mode
      command and play no refusal sound. A community lot opened for
      editing keeps both buttons.
    - Pie labels get a one-pixel dark-blue drop shadow, one pixel right
      and down, in the family-bin shadow colour. It is the same for
      normal, hovered and pressed entries and for submenu titles, and the
      label measurement and hit rectangles are unchanged.
    - The need bars are now tested at clock zero and through the first
      fade.
    - **Ratchet:** six floors rose and none was lowered. All 12 scenes are
      now at 99.32%–99.99% frame and 99.19%–99.99% panel:

      | scene | frame | panel |
      |---|---:|---:|
      | `lot96-fair-1016` | 99.37% → 99.77% | 97.88% → 99.71% |
      | `lot96-vendor-1031` | 99.12% → 99.50% | 97.65% → 99.45% |
      | `lot96-vendor-1046` | 98.94% → 99.32% | 97.43% → 99.23% |
  - **#528 wired into the game, and the open-pack house scheduled (#538,
    `docs/decisions/20261129-wire-528-render-and-open-pack-scheduling.md`):**
    - **Pointing** (object `+0x114` bit 0):
      - in Live mode, the listed pie-menu object lights if its listing has
        entries (`0x48c834`); otherwise the open menu's object lights;
      - in Buy mode, and in Build mode with a catalog object in hand, the
        object in hand lights while over the house (`0x485cbd`); otherwise
        the object under the pointer (`0x485aee`);
      - a multi-tile group lights as a whole, unless it is dynamic.
    - **Moving:** an object whose look changed, and each tile marked or
      cleared, moves for 1 s on the presentation clock. The window wakes
      for the next expiry (`Game::moving_due`,
      `TransientMoving::next_expiry_ms`). A restore drops the moving state
      and the marks. Still frames track nothing, so the ratchet is
      unchanged.
    - **The highlights are part of `LotKey`**, so a change repaints over
      the cached environment. The held passes take them too.
    - **Person and bob tints:** lit as `m + m·L` (`Tint::lit`), and
      blended parts as `s·s + d·(1 − s)` (`Blended`). A white material
      draws bit for bit as before.
    - **The open-pack house builder saves every object READY**, as the
      real houses do. Before, no open-pack object ran, its Sims took no
      orders and its phone showed no dialogs.
      - `coop_soak` drops its `wake()` workaround and still has
        `skipped == 0`.
      - Old open-pack saves are refused with `SaveError::OtherLoad`.
  - **Travel and co-op robustness (#539,
    `docs/decisions/20261129-travel-path-a-and-coop-modal-robustness.md`):**
    - **Path A** (`0x4f1ba3..0x4f1c2d`, `lifecycle::apply_vacant_zoned_load`):
      - a vacant zoned lot's load sets normal speed, the edit budget, the
        clean-up and the 10:00 clock, and clears family 0's funds;
      - it runs on the file load, a lot's first entry and reopening, a
        zoned arrival with no family, and a trip home to a vacant home;
      - this is the 10:00 that #523 traced to another route.
    - **`Saved` format 12** keeps a pending trip request and its
      `TripTail` across a save and reload; format 11 migrates with none.
      - Saves that carry out the trip drop them.
      - A trip declined in co-op is marked on the `Lot`
        (`Lot::set_declined_trip`), and every save to keep leaves it out
        with its tokens. The co-op snapshot keeps it.
    - **A `TripTail` ends when its frame leaves the stack**
      (`World::forget_trip_tail_below`): on a pop, a clear, the removals,
      the visitor clear and the orphan purges.
    - **Travel envelope v7:** a resumed trip replays the departure's
      arrival inputs (host clock, C runtime state, skeleton files) while
      the neighborhood is still at the leg's revision. After any other
      commit it starts the game thread afresh.
    - **Scenario 1's family recheck after the trip home:**
      - `data[2]` (the tutorial's lot) is left as the trip found it;
      - every live family's friend count is carried, or recounted after a
        concurrent commit;
      - family 0's stored funds clear on a vacant trip home;
      - the pin masks family flag bit 3, which only the unported web page
        export sets and nothing reads. That explains 25 against 17.
    - **Co-op protocol 5:**
      - `NonModalPrompts`: monotonic prompt ids and
        `Command::AnswerNonModalPrompt` (tag 15), synced after every tick,
        at attach and after a batch with no tick, so a paused game can
        answer;
      - the host's 40 s timer for blocking and non-modal dialogs, made when
        the dialog opens, and run again after a refused send or a snapshot
        restore; a restore rereads the non-modal text with the restored
        names;
      - the co-op placement marker's door parts
        (`Game::coop_marker_part_tiles`).
    - Every strict pin, the Scenario 1 pins, `coop_soak` (`skipped == 0`)
      and the 12 ratchet scenes are unchanged.
  - **Follow-ups:** see Next.
- **Done (Batch 30 — `.antics` v2.8, #541–#544):**
  - **Compiler and stdlib (Track 8, #541,
    `docs/decisions/20261129-antics-v2-8-compiler-stdlib.md`):**
    - `f(temps)` and `f(sim, temps)` lower to the native `call N(temps)`,
      with no copy, for any callee and in any call position. The call is
      refused for a frame wider than 8 words (the widest declaration
      counts), and for `bool`, closed-enum and typed-handle parameters.
    - `init()` / `main()` call the object's own block. They are refused
      for a missing or kind-4 block, and in a Sim tree.
    - Native spellings:
      - scope 37 as `stack_obj.type_attr[N]` / `h.type_attr[N]`
        (`&mut stack_obj.type_attr[N]` is refused);
      - scope 35 as `h.has_function[N] as i16`, since the engine computes
        it as exactly 0 or 1;
      - `create_object` slot modes 10–14 by name.
    - Typed names, each with a meaning cited from `sims-vm`:
      - 15 object words and 7 person words;
      - 6 world globals, read as `world.<name>`;
      - the `GenericRoutine` (20 routines) and `InterfaceMode` enums.
    - Measured and dropped:
      - `op 0x002c`: every site faults natively;
      - the `flags2` bits: no reader in `sims-vm`;
      - scope 27: already native;
      - a name for create mode 2, which reaches mode 1's place.
    - All 2,382 v2.7 lifts expand to identical `.air`.
  - **Lift step 1 (Track 9, #542,
    `docs/decisions/20261129-antics-v2-8-lift-step1.md`):**
    - Behavioral mode leaves out dead `padN:` bytes (7,814 → 1,221).
    - Behavioral `restore_idioms` takes 64 builds, up from 24. Inline raw
      statements fell 4,616 → 4,256, at a cost of +6% lift time. Strict
      stays at 24.
    - The re-lift under #533's lint clears its suggestions inside labelled
      code: lint 1,348 → 17 behavioral, 1,228 → 283 strict.
    - Duds:
      - `for .. else` search loops: only 20 of 1,279 labelled blocks fit;
      - a larger strict cap: 88 statements, and the slowest object nears
        the 60 s timeout;
      - taking back pads the ladder kept for nothing.
  - **Lint sync (Track 7, #543,
    `docs/decisions/20261129-antics-v2-8-lint-sync.md`):**
    - `untyped_engine_field` names #541's words.
    - `untyped_engine_constant` suggests `GenericRoutine` and
      `InterfaceMode as i16`.
    - A state now shadows the static `self.` names, through the object's
      own scope and its template's. A template in another module goes to
      the trial build.
    - A `create_object` mode name is no longer a read, which fixes a false
      `uninitialized_local_read` and a missed `unused_decl`.
    - Dud: `scope(35 | 37)` spellings in raw `local[N]` blocks. No such
      block is made only of `DST OP SRC` lines.
    - On the v2.7 corpus, findings went 1,541 → 8,383 behavioral and
      1,382 → 6,383 strict, all new names, with none lost. A 48-file
      spot check (1,272 edits) expands to the same `.air`.
  - **Lift step 2 finale (Track 9, #544,
    `docs/decisions/20261129-antics-v2-8-step2-finale.md`):**
    - The lift writes:
      - `f(temps)`: 2,129 behavioral, 858 strict;
      - `init()` / `main()`: 120 → 317 behavioral, 120 → 264 strict;
      - `type_attr[N]`;
      - `create_object` mode names (1,392 behavioral, 1,083 strict calls).
    - #543's typed names and enums come through the lint stage.
    - Duds:
      - `objects_by_guid` loops: 35 of 502 converted, and a failed one
        dropped its tree's `wave3` switch (43 strict objects regressed);
      - `has_function as i16`: no corpus site outside raw blocks.
    - Results, with 0 DIFFERENT, 0 errors, 0 timeouts, 0 fmt-dirty files
      and no object losing an identical, proven or idiomatic tree:

      | | v2.7 final | **v2.8 final** |
      |---|---:|---:|
      | behavioral inline raw statements | 4,616 | **3,009 (−34.8%)** |
      | behavioral inline raw lines | 48,198 | **42,894** |
      | behavioral `padN:` bytes | 7,814 | **527 (−93.3%)** |
      | behavioral lint findings (#543's lint) | 8,383 | **22 (−99.7%)** |
      | strict inline raw statements | 29,308 | **28,205** |
      | strict lint findings (#543's lint) | 6,383 | **285** |

      - `untyped_engine_constant` is 0 in both modes.
      - Behavioral lift time fell 1,564 s → 1,430 s against #543's main,
        because fewer trees fail and retry.
      - Idiomatic trees are unchanged: behavioral 26,201 (99.98%, 4
        raw-fallback trees), strict 25,039 (95.55%, 1,166).
      - One strict object gains raw statements (21 → 50) while losing raw
        lines. This is the node-layout gap.
    - open-pack builds byte-identical. `lint --deny-warnings` and
      `fmt --check` are clean, and the spec runner passes 156 of 156.
  - **Follow-ups:** see Next.
- **Done (Batch 31 — Scenarios 2 and 4, the ratchet at 16 scenes and the
  help window, #546–#549):**
  - **Scenario 2, the date trip and the outfit editor (#546,
    `docs/decisions/20261129-scenario2-downtown-and-outfit-parity.md`):**
    - `scenario2.rs` replays home → lot 21 → lot 26 → home. The tick, lot
      stream, C runtime stream and object count match at every update:
      3,972 on lot 21 and 3,710 on lot 26. The arrivals match in full
      (lot 26 at tick 277368 with 739 objects; home at tick 101228 with
      budget 2268), and so do 52 home updates. The funds ($50 cab, $149
      outfit), the three dialogs and both neighborhood write-backs are
      checked.
    - **The avatar registry outlives a lot** (`AvatarCaches`): skeleton
      catalogs, appearances and the walk's first snapshot go on across a
      trip.
      - A saved destination's read and the home reread give the world
        back the files and registry state they leave.
      - Scenario 1's `CRT_AT_DEPARTURE` drops by exactly one adult copy
        (1,392 draws), and its comparisons are as strict as before.
    - **The action serial is the game's** (`0x6e4904`), carried by
      `GameThread`. A read raises it (`objects::raise_action_serial`).
    - **The `GROWN` flag** (`0x44010d`) makes a placeholder type's
      registry word run from its first update.
    - Each of the five lot pickers draws one C runtime `rand()` for its
      title (`Interpreter::draw_panel_open`).
    - **The wardrobe's preview** builds a person copy's skeleton (1,392
      draws) and frees the copy's slot.
    - **A scheduler pass runs to the registry table's length**
      (`0x46d553`, `World::registry_len` / `highest_freed`). A load
      empties the table (`World::empty_table`).
    - The trip waits for the shell: the lot runs on from the request until
      the original leaves.
    - Formats: `Saved` 12 → 13, travel envelope 7 → 8, co-op protocol
      5 → 6, each reading the version before. Every strict pin, the
      Scenario 1 pins, `coop_soak` (`skipped == 0`) and the 12 ratchet
      scenes are unchanged.
    - The two cab tests wait for an idle traveler and step up to 6,000
      frames. The second-lot Go Home test excuses one known native
      error on a drive-by taxi.
  - **The ratchet, 12 → 16 scenes, and the floor-up button (#547,
    `docs/decisions/20261129-ratchet-scenario2-downtown.md`):**
    - The replay runs the whole multi-hop recording:
      - each leg says how it is reached;
      - each leg checks the update that asks for the trip
        (`asks_trip_at`);
      - special-panel answers go through `Game::answer_special_panel`,
        matched by update and request;
      - frames fill lot 21's 97 lost updates;
      - the global stream is skipped from each leg's `global_from`.
    - Four new scenes, each at the update in its screenshot window that
      matches best (see the drawing-people track).
    - The floor-up button greys when the upper level holds no object,
      floor or wall segment (`0x53ac5c..0x53ad36`, `0x479efe..0x479f3e`).
      This applies in Live and Buy modes (`Game::floor_up_enabled`,
      `CameraState::floor_up`). A disabled button gives no command, Tab
      plays the error sound instead, and `Move::LevelUp` does nothing.
    - The three lot 96 scenes are re-pinned with higher floors. No floor
      was lowered, and two runs give the same hashes.
  - **The help window (#548,
    `docs/decisions/20261129-help-system-dialog.md`):**
    - `sims_ui::help::HelpDialog` draws the original's window
      (`0x50e8d3`) from the install's art, with the geometry read from
      `Init` (`0x50e9b8`):
      - the nine-slice frame;
      - a 12-row topic list with its scrollbar;
      - a 340-wide article pane;
      - a centred OK button.
    - The last topic is restored on reopen, and Enter or Escape press OK.
    - Against a 1.91 capture, 229,630 of 229,646 pixels match in RGB565
      (99.993%). The 16 that differ are at the down arrow's corners.
      `ui_ratchet` allows at most 16. (Batch 34, #558: they were cell 4's
      corners, which cell 10 blends; 0 differ now.)
    - `Controls::modal_pause`: the pause button is steady red while the
      window is open over an unpaused Live game, and keeps blinking if
      the game is paused.
    - Fallbacks cover open-pack art, no topics and no art at all.
  - **Scenario 4, the home lot into the night (#549,
    `docs/decisions/20261129-scenario4-goth-night-parity.md`):**
    - `scenario4.rs` goes on from Scenario 2's trip home through seg4a to
      seg4k (ticks 101280 → 119145):
      - the tick, lot stream and C runtime stream match at all 18,795
        updates;
      - the 875 full dumps match except for one object word in 839 of
        them (residual 3);
      - the six dialogs and the pay (2268 → 2958) land at their recorded
        updates.
    - The player's inputs are replayed at the updates where they take
      effect: two portrait clicks, the camera turn and one pie listing.
      Find Location For's mode 5 reads the view's rotation (`0x43491c`).
    - `Lot::refresh_animator` replays a refresh the recording does not
      explain.
    - `Lot::hold_instance_lists` / `World::reread_instance_lists` keep a
      type's instance list in registration order, as a read leaves it.
    - No format changes. Every strict pin, the Scenario 1 and 2 pins,
      `coop_soak` and the 12 ratchet scenes are unchanged.
  - **Follow-ups:** see Next.
- **Done (Batch 32 — Scenario 4 in the ratchet, carried instance lists,
  portrait badges and mode gates, #551–#553):**
  - **The ratchet, 16 → 21 scenes, and the house panel's rooms (#551,
    `docs/decisions/20261129-ratchet-scenario4-goth-night.md`):**
    - The trip home's leg runs on through the 11 Scenario 4 segments. It
      replays:
      - the animator refresh;
      - the camera turn;
      - two selections;
      - the pauses;
      - one pie listing (new inputs `Select`, `Rotate`, `List` and
        `Refresh`);
      - the six dialogs the timer closed.

      It holds the portal's instance list (`held_lists`), checks the tick
      and streams at nine updates, and skips the global stream from
      update 2745.
    - New scene settings:
      - `panel`: the live-mode panel, opened with its own button;
      - `pie`: a press that opens the pie menu, closed after the frame;
      - `pointer`: a path, so the cutaway opens the rooms the pointer
        passed over.

      Everything a scene does for its frame is undone, and the scene
      fails if the tick or any stream moved.
    - **The house panel counts every indoor room** (`0x416622`). Word
      `+0x34` is set for every room the lot holds; the mark to recount is
      byte `+0x70`. On the home lot this gives 1836 square feet, 2
      bedrooms and 1 bathroom, as the original shows (before: 1008, 1
      and 0).
    - Five new scenes (see the drawing-people track). No floor was
      lowered, and two runs give the same hashes.
  - **A trip carries the game's type instance lists (#552,
    `docs/decisions/20261130-travel-carry-instance-lists.md`):**
    - The original keeps instance lists in the game's registry
      (`0x445857`), and a lot's clear keeps them (`0x44279a`). This closes
      #549's Decision 3.
    - Each leg (departure, hop and return) takes the set of listed types
      from the lot it leaves (`instance_types`). `carry_instance_lists`
      gives the next lot those lists in registration order:
      - filled for a lot loaded from a frozen snapshot;
      - empty for a lot read from its house file, which the read then
        appends to.

      A destination snapshot's own lists are dropped. The set only grows.
    - Build/Buy edit loads and an aborted trip carry nothing.
    - **Travel envelope v9** adds the types after v8's avatar state
      (sorted, each once; a repeat is refused). v1–v8 are still read.
      `Saved`, `SNAPSHOT_FORMAT` and the co-op protocol are unchanged;
      `BUILD_ID` changes.
    - `scenario2.rs` holds the list once, before the departure.
      Scenario 4 still matches (18,795 updates, 875 dumps), and every
      strict pin is unchanged.
  - **Portrait badges, the mode gates, the floor-up drop and test temp
    folders (#553,
    `docs/decisions/20261130-hud-portrait-action-icons-and-gates.md`):**
    - **Portrait badges** (`0x51eafd`), chosen from person words 86 and
      87 (`Resident::portrait_badge`):
      - a career icon from the job sheet's state 2;
      - or the replacement picture;
      - or nothing.
    - The icons are shrunk by `sims_ui::resample::scale`, the resampler's
      alpha-plane mode (`0x4ba778` with argument 1). It keys a pixel only
      when no weight survives, and stores the weight as alpha, so the rim
      blends. Five scenes' panel floors rise, to at most 99.91%.
    - **One mode gate** (`sims_ui::hud::mode_enabled`,
      `Game::mode_enabled`) covers:
      - F1–F3;
      - the panel's mode buttons;
      - the water tool cheat.

      A locked mode does nothing and plays no sound. Buy and Build follow
      `hud::edit_modes_enabled` (the controller's `+0x64`), and Live
      follows `+0x65` while global 32 is 1.
    - **The floor-up drop:** a view on floor 2 drops to floor 1 once
      floor-up is no longer allowed (`0x53ac5c` → `0x4cee08(1, 0)`,
      `Game::drop_to_ground_floor`, checked every frame).
    - **Test temp folders:** `common::TempDir` removes each folder on
      `Drop`. A full asset-backed `cargo test --release` leaves the
      `$TMPDIR` count unchanged.
    - Public API changes:
      - `Resident` gains a field;
      - `Kind::Portrait` gains `badge`;
      - `OPTIONAL_RESOURCES` goes from 33 to 34.

      No save format changes.
  - **Follow-ups:** see Next.
- **Done (Batch 33 — `.antics` soundness, portrait tips and the camera
  follow, #555–#556):**
  - **`.antics` soundness and cleanup (Track 8, #555,
    `docs/decisions/20261130-antics-soundness-and-cleanup.md`):**
    - **Test temp folders:** `ScratchDir` guards remove the 53 folders
      (packs, specs and FIFOs) that the test runner's unit tests left in
      `$TMPDIR` on every run.
    - **`&mut` stack-cell borrows:** `stack_obj.person[i]`,
      `stack_obj.attr[i]` and a Sim tree's `self.n` now snapshot
      `stack_obj` when the callee may move the cursor, and write the
      cell as set, store, restore. "May move" covers:
      - an explicit move;
      - the self-save scan;
      - a `&mut ObjectId` alias of `stack_obj`.

      Stepping a snapshot cell in place inside such a helper is refused,
      and so is an `inc_lt` / `dec_gt` bound that may move the cursor.
    - **BCON-named handles:** in a Sim tree's self-save scan, only a whole
      `Table.entry` is a constant read. Any other cell of a table-named
      handle counts as a cursor move.
    - **`f(temps)` checks every declaration** of the callee's id that the
      object sees, own trees and `extern` blocks. It refuses if any of
      them takes a `bool`, a closed enum or an unresolved type.
    - **`untyped_engine_field` has its own 48-build lint budget**, so
      other rules' byte-changing findings no longer starve it. This
      closes #544's `person[8]` → `suit` residual, and full-corpus lint
      findings drop from 22 to 17 behavioral and from 285 to 266 strict.
      The relift verdicts are unchanged, with 0 DIFFERENT.
    - Every fix builds the same bytes for all 2,382 v2.8 lifts and the
      open pack.
  - **Portrait tips, the camera follow and the help dialog's sounds
    (#556, `docs/decisions/20261130-hud-portrait-tooltips-and-follow.md`):**
    - **Portrait tip balloons:**
      - a press arms the portrait's timer (`0x5e4478`), and it fires
        after 250 ms with tips on, 333 ms with them off;
      - the balloon's title is the person's sign in parentheses (person
        data 70) and its body is the biography;
      - it swaps when the pointer reaches another portrait and closes
        when the pointer leaves the 180×95 block;
      - modals drop an armed tip;
      - `Kind::Name`, our own hover label, is gone.
    - **The camera follow** (`[0x6f6bac]`, toggled by `0x51c4c3`):
      - Enter and a portrait double-click toggle it; a person with
        replacement data 86 is centred on instead;
      - each frame centres on the followed person unless a pan is
        running;
      - the marker (art 4601) is drawn at the portrait's origin, with a
        2-pixel frame on art without it;
      - the follow ends on the arrow keys, pointer scrolling, a floor
        change from the buttons, centring on someone else, a restore or
        a co-op snapshot.
    - **The help dialog:**
      - OK and the rows click on the press (`0x5e4478`);
      - the scrollbars are silent;
      - a held arrow or track steps again every 200 ms or more while
        the pointer is on it (`0x5f6dc8`);
      - `ui_ratchet` still holds.
    - **Ratchet:** the lot 26 outfit scene draws the tip balloon and
      rises (see the drawing-people track), and `held_lists` is dropped
      from `ratchet.rs`.
    - Public API changes:
      - `Help::Portrait`;
      - `Resident::sign_word` and `Resident::balloon_sign`;
      - `PortraitBadge::Followed`;
      - `Controls::followed`;
      - `OPTIONAL_RESOURCES` goes from 34 to 35;
      - `Game::toggle_follow`, `Game::double_click` and others;
      - `Game::centre_on_selected` is gone, since Enter now toggles the
        follow.

      No save format changes: `followed` is interface state.
  - **Follow-ups:** see Next.
- **Done (Batch 34 — job panel balloons, Build-mode floor-up, the help
  window at 100% and per-record dialog text, #558–#559):**
  - **Job panel balloons, Build-mode floor-up and the help scrollbars
    (Interface, #558,
    `docs/decisions/20261130-hud-job-balloons-and-floor-up.md`):**
    - **Job gadget balloons (`0x530af1`):** the job panel's four gadgets
      (career, salary, performance, friends) open a balloon through
      handler `0x53074c` code 1:
      - a press opens one, another gadget replaces it in place, and the
        same gadget closes it;
      - `Help::JobGadget` (balloon ids 39–42) is 95 wide, placed by
        `job_gadget_rect`;
      - the friends gadget is hidden when the family has enough friends
        (`0x531050`);
      - `Texts::job` builds the text from the job panel's string table
        (start and end times, the performance bands at −60/−30/30/60),
        and the career picture comes from the job popup strip's row;
      - without the install's table (open pack) no balloon opens.
    - **Help-press guard:** every help balloon's press is refused unless
      the strip is expanded in Live mode.
    - **Build-mode floor-up (`+0x81`):** floor-up in Build mode follows
      `+0x81`, set when some tile of array 108 inside the lot border has
      bit 1 (`0x47aedf` / `0x47af54`). `upper_level_supported` reads it
      and `floor_up_enabled` gates Build mode, so #553's drop to floor 1
      and the Tab and button gates now apply in Build mode too.
    - **Help window scrollbars:** the vertical cells 6–11 are drawn (up,
      track, down, thumb); the bar's parts are 17 wide and 20 from the
      right edge, and the topic list's bar is hidden at 12 topics or
      fewer. The 16 differing pixels were cell 4's corners, which cell 10
      blends, so `the_help_topics_dialog_matches_the_191_capture` is now
      100.000% (0 of 229,646 pixels differ) and `ui_ratchet` requires 0.
      The narrower article for language 0x13 is not ported: the final
      layout resets the width to 340, so it has no effect.
    - New API: `Help::JobGadget`, `JobGadget`, `Texts::job`,
      `Kind::JobGadget`, `Kind::JobHelp`, `job_gadget_rect`,
      `Work::promotes`, `WorkLevel::hours`, `WorkLevel::description` and
      `Careers::insert_descriptions`; `WorkLevel` derives `Default`. No
      format changes.
  - **Per-record kind-3 dialog text and two tests (Dialogs, #559,
    `docs/decisions/20261130-dialog-kind3-record-text.md`):**
    - **Per-record text:** the original copies a record's text (`+0x44`)
      to the global `[0x6e4ac0]` (`0x451a6b..0x451a85`) when its caller
      reads a first-button kind-3 answer, taking the caller's first
      record (`0x44435c`). The port keeps a per-caller list,
      `sims_sim::Dialogs::texts` (`keep_text`, `take_text`, `prune_texts`,
      `aligned_texts`); deletion, the orphan purge and the travel strip
      drop texts.
    - **Formats:**
      - `World::encode` (snapshot 32) and the hashes are unchanged;
      - `Saved` 13 → 14 adds `dialog_texts`, and a 13 save gives each
        text-holding record the global's text;
      - a `WorldSnapshot` load forgets the texts
        (`Saved::forget_dialog_texts`);
      - the co-op fingerprint tail gains the texts, protocol 6 → 7, and
        the both-ways speculative tick compares the global's cell.
    - **Real-install non-modal test:** `install_non_modal_dialog.rs`
      (`SIMS_INSTALL`-gated) runs tree 4123's kind-4 inform. No timer
      answers it in 80 s, it survives a save and restore through a
      `TempDir`, and a press closes it (status 5). A second test sets
      kind 0, which the 40 s timer answers.
    - **Vacated-lot drop test (#539):**
      `lifecycle::tests::a_vacated_lot_drops_its_pending_trip_request_through_a_reload`
      covers evict and bulldoze.
  - **Follow-ups:** see Next.
- **Done (Batch 35 — running scenes at the frame before the shot, and the
  HUD residuals, #561–#562):**
  - **Running scenes, the pointed display and the viewer's help guard
    (drawing people and Interface, #561,
    `docs/decisions/20261130-pie-head-and-lighting-parity.md`):**
    - **Frame before the shot:** in the light capture mode the original
      draws a frame every 30 updates, and a shot taken with the clock
      running shows the last frame drawn before it began (the frame watch,
      `0x6f0f48`, set at `0x4d1b60`). The six running scenes whose
      captures carry the watch are pinned to that frame: 27 floors rise,
      none falls (see the drawing-people track's Batch 35).
    - **The pie head:** with the frame tick right, `pie-open-a`'s people
      rise to 94.05% (the misses were the walkers behind the pie, drawn 3
      ticks late). The head's camera, scale, light, centre and shading
      needed no change; 40 of its 3,363 pixels differ on its outline.
    - **`panel-job`'s floor:** the original's frame was drawn at tick
      116932, while the living room's lamp was still lit (it goes dark at
      116945). At the frame tick the floor and the lamp's pool match.
    - **Lot 26's display:** 1,697 of its 1,969 differing pixels are ours
      through the pointer's palette (`0x49bbfe`, offset 0.09), so the
      original drew it pointed. The pointer's position when the outfit
      editor closed is not recorded, so its box is left out (objects
      98.39% → 99.90%).
    - **The viewer's help guard:** `Controls::takes_help_press` holds
      #558's rule (a help press counts only while the strip is expanded in
      Live mode), and both the game's HUD and the viewer's call it.
  - **Job panel, edge-scroll unfollow and the help article (Interface,
    #562, `docs/decisions/20261130-hud-residuals-polish.md`):**
    - **Overlap at x 93–97:** add-child puts each child in front
      (`0x5dc2c5` → `0x5dc33c`), and a press goes to the first match from
      the front (`0x5dccee..0x5dcd2d`). The labels are added first
      (`0x52f68b`) and the gadgets after (`0x52ff02`), so the gadgets win
      there; x 98 and on reaches a label.
    - **Frozen job balloon:** `JobHelpPress` records the gadget, job and
      performance at the press (`0x530af1`) and pins them on every
      layout, in the game's HUD and the viewer's.
    - **`0x52f418` is by language, not by lot:** `0x52f40b..0x52f515`
      picks Western or tall-script tables (`0x4cfde1`: languages `0x0F`,
      `0x11`–`0x14`). `JobLayout::for_language` holds them as data with a
      test; the panel reads `JobLayout::WESTERN`, so nothing drawn
      changes.
    - **Edge-scroll unfollow (`0x4d4b06` → `0x4d53f7`):** the unfollow
      happens once, when the pointer enters the edge band, not on every
      step. A follow taken up again with Enter during the scroll lasts,
      and the co-op lobby and destination picker hold the edge scroll as
      the dialogs do.
    - **The help article has no scrollbar:** it is the generic static
      text window (`0x5e9b3f`), which makes none, so only the whole lines
      that fit are drawn. The topic list takes Home and End, and PageUp
      and PageDown move the selection 12 rows (`0x5f5bf7`, `0x5f579e`).
      `the_help_topics_dialog_matches_the_191_capture` still has 0
      differing pixels.
    - New API: `JobHelpPress`, `JobLayout`, `help::Key::{Home, End}`;
      `HelpDialog::key` takes only the key. No format changes.
  - **Follow-ups:** see Next.
- **Done (Batch 36 — Scenario 3, lot 69 with its dog, and `.antics`
  cursor soundness, #564–#565):**
  - **Scenario 3 (Game parity wave, #564,
    `docs/decisions/20261130-scenario3-house69-pet-parity.md`):**
    - `sims-vm/tests/integration/scenario3.rs` plays Scenario 4 through
      (`scenario4::played`), loads lot 69 in that game and replays a
      private recording's 31 segments (ticks 227244 → 239665): pie menus
      on the dog, picks and cancels, portrait clicks, the dog selected, a
      meal and 30 pauses. It is gated on `SIMS_SCENARIO3_CAPTURE`, and
      then needs `SIMS_SCENARIO4_CAPTURE`, `SIMS_SCENARIO2_CAPTURE` and
      `SIMS_INSTALL`.
    - **Result:**
      - the entry dump, the frames' tree words and the C runtime state
        match;
      - tick, lot stream, C runtime stream and global stream match at
        all 15,421 updates (the global stream moves 21 times, each from
        an interface event the replay gives);
      - all 1,683 full dumps match except three pinned residuals (194
        dumps) that no stream reads;
      - 10 paused shots are pinned exactly, and the dog's five pie menus
        are asserted empty.
    - **The pet gate (`0x4585b1..0x4585e7`):** a person whose word 65 has
      bit 1 or 2 is offered entries only when the listing's interaction
      target (`0x4582cf`) is the route marker type (made at `0x440b2d`);
      any other target lists nothing. The entries let through still need
      the person's kind in their flags. The gate is skipped only while a
      cheat-console flag (`0x6e4f68`) is set, which the port takes as
      clear. This replaces the listing's loud fault on a pet's menu.
    - **A load in a running game (`Lot::load_in_game`, `HeldGame`):** a
      lot loaded later in the same game keeps the skeletons read, the
      avatar registry, the action serial, the instance types, the
      game-wide type attributes, global 25 (`0x46cfb3`) and free will
      (global 30). From seg5c's last state the load draws 3,264 numbers
      and reaches the original's entry state exactly.
    - **Inputs:** portrait clicks, listings, highlights, picks and
      cancels land on the update after the first recorded frame at or
      after their command's end, with the global stream fixing the rest.
      Three animator refreshes (`0x58da12` with 0) at pauses and
      unpauses are replayed through `REFRESHED`.
    - No format changes; every strict pin, `coop_soak` and all 21 ratchet
      scenes are unchanged.
  - **`.antics` v2 cursor soundness (Track 8, #565,
    `docs/decisions/20261130-antics-cursor-soundness.md`):** all 2,382
    v2.8 lifts and the open pack build the same bytes.
    - **`with lock(x)` on a stack cell:** when the body may move the
      cursor, the lock snapshots `stack_obj`, and every way out (end,
      `return`, `break`, `continue`) unlocks the object it locked. A
      nested lock of the same cell is still refused.
    - **In-place stores:** `=` and `op=` keep Rust's value-first order,
      now pinned by tests. A flag method (`.set(..)` and the others) or
      `random_into` on a stack cell whose argument or range may move the
      cursor is refused, with advice to compute it into a local.
    - **Object `for` loops** (older bugs found in review): every exit
      puts back the cursor the loop started on, not the tree's entry
      object, and a `break` past a diverging `for ... else` now restores
      the cursor.
    - Both #555 "Not changed" items are closed.
  - **Follow-ups:** see Next.
- **Done (Batch 37 — indexed trees without the trailing return, and
  Scenario 3 in the ratchet, #567–#568):**
  - **Indexed trees without the trailing return, and the label lint
    (Track 8, #567,
    `docs/decisions/20261130-antics-indexed-tail-and-label-lint.md`):**
    all 2,382 v2.8 lifts and the open pack build the same bytes.
    - **`#[bhav(kind = 4, no_trailing_return)]`:** v2 writes the same
      `.air` text, `return true;` included, and only the header gains the
      flag. The `.air` backend then leaves out that last node, so the
      flagged tree is the plain tree less its last node, and an entry at
      or past it clamps onto the body's last node.
    - **Refused** when anything could reach the left-out node: a body
      that runs on past its end, a pending `defer`'s cleanup, a body that
      builds no node, a branch naming the left-out node, or an inline
      call to a callee with more than four frame arguments. Also refused
      off `kind = 4`, with `empty`, on a lifecycle block or on an inline
      helper. Without the flag nothing changes.
    - **The lifter** writes the flag on a standalone kind-4 tree when no
      branch names the node after the original's last and no node calls
      a tree. The install's one indexed tree now passes the code check
      (it stopped at "11 vs 12 entries"), and is inconclusive only
      because of a string table the decompiled object does not
      reproduce.
    - **The label lint:** #533 had already made the lint walkers follow
      labelled blocks; the v2.7 compiler ADR's Decision 4 was never
      updated. An audit of every walker confirms it, and six tests pin
      the flow through `break 'b`.
    - `expr(cmp, padN:)` stays deferred: the lifter still unwraps padded
      comparisons first, so the form would have no writer.
  - **Scenario 3 in the ratchet and the funds flash (Game parity wave,
    #568, `docs/decisions/20261130-ratchet-scenario3-house69-pet.md`):**
    - **The ratchet goes from 21 to 28 scenes**, adding seven paused
      scenes on lot 69 (see the drawing-people track's Batch 37); no
      floor or hash of the 21 earlier scenes moves.
    - **`Via::Load`:** a leg can be a house opened from the neighborhood
      view, loaded through `Lot::load_in_game` (`HeldGame`) with the
      recording's C runtime state and the 73 saved frames' bit 15. The
      home-lot leg now ends at update 18847 with a check there.
    - **Stricter legs:** `Via::On` and `Via::Home` need a trip under way
      and `Via::Load` none; nothing may come after the update a leg
      leaves after; every input must come by the last scene (so the
      recording's last unpause on lot 69 is left out).
    - **`Highlight` and `Pick` inputs** name an entry by its routine in
      the last `List`'s menu. The global stream holds throughout, since
      the dog's listing and highlight draw from it.
    - **The funds box's change flash (`0x53aeb4..0x53b03b`):** a funds
      change keeps the old amount lit (RGB565 `0x07FF`) for 250 ms, then
      shows the new amount lit for 200 ms, then unlit. It runs only under
      the funds-update flag `0x4000`, and a change on the update that
      ends the flash is consumed. The text is capped at 9,999,999
      (`0x4cecf5`), now also in the port's box. Still frames (clock 0)
      end any flash, so earlier ratchet frames are unchanged.
    - New API: `Controls::funds`, `FundsShown`, `FUNDS_OLD_US`,
      `FUNDS_NEW_US`, `FUNDS_LIT`. No format changes.
  - **Follow-ups:** see Next.
- **Done (Batch 38 — the money box over a person, the sign, and classic
  string tables with padded comparisons, #570–#571):**
  - **The money box and the sign (Game parity wave, #570,
    `docs/decisions/20261130-overhead-money-box-and-zodiac-sign.md`):**
    - **The box:** a person's tick hands a nonzero person word 1 to the
      interface before clearing it (`0x45ce61` → `0x4a69aa`), as
      `UiEffectEvent::Overhead`; the world and the streams do not move.
      Below −20000 it shows a number (magenta on black), −10000 and up
      money as the funds box writes it (green on navy); the sound kind in
      between still fails the tick.
    - **One box a person for 100 ticks** of `World::ticks` (`0x4d322c`,
      `0x437e68`), so it stays while paused; an older box drops at the
      person's draw, and a clock gone back drops it too. A restore and a
      co-op snapshot drop every box, and a box whose ID now holds another
      object is dropped.
    - **Size and place:** font 7's text rectangle plus 4, text at (2, 2);
      centred on the person's screen point (`sims_render::object_screen`,
      one pixel right, `POINT_RIGHT`) and `0xaf >> (3 − zoom)` above it,
      clipped to the house view. A hidden, off-lot or upper-level person's
      box is kept but not drawn.
    - **The sign:** the live panel's selection hook (`0x51c5a6`) writes
      the sign nearest the traits where person data 70 is 0, skipping pets
      (`0x51cd17`, `0x51cd44`). The port runs it on the first live frame,
      on a new selection and at once on a portrait press
      (`Hud::sign_to_save`, `Lot::save_sign`); co-op skips it. The strict
      pins do not see the write.
    - New API: `UiEffectEvent::Overhead`, `Lot::save_sign`,
      `sims_ui::overhead`, `sims_render::object_screen`,
      `Hud::{show_overhead, clear_overheads, draw_overheads,
      sign_to_save}`. No format changes.
  - **Classic string tables, the empty dialog table and padded
    comparisons (Tracks 8 and 9, #571,
    `docs/decisions/20261130-antics-mac-strings-and-expr-pad.md`):**
    - **`#[mac_resource] strings N`** writes a classic table back byte
      for byte (big-endian count, Pascal strings, chunk flags 0). The
      lifter writes it only when that rebuilds the chunk exactly, never
      on table 301. Refused on 301, on an empty table, for an entry over
      255 bytes and over 32,767 entries. `sims-vm` gains no semantics for
      the layout.
    - **The loader's byte swap** (0xa1 → `o`, 0xd5 → `'`, `0x4700f5`) is
      read both ways by the verifier (`verify/text.rs`) and the compiler's
      text-read fact (`mir::strings_read`).
    - **A declared empty `strings 301`** is now written (format −3,
      count 0, flag 0x10).
    - **`expr(a op b, pad4: 0xNN)`** keeps an Expression's unread byte 4
      in every condition, value and statement position. Only `pad4:`, a
      nonzero value up to 255, and one comparison of two plain operands
      are taken. The lifter writes it in strict mode and in pad-keeping
      behavioral trees.
    - **Measurements:** 2,368 of the 2,382 v2.8 lifts build the same bytes,
      and the other 14 differ only by the empty table 301; the open pack
      is identical. A targeted relift has 0 DIFFERENT:

      | mode | identical | raw statements |
      |---|---|---|
      | behavioral | 56 → 57 | 158 → 157 |
      | strict | 1,256 → 1,259 | 7,046 → 5,985 |

      The indexed-tree object now writes its classic table, and its trees
      that read it are proven.
  - **Follow-ups:** see Next.
- **Done (Batch 39 — callers dropping callees' `inherit` first, `#[pad4]`
  assignments, lint scoping, and the needs trend on the interface's clock,
  #573–#574):**
  - **Callee `inherit`, `#[pad4]` assignments and two lint gaps (Tracks 8
    and 9, #573,
    `docs/decisions/20261130-antics-callee-inherit-and-pad4-assign.md`):**
    - **Lifter ladder (`Plan::drop_callee_inherit`):** sits between
      `unmerge` and `drop_wave3` in strict mode only (in behavioral mode
      it saved nothing and cost 11 tables and desks 3 statements each).
      An unproven caller writes its `inherit` callees in their own
      context before giving up its own spellings. It is tentative once
      per caller — if the caller is still unproven a round later, each
      callee that no proven caller needs gets its context back — and a
      caller waits for the next build when another caller or the
      callee's own ladder already took that context in the same round.
    - **`#[pad4(0xNN)] a = b;`** (`ast`, `attrs`, `parser`,
      `lower/stmt.rs`): the assignment form of `expr(.., pad4:)`,
      writing one Expression node with unread byte 4 set across every
      assignment operator and bracketed targets (`scope(22, 0)`).
      Refused for byte 0 or >255, non-assignments, multi-node
      assignments, and local or `stack_obj` targets. The lifter emits it
      for padded assignments when pads are kept and PR I-4 spellings are
      on; `fmt` keeps the attribute on the assignment's line. Corrects
      #571: `dialog(kind: 6, ..)` was already spelled, and the clothing
      racks' padded assignments were what turned those trees raw.
    - **Lint (`src/v2/lint.rs`):** closes both #571 blind spots.
      `dialog_local_slot_mismatch` and the unused-`let` check now map
      `0xa1` → `o` and `0xd5` → `'` on `$Local:N` / `$TimeLocal:N`
      tokens. Call checks are scoped per object (top-level functions,
      imports, object members and extended template members), so a
      helper named `expr` in another object or an unrelated template no
      longer hides the builtin; the no-yield check stays file-set wide
      where scope is unknown (aliased or glob template imports) and
      inside template bodies.
    - **Measurements:** all 2,382 v2.8 lifts and the open pack build the
      same bytes as `main` (`ac3eb4e34`). A full relift of all 1,191
      installed objects has 0 DIFFERENT and unchanged identical,
      equivalent and inconclusive counts:

      | metric | `main` | #573 |
      |---|---:|---:|
      | strict raw statements | 27,144 | 17,011 |
      | strict raw trees | 1,166 | 1,165 |
      | behavioral raw statements | 3,008 | 2,996 |

      Strict: 931 objects better, 244 unchanged, 16 worse; behavioral: 2
      better, none worse. #571's 8 objects drop 300 → 33 (against 263
      before #571), the three clothing racks drop 46/45/48 → 29/28/31,
      and the strict lifts write 6,101 `#[pad4(..)]` assignments in 946
      objects.
  - **The needs trend on the interface's clock, and the live panel's
    clock (Game parity wave, #574,
    `docs/decisions/20261130-needs-trend-interface-clock-and-panel-clock.md`):**
    - **Interface clock (`sims_ui::interface_clock`, `0x6e54e0`):**
      ticked once per pass (`0x5d5e49` → `0x473509`), moving at most
      2000 ms a tick (`MAX_STEP_MS`). The needs pacer, arrow fades and
      HUD wakeups (`peek`) all read it.
    - **Needs button press (`0x51d694`):** pressing it in live mode
      points the bars and samples at once (`NeedsTrend::open_panel`),
      and the next frame samples again for flag 1 (`0x4ceceb(1)`).
      Switching to Needs without a press does neither.
    - **Open pie menu (measured, not traced):** while a pie menu is
      open, the live panel's update is held (no sampling, pointing,
      redraw or wakeup for a held sample), while the bars keep drawing
      and fading and the interface clock keeps ticking.
    - **Arrow ownership:** drawn arrows belong to the selection the last
      live-panel update (or press) pointed the bars at. A still frame
      shows them only for that selection; hiding them for one still
      frame (strip closed) does not lose them.
    - **Ratchet replay:** runs `Game::interface_frame` at each capture's
      recorded frames with recorded panel presses (`Input::Panel`) and
      pie menu (`Input::Menu`), applying inputs before the frame
      (model C). Legs without recorded frame schedules run no interface
      passes; stopping at update T leaves the same state as running
      straight through; a scene's strip goes back before the replay
      continues; and scenes check the recorded panel rather than
      pressing panel buttons.
    - **Live panel clock:** traced from the 0xdb minute signal
      (`0x46d3a2` / `0x46d4d3` → `0x40760d` → `0x4f65bf` → flag 0x2000 →
      `0x4ce81c` → strip `+0x170`). The port already writes 10:29 at
      `panel-house`, matching the capture's globals at that tick,
      closing the Scenario 4 panel-clock residual with no code change
      (panel floor stays 99.99%).
    - New API: `sims_ui::interface_clock` (`InterfaceClock`,
      `MAX_STEP_MS`), `Hud::interface_frame`, `Game::interface_frame`.
      No format changes.
  - **Follow-ups:** see Next.
- **Done (Batch 40 — pet need bars, `OnIdle` pass order, meter rounding,
  `OBJECT_COLUMN`, cost-aware callee context drops, and non-aliasing write
  havoc, #576–#577):**
  - **Pet need bars, `OnIdle` pass order, meter rounding and
    `OBJECT_COLUMN` (Game parity wave, #576,
    `docs/decisions/20261130-pet-need-bars-pass-order-meter-rounding-and-object-column.md`):**
    - **Pets' second bar set (`+0x134`):** `NeedsTrend` models both
      human (`+0x128`) and pet (`+0x134`) 8-bar sets, updated and
      pointed in lockstep (`0x51d149`, `0x51c9f4`, `0x51d694`), while
      `draw_for(now, pet)` and `animating_for(now, pet)` advance only
      the visible container (`0x50c2fa`).
    - **Exact `cSimsFramework::OnIdle` (`0x604ae6` → `0x5d5e49`) pass
      order and latched `[esi + 0x194]` meters:** splits the main-loop
      interface pass into pre-tick `interface_update` (`0x4ce390` at the
      previous pass's clock `T_{k-1}` and motives `U_{k-1}`) and
      post-tick `interface_draw` (`0x5d5e51` clock tick + `0x5d5eb5`
      draw at `T_k`). Latches displayed meter integers `[esi + 0x194]`
      resolved by pointed object ID (`0x4ea6a6([edi + 0x198])`), retains
      them across re-pointing (`0x513aa8`) until the next sample
      overwrites them, freezes them under an open pie menu, and hooks
      pre-tick sampling into standalone (`Game::advance_while`), co-op
      (`Game::advance_coop_while` via
      `CoopController::step_next_batch_with`) and `ratchet.rs` replays,
      with `PreparedNeedsPass` invalidation on mid-pass input changes
      and one-shot redraw reuse inside `Game::render()`.
    - **Meter rounding (`0x513c39`), `f32` color mix
      (`0x5138dd`/`0x513927`) and `OBJECT_COLUMN`:** replaces `.trunc()`
      with round-half-away-from-zero (`needs_history::meter_value`),
      casts both `left_t` and `right_t` to `f32`, moves
      `OBJECT_COLUMN = 1` directly into `sims_render::object_screen`
      across rotations `0..=3` and all three zooms, and removes
      empirical `sims_ui::overhead::POINT_RIGHT`.
    - **Co-op snapshot restore:** `Hud::clear_needs_trend()` resets
      histories, bars, drawn arrows, owner and latched meters (keeping
      `interface_clock` monotonic) from both `Hud::forget()` and
      `Game::sync_after_coop_snapshot_restore()`.
    - New API: `needs_history::{meter_value, NeedsTrend::{pet_bars,
      meters, draw_for, animating_for}}`, `PanelFrame::members` paired
      with object IDs, `Controls::meters`, `Hud::{clear_needs_trend,
      prepare_needs_trend_pass, interface_update, interface_draw,
      interface_frame_for, needs_sample_ready}`,
      `CoopController::step_next_batch_with`, `Game::{interface_update,
      interface_draw}`; `sims_ui::overhead::POINT_RIGHT` removed. No
      format changes.
  - **Cost-aware callee context drops and non-aliasing write havoc
    (Tracks 8 and 9, #577,
    `docs/decisions/20261130-antics-ladder-cost-and-write-havoc.md`):**
    - **Post-convergence `try_drop_callee_inherit` (`src/v2/decompile.rs`,
      `src/v2/mod.rs`, `src/v2/lint.rs`):** moves caller-initiated
      `drop_callee_inherit` out of the main fallback ladder into a
      post-convergence strict-mode pass (`run_ladder` keeps #573's
      one-round wait when an unproven callee drops its own `inherit`).
      Candidate drop sets (singletons ahead of multi-callee groups) are
      priority-ordered without hard pruning under a unified thread-local
      RAII budget (`v2::TrialBudgetGuard`: 160 initial builds, +64
      refund on improvement, 512 cumulative ceiling, rolling back
      cleanly on exhaustion). Trials reset only affected trees
      (`Plan::reset_tree` / `Plan::inherit_blocked`) and accept only
      when finalized strict reports (`finalize_core` /
      `strict_core_trees`) suffer no `verdict_rank` regression and
      strictly decrease lexicographic `report_cost`; cosmetic passes run
      once via `finish_finalize_lift`.
    - **Non-aliasing write havoc (`src/verify/live.rs`):**
      `Explorer::havoc_after_write` replaces blanket `havoc_shared` on
      opaque `Expression` stores (`Loc::Opaque`), preserving
      `Cell::Temp(_)` across non-aliasing callback-free scopes (`1, 3,
      4, 10, 12, 14, 15, 17, 18, 19, 22, 27, 28, 29, 30, 31, 36, 37`)
      and `Cell::Attr(_)` across those excluding stack attributes (`1,
      22`) plus temp scopes (`11, 13`), while retaining full havoc for
      `Global` (`6`), `Neighbor` (`24`) and unlisted scopes.
      Literal-bounded `inc_lt`/`dec_gt` loops across opaque writes (such
      as clothing-rack callee tree 4141) now finish under `max_steps`.
    - **Measurements:** all 2,382 v2.8 lifts and the open pack build the
      same bytes as `main`. Full 1,191-object relift has 0 DIFFERENT, 0
      verdict regressions, and unchanged verdict counts:

      | metric | pre-#573 (`ac3eb4e34`) | #573 (`fa82c5837`) | #577 |
      |---|---:|---:|---:|
      | strict raw statements | 27,144 | 17,011 | 16,757 |
      | strict raw trees | 1,166 | 1,165 | 1,164 |
      | strict idiomatic trees | 25,039 | 25,040 | 25,041 |
      | behavioral raw statements | 3,008 | 2,996 | 2,987 |
      | behavioral raw trees | 4 | 4 | 4 |

      Strict vs pre-#573: 948 better, 243 unchanged, 0 worse (−10,387
      raw statements, −2 raw trees). All 16 #573 regressions are
      eliminated (`269 → 393 → 220`, 0 worse than pre-#573; three
      largest `29 → 97 → 14`, `16 → 42 → 13`, `35 → 44 → 31`). Strict vs
      #573: 73 better, 1,114 unchanged, 4 worse (all 4 still well ahead
      of pre-#573; net −254 raw statements, −1 raw tree). Behavioral: −9
      raw statements vs #573 (1 better, 0 worse).
  - **Follow-ups:** see Next.
- **Done (Batch 41 — `DoModal` live-panel hold, Help Topics 40 s timer
  and #562/#570 HUD parity, `.antics` guard/nested-`if` collapse,
  verified negation flips and person engine words, and harness pie-menu
  retries + rotated `project()`, #579–#581):**
  - **`DoModal` live-panel hold, Help Topics 40 s timer and #562/#570
    HUD parity (Game parity wave, #579,
    `docs/decisions/20261130-pie-modal-loop-help-timer-sign-sites-and-hud-polish.md`):**
    - **Generalized `cGZWinMgr::DoModal` (`0x5dab4b`) live-panel
      `0x4ce390` hold:** `DoModal` calls `cSimsFramework::OnIdle`
      (`0x5d5e49`) directly and skips `0x604ae6` → `0x4ce390` for every
      modal loop (pie menu, Help Topics, modal UI dialogs, blocking
      simulation dialogs, special panels, shop/book/phonebook,
      destination picker, co-op lobby, and shell overlays), while
      non-modal simulation dialogs (`0x4f6c0e`) do not hold `0x4ce390`.
      Generalized `menu_open` to `Hud::do_modal_held()` +
      `Hud::set_external_modal(bool)`, synced across transitions and
      before `advance_while` (including `shell_modal` in `main.rs`),
      suppressing needs-sample wakeups in `needs_sample_due`,
      `needs_sample_ready`, and `Hud::next_blink_us`
      (`next_blink_us_with_modal`), and clearing outgoing VM dialog
      widgets before replay on direct `Lot::answer`.
    - **Help Topics 40 s auto-answer timer:** verified `0x53aaad` →
      `0x4f6b95` → `0x5dab4b` → `0x5ef849` → `0x5da820` → `0x5248a8` —
      `DoModal` keeps pumping `[cGZWinMgr + 0x1cc]` wall-clock timers.
      Removed the single-player Help Topics exception from
      `Game::auto_answer_held()` and removed `Hud::delay_auto_answer`
      from `Game::advance_while` (without modeling the separate 200 ms
      button-up phase).
    - **`JobHelpPress` balloon retention:** traced `[live_panel +
      0x158]`, all 29 callers of `cTSWinBalloon::Dismiss` (`0x50fb7f`),
      `0x51c5a6`, and `0x531050`. Split
      `sims_ui::hud::help_matches_snapshot` (press guarding) from
      `sims_ui::hud::help_stays_open` (open-balloon retention) so an
      open `Help::JobGadget(_)` keeps its press-time text across
      resident switches on the Job tab (adults, children, pets, Fame,
      and when the Friends gadget hides).
    - **Help Topics mouse wheel:** verified `WM_MOUSEWHEEL` (`0x5d68a7`)
      → GZ `0xe` → `vtable[+0x104]` is `0x5dd9b8` (no-op) on the Help
      Topics dialog (`0x66b928`), topic list (`0x675734`), and scrollbar
      (`0x675ac8`); `HelpDialog::wheel` now returns `false`.
    - **`Enter` during edge scroll:** traced `0x4d53f7`, `0x4d5160` →
      `0x4a81cc`, `0x4a8a18..0x4a8b6c`. `Game::edge_scroll` preserves
      `camera_pan` and view while a smooth pan or live follow is active,
      and `is_edge_scrolling` suppresses redundant display wakeups once
      follow owns an already-entered edge band.
    - **Remaining zodiac-sign write sites traced:** verified `0x4ea693`
      (off-lot neighbor-record fallback in `0x4ea662` → `0x51cd44`) and
      `0x528c9c` (Relationships card balloon in `0x528bdd`).
    - Verification: 28/28 ratchet scenes pass (0 floor drops), Help
      Topics at 0 diff px. New API: `sims_ui::hud::help_stays_open`,
      `Hud::{set_external_modal, do_modal_held}`. No format changes.
  - **Guard/nested-`if` collapse, verified negation flips and person
    engine words (Tracks 8 and 9, #580,
    `docs/decisions/20261130-antics-readability-guards-and-engine-words.md`):**
    - **Transactional short-circuit lowering, polish and lint:**
      extends `try_lower_short_circuit_if` (`lower/cond.rs`) for
      zero-overhead `if c1 || c2 || .. { break/continue; }` whenever
      `last_result` matches `__cond != 0` on every observable and
      faulting path (with transactional rollback and `stmt_marks`
      rebasing); adds byte-verified `guard_chain_spellings` (return
      guards in their own pass ahead of loop jumps) and
      `nested_if_spellings` to `Model::polish`; and adds
      `same_bytes`-verified advisory lints `collapsible_guard_chain`
      and `collapsible_if`.
    - **Formally-verified behavioral `!(a op b)` flips
      (`decompile.rs`):** expands `negated_comparisons` to compound
      `&&`/`||` `if`/`while` headers, uses direct BHAV `check_tree`
      (including settled-gap trees while never downgrading `Identical`),
      per-tree bisection (`NEGATION_BUILDS = 12`), and exact
      `new_checks == checks` acceptance; strict mode and
      `observe_last_result: true` remain unchanged.
    - **Verified `person[N]` engine words and `std::flags::RouteSide`:**
      adds `RouteSide` (`Front = 1`..`FrontLeft = 8`) and 15
      `sims-vm`-verified `person[N]` words (`21, 22, 23, 36, 37, 41, 42,
      44, 45, 60, 62, 67, 68, 73, 84`) across `SIM_PERSON_WORDS`,
      `SIM_WORDS`, `HANDLE_WORDS` (plus 5 saved-neighbor `i16` words
      `21, 22, 23, 60, 67` in `neighbor_cell`), wired into `lint.rs`
      (`field_flags`, `flag_word_type`, `route_side_constant`).
    - **Measurements:** all 2,382 v2.8 lifts and the open pack are
      byte-identical (0 open-pack lint warnings). Full 1,191-object
      relift has 0 DIFFERENT, 0 verdict diffs across 26,206 trees, and
      0 `raw { }` block diffs (`2,716` behavioral / `13,243` strict):
      - behavioral: `−18,024` lines (`890,961 → 872,937`), `+4,120`
        `||`, `+2,831` `&&`, `−396` `!(a op b)` (`14,620 → 14,224`),
        `allow(negated_comparison)` `2 → 0`, `.person[37]` `171 → 0`
        (`171` `.route_side`, `80` `RouteSide::`), `935` newly named
        person words;
      - strict: `−15,225` lines (`945,434 → 930,209`), `+3,631` `||`,
        `+2,167` `&&`, `!(a op b)` untouched (`18,541`), `.person[37]`
        `390 → 291` (`99` `.route_side`, `88` `RouteSide::`), `789`
        newly named person words.
  - **Harness pie-menu settle retries and 4-rotation `project()`
    (Comparison harness, #581):** unified `Runner.poll_menu()` retries
    (`MENU_SETTLE_UPDATES = 10`, `menu_unreadable` logging, partial-data
    validation, second-window fallback, full menu-identity + action
    checks in `press_entry()`, `UntilPush` wakeups, paged-parent and
    same-label submenu checks) plus 4-rotation `project()` matching
    `Camera::rotate_fine` / `Camera::project_fine` (`387` harness tests
    passing; pause-pair counting deferred).
  - **Follow-ups:** see Next.
- **Done (Batch 42 — Relationships card balloon, `0x528c9c` zodiac
  write, Interests balloons, and `.antics` twin-branch/multi-arm `const`
  branch-specialization anti-unification, #583–#584):**
  - **Relationships card balloon, `0x528c9c` zodiac write and Interests
    balloons (Game parity wave, #583,
    `docs/decisions/20261130-relationships-card-balloon-and-zodiac-sign-write.md`):**
    - **Relationships card balloon (`0x51c050..0x51c1e0`, `0x528bdd`,
      `0x527ef7`, `0x5281c6`, `0x52838f`):** activates on mouse press
      (`Help::Relation(u16)`), toggles closed on re-press with
      `UI_whoosh`, replaces in place without `UI_whoosh` on another
      card, draws lit bar colors (`LIT_GREEN`/`LIT_RED`) while hovered
      or open, and dismisses on paging or filter buttons (resetting
      `relations_page = 0`). Exact `Live.iff STR# 132` formatting:
      lifetime bands (`[-59, -19, 20, 60, 100]` permuted `[0, 3, 1, 4,
      2]`), top-band `pink_heart` > `friends` > band override,
      `0x4e9af8` full name (`data[32] != 0 && data[32] != 4 &&
      data[61] != 0`, preserving leading space on surname-only),
      `" (Sign) -- <bio>"`, and `"\n\n"` before relationship text.
      Shared `Neighborhood::family_surnames_from_file` /
      `family_surnames` (`sims-content`, used by file-backed `sims-game`
      and `sims-viewer`) and `Game::families_from_stored` (wired into
      `open_from_store_cached` and `travel_shell.rs`) supply registered
      family surnames while skipping orphan `FAMs` chunks.
    - **`0x528c9c` zodiac-sign write (`Lot::save_sign_for_guid`,
      `0x4ea662`):** resolves `data[0..]` on the first on-lot person
      matching GUID with off-lot neighbor-record fallback (`0x4ea693`),
      writing `data[70]` when `0` for humans and pets alike (skipped
      when `0x4e9af8` is empty, and skipped in co-op while the balloon
      still renders the resolved sign).
    - **Selection-change refresh (`0x51cb04..0x51cb23`) and Interests
      balloons (`Live.iff STR# 140/142`, `0x50f171`,
      `0x51c20d..0x51c2f5`, `0x51cb37..0x51cb81`):**
      `Help::Interest(0..19)` anchored to the live strip stays open
      across paging and human switches and dismisses on switching to a
      pet. `sync_live_selection_refresh` commits clamped pages
      (`hud::clamp_pages`), immediately dismisses vanished slots or
      mismatched balloons with `UI_whoosh`, and runs `0x528c9c`
      synchronously; `Hud::press` validates hit card identity via
      `hud::relation_at`; `DoModal` pins both `last_live_snapshot` and
      `modal_held_relation` across resizes and background selection
      changes.
    - Verification: 28/28 ratchet scenes pass (0 floor drops), Help
      Topics at 0 diff px, `ui_oracle_tour` 5/5. New API:
      `Neighborhood::{family_surnames_from_file, family_surnames}`,
      `Lot::save_sign_for_guid`, `household::{nearest_zodiac_sign,
      relation_zodiac, person_data_for_guid}`,
      `Snapshot::with_relation_surnames`, `Relation::{sign,
      surname_family, surname}`, `Help::{Relation, Interest,
      same_balloon}`, `Texts::{set_relations, set_interests, relation}`,
      `format_relation_full_name`, `Kind::RelationHelp`,
      `hud::{visible_relations, clamp_pages, relation_at}`,
      `Game::set_families`, `Hud::relation_sign_to_save`. No format
      changes.
  - **Twin-branch and multi-arm `const` branch-specialization
    anti-unification (Tracks 8 and 9, #584,
    `docs/decisions/20261130-antics-const-branch-specialization.md`):**
    - **Byte-verified `const_branch_spellings` + `keep_joint_tracked`
      (`decompile.rs`):** runs in `Model::polish` after
      `match_spellings` (`CONST_BRANCH_PASSES = 3`,
      `POLISH_CONST_BRANCH_BUILDS = 24`) on 2+ arm `if`/`else if`/`else`
      (no `if let`) and `match ... _ => ...` (including mixed yielding +
      diverging arms), anti-unifying multi-line (`>= 2` non-empty lines)
      arm bodies across atomic compile-time constant operands (including
      `[index]` positions) with hole deduplication, parsed-statement
      start-line gating, scoped refusal keys, rendered line savings
      ranking, and crisp profitability gates (`1 <= unique_holes <=
      region_lines.min(6)`, `orig_lines >= rewritten_lines + 2`).
    - **Compiler-backed `unused_decl` slot tracking
      (`lower/{mod,object,lvalue}.rs`, `lint.rs`):** records
      diagnostic-only `ExpandedV2Object::self_attr_indices` at the
      compiler's two owning-object `self.attr[..]` / `me.attr[..]`
      lowering sites (zero change to `.air` or IFF output) so
      `FileLinter` accurately honors module imports, template
      aliases/overrides, receiver shadowing, expression guards, constant
      casts, and helper reachability for `#[slot(N)] state`.
    - **Measurements:** all 2,382 existing v2.8 lifts and `open-pack`
      are byte-identical (`0` open-pack lint warnings). Full
      1,191-object relift (`0 DIFFERENT`, 0 verdict diffs across 26,206
      trees, 0 `raw { }` regressions, 100% `fmt --check` canonical, 0
      lint regressions):
      - behavioral: `872,937 → 858,182` (`−14,755` lines, `−1.69%`, 402
        objects; `+870` `const = if`, `+212` `const = match`, 3 lint
        improvements);
      - strict: `930,209 → 925,766` (`−4,443` lines, `−0.48%`, 308
        objects; `+532` `const = if`, `+46` `const = match`).
  - **Follow-ups:** see Next.
- **Done (Batch 43 — authoritative `World::person_outfits` rendering,
  right-click camera-drag hover suppression, rotated container-slot
  animator offsets, and `.antics` v2 Breaking Syntax Modernization PR A,
  #586–#589):**
  - **Authoritative `World::person_outfits` rendering, canonical catalog
    resolution, and fallback `body_alt`/accessories (`sims-people`,
    `sims-sim`, `sims-vm`, `sims-content`, `sims-net`, #586,
    `docs/decisions/20261130-people-render-world-person-outfits.md`):**
    - **Authoritative live outfit & pie-head rendering (`0x58a178` /
      `0x591a52`):** `People::update` and pie-head rendering
      (`People::pie_head`, `People::pie_head_in_viewport`, animated
      pie-head) share cached `Body` rendered from
      `World::person_outfits` in live `BoundSlot::order`
      (`0x599427`/`0x583559`/`0x462290`), covering all 61 native suits
      (`0..=60`), variants (`data[21]`), live hand states
      (`data[22..23]`), `body_alt`, head swaps, bound accessories,
      accessory-only live outfits, and deliberately empty initialized
      live outfits (`PersonOutfit::initialized` set on `Read`, `GROWN`,
      `Reset`, `Dress`, and `ChangeSuit`). Honors registered lowercase
      `"none"` live slots (`0x5a044d`).
    - **Canonical catalog resolution, material resilience, and
      fallbacks:** canonicalizes catalog locations
      (`canonical_catalog_location` / `Resource::canonical_location`,
      lowercase `/` paths) across `People::eager_suit_catalogs`,
      `World::loaded_indexed_suit_catalogs`, `BoundSlot::catalog`,
      `coop_world_hash`, and `Assets::read_location`; resolves
      `0x5d41db` case-sensitive built-in untextured materials before
      BMP lookup and falls back to `"Flesh"` when a matched override
      bitmap is missing (`0x5d1486`); preserves saved `body_alt`
      (`appearance[2..4]`) and empty-appearance accessories across
      fallback paths (`Outfit::from_person`, `Outfit::with_saved_extras`,
      `Cast::residents`/`residents_in`, `Clothes::wear`).
    - **Persistence & protocol:** bumps `Saved::FORMAT` `14 → 15`
      (deterministic `v14 → v15` migration), `sims_net::PROTOCOL_VERSION`
      `7 → 8`, and travel envelope `9 → 10`
      (`OUTFIT_META_ENVELOPE_VERSION = 10` carrying `PersonOutfitMeta`
      and `AvatarCaches::suit_catalogs`; `World::encode`
      `SNAPSHOT_FORMAT = 32` unchanged).
    - **Ratchet:** 23/28 scenes bit-for-bit identical; gains on first
      lot-21 near (`99.87% → 99.88%` frame, `99.09% → 99.65%` people),
      `lot96-fair-1016` (`99.82% → 99.83%` frame, `65.11% → 66.49%`
      people), and `home-1002-after-portal` (`82.84% → 83.40%` people);
      newly rendered ride-cart accessories on `lot96-vendor-1031`/`1046`
      unmasked un-offset container-slot placement (closed immediately in
      #588).
  - **Right-click camera-drag hover and picking suppression
    (`sims-game`, `sims-ui`, #587):**
    - **Explicit drag state & capture hygiene:** added
      `Game::camera_dragging`, `Game::can_camera_drag()`, and
      `Game::set_camera_dragging(bool)` to clear `pointer`, Live
      `reached`/`listed`/`highlighted`, edge scrolling, Live and tool
      cutaway `focus.pointer`, transient Build hover overlays/wall
      cursor, and transient HUD hover (`Hud::clear_hover()` /
      `CameraPanel::clear_hover()`) without dismissing open help
      balloons, playing `UI_whoosh`, or dropping/recreating held Buy
      items (`buy_cursor`). Added overlay-aware `over_panel(point)`,
      `Hud::has_pointer_capture()`, `CoopOverlayButtons::has_capture()`,
      and `Game::release_background_captures()`.
    - **Stale hit-buffer & host reconciliation:** added
      `pick_buffers_stale()` / `press_pick_buffers_stale()` (tracking
      `drawn_camera`, canvas size, `drawn_restore_generation`, and
      `drag_pan_unrendered`, plus `&self.drawn_camera` grab offsets) so
      releases or clicks before the final pan/wall-change/restore frame
      redraw never pick from stale hit buffers; added
      `App::reconcile_camera_drag()` and symmetric Left/Right button
      ownership (`App::left_pressed`) shared across `Session::Standalone`
      and `Session::Shell`.
  - **Rotated container-slot animator offsets (`sims-sim`, `sims-vm`,
    `sims-people`, `sims-net`, `sims-game`, #588,
    `docs/decisions/20261130-people-container-slot-animator-offset.md`):**
    - **Authoritative offset & VM lifecycle (`0x454ceb -> 0x58933b ->
      0x5921f0`):** stores `+0x8c..+0x94` directly on
      `sims_sim::animator::Animator::offset` (`placed_position()`,
      `placed_position_unchecked()`), maintained across
      `primitives/snap.rs`, `animator::start_route` (`0x589c85`),
      `head::model`, `head::top_of`, and `restore::restore_animator`
      (`0x591dc0` / `0x589220`), removing obsolete derived-offset
      `Trap::Unsupported` guards.
    - **`sims-people` rendering & lot-edge gating:** applies
      `placed_position()` to `person::placement`, terrain lookup and
      `PoseCacheKey` in `lot::People::refresh_poses`, and negative
      lot-edge visibility/fade gating (`0x590b9f`, `0x590bb6`,
      `0x590dc0 -> 0x5912e1`, keeping owning-object tile eligibility for
      held objects and plumb bobs).
    - **Persistence, protocol & typed save updates:** bumps
      `Saved::FORMAT` `15 → 16` with legacy `None` marker and backfill
      across lot restore, travel, frozen-home return, and legacy Gen 1/2
      snapshots; appends a backward-compatible Gen 3 `WorldSnapshot`
      trailing extension (`SNAPSHOT_FORMAT = 32` unchanged); replaces
      raw `Saved` byte splicing in `sims-game` with typed
      `Saved::with_world`; bumps `sims_net::PROTOCOL_VERSION` `8 → 9`
      and hashes non-zero offsets in `Lot::coop_world_hash`.
    - **Ratchet:** 25/28 scenes bit-for-bit identical, 0 floors lowered;
      beats pre-#586 floors on `lot96-vendor-1031` (`99.65%` frame,
      `99.88%` surface, `99.93%` objects, `34.56%` people) and
      `lot96-vendor-1046` (`99.53%` frame, `99.95%` surface, `99.85%`
      objects, `29.35%` people); `lot96-fair-1016` SHA re-pinned at
      `99.83%` frame / `66.49%` people.
  - **`.antics` v2 Breaking Syntax Modernization — PR A (Track 8, #589,
    `docs/decisions/20261130-antics-syntax-mod-bcon-strings-bits.md`):**
    - **Single-path breaking Rust-idiomatic syntax (zero legacy parser
      compatibility aliases):** replaces `bcon` / `extern bcon` with
      `#[bcon(id = N[, label = "..."])] [pub] mod` and `#[bcon] [pub]
      extern mod`; replaces `strings` with `#[strings([id = N][, label =
      "..."])] const NAME[: &[&str]] = &[...];` (`id` defaults to `301`,
      stackable `#[mac_resource]`, table-301 `DIALOG[0]` indexing with
      `$Local:N` lint tracking, per-table `s<id>_<idx>` `.air` naming);
      replaces infix `flag_test` / `flag_set` / `flag_clear` with
      postfix `.has_bit(n)` / `.set_bit(n);` / `.clear_bit(n);`
      (supporting `#[pad4(0xNN)]` and single-statement `match` arms,
      while `raw { ... }` preserves `.air` grammar), with explicit
      migration diagnostics across parser, attributes, lowering,
      formatter, linter, lifter, and `std/flags.antics`.
    - **Verification:** **1,718** `sims-antics` tests passing;
      `open-pack/` 100% byte-identical FAR/IFF/WAV, `fmt --check` clean,
      `lint --deny-warnings` 0 warnings, and **156/156** tests passing;
      full 1,191-object behavioral & strict relift across 26,206 trees
      with **`0 DIFFERENT`**, **`0`** verdict diffs, **`0`** `raw { }`
      regressions (`2,716` behavioral / `13,243` strict), **`0`** legacy
      syntax hits outside `raw { }`, **`100%`** (`1,191/1,191`) `fmt
      --check` canonical, and **`0`** per-file lint diffs.
  - **Follow-ups:** see Next.
- **Done (Batch 44 — Performance optimization wave PRs 1–3 and `.antics`
  v2 Breaking Syntax Modernization PR B, #590, #592, #593, #594):**
  - **Optimization PR 1 — VM hot-path, compile-time tables, boxed `Trap`,
    and thin LTO (`sims-core`, `sims-formats`, `sims-content`, `sims-sim`,
    `sims-vm`, `sims-render`, `sims-ui`, `Cargo.toml`, #590,
    `2a5f5f52d`):**
    - `CowMap::keys_version` O(1) autonomy guard + `get_mut` unique-owner
      fast path; pre-resolved `Animations::clip`; hardware
      single-precision `F32` arithmetic for `.single()` paths (`pose`,
      `routing::search::length`, `animator::follow`, with `Ext` fallback
      on subnormals/out-of-range integers); compile-time `.rodata`
      `BLEND_TABLE` & `SAMPLE_DELTAS`; boxed `Trap(Box<TrapKind>)` with
      lazy `.ok_or_else` callsites; workspace `[profile.release] lto =
      "thin"`.
    - **Benchmarks (100% bit-exact):** `TICK_43200` **`-30.0%`** wall
      (`1.524 s → 1.066 s`, **`1.43×`**); 852-object community lot (5,000
      ticks) **`-31.6%`** wall (`1.808 s → 1.237 s`, **`1.46×`**);
      cold `blend_table` init `28.14 ms → 0.00 ms`; `sample_deltas`
      **`~172×`** (`1.143 ms → 0.0067 ms`).
  - **Optimization PR 2 — Renderer, steady-frame & safe `wide` portable
    SIMD (`sims-render`, `sims-game`, `sims-ui`, #592, `01bc87fc5`):**
    - 8-byte `Blade` + grass band-culling + pre-packed `u32` palette +
      `wide` 4-pixel grass span; persistent `rayon::ThreadPool` for
      `Painter::flush_commands` (scoped band threads since Batch 75,
      #958); `Depth::stand` row hoisting + 8-pixel
      `wide` NEON opaque sprite blitters; dirty-rect Tier-2 restore +
      deferred pan snapshots (removed in Batch 75, #954) + exact
      `Frame::from_packed_tracked`;
      steady-state `Game::draw_frame` & HUD/modal dirty-skips.
    - **Benchmarks (100% bit-exact, 28/28 `SIMS_RATCHET` `ok`):**
      **`10.9×–15.6×`** faster residential pan (`13.7–22.5 ms →
      1.2–1.4 ms/frame` at `1024×768`), **`3.25×–3.51×`** faster steady
      `Game::draw_frame` (`2.18 ms → 0.62–0.67 ms/frame`),
      **`11.9×–13.14×`** faster uncached pan (`21.2 ms →
      1.61–1.78 ms/frame`), and **`2.81×–3.86×`** faster 36-view
      community lot renders.
  - **`.antics` v2 Breaking Syntax Modernization — PR B (Track 8, #593,
    `dcd0356eb`,
    `docs/decisions/20261130-antics-syntax-sound-slot-const-for.md`):**
    - **Single-path breaking Rust-idiomatic syntax (zero legacy parser
      aliases):** `const ...: Sound`, `const ...: Slot`, overridable
      template `const ...: i16|bool`, `for _ in 0..N [cancel_on_abort]`
      and `for i in a..b` range loops (with hardened bound snapshotting),
      unified 6-kind object/template `const` namespace, cross-file
      `shadowed_const` / template-override lint tracking, and crisp
      unsupported-iterator diagnostics.
    - **Verification:** **1,728** `sims-antics` tests passing;
      `open-pack/` **65/65** files SHA-256 identical, `fmt --check`
      clean, `lint --deny-warnings` 0 warnings, and **156/156** tests
      passing; full 1,191-object behavioral & strict relift across 26,206
      trees with **`0 DIFFERENT`**, **`0`** verdict diffs, **`0`** raw
      regressions, **`100%`** (`1,191/1,191`) `fmt --check` canonical,
      and **`0`** per-file lint diffs.
  - **Optimization PR 3 — Startup scanning, `.cfp` sample caching,
    routing flat CSR/dense grids, and 3D software rasterizer/skinning
    (`sims-people`, `sims-content`, `sims-formats`, `sims-vm`, #594,
    `91d6a9e29`):**
    - Pooled + parallel `appearance_index`; flat byte-arena
      `Index::first_by_file_name` + `.iff`-scoped strict
      `Catalog::build_with_pool` (`SINGLE_READ_THRESHOLD = 1 MiB`);
      revision-validated memoized `Arc<Samples>` `.cfp` decoding; flat
      CSR `ObstacleGrid` + flat-pool `RegionGrid` + bounded dense
      `GoalRegionIndex`; pre-expanded 5-6-5 body textures, branchless
      NaN-exact `Edge::eval`, hoisted `grey` + `as_chunks::<4>()`
      sampling, and bone-run hoisted `skin_into`.
    - **Benchmarks (100% bit-exact, 28/28 `SIMS_RATCHET` `ok`):**
      `appearance_index` **`3.79×`** (`-73.6%`, `56.39 ms → 14.87 ms`),
      `Catalog::build_with_pool` **`1.88×`** (`-46.8%`, `27.62 ms →
      14.69 ms`), `Index::first_by_file_name` **`1.31×`** (`6.71 ms →
      5.13 ms`), 3D lot draw **`1.20×`** (`0.199 ms → 0.166 ms`) /
      skinning **`1.40×`** (`0.014 ms → 0.010 ms`), and 852-object
      community lot **`-14.0%`** on top of #590 (**`1.82×`** cumulative
      wall speedup vs `bb4b432db`; `TICK_43200` **`1.66×`** cumulative
      wall speedup).
  - **Follow-ups:** see Next.
- **Done (Batch 45 — Person headlines and luminous sprites, `.antics` v2
  Breaking Syntax Modernization PR C, Scenario 3B parity, and
  Optimization PR 4, #596, #597, #598, #599):**
  - **Person headlines, skill bars, DGRP luminous sprites, and overhead
    parity (Track A, #596, `d340267ff`,
    `docs/decisions/20261130-render-skill-bars-expense-and-night-ellipse.md`):**
    - Person headlines and floating skill-progress bars from `sims-vm`
      (`0x44b724`) through `UiEffectEvent::Headline`/`HeadlineStep`,
      drawn in the person pass (`0x45a07b` → `0x4380f3`) with Tier-2
      dirty rects; DGRP sprite flag bit 2 (`0x4c1b30`/`0x4c72c9` →
      `0x4b4499`) as `Part::luminous` (full light for flat-shaded parts);
      the overhead money box (#570) checked at **0 / 391** mismatched
      pixels, with byte-for-byte Tier-2 partial-restore tests for both
      floating bars and money boxes.
    - **Ratchet:** five scenes raised (frame `99.71% → 99.90%`,
      `99.28% → 99.46%`, `99.01% → 99.17%`, `98.88% → 99.05%`,
      `99.17% → 99.34%`), the other 23 unchanged, no floor lowered; 26 of
      28 `SIMS_RATCHET` scenes now at **`≥ 99.05%`** frame. No save,
      snapshot, envelope or co-op wire change.
  - **`.antics` v2 Breaking Syntax Modernization — PR C (Track 8, #597,
    `f0c49fb46`,
    `docs/decisions/20261130-antics-syntax-self-impl-object-state.md`):**
    - **Single-path breaking syntax (zero legacy parser aliases):** one
      `impl Object { fn init/run/load/reset/cleanup }` lifecycle block
      (`main` renamed `run`); explicit `&self` / `&mut self` receivers with
      exhaustive read-only `&self` enforcement and explicit Sim
      `stack_obj` cursor dispatch; numbered `#[slot(N)] state attr_N:
      i16;` lifting with `OBJD.num_attributes` preserved.
    - **Verification:** **1,736** `sims-antics` tests passing;
      `open-pack/` **65/65** files SHA-256 identical, `fmt --check`
      clean, `lint --deny-warnings` 0 warnings, and **156/156** tests
      passing; full 1,191-object relift across 26,206 trees with **`0
      Different`**.
  - **Scenario 3B — community-lot pet shop round trip (Track B, #598,
    `fdd2306bb`,
    `docs/decisions/20261130-scenario3b-community-pet-shop-parity.md`):**
    - Lot 69 departure → community lot 70 pet adoption → return home:
      **34** segments, **16,182** updates and **2,293** full dumps with
      exact `(tick, lot_rng, crt_rng)` agreement, and nine paused visual
      checkpoints.
    - Generic Sims Call routines 4 (`join_family`, `0x4260bd`) and 32
      (`bring_missing_family_members`) ported and removed from
      `RESIDUALS`; off-lot person resets in the removal drain
      (`0x45e977..0x45ea50`); store-backed `enter_lot_in_game`; departure
      save-indicator CRT draws (`0x43fb1b`); pointer-half local zero tests
      (`Lot::set_nonzero_low_pointer_checks`); pet adoption preview CRT
      draws; `Lot::rotate_view` (`0x4a7dfe`) and
      `Lot::refresh_visible_people` (`0x4b1bda`).
    - Homebound routine-32 deferral with `DeferredJoiners` recovery
      (`reconcile_deferred_joiners`): `Saved` layout **16 → 17**,
      `sims_net::PROTOCOL_VERSION` **9 → 10**, travel envelope **v10 →
      v11** (`baseline_family_flags`; `v1..=v10` still readable).
  - **Optimization PR 4 — Interactive rollback, shared install-cache
    payloads, and fast PNG encoding (`sims-sim`, `sims-content`,
    `sims-vm`, `sims-render`, #599, `293e0460d`):**
    - Interactive `asks == true` ticks move the snapshot's objects into a
      `Rollback`: the scheduler's countdown changes still-shared objects
      in place through `CowMap::get_mut_sharing` and logs the old
      registry words, restored newest first when a dialog or special
      panel stops the tick; `Library` is an `Arc<LibraryData>` and the
      `Animations` maps sit behind `Arc`; `splice_character_catalog`
      resolves names from the base index plus an inserted-file map;
      `png::encode` uses `crc32fast` and NMAX-batched Adler-32.
    - **Benchmarks (100% bit-exact, safe Rust, 28/28 `SIMS_RATCHET`
      `ok`):** interactive 3,000 play ticks **`2.18×`** (lot 5,
      `291 → 134 ms`) and **`1.78×`** (lot 21, `1,192 → 671 ms`); cached
      `enter_lot` **`2.03×–2.25×`**; warm `NeighborhoodShell::enter_lot`
      **`1.48×–1.84×`**; `png::encode` 1024×768 **`9.24×`**
      (`11.50 → 1.24 ms`); 36-view `render_house` **`3.70×–4.79×`**.
  - **Follow-ups:** see Next.
- **Done (Batch 46 — Budget dialog and the event owner's icon, `.antics`
  Zero-`temp` Phase 1, Special Effect presentation, and signal-bus parity,
  #601, #602, #603, #604):**
  - **Budget breakdown dialog and the event owner's icon (P1, #601,
    `5a5a0fb6a`,
    `docs/decisions/20261201-budget-dialog-and-tutorial-icon.md`):**
    - The live panel's funds box opens the Budget dialog (`0x53a757`) on
      residential lots when global 32 is 0. It holds the lot as Help
      Topics does, never opens in co-op, and does not open during a held
      Buy or Build drag. Its 20 rows, indents, fonts and labels come from
      the dialog's row table and string table 146; the figures are worked
      out on opening. Nothing in `sims-vm` or `sims-sim` changes.
    - The event owner's icon (`0x4ff69f`, refresh `0x4ffd1d` on signals
      `0x107` and `0xf6`) is drawn 45 × 45 at the lot view's top right
      from the owner's bitmap 300 (or three nested frames), hides while
      an anchored dialog is up, and swallows presses.
    - `Saved::FORMAT`, `PROTOCOL_VERSION`, the snapshot formats and
      `ratchet.txt` are unchanged; all 28 ratchet scenes stay pinned.
  - **`.antics` Zero-`temp` Phase 1 (#602, `dbd068d8e`,
    `docs/decisions/20261201-antics-zero-temp-phase1.md`):**
    - Compiler additions (structured `args: [...]` for `run_tree_by_name`
      and `generic_call`, named `manage_inventory` temp arguments,
      zero-local `#[temp(k)]` parameters, in-place `temp[k] = if/match`
      and `#[ret(temp = k)]` staging, a `random(n)` value expression) and
      two-stage lifter passes (`zero_temp.rs`).
    - Full 1,191-object relift (26,206 trees each mode): non-raw
      `temp[N]` tokens **40,163 → 33,083** behavioral (**-7,080**,
      **-17.63%**) and **33,222 → 27,452** strict (**-5,770**,
      **-17.37%**); **0 `Different`**; `raw { }` blocks unchanged (0
      regressions); `open-pack/` **65/65** files SHA-256 identical;
      `verify/{live,iff}.rs` untouched.
  - **Special Effect (opcode 35) presentation chain (#603,
    `d59f5a5ec`,
    `docs/decisions/20261201-special-effect-pip-autocenter-snapshot.md`):**
    - `0x44aaa6`'s hand-off to the view (`0x4a6950` → `0x4d3816`) as
      `UiEffectEvent::SpecialEffect`; the live picture-in-picture window
      (`0x525132`: placement, sizes 100/200/300, caption, close button,
      timer on the system clock); Auto-Center (`0x434ced(0)`) or the error
      cue; the centred snapshot and Auto-Snapshot to the household album.
    - Live PiP (`0x44ab49`) is a VM input: `Lot::live_pip`, set from the
      Options panel before every step and pinned on in co-op. With it on,
      every world and simulation hash is bit-exact.
    - The ratchet's `run_to` advances the system clock 1000 ms per update;
      28/28 `SIMS_RATCHET` `ok`, `ratchet.txt` untouched.
  - **Signal-bus parity: `0x87`, `0x85`, `0x106` (P1, #604, `d5c6c8b37`,
    `docs/decisions/20261201-signal-parity-0x87-0x106-0x85.md`):**
    - **`0x87` (deletion):** the scheduler cursor moves on when the object
      under it is deleted (`0x46d329`, wrapping past 32767 as the
      original's dword does); `UiEffectEvent::Removed` is announced once
      the object has gone; Buy/Build edits and co-op command and
      mode-change deletions go to the new `Lot::take_removed` outbox; the
      shell closes a pie menu or listing that names the object
      (`0x48e19f`, fallback entries by `Listing::target`) and the PiP
      window on it.
    - **`0x85` (height edit):** every person is refreshed after a terrain
      commit, undo or redo (`0x45e519`: animator unset, word 64 from the
      pool test), and `refresh_person` tests the lot border by the lot's
      own size (`0x422632`).
    - **`0x106` (lot shift):** verified cheat-only (the developer cheat at
      index 6 of the table at `0x6c68d0`, `0x4a557e`); nothing to port.
    - `Saved::FORMAT`, `PROTOCOL_VERSION` and every pinned hash unchanged;
      28/28 `SIMS_RATCHET` `ok`.
  - **Follow-ups:** see Next and the ADRs' Residuals (Budget tooltips,
    co-op and press-vs-click; the icon's press action, zoom outline and
    hover; PiP Esc, show/hide transition and album format; levelling flat
    ground, the stalker camera and object animators for `0x85`/`0x87`).
- **Done (Batch 47 — Terrain & Character Detail Options, emergency
  Buy/Build lock & away-at-school travel parity, Visual Parity Pass 2,
  editable biography & timed Credits roll, travel splash & Buy/Build
  dispose popup, #606, #607, #608, #609, #610):**
  - **1.91 VM→UI parity milestone:** all P0 and P1 gaps from the 1.91
    VM→UI parity audit are now complete (#606 and #607 closed the last P1
    and P0 items), and #609 and #610 land the first four P2 UI parity
    windows.
  - **Terrain Detail and Character Detail Options radios (P1, #606,
    `be5832c31`,
    `docs/decisions/20261201-terrain-and-character-detail-options.md`):**
    - Local rendering-only wiring for the Options panel's Terrain Detail
      (`0x4e6025`) and Character Detail (`0x4e6085`) radios.
    - `sims_render::TerrainDetail`, `RenderOptions::terrain_detail`, and
      `Grass::with_detail` match the native blade-density tiers (High:
      500–1,200 blades from 4,800 scatter positions; Medium: 300–800 from
      the first 3,200; Low: none) across the main view, second viewport,
      and picture-in-picture, keyed in both lot cache tiers.
    - Character Detail updates shading and lighting across existing and
      new character meshes and roofs and triggers a redraw. At the default
      High level, all 28 `SIMS_RATCHET` scenes remain pinned;
      `Saved::FORMAT`, `PROTOCOL_VERSION`, `ratchet.txt`, and every pinned
      hash are unchanged.
  - **Emergency Buy/Build lock and away-at-school travel parity (P0, #607,
    `4e3582414`):**
    - **Emergency / fire Buy & Build lock (`0x108` / `iface+0x64`):**
      `Lot::has_active_emergency()` covers committed `world.fires`,
      suspended dialog and special-panel worlds, and deferred
      answered-dialog replay (`Lot::probe_answered_emergency()`), locking
      Buy/Build mode switches, placement/edit tools, and undo/redo while
      keeping Live and Options actions (Save, Neighborhood, Quit) enabled.
      Threaded through `sims-ui` (`Snapshot::emergency_active`, disabled
      button state) and `sims-game` (`Game::mode_enabled`, hotkeys,
      `restore_from`), with strictly authoritative co-op HUD mode syncing
      and per-tick same-mode deduplication (`coop_last_submitted_mode`).
    - **Away-at-school travel parity (`person.data[87]`):** enforces
      `person_available_on_lot` (`Object Data[29] >= 0`) in
      `validate_plan`, prefers on-lot eligible leaders in the travel
      dialog, and clears `person.data[87] = 0` while recovering off-lot
      household members on return and home-lot reconciliation.
    - `Saved::FORMAT`, `PROTOCOL_VERSION`, `crates/sims-net/`, and
      `ratchet.txt` unchanged.
  - **Visual Parity Pass 2 — house-view visible-person refresh, per-layer
    interpolation, and co-op focus-pause/audio ordering (Track A, #608,
    `98cd6c567`,
    `docs/decisions/20261130-people-base-walk-layer-clock.md`):**
    - Ports house-view visible-person animator refresh (`0x4b1bda` →
      `0x58da12(0)`) via `Lot::refresh_visible_people_at_level` on Live
      Mode pause (`0x4cee4f`/`0x4cee7f`), focus pause/regain
      (`0x4f7655`/`0x4f7666`), and camera rotation (`0x4a7f20`/`0x4a7f9b`)
      while keeping `Lot::pause()` pure so strict VM replay hashes remain
      bit-exact.
    - Honors per-layer intra-frame interpolation (`Layer::interpolate()`,
      `0x597f1b`..`0x597f38`) in `Player::pose` and `PoseCacheKey`.
    - Bumps `Saved::FORMAT` `17 → 18` (`deferred_offline_sync`) and
      `PROTOCOL_VERSION` `10 → 11` (authoritative focus-pause identity via
      `AcquireFocusPause`/`ReleaseFocusPause`, `stamped_command_seqs` /
      `stamped_focus_acquire_seqs`, and chronological `PrePauseAudio`
      pause boundaries).
    - Raises **56 visual ratchet floors across 19 of 28 scenes** with **0
      lowered floors** (including +10% to +87% `people` gains across
      paused, interior, panel, vendor, and pet scenes).
  - **Editable biography window and timed Credits roll (P2, #609,
    `a50f07691`,
    `docs/decisions/20261201-edit-bio-and-credits-windows.md`):**
    - **Timed rising Credits roll (`sims_ui::credits`):** replaces the
      paginated credits book with the original's timed rising roll read at
      run time from installed edition tables (no credit text in the
      repository), 30/s frame cadence, fade-in/mid-climb glow/fade-out
      through the 16-bit table blend, immediate resize tracking, and
      same-frame map music restoration on Escape, Enter, OK, or roll end.
    - **Editable biography window (`sims_ui::edit_bio`):** Ctrl-click on a
      live roster portrait opens the 2048-character multiline editor,
      holding the simulation modally; OK rewrites the character file's US
      English biography row and retires obsolete legacy catalog tables
      with revision-checked neighborhood-store writes (staged and replayed
      for shell-opened lots, refusing unsafe table layouts), fenced off in
      co-op, read-only host worlds, and visits.
    - `Saved::FORMAT` (`18`), `PROTOCOL_VERSION` (`11`), and `ratchet.txt`
      unchanged.
  - **Travel splash picture dialog and Buy/Build dispose popup (P2, #610,
    `68bccdfe2`,
    `docs/decisions/20261201-travel-splash-and-dispose-popup.md`):**
    - **Travel splash picture (`0x4fc416` & Generic Sims Call 3 `0x44fb41`
      → `0x4fc3ca`):** emits presentation-only
      `UiEffectEvent::DismissTravelSplash` without mutating `World` or
      world hashes; supports all 8 native splash bitmap pairs (`0..=7`)
      plus direct `Resource(i32)` lookup with width `> 800` selection
      (`0x4fc4aa`) and 1:1 signed-offset centering (`0x525b41` →
      `0x5dc247`) loaded dynamically from `UIGraphics`; persists
      `origin_is_residential` in backward-compatible REDB `TRVL` envelope
      v12 (v1..=11 default `true`); preserves first-frame
      `save_selected_sign()` timing, blocks input while open, and provides
      Escape plus safe auto-dismiss fallbacks (90 ticks, 4 s, modal/stop/
      co-op/restore).
    - **Buy/Build dispose popup (`0x66b25c`):** implements the native
      right-hand sell strip (`x = 220`, `height = 100`) on its own `4910`
      backdrop with `(0, 0, 168, 100)` isometric thumbnail, `(178, 12,
      568, 52)` text rect, 6-entry `STR# 136` Buy (`0..=2`) vs Build
      (`3..=5`) selection driven by the held tile's `OBJD + 0x8a != 0`,
      `DisposeSlideState` gated on `GraphicsOptions::interface_effects`,
      visible-rect clipped hit-testing, and click/drop-to-sell across Buy
      Mode and Build Mode (single-player and co-op).
    - `Saved::FORMAT` (`18`), `PROTOCOL_VERSION` (`11`), `crates/sims-net/`,
      and `ratchet.txt` unchanged.
  - **Follow-ups:** see Next and the ADRs' Residuals (remaining P2 UI
    parity windows, same-tick dropped co-op `SetMode` retry edge case in
    #607, CST credits fallback, and native renderer frame-pace word during
    travel splash).
- **Done (Batch 48 — `.antics` Zero-`temp` Phase 2, Visual Parity Pass 3, VM memory layout & copy-on-write interactive ticks, event owner's icon click & simulator auto-save request drain, #612, #613, #614, #615):**
  - **`.antics` Zero-`temp` Phase 2 (#612, `9b55fdb06`,
    `docs/decisions/20261201-antics-zero-temp-phase2.md`):**
    - Sound behavioral-mode verifier liveness (`verify/live.rs`,
      `verify/iff.rs`, `verify/replay.rs`): dead live-out `temp[N]`
      masking, `allow_locals_from_zero`, per-event temp observation, and
      external library callback auditing (`LibraryPrivateCallers`), while
      keeping strict mode 100% unchanged and fault-exit `0xFF` temp
      observation intact in both modes.
    - Behavioral-only symbolic destination/source modeling for
      `RandomNumber` (opcode `8`), `GetDistanceTo` (opcode `11`), and
      `Relationship` (opcode `26`).
    - Inter-procedural & copy-staging-aware ABI lifting
      (`v2/lower/{trees,callable}.rs`, `v2/decompile.rs`,
      `v2/zero_temp.rs`), bringing cumulative Phase 1+2 reductions to
      **-8,021 (-19.97%)** behavioral and **-6,008 (-18.08%)** strict
      non-raw `temp[N]` tokens across 1,191 objects with **0 `Different`**
      and **65/65** `open-pack/` outputs SHA-256 identical.
  - **Visual Parity Pass 3 — 3D people draw order, animation rotation
    thresholds, skinning endpoints, and pie-head audit (#613, `cce38ad0d`,
    `docs/decisions/20261201-visual-parity-pass3-3d-shading-and-pie-head.md`):**
    - Reordered `Game::draw` to follow native dirty-rect redraw order
      (`0x4b3489`: 3D people + overhead indicators → censor mosaic against
      static lot depth → moving 2D sprites & headlines), removing the
      obsolete `censor_canvas` workaround.
    - Matched native `cAnimLayer::Update` (`0x597c96`, `0x597ebb`–`0x5985b0`)
      zero-frame early exit, layer-wide frame timing, `0.01f`/`0.99f`
      rotation interpolation thresholds, and bone `blends` flag
      (`flags[2]`), plus vertex skinning `weight <= 0` / `weight >= 1.0`
      endpoints (`skin.rs`) and a 1.91 RGB565 shading & pie-head parity
      audit.
    - Raised **6 ratchet floors across 3 scenes** with **0 lowered
      floors** (`lot96-vendor-1031` people `76.59% -> 93.81%` / `+17.22%`,
      frame `99.85% -> 99.92%`, surface `99.92% -> 99.93%`;
      `lot96-vendor-1046` people `94.06% -> 94.51%`; `pet-groceries`
      frame `99.83% -> 99.85%`, objects `99.74% -> 99.82%`);
      `Saved::FORMAT` (`18`) and `PROTOCOL_VERSION` unchanged.
  - **VM memory layout & copy-on-write interactive ticks (#614,
    `e3b47789d`,
    `docs/decisions/20261201-vm-memory-layout-and-cow-perf.md`):**
    - Boxed cold `Object.person` and `Object.multipart` records (`Object`
      `984 -> 280 B`, `World` `1,624 -> 1,192 B`), introduced safe zero-alloc
      `InlineWords` (up to 8 inline `i16`s) for `Object.temps` and
      `Frame.{parameters, locals}`, wrapped remaining per-tick `World`
      fields in `CowBox`/`CowMap`, and shared the base install index via
      `Arc<Index>`.
    - Cut `World::clone()` + drop from `51.4 -> 0.68 µs` on Lot 5 and
      `18.2 -> 0.60 µs` on Lot 21, reducing interactive ticks from
      `35.5 -> 29.1 µs` (Lot 5) and `150.7 -> 140.8 µs` (Lot 21) with
      headless ticks unchanged.
    - 100% safe Rust, byte-identical `postcard` wire format across every
      changed type (`sims-sim/tests/integration/layout.rs`), `Saved::FORMAT`
      (`18`), `PROTOCOL_VERSION` (`11`), `World::hash()`, and all 28
      ratchet scenes unchanged.
  - **Event owner's icon click action & simulator auto-save request drain
    (#615, `64f0c2f99`,
    `docs/decisions/20261201-tutorial-icon-click-and-autosave.md`):**
    - **Event owner's icon (`cTutorialIcon::OnMouseDownL`, `0x4ffefa` →
      `0x444c73` → `0x452bed` → `0x4021f2` / `0x4749b5`):** left mouse
      press synchronously runs the current event owner's `"show situation
      info"` (`0x6c3ce8`) tree (`stack_object = 0`, empty args), preserving
      any sleeping Main frame underneath (`Notify Out Of Idle`), returning
      silently when `event_owner == 0` or the tree is absent, and rolling
      back without halting on faults (including native `0x44f` on yield).
      Co-op deterministic via `Command::TriggerEventOwnerIcon`
      (`PROTOCOL_VERSION`: `11 -> 12`, `Saved::FORMAT` unchanged at `18`),
      with paused informing non-modal dialog promotion & prompt ID refresh,
      single-delivery `UiEffectEvent::Removed`, and mode/selection
      reconciliation (including GSC 42 zoning-guarded co-op selection
      mirroring).
    - **Simulator auto-save request (`cSimulator + 0xe0`, `0x46cf41`,
      `0x46dc55`, `0x46daa5..0x46dabf` → `0x4f26cf`):** transient,
      non-hashed, non-serialized `Lot::auto_save_requested`, cleared on
      load/restore and co-op snapshot restore, drained via
      `NeighborhoodShell::pump_auto_save` and `App::pump_auto_save` after
      travel resolution, deferred across game/shell modals and unresolved
      trips, coalesced with Save / Quick Save / F9 Restore / mouse input,
      and fenced for co-op guests, remote host worlds, co-op startup,
      active visits, destination edit sessions, and stopped lots. Preserves
      the Alter Budget category-8 trap (`0x46d933` targets `[cSimulator +
      0x1a4]`, not `+0xe0`).
  - **Follow-ups:** see Next and the ADRs' Residuals (Pass 4 moving-sprite
    & HUD parity, remaining P2 neighborhood/HUD windows, Track 8 lifter
    speed / structured autofix / builders & stdlib, and unported GSC 39/40
    senders for `cSimulator + 0xe0`).
- **Done (Batch 49 — P2 neighborhood & HUD windows, Options `Interface Effects` / `Export HTML` & `#609` Edit Bio / Save Card polish, Visual Parity Pass 4, and `sims-antics` v2 Lifter Speed, #617, #618, #619, #620):**
  - **P2 neighborhood & HUD windows (#617, `51999ad96`,
    `docs/decisions/20261201-p2-neighborhood-and-hud-windows.md`):**
    - **Hovered-lot card text (`cWinLotPopup`):** ported the native text
      builder — expansion-range address templates (with street-name table
      fallback only for other lots), missing-table/entry description
      defaults with trailing `"\n "`, both body selectors (including magic
      residential price checks), tutorial flag (house global 26) checked
      after Visit for every lot kind, Visit wraps, and destination lots
      showing only name and description (vacant + two occupied oracle
      cards match at `0.9816–0.9848`).
    - **Rezone zoning picker (`cWinRadioDialogBox`, `0x558b1c` →
      `0x526dda`):** added `Message::radio`, `Layout.choices`,
      `DialogState.choice`/`pressed_choice`, box-only hit-testing, radio
      strip art (including clean-room procedural art), Enter/Escape key
      handling, and the full native Rezone shell flow (same-zone no-op,
      active-trip refusal, occupied evict question, built-flag global-22
      bulldoze question, atomic fenced save of lot/neighborhood/removed
      character files, and stored map thumbnail drop on bulldoze).
    - **Debug-only windows documented:** binary proof that `cWinTileInfo`
      (cheat-handler case with hard-coded unlocalized labels) and
      `cWinSweepMeter` (engine debug console only) are debug-only —
      **closing all 79 `cWin*` / `cTSWin*` RTTI window classes** from the
      1.91 VM→UI parity audit (`Saved::FORMAT == 18`,
      `PROTOCOL_VERSION == 12`).
  - **Options `Interface Effects`, `Export HTML`, & `#609` Edit Bio / Save
    Card polish (#618, `7bae875e6`,
    `docs/decisions/20261201-options-interface-effects-and-html-export.md`):**
    - **`Interface Effects` (`opt+1`, `0x4e5ff2` / `0x4e5ff6`):** audited
      all 22 direct callers of `GetInterfaceEffects`; gated modal dialog
      fades (`0x439f5a`, `0x4f6a09`, `0x4f6b2a`) in `Hud` and
      `NeighborhoodShell` on `GraphicsOptions::interface_effects`, added
      `Hud::snap_interface_effects()` for live toggle-off snapping, and
      kept `NeighborhoodShell::options_state` synchronized with the active
      lot even after disk write errors.
    - **`Export HTML` (`opt+5`, `0x4e6304` → `0x4f2880` / `0x4e18b5` →
      `0x4e2e4c`):** added `crates/sims-game/src/html_export.rs` and
      `user_files::web_pages_dir`, wired post-save and eviction export
      hooks behind `NeighborhoodShell::html_export_root`, fenced co-op
      guests/remote worlds/travel visits/destination edit sessions/disabled
      option/non-exportable family IDs (`0, 2000, 3000..=3009, 4000, 5000,
      5500, 6000`), hardened symlink/path-traversal/install-root
      containment with atomic sibling writes (0 `$TMPDIR` usage), and
      supported read-only native HTML templates plus clean self-contained
      HTML5 fallback.
    - **`#609` residuals & `Anti-Alias` closure:** attached `Scrollbar`
      (`WinScrol` resource `21`) to `sims_ui::edit_bio::Editor` on
      overflow (arrows, track page clicks, 200 ms held repeat, thumb drag,
      modal-fenced mouse wheel, caret re-follow), matched Save Card Lot
      Description native styling (`0x50db67..0x50dc4a`: font slot `10`,
      black fill, white text/caret, `outline = false`), and confirmed
      `Anti-Alias` (`+0x110`) is unconditionally hidden (`0x517493..0x51749b`)
      — **closing all 16 `cTSOptions` controls** from Complete Collection
      1.91.
  - **Visual Parity Pass 4 (#619, `8d1de3e28`,
    `docs/decisions/20261201-visual-parity-pass4-moving-sprites-and-hud.md`):**
    - **Unified moving-sprite pass (`0x4aa1d7`) & full-view vs. dirty-rect
      censor order (`0x4a8de6` / `0x4b3489`):** added
      `sims_render::draw_moving_pass_highlighted` unifying visible people
      and non-person holders into one view-tile-sorted `(vx + vy, vx - vy,
      root_id)` root walk (`0x440397` → `0x4aacb9` → `0x4aa1d7`) with
      immediate-holder slot guards and `cXPerson::Draw2D` (`0x459da3`)
      slot order (`0, 2, 3, 4` before headline). Updated `Game::draw` to
      dispatch on `last_restore_was_partial()`: dirty-rect (`0x4b3489`)
      censors against static `lot_depth` first; full-view (`0x4a8de6`)
      runs moving sprites before censoring with exact per-pixel
      depth-write tracking (`Canvas::begin_depth_write_tracking` /
      `take_depth_write_mask`) enabled only when a person is censored (0
      overhead otherwise).
    - **HUD & camera parity audits:** added `Lot::rotate_view_at_level`
      matching `[house_view + 0x18]` in `0x4b1bda`, fixed `Game::restore`
      to rebuild `self.lot_shape` before applying saved camera rotation,
      verified `NeedsTrend` / `Hud::step_needs_trend` matches 1.91
      `0x4ce390` / `0x4cee89` (`1000 ms` Normal, `4095 ms` paused, silent
      on `clock_us == 0` still frames), and documented the 1.91
      post-return `$0` funds-flash wall-clock I/O race (`0x4fc6cc` →
      `0x428843` → `0x42833b` → `0x53aeb4..0x53af96`, intentionally
      preserving real funds).
    - **Pie-menu shadow & Report Card grade centering:** updated pie-menu
      label drop shadow to `cTSFont` flag `0x10` (`[0, 0, 0]` at
      `(+2, +2)`, `0x60b215..0x60b28b`) and aligned Report Card grade
      centering (`0x532c08..0x532c4a`, `0x5e3f3c..0x5e4017`) via
      `font.box_width` and `text_box_y`.
    - **Ratchet (28/28 `ratchet: ok`, 6 raised floors, 0 lowered):**
      `pie-open-a` `frame` `99.46% -> 99.69%`, `surface` `99.38% ->
      99.62%`, `objects` `99.13% -> 99.64%`, **`people` `94.05% ->
      100.00%` (+5.95%)**; `panel-job` `frame` `99.27% -> 99.32%`,
      **`panel` `99.74% -> 99.99%` (+0.25%)**; `Saved::FORMAT == 18`,
      `PROTOCOL_VERSION == 12`.
  - **`sims-antics` v2 Lifter Speed (Track 8, #620, `6abe392b0`,
    `docs/decisions/20261201-antics-lifter-speed.md`):**
    - `IncrementalV2Base` per-tree incremental trial compilation with
      memoized preamble resolution, zero-IFF-encode `bytes_only` trial
      checks, BHAV chunk splicing, bounded `SPRITE_CHUNK_CACHE`, and
      unconditional final full-file compile + verify check.
    - Single-process `sims-antics lift --v2 --batch` mode with shared
      `InstallArityCatalog`, cached `Arc<LiftV2LibraryInfo>`, validated
      `CachedFarDir`, LPT scheduling, deterministic manifest-ordered
      reporting, and strict path/symlink/NFC-NFD collision preflight;
      eliminated duplicate install detection/indexing on single-file lifts.
    - `ZeroTempCache` (reusing parsed `V2File` + `SourceIndex` across
      unchanged sub-passes) and projected `TreeCheckCache` (keyed by
      direct-callee `LiveContext` entries + precomputed tree/behavioral
      metadata).
    - **Benchmarks & parity:** **3.49×** behavioral (`714.2s -> 204.5s`),
      **2.90×** strict (`647.7s -> 223.0s`), **3.19×** combined speedup
      across all 1,191 objects (up to **10.13×** on single objects), with
      **2,382 / 2,382** SHA-256 bit-for-bit identical output and `65 / 65`
      `open-pack/` files SHA-256 identical.
  - **Follow-ups:** see Next and the ADRs' Residuals (Visual Parity Pass
    5, 1.91 Audio & Music Parity, GSC 39/40 auto-save senders & travel
    parity cleanups, Track 8 Structured Autofix / `lint --fix` + Builders
    / Stdlib passes, and the remaining interactive-tick rollback/index
    residuals).
- **Done (Batch 50 — GSC 39/40 auto-save senders & orphan cleanup, 1.91 Audio & Music Parity, `sims-antics` Structured `LintFix` & `lint --fix`, Persistence Atomicity & Wire Golden Baseline, 1.91 Input/Hotkey Parity, and Visual Parity Pass 5, #622, #623, #624, #625, #626, #627):**
  - **Generic Sims Call 39/40 request queue & save-time orphan character
    cleanup (#622, `53c44a518`,
    `docs/decisions/20261201-gsc-autosave-senders-and-travel-parity.md`):**
    - **GSC 39/40 (`0x4512ff` → `0x46db56` / `0x46dbec` / `0x46dbab`):**
      ported the transient `#[serde(skip)]` `World::neighborhood_requests`
      queue, yield/resume handling in the interpreter, per-update aging
      (drop at age 100) unless global 11 is set, native failure paths for
      `0x42db51`/`0x42debe` (strict stop / play-mode error on unsupported
      character creation), and `auto_save_requested` feed into `#615`'s
      `pump_auto_save`.
    - **Orphan character cleanup (`0x428687` → `0x426fcd`):** deletes
      unlisted residential-lot characters whose words 61 and 67 are both 0
      (lot people, neighbor record, and loose character file) atomically
      inside the single checked lot-save commit with deletion tombstones,
      shared-GUID safety checks, post-commit live-world swap, and fences
      skipping co-op hosts (`save_and_leave_shared_lot`) and staged saves.
    - **Travel audit residuals:** documented `0x58da12` leave-lot animator
      refresh and `0x4f1c87` familyless trip-on as residuals (`Saved::FORMAT
      == 18`, `PROTOCOL_VERSION == 12`, `World::hash()` unchanged).
  - **1.91 Audio & Music Parity Pass (#623, `4006665af`,
    `docs/decisions/20261201-audio-panning-volume-and-ambient-parity.md`):**
    - **DirectSound dB volume curves & `i64` mixing (`0x57408f`, `0x5740f9`,
      `0x57410d`, `0x67156c`, `0x57f759`):** routed `ModeMusicPlayer`,
      `AmbienceMixer`, and standalone pack clips (`slider_stereo_gains`)
      through 1.91's DirectSound logarithmic attenuation/gain curve with
      full-width `i64` mix accumulation before clamping once to `i16`.
    - **Spatial panning & focus gating (`0x5730b6..0x57328c`, `0x573c64`):**
      unified `spatial_for_object` (`SPL_NORMAL`, fallback floor
      `proj.shown_level`), synced pending `Input::Zoom` in
      `Feed::flush_before_blur`, and dropped unfocused one-shot voice/pack
      triggers while retaining kind-30 radio/TV tunes paused until refocus.
    - **Lot ambience & mode-music transitions (`0x4f2419..0x4f2468`,
      `0x57492a`, `0x4ce6cc..0x4ce81b`, `0x575170..0x575620`):** mapped
      lot ambience zones and numeric FSC modes (`0..=3`,
      `Input::AmbienceMode`, `Player::set_ambience_mode_id`) while
      suppressing duplicate streaming ambience when HIT's native FSC score
      is active; wired zoning-aware Buy/Build/community music routing,
      `Player::stop_main_music` killing HIT tracks `515..=519` so queued
      launchers cannot overlap streaming music, and `SoundEvent::StopAll`
      on lot exit.
  - **`sims-antics` Structured `LintFix`, `lint --fix`, & Unified Decompile
    Fix Engine (Track 8, #624, `b8b82a2e5`,
    `docs/decisions/20261201-antics-structured-autofix-and-lint-fix.md`):**
    - Added public `TextEdit`, `Applicability`, `LintFix`,
      `AppliedFixPlan`, `LintFixOutcome`, `LintDiagnostic.fix`, and JSON
      `"fix"` payloads across all **13 mechanical lint rules** (`11`
      byte-preserving Phase A rules + `2` semantic Phase B rules), backed by
      two-phase fixed-point verification (`SameBytes` with bisection
      rollback + `Compiles`).
    - Added `sims-antics lint --fix [--dry-run]` with canonical-path
      deduplication, symlink/hard-link/concurrent-edit preflight, and
      atomic permission-preserving writes; unified `v2/decompile.rs` onto
      the shared `LintFix` engine (deleting **491 lines** of ad-hoc text
      fixers, net `-284` lines).
    - **1,191-object corpus (`--batch --jobs 12`, `--release`):** relift
      wall time accelerated further to **`120.5s`** behavioral (from
      `204.5s`) / **`140.6s`** strict (from `223.0s`), cutting lint
      warnings **`1,076 -> 909`** (`-167`, `-15.5%`) behavioral and
      **`1,071 -> 985`** (`-86`, `-8.0%`) strict with `0` errors, `0`
      `Different`, and `65 / 65` `open-pack/` files SHA-256 identical.
  - **Persistence Atomicity, Wire Golden Baseline, & Community-Lot Funds
    Trace (#625, `7e6df665e`,
    `docs/decisions/20261201-persistence-atomicity-and-wire-hardening.md`):**
    - **Rezone fences (`#617` residuals):** threaded `RezoneFence`
      (neighborhood instance, revision, occupant) through picker and direct
      Rezone (`rezone_lot_to`, `execute_rezone_checked`), reading built
      state (`lot_built_flag`, house global 22) from the same snapshot and
      failing cleanly on stale revisions.
    - **Atomic bulldoze thumbnail & capture fence:** moved map thumbnail
      removal into the same REDB write transaction
      (`save_lot_and_neighborhood_removing_thumbnail_checked`) for both
      bulldoze and rezone-with-bulldoze, and revision-fenced post-save
      thumbnail writes (`save_lot_thumbnail_at_revision_checked`).
    - **Wire golden baseline & binary traces:** added
      `crates/sims-vm/src/coop/tests/wire_golden.rs` pinning byte lengths,
      SHA-256 digests, and round-trips for `World`, `Saved` (`FORMAT 18`),
      co-op snapshot v3, and `SnapshotEnvelope` (`PROTOCOL 12`); documented
      Save Card empty-field residual and traced `0x4f26cf`'s full
      community-lot funds-only selector (`[sim + 0x50]` = global 32 == 0).
  - **1.91 Input Hotkeys, Camera/Build Controls, & Modal/Co-op Guards
    (#626, `69ab09f05`,
    `docs/decisions/20261201-input-hotkeys-and-camera-controls-parity.md`):**
    - Grounded in `cTSLotView::OnChar`/`OnKeyDown`, `cWinLive::OnKeyDown`,
      `cHandTool`, `cWinOptions`, `cWinControlPanel`, and
      `cUIGame::SetPaused`: added `F4` Camera Mode (`Game::open_camera_strip`,
      Live-mode gated, stays open on repeat press), `PageUp`/`PageDown`
      floor stepping with boundary error cues (`Game::step_floor`),
      `Shift+Left/Right` camera rotation (`Shift+Up/Down` suppressed),
      Live-only `Enter` follow & `Space` next-Sim cycling outside Camera
      Mode, `Alt` chord suppression, focus-loss modifier reset, and
      `!event.synthetic` focus-regain filtering.
    - Fixed `1`/`2`/`3` speed unpause gating (`Mode::Live &&
      !camera_strip_open()`) and co-op `SetSpeed`-before-`SetPaused(false)`
      queue ordering (`expected_explicit_pause()`), fenced local shops and
      `return_home` in co-op, isolated Buy/Build hotkeys in Camera Mode,
      implemented safe `Game::escape_lot` / `Game::cancel_build_tool` (never
      quitting the desktop window on a lot while preserving 1.91 commit-only
      `buy_facing` and direct `cancel_buy()` Build drag cancellation), and
      unified shell dialog `canvas()`/pointer/keyboard z-order over active
      lots.
  - **Visual Parity Pass 5 (#627, `9a041e5b6`,
    `docs/decisions/20261201-visual-parity-pass5-dogs-bus-and-remaining-floors.md`):**
    - **Terrain/floor/water interleaving & unconditional grass writes
      (`0x4ad4bd`, `0x4aee4c`, `0x49da21`, `0x49d902`):** removed Z-testing
      from `plot_grass_span`/`plot_grass_blade` and switched level-1
      `Painter::floors` to view back-to-front `(vx + vy, vx)` per-tile
      interleaving of terrain, grid, floor, and water before pool/shadow.
    - **Diagonal-wall dual-half split floors & per-half room lamp filtering
      (`0x4af4e7`–`0x4aff8d`, `0x467297`–`0x4672cb`, `0x4aec34`, `0x4899d5`,
      `0x4aeca9`):** split floored diagonal-wall tiles into two triangular
      halves with missing-room aliasing and per-half `Painter::lamps_at_filtered`,
      eliminating lamp bleed across diagonal walls.
    - **Unified moving-object deferral (`0x4aacb9`, `0x457588`, `0x4aa1d7`)
      & full-view censor shadow depth:** deferred animated roots with
      graphics, unheld holders of animated slot children, and transient
      moving roots into the post-3D moving pass (excluding Buy Mode
      multipart preview groups) and tracked depth-winning moving sprites
      during full-view censoring (`begin_censor_depth_tracking`).
    - **Ratchet (28/28 `ratchet: ok`, 27 raised floors across 12 scenes, 0
      lowered — closing the 5-pass Visual Parity wave):** highlights include
      `pet-kneel` surface `99.90% -> 100.00%`, `night-interior-1` objects
      `99.90% -> 99.98%`, and `lot96-vendor-1046` objects `99.87% ->
      99.96%`; proved every remaining lowest-floor residual across all 28
      scenes is non-render (`Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`).
  - **Follow-ups:** see Next and the ADRs' Residuals (Track 7 VM Dialog
    Token Substitutions `0x44bf1a`, Track A VM Primitive Edge-Case Parity,
    Track 8 Builders + `&mut` Out-Params + Zero Named Args / Strictness /
    `std` Expansion, and the remaining interactive-tick rollback/index
    residuals).
- **Done (Batch 51 — VM Primitive Edge-Case Parity Pass 1, Dialog Text Token Substitution Parity (`0x44bf1a`, VM + UI), Build Mode Tools & Refund Parity, Create-a-Family & Pet Creation Parity, and Buy Mode Catalog, Sell Refund & Placement Feedback Parity, #629, #630, #631, #632, #633, #634):**
  - **VM Primitive Edge-Case Parity Pass 1 (#629, `2266cd498`,
    `docs/decisions/20261201-vm-primitives-edge-case-parity.md`):**
    - **`Remove Object Instance` (`0x442d70`, `0x442db5`, `0x442ddd`):**
      `Machine::removed_for` distinguishes `GROUP == 0` (`Ok(Some(id))`) from
      non-multipart `GROUP != 0` (`Ok(None)`), skipping take-off and queueing
      without mutating the object or `World::removals` while still allowing
      person record saves (`0x451c03`).
    - **`Snap` (`0x454a1d`, `0x454c7a`, `0x4550a0`, `0x432dbd`):** removed
      both remaining `Trap::Unsupported` guards in `snap.rs`, checked live
      `slots.len()` before SLOT lookup so containerless mode-1 snaps refuse
      with `0xd` (`Ok(false)`), and combined flag-bit-0 deltas with rotated
      container-slot offsets in exact `i32` arithmetic
      (`slot_animator_offset_i32` / `container_slot_animator_offset_i32`)
      before writing `Animator::offset`.
    - **`Find Location For` (`0x433bb3`, `0x584e03`):** lifted the non-person
      `GRAPHICS & 1` `Trap::Unsupported` gate (presentation-only `-999.0` +
      redraw dirty bit refresh) while keeping native crash/UB guards.
    - **Non-person primitive dispatch (`0x452248`, `0x45246a`, `0x452455`) &
      `Animate Sim` missing-clip fallback (`0x5893b3`, `0x58950b`, `0x452bed`,
      `0x592625`):** aligned all 11/11 person-only opcodes to raise
      `Trap::native(5)` before reading operands or saved `primitive_state`;
      ported Base, Carry, and Foreground missing-clip fallbacks with
      synchronous `"missing animation tree"` calls (`&temps`, `checking = true`,
      silent empty/negative kind-4 decline, and forward stand-in clip `0x25`).
    - **`Alter Budget` category 8 (`0x44eade`, `0x46d933`, `0x46ce0c`):**
      proved `[cSimulator + 0x1a4]` is the simulator's async request-list
      sentinel pointer; handled `category == 8 && amount == 0` cleanly
      (refreshing globals 14 and 13) while keeping `Trap::Unsupported` on
      nonzero category-8 writes that corrupt heap memory natively
      (`Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`).
  - **Dialog Text Token Substitution Parity (`0x44bf1a`, `sims-vm`, #630,
    `41a286cfc`, `docs/decisions/20261201-vm-dialog-token-substitutions-parity.md`):**
    - Ported all remaining `0x44bf1a` string-formatter passes in exact 1.91
      order (`$FamilyAssets:N`, `$Family`, `$Me`, `$Object`, `$Local`,
      `$Attrib:N`, `$NameAttrib:N`, `$NameLocal:N`, `$TokenNameLocal:N`,
      `$NeighborLocal`, `$Neighbor`, `$CatalogLocal:N`, `$FameTitleLocal:N`,
      `$Grade:N`, `$TimeLocal`, `$JobOffer`, `$JobDesc`, `$Job`) with native
      search resumption, `never_ends` loop guard, null-stack-object
      `Trap::invalid` faults, and non-person `$TokenNameLocal` native error
      `0x1c`.
    - Upgraded `Program::careers` to `Option<Careers>` with `LoadedStrings`
      (`Loaded`/`Missing`/`Unknown`) tables for career strings/titles
      (`0x403d64`), grade strings (`STR# 0x1001`, `0x4034ce`), and fame titles
      (`STR# 1`, `0x405241`) without changing `Saved::FORMAT` (`18`) or
      `PROTOCOL_VERSION` (`12`).
  - **Build Mode Tools, Refund & Co-op 1.91 Parity Pass (#631, `9b1cd326e`,
    `docs/decisions/20261201-build-mode-tools-and-refund-parity.md`):**
    - Ported locked-tile and editable-neighbor bounds (`FLAG_LOCKED = 0x20`),
      fence vs. standard wall support and level-2 adjacent-tile perimeter
      support (`0x494efc..0x4954d7`), native `Cursor::on_tile` slot/back-link
      traversal with multipart in-use and rotated `data[13]` forbid checks
      (`0x43f331`, `0x495543..0x4957a7`), and cardinal wall demolition
      object/portal `CanDelete` guards (`0x4950ee..0x495322`).
    - Aligned floor lay/remove eligibility (`CanLayFloor`/`CanRemoveFloor`),
      split-half `$0` removal refund vs. 80% full-tile refund (`0x488e2f`,
      `0x488fb2`), exterior outdoor-room `Shift` wallpaper fill and diagonal
      triangle mapping (`0x48a933..0x48ad67`), `$0` pond-water removal refund
      with unconditional room rebuild (`0x497dd5`), pool-demolition swimmer
      guard over `world.people` (`0x49000b`), and level-2 / emergency
      ground-tool refusals.
    - Hardened co-op `BuyBuildEdit` dispatch (`PROTOCOL_VERSION == 12`) with
      horizontal-only wall segment emission, diagonal floor refusal, `Shift`
      wallpaper `changed_faces` routing, and atomic `submit_command_batch`
      headroom checks.
  - **Create-a-Family (CAF) & Pet Creation 1.91 Parity Pass (#632,
    `6a32d92a1`, `docs/decisions/20261201-caf-and-pet-creation-parity.md`):**
    - Added clickable zodiac badge cycling (`(129, 290, 120×20)`, 25-point
      presets at `0x6c5bf8`), per-`(Age, Gender)` 4-slot head/body index memory
      with native clamping (`0x547513..0x547c35`), 1:1 `100×220` 3D preview
      viewport at `(618, 145)`, conditional arrow visibility (`count >= 2`),
      `head_count > 0 && body_count > 0` `SimDone` gate, remaining-points bar
      (`min(remaining * 6, 149)`), and `%s` formatting in unspent-points
      confirmation.
    - Aligned `cWinDesignFamily` text limits (`24` family last name, `25` first
      name / `16` language `0x0f`, `2048` bio), `FamilyAdd` gating, explicit
      desktop double-click roster editing (`0x5491d6`), selection clear on
      delete (`0x5494fe`), and member-gated `OK`/`Cancel` exit confirmation
      (`0x54976a`); added live CAF idle clip animation and non-human rejection
      in `CafSession`.
    - Fixed runtime-made pet & Sim `STR# 200` resolution
      (`world.characters.string` -> `world.made_outfits` -> base definition) in
      `PetPicker` and `WardrobeShop` with native species skeleton fallbacks
      (`0x40ce8a` / `0x40ce61..0x40ce70`).
  - **UI Dialog Presenter Token Formatting Parity (`0x44bf1a`, `sims-ui` +
    `sims-game`, #633, `33f03f084`,
    `docs/decisions/20261201-ui-dialog-token-formatting-parity.md`):**
    - Completed all 18 `0x44bf1a` passes in `sims-ui` (`dialog.rs`,
      `household.rs`) matching `sims-vm` character-for-character (including
      `$TokenNameLocal:N`, `$CatalogLocal:N`, `inc` resumption with `never_ends`
      safety, `$NeighborLocal` surname/break parity without mutating
      `portrait_guid`, unified `CatalogText::read` for `CATS`/`CTSS`,
      `Fame::dialog_title`, gender-aware `Careers::dialog_offer` /
      `dialog_description` / `dialog_title`, and `STR# 301` loader order +
      legacy `\0CST` fallback).
    - Added transient `Asking::character_names` (unserialized, preserving
      `Saved::FORMAT == 18` and `PROTOCOL_VERSION == 12`),
      `Hud::read_dialog_with_character_names`, and `Hud` cache-revision /
      frame-snapshot tracking so same-tick `Make New Character` modals format
      immediately without mutating committed `Faces` or losing typed input.
  - **Buy Mode Catalog, Sell Refund, `/` `?` Slot Key & Placement Feedback
    1.91 Parity Pass (#634, `a84b663c0`,
    `docs/decisions/20261201-buy-mode-catalog-and-refund-parity.md`):**
    - Implemented 7 build-list refund rules (`SellRefund::Full` / `Scaled` 80% /
      `Nothing`, `0x485870`, `0x487ae6`, `0x487e71`, `0x50cd55`), master-based
      `BuyCursor::budget_category`, native grouped-non-multipart
      `resale_value == 0`, and removal of artificial Sell Undo / Buy Redo
      affordability refusals (`0x48bd45`, `0x48be6b`, matching 1.91 overdraft).
    - Ported `UI_object_place` on new-object release, 400 ms throttled
      `UI_buy_moneyback`, silent refused pickup (`CanPickUp`, including co-op
      preview gating via `Lot::can_pick_up`), silent unaffordable armed-item
      entry, and `/` `?` held-object surface-slot cycling (`Lot::buy_cycle_slot`
      / `Game::cycle_held_slot`, `0x486b9e`, refused in co-op).
    - Aligned Buy catalog strip rules: residential by-function `room != 0`
      filter (`0x5078a3`), commercial subcategory 7 bit check (`0x5078f4`),
      no-op current-subcategory re-click, 64-slot `BuyPageMemory` cleared on
      new lot / `F2` / Buy button, collapsed-panel expand before sort toggle
      (`F2` and catalog modes `0..=2` Buy button), and residential fallback for
      lots absent from the zoning table.
  - **Follow-ups:** see Next and the ADRs' Residuals (#635 Co-op Hardening in
    CI, Track B VM Primitive Edge-Case Parity Pass 2, Track 7 VM Primitive
    Edge-Case Parity Pass 3, Track 8 `.antics` Noun Builders / `&mut`
    Out-Params / Zero Named Args / `std::prelude`, and the remaining
    interactive-tick rollback/index residuals).
- **Done (Batch 52 — Co-op Edge-Case, Desync, Reconnect & Teardown Hardening, VM Primitive Edge-Case Parity Passes 2 and 3, `.antics` Noun Builders / `&mut` Out-Params / Zero Named Args / `std::prelude`, Neighborhood, Move-In / Evict / Bulldoze & Photo Album Parity, and Live Sub-Panels, Reference Books, Phonebook & Cheat Console Parity, #635, #637, #638, #639, #640, #641):**
  - **Co-op Edge-Case, Desync, Reconnect & Teardown Hardening (#635,
    `00e10c732`,
    `docs/decisions/20261201-coop-edge-case-and-reconnect-hardening.md`):**
    - **Lockstep and snapshot resync (`sims-net`):**
      - While syncing, a peer buffers current-epoch batches against the
        incoming snapshot's `at_tick`. A peer ahead of a newly promoted host
        no longer drops them and deadlocks after the rollback.
      - `send_snapshot` streams unapplied catch-up batches strictly after the
        snapshot's chunks. While a transfer is active, live ticks queue behind
        them under backpressure.
      - A retry `RequestSnapshot` for a mid-game joiner still queues
        `PlayerJoined`.
      - Stale or superseded snapshot headers and chunks are ignored
        (`highest_received_snapshot_id`, monotonic per epoch).
      - A single command too big for a frame is refused at ingress.
      - Host fingerprints for ticks a peer has not yet run are checked once it
        runs them.
      - `RequestSnapshot` / `SnapshotAck` use priority peer slots.
      - Peer command headroom respects the host's per-peer ingress cap.
      - `sim_step_us` is clamped at `1_000_000` µs.
      - A mid-join peer exits on host loss instead of stalling.
      - Hello / welcome reject control characters and invalid player ids.
    - **VM (`coop.rs`):** `Lot::reconcile_coop_failover` runs at host
      promotion. It promotes the session, prunes departed owners and focus
      pauses, and takes the host's camera rotation, so a failover snapshot's
      fingerprint matches. Out-of-range co-op Buy/Build coordinates are
      refused before the `World` clone.
    - **Game and UI:**
      - One teardown path, `Game::finish_coop_teardown`.
      - Failover and `CommandDropped` reopen a still-pending blocking dialog
        or special panel.
      - Pause, preview and HUD state are synced after a snapshot restore and
        on tick-0 joins.
      - Remote-world save and travel fences apply to tick-0 joins.
      - The lobby's Join tab has a Disconnect button.
    - No wire or save change: `PROTOCOL_VERSION` 12, `Saved::FORMAT` 18,
      `wire_golden` 3/3.
  - **VM Primitive Edge-Case Parity Pass 3 — Make New Character, UI Effect
    and Generic Sims Call (#637, `6874227be`,
    `docs/decisions/20261201-vm-primitives-make-char-ui-generic-parity.md`):**
    - Every `Trap::Unsupported` site in the four modules was audited against
      1.91.
    - **Make New Character:** closed a template byte past 2 with a
      non-negative age (`0x44afa6`).
    - **UI Effect:** closed a placement that faults on every tile
      (`0x4e9652`).
    - **Generic Sims Call:** closed routine 7 and numbers past 43 or negative
      (`0x45141f`, native error `0x2a`; routine 22 keeps its message), 41
      (true, no action), and routines 37, 16, 38, 13 and 33. The outfit
      editor's gender code (`0x40ccac`) and the leave/join before a failing
      visitor pass are closed too.
    - Kept: 15 Make New Character sites, 10 UI Effect sites, and the Generic
      Sims Call sites the ADR lists. Each is undefined behaviour, unmodelled
      or unverified.
    - **One answer changes:** routine 31 for an unnamed gender now counts cat
      entries (code 5). The stock install makes no routine 31 call.
  - **VM Primitive Edge-Case Parity Pass 2 (#638, `199fe2c14`,
    `docs/decisions/20261201-vm-primitives-edge-case-parity-2.md`):**
    - Eleven guards were closed against 1.91:
      - person vector registration order during person creation (`0x440e05`,
        `0x4434cd`);
      - `Set To Next` modes `>= 13` and mode-6 frames with no parameters
        (`0x44ebf6`, `0x44f19a`);
      - the inventory `linked_record` GUID lookup (`0x42571f`);
      - Find Best Object scope validation and synchronous `Tree::Primitive`
        (`0x44f3fa`);
      - Run Tree By Name over any `STR#` table, with file selection and a
        refused push (`0x44ba57`);
      - Add/Change Action String in synchronous runs (`0x474a37`);
      - Reach's missing animation clip (`0x589f3a`);
      - the edge cases of Go To Routing Slot, Go To Relative Position and Look
        Towards (`0x45c768`, `0x45b117`);
      - Burn's early-exit order when the fire type is missing (`0x44d9d6`);
      - expression operator 20 (`sqrt`) on negative values (`0x453096`);
      - Headline's negative sprite id (`0x44b8fc`).
    - The remaining sites in the 20 audited files are kept. Each is undefined
      behaviour in 1.91 (a null, out-of-bounds or use-after-free access),
      content that is not loaded, or an unmodelled engine path. The ADR gives
      each one's address.
    - This closes all three VM Primitive Edge-Case Parity passes (#629, #638,
      #637).
  - **`.antics` Compile-Time Noun Builders, Unified `&mut` Out-Params, Zero
    Named Call Args & `std::prelude` Verbs (#639, `5fd3a7fbe`,
    `docs/decisions/20261201-antics-builders-and-mut-out-params.md`):**
    - **Language:**
      - 19/19 compile-time noun builders.
      - Unified `&mut` out-parameters with borrow checks.
      - Zero named call arguments in the parser, AST, formatter and lowering.
      - Positional simple builtins.
    - **Standard library:** 11 new `std::engine` enums, 10 new `std::flags`
      bitflags, and auto-imported `std::prelude` verbs `animate`, `route_to`
      and `snap`.
    - **Lint:**
      - A definite-initialization lint: a three-state `CondWrite` lattice,
        `break` tracking, and exhaustiveness for closed enums and the full
        `i16` range.
      - Three `SameBytes` `MachineApplicable` shorthand fixes.
    - **Corpus (v44, 1,191 objects, 0 errors, 0 DIFFERENT):**
      - Behavioral `raw { }` blocks went from 2,705 to 2,687, and strict
        stayed at 13,190, with no regressions.
      - Lint: 909 behavioral warnings and 985 strict, with 0 errors.
      - Behavioral: 49,816 builder chains and 6,567 prelude shorthands.
        Strict: 35,758 builder chains and 13,162 prelude shorthands.
      - Behavioral `temp[]` references went from 34,171 to 34,100.
    - **`open-pack/`:** 65/65 outputs are byte-identical to the v41 golden and
      156/156 specs pass. Seven Sol rounds.
  - **Neighborhood, Move-In / Evict / Bulldoze & Photo Album 1.91 Parity
    Pass (#640, `8234d6924`,
    `docs/decisions/20261201-neighborhood-family-and-album-parity.md`):**
    - **Move-In:**
      - `LifecycleError::LotIsTutorial` is checked before occupancy and funds
        (`0x558614`).
      - A notice for an unaffordable lot (`0x5586ab`).
      - A notice for a non-residential lot outside lots 90–92 on the
        destination map whose residential lots are 90–92 (`0x5560d7`).
    - **Evict / Bulldoze:**
      - Fenced write chains:
        `lifecycle::{evict,bulldoze,clean_destination}_fenced` and
        `travel::abort_active_trip_fenced`. They carry `(instance_id,
        revision)` through every confirmation step.
      - Refusals for tutorial and away-household lots.
      - The destination-visitor confirmation and cleanup (`0x56a317`,
        `0x427920`).
      - The Evict → Bulldoze chain uses `built_flag` (global 22, `0x427f37`).
      - Native prompt tables for empty and built vacant lots.
      - The web page export after Evict + Bulldoze.
      - Native error notices.
    - **Hover highlight:** per-lot 1.91 eligibility for Move-In, Bulldoze,
      Rezone and the community filter (`0x555ff1`, `0x55c792`). A map switch
      clears every modal.
    - **Photo album:**
      - The 4,096-character caption (`0x52a9b1`). Encoded headroom is 24 KiB,
        and `ALBUM_FORMAT` stays 2.
      - `STR# 144[20..22]` for the delete confirmation and the empty album.
      - The empty album's focus is cleared.
      - Family 0 and empty households are filtered out.
  - **Live Sub-Panels, Reference Books, Phonebook & Cheat Console 1.91 Parity
    Pass (#641, `efef48eea`,
    `docs/decisions/20261201-live-subpanels-book-phonebook-cheats-parity.md`):**
    - **Reference book dialog (`0x510870..0x511f20`):**
      - Three modes (recipe, child, adult) with their slot counts, string
        tables and art categories.
      - Native page order through the content's order tables, falling back to
        identity order.
      - Expansion and secret-recipe filtering.
      - Locked placeholders.
      - Unlocks read from the live controller's attributes and the lot-object
        presence checks, with the GUIDs parsed from content at runtime.
      - Modal lifecycle through `sync_do_modal()` /
        `reopen_preserving_state()`.
    - **Phonebook:**
      - Keyboard and mouse-wheel capture: arrows, page step 10 (`0x522679`),
        Home/End, Enter, Escape.
      - Friends by `mutual_friends` and the autonomy friendship threshold.
      - Co-op reopen that keeps state.
    - **Cheat console (`0x5e65ba..0x5e695a`):**
      - `!` repeats, and `! <args>` repeats with new arguments (`0x5e6706`).
      - The native `;` delimiter walk, executing each command in order and
        stopping at the first error.
      - Per-command `AddFunds` clamping (`0x5e67f4`).
      - `last_command` advances only on success (`0x5e6805`).
      - Co-op fencing and clipboard paste.
    - **Help Topics:** a drag guard, and a pacing restart on close.
    - **Loading screens:** string tables parsed in one language-filtered pass.
    - Budget, Needs History, balloons and tutorial markers were audited and
      are unchanged.
  - **Follow-ups:** see Next and the ADRs' residuals. These are #637's routine
    31/24/29/30 portrait reset and its four review P2s, and #639's strict
    definite-init promotion (Track 8 next).
- **Done (Batch 53 — `sims-formats` / `sims-content` Resilience, Live Mode Pie Menu / Autonomy / Action Queue / Routing Parity, `.antics` Explicit `bool` & Definite-Init Strictness, `.antics` `std::{sim,time,rel,rng}` & Shared `std` Idiom Lints, VM Parity Residuals of #634 / #637, and the Correctness-Neutral Workspace Modularization Wave, #642, #643, #645–#664):**
  - **`sims-formats` / `sims-content` Resilience Against the Full 1.91
    Install (#643, `73ca814b9`,
    `docs/decisions/20261201-formats-and-content-cc-resilience.md`):**
    - **Validate before allocating:** zero-allocation dry runs of BMP RLE8,
      `SPR2`, `SPR#` and CFP; a streaming `rsmp` reader capped at
      `MAX_RSMP_TYPES = 65_536`; tighter `DGRP`, `CARR`, `TTAB` and `STR#`
      bounds.
    - Removed the `Preview::channel` divide-by-zero, its depth out-of-bounds
      panic and unchecked offset arithmetic.
    - `OBJD` version 137 (`0x89`) is accepted, as `0x431759` does (136..=142).
    - **`sims-content`:**
      - Lenient startup loaders skip a corrupt `.iff`, `.far`, `.flr`,
        `.wll`, `.bcf`, `.cfp`, `.cmx` or `.ndx` file with a diagnostic.
        Strict `ImportWardrobe::load` is unchanged.
      - Files open with `open_regular_nonblocking`, and FIFOs are filtered
        out of `Neighborhood::patches`.
      - `MountedDir` keeps exact directory keys, including non-UTF-8
        names. Lenient `resources_with_dir` strips only numeric `_<id>_`
        prefixes.
      - `is_directory` / `is_regular_file` are fallible, and
        `ArchivePool::read_range` checks its bounds.
    - Shipped parse results, `Saved::FORMAT` 18, `PROTOCOL_VERSION` 12 and
      hashes are unchanged.
  - **Live Mode Pie Menu, Autonomy, Action Queue & Routing 1.91 Parity
    (#645, `0c3ec308e`,
    `docs/decisions/20261201-live-mode-pie-autonomy-queue-parity.md`):**
    - **Autonomy:**
      - With free will off, a resident pet still chooses as with free will
        on (`0x45dd5e..0x45dd82`, flag `0x6e4f68` taken as clear).
      - Check tree IDs 1..=0xff count as a missing tree (`0x402154`, scope
        0x100..=0x2328).
      - The scan walks `1..=registry_len()` live (`0x45dedc`), so an object
        made mid-scan in a free slot ahead is scanned.
      - 13 autonomy, selection, visit and daily sites are kept (undefined
        behaviour, unmodelled state, or unverified native behaviour such as
        selecting a multi-tile person).
    - **Pie menu:**
      - Tab paging: answer -3, 12 entries per page (`0x48dac2`,
        `Pie::page` / `first_page` / `next_page`).
      - Picking an action with target 0 returns `Ok(None)` (`0x41f0ff`).
    - **Routing:**
      - A person of kind above 1 drops seats (`0x45c3a4`, sitting = 0).
      - Slot flag `0x10000` measures from the group centre (`0x4071a3`,
        `group_centre`).
      - A path of fewer than 2 points answers 0 (`0x45c4ba`).
      - A goal reached with no path gives result 3 (`take_path`).
      - A slot in another room has no way when the person is not going
        through everything (`0x4824a0`). A person in no room has no way
        even when going through everything (`0x4824b4`).
    - Format, protocol and recordings are unchanged.
  - **`.antics` Milestone 2 — Explicit `bool` & Definite-Init Strictness
    (#651, `af884077d`,
    `docs/decisions/20261201-antics-explicit-bool-and-init-strictness.md`):**
    - **Language:**
      - Bare `#[bhav] fn` and bare `impl Object` lifecycle hooks are
        genuinely `void`. Guard hooks stay boolean.
      - An explicit `-> bool` body must return a boolean on every reachable
        path unless marked `empty` or `no_trailing_return`. A `void` callee
        in a boolean context is a compile error.
      - Definite-init is a hard compile error in every body kind, with the
        escape hatches `#[slot(N)]` and `raw { local[N] }`.
      - `GuardJump::ReturnVoid`, and decompiler-invariant `-> bool`
        signatures.
    - **Soundness:** eliding a live `= 0` is unsound because `push_frame`
      copies `frame_storage`. Dead `= 0` stores are still dropped.
    - **Lint:** `separate_let_init` with an autofix (`MachineApplicable`
      when `SameBytes`, otherwise `MaybeIncorrect`).
    - **Corpus (v45, 1,191 objects, 0 errors, 0 DIFFERENT):**
      - `raw { }` blocks unchanged at 2,687 behavioral and 13,190 strict.
      - Explicit `-> bool` went from 0 to 18,246 behavioral and 18,330
        strict.
      - Separate `let x; x =` went from 2,413 to 0 behavioral and from 2,249
        to 0 strict.
      - Lint warnings unchanged at 909 behavioral and 985 strict.
    - **`open-pack/`:** 65/65 outputs SHA-identical to the v41 golden,
      156/156 specs and 28 lock invariants pass. Two review rounds; every P1
      fixed.
  - **`.antics` Milestone 3 — `std::{sim,time,rel,rng}` & Shared `std`
    Idiom Lints (#663, `200eca6fd`,
    `docs/decisions/20261202-antics-std-expansion-and-idiom-lints.md`):**
    - **Standard library:** four plain `.antics` modules with no compiler
      special cases. `std::sim` has age, kind, person, visitor and hidden
      predicates; `std::time` has tick constants, time-of-day and hour-range
      predicates and minute/hour sleeps; `std::rel` has relationship reads,
      mutual adjusts and `is_friend` (a `try_get` read that creates no row);
      `std::rng` has `next`, `range`, `one_in`, `coin_flip` and `jitter`.
      A `std` predicate on `me`, a Sim handle or `stack_obj` builds the one
      compare node the inline test does.
    - **Lints:** `prefer_std_sim` and `prefer_std_time` are `SameBytes`
      `MachineApplicable` fixes, applied by `lint --fix` and both lift
      modes. `prefer_std_rng` builds different bytes, so it is a
      `MaybeIncorrect` candidate that only a behavioral lift applies where
      its proof holds, on plain locals only (temps are observed). New
      imports merge into an existing same-module `use` and keep `use`
      order around globs. There is no `std::rel` lint.
    - **Corpus (v46, 1,191 objects, 0 DIFFERENT):** lift totals the same as
      v45; `raw { }` blocks unchanged at 13,190 strict and 2,687 behavioral.
      Lint (today's linter on both) went from 897 to 287 strict and from 723
      to 65 behavioral, with 0 `prefer_std_*` left. `std` call sites: 610
      strict, 700 behavioral (including 36 `std::rng`).
    - **`open-pack/`:** 65/65 outputs SHA-256-identical to the v41 baseline,
      156/156 specs. Two review rounds; every P0 and P1 fixed with a
      regression test.
  - **VM Parity Residuals of #634 and #637 (#653, `f26849b4d`,
    `docs/decisions/20261202-vm-parity-residuals-634-637.md`):**
    - **Wall demolition refund (#634):**
      - Demolishing a wall sells a type-8 portal on the segment's edge for
        `ftol(value * 0.8 + 0.5)`, with no build-list test (`0x496f84` via
        `0x4960dc`). The native routine sells at most one per segment (the
        first in tile order). The port sells every matching portal.
      - The refund folds into the wall's `net_cost` on the architecture
        budget. Undo records price 0, Undo/Redo balance, and a refused Redo
        leaves every portal record as it was.
    - **Primitive residuals (#637):**
      - UI Effect trials carry their own `character_names` copy.
      - A fault location is passed on whole (`TileFault::pass_on`,
        `Trap::within`, `0x4e9652`).
      - Routine 33 checks the record, then the family, before the held
        family.
      - Routine 13 re-entry skips `letting_go`, and its NaN attenuation is
        compared by bits.
      - The outfit editor fails loudly with no wardrobe (routines 16, 24, 29,
        30 and 31).
      - Portraits: routines 30 and 31 reset and mark dirty (`0x45810c(1)`);
        24 and 29 drop the portrait and clear dirty (`0x4eb0cc`), gated on
        `in_portrait_table`.
    - Hashes, recordings, Scenarios 1–4 / 3B, `wire_golden` and the 28
      ratchet scenes are unchanged. `Saved::FORMAT` 18, `PROTOCOL_VERSION`
      12.
  - **Correctness-Neutral Workspace Modularization Wave (#642, #646–#650,
    #652, #654–#662, #664):** each file listed below became a slim root plus
    topic submodules. Public paths are preserved, with some items kept in
    their roots, and no test logic changed. `Saved::FORMAT` 18,
    `PROTOCOL_VERSION` 12, hashes and the 28 ratchet scenes are unchanged.
    - **`sims-vm`:**
      - `travel.rs` (#642, `1cb42ff24`,
        `docs/decisions/20261202-modularize-vm-travel.md`): 18,698 lines →
        260-line root and 17 modules. Recorded active in Batch 52, merged
        before it.
      - `coop.rs`, `lifecycle.rs`, `boot.rs` (#649, `93c1e91a1`,
        `docs/decisions/20261202-modularize-sims-vm-core.md`): 9,813 → 153,
        7,547 → 180, 7,928 → 81.
      - `caf.rs`, `boot/save.rs`, `animator.rs` (#657, `13749a9c4`,
        `docs/decisions/20261202-modularize-sims-vm-secondary.md`): 3,809 →
        180, 3,776 → 105, 3,580 → 345.
      - `build.rs`, `buy.rs`, `placement.rs` (#658, `4051b0130`,
        `docs/decisions/20261202-modularize-sims-vm-build-buy.md`): 5,398 →
        152, 3,101 → 91, 2,904 → 257.
      - Interpreter tests `ui_effect`, `tick`, `animate` (#659,
        `f8f8f0e42`,
        `docs/decisions/20261202-modularize-sims-vm-interpreter-tests.md`):
        8,338 → 58, 4,305 → 95, 3,299 → 137; 1,103 interpreter tests.
      - Integration tests `resize`, `boot`, `build_terrain_pool_roof` (#661,
        `24619168a`,
        `docs/decisions/20261202-modularize-sims-vm-integration-tests.md`):
        3,234 → 104, 2,937 → 184, 2,651 → 265.
      - Interpreter tests `portrait`, `push`, `neighbors` (#664,
        `ff52e1aea`,
        `docs/decisions/20261202-modularize-sims-vm-interpreter-tests-2.md`):
        2,460 → 122, 2,347 → 126, 2,141 → 91; 144 tests renamed. It also
        fixes the Manage Inventory test filter in
        `docs/repository-workflow.md`.
    - **`sims-game`:**
      - `game/tests.rs`, `hud.rs`, `main.rs` (#648, `e3b94067c`,
        `docs/decisions/20261202-modularize-sims-game.md`): 17,700 → 69,
        6,876 → 170, 6,377 → a 35-line `main.rs` plus `app/` (a root, 10
        production modules and five test files).
      - Integration tests and `ratchet.rs` (#652, `0acf99308`,
        `docs/decisions/20261202-modularize-sims-game-tests.md`): 10,507 →
        165, 4,777 → 250; `ratchet.txt` untouched.
      - `coop.rs`, `game/mod.rs`, `sound.rs`, `game/pointer.rs` (#660,
        `a8f727ae8`,
        `docs/decisions/20261202-modularize-sims-game-core.md`): 2,862 → 73,
        2,523 → 661, 2,430 → 133, 2,183 → 33.
    - **`sims-ui`:**
      - `hud.rs`, `dialog.rs` (#646, `e44873480`,
        `docs/decisions/20261202-modularize-sims-ui.md`): 8,369 → 227,
        6,545 → 126.
      - Household, Create-a-Family, Buy and Build panels (#656, `fae36ebdd`,
        `docs/decisions/20261202-modularize-sims-ui-panels.md`): 3,084 →
        437, 2,980 → 589, 2,794 → 407, 2,360 → 438.
    - **`sims-render`:** `scene.rs`, `neighborhood.rs`, `canvas.rs` (#647,
      `cd65e1e07`, `docs/decisions/20261202-modularize-sims-render.md`):
      10,860 → 216, 7,262 → 209, 4,430 → 249.
    - **`sims-audio`:** `player.rs` and its integration tests (#650,
      `e13a4ae83`, `docs/decisions/20261202-modularize-sims-audio.md`):
      4,434 → 695, 6,980 → 433.
    - **`sims-net` / `sims-people`:** `lockstep.rs`, `lockstep_memory.rs`,
      `lot.rs` (#654, `4a6e20b35`,
      `docs/decisions/20261202-modularize-sims-net-and-people.md`): 3,459 →
      346, 4,119 → 184, 3,824 → 275. `BUILD_ID` changes by design.
    - **`sims-sim`:** neighborhood, album and autosave stores (#655,
      `7f43f087e`, `docs/decisions/20261202-modularize-sims-sim-stores.md`):
      3,383 → 177, 2,708 → 169, 2,301 → 130.
    - **Tail:** `sims-content` `people.rs`, `sims-render` `build_preview.rs`
      and `assets.rs`, `sims-ui` `album.rs` (#662, `8f2d64f9d`,
      `docs/decisions/20261202-modularize-content-render-ui-tail.md`): 2,955
      → 294, 2,873 → 140, 2,233 → 275, 2,336 → 276.
  - **Follow-ups:** see Next and the ADRs' residuals. These are #645's host
    Tab / Escape / Space wiring and its stale routing docs, #653's remaining
    build-over-door and portrait residuals, and the modularization waves'
    P2/P3 residuals (#656's two misplaced doc comments, #660's `type_name`
    strings, #662's `ANIMATED` placement), and #663's open P2 on the `std::sim`
    age thresholds.
- **Done (Batch 54 — Core-Engine Modularization Complete, `sims-antics` Modularization Waves, 1.91 Live Pie Keyboard / Render / Content / UI / Formats / Audio / TTAB / VM Parity Residuals, and `.antics` Milestone 4 Purity Pass & v2.21 Ergonomics, #666–#681):**
  - **Core-engine modularization complete (#666, #667, #668):** with these
    three correctness-neutral splits, none of the 13 workspace crates other
    than `sims-antics` has a `.rs` file of 2,000 lines or more. Each split
    only moves code: `sims_vm::boot::save::FORMAT` (18) and
    `PROTOCOL_VERSION` 12 are unchanged, and the 28 ratchet scenes' score
    lines stay byte-identical.
    - **`sims-sim` `world.rs` and four integration test files** (#666,
      `e685607f6`, `docs/decisions/20261202-modularize-final-2k-tail.md`):
      `world.rs` 2,158 → 450, `neighborhood_store` 2,050 → 82,
      `neighborhood_shell` 2,360 → 83, `lot_cache_parity` 2,332 → 78 and
      the `sims-people` `lot` tests 2,157 → 68. 1,088 passed, 0 failed and 6
      ignored, the same as the base. The 56 moved integration tests each
      gain one topic segment.
    - **`sims-vm` dialog primitive, interpreter, program, tick and outfits**
      (#667, `afcf92115`,
      `docs/decisions/20261202-modularize-sims-vm-runtime.md`):
      `primitives/dialog.rs` 2,383 → 98, `interpreter.rs` 2,308 → 643, and
      the same treatment for `program.rs` (2,305), `tick.rs` (2,124) and
      `outfits.rs` (2,060). No file in `crates/sims-vm/src/` is over 1,900
      lines. 2,045 passed, 0 failed and 9 ignored, with the captures unset
      and set.
    - **`sims-ui` `options.rs` and `balloon.rs`** (#668, `24f27d834`,
      `docs/decisions/20261202-modularize-sims-ui-tail.md`): the last two
      `sims-ui` files over 2,000 lines (2,041 and 2,011). `sims-ui` and
      `sims-game` give 840 passed, 0 failed and 4 ignored, the same as
      `main`.
  - **`sims-antics` modularization waves (#675, #676, #679, #680):** also
    correctness-neutral. Each keeps `cargo test --release -p sims-antics`
    at 1,844 passed and `build` at 65 of 65 files SHA-256-identical to the
    v41 reference pack.
    - **`v2/decompile.rs`** (#675, `92f2e3dca`,
      `docs/decisions/20261202-modularize-antics-decompile.md`): 20,222 →
      a 528-line root.
    - **`verify.rs`, `verify/live.rs` and `verify/iff.rs`** (#676,
      `08b732d7a`, `docs/decisions/20261202-modularize-antics-verify.md`):
      7,768 → 571, plus 5,109 and 2,922.
    - **The test runner's `harness.rs` and `tests.rs`, and the
      `live_equiv`, `cli_lift` and `open_pack_behavioral` integration
      tests** (#679, `03f7840ba`,
      `docs/decisions/20261202-modularize-antics-test-runner-and-tests.md`):
      five files of 2,114 to 3,840 lines, every new file under 800 lines.
      Each moved test gains one topic segment.
    - **The `sims-antics` binary, `structure_lift.rs`, `parser.rs` and
      `lower.rs`** (#680, `a71072a40`,
      `docs/decisions/20261202-modularize-antics-cli-and-core.md`): 5,073 →
      276 (now `bin/sims-antics/main.rs`), plus 5,024, 3,345 and 2,719.
    - **Left:** 11 files of 2,000 lines or more remain in the workspace, all
      in `sims-antics` `v2`: `lint.rs` (16,354), `zero_temp.rs`,
      `parser.rs`, five `lower/` files, and three `v2` integration test
      files. They are held while the v2 ergonomics work is active.
  - **1.91 Live Mode pie menu: Tab, Escape, Space and Shift (#669,
    `c2c4fd9c9`,
    `docs/decisions/20261202-live-pie-menu-keyboard-and-shift-parity.md`):**
    - While a pie is open, the people panel's key handler (`0x51ba1c`)
      takes the keys before the lot's hotkeys:
      - Tab pages the open level (answer −3, `0x48dac2`), and the menu runs
        again from the button.
      - Escape backs out of a submenu within the dead zone, otherwise
        closes the pie (answer −1, `0x48daf4`). `Game::escape_lot` asks
        the pie first.
      - Space selects the next Sim (`0x445501`) and runs the same click
        again for that Sim (answer −2, `0x48dc0d`). In a one-Sim household
        the selection stays the same and the pie opens again for that Sim.
        In co-op, the press waits for the batch that runs the local
        `SelectPerson`.
      - The keys go on to the lot when a dialog or the travel splash is in
        front, Alt chords stay the system's, and Space does not press again
        while the pick buffers are stale.
    - A pick with Shift held (`0x48dd67`) keeps the same menu open on the
      same level, page and highlight, whether it was queued or refused.
    - **Residuals:** the zero-length pie-head hold (`0x587cba`), other keys
      the original swallows (unverified), Z, repeats, and the pick and
      error sounds.
  - **Render & content 1.91 parity residuals (#670, `c6e774518`,
    `docs/decisions/20261202-render-and-content-191-parity-residuals.md`):**
    - A numbered catalog entry reads its plain twin first (`0x5c1f62`).
    - The DGRP view matches the direction bitmask and takes the first match
      (`0x407847`).
    - `SPR#` is looked up before `SPR2` (`0x4c8e0d`).
    - Graphic groups follow the signed 16-bit interval, with base group 0
      skipped (`0x45768a`, `0x43790d`).
    - The luminous flag, the `SPR2` blit (which skips no rows), avatar
      diffuse materials and notification colours were already ported, and
      the sprite pick view bounds are now verified. The preview and
      dialog-picture items went to `sims-ui` (#674), and the `SPR#` depth
      path with its row-skip went to #677. Avatar ambient materials and one
      overhead notification kind are deferred.
  - **TTAB versions 0–6 and the #645 autonomy residuals (#672,
    `8adf4ca72`, `docs/decisions/20261202-ttab-and-autonomy-residuals.md`):**
    - `InteractionTable::parse` reads versions 0–10 as 1.91 does
      (`0x475cc0`, `0x475f57`, `0x47603d`): version 6 goes through the full
      reader, and versions 0–5 start from the constructor's defaults
      (`0x475e23`) with 16 motive slots.
    - The install's version 2, 3 and 5 tables, which used to be refused,
      now load. Version 5's dword count is read as a word, as 1.91 does.
      Before this, the parser refused versions below 4 and misread version
      5, and `Machine::table` separately refused tables before version 7.
      Pie menus, autonomy and joins now use them.
    - Kept as they were: version 10's second flags dword, which 1.91's
      reader lacks, and unsigned header and motive counts where 1.91
      sign-extends. No install table is affected.
    - #645's tree-ID-above-0x2328 and primitive-ID check residuals were
      already closed by #638 and are now pinned.
      `docs/legacy-mining-audit.md` marks its closed `go_to_slot` entries.
  - **VM build-over-door and portrait residuals (#673, `240d1fd9a`,
    `docs/decisions/20261202-vm-build-door-and-portrait-residuals.md`):**
    - A door or window group's put gives each tile's wall the tile's style
      (`0x4630d9` → `0x463159`), and its take-off plains the wall again
      (`0x4634f2`).
    - Building over a portal-styled segment sells the portal through the
      wall tool's sale (`0x496f84`). The sale is valued before the take-off
      at 80 %, rounded, and sells at most one portal per segment. The
      segment's own demolish refund truncates (`0x4961f3`).
    - The UI Effect portrait setup keeps character names in
      `both_ways::Cells`.
    - The Outfit Editor deletes the `BMP_` portraits the port wrote
      (`0x4e90c9`).
    - The remaining portal place test, plan-side take-off and pick-up
      residuals went to `t3/vm-portal-pick-and-routing-residuals`.
  - **`sims-ui` preview, thumbnail and dialog picture parity (#674,
    `1d5eb142a`,
    `docs/decisions/20261202-ui-preview-thumbnail-dialog-picture-parity.md`):**
    - The preview path now has:
      - the signed facing remainder (`0x4385b7`);
      - the OBJD preview graphic (word 75, `0x457569`), wrapping to graphic
        0 at or past the count (`0x438954`);
      - the signed draw-group interval;
      - the sign-extended legacy DGRP direction byte (`0x40794e`);
      - `SPR#` before `SPR2`;
      - the shadow flag's measured floor diamond (`0x457574`), for rendered
        catalog thumbnails only. The shadow tile itself is deferred.
    - In icon mode 0, a dialog's picture of a catalog-backed object that is
      not a person is 120×120 on navy (`0x436408..0x436533`). Person
      portraits and the named icon form stay 45×45.
    - Balloons keep graphic 0 (`0x51035b`, `0x51068b`, verified).
  - **Render, formats & audio 1.91 residuals (#677, `08404e196`,
    `docs/decisions/20261202-render-formats-audio-residuals.md`):**
    - The 16-bit DGRP load filters sprite type −3 (`0x4079d9`) and reads
      the z float from 20001 up (`0x4079c2`).
    - `SPR#` versions 501 and 506 are parsed. Versions 501, 503 and 506
      draw with their depth companions (`0x4c738b..0x4c73ce`, `0x4ca62e`,
      `0x4ca78f`).
    - Ambience uses the view bounds (`0x570d05..0x570d2a`).
    - The 0.8 object dim (`0x437a9f`) is verified dead: nothing sets its
      flag.
    - 506's second and third passes are deferred. The port has no default
      palette, so a 501 part still draws nothing; no shipped chunk is 501.
  - **`sims-antics` TTAB versions 0–6 round-trip (#678, `664b61f73`,
    `docs/decisions/20261202-antics-ttab-v0-to-v6-alignment.md`):**
    - `lift_ttab` and `encode_ttab` follow the 1.91 layouts that #672
      ported.
    - The install round-trips byte for byte in 1,853 of 1,855 `TTAB` chunks,
      up from 1,810. The other 2 are zero-length chunks the reader refuses.
    - This includes 42 non-empty tables before version 6 and the 43
      manifest objects below version 7. #672's two test-only bypasses are
      removed.
  - **`.antics` Milestone 4 — purity lints & `std` follow-ups (#671,
    `1f04ecf4d`,
    `docs/decisions/20261202-antics-purity-pass-and-std-followups.md`):**
    - **Purity lints:** advisory `direct_temp_access` and `raw_stack_obj`
      report the raw VM registers named outside `raw { }`.
    - **`std::rel`:** `try_daily`, `try_lifetime`, `try_daily_to_me` and
      `try_lifetime_to_me` read without creating a row, and
      `prefer_std_rel` spells the matching chains with them.
    - **Other lints:** `prefer_std_sim` now reaches the stack object's
      neighbor record and local, loop and Sim handles, and
      `prefer_std_rng` covers draws into temps as behavioral-lifter
      candidates only. The standalone lint does not report them, and v47
      accepted none.
    - **Age 0:** `is_child_native` and `is_adult_native` give the engine's
      own age-0 classification (an age-0 Sim is an adult). This closes #663's
      open P2; `is_child` keeps its `< 18` test.
    - **v47 (1,191 objects):** lift verdicts unchanged from v46, with 0
      different. `std` call sites rose from 610 to 1,025 strict and from
      700 to 1,181 behavioral.
  - **`.antics` v2.21 ergonomics (#681, `f54c64321`,
    `docs/decisions/20261202-antics-ergonomics-lints-and-if-expr.md`):**
    - New lints: `needless_return`, `separate_let_init` over runs of
      declarations, `if_same_then_else` and `always_returns_const`. The
      last two are advisory; the lifter uses them in behavioral mode only,
      with a per-tree proof.
    - Eligible stores assign `if` expressions in place.
    - **v48 (1,191 objects):** lift verdicts are the same as v47's in both
      modes, with 0 different. Gated lints went from 6,919 to 910
      behavioral and from 6,672 to 986 strict. Trailing `return;` went
      from 5,023 to 7 behavioral and from 4,325 to 39 strict. These
      numbers come from before the rebase onto #678. After it the verdicts
      are the same, and 6 trees in 4 objects that #678's TTABs add to the
      entry set keep `-> bool`.
  - **Follow-ups:** see Next and the ADRs' residuals. Among others:
    - the pie menu's sounds and unverified swallowed keys (#669);
    - `SPR#` 506's later passes (#677);
    - avatar ambient materials and one overhead notification kind (#670);
    - the thumbnail shadow tile (#674);
    - the legacy DGRP encoder;
    - the wall plan's definitions;
    - the 11 `sims-antics` `v2` files still over 2,000 lines.
- **Done (Batch 55 — `sims-antics` Modularization Complete, 1.91 VM Portal / Buy Redo Sell / Preview & Shadow / Formats & Render / DGRP & `SPR#` / Content & People / `sims-sim` / Audio & Game / `sims-ui` / UI & Render / Formats & Content Final Parity Residuals, and `.antics` v2.22 Parameters, #682, #684–#699):**
  - **`sims-antics` modularization complete (#693, #695, #696, #697):**
    code movement only. Each keeps `cargo test --release -p sims-antics`
    at 1,904 passed, 0 failed and 0 ignored, and `open-pack/` `build` at
    65 of 65 files SHA-256-identical to `main`'s build. After #699 the
    workspace's `crates/` hold 806,855 lines of `.rs`, and no file is over
    2,700 lines.
    - **The three largest `v2` integration test files** (#693,
      `263025562`, `docs/decisions/20261202-modularize-antics-v2-tests.md`):
      `v2_compiler.rs` 9,928 → 769, `v2_lint.rs` 2,607 → 83 and
      `v2_15_zero_temp_phase2.rs` 2,411 → 341, in 29 topic modules, each
      under 800 lines. The 180 moved tests each gain one topic segment.
    - **`v2/lint.rs`** (#695, `e4d91e6d8`,
      `docs/decisions/20261202-modularize-antics-v2-lint.md`): 16,800 → a
      906-line root and 30 private submodules. Only `definite_init` (1,662,
      almost all the one `first_unassigned_read`) is over 800 lines. The
      split binary relifts the v49 manifest in both modes to 2,382
      byte-identical files.
    - **The five largest `v2/lower` files** (#696, `fa1b37f16`,
      `docs/decisions/20261202-modularize-antics-v2-lower.md`): `stmt.rs`
      4,215 → 242, `builders.rs` 3,527 → 190, `object.rs` 2,747 → 54,
      `cond.rs` 2,185 → 140 and `incremental.rs` 2,142 → 249, in 26
      modules. `stmt/dispatch.rs` (1,608) and `object/expand.rs` (2,336)
      each hold one function, left for a change that splits code.
    - **`v2/parser.rs` and `v2/zero_temp.rs`** (#697, `4f7c0113f`,
      `docs/decisions/20261202-modularize-antics-v2-parser-and-zero-temp.md`):
      6,158 → 736 and 6,340 → 261, in 10 and 13 modules.
      `zero_temp/behavioral_block.rs` (1,116) holds the one 1,112-line
      `collect_behavioral_block_edits`.
    - **Left:** two `.rs` files of 2,000 lines or more:
      `v2/lower/object/expand.rs` (2,336, one function) and `sims-ui`'s
      `thumbnail.rs`, which #684's shadow and depth work and #698's sprite
      loader and shrink took from 1,557 to 2,692 lines.
  - **VM portal, pick & routing residuals (#682, `e8c6b05cd`,
    `docs/decisions/20261202-vm-portal-pick-and-routing-residuals.md`):**
    - The wall tool's sale (`0x496f84`) takes the first portal standing
      against the side, adds 80 % of its value and calls its take-off
      (`0x4970ee`). It runs no `USER_PICKUP` and asks neither `CanPickUp`
      nor `CanDelete`. `Interpreter::wall_sell` replaces the build
      commit's use of Buy Mode's pick-up.
    - Redo of a Sell (`0x48be3c` → `0x48c0ea`) redoes the record's slot
      occupants first (`0x48be25`), then runs `UserPickup(1)` with no
      `CanDelete` test.
    - Build Undo and Redo swap the wall snapshot (`0x493f2d`,
      `0x494168`). The sale's record is put back or picked up before or
      after the walls by the tool's mode (`0x4970d2`).
    - The portal place test (`0x463314`) is ported: each tile with a
      non-zero definition word 46 against a wall on the lot's inner tiles
      wants that wall at plain style 1, else refuses with code 0x16, and an
      off-centre place refuses with code 3. It runs on the group test,
      Snap's collided test and Buy Mode's ground test.
    - The take-off's word-46 skip (`0x463564`) is applied at commit, and a
      one-tile door gives no wall back.
    - The occupied check (`0x496cd6`), which 1.91's build branch runs on
      every segment of the drag, now covers diagonals in the plan, a diagonal asking only
      its own tile. The commit asks it again on the live lot for segments
      it adds or sells under, but not for existing segments the plan left
      alone.
    - The pick's view bounds (`0x4791a6`, `0x4aa787`) are verified, and
      message 0x106 (`0x4a557e`, sent only by a developer cheat) is
      confirmed dead.
    - **Residuals:** the wall plan reads no definitions, so it previews a
      word-46 = 0 tile's wall plain, and the commit corrects the wall but
      still charges the plan's price; the commit neither re-checks
      left-alone segments nor looks for a portal placed on them since the
      plan (both a `sims-game` change);
      multi-level portal groups' history cells; Redo of a record left off
      the lot; mixed build and demolition plans. Snap's portal test and a
      co-op build-over sale are untested, and no capture covers a
      wall-tool sale.
  - **Buy Mode Redo Sell of an occupied container (#689, `71760236f`,
    `docs/decisions/20261202-fix-buy-redo-sell-occupied-desk.md`):**
    - No behaviour change. Redo of a sale (`0x48bdfe` → `0x48c0ea` →
      `0x435751`) has no `CanDelete` and no slot test: the container goes
      off the lot with what its slots hold, and its price comes back
      (`0x48be4b`).
    - The install-gated Hand Tool test that #682 left failing now expects
      the Redo Sell to succeed. In that sequence 1.91's container is
      already empty (a refused Move Redo left its occupant picked up),
      while the port's still holds it. A synthetic `sims-vm` test is the
      direct occupied-container check, and the check that Buy Redo tests
      no funds (`0x48be6b`) moved to a synthetic test.
    - **Residuals:** a refused Move Redo leaves the object picked up in
      1.91, where the port restores it (a product choice); the history
      purge rules (`0x48c2ff`); and Sell Redo's preconditions.
  - **`sims-ui` & `sims-render` 1.91 preview & shadow residuals (#684,
    `7636d917a`,
    `docs/decisions/20261202-ui-and-render-191-preview-and-shadow-residuals.md`):**
    - The catalog thumbnail loads groups with `DrawGroup::load` (type −3
      only, 20002's z) and draws `SPR#` depth companions on the lot's
      paths (`0x438b63`, `0x4ca62e`).
    - SPR2 in previews: byte 255 lies at the anchor (`0x4bbbc9`), alpha 7
      or less draws nothing (`0x4bbbe4`), and translucent pixels blend
      through the 5-6-5 table (`0x4bbc04`) over the cell's colour, on a
      16-bit depth plane (`0x4bbbd9`).
    - The floor shadow tile (`0x4389a0..0x438a76`, `0x438cf8`), which
      #674 deferred, is drawn. The second (highlighted) cell draws through
      the pointer palette (`0x438509`), and mode 2's 0.8 dim is confirmed
      dead.
    - The headline picture (`0x4cc3b9`) keeps the object's own `BMP_`s
      only in pairs, else draws the preview graphic (word 75) on the
      preview path. The catalog-thumbnail fallback is removed.
    - `sims-ui` now depends on `sims-render`.
    - **Deferred:** the lot's SPR2 byte 255 (a ratchet-reviewed `scene`
      pass), mismatched companion masks and the lot's forced depth; for
      the headline, the template, shrink, auto zoom and multi-tile pieces
      (ported by #692), the write-back and the developer override
      `0x6f2a3c` (unmodelled).
  - **`sims-formats` & `sims-render` 1.91 residuals (#692, `e637bf3d8`,
    `docs/decisions/20261202-formats-and-render-191-residuals.md`):**
    - `DrawGroup::parse` reads 20002's z (`0x4079c2`), as `load` does.
    - `SPR#` byte order comes from the resource's flag `0x10` (`0x41d2fb`),
      not the version word. `LegacySpriteSet::load` reads versions 500 to
      999 that way, and every install chunk agrees with its flag.
    - A set with no palette word, or a negative one, draws with the
      game's global palette file (`0x4c158b`, `0x4b9100`), in both its
      bitmap and plain-table forms. 834 shipped sets name −1.
    - 506's extra pass is an anti-aliasing alternative, not two more
      passes, correcting #677. It stays deferred, as no 506 set ships.
      Mismatched masks are verified and deferred.
    - `FAMh` is verified (`0x429f14`, `0x410fb7`) and typed as
      `sims_formats::family_history::FamilyHistory`. The install's 45
      chunks re-encode byte for byte.
    - `Lot::room_at` and the room-light functions take the camera's
      rotation on split tiles, with the original's tie rules (`0x4675f1`,
      `0x46762c`). The floor shadow, pool and pond sample the view tile's
      centre.
    - The speech balloon's object picture (`0x4cc3b9` → `0x4e5cff`) is
      ported in `assets/preview.rs`: auto zoom, the white templates, the
      lead and its pieces, and the cubic two-pass resize (`0x4ba79c`). A
      person's picture is only its zoom's portrait bitmap, else the 3-D
      portrait.
    - **Residuals:** `sims-ui`'s thumbnail still reads `SPR#` with
      `parse` and keeps its own preview render; the day's `FAMh` record is
      neither appended nor saved; resize and split-room light precision.
  - **`sims-antics` 16-bit DGRP and `SPR#` 501–506 round trip (#687,
    `04438337a`,
    `docs/decisions/20261202-antics-dgrp-and-spr-191-alignment.md`):**
    - New `lift_dgrp` and `lift_legacy_spr`. `encode_dgrp` writes each
      16-bit sprite's type word (authored views take −3, the type 1.91
      draws) and 20002's z, closing #677's port-authored 16-bit DGRP
      residual.
    - `encode_legacy_spr` writes versions 501 to 506 in either byte order,
      with each frame's rectangle and flags word, and rows in the shipped
      layout.
    - Install census, over indexed `.iff` resources only (#677's counts
      came from a wider walk): 21,182 of 21,182 `DGRP`s byte-identical and
      loading the same; 757 of 758 `SPR#`s byte-identical, and all 758 lift
      back to the same IR (none re-encoded byte for byte before).
    - `open-pack/` `build` is 61 of 65 files SHA-256-identical to v41.
      The four wallpaper files' `SPR#` rows are re-encoded: same frames,
      smaller files.
    - **Residuals:** one 503 set's fill, authored wall sets as version
      503, and 501's directory lengths.
  - **`sims-content` & `sims-people` 1.91 parity (#685, `a8ed158e6`,
    `docs/decisions/20261202-content-and-people-191-parity.md`; #694,
    `7cba41154`,
    `docs/decisions/20261202-content-and-people-191-followups.md`):**
    - #685 ports the three search paths (`Search::Textures`,
      `Search::Skins`, `Search::Index`; `0x414633`, `0x5835ed`).
      Appearances load folder by folder, both catalog kinds together.
      `Animations` ranks clip and sample conflicts by the registry path,
      settling the install's 19 sample and 1 clip conflicts.
    - #685 verifies semi-global lookup, the character-creation lists and
      `Camera::house_view`. A person on a split tile takes their
      triangle's room light at the camera's rotation (`0x467482`).
    - #694: a download folder with its own index goes on the index path
      (`0x584166`, `0x41200b`). A clip or suit read through an index looks
      its samples and meshes up on that path (`0x5972a2`, `0x59e32a`); a
      mesh not found there still falls back past the path, where 1.91
      finds nothing.
      `Animations` reads the base registry folders, each name once
      (`0x5c11d6`), and a real folder named like an archive is a folder.
    - #694, a person's depth: level 1 is verified against the
      orthographic projection (`0x49b8c4`). Upstairs, people were about
      129 depth units too near and now take the moved model's depth.
    - The install loads the same clips, samples and meshes, and the 28
      ratchet scenes' `ratchet:` lines are byte-identical. No scene has a
      person upstairs, so the ratchet does not exercise the depth change.
    - **Residuals:** download folders share one rank and are classified
      by their files, not by their objects; a live suit whose catalog
      sits in a folder under an indexed one loses its index path; whether
      an opaque person writes depth; the driver's 16-bit depth rounding.
      (#698 then verified `Depth::point` on level 1 in `sims-render`'s
      doc.)
  - **`sims-sim` 1.91 parity verification (#686, `c6e504228`,
    `docs/decisions/20261202-sims-sim-191-parity-verification.md`):**
    - Fixed: `World::selected` walks the person vector (`0x4456e4`), not
      the registration list. The orders differ only when two people are
      marked selected, which no recording does.
    - Verified: the daylight factor is the constant 1.0 (`0x46740f`),
      split-tile `room_at` (`0x433bc5`), the pause guard is the travel
      picture (`0x46d813`), global 25 kept by the reader (`0x46cfb3`) and 0
      on a first load, global 30 from the free-will byte (`0x46d24c`) and
      global 29 always 30 (`0x473544`), Arry arrays 4, 6 and 7, the ground
      grid repair, family 0's records and reload step 4. Whether a trip
      makes a new simulator, and so zeroes global 25, is left to
      `sims-vm`.
    - Kept: trig precision, the lot statistics and global 22, malformed
      curve text, unkept presentation state and `World::empty`.
    - **For the host (`sims-game`):** focus loss can pause during the
      travel splash, where 1.91 refuses; and free will saved off is
      applied after the load.
  - **`sims-audio` & `sims-game` 1.91 parity verification (#688,
    `4b1bff2b3`,
    `docs/decisions/20261202-audio-and-game-191-parity-verification.md`):**
    - Fixed in `sims-audio`: the XA decoder (step table, round half to
      even, no clamp, the 0xf00-byte block buffer); the `SimSpeed`
      register, set only before the next event; the HIT opcode table
      (`0x57f40f`, 83 entries); HOT values, hit lists and equates; HSM's
      last definition winning across modules in load order; and an
      archive member winning over a loose file (`0x5b94ae`).
    - Fixed in `sims-game`: kind 33 comes only from rotation, scroll, zoom
      and the clock (no floor change or resize), and the ambience cursor
      moves only on it; F9 restore stops each old object's sounds with no
      `StopAll`; the speed goes out before the events after it; and
      catch-up is capped at 30 periods (`0x473302`).
    - Verified: pan, volume, pitch and the 22,050 Hz buffer, the rotation
      buttons and hotkeys, and the selection indicator's clock running
      while paused and under a dialog (1.91's 2,000 ms cap per pass is not
      ported).
    - **Residuals:** a co-op snapshot restore still sends `StopAll`; an XA
      rewind keeps the predictors in 1.91; downloads' module order, MP3
      pitch, 3-D ambience, the
      speed setter's second clock, pick depth, exits that still send
      `StopAll` and trips that send no fade or object-sound kill first, a
      clock set to 00:00, and the `[` / `]` hotkeys.
  - **`sims-ui` 1.91 parity verification (#691, `13df5841f`,
    `docs/decisions/20261202-sims-ui-191-parity-verification.md`):**
    - Fixed: a wrapped draw ends at a line that starts with NUL
      (`0x60b898`, `0x60b510`), and a line draw at NUL (`0x60b308`); the
      dialog icon band is measured from the first text top (`0x524006`);
      the line left over beside a short icon (`0x5350ad`); dialog strings
      end at NUL (`0x436a3d`); a wall side without its neighbour's wall
      carries the last style written (`0x4795c5`). The carry's first value
      stays 0, where 1.91 reads what the routine before it left on the
      stack.
    - Verified: the live panel's 4 × 2 portrait grid, at most 8
      (`0x4ebdfa`), and the job title past its box.
    - Kept: the oversized-dialog guard (deliberate), anchored placement
      (host), portrait slots of members without a Sim (snapshot work) and
      the panel's selection follow (`sims-game`).
  - **`.antics` v2.22 parameters, slots & `if` cleanups (#690,
    `2821e3371`,
    `docs/decisions/20261202-antics-v2-22-params-slots-and-if-cleanups.md`):**
    - Language: `mut` parameters, `#[param(i)] let`, and
      `Snap::to(name)` / `Route::to(name)` of an argument word. Ambient
      `param[N]` outside `raw { }` is a compile error.
    - Lints: advisory `constant_slot_param` and `needless_if`, both
      behavioral-lifter candidates with a per-tree proof, as is scratch
      word demotion. Call twins are written `let _ = f(); A` in both
      modes.
    - **v49 (1,191 objects):** lift verdicts equal v48's in both modes,
      with 0 different. `param[N]` outside `raw { }` went from 10,186 to
      0 behavioral and from 9,185 to 0 strict, and `to_param` from 317
      and 174 to 0. 151 scratch words were demoted (behavioral) and 51
      empty `if`s dropped. No constant slot fold held its proof: 146 and
      37 advisory reports remain.
  - **`sims-ui` & `sims-render` 1.91 parity residuals (#698,
    `afb6e94b2`,
    `docs/decisions/20261202-ui-and-render-191-parity-residuals.md`):**
    - The catalog thumbnail reads `SPR#` as the sprite cache does
      (`0x4c8e0d`, `0x41d3a7`): byte order from the resource flag, version
      999 passed over, and the global palette for a set with no palette
      word or a negative one. It shrinks through #692's cubic resize (`0x4e5aee`), and an
      object whose near view draws nothing has no thumbnail, as in 1.91.
    - The choice dialog's layout (`0x4417c6..0x441aed`), the personality
      labels' box measure and the relationship numbers' four-state colours
      (`0x5284a2`) are fixed. The HUD labels' normal colours, relationship
      bars and icons, and the `sims-render` depth, column, rise, split
      floor and grass notes are verified, so no source file in either
      crate says "unverified" any more.
    - **Kept:** the pet choice dialog's layout, the choice title's measure
      and widening, the labels' hover and pressed colours, the personality
      labels' 3-pixel offset in language 0x13, the lifetime number box's
      top, picking on level 2 (`sims-game`), the censor's depth with
      people in it, a split tile of floor 255 with no diagonal, and
      `Depth::point` above level 1 (its only caller uses level 1).
  - **`sims-formats` & `sims-content` 1.91 final parity (#699,
    `a45f1671c`,
    `docs/decisions/20261202-formats-and-content-191-final-parity.md`):**
    closes the last "unverified" notes in both crates.
    - Verified: the IFF resource table's deleted, replaced and mapped
      chunks (`0x41c252`, `0x41be90`); a loose UI bitmap winning over an
      archive member (`0x5ba8ea`, `0x5ba062`); the lot zoning file, read
      from the neighborhood's own folder with no master fallback;
      ANSI names on disk; and the listing order (`0x5ba5d8`).
    - Fixed: a zoning row is cut at 99 bytes and at its first NUL
      (`0x424fb9`).
    - #694's download-folder note is corrected: 1.91 erases the
      unindexed folder from the list once it goes on the registry path
      (`0x5842a5`); the net effect is as #694 described.
    - **Kept:** the IFF map entry against the chunk header (the port is
      stricter), and FAR 1a members whose two sizes differ (1.91 reads the
      first size; porting it needs `sims-vm`, `sims-audio` and
      `sims-antics` changes and a bound on inline mounts; no install
      archive has one).
    - **Residuals:** the zoning reader's `CST` fallback and language-run
      order, the lot zone callers' rules (`0x42b9e3`), and download
      folders' order, which needs the object scan inside `Assets::scan`.
  - **Batch 54 follow-ups closed:** the thumbnail shadow tile (#684); #677's
    port-authored 16-bit DGRPs (#687); the `sims-antics` `v2` files over
    2,000 lines (#693, #695–#697, but for `expand.rs`). #692 corrects
    `SPR#` 506's "later passes" to one alternative pass, still deferred.
  - **Follow-ups:** see Next and the ADRs' residuals. Among others:
    - the wall plan's definitions (#682);
    - the lot's SPR2 byte 255 (#684); #698 moved `sims-ui`'s thumbnail
      onto the sprite cache's `SPR#` reading, the global palette and
      #692's resize;
    - the day's `FAMh` record (#692);
    - the host's pause during the travel splash and exits' `StopAll`
      (#686, #688);
    - `thumbnail.rs` (2,692 lines) and `expand.rs` (2,336).
- **Done (Batch 56 — `sims-ui` `thumbnail.rs` Split, Visual Parity Pass 6, 1.91 VM & Game Cross-Crate / `sims-sim` & Audio / `sims-vm` Sweep Batches 1–3 / Game & Viewer / `sims-ui` Final / Host / Render, Sim & Core / Content & People / Formats & Render Parity Residuals, `.antics` v2.23 & v2.24, and Rustdoc Clean-Sweep Batches 1–3b, #700, #702–#719):**
  - **`sims-ui`'s `thumbnail.rs` split (#702, `6cd7d6cfa`,
    `docs/decisions/20261202-modularize-sims-ui-thumbnail.md`):** code
    movement only. 2,692 lines → a 228-line root, `catalog` (424),
    `cells` (143) and `preview` (544), with the 30 tests unchanged in
    `thumbnail/tests.rs` (411) and three files under `thumbnail/tests/`
    (247, 426 and 306). A token check finds all 185 original items again,
    and each of the 17 `pub(super)` raises is needed.
    - After #702 the workspace's `crates/` held 807,513 lines of `.rs`, and
      the only file of 2,000 lines or more was `sims-antics`'
      `v2/lower/object/expand.rs` (2,336, the one function
      `lower_object_with`).
    - **Not closed for long:** #708's choice-dialog work then took
      `sims-ui`'s `shop.rs` from 1,906 to 2,136 lines. After #719
      `crates/` hold 814,115 lines of `.rs`, and `shop.rs` is the one
      multi-function file of 2,000 lines or more.
  - **Visual Parity Pass 6 (#705, `752fdc964`,
    `docs/decisions/20261202-visual-parity-pass-6-ratchet-outliers.md`):**
    - Fixed: only a diagonal wall splits a floor tile (`0x4af4e7`,
      `0x4afae4`). A floor-255 tile without one takes the whole-tile path
      (`0x4aff8d`), whose lookup finds nothing, so it draws nothing. No
      ratchet frame has such a tile, so all 28 scenes keep their hashes
      and shares, and `ratchet.txt` is unchanged.
    - Traced, not fixed (each is upstream of `sims-render`):
      - `pet-dog-near-1` and `pet-dog-near-3` surface (96.88 % and
        96.85 %): two bands of grass whose dither rows are swapped (one row
        up or down explains 89.7 % and 89.5 % of the differing pixels).
        The clip comes from the view's redraw rect list
        (`[view+0x88]`, walked at `0x4ad1ab`), whose history survives in
        the persistent back buffer. With the two bands left out the
        surface is 99.99 % in both scenes. The handoff is to log that
        list at every walk in the capture and model the back buffer.
      - `panel-job` and `panel-house` objects (97.63 % and 97.61 %): the
        fish tank drawn in the pointer palette (`+0x620`, `0x4b9395`); the
        port's `tint_pointed` reproduces 1,244 and 1,245 of its 1,427
        pixels exactly. Left out, objects are 99.79 % and 99.75 %, and
        99.96 % in `panel-job` with the plumb bob left out too. Why the
        tank carried the pointed bit is inferred, not shown: the
        recording does not hold the pointer's path.
      - The three 08:16 cutaway scenes (people 0.77 %, 10.00 % and 9.92 %)
        are unrecorded: the shot is about 24 ticks behind the pinned tick,
        and the walk cycle is out of phase. The ADR proposes replacing
        them with frames from a recorded capture, not re-pinning the tick.
      - `near-r2-0805` people (83.98 %): every differing pixel lies on one
        standing Sim, with balanced ±1-step deltas: an animation phase a
        tick off in an unrecorded scene.
  - **VM & game 1.91 cross-crate follow-ups (#700, `2317a361e`,
    `docs/decisions/20261202-vm-and-game-191-cross-crate-followups.md`):**
    - The wall plan reads the portals' definitions
      (`plan_wall_drag_with_definitions`, `0x463564`), so Build Mode's
      preview, its price and co-op's `PlaceWall` / `RemoveWall` agree with
      the commit on a word-46 = 0 tile.
    - #682's untested paths are tested: Snap's portal place test
      (`0x455200` → `0x463314`, synthetic) and a co-op build-over sale
      (install-gated; both peers end with the same fingerprint and world
      hash).
    - Losing focus under the travel picture no longer pauses (`0x46d813`).
    - A new lot loads global 25 at 0 (`0x46ceb9` / `0x46cf37`): `HeldGame`
      now carries only free will.
    - `[` and `]` are unbound (`0x4d0ef0`); in English only `,` `<` and
      `.` `>` rotate.
    - Setting the clock always runs kind 33 (`0x46d87a`), to 00:00 and to
      the hour already shown, through the new `Input::ClockSet`.
    - Verified, no change: free will at load (only interaction trees read
      global 30) and routine 43's `+0x128`.
  - **`sims-sim` & `sims-audio` 1.91 parity residuals (#703, `c1e0a615c`,
    `docs/decisions/20261202-sim-and-audio-191-parity-residuals.md`):**
    - `sims-sim`: `Curve::parse` scans each group as the C runtime's
      `sscanf` does (`0x461423`, `0x63ed95`). Verified: `update_statistics`
      (`0x416085`) and `World::empty`'s doc. Kept: the 256-byte group
      overrun, the animator's untraced presentation state and `BoundSlot`
      provenance (a `Saved` format bump).
    - `sims-audio`: object instances are a 193-bucket hash multimap
      (`player/instances.rs`), whose growth (`0x5762c7`) reverses each
      track's order; kind 105 rebuilds it (`0x574560`); destroying a
      queued patch leaves it queued, and a voice holds one pending patch,
      not a 64-deep FIFO (`0x57fd25`); kind 1 drops stale instances on the
      running flag alone, then checks 16 running tracks and `duckpri`
      before anything else (`0x574a87`); the last event registered wins (`0x5723a1`).
      Verified: `.fsc` cell samples, the second pitch and a group's own
      volume. Kept: a patch queued on a preloaded voice and downloads'
      module order.
  - **`sims-vm` 1.91 sweep of the `unverified` markers, batches 1–3:**
    - **Primitives** (#706, `f96a3dfc2`,
      `docs/decisions/20261202-sims-vm-primitives-191-parity.md`): Notify
      and the wake look below the outermost synchronous-run mark
      (`Machine::thread_depth`, `0x474f4d`), and a Reach move callback that
      cannot be pushed lets the Reach go on (`0x474921`, `0x45cb60`).
      Distance, Direction, Reach, Grab and Drop are verified against the
      disassembly only.
    - **Core** (#711, `91a36206b`,
      `docs/decisions/20261202-sims-vm-core-191-parity.md`): every refused
      synchronous push runs the pop hook (`0x474ae5`, the person's
      last-use check) through `Machine::refuse_sync_run`, so one installed
      house whose object names an empty Load tree now opens; a resource
      map's flags choose a sprite header's byte order (`0x41d3a7`); a
      record with no scheduler word reads 0 from its padding; a `GROWN`
      type's facing is cleared (`0x4344c1`); Change Suit and a type's own
      posture table read through the string loader. Kept, because each
      would move the strict pins: the motive read rounds half to even
      where 1.91 rounds half away from zero (`0x453d88`), and a new
      object's footprint (`0x431aaf`).
    - **Batch 3** (#717, `0cb578f4c`,
      `docs/decisions/20261202-sims-vm-batch-3-191-parity.md`), 19
      markers: the house view answers signal 0xf6 before the registry,
      since the subscriber list is walked from its head (`0x407577`,
      `0x40760d`); the head slot's flag 2 comes from the constructor's
      records (`0x44678d`, `Interpreter::head_slot_flag`); a body string's
      age wraps as the C runtime's `atoi` does (`0x636029`).
    - Every strict pin stays bit-exact across the three. A fourth batch
      is in flight: 20 lines in 11 `crates/sims-vm/src` files still say
      "unverified".
  - **Game & viewer 1.91 residuals (#707, `ab81e314d`,
    `docs/decisions/20261202-game-and-viewer-191-residuals.md`):**
    - Fixed: the pick unprojects once and classifies the point against the
      view's level offset (9.300511 units, `0x4b07b3`), takes 8/3 fine off
      on level 2 only (`0x4a990a`), and reads terrain on inner tiles only.
      A flat floor upstairs is level 1, as in 1.91, and falls back to the
      ground point.
    - Verified: `/` and `?` go to the cursor tool, whose Buy tool cycles
      the slot (`0x486b9e`); the person depth doc; the viewer's rotate
      buttons are not inverted (`0x53a2c3`).
  - **`sims-ui` 1.91 final residuals (#708, `24b46524b`,
    `docs/decisions/20261202-sims-ui-191-final-residuals.md`):**
    - The choice dialogs measure their title (+5 on the width, correcting
      #698's ADR) and buttons, widen to fit, and read each dialog's own
      Cancel; the pet dialog is 300 × 300 with its view between the arrows
      (246 × 193 with a 20-pixel title line, `0x521e41`).
    - Hovered and pressed HUD labels (`0x5e3b40`) through the new
      `Controls::pointer_down`; the zodiac press area takes the box
      measure (`0x51cdb7`); language 0x13 lifts the personality labels 3
      pixels (`0x5213aa`).
    - Selection follow needs no `sims-ui` change (#716 then corrected
      this ADR's flag-8 reading).
  - **`sims-game` host follow-ups (#716, `21cc0d896`,
    `docs/decisions/20261202-sims-game-host-191-followups.md`):**
    - The host sets `pointer_down`, so a held label draws pressed; the pet
      picture is made at the dialog's view size (246 × 193); `Hud`
      keeps the language byte (US English).
    - `[lot+0x170]` counts keys down since a key was let go (`0x4d12e1`,
      `0x4d18b8`). The Live tool's Space selects the next Sim and centres
      without a click, and `n` / `N` select it in place, only when the
      count is 1 (`0x48de56`). With someone outside the household
      selected, the next Sim is nobody (`0x445677`).
    - Verified, no change: the panel follows the live selection on every
      pass (`0x4ce390`, `0x51ce79`). `q s t v` are audited, not ported.
  - **Render, sim & core 1.91 residuals (#710, `c5282e5d6`,
    `docs/decisions/20261202-render-sim-core-191-residuals.md`):**
    - `lot::view_segments` ports the wall cell's turn (`0x53bc11`):
      at rotations 1 to 3, `ASCENDING` survives only as a cell's only
      segment. The floor pass,
      `first_half_holds` and the grass read the turned record. This closes
      #705's review residual. No shipped house has a diagonal cell with
      another segment, so the ratchet does not move.
    - `Depth::unproject`, `Depth::point` and `Context::global25` docs
      match #700 and #707.
    - `Ext::{cos, sin}`: an exhaustive scan of every float with
      0 < |x| ≤ 32768 finds 19 hard inputs a sign; 18 round to libm's
      float in every form, and `sin` at `0x46199998` rounds one below the
      FPU, an angle no facing, arc tangent or direction 0–8 reaches.
  - **`sims-content` & `sims-people` 1.91 registry & zoning (#713,
    `8d0ca10e6`,
    `docs/decisions/20261202-content-and-people-191-registry-and-zoning.md`):**
    the suit registry and lazy decode are verified (`0x5a044d`);
    `rig::bone` compares bone names exactly (`0x431726`), with the new
    `Skeleton::bone` and `Clip::binds`; the lot zoning rows come through
    the string loader (`0x4702f9`): flag-led byte order, the language-run
    insert order, 0xa1 / 0xd5, and `CST` only when the `STR#` is absent.
    Every shipped zoning file reads byte-identically.
  - **`sims-formats` & `sims-render` 1.91 follow-ups (#718, `198d32400`,
    `docs/decisions/20261202-formats-and-render-191-followups.md`):**
    `ObjectTypes::parse` stops at a zero GUID (`0x43a67e`), reads versions
    1 and 4 and up, and keeps an entry that repeats both the GUID and the
    type ID; `Objects::parse` resolves a
    record's type through `SavedTypes` (a GUID's last entry decides its
    ID, `0x43a784`); `read_skeleton` accepts names that differ only in
    case; `sims-render`'s string reader falls back to `CST` only when the
    `STR#` is absent or cannot be read from the file (not when it fails
    to parse) and applies 0xa1 / 0xd5. All 849 shipped type tables
    read the same entries.
  - **`.antics` v2.23 (#704, `9c953acc4`,
    `docs/decisions/20261202-antics-v2-23-ergonomics.md`):**
    - The gated `manual_while` lint and lift write
      `loop { if c { break; } .. }` as `while !c { .. }`.
    - Seven verified names: object words `route_cost`, `outdoor_rule` and
      `snap_blocker`, Sim word `censor`, and `GenericRoutine::JoinFamily`,
      `SetPendingFootprintExtension` and `NoOp`.
    - **v50 (1,191 objects):** verdicts equal v49's in both modes, 0
      different. Loop-head breaks went from 4,351 to 1 behavioral and from
      3,489 to 1 strict. The `!(a op b)` flip is not widened: the strict
      lift must keep its bytes, and the behavioral flip already takes every
      site the verifier proves.
  - **`.antics` v2.24 (#709, `82d737f2c`,
    `docs/decisions/20261202-antics-v2-24-value-random.md`):**
    - `place = random(n)?;` and `let x = random(n)?;` lower as the
      statement draw, byte for byte. The plain `random(n)` keeps its fresh
      local, since lowering it directly would change existing sources'
      frames and motive clamping.
    - **v51 (1,191 objects):** verdicts equal v50's, 0 different.
      Statement draws went from 3,710 to 10 behavioral and from 2,775 to 3
      strict.
    - Censuses: no counted-loop sugar (the head-tested shape `for` covers
      has 12 sites a mode; a bottom-tested form would reach 228 behavioral
      and 175 strict), and at most 743 of 13,813 behavioral `!(a op b)`
      sites (5.4 %) have a `last_result` that is dead on both exits.
  - **Rustdoc clean sweep (#712, `7c86c1672`; #714, `1735b9e58`; #715,
    `79ab616ff`; #719, `937030f63`):** doc comments only, no ADR. Links
    to private items became code spans, and unresolved links now
    resolve. `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` passes,
    public and with `--document-private-items`, for 13 of the 14 crates:
    - #712: `sims-ui`, `sims-audio`, `sims-formats`, `sims-viewer` and
      `sims-antics` (also with `--no-default-features`);
    - #714: `sims-render`, `sims-sim`, `sims-core`, `sims-net` and
      `sims-cli`;
    - #715: `sims-content` and `sims-people`;
    - #719: `sims-game` (10 and 16 warnings to 0).

    `sims-vm` is the one crate left.
  - **Batch 55 follow-ups closed:** the wall plan's definitions, the
    host's pause during the travel splash, global 25 at lot load, the
    clock set to 00:00 and the `[` / `]` hotkeys (#700); `thumbnail.rs` (#702); the split floor 255
    with no diagonal (#705); picking on level 2 (#707); the pet choice
    dialog, the choice title's measure and widening, the labels' hover and
    pressed colours and language 0x13's lift (#708); the zoning reader's
    `CST` fallback and language-run order (#713); malformed curve text,
    the lot statistics and `World::empty` (#703). Within the batch, later
    PRs close earlier ones' residuals: #707 (`/` and `?`), #710 (the
    `sims-sim` doc) and #716 (selection follow) close #700's; #710 closes
    #705's review residual and #707's `Depth::unproject` doc; #711 closes
    #706's pop hook; #713 closes #706's suit registry and bone binding
    handoffs; #716 closes #707's Live tool keys and #708's host
    follow-ups but for the language; #709 adds the `random(n)?`
    draw into a place that #704 deferred (the plain value `random(n)` is
    v2.14's); #718 closes #713's R3 and R5 and part of #711's type table
    parser residual: a zero GUID ends the table, version 1 is read, and an
    entry repeating both GUID and type ID is kept, while version 0 stays
    refused, a type ID repeated with another GUID stays refused and a GUID
    repeated with another type ID is now refused.
  - **Follow-ups:** see Next and the ADRs' residuals. Among others:
    - `shop.rs` (2,136 lines) and `expand.rs` (2,336);
    - the motive read's rounding and new objects' footprints, which would
      move the strict pins (#711);
    - the redraw-region history and the pointed object, for the ratchet
      (#705);
    - the day's `FAMh` record (#692, #717);
    - `sims-ui` taking the host's language (#716) and the version-5 `SLOT`
      fields (#717);
    - the rustdoc sweep of `sims-vm`.
- **Done (Batch 57 — Workspace Modularization, the 1.91 `unverified` Sweep and Workspace Rustdoc Complete: `SLOT` Version 5 & HUD Language, `sims-ui` `shop.rs` Split, `sims-vm` Sweep Batch 4, People Split Light & Content Type-Table Check, Host Language & Pie Keys, Render Word-20 `SLOT` Guard, and Rustdoc Clean-Sweep Batch 3c, #721–#723, #725–#728):**
  - **Milestones (checked on `78727183c`):**
    - **Workspace modularization is complete** (#722). `crates/` holds
      815,838 lines of `.rs` across the 14 crates. The only file of 2,000
      lines or more is `sims-antics`' `v2/lower/object/expand.rs` (2,336,
      the one function `lower_object_with`), which stays by decision. The
      next largest is `sims-game/src/neighborhood/mod.rs` (1,993).
    - **The 1.91 `unverified` sweep is complete** (#723). `sims-vm/src`
      holds no such marker. `grep -rni unverified crates/*/src` finds 7
      lines, none of them an open parity marker:
      - 2 in `sims-antics` are lint terminology (a fix the lint has not
        verified);
      - 5 are scoped caveats: a run-time check of the audio player
        (`sims-audio/src/player.rs:195`) and float-precision bounds
        (`sims-core/src/float.rs:570,619,621`,
        `sims-sim/src/head.rs:34`).
    - **Workspace rustdoc is clean** (#726). With
      `RUSTDOCFLAGS="-D warnings"`, `cargo doc --workspace --no-deps`
      passes, both public and with `--document-private-items`.
  - **`SLOT` version 5 and the HUD's language (#721, `ec686f0f0`,
    `docs/decisions/20261202-formats-slot-v5-and-ui-hud-language.md`):**
    - `Slots::parse` reads the proximity group from version 5 (proximities,
      maximum size and the word after it), with a 54-byte stride where it
      read 34 bytes. The new `Slot::container_flags` returns that word.
    - `sims-antics` keeps in step: `encode_slot` writes the group from
      version 5, and `lift_slot`'s stride is `4 => 34, 5 | 6 => 54`. The
      lift stride is checked by inspection only.
    - No installed `SLOT` is version 5; installed versions are 4 and 6–10.
    - `Controls` gains `language` (US English by default), and the
      personality rows draw with it (`0x5213aa`).
    - Tests:
      - `slot_version_5_reads_the_proximities_maximum_size_and_container_flags`;
      - `slot_versions_offsets_and_truncations`, updated;
      - `the_panel_draws_personality_labels_in_the_controls_language`.
  - **`sims-ui`'s `shop.rs` split (#722, `df5fc9b56`,
    `docs/decisions/20261202-modularize-sims-ui-shop.md`):** code movement
    only.
    - 2,136 lines became a 139-line root plus seven private modules:
      `model` (317), `strings` (217), `state` (236), `layout` (287), `input`
      (208), `draw` (550) and `paint` (275).
    - A token check finds every original token, and all 53 string and char
      literals are byte-identical. Each of the 13 `pub(super)` raises is
      needed.
    - `sims-ui`: 321 unit and 121 integration tests pass, 1 ignored.
    - It reopens only if a module grows past about 800 lines.
  - **`sims-vm` sweep batch 4, the last (#723, `e5a41cd06`,
    `docs/decisions/20261202-sims-vm-batch-4-final-191-parity.md`):** the
    last 20 markers are resolved, each row Verified or Kept, mostly
    against the disassembly and through static sweeps that follow direct
    calls, and virtual calls only where the vtable was known. Every strict pin stays bit-exact. Two fixes:
    - **F1, definition word 20 of 0 names no `SLOT` (`0x431afb`).**
      `program/lookup.rs` `slot_chunk` serves `Program::slots`,
      `Program::containers` and `routing_slot`, and `head_slot_flag` drops
      its own check. Three installed files have such a definition beside a
      `SLOT` 0 holding two container entries (none a person). Test: `a_definition_whose_word_20_is_0_has_no_slots`.
    - **F2, a layer binds only motions whose bone the skeleton has**
      (`0x597b41..0x597bb4`, `0x597b7a`), through `Clip::binds`. Timed
      events dispatch from bound motions only. Tests:
      - `a_clip_binds_only_a_motion_whose_bone_the_skeleton_has`;
      - `only_a_bound_motions_timed_events_are_handled`;
      - `only_a_bound_motions_events_are_reached`.
    - Kept rows are listed under Follow-ups. F3 (#718's
      `Interpreter::read_types` doc) was not touched.
  - **People split light and the content type-table check (#725,
    `860e76632`,
    `docs/decisions/20261202-people-split-light-and-content-gtab-check.md`):**
    - `sims_people::lot::view::split_light` reads the cell's segment byte
      (byte 0 of an 8- or 14-byte wall cell) and calls
      `sims_render::lot::first_half_holds` (`0x4675ab`), so people and
      floors share one rule. Test:
      `a_person_on_a_lost_diagonal_tile_takes_the_second_half_at_odd_turns`.
    - `translate_types` refuses a table in which one GUID, after the
      file's `Gtab` translation, has two type IDs (`0x43a6fb`,
      `0x43a784`). Both `House::load` and the family import use it, and
      the import checks both `objt` #0 and the first `objt` in file order.
    - With the install: 849 type tables (10 in files with a `Gtab` #1) and
      every `UserData` house (597 load; none of the 51 refused is refused
      for a conflict) show no conflict.
    - Tests: `a_translation_that_names_a_guid_by_two_ids_is_refused` and
      `a_guid_table_that_names_a_guid_by_two_type_ids_is_refused` (house
      and import).
    - The ratchet does not move: no shipped house has a lost-diagonal cell.
  - **Host language and the keys an open pie takes (#727, `68b7429aa`,
    `docs/decisions/20261202-sims-game-language-and-pie-keys.md`):**
    - `Hud::draw_for_lot_at_with_selection` sets `controls.language` from
      `Hud::language`. The byte is still US English, so nothing draws
      differently. Test: `the_hud_draws_the_panel_in_its_language`.
    - #716's co-op Space and outsider cases are now tested:
      `coop_space_centres_once_its_selection_applies` and
      `space_and_n_leave_an_outsider_selected`.
    - **An open pie takes every key** (`0x5dab4b`, `0x5d6f87..0x5d6ffe`,
      `0x5da97f..0x5da99c`, `0x5eb332`, `0x5eb2de`). The lot's key down,
      character and key up handlers never run while a pie is open.
      - `pie_has_the_keyboard`: once Tab and Space have gone to the pie,
        `App::key` returns for every key, so no lot hotkey runs, nor the
        port-only Ctrl+S, Ctrl+L, Ctrl+T, Ctrl+H, F7, F8 and F9. F6 /
        Ctrl+M (the co-op lobby, decided before `App::key`) is unchanged,
        and Escape still reaches the pie.
      - `App::release_lot_key` leaves the count alone.
      - Ctrl+Shift+C does not open the cheat console; an open console
        still closes with it.
      - Test: `an_open_pie_keeps_every_other_key_from_the_lot`.
    - **The pie's Space plays no click.** `Game::cycle_next_sim` selects
      through `Game::step_next_sim` (`0x445501`), as the Live tool's Space
      does. `UI_click` plays only at `0x4cfa51` and `0x5e48ef`. Test:
      `the_pie_space_selects_the_next_sim_without_a_click`.
    - The 28 ratchet scenes are byte-identical.
  - **`sims-render`'s word-20 `SLOT` guard (#728, `9e5843626`,
    `docs/decisions/20261202-sims-render-word20-slot-and-doc-sync.md`):**
    - `container_slots` (`assets/decode.rs`), the crate's one `SLOT` chunk
      lookup, gives no slots when definition word 20 is 0 (`0x431afb`).
      Test: `a_definition_whose_word_20_is_0_has_no_container_slots`.
    - `first_half_holds`' doc now says `split_light` agrees with it on
      every cell (after #725).
    - Audit, no change: `sims-render` reads only a `SLOT` entry's kind,
      offset and height, so the version conversions do not touch it.
  - **Rustdoc clean sweep batch 3c (#726, `78727183c`):** comment lines
    only in 43 `sims-vm` files, with no ADR. `sims-vm`, the last crate,
    goes from 53 public and 78 private-item warnings to 0. One doc fix: a
    link to a method that does not exist.
  - **Batch 56 follow-ups closed:**
    - `shop.rs` (#722);
    - `sims-ui` taking the host's language: `Controls::language` (#721),
      set by the host (#727);
    - the version-5 `SLOT` fields (#717's, fixed by #721);
    - `sims-vm`'s fourth batch of markers (#723) and its rustdoc sweep
      (#726);
    - definition word 20 of 0 outside the selection (#717), in `sims-vm`
      (#723) and `sims-render` (#728);
    - `Clip::binds` in Animate Sim (#713, #718), by #723's F2;
    - `split_light`'s parity rule (#710), by #725;
    - #718's F7, a type table its `Gtab` makes name one GUID by two IDs,
      by #725;
    - #716's co-op Space and outsider tests, its pie Space click and the
      other keys an open pie takes (#727).

    Within the batch, #727 closes #721's host-language residual, and #728
    closes #723's `sims-render` word-20 gap and #725's
    `first_half_holds` doc.
  - **Follow-ups:** see Next and the ADRs' residuals. Among others:
    - `sims-vm`'s `SLOT` conversions (#721):
      - below version 10, 1.91 shifts the proximities left by 4 and scales
        the gradient by 0.0625 (`0x46e28b..0x46e2b0`);
      - below version 9, it takes the facing from the flag bits
        (`0x46e254..0x46e274`).

      `program/loading.rs` drops the version, and `route_slot` copies the
      stored proximities, so a stored 2 stays 2 where 1.91 uses 32. That
      may matter for routing. Also open:
      - the pre-version-5 defaults (1.91 uses proximities 16 and maximum
        size 0; the port uses 0 and 100);
      - `selection.rs`'s stale comment on version-5 flags.
    - `sims-formats`: `Slots::parse` refuses versions 3 and below and a
      chunk with a non-finite gradient or offset, which 1.91 reads. No
      installed `SLOT` is below version 4, and the installs were not
      scanned for non-finite geometry (#728).
    - The motive read's rounding (`0x453d88`) and new objects' footprints
      (`0x431aaf`), which would move the strict pins (#711).
    - #723's kept rows:
      - the tick budget, which 1.91 recomputes at each registration;
      - the modal pie with a message waiting;
      - the idle backlog's batching;
      - trig precision in the stop-walk and the sidestep;
      - the body's flag-8 path;
      - the pose's bones and the draw bounds' +0x109;
      - the climb's word 14 write, a person or graphic-less object in the
        head slot, and the scale matrix's readers;
      - what a removed person's last reset runs;
      - binding when the skeleton lookup fails;
      - snapshots from before the batch keeping their `bound`.
    - #727: Z and F11 with a pie open (`0x40760d(0xd8, 0)`), the pie's
      held-key repeats, and signal 0xe4's handlers, checked only for a
      direct `UI_click`. The language is US English only, and
      `JobLayout::for_language` and the other language-dependent pieces
      still take US English (#721).
    - #725:
      - the parser's refusal of an ID with two stored GUIDs;
      - `House::load`'s first `objt` against the import's `objt` #0;
      - F7's other gaps.
- **Done (Batch 58 — Rustdoc CI Gate, `SLOT` Versions 0–9, Body Scale and Layer Masking, Panel Right Presses, Terrain Gates, Star Head Slots and Buy Refusal Codes, Content Paths, the Fresh Lot's Lawn, and `.antics` v2.25, #729, #731–#742):**
  - **Rustdoc is a CI gate (#729, `1fad6dafa`; no ADR):** the `rust` job
    in `.github/workflows/ci.yml` (ubuntu-24.04 and macos-15, Rust 1.99.0)
    gains five steps after `cargo test`. Each sets `RUSTDOCFLAGS=-D
    warnings` on the step:
    - `cargo doc --locked --workspace --no-deps`, public and with
      `--document-private-items`;
    - `-p sims-antics --no-default-features`, public and private;
    - `-p sims-game -p sims-antics --bins`, because `--workspace` skips a
      binary named like its library.

    It also turns two broken `crate::output` links in `sims-game`'s
    `sound.rs` and `sound/feed.rs` into code spans (they failed only on
    Ubuntu). This keeps #726's zero-warning rustdoc from regressing.
  - **`sims-vm` converts `SLOT` entries below version 10 as 1.91 does
    (#731, `caaececa9`,
    `docs/decisions/20261203-sims-vm-slot-v10-conversion.md`):**
    `program/loading.rs` runs `as_loaded` on every entry `read_slots`
    reads, and the library's slots are the converted ones:
    - below version 5: proximities 16 and maximum size 0;
    - below version 7: gradient 0.1875;
    - below version 9: the facing from flags `0x200` → −3, `0x400` → −1,
      else −2 (`0x46e254..0x46e274`);
    - below version 10: proximities shifted left by 4 and the gradient
      × 0.0625 (`0x46e28b..0x46e2af`).

    `selection.rs`'s stale version-5 comment and the `lookup.rs` and
    `routing/slot.rs` docs are fixed. The install has 989 entries below
    version 10 (version 4: 121, 6: 679, 7: 159, of which 24 take their
    facing from flags, 8: 29, 9: 1). Test:
    `slot_entries_older_than_version_10_load_as_1_91_converts_them`. No
    pin moved; disassembly only. Closes #721's three `SLOT` residuals.
    Residuals: snapshots written before the change keep `slot_flags` made
    from stored entries, and a route in progress keeps its copy; no live
    capture checks a route through a converted entry; `sims-formats`'
    `Slot::proximity` doc still says "stored units".
  - **`sims-formats` reads `SLOT` versions 0 to 3 (#732, `364ec1c4f`,
    `docs/decisions/20261203-sims-formats-slot-legacy-versions.md`):**
    `Slots::parse` reads version 0 (12-byte entries, z a signed 16-bit
    word), 1 (14), 2 (16) and 3 (30), with no snap target (−1) below
    version 4. `sims-vm` loads such a chunk through #731's `as_loaded`.
    - The install has 1,714 `SLOT` chunks and 7,294 entries (version 4:
      51, 6: 677, 7: 71, 8: 15, 9: 1, 10: 899); none is below version 4,
      version 5 or past 10.
    - Boundaries kept, documented and tested, though 1.91 differs: versions
      past 10, the `TOLS` magic, no byte swap after a non-zero first byte,
      short chunks, and **non-finite geometry, which stays refused** (1.91
      carries NaN and infinity through; no installed chunk has one).
    - Tests in `tests/integration/slots.rs`:
      `versions_0_to_2_read_the_offset_and_kind_only`,
      `version_0_reads_z_as_a_signed_word`,
      `version_3_is_version_4_without_the_snap_target`,
      `the_header_boundaries`,
      `non_finite_geometry_is_refused_at_every_version` and
      `every_install_slot_parses_whole_with_a_zero_first_byte` (needs
      `SIMS_INSTALL`).
    - Closes #728's versions-3-and-below residual. Its non-finite residual
      is now a documented, tested boundary that still differs from 1.91.
      Residuals: the parser keeps its own
      defaults and stored units (1.91's values are `sims-vm`'s job); and
      `sims-antics`' `lift_slot` and `encode_slot` stop at version 4, so a
      version 0 to 3 chunk parses but does not lift.
  - **`sims-people` draws person word 85's body scale (#733, `fca35fe2d`,
    `docs/decisions/20261203-people-body-scale-word85.md`):** words 41 to
    999 scale the skinned body by word × 0.01 about the point it stands on
    (`0x5a0932`: applied when 0.4 < v < 10). `person.rs` gains
    `BODY_SCALE`, `body_scale`, `drawn_body_scale`, `scale_body` and
    `scale_point`; held objects follow the scaled hand through
    `Attach::scaled`, and the pose cache key keeps the scale. All 183
    installed version-10 person records have word 85 = 0, and the ratchet
    stays 28/28. Tests:
    `a_body_scale_word_applies_from_41_to_999_as_1_91_rounds_and_compares_it`,
    `a_person_is_drawn_unscaled_unless_their_word_applies_a_scale_other_than_one`,
    `a_scaled_body_grows_and_shrinks_about_the_point_it_stands_on` and
    `a_scaled_body_moves_its_attach_points_with_it`. Closes #723's "scale
    matrix's readers" row and the draw side of the legacy audit's
    `sims-sim` item 6(b). Hooks left open (`sims-sim`/`sims-vm`):
    - **sim state:** 1.91 samples the word every 10 ticks, only while
      object word 34 is 0, and keeps the last applied scale; the port reads
      the word at every draw. This needs the scale kept beside
      `sims_sim::animator::Animator` and saved with it;
    - **head measurement:** `sims_sim::head` places its anchors by the
      model matrix, 1.91 by the skin's scaled one (`0x5904d2` →
      `0x59638f`), so a scaled person's word 42 can differ.

    Other residuals: the censor's depth position (bone 1, older than this
    change), scaled screen bounds and `+0x109`, the normals of a scaled
    body, the low bits of a scaled body (1.91 scales the matrix first,
    `0x5a0e61`), readers of the skin's `+0x1c` and a node's `+0x68`
    outside the node's code, and live coverage.
  - **The Relationships card's right press centres the view (#734,
    `b879977f6`,
    `docs/decisions/20261203-relationships-dblclick-center-camera.md`):**
    the trigger is a **right press** (`WM_RBUTTONDOWN`, event kind 8 →
    `+0xe8` → `0x528bbf`), **not a double-click** as #583 recorded; the
    ADR's file name keeps "dblclick". The card finds the first person of
    its type on the lot (`0x4e9608`) and centres with `0x434ced(1)`.
    `Command::CentreOnRelation`, `Hud::right_press` and
    `Game::right_press` carry it, refused when the card is not live; in
    co-op it moves only the local view. Tests:
    `a_right_press_on_an_on_lot_card_centres_the_view_and_an_off_lot_one_does_nothing`,
    `a_right_press_on_a_card_is_refused_when_the_card_is_not_live`,
    `a_right_press_on_a_card_in_co_op_moves_only_the_local_view` and
    `host_right_press_on_a_relationships_card_centres_and_starts_no_drag`.
    It amends #583's ADR. Its two residuals (other right presses on the
    panel, and a sliding balloon's hit test) were closed by #741.
  - **`sims-render` ports the terrain-preparation gates (#735,
    `acc6db505`,
    `docs/decisions/20261203-sims-render-terrain-prep-gates.md`):**
    - the `Blue` preset's rim (`+0x8d`, set only by the `Blue` setter
      `0x49e323` at `0x49e379`) draws its
      rim tiles in color 0 (`0x49cf26..0x49cf6d`);
    - a build tool's highlight (`+0x37c`, from the map at `[0x6e5810]`)
      draws the tile in a highlight color with no blades, and outranks the
      rim;
    - API: `TerrainFlags`, `Grass::with_flags`, `Grass::forced`,
      `Grass::palette` and `highlight_palette_of`; `bands.rs` and
      `floors.rs` use `Grass::packed_palette(view)`;
    - `fEnableSpriteGrass` (`+0x81`) is unreachable in 1.91 (only the
      constructor writes it, `0x49c1e0`), and its −97 compares the grass
      value (`+0x368`), not the terrain height.

    Seven tests, from
    `the_blue_presets_rim_tiles_take_color_0_and_the_others_do_not` to
    `a_flagged_grass_tile_draws_in_its_highlight_color`; 264 + 31 pass and
    the ratchet stays 28/28 hash-exact. Residuals: **the scene's
    highlight caller hook** (the scene still builds `Grass::with_detail`
    at `cache.rs:858`, `scene/entry.rs:171` and `scene/painting.rs:100`;
    wiring the tool flags needs a scene input and a `GrassKey` field); no
    ratchet scene shows the `Blue` rim; outer tiles' stale corners (never
    drawn).
  - **`sims-vm`: the star's head slot needs record 2's flag 2, and the
    calendar arithmetic (#736, `f1fc92924`,
    `docs/decisions/20261203-sims-vm-star-head-slot-flag-and-calendar.md`):**
    - `placement/stars.rs` `mark_star`, with `head_slot_flag` moved there.
      The refresh (`0x447094..0x4470a8`) and arrival
      (`0x447c00..0x447c14`) paths lose the star without the flag, and
      deselection (`0x446d98..0x446dac`) keeps it available; fame below 10
      at `0x447228..0x447239`.
    - `daily::day_number` (`0x473574`, 30-day months from 1900) and
      `minutes_since_made` (`0x43520d`; a negative minute difference
      borrows an hour, a negative hour difference a day); `update_comeandsee` (the
      come-and-see pass `0x40726a`) tests `== 0` where it compared five
      words. They differ only for day 0, an aliased day 31, unnormalized
      words and a 32-bit wrap, which no install lot reaches.
    - Tests: `a_star_goes_onto_a_head_only_when_record_2_has_flag_2`,
      `a_refresh_below_fame_10_lets_the_date_indicator_go_only_with_flag_2`,
      `a_person_gets_a_record_for_each_container_entry_and_five_of_its_own`,
      `a_day_number_counts_30_day_months_from_1900`,
      `the_minutes_since_made_borrow_once_and_alias_like_the_original` and
      `the_come_and_see_pass_takes_day_31_as_the_next_months_first`.
    - Closes the legacy audit's `sims-sim` item 13 and `sims-vm` item 2's
      bit-2 note. Residuals: `head_slot`/`put_in_head` still `Unsupported`
      (closed by #740); a null record 2 (`0x446d6c`), where the port
      returns early; no install lot reaches the new branches.
  - **`.antics` v2.25 (#737, `e71e5bbf1`,
    `docs/decisions/20261202-antics-v2-25-for-loop-inversion.md`):**
    `lower_range_for` bottom-tests literal ranges that run at least once
    (`ContinueStep::Bottom`), except where the head-tested form does not
    fit `i16`, the loop is `cancel_on_abort`, the tree's layout is kept,
    or a `raw { }` block continues it or branches by node number; `#[temp(k)] for` counters index scopes
    directly; a new gated lint `manual_range_loop` (`lint/range_loop.rs`);
    lifter passes `range_loops`, `range_loops_behavioral` and
    `final_else_ifs`. It replaces #724's rejected proposal. The v52-opt2
    relift of 1,191/1,191 objects keeps v51's verdicts (0 different, 0
    new `raw { }`); gated findings 893 → 868 (behavioral) and 972 → 969
    (strict); `collapsible_else_if` 25 → 0 and 3 → 0; literal `for` 129 /
    64 and `#[temp] for` 73 / 46; `inc_lt`/`dec_gt` 1,921 → 1,719 and
    1,444 → 1,334; dry-run fixes 232 → 24 and 700 → 595. The open pack is
    65/65 SHA-identical; 156 tests. Later: non-literal bounds, frame
    placement for pinned counters, temp counters a callee reads after the
    loop, and a saved `self` through a `local[k]` alias.
  - **`sims-people` masks layers as 1.91's skin does; the portrait light is
    verified (#738, `1bbcb3883`,
    `docs/decisions/20261203-sims-people-layer-masking-and-portrait-light.md`):**
    `animation.rs` gains `Mask`, `Playback`, `UNCLAIMED` (−10000),
    `WITHHELD`, `order`, `bone_priorities` and `Clip::apply_masked`: the
    stable sort (`0x5991fd`), claims (`0x597c1d`), the update gates
    (`0x597c4c`) and the blend marker (`0x595947`). `Player::pose` orders
    the layers, and the pose cache key gains the priorities. The portrait
    light (`0x4e7b24..0x4e7bb0`, turned π/9) is exact given a white
    material (`caf_preview.rs` `PORTRAIT_AMBIENT`); nothing changes.
    Ratchet 28/28. Six tests, among them
    `a_claiming_layer_masks_the_layers_below_it` and
    `the_portrait_light_cannot_move_a_pixel_under_full_ambient`. Kept:
    `Player::pose` starts from rest. Closes the legacy audit's `sims-sim`
    item 5 on the draw side and item 17. Residuals:
    **`sims_sim::animator::Layer` lacks the claim and policy fields**
    (`+0x58`, `+0x78`, `+0x7c`; waits for the fade branches of
    `0x592878`/`0x586c9f`), and bones held across poses (`HeldPose`
    covers them only after a load).
  - **`sims-content` splits search paths at `;` (#739, `7b141709d`,
    `docs/decisions/20261203-sims-content-paths-and-name-map-parity.md`):**
    `search_paths.rs` splits a path list at `;` as `0x5c2f41`/`0x5c3136`
    do, and a numbered catalog `0x5c1f62` cannot open is skipped; the
    skeleton and animation name maps already matched
    (`0x5a1ded..0x5a1ef4`). Unit tests plus eight in
    `tests/integration/cc_resilience.rs`. Closes the legacy audit's
    `sims-sim` item 19. Residuals: `0x5c2f41`'s callers outside the
    crate; an empty avatar list; when the texture cache reads a new
    entry; **`Animations::load` does not split at `;` and refuses a clip
    defined twice at one rank** (1.91 keeps the first it reads), and
    dedups `.bcf` catalogs by file name, not knowing numbered names; the
    two open branches of `0x5c22f0`; a listed but unreadable numbered
    twin; and the ID-only path of `0x5c1f62`. The install has no `;`
    folder, one-rank duplicate or numbered catalog; the callers outside
    the crate were not checked.
  - **`sims-vm`: Buy Mode refusal codes, slot order and the bypass flag;
    indicators into record 2 (#740, `298e555ab`,
    `docs/decisions/20261203-sims-vm-buy-permissions-and-head-slot.md`):**
    - `buy/rules.rs` `pick_up_check` (`0x4352e8`) and `delete_check`
      (`0x435440`), with `BuyRefusal::code`: 0x25 (word 43 bit `0x02`
      clear), 0x26 (word 62 above 0, or word 8 bit `0x20`), 0x27 (the
      ground tile's flag `0x20`). Children are asked from the last record
      down to record 1, never record 0. Delete's own refusals set no code
      (`Uncoded`). The bypass flag `0x6e4ad4` is the existing
      `move_objects`, off by default and never set in lockstep. The UI
      still calls the `bool` wrappers.
    - Kept divergences under the bypass flag: the port's reserved guard
      (persons, indicators, cursors, the come-and-see object and
      controllers stay refused) and the occupied delete (a part with
      occupied slots stays refused, because `buy_sell` records no children
      for Undo). (#808, Batch 63, closed the occupied delete: `CanDelete`
      takes the bypass's early return `0x43544c` and the sale keeps its
      slot tree; the reserved guard and the Build tools' own checks
      remain.)
    - `head_slot` reads record 2 by its fixed place; `put_in_head` checks
      the border, then the flag; `move_indicators` goes through it, so all
      five marker paths share one implementation. Off the border, an
      object with no record 2 still fails loudly; on a border tile the
      path skips first, as 1.91 does.
    - Tests: `pickup_refusals_carry_one_point_nine_one_codes`,
      `children_are_asked_last_slot_first_and_slot_zero_never`,
      `bypass_flag_is_off_by_default_and_passes_pickup_at_once`,
      `the_selected_sims_record_two_takes_the_marker_only_with_flag_two`,
      `the_date_indicator_goes_onto_a_date_only_when_its_record_2_has_flag_2`,
      `a_date_indicator_on_the_date_leaves_before_its_record_2_flag_is_asked`
      and `selecting_a_sim_without_record_2_faults_only_off_the_border`.
    - Closes the legacy audit's `sims-sim` item 12 and #736's
      `Unsupported`.
  - **Help balloons take no press; the panel takes right presses (#741,
    `076ee78bc`,
    `docs/decisions/20261203-ui-balloon-slide-hit-and-panel-right-press.md`):**
    - A press on a help balloon is not the panel's (`0x5dd85f`/`0x5dd89e`):
      a left press goes on to the lot, which shuts the balloon and plays
      the whoosh; a right press is the host's, which can start the camera
      drag. The panel is hit ahead of the balloons (`hud::press_covers`,
      `Hud::takes_press`). A sliding
      balloon's hit rectangle needs no change (verified).
    - Right presses (`0x525be1`): on a portrait, `Command::ToggleFollow`
      (`0x5e4bd6` → `0x1b` → `0x51c4c3`); on an action icon, a cancel
      (`0x4cb406`); on a Relationships card, #734's centring; elsewhere on the panel (the camera strip, status band
      and catalogs included) the press is taken and does nothing, with no
      drag. `Game::double_click` only selects a word in a text field.
    - **It amends #556's ADR, Decision 2:** the portrait's follow toggle is
      a right press in 1.91, not a double-click. It also amends
      `20261121-live-subpanels-and-help-balloons.md`: a balloon absorbs no
      direct press.
    - Six tests, among them
      `a_balloon_takes_no_press_and_the_panel_takes_right_presses` and
      `enter_and_a_portrait_right_press_toggle_the_follow_and_scrolling_ends_it`.
      The ratchet's 28 scenes are byte-identical. Closes #734's two
      residuals.
    - Residuals: hover over a balloon; right presses on dialogs
      (non-modal, or with a modal up); the Buy and Build catalogs assume
      the base `+0xe8`; the enabled check (`+0x168`); and `sims-viewer`'s
      own `hud::on_balloon` exemption.
  - **`sims-sim` generates a fresh lot's lawn (#742, `78cd998de`,
    `docs/decisions/20261203-sims-sim-fresh-lot-grass-generator.md`):**
    `World::generate_grass(seed)` and `DEFAULT_GRASS_SEED` (`0x1de48a`)
    port `0x47b55c`: a grid pass (`0x47bc66`), four refining passes
    (`0x47bcce`) and the copy into the target grass (`0x431599`). It draws
    from a local `GameRng`, as 1.91 saves and restores its random word, so
    no stream moves. With the install, 15 houses save both grass arrays
    equal to the default lawn and 5 more their target grass, the same in
    all 9 user-data directories. Closes the legacy audit's `sims-sim` item
    20. Residuals: nothing calls it yet (the resize `0x4778fc`, from
    `0x415e36` and `0x477867`, is not ported); the resize's shrink path
    `0x477940..0x477c03` and the rest of the resize; the loader's
    pre-version-`0x11` path, unreachable while houses older than 53 are
    refused.
  - **The legacy mining audit** (`docs/legacy-mining-audit.md`) is
    refreshed for #733, #735, #736, #738, #739, #740 and #742, with each
    partial remainder kept.
- **Done (Batch 59 — Built-in Materials and the Skinning Order, Balloon Hover and Dismiss-Box Right Presses, Build-Tool Classes and Pointer Bits, the Object Cache Key, Dialog Faces and Empty Preview Zooms, the Go Here Marker and the Sting, Relationship Strips and the Smooth-Zoom Design, `sims-app`'s Last Verdicts, the Interface Sound Audit, and `.antics` v2.26–v2.27, #743, #745–#755):**
  - **`sims-people`: built-in materials carry their ambient and draw white
    on people; bone wiggle is inert; the skinning order is pinned (#743,
    `fcf789f03`,
    `docs/decisions/20261203-sims-people-materials-wiggle-and-skinning.md`):**
    - **Materials (`0x5d41db`):** new `Material` (`Material::WHITE`,
      `diffuse_rgba`) and `builtin_material` carry the whole 0x50-byte
      record of the 15 case-sensitive names: diffuse, ambient, zero
      specular and emissive, power 5. Twelve names set the ambient equal
      to the diffuse; three do not (`0x6d6454`, `0x6d644c`, `0x6d6444`).
      `builtin_material_rgba` keeps its signature and values. The
      person-model build `0x58a178` ends (`0x58d75e..0x58d776`) in
      `0x5a1a8f`, which, untinted, resets every mesh material to diffuse
      and ambient 1 (`0x5a1abb..0x5a1bdb`), so a built-in colour never
      reaches a person's pixels. `Body::load_lenient` now draws a built-in
      material white, which shows only on the `0x5d1486` missing-bitmap
      fallback (it drew its diffuse before; that colour part of
      `20261130-people-render-world-person-outfits` is superseded). The
      install's meshes name one built-in material (`0x6d6468`), white
      either way.
    - **Bone wiggle (`0x595d9c`, `0x595de8`):** each bone's noise object
      draws 32 CRT `rand` values (48 when its scale is not 1), which
      `sims-vm`'s `Draws::skeleton` already models; nothing poses, skins
      or draws with the noise. Nothing to port; `rig.rs` documents it.
    - **Skinning order (`0x599bf2` → `0x59a020`, `0x59a4e9`):** every
      vertex is transformed, then each blend in list order (`w ≤ 0`
      skips, `w ≥ 0x8000` copies, otherwise
      `((32768 − w)·a + w·b)·(1/32768)` and a normalize). The port's
      order is 1.91's for every mesh its readers accept.
    - Tests: `the_builtin_materials_are_the_originals_table`,
      `a_bones_wiggle_moves_nothing`, `blends_mix_the_transformed_vertices`,
      `the_end_weights_keep_or_replace` and
      `an_interior_blend_stays_near_the_originals_arithmetic` (the port's
      lerp within `4·ε·max(|a|, |b|)` of a single-precision oracle). The
      ratchet is unchanged. 1.91's exact blend at single precision was
      tried and failed four scenes (two on the frame hash, two lower
      people shares: 99.57% → 99.43% and 83.98% → 83.96%), so the port
      keeps its lerp.
    - Closes the ambient #670 deferred, the legacy audit's `sims-sim`
      item 18 and `sims-content` item 4, and the skinning-order test of
      `sims-render` item 5(c). Residuals: the blend arithmetic and the
      3,310 non-unit install normals (1.91 keeps them, the port
      normalizes); `0x58a178`'s two early exits (bit 8, `0x58a1e7`, and
      "nothing changed", `0x58a333`), which skip the reset to white; and
      the strict loader `Body::load` (previews, people viewer), which
      still reads a built-in name as a bitmap file.
  - **A help balloon is the lot's for the pointer; catalogs and dialogs
    take right presses as 1.91's windows do (#745, `ee5a36e37`,
    `docs/decisions/20261203-ui-balloon-hover-and-catalog-right-press.md`):**
    - The RTTI names of four vtables are recorded (`0x66bc84`
      `cWinLivePopup`, `0x66ad44` `cWinCPanel`, `0x66c618` `cWinPeople`,
      `0x66a334` `cWinCamPanel`).
    - **Balloons:** every pointer slot of the balloon is the base
      window's, which hands the event to its parent, the lot view
      (`+0xfc` `0x5dd948` → `0x4d2044`). `hud::covers` and `Hud::covers`
      no longer count a balloon; `hud::press_covers` and `Hud::takes_press`
      are removed. So a move, press or left release over a balloon above
      the lot is the lot's (hover, the Buy cursor, Build hover, the
      cutaway), and a button under a balloon is hovered.
    - **Right presses:** the Buy and Build catalogs, Options and the
      dispose popup climb to `cWinCPanel`'s `0x525be1` (taken), the popup
      cards are mouse-transparent, and a modal (DoModal `0x5dab4b`, parent
      the root) lets nothing reach the lot: all verified, no change. A
      non-modal dialog (`0x4f6c0e`, on the lot view) differs: its dismiss
      box (`cTSWinBtn`, `0x5e4bd6`) takes the right press, posting a
      `0x1b` its listener ignores, so `Hud::right_press` returns
      `Command::Refused { error: false }` there (no drag, no timer
      change); the rest of the dialog still drags.
    - **`sims-viewer`:** its left press routes through a testable
      `Hud::left_press` (`LeftPress::Panel` or `LeftPress::Lot`); a press
      on a balloon over the lot is the lot's and shuts it.
    - Tests: `a_balloon_takes_no_press_and_the_panel_takes_right_presses`,
      `a_press_on_a_help_balloon_reaches_the_lot`,
      `a_non_modal_dialogs_dismiss_box_takes_a_right_press_and_the_rest_of_it_is_the_lots`,
      `host_right_press_on_the_catalogs_and_a_dismiss_box_starts_no_drag`
      and `a_balloon_over_the_lot_is_the_lots_and_a_dialog_takes_every_press`.
      The ratchet is byte-identical; FORMAT 18, PROTOCOL 12.
    - Closes #741's balloon hover, dialog and catalog `+0xe8` and
      `sims-viewer` residuals. Residuals: a dialog shown between draws
      (laid out at its first draw, but for a non-modal dialog replacing
      one on screen; #749 then took the one under a closed modal); a
      disabled button's `0x1b` (the port's portraits and dismiss box are
      always enabled, as 1.91 leaves them); and the lot view's one-event
      tool and controller reset on entering a balloon.
  - **`.antics` v2.26: gated-lint cleanup, saved `self` through a
    numbered alias, `SLOT` versions 0–3 (#746, `0b22d43d4`,
    `docs/decisions/20261203-antics-v2-26-lint-cleanup-and-slot-v0-3.md`):**
    - The lifter spells the raw `local[N]` blocks `manual_raw_has_builtin`
      proves through the lint's new `LintMode::RawLocalBlocks`
      (`raw_local_blocks`, up to `POLISH_RAW_LOCAL_PASSES` = 8 passes),
      and names each BCON entry nothing reads `_eN`
      (`unread_bcon_entries`). `unused_decl` no longer judges the BCON
      entries of an object linked to a semi-global library, itself or
      through a template, nor of one built from another module's
      template: 8 semi-global libraries read their objects' private
      tables (4096 to 4098) by number.
    - The compiler's saved-`self` fact is cleared by every write of its
      frame word under any spelling (`local[N]`, `&mut` builders, raw
      blocks by their parsed `.air`), and a fact set inside a nested body
      ends with its statement.
    - `lift_slot` and `encode_slot` take `SLOT` versions 0 to 3;
      `SlotChunk::dropped` keeps version 2's extra word.
    - v53 relift (1,191 objects): verdicts unchanged (behavioral 1153 /
      6393 / 18659 / 1, strict 4807 / 2739 / 18659 / 1, 0 different); raw
      blocks 2687 → 2671 and 13190 → 12896; gated findings 868 → 8 and
      969 → 7; `_eN` entries 833 and 693. The open pack builds 65/65 files
      SHA-identical; `test` 156 passed.
    - Closes #737's saved-`self` alias gap and #732's lift residual.
      Later (taken by #752): the four small gated rules, and global trees
      reading tables by number.
  - **`sims-vm` classifies what the object tool holds as 1.91 does; the
    Hand Tool's pointer bits are pinned (#747, `d79ed1af1`,
    `docs/decisions/20261203-sims-vm-build-classification-and-hover-flags.md`):**
    - New `buy/tool.rs`: `ToolClass` (`armed`, `with_word_96`,
      `picked_up`, `sell_refund`), `CatalogSource` and `PointerBits`.
      `Interpreter::arm_class`, `pick_up_class`, `build_list_of` and
      `buy_start_from` (with `Lot::buy_start_from`) are new; `buy_start`
      calls them with `CatalogSource::Buy`, so every caller and the co-op
      wire behave as before.
    - **Arming (`0x4878f3`):** a build-list object (lists filled once by
      `0x485870`: room word 0, build type 1 to 7) takes mode `3 + list`
      and always repeats (`+0x76`, read at `0x486806..0x48684c`); a Buy
      catalog row takes mode 2 and repeats only by word 96 outside the
      tutorial. Pickup (`0x487ae6`) gives the classes `sell_refund_mode`
      already had. The master rule (`0x43ae0a`) was already ported.
    - **Pointer bits (`0x486d95`, `0x4320da`):** bit 0 is the pointed
      light; bit 4 marks the wall object of the door/window drag, which
      runs with Control held (`0x485a43`) in modes 3 and 4.
    - Tests (`tool_classes`): arming, word 96, pickup, all 32 pointer-bit
      values, and classification by synthetic definitions' lists.
    - Closes the legacy audit's `sims-sim` items 14 and 15 as far as
      `sims-vm` goes. Residuals: `0x487241`'s door and window screen
      offsets (the interface's held-object drawing); the door/window drag
      (`+0x79`) and its bit 4; an index past every list (unreachable by
      GUID; `0x487ab6` bounds by length only); and a GUID registered more
      than once.
  - **`sims-content`: the object cache keys files by name; a clip read
    twice keeps its first; clip paths split at `;` (#748, `4b3460f9c`,
    `docs/decisions/20261203-sims-content-resource-key-and-anim-clips.md`):**
    - **Cache key (`0x411b1b` → `0x41211a`):** the name after the last
      separator, 31 bytes (`0x46f748`), in the code page's bytes,
      compared A–Z case-insensitively (`0x46f874`). A second file whose
      key is held adds nothing; a file that registers nothing is not held;
      `a.b.iff` and `.iff` register nothing (`0x46aff9`); a semi-global
      link is the held file of key `GameData/Global/<name>` (`0x43bc68`);
      `Global.iff` is held for the run (`0x43b59f`).
    - **Clips:** download folders split at `;` (`0x5835ed`, `0x5c2f41`);
      a clip defined twice in one file, or twice at equal rank across
      files, keeps the one read first (`0x59ed2c`), in registry read
      order; of two `.bcf` files of one name, the first folder's is read
      (`0x5c11d6`).
    - Install scan: 1,197 IFF files share no key; 5,289 definitions; all
      22 semi-global links unchanged; 7,950 clips, none tied at equal
      rank. Test: `the_installed_files_each_open_as_themselves`. The
      ratchet is byte-identical.
    - Closes the legacy audit's `sims-sim` item 16 and #739's clip-path
      and one-rank residuals. Residuals: `import_wardrobe`'s download
      providers ignore the cache; the port scans `GameData/Global` for
      definitions; `0x43ba52`'s OBJD `+0x20` filter; `<name>.iff.iff`;
      a folder on both library lists; equal-rank ties in the index pass
      and among samples; `Assets` does not split at `;`; and `sims-vm`'s
      `splice_character_catalog` bypasses the cache.
  - **`sims-game`: Build Mode arms build-list objects from their list;
    the hover's bit 4 is Control's; a dialog under a closed modal is hit
    at once (#749, `4cd62f9ab`,
    `docs/decisions/20261203-sims-game-build-repeat-hover-key-and-modal-reopen.md`):**
    - `Game::catalog_source` (Build in Build Mode, else Buy) feeds
      `Lot::buy_start_from` at `hover_buy` and `commit_buy`'s re-arm, so
      a build-list object chosen in Build Mode repeats after placement;
      chosen from the Buy catalog it does not.
    - `Game::pointed`'s doc names Control (`0x485a43`), not Shift, for
      bit 4, and says the mark lands on the wall object; no hover code
      changes.
    - `Hud::reshow_covered_message` lays a non-modal dialog uncovered by
      a closing UI modal out at once at `dialog_view_size` (now recorded
      by the HUD's own modals too); a new dialog not laid out at once
      drops the old layout, so a modal takes no press before it is drawn.
    - Tests:
      `a_build_list_object_repeats_after_placement_from_build_mode_but_not_from_buy_mode`
      (a clean-room build-list definition staged into the open pack
      through the new `Game::open_staged_open_pack`),
      `modifier_keys_do_not_change_the_buy_tools_pointed_object`,
      `a_non_modal_dialog_under_a_closed_modal_is_hit_before_the_next_draw`
      and
      `a_modal_dialog_replacing_a_laid_out_non_modal_one_takes_no_press_before_it_is_drawn`.
      The ratchet is byte-identical.
    - Closes #747's Build Mode and hover-doc caller hooks and #745's
      "dialog shown between draws" for that case. Residuals: co-op
      build-list arming (proposed then as the source on the wire, a
      `PROTOCOL_VERSION` bump; since #816, Batch 64, co-op refuses a
      Build list object as it is chosen, and support would allow
      `BuyObject` in Build Mode or add a Build edit, with a bump only if
      that choice needs one); the dialog keys before the first draw; and
      the door/window drag (closed in `sims-vm` by #797 and wired by
      #802).
  - **`sims-ui`: a person's dialog icon is its face or nothing; an empty
    preview zoom is taken (#750, `55fb1af68`,
    `docs/decisions/20261203-sims-ui-preview-zoom-and-dialog-icon-residuals.md`):**
    - **Person icons (`0x436399..0x436403`):** a person type (`0x4575d2`)
      takes its face from the interface's person table (`0x4e9753`,
      `0x4e92a8`) at 45×45, or no icon; it never reaches the object
      picture. `in_portrait_table` lists every registered type-2
      definition; `resolve_person_portrait` reads `Faces`, then `BMP_`
      2002 only (2001 and 2000 dropped; no install person needs them).
      Icon mode 2 takes the same path.
    - **Preview zoom (`0x4384c8`):** a forced zoom outside `1..=3` finds no
      view (`0x407847`) and draws nothing, as before, now tested. In the
      auto fit an empty zoom keeps `0x4387a1`'s wrapping rectangle, so any
      slot of at least 7×7 takes it and draws nothing:
      `thumbnail::Rendered` (`Picture`, `Empty`, `Oversized`) is public,
      the dialog picture shows its navy fill alone, and the sell popup
      falls back to the catalog icon only when no preview was read
      (`Thumbnails::has_balloon_pictures`).
    - The `rel` icon (`0x4e94a4` → `0x4e8c5d`) is recorded as the
      boundary: it needs the people renderer.
    - Tests:
      `a_persons_dialog_icon_is_its_portrait_or_none_never_a_picture`,
      `a_forced_zoom_outside_one_to_three_draws_nothing`,
      `an_empty_zoom_fits_and_leaves_the_slot_blank`,
      `a_zoom_with_no_view_or_no_sprites_draws_nothing`,
      `a_read_preview_keeps_an_empty_near_zoom_so_the_slot_stays_blank`
      and
      `a_sell_popups_empty_preview_stays_blank_and_only_no_preview_falls_back`.
      The ratchet is byte-identical.
    - Closes #674's person-fallback and empty-near-view residuals, and
      with them the legacy audit's `sims-render` items 3 and 4.
      Residuals: rendered faces for a person with no `BMP_` 2002 (4 of 426
      install persons) or `rel` subject with no 2003 (8 of 426); the sell
      popup's graphic (`0x50cd37` uses the dialog preview; `sims-game`
      fills only graphic 0); the exact linked definition; a view with an
      odd zoom field; a made character's own file.
  - **`sims-vm`: the floor's Go Here marker, and person word 1's middle
    kind plays its sound (#751, `941892a52`,
    `docs/decisions/20261203-sims-vm-go-here-and-floating-text-audit.md`):**
    - **Go Here (`0x48cbec`):** new `go_here.rs`:
      `Interpreter::place_floor_marker` (with `Lot::place_floor_marker`
      and `FloorClick`) makes marker type `0x7c4` (`FLOOR_MARKER`),
      searches as the selected person (`0x4347f0`, start room only,
      occupied and `0x20` tiles allowed, else the tile's middle), refuses
      on house 99's grass below 10 (read with the view's rotation applied
      twice, a kept 1.91 quirk), runs the place test and puts it.
      `remove_floor_marker` removes only an object of type `0x7c4`; both
      wrappers add the removal to `Lot::take_removed` and return its
      sounds. After the listing: an empty one or a menu closed with no
      pick removes the marker; a pick keeps it; a press outside the menu
      leaves it on the lot (a kept quirk).
    - **Floating text (`0x4a69aa`):** person word 1 from −20000 up to
      −10000 no longer fails the tick: it plays the sting sound for the
      person (`0x4a6a30..0x4a6a5b`) and emits `UiEffectEvent::Overhead`.
    - Tests: `tests/interpreter/go_here.rs` (9 tests) and
      `person_word_1_plays_the_sting_for_its_middle_kind` (all seven value
      classes). Strict pins unchanged.
    - Closes the legacy audit's `sims-sim` items 4 and 9 and the
      `sims-vm` side of `sims-content` item 8. Caller hooks left open:
      the `sims-game` live-mode press (turn the point, place, list, and
      remove or keep the marker; recordings and co-op need a new protocol
      message); and `sims-ui`'s `Overhead::of`, which returns None from
      −20000 to −10001 and needs the third style (`−10000 − v`, ink
      `(0xff, 0xcb, 0x17)` on black). Residuals: the scenario pins listing
      the floor marker as unported (`scenario3.rs:235`,
      `scenario3b.rs:207`, `:223`) wait for that hook; the debug menus.
  - **`.antics` v2.27: zero machine-applicable lint fixes in the lift
    (#752, `2afec14e4`,
    `docs/decisions/20261203-antics-v2-27-zero-dry-run-fixes.md`):**
    `final_gated_fixes`, a last byte-verified sweep after `final_else_ifs`
    (budget `POLISH_FINAL_GATED_BUILDS`), applies
    `collapsible_guard_chain` and `prefer_if_let` through the new
    `LintMode::LateGated`, `separate_let_init` (marked applicable for this
    step only, since the build checks it), and re-runs `match_spellings`
    on the formatted text for `collapsible_if_chain`. v54 relift: gated
    findings 8 → 0 and 7 → 0, dry-run fixes 6 → 0 and 5 → 0, 5 files per
    mode changed, verdicts identical; the open pack is SHA-identical to
    v53. `v2_27_pack_bcon_by_number.rs` pins that an `extern mod` module
    or a raw `bcon[N]` read in the lint set quiets `unused_decl` on every
    object. Later: raw numeric calls to a pack's custom global library
    (121 behavioral and 501 strict v54 files make raw global calls; 22
    hold `_eN` entries), and lint sets across invocations.
  - **`sims-people`: skinning runs at single precision; relationship faces
    built at run time; the smooth-zoom and high-DPI design (#753,
    `e6ca53dde`,
    `docs/decisions/20261203-sims-people-rel-portrait-fpu-and-render-zoom.md`):**
    - **FPU word:** no `fldcw` sits in the skinning code; the transform's
      x87 kernels load single precision under their own word
      (`0x665000`, `0x665020`), and the game installs
      `((old & 0xfcff) | 0x3f) & 0xf3ff` (`0x4fad5c`, inline at
      `0x4eedc7..0x4eedf5`), `0x007f` from the Windows default, and keeps
      it. Skinning is plain `f32`; the legacy `0x037f` default is not what
      1.91 runs. `the_originals_blend_formula_is_plain_f32_at_single_precision`
      pins the word arithmetic and 567 sampled inputs. This supersedes
      #743's guess; the blend gap points at `0x5a8260`'s kernels or the
      steps after skinning.
    - **Relationship strips (`0x4e94a4`, `0x4e8c5d` flag 8,
      `0x4e7448`):** new `lot/portrait.rs`:
      `People::render_relationship_strip(world, guid)` draws the 200×40
      five-face strip from the first person of the type in registry order
      (`relationship_sitter`, `0x4e9608`), or off the lot from the type's
      default outfit (standing in for `0x4e9652`'s temporary person);
      `REL_ICON_FACE` is frame 2. The install test matches the saved
      `BMP_` 2003 strips of the fixture's three types to at most 1 pixel
      in 8,000.
    - **Smooth zoom and high-DPI (design only):** the legacy renderer's
      camera, `sprite_zoom` thresholds (0.375, 0.75), sprites, floors,
      walls and GPU composition are written down. Decision: the
      simulation and the exact canvas keep the three authored zooms; a
      client scale `s` picks the authored zoom by those thresholds and
      presents the canvas scaled by `f = s / native`; the interface and
      lot become two canvases (interface by `dpi`, lot by `f · dpi`);
      integer factors stay nearest-neighbour; lot canvases over 4096 are
      tiled; picking inverts both maps; nothing is shared or saved.
    - Closes the legacy audit's `sims-content` item 11 and `sims-render`
      item 2, and advances `sims-vm` item 3. Residuals: the blend
      arithmetic; the relationship-icon hook in `sims-game` (slot-2 dirty
      event, the order slot → file → build, `sims-vm`'s temporary person
      and its random draws, the `BMP_` 2003 file write, 5-5-5 displays);
      smooth zoom is not built.
  - **`sims-app`'s last PORT verdicts are superseded; the tutorial marker
    and the dialog timer are closed; the anchored dialog's anchor is
    specified (#754, `c5ef45829`,
    `docs/decisions/20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md`;
    docs only):**
    - `owned_worker.rs` (superseded by `Game::advance`, `LotCache` and
      `autosave_worker`) and `bin/inspector.rs` (by `sims-cli`,
      `sims-antics` and the viewers) become SUPERSEDED in
      `docs/salvage-audit.md`, whose App section has no PORT verdict left.
    - The tutorial marker (#516, `0x5de13f`) is re-read piece by piece:
      position, hide, animation store, step and targets match. Two
      residuals: the cell is a whole 167 ms (`0x5e9aef`), not 166.667, so
      `FRAME_US` should be `167_000`; and a visible marker moved to
      another control keeps its cell and timer (`0x5e9a83`), where
      `Game::place_tutorial_marker` restarts it.
    - The 40 s timer (`0x436c89`, 40000 ms; guard `0x436c76..0x436c84`)
      is re-verified against the port of #504 (the ADR cites #510).
    - The anchored dialog: its anchor is the tutorial icon's remembered
      rect (`0x4ff7fa`; set on close and on answer, reset by `0x4ffd1d`)
      or its window rect; mode 1 (`0x523d3e..0x523ee2`) places the dialog
      by the anchor's corner in the quarter of the root it overlaps most.
      At 800×600 that is x = 799 − w, y = 1, where the port puts 800 − w,
      0. The record specifies the `sims-ui` layout input and the
      `sims-game` anchor state.
    - Closes the legacy audit's `sims-app` items 1, 2 and 5, and
      `sims-content` item 10. Residuals: the 167 ms cell, the kept phase,
      and the anchor rect with its 1 px placement.
  - **Interface sounds: a 1.91 cross-reference audit of `PlaySoundEvent`
    (#755, `17a3cf854`,
    `docs/decisions/20261203-ui-sound-events-191-xref-audit.md`; docs
    only):** all 145 direct calls of `0x57a54c` and its wrappers (the
    button player `0x5e4855`, the speed table `0x53b7ea`, five 400 ms
    limited helpers `0x492a72..0x492b36`, the text fields) are resolved.
    `cTSWinBtn` (`0x5e3844`) defaults to mask 9: an enabled button
    clicks on press and a disabled one errors; the control panel's speed,
    pause and help buttons have mask 0. Result: 22 triggers wired and
    verified; 19 missing (L1–L7, B1–B3, O1–O2, N1–N7, among them the speed
    table, the queued and pie sounds, the panel buttons' generic click,
    the catalog popup, terrain tools, text fields and the neighborhood
    screens); 5 mismatched (X1–X4, and M7, the missing 400 ms limit). Every
    missing name resolves in the install's sound table, so each fix is a
    trigger only. Six suggested batches for Track B follow.
  - **The legacy mining audit** (`docs/legacy-mining-audit.md`) is
    refreshed for #743 and #745–#755: `sims-render` has nothing left to
    mine (deletion is left to its own PR); `sims-sim` items 14, 15, 16
    and 18 are closed and 4 and 9 are done in `sims-vm` with their
    callers open; `sims-content` items 4, 10 and 11 are closed and 8 is
    done in `sims-vm`; `sims-vm` item 3 is advanced; `sims-app` items 1,
    2 and 5 are closed. Each partial remainder is kept.
- **Done (Batch 60 — Interface Sound Batches 1–6, Moving-Sprite Pick Depth, Smart Lists and the Downloads' Order, Commercial Buy Positions, Host Caller Hooks and Waves 12–13, the Zoom Global, the `sims-vm` and `sims-sim` Rescans, Three Legacy Crates Retired, `.antics` v2.28–v2.31, the Object Cache's Names, and Buy Subcategory Availability, #756–#758, #760–#788):**
  - **`sims-vm`: the resize's deletion rule and walk; shared code reads
    its strings from the code owner's files; the head is measured by the
    scaled body (#756, `fe7ddc419`,
    `docs/decisions/20261203-sims-vm-resize-frame-strings-and-body-scale.md`):**
    - **Resize (`0x442866`):** `resize_deletes` (signed:
      `size - 1 <= x < 63`, the same for y, level ignored) and
      `Interpreter::resize_walk`, which skips multi-tile group members as
      1.91 does. `Interpreter::resize` still ports only a smaller, empty
      lot, and now refuses by name a lot where `0x442866` would delete an
      object (so an object whose negative coordinate wraps onto a deleted
      tile byte, −3208 at size 52, is refused).
    - **Strings:** Add/Change Action String (`0x44cc07`) reads the code
      owner's private file; Run Tree By Name (`0x44ba26`) from a
      semi-global or global tree without the global bit reads the code
      owner's semi-global file, which corrects the legacy rule
      (`tests/interpreter/frame_strings.rs`).
    - **Head (`0x59638f`):** `Interpreter::skin` builds the skin's matrix
      (`body_scale`, `node_scale`, `skin_matrix`), and `look` and `top_of`
      place the anchors by it; an unscaled person's matrix is the model
      matrix bit for bit. No installed person's word applies, so no
      ratchet scene or capture changes (28/28). FORMAT 18, PROTOCOL 12.
    - Closes the legacy audit's `sims-content` items 12 and 13 and the
      head-measurement half of `sims-sim` item 6(b). Residuals: the kept
      scale (sampled every 10 ticks, the word-34 gate, the last applied
      scale; #784 later found it needs no save field); the tick's
      precision; occupied and growing resizes are still refused (the
      deletion `0x44123f` is not ported); other readers of the skin's
      `+0x1c` were not looked for; no live coverage.
  - **`sims-ui`: the overhead's yellow number, the tutorial marker's
    167 ms cell, the anchored dialog put by its anchor (#757,
    `429c1ce2d`,
    `docs/decisions/20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md`):**
    - `Overhead::of` draws −20000 to −10001 as `−10000 − v`, yellow on
      black (`0x4d3516`; `SOUND_INK`, 5-6-5 `0xfe42`); `sims-game`
      already feeds every value through it.
    - `tutorial::FRAME_US` is `167_000` (`0x5e9aef`).
    - `dialog::anchored_origin` and `layout_with_anchor` port mode 1
      (`0x523d3e..0x523ee2`): the quarter of the window the anchor
      overlaps most picks the corner. With no anchor (the icon's home)
      the first anchored dialog sits at `(799 − w, 1)`, not
      `(800 − w, 0)`. An anchored dialog cut down to the window keeps the
      port's guard, a recorded divergence.
    - The ratchet's 28 scenes are unchanged (none shows an anchored
      dialog). Implements #751's `Overhead::of` hook and #754's
      residual A, and the `sims-ui` half of its Decision 4. Closes the
      legacy audit's `sims-content` item 8's third style (with it
      `sims-sim` item 9) and the 167 ms cell of `sims-content` item 10 and
      `sims-app` item 1. The marker's kept phase and the anchor's
      remembered rect were left for `sims-game` (both done by #774).
  - **`sims-game`: the pointer picks moving sprites by their own depth;
    the speed buttons and keys play their sounds (#758, `2da13e278`,
    `docs/decisions/20261203-sims-game-moving-pick-depth-and-speed-sounds.md`):**
    - Two bugs reported in play: a ringing wall phone could not be
      clicked, and a speed change played no sound.
    - **Pick depth (`0x4a97c3`):** the sprite pick reads the lot's depth
      with the moving pass's sprites over it, as 1.91's working buffer
      does. `pick::MovingDepth` keeps the censor's shadow depth over the
      rects the moving pass drew, on full and dirty-rect redraws, and
      `Game::under` calls `pick::at_over`; people are still found by the
      note first. With the install, the phone on lot 5 picks on every
      pixel it draws at rotations 0 (walls down), 1 and 2; before, 970 of
      its 991 pixels picked the object behind its wall.
    - **Speed sounds (`0x53b7ea`), #755's batch 1 (L1):**
      `pace::speed_sound` holds the 12-move table. `Game::set_speed` and
      `toggle_pause` play the sound before they change anything (ultra
      plays twice from normal); the keys reach the same path and the
      speed cheat stays silent. The pause boundary is marked only in Live
      Mode. In co-op only the local player hears them.
    - The ratchet's 28 scenes are byte-identical; FORMAT 18, PROTOCOL 12.
      Residuals: rotation 0 with walls up is not checked; `pick::at` (lot
      depth alone) stays for tools and tests; the open pack has no speed
      sounds; in Camera Mode the port's sound pause follows the game's,
      where 1.91 tells the sound nothing; in co-op two presses before a
      commit both play from the committed speed.
  - **`legacy/crates/sims-render` is removed (#760, `7f3986949`; no ADR,
    under `docs/decisions/20261123-legacy-crate-by-crate-cleanup.md`):**
    186 files and 55,632 lines go by `git rm -r`, byte-identical to
    `legacy-final:crates/sims-render`. Its backlog was all done (#486,
    #753, #674, #750, and the small checks #596, #670, #677, #743). Every
    citation outside `legacy/crates/` reads
    `legacy-final:crates/sims-render/<path>` and is checked with
    `git cat-file -e`. The private test files stay ignored under any
    parent directory (`.gitignore`, `check_repository.py` and its
    tests), and the legacy renderer section of
    `docs/repository-workflow.md` is marked historical.
  - **`sims-audio`: smart lists, `chain_patch` and the downloads' load
    order (#761, `c7314a291`,
    `docs/decisions/20261203-sims-audio-smart-lists-chain-patch-downloads-order.md`):**
    - **Smart lists** (vtable `0x6719ac`): `fresh` and `played` lists with
      `crit` (half the items unless `smart_setcrit` fixes it); choose
      draws from `fresh` and moves the item to `played`. The six `smart_*`
      opcodes and kind 53 now run, with register checks (0 or above 127
      stops the track). Kept differences: the player's own random
      generator, a 65,536-item `smart_add` cap, and reports where 1.91
      reads past an empty list.
    - **`chain_patch`** (83, `0x57e116`) queues after a playing voice, else
      writes `patch` and starts the note.
    - **Downloads:** `module::listing_key` orders each folder's modules
      (the install's 27 keep their order), and
      `Module::load_with_downloads` takes the content scan's folder list
      (`0x43bdc5`: not recursive, no `;` split, loose `.hit` files only);
      the host wiring was left as follow-up (done by #774).
    - Three install digests move on purpose; FORMAT 18, PROTOCOL 12.
      Residuals: `test1`–`test4` and 14 other opcodes no install program
      uses still fault; MP3 pitch (needs a run-time capture); ambience 3D
      placement is verified, its 3D rendering not modelled.
  - **`sims-content`/`sims-vm`: plug-in floor footstep categories; each
    motion's frame count for the root displacement (#762, `39be0ddbe`,
    `docs/decisions/20261203-plug-in-floor-categories-and-root-motion-frames.md`):**
    `sims_content::floor_category` (`0x49fd95`: the `SPR2` label's first
    byte) and `SurfaceCatalog::floors_with_categories`;
    `sims_vm::FootstepFloors` reads category 2 for a missing key only
    when the table is complete (`0x4a148c`). The install's 208 plug-in
    patterns are 127 / 32 / 49 of categories 0 / 1 / 2, counted from
    files and not checked against a run; the rescan costs about 25 to
    40 ms per lot transition. `Channel::frames` keeps each motion's count,
    so the root displacement reads `first + frames − 1` wherever `ROOT`
    sits (`0x596b60`); all 7,857 install `ROOT` motions are unchanged.
    FORMAT 18; the ratchet is unchanged. Closes the legacy audit's
    `sims-content` item 5. Residuals: the header label against the
    resource-map label (#764 added the accessor, #769 adopted it); a
    `ROOT` motion with no positions (#777 closed it) and an index past
    the positions still trap.
  - **`.antics` v2.28 (v55): `direction_to` / `direction_from` and
    `Distance::from` an `i16` word (#763, `411562efd`,
    `docs/decisions/20261204-antics-v2-28-raw-block-reduction.md`):**
    the new builtins spell Get Direction To (a user function of the same
    name wins), `Distance::to(..).from(..)` takes an `i16` ID word, and a
    `#[temp]` counter may be either measure's `from`; the `i16` form is
    behavioral-only, and a global `from` stays raw. v55 relift (1,191
    objects): verdicts unchanged, 0 different; behavioral `raw {}` blocks
    2,671 → 2,516 (statements 2,930 → 2,769), strict 12,896 → 12,792; no
    file gains a raw block; the open pack is 65/65 SHA-identical and
    `test` passes 156. Later: padded nodes, the restore budget (taken by
    #771), `direction_from` then a store, a global `from`, cross-context
    `if !call`, and `set_to_next(.., dest: stack_obj)`.
  - **`sims-formats`: resource-map labels, a motion's stored first
    indices, bones linked as added, byte-swapped type tables (#764,
    `7cd943f00`,
    `docs/decisions/20261203-sims-formats-rsmp-labels-stored-indices-bones-objt.md`):**
    - `Iff::resource_label_bytes` gives the map's label when the map is
      used (`0x41cbe8`, capped at 63 bytes), and the map readers move on
      as `0x464ccb` does. `read_bcf_with_stored_indices` keeps each
      motion's stored first indices (`0x5968d4`).
    - `read_skeleton` links each later bone to an earlier one or starts
      another root (`0x599028`; a self-parent is still refused; the 5
      shipped skeletons are unchanged), closing #718 F5.
      `ObjectTypes::parse` reads a first byte other than 0 as big-endian
      (`0x464ec1`), and `parse_chunk(bytes, flags)` applies the load
      callback `0x464f49` (all 849 install tables have the flag), closing
      #718 F3. `Slot::proximity`'s docs give the stored units.
    - No pinned hash moves; FORMAT 18, PROTOCOL 12, `ALBUM_FORMAT` 2.
      Kept: version-0 tables (F2) and the catalog refusals (F4).
      Follow-ups (taken by #769 and #777): `sims-content` adopting the
      label accessor, the stored index and `parse_chunk`; `rig.rs`'s
      stale "one root" doc; `read_types`' doc.
  - **`sims-game`: interface sound batches 2 and 3; sprite picks locked in
    (#765, `e02c54230`,
    `docs/decisions/20261203-sims-game-ui-sounds-batch2-3-and-clickability.md`):**
    - #755's L2–L7, X1–X4, C1 and C2: an enabled panel button clicks at
      the press and a disabled one errors (`0x5e4478` → `0x5e4855`, mask
      9), while pause, speed and help stay silent (mask 0); the panel's
      expand plays its sound (`0x4cfc75`; once in co-op, when the session
      takes the mode); keys no longer click; an Options action clicks
      once, at the press; the Buy popup plays its sound when it comes up
      (`0x5083e3`); the pie plays its sounds on appear, highlight and
      select (L5); the queue plays its sound for a taken pick and each new
      icon (L2, L3); a refused pick errors at most once in 400 ms (L4,
      `0x492a72`).
    - **Clickability (`pick_clickability.rs`):** 72 views (3 zooms × 4
      rotations × 3 wall modes, on the open pack and an installed lot).
      The open pack has 0 interior misses; the installed lot needs at
      least 99.55% interior agreement (measured 99.597%). No `sims-game`
      pick bug was found: the edge and off-footprint misses come from
      `sims-vm`'s tile walk and from the open-pack generator's Y offset.
    - FORMAT 18, PROTOCOL 12; the ratchet is byte-identical. Residuals:
      the Build catalog's popup sound (`0x529c5e`) and the popup shown
      from the hover (closed by #853, Batch 67); the help triggers,
      inventory items and volume sliders (classes not checked; closed by
      #860, Batch 67: the triggers and items click at the press, the
      sliders stay silent); the collapse state, kept per mode
      where 1.91 keeps one; the camera button in Camera Mode; co-op picks
      play no L2 or L4 sound (closed by #870, Batch 68).
  - **`sims-ui`: latched personality and house labels, language 0x13's
    rows, job tables by language, the pet dialog measured at open (#766,
    `e1f42a728`,
    `docs/decisions/20261203-sims-ui-latched-press-lang13-pet-dialog-job-layout.md`):**
    - The personality rows and house labels open their balloons
      (`0x51bf4b..0x51bfb3`, `0x52e857..0x52e9ab`), and a label is drawn
      pressed while its balloon is open (`0x5e3b40`, notification mode 1).
    - Tall languages (0xF, 0x11–0x14) place their rows from 15, 25 apart,
      and language 0x13's last row moves 28 right. `JobLayout::for_language`
      drives the job panel through `Controls::language`; the tall tables
      apply only in a subpanel 150 or more high, so they stay inert in the
      port's 100-high strip.
    - `ShopPickerDialog::measure_choice` and `choice_view_size` are
      additive (#774 wired the host call). Amends
      `20261202-sims-game-host-191-followups.md`, Decisions 1 and 3. The
      ratchet is byte-identical; FORMAT 18, PROTOCOL 12.
    - Closes #708's 0x13 list move and latched press, #716's pet-dialog
      measure and #721's unused job tables. **Not ported:** the 150-high
      tall strip (4918) and every subpanel that depends on it; the career
      gadget's third title line in the tall table.
  - **The legacy mining audit is refreshed at `7cd943f00` for #756, #757
    and #762 (#767, `7d356576b`; docs only):** `sims-content` items 5, 8,
    10, 12 and 13, `sims-sim` item 9 and #756's head-measurement half of
    item 6(b), and `sims-app` item 1's cell are closed. A review of the
    `sims-content` deletion found two quirks the audit had marked ported
    that no live crate modelled, new `sims-content` items 14 (`0x4ba79c`'s
    shared slot spacing) and 15 (the `0x4e7082` portrait-stub atlas), plus
    a 34-address bare rescan; they became the crate's blockers.
  - **`sims-ui`: commercial Buy positions per zone, a 1.91
    coordinate-table audit, geometry invariants (#768, `e421e3123`,
    `docs/decisions/20261204-sims-ui-commercial-buy-positions-coordinate-audit.md`):**
    - Buy Mode (`0x506765`) reads each catalog's own root and subcategory
      tables: the four commercial tables, and a fifth that differs in
      column 3, replace the residential by-room table, which had put the
      first root's art on the strip's bevel.
    - Also fixed: the Build toothpick dividers, the page arrows' y and the
      previous arrow's x; the roof pitch buttons' wide layout; the
      Interests grid edge and its arrows. Each Build oracle-tour shot rose
      and none fell; the ratchet passes unchanged.
    - **`native_tables`:** a registry of 48 static tables, which
      `tests/integration/native_tables.rs` compares with the image when
      `SIMS_BINARY` is set, plus 21 HUD cluster positions and every Buy
      catalog's buttons. **`tests/integration/geometry.rs`:** coverage of
      each catalog at 800, 1024 and 1280 wide, containment and no sibling
      overlap across every HUD view, Buy and Build page and the camera
      strip, and, with the install's art, 4 rows off the bevel; the
      original's own overlaps are listed with their sources.
    - **Audited, not changed (each needs a capture):** the Build grid's
      right limit, the roof pattern page and the catalog popup's size;
      the Options help wrap (closed from disassembly by #807, Batch 63)
      and the locale row offsets; the Interests
      cells and title and smaller HUD items; the neighborhood and family
      screens' calibrated positions.
  - **Legacy `sims-content` items 14 and 15 and its 34-address rescan:
    shared resampler slots, the portrait atlas, `.tga` textures, OBJD
    word 16 (#769, `6607e5dd7`,
    `docs/decisions/20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md`):**
    - **`0x4ba79c`:** the vertical taps share the horizontal slot spacing,
      `trunc(2·width_x + 1)`, now read that way in `sims-render`
      (`preview::share_slots`) and `sims-people` (`share_hermite_slots`,
      with single-precision tap bounds and 5-6-5 sums). The neighborhood
      half path is proven unaffected for any image 2 or more wide, and
      the badge cannot spill.
    - **`0x4e7082`:** every one of the atlas's twelve cells shows the
      strip's first third (`0x4e719f` reloads the source rect), and the
      blit stretches it to 35×41; the eight addresses are ported or
      dropped.
    - **Rescan:** a texture is a `.bmp` on the whole path, then a `.tga`
      (`0x5c9a3b`); `Catalog::passes_over` and the character splice drop
      a definition whose word 16 is set (`0x43ba52`; seven install
      definitions, which no saved file names); the rest are ported or
      dropped as listed. The ratchet is byte-identical.
    - Closes the legacy audit's `sims-content` items 14 and 15 and its
      rescan list, #764's label and `rig.rs` follow-ups, and #748's
      `0x43ba52` residual. Follow-ups: `sims-ui`'s two portrait items
      (#775); the `0x593775` resample (#781 found it is the web export's
      still, not the live preview); `sims-game`'s house-thumbnail
      downsampler (#776); the lazy indexed clip `0x5a39d2` (low).
  - **`sims-game`: interface sound batches 4–6 and the install's sound
    events locked in (#770, `05ce6187a`,
    `docs/decisions/20261203-sims-game-ui-sounds-batches-4-5-6.md`):**
    - **Batch 4 (B1–B3, M7):** `tool_sounds.rs` keeps one last time per
      tool and limited sound, for 1.91's 12 tools and 5 limiters
      (`0x492a72..0x492b36`). Turning the held object by drag plays its
      sound, limited; Level, Raise and Lower play their step's sound and
      grass is silent on success; the floor and wallpaper press and
      release sounds follow their handlers (the Wall, Pool and Water
      presses still play the drag press); an
      unaffordable catalog item errors; the catalog buttons, item cells
      and camera strip buttons click or error at the press.
    - **Batches 5–6 (N1–N8, O1, O2):** the map screens and the windows
      over them, the rollover, the demolish and rezone tools with their
      cancels (demolish and evict once the change is in), the cycle
      arrows and personality points, the family-name filter (which now
      refuses its 20th character, a behaviour change), a refused or full
      typed character, and a paste cut short.
    - `every_interface_sound_names_an_event_of_the_install` checks every
      name the port plays against the install's `.hot` events; three
      names 1.91 also uses have no event, and the test pins them. FORMAT
      18, PROTOCOL 12, `ALBUM_FORMAT` 2; the ratchet is byte-identical.
    - Residuals: Raise/Lower auto-repeat (the port commits once, at the
      release) and Shift, not Ctrl, for Lower; the Wall, Pool and Water
      presses; Shift+Ctrl wallpaper strips at the press; the object
      tool's double error; the in-lot destination picker; co-op build
      edits (Terrain, Water and Pool are not sent) and co-op sounds played
      at submission; grass's tool index; Escape out of the demolish or
      rezone tool, the map's rotate buttons and badge, and the travel,
      save-manager, lobby, import and album windows; personality-bar
      stepping; non-Western pastes into a multiline prompt.
  - **`.antics` v2.29: a restore budget every object finishes, and
    discarded type-test, animation-step and relationship-word spellings
    (#771, `4bde46ac9`,
    `docs/decisions/20261205-antics-v2-29-restore-budget-and-raw-reduction.md`):**
    `RESTORE_BUILDS_BEHAVIORAL` goes from 64 to 512 (no object needs more
    than 310; on its own it gives back 219 statements, 2,769 → 2,550;
    strict keeps 24). From wave 3: `let _ = x.is_type(guid);` for a
    handle, `Anim::new(..)..step();` as a statement, and a Relationship
    value from an object's `i16` word. v56 relift (1,191 objects):
    verdicts unchanged, 0 different; behavioral raw statements 2,769 →
    2,305, blocks 2,516 → 2,135, files 547 → 494; strict statements
    16,082 → 15,881, blocks 12,792 → 12,599; no file gains raw; gated
    findings and dry-run fixes stay 0; the open pack is 65/65
    SHA-identical. Later: 720 statements that build but leave their tree
    unproven, 223 cross-context calls, `ui_effect` (taken by #780),
    `set_headline` and `op N`, and a profile of the strict budget.
  - **Legacy `sims-app` audit: the tutorial lesson table, the
    kit-package collection table and a full address rescan (#772,
    `8dc26aeed`,
    `docs/decisions/20261204-legacy-sims-app-tutorial-kit-package-and-rescan-audit.md`;
    docs only):** backlog items 3 and 4 close as specification (the
    lessons and the collection are content script the ported VM runs;
    the lesson table's 9 dialogs were checked against the controller's
    trees). The rescan accounts for all 45 distinct addresses: 27 ported
    and cited, 7 ported through siblings or callers, 7 missed by earlier
    scans and ported, 2 partly ported (`0x4764fe`, `0x4d1901`), 1 dropped
    as not code and 1 still to mine (`0x60b793`, ported by #775). Its §4
    records 8 pieces of unported knowledge with owners: the interface
    wait protocol, the writer of global 2, the counters for wait modes 6
    and 7, the controller's 40 other dialogs, the token check `0x4eb072`,
    case 98 of `0x4f8815`, the font's line count and a stale comment.
    Global 2 is now written on every zoom change (`sims-vm` writer #781,
    `sims-game` caller #787), so the port's tutorial is held only by the
    wait protocol, which it needs to go past the third lesson.
  - **Legacy `sims-vm` rescan (328 tokens) and the item 8 audit (#773,
    `6120b1577`,
    `docs/decisions/20261204-legacy-sims-vm-rescan-and-item8-audit.md`;
    docs only):**
    - At `7d356576b`, 298 address-shaped tokens were cited nowhere (two
      are synthetic test values); with item 8's 30 addresses, 328 are
      classified: 79 ported, 247 deliberately dropped, 2 still to mine.
    - Item 8 (the parked commander and scheduler storage) is superseded
      but for one rule: signal 0xf9 writes global 2, the camera zoom
      (`0x46d2e9`; the zoom setter `0x4a7b92` sends it on every effective
      change, and forced on every house load), which one shipped script
      reads. The captured instruction budget stays a documented choice,
      and two scheduler rules are ported in part. Items 1–7 stand; item
      4's object cache was declined, so it is not open.
    - A spot-check of about 40 cited rules found three more differences.
      The open list: (1) global 2 (`sims-game`); (2) the queue icon's
      tooltip flag `0x80` (`sims-ui`); (3) Space on a one-button dialog
      (`sims-game`); (4) load completion's gates `0x428041` (`sims-sim`);
      (5) the multi-tile cursor's build-then-reset order (`sims-vm`; the
      VM state is confirmed, the on-screen effect unverified). This batch
      closed 2–5 (#778, #776, #777) and item 1 (`sims-vm` writer #781,
      `sims-game` caller #787).
    - Optional residuals, for the owners: edge-scroll rounding, a pool
      tile's grass count, a deferred error on a disabled object and
      Escape on a one-button dialog with a text field (the last two
      unverified). It also corrects legacy claims: the portrait's mood
      rows cannot be seen (all three atlas rows are identical), and the
      commander's "registration" addresses are destructors.
  - **`sims-game`: host caller hooks for the tutorial marker's phase,
    anchored dialogs, download modules and the pet dialog (#774,
    `91383b86d`,
    `docs/decisions/20261204-sims-game-wave11-host-caller-hooks.md`; Wave
    11 by its file name only):**
    - **Marker (`0x5e9a83`):** a visible marker moved to another control
      keeps its cell and timer; it still starts over after a modal hides
      it, or after a clear or Escape.
    - **Anchored dialogs:** `Hud::lay_out_dialog` passes the icon's
      remembered rect (`0x436cea..0x436d5e`) to
      `sims_ui::dialog::layout_with_anchor`; the first anchored dialog
      stands at (799 − w, 1) at 800×600. The rect is set when a dialog is
      answered, closed or replaced (`0x4370be`, `0x437058`), and emptied
      by `0x4ffd1d` on signals 0x107 (a new event owner) and 0xf6 (a
      house load). Approximation: the owner is sampled once a frame. The
      neighborhood's dialogs are not changed.
    - **Download modules (`0x43bdc5`):** the mixer loads only the folders
      of downloaded objects, in scan order, through
      `Module::load_with_downloads`. Residuals: names that share a hash
      bucket can come out in a different order (a `sims-content` fix),
      and a loose module beside an archive member at one path (a
      `sims-audio` fix); no install name shows either.
    - **Pet dialog:** `Game::open_shop_dialog` measures it at open, and
      the redraw-after-the-first-frame workaround is removed.
    - **Deferred:** #753's relationship-strip fallback (it needs a
      `sims-sim` slot-2 dirty set, a `sims-ui` report of the strips a
      frame missed, and VM work for the temporary person's random draws
      and the `BMP_` 2003 write). FORMAT 18, PROTOCOL 12; the ratchet is
      byte-identical. Closes the `sims-game` residuals of the legacy
      audit's `sims-app` items 1 and 2.
  - **`sims-ui`: the portrait atlas cell in dialogs, the stretched face,
    the font's line count (#775, `d0e70592c`,
    `docs/decisions/20261204-sims-ui-portrait-atlas-cell-and-font-line-count.md`):**
    `Faces::portrait` stretches the face's first third over the 35×41
    rect at (5, 2) by nearest neighbour (`0x4e7082`); every installed
    person's strip is 105×41 (422 in all, correcting #769's count), so no
    installed portrait changes. A person's dialog icon is the atlas's
    top-left cell, template 4600 with the face inside
    (`0x4363d1..0x4363f7`), or none without the template. `Font::line_count`
    ports `0x60b793` (width 0 gives 1) and `text_box` decides with it
    (`0x535266`); 1.91's hang on a zero byte inside the text is
    deliberately not ported. Not ported: a strip narrower than 3 pixels
    (none is installed). Closes #769's two `sims-ui` follow-ups and items
    7 and 8 of #772's §4; the ratchet is byte-identical.
  - **`sims-game` Wave 12: Space presses a one-button dialog, the map
    thumbnail is resized as 1.91 does, lot pickers click at the press,
    and global 2's boundary (#776, `55c76bbcb`,
    `docs/decisions/20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md`):**
    - **Space (`0x436b1e`, `0x436bc7`, `0x436caf..0x436cbd`):** presses
      the first button of a dialog with exactly one button and no entry
      field, with no UI dialog in front; a non-modal dialog ignores it.
      Closes #773's open item 3.
    - **Map thumbnail:** `neighborhood/thumbnail_resample.rs` repeats
      `0x4ba79c` with the colour key (key pixels add no weight; a pixel
      under 0.46875 weight takes the key), replacing the nearest-pixel
      sample; a cell over `MAX_LOT_THUMBNAIL_DIM` is no longer captured.
    - **Lot pickers (dialog kinds 5, 7, 8, 11, 13):** they play their
      sound at the press and a silent release, as the map does. Left as
      they were: a lot the trip cannot visit still errors at the release,
      and Escape and Enter still click.
    - **Global 2 = camera zoom (`0x46d2e9`, signal 0xf9 from
      `0x4a7b92`):** a boundary only (the wave could not touch
      `sims-vm`): it specifies `Lot::set_zoom_global` and its caller, on
      each effective zoom change and once, forced, at every house load,
      and leaves the co-op choice (a new `Command` with a
      `PROTOCOL_VERSION` bump, or the loaded value kept) to that change.
      FORMAT 18, PROTOCOL 12; the ratchet is byte-identical.
  - **`sims-sim`/`sims-vm`/`sims-content`: the selection's load gates,
    the tile cursor's reset order, the #764 follow-ups (#777,
    `f9c9fddfb`,
    `docs/decisions/20261204-sims-sim-vm-load-gates-multitile-reset-and-formats-hooks.md`):**
    - **Load gates (`0x428041`):** `World::finish_selection` refuses only
      what 1.91 would do: making the controller (`0x42842e..0x428473`)
      or the family reset (`0x42848d`), each under its own gates. The
      family record is found by house or secondary house in 1.91's order
      (`Neighborhood::family_loaded_into`), and the instance list is
      written only after every refusal has passed.
    - **Tile cursor (`0x4215e6`, `0x423175`):** every tile is built and
      registered first, then the cursor is reset once, so each tile runs
      Init twice and gets two first turns.
    - **#764 follow-ups:** `Channel::first_translation` keeps the stored
      first-position index, so a `ROOT` motion with no positions no
      longer fails; the house and family readers call
      `ObjectTypes::parse_chunk` with the resource flags; the `read_types`
      doc is current.
    - Closes #773's open items 4 and 5. Residuals: making the controller,
      the reset and the deletions of steps 1 and 5 are still refused, now
      only where 1.91 runs them; the cursor's pickup order, offset
      refreshes and place-in-group copy; the stored-neighborhood entry
      (`finish_selection_for_lifecycle`) has no controller gate. The
      ratchet's 28 scenes stay `ok`.
  - **`sims-ui`: queue tooltips are set once; the sell popup draws the
    preview graphic (#778, `25f5caa09`,
    `docs/decisions/20261204-sims-ui-queue-tooltip-flag80-and-sell-popup-preview-graphic.md`):**
    - **Tooltips:** the queue builder `0x4d28df` copies each record
      through the label getter, which clears flag `0x80` before
      `0x4e88be` tests it (`0x4d2b2c`), so the refresh never runs and an
      icon keeps the label it was made with. This corrects #773's item 2.
      New `queue::QueueTooltips`, wired into `sims-game` by #787; a
      tree-given action name (`0x41f1ae`) is still dropped by `sims-vm`.
    - **Sell popup (`0x50cd37` → `0x4e52e4`):** it draws OBJD word 75's
      preview graphic through `Thumbnails::dialog_preview`, falling back
      to graphic 0 and then the catalog icon; 717 resolved non-person
      install definitions have a non-zero word 75, and 213 of those draw
      differently from graphic 0. #787 made `sims-game`'s sell popups
      read the preview, so the picture no longer depends on the cache.
    - Closes #773's open item 2 and #750's sell-popup residual on the
      `sims-ui` side. The ratchet is byte-identical.
  - **`legacy/crates/sims-app` is removed (#779, `0a81a8cc9`; no ADR):**
    148 files and 92,886 lines go, byte-identical to
    `legacy-final:crates/sims-app`. All five backlog items are done (the
    marker and the dialogs with #757 and #774, the lesson table and
    kit-package collection as specification by #772, the PORT verdicts
    by #754), #772's rescan accounts for all 45 addresses, and #775
    ported the last one still to mine. #772's §4 knowledge is recorded
    from the 1.91 image with owners in `sims-vm` and `sims-game`.
    `legacy/scripts/*` still name `crates/sims-app/...`; they are frozen
    and not run by CI.
  - **`.antics` v2.30: handle locals, the `UiEffect` builder, the padded
    idle notice in any tree (#780, `14be56265`,
    `docs/decisions/20261206-antics-v2-30-object-locals-and-ui-effect.md`):**
    - A v56 ladder profile traces 874 of the 2,135 behavioral raw blocks
      to the locals rung (422 trees); its root, the verifier matching a
      fault path only at the same node, is a soundness design point and
      is left alone.
    - A local that a type test reads, and that nothing uses as a number,
      is declared `ObjectId` and tested as `slot_N.is_type(guid)`; a new
      ladder step, `keep_i16_locals`, gives a tree back its `i16` locals
      when that fails. `UiEffect` (`button`, `portrait` or
      `relationship`, `.highlight()`, `.run()`) is a statement-only
      builder for opcode 34 (modes 0–2, flags 0 or 1, from wave 3).
      `notify_out_of_idle()` is spelled in a tree that dropped its extras.
    - v57 relift (1,191 objects): behavioral raw blocks 2,135 → 1,990
      (statements 2,305 → 2,147), strict 12,599 → 12,474 (15,881 →
      15,717); 66 / 0 objects improved / regressed in each mode; 0
      verdict changes, 0 `Different`, 0 gated lints and dry-run fixes;
      the open pack is 65/65 SHA-identical to v56 and passes 156/156.
    - Later: fault paths matched at an equivalent node (the 874
      locals-rung blocks); 5 behavioral trees over the 251-instruction
      limit (v2.31, #788, found these were the moved cursor's sound
      nodes, not long trees); cross-context `call`, `op N`,
      `set_to_next` with a GUID and the remaining flag tests; a
      headline's local byte (a draft was dropped after a strict
      regression); `stop_all_sounds(true) pad 0xff` (v2.31 cut these
      from 89 lines to 13); and
      `manual_raw_has_builtin` does not suggest `UiEffect`.
  - **`.antics` v2.31: a sound node on a moved cursor (#788, `df929deb0`,
    `docs/decisions/20261207-antics-v2-31-stack-sound-target.md`):**
    - v2.30's "over the 251-instruction limit" bucket (six trees, 66
      blocks, 62 of them `stop_all_sounds(true) pad 0xff`) was not long
      trees. In a Sim tree that moves the cursor, the lifter spelled a
      sound node with the stack-object flag with no target, which means
      `self`, so the compiler wrapped it in a save/set/restore of the
      cursor: more nodes, aimed at the wrong object.
    - `Translator::sound_target` now spells that flag `stack_obj` in a
      Sim tree that writes `stack_obj`, building the original's one node.
      The compiler, lints and verifier are untouched.
    - v58 relift (1,191 objects): behavioral raw blocks 1,990 → 1,770
      (statements 2,147 → 1,911), strict 12,474 → 12,184 (15,717 →
      15,396); 45 / 26 objects improved, 0 regressed; 0 verdict changes,
      0 `Different`; the open pack is 65/65 SHA-identical to v57 and
      passes 156/156.
    - Later: cross-context `call`s (refused by design), the verifier's
      path and locals limits, small padded nodes, and #752's numeric
      global calls and `bcon_by_number`.
  - **`sims-vm` writes the zoom global; `sims-people` ports the full-body
    still's last stage (#781, `d88502e3b`,
    `docs/decisions/20261204-sims-vm-zoom-global-and-people-full-body-still.md`):**
    - **`Lot::set_zoom_global(zoom)` (`0x46d2e9`, signal 0xf9):** writes
      global 2 in the lot's world and in the kept `asking` and
      `asking_special_panel` worlds, storing any value in any state as
      1.91 does; the globals are already saved, so FORMAT stays 18. The
      `sims-game` caller is #787 (below).
    - **`0x593775` is the family web export's full-body still**
      (`0x4e2e4c` → … → `0x592e07`), at `100 / w` across and `220 / h`
      down, not the live preview; this corrects #769's reachability row,
      and the live preview has no resample to port. New
      `sims_people::full_body`: `recentre_full_body` (`0x4c357c`) and
      `finish_full_body`, a half `hermite_resample`, 200×440 → 100×220.
      Assumed, not shown: a 5-6-5 surface with no colour key. Not
      checked: a box taller than 400 rows.
    - The ratchet's 28 scenes pass; FORMAT 18, PROTOCOL 12, ALBUM 2.
      Still open: the render half of `0x592e07` (camera, pose, lights,
      draw) and the export's pictures (`html_export` draws none, so
      nothing calls `finish_full_body`).
  - **`legacy/crates/sims-content` is removed (#782, `3587da2c5`; no
    ADR):** 305 files and 98,071 lines go, byte-identical to
    `legacy-final:crates/sims-content`. Items 1–13 were closed earlier,
    14 by #769 and #776, 15 by #769 and #775, and #769 checked all 34
    rescan addresses; 30 citations now point at `legacy-final`. #781 was
    open at removal and needed nothing from the crate (it has since
    merged). With #760 and #779, this batch retires 246,589 lines of
    legacy crates (55,632 + 92,886 + 98,071); the legacy `sims-sim`
    and `sims-vm` remained (#799 removed `sims-vm` in Batch 61, and
    `sims-sim` was removed on 2026-12-04).
  - **`sims-game` Wave 13: the ground point on the terrain, the lot's
    `q`/`s`/`v` keys, the pie's held keys, a key on a simulation dialog,
    a balloon restarting the edge scroll (#783, `c6b5d7c84`,
    `docs/decisions/20261204-sims-game-wave13-ground-pick-hotkeys-dialog-edges.md`):**
    - **Ground pick (#707):** `pick::ground` searches the terrain
      (`0x4a955d`/`0x4a99f9`, as `0x4aa713` does) and falls back to the
      flat floor lifted by level; it turns about 1023, as the sprite pick
      does, and truncates. Before, it used the flat floor, was off by one
      sixteenth at rotations 1–3, and rounded.
    - **Lot keys (#716):** `q` opens the quit prompt (`0x4f290d`), `s`
      flips the shadows (`0x6f0188`) and `v` shows the build-version
      notice; `t` (a frame-rate label) is not ported, and the port ignores
      repeats of `q`, `s` and `v`. The `0xe4` gate already matched; Z and
      F11 with a pie open were already swallowed and are now tested.
    - **Held keys on a pie (#727, `0x5d678c`):** a repeat of Tab, Space or
      Escape acts as a press.
    - **Dialog key (#745):** a key on a modal simulation dialog presses
      its button and answers 200 ms later (`0x524928` → `0x5248a8`); a
      second key in that window is refused, and the press replaces the
      40 s timer (which restarts if the answer cannot be sent).
    - **Balloon (#749):** moving from the lot onto a help balloon resets
      the edge scroller (`0x4d2436` → `0x4d24b7`).
    - The ratchet's 28 scenes are byte-identical; no simulation hash
      moves; FORMAT 18, PROTOCOL 12, ALBUM 2; disassembly only. Residuals:
      the search's x87 precision; one frame between a terrain edit and
      the next draw; an Escape repeat with no pie open; a Space repeat
      while a co-op re-press is pending; the dialog key's pressed look
      and draw gate; non-modal dialogs and text fields still answer at
      once; co-op key answers race the host's auto-answer; the flag
      `[lotctl + 0x66]`. Raise and Lower terrain is not ported (Shift
      flips the tool; Control's jittered brush draws from the simulator's
      random stream, which needs a `sims-vm` entry point).
  - **Legacy `sims-sim` rescan (769 tokens) and residual audit (#784,
    `014e4e9de`,
    `docs/decisions/20261204-legacy-sims-sim-rescan-and-residuals-audit.md`;
    docs only):**
    - At `f9c9fddfb` the crate holds 1,520 distinct address-shaped
      tokens. 766 are cited nowhere (689 `.text`, 52 `.rdata`, 25
      `.data`), and 3 more are pieces of longer constants: 769
      classified, 149 ported, 572 deliberately dropped and 48 still to
      mine.
    - The 48 are four new rules, none ported or documented as a choice:
      **S1** the architecture resize `0x4778fc` (43 tokens: the shrink
      clears the cut edges, then any size change regrows the lawn and
      resets corners and bounds; owner `sims-sim`, caller `sims-vm`);
      **S2** the cutaway's Door/Window tool exemption `0x4cea33`
      (`sims-render`, fed by `sims-game`); **S3** Buy Mode's subcategory
      availability matrices (`0x5050e4` → `0x506765`, `sims-ui`); **S4**
      a 3D object's base graphic reloading its appearance and tint
      (`0x585555`, `sims-people`). Also a precision residual (R2, the
      gradient light byte at single precision) and an optional one (R1).
    - Items 1–20 re-checked: item 5's `sims-sim` half needs nothing (the
      fade branches are dead: byte `0x6f6bd0` is never written); item
      6(b)'s sampling is pinned (`0x45cc8c`, `0x45cca8`, `0x45ccb7`,
      `0x5a0932`) and needs no save field, since 1.91 saves none, though
      in-process snapshots must carry it; item 20's shrink path is read
      (S1). Both "Checks, not ports" are closed: the floor halves are
      equivalent and the stale `world.rs` comment is gone. A spot-check
      of 12 rules found S2, S3 and one fallback documented at its site.
    - The crate stays until S1–S4 are ported or each is written up as a
      choice; #786 (below) closed S3 and the `sims-render` half of S2.
  - **`sims-content`: the object cache's names, numbered clip files,
    `Assets` split at `;` (#785, `4bdae444d`,
    `docs/decisions/20261204-sims-content-object-cache-numbered-clips-and-split-assets.md`):**
    - **Cache names (`0x46aff9`):** only the last `.` counts. A name with
      no extension opens itself, a last `.iff` opens its sibling without
      it (`<name>.iff.iff`), and any other dotted name opens nothing.
      Download providers now honor the cache, and `GameData/Global` is no
      longer scanned for definitions.
    - **Numbered clips (`0x5c11d6`, `0x5c1f62`):** `Animations::load`
      lists by (name, ID) and opens a numbered entry from its own folder,
      its plain twin first.
    - **`Assets` (`0x5c2f41`, `0x41505c`):** a download folder whose name
      holds a `;` splits into pieces ranked as download folders.
    - The catalog still registers 5,282 objects; FORMAT 18, PROTOCOL 12,
      the ratchet unchanged. Residuals: a folder on both library lists;
      eager index clips kept (a clip two index catalogs define could fill
      differently); `UserData` people not replayed for providers; a
      numbered clip's place in the reading; a released key's parse
      diagnostic; `sims-people`'s direct ranks; #739's and #748's other
      items (the equal-rank ties, the splice's cache bypass).
  - **`sims-ui`: Buy subcategory availability; `sims-render`: the
    cutaway's Door/Window tool exemption (#786, `d10930b00`,
    `docs/decisions/20261204-sims-ui-buy-subcategory-availability-and-cutaway-door-window-tool.md`):**
    - **S3:** `buy::BuyAvailability` builds the seven 8×8 matrices of
      `0x5050e4` (`0x6f2c68..0x6f2e27`) from every listed definition,
      replaced GUIDs included, and the layout enables subcategory buttons
      by `0x506765`'s rules. All 448 bytes match a loaded-image dump
      (271 marked). A definition that needs an interaction table and
      whose catalog text cannot be read marks nothing (needs a
      `sims-content` API).
    - **S2 (`sims-render` half):** `Focus::door_or_window_tool` keeps
      walled objects drawn with walls down or cut away (`0x4cea33`), and
      the full-lot cache keys on it (`0x4cf10a`). The `sims-game` feed
      (`game/drawing.rs`) is a follow-up; until then the flag is false.
    - One `sims-game` test changed: the open pack sets no function
      subsort, so only subcategory button 7 is enabled there. The ratchet
      is unchanged.
  - **`sims-game` Wave 14: the zoom global's caller, queue tooltips, the
    sell popup's preview (#787, `5f23cc0c7`,
    `docs/decisions/20261204-sims-game-wave14-zoom-global-queue-tooltips-sell-preview.md`):**
    - **Global 2 (`0x4a7b92` → signal 0xf9 → `0x46d2e9`):**
      `Game::sync_zoom_global` writes `Zoom::level()` (1 far, 2 medium,
      3 near) after a zoom that changed, at each house opening (forced,
      `0x4a8610`) and on restore. A co-op session sets it to 1 at the
      start, the value every house opening writes, follows no camera
      during the session, and follows the camera again when the session
      ends, fails or is left. There is no new command and no protocol
      bump. Residual: the co-op build ID does not cover `sims-game`, so a
      build from before this change can join one after it with different
      worlds (a `sims-net` fix).
    - **Queue tooltips (#778):** `Hud` keeps `QueueTooltips`, synced
      after each Live Mode draw, with labels from `menu::action_label`;
      they reset on restore, house opening and a co-op snapshot restore.
      Residuals: they are not drawn (no generic window tooltip yet), and
      a tree-given action name is not kept by the simulation.
    - **Sell popup (`0x50cd37`):** the HUD reads
      `Thumbnails::read_dialog_preview` for the Buy and Build sell popups,
      so the picture no longer waits on a dialog having shown the object.
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet is unchanged.
    - This closes #773's last item, so the legacy `sims-vm` has nothing
      left to mine.
  - **The legacy mining audit** (`docs/legacy-mining-audit.md`) is
    refreshed at `5f23cc0c7`: `sims-vm` takes #773's rescan, item 8's
    supersession and its open list, with items 2–5 closed (#776, #777,
    #778) and item 1 closed (#781, #787), so nothing is left to mine
    and the crate's retirement is next; `sims-sim` takes #784's rescan,
    S1–S4 (S3 and S2's `sims-render` half closed by #786), the
    re-checked items 3, 5, 6(b) and 20, items 16 and 19's #785 partial closures
    and the closed "Checks, not ports"; the `sims-content` notes cite
    #781 as merged.
- **Done (Batch 61 — The Door and Window Tools' Cutaway Feed, the Bob's Mesh Detail and the Light Byte, the Architecture Resize and Body-Scale State, Portrait Atlas Cells, the Cached Character Splice, the Buy Listing, `sims-game` Wave 16, Held Bones and the Wall Object Sale, `.antics` v2.32, and the Legacy `sims-vm` Retired, #790–#799):**
  - **`sims-game` Wave 15: the Door and Window Tools keep doors and
    windows drawn, leave the Roof view, and the pointer picks the terrain
    the frame shows (#790, `31cdde3ec`,
    `docs/decisions/20261204-sims-game-wave15-cutaway-door-window-and-buy-ui-followups.md`):**
    - **S2's feed (`0x4cea33`):** `Game::door_or_window_tool` is true in
      Build Mode with the Door or Window Tool (tools 8 and 9), and
      `draw_frame` sets `focus.door_or_window_tool` from it before every
      frame, so walls down and cutaway no longer hide walled objects
      there. `LotCache` already keys on the flag, which covers 1.91's
      cache flush (`0x4cf0e6..0x4cf10a`). Choosing either tool in the
      Roof view goes to Walls Up (`0x4cf10f..0x4cf120`).
    - **Buy subcategories:** a disabled choice stays chosen and lit, and
      a press on a disabled button errors (`0x50648e`, `0x506765`); the
      port already matched, and it is now tested.
    - **Ground pick:** `Game::under` reads the terrain the last frame
      drew (`Game::drawn_shape`), so a terrain edit, light change,
      restore or co-op snapshot no longer moves the pick before the next
      draw.
    - **`0x487241`:** the four door and window offset globals are never
      written, so the held offset is always (0, 0): nothing to port.
    - **Recorded, not ported:** the phone book's and family bin's
      portraits want the atlas cell (a `sims-ui` boundary, done by #793;
      a third window's member buttons, `0x549936`, take it too, with no
      `sims-game` site traced), and the Control drag `0x485a43` (done in `sims-vm` by #797).
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet is unchanged (28/28).
  - **`sims-people`: a bob keeps its own mesh detail (S4); `sims-render`:
    the light byte rounds in `f32` (R2) (#791, `09b788b41`,
    `docs/decisions/20261204-sims-people-s4-bob-reload-and-sims-render-residuals.md`):**
    - **S4 (`0x585555`):** no native code and no tree in the install
      (29,627 trees, 410,825 instructions) writes object data word 68,
      so only a forced reload rebuilds a graphic after its first build.
      For the bob that is selection placing it in a head slot
      (`0x44688c`, `0x446b6a`, `0x446e73`). `bob::Model` keeps each bob's
      meshes, built when first drawn over a holder and rebuilt after it
      was taken off or moved to another holder, and the Character
      Detail setter leaves bobs alone (`0x4e60cf..0x4e612b`), so a bob
      built below High draws its tint unblended. Limits: a taking off and
      placing with no draw between them is missed (it needs a placement
      count from `sims-vm`), a move the draw does not see is caught late,
      and an untextured bob mesh at Low was not compared with a capture.
    - **R2:** `Light::drawn_fraction` computes `fraction * 255 + 0.5` in
      `f32` (`0x4c8450..0x4c8461`, `0x4b76ad..0x4b76b9`): 127 of the
      8,388,592 fractions in [0.5, 1) draw one byte higher, 15 of them
      across a palette level; tile light bytes are unaffected.
    - **Item 14:** `0x487241` sets the grab offset to (0, 0) in every
      mode, and runs on a zoom, a rotation and a release more than 2
      pixels from the press; the `sims-game` hook is #796. **Item
      16/19:** `sims-render` opens fixed files and splits no `;` list, so
      it does not bypass `0x5c2f41`.
    - The ratchet is unchanged.
  - **`sims-sim`: the architecture resize and the body node's scale
    (#792, `ba1b0a836`,
    `docs/decisions/20261204-sims-sim-architecture-resize-and-body-scale-state.md`):**
    - **S1 (`0x4778fc`):** `World::resize_architecture` ports a shrink's
      edge clearing (`0x477940..0x477c03`: flag arrays 9 and 10, the
      floors, walls and array 3 on both levels), a grow that keeps every
      array, and the lawn regrown with seed 0 on any change
      (`World::generate_grass(0)`, so #742's generator now has a caller;
      the random streams do not move). `Interpreter::resize` resizes a
      lot with arrays as `0x415e20` does: resize, rebuild the rooms
      (`0x479d9a`), run the pending room update (`0x467094`) and
      reconcile the controllers, putting the copy back on any failure.
      Residuals: a size over 64 (`0x477c08`) and below 1 are refused;
      the arrays the port does not model (the `+0x2c`, `+0x4c` and
      `+0x58` per-level arrays and the light bytes) are not cleared; a
      shrink across a wall fails at the room rebuild and puts the lot
      back; event `0x105` is not modeled; a resize with objects on the
      lot is still refused.
    - **6b (`0x45cc8c`):** `World::body_scales` holds each person's
      applied scale; `World::sample_body_scale` runs after the person's
      tick and applies word 85 × 0.01 when word 34 is 0, the tick is a
      multiple of 10 and the scale lies strictly between 0.4 and 10
      (words 41–999); a person made or loaded, or whose animator is
      dropped, starts at the identity. The snapshot payload and the
      co-op snapshot and world hash carry it only when some body is
      scaled, so `SNAPSHOT_FORMAT` (32), `COOP_SNAPSHOT_VERSION` (3) and
      PROTOCOL 12 stay. A `Saved` read from its bytes does not hold it
      (1.91 saves none); one handed to `Lot::restore` in memory keeps it.
      Residuals: persisted stores start at the identity, including a
      `sims-game` save slot whose restore drops the payload's scales
      (kept as 1.91's load by #806, Batch 63);
      the precision at the person tick and the censor's depth position
      are unmeasured.
    - FORMAT 18, ALBUM 2; the ratchet is unchanged.
  - **`sims-ui`: portrait atlas cells in the phone book and the family
    bin's member buttons; the destination picker's keys traced (#793,
    `6fbb398fd`,
    `docs/decisions/20261204-sims-ui-portrait-atlas-dest-picker-and-residuals.md`):**
    - **Phone book (`0x5221d0`):** `PhoneBookDialog::set_caller_portrait`
      and `shown_portrait` (the caller's cell with no entries, otherwise
      the selected entry's, none without a selection); a 45×45 cell is
      blitted 1:1, keyed, at `(+10, +10)` after the phone icon
      (`0x522a5b..0x522ab7`), in the native layout only.
    - **Family bin (`0x5435ab`):** each member is a 45×68 button from the
      row's `(110, 14)`, 48 apart, its cell drawn 1:1 six pixels below
      the top; `FamilyBin::hover`, `hovered_member` and `member_cell`
      (cell 2 while hovered, else 0, `0x543287`).
    - Both are additive: `sims-game` passed the 35×41 face, so nothing
      drew differently until a `sims-game` hook passed `Faces::portrait`
      and rebuilt the family bin's row on hover (#802, Batch 62; the hand
      cursor stays open); what a click on a member does in 1.91
      was not read. Kept: the phone book shows the state message
      `0x15` settles on at once.
    - **The destination picker's keys and lots:** traced to `sims-game`
      follow-ups (corrected by #796). No 1.91 lot-mode loop read here
      disables a lot (`0x55b40a`, `0x55462c`), so the release's error on
      a lot the trip cannot visit has no source in this code; #806
      (Batch 63) traced it past message `0x10` to a message box.
    - The survey of `sims-ui`-only residuals keeps #766's tall strip,
      #768's capture-gated items and #775's narrow strip.
  - **`sims-content`: a cached character splice, the Buy listing apart
    from its text, and R1 (#794, `7b255e39b`,
    `docs/decisions/20261204-sims-content-character-splice-catalog-listing-and-r1.md`):**
    - **Splice:** `Catalog::build_with_splice_base` records the object
      cache at the characters' mount and what later files and links ask
      for; `Catalog::splice` scans only the inserted files through the
      same cache and shifts the base after them, giving exactly what a
      whole build gives (1.91 registers a neighborhood's people in its one
      object scan, `0x43c609`). It falls back to the whole build when the
      inserted files could change a later registration (a shared key, a
      searched name, a sibling `.iff.iff`, a later GUID, or a different
      base catalog). Every template neighborhood splices with no fallback
      and matches the whole build; 0.4–1.0 ms against 18–26 ms. The
      `sims-vm` hook (replace `splice_character_catalog`) is open.
    - **`BuyVisit::listed`:** the eligibility result (`0x4cd840..0x4cd86b`,
      `0x4575a1`), apart from whether the catalog text reads; wired into
      `sims-ui` by #795.
    - **R1 (`0x43a4df`):** a 3-byte name passes the `.iff` test but
      registers nothing (`0x43b89c` needs the `.iff` extension), so the
      port's `len >= 4` matches. **`0x43ba52`'s filter** was already
      closed by #769.
    - **Numbered twins (`0x5c1f62`):** a twin is read at the earlier of
      its own place and the numbered entry's. **Downloads:** one opened under a key 1.91 let go
      (`0x43ba46`, `0x465949`) is now read and checked; two downloads of
      one released key, or two that share a recorded location, stay
      unread.
    - Additive API (`SpliceBase`, `Catalog::splice`, `BuyVisit::listed`);
      the catalog registers 5,282 objects; FORMAT 18, PROTOCOL 12, ALBUM
      2; the ratchet is unchanged.
  - **`sims-ui`: the Buy matrices and the damaged-text listing read
    `BuyVisit::listed` (#795, `9ca6abbbf`,
    `docs/decisions/20261204-sims-ui-buy-availability-visit-listed.md`):**
    the availability pass (`0x5050e4`) now marks a `NeedsInteractions`
    definition with a table entry whose text does not read, #786's one
    residual; the empty-name listing stops listing a definition whose
    table is empty or missing. The installed catalog dumps identically,
    and all 448 matrix bytes still match the image. What 1.91 names a
    definition whose text does not read is not traced; the empty-name
    rule is the port's.
  - **`sims-game` Wave 16: the grab offset, the map keys, the export's
    pictures and the build tools' presses (#796, `66287b47f`,
    `docs/decisions/20261204-sims-game-wave16-grab-offset-dest-keys-export-build-sounds.md`):**
    - **Grab offset (`0x487241`):** a zoom (signal `0xf9`) or a rotation
      (`0x84`) while holding, and a refused release more than 2 pixels
      from the press (`0x486861`), drop the held object's offset; a
      scroll and a release exactly 2 pixels away keep it.
    - **Map keys:** corrects #793's table: six map screens have their own
      handler, and none plays a sound. The destination picker's Escape
      answers with no lot and Enter the hovered lot, both silent; Escape
      leaving Bulldoze (or the main map's Rezone) plays the Bulldoze
      cancel sound once (`0x57a54c`). Not changed: the port's Escape in
      the Normal mode (#806, Batch 63, made it do nothing, as on 1.91's
      six maps); what the focused child does with Enter was not read.
    - **The family web export's pictures:** recorded as a boundary. The
      export writes HTML only; `finish_full_body` stays unwired until the
      posed render (`0x592e07..0x5934ee`) is ported and the workspace has
      a JPEG writer.
    - **Wall, Pool and Water presses:** a demolishing Wall press (in
      1.91 only the Control-only mode is silent; #813, Batch 64, gave
      Shift+Control its press sound), an
      upper-floor or off-edge Pool or Water press, a dig that changes
      nothing and a removal are silent; a refused or unaffordable dig
      plays the tool's limited error (`0x48fa7b`, `0x498310`). Residuals
      at Batch 61: the Wall press's refusals did not happen in the port
      (it clamped the corner and had no support check; #802 added the
      edge and lock check, #808 the support query and #813 its hook),
      and a refused or off-lot Pool or Water press still starts the
      port's drag (#802 closed the off-edge and build-check cases; the
      removal checks stay open).
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet is unchanged (28/28).
  - **`sims-people`: skins hold their bones (opt-in); `sims-vm`:
    Control-click sells a door or window from its wall; the co-op
    restore checkpoint (#797, `7feede7f1`,
    `docs/decisions/20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md`):**
    - **Item 5 (`0x5992b3`):** `Player::pose_held` samples the layers over
      the bones a skin holds, as `0x597c4c` does; a skin is reset only
      when new (`0x5a06d4`, `0x58831d`; the port starts it at plain rest,
      not 1.91's initial walk pose), the head's turn is not held
      (`0x590b27`), and a view drawing only part of the lot holds what it
      last drew. `People::set_hold_bones` is off by default: with
      it forced on, four ratchet scenes failed because the harness poses
      only at each scene's tick. The `sims-game` hook (turn it on where
      the live loop poses every drawn frame, pose the pie's portrait with
      `posed_leaving_held_bones`, pose every update between ratchet
      scenes before re-pinning) is open. Residuals: the initial walk
      pose, loads restart at rest, superset skins, and one sample per
      animator state.
    - **Item 15 (`0x485a43`):** `Lot::buy_sell_wall_object` hides the held
      cursor, picks with `PickFor::Door` or `Window` (`0x4aa713` with 2
      or 3; Wave 15 called it a wall-cell finder), and
      `Interpreter::sell_wall_object` checks the lists (`0x48692b`) and
      `CanDelete`, refunds ×0.8 into the held object's category, records
      the undo and runs `USER_PICKUP`. It is refused under co-op;
      `coop_wall_sale_pick` returns the object for the existing
      `SellObject` (PROTOCOL 12), which credits the sold object's category
      and keeps no undo; sending it was part of the `sims-game` hook
      (closed by #802, Batch 62: the release sends the existing
      `SellObject` when the sale's checks pass). Residuals: signal `0x91`, the tool's `+0x20` total, the panel
      refresh, catalog group arming (`0x463050`; a boundary since #808,
      Batch 63, ported by #811 and wired offline by #816, Batch 64, and
      refused in co-op), the occupied-slot bypass (closed by #808, Batch 63). The
      `sims-game` press and hover hook was open (closed by #802, Batch
      62).
    - **Co-op:** a failed `restore_coop_snapshot` keeps the owed
      auto-save and the declined trip.
    - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2; the ratchet is
      unchanged (28/28).
  - **`.antics` v2.32: private trees take their callers' context; lot
    loops stay on a stepped cursor (#798, `f591a205b`,
    `docs/decisions/20261208-antics-v2-32-caller-context-and-stack-loops.md`):**
    - Behavioral mode writes a private tree that only private trees call,
      whose callers agree, in that context (`contexts_from_callers`); in
      both modes, a validated lift whose zero-local lot loop sits in a tree
      that also steps `stack_obj` itself is written with the explicit
      `while` loop instead of the zero-local `for` (`Plan::no_stack_for`).
      The compiler, lints and verifier are untouched.
    - v59 relift (1,191 objects): behavioral raw blocks 1,770 → 1,451
      (statements 1,911 → 1,585), strict 12,184 → 11,801 (15,396 →
      14,956); 105 / 79 objects improved, 0 regressed; 0 verdict changes,
      0 `Different`; the open pack is 65/65 SHA-identical to v58 and
      passes 156/156.
    - Later: strict-mode callers' context, 161 cross-context call sites
      (a compiler form), and v2.31's verifier and locals limits.
  - **The legacy `sims-vm` is removed (#799, `7bc462694`; no ADR):** 374
    files and 99,835 lines go, byte-identical to
    `legacy-final:crates/sims-vm`. #773's five open items were closed
    (#776, #777, #778, #781, #787), backlog items 1–7 are ported and item
    8 is superseded but for global 2. Every citation in `crates/` and
    `docs/` now reads `legacy-final:crates/sims-vm/<path>` (65 targets,
    all resolving), and one that named the wrong crate now cites
    `legacy-final:crates/sims-sim/src/native_wall_io.rs`. The private-path
    guards match the crate's ignored tests under any parent. With #760,
    #779 and #782, 346,424 lines of legacy crates are retired;
    the legacy `sims-sim` alone remained (removed on 2026-12-04).
  - **The legacy mining audit** (`docs/legacy-mining-audit.md`) is
    refreshed at `7bc462694`: `sims-sim`'s S1 (#792), S2 (#786, #790),
    S3 (#786, #795) and S4 (#791) are closed, as are R1 (#794) and R2
    (#791), item 6(b) (#792) and item 20's caller (#792); items 5 (#797),
    14 (#790, #791, #796), 15 (#797) and 16 (#794) are closed in their
    owning crates with `sims-game` or `sims-vm` hooks open. Nothing is
    left to mine from the crate.
- **Done (Batch 62 — Roadmap Batch 61, the Install Cache's Character Splice, `sims-game` Wave 17, `.antics` v2.33, and the Last Legacy Crate Retired, #800–#804):**
  - **Roadmap Batch 61 and the legacy mining audit refresh at
    `7bc462694` (#800, `4fc6111fd`; no ADR):** the Batch 61 entry above,
    and the audit marking the legacy `sims-sim` as having nothing left to
    mine, with its retirement criteria.
  - **`sims-vm`: the install cache splices a neighborhood's people
    through the object cache (#801, `49ae6ad20`,
    `docs/decisions/20261209-sims-vm-catalog-splice-wiring.md`):**
    - **The splice (#794's `sims-vm` hook):** `VmInstallCache` keeps
      the base build's `SpliceBase` and returns
      `Catalog::splice` of the base index with the character files
      added, in place of its own `splice_character_catalog` and its name
      tests. When the inserted files could change what a later base file
      registers, `Catalog::splice` builds the whole index itself; either
      way the catalog is the whole build's, field for field. Program and
      people reuse stay keyed to that result.
    - **What now splices:** a person file named as an earlier base
      object file, the same file in two folders, a person file named
      `Global.iff`, and a second `work.iff` or `Careers.txt` (the program
      reads the careers again; the global file stays the base's). A
      person file named as a semi-global a base link searched for, a
      sibling `<name>.iff.iff`, and a definition sharing a GUID with a
      later base definition (such as a download's) still build whole.
    - **Load order:** reused base people load the inserted winners in
      the whole load's order, so when a replaced base person and a new
      person both fail, both paths fail on the replacement; and
      `link_with_base_cache` reads the careers before it reports a
      library's parse error, so a broken `work.iff` beside a broken
      behavior reports the `work.iff`'s error both ways.
    - **Scope:** the cache's only caller is
      `StoreRuntime::from_snapshot_with_cache`, which serves cached lot
      entry and cached travel; the uncached travel base, CAF and boot
      paths build the whole index as before.
    - **Tests (installed):** every neighborhood with a `Characters`
      folder splices with no fallback and equals the whole build; the
      cached `UserData` runtime equals the uncached one; eight collision
      cases match the whole build and the uncached runtime.
    - **New public API:** `VmInstallCache::base_index` and
      `catalog_with_character_files`. The `sims-game` callers (the
      install load's second base build, `load_lot_assets`,
      `catalog_with_characters` and the faces) are an optional hook, one
      call site each; no ratchet scene would move. (#806, Batch 63, wired
      `load_lot_assets` and kept the other three on the whole build.)
    - **Kept documented:** `CanDelete`'s early return under the
      placement bypass (`0x43544c`) is shared with the Buy tool's sale,
      whose `Sell` record would have to keep the slot tree for Undo and
      Redo first. The test `an_occupied_window_is_not_sold` pins it.
      (#808, Batch 63, ported both and replaced that test.)
      Residual (older than #801): the cache's setup reads the install's
      assets in its own order, so an install with two broken files (say a
      one-byte `Sprites.iff` and `UIText.iff`) can report one in cache
      setup and the other on an uncached entry; successful loads and a
      single broken file are unaffected.
    - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2; the ratchet
      is unchanged (28/28).
  - **`sims-game` Wave 17: portrait atlas cells, held bones in the
    window, the wall object sale and the build presses' refusals (#802,
    `a5de00fd8`,
    `docs/decisions/20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md`):**
    - **Portrait cells (#793's hook):** the phone book shows each
      entry's atlas cell 0 (`0x5231d7`, `0x522a5b`) and the caller's cell
      0 when it opens for a caller (`0x523275`), shown while the caller
      knows no one; the family bin shows cell
      0 and gives the hovered member cell 2 (`0x543287`), rebuilding only
      the two entries that change. Both fall back to the bare face.
      Boundary: the hand cursor over a member (`0x542cbc`), since
      `sims-game` sets no control's cursor shape (closed by #858, Batch
      67: `NeighborhoodShell::cursor()` and `App::sync_cursor_icon`).
    - **Held bones (#797's hook):** `Session::render` turns
      `set_hold_bones` on for every game it shows, and the pie's and the
      speech balloon's portraits pose with `posed_leaving_held_bones`.
      The ratchet harness does not go through `Session`, so holding stays
      off there until the ratchet is re-pinned. The portrait test cannot
      see a portrait that writes held bones on the installed houses tried;
      `sims-people`'s own test is the one that can.
    - **The wall object sale (#797's hook), corrected to the release:**
      `0x48654d..0x4866e2` is the object tool's release handler
      (`0x4864d0`, slot `+0x2c` of `0x667cd0`), not its press, which
      corrects #797's ADR. With Control held in Buy or Build Mode and a
      door or window picked up from its wall in hand, the move hides the
      held object (offline, when its Tile Cursor stands on the lot's inner
      tiles) and marks the wall object it finds (bit 0 only: bit 4 has no
      reader, so it draws nothing); the press is silent and starts no
      drag; the release sells through `Lot::buy_sell_wall_object`, playing
      its sound only on a sale (a refused sale is silent), and the object
      stays in hand. A release with Control let go measures from the last
      ordinary press (`Game::buy_anchor`). Nothing under the panel is
      picked. In co-op the release sends the existing `SellObject` only
      when the sale's own checks pass. Residuals as #797 left them: signal
      `0x91`, the tool's `+0x20` total, the panel refresh `0x487df3`, and
      an occupied door slot under the placement bypass (closed by #808,
      Batch 63); catalog group arming (`0x463050`) also stayed open (the
      mining audit's item 15; #808 recorded it as a boundary, and #811 and
      #816 closed it offline in Batch 64, with a co-op purchase from the
      Build lists refused).
    - **Refused presses (#796's residuals):** a Pool or Water press off
      the inner edge or refused by its build check starts no drag; the Wall
      press refuses the lot's edge and, unless `move_objects` is on, a locked
      tile, playing its error sound with no drag (the port has no message
      line, so message 1 is not shown). Not ported: the Pool and Water removal
      checks (`0x48fe8b`, `0x498127`), so a removal press 1.91 refuses still
      starts a drag (#821, Batch 65, ported the checks into the planners and
      #823 plans through them, so the drag's plan is refused; closed by #847,
      Batch 66: the press runs the check and a refused removal starts no
      drag); and the upper floor's support refusals
      (`0x48b041..0x48b207`), which need `sims-vm` to export its private
      `has_upper_support` and to port the wall cursor's corner check
      `0x496cd6`. (#808, Batch 63, ported them in `sims-vm` as
      `Lot::wall_press`, and Wave 19, #813, Batch 64, wired the `sims-game`
      hook.)
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the co-op wire is unchanged and
      the ratchet's 28 scenes are byte-identical.
  - **`.antics` v2.33: calls into argless trees are written argless;
    inherit trees with raw calls are lifted again (#803, `79ff33545`,
    `docs/decisions/20261209-antics-v2-33-argless-calls-and-inherit-relift.md`):**
    - Behavioral mode (on only when the lift validates) writes a call
      into a tree that takes no arguments and is not indexed as an
      argless call: a private tree whose header gives 0 arguments in
      format 0x8001 or 0x8002, or a library tree the library files mark
      argless and `library_arities` gives 0 (read by the CLI only when it
      knows the install). Its check compares such calls without their
      operands. The equivalence assumes the calling object has temps, as
      every object the VM builds or restores does. Strict mode keeps the
      calls raw.
    - In both modes, when an inherit tree writes a raw statement and
      calls a private, non-inherit tree written in the context the caller
      would otherwise have, the file is lifted a second time with those
      trees, and the inherit trees calling them transitively, kept out of
      `context = inherit`. The second lift is kept only when every tree
      keeps its omission and verdict rank, no omitted tree comes out
      `Different`, no idiomatic tree goes raw, the file has no more
      `raw { }` blocks and strictly fewer raw statements.
    - v60 relift (1,191 objects): behavioral raw blocks 1,451 → 1,343
      (statements 1,585 → 1,476), strict 11,801 → 11,676 (14,956 →
      14,797); 58 / 17 objects improved, 0 regressed; 0 verdict changes,
      0 `Different`; the open pack is 65/65 SHA-identical and passes
      156/156. The second lift costs about 4% behavioral and 20% strict
      CPU. The compiler, lints and verifier are untouched.
    - Later: library calls with argument words, Set To Next by GUID into
      `stack_obj`, `scope` loops, `op N` and `set_headline`, cross-context
      calls between entry trees, library metadata without `--install`,
      and sharing the check cache with the second lift.
  - **The legacy `sims-sim` is removed (#804, `257011e5f`; no ADR):** 619
    files and 186,689 lines go (186,828 deletions in the PR),
    byte-identical to `legacy-final:crates/sims-sim`. #801 closed the
    `sims-vm` splice hook (item 16) and #802 the `sims-game` hooks of
    items 5 and 15; the hooks and residuals still open live in the
    workspace crates. Every citation outside the deleted tree now reads
    `legacy-final:crates/sims-sim/<path>` (33 files in `crates/`, comment
    only), and the private-path guard matches the crate's retained file
    under any parent. All ten legacy crates are now retired:
    `legacy/crates/` is gone, `legacy/` keeps only its README and
    `scripts/`, and with #760, #779, #782 and #799 this retires 533,113
    lines of legacy crates. The legacy mining audit, the salvage audit
    and the repository workflow record the removal.
- **Done (Batch 63 — Roadmap Batch 62, `sims-game` Wave 18, `sims-ui` Hover Hygiene, the Wall Press's Upper-Floor Support and the Sale's Slot Tree, and `.antics` v2.34 Phase 1A, #805–#809):**
  - **Roadmap Batch 62 (#805, `c987d1592`; no ADR):** the Batch 62 entry
    above.
  - **`sims-game` Wave 18: lot entry's catalog splice, body scales across
    save slots, the map's Escape and the picker's lots (#806,
    `1abfcfdac`,
    `docs/decisions/20261204-sims-game-wave18-lot-splice-body-scales-map-escape-picker-lots.md`):**
    - **Lot entry splices (#801's hook, one site):** with the shared
      install assets, `load_lot_assets` asks
      `VmInstallCache::catalog_with_character_files` for a lot whose
      neighborhood has people, which splices them into the cached base
      catalog (#801 measured about 1 ms against 18 to 26 ms for the whole
      build) and falls back to the whole build on a collision. It splices
      only when `InstallAssets::splice_base` holds, that is when the
      supplied base index is the cache's own (the same `Arc`, or equal
      root, mounts, resources and diagnostics); with any other index it
      keeps the whole build on that index. A lot with no people shares
      the base `Arc`s. Not guarded: an install file replaced on disk while
      the game runs (the install is read-only). The test checks parity
      with the whole build for every installed neighborhood with people
      and six collision kinds, not the speed. **Not changed, on purpose:**
      #801's other hook sites (the install load's base catalog, which
      builds in parallel with the VM cache; `catalog_with_characters` for
      the uncached opens; the shell's faces, drawn before the install
      assets load).
    - **Body scales across save slots: the drop is kept.** An in-memory
      `Lot::restore` keeps `World::body_scales`; a `WorldSnapshot` or
      `SavedLot` save slot and F9 restore every body at the identity,
      although a `WorldSnapshot` slot's payload holds the scales. That is
      1.91's own load, which starts every body node at the identity
      (`0x5a0646`; its save holds no scale); the next tenth tick samples
      word 85 again, for a person whose word 34 is 0 and whose word 85
      gives a valid scale.
    - **The map's Escape in the browse mode** now does nothing on all six
      maps, as 1.91's key handlers (`0x54c985`, `0x554de2`, `0x55c5c2`,
      `0x56220a`, `0x566cb4`, `0x56b934`) pass it over outside a tool
      mode. The port used to go back to the home map, or open the quit
      dialog on it. Escape out of a tool mode is unchanged (Wave 16's one
      cancel sound out of Bulldoze or Rezone).
    - **The destination picker's lots, traced past message `0x10`:**
      the callback posts app message `0x10`, which `0x5dad37` maps to
      window message `0x700`; `DoModal` (`0x5dab4b`) ends when that
      arrives from the modal window. The
      main map's picker (kind 8, mode `0x29`, callback `0x558f6c`) posts
      it for a community lot; a residential lot opens a message box with
      the first two strings of UIText `STR# 260` (`0x55be62..0x55bee1`)
      and keeps the picker open; any other zoning does nothing. The kind
      13 picker (callback `0x556305`) posts it for lots 93 to 98 and opens
      the message box with its own strings (`0x6f5514`, `0x6f5508`, source
      not read) for lots 90 to 92. Lot mode 2 is mask 1, so every lot
      clicks at the press. **Ported:** the press plays its click for
      every lot it hits, a lot missing from a nonempty catalog included.
      **Kept as a stand-in** (replaced by Wave 19's notice, #813, Batch
      64): a release on a lot the trip cannot visit
      still played the error sound and kept the picker open, where 1.91
      shows the message box (or, for another zoning, does nothing). The
      port's notice box drew under the picker and took input after it,
      so the message box over the picker needed the picker's draw and
      input order changed; it was left open, with the kind 13 picker's
      strings.
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet's 28 scenes are
      byte-identical. Disassembly only, no new capture.
  - **`sims-ui`: stale hover and press hygiene, and two balloon residuals
    (#807, `14098ff7c`,
    `docs/decisions/20261204-sims-ui-stale-hover-press-hygiene-and-balloon-residuals.md`):**
    - **#802's Family Bin resize residual is closed.** It was never live
      in the game: `App::sync_size` re-hovers at the pointer after every
      resize, when the pointer is in the window and no drag is held. The widget now corrects itself too: it keeps the pointer
      and the frame its hover was measured in, and its draw, press,
      release and double-click measure the hover again in a resized frame;
      the draw uses the list offset clamped to the frame's rows, as `sync`
      gives the next press; a release that ends a thumb drag hovers what
      it lands on. New: `FamilyBin::relayout`.
    - **The sweep.** Fixed, each with a test that fails with its fix
      reverted:
      - the Family Bin's wheel (and a shrinking `sync`) moves the row
        hover by slot;
      - the shop picker and the save manager light the card or row under
        a still pointer after a scroll or a selection the list follows; a
        wheel moves from the offset on show, the shop's
        `pointer_move_changed` compares what the draw lights, and
        `clear_hover` reports a change when it forgets a kept pointer;
      - the co-op lobby's tab switch keeps only the tab and Close hovers;
      - the neighborhood bar's and the camera strip's buttons draw pressed
        only while the pointer is on them (`0x5e46a2` → `0x5e475c` →
        `0x5e480a(0)`);
      - Create-a-Family and Create-a-Sim show no tooltip for the screen
        they left;
      - the photo album re-hits at the kept pointer as it draws, and
        `open` and `close` forget the pointer.
      New `clear_hover` on `CafController`, `PhotoAlbumDialog` and
      `SaveManagerDialog`. The other widgets were checked and found sound.
    - **The personality balloon's picture is portrait atlas cell 0**
      (`0x4e92a8`, shown as `(0, 0, 45, 45)` at `0x521707..0x52172a`),
      the template around the face, not the bare face; there is no
      picture without the template.
    - **The Options help balloon uses the shared balloon layout**
      (`0x50fc30` through `0x50fa95`, `0x51675f..0x51679a`): the body is
      broken by the font's line fit to 530, or 367 beside a picture (the
      port wrapped at 520 and 357), and the height is the title's line
      plus the body's lines plus 24, at least 127, with no extra 4 below
      the title. 530 and 367 are the full-width values: a window narrower
      than the 559-wide balloon narrows the text further. Settled from disassembly; #793 had listed it as needing
      a capture. No ratchet scene opens either balloon.
    - **Left open:** four optional `sims-game` host hooks (none needed
      for these fixes; all four wired by Wave 19, #813, Batch 64): re-hover after a screen switch; call the new
      `clear_hover` methods from the shell's leave, before its early
      return for an open modal; clear the neighborhood bar's press when
      the co-op lobby opens; and call `FamilyBin::relayout` from
      `sync_size`. Also left: other controls lighting while a press is
      held elsewhere (needs evidence per window class), the bar's hover
      capture (a host change; closed by #860, Batch 67), and #775's
      narrow strip and language
      0x13's balloon edge.
    - The public API grows by four methods and `sims-game` builds
      unchanged; FORMAT 18, PROTOCOL 12, ALBUM 2; `ratchet.txt` is
      unchanged (28/28).
  - **`sims-vm`: the Wall press's upper-floor support, and a sale keeps
    its slot tree (#808, `20398c301`,
    `docs/decisions/20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md`):**
    - **The Wall press's support query (#802's boundary):**
      `wall_press_at` and `Lot::wall_press` port steps 4 to 7 of the
      press (`0x48af6f`): the own tile's inner edge (`0x496cd6`, direction
      0) and lock (`0x4887a4`, open under the placement bypass). If the
      own tile fails either, an upstairs build (mode not 1) checks only
      that tile's support (`Arry 108` bit 0, `0x489260`, the port's
      `has_upper_support`, at `0x48b1d3`): `Unsupported` without it,
      `Ignored` with it. Only when the own tile passes does an upstairs
      build scan the four tiles around the corner (table `0x6e486c`, loop
      `0x48b055..0x48b140`), any one of which, open and supported, is
      enough. Without `Arry 108`, `has_upper_support` asks for an indoor
      ground-floor room below, as the wall drag does. The answer is `Drag`, `Unsupported` (message `0x20` and the
      tool's limited error sound) or `Ignored` (a silent end). The lot's
      view rotation and bypass are used; under co-op the bypass is off.
      Not modeled: step 3's skip with no cursor object (the port always
      has one), the cursor's `+0xe064` flag, and the messages (no message
      line). **Left open then, all closed in Batch 64:** the `sims-game`
      hook in `press_build`'s Wall branch and the Shift+Control press
      sound, which 1.91 plays (`0x48b1a4`: silent only in mode 1) and
      `press_build` skipped for every demolish mode (both wired by Wave
      19, #813); and `0x48b717`'s rounding in the view, which differs
      from the port's lot-point rounding on an exact half-tile tie, for
      the press and the drag alike (ported by #811, wired by Wave 20,
      #816).
    - **`CanDelete` takes the placement bypass's early return
      (`0x43544c`), replacing #801's kept section:**
      `Interpreter::delete_check` no longer refuses occupied slots with
      `move_objects` set; the port's reserved guard still comes first and
      still refuses. It reaches the Hand Tool's sale, the door and window
      Control-click sale and the Buy Mode availability queries. The
      lockstep interpreter never has the bypass, so co-op is unchanged,
      and `Lot::buy_sell` now masks the flag on an attached lot as
      `Lot::can_delete` does.
    - **A Hand Tool sale keeps its slot tree (`0x48ba19` → `0x48bb79`):**
      `Interpreter::buy_sell` keeps the pickup's children, so with the
      bypass an occupied object sells with its occupants in their slots,
      refunding only its own value. Undo puts the object back, charges the
      price, then undoes each child on its own and ignores the results
      (`0x48bd95..0x48bda8`): a refused occupant is picked up again and
      stays off the lot. Redo redoes the children first, skips a missing
      one, and picks up each one it finds, on the lot or off it. With no
      Undo object registry (`0x6e57e0`), a child ID now held by another
      GUID is left alone, Undo makes a missing child again from its GUID
      and keeps it only at its own ID, and the purge deletes a child only
      while its ID holds its GUID. When the record's own object is
      refused, the port returns at once and the Undo rolls back; 1.91
      still runs the child loop before it reports the failure.
    - **Left open:** an Undo object registry (to tell a reused ID apart);
      Move's Undo and Redo, a Buy's Redo and the snap-back, which still
      restore a slot tree whole or not at all; and the Build tools'
      bypass (their own `CanDelete` copy, `portal_group_cannot_delete`,
      and their lock test; closed by #821 in `sims-vm` and wired by
      Wave 21, #823, Batch 65).
    - **The portal group's constructor (`0x463050`): a boundary** (ported
      by #811 and wired offline by Wave 20, #816, Batch 64). It
      builds the group tile, zeroes the route-cost vector at `+0x1ac` and
      sets the portal vtable. A trial (not kept) showed that porting it
      alone opens the catalog door and window purchase, each step of
      which needs its own check against 1.91 (the wall placement test
      `0x463314`, the wall styles `0x463159`, the price and refund, Undo
      and Redo, and the Build list's arming in `sims-game`). The factory
      still refused a group's tile, so the Door and Window tools held only
      a door or window picked up from a wall.
    - Additive API (`WallPress`, `wall_press_at`, `Lot::wall_press`);
      FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
      `COOP_SNAPSHOT_VERSION` 3; the ratchet is unchanged (28/28).
  - **`.antics` v2.34, Phase 1A: behavioral lifts read like plain code
    (#809, `9902c6a67`,
    `docs/decisions/20261210-antics-v2-34-behavioral-polish.md`):**
    - **Behavioral mode, spelling only** (no language or compiler
      change; each rewrite is kept only where the object builds the same
      bytes, and every tree keeps its verdict):
      - headers leave out `format = 0x8002`, `revision = 0`, an `args` or
        `locals` count the tree's parameters or `let`s give, and
        `#[slot(N)]` on a `let` the compiler numbers the same. A tree that
        reads its frame's `param` words keeps its `args`; a local only its
        pin uses keeps the pin; `state` pins, `#[pad4]`, `kind` and
        `label` stay. A nonzero revision stays: the VM sums it into the
        per-type signatures a save keeps (`0x4026ed`,
        `Program::signature`), and 1.91 resets a type whose signature
        differs on load (`0x43a516`);
      - in a value-returning `fn`, a final `return X;` (or every branch
        of a final chain ending in `else`) is written as a bare tail `X`,
        except where `X` would read as a statement of its own;
      - an `else` opening with a one-line exit guard whose `!` covers the
        whole test, with a non-empty rest, is written `else if`;
      - an unpinned `let x: i16;` moves onto its first reference when that
        is a one-line assignment at the top level of a block holding every
        use, outside `raw { }`, and does not reorder declarations (local
        numbering follows declaration order).
    - **New lint `never_loop`** (both modes, byte-checked fix): an
      unlabelled `while`/`loop` whose body always leaves (ending in
      `return`, `return error` or an unlabelled `break`, with only
      top-level guards as other exits, no `continue` and no comments)
      becomes an `if` or its body.
      The lifter applies it in both modes, so strict text changes only
      by it (672 files, each building v60's bytes). Negated comparisons
      are unchanged (flipped only where the tree's check proves it).
    - **v61 relift (1,191 objects):** behavioral `format =` 26,169 → 57,
      `locals =` 25,900 → 7,177, `args =` 26,169 → 9,221, `return
      true/false;` 43,382 → 30,470, `} else {` then `if !(` 1,082 → 268,
      `let x = v;` / `let x: T = v;` 3,437 → 7,530; single-shot `while` 2,903 → 271
      behavioral and 2,306 → 238 strict. 0 verdict changes, raw blocks
      and statements unchanged (1,343 / 1,476 behavioral, 11,676 / 14,797
      strict), 0 gated lints. The open pack is 65/65 SHA-identical and
      passes 156/156. Behavioral lift CPU is about 7% higher.
    - **Later:** Phase 1B (typed builder arguments; landed as v2.35,
      #817, Batch 64) and Phase 2 (explicit context, v3; landed as v3.0
      Stages 1 to 3B, #827–#832, Batch 65), which also owns the 2,269
      order-blocked declarations (still open: Stage 2's live-range
      `packed` allocator, #828, is opt-in and the lifts never write it);
      `else` guards with compound or non-exit bodies (the 268 left); and
      single-shot loops holding comments.
- **Done (Batch 64 — Roadmap Batch 63, Catalog Doors and Windows and the Wall Corner Rounded in the View, `sims-game` Waves 19 and 20, `.antics` v2.35 Phase 1B, and Test-Harness Consolidation Waves 1, 2, 3 and 5, #810–#818):**
  - **Roadmap Batch 63 (#810, `1be4ac683`; no ADR):** the Batch 63 entry
    above.
  - **`sims-vm`: catalog doors and windows are made as portal tiles
    (`0x463050`) and bought through the Buy cursor, and the wall corner
    rounds in the view (`0x48b717`) (#811, `61b0d948a`,
    `docs/decisions/20261204-sims-vm-portal-group-purchase-and-view-snap.md`):**
    - **The portal tile (#808's boundary):** the group factory
      (`0x44099b`, `0x440a7e..0x440a95`) reads each tile's own word 9,
      and `construct_tile` now makes a type-8 tile as an ordinary one
      with an empty route-cost list (`portal: Some(Vec::new())`, the
      `+0x1ac` vector `0x463050` zeroes). A type-8 object made outside
      a group is still refused. The portal vtable's other slots were
      already ported for doors and windows picked up from a wall.
    - **Audited, no change needed:** the place test (`0x463314`) matches
      `portal_place_test` step by step, and the wall restyle
      (`0x463159`) matches `portal_walls` and `set_wall_style`. The Buy
      cursor then covers the whole purchase: arming
      (`buy_start_from(.., CatalogSource::Build, ..)`), the walls styled
      on hover and plain again on hide, rotate and cancel, the commit
      charged to architecture (`0x487b09`), Undo and Redo, a new
      purchase deleting every tile of an undone group, and the Hand
      Tool's sale (80% refund; its record keeps the unscaled value,
      `0x487e85`). Tested on installed data with a 1-wide door (2 tiles),
      a 1-wide window, wide windows of 4 and 6 tiles and a 4-tile door
      on a wall the test builds, each through a `Saved` round trip, plus
      a wall style other than plain refused and synthetic factory and
      co-op tests.
    - **Co-op `BuyObject` of a door** used to fault in the factory; with
      the issuer in Buy Mode, every peer now builds the same portal
      tiles, walls and funds (an install-backed test with an in-memory
      session sends the door's GUID at the `sims-vm` layer). PROTOCOL
      stays 12. The player's purchase from the Build lists in co-op is
      a different path, which #816 refuses on the client.
    - **The wall corner in the view (#808's residual):** new
      `snap_wall_corner_in_view`, `snap_wall_corner_turned` and
      `Lot::snap_wall_corner` round the view's fine point as `0x48b717`
      and `0x485f6d` do, then turn the corner to the lot and clamp it.
      They differ from `snap_wall_corner`, which is kept unchanged, only
      on an exact half-tile tie on a reflected axis (at rotation 1 the
      lot point `[128, 136]` gives `[8, 8]`, not `[8, 9]`). The terrain
      tools' rounding was not audited.
    - **Left open:** mixed groups (`is_portal_group` reads the master's
      type while the factory decides per tile; none of the installed
      data's 117 door and window groups is mixed, so only custom content
      could differ); the co-op `move_objects` mask, which #808 applied
      only in `buy_sell` (the other Buy entry points still pass the
      flag; closed by #821, Batch 65: `Lot::placement_bypass()` at every
      `Lot` Buy and Build entry point); and a co-op purchase from Build
      Mode (`BuyObject` needs the issuer in Buy Mode: allow it, or add a
      Build edit).
    - Additive API; FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM
      2, `COOP_SNAPSHOT_VERSION` 3; the ratchet is unchanged (28/28).
  - **`sims-ui` test-harness consolidation, Wave 1 (#812, `4f265a6bc`;
    no ADR):** −1,135 lines (`src/` production −804 through a shared
    `pub(crate)` `painting.rs`, unit tests −221, integration tests
    −110). The 525 test names and the assertion counts are unchanged,
    and so is the public API.
  - **`sims-game` Wave 19: the Wall press's upper-floor support, the
    `sims-ui` host hooks and the destination picker's notice (#813,
    `ae11cc3d6`,
    `docs/decisions/20261204-sims-game-wave19-wall-press-ui-hooks-picker-notice.md`):**
    - **#808's Wall press hook:** after #802's check of the raw point
      (off the edge or locked: the tool's limited error), `press_build`'s
      Wall branch asks `Lot::wall_press` at the snapped corner before it
      starts a drag: `Drag` starts it, `Unsupported` plays the limited
      error and starts nothing, and `Ignored` (a closed own tile that
      has support) ends the press silently. Only the Control-only
      mode (1.91's mode 1) asks as a demolish. The co-op press asks
      `wall_press_at` in rotation 0 without Move Objects, the rotation
      the peers plan in. **The Shift+Control press** (mode 2) now plays
      the press sound, as 1.91 does (`0x48b1a4`: silent only in mode 1).
    - **#807's four host hooks:** the window re-hovers at the kept
      pointer when the shell's new `pointer_layer()` changes (a screen,
      map or modal switch; it waits while a camera drag is held); the
      shell's leave calls `clear_hover` on the save manager, the photo
      album and the co-op lobby before its early return for an open
      modal, and clears Create-a-Family's hover and tooltip after it;
      opening the co-op lobby releases the bar's hover and press, the
      travel chrome's capture and any pressed lot; and a resize on the
      Family Bin screen calls `FamilyBin::relayout`.
    - **The destination picker's notice (#806's stand-in replaced):** a
      residential lot (zoning 1) on the main map's picker, and lots 90 to
      92 on the kind 13 picker, are refused with the message box 1.91
      runs inside the picker's modal loop (`0x4f6956`): UIText
      `STR# 260` strings 0 (title) and 1 (body) on the main map
      (`0x55be62..0x55bee1`), `STR# 261` strings 0 and 1 on the kind 13
      map (`0x554a94..0x554b0b`), read in US English when the notice
      opens and empty when the table is missing. It opens silently, is
      drawn above the picker and takes input ahead of the picker and the
      co-op status buttons (a co-op lobby opened over it is drawn above
      it and takes input first), and OK, Enter and Escape close only the
      notice; the picker keeps its hover and press, and a refusal notice
      still up closes with the picker. A visitable lot still chooses the
      destination; any other main-map lot the trip cannot visit is now a
      silent redraw; the error sound stays only for a lot
      missing from the save's catalog on another picker (a port-only
      case). **Left for a capture:** the OK button's press sound on a
      map (the port plays the shared dialog click), the box's position
      over the map, and a main-map lot whose zoning is neither 1 nor 2
      (no installed map has one, so it is untested).
    - **The body-scale save test** now gives each saved world its own
      tick count, so it checks which world each restore loaded.
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet's 28 scenes are
      byte-identical. Disassembly only, no new capture.
  - **`sims-render` + `sims-people` test-harness consolidation, Wave 3
    (#814, `a902bef44`; no ADR):** −534 lines (`sims-render` −304, all
    tests; `sims-people` −230, of which −57 production). The 524 test
    names and the assertion counts are unchanged, and so is the public
    API.
  - **`sims-vm` test-harness consolidation, Wave 2 (#815, `69a3007ee`;
    no ADR):** −2,556 lines (`src/` production −33 from two
    byte-identical helper copies, unit tests −1,158, the interpreter
    suite −1,062, integration tests −303). All 1,773 tests (395 unit,
    1,158 interpreter, 220 integration, six of them ignored) are
    unchanged. The integration suite's assertion lines fall
    2,767 → 2,758 only because `boot.rs`'s byte-identical copies of the
    `formats_later` snapshot helpers were deleted; the same assertions
    run through the shared copies.
  - **`sims-game` Wave 20: the Wall tool rounds its corner in the view,
    and Build list doors and windows end to end (#816, `c6ab9e8a1`,
    `docs/decisions/20261204-sims-game-wave20-view-wall-snap-and-portal-purchase.md`):**
    - **`0x48b717` wired:** the Wall tool's drag, hover and press call
      `snap_wall_corner_turned` in the rotation of the view the player
      sees (the lot's view rotation offline, the camera's own in co-op).
      The co-op press check and plan still read the snapped corner in
      rotation 0, so every peer agrees. Leaving co-op now calls
      `Game::sync_view` in `finish_coop_teardown`, so the first offline
      press does not snap in the session's stale rotation. The terrain
      tools' rounding is unchanged. A capture showing 1.91 rounding a tie
      differently from #811's model of `0x48b717` would reopen this.
    - **Doors and windows from the Build lists, offline:** audited end
      to end with no `sims-game` change needed (the place sound, the cut
      walls given back on hide, turn, Escape and a tool change, the
      price charged to architecture, the repeat arm, Undo and Redo), and
      tested on installed data. The Control-click sale with a door or
      window in hand refunds 80%, and its Undo record keeps that refund
      (`0x4866a8`), unlike the Hand Tool's sale.
    - **Co-op refuses them as they are chosen:** a Build list object is
      never in the Buy catalog and `BuyObject` needs Buy Mode, so
      `select_build_item` now refuses it in co-op (the Move tool's
      limited error, nothing armed, the selection cleared, a debug note),
      and `commit_buy_coop` sends no `BuyObject` for one. Before, the
      host refused it after the marker, the place sound and a cleared
      selection. Moving and selling a placed door or window in co-op are
      unchanged.
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet's 28 scenes and
      `ratchet.txt` are unchanged. Disassembly only, no new capture.
  - **`.antics` v2.35, Phase 1B: prelude engine types, typed builder
    words, dropped event locals and accurate `mut` (#817, `d628983cc`,
    `docs/decisions/20261204-antics-v2-35-behavioral-polish-phase1b.md`):**
    - **A standing design rule** (locked 2026-12-04): a pure surface
      cleanup lives once, as a `--fix` lint with a byte-checked fix that
      the lifter applies in batched rounds, never also as a
      `v2/decompile` pass. Five existing passes or parts of passes (four
      from Phase 1A and `Model::name_param_words`) are listed as
      candidates to fold into lints later.
    - **Language:** every `std::flags` and `std::engine` type is a soft
      prelude type (a file item, an import or an object's BCON table of
      the name wins), except `Height` and `Placement`, which stay
      reserved names. New verified types `PushFlags`, `HeadlineFlags`,
      `FindLocationMode` and `PushPriority`, each value read from the
      VM's primitive. A flag bit with no confirmed meaning stays a
      `T::from_raw(..)` residue, a value no variant names stays a number,
      and a mask with bit 16 (`0x8000`) stays numeric, so every shipped
      word round-trips.
      New `Headline::backdrop(b)` and `Anim::ignore_events()`.
    - **Lints:** `untyped_engine_constant` covers builder modifiers and
      typed constructor arguments; new `unread_anim_event`,
      `missing_mut` and `needless_mut`, each fix trial-built. The `mut`
      lints stand aside where they cannot see every write (numbered
      frame writes, raw blocks naming the binding, closures and the
      like), which leaves 475 behavioral and 351 strict `let`s without
      the `mut` they would add. (Batch 70: #912 retired `missing_mut`;
      the compiler now requires `mut` by the same rule, and
      `needless_mut` stays.)
    - **Fixes:** the incremental compiler's preamble check now sees
      prelude rebinds and aliases, discarded `.ignore_events()` and
      `play_events` lowerings restore their state, and `zero_temp`'s
      `Inventory` fold reads `std::engine`.
    - **v62 relift (1,191 objects):** `use std::flags`/`std::engine`
      lines 1,582 → 0 (strict 1,540 → 0); typed builder words 0 → 14,327
      (strict 10,520); numeric typed constructor arguments 5,791 → 0
      (strict 4,782 → 0); `.ignore_events()` 0 → 4,338 (strict 3,570).
      0 verdict changes, raw statements unchanged (1,476 / 14,797), 0
      gated lints. Behavioral lift CPU 2,268 s → 2,024 s. The open pack
      is 65/65 SHA-identical to v58 with one approved line
      (`open-stove.antics:42`) and passes 156/156.
    - **Later:** `Rel::..get()` as a value and other pure-out `let`s,
      `redundant_prelude_import`, three unnamed bits and Relationship
      column 3, builder words not typed yet (Headline kinds and groups,
      `Inventory` and `PlaySound` flags, `Dialog`, `ChangeSuit`), and
      folding §1's candidate passes into lints.
  - **`sims-content` + `sims-formats` + `sims-audio` test-harness
    consolidation, Wave 5 (#818, `5de256e44`; no ADR):** −652 lines
    (`sims-content` −20 production, one shared `install::resolve_with`;
    `sims-formats` −36 and `sims-audio` −596, all tests). `sims-net` was
    audited and left unchanged. The 736 test names and the assertion
    counts are unchanged, and so is the public API.
  - **Consolidation so far:** Waves 1, 2, 3 and 5 removed 4,877 lines
    with no test or assertion lost; every wave kept FORMAT 18, PROTOCOL
    12, ALBUM 2 and the ratchet (28/28).
- **Done (Batch 65 — Roadmap Batch 64, the Build Tools under the Masked Bypass and 1.91's Pool and Water Removal, `sims-game` Waves 4 and 21, Consolidation Waves 6 and 7, `.antics` v2.36 and v2.37 Phase 1C, and `.antics` v3.0 Stages 1 to 3B, #819–#829, #831, #832):**
  - **Roadmap Batch 64 (#820, `8abbc5975`; no ADR):** the Batch 64 entry
    above.
  - **`sims-game` test-harness consolidation, Wave 4 (#819, `97a432329`;
    no ADR):** −955 lines (`src/` production −19, as
    `destination_picker.rs` drops its byte-identical copy of
    `community_filter_for_lot_filter`; unit tests −605; integration tests
    −331), through shared `#[track_caller]` fixtures (`open_pack_drawn`,
    `splice_world`, `start_coop_pair` and others). The `--list` output
    is byte-identical (636 tests), and pass counts are unchanged with
    and without `SIMS_INSTALL` (lib 352, `main.rs` 38, integration 237,
    `ui_oracle_tour` 5). Assertions fall 9,010 → 9,005 only where
    duplicate opener copies of the first-tick check became one shared
    copy; every test that checked its first tick still does. The public
    API is unchanged; the ratchet is `ok` (28/28).
  - **`sims-vm`: the Build tools honour `move_objects`, co-op masks it
    at every entry point, and Pool and Water removal follow 1.91 (#821,
    `35b2e92b9`,
    `docs/decisions/20261204-sims-vm-build-bypass-pool-water-coop-mask.md`):**
    - **The co-op mask (#811's residual):** new
      `Lot::placement_bypass()` is `coop.is_none() && move_objects`, and
      every `Interpreter` a `Lot` builds takes it: Buy pickup, move, put,
      recheck and commit (18 sites), the mode change, restore, the Build
      commits and Undo/Redo. `Lot::move_objects()` still reports the flag
      itself, so the cheat survives a detach.
    - **The Build tools and the bypass (#808's residual):** every Build
      lock goes through the scene lock test `0x4887a4` (which passes under
      `0x6e4ad4`) or inlines its gate: the Wall build and room box, Floor,
      Pool, Water, the terrain vertex and Wallpaper. Wall demolition runs
      no per-segment lock; its `CanDelete` of a door or window
      (`0x495128` → `0x43544c`) passes under the bypass, while ordinary
      objects' required-edge bits still apply. The tile predicates take
      the bypass, the commit and Undo/Redo re-checks read the
      interpreter's masked flag, and new `Lot` planners
      (`plan_wall_drag`, `plan_floor_edit`, `plan_wallpaper_edit`,
      `room_wallpaper_faces`, `plan_terrain_edit`, `plan_water_edit`,
      `plan_pool_edit`) plan with the lot's definitions, view rotation
      (0 under co-op) and bypass. The free `sims_vm::plan_*` keep their
      signatures and plan without it.
    - **Pool and Water (`0x48fa7b`, `0x48fe8b`, `0x498310`,
      `0x498127`):** each validator tests the bounds and the lock on every
      tile of the drag, dry tiles included, under the bypass, and one
      refusal refuses the drag (the road-floor rule no longer applies to
      them). Pool removal refuses only a pool fixture (master OBJD word
      69 == 7, `0x4900c4`), on any tile, bypass or not; Water removal
      refuses any ground object on any tile. Grass paints a locked tile
      (`0x4848ef` tests only the inner bounds). A Pool removal's Undo
      restores the pool under the ordinary objects it left (`0x48f304`
      runs no validator), with a port guard against a person on the
      tile. The free Pool planner has no definitions, so it still refuses
      any object on a pool tile.
    - **Left open:** the commit re-checks cover only the Pool and Water
      tiles a plan turns wet or dry, so a plan made under the bypass can
      still commit over an unchanged locked tile (closed by #853, Batch
      67: the plans carry their rectangle and the commit re-walks it);
      terrain, Pool and Water Undo/Redo re-check with the current bypass,
      so an edit made under it may not undo once it is off (older than
      this change; Pool and Water closed by #856, Batch 67, whose history
      reads no lock, as 1.91's does; Terrain closed by #864, Batch 68);
      the port's
      per-segment demolition lock; the road floors and the grass
      exclusions; report items 5–18 (the dig and paint whitelist, the
      directional wall rule, Water flatness (closed by #869, Batch 68),
      incremental masks and
      coping, press timing and sound, the refund rounding, preview
      eligibility); a reserved-object portal that plans under the bypass
      and fails at commit (no installed portal has one); and
      `cTileTool`'s own lock edits.
    - Additive API; FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM
      2, `COOP_SNAPSHOT_VERSION` 3; the ratchet is unchanged (28/28).
      Static trace only, no live replay.
  - **`sims-sim` consolidation, Wave 6 (#822, `5e7610a21`; no ADR):**
    −131 lines in `sims-sim` (36,182 → 36,051: production −64 through a
    shared `read_expected` guard for checked neighborhood writes, the v1
    autosave body decode, `commit_labelled` and the dense page scan;
    integration tests −67). `sims-core`, `sims-cli` and `sims-viewer`
    were audited and skipped (no block worth sharing). The 305 test names
    across the four crates are byte-identical, the assertion counts are
    unchanged, and so is the public API.
  - **`sims-game` Wave 21: the Build tools plan through the lot, with its
    masked bypass (#823, `1dfd9d6ab`,
    `docs/decisions/20261204-sims-game-wave21-lot-build-planners-and-bypass.md`):**
    - **#821's hook:** every Wall, Floor, Wallpaper, Terrain, Water and
      Pool hover and press in `game/build_mode.rs` plans through the
      lot's `plan_*` (13 call sites; the Roof tool's planners take no lock
      and are unchanged). They gain the placement bypass, the lot's
      definitions (Pool removal refuses only a pool fixture) and its view
      rotation, 0 while co-op is attached. A joining peer plans as if
      offline until its lot attaches; its release goes through the strict
      co-op commit, so the difference never reaches the shared lot.
    - **The press gates:** the Wall press gate (`wall_press_open`,
      `0x48af8b..0x48afc4`) takes `Lot::placement_bypass()` in place of
      the raw flag, closing #821's note that a co-op client with the cheat
      on could start a drag the strict press refuses. The Pool and Water
      presses read the plan, so a fresh dig or paint over a locked tile is
      refused, dug with the bypass, and refused again under co-op.
    - **Tests** (`game::tests::build_bypass`): a locked tile through each
      drag strict, with the bypass and under co-op; the Wall tool
      demolishing an undeletable window only under the bypass (installed);
      a Pool removal around an ordinary object with Undo and Redo; and a
      removal refused around a pool fixture (installed). Three of the four
      fail with the free planners.
    - **Left open:** #821's residuals (its whole-drag commit re-check and
      Pool and Water history closed by #853 and #856, Batch 67); and the
      removal press (a Pool or
      Water removal, or a press on a tile already dug, still starts a drag
      whose plan may be refused, where 1.91 refuses silently at the press,
      `0x48fe8b`/`0x498127`; #821's items 11–15; closed by #847, Batch 66,
      which runs the validator at the press). A co-op Pool or Water
      command, or a trace of the press reading the bypass outside its
      validator, would reopen this.
    - FORMAT 18, PROTOCOL 12, ALBUM 2; the ratchet's 28 scenes and
      `ratchet.txt` are unchanged.
  - **`.antics` v2.36, Phase 1C-1: compile-time block `const`,
    lowering-proven negations, `if` chains as `match`, positional
    parameters and VM-verified engine words (#824, `5baef8273`,
    `docs/decisions/20261204-antics-v2-36-behavioral-polish-phase1c-1.md`):**
    - **Block `const` is a compile-time constant (the phase's one
      breaking change):** it takes a literal, constant, enum or BCON
      path, or tuning field; a run-time `if`/`match` selector or a tuple
      `const` is an error naming `let`. The translator's `const ARM_N`
      ladder is retired; `inline_selector_spellings` moves a chain into
      the one operand its arms differ in, where the bytes match.
    - **Lints:** `negated_comparison` reads lowering's own liveness notes
      (`note_negation`), and is withheld under a pending cleanup, for a
      loud copy in another object, and where a proof trusted an extern
      BCON read; a flag operation counts as quiet only with a literal bit
      in 0..=16 (a soundness fix: `sims-vm` traps outside it).
      `collapsible_if_chain` becomes a byte-checked fix to `match` (BCON
      entries are now `match` patterns; `match_spellings` is retired).
      New `prefer_positional_param` turns top-level `#[param(N)] let`s
      into parameters and spells callers' `f(temps)`.
    - **Engine words** named only from `sims-vm` code (with `sims-ui`,
      `sims-formats` and `sims-sim` where noted): object words 3, 9, 21,
      23, 24, 45–48, 52, 53, 63 and 67, person words 25, 40, 63, 64, 78
      and 80, ten definition words, and `ObjectFlags2::Window`/`Door`.
      Left numbered: words no code gives a meaning, the expansion bits
      (product names only), interest words and word 74's bits (waiting on
      syntax).
    - **v63 relift (1,191 objects):** run-time block `const` selectors
      2,004 → 0 (strict 1,295 → 0) and ladders 1,925 → 0; `#[param(N)] let`
      2,718 → 504 (strict 3,363 → 258); `match` 1,870 → 2,363 (strict 423 →
      608); negations rise about 3% where specialized copies are written out
      per arm. Behavioral verdicts unchanged; strict moves 7 trees to
      identical and has 372 fewer `raw {` blocks (11,676 → 11,304). 0 gated
      lints; the open pack is 65/65 SHA-identical to v58 and passes 156/156.
    - **Later:** fold the translator's `match_chain` into the lint;
      enum-typed word renames (`data[1]` as `facing`); the remaining
      `#[param(N)] let`s (closed by Stage 3B, #832); template-inherited
      callers; resolving an unused block `const`; lowering's own extern
      BCON fault assumption; CRLF sources.
  - **`.antics` v2.37, Phase 1C-2: `for event in Anim::..`,
    object-iterator combinators and void `fn`s (#825, `7597a54c4`,
    `docs/decisions/20261204-antics-v2-37-behavioral-polish-phase1c-2.md`):**
    - **Language:** `for event in Anim::..` lowers to the step loop (`for
      _` needs `.ignore_events()`); `.find`, `.any` and `.take(n)` on
      the object iterators lower to their `for` loops (`.take(n)` reads
      `n` once, refuses `take(0)` and jumps that could skip its count).
      Every change adds a spelling; all v2.36 source builds the same
      bytes.
    - **Lints:** new `manual_anim_loop`, `manual_any` and `prefer_void_fn`,
      each byte-checked and applied by the lifter. `prefer_void_fn`
      replaces the decompiler's `void_const_helpers` and runs in both
      modes.
    - **v64 relift:** `for event in Anim::..` 566 behavioral (221 of them
      `for _`) and 179 strict; 84 search loops in each mode became
      `.any` (57 over `lot.sims()`, 13 over `lot.objects()`, 14
      `SetToNext::guid` loops); `.find`/`.take` have no byte-identical
      source (0). 11 behavioral trees nothing in their file calls keep
      `-> bool`. Verdicts and `raw {` blocks unchanged, 0 gated lints;
      open pack 65/65 and 156/156.
    - **Later:** `.take(n)` from `inc_lt` loops, `.any` from the `person`
      and `all` cursor loops, `prefer_void_fn` with the library audit's
      entry list and per-object scans, and combinators on other
      iterators.
  - **`sims-antics` consolidation, Wave 7 (#826, `7eb1533fc`; no ADR):**
    −1,806 lines (`src/` production −81, from `house.rs` sharing
    `manifest.rs`'s TOML getters and `v2::lint` sharing `v2::lower`'s
    `pure_const_bool_lit`; integration tests −1,725 through shared
    `v2_helpers.rs`, `equiv_helpers.rs` and `open_pack_helpers.rs`). The
    `--list` output is byte-identical (2,070 tests); assertions fall only
    by the deleted duplicate helper bodies (every one attributed, no test
    body touched). No public item changed; the open pack is 65/65 and
    156/156.
  - **`.antics` v3.0 Stage 1: explicit capability contexts, `me`/`sim`
    references, common tails and range patterns (#827, `4f7e1bcd7`,
    `docs/decisions/20261204-antics-v3-stage1-explicit-contexts-and-range-match.md`):**
    - **Contexts:** a tree, hook, guard or `run` handler may declare
      `lot: &Lot`, `world: &World`, `neighborhood: &Neighborhood` or
      `advert: &mut Advert` (each `&` or `&mut`), and callers pass them
      by name. They take no frame or argument word, so the bytes are
      the ambient form's. Declaring any one checks all four, from one
      needs walk that lowering, the check and the lifter share
      (including raw blocks read from their tokens).
    - **`me: &mut Actor`/`&Actor`** replace `context = inherit`, and
      `sim: &mut Sim`/`&Sim` state the Sim's mutability; `&Actor` and
      `&Sim` refuse any store, `&mut` borrow, primitive or foreign tree
      call (deliberately conservative).
    - **Lints:** the lift's own `explicit_contexts` (all or nothing per
      object, not reported on hand-written source until Stage 3),
      `hoist_common_tail` (a shared `return X;` written once after the
      chain), a polarity-aware `else` guard collapse, and
      `collapsible_if_chain` on `<`/`<=` ladders, whose fix is a `match`
      with Rust range patterns (`..hi`, `..=hi`, `lo..hi`, `lo..=hi`).
    - **v65 relift:** `context = inherit` 5,529 → 0 and `sim: Sim`
      9,152 → 0 (strict 5,080 and 8,393 → 0), about 12% of runners
      read-only; 11,232 behavioral trees declare the lot (3,624 `&mut`);
      159 behavioral and 89 strict ladders became range `match`es.
      Verdicts and raw counts unchanged per object, 0 gated lints; open
      pack 65/65 and 156/156.
  - **`.antics` v3.0 Stage 2: the `unsafe { }` quarantine, pin drops and
    the `packed` allocator (#828, `19305f80b`,
    `docs/decisions/20261205-antics-v3-stage2-allocators-temp-promotion-and-raw-quarantine.md`):**
    - **`unsafe { }`** marks code that names raw registers on purpose: it
      emits no node, its statements stay checked, and only the purity
      lints go quiet in it. New `raw_register` and `unused_unsafe`, the
      lift's `quarantine_raw_registers`, and `lint --deny-raw-registers`
      (report-only in Stage 2). The behavioral lift wraps 21,919 blocks:
      `temp[N]` outside quarantine 32,702 → 359.
    - **Verifier-checked pin drops** (`Model::unpin_slots`): an
      `Identical` tree stays identical, an `Equivalent` one stays proven,
      and an `Inconclusive` one is proven against the build before the
      pins went (the relative proof). `#[slot(N)] let` pins 12,764 →
      7,290 and `locals = N` headers 7,198 → 5,015.
    - **Opt-in `#[bhav(packed)]`** (`.air` `packed: true`) packs a tree's
      named locals by live range (`verify::pack_locals`, rechecked by
      `renamed`); pins, dirty slots and a Random Number destination keep
      their words, and it never spills. The lifts never write it, so the
      2,269 order-blocked declarations of v2.34 are still not freed.
    - **Stage 1 follow-ups:** incremental trials rerun the context check
      instead of falling back, and a raw primitive `op N` is decoded with
      the verifier's operand table (closing an unsoundness: `op 8`
      writing a global needed no `world`). Temp promotion's relative arm
      promoted nothing (34,064 temp mentions before and after) and was
      not shipped.
    - **v66 relift:** 0 verdict changes, 0 `raw {` regressions; strict
      output byte-identical to v65; behavioral lift about 16% slower; open
      pack 65/65 and 156/156.
  - **`.antics` v3.0 Stage 2B: cursor handles, `#[stack_obj]`
    parameters, multi-value returns, typed `extern mod` contexts and
    expression `unsafe` (#829, `963e7572c`,
    `docs/decisions/20261205-antics-v3-stage2b-cursor-multiret-extern-abi.md`):**
    - **The compiler-managed cursor:** `let o: Object = E;` handles and
      `#[stack_obj] o: Object` parameters desugar to the cursor before
      lowering, with saves where a stretch crosses a move. The lift's
      `cursor_handle` (also `lint --fix --cursor-handles`) names each
      stretch and promotes entry reads object-wide. `#[ret(stack_obj)]`
      is refused: a tree returns an object as `#[ret(temp = N)] ->
      ObjectId`.
    - **Multi-value returns** (`#[ret(temp = [a, b])] -> Option<(T,
      U)>`, bound as tuples), **typed `extern mod` contexts** (inferred
      for each catalogued global to a fixed point; 2,682 of 3,575 typed)
      and **expression `unsafe { expr }`**. No lifted tree qualifies for a
      tuple (0 written).
    - **v67 relift:** behavioral `stack_obj` outside quarantine 91,853 →
      40,191 (−56%), with 6,496 `#[stack_obj]` parameters and 13,555
      handles; `temp[N]` outside 359 → 130, `.data[N]` 54 → 0. 0 verdict
      changes, strict byte-identical to v66; open pack 65/65 and 156/156.
      Two review rounds hardened the desugar for hand-written handles
      (interleaved handles, save-name capture, `defer`, raw jumps and
      writes, template calls); no lift proposal had changed bytes.
  - **`.antics` v3.0 Stage 3A: objects as structs, traits, `impl Object
    for` and interaction attributes (#831, `c2f009bed`,
    `docs/decisions/20261205-antics-v3-stage3a-struct-trait-impl-object.md`):**
    - **Item forms** (non-breaking; each desugars to the v2 declaration
      it means): `struct` fields as states (`_pad_N` padding), `impl
      Default for` or `#[derive(Default)]` for `init`'s values, `impl
      Object for` with associated-const catalog metadata and the hooks,
      `pub trait T: Object` for templates, `#[interaction(..)]` and
      `#[functional(..)]` on methods or on `#[bhav] fn`s, `#[bitflags]
      enum`, and `SCREAMING_SNAKE_CASE` consts.
    - **Migration:** the `v3_items` fix and `lint --fix --v3`, kept only
      where every file builds the same bytes; it refuses (with a reason)
      what the struct form cannot spell. The lift writes the interaction
      table as attributes where it reads back the same, and moving inline
      helpers now cross module signatures (Stage 2B's carry-in).
    - **v68 relift:** every file in v3.0 item form (1,191 `struct` +
      `impl Object for` per mode, 0 `state`s, 45,127 lowercase consts →
      0); 272 files carry 1,010 `#[interaction]` attributes, 472 keep the
      TTAB comment. 0 verdict changes; open pack 65/65 and 156/156 on
      disk in v2, with `open_pack_migrates_to_the_same_bytes` checking
      its v3 form byte for byte.
  - **`.antics` v3.0 Stage 3B: the cutover, `sims-antics migrate` and
    the open pack in v3.0 (#832, `663184dbc`,
    `docs/decisions/20261205-antics-v3-stage3b-cutover-and-open-pack.md`):**
    - **Breaking:** `object`/`template`/`bitflags`, `context = inherit`,
      by-value `sim: Sim`, `.play_events(|event| ..)` (now `for event in
      Anim::..event_param()`) and `#[param(N)] let` (now positional
      parameters or `unsafe { param[N] }`) no longer parse outside the
      lift's internal legacy scope; each error names the v3.0 spelling
      and `sims-antics migrate`. Contexts are always checked, and `lint`
      denies a raw register outside `unsafe { }`/`raw { }` by default
      (`--allow-raw-registers` relaxes it); the lift quarantines the
      cursor in both modes. New `menu_id` key on `#[interaction]`.
    - **`sims-antics migrate`** (`--dry-run`, `--text`): the item
      migration then `cutover_texts` across the pack, built again from
      memory through a `SourceOverlay`; nothing is written unless every
      IFF, the FAR and the sound bank match, and each file is replaced
      whole with every write put back on a failure. Symlinks are refused.
    - **`std` and the open pack in v3.0:** all 25 sources (20 objects, 5
      traits, 35 interactions and 2 functionals as attributes), 65/65
      files SHA-identical to v58, 7 gates clean, 156/156 tests, and
      `migrate --dry-run open-pack` lists nothing.
    - **v69 relift:** 0 files with a retired form in either mode;
      `.play_events` 2,068 → 0 (2,068 `event_param` loops) and
      `#[param(N)]` 504 → 0 (strict 383 and 258 → 0); 91 files gain
      `menu_id` (363 files with 2,236 attributes, 381 keep the TTAB
      comment); no `stack_obj`, `temp`, `local` or `param` word outside
      quarantine. 1,191/1,191 files per mode pass `check`, `fmt --check`,
      the default `lint` at 0 errors and `lint --fix --dry-run`; 0
      verdict changes.
    - **Left open:** `migrate` adds no contexts, rewrites no
      `#[param]`, and does not migrate template aliases, `guard ..;`
      bodies or some state shapes (the v3.0 open pack was migrated by
      hand); the two-argument `play_events(&mut var, ..)` has no v3.0
      spelling; the incremental split knows only v2 `object "`, so v3
      files take the full build; contexts for raw code stay coarse; and
      the retired forms live on inside the lift until its generator
      writes v3.0 directly. (Batch 66, #836: the lift writes v3.0
      natively and the incremental split reads the v3 layout; `migrate`
      is deleted, so its gaps are moot.)
    - FORMAT 18, PROTOCOL 12, ALBUM 2 and `ratchet.txt` are unchanged
      across v2.36 to Stage 3B (no crate but `sims-antics` changes).
  - **Consolidation complete:** Waves 1 to 7 (#812, #815, #814, #819,
    #818, #822, #826) removed 7,769 lines across 14 crates (`sims-net`,
    `sims-core`, `sims-cli` and `sims-viewer` audited and left as they
    were). No test was lost, and every assertion that went was a deleted
    duplicate helper's copy; every wave kept FORMAT 18, PROTOCOL 12,
    ALBUM 2 and the ratchet (28/28).
- **Done (Batch 66 — Roadmap Batch 65, the CI Cache and Build Profiles, `.antics` v3.1 Waves 1, 2A, 2B and 2C and the Lift Speedups, Open-Pack Waves 1 and 2, Current-Only Internal Save Formats, Compact `.redb` Saves, and the Pool and Water Presses' Check, #830, #833–#850):**
  - **Roadmap Batch 65 (#833, `ed5671455`; no ADR):** the Batch 65 entry
    above.
  - **Build and CI velocity (no ADRs; no test or assertion removed):**
    - **The compiled-dependency cache (#830, `3fe934fa8`):** the `rust`
      job's `actions/cache` of `~/.cargo/registry` and `~/.cargo/git`
      becomes `Swatinem/rust-cache` (v2.9.3, pinned by SHA), which also
      keeps compiled dependencies in `target/`; `CARGO_INCREMENTAL: 0`;
      and `rustup default 1.99.0` so the cache keys on the pinned
      compiler. #837 (`fa6ea5f95`) adds `key: hashFiles('Cargo.toml')`,
      since rust-cache v2.9.3 leaves a virtual workspace's root
      `Cargo.toml` out of its key and #835's profile change restored a
      stale cache (12 m 38 s of rebuilt dependencies, then no save).
    - **Faster tests (#835, `caed924b7`):** dependencies build at
      opt-level 2 (`[profile.dev.package."*"]`; plain workspace builds
      stay at 0), with debug assertions and overflow checks kept.
      `stage_open_pack` keeps the finished open-pack image (every staged
      file, the WAV bank and the starter Sims) in an in-process LRU
      (4 entries, 32 MiB), keyed by a SHA-256 of the pack's paths and
      every file's full contents; a hit writes a fresh staging directory
      of its own. Nothing is cached for a pack with `[dependencies]`, a
      symlink or special file, over 4,096 entries or 64 MiB, or a file
      that changes while read; a miss compiles a private snapshot of the
      hashed bytes, and a failed build is never kept (15 new unit tests).
      The open-pack two-peer soak went 38.1 s → 3.2 s and `sims-game`'s
      lib tests 141.2 s → 11–15 s (both at the `[profile.test]`
      opt-level 1 that #844 then narrowed).
    - **The size-optimized `[profile.dist]` (#838, `20e21d4e3`):**
      inherits `release` with fat LTO, one codegen unit,
      `panic = "abort"` and stripped symbols; dependencies and
      `sims-antics` build at `opt-level = "s"`, every other workspace
      crate at 3. `sims-game` 45,584,624 → 18,641,664 bytes (−59.1%;
      `cargo build --profile dist -p sims-game`), with byte-identical
      PNGs at 0 and 20,000 ticks and CPU within noise (about +5 ms at
      startup, where the open pack compiles). `[profile.release]` is
      unchanged, and `sims-game` takes `sims-antics` with
      `default-features = false`. Not touched: an open-pack run stops at
      tick 26,281, when one object's tree runs out of its instruction
      budget.
    - **Selective test optimization and a parallel CI (#844,
      `a727c9710`):** `[profile.test]` is back at opt-level 0, with
      opt-level 1 only for `sims-vm`, `sims-sim`, `sims-render`,
      `sims-ui`, `sims-formats`, `sims-content`, `sims-audio` and
      `sims-people` (`sims-antics`, `sims-game`, `sims-net`,
      `sims-core`, `sims-cli` and `sims-viewer` stay at 0). The full
      workspace's build and test CPU fall 1,223 → 766 CPU-s (−37%; wall
      about half at `-j4`, on a loaded machine); the soak keeps about
      #835's 10× (3.4 s). Each OS's single job becomes `Rust lint and
      docs` (fmt, clippy, the five rustdoc builds) beside `Rust tests`,
      taking about 2 minutes of checks off the critical path; CI now
      starts four Rust jobs, so macOS jobs may queue. The Ubuntu job
      already links with `rust-lld` (the default since Rust 1.90).
  - **`.antics` v3.1 Wave 1: one engine-field table, hook labels and
    callback entries, leaner headers and read-only primitives (#834,
    `8d7c4eee0`,
    `docs/decisions/20261205-antics-v3-1-wave1-fields-hooks-headers.md`):**
    - **One engine-field table**, checked against the VM, drives
      lowering, lint and lift, so they can no longer disagree about an
      engine word's name or type.
    - Push Interaction takes its object from a named `let` local
      (`.air` refuses a local object without flag 0x02);
      `negated_comparison` works inside `unsafe {}` and on `||`/`&&`
      leaves; hooks keep their labels and callback trees carry
      `#[functional(..)]`/`#[callback(..)]` entries, so `OBJf`
      round-trips; behavioral lifts drop redundant `args`/`locals`
      headers; and `&Actor`/`&Sim` admit a table of read-only
      primitives, each with a `sims-vm` citation.
    - **Review fixes (two Sol rounds):** Find Best Object and the Generic
      Sims Calls that run object code count as callback primitives (the
      exempt routines are listed); Get Distance To and person-data writes
      read the object-type word (word 9), compared by GUID; a read of
      data word 25 counts as a runner write. A file-wide "definitions
      must match byte for byte" rule was rejected (the lifter does not
      rebuild installed `OBJD`s, so it lost every verdict). Documented
      limits: runner aliases through `stack_obj`, an `OBJD` difference
      counted object-wide, and callbacks run by a store that selects
      another Sim.
    - **v70 relift (1,191 objects):** 0 Different, `raw_up` 0; 179
      trees newly proven and 45 newly unproven, all from the soundness
      fixes. Behavioral Identical 1,153 → 1,186 and Equivalent 6,393 →
      6,494; strict 4,814 → 4,852 and 2,732 → 2,828. The open pack is
      65/65 SHA-identical to v58 and passes 156/156.
  - **`.antics` v3.1 Wave 2A: a native v3.0 decompiler, the legacy stack
    deleted and a faster lift (#836, `ecb18708a`,
    `docs/decisions/20261205-antics-v3-1-wave2a-native-v3-delete-legacy-speed.md`):**
    - **The lift writes v3.0 natively** (`struct`, `impl Object for`
      with catalog consts and lifecycle hooks, `impl Name` members), and
      the incremental splitter splits the v3 layout, closing #832's two
      lift items.
    - **The legacy stack is deleted (net −4,163 lines in
      `crates/sims-antics/`):** `v2/cutover.rs`, `v2/migrate.rs`,
      `sims-antics migrate`, `lint --fix --v3` and the `v3_items` lint,
      the `object`/`template`/`bitflags` parsers and the source overlay.
      The retired forms are still refused, each error naming its v3.0
      spelling; `LegacySyntaxGuard` becomes `LiftSyntaxGuard`, covering
      only the lift's intermediate tree-signature forms. A pack in the v2
      item spelling can no longer be migrated by this crate (every pack
      in the repository was already v3.0), so #832's `migrate` gaps are
      moot.
    - **Speed:** a process-wide `finish_body` memo, a per-thread build
      memo (hits still charge the trial budget), a `OnceLock` cache of
      parsed `std` modules and incremental trials for `#[stack_obj]`
      changes and `std` imports. v70 → v71 (`--jobs 12`): behavioral
      4:47.7 → 2:55.7 (1.64× wall, 1.69× CPU), strict 4:25.2 → 3:18.5
      (1.34×, 1.42×), short of the 3–5× target; hook edits and the lint's
      baseline builds each still cost about 18% of a profile.
    - **Review (one Sol round):** three soundness blockers where an
      incremental trial could accept what the full build refuses, all
      fixed: changed callback/functional attributes, a `std` import
      taking a tree's name, and `#[stack_obj]` detection now build in
      full.
    - **v71:** 0 verdict moves tree for tree (behavioral 1,186 / 6,494 /
      18,525; strict 4,852 / 2,828 / 18,525); the open pack is 65/65
      SHA-identical to v58 and passes 156/156.
  - **`.antics` v3.1 Wave 2B: language honesty, behavioral cleanups and
    a shared test pack (#839, `f76ec7839`,
    `docs/decisions/20261205-antics-v3-1-wave2b-honesty-behavioral-cleanups.md`):**
    - **`random` never fails:** `random(..)?` and a draw used as a
      condition are compile errors (`RANDOM_NEVER_FAILS`). `place =
      random(n);` compiles to one Random Number node only into an `i16`
      local or `temp[0..=7]`; any other place keeps the draw-then-assign
      form, since the node checks its destination before drawing. Strict
      lifts stay byte-exact through a `dead_false = error` pin, and the
      new `loop_draws = break` header covers `while random` loops.
    - **New lint `unconditional_trap`** (`random(0)`, division or
      remainder by a literal 0, flag indices outside `0..=16`).
    - **Behavioral mode:** Identical and Equivalent are one proven
      standing (lifting the Identical freeze); `short_same_exit_guard`
      is behavioral-only and kept only when relatively proven; void
      `fn`s through a dead `?` rest on the per-build, behavioral-only
      verifier fact `never_false_trees`.
    - **`const SOUNDS: &[Sound]`** on `impl Object for` (FWAVs written
      and named in id order; the lift moves sounds no code names into
      it), an `unused_decl` autofix for pure private `const`s (never a
      positional `#[bcon]` entry), one `OnceLock`-compiled open pack
      shared by the tests, and a `BrokenPipe` CI flake fixed.
    - **v72 relift:** strict Identical 4,852 → 7,299 and Equivalent
      2,828 → 381; behavioral 1,186 → 1,128 and 6,494 → 6,552 (a net 58
      trees moving to Equivalent, as intended); `random(..)?` 2,941 → 0
      (strict) and 3,808 → 0 (behavioral). 0 Different and 0
      proven → inconclusive in either mode; raw-ups in 5 strict and 3
      behavioral files, none changing a verdict.
    - **Left:** the 4 trees mixing `while random` with `loop { slot =
      random(..) }`, double negations `short_same_exit_guard` writes as
      `!(..)`, and 3 unprovable behavioral trees whose draws stay raw.
  - **`.antics` v3.1 Wave 2C: asset overlay, library actions, `pub fn`
    and attribute field names (#842, `960267108`,
    `docs/decisions/20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md`):**
    - **Asset overlay:** `build --overlay <base.iff>` places a compiled
      object inside the original's asset envelope (the source owns
      private code and constants; tables and `OBJf` match by GUID; text
      and sound by ID; the base owns the rest with its resource-map
      keys), and `lift --overlay` checks each tree inside that envelope.
      A base the overlay cannot reproduce is refused (`check_base`); 0
      originals were refused. A plain `build` still writes the whole
      object from the source, and the source header says which claim it
      carries.
    - **Library actions:** `#[interaction(.., action = globals::f)]` on
      the inherent `impl`, its `extern mod` path checked against the
      semi-global link (35 lifted files, 157 entries).
    - **`pub fn`** changes no byte and is refused on `impl Object for`;
      a pack refuses a by-name run into another object's private tree;
      `dead_code` applies only to objects that declare a `pub fn`, so
      legacy and open-pack files stay warning-free; `--prune-dead` is
      deferred. **`STR#` 256 field names:** 30 fields in 8 files.
    - **v73 relift (`--install --overlay`):** strict 24,201 Identical /
      1,909 Equivalent / 95 inconclusive / 1 omitted / 0 Different;
      behavioral 2,797 / 23,313 / 95 / 1 / 0. That is 26,110 of 26,205
      trees proven (99.64%), inconclusive 18,525 → 95, with 0 trees moved
      from proven to inconclusive and raw trees and statements
      unchanged. The 95 are in two files, both older than this wave: 85
      in a catalog controller whose base variant has its own `load`
      callback the source cannot give a shared table, and 10 (+1
      omitted, a 224-argument format-0x8001 `BHAV` v2 cannot spell) in a
      service-person file. New `dead_code` warnings: 1,848 (strict). The
      built open pack (rebased on #840) is 73/73 SHA-identical to
      `main`'s build and passes 300/300.
  - **`.antics` v3.1 lift speedups: incremental hook trials and
    `sims-antics check-corpus` (#850, `5fe8bb6ee`,
    `docs/decisions/20261206-antics-v3-1-lift-speedups-check-corpus.md`):**
    - **Incremental hook trials:** a trial re-lowers a lifecycle hook
      whose body alone changed; a field, catalog const, `SOUNDS`, the
      trait header or a hook's signature or attribute still builds in
      full. Review fixes: the no-context shortcut applies only under
      `LiftSyntaxGuard`, a base refuses trials under other modes, a
      slice that reads a `const` item falls back, and trials follow the
      full build's order (so the first error reported is the file's).
    - **`sims-antics check-corpus <path...> [--jobs N]`** runs `check`,
      `fmt --check`, `lint` and `lint --fix --dry-run` on every file in
      one process, loading `std` once, with results matching the four
      commands per file (an integration test covers every pass and fail
      case): 21.4 s behavioral and 22.0 s strict at `--jobs 8`, 0
      failures.
    - **v74:** verdicts match v73 object by object, and the lifted text
      is byte-identical in all 1,191 files in both modes. The gain over
      `main` is small (0.1% behavioral and 5.2% strict user CPU; about
      28% on the six-object trace that motivated it).
    - **Not done:** incremental lint baselines (about 5% of relift CPU,
      and a rebased base must remap five kinds of per-unit facts; a
      mistake would change the lifted text).
  - **Open pack Wave 1: routed Sims, richer interactions, tuned autonomy
    and the Go Here floor marker (#840, `df9b57571`; no ADR):**
    - Every open-pack entry walks the Sim over first (`approach` /
      `approach_near`) and gives up cleanly when the walk fails. Richer
      clean-room behaviors across all 20 objects: seats, a cot and a
      double bed with synced sides, plumbing, per-cycle progress at the
      TV, lamp and books, the phone, mail, door and trash (scraps through
      the bin's dispose functional), and a kitchen chain from the fridge
      through the counter and stove, with plated meals, scorching, grime
      and crumbs. Autonomy has its word, score curves and ad minimums;
      player-only entries advertise 0.
    - **The Go Here floor marker in `sims-game` (#751's press hook):** a
      Live-mode press that finds no object, with a person selected, puts
      down the marker (`0x7c4`, through `sims-vm`'s
      `Lot::place_floor_marker`) and opens its pie menu
      (`Game::press_floor`); a menu closed with no pick removes the
      marker (`0x48d310`), and a refused order (a full queue) removes it
      too. In co-op the press does nothing (no command puts a marker
      down), and a lot with no marker type opens nothing.
    - **Sol review fixes:** a Sim in critical Hunger, Bladder or Energy
      holds its own need's idle interrupt for the walk; an action
      cancelled on the walk stops on arrival before its body runs (the
      walk itself finished until #846); a double-bed side is checked and
      claimed together after the walk; the stove re-checks `occupied`
      right before the lock; a meal served with the counter top taken
      goes on a free floor tile beside the cook.
    - The open-pack save slot key becomes `open-pack:v3:` (older
      open-pack saves are not migrated). `sims-vm`'s `load_open_pack`
      resolves the pack's person types as a full boot does, so a
      staged clean-room skeleton is used. 300/300 specs pass.
  - **Open pack Wave 2: starter-Sim socials and an instant mid-walk
    cancel (#846, `02382c1be`; no ADR):**
    - **The cancel:** the starter Sim gets its own interaction table
      (TTAB/TTAs 300) with a menu-33 Stop entry that is never listed,
      never autonomous and whose check never passes. The VM's cancel
      contract queues it at priority 50, above the zeroed running
      priority, so the route stops where the Sim stands (no VM change);
      the cancelled phone call now ends its walk within 30 ticks.
    - **Socials:** Chat, Joke, Compliment and Hug, listed on the target
      Sim and refused for the Sim itself and a target in critical need
      (Hug also needs daily relationship ≥ 30). A shared tree walks
      over (anywhere near, facing) and talks in stretches that raise
      Social (and Fun for Joke and Hug) and grow daily and lifetime
      relationship both ways, re-checking the cancel, both Sims' needs
      and the range before each, and following a target that walked off.
      Chat and Joke advertise Social at threshold 50 only while the Sim's
      Social is below 50; Compliment and Hug are player-only.
    - **Sol fixes:** a walk under a critical-need hold (word 71) still
      finishes, but the interaction gives up on arrival and the Stop
      entry drains unrun; payment needs a distance below 2 tiles (Get
      Distance To truncates); both Sims' neighbor records (word 31) are
      confirmed before the Relationship primitive. 11 new socials tests;
      the slot key stays `open-pack:v3:` (loading a save from #840 was
      not exercised).
  - **Internal save formats read only their current version (#841,
    `ccdca8317`; no ADR):** −5,041 net lines across 57 files. `Saved`
    drops the v6–v17 migration chain, `MIN_FORMAT`, the animator-offset
    backfill and the star-pool adoption (FORMAT stays 18 with the wire
    golden unchanged; a record whose `animator_offsets` is `None` is now
    refused). The neighborhood store drops its v1–v6 upgraders, the
    schema-version table and the startup migrate-all (`migration.rs` →
    `versioned.rs`); the CAF names sidecar migration, the V1 autosave,
    album and lot-thumbnail decoders, the format-32 named-snapshot read
    and the `<stem>.options.iff` fallback go too. `World::decode_snapshot`
    is strict. `AUTOSAVE_FORMAT` 3 → 4, so format-3 records that listed
    as intact and failed to load are refused up front. `docs/vision.md`
    now says saves are versioned and never migrated. Compatibility with
    the original's `.iff`/`.far` files is unchanged; `SNAPSHOT_FORMAT`
    32, PROTOCOL 12 and `COOP_SNAPSHOT_VERSION` 3 are kept.
  - **The travel envelope reads only version 12 (#843, `53c3cee94`; no
    ADR):** −630 net lines. `decode_travel_envelope` refuses every
    other version (`unsupported travel envelope version N (expected
    12)`); the v12 layout and its re-encoded bytes are unchanged. The
    per-version tail gates, the pre-v3 made-type sort, the pre-v10
    attachment-order bump, the pre-v12 `origin_is_residential` default
    and the v2–v11 resume upgrade are gone, and the arrival family,
    instance types, baseline family flags and avatar state are no
    longer `Option`. A trip `main` had resumed from a v2–v8 envelope
    (rewritten with a v12 header but legacy tails) is now refused as a
    corrupt envelope, on purpose.
  - **Compact `.redb` saves (#848, `8b3b309ef`; no ADR):**
    - A new `neighborhood_blobs` table stores each distinct character
      and base house file once, keyed by the SHA-256 of its bytes, with
      per-neighborhood reference tables; every delete, re-import, file
      save and lot commit that drops a reference frees blobs nothing
      names, in the same transaction. Import hashes and frames on all
      cores and frames only blobs the store lacks (a damaged one is
      framed again).
    - Frames carry a magic, the length, the SHA-256 of the uncompressed
      bytes and raw deflate (level 6 for blobs, 1 for saved lots); a
      wrong magic, a length over 128 MiB, an over-long stream, one that
      inflates to another length, trailing bytes or a digest mismatch is
      refused.
    - A new `store_layout` key (`STORE_LAYOUT` 1) refuses a store an
      older build wrote; it is never migrated (`NEIGHBORHOOD_FORMAT`
      stays 6). `NeighborhoodStore::open` compacts a file of at least
      16 MiB that is more than twice its allocated pages, and
      `NeighborhoodStore::compact` compacts on demand (refused while
      autosave or album handles share the database).
    - **Measured:** one neighborhood's fresh store about 81 MiB → 20.25
      MiB on disk (12.44 MiB compacted); all 8 neighborhood slots 13.9
      MiB of allocated pages (277 distinct blobs); the first
      neighborhood imports in 160–230 ms and a second in 63–90 ms.
  - **A fresh import is compacted on open (#849, `1f47e9843`; no ADR):**
    `NeighborhoodShell::open` imports a missing neighborhood before the
    autosave worker shares the store, then calls `store.compact()`
    (best-effort; a failure is reported and the open carries on):
    21,237,760 → 13,045,760 bytes (20.25 → 12.44 MiB), unchanged on
    reopen. The refused `store layout` gets #847's save-file hint; a
    shell-level test of a pre-#848 store was run once by hand, not
    committed (`sims-game` had no `redb` dependency; #856, Batch 67,
    commits it with `redb` as a dev-dependency).
  - **The Pool and Water presses run their check, and a refused save
    format names the save file (#847, `0d6f2a93c`,
    `docs/decisions/20261206-sims-game-pool-water-press-check-and-save-file-hint.md`):**
    - **The press (#821/#823's residual):** 1.91's Pool (`0x48effb`) and
      Water (`0x497774`) presses run the tool's validator on the press
      tile and return before any drag when it refuses: a removal
      (`0x48fe8b`, `0x498127`) in silence, a dig or paint (`0x48fa7b`,
      `0x498310`) with the limited error sound. `sims-vm`'s new
      `pool_drag`/`water_drag` tell a refusal (`None`) from an accepted
      drag that changes no tile (dry land for a removal, a dug tile for
      a dig), and `Lot::pool_drag_refused`/`water_drag_refused` answer
      with the lot's masked bypass and definitions; `plan_pool` and
      `plan_water` are unchanged. `sims-game`'s `water_press` returns
      `Drag`, `Quiet`, `Refused` or `Stopped`, so a refused removal
      press and a refused press over a dug tile start no drag.
    - **The save-file hint:** `NeighborhoodShell::open`, `enter_lot`
      and `resume_active_trip` add the `--saves` path and a "start
      fresh with `--saves <new file>`" hint, once, after the store's own
      text, when a record's format or version is refused (and on the
      database's "upgrade required"); import errors from the install
      get none. A lot whose `TRVL` record does not decode now refuses in
      the envelope's own words, not as a lot format mismatch.
    - **Left open:** 1.91 shows the validator's message at a refused
      press (`0x4863ba`), the port none; the dig and paint whitelist
      (item 5), Water flatness (item 7; closed by #869, Batch 68) and the
      dig's object test over a
      dug tile, which the press inherits; the hint matches wording, not
      a typed error. Static trace only, no live replay.
  - **The report-card test closes the Go Here menu (#845, `c587a12ee`;
    no ADR):** #840's floor press made the installed control-panel
    test's balloon-dismissing press on empty floor open a Go Here menu,
    which then took the next press, as 1.91 does (`0x5eb3d1`). The test
    now checks the balloon was open, the tile is empty floor, exactly
    one new marker was put down with its menu open, and closing the menu
    removes it (`0x48d310`). Test only; no assertion weakened.
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2 and
    `COOP_SNAPSHOT_VERSION` 3 are unchanged across the batch;
    `AUTOSAVE_FORMAT` is 4 (#841), the travel envelope reads only 12
    (#843) and the store layout is 1 (#848).
- **Done (Batch 67 — Roadmap Batch 66, the `sims-antics` Four-Crate Split, `.antics` v3.1 Waves 3A and 3B, Open-Pack Waves 3–6, the Pool and Water Whole-Drag Re-Check and History, the Co-op `Lot` History Gate, the Family Bin Hand Cursor, the Neighborhood Bar's Press Capture and the Last Unchecked Interface Sound Classes, #851–#862):**
  - **Roadmap Batch 66 (#851, `fc1b1da32`; no ADR):** the Batch 66 entry
    above.
  - **`sims-antics` becomes four crates (#854, `45ca960da`,
    `docs/decisions/20261206-sims-antics-crate-split.md`):**
    - A mechanical refactor (files moved with `git mv`, no behavior
      change) of the 177,000-line crate: `sims-antics` (compiler,
      formatter, `.air` lifter, encoders, FAR/IFF writer, the shared BHAV
      and source analyses; it depends on `sims-formats` only),
      `sims-antics-lint` (lints and autofixes, slot parameters, draw
      sites), `sims-antics-verify` (equivalence checker, `LiveOptions`,
      safety verifier, the `*.test.toml` runner; with `sims-vm`,
      `sims-sim` and `sims-content`) and `sims-antics-lift` (decompiler
      and ladder, `zero_temp`, the install catalog and the `sims-antics`
      binary, which keeps its name). `sims-game` depends on `sims-antics`
      alone.
    - The `install-catalog` and `vm-replay` features and every
      `#[cfg(not(feature = ..))]` fallback are deleted, with the 2 tests
      only the no-replay build ran (2,302 → 2,300 `.antics` tests): `verify`
      always replays a counterexample, `lift --install` always reads the
      catalog and `sims-antics test` always runs. The `dependency_weight`
      test (`cargo tree -e normal,dev`) keeps `sims-vm` and `sims-sim` out
      of the compiler and the linter. CI drops its two
      `--no-default-features` rustdoc steps, and the bins step documents
      `-p sims-game -p sims-antics-lift --bins`.
    - **Clean builds (no sccache):** `-p sims-antics` 65 s → 13 s (21 s
      on `main` with `--no-default-features`); `-p sims-antics-lift -p
      sims-game` 1 m 12 s → 1 m 01 s, since the compiler no longer waits
      for `sims-vm`. `check-corpus` on the v74 behavioral tree and 8 spot
      lifts in both modes are byte-identical to `main`.
    - **Left (outside its fence):** two stale paths, fixed by #855 (the
      open pack's test README) and #856 (`docs/legacy-mining-audit.md`);
      `live_equiv`'s API-only submodules could move to the verify suite
      (moved by #877, Batch 69).
  - **`.antics` v3.1 Wave 3A: one primitive schema table and
    `Some(o: Object)` cursor handles (#857, `fe35abcf8`,
    `docs/decisions/20261206-antics-v3-1-wave3a-prim-schema-and-option-object.md`):**
    - **`prim_schema.rs`:** one declarative row for each opcode `sims-vm`
      implements (0..=37, 41..=51) gives its keywords, branch, cursor, lot
      and `operand_free` facts, and generates the `op::` constants. Lint,
      verify and lift read it in place of both 51-keyword parser lists,
      the operand-free sets, both lot tables, seven inline
      `never_branches_false` copies, and the compiler's and the lift's
      cursor-write checks, which disagreed. Corrections: Expression
      comparisons write no cursor, Gosub Found Action keeps the caller's,
      Set To Next's write is read from `dest` (not `mode`), and a padded
      call writes what its plain call writes. The verifier's strict and
      behavioral rules move without change.
    - **`let Some(o: Object) = P else { .. }` and `if let Some(o: Object)
      = P`**, where `P` is untyped `find_best_object(..)` or a
      `CreateObject::..spawn()` chain, lower to the guard plus a Stage 2B
      handle, byte for byte the cursor spelling. Untyped `Some(o)` keeps
      its value meaning (the open pack is unchanged); a typed
      `find_best_object::<T>` and a tree, helper or import that shadows
      the builtin are refused; the `else` must diverge (a `match` counts
      only with a `_` arm); there is no `while let`. The behavioral lint
      fix folds a qualifying guard (not a parenthesized one or one holding
      a nested spawn) only when the bytes match; strict keeps the cursor
      spelling.
    - **v75 (`--install --overlay`):** verdicts and raw counts match v74
      file for file in both modes (strict 24,201 / 1,909 / 95 / 1 / 0;
      behavioral 2,797 / 23,313 / 95 / 1 / 0). Behavioral lifts write
      1,607 `Some(obj: Object)` (1,100 let-else, 507 if-let); behavioral
      `unsafe { stack_obj }` 3,851 → 3,297 and lines with `unsafe` 39,117
      → 38,317 (−800); strict lines with `unsafe` 40,334 → 40,323 (−11,
      from the `dest` correction). `check-corpus` is clean and its
      warnings equal v74's.
  - **`.antics` v3.1 Wave 3B: `SetToNext` walks and `.on(o)` cursor
    targets (#862, `604239e43`,
    `docs/decisions/20261207-antics-v3-1-wave3b-set-to-next-walks-and-on-targets.md`):**
    - **Walks:** `for o in SetToNext::X(..) { .. }` (and `#[stack_obj]
      for`, stepping with `.step(&mut stack_obj)`) desugars to `stack_obj
      = 0; while SetToNext::X(..).step() { let o: Object = stack_obj; ..
      }`, in every mode and with any exit (`return`, and `break` or
      `continue`, labelled or not); the body cannot move the cursor.
    - **`.on(o)`:** `P.on(o)` desugars to `stack_obj = o;` before the
      statement, for Push Interaction, `Rel::from_me()`/`Rel::to_me()`
      (26 and the legacy 24, not the neighborhood forms), Go To Relative,
      Route, `look_towards(0|2|3)` and `notify_out_of_idle()`, at an
      expression statement, `let _ =`, an `if`'s whole condition or a
      `return` value (also under `!` or `?`); `prim_schema` gains a
      `target` column. Refused: a handle among the operands, `.on::<T>`,
      Look Towards modes above 3, and a tree, helper or import that
      shadows a builtin.
    - The lift rules `cursor_walk` and `cursor_target` are byte-verified
      passes in both modes, after `cursor_handles` and before quarantine;
      the cursor desugar runs on the deep-stack thread (300 nested blocks
      overflowed a 2 MiB test thread).
    - **v76:** 0 of 1,191 per-file verdicts move, and raw counts are
      unchanged. Strict / behavioral: walks +895 (653 `#[stack_obj]`) /
      +1,106 (836); `.on(o)` targets +1,355 / +2,028; quarantined cursor
      moves −967 / −2,226; lines with `unsafe` 40,323 → 39,869 (−454) /
      38,317 → 36,340 (−1,977); behavioral `unsafe { stack_obj }` 3,297 →
      3,157 (strict writes no handles). `check-corpus` is clean and its
      warnings equal v75's.
    - **Left for Wave 3C (MIR cursor allocation):** the moves before
      primitives whose schema rows are still `Unstated`, and walks whose
      initializer is not adjacent. Wave 3C (#875, Batch 69) took #862's
      other gaps (supplied defaults, the `#[stack_obj]` slot before
      `temps(..)`, spills in regions); these two stay open. (Batch 70:
      #897's `mut` handles closed the non-adjacent initializer, which
      can now be written as it runs; the moves before `Unstated`
      primitives stay open.)
  - **Open pack Wave 3: work and income on the wall phone and front door
    (#852, `da99cbd53`; no ADR):**
    - **Wall phone:** Find Work (offered while the line is free, the lot
      has a front door and the Sim has no job; rechecked on arrival)
      signs the Sim on at the clean-room repair co-op at tier 1 with an
      inform dialog; Quit Work asks yes/no and clears the tier, keeping
      the last shift's day, so signing on again buys no second shift that
      day. Both are player-only.
    - **Front door, Go to Work:** the Sim must be employed and not have
      worked today, the door unlocked, and Hunger, Bladder and Energy
      above −50 (autonomous only in hours 8–17, with those needs above
      −20). The shift is 1,800 ticks in 40 stretches of fixed wear, unpaid
      on a cancel or a need at the floor. Pay goes into income category 1
      by tier ($60, $95, $140); 3 shifts at a tier plus Mechanical 200
      (tier 2) or 400 (tier 3) promote, with a $75 bonus.
    - **The record** (tier, shifts, worked, day) lives in each front
      door's relationship row toward the Sim, since the purity test bans
      `attr[`: reads take each column's largest value across the lot's
      doors and writes go to every door. A door sold back stays off the
      lot while the sale can be undone and does not count; the record
      goes with the last front door sold. 8 `sims-game` tests, 319 specs,
      43 lock invariants.
  - **Open pack Wave 4: TV and shower repairs cost effort and happen on
    their own (#855, `8ff7cd5cc`; no ADR):**
    - `repair_with_effort`: each stretch costs 1 Energy and 1 Hygiene (a
      Sim under 200 Mechanical pays 2 Energy and 1 Comfort in place of 1
      Energy). The Sim stops before a stretch would take Energy to −80,
      and a stretch during which Hunger, Bladder or Energy reach −80 ends
      the repair and counts for nothing. `fit_to_repair` asks the same
      question in the guards (floor −80, or −30 for an autonomous choice).
    - TV Repair is autonomous (40; Room +30, Fun +40), walks to any free
      tile beside the set and re-checks on arrival; a broken set has room
      impact −5, and a `load` hook restores it for a TV saved broken.
      Repair Shower matches (Room +35, Hygiene +40), and the longest rinse
      goes 10 → 17 cycles so a Sim at Hygiene −100 still rinses to full.
      Menu order, repair speeds and Mechanical gains are unchanged; the
      test README names `cargo test -p sims-antics-lift --test
      integration` after #854.
    - 352 specs; 5 `open_pack_repair` tests, including the household
      mending both within 4,000 ticks on its own.
  - **Open pack Wave 5: a painting easel and a chess table (#859,
    `6ecbae2f7`; no ADR):**
    - **`open-easel` ($250):** Paint (guarded by the new `fit_for_hobby`;
      25-tick stretches of Creativity +5, Fun +3, Energy −1, moving the
      canvas 5 plus 1 per 200 Creativity; progress survives a cancel; the
      finisher sets quality = Creativity / 200; autonomous at Fun < 70
      with no need below −30) and the player-only Sell Painting
      (`credit_funds(40 + 20 × quality, 1)`, $40–$140, the wages' income
      row).
    - **`open-chess-table` ($450):** Play Chess (up to 30 moves of 10
      ticks, each Logic +6, Fun +3, Energy −1; autonomous at Fun < 70) and
      Join Chess (a second lock; offered only while the starter is at the
      board, never to the starter; Social +2 a move only while both are
      there; the challenger leaves when its game ends, even if another
      starts at once).
    - 20 → 22 objects, 215 BHAVs, 49 lock invariants, 409 specs, 4
      end-to-end tests. Not changed: after arrival the bodies re-check
      needs against the −80 player floor, not −30 (bodies cannot see
      `is_autonomous`). Its `buy()` used the `move_objects` bypass, which
      #861 removed.
  - **Open pack Wave 6: every object in ordinary Buy Mode (#861,
    `9640e2a15`; no ADR):**
    - **Root cause:** the pack set none of the engine's Buy words, so the
      VM's validator refused every tile. The Tile Cursor gets its own
      Init (tree 4101: floor level on any surface, not solid). Every
      catalog object's `fn init` sets `Height::Floor`, `Placement::Floor
      | Placement::Terrain`, `rotation_step = 2`, `BuyFlags::CanPickUp |
      CanSell` and `value` to its catalog price (starter objects sold for
      $0 before).
    - The wall phone needs a wall (not a fence) behind it and turns away
      from it (the starter phone faces west, direction 6); the double bed
      takes `NoWallLeft | NoWallRight`; the meal plate takes
      `CanPickUp` without `CanSell`, so a counter is picked up with its
      plate; the front door stays a free-standing floor object (a portal
      needs `sims-vm` routing). The save slot key goes `open-pack:v3:` →
      `open-pack:v4:`.
    - New `open_pack_buy_placement.rs` (placement, refusals, quarter
      turns, wall-phone rules, starter objects back on their tiles and
      sold for full price); 2,064 `sims-game` tests pass.
    - **Left:** selling the starter front door after buying a second,
      before any record change syncs the doors, loses the job record
      (#852's design); co-op Buy refuses a facing mismatch, so the wall
      phone is turned by hand there (`coop_shell`). Both closed by #865,
      Batch 68.
  - **Pool and Water commits re-check the whole drag, and the Build
    popup whooshes (#853, `90734aa7a`,
    `docs/decisions/20261206-pool-water-commit-recheck-and-build-popup-whoosh.md`):**
    - **The commit (#821/#823's residual):** `PoolPlan` and `WaterPlan`
      carry their `drag`, and `build_commit_pool`/`build_commit_water`
      re-run the validator walk (`0x48fa7b`, `0x48fe8b`, `0x498310`,
      `0x498127`) over it with the committing interpreter's masked bypass
      and definitions, before any staging or charge. The commit is
      refused unless the walk accepts the whole drag and makes the same
      changes (Pool: `Arry 9` and array creation; Water: `Arry 10`,
      heights, grass and array creation). Newly refused: a bypass plan
      committed after the bypass went off or co-op attached, over a locked
      tile the plan leaves alone; a ladder (not a chair) put on a Pool
      removal's dry tile after planning; any object on a Water removal's
      dry tile; a Water paint whose pinned basin vertices came free; and
      a free `plan_pool_edit` removal around a fixture on a dry tile
      (`0x4900a6..0x4900cc`). The Water walk treats a short height or
      grass array as absent (it panicked); funds stay out of the
      re-check.
    - **The Build popup (L7):** `cWinCatalogPopup::Show` (`0x508387`)
      whooshes (`0x5083e3`) only when the popup is not up, from cWinArch's
      hover (`0x500fdf`) and the Roof panel's (`0x529c5e`); the refreshes
      (`0x501177`, `0x529f2b`) never do. The HUD plays it when a frame
      draws a Build card and the frame before drew none
      (`Hud::build_card_drawn`, reset by `Hud::forget`): moves between
      entries, redraws, layouts between frames and frames under the
      dispose prompt are silent. Buy is unchanged.
    - **Left:** the history case (closed by #856); #821's items 5–8 and
      10, which the re-check inherits (item 7 closed by #869, Batch 68);
      1.91's leave handling across the
      gap between Build buttons (untraced: the port puts the card down
      there, and the next entry whooshes); a card that stays drawn across
      a same-mode co-op snapshot restore does not whoosh again.
  - **Pool and Water Undo/Redo read no lock; the shell's refusal of a
    pre-#848 store is tested (#856, `d482be0a3`,
    `docs/decisions/20261206-pool-water-history-reads-no-lock-and-pre848-store-test.md`):**
    - **History (#853's residual):** 1.91's Pool Undo and Redo
      (`0x48f2a7`, `0x48f36c`, through `0x461571`) and Water's
      (`0x497a4b`, `0x497ae2`, through `0x4771f6`) run no validator, lock
      test (Arry 8 `& 0x20`) or bypass read (`0x6e4ad4`). The port's
      history now checks through `Interpreter::history_land_checks()`
      (the lock lifted, the bypass irrelevant), and
      `water_changes_allowed` takes a `history` flag that lifts it on the
      basin vertices too; commits and the planner still keep a new basin
      off locked land. The port's own guards stay (the diff match, masks,
      the flat pool elevation, ground tests, and the object, person,
      swimmer and fixture guards), with no whole-drag walk on history.
      Two `sims-vm` regression assertions that expected a lock to block a
      Pool dig's Redo and a pond paint's Undo now expect the replay.
    - **The pre-#848 store (#849's residual):** `sims-game` takes `redb`
      as a dev-dependency, and `neighborhood::tests::store_layout` checks
      that the shell refuses a layout-less and a layout-0 store with
      `store layout none|0, expected 1`, the save-file path and the
      `--saves <new file>` hint, leaving every metadata record and the
      table list as written. It needs no install.
    - The audit names the lift binary's path after #854.
    - **Left:** `Lot` history under co-op (closed by #858); Terrain
      Undo/Redo still re-checks with the current masked bypass, and an
      Undo or Redo the household cannot afford is still refused (1.91's
      Terrain history and fund calls not traced; both closed by #864,
      Batch 68, which traced them).
  - **A co-op lot refuses local Undo/Redo, and a Family Bin member shows
    the hand cursor (#858, `a4091f54a`,
    `docs/decisions/20261206-coop-lot-history-gate-and-family-bin-hand-cursor.md`):**
    - **The gate (#856's residual):** `Lot::undo`, `Lot::redo`,
      `Lot::buy_undo` and `Lot::buy_redo` (every public history entry
      point) return `Err(OrderError::Refused(_))` while `Lot::coop` is
      `Some`, after `ready`'s errors and before the emergency check. The
      world and all six stacks are untouched; `can_undo`/`can_redo` still
      report the stacks, and after a detach the entry replays under the
      usual checks.
    - **The hand cursor (#802's `0x542cbc`):** 1.91 makes each member's
      button with `0x5e4b80(1)`, which shows cursor `0x1a` while hovered.
      `FamilyBin::wants_hand_cursor()` and `NeighborhoodShell::cursor()`
      give `ShellCursor::Hand` only on the Family Bin screen, with a
      pointer, no shell modal and a hovered member; `App::sync_cursor_icon`
      (in `about_to_wait`) sets winit's `Pointer` or `Default` only when
      it changes. A wheel scroll under a still pointer re-measures the
      hover (`FamilyBin::relayout`). The port uses the system's pointing
      hand, not 1.91's cursor art.
    - **Left:** a focus loss during a press clears the hover until the
      next move; a thumb drag in a window under 36 px high can record a
      member hover; whether other Family Bin controls set the flag was not
      read.
  - **A held neighborhood bar press hovers no lot; the help triggers and
    inventory items click and the volume sliders stay silent (#860,
    `51923369e`,
    `docs/decisions/20261206-neighborhood-bar-press-capture-and-help-trigger-clicks.md`):**
    - **The bar's capture (#807's residual):** while the regular bar
      holds a press, `NeighborhoodShell::hover` hovers no lot until the
      release, as the travel bar already did (`0x5da9e3`). Any press
      either bar takes (a held button, a blank bar press with no move
      first, the press-activated Bulldoze and Move In) drops the hovered
      lot with its card and roof fade. The Credits, shell dialogs, Save
      Manager, Photo Album and import picker open through
      `release_bar_pointer`; `release` and `release_outside` let both
      bars go while a modal is open; a map switch clears the regular bar
      too.
    - **The sound classes (#765's residual):** every help trigger and
      inventory item derives from `cTSWinBtn` with the default mask 9,
      never disabled (`cWinMotive`, `cWinPersonality`, `cWinInterest`,
      `cWinRelationship` and `cWinGift` through `0x50e854` → `0x5e4478`;
      `cFlashyBtn` and `cPerformanceBtn` directly), so `button_sound`
      clicks for `Command::Help` and `Command::SelectInventoryItem` at the
      press, before a balloon's whoosh; a stale inventory item neither
      clicks nor selects. The Options volume sliders (`cTSWinSlider`,
      vtable `0x6758d4`, no `cTSWinBtn` in the hierarchy) only set the
      value, and the panel's `0x4e6182`/`0x4e61bb`/`0x4e61f4` send
      volume-only kinds `0x25`–`0x27`, so they stay silent.
    - The install-backed help-balloon tests expect the press click (a
      fence exception the coordinator approved). Disassembly only, no new
      live capture. Left: the Options panel's own help labels
      (`Command::OptionsHelp`) were not in #765's list and are unchecked
      (closed by #864, Batch 68: they click at the press).
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4 and the store layout 1
    are unchanged across the batch; the open-pack save slot key is
    `open-pack:v4:` (#861).
- **Done (Batch 68 — Roadmap Batch 67, Build History Without the Lock or Funds Test, the Options Help Label Clicks and Stale Options Presses, Open-Pack Wave 6's Follow-Ups and Wave 7, `.antics` v3.1 Wave 4A, Water on Flat Ground Without the Basin, and Co-op Pie Pick Sounds, #863–#870):**
  - **Roadmap Batch 67 (#863, `309056a19`; no ADR):** the Batch 67 entry
    above.
  - **Terrain Undo/Redo read no lock, Build history tests no funds, and
    the Options help labels click (#864, `1ae399e3f`,
    `docs/decisions/20261207-terrain-history-no-lock-or-funds-and-options-help-label-clicks.md`):**
    - **Terrain history (#856's residual):** 1.91's `TerrainUndoable`
      (Undo `0x492217`, Redo `0x492241`, both through `0x4920f5`) swaps
      each tile's four heights and grass with the entry's copy, with no
      validator, lock bit or bypass read (`0x6e4ad4`). The port's
      Terrain history now takes `history_land_checks().bypass`, the
      lifted lock Pool and Water history use (#856). The port's own
      checks stay: the diff match, the road, pool, water, wall and floor
      tests on the vertex's tiles, and the object guard.
    - **No funds test (#856's residual):** every Build undoable (Wall,
      Floor, Wallpaper, Terrain, Pool, Water) moves its cost through the
      tool (`0x4929e7`/`0x4929f1`) and spends it (`0x4929fb` →
      `0x46d91c`) with no refusal; the affordability test (`0x4929b8`) is
      called only from the tool commits, and the `UndoManager`
      (`0x4932fa`, `0x493338`) and the panel (`0x4cf2e0`, `0x4cf317`)
      read no funds. `build_undo_entry` and `build_redo_entry` no longer
      test the funds (Wall Undo's demolished-portal price test included),
      so a replay may take the household below zero, as `spend` allows.
      The diff match, the guards and a build-over portal that cannot go
      back still refuse. Every kind now replays on a staged copy
      (`staged_replay`), so a refusal or fault part way leaves the world,
      the funds and the entry as they were.
    - **The Options help labels (#860's residual):** each label
      (`0x514578`, `0x514867`, `0x515067`, `0x5155c3`, `0x515b88`) is a
      `cTSWinBtn` with mask 9 that the panel never disables, so its press
      clicks (`0x5e44a8`). `button_sound` clicks for
      `Command::OptionsHelp`, before the balloon's whoosh (open or close)
      or alone for an in-place swap or a reopen during the fade. A label
      laid out before `F10`, a mode change or another tab neither clicks
      nor opens a balloon.
    - **Left:** 1.91's Grass tool files no history (`cGrassTool` never
      calls `0x490864`), but the port still files a grass-only Terrain
      entry (a decision of its own); 1.91 swaps the whole terrain
      snapshot where the port replays its changed cells with its own
      guards (kept, as for Pool and Water); the Options panel's other
      controls took a stale press (closed by #867). `Saved::FORMAT`,
      `SNAPSHOT_FORMAT` and `PROTOCOL_VERSION` are unchanged.
  - **Open pack: a new front door copies the lot's job records; co-op
    Buy turns a wall phone away from the wall (#865, `8185a26b3`; no
    ADR):**
    - **The job record (#861's residual):** `open-front-door`'s `init`
      runs `adopt_records`, which writes into the new door's own row, for
      each employed Sim on the lot, the highest value of each column
      across the lot's doors (sold doors, room < 0, do not count; a Sim
      with no job gets no row). Selling the starter door right after
      buying another keeps the job, the Go to Work offer and the pay.
    - **Co-op Buy (#861's residual):** offline Buy turns a wall phone
      away from the wall as it moves, but co-op sent the facing before
      that turn and the peers refused it. When the co-op marker reaches a
      new tile, `coop_buy_settled_facing` replays the peers' steps
      (buy_start → buy_move, or pickup → rotate → buy_move) on a
      throwaway world with the host's session rotation and no view
      centre. A turned facing is kept only if the replay lands on the
      requested tile in no container and a second replay from that facing
      places it without turning; the commit sends the marker's facing, so
      a turn dragged in by hand is kept. No protocol or wire change; the
      peers' full co-op callback context is not reachable from
      `sims-game`, so a difference there still refuses rather than
      diverges.
    - 411 specs, 49 lock invariants; `sims-game` lib 393, app 41,
      integration 287.
  - **`.antics` v3.1 Wave 4A: staged call arguments `temps(..)` and
    `Headline::..add_index(n)` (#866, `13e6fb09b`,
    `docs/decisions/20261207-antics-v3-1-wave4a-staged-temps-and-headline-index.md`):**
    - **`temps(v0, .., vn-1)`** as a call's last argument is `temp[0] =
      v0; .. temp[n-1] = vn-1;` before the statement, then the native
      pass-through `call ID(temps)` (an argless call takes it too). It is
      a statement desugar (the first step of the cursor desugar, so every
      mode) at an expression statement, a non-tuple `let`, any
      assignment's value, an `if`'s whole condition or a `return` value
      (also under `!` or `?`). Refused: no words or more than 8, a value
      that reads a temp, a later value that calls anything but
      `random(..)`, a nested form, other arguments beside it, an inline
      helper or builtin callee, a helper or import named `temps`, and
      every other site (`while` conditions, operands, closures,
      expression guards, parameter defaults). A plain `temps` keeps its
      v2.8 rule.
    - **`.add_index(n)`** is `temp[0] = n;` plus the Headline's
      `AddTemp0` options bit (0x1000), also as a statement desugar, so it
      builds the explicit store's bytes. Refused: a second
      `.add_index`, one beside options that already set the bit, a count
      other than one, a non-statement Headline and a `temps(..)` inside
      `n`.
    - **Lift:** the `temp_args` pass (both modes, byte-verified, after
      `cursor_targets` and before the quarantine) folds an in-order run
      of single-line stores from `temp[0]` that ends right before the
      call; a run not starting at `temp[0]` folds its in-order suffix.
      Zero-temp pass 1A folds `temp[0] = n;` before an `AddTemp0`
      Headline.
    - **v77:** 0 of 1,191 per-file verdicts move in either mode, raw
      counts included. Strict / behavioral: `temps(..)` calls +586 /
      +1,101; `.add_index(n)` +24 / +24; lines naming `temp[` −806 /
      −1,964; lines with `unsafe` 39,869 → 39,509 (−360) / 36,340 →
      35,491 (−849). `check-corpus` is clean and its warnings equal
      v76's; the post-review relift is byte-identical.
    - **Left for Wave 4B:** runs whose lower words are staged on each
      branch (333 blocks in v76), permuted runs (148), post-call result
      reads (~540) and the ~100 Headline indices computed in steps or on
      branches. Wave 4B (#873, Batch 69) binds the per-branch and
      out-of-order words (`temps(word_0, ..)`); post-call result reads
      and the step-wise Headline indices stay open.
  - **Every stale Options press is silent and inert; Water flatness
    waits on the basin (#867, `884b32c1d`,
    `docs/decisions/20261207-options-stale-presses-and-water-flatness.md`):**
    - **Stale presses (#864's residual):** `Hud::stale_options_press`
      covers every control the Options panel lays out (Neighborhood,
      Save, Quit, the tab buttons, the Graphics checkboxes and detail
      radios, the volume sliders, the Play checkboxes and Reset
      Tutorial, and their labels). A press is stale when the mode is not
      Options, the strip is collapsed, or the control's tab is not open;
      it neither clicks, acts, holds nor captures a slider.
      `options_control_tab` replaces #864's `options_help_tab`. A control
      that goes stale between press and release does not act at the
      release, and the port's Saves and Co-op strip buttons take a press
      only while the expanded Options strip is shown.
    - **Water flatness (#821 item 7):** traced (the press tile's corners
      at `+0x44`, and `0x498310` refusing a non-flat reference or any
      drag tile with other corners), and left unported because the
      port's basin made its own banks slope; it named the five tests and
      the saved-lot question for a change that drops the basin with it
      (done by #869).
  - **Open pack Wave 7: `open-mirror` (Charisma) and `open-stereo` (Body
    and Social) complete all six skills (#868, `dc5820544`; no ADR):**
    - **`open-mirror` ($180):** hangs only with a wall behind it and
      faces into the room. Practice Speech (`occupied` lock,
      `fit_for_hobby`, cancel-safe; up to 20 stretches of 15 ticks, each
      Charisma +5, Fun +2, Energy −1; a full speech ends with a bow;
      autonomous at Fun < 70) and Freshen Up (4 stretches of Hygiene +4
      and Comfort +2).
    - **`open-stereo` ($350):** Turn On/Off (room impact 4 while playing;
      Off is not offered during a dance or while a dancer is on the way),
      Dance (turns the music on; up to 24 steps of 12 ticks, each Body
      +5, Fun +3, Energy −1, Hygiene −1, stopping before Hygiene −80, and
      autonomous only above Hygiene −30 at Fun < 70) and Join Dance (a
      second `partner_joined` lock as on the chess table; Social +2 a
      step only while both dance; a partner whose dance ended on the way
      gives up).
    - 24 objects, 237 BHAVs, 55 lock invariants, 484 specs, 5
      `open_pack_skills` end-to-end tests in ordinary Buy Mode.
      `starter-house.toml` is unchanged. **Left (fenced off from
      `crates/sims-antics/`):** the stereo plays no looping music (the
      sound API has no loop option), and the mirror reuses the wall
      phone's sprite shape. Both closed in Batch 69: #872 added the
      mirror shape and the music preset, and #876 drew the one and
      looped the other.
  - **Water edits only `Arry 10` and paints on flat ground (#869,
    `2de6279a6`,
    `docs/decisions/20261207-water-flatness-and-no-basin.md`):**
    - **No basin (#821 item 9):** `water_drag` makes `Arry 10` diffs
      only; `WaterPlan` and `BuildHistory::Water` lose `height_changes`
      and `grass_changes`, and the commit, history, preview and
      `water_changes_allowed` (its basin-vertex test and `history` flag)
      no longer touch terrain. `sims-render` draws a pond at its tiles'
      current corners, so the painter is unchanged.
    - **Flatness (#821 item 7):** on each idle move in paint mode 1.91
      records the hovered tile's corners at `+0x44` (zeros outside the
      edit bounds, lot tiles `1..=size - 2`), which freeze at the press.
      `0x498310` checks the bounds, then that the reference is flat, then
      each tile's gate and corners equal to the reference, before the
      pool-byte and object tests. `WaterPlan::reference` carries it; the
      press refuses a sloped press tile with the limited error sound,
      every drag move replans with the press's reference
      (`Lot::plan_water_drag`), and the commit re-check uses
      `plan.reference`. Removal (`0x498127`) reads no heights.
    - **Ctrl mid-drag:** 1.91 flips the mode only while the tool is idle
      (`0x497f53`, `0x497f72`), so a Water drag now keeps the mode its
      press chose.
    - **Saved lots:** ponds painted before keep their lowered banks and
      are not levelled on load; removal works, an extension onto the
      sloped bank is refused. Format and protocol unchanged.
    - **Left:** `sims-render`'s preview overlay still takes its level
      from the drag's lowest-corner tile (part of item 17); the port
      re-plans at the release tile where 1.91 commits the last validated
      preview (every drag tool); the Pool drag may still re-read Ctrl
      mid-drag (unchecked).
  - **Co-op pie picks play the queued and error sounds for the player
    who picked (#870, `dae08e934`,
    `docs/decisions/20261207-coop-pie-pick-ui-sounds.md`):**
    - **#765's residual:** `apply_coop_batch_side_effects` calls
      `Game::sound_local_coop_picks` once per batch, after the commands'
      sounds and before the tick's. A local player's `SimActionPick`
      plays L2 when it queued (`QueuedInteraction { uid: Some(_) }`) and
      L4 through the Live tool's 400 ms limiter for every other status
      (a full queue or refused at-once check, `Refused`,
      `RejectedBySession`, `IgnoredBySession`,
      `IgnoredWhileDialogPending`). Another player's pick plays nothing
      (the host checks the issuer); L3 is unchanged.
    - **Never sent:** `Game::order` checks for queue room first (the
      host's own queue; for a guest, its outbound queue and the host's
      ingress as far as its in-flight commands show) and plays L4 at once
      when there is none or the send fails.
    - Lockstep bytes, the co-op world hash and `PROTOCOL_VERSION` are
      unchanged. **Left:** the sound arrives one lockstep delay after the
      press; a pick whose session ends before its batch, or that the host
      drops from its ingress (`NodeEvent::CommandDropped` gives only a
      seq), stays silent.
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4, the store layout 1
    and the open-pack save slot key `open-pack:v4:` are unchanged across
    the batch.
- **Done (Batch 69 — Roadmap Batch 68, Open-Pack Waves 8–10, `.antics` v3.1 Waves 4B, 3C, 5A, 5B-1 to 5B-4, 5C-1, 5C-2A, 5C-2B and 5D-0 to 5D-2, and the Roof View with the Scroll Limits, #871–#888):**
  - **Roadmap Batch 68 (#871, `82ef4c8f7`; no ADR):** the Batch 68 entry
    above.
  - **Open pack Wave 8: the starter house's rooms are indoors, joined by
    archways (#872, `daa46859b`,
    `docs/decisions/20261207-open-pack-indoor-rooms-archways.md`):**
    - **What was wrong:** each `[[doorway]]` removed its wall segment, so
      the room partition (which splits only on wall bits) joined the four
      rooms into one, and the flood from the lot's corner came in through
      the porch: the whole house was room 0, outdoors, where only
      negative room impacts count.
    - **The fix:** a doorway with an `object` keeps its segment in wall
      style 3 (a door's style: routed across, still bounding rooms), and
      `open-archway`, a two-tile unsold type-8 door, stands across it.
      Its door function (callback 15) walks the Sim to its tile, holds it
      on the threshold two ticks and snaps it across (slot flag 0x800),
      retrying 20 times 3 ticks apart when the far tile is taken; it
      walks plainly, not through `approach_near`, which would clear
      `no_idle_interrupt`. Build Mode takes the archway out with its
      wall, as it does a door. A doorway without an object still removes
      its wall, so a custom house can stay open-plan. The front door
      moves out to the porch wall.
    - **Consequences:** the four rooms are separate indoor rooms (the
      porch stays outdoors), every room impact counts (the stereo's +4,
      the broken TV's −5, a clogged toilet's −12), and the toilet's
      Unclog and Repair also advertise Bladder, since the Room motive no
      longer drives them alone. Floor Up is enabled in Build Mode, as
      the closed rooms can hold an upper floor. The PR also adds the
      clean-room `FurnitureShape::Mirror` and the 2-second
      `SoundPreset::StereoMusic` bar (v1 manifest names only, until
      #876). Save slot v4 → v5.
    - **Left:** a real door (a swinging leaf, open and close) to replace
      the archway; a Sim parked on the threshold for more than ~60 ticks
      still fails the crossing (nothing in play parks one there, so no
      test forces it).
  - **Open pack Wave 9: five daylight windows and a fern that needs
    watering (#874, `7cb0818da`,
    `docs/decisions/20261207-open-pack-windows-and-houseplant.md`):**
    - **`open-window`:** an engine window (type 8, `flags2`
      `LightSource | Window`, light 40 in data word 51, needs a wall
      behind it) built as a group of one lead tile, since the VM builds a
      type-8 object only through a group factory. Its light adds to the
      room's window light, which daylight scales into the room score; it
      is never one of the room's lamps.
    - **`[[window]]`** in `starter-house.toml` hangs one against a wall
      segment (`west`, `north`, `east` or `south`), facing away from it.
      The segment keeps its wall in style 22, which still bounds rooms
      and is one of the styles the wall tool sells a portal with. A
      segment takes one window or doorway, from either side. The starter
      house gets two windows in the Living Room and one each in the
      Kitchen, Bedroom and Bathroom.
    - **`open-houseplant`** (§75) dries a point every 300 ticks: healthy
      (50 and over) +3 room impact, thirsty (20–49) 0, wilted (under 20)
      −2, each with its own graphic and a room recount. `Water` is
      offered only when thirsty or wilted, locked and cancel-safe, from
      any free tile beside the fern, pours up to five times and
      advertises Room +80, so a Sim waters a wilted fern unasked. One
      stands in the Living Room. Save slot v5 → v6.
    - **Left:** a window bought in Buy Mode and hung on a plain wall
      keeps that wall plain (`.antics` cannot set a definition's wall
      style yet), so the wall tool does not sell it with its wall and
      demolishing the wall leaves it standing; the wall tool finds a
      window only from the two views facing its side; a sold starter
      window's wall (and a doorway's style-3 wall) keeps its style and
      refunds nothing when demolished.
  - **Open pack Wave 10: one name table each for shapes and sounds, the
    objects' own art, and the stereo's music (#876, `0b0fdb30b`,
    `docs/decisions/20261207-open-pack-real-art-and-stereo-music.md`):**
    - `FurnitureShape::NAMES` and `SoundPreset::NAMES` with `from_name`
      replace the two hand-written match tables in each of `.antics` and
      `object.toml`, whose copies had drifted. `.antics` now takes
      `mirror`, `window`, `houseplant` and `plant`; an unknown name lists
      every valid one; a `[[sound]]` with no preset still clicks.
    - `open-mirror`, `open-window` (master and pane) and all three fern
      graphics draw their own shapes, closing Wave 9's placeholder
      sprites.
    - **`open-stereo`'s main loop** plays the `stereo_music` bar while
      `playing` is set, then sleeps 48 ticks (2.016 s at the normal
      42 ms tick, so each bar starts as the last ends; the brief's 60
      ticks assumed 30 ticks a second). It takes no lock, so the lock
      proofs are unchanged. Save slot v6 → v7, since the stereo's `Main`
      tree went from two nodes to four.
    - **Left:** the music starts up to two seconds after the stereo is
      switched on, and the playing bar ends after it is switched off;
      bars overlap at fast and ultra speed (the mixer starts a voice per
      event, and `.antics` has no name for the speed global), a fix that
      belongs in `crates/sims-game/src/sound/`.
  - **The Roof view draws the floors shown, and a scroll stops at the
    lot's limits (#878, `f9700bb21`,
    `docs/decisions/20261207-roof-mode-floor-visibility-and-camera-bounds.md`):**
    - **Roof:** 1.91's draw loop shows floors `1..=[view+0x18]` only
      (`0x4ad286..0x4ad369`), and its roof pass runs for the floor
      shown (vtable `+0x38` = `0x4a6e0d`), so an upper storey's roof is
      never drawn from a lower floor. `RoofPreviewConfig::top_level`
      caps the automatic roof layers at `camera.level`, for both the
      Roof view and the Roof tool's preview, ending the floating second
      storey roof on a two-storey house. Floor Up/Down keep the Roof
      view (`0x4cee08`), and a pitch or listed-pattern press turns it on
      (`0x4cef10(8, 0)`); it stays on when leaving Build Mode.
    - **Scroll limits:** every 1.91 origin write clamps through
      `0x4a81cc` to `0x4a9fa9`'s limits. `Move::Scroll` (arrow keys,
      edge scroll, right-drag) now clamps with `View::clamp_origin` to
      `scroll_limits` for the viewport, zoom and rotation, so a scroll
      past the edge stops on the limit and a scroll back moves at once;
      `Move::Centre` is `0x4a7777` + `0x4a81cc` exactly, now from the
      original's origin (`+ pick::ORIGIN_COLUMN`, which also fixes a
      4 px short landing shared with the Special Effect PiP).
    - **Deliberate differences and residuals:** scrolls skip the
      `(x + 1) & !3` alignment (it would move every in-bounds scroll and
      the ratchet scenes); startup centring and `--view-centre` are not
      clamped; a window resize does not re-clamp; the arrow keys step at
      once instead of retargeting a glide (older); the follow camera's
      roof-off on a floor change or recentre (`0x586e9a`, `0x592a83`) is
      not ported; the Roof tool shows its preview whenever chosen, where
      1.91 waits for the Roof view. All 28 ratchet scenes match.
  - **`.antics` v3.1 Wave 4B: temp-bound variables `#[temp(N)] let`
    (#873, `3f848d920`,
    `docs/decisions/20261207-antics-v3-1-wave4b-temp-bindings.md`):**
    - **Why ~31,000 `temp[` lines stayed:** the live-out analysis gives a
      fault exit all eight temps, so nearly every tree has `exit_live ==
      0xFF` and the behavioral zero-temp rules almost never fire. That is
      sound, and narrowing it is a verifier change this wave does not
      make.
    - **`#[temp(N)] let [mut] name = init;`** (and the uninitialized
      `: i16` form whose branches store it) names `temp[N]` itself: the
      `let` is the store, and each later mention in its range is the
      register, so it builds the register spelling's bytes.
      `check_binding` refuses a read where the register may no longer
      hold the value: any call but the builtin `random(..)` (a file with
      its own `random` has no draw), raw blocks, computed, deref and
      staged `sprite_flags[i]` writes, lock blocks, walk, animation and
      counter loop steps, a name beside or after a call in one
      statement, and `defer`. `&mut` destinations are classed (always,
      read-then-written, on true, on false, perhaps), joins need every
      path, and a tree a numbered raw branch or `kind = 4` may enter past
      the store takes no binding.
    - **Lint `temp_binding`** (a lift rule) proposes store bindings
      (`roll`, `value`), declarations before branch stores, and
      pass-through words as `f(temps(word_0, ..))`, cut back until
      `check_binding` accepts; the lift runs it byte-gated in both modes.
    - **v78:** 0 of 1,191 per-file verdicts move. Strict / behavioral:
      lines naming `temp[` 35,277 → 24,430 (−30.7%) / 31,300 → 16,248
      (−48.1%); lines with `unsafe` 39,509 → 38,617 / 35,491 → 31,030;
      `temps(word_..)` calls +246 / +701. `check-corpus` is clean and its
      warnings equal v77's.
    - **Left:** results read right after a call (a per-path `#[ret]`
      analysis), values read after a call, computed and live-in temps,
      and stores the strict lift keeps in raw blocks; three refusals of
      valid source (a shadowing `if let`, an exhaustive `match` that
      stores in every arm, a `mut` that could trip `needless_mut`).
  - **`.antics` v3.1 Wave 3C: cursor allocation on a typed cursor IR
    (#875, `6baa56290`,
    `docs/decisions/20261207-antics-v3-1-wave3c-mir-cursor-allocation.md`):**
    - **Allocation** moves to `v2/mir/cursor.rs`, a small AST-free IR, as
      a forward must-analysis of "the cursor holds the handle's object"
      (moves clear it, restores set it, branches join with *and*, loops
      reach a fixpoint, `break`/`continue` carry their state), ending
      with a `verify` pass that refuses an unheld use, an unheld save or
      a restore before its save. Stage 2B's placement is kept wherever it
      applied, so every accepted source builds the same bytes.
    - **New cases:** regions (a branch, `let .. else`, a labelled or
      `unsafe` block, a `while` or range `for` whose head does not read
      the handle) that use the handle and move the cursor are looked
      into, and `stack_obj = <value reading o>;` may sit anywhere. A
      `#[stack_obj]` argument before `temps(..)` builds, and only a
      helper's omitted defaults move the cursor (closing #565's
      "Conservative" residual).
    - The review closed a `defer` inside a region, a raw `break`, raw
      code in an inline helper between a save and its restore, and a
      handle needing a save in a tree whose raw code branches by number.
      2,402 tests pass; every corpus and open-pack file expands to the
      same `.air`, so v78 stands without a relift.
    - **Left:** spills are applied as AST statements before lowering;
      loops whose head reads the handle, object loops, `for .. else`,
      abort-cancelled loops, `with lock` and `defer` bodies are still
      refused; module signatures carry names, not argument counts or raw
      helpers; numbered raw branches into a no-save stretch and indexed
      trees still see the entry's cursor. #862's two named gaps (moves
      before `Unstated` primitives, walks whose initializer is not
      adjacent) are not in its scope. (Batch 70: a `mut` handle's own
      step in a loop head and the non-adjacent initializer landed with
      #897; `with lock` and `defer` were deleted by #910.)
  - **`.antics` v3.1 Wave 5A: a relevance-sliced lock prover, and
    `live_equiv`'s library tests in the verify crate (#877, `803a7b5b0`,
    `docs/decisions/20261207-antics-v3-1-wave5a-sliced-lock-prover.md`):**
    - **The slice** (`verify/lock_slice.rs`) keeps `stack_obj`, the
      tracked lock attributes and every trap-deciding operand, closed
      under data dependence, parameter fills and control dependence over
      a coarsest-bisimulation quotient of each tree (exits merged unless
      a callee's result matters). Every other slot is widened to
      `Unknown` before the `visited` lookup.
    - **Soundness:** projection is one more widening, every transfer
      function already accepts `Unknown`, and the held set, lock
      attributes, `stack_obj`, `synchronous` and the frame shape are
      never projected, so a sliced proof holds against the VM. A failed
      slice reruns the exact walk and reports its verdict and trace;
      under `cfg(test)` every sliced proof is cross-checked against it.
      A verdict can move from a false leak to a proof, never back.
    - **Open pack:** the 46 lock proofs explore 5,856 states instead of
      66,363 (8.8%), all by the slice alone; the largest is 848 (each of
      the double bed's sleeps). A busy test stereo that was inconclusive
      past the 8,192-state limit proves in 48.
    - **Test move (#854's residual):** the 76 `live_equiv` tests that
      use only the library API move to `sims-antics-verify`; the 10 that
      run the `sims-antics` command stay in `sims-antics-lift`, sharing
      the fixtures by `#[path]`.
  - **`.antics` v3.1 Wave 5B-1: a direct v2 → typed backend (#879,
    `c449decd3`,
    `docs/decisions/20261207-antics-v3-1-wave5b1-direct-mir-backend.md`):**
    - `ExpandedV2Object::air` is an `AirModule` (preamble, typed BCON and
      STR# tables, tree texts) instead of one string; `to_ast()` builds
      the `ast::Module` with each tree parsed alone, falling back to the
      whole text for irregular modules, and feeds the unchanged lowering
      and encoder. `text()` prints the old string on demand.
    - `TextMemo`, a bounded process-wide memo, shares the lexer and
      parser reads of `raw` blocks and MIR lines.
    - The `.air` text, IFF, WAV and pack FAR hashes of all 2,382 v78
      files and the 27 open-pack objects are identical.
      `check-corpus --jobs 8` (best of three, loaded machine): strict4
      21.64 s → 16.90 s (−22%), beh4 24.34 s → 21.87 s (−10%).
  - **`.antics` v3.1 Wave 5B-2: typed MIR instructions and passes (#880,
    `3154bfee0`,
    `docs/decisions/20261207-antics-v3-1-wave5b2-typed-mir.md`):**
    - MIR lines carry a memoized typed form (`Code<F>`, read by
      `LineParser`), `finish` returns a `Finished` body, `body_ast`
      builds `ast::Stmt`s from nodes without lexing the body, and
      `AirTree` holds a typed header; `parse_tree_shared` is removed. The
      frame, effects, option-alias, entry-save and opt passes read nodes
      and line tokens instead of text.
    - 97.8% of the 56,492 corpus trees build typed (the rest were raw
      node graphs and escaped labels); output is byte-identical.
      `check-corpus`: strict4 −6%, beh4 −5%, after a shared body parse
      fixed a first version that was slower than 5B-1.
  - **`.antics` v3.1 Wave 5B-3: typed raw blocks, no `Laid` bodies, typed
    lint and lift consumers (#881, `805357914`,
    `docs/decisions/20261207-antics-v3-1-wave5b3-direct-typed-mir.md`):**
    - **Policy (user-approved, kept by 5B-4 and 5C-1):** `expand`'s
      `.air` text may differ but must stay valid; the invariant is the
      compiled IFF, WAV and FAR bytes.
    - `RawCode` lexes and parses a `raw { .. }` block once per text,
      shared across builds; `Laid` bodies become canonical `Mir` (896
      files' `.air` reindents), labels are always escaped, and
      `AirModule` holds built trees only, with `take_tree_locals` and
      `tree_frames` replacing the lift's and the lint's text edits and
      scans. The lint's frames now follow the compiler (no frames for
      tables, a primitive's `local:` field counted); lint output is
      identical file by file.
    - IFF, WAV and FAR bytes identical; `check-corpus` flat within noise.
      **Left:** `take_tree_locals` still gives `min_locals` objects no
      locals counts (a lift behaviour change of its own).
  - **`.antics` v3.1 Wave 5B-4: a typed event emitter, raw regions and
    100% typed trees (#882, `f8057c862`,
    `docs/decisions/20261207-antics-v3-1-wave5b4-direct-emission.md`):**
    - The emitter is a log of typed events (`Inst`, `If`/`ElseIf`/
      `Else`/`End`, `While`, `Block`, `Raw`), with marks replacing the
      ~15 text splice sites; `finish` assembles nodes and parses no body.
      A raw block's lines become MIR events, or one opaque `RawRegion`
      when they do not nest alone or hold whitespace `.air` refuses; a
      body with a block left open across raw blocks is read whole.
    - **All 56,492 trees (100.0%) are built from typed nodes by
      `AirTree::decl`**: the old 1,245 `Text` bodies are 1,139 trees with
      a raw region and 106 with an unmodelled `Inst`. `Finished::Text`,
      `parse_body_shared`, `parse_module_shared` and the deep-stack span
      shift are deleted. IFF, WAV and FAR bytes identical (78 files'
      `.air` differs in whitespace only); `check-corpus` flat within
      noise after a digest-keyed finish memo.
  - **`.antics` v3.1 Wave 5D-0: every tree of the install proven (#884,
    `81e41154a`,
    `docs/decisions/20261207-antics-v3-1-wave5d0-100pct-proof.md`):**
    - **Behavioral:** 26,206 of 26,206 private trees proven across all
      1,191 objects (2,802 identical, 23,404 equivalent; 0
      inconclusive, 0 omitted, 0 different), from 26,110 with 95
      inconclusive and 1 omitted. No verifier code changed, and each
      tree is still checked against the original's own bytes.
    - **The two fixes, both in `sims-antics-lift`:** a format-`0x8001`
      header with more than four arguments or locals (one damaged tree)
      is written behaviorally with the frame the VM builds
      (`frame_clamped`, `args.min(4)`), proven Equivalent against the
      real header; and an extra definition is a catalog variant only
      when `variant_callbacks_match` holds for every slot the build
      fills, so a variant whose own `load` callback differs is left to
      the base and the overlay keeps the original tables byte for byte.
    - **Strict:** 26,110 → 26,195 proven (10 inconclusive, 1 omitted):
      the damaged tree has no strict spelling, so it and its 10 callers
      stay unproven there.
  - **`.antics` v3.1 Wave 5D-1: lean-TCB behavioral frame wins (#883,
    `6dd29a1f8`,
    `docs/decisions/20261207-antics-v3-1-wave5d1-lean-tcb-frame.md`):**
    - Behavioral relation only; strict output is unchanged bit for bit.
      **The stack object** is a tracked frame cell: observed by every
      event that can read it and at a fault, not at a normal exit,
      havocked by primitives, calls and store-havocking writes. **A
      private helper's last branch result** is dead at a normal return
      (it reaches only `release_use`, and uses are counted only for
      root pushes), with one assumption line per helper (no external
      Run Tree By Name, saved queues name current actions, a person's
      uses match its frames). (Batch 70: #898 superseded this; the
      behavioral relation now ignores the last branch result
      everywhere, and the per-helper machinery is removed.)
    - **Kept observed after a `sims-vm` audit:** fault-exit temps (reset
      and Idle For Input expose them) and the scratch pointer (its
      unsound upper bound moved no verdict and only 2 raw statements).
      The review added a semi-global interaction table's actions and
      guards as roots and tightened the route witness.
    - Corpus (measured on #881's main, before #884): 13 objects lose 26
      raw statements in idiomatic trees (1,329 → 1,303), 1 tree moves to
      identical, the 95 inconclusive trees unmoved. Frame storage and
      instruction counts stay outside the relation.
  - **`.antics` v3.1 Wave 5C-1: typed MIR atoms (#885, `f02719d7e`,
    `docs/decisions/20261207-antics-v3-1-wave5c1-typed-atoms.md`):**
    - `v2/mir/atom.rs` replaces `Code<F>`: typed operands (`Opnd`), `Inst`
      and `Cond` forms and primitive `Call`s that write their spelling
      and tokens and build their AST directly; a spelling that does not
      print back exactly stays a `Text` atom. The 101 `inst(&format!(..))`
      and 106 header sites write forms, and `out_operand_write_with`, the
      counter scans, the entry-save check, the context probes and
      `names_token` read forms.
    - **Deleted:** `parser::LineParser`, `lexer::tokenize_shared`,
      `v2/mir/code.rs` and `mir::events_text`. The review fixed five
      typed reads that differed from `.air`'s (among them `flags:4` read
      as a positional argument).
    - Bytes and `.air` text identical. **No measurable speed win**, and
      net +2,045 lines (the reduction is expected from 5C-2).
  - **`.antics` v3.1 Wave 5D-2: verifier 16-bit algebra, pure global
    reads and by-value operands (#886, `54d144f6b`,
    `docs/decisions/20261207-antics-v3-1-wave5d2-algebra-and-pure-reads.md`):**
    - **Algebra (both relations):** `fold` computes exactly what
      `sims-vm` stores, and `mk_op` rewrites only by laws that hold for
      every pair of 16-bit values (identities, annihilators, constant
      gathering, commutative ordering, Set/Clear Flag overwrite), each
      checked in `sims-vm` over all 65,536 `i16`s. Path conditions solve
      equal symbols, pins and flag tests (flags 0 and 16 test `x < 0`).
    - **Soundness fix:** a negative square root was a checker trap,
      which hid what two trees did after it; `sims-vm` stores 0 and
      continues, and so does the checker now (pre-existing, found in
      review).
    - **Behavioral only:** reads of `Global(0..32)` other than Global 3
      are pure (no event; one symbol until the next event), and the
      generic operands of Breakpoint, Alter Budget, Set Motive Change,
      Test Object Type and Sim Interacting With compare by value when
      every one is a literal, temp, in-range parameter or written local
      (`BY_VALUE`).
    - **Left:** library BCON constants (need `LiveContext` in
      `sims-antics`), Global 3 and globals 32..64, other primitives'
      operands, and laws needing unbounded integers. No corpus relift is
      reported.
  - **`.antics` v3.1 Wave 5C-2A: slimming the lift tests (#887,
    `311a11002`,
    `docs/decisions/20261207-antics-v3-1-wave5c2a-lift-test-slimming.md`):**
    - Tests only: shared `wrap_*`, `assert_contains_all` and
      `assert_same_bytes` helpers, shorter assertion runs, four covered
      tests and ~20 covered cases removed, and most `.air` text checks
      turned into compiled BHAV or IFF-byte checks (`.air_source()` calls
      74 → 18, local `tree_air` helpers 38 → 0). 74,628 → 69,984 lines
      (−4,644), 1,345 → 1,341 integration tests.
    - The −25k to −40k target was not met: nearly every test was a
      distinct case. Eleven over-eager ports were restored in review
      (about 420 lines), and the `.air` uses kept are listed for Wave 5C
      to retire.
  - **`.antics` v3.1 Wave 5C-2B: lint walker unification (#888,
    `8595ecd40`,
    `docs/decisions/20261207-antics-v3-1-wave5c2b-lint-unification.md`):**
    - Shared `group_close` / `head_brace` bracket helpers (ten copies),
      `expr_any`, `lint_one`, `behavioral_candidate`, `warn` and
      `binds_const`; `only_called` filled once per file, and `dead_tree`
      and `void_fn` reuse the linter's tokens and AST. −440 lines (−399
      production), far short of the −5,000 hoped for: the remaining
      walkers each track scope or flow.
    - Parity: per-file `lint --json` on all 2,382 v78 files and a
      119-object `--fix` lift in both modes are byte-identical.
      `check-corpus --jobs 4` strict4 −5.8%, beh4 −3.1% (within the
      runs' spread).
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4 and the store layout 1
    are unchanged across the batch; the open-pack save slot key goes
    `open-pack:v4:` → `open-pack:v7:` (#872, #874, #876).
- **Done (Batch 70 — Roadmap Batch 69, `.antics` v3.1 Waves 5C-2, 5C-3, 5D-3 and 5D-4, and `.antics` v3.2 Waves 6A to 6G: `assert!`, `Option` Adapters, Typed Names, `mut` Cursor Handles, Engine Enums, `Mutex<T>` and `on_drop`, Inline `#[test]`, Compiler-Enforced `let mut` and `call_with_temps!`, #889–#916):**
  - **Roadmap Batch 69 (#889, `c5cb31ce5`; no ADR):** the Batch 69 entry
    above.
  - **Batch-wide bounds:** every compiler wave keeps the IFF, WAV and FAR
    bytes of all 2,382 v78 files, the 27 open-pack objects and the
    open-pack FAR, except where an entry says otherwise (#894, #901,
    #904, #912). Every lifter wave keeps the lifted corpus's proofs:
    behavioral 26,206 / 26,206 trees and strict 26,195 / 26,206 (10
    inconclusive, 1 omitted), with no tree lost and none different.
  - **`.antics` v3.1 Wave 5C-2: typed builders and reader-free atoms
    (#890, `95ece27b8`,
    `docs/decisions/20261207-antics-v3-1-wave5c2-typed-builders.md`):**
    - Every primitive builder returns a `Call`
      (`Call::new(name).arg(..).key(..)`), with two new fields for the
      forms that were text: a raw `opcode` and a `pad` (`Pad::Fill` /
      `Pad::Bytes`). Jumps and returns are `Inst::brk` / `cont` / `ret`,
      and `TreeLowerer::inst(&str)` is gone. A padded or raw-opcode call
      is still a `Text` atom of its spelling.
    - The reader is deleted: `read_inst`, `read_cond`, `Call::read`,
      `agrees`, `Writer` and the per-spelling memos. An atom is its form
      plus its spelling, and every `.air` read goes through the
      spelling's facts, read once per distinct spelling. Passes rename
      and unpin typed atoms by their parts (`Inst::rename`,
      `map_operands`, the `PIN_SLOT` unpin), falling back to the
      spelling only for `Text` atoms.
    - All IFF, WAV, FAR and `.air` outputs identical. Production code
      −125 lines (net −3 with tests); a compile-only dump −2.0%,
      `check-corpus` within noise. The review fixed a raw call whose
      spacing changed its bytes (`random( __v_a_0, 2)`, pre-existing; no
      corpus file spells it).
    - **Left (its §6):** `classify`, `idents` and `plain_store` still read
      a spelling; `layout_free_raw_lines`; raw and padded calls as `Text`
      atoms until a typed primitive table; `Opnd::of` for builder
      arguments that arrive as `.air` text; the text fallbacks; and
      5B-4's region depth bail and unmodelled-`Inst` trees.
  - **`.antics` v3.1 Wave 5C-3: the typed structure lift (#893,
    `d5572853e`,
    `docs/decisions/20261207-antics-v3-1-wave5c3-typed-structure-lift.md`):**
    - Each decoded instruction carries a typed form, and the structurer's
      emitters build the `Vec<ast::Stmt>` as they write each line, with
      the parser's spans. `lift_bhav_structured_typed` and
      `_labelled_typed` return a `TypedLift`; the untyped entry points
      keep their signatures and text.
    - `decompile/model.rs` reads the statements: no production caller of
      `parse_module` remains in `sims-antics-lift/src`.
    - A check build asserted typed = parsed on every structured lift of
      all 1,191 objects (about 120,000 calls per mode): 0 differences,
      and every lifted file byte-identical in both modes. The replaced
      step is −13.8% CPU (9.72 → 8.38 s), only 0.07% of a strict batch.
    - **Left:** the labeled-CFG lift is still text only (written raw),
      and `TypedLift` still carries its text for raw fallback, line
      ranges and the two-order comparison.
  - **`.antics` v3.1 Wave 5D-3: pure person reads once the running
    object is a person (#896, `36f14b5db`,
    `docs/decisions/20261207-antics-v3-1-wave5d3-me-is-person.md`):**
    - **Behavioral relation only**, scope 18 (my person data) words
      `0..80`. The first read records one index-free `RequirePerson`
      event that may fault; later reads are pure symbols until the next
      event, so reads of different words reorder and merge. Word 37 (the
      only word `sims-vm` can mark unknown) keeps its own read event.
    - Only `Expression` reads: a primitive operand naming a person word
      stays opaque, since Relationship resolves its value with write
      intent, which releases portraits or queues refreshes for some
      words (the review's one high finding). Words 80–255, scope 19 and
      motives stay opaque.
    - **Model assumptions:** every person holds at least 80 words and no
      word but 37 is ever unknown, as for every world `sims-vm` builds; a
      hand-built world or decoded snapshot can break both. 11 tests run
      each rewrite in `sims-vm`. Strict output is unchanged.
  - **`.antics` v3.1 Wave 5D-4: the behavioral relation ignores the last
    branch result (#898, `2055cf7eb`,
    `docs/decisions/20261208-antics-v3-1-wave5d4-behavioral-ignore-last-result.md`):**
    - A `sims-vm` audit puts every `last_result` read in three groups:
      after a return wrote it (the returned value, which every relation
      compares); before a return overwrites it, which reaches only bit
      0x20 of a person's last-action flags; and the port's own two-copy
      animator step. A sweep of the original's image finds that bit read
      only by the developer log writer and copied by the lot stream.
    - So the behavioral relation observes it nowhere: not at a normal
      exit, a fault, a primitive or a call event. Wave 5D-1's
      private-helper machinery (root sets, the open Run Tree By Name
      rule, three assumptions per helper) is removed. Strict is unchanged
      and bit-exact.
    - **Tradeoff:** an equivalent rewrite may change that saved bit and
      the debug log's result column, and `step_both_ways` may refuse one
      of two proven trees (a port refusal, outside the relation, like
      popped frames and dead temps).
    - Behavioral corpus: `if !(` 9,597 → 96, `!(` 17,599 → 4,443, `raw {`
      1,211 → 1,143, 239 trees identical → equivalent, none inconclusive
      or different; batch lift 12 m 49 s → 9 m 38 s (−25%).
    - **Left:** `step_both_ways` could keep the first copy instead of
      refusing (`sims-vm`); the lift's `last_result_overwriters` and an
      `else if` merge regression (fixed by #906).
  - **`.antics` v3.2 Wave 6A-1: Rust-native ergonomics (#891,
    `933bc06db`,
    `docs/decisions/20261207-antics-v3-2-wave6a1-rust-ergonomics.md`):**
    - **`assert!(cond);`** is the statement it stands for: `cond?;` on a
      call, else `if cond {} else { panic!() }`; `assert!(false)` is the
      error exit itself. Refused: a message, value use, and inside
      `defer` (diagnostics name the spelling).
    - **`#[cancel_on_abort]`** on a `while`, `loop` or range `for` builds
      the suffix form's bytes; refused in a tree with no Sim.
    - **Typed names:** `SpriteShape::` and `SoundPreset::` variants
      (canonical names only; aliases stay strings), typed top-level
      `const NAME: i16 | u16 | u32`, `Sound::fwav("name")` with no ID.
      Automatic tree IDs (4096..=8191, pinned IDs first, then `init` and
      `main`) were already in the compiler and are now pinned by tests.
    - **`-> bool` interaction methods**, with every path returning a
      value; a void interaction keeps `return false;` early. The removed
      `repeat` loop's parser path is gone, so `repeat` is a plain name.
  - **`.antics` v3.2 Wave 6A-2: the open pack adopts Wave 6A, and the lift
    writes `assert!` (#894, `d6bd9d743`,
    `docs/decisions/20261207-antics-v3-2-wave6a2-open-pack-and-assert-lift.md`):**
    - **Open pack:** 30 `SpriteShape::` and 58 `SoundPreset::` names, 26
      `#[cancel_on_abort]` loops, 57 `-> bool` interactions and
      `#[derive(Default)]` on 19 objects. Only the 17 `init` trees that
      lose their zero writes change bytes; they differ only if something
      re-runs `init` on a live object without a reset, which nothing in
      the pack does. Tree IDs stay pinned, since saves resume threads by
      tree ID. Tile `shape:` fields stay strings.
    - **Lift:** a guard whose one arm is the error exit becomes
      `assert!(c);` or `f(..)?;` (not where `!` would need parentheses,
      in cleanup-wrapped animation handlers, or with forced raw code).
      Behavioral `assert!` 0 → 155 and `panic!();` 6,361 → 3,726; strict
      0 → 121 and 7,007 → 6,128. 22 behavioral trees move identical →
      equivalent (helpers made void). `repeat` is no longer reserved.
  - **`.antics` v3.2 Wave 6B-1: expression `if`/`match`, tail returns and
    `Option` ergonomics (#892, `6df35ecda`,
    `docs/decisions/20261207-antics-v3-2-wave6b1-expr-option.md`):**
    - Value `if`/`match`, value arms and tail returns already compiled to
      their statement bytes and are now pinned; `return if/match ..;` of
      `Some`/`None` in an `Option` tree is new (every arm must return).
    - **`.unwrap_or(d)`, `.unwrap_or_else(|| d)`, `.is_some()`,
      `.is_none()`** on a call to an `Option` tree, each lowering as the
      `if let` or test it replaces. An eager default may not call,
      divide or hold `?`.
    - A `-> Option<T>` tree must name `Some`/`None` in every return;
      `Some`/`None` elsewhere are refused with a pointer to `if let`.
    - **Measured and kept:** `?` on an `Option` stays the error exit
      (140 corpus sites in 25 files rely on it); `self.attr = if ..`
      keeps its scratch local. (Batch 71: #921 gave `-> Option<T>`
      helpers Rust's `?`; tree bodies keep the error exit until the lift
      rewrites those sites, and `self.attr = if ..` in place was dropped
      again.)
  - **`.antics` v3.2 Wave 6B-2: enum state machines, `#[rel_row]`, named
    person words and expansion bits (#895, `19979fa1e`,
    `docs/decisions/20261207-antics-v3-2-wave6b2-enums-and-names.md`):**
    - An enum field may take `#[derive(Default)]`'s zero when one variant
      is 0 (typed writes only; a raw write or an older save can still
      leave an undeclared value).
    - **`#[rel_row]`** enums name relationship columns
      (`std::engine::RelColumn` is one); `.column(c)` now refuses another
      `std` enum's or a bitflags constant, `T::from_raw(c)` included.
    - **Names:** 17 person words (the 15 interest scores, `zodiac` 70,
      `next_footprint_extension` 72) and three more `Expansions` bits
      (1, 2 and 5), all from `sims-ui` / `sims-vm` sources.
    - Extern contexts with `#[temp(N)]` parameters already compiled to
      the hand-staged bytes; now pinned. The lint withheld the new names
      until the lift wrote them (#906 turned them on).
  - **`.antics` v3.2 Wave 6B-Lift (#900, `dc8f60f51`,
    `docs/decisions/20261207-antics-v3-2-wave6b-lift.md`):**
    - Extern signatures keep their contexts beside inferred `#[temp(k)]`
      parameters; pass-throughs whose temps are all bindings in scope
      name them (`f(sim, roll, other)` or `f(sim, temps(roll, other))`);
      the 17 person words and three bits are written by name; final
      `return x;` lines become tails in strict mode too; and
      `if let Some(v) = f() { x = v; }` over a literal default becomes
      `.unwrap_or(..)`, a tested `Option` call `.is_some()`/`.is_none()`.
    - Every rewrite is byte-gated per group (at most 8 builds a pass).
      Scorecard (pre-rebase): strict `return true;` 25,670 → 15,806;
      behavioral numeric `.person[N]` 4,247 → 3,129 and `has_bit(` 1,396
      → 1,031; `.unwrap_or` 30, `.is_some()` 104, `.is_none()` 71.
      Proofs unchanged in both modes.
    - After #898's flips, the ladder re-runs the lint spellings on a
      flipped build, fixing two behavioral files that failed
      `lint --fix --dry-run` on `main`.
  - **`.antics` v3.2 Wave 6C: `mut` cursor handles (#897, `d07539da0`,
    `docs/decisions/20261207-antics-v3-2-wave6c-mut-cursors.md`):**
    - `let mut o: Object = E;` and `#[stack_obj] mut o: Object` may be
      assigned whole (`o = E;`) or stepped
      (`SetToNext::part().step(&mut o)`), each building its `stack_obj`
      spelling's bytes. For `o`'s own allocation a write is a
      definition, not a move; a restore that would read a save taken
      before a write is refused, with a hint to save by hand.
    - Closes #862's walk whose initializer is not adjacent (it can be
      written as it runs); moves before `Unstated` primitives stay open.
      The review also closed a pre-existing Wave 3C hole: a walk body
      naming a handle bound outside it is now refused.
    - **Left:** `p = q;` between two handles builds a redundant
      self-assignment (Batch 71: #921 found it builds no
      `stack_obj := stack_obj;` node, and a test pins it); in-region
      saves need path-addressed saves.
  - **`.antics` v3.2 Wave 6C-2: the lift writes `mut` cursor handles, and
    behavioral polish (#906, `83290ae3c`,
    `docs/decisions/20261208-antics-v3-2-wave6c2-mut-cursors-and-polish.md`):**
    - Cursor moves become `mut` handle writes in both modes (walk
      regions, raw-block bodies and constant writes keep the register),
      byte-gated and lint-gated per body; behavioral `let`s sink into the
      innermost block that uses them; `match` arms equal to `_` go;
      `flip_negations` drops its strict-era gates, and the `else if`
      merge runs before the flips. The lint now proposes the Wave 6B-2
      names.
    - Behavioral / strict: lines with `unsafe` 31,310 → 21,864 (−30.2%) /
      38,658 → 30,514; `stack_obj` tokens 39,398 → 16,623 (−57.8%) /
      83,326 → 48,256; `#[stack_obj] mut` parameters 0 → 3,370 / 3,332.
      Behavioral warnings 6,979 → 6,988.
    - **Left:** 100 behavioral `if !(` sites in trees whose proof cuts at
      loop heads (verifier work).
  - **`.antics` v3.2 Wave 6C-Types-1: engine enums on their words, and the
    person-runner check (#908, `471332442`,
    `docs/decisions/20261208-antics-v3-2-wave6c-types1-engine-enums.md`):**
    - Seven new `std::engine` enums checked against `sims-vm`: `Posture`,
      `SkinTone`, `RouteResult` (0–13, the refusal priority for 8–13),
      `Pace`, `OutdoorRule`, `SnapResult` and `TimeOfDay`; the
      `ClosedDirections` bitflags on object word 53; and `InterfaceMode`
      on `world.interface_mode`. The words are lenient (raw `i16` uses
      still build) and staged, so the lint proposed nothing yet.
    - **Person-runner check:** a lifecycle hook that reaches, through any
      calls or engine dispatch, a tree reading a person cell of its
      runner is refused; objects of type 2 are skipped.
    - **Left:** a hook's own person cells and motives are not counted
      yet; raw blocks, indirect calls and `ObjectId` aliases are not
      followed.
  - **`.antics` v3.2 Wave 6C-Types-2: the lint and the lift write the
    engine enums (#911, `6fe0f866a`,
    `docs/decisions/20261208-antics-v3-2-wave6c-types2-lift-engine-enums.md`):**
    - The staged words are plain `Enum`s; a `match` on a lenient bitflags
      word takes its flags as patterns (`RouteSide::Back =>`);
      `untyped_engine_constant` proposes the variants and direction
      masks, and the lift writes them through its byte-verified lint
      ladder.
    - Behavioral: typed variants 109 → 2,002, raw enum compares 643 → 0,
      raw stores 969 → 23, raw arms 304 → 0. Strict: 117 → 1,292, 409 →
      0, 753 → 23, 36 → 0. The 23 left are values no variant names
      (`posture = -1`, an empty mask); `time_of_day` orderings stay
      numbers.
  - **`.antics` v3.2 Wave 6D-1: scope-exit `Drop`, `Mutex<T>` and
    `on_drop` (#899, `d11e7fff5`,
    `docs/decisions/20261208-antics-v3-2-wave6d1-mutex-and-mir-drop.md`):**
    - **Guards** run their glue on every exit, newest first:
      `MutexGuard` from `field.try_lock()` / `try_lock(holder)`, and
      `ScopeGuard` from `on_drop(|| { .. })`. `drop(g)` releases early
      and `g.defuse()` forgets an `on_drop`; a release in a nested block
      must be followed by a return, so no drop flags are allocated.
    - **`Mutex<()>` / `Mutex<ObjectId>` fields** are one word each, read
      only through `try_lock`, `is_locked()` and `holder()`; `.lock()`
      is refused (a tree cannot wait), a holder must be a live ID read in
      place, `Init` and a `reset` hook clear every mutex, and re-entry
      in scope is refused.
    - The old forms still compiled; 18 VM cases check the unlocks on
      every exit.
  - **`.antics` v3.2 Wave 6D-2A: the open pack on `Mutex<()>` and
    `on_drop`, and the held-entry lock proof (#901, `ea5087850`,
    `docs/decisions/20261208-antics-v3-2-wave6d2a-open-pack-mutex.md`):**
    - 23 locked fields become `Mutex<()>`; the 43 `lock =` interactions
      take the lock first in their actions and test `is_locked()` in
      their guards; the three `defer` blocks become `on_drop` (the
      fridge's refund defused on success).
    - **Behaviour change under contention only:** a second Sim that
      passed the guard now gives up instead of sharing the object and
      clearing its holder's lock (five new specs).
    - **Verifier:** a tree that tests a lock word before taking it must
      keep it held on every exit when it finds it held: 99 lock
      invariants (56 release + 43 held-entry), 0 violations.
    - Save slot `open-pack:v7:` → `open-pack:v8:`. **Left (closed by
      #904):** the fridge's fallback search stopped on a mixed lot, as
      the guard summary did not read `is_locked()`.
  - **`.antics` v3.2 Wave 6D-2B-Prep (#904, `72866689d`,
    `docs/decisions/20261208-antics-v3-2-wave6d2b-prep-compiler-polish.md`):**
    - The guard summary reads `self.m.is_locked()`, restoring the
      fridge's fallback (only `open-fridge` and the FAR change bytes);
      a tail may end a final `unsafe { }` block; the formatter puts a
      `dead_nodes` footer on its own line; and a bitflags test
      (`contains` and friends) no longer ends a `#[temp(N)]` binding.
    - Person words already resolved on `me: &Actor` (pinned by tests).
      The `actor(me)` gap it recorded was closed by #908.
  - **`.antics` v3.2 Wave 6D-Lift: tails in `unsafe` and before footers,
    and `Mutex` lock fields (#909, `8e63dd620`,
    `docs/decisions/20261208-antics-v3-2-wave6d-lift.md`):**
    - Strict `return ..;` lines 37,518 → 31,956 (`return true;` /
      `false;` 29,580 → 25,679).
    - **`Mutex` fields:** a measurement found 0 honest locks in the
      install's objects (acquire and release split across trees, or
      multi-value states), so none are written there; a lift of the
      open pack's builds recovers 12 (strict) / 13 (behavioral) of its 23
      fields, the rest refused by bytes.
    - **Measured, not lifted:** scripts' own relationship columns 3 and 4
      (no name to give them); `last_result_overwriters` stays live for
      strict cache keys.
  - **`.antics` v3.2 Wave 6D-2B: `lock =`, `with lock` and `defer` deleted
    (#910, `831d1185b`,
    `docs/decisions/20261208-antics-v3-2-wave6d2b-delete-legacy-locks-and-defer.md`):**
    - `Mutex<T>` guards and `on_drop` are the only locking and cleanup
      model. The parser refuses each old form with its replacement;
      `with` and `defer` stay plain names. The lint's `stack_obj` clobber
      walk follows guard scopes, drops and defuses.
    - The formatter settles a one-line `if` argument in one pass, so the
      lift's four-pass `format_settled` loop is gone.
    - Net −91 lines (+1,717 / −1,808 across 110 files); all outputs
      byte-identical; 604 open-pack tests and 99 lock invariants.
  - **`.antics` v3.2 Wave 6E-1: inline `#[test] fn`s, `assert_eq!` and
    `assert_ne!` (#902, `a13058540`,
    `docs/decisions/20261208-antics-v3-2-wave6e1-inline-tests.md`):**
    - `#[test]` (optionally `#[should_panic]`) on an inherent method or a
      top-level `fn`, as the object or as a Sim with the object as its
      stack object; it passes at the true exit (or the error exit for
      `#[should_panic]`). `assert_eq!` / `assert_ne!` work in every body.
    - Production builds parse tests but never build them. The test build
      pins tests above every used private ID and fails if any production
      chunk changes or a test adds a non-tree resource. The lint lints
      test bodies, and fixes must keep the tests building.
  - **`.antics` v3.2 Wave 6E-2A: running inline tests on `sims-vm` (#903,
    `27ffe2973`,
    `docs/decisions/20261208-antics-v3-2-wave6e2a-inline-test-runner.md`):**
    - `run_inline_tests_{source,file,dir}` in `sims-antics-verify`: a
      fresh lot per test, a `sim` test run as a player-picked action
      (with its object use) for at most 60 lot updates (the first motive
      decay), an object test under an instruction budget;
      `#[should_panic]` passes only at the test thread's error branch.
    - First suites: 8 open-pack objects, 31 tests; the pack stays
      byte-identical with 99 lock invariants.
  - **Open pack inline suites on every object (#905, `28c664fcd`; no
    ADR):** the other 19 objects gain 2–4 tests each, so 27 / 27 carry a
    suite (89 tests). 36 of 37 hand-made production mutations are caught
    (the survivor is equivalent). **Left:** the front door's record
    writes need a `sims-vm` test lot with real rooms.
  - **`.antics` v3.2 Wave 6E-2B: `sims-antics test` and `check --tests`
    (#907, `87ea1b4d1`,
    `docs/decisions/20261208-antics-v3-2-wave6e2b-cli-test.md`):**
    `sims-antics test [--filter] [--list] [--json] <path..>` runs inline
    tests and `.test.toml` cases together, in `cargo test`'s output
    format (a versioned JSON document with `--json`):
    `sims-antics test open-pack` runs 604 (89 inline, 515 spec).
    `check --tests` also builds each object's tests.
  - **`.antics` v3.2 Wave 6F-1: compiler-enforced `let mut`, and a `match`
    in a constant argument (#912, `1a0c41a33`,
    `docs/decisions/20261208-antics-v3-2-wave6f1-compiler-let-mut-and-const-arg-match.md`):**
    - A `let` written after it holds a value (`&mut`, a flag method, a
      compound or second assignment) must say `mut`, by one rule shared
      with the lint; raw `->`/`goto` edges and rebinding `match` arms
      leave a body unjudged. `missing_mut` is retired, `needless_mut`
      stays, and the lift puts each needed `mut` back. 354 older v78
      files (177 per mode) are now refused for a missing `mut`; a relift
      writes it.
    - **A constant argument may hold a `match` / `if`** whose arms are
      values or leave (`Anim::new(match s { 0 => 3, _ => panic!() })`),
      building the per-arm calls' bytes, only where the call does not
      build as written and under purity and exhaustiveness rules. Two
      branching arguments are refused (no source had one).
  - **`.antics` v3.2 Wave 6F-2: lifter branch polish (#914, `01ed3d370`,
    `docs/decisions/20261208-antics-v3-2-wave6f2-lifter-polish.md`):**
    - Five passes, each byte-gated (strict) or proof- and lint-gated
      (behavioral). Behavioral / strict: asserted `_` arms 54 → 0 / 51 →
      0 (now `K => ..` and `_ => panic!()`); call arguments holding a
      branch 460 → 575 / 295 → 336; guards before a short tail 1,100 →
      493 / 990 → 517 (only where `!C` adds no `!`); pure twin `if`s 293
      → 282 (behavioral only); `let .. = match` on a value 22 → 51.
    - 48 behavioral trees move identical → equivalent; proofs hold.
  - **`.antics` v3.2 Wave 6G-1: `call_with_temps!`, and in-place staging
    (#913, `7fd7b5841`,
    `docs/decisions/20261208-antics-v3-2-wave6g1-call-with-temps.md`):**
    - `unsafe { call_with_temps!(<call>) }` is the explicit pass-through
      of a tree or `extern mod` call, only inside `unsafe`, naming no
      argument word; it builds `f(temps)`'s node. A new
      `unsafe { .. }?;` statement form goes with it.
    - Typed calls stage locals, parameters and constants in place, so a
      `#[temp(0)]` binding passed beside a local builds the
      pass-through's bytes with no scratch copy.
  - **`.antics` v3.2 Wave 6G-2: the lift writes no `f(.., temps)` (#915,
    `01d6eba57`,
    `docs/decisions/20261208-antics-v3-2-wave6g2-lifter-call-with-temps.md`):**
    - The last ladder steps write every pass-through as a typed call
      (about 810 behavioral, 70 strict) or `call_with_temps!` (5,539 /
      2,246). Bare `f(.., temps)` 4,461 / 1,410 → 0 and staged
      `f(.., temps(..))` 1,886 / 905 → 0 across all 2,382 lifted files,
      every verdict kept (behavioral 26,206 / 26,206). Behavioral
      scratch-word locals 17 → 107.
    - **Left:** a typed call's own word at position 1 or more emits
      `temp[k] := temp[k]`, so strict keeps `call_with_temps!` there;
      compound arguments are snapshotted; scratch-word demotion is
      limited by the scratch-pointer check, `Route::to` and
      `PARAM_READERS` primitives.
  - **`.antics` v3.2 Wave 6G-3: `f(.., temps)` and `f(.., temps(..))`
    leave the language (#916, `5e555091e`,
    `docs/decisions/20261209-antics-v3-2-wave6g3-delete-temps-overloading.md`):**
    - The parser refuses `temps(..)` and lowering refuses a bare `temps`
      argument, each pointing at `call_with_temps!` or named arguments.
      `temps` is no keyword: a local or parameter so named is an
      ordinary argument.
    - The lift keeps both forms internally under `LiftSyntaxGuard` (ten
      passes read them; moving them off would change the lifted text
      and need a relift), and its final build runs without the guard.
      `unused_decl` counts `call_with_temps!` as a read of a
      `#[temp(k)]` binding.
    - 2,382 / 2,382 files and 81 / 81 open-pack hashes identical; the
      lifter's output is unchanged.
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4 and the store layout 1
    are unchanged across the batch; the open-pack save slot key goes
    `open-pack:v7:` → `open-pack:v8:` (#901).
- **Done (Batch 71 — Roadmap Batch 70, `.antics` v3.3 Waves 5C-4, 5E-1 to 5E-4, 7A-1 and 6H: Measured Compiler, Verifier, Lift and Lint Speed, `Option` Helpers with Rust's `?`, and Caller Contexts, #917–#924):**
  - **Roadmap Batch 70 (#917, `ba0faf1d8`; no ADR):** the Batch 70 entry
    above.
  - **Batch-wide bounds:** every speed wave (#918, #919, #920, #922,
    #923) changes no output: the IFF, WAV and PACK bytes of all 2,382
    v93-6g files and of the open pack (81 / 81 PACK hashes), the lifted
    files wherever a wave lifts, and `check-corpus`'s reports (0
    failures, 6,991 behavioral and 8,399 strict warnings) stay main's.
    #921 keeps every compiled byte too; #924 is the one wave that moves
    the lifted corpus (v93-6g → v94-6h, behavioral only). Speed figures
    are instructions retired (`/usr/bin/time -l`), since the shared
    machine's load (40–270) makes wall and user time noise; each wave's
    figure is against main at the time it was measured.
  - **`.antics` v3.3 Wave 5C-4: measured MIR pass speedups, one statement
    splitter (#918, `821552fbf`,
    `docs/decisions/20261209-antics-v3-3-wave5c4-typed-mir-passes.md`):**
    - Profile first: the enum table rebuilt for every tree (7.97% of
      samples) and three full liveness runs per tree (7.87%) cost more
      than the `classify` / `idents` (≤ 3.5%) the brief named.
    - The visible-enum table is built once per object
      (`ObjectEnv::enum_tables`, keyed by owner module and whether
      locals are allowed); liveness builds `edges` and `live_out` only
      for the pass that reads them; the speculation snapshots of
      `dialog_strings` and `inherit_calls` are `Rc` bumps
      (copy-on-write through `Rc::make_mut`).
    - `statement_lines(code, per_line)` replaces both
      `layout_free_raw_lines` and `one_statement_per_line`; `per_line`
      keeps the entry-save analysis reading raw lines exactly as before
      (the review's P1: a joined comment or label line hid a raw
      `local`).
    - Compile-only dump 222.1 → 194.4 G instructions (−12.5%);
      `check-corpus` −12.2% behavioral, −10.3% strict; production lines
      −5.
    - **Dropped (measured):** typing `classify`, `idents` and
      `plain_store` (≤ 3.5%, and `Text` atoms still need the text
      versions, so it adds code; it pays only with a typed primitive
      table); dropping the process-wide `TextFacts` memo (13% slower); a
      hash-keyed `TextMemo` (−0.6% for +16 lines); sharing `ObjectDecl`
      in the loader (changes public types).
  - **`.antics` v3.3 Wave 5E-2: verifier speed and the scratch-pointer
    audit (#919, `b42b74f33`,
    `docs/decisions/20261209-antics-v3-3-wave5e2-verify-speed.md`):**
    - A path's condition is a `PathCond`, extended literal by literal
      (`Facts::extension`) wherever that provably equals a full solve,
      with shared facts and a per-path `Delta`, and a first-value index
      instead of a linear scan. A process-wide verdict memo
      (`verify/memo.rs`) is keyed by both trees field by field, both
      `LiveContext`s and the `LiveOptions`, and bounded to 2,048
      verdicts and 64 MiB.
    - On a 40-object lift: live-check time 47.4 → 18.1 s behavioral and
      36.5 → 7.8 s strict; user CPU −20% / −16% (three-round means);
      every verdict and lifted file identical.
    - **Scratch-pointer audit (against `sims-vm`):** relaxing
      `Expression` against `Inherited` in general is **unsound** (a call
      can fault at its frame push, a callee or a yielding primitive or a
      save can read the state, Remove Object Instance can clear it, and
      every fault exit keeps it). The narrow relaxation is made: Change
      Suit/Accessory 6, Set Balloon/Headline 41, Notify Stack Object out
      of Idle 49 and Add/Change Action String 50 pass the state on. It
      changes no verdict on the benchmark: Wave 6G-2's demotions stay
      blocked at those primitives' fault exits (and by Action String's
      `$Local` reads); only with `--ignore-fault-scratch-pointer` does
      it cover them.
    - **Dropped:** a memo of solved facts by literal set (47.4 → 77.7 s,
      4.7% hits); an identical-bytes fast path (callers already return
      first); a persistent literal list (at most half of 15%).
  - **`.antics` v3.3 Wave 5E-1: profile-first lift speed (#920,
    `28d594ba7`,
    `docs/decisions/20261209-antics-v3-3-wave5e1-lift-speed.md`):**
    - Profile of a 49-object sample: lint calls 53% of behavioral lift
      time (38% strict), the verifier 26% (20%), compiler builds 18%
      (30%), the lift crate itself about 3% (11%); strict
      callee-inherit trials are 70% of strict time.
    - `decompile/lint_memo.rs` keeps the lift's whole-file lints per
      text (32 texts, one lift's scope, `!Send` guards). It is paused
      inside strict inherit trials, which charge a build budget, and in
      `plain_headers`. A lift owns its thread's trial budget (now
      documented).
    - Full corpus: behavioral −4.6% instructions, strict −0.9%, 1,191 /
      1,191 files identical; rebased on #918 and #919, the sample is
      −6.5% / −0.9%.
    - **Dropped:** a cheaper lint mode for gate counts (not the same
      gate); memos of the other lint modes; keeping the incremental base
      across a refused full-build trial (0.02% / 0.5%); a
      charge-preserving `same_bytes` memo (about 1%); trimming lift-side
      allocation; skipping or reordering strict inherit trials (changes
      output under the budget).
  - **`.antics` v3.3 Wave 7A-1: `Option` helpers, Rust's `?` on them,
    and a verified engine word (#921, `d30315c5a`,
    `docs/decisions/20261209-antics-v3-3-wave7a1-option-try-and-fields.md`):**
    - `fn f(..) -> Option<T>` inline helpers: `Some(v)` stores into a
      local the caller allocates and returns `true`; `None` returns
      `false`, through the helper's ordinary return path, so drop glue
      runs. Every 6B-1 caller form works (`if let`, `let .. else`, `?`,
      `.unwrap_or(_else)`, `.is_some()` / `.is_none()`, discard); any
      other use, an `Option` tuple or an `Option` parameter is refused.
    - Inside a `-> Option<T>` helper, `?` returns `None` (on a helper's
      call, an `#[ret(temp = N)] -> Option<T>` tree's call and
      `try_lock()`); `assert!` keeps the error exit. In a non-`Option`
      helper, `?` on a helper's `Option` is refused, as in Rust. In a
      tree body, `?` on a tree's call keeps the error exit and `?` on a
      helper's `Option` is refused.
    - `prefer_question_mark` rewrites
      `let Some(v) = f(..) else { return None; };` to `let v = f(..)?;`
      inside an `Option` helper (byte-checked; cannot fire on the
      corpus).
    - Object `data[58]` is `object_version` (writable), verified in
      `sims-vm`: definition word 49 is copied into it on every reset.
      `untyped_engine_field` holds it in `UNPROPOSED_OBJECT_WORDS` until
      the lift writes it (proposing it now changes 54 behavioral and 46
      strict files under `--fix`).
      (Batch 72: #931 released it; the lift writes 72 behavioral and 65
      strict `self.object_version` sites.)
    - `p = q;` between two `mut` cursor handles already builds no
      `stack_obj := stack_obj;` node (#897's residual); a test pins it.
    - 2,382 / 2,382 files and 81 / 81 PACK hashes identical; one Sol
      round's eight findings fixed with regression tests.
    - **Dropped:** Rust's `?` in tree bodies (changes 2 behavioral files;
      140 `let x = f()?;` sites in 25 files rely on the error exit);
      `self.attr = if ..` in place (the 95 `= if` and 43 `= match` sites
      would change bytes); dropping the last `temp[k] := temp[k]` of an
      in-place staging (`emit_temp_moves`; unsound: it sets the scratch
      pointer a global or semi-global callee may read); names for five
      unverified slots: person words 28 and 66 (the engine never reads
      or writes them), 35 and 59 (only carried or cleared) and
      `global[31]` (written, never read).
  - **`.antics` v3.3 Wave 5E-3: profile-first lint speed (#922,
    `2fb639f27`,
    `docs/decisions/20261209-antics-v3-3-wave5e3-lint-speed.md`):**
    - `sims-antics-lint`'s `memo.rs` keeps a thread's last 8 whole
      single-file lint runs (no pack files), keyed by the file, the lint
      mode and the `Rc` of the incremental base its build hands back; an
      answer replays the run's trial-budget charges one by one through
      `memo::take_build`. It answers `check-corpus`'s second lint of a
      file with an incremental base.
    - A one-object byte trial of a file on its own builds first and
      checks the rewrite's tests only for same-byte builds; several
      objects and pack files keep the old order.
    - `check-corpus` −8.1% behavioral, −9.6% strict; lift sample −5.8% /
      −3.0%; every finding, fix outcome and lifted file identical.
    - **Dropped:** reusing a resolve in `bcon_path_reads` (no public
      API); a finer test screen (not exact); a per-proof trial memo
      (repeats under 3%); covering files with no incremental base (no
      sound mode token); regrouping proof trials (changes results under
      a budget).
  - **`.antics` v3.3 Wave 5E-4: incremental trial fallbacks and hot-path
    speed (#923, `ed0e3a2dc`,
    `docs/decisions/20261209-antics-v3-3-wave5e4-incremental-speed.md`):**
    - The split counts a `pub #[bhav] fn` as a tree, attributes may lead
      the inherent impl (an interaction table), and an interaction
      tree's body is a body (a trial falls back only when a tree's
      leading attributes change). Files with an incremental base: 559 →
      1,159 of 1,191 per mode; the 32 left have no inherent impl.
    - `capabilities::check_object` takes the trees by reference (the
      per-trial clone was 3.4% of CPU).
    - The review's three trial / full-build disagreements, all possible
      on main for private trees, are fixed: a tree given a receiver and
      a built-in method or hook name falls back, and a unit's `.air`
      refusal waits until every dirty unit is lowered, so a later unit's
      changed label or new dialog string falls back first.
    - On main with #922: lift sample −14.7% behavioral, −7.8% strict;
      `check-corpus` −73.9% behavioral (1,461.6 → 381.8 G), −63.5%
      strict (1,040.9 → 379.6 G). Full builds that left no base on the
      sample: 553 → 11 behavioral, 206 → 10 strict.
    - **Dropped:** a bytes-only hook-refusal shortcut (−5.4% behavioral,
      withdrawn after the review: it could refuse a file the full build
      takes, and soundness needs a new claim); relowering a hook whose
      attributes or signature changed (+0.6%); a per-unit memo of the
      capability walk (≤ 3%, a large soundness surface); `ObjectDecl`'s
      double clone (1.7%, public API); parser allocations (< 2% each);
      object-wide flag fallbacks (a full build is right); a split for
      the 32 files with no inherent impl.
  - **`.antics` v3.3 Wave 6H: caller contexts and dead pinned locals
    (#924, `dbd5e27e4`,
    `docs/decisions/20261209-antics-v3-3-wave6h-context-and-cleanup.md`):**
    - Behavioral only, each change gated by the behavioral checker; the
      strict corpus is byte-identical to v93-6g.
    - A file whose trees fell back to the object's context
      (`Level::IdiomaticObject`) is lifted again with them in that
      context from the start, so their callees follow them (at most 2
      extra lifts, kept only with fewer raw statements); a tree that
      calls the object's init or main tree is written as the object;
      one tree's grown lint finding now drops only that tree's proven
      rewrites (up to 3 rounds); and a third unpin pass deletes a pinned
      local nothing reads with its pure, whole-line writes (calls,
      compound assignments, `raw { }` `local[N]` and `$Local:N` tokens
      keep it).
    - v94-6h relift, behavioral: raw blocks 1,118 → 869, raw calls 1,364
      → 691, same-file context-mismatch raw calls 715 → 190,
      `#[slot(N)]` pins 5,515 → 3,541, `local[N]` lines 3,296 → 2,144,
      lines −0.9%, warnings 6,991 → 7,013 (`always_returns_const` +36,
      `needless_if` −16, `separate_let_init` +2). Behavioral 26,206 /
      26,206 proven; strict 26,195 / 26,206 as before; `check-corpus` 0
      failures and 0 `--fix` diffs.
    - **Left:** a Sim tree whose raw block keeps the compiler's entry
      save (`let __self_obj = stack_obj;`) still falls back to the
      object (a compiler or verifier fix); dead stores of `stack_obj`
      stay, since deleting the `Expression` changes the scratch-pointer
      state.
    - **Dropped:** `#[ret(temp = 0)]` on more helpers (the
      `temp[0]` same-file audit: 215 tail-shaped void helpers but only
      27 call sites read `temp[0]` next; most are check trees,
      callbacks or library entry points with fixed signatures).
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4, the store layout 1
    and the open-pack save slot key `open-pack:v8:` are unchanged across
    the batch.
- **Done (Batch 72 — Roadmap Batch 71, `.antics` v3.3 Waves 6I, 7B-1, 7C-1, 7B-2, 7C-3, 7C-2, 7D-2 and 7D-1: `let x = if` / `match` Initializers, Person `self` Words, `Rel` Value Forms, `#[stack_obj]` Object Arguments, `Option` Tree Returns, Common Tails and a Cursor-Observation Check, #925–#933):**
  - **Roadmap Batch 71 (#925, `e322a2819`; no ADR):** the Batch 71 entry
    above.
  - **Batch-wide bounds:** only the `sims-antics*` crates and their ADRs
    change. The compiler waves (#927, #928, #930, #933) change no
    output: the IFF, WAV, PACK and `.air` bytes of all 2,382 files of
    the corpus they were measured on and of the open pack (81 / 81 PACK
    hashes) stay main's, and `check-corpus` keeps 0 failures. The lift
    and lint waves (#926, #929, #931, #932) each relift all 1,191
    objects (v94-6h → v95-6i → v96-7b2 → v97-7c2 → v98-7d). Each keeps
    behavioral at 26,206 / 26,206 proven (0 inconclusive, omitted or
    different) and strict at 26,195 proven (10 inconclusive, 1
    omitted, 0 different), `check-corpus` at 0 failures and 0 `--fix`
    diffs, and the open pack byte-identical with 604 / 604 tests and 0
    `verify` violations. Every wave had one review round.
  - **`.antics` v3.3 Wave 6I: `let x = if` / `let x = match`
    initializers (#926, `6ff73b462`,
    `docs/decisions/20261209-antics-v3-3-wave6i-let-if-match-init.md`):**
    - A lifter text pass (`let_branch_inits`, the end of
      `finish_finalize_lift`, before `with_needed_mut`) folds an
      uninitialized `let [mut] x: T;` (a `#[temp(k)]` or same-line
      `#[slot(N)]` attribute kept; no `#[param(N)]` alias) followed
      directly by an `if` chain ending in a plain `else`, or a `match`
      of at least two arms, into `let x = if ..;` / `let x = match ..;`.
      Every arm is one plain `x = v;` (no `#[pad4]`, `v` not naming
      `x`), one diverging statement, or one nested `if` / `match` that
      folds the same way (one level); at least one arm is a value, and
      no head names `x`.
    - Left written out: an arm with more than its assignment, a
      self-read, a missing `else`, every arm diverging, any comment in
      the range, and a bare nested arm (`0 => if ..`, which neither
      corpus writes). `mut` is dropped and given back per fold by the
      mutability check; `: T` is dropped only when the values type the
      binding without it, else a second round keeps it.
    - Gated by `keep_joint` (24 builds per round): same bytes and no
      gating lint growth; in behavioral mode the folds no byte trial
      kept go through `behavioral_fixes`.
    - v94-6h → v95-6i: behavioral `let x = if` 35 → 192, `let x =
      match` 39 → 47, uninitialized `let x: T;` 8,408 → 8,243, lines
      −523; strict 15 + 5 folds, all `#[slot(N)]` (uninitialized 15,843
      → 15,823, lines −92); warnings unchanged (7,013 / 8,399).
    - **Left:** 25 of the 26 strict sites are in layout-kept trees,
      where `temp[k] = if ..` takes the copying form; 12 behavioral
      sites (11 `#[temp]`, 1 plain) build other bytes in both forms and
      their proofs do not hold.
    - The review's comment, `mut` and keyword-named-binding findings
      were fixed; bare nested arms were left.
  - **`.antics` v3.3 Wave 7B-1: compiler ergonomics (#927, `f7f096a68`,
    `docs/decisions/20261209-antics-v3-3-wave7b1-compiler-ergonomics.md`):**
    - In an `ObjectSelf` tree of a person object (`OBJECT_TYPE == 2`),
      `self.<person word>`, `self.motive.x`, `self.skill.x` and
      `self.personality.x` resolve to `my.person[N]` / the `my.` groups
      (same bytes as `unsafe { me.person[N] }`). States and object data
      words keep precedence (a state named like a group keeps
      `self.skill.x` an error); strict enums still refuse arithmetic; a
      non-person object still refuses person words on `self`.
    - Builtins: `is_using_stack_obj()` / `is_using_stack_obj(person)`
      (Test Sim Interacting With, opcode 37; refused in a non-person
      object's own tree, from any lifecycle hook that reaches it, and on
      a person that is statically none; read-only for a Sim tree);
      `take_interface_events()` / `release_interface_events()` (opcode
      10, modes 0 and 1); and `Headline::local(x)` on an object-typed
      local (same operand as an `i16` local).
    - `Rel` value forms, statement-level desugars to the out-parameter
      statements: `let x = Rel::..().get();`, `x = Rel::..().get();`,
      `let x = Rel::..().try_get()?;` (error exit in a tree body,
      `None` in an `Option` helper, refused in any other helper), `let
      Some(x) = Rel::..().try_get() else { .. };` and `if let Some(x) =
      ..try_get() { .. } else { .. }`. `get()` keeps its scratch copy
      where an argument names the binding, the binding is named `Rel`,
      the binding is not an `i16`, or the object stages calls in the
      copying form (`copy_staging`); the `try_get()` forms are refused
      where Rust's scoping would disagree.
    - Byte-identical on all 2,382 v95-6i files; the corpus writes none
      of the new forms yet. One Sol round's seven findings fixed with
      regression tests (among them a numbered raw jump moved by a
      dropped copy, and a hook reaching `is_using_stack_obj()`).
    - **Dropped:** names for person words 9, 4 and 74 and new names for
      object `data[1]` and person `[65]` (§2.2); the dead-operand forms
      of four primitives (§3.3); value forms of `std::rel`'s `try_*`
      helpers, `Anim::..().play(&mut x)`, `SetToNext` `while let` / `if
      let` (Batch 73: the one-step find landed as `..first()`, #939),
      and assignments to other places (§4.2).
  - **`.antics` v3.3 Wave 7C-1: compiler `unsafe` killers (#928,
    `71d7bc91b`,
    `docs/decisions/20261209-antics-v3-3-wave7c1-unsafe-killers.md`):**
    - In a tree's own body (not a Sim tree, guard, inline helper or
      hook), a call at the root of a statement (under `!`, `?` or
      `unsafe`) may pass any object value as its `#[stack_obj]`
      argument; it is rewritten to `stack_obj = X;` and the call passing
      the cursor (same bytes, no scratch local). Refused where the
      argument or another operand calls or reads the cursor or a
      handle, a handle in scope is read afterwards, the call is nested,
      in a `while` condition or staged by `temps(..)`. Slots resolve per
      scope, and every cursor analysis sees the move.
    - `-> Option<T>` tree returns: `Some(v)` needs no write capability
      (its payload escapes as a returned value does), `return
      Some(random(n));` draws into the return word, and `return Some(p)`
      keeps a Sim walk in cursor mode. A probe rewriting 315 behavioral
      and 388 strict `-> bool` trees built every rewritten tree's
      original bytes.
    - `try_lock()?` follows `try_get()?`: refused in a helper returning
      no `Option` and in an `Option` tree's body (closing 7B-1's
      alignment follow-up).
    - Byte-identical on all 2,382 v95-6i files; one Sol round: five
      findings fixed with tests, the two byte changes for sources
      outside the corpus kept, and the imported-`extern mod` slot gap
      recorded.
    - **Dropped:** `match` on an object's GUID (opcode 32 is also true
      for the multi-tile master's GUID and faults on a missing object);
      typed `generic_call(GenericRoutine::..)` staging (several routines
      read and write the temps; a partial staging is lift folding).
  - **`.antics` v3.3 Wave 7B-2: behavioral lifter pads, pins,
    declaration sinks and labelled blocks (#929, `f222b548a`,
    `docs/decisions/20261209-antics-v3-3-wave7b2-lifter-pad-slot-sink.md`):**
    - Behavioral only, kept per tree by `behavioral_fixes`; strict text
      identical to v95-6i.
    - `drop_pads` offers each pad clause left in an `Equivalent` tree
      for deletion (an `Identical` tree keeps its pads); the checker
      refuses a deletion whose byte the primitive reads.
    - The bisection reads a failed joint build's error and splits only
      the tree it names (a line counts only when all its tokens are one
      tree's); the whole-declaration unpin offers only declarations
      named nowhere else; a fused non-`i16` declaration keeps its type
      and a local passed bare keeps `: i16`; a finding on a comment line
      is the next token's tree's; a stale size `allow` becomes its note;
      and a `separate_let_init` keeps one declaration, not the tree's.
    - `scope_lets` also sinks a same-line `#[slot(N)]` pin, a
      `#[temp(k)]` binding on the line before, and any one-word type,
      landing before a cursor walk's reset or a cursor move `.on(o)` can
      take; `label_blocks` rewrites `'b: { .. break 'b; .. }` guards to
      `if` / `else` (joined with `&&`), outside `raw { }`, loops,
      multi-line tests and bodies whose locals would leak.
    - v95-6i → v96-7b2: pad clauses 235 → 33, pins 3,541 → 3,388,
      uninitialized `let x: T;` 8,243 → 5,486, labelled blocks 1,279 →
      900, `let x = if` 192 → 206, `let x = match` 47 → 56, lines
      −6,019; walks 803 and `.on(o)` 3,397 after the coordinator's
      narrow-landing fix (a first relift lost 22 walks); `raw { }` and
      warnings unchanged.
    - One Sol round's six findings (pads in strings, exponential label
      recursion, first-token blame, raw-masked recursion, a pinned
      `let` in a dedented body, a comment between pin and `let`) fixed
      with tests.
    - **Left:** the pins the checker refuses (mostly verifier limits:
      `$Local` tokens and frame moves) or whose removal is a genuine
      `uninitialized_local_read` / `separate_let_init`.
    - **Dropped:** a larger bisection budget; fusing `separate_let_init`
      growth in the unpin and dead-local passes; splitting a local's
      live ranges; chasing `#[temp(k)]` declarations that only look far
      from their uses.
  - **`.antics` v3.3 Wave 7C-3: compiler `#[stack_obj]` follow-ups
    (#930, `416968e41`,
    `docs/decisions/20261209-antics-v3-3-wave7c3-compiler-stack-obj-followups.md`):**
    - An imported `extern mod` keeps its `#[stack_obj]` slots (explicit,
      aliased and glob imports, and imported traits' member blocks);
      two declarations that disagree leave no slot, so the call fails
      the arity check. The old one-argument spelling of an imported
      slot-taking fn is refused; no corpus source imports one.
    - A call that leaves out its object argument names the slot
      (`lead` counts the Sim or contexts first), instead of failing on a
      context in the type check.
    - Condition positions (`if`, `if !`, `if let`, `let .. else`,
      `return`, a tail) were already in place and are now pinned; a
      handle read in the statement's own branches or a closure keeps
      the move explicit (a branch that only assigns the handle is no
      obstacle).
    - Allocator fix (pre-existing since Wave 3C, found in review): a
      condition that reads the moved cursor keeps it until the branch,
      with the handle's restore inside the branch from a save taken
      before the move; a restore needed right before a read of the
      moved cursor is refused.
    - `#[temp(k)]` forwarding audited, no change: the self-store
      `temp[0] := temp[0]` of `f(x)` is by design
      (`call_with_temps!(f(..))` is the store-free spelling).
    - Byte-identical on all 2,382 v96-7b2 files; one Sol round (3 high,
      4 medium, 1 low): seven fixed, one kept as a refusal.
    - **Dropped:** moves for later `&&` / `||` operands and `while`
      conditions (unsound); a first-operand rule (one corpus site, which
      it would not cover). The 567 condition-position stores in
      behavioral wait on the standard library's `extern` arity change.
  - **`.antics` v3.3 Wave 7C-2: lifter and linter ergonomics and
    `unsafe` killers (#931, `647eea0be`,
    `docs/decisions/20261209-antics-v3-3-wave7c2-lift-ergonomics-and-unsafe.md`):**
    - `object_version` leaves `UNPROPOSED_OBJECT_WORDS`, so
      `untyped_engine_field` proposes it (byte-checked; closing the
      Batch 71 queue item).
    - In a file whose every input OBJD (overlays too) is a person, the
      lift writes `me.person[N]` as `self.<word>` and `me.motive[..]`
      as `self.motive.<name>` (one byte-checked group per tree); the
      wave-2 spellings write 7B-1's builtins.
    - New lint `prefer_rel_value` proposes the four `Rel` value forms
      (unshadowed chain not reading `x`, no `.legacy()`, an unpinned
      `i16` `let` for the declaration forms) as secondary proposals,
      after every other group, since most are refused by the
      object-wide `copy_staging`; the lift applies it and folds the
      `let`.
    - A tree whose exits store a value before `return true` becomes a
      `#[ret(temp = k)] -> Option` tree when some call in the file tests
      it; a slot a caller reads wins over a stored value.
    - v96-7b2 → v97-7c2: behavioral `unsafe` blocks 27,290 → 26,957,
      `raw { }` 869 → 804, `#[ret(temp = k)]` trees 279 → 405, `self.`
      person words 0 → 1,143, `self.object_version` 0 → 72, `Rel` value
      forms 0 → 10, pins 3,388 → 3,372, lines −1,135; strict `unsafe`
      32,572 → 32,355, `raw { }` 11,305 → 11,283, `#[ret]` trees 154 →
      259, person words 0 → 1,068, `object_version` 0 → 65, `Rel` value
      forms 0. Behavioral identical / equivalent 2,399 / 23,807 → 2,391
      / 23,815.
    - One Sol round's five findings fixed with tests.
    - **Dropped:** lift-side `#[stack_obj]` call-site arguments (8 of
      4,413 sites call a slot-taking tree; the rest need the standard
      library's `extern` arity change); `call_with_temps!` removal (5,588
      behavioral sites; needs callee frame and caller mode changes);
      7B-1's §3.2 raw builders (nothing left to spell); per-tree `Rel`
      value forms (a compiler question, answered by #933).
  - **`.antics` v3.3 Wave 7D-2: generalized `hoist_common_tail` and
    verifier-backed common tails / `collapsible_if` (#932,
    `2e95f6ecd`,
    `docs/decisions/20261209-antics-v3-3-wave7d2-common-tail-and-collapsible-if.md`):**
    - `hoist_common_tail` hoists any shared one-line last statement out
      of an `if` chain ending in a non-empty `else` or a `match` with
      `_`, anywhere in a block, when every other branch leaves the
      chain. Left alone: a `let` or block tail, a tail naming a branch
      binding or a block `const`, a commented tail, a branch left empty,
      a bare body-tail `return;`, a chain in a guard scope, an `else`'s
      only chain, and a test holding a block. Byte-checked, secondary;
      `gates_lift_rewrites` no longer counts it.
    - The lift's `final_common_tails` (before `let_branch_inits`) runs
      byte-checked `common_tails` and `never_loops` rounds in both
      modes, then up to 4 behavioral rounds through
      `behavioral_fixes_gated`, where the joins a hoist exposes may grow
      until the next round settles them.
    - v97-7c2 → v98-7d, against the PR's own v97-7c2 relift (one more
      line per file than #931's figure): shared-tail chains 1,098 → 649
      behavioral and 2,158 → 1,583 strict, `&&` tests +116 / +75, `loop
      {` 8,054 → 7,972 / 6,732 → 6,479, lines −4,257 / −2,787;
      behavioral identical 2,391 → 2,395; every idiom floor met.
    - One Sol round's six findings fixed with tests; one strict
      expectation now lifts as an `else if` chain (still `Identical`).
  - **`.antics` v3.3 Wave 7D-1: ordered post-allocation cursor check,
    per-tree `Rel` copy staging dropped (#933, `b02866b5d`,
    `docs/decisions/20261209-antics-v3-3-wave7d1-rel-per-tree-and-handles.md`):**
    - After allocation places a handle's restores, an ordered walk
      (`Skew`) of the rest of its list refuses any statement that may
      observe the cursor (reads `stack_obj`, calls anything, holds raw
      code) while it may hold the handle's object where the source holds
      another; jumps out of the list, falling off its end, early exits
      and guards' glue are checked against what observes the cursor
      after them. It only refuses; no bytes change. This closes two
      miscompiles (a step reading the moved cursor before assigning a
      mutable handle, 7C-3's open item, and a read after a use on some
      paths) and, from review, calls (pre-existing since Wave 3C), raw
      operands and branches, jumps and guard glue.
    - A bare handle in a closure already resolves to the handle on main
      (7C-3's open item, not reproduced); tests pin it.
    - Byte-identical on all 2,382 v97-7c2 files; one Sol round's six
      findings fixed, plus a double walk that made 28 nested diverging
      `let y = if ..` branches exponential.
    - **Dropped:** per-tree `copy_staging` for `Rel::..().get()`. The
      per-tree probe gains 33 of 332 behavioral sites (0 of 199 strict),
      all in objects with a kept-layout tree, where it is unsound (a
      kept-layout tree may read another tree's frame residue); the
      sound per-tree gate reaches no `Rel` site and at most 3 value-`if`
      sites.
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4, the store layout 1
    and the open-pack save slot key `open-pack:v8:` are unchanged across
    the batch.
- **Done (Batch 73 — Roadmap Batch 72, a Metal Presenter on macOS, Streamed MP3 Patches and `.antics` v3.3 Waves 7E-1, 7E-2, 7G-1, 7F and 7G-2: `let` Chains, Duplicated `else`s and Same Arms, Narrowed Contexts, Arithmetic Folds and `SetToNext::..first()`, #934–#941):**
  - **Roadmap Batch 72 (#934, `e4a9177e2`; no ADR):** the Batch 72 entry
    above.
  - **Batch-wide bounds:** the `.antics` compiler waves (#935, #939)
    change no output: the IFF, WAV, PACK and `.air` bytes of all 2,382
    files of the corpus they were measured on (v98-7d, v99-7e) and of
    the open pack (81 / 81 PACK hashes) stay main's, and `check-corpus`
    keeps 0 failures. The lift waves (#936, #940, #941) each relift all
    1,191 objects (v98-7d → v99-7e → v100-7f → v101-7g2). Each keeps
    behavioral at 26,206 / 26,206 proven (2,394 identical and 23,812
    equivalent from v99-7e on; 0 inconclusive, omitted or different)
    and strict at 26,195 proven (24,278 identical, 1,917 equivalent, 10
    inconclusive, 1 omitted, 0 different), `check-corpus` at 0 failures,
    0 unformatted files, 0 lint errors and 0 `--fix` diffs, and the open
    pack byte-identical with 604 / 604 tests and 0 `verify` violations.
    The two engine PRs (#937, #938) change no simulation, `Canvas`,
    rendering or screenshot ratchet, and every sample the HIT player
    mixes is the one it mixed before (output digests identical).
  - **`.antics` v3.3 Wave 7E-1: Rust 2024 `if let` chains; a
    `SetToNext` step leaves its runner read-only (#935, `ce636c154`,
    `docs/decisions/20261209-antics-v3-3-wave7e1-let-chains-and-capabilities.md`):**
    - `if a && let Some(v) = f() && v > 2 { .. } else { .. }`: links run
      left to right and stop at the first that fails; a `let` link's
      binding is in scope in later links and the `then` body, not in the
      `else`. Also after `else if`, and with the `let Some(name)` /
      `let Some((a, b))` patterns `if let` takes.
    - The parser desugars a chain, with no new AST node: nested `if`s
      (a boolean link split at its own `&&`s, so no flag local), inside
      a labelled block the `then` arm leaves when there is an `else`, so
      a chain builds the bytes of the `&&` form. The `break` goes only
      where control reaches it (no dead code); the block label
      (`0let_chain_<line>_<column>`) cannot be spelled by a source, and
      loop jumps, `.take(n)` / `.skip(n)` retargeting, value tails and
      divergence pass through it.
    - Refused: `||` at a chain's top level (a parenthesized `(a || b)`
      link builds), a `try_lock` guard as a link, and a `let` inside
      parentheses, under `!` or in a call argument. A variable named
      `let` after `&&` / `||` is still part of the test (only
      `let Some (` starts a link).
    - The capability walk no longer counts a built-in
      `SetToNext::..().step(..)` chain as a runner write (Set To Next
      writes its cursor, the scratch pointer and, in mode 4, the lot's
      instance list; the scratch pointer is not a runner cell, as
      `READ_ONLY_PRIMITIVES` already held). A cursor in a runner cell
      is still a write to that cell, every other builder noun and a
      shadowing `SetToNext` (an extern module, say) still write the
      runner, and the chain still needs `lot`. A probe found 522
      behavioral and 453 strict `&mut Actor` / `&mut Sim` declarations
      freed, all of them `SetToNext` steppers; the sources keep their
      `&mut` until relifted (#936 did).
    - Byte-identical on all 2,382 v98-7d files; one Sol round's four
      findings fixed with tests (a shadowing `SetToNext` extern module
      took the exemption and wrote runner person data; a `continue`
      under `.take(n)` skipped the counter; a variable named `let`; a
      dead `break`), plus an `unused_label` on chains whose arms both
      leave.
    - **Dropped:** a `V2Stmt::IfLetChain` node; a flag local for the
      shared `else`; `||` between links; `try_lock` links; divergence
      through every labelled block (kept to chain blocks); moving Random
      Number and Get Direction To out of `READ_ONLY_PRIMITIVES`.
  - **`.antics` v3.3 Wave 7E-2: duplicated `else`s to `&&`, identical
    arms to `||`, `let` chain links and narrowed contexts (#936,
    `879ba0451`,
    `docs/decisions/20261209-antics-v3-3-wave7e2-dup-else-and-or-arms.md`):**
    - New lint `collapsible_duplicate_else`: `if A { if B { T } else
      { E } } else { E }` → `if A && B { T } else { E }` (a deeper nest
      joins at once; an `if let` level joins as a `let` chain link,
      refused where the `else` names a binding of an `if let` level).
      New lint `collapsible_same_arms`: adjacent token-identical arms of
      an `if` / `else if` chain join with `||` (a run of three or more at
      once). Both refuse a typed pattern, `try_lock` guard or `&&` /
      `||` scrutinee, a test that is already a chain or holds a block /
      `if` / `match` / closure / `run_functional` call, a join over 100
      characters, a guard scope, and a comment or raw-block comment in
      the dropped text.
    - `collapsible_if` takes an `if let` level as a chain link (`if a {
      if let Some(v) = f() { X } }` → `if a && let Some(v) = f() { X }`,
      and the reverse order).
    - The joins are secondary proposals in a trial tier of their own,
      after every other proposal (an early draft sharing the tier cost
      one strict file 13 typed temp calls), not counted by
      `gates_lift_rewrites`, and run only in the lift's
      `final_common_tails` rounds (byte-checked in both modes, then up
      to 4 behavioral rounds through `behavioral_fixes_gated`).
    - A lift-only pass, `narrow_contexts` (never reported by `lint`),
      rewrites a `&mut` context the unit's `context_needs` does not
      write as `&`, and `&mut self` as `&self` where the body names no
      `self` / `Self` / `stack_obj` / raw block, calls none of
      `destroy_self`, `set_graphic` or `set_dynamic_sprite` or a tree
      that may write the object, and (running as the object) writes no
      runner. Two proposals (contexts, receiver), each byte-checked; 4
      rounds, at most 16 gated builds each. Lifecycle hooks narrow on
      the terms of a tree that runs as the object.
    - v98-7d → v99-7e: duplicated `else`s 315 → 99 behavioral and 206 →
      134 strict; identical adjacent arms 149 → 91 / 131 → 131 (strict
      keeps no arm join: writing a branch once never builds the same
      bytes); `let` chains 0 → 3 / 0 → 2; `&&` tests 5,200 → 5,333 /
      3,718 → 3,821; `&mut self` 13,363 → 13,205 / 14,559 → 14,398;
      `me: &mut Actor` 8,630 → 8,284 / 4,469 → 4,170; `: &mut Sim`
      7,853 → 7,509 / 7,241 → 6,977; lines 847,231 → 845,009 / 964,835
      → 964,147. `narrow_contexts` narrowed 158 + 161 receivers, 346 +
      299 `me` and 344 + 264 `sim` declarations (behavioral + strict);
      `lot`, `world`, neighborhood and advert counts did not move.
    - Two Sol rounds (seven, then three findings) fixed with tests,
      among them a receiver narrowed in a tree running as the object
      that writes its runner, and the early hoist rounds building joins
      only to drop them.
    - **Left:** nests in loops whose branches `break` / `continue`
      (lowered through a `__cond` temp; needs a compiler change; Batch
      74's #943 lowers a mixed `&&` / `||` / `!` tree as jumps, loops
      included, and #947 joins over it; a flat `||` whose arm leaves a
      loop still keeps `__cond`); joins
      over 100 characters; shapes inside raw blocks and `#[stack_obj]`
      loops; a written chain with an `else` is not joined again, nor an
      `else if` inside its block; strict's identical-arm joins.
  - **`sims-game`: present through a `CAMetalLayer` on macOS (#937,
    `60b6f4737`,
    `docs/decisions/20261209-sims-game-macos-metal-presenter.md`):**
    - Lot 5 at Normal speed in a 1024×768 window at 2× spent about 20%
      of one core, two thirds of it in `softbuffer`'s macOS `present()`
      (a fresh `CGImage` per frame, converted in-process with `vImage`);
      `Game::render` and the tick are under 2%.
    - One `Presenter` (`app/present.rs`), shared with the loading
      screen, owns the damage bookkeeping. Off macOS, on a Mac with no
      Metal device, or with `SIMS_PRESENTER=softbuffer`, it is the old
      `softbuffer` path, moved unchanged. On macOS a `CAMetalLayer`
      sublayer (set up as `softbuffer`'s layer is; any set-up failure
      falls back before the layer is attached) uploads the canvas
      unscaled into a persistent `BGRA8Unorm` texture (whole on a new
      texture or after a failed frame, else only the damaged
      rectangles), and one triangle's fragment shader reads
      `blit_canvas`'s pixel mapping with no sampler. Each frame's command
      buffer is waited for (from the review), so a failed buffer or a
      `nil` drawable fails that present and the pacer retries;
      `displaySyncEnabled` is off; an occluded window updates the texture
      without asking for a drawable.
    - Pixels: the real pipeline matches `blit_canvas` bit for bit
      offscreen at 1×, 2× and 3×; the refactored `softbuffer` path is
      identical to main's on screen. On screen, Metal matches
      `softbuffer` on 92.8% of the static lot's pixels and differs by
      one 8-bit step on 7.2% (the window server's colour matching on the
      GPU vs `vImage`), plus 12 pixels of the rounded corner mask;
      `SIMS_PRESENTER=softbuffer` keeps the old rounding.
    - Measured: 18.6–20.5% of a core → 5.4–6.3% (main thread 1.9–2.1 s
      → 0.35–0.36 s over 11.65 s; `memcpy` 404–428 → 29–32 ms); after
      the review's per-frame wait, interleaved on a loaded machine,
      within noise (5.9–7.7%). What is left is mostly the 3 MB
      whole-canvas upload per frame: the live lot reports no damage
      rectangles at Normal speed.
    - `unsafe`: `sims-game` replaces `[lints] workspace = true` with the
      same three lints, `unsafe_code` at `deny` instead of `forbid`;
      only `app/present/metal.rs` allows it (every block with a `SAFETY`
      comment), and `only_the_metal_presenter_leaves_safe_rust` fails on
      any other use. Every other crate still inherits `forbid`. Four
      macOS-only `objc2*` dependencies winit 0.30 already locks: four
      `Cargo.lock` edges, no new package, licence list unchanged.
  - **`sims-audio`: stream MP3 patches as they play; bounded
    `Arc`-shared sample cache (#938, `ccb8597e1`,
    `docs/decisions/20261209-sims-audio-cache-and-streaming.md`):**
    - A station song's first note decoded and resampled the whole MP3
      on the `sound` thread (140–190 ms in one 64-frame block, against
      the output ring's about 186 ms), and the decoded song stayed in an
      unbounded patch cache (30–50 MB each).
    - `mp3::Stream` (public, with `Frame`) decodes a frame at a time
      and keeps one `SampleBuffer`; `decode_packets` and `decode` keep
      their signatures and output. An `.mp3` patch is kept as its file
      plus its header frame count, and each voice's `Cursor` decodes
      ahead only as far as the mix reads, resampling once in runs of
      1,024 frames with `resample`'s exact formula (bit-exact against
      the whole decode; the header count equals the decoded count for
      all 141 install MP3s). Stores opt in through the provided
      `Samples::load_sample`; an MP3 with no rate, channels or frames in
      its header, or MP3 bytes at another path, still decodes up front.
    - `SampleCache` (both the HIT patches' and the ambience's): an LRU
      of `Arc`-shared samples under `CACHE_BYTES` = 64 MB for stores
      whose loads repeat (`Samples::cache_bytes`; `None` by default
      keeps every sample). The entry just inserted is never let go, so
      one sample larger than the budget is kept alone (a soft bound);
      notes hold their own `Arc`; a failed load is never let go, so its
      fault is still reported once; destroying a voice track drops its
      entry.
    - Benchmark (`sample_bench`): live start + 10 s 146 → 11–12 ms,
      slowest chunk 138 → 2.5 ms, peak cache over every event 78.6 MB
      (399 MB unbounded), output digests identical. Live profile:
      `sound` thread 232 → 68 ms and 275 → 83 ms, `Player::render_into`
      189 → 7 ms and 223 → 12 ms; worst block about 3 ms.
    - **Tradeoff (kept):** every voice streams on its own, so the
      synthetic stress row (every event one second apart, about five
      songs at once) is slower, 13.5 s → 22.4–24.7 s. The game plays one
      music voice at a time.
    - **Residuals (kept):** a file that fails to decode partway now
      plays up to the failure (the fault is reported when a voice reaches
      it), and one whose rate or channels change partway now ends there;
      no install MP3 does either.
    - **Dropped:** interpolating on every read (stress 22.8 s, replaced
      by resampling once in runs); a separate cross-patch decoded cache;
      cloning `Pcm` out of the cache; the mode-music and radio players
      (`music.rs`), which already stream packet by packet.
  - **`.antics` v3.3 Wave 7G-1: `SetToNext::..first() -> Option<Object>`
    and `Some(mut o)` cursor handles (#939, `69dd5319f`,
    `docs/decisions/20261209-antics-v3-3-wave7g1-option-object.md`):**
    - `SetToNext::X(..).first()` is the first object the builder finds
      from the start of the lot: the two nodes the cursor spelling
      builds (`stack_obj = 0;` and the step, `.step()` by default,
      `.step(&mut stack_obj)` under a statement `#[stack_obj]`, which
      pins only its own statement's `first()` and is refused on a
      statement without one).
    - Forms: `if let Some(o) = F.first()` (also as a 7E-1 chain link),
      `let Some(o) = F.first() else { .. };`, `let o = F.first()?;` /
      `F.first()?;` (the error exit in a tree, `None` in an `Option`
      helper, refused in any other helper) and `.is_some()` /
      `.is_none()` as the first operand of a test, return, tail,
      assignment or `let` value. Patterns: `Some(o)`, `Some(o:
      Object)`, `Some(mut o)` (assignable and steppable; recorded as the
      pattern type `&mut Object`, so no AST change) and `Some(_)`. The
      binding is a cursor handle: saved and restored around a nested
      `first()`, refused in a walk body. `first()` reads the lot and
      writes no runner cell (7E-1's rule), so `&self` and `me: &Actor`
      build.
    - Refused: any other use of the `Option` (`let x = F.first();`,
      `.unwrap()`), a later operand (the reset would run before
      operands a short-circuit may skip; the message names a `let`
      chain, which places the reset at its link), non-`Object` and
      tuple patterns, arguments and type arguments, `assert!(F.first())`,
      `Some(mut _)` and a write or step through an immutable handle.
    - Byte-identical on all 2,382 v99-7e files; one Sol round's seven
      findings fixed or kept with tests (`assert!` read as `?`, a guard
      value, a dropped `.is_none();`, a variable named `mut`, the pin
      reaching a match arm or a turbofish call; a later-operand test a
      chain splits into its own `if` is kept).
    - **Ditched:** `Option<Object>` locals (`let mut obj:
      Option<Object> = None;`). Not zero-cost (the engine has no `None`
      object word, and the sites keep their object in the cursor) and
      not Rust-like (every `obj.attr` read and `.step(&mut obj)` would
      need an unwrap). The survey of v99-7e's 606 behavioral `let mut
      obj: Object = 0;` sites (564 strict): 174 + 15 walks, 194 one-step
      sites and 82 stepped again (about 276 with a byte-exact `first()`
      spelling), 137 with statements between the reset and the step,
      and 4 read only through `stack_obj`.
  - **`.antics` v3.3 Wave 7F: arithmetic folds, single-use bindings and
    walk commutes (#940, `c5aa29e06`,
    `docs/decisions/20261209-antics-v3-3-wave7f-arith-fold.md`):**
    - Folds (both modes, byte-checked, 24 trial builds per round): a
      `let mut x = a;` or `place = a;` followed by adjacent compound
      assignments of the same target becomes one statement over atom
      operands (a literal, a constant path, a place at a constant or
      named index), parenthesized where Rust would read it otherwise or
      where two different bitwise operators meet. Left: non-atom
      operands, an operand naming the target, a field or element target
      with a non-constant later operand, the cursor, comments, more
      than 2 parentheses or 100 characters; and the folds the compiler
      refuses to lower in place (`random(n)` bases, `#[temp(k)]`
      bindings reading a foreign object's field, division or remainder
      by a non-constant into a non-fresh destination, person, motive,
      data, global and scope cells).
    - Single-use bindings (behavioral): a `let x = <chain>;` (no slot,
      no temp, at most 60 characters) used once by the very next
      `Some(x)`, tail, `return`, or `place = x;`, with no later mention
      (a raw block naming `x`, its frame word or any `local[N]`
      counts), moves into that use, kept per tree where the proof holds
      and the tree takes no more nodes or locals
      (`behavioral_fixes_accepting`).
    - Walk commutes (behavioral): constant initializations between a
      `stack_obj = 0;` and its `while SetToNext::..step()` move above
      the reset where `cursor_walk` then writes the loop as a walk
      (labelled loops too). The cursor passes run with and, where any
      commute was kept, without them, and the commutes stay only where
      the file reaches the cursor through no more `unsafe` blocks and
      raw `stack_obj` words (an early relift lost five files' handles,
      one of them 32 `unsafe` blocks in one tree's callers).
    - v99-7e → v100-7f: `let mut x = a; x op= b;` 1,544 → 706
      behavioral and 537 → 409 strict; `x = a; x op= b;` 758 → 402 /
      1,305 → 660; `let x = a op b;` 269 → 1,034 / 236 → 364;
      `Some(<arith>)` 1 → 7 / 0 → 0; `let mut obj: Object = 0;` 574 →
      566 (7G-2, counting any handle name, has 594) / 564 unchanged;
      walks 803 → 876 / 660 unchanged; `unsafe {` 26,665 → 26,603 /
      32,293 unchanged; lines 845,009 → 843,253 / 964,147 → 963,108.
      Every other floor count held; per file no count fell and no `raw
      {}`, `#[slot(N)]` or `unsafe` count rose, but one behavioral
      file's commute named the cursor a handle (one more `unsafe`
      block).
    - One Sol round's three findings fixed with tests (a commute that
      shifts later walks' offsets, a raw block reading the binding,
      labelled loops never commuted).
    - **Left:** the compiler-refused folds (needs the compiler to lower
      them in place); an inlined binding must be used by the very next
      statement; commutes move only constant initializations.
  - **`.antics` v3.3 Wave 7G-2: lift `SetToNext` searches as
    `..first() -> Option<Object>` (#941, `6ecb6f652`,
    `docs/decisions/20261210-antics-v3-3-wave7g2-set-to-next-first.md`):**
    - `first_finds` (before `final_common_tails`, `let_branch_inits` and
      `arith_lets`) rewrites a reset (`let [mut] obj: Object = 0;`,
      `obj = 0;`, or `stack_obj = 0;` bare or alone in `unsafe { }`)
      followed by a statement whose first operand (under `!` or left of
      `&&` / `||`) steps that handle, in up to three rounds, to the
      first form that fits: `if let Some(obj) = S.first() [&& c]`
      (the object read only in the test after the step or the block),
      `let Some(obj) = S.first() else { leave };`, `let obj =
      S.first()?;` (a `panic!()` or `return None` leave), or
      `S.first().is_some()` / `.is_none()` when nothing reads the
      object. `Some(mut obj)` where the handle is written or stepped
      again, its `mut` settled after the rounds. A register reset takes
      only the test forms.
    - Refused: the object read after an `if let`'s block, in its
      `else` or in a failed search's block; a binding under `||`; an
      `if !step` block that does not leave (or has any `else` token); a
      comment between reset and step or in replaced text. Walks stay
      `for obj in SetToNext::..`.
    - `#[stack_obj]` (every handle site steps with flag `0x80`):
      behavioral tries each site without it and the verifier proves
      574 of 648 sites equivalent; the other 74 and every strict site
      keep the byte-identical pinned spelling. Behavioral also moves
      the pure statements between reset and step above the reset (not
      an `Object` handle's declaration, a write to a possible handle,
      or a `let x: T;` the target assigns, which `let_branch_inits`
      folds).
    - Gates: pinned rounds keep the object's bytes, grow no gating
      lint and lose no `narrow_contexts` proposal (the rule reads the
      attribute's `stack_obj` as a use of the object; the first strict
      relift lost one `&self` there); an `unsafe { }` a site empties is
      unwrapped in the same candidate; the whole pass is undone in a
      file whose raw cursor uses rise (7F's outcome gate).
    - v100-7f → v101-7g2: `let mut obj: Object = 0;` 594 → 376
      behavioral and 564 → 364 strict (`let obj: Object = 0;` 4 / 0
      unchanged); raw `stack_obj = 0;` 828 → 676 / 859 → 753; `if let
      Some(obj)` 66 / 23, `if let Some(mut obj)` 31 / 7, `let Some(obj)
      .. else` 123 / 101, `.first().is_some()` 279 / 177,
      `.first().is_none()` 149 / 189 (plain + pinned), `first()?` 0 (no
      search leaves by `panic!()` or `return None`; every leave is
      `return false` / `return`); `let` chains 3 → 9 / 2 → 9; `unsafe
      {` 26,603 → 26,534 / 32,293 → 32,233; lines 843,253 → 842,541 /
      963,108 → 962,970. Every other floor count held; per file no
      count fell and no `raw {}`, `#[slot(N)]` or `unsafe` count rose.
    - One Sol round's five findings fixed with tests (a quarantine's
      `unused_unsafe`, comments in replaced text, writes through
      parentheses, an empty `else {}`, a later non-reset `let` of the
      name).
    - **Left:** `#[stack_obj]` at the 74 behavioral sites and every
      strict handle site (an attribute-free strict spelling needs the
      front end to infer the destination); a `#[stack_obj] mut obj:
      Object` parameter whose only writes were a reset and a step keeps
      its `mut` (`needless_mut` settles `let`s only); searches whose
      object is read after the `if` (need an `Option<Object>` local,
      ditched by #939, or the handle the lift writes today); `!S.step(&mut
      obj) || .. obj ..` tests; a call or field read between reset and
      step; `if c && S.step(&mut obj)` (step not the first operand); the
      `stack_obj = 0;` before `find_best_object` (not a `SetToNext`
      search).
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4, the store layout 1
    and the open-pack save slot key `open-pack:v8:` are unchanged across
    the batch.
- **Done (Batch 74 — Roadmap Batch 73, Scroll Blits and Highlight Patches on the Cached Lot, a Sound Thread That Waits on Its Channel and `.antics` v3.3 Waves 7H-1, 7H-2, 7I-1, 7H-3, 7J-1 and 7I-2: Mixed Conditions as Jumps, Inverted Common Tails, `raw {}` Killers, Live Ranges and Relationship Registers, #942–#950):**
  - **Roadmap Batch 73 (#942, `646578892`; no ADR):** the Batch 73 entry
    above.
  - **Batch-wide bounds:** the `.antics` compiler waves (#943, #945, #948)
    leave `strict` and the open pack byte-identical; #945 and #948 change no
    IFF, WAV, PACK entry or `.air` line at all, and #943 changes 5 trees in 4
    of the 2,409 objects built, all behavioral and by design (each proven
    equivalent). The lift waves (#944, #947, #950) each relift all 1,191
    objects (v101-7g2 → v102-7h2 → v103-7h3 → v104-7i2). Each keeps behavioral
    at 26,206 / 26,206 proven (0 inconclusive, omitted or different) and
    strict at 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted
    and 0 different; `check-corpus` at 0 failures, 0 unformatted files, 0 lint
    errors and 0 `lint --fix` changes; and the open pack byte-identical (604 /
    604 tests and 0 `verify` violations where the PR ran them). The two engine
    PRs (#946, #949) keep pixels, depth, IDs, pen, drawn rectangles, `Stats`
    and `Game::under()` picks bit for bit what an uncached pass gives, and the
    `sims-audio` digest stays `3523e9c4872cc158`. No PR adds Rust `unsafe`.
    The coordinator's brief also counts 258 consecutive green merges and 0
    open-pack regressions through #950.
  - **`.antics` v3.3 Wave 7H-1: mixed `&&` / `||` / `!` conditions lower
    as test-node jumps (#943, `d53985907`,
    `docs/decisions/20261210-antics-v3-3-wave7h1-mixed-bool-cfg.md`):**
    - A condition is a tree when it is a `!` over `&&` / `||`, or a
      chain with such an operand (`unsafe { }` looked through). It used
      to fall back to `emit_bool_into_local` (a `__cond` local, a `0` /
      `1` store per test and a final `__cond != 0` test); now
      `guard_tree` emits one test node per operand, joined by labelled
      blocks (`'j: { .. }`), with every test before either arm and in
      source order, so a skipped operand's setup never runs. Without an
      `else`, an `&&` tree builds the bytes of the nest of `if`s it
      spells. A flat chain keeps `try_lower_short_circuit_if`, so its
      bytes do not move. A labelled block passes an unlabelled `break` /
      `continue` on, so the arms may leave a loop, and the tree may sit
      in an inline helper, an `on_drop` closure or a `cancel_on_abort`
      loop. `let v = if <tree> { .. } else { .. };` and `while <tree>`
      (replacing `__wcond`) take it too.
    - Taken only when every test is a simple `.air` condition, no
      operand folds to a constant, no tree of the object may read
      global 34 (the `__cond` stores set the scratch pointer an arm
      reached from a call would otherwise inherit), and every exit into
      an arm hands it the last result the `__cond` lowering would or the
      arm overwrites it first (`stmts_ignore_last_result`, which reads
      the first statement only and calls a `return` loud). A `while`
      tree also needs its body and the code after the loop to overwrite
      the last result. Otherwise the trial clone is dropped
      (`EnvFacts` restores every object fact) and `__cond` runs as
      before. Cursor state is the union over the entry and every earlier
      test.
    - Measured on v101-7g2: `strict` and the open pack identical; 5
      trees in 4 behavioral objects lose their `__cond` (540 bytes in
      all; one tree 35 → 26 nodes), each `verify-equiv --behavioral`
      EQUIVALENT inside its original's envelope; ten more objects under
      a tree-level `!` keep `__cond`. `check-corpus` offers 59 new
      `never_loop` fixes (38 behavioral, 14 strict files: a lifted
      single-pass `while c { if x || y { .. } break; }` now builds the
      bytes of `if c && (x || y)`); a relift takes them.
    - **Not done:** a flat `||` whose arm leaves a loop and a flat
      `while a && b` (or `while !(a && b)`, which `manual_while` would
      then offer) keep `__cond` / `__wcond`; `return <tree>;` and helper
      return edges; constant operands; trees whose arms may see a
      flipped last result; every tree of an object that may read global
      34.
  - **`.antics` v3.3 Wave 7H-2: invert two-branch common tails;
    `#[stack_obj]` is no use of `self` (#944, `2953b68d2`,
    `docs/decisions/20261210-antics-v3-3-wave7h2-invert-common-tail.md`):**
    - `hoist_common_tail` writes `if c { T } else { B..; T }` (two
      branches, no `else if`) as `if !c { B.. } T`, only where `!c`
      reads as plainly as `c`: a flipped comparison, a dropped `!` (and
      its parentheses, unless they group a callee), a negated single
      call, name, field or path, or `is_some` / `is_none` swapped
      (unless the file declares a method by either name). Never De
      Morgan, `!(a && b)`, an `if let`, an arithmetic test, a multi-line
      test or one holding a comment or a block. The byte-checked rounds
      report it only where the bytes match (edge tails with a `!x` / `x`
      test); behavioral proves it tree by tree in the final common-tail
      rounds. The lift's early hoists propose no inversion (an early
      inversion cost `temp_bindings` and `first_finds` a site each in
      the first relift).
    - `narrow_contexts` skips an attribute name, so a statement
      `#[stack_obj]` no longer reads as a use of `self`. A tree that
      takes the cursor as a `#[stack_obj]` parameter keeps the old
      reading (its caller may pass `self`), and `first_finds` keeps
      7G-2's narrowing gate there (without it, one strict tree lost
      `&self`).
    - v101-7g2 → v102-7h2: `if c {T} else {..;T}` sites 192 → 31
      behavioral and 134 → 93 strict (the strict rest have two-node
      tails); `else` blocks 20,002 → 19,828 / 25,952 → 25,899;
      shared-tail chains 647 → 486 / 1,583 → 1,542; `&&` tests 5,333 →
      5,380 / 3,821 → 3,850; lines 842,541 → 842,096 / 962,970 →
      962,786; `unsafe {`, `raw {}` and `&self` unchanged. 0 per-file
      regressions in either mode. One Sol round's four findings fixed
      with tests.
  - **`.antics` v3.3 Wave 7I-1: `raw {}` killers and two verified
    engine words (#945, `ae9c7ec92`,
    `docs/decisions/20261210-antics-v3-3-wave7i1-raw-killers-and-words.md`):**
    - A survey of v101-7g2's 803 behavioral `raw {}` blocks by
      primitive (`set_to_next` 211, `create_object` 118, bare `op 0x..`
      80, `push_interaction` 76, `flag_test` 56, `animate` 54,
      `find_location` 52, scope 35 44, scope 27 28) split compiler gaps
      from lift work; this wave takes the compiler side.
    - A compare operand that is the stack object's `sprite_flags[N]`
      (scope 27) at a literal index is tested in place after its
      `temp[0] := N` setup, with no `__fdata` copy: a left cell only
      against a constant (Expression reads its right operand first, and
      both reads can fault), a right cell always (a constant left side
      still costs `__cmp_l`). A variable index, a cell in arithmetic or
      on the right of a store, and a foreign cell read through a
      parameter word keep their copy.
    - `FindLocation::pad(1, v)` spells operand byte 1 where no
      `NearLocal` flag (bit 0) reads it; `.pad(0, ..)`, `.pad(2, ..)`,
      and `.pad(1, ..)` with `.local()` or flag bit 0 are refused.
    - Two verified words: `runs_while_paused` (object data word 60,
      copied into scheduler flag 2, which a paused or partial scheduler
      pass needs; an `i16`, only zero / nonzero differ; 45 sites in each
      mode) and `away_badge` (person word 87, set while the Sim is off
      the lot by the work and school away trees; 4 behavioral / 7
      strict sites, in a tree with no declared Sim, so they stay
      `me.person[87]`).
    - Byte-identical on v101-7g2 (2,409 objects, 81 PACK entries, 0
      `.air` lines differ); `untyped_engine_field` now proposes
      `runs_while_paused` (45 more files in each mode).
    - **Ditched:** a `has_callback` name for scope 35 (`!(h.has_function[N]
      as i16 > 0)` already builds it), a new Find Location mode name
      (mode 2 is `AtReference`), `CreateObject::pad` for the malformed
      mode-255 operand, new `animate` / `op 0x2c` / dynamic-sprite
      spellings, names for person words 19, 28, 35, 59, 66, 75 and 76
      (no meaning the VM fixes), and in-place reads at a variable index,
      in arithmetic or in stores.
  - **`sims-render`: the lot cache scrolls its Tier-2 surface on a pan
    (#946, `5a9a26d65`,
    `docs/decisions/20261210-scroll-blit-and-pan-perf.md`):**
    - A pan used to miss Tier 2 every frame (and defer snapshots). When
      only the camera origin differs and the shift exposes at most half
      the frame (`worth_scrolling`), `LotCache` takes `CacheHit::Scroll`:
      it moves the cached colour, depth and IDs in place
      (`Canvas::scroll_pixels`, no allocation), generates the whole
      frame's commands (exact `Stats`, rectangles and pen), and
      rasterizes them only inside the cleared rectangles a move cannot
      carry: the exposed strips, the viewport's bottom-clip rows, grass
      cut at the canvas top or clip (`ViewDependence`), and wall
      row-buffer leftovers that differ. Bands take a column window, and
      grass outside it is culled.
    - Grass dither parity and the flat trims' depth fix-up depend on the
      absolute origin, so sources are keyed by phase (`scroll_phase`):
      `LotCache::others` keeps up to three surfaces of other phases
      beside `entry` (up to four Tier-2 surfaces, about 15 MB each at
      1728×1117); a phase with no source misses once and seeds one. A
      cutaway mask that changes on the scroll misses (patched since
      Batch 75, #954); a canvas over
      `i16::MAX` never scrolls; a restore from `others` is always whole.
    - Measured on lot 5 (every zoom × walls mode × seven pan patterns,
      15,120 draws): `LotCache` CPU 9.3–10.5 → 1.84–1.96 ms per frame,
      `Game::render` 8.7–9.2 → 2.8–2.9 ms (52–55% → 17–18% of a core at
      60 Hz). The second draw when an object passes under a resting
      pointer was audited (27 of 72 frames, none redundant) and kept,
      with a highlight-only repaint left as the follow-up (#949 did it).
  - **`.antics` v3.3 Wave 7H-3: guarded mixed-`if` joins, live ranges
    and relationship registers (#947, `393827f4e`,
    `docs/decisions/20261210-antics-v3-3-wave7h3-mixed-if-live-range-rel.md`):**
    - `collapsible_if` joins a level whose test is or holds a flat `||`
      group, parenthesized (`if a && (b || c)`, `if (a || b) && c`): at
      most one group, five atomic tests (`MAX_MIXED_JOIN_TESTS`), no
      nested group, no negated compound or test holding a block, `if`,
      `match` or closure. Only in the final rounds (the early modes and
      `guard_chain_spellings` / `nested_if_spellings` refuse mixed
      shapes); `iter_anys` runs again when the joins changed the text.
    - Live ranges (`live_ranges.rs`, behavioral only): a `let x = v;`
      whose `v` is a `random(n)` draw or a place read (never the cursor)
      and whose next statement reads `x` first (never right of `&&` /
      `||`) is moved into that read when nothing else names it, split
      into `let mut x: T;` for Wave 6I's fold when the next `if` /
      `match` assigns it on every arm, or merged with a following
      `x = ..;`. Each candidate is kept only where its tree's proof
      holds (its `locals` pin dropped) and it adds no node; up to three
      rounds; a `#[temp(k)]` draw a caller may read stays.
    - `temp_binding` names a register an `if`'s own test stores and
      then reads (`if try_daily(&mut temp[0]) { temp[0] -= 2; .. }` →
      `#[temp(0)] let mut value: i16; if try_daily(&mut value) { .. }`,
      byte-exact); a name need only be new to its member; nested
      proposals keep only the outer one for the same reads. Not over an
      `if` that stores only on its branches (it cost five files a `let
      value = if ..` fold), nor where a branch opens on a test of the
      register (it would cost the later `&&` join).
    - `flip_negations` bisects only the chunk of the tree a failed build
      names, and failed builds cost no proof round (12 proofs within 24
      builds), undoing main's post-#943 regression (behavioral `!(`
      tests 202 → 1,185 on main → 198); `negated_comparisons` also
      offers whole-test De Morgan flips on single-line ASCII tests with
      no comment, so the per-file floors count `&&` and `||` together.
    - v102-7h2 → v103-7h3 (on main with #945): mixed `if` joins 1 → 122
      behavioral / 0 → 58 strict; `!(` tests 202 → 198; `if random(` 62
      → 194; `try_*(&mut temp[k])` 556 → 542 / 524 → 510; `unsafe {`
      26,534 → 26,448 / 32,233 → 32,197. Behavioral has 8 per-file floor
      regressions, all inherited from main (59 there); strict has 11,
      among them six from #945's `runs_while_paused` splitting a block
      and one this PR's, where a named `temp[0]` narrows a 12-line
      `unsafe` block to two one-line ones. One Sol round's six findings
      fixed with tests.
    - **Left:** `check_binding` refusing a read right of `&&` after a
      `&mut` store and a read as a `Rel` call's argument (#948 lifted
      both).
  - **`.antics` v3.3 Wave 7J-1: temp bindings read right of a
    `std::rel` store and by a `Rel` write (#948, `8b6548dd6`,
    `docs/decisions/20261210-antics-v3-3-wave7j1-temp-binding-rel-unblock.md`):**
    - Rule 1: where `written_edge(lhs, name)` is the edge the right
      operand runs on (`true` for `&&`, `false` for `||`, `!` swapping
      it), `check_binding` checks the right operand as if the name were
      just stored. Calls, `raw {}` and `sprite_flags` staging inside it
      still make later reads late; the name stays stored after the `&&`
      only if the right operand calls nothing that may write it; a `&mut
      name` passed right of the store stays late. `try_daily(&mut v) ||
      v > 0`, `!try_daily(&mut v) && v > 0` and `(v > 0 || f()) && v >
      0` are still refused.
    - Rule 2: a `Rel` builder chain (constructor `from_me` / `to_me` /
      `between`, modifiers `column`, `neighborhood`, `legacy`, `flags`,
      `local`, terminal `get` / `try_get` / `set` / `try_set`) lowers to
      one Relationship node, so its operands, not its receiver, are the
      call's heads; any other method on `Rel` keeps the receiver a call.
      The terminal is still a clobber for later statements.
    - Trust is per name: `UserRelGuard` (one bit per name, beside
      `UserDrawGuard` / `UserFlagTestGuard`) drops it where a file may
      rebind `Rel` or a try helper (an item, member or import of the
      name, or a non-`std` glob no explicit `use std::rel::..` pins), and
      `trust_no_builtin_name` drops it for `Rel`, the try helpers,
      `random` and the bitflags tests in a scope that may reach another
      file's helpers (an imported template, a `pub` template). Those
      last two closed holes `origin/main` also had for plain reads. An
      incremental trial whose preamble changes a guard builds in full
      (`FileGuards`).
    - Byte-identical (30,793 `.air` lines, 2,409 IFFs, `beh`, `strict`
      and the open pack); `check-corpus` clean on all three. The lint's
      byte-checked `temp_binding` proposals rise 19 → 273 across both
      modes (+138 behavioral, +116 strict, 188 files; 219 by rule 1, 28
      by rule 2, 10 by both). One Sol round's four unsound acceptances,
      an incremental-build bug and a regression fixed with tests.
    - **Left:** a `Rel` call as no clobber of other registers (4 sites,
      not worth widening `Effect`); statement-form `try_get` followed by
      a read (unsound: a missing row writes nothing; 9 behavioral / 6
      strict); a `&mut` binding passed to an inline helper that writes
      the register (pre-existing on `origin/main`; refused since Batch
      75, #953). Of the 542
      behavioral stores, 139 are proposed; 320 have no later read, 46
      read under a later store or branch, 28 later on the same test line
      (a text survey); the lint names only from the first statement
      since the last store, and 7H-3's exclusion of a branch testing the
      register (and its comment in `temp_binding.rs`) can now go (#952
      dropped it, Batch 75).
  - **`sims-render` / `sims-game`: highlight changes patch the cached
    lot; the sound thread waits on its channel (#949, `009706404`,
    `docs/decisions/20261210-highlight-hud-and-sound-wake-perf.md`):**
    - `LotCache` keeps each Tier-2 surface's draw commands after level
      1's environment (`LotTail`, 8–234 commands in the parity sweep, at
      most about 47 KB). A frame that differs only in its marks (pointed
      or moving objects, held objects) takes `CacheHit::Patch`
      (scrolling first when the camera moved): it generates the frame's
      commands, diffs the old and new tails (trimmed, then Myers bounded
      at 2,048 edits; past that the whole middle counts as changed),
      clears the footprint rectangles of every command outside the
      common subsequence in both frames, and rasterizes every command
      inside them. `last_restore_was_partial` stays false after a patch
      (censor ordering), and a `DirtyRestore` after one copies the
      patched rectangles too.
    - Parity: a new `highlights.rs` sweep (every zoom × rotation × walls
      mode × level, slotted objects with `DirtyRestore`, a Buy preview,
      a scroll and a patch in one frame), a 90-frame `Game` pan with a
      resting pointer against an invalidated cache, a mutation check and
      an LCS cross-check on 4,000 cases. On lot 5 the frames drawn twice
      (4,043 of 15,120) are about 13% faster (4.58–4.61 vs 5.24–5.38 ms
      mean; about 15% at 1728×1117), the overall p95 about 1 ms lower;
      plain pans unchanged. Many first draws in hover pans still miss
      (the cutaway mask moves with the view, the clock changes objects;
      #954 patches the cutaway case, Batch 75).
    - **Dropped (measured noise):** avoiding the HUD's `Frame::draw`
      during pans (about 0.25 ms of a 2.6 ms render). Skipping the
      restore under opaque panel pixels saves nothing; a HUD cache keyed
      by visual state needs per-pixel opacity, masked restores and
      clipped replays for at most 0.37 ms; an 8-pixel run blit saved
      0.03–0.06 ms (2–3%), within the pan benchmark's run-to-run spread.
    - The `sound` thread fills the ring, then waits on its input channel
      with `recv_timeout` until the device would play it down to
      `LOW_WATER` (seven eighths, about 163 ms ahead; at most about 23
      ms), fills whatever room there is when the wait ends
      (`ran_down`), and on an input fills the ring before handing the
      input to the mixer, so it lands a full ring ahead as before.
      Dropping `Output` ends the thread at once; `NAP` is left only for
      `Output::start`'s first-fill wait; the device callback is
      unchanged. Sol's review found a short sound that could vanish and
      a ¾ low water that ran dry on a 160 ms stall; both fixed, with
      clocked `Pump` tests (85 input phases digest-equal to a
      refill-every-chunk thread; a 145 ms stall at 77 points never runs
      dry), each mutation-checked. Live on lot 5: wakes 152–158 → 37–40
      a second, sound thread CPU 4.62–4.83 → 2.70–3.11 ms/s (device IO
      thread 2.07–2.11 → 2.44–2.64 ms/s, so about 1.3 ms/s saved in
      all), 0 missing frames, lowest ring level 172–183 → 152–162 ms.
  - **`.antics` v3.3 Wave 7I-2: lift the `raw {}` forms Wave 7I-1
    unlocked (#950, `2e7056b4a`,
    `docs/decisions/20261210-antics-v3-3-wave7i2-raw-killers.md`):**
    - `scope(35, N) > 0` with a known definition handle lifts as
      `h.has_function[N] as i16 > 0` (a padded test keeps its pad; no
      handle inside a cursor loop stays raw). Find Location's byte 1 is
      `.local(var)` only under `NearLocal`, else `.pad(1, v)` when
      nonzero (a pad a behavioral tree may leave out) and nothing when
      zero; a padded call keeps its other unread bytes (3 to 7) as
      `.pad(i, v)`, and the local pre-scan no longer declares a slot for
      an unread byte 1.
    - `sprite_indexes.rs` (after live ranges): a binding whose every
      use is a `let [mut] x = N;` or `x = N;` directly followed by a
      same-indent `h.sprite_flags[x] = v;` (or an `unsafe {` opening on
      one), with `v` reading neither `x` nor a temp, becomes
      `h.sprite_flags[N] = v;`. A pinned binding is kept in both modes
      by a joint byte trial (at most 16 builds), an unpinned one in
      behavioral only where its proof holds; comments are refused before
      a trial.
    - `RemoveObject` fix: `remove_object(1, ..)` in a Sim tree that
      moves `stack_obj` is now `stack_obj.remove(..)` (or the cursor),
      not `destroy_self(..)`, whose save and restore needed two frame
      locals the tree lacked and made the ladder drop the tree's wave 2
      spellings. Most of the `set_to_next`, `create_object` and
      `find_location` drops below come from it.
    - v103-7h3 → v104-7i2 (rebased on #948, whose temp-binding gains the
      `unsafe` and line counts include): `raw {}` 803 → 553 behavioral
      and 11,283 → 10,972 strict; raw with `scope(35` 44 → 7 / 131 → 97,
      `find_location` 52 → 15 / 189 → 147, `set_to_next` 211 → 93 /
      1,148 → 1,043, `create_object` 118 → 28 / 336 → 235, `flag_test`
      56 → 46 / 338 → 329; sprite-index bindings 95 → 49 / 44 → 4 (the
      49 left are one tree whose binding also holds a random roll);
      `unsafe {` 26,448 → 26,106 / 32,197 → 32,017; `&self` 7,410 →
      7,446 / 6,845 → 6,868; lines 841,337 → 839,028 / 962,603 →
      960,683. Behavioral 2,395 identical and 23,811 equivalent.
    - Per-file floors: strict 70 files (68 with fewer raw blocks, 2 from
      #948); behavioral 59 (46 with fewer raw blocks, 1 from #948, and
      12 this wave's regression, reported: 10 social-interaction files
      and 2 others, `unsafe {` net +49, `#[slot(N)]` +1 in two, one
      `&self` and one `me: &Actor` fewer). All 12 come from the
      `RemoveObject` fix: a shared private tree's Sim-method form now
      builds, and the ladder's order prefers it over the inherit form
      that read better. One Sol round's four findings fixed with tests.
    - **Left as they are:** 96 mode-6 `create_object` sites (the cursor
      gate is correct; tree-level wave drops); 9 malformed mode-255
      sites; `flag_test`, `set_to_next`, `push_interaction` and
      `animate` refuse mostly under tree-level drops (levels 2–7), which
      a per-loop restore unit in the ladder would address; `while !op
      0x..`; the 4 / 7 `away_badge` sites (declaring the Sim would rename
      every `me` in two large trees).
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4, the store layout 1
    and the open-pack save slot key `open-pack:v8:` are unchanged across
    the batch.
- **Done (Batch 75 — Roadmap Batch 74, No Pan Lockout on the Live Lot, Scoped Band Threads and an Earlier Boot, and `.antics` v3.3 Waves 7J-2, 8A-1, 8B-1, 8A-2, 8C-1 and 8C-2: Relationship Temp Bindings, `spawn()` as `Option<Object>`, Control-Flow Cleanup, Dialog Fields and `for mut` Walks, #951–#959):**
  - **Roadmap Batch 74 (#951, `a4ad8e613`; no ADR):** the Batch 74 entry
    above.
  - **Batch-wide bounds:** the `.antics` compiler waves (#953, #957)
    change no IFF, WAV, PACK entry or `.air` line in `beh`, `strict` or the
    open pack (2,409 IFFs hashed for #953); #953's only new `check-corpus`
    warnings are its `PushFlags::NameFromRunning` proposals (+284
    behavioral in 121 files, +218 strict in 96), which #955's relift
    applied. The lift waves (#952, #955, #956, #959) each relift all 1,191
    objects (v104-7i2 → v105-7j2 → v106-8b1 → v107-8a2 → v108-8c2). Each
    keeps behavioral at 26,206 / 26,206 proven (2,395 identical, 23,811
    equivalent; 0 inconclusive, omitted or different) and strict at 24,278
    identical, 1,917 equivalent, 10 inconclusive, 1 omitted and 0
    different; `check-corpus` at 0 failures, 0 unformatted files, 0 lint
    errors and 0 `lint --fix` changes; 0 per-file idiom floor regressions
    in either mode; and the open pack byte-identical (604 / 604 tests, 0
    `verify` violations). The two engine PRs (#954, #958) keep
    pixels, depth, IDs, drawn rectangles, `Stats` and `Game::under()`
    bit for bit what they were (#954 against an uncached pass, pen
    included; #958 with 1, 4 and 8 bands and byte-identical boot PNGs),
    and add no Rust `unsafe`.
  - **`.antics` v3.3 Wave 7J-2: temp bindings for the relationship
    stores Wave 7J-1 unlocked (#952, `e77e918b4`,
    `docs/decisions/20261210-antics-v3-3-wave7j2-rel-temp-bindings.md`):**
    - Lint only (`temp_binding`, `collapsible_if`). 7H-3's exclusion of
      a branch that opens on a test of the register is gone: the lift's
      later join `try_daily(&mut value) && value > 80` builds with the
      name, and `test_stores` sees through an `if` without `else`
      holding just that test, so the declaration goes before both.
    - `name_free` replaces the member-wide veto: a spelling of the name
      is free when its innermost braces close before the new binding's
      statement or open after its list's `}` (not in the header, the
      list itself or a block around it); `words` asks the same.
      `declared` also tries later writers, unless an earlier statement
      of the list already got a declaration of that register.
    - `collapsible_if` joins through a leading `#[temp(k)] let x: i16;`
      and writes it before the joined `if` (only the outermost level;
      refused after a comment, directive or attribute, after an
      unbraced `else`, or where the name is spelled in the header, the
      outer test or a block around it; CRLF kept). It restores the `&&`
      chain 4 strict files of one object family had lost.
    - v104-7i2 → v105-7j2: `try_*(&mut temp[k])` 383 → 376 behavioral /
      369 → 359 strict; `unsafe {` 26,106 → 26,094 / 32,017 → 32,014;
      `#[temp(N)]` 7,089 → 7,100 / 4,992 → 5,000; mixed `if` joins 124
      → 125 / 58 → 59. One Sol round's seven findings fixed with tests.
    - **Left:** about 20 behavioral reads on the false edge of a later
      `try_get` (compiler; #953 took the rule and the #955 relift named
      them), 4 "bound again" sites (compiler), 3 stores tested in an
      `} else if` header (no statement to declare in), about 320 stores
      no statement reads and the 9 statement-form `try_get` sites.
  - **`.antics` v3.3 Wave 8A-1: `spawn()` as an `Option<Object>`,
    `PushFlags::NameFromRunning`, false-edge reads and `&mut` aliasing
    (#953, `3bc6cb330`,
    `docs/decisions/20261210-antics-v3-3-wave8a1-spawn-option-flags-and-rel.md`):**
    - `CreateObject::new(..)..spawn()` is an `Option<Object>` cursor
      handle: `if let Some(o)`, `let Some(o) = .. else`, `?`,
      `.is_some()` / `.is_none()` (in conditions, call arguments and
      parameter defaults), `assert!(..is_some())` and `let _ =` each
      build the bytes of the `spawn_into_stack()` + `stack_obj` form,
      with no local. The VM returns before it writes the cursor on every
      failure, so `None` leaves it as it was. `typed::<T>()` and
      `Some(k: ObjectId)` keep the value form; a bare statement,
      `.unwrap()`, arguments or type arguments and an `assert!` of the
      bare `Option` are refused with one message. A spawn inside a
      `SetToNext` walk is refused, as for a find.
    - `PushFlags::NameFromRunning = 4` (push operand bit 0x08, engine
      action flag 0x40: a front-queued interaction takes the running
      action's name); `untyped_engine_constant` now names it.
    - A quiet test (a std `try_*` or `Rel::..try_get` with one `&mut`
      place and no other calling read) keeps a `#[temp(k)]` binding on
      its false edge, through `!`, `&&`, `||` and `Rel .on(o)`. A true
      edge into another place, Anim steps, `CreateObject`,
      `Rel::..try_set`, tree calls, a test the file declares, and
      `while` loops stay refused.
    - `&mut name` passed to a helper or tree is refused (the callee
      could write `temp[k]` before reading through it). `inc_lt` /
      `dec_gt` and the place built-ins (`distance_to`, `direction_to`,
      `direction_from`) keep the borrow unless the file declares,
      imports or non-`std`-globs a callable of that name. Sol's round
      also closed globs that could rebind `random` or a flag test, and a
      virtual module standing for a `std` path.
    - **Discarded:** `InventoryFlags` (no site uses only flag bits),
      `DialogFlags` (the builder already spells every field),
      `SoundFlags` (only bit 0x02 is read, already `.on(stack_obj)`),
      and `OBJECT_DATA_WORDS` on `&Actor` (already supported; the 18 raw
      `me.data[N]` sites are not accessor gaps).
  - **`sims-render`: no pan lockout after consecutive misses; a cutaway
    change patches a scroll (#954, `45ee084ec`,
    `docs/decisions/20261210-live-pan-lockout-and-120hz-perf.md`):**
    - In unpaused Live Mode the miss path still held the pre-scroll
      snapshot deferral: after two misses at a moving origin it dropped
      `entry`, `env` and `others`, so the next pan frame had nothing to
      scroll from, and an edge-scroll repainted every frame (476 of 480
      frames in a 1024×768 Near Cutaway census). The deferral,
      `pan_miss_streak`, `last_origin` and `spare_env` are gone; every
      cacheable miss keeps its surface.
    - When only the origin and the cutaway mask differ, the surface
      scrolls with its old mask and `paint_lot_patched` patches it to
      the new one with `Before::All` (the whole frame's commands, since
      the mask cuts level 1's walls); highlight patches keep
      `Before::Tail`.
    - Measured on lot 5 (120 Hz edge pans, 480 frames, CPU per frame of
      the whole process): 1728×1117 Near Cutaway oscillating 13.4 / 12.7
      → 3.9 / 3.9 ms (152–161% → 46–47% of a core), 1024×768 Near
      Cutaway edge 7.4 / 6.5 → 1.9 / 1.9 ms (477 → 25 misses); Walls Up
      cases without the lockout unchanged. Live (1728×1080, Near,
      Cutaway): 51–59% → 37–43% of a core, 51–72 → 73–80 frames a
      second, `Game::render` 3.0–8.5 → 2.0–2.8 ms. One Sol round found
      no correctness bug; its coverage note became a test.
    - **Discarded:** skipping the Tier-1 snapshot on a moved-origin miss
      and fewer band threads for small repaints (both noise once misses
      were rare); presenter ring textures, not waiting, and zero-copy
      (the wait is blocked time, the upload is 0.5 ms, and zero-copy
      needs `unsafe` outside `metal.rs`); capping panning
      (`RedrawPacer` has no bug).
    - **Left:** a frame whose objects the clock moved still misses (1–17%
      of pan frames; scrolling with the old objects and patching would
      take it), and the rayon spin, about 13% of panning CPU (#958
      removed it).
  - **`.antics` v3.3 Wave 8B-1: control-flow cleanup (#955,
    `705197f6f`,
    `docs/decisions/20261210-antics-v3-3-wave8b1-control-flow-cleanup.md`):**
    - New lint rule `redundant_else`: `if c { ..; jump } else { B }`
      becomes `if c { ..; jump } B` where the `then` block's last
      statement is spelled as a `return`, `break`, `continue` or
      `panic!()`. Not for an `else if` chain, an `else` holding only an
      `if` or only a jump, same-jump tails, an `else` declaring a guard,
      a pinned binding, a block `const` or a name the rest reads, an
      `else` ending in a statement without `;`, comments around the
      `else`, or a loop body `never_loop` would then write with a
      negated comparison. The lift applies it in its own byte-checked
      pass after the final common-tail joins (rounds of joins, `else`s
      and never-loops until one changes nothing; behavioral only after
      the proven `&&` joins), then reruns the gated and late fixes and
      the negation `allow`s in both modes.
    - `let obj: Object = self.id;` read once as a call argument in the
      next statement's head is inlined there; temps notes the
      declaration already says are dropped; Wave 7B-2's labelled-block
      rewrite runs in strict mode too, late, with a negation that flips
      no comparison and adds no `!`.
    - v105-7j2 → v106-8b1 (rebased on #953): `} else {` 18,692 → 17,242
      behavioral / 25,413 → 24,362 strict; `&&` tests +20 / +82; strict
      `!(` tests 17,479 → 17,289 and labelled blocks 1,150 → 1,056;
      temps notes 3,088 → 868 / 936; `let obj: Object = self.id;` 647 →
      542; lines 837,806 → 835,927 / 959,499 → 957,394. One Sol round's
      five findings fixed with tests; the full relifts then caught 11
      `needless_return` leftovers and 9 floor regressions, all fixed.
    - **Discarded:** `expr?; true` as `expr` (`?` takes the error exit:
      0 of 62 sample files built the same bytes); `x = if c { a } else
      { b };` (3 of 112 sample sites; needs a compiler lowering that
      stores each arm in place); more `let` + `op=` folds (enum operands
      need a cast form; call and literal-first inits stage other
      bytes); strict labelled blocks whose negation adds a `!`.
    - **Left:** 164 behavioral and 29 strict `redundant_else` sites that
      build other bytes flattened (warnings `lint --fix` refuses; the
      warning totals rise to 7,099 / 8,387 for that reason).
  - **`.antics` v3.3 Wave 8A-2: spawns as `Option<Object>`, `Dialog`
    flags as fields (#956, `8cbb1dbaf`,
    `docs/decisions/20261210-antics-v3-3-wave8a2-spawn-dialog-flags-temp.md`):**
    - `cursor_handle` writes a spawn's handle as `Some(obj)` without
      `: Object` (a search's handle keeps it). Strict mode folds spawn
      guards only (`LintMode::SpawnHandles`), after the cursor passes and
      before `quarantine_registers`, leaving a guard that leaves a
      labelled block and a read under `#[padN]`.
    - New pass `spawn_forms`: a `spawn_into_stack()` whose object
      nothing then reaches through the cursor (no stack word, raw block
      or cursor-acting builtin after it, anywhere in an enclosing loop;
      no `on_drop` / `try_lock` guard; not in an inline helper) becomes
      `.spawn().is_some()` / `.is_none()`, or `let _ = ..spawn();` when it
      is the tree's last statement. It runs before the final joins and
      keeps the sites that build the same bytes.
    - `untyped_engine_constant` writes `Dialog::..().flags(N)` as
      `.inform()` / `.icon_mode(m)` / `.temp(t)` / `.non_modal()`, except
      `.flags(0)`, values over 255, chains that set a field another way
      and parenthesized chains. `keeps_entry_object` counts an
      object-form `spawn()`, not an id-bound one.
    - v106-8b1 → v107-8a2: `spawn_into_stack()` 1,073 → 816 behavioral /
      1,782 → 842 strict; `Some(obj: Object) = CreateObject` 1,121 → 0;
      `Some(obj) = CreateObject` 0 → 1,121 / 0 → 703; `.is_some()` /
      `.is_none()` 0 → 215 / 15 and 0 → 201 / 14; `Dialog .flags(N)` 724
      → 0 / 543 → 0; strict `unsafe {` 32,012 → 31,454 and `if let
      Some(` 75 → 448. One Sol round's eight findings fixed with tests;
      the first relift's 15 strict floor regressions were fixed by
      moving the strict fold.
    - **Already landed:** `PushFlags::NameFromRunning` (416 behavioral /
      312 strict sites in v106-8b1, written by #955's relift) and the
      false-edge reads (a census of the 49 `temp_binding` refusals with a
      `try_*` between store and read found none left: 33 true-edge reads
      in a person walk, 8 after a statement-form `try_get`, 5 bound
      again, 3 after a call that may write the register). **Not kept:**
      a mid-body spawn statement as `let _ =`.
  - **`.antics` v3.3 Wave 8C-1: `for mut` `SetToNext` walks under a
    back-edge rule; raw and handle survey (#957, `713ec938e`,
    `docs/decisions/20261211-antics-v3-3-wave8c1-walks-raw-and-handles.md`):**
    - `for mut o in SetToNext::X(..)` desugars as `for o in` does, but
      `o` is a mutable cursor handle the body may reassign, step and
      move the cursor with. It is taken only where every path that goes
      round (the body's end, a `continue` of the walk from any depth)
      leaves the walk's object in the cursor; `return` / `break` exits
      are unchecked. `mut_walk.rs` tracks the copies of the walk's
      object (plain, `#[slot(N)]` and `#[temp(N)]` homes, each with its
      own invalidation) and whether the cursor holds it, and refuses raw
      code, guards, `o` bound again, jumps out of expressions, `for mut`
      over anything but `SetToNext`, and `for mut _`. Sol's round added
      helpers writing `local[N]` / `param[N]` to what forgets copies.
    - Each `x = 0; while S.step(&mut x) {` loop rewritten alone: 110 of
      147 behavioral and 89 of 123 strict build the same `.air`; 24 / 25
      refused by the back-edge rule (walks that resume from another
      object), 11 / 8 otherwise, 3 other bytes (from the scoping).
      Corpus unchanged.
    - **Discarded:** an Animate `.pad()` for the 14 raw Animate blocks
      per mode without flag `0x20` (it changes the tree's argument
      count; strict refuses it); `.after(o)` / `.from_cursor()` walks;
      negated empty searches; the raw `0x0002` odd-scope and `0x0012`
      blocks (ABI boundaries); unflagged walks until the lift renames
      their inner rebinding.
  - **`sims-render` / `sims-game`: scoped band threads instead of
    rayon; `Game::open` overlaps Index-only loads (#958, `cff6182ed`,
    `docs/decisions/20261211-render-pool-people-and-boot-perf.md`):**
    - `draw_bands` draws band 0 on the caller and each other band on a
      `std::thread::scope` thread, so nothing spins or waits between
      flushes; with one CPU every band is drawn in order, and a band
      whose thread cannot start is drawn by the caller. The band split,
      count and per-band order are unchanged. `rayon` leaves
      `sims-render`, and `Cargo.lock` drops `rayon`, `rayon-core`,
      `crossbeam-deque`, `crossbeam-epoch` and `either`.
    - `Game::open` starts the program link, animations and shared HUD
      tables once the Index/Catalog worker joins, inside stage A; stage
      B still waits on Index, Catalog and base-asset errors, reported in
      the old order (`open_errors` test).
    - Measured (runs interleaved on a shared machine; the scoped-thread
      numbers predate the fallbacks): full repaint with an 8 ms gap
      8.2–10.9 → 6.4–8.1 ms at 1024×768 and 11–18 → 9–12.5 ms at
      1728×1117; live 1728×1080 pan 48 / 47.5 / 66 → 68.8 / 63.9 / 71.5
      frames a second at about the same total CPU (≈7.9 → ≈6.7 ms per
      frame); boot (`--png --ticks 0`) 325 → 286 ms median over 24 runs,
      about 11%. One Sol round's five findings fixed.
    - **Discarded:** `scoped_threadpool` (matched live, adds a
      dependency), a serial threshold for small strips (only full
      repaints split), caching the band count, and a faster `Pass::People`
      rasterizer (0.25–0.3 ms a frame to win at high bit-exact risk).
      The rest of the boot profile (`sims-vm` library load, string
      tables, archive scans, `enter_lot`) is outside these crates.
  - **`.antics` v3.3 Wave 8C-2: lift `for mut` walks and raw Animates
    as `event_local` (#959, `358b65998`,
    `docs/decisions/20261211-antics-v3-3-wave8c2-for-mut-raw-and-handles.md`):**
    - `for_mut_walks` (in the `before_tails` window) writes a reset plus
      `SetToNext::X(..).step(..)` loop as `[#[stack_obj]] for mut x in S`
      (or `for x in S` where the body never writes `x`), in the handle,
      bare and `unsafe { stack_obj }` forms; the cursor form names its
      handle `obj` (or a free `obj_N`). Each site is byte-checked
      (together, then in halves), refused if it adds a purity finding
      or leaves a body's local unread, over up to 3 rounds so a walk
      around a refused inner one is still tried.
    - Raw Animates with flag `0x20` (events past the frame) read back
      from `op 0x002c` as `Anim::new(..).event_local(N)`, kept per tree
      only where its `fn` item's idiom floors hold against a lift with
      the Animates left raw (`raw_animates.rs`).
    - v107-8a2 → v108-8c2: `for mut` walks 0 → 198 behavioral / 0 → 109
      strict; `while SetToNext..step(` 1,092 → 894 / 861 → 752;
      `.event_local(N)` 0 → 33 / 0 → 42; raw `op 0x002c` 79 → 46 / 910 →
      868; `raw {` 553 → 528 / 10,972 → 10,941; `unsafe {` 26,092 →
      26,048 / 31,454 → 31,452; lines 837,098 → 836,732 / 957,473 →
      957,260. One new advisory behavioral warning
      (`always_returns_const`, true of the original tree). Sol's round:
      three of four findings fixed with tests.
    - **Left:** the trees the floor gate keeps raw (taking them needs a
      floor that weighs a raw block's content, the coordinator's call);
      an Animate the decoder leaves an inline raw op (0 sites); the
      other structural raw blocks; `unsafe { stack_obj = .. }` cursor
      stores (behavioral mostly `slot_N` 984, `self.id` 904, `0` 626;
      the `self.id` cluster is call-argument ABI); `let obj: Object =
      unsafe { stack_obj };` reads (1,897 / 1,203; 420 behavioral follow a
      `}`); the 12 unflagged walks (none builds the same bytes).
  - FORMAT 18, `SNAPSHOT_FORMAT` 32, PROTOCOL 12, ALBUM 2,
    `COOP_SNAPSHOT_VERSION` 3, `AUTOSAVE_FORMAT` 4, the store layout 1
    and the open-pack save slot key `open-pack:v8:` are unchanged across
    the batch.
- **Next (in flight, in order of player impact):**
  - **Closed parity waves (Batches 46–75):**
    - **1.91 VM→UI parity audit:** **100% complete** across all 79 `cWin*` /
      `cTSWin*` RTTI window classes (#601–#617) and all 16 `cTSOptions`
      controls (#618).
    - **5-pass Visual Parity wave:** **complete** (#605, #611, #613, #619,
      #627) — all remaining lowest-floor residuals across the 28 ratchet
      scenes are proven non-render.
    - **1.91 Audio & Music Parity (#623)**, **1.91 Input/Hotkey &
      Camera/Build Controls Parity (#626)**, **GSC 39/40 auto-save senders
      & save-time orphan cleanup (#622)**, **Persistence Atomicity & Wire
      Golden Baseline (#625)**, and **Track 8 Structured `LintFix` / `lint
      --fix` (#624)**: all landed.
    - **1.91 Dialog Text Token Substitution Parity (`0x44bf1a`, VM #630 + UI
      #633)**, **1.91 Build Mode Tools & Refund Parity (#631)**, **1.91
      Create-a-Family & Pet Creation Parity (#632)**, and **1.91 Buy Mode
      Catalog, Sell Refund & Placement Feedback Parity (#634)**: all landed.
    - **VM Primitive Edge-Case Parity:** **all three passes complete**
      (Pass 1 #629, Pass 2 #638, Pass 3 #637).
    - **Co-op Edge-Case, Desync, Reconnect & Teardown Hardening (#635)**,
      **1.91 Neighborhood, Move-In / Evict / Bulldoze & Photo Album Parity
      (#640)**, **1.91 Live Sub-Panels, Reference Books, Phonebook & Cheat
      Console Parity (#641)**, and **Track 8 `.antics` Noun Builders, `&mut`
      Out-Params, Zero Named Args & `std::prelude` (#639)**: all landed.
    - **`sims-formats` / `sims-content` Resilience (#643)**, **1.91 Live
      Mode Pie Menu, Autonomy, Action Queue & Routing Parity (#645)**,
      **Track 8 `.antics` Explicit `bool` & Definite-Init Strictness
      (#651)**, **Track 8 `.antics` `std::{sim,time,rel,rng}` & Shared `std`
      Idiom Lints (#663)**, and **VM Parity Residuals of #634 / #637
      (#653)**: all landed.
    - **Correctness-neutral workspace modularization:** `sims-vm`
      (#642, #649, #657, #658, #659, #661, #664), `sims-game` (#648, #652, #660),
      `sims-ui` (#646, #656), `sims-render` (#647), `sims-audio` (#650),
      `sims-net` / `sims-people` (#654), `sims-sim` (#655) and the tail
      (#662): all landed.
    - **Batch 54:** core-engine modularization complete (#666, #667,
      #668), `sims-antics` modularization (#675, #676, #679, #680), 1.91
      Live pie keyboard / Shift (#669), render / content (#670), TTAB
      v0–v6 (#672, #678), VM build-over-door (#673), `sims-ui` preview
      (#674), render / formats / audio (#677), and `.antics` Milestone 4
      (#671) and v2.21 ergonomics (#681): all landed.
    - **Batch 55:** `sims-antics` modularization complete (#693, #695,
      #696, #697), 1.91 VM portal / pick / routing (#682), Buy Redo Sell
      (#689), preview and shadow (#684), formats / render (#692), DGRP /
      `SPR#` round trip (#687), content / people (#685, #694), `sims-sim`
      (#686), audio / game (#688) and `sims-ui` (#691) verification, UI /
      render residuals (#698), formats / content final parity (#699), and
      `.antics` v2.22 (#690): all landed.
    - **Batch 56:** `sims-ui`'s `thumbnail.rs` split (#702), Visual
      Parity Pass 6 (#705), 1.91 VM / game cross-crate (#700), `sims-sim`
      / audio (#703), `sims-vm` sweep batches 1–3 (#706, #711, #717), game
      / viewer (#707), `sims-ui` final (#708), host (#716), render / sim /
      core (#710), content / people (#713) and formats / render (#718)
      residuals, `.antics` v2.23 (#704) and v2.24 (#709), and rustdoc
      clean-sweep batches 1–3b (#712, #714, #715, #719): all landed.
    - **Batch 57:** workspace modularization complete with `sims-ui`'s
      `shop.rs` split (#722); the 1.91 `unverified` sweep complete with
      `sims-vm` batch 4 (#723); workspace-wide zero-warning rustdoc with
      batch 3c (#726); `SLOT` version 5 and the HUD's language (#721),
      people split light and the type-table check (#725), the host's
      language and an open pie's keys (#727), and `sims-render`'s word-20
      `SLOT` guard (#728): all landed.
    - **Batch 58:** the rustdoc CI gate (#729); `SLOT` versions 0 to 9 in
      `sims-vm` (#731) and `sims-formats` (#732); word 85's body scale
      (#733) and layer masking with the portrait light (#738) in
      `sims-people`; the Relationships card's right press (#734) and the
      panel's right presses and press-through balloons (#741); the
      terrain-preparation gates (#735); the star's head slot and the
      calendar (#736) and Buy Mode's refusal codes and record-2 indicators
      (#740) in `sims-vm`; `;` search paths (#739); the fresh lot's lawn
      (#742); and `.antics` v2.25 (#737): all landed.
    - **Batch 59:** built-in materials, the wiggle and the skinning order
      (#743) and single-precision skinning with relationship strips and
      the smooth-zoom design (#753) in `sims-people`; balloon hover and
      dismiss-box right presses (#745); build-tool classes and pointer
      bits (#747) and their Build Mode caller (#749); the object cache key
      and clip ties (#748); person dialog faces and empty preview zooms
      (#750); the Go Here marker and the sting (#751); `sims-app`'s last
      verdicts (#754); the interface sound audit (#755); and `.antics`
      v2.26 (#746) and v2.27 (#752): all landed. The legacy `sims-render`
      had nothing left to mine and is removed (read it at
      `legacy-final:crates/sims-render`).
    - **Batch 60:** the resize's deletion rule, string owners and the
      head's scaled measure (#756); the overhead's third style, the
      marker's 167 ms cell and anchored placement (#757); moving-sprite
      pick depth and the speed sounds (#758); interface sound batches 2–6
      (#765, #770); smart lists and the downloads' order (#761); plug-in
      floor categories and root-motion frames (#762); resource-map labels,
      stored indices, bone linking and byte-swapped type tables (#764);
      latched labels, language 0x13 and the pet dialog's measure (#766);
      commercial Buy positions and the coordinate audit (#768); the
      resampler's shared slots and the portrait atlas (#769, #775); host
      caller hooks (#774) and `sims-game` Waves 12 (#776) and 13 (#783);
      the selection's load gates and the cursor's reset order (#777);
      queue tooltips and the sell popup's graphic (#778, wired by #787);
      the zoom global's `sims-vm` writer and the full-body still's last
      stage (#781; the full-body still has no host caller yet) and
      `sims-game` Wave 14, the zoom global's caller (#787); the object
      cache's names,
      numbered clips and `Assets`' `;` split (#785); Buy subcategory
      availability and the cutaway's Door/Window exemption (#786, its
      `sims-game` feed open); the legacy `sims-app` (#772),
      `sims-vm` (#773) and `sims-sim` (#784) rescans; and `.antics` v2.28
      (#763), v2.29 (#771), v2.30 (#780) and v2.31 (#788): all landed. The legacy
      `sims-render` (#760), `sims-app` (#779) and `sims-content` (#782)
      are removed, 246,589 lines in all (read them at `legacy-final`).
    - **Batch 61:** the Door and Window Tools' cutaway feed, the Roof
      view and the drawn terrain's pick (#790); the bob's own mesh detail
      and the light byte in `f32` (#791); the architecture resize and the
      body node's scale as runtime state (#792); portrait atlas cells in
      the phone book and family bin (#793; `sims-game` passed the face
      until #802); the cached character splice, the Buy listing, numbered
      twins and released-key downloads (#794; the `sims-vm` splice hook
      closed by #801)
      and its `sims-ui` reader (#795); `sims-game` Wave 16's grab offset,
      silent map keys and build-tool presses (#796); held bones (#797,
      opt-in) and the wall object sale in `sims-vm` (#797), both with
      `sims-game` hooks that #802 closed; and `.antics` v2.32 (#798): all
      landed. The legacy `sims-vm` is removed (#799, read it at
      `legacy-final:crates/sims-vm`), 346,424 lines of legacy crates in
      all; the legacy `sims-sim` was left, with nothing left to mine (see
      Batch 62).
    - **Batch 62:** the install cache's character splice through
      `Catalog::splice` and the public `catalog_with_character_files`
      (#801; its `sims-game` callers are optional, and #806, Batch 63,
      wired `load_lot_assets`, leaving the other three callers on the
      whole build); `sims-game` Wave 17's
      portrait atlas cells, held bones in the window, the wall object sale
      on the release and the Pool, Water and Wall presses' refusals
      (#802); and `.antics` v2.33 (#803): all landed. The legacy
      `sims-sim` is removed (#804), so all ten legacy crates are retired
      and `legacy/crates/` is gone (read them at `legacy-final`).
    - **Batch 63:** `sims-game` Wave 18's lot-entry splice, the kept
      identity-scale reset on save-slot load and F9, the map's browse-mode Escape and the
      picker's press click (#806); `sims-ui`'s stale hover and press
      sweep, #802's Family Bin resize residual and the personality and
      Options help balloons (#807); the Wall press's upper-floor support
      query, the sale's slot tree and `CanDelete` under the placement
      bypass in `sims-vm` (#808; its `sims-game` hook landed in Wave 19,
      #813, Batch 64); and `.antics` v2.34 Phase 1A (#809): all landed.
    - **Batch 64:** catalog doors and windows as portal tiles
      (`0x463050`) and the wall corner rounded in the view (`0x48b717`)
      in `sims-vm` (#811); `sims-game` Wave 19's Wall press support hook
      and Shift+Control press sound, #807's four host hooks and the
      destination picker's notice (#813), and Wave 20's view-space wall
      snap and Build list doors and windows, refused in co-op (#816);
      `.antics` v2.35 Phase 1B (#817); and test-harness consolidation
      Waves 1 (`sims-ui`, #812), 2 (`sims-vm`, #815), 3 (`sims-render`
      and `sims-people`, #814) and 5 (`sims-content`, `sims-formats` and
      `sims-audio`, #818), −4,877 lines in all: all landed.
    - **Batch 65:** the Build tools under the masked placement bypass,
      the co-op `move_objects` mask at every `Lot` entry point and 1.91's
      Pool and Water validators in `sims-vm` (#821), planned through the
      lot by `sims-game` Wave 21 (#823); `.antics` v2.36 and v2.37
      (Phase 1C, #824, #825) and v3.0 Stages 1, 2, 2B, 3A and 3B (#827,
      #828, #829, #831, #832), which retire the v2 forms, deny raw
      registers by default, add `sims-antics migrate` and put `std` and
      the open pack in v3.0 (65/65 SHA-identical); and consolidation
      Waves 4 (`sims-game`, #819), 6 (`sims-sim`, #822) and 7
      (`sims-antics`, #826), completing the sweep at −7,769 lines: all
      landed.
    - **Batch 66:** the CI cache of compiled dependencies (#830, #837),
      the optimized test profile and cached open-pack compile (#835,
      narrowed by #844, which also runs lint and docs beside the tests)
      and the `dist` profile (#838); `.antics` v3.1 Waves 1, 2A, 2B and 2C
      (#834, #836, #839, #842: a native v3.0 lift, the legacy stack and
      `migrate` deleted, `random` that never fails, the asset overlay and
      26,110 of 26,205 trees proven) and the incremental hook trials and
      `check-corpus` (#850); open-pack Waves 1 and 2 with `sims-game`'s Go
      Here floor marker (#840, #846, #845); internal save and travel
      formats read only their current version (#841, #843); compact
      `.redb` saves (#848, #849); and the Pool and Water presses' check
      with the save-file hint (#847): all landed.
    - **Batch 67:** `sims-antics` split into four crates, without the
      `install-catalog` and `vm-replay` features (#854); `.antics` v3.1
      Waves 3A and 3B (#857, #862: one primitive schema table,
      `Some(o: Object)`, `SetToNext` walks and `.on(o)` targets, with
      behavioral lines with `unsafe` 39,117 → 36,340 and 0 verdict
      moves); open-pack Waves 3–6 (#852, #855, #859, #861: work and
      income, effortful repairs, the easel and chess table, and every
      object in ordinary Buy Mode); the Pool and Water whole-drag commit
      re-check and the Build popup whoosh (#853); Pool and Water history
      that reads no lock and the committed pre-#848 store test (#856);
      the co-op `Lot` history gate and the Family Bin hand cursor
      (#858); and the neighborhood bar's press capture with the help
      trigger, inventory item and volume slider sounds (#860): all
      landed.
    - **Batch 68:** Terrain history that reads no lock, Build history
      with no funds test and the Options help label clicks (#864), then
      every stale Options press silent and inert (#867); open-pack
      Wave 6's follow-ups (#865: a new front door copies the job
      records, co-op Buy turns the wall phone) and Wave 7 (#868: the
      mirror and the stereo, 24 objects, all six skills trained);
      `.antics` v3.1 Wave 4A (#866: `temps(..)` and `.add_index(n)`, v77,
      behavioral lines with `unsafe` 36,340 → 35,491 and strict 39,869 →
      39,509, 0 verdict moves); Water that edits only `Arry 10` and
      paints on flat ground, with the Ctrl mode kept through a drag
      (#821 items 7 and 9, traced by #867 and ported by #869); and the
      co-op pie picks' L2 and L4 for the player who picked (#870): all
      landed.
    - **Batch 69:** open-pack Waves 8–10 (#872, #874, #876: indoor rooms
      joined by archways, five daylight windows and a fern that needs
      watering, one name table each for shapes and sounds, the objects'
      own art and the stereo's looping music; save slot `open-pack:v7:`);
      the Roof view capped at the floor shown and scrolls clamped to the
      lot's limits (#878); `.antics` v3.1 Wave 4B (#873: `#[temp(N)]
      let`, v78, behavioral lines naming `temp[` 31,300 → 16,248 and
      lines with `unsafe` 35,491 → 31,030, 0 verdict moves), Wave 3C
      (#875: cursor allocation on a typed IR with a verifier), Wave 5A
      (#877: the sliced lock prover, 66,363 → 5,856 open-pack states, and
      `live_equiv`'s library tests in the verify crate), Waves 5B-1 to
      5B-4 (#879–#882: no module `.air` round-trip, typed MIR, typed raw
      blocks, a typed emitter and 100.0% of 56,492 trees built from
      typed nodes), Wave 5C-1 (#885: typed atoms, `LineParser` deleted),
      Waves 5C-2A and 5C-2B (#887, #888: −4,644 lift test lines and −440
      lint lines), and Waves 5D-0 to 5D-2 (#884, #883, #886: 26,206 of
      26,206 behavioral trees proven with no verifier change, then
      lean-TCB frame wins, 16-bit algebra, pure global reads, by-value
      operands and the negative square root trap fixed): all landed.
    - **Batch 70:** `.antics` v3.1 Waves 5C-2 and 5C-3 (#890, #893: typed
      builders with the reader deleted, and a typed structure lift with
      no production `parse_module` call in the lift), Waves 5D-3 and 5D-4
      (#896, #898: pure person reads, and a behavioral relation that
      ignores the last branch result, `if !(` 9,597 → 96 and the batch
      lift −25%); and `.antics` v3.2 Waves 6A to 6G (#891–#916):
      `assert!`, `#[cancel_on_abort]`, typed shape and sound names and
      `-> bool` interactions; `Option` adapters; `#[rel_row]` and named
      person words; `mut` cursor handles (behavioral `unsafe` lines
      −30.2%, `stack_obj` tokens −57.8%); engine enums (behavioral raw
      compares 643 → 0, variants 109 → 2,002); `Mutex<T>` guards and
      `on_drop`, with `lock =`, `with lock` and `defer` deleted (net −91
      lines); inline `#[test]`, its `sims-vm` runner and
      `sims-antics test` (604 open-pack tests); compiler-enforced
      `let mut`; and `call_with_temps!`, with `f(.., temps)` and
      `temps(..)` deleted (0 left in the lift; 2,382 / 2,382 files
      byte-identical); save slot `open-pack:v8:`: all landed.
    - **Batch 71:** `.antics` v3.3's measured speed waves, each with zero
      output change (#918, #919, #920, #922, #923): a per-object enum
      table, liveness on demand and one statement splitter (compile
      −12.5% instructions); incremental path facts and a verdict memo in
      the verifier (live-check time 47.4 → 18.1 s behavioral, 36.5 →
      7.8 s strict); per-lift and per-thread lint memos and build-first
      byte trials; and incremental bases for 1,159 of 1,191 files (from
      559), which take `check-corpus` −73.9% behavioral and −63.5% strict
      on top of the lint waves. Wave 7A-1 (#921): `-> Option<T>` inline
      helpers with Rust's `?` inside them, `prefer_question_mark`'s
      `let .. else { return None; }` case and the verified
      `object_version` word. Wave 6H (#924): caller contexts and dead
      pinned locals, relifted as v94-6h (behavioral raw calls 1,364 →
      691, pins 5,515 → 3,541; 26,206 / 26,206 proven): all landed.
    - **Batch 72:** `.antics` v3.3's readability waves, relifting all
      1,191 objects v94-6h → v98-7d with behavioral parity held at
      26,206 / 26,206 proven (strict at 26,195) in every relift: `let x
      = if` / `match` initializers (#926; behavioral `let x = if` 35 →
      207 by v98-7d); pads, pins, declaration sinks and labelled blocks
      (#929; uninitialized `let x: T;` 8,408 → 5,484 by v97-7c2,
      labelled blocks 1,279 → 898 and pins 3,541 → 3,372 by v98-7d);
      person `self` words, typed builtins, `Rel` value forms,
      `object_version` and wider `Option` tree returns in the lift and
      lint (#931; behavioral
      `raw { }` 869 → 804, `#[ret]` trees 279 → 405); and generalized
      common tails with verifier-backed joins (#932; 449 behavioral and
      575 strict shared tails hoisted). The compiler waves gave them the
      spellings with zero byte change (#927, #928, #930): person `self`
      words, `is_using_stack_obj`, the interface-event builtins, `Rel`
      value forms, `#[stack_obj]` object arguments (imported `extern mod`
      slots included), `Option` tree returns and `try_lock()?` aligned
      with `try_get()?`; and fixed two cursor-allocation miscompiles
      pre-existing since Wave 3C (#930's restore inside a branch, #933's
      ordered `Skew` check, which refuses every cursor observer between
      a restore and its use). Per-tree `Rel` copy staging was probed and
      dropped (#933): all landed.
    - **Batch 73:** a Metal presenter on macOS (#937: 18.6–20.5% →
      5.4–6.3% of a core on lot 5, bit-exact against `blit_canvas`
      offscreen, `unsafe` confined to `app/present/metal.rs`,
      `SIMS_PRESENTER=softbuffer` as the fallback); MP3 patches streamed
      per voice under a bounded, `Arc`-shared 64 MB sample cache (#938:
      the `sound` thread's 140–190 ms first-note stall → about 3 ms
      worst block, output digests identical); and `.antics` v3.3's next
      readability waves, relifting all 1,191 objects v98-7d → v101-7g2
      with behavioral parity held at 26,206 / 26,206 proven (strict at
      26,195): Rust 2024 `if let` chains and a read-only `SetToNext`
      step in the compiler (#935), duplicated-`else` and identical-arm
      joins, chain links and narrowed contexts in the lift (#936;
      duplicated `else`s 315 → 99 behavioral, `me: &mut Actor` 8,630 →
      8,284), arithmetic folds, single-use bindings and walk commutes
      (#940; `let mut x = a; x op= b;` 1,544 → 706), and
      `SetToNext::..first() -> Option<Object>` with `Some(mut o)`
      handles (#939) written by the lift (#941; `let mut obj: Object =
      0;` handles 594 → 376, `#[stack_obj]` proven unneeded at 574 of
      648 behavioral sites). `Option<Object>` locals were surveyed and
      ditched (#939): all landed.
    - **Batch 74:** the cached lot scrolls its Tier-2 surface on a pan
      (#946: `CacheHit::Scroll` with phase-keyed sources, bit for bit an
      uncached pass; `Game::render` CPU 8.7–9.2 → 2.8–2.9 ms a frame on
      lot 5) and patches only the commands a highlight change moves
      (#949: `CacheHit::Patch`, the frames drawn twice about 13% faster);
      the `sound` thread waits on its channel instead of polling (#949:
      152–158 → 37–40 wakes a second, audio digest unchanged), with the
      HUD pan redraw measured and dropped as noise; and `.antics` v3.3's
      next waves, relifting all 1,191 objects v101-7g2 → v104-7i2 with
      behavioral parity held at 26,206 / 26,206 proven: mixed `&&` /
      `||` / `!` conditions as test-node jumps (#943) and the joins
      that use them (#947: 1 → 122 behavioral), inverted two-branch
      common tails and `#[stack_obj]` no longer a `self` use (#944: 192
      → 31 sites), live ranges and relationship registers named (#947),
      `check_binding` reads right of a `std::rel` store and by a `Rel`
      write (#948: `temp_binding` proposals 19 → 273), and the `raw {}`
      killers in the compiler (#945: in-place `sprite_flags[N]` tests,
      `FindLocation::pad`, `runs_while_paused`, `away_badge`) and the
      lift (#950: `raw {}` 803 → 553 behavioral, `unsafe {` 26,448 →
      26,106): all landed.
    - **Batch 75:** live panning no longer locks the lot cache out
      after two misses, and a cutaway change under a scroll is patched
      (#954: 1728×1117 Near Cutaway oscillating 13.4 → 3.9 ms of CPU a
      frame on lot 5; live 51–59% → 37–43% of a core); the band
      rasterizer runs on scoped threads instead of a rayon pool and
      `Game::open` starts its Index-only loads early (#958: live pans
      about 15% more frames for the same CPU, boot 325 → 286 ms median);
      and `.antics` v3.3's next waves, relifting all 1,191 objects
      v104-7i2 → v108-8c2 with behavioral parity held at 26,206 / 26,206
      proven: relationship temp bindings in the lint (#952), `spawn()` as
      an `Option<Object>`, `PushFlags::NameFromRunning`, false-edge reads
      and refused `&mut` aliasing in the compiler (#953) and the lift's
      spawns and `Dialog` fields (#956: `spawn_into_stack()` 1,073 → 816
      behavioral, `Dialog .flags(N)` 724 → 0), `redundant_else`, inlined
      `self.id` arguments and strict labelled blocks (#955: `} else {`
      −1,450 behavioral), and `for mut` `SetToNext` walks under a
      back-edge rule (#957) written by the lift with raw Animates as
      `event_local` (#959: 198 behavioral / 109 strict walks): all
      landed.
  - **Active / queued waves:**
    - **Maintainer triage (2026-12-07):**
      - **Active focus:** the `.antics` v3.1 core language and compiler
        architecture: Wave 4B (`#[temp(k)] let`), then Wave 3C (MIR
        cursor allocation), then Wave 5 (MIR → `.air` AST), with the AST
        walkers unified onto MIR/CFG, `verify/` speedups and
        `live_equiv`'s submodules; and standalone `open-pack/`
        playability: indoor rooms in the starter house, the mirror's own
        sprite and the stereo's audio, and the next gameplay loops.
        Batch 69 landed all of these but the gameplay loops (#872–#888);
        the compiler roadmap now runs in two phases:
        - **Phase 1, finish Wave 5C (direct typed MIR, retiring the
          `.air` IR):** Waves 5B-1 to 5B-4, 5C-1, 5C-2A and 5C-2B landed
          (#879–#882, #885, #887, #888), then Waves 5C-2 and 5C-3
          (#890, #893, Batch 70): typed builders returning `Call`, with
          `Call::read` and the reader deleted, and the lift's
          `decompile/model.rs` reading typed statements instead of
          `parse_module`. Wave 5C-4 (#918, Batch 71) profiled the rest:
          `layout_free_raw_lines` is gone (one `statement_lines`
          splitter), and typing `classify`, `idents` and `plain_store` was
          measured and dropped (≤ 3.5% of samples, and it adds code while
          `Text` atoms need the text versions; it pays only together with
          a typed primitive table). Left (#890's §6): raw and padded calls
          as `Text` atoms until `Call` facts come from a typed primitive
          table, and with them the spelling reads of `classify`, `idents`
          and `plain_store`; `Opnd::of`; the text fallbacks; the
          region depth bail and the 106 unmodelled-`Inst` trees;
          `take_tree_locals` for `min_locals` objects; the `.air` test
          uses #887 lists; and the labeled-CFG lift, still text only
          (#893).
        - **Phase 2, Waves 6A–6E (language features, after Wave 5C):**
          landed in Batch 70 (#891–#911) with Waves 6F and 6G (#912–#916):
          `assert!`, automatic tree IDs (already in the compiler, now
          pinned), `Option` adapters, expression `if` and `match`
          (pinned), `mut` cursor handles, `Mutex<T>` guards and `on_drop`
          replacing `lock =`, `with lock` and `defer` (deleted, #910),
          inline `#[test]` with `sims-antics test`, compiler-enforced
          `let mut` and `call_with_temps!` replacing `f(.., temps)` and
          `temps(..)` (deleted, #916). Follow-ups are queued below.
        - **`open-pack/`:** the gameplay loops; a real door with a
          swinging leaf to replace `open-archway`; bought windows that
          style their walls (needs `.antics` to set a definition's wall
          style); and the stereo's bars overlapping at fast speed (a
          `sims-game` sound mixer fix). Batch 70 moved the pack onto
          `Mutex<()>` and `on_drop` (#901, #904) and gave all 27 objects
          inline test suites (#903, #905); the front door's record writes
          still need a `sims-vm` test lot with real rooms (#905).
      - **Parked (diminishing returns):** the remaining Build, interface
        and VM micro-parity residuals (#821's items 5, 6, 8 and 10 and
        the validator's message `0x4863ba`; the Build card across the
        gap between buttons and its whoosh after a co-op restore, #853;
        the Family Bin hover after a focus loss and in a window under
        36 px high, #858; the wall tool's untouched segments,
        multi-level portal groups and non-portal Buy groups, #682 and
        #700; Live mode's cancel-cross latch and uncatalogued icons,
        #645; and the control-panel redraw for VM routines 16, 24, 29,
        30 and 31 and deleting portraits already on disk, #653); the
        tail of `.antics` corpus chasing (the 95 inconclusive trees in
        two files, closed by #884, Batch 69; Headline indices computed in
        steps; permuted and per-branch temp staging, bound by #873,
        Batch 69; and strict-mode layout gaps); and the
        deferred emulator and tooling items (pool people's looks and
        portraits, the Sit and snack-bob captures, the oracle
        comparator). The residual lists below stay as records; they are
        not in flight.
    - **Queued from Batch 66's ADRs and PRs:** the validator's message at
      a refused Pool or Water press (`0x4863ba`, #847; parked by the
      2026-12-07 triage); `.antics` incremental lint baselines (#836,
      deferred by #850), the 95 inconclusive trees in two files (#842;
      closed by #884, Batch 69), `--prune-dead` (#842) and Wave 2B's
      leftovers (#839).
      Batch 67 closed the whole-drag commit re-check (#853) and the
      committed pre-#848 store test (#856).
    - **Queued from Batch 67's ADRs and PRs:** `.antics` Wave 3C, MIR
      cursor allocation (the moves before `Unstated` primitives and walks
      whose initializer is not adjacent, #862), and `live_equiv`'s
      API-only submodules in the verify suite (#854), both landed in
      Batch 69 (#875, whose ADR leaves the two named Wave 3C gaps open,
      and #877); #821's items 5, 6, 8 and 10, the Build card across the gap
      between buttons and its whoosh after a co-op restore (#853), and
      the hand cursor after a focus loss mid-press and in a window under
      36 px high (#858), all parked. Batch 68 closed Terrain Undo/Redo
      under the current bypass and history's fund refusals (#856's, by
      #864), #821's item 7 (#869), the Options panel's help label sounds
      (#860's, by #864), and the open pack's job record when the
      starter front door is sold before it syncs and the wall phone's
      turn in co-op Buy (#861's, by #865).
    - **Queued from Batch 68's ADRs and PRs:** `.antics` Wave 4B (runs
      whose lower words are staged on each branch, permuted runs,
      post-call result reads, Headline indices computed in steps, #866;
      `#[temp(N)] let` landed as #873, Batch 69, binding the per-branch
      and permuted words; post-call result reads and the step-wise
      Headline indices stay open); the open pack's mirror sprite and the
      stereo's looping music (#868; closed by #872 and #876, Batch 69);
      1.91's Grass
      tool filing no history while the port files a grass-only Terrain
      entry (#864, needs a decision); `sims-render`'s Water preview
      overlay level (item 17), the release that re-plans at its tile, and
      Ctrl re-read during a Pool drag (#869); and co-op picks that are
      sent but never run, which stay silent (#870).
    - **Queued from Batch 69's ADRs and PRs:** Wave 5C's Phase 1
      remainder and Phase 2's Waves 6A–6E (see the active focus);
      `.antics` post-call result reads (a per-path `#[ret]` analysis,
      #873), the fault-exit liveness narrowing that needs a proof of
      which primitives cannot fault (#873, #883), loops whose head reads
      a cursor handle, object loops, `with lock` and `defer` bodies and
      handles in indexed trees (#875), cross-module argument counts in
      module signatures (#875), library BCON constants in the checker
      (needs `LiveContext`, #886) and the 10 strict-mode trees behind
      the damaged header (#884); the follow camera's roof-off, the Roof
      tool's preview before the Roof view, the scroll alignment and the
      resize re-clamp (#878); and the open pack's real door, bought
      windows' wall style, the sold window's style-22 refund and the
      stereo's bars at fast speed (#872, #874, #876). Batch 70 landed
      Phase 2 (#891–#916) and part of Phase 1 (#890, #893), and closed
      loops whose head steps a cursor handle (a `mut` handle's step,
      #897) and `with lock` and `defer` bodies (both forms deleted,
      #910); object loops and handles in indexed trees stay open.
    - **Queued from Batch 70's ADRs and PRs:** Wave 5C's Phase 1
      remainder (see the active focus); `.antics` moves before
      `Unstated` primitives (need `prim_schema.rs` rows, #862, #897),
      `p = q;` between two cursor handles and in-region saves (#897);
      the 100 behavioral `if !(` sites in trees whose proof cuts at loop
      heads (#906, verifier work); `step_both_ways` keeping the first
      copy instead of refusing a proven pair (`sims-vm`, #898); a hook's
      own person cells and motives, raw blocks, indirect calls and
      `ObjectId` aliases in the person-runner check (#908); person words
      80–255 and scope 19 in the behavioral reads (#896); `?` on an
      `Option` with Rust's meaning, `Option`-returning inline helpers
      and `self.attr = if ..` without a scratch local (#892); the string
      shape and preset forms, void interactions returning `false` and
      string constants (#891); scripts' own relationship columns 3 and 4
      (#909); a typed call's own word at position 1 or more emitting
      `temp[k] := temp[k]`, and scratch-word demotion past the
      scratch-pointer check, `Route::to` and `PARAM_READERS` (#915);
      the lift's internal `temps` forms, which need a relift to retire
      (#916); a relift of the 354 older v78 files now refused for a
      missing `mut` (#912); and the open pack's front door test lot with
      real rooms in `sims-vm` (#905). Batch 71 closed `p = q;` (#921: it
      already builds no self-assignment) and `Option`-returning inline
      helpers with Rust's `?` inside them (#921); `?` in tree bodies and
      `self.attr = if ..` in place wait for the lift (Wave 7B). #921 found
      that dropping the last `temp[k] := temp[k]` of an in-place staging
      is unsound (it sets the scratch pointer the callee inherits), and
      #919 that scratch-word demotion past the scratch-pointer check is
      unsound in general; its narrow relaxation (primitives 6, 41, 49 and
      50) leaves #915's demotions blocked at those primitives' fault
      exits.
    - **Queued from Batch 71's ADRs and PRs:**
      - **Not to re-attempt (measured or proven unsound):** typing
        `classify`, `idents` and `plain_store` without a typed primitive
        table (#918); relaxing the scratch-pointer state `Expression`
        against `Inherited` in general (#919); dropping the last
        `temp[k] := temp[k]` of an in-place staging in `emit_temp_moves`
        (#921); Rust's `?` (returning `None`) in tree bodies before the
        lift rewrites the 140 `let x = f()?;` sites (#921: 2 behavioral
        files change); `self.attr = if ..` in place before the lift
        writes those sites (#921: 138 `__ifv` sites change); names for
        person words 28, 35, 59 and 66 and `global[31]`, which the
        engine does not give a meaning (#921); `#[ret(temp = 0)]` on
        more `temp[0]`-writing helpers in the same file (#924: 27 call
        sites, most signatures fixed); a cheaper lint mode for gate
        counts, a solved-facts memo by literal set, and skipping or
        reordering strict inherit trials (#920, #919: not the same
        answer, or slower); a finer test screen in `TestState::admits`
        and regrouped proof trials (#922: not exact, or changes results
        under a budget); and the bytes-only hook-refusal shortcut
        (#923: unsound without a new claim that every refusal after a
        hook relowering is a full-build refusal).
      - **Wave 7B (lift):** write the 140 `let x = f()?;` sites on
        `Option` trees as `let Some(x) = f() else { panic!() };`, then
        give tree bodies Rust's `?` (#921; still open after Batch 72).
        `object_version` was released from `UNPROPOSED_OBJECT_WORDS`
        and is written by the lift (Batch 72, #931, closed).
      - **Language:** `match` on an `Option` and `while let Some(v)`
        (helpers and trees), and `if !helper()` on a helper inlined in
        its loop form testing the flag instead of four nodes (#921).
      - **Compiler and verifier:** drop a Sim tree's entry save when no
        raw op may read it, or prove an `Expression`'s scratch-pointer
        state dead before the next reader overwrites it, so the 190
        remaining context-mismatch raw calls and the dead `stack_obj`
        stores can go (#924); a public mode token and a resolve of a
        parsed file in `sims-antics`, for the lint memo on files with no
        incremental base and `bcon_path_reads` (#922); `check-corpus`
        reusing its first lint in `fix_v2_inputs` (#922); the rewrite
        parse in `TestState::admits` (7.5% of behavioral lift CPU,
        #923); `ObjectDecl` shared in the loader (public API, #918,
        #923).
      - **Allocator:** a global allocator for the `sims-antics` binary
        (jemalloc cut behavioral lift instructions 16%, #920); it needs
        a dependency and license entry, a C build and an MSVC
        alternative.
    - **Queued from Batch 72's ADRs and PRs:**
      - **Not to re-attempt (measured or proven unsound):** `match` on
        an object's GUID over opcode 32 (true for a multi-tile master's
        GUID too, and faults on a missing object, #928); typed
        `generic_call(GenericRoutine::..)` staging (routines that read
        and write the temps; partial stagings, #928); names for person
        words 9, 4 and 74 (advertisement scales and a mixed bit field,
        #927); new `i16` names for the raw arithmetic and bit-test sites
        of object `data[1]` (`facing`) and person `[65]` (`gender_kind`),
        whose strict enums refuse them by design (#927); names for dead
        operand bytes (Find Location's local without flag bit 0, written
        since Batch 74 as the unnamed `.pad(1, v)`, #945, #950; Create
        Object's `0xff` filler, Animate Sim's event local without flag
        0x20 (an Animate `.pad()` was tried and dropped in Batch 75, #957:
        it changes the tree's argument count), `param[0]` in trees with no
        parameters, #927); value forms
        of `std::rel`'s `try_*` helpers (not zero-scratch, names taken,
        #927), `Anim::..().play(&mut x)` (an event sink, #927),
        `SetToNext` `while let` / `if let` (the cursor state stays, #927;
        the one-step find landed as `..first()`, Batch 73, #939) and
        `Rel` reads assigned to other places (#927); moves for later
        `&&` / `||` operands and `while` conditions, and a first-operand
        rule for one site (#930); eliding `f(x)`'s self-store of a
        forwarded `#[temp(k)]` (changes bytes; `call_with_temps!` is the
        store-free spelling, #930); per-tree `Rel` `copy_staging` (the
        33-site gain is unsound in kept-layout objects, and the sound
        gate reaches no `Rel` site, #933); lift-side `#[stack_obj]`
        call-site arguments and `call_with_temps!` removal as lift
        spellings (header changes, #931); a larger unpin bisection
        budget, fusing `separate_let_init` growth in the unpin and
        dead-local passes, live-range splitting (a top-of-function local
        used in two regions; #947's behavioral `live_ranges` pass, Batch
        74, splits only a draw or place read the next statement reads
        first), and chasing `#[temp(k)]` declarations that only look far
        from their uses (#929).
      - **Compiler + standard library + lift:** give the `std` `extern`
        declarations that read the caller's cursor a `#[stack_obj]`
        parameter, with the lift writing the new arity in the same change
        (#928, #930, #931: 4,413 cursor-passing call sites, and the 567
        behavioral condition-position stores, wait on it); then the lift
        writes 7C-1's spelling in the §4.1 positions (#930).
      - **Compiler + lift:** `call_with_temps!` removal needs the callees'
        frames and arguments changed, and every caller's call mode with
        them (5,588 behavioral sites, 823 for the top callee; the staged
        inputs are dead on entry in every sampled callee, #931).
      - **Compiler:** reader-side precision for frame residue (which tree
        formats which string, and a definite-assignment pass for
        kept-layout trees) before `copy_staging` can be per tree;
        `#[temp(k)]` and parameter targets of `get()` (135 behavioral
        sites), `.on(o)` value forms (34) and the 3 value-`if` sites in
        the 11 copy-staged objects (#933); a store-free forward of an
        `Option` tree (#930); a more precise §4.2 check (a summary of
        which trees read their cursor on entry, and of calls whose
        arguments always run, #933); restores placed inside a step
        instead of refused (changes bytes of sources that build today,
        #933); one walk per statement in `mentions` / `reads_handle`,
        which still walk a `let`'s diverging blocks twice on deep nested
        `if` chains (#933); `SetToNext::..().first()` for the one-step
        `if let` (Batch 73, #939, written by the lift in #941, closed),
        and a zero-scratch `let Some(x) = h() else { .. }` on
        an `Option` helper (#927).
      - **Lint:** resolve imports in `params_in_unresolved_source`, so the
        lint's cursor rules see an imported fn's slot (#930).
      - **Lift:** the 12 behavioral `let x = if` sites that build other
        bytes in both forms, and bare nested arms (#926); the pins the
        checker refuses (verifier limits: `$Local` tokens, frame moves,
        #929).
    - **Queued from Batch 73's ADRs and PRs:**
      - **Not to re-attempt (measured, unsound or not Rust-like):** a
        `V2Stmt::IfLetChain` node or a flag local for a chain's shared
        `else`, `||` between `let` chain links, `try_lock` guards as
        links, and divergence through every labelled block (#935);
        moving Random Number and Get Direction To out of
        `READ_ONLY_PRIMITIVES` (#935); strict identical-arm joins (one
        branch written once never builds the same bytes, #936);
        `Option<Object>` locals (no `None` object word, and every read or
        step would need an unwrap, #939) and `while let Some(o) =
        ..first()` (a walk is `for o in SetToNext::..`, #939);
        interpolating on every read in the MP3 cursor, a separate
        cross-patch decoded cache and cloning `Pcm` out of the cache
        (#938).
      - **Engine:** the `sound` thread's `NAP` (5 ms) polling while the
        output ring is full (Batch 74, #949, closed: it now waits on its
        input channel until the ring plays down to `LOW_WATER`, 152–158
        → 37–40 wakes a second; `NAP` is left only for the start-up
        first-fill wait, and the device callback is unchanged). A
        shared, decode-once frame store for several songs at once
        (#938's stress tradeoff; it costs the memory bound or a lock on
        the mix path); the
        per-packet `SampleBuffer` of the mode-music and radio players
        (`music.rs`, #938); and the 3 MB whole-canvas upload each Metal
        frame, since the live lot reports no damage rectangles at
        Normal speed (#937).
      - **Lift:** the `let mut obj: Object = 0;` handles left (376
        behavioral and 364 strict, plus 4 `let obj: Object = 0;`) and raw
        `stack_obj = 0;` resets (676 / 753) as of v101-7g2: searches
        whose object is read after the `if` or in its `else`,
        `!S.step(&mut obj) || ..` tests, a call or field read between
        reset and step, and a step that is not the first operand
        (#941); `#[stack_obj]` at the 74 behavioral sites the proof
        refuses and every strict handle site (an attribute-free strict
        spelling needs the front end to infer the destination, #941);
        the needless `mut` of a `#[stack_obj] mut obj: Object` parameter
        whose only writes were a reset and a step (`needless_mut` settles
        `let`s only, #941); `narrow_contexts` reading a statement
        `#[stack_obj]`'s `stack_obj` as a use of the object (#941; Batch
        74, #944, closed: an attribute name is skipped, except in a tree
        taking the cursor as a `#[stack_obj]` parameter, where 7G-2's
        gate stays); nests in loops lowered through a `__cond` temp
        (#943, Batch 74, lowers mixed trees as jumps; a flat `||` whose
        arm leaves a loop still keeps `__cond`), joins over 100
        characters, shapes inside raw blocks and `#[stack_obj]` loops,
        and an `else if` inside a written chain with an `else` (#936);
        the folds the compiler refuses to lower in place, a single-use
        binding used past the very next statement, and commutes of
        non-constant initializations (#940).
      - **Compiler and lint:** `while` `let` chains (#935; the corpus
        needs none); a chain whose arms both leave and whose `else`
        declares keeps a label `unused_label` reports (#935); other
        read-only builder chains, each needing `sims-vm` to show its
        primitive leaves the runner as it was (#935; only `SetToNext`
        audited); a byte-verified lint proposal of `first()` for a
        written reset and step (#939; the lift writes them since #941).
    - **Queued from Batch 74's ADRs and PRs:**
      - **Not to re-attempt (measured, unsound or not worth it):** a
        HUD cache keyed by visual state and an 8-pixel run blit in
        `Frame::draw` during pans (at most 0.37 ms, and the blit's
        0.03–0.06 ms is within run-to-run spread, #949); a `has_callback`
        name for scope 35, a new Find Location mode name,
        `CreateObject::pad` for the malformed mode-255 operand, new
        `animate` / `op 0x2c` / dynamic-sprite spellings, names for
        person words 19, 28, 35, 59, 66, 75 and 76, and in-place
        `sprite_flags` reads at a variable index, in arithmetic or in
        stores (#945); a `Rel` call as no clobber of other registers (4
        sites) and naming a statement-form `try_get` followed by a read
        (unsound, #948); De Morgan or `!(a && b)` in a common-tail
        inversion, and inversions in the early hoists (#944); a `temp_binding`
        over an `if` that stores the register only on its branches (#947).
      - **Compiler:** a flat `||` whose arm leaves a loop and a flat
        `while a && b` still lower through `__cond` / `__wcond` (moving
        them changes existing bytes), as do `return <tree>;`, helper
        return edges, constant operands, trees whose arms may see a
        flipped last result and every tree of an object that may read
        global 34; `stmts_ignore_last_result` reads one statement and
        calls `return` loud, so it refuses some trees the verifier
        proves (#943). A `&mut` binding passed to an inline helper that
        writes the register (#948; Batch 75, #953, closed: `&mut name`
        passed to a helper or tree is refused, and `inc_lt` / `dec_gt`
        and the place built-ins keep the borrow only while the file
        cannot rebind them).
      - **Lift and lint:** drop 7H-3's exclusion of a branch that tests
        the register, and its comment in `temp_binding.rs` (#948 accepts
        the joined `try(&mut value) && value > 80`; Batch 75, #952,
        closed); name a register over a range spanning several stores
        (46 + 28 of the 403 unnamed behavioral stores, #948; #952 now
        tries later writers and names in disjoint scopes, and #953's
        false-edge rule let #955's relift name the false-edge reads); the
        cursor and pattern work behind the
        raw `set_to_next` (93), `create_object` (28), `flag_test` (46),
        `push_interaction` and `animate` blocks, mostly a per-loop
        restore unit in the ladder for tree-level drops (#950); the 12
        behavioral files #950's `RemoveObject` fix moved to the
        Sim-method form (keeping the inherit form needs the ladder's
        context order changed, #950); the one tree's 49 sprite-index
        bindings that also hold a random roll (#950); declaring the Sim
        in the two interaction trees with `away_badge` sites (#945,
        #950).
      - **Engine:** a highlight-only repaint whose diff gives up past
        2,048 edits is exact but slow, and many first draws in hover pans
        still miss on the moving cutaway mask and the running clock
        (#949; Batch 75, #954, patches a cutaway change under a scroll,
        and frames whose objects the clock moved still miss); up to four
        Tier-2 surfaces (about 15 MB each at
        1728×1117) if memory pressure shows at large windows (#946).
        `LOW_WATER` trades about 20 ms of the ring's lowest level for
        three quarters fewer wakes; an underrun report (very large
        device chunks, a stall over about 150 ms) would reopen it (#949).
    - **Queued from Batch 75's ADRs and PRs:**
      - **Not to re-attempt (measured, unsound or not worth it):**
        `InventoryFlags`, `DialogFlags` and `SoundFlags` bitflags, and
        `OBJECT_DATA_WORDS` on `&Actor` (already supported, #953);
        `expr?; true` as `expr` (`?` takes the error exit) and strict
        labelled blocks whose negation adds a `!` (#955); a mid-body
        spawn statement as `let _ =` (#956); an Animate `.pad()` for the
        raw Animates without flag `0x20`, `for` forms of `.after(o)` /
        `.from_cursor()` walks and of negated empty searches, and names
        for the raw `0x0002` odd-scope and `0x0012` ABI blocks (#957);
        skipping the Tier-1 snapshot on a pan miss, fewer band threads
        for small repaints, presenter ring textures, not waiting, and a
        cap on panning (`RedrawPacer` has no bug, #954);
        `scoped_threadpool`, a serial threshold for small strips and a
        cached band count (#958).
      - **Compiler:** `x = if c { a } else { b };` storing each arm in
        place instead of through a scratch local (3 of 112 sample sites
        build the same bytes today), and a cast form so a `let` + `op=`
        fold can take an enum operand (#955); a `#[temp(k)]` binding
        inside the range of another of the same register ("bound
        again", 4 sites by #952's count, 5 in #956's census); an
        event-sink Animate form that keeps the tree's declared argument
        count, for the 14 raw Animates per mode without flag `0x20`
        (#957); false-edge reads in `while` loops (#953).
      - **Lift and lint:** the trees whose raw Animates the floor gate
        keeps raw (a floor that weighs a raw block's content is the
        coordinator's call), the other structural raw blocks, the
        `unsafe { stack_obj = .. }` cursor stores (the `self.id` cluster
        is call-argument ABI) and the `let obj: Object = unsafe {
        stack_obj };` reads after a call that moved the cursor (needs the
        callee's cursor effect in the library signatures), and the 12
        unflagged walks (#959); 164 behavioral and 29 strict
        `redundant_else` sites that build other bytes flattened, and a
        per-tree behavioral proof of `!c` for `if c { return false; }
        true` (not tried, #955); stores tested in an `} else if` header
        (3 sites, #952).
      - **Engine:** pan frames whose objects the clock moved still miss
        (1–17% of pan frames; scroll with the old objects, then patch,
        #954); the 0.5 ms Metal upload a frame (zero-copy needs a
        page-aligned canvas and `unsafe` outside `metal.rs`, #954); a
        faster `Pass::People` rasterizer (0.25–0.3 ms a frame at high
        bit-exact risk) and the boot time outside `sims-render` /
        `sims-game` (`sims-vm` library load, string tables, archive scans,
        `enter_lot`, #958).
    - **Track 8 — `.antics` Milestone 4, purity pass** (landed, Batch 54,
      #671): the `direct_temp_access` and `raw_stack_obj` lints, the
      `std::rel` `try_*` reads and foreign-handle `std::sim` predicates.
      `is_child_native` and `is_adult_native` match the VM's own
      classification (an age-0 Sim is an adult), closing #663's P2;
      `is_child` keeps its `< 18` test. Temp draws are behavioral-lifter
      `prefer_std_rng` candidates only: the standalone lint does not report
      them, and v47 accepted none.
    - **Final core-engine modularization waves** (landed, Batch 54, #666,
      #667, #668): #684 and #698 then took `sims-ui`'s `thumbnail.rs` from
      1,557 to 2,692 lines, and #702 split it (Batch 56). #708 then took
      `sims-ui`'s `shop.rs` from 1,906 to 2,136 lines, and #722 split it
      (Batch 57). With that the workspace modularization is complete: the
      one file of 2,000 lines or more is `expand.rs`, a single function
      (see the next item).
    - **`sims-antics` modularization** (complete, Batches 54–55):
      `decompile.rs` (#675), `verify` (#676), the test runner and tests
      (#679), and the binary, `structure_lift`, `parser` and `lower` (#680)
      in Batch 54; the `v2` integration tests (#693), `v2/lint.rs` (#695),
      the five largest `v2/lower` files (#696), and `v2/parser.rs` and
      `v2/zero_temp.rs` (#697) in Batch 55. `v2/lower/object/expand.rs`
      (2,336 lines) stays over 2,000: it holds the one function
      `lower_object_with`, and splitting it is a code change with its own
      review.
    - **Live mode residuals (#645; parked by the 2026-12-07 triage):**
      Batch 54 closed Tab, Escape, Space
      and Shift (#669), pinned the tree-ID and primitive-ID check closures
      (#638, #672), parsed `TTAB` versions 0–6 and marked the legacy
      audit's closed entries (#672), and verified the sprite pick bounds
      (#670). Batch 60 closed the queued and error sounds (#765: the
      queue's L2 and L3, the refused pick's L4 at most once in 400 ms, and
      the pie's own L5) and the pie's held-key repeats (#783: a repeat of
      Tab, Space or Escape acts as a press; Z and F11 with a pie open were
      already swallowed, as #727 found, and are now tested). Still open:
      co-op picks' L2 and L4 (#765; closed by #870, Batch 68: the player
      who picked hears them when the batch runs the pick, or L4 at once
      when it cannot be sent); the cancel-cross latch;
      uncatalogued icons; the visitor held-family P2 (needs `game +0x10`);
      the sparse-registry P3; and the person/door class-cast equivalence.
      The two 20261115 route ADRs stay as dated records.
    - **VM parity residuals (#653; parked by the 2026-12-07 triage):**
      #673 closed build-over-door removal
      (`0x496050`), the refund arithmetic, one portal sale per segment, the
      deletion of the portraits the port writes, the `Cells` names and the
      view-centre coverage, and moved valuation before the pick-up
      callback. #682 then found that the wall tool's sale runs no
      `USER_PICKUP` (`0x4970ee`), and the port no longer runs it. Still
      open on `main`: the control-panel redraw for routines 16, 24, 29, 30
      and 31; and deleting portraits already on disk. Routines 13, 24, 29,
      30 and 31 and UI Effect name handling were verified from disassembly
      and synthetic fixtures, with no capture comparison.
    - **Wall tool residuals (#682; parked by the 2026-12-07 triage):**
      #700 gave the plan the definitions
      (`0x463564`), so the preview, the price and co-op agree with the
      commit, and tested Snap's portal test and a co-op build-over sale.
      Still open: the commit neither re-checks existing segments the plan
      left alone (`0x496cd6`) nor looks for a portal placed on them since
      the plan; multi-level portal groups' history cells; Buy Mode's
      per-tile test of non-portal groups; Redo of a record left off the
      lot; and mixed plans.
    - **1.91 sweep residuals (Batches 56–59):** the `unverified` sweep
      itself is complete (#723), and so is the rustdoc sweep (#726), which
      CI now enforces (#729).
      - `sims-vm`:
        - Kept because they would move the strict pins: the motive read's
          rounding (`0x453d88`) and new objects' footprints (`0x431aaf`)
          (#711).
        - The pop hook at a synchronous run's normal end and marks in the
          frame count (#711).
        - The day's `FAMh` record, a room's kept rectangles and when the
          motive curves are read (#717).
        - ~~`Interpreter::read_types`' doc (#718; #723 left its F3
          untouched)~~ (Batch 60, #777, closed: the doc is current, and
          the house and family readers call `ObjectTypes::parse_chunk`).
        - #723's kept rows: the tick budget; the modal pie with a message
          waiting; the idle backlog's batching; trig precision; the body's
          flag-8 path; the pose's bones and +0x109; the climb's word 14
          write; the head slot's person or graphic-less object; a removed
          person's last reset; binding when the skeleton lookup fails.
          (#733 closed the scale matrix's readers on the draw side.)
        - The `SLOT` conversions (#721) are closed by #731. Still open:
          snapshots written before #731 keep `slot_flags` made from
          stored entries, and a route in progress keeps its copy; no live
          capture checks a route through a converted entry.
        - #736/#740: a null record 2 (`0x446d6c`; the port returns early
          where 1.91 reads through null), and no install lot reaches the
          star's new branches. Under the bypass flag `0x6e4ad4` (#740),
          the reserved guard stays refused, where 1.91 would allow it.
          The occupied delete is closed (Batch 63, #808): `CanDelete`
          takes `0x43544c`'s early return and the Hand Tool's sale keeps
          its slot tree for Undo and Redo. Still open from #808: an Undo
          object registry, Move's whole-or-nothing slot-tree restore, and
          the Build tools' own `CanDelete` copy and lock test under the
          bypass (closed by #821 and Wave 21, #823, Batch 65). Still open
          from #811 (Batch 64): mixed portal groups
          (`is_portal_group` reads the master's type; no installed group
          is mixed) and a co-op purchase from Build Mode (`BuyObject`
          needs Buy Mode; #816 refuses it on the client). The co-op
          `move_objects` mask beyond `buy_sell` is closed (#821, Batch
          65).
        - #733's hooks with `sims-sim`: the head's measurement by the
          skin's scaled matrix (`0x5904d2` → `0x59638f`; word 42) is
          closed (Batch 60, #756), and so is the body scale as runtime
          state (Batch 61, #792: `World::body_scales`, sampled at the
          person tick `0x45cc8c`, carried by in-process snapshots and
          co-op, not saved, as in 1.91). A `sims-game` save slot's and
          F9's restore drop the payload's scales on purpose (Batch 63,
          #806: 1.91's load starts every body node at the identity,
          `0x5a0646`). Still open: the person tick's precision is
          unmeasured.
        - #747: an index past every list, and a GUID registered more
          than once. `0x487241`'s door and window offsets are always 0
          (Batch 61, #790, #791), and `sims-game` drops the grab offset on
          a zoom, a rotation and a far refused release (#796). The
          door/window drag (`+0x79`): the sale is ported in `sims-vm`
          (#797, `Lot::buy_sell_wall_object`) and wired by `sims-game`
          on the release (Batch 62, #802; bit 4 has no reader). #751: the scenario pins that list the floor marker as
          unported (`scenario3.rs:235`, `scenario3b.rs:207`, `:223`) wait
          for `sims-game`'s press hook (which #840 wired, Batch 66; the
          pins still say unported); the debug menus.
      - `sims-formats`: Batch 60 (#764) closed byte-swapped type tables
        (#718's F3), bone parents linked as they are added (F5), and
        `SLOT`'s stored units and parser defaults (`Slot::proximity`'s
        docs give the stored units; the defaults are kept as documented,
        since `sims-vm`'s `as_loaded` overwrites them). Still open:
        version-0 type tables (F2) and the refusals that need the catalog
        (F4). #732 reads `SLOT` versions 0 to 3; it keeps refusing
        non-finite geometry, versions past 10 and short chunks as
        documented boundaries.
      - `sims-antics`: ~~`lift_slot` and `encode_slot` stop at version 4~~
        (closed by #746, which lifts and encodes versions 0 to 3). Later
        (#752): raw numeric calls to a pack's own global library, and lint
        sets across invocations.
      - `sims-content` (#725): the parser's refusal of an ID with two
        stored GUIDs; `House::load`'s first `objt` against the import's
        `objt` #0; F7's other gaps. #739: `0x5c2f41`'s callers outside
        the crate, an empty avatar list, when the texture cache reads a
        new entry, the two open branches of `0x5c22f0`, a listed but
        unreadable numbered twin, the ID-only path of `0x5c1f62`, and
        `Animations::load`'s dedup by file name, which does not know
        numbered `.bcf` names (#748 closed the `;` split and the one-rank
        clip refusal). #748: `import_wardrobe`'s download providers
        ignore the object cache; `GameData/Global` is scanned for
        definitions; `<name>.iff.iff`; a folder on both library lists;
        equal-rank ties in the index pass and among samples; `Assets` does
        not split at `;`; `sims-vm`'s `splice_character_catalog` bypassed
        the cache (Batch 61, #794: `Catalog::splice` gives the whole
        build's result; Batch 62, #801: `VmInstallCache` now splices
        through it). `0x43ba52`'s OBJD word-16 filter is closed (Batch 60,
        #769: `Catalog::passes_over` and the character splice drop such a
        definition). #785 (Batch 60) closed the cache names and providers,
        the `GameData/Global` definitions, the numbered `.bcf` listing and
        the `;` split in `Assets`; #794 (Batch 61) reads a numbered twin at
        the numbered entry's place and a download under a released key; a
        folder on both library lists, the equal-rank ties, two downloads
        of one released key stay open (#801 closed `sims-vm`'s
        adoption of `Catalog::splice`; Batch 63, #806, wired lot entry's
        `load_lot_assets` through it when the supplied base index is the
        cache's own, and left the install load, the uncached opens and
        the shell's faces on the whole build on purpose).
      - `sims-ui`: Batch 60 closed the latched press of the personality
        rows and house labels and language 0x13's list move (#708's, by
        #766), measuring the pet dialog at open (#716's, by #766 with the
        host call from #774), `JobLayout::for_language` (#721's, by #766)
        and `Overhead::of`'s third style for −20000 to −10001 (#751's, by
        #757). Still open: the 150-high tall strip that the tall job
        tables need (the port's strip is 100 high, so they stay inert),
        and the career gadget's third title line (#766). #750: rendered
        faces for a person with no `BMP_` 2002 or `rel` subject with no
        2003 (a host can put one into `Faces`), the exact linked
        definition, a view with an odd zoom field, and a made character's
        own file. The sell popup's graphic (`0x50cd37`) is ported on the
        `sims-ui` side (#778) and read by `sims-game`'s sell popups
        (#787). #793 (Batch 61) draws a 45×45 atlas cell 1:1 in the phone
        book (`0x522a5b`) and the family bin's member buttons (`0x5435ab`,
        with the hover cell); `sims-game` passes the cells (Batch 62, #802),
        leaving the hand cursor over a member (`0x542cbc`; closed by
        #858, Batch 67). Batch 63
        (#807) closed #802's Family Bin resize residual, the personality
        balloon's picture (portrait atlas cell 0, `0x4e92a8`) and the
        Options help balloon's wrap and height (the shared `0x50fc30`
        layout). #807's four optional `sims-game` hooks (re-hover after a
        screen switch, the new `clear_hover` methods from the shell's
        leave, the bar's press cleared when the co-op lobby opens,
        `FamilyBin::relayout` on a resize) are closed by Wave 19 (#813,
        Batch 64). Still open from #807: other controls lighting while a
        press is held elsewhere (the neighborhood bar's own hover capture
        is closed by #860, Batch 67).
      - `sims-game`: Batch 60's Wave 13 (#783) closed the ground point's
        tile search (`0x4a955d`, #707), `q`, `s` and `v` (#716; `t`, a
        frame-rate label, is not ported, and signal 0xe4's gate already
        matched), Z and F11 with a pie open (`0x40760d(0xd8, 0)`) and the
        pie's held-key repeats (#727), and the lot view's one-event reset
        on entering a balloon (#749). Still open from #727: signal 0xe4's
        handlers checked only for a direct button click. #741's
        balloon hover, dialog and catalog right presses and `sims-viewer`
        exemption are closed by #745 (the port's portraits and dismiss box
        are always enabled, as 1.91 leaves them). #745/#749: the dialog
        keys before the first draw (#783 answers a modal simulation
        dialog's key 200 ms after the press, but draws neither the pressed
        look nor a draw gate, and non-modal dialogs and text fields still
        answer at once). #749: co-op build-list arming (needs a
        `sims-vm` decision and perhaps a `PROTOCOL_VERSION` bump; since
        #816, Batch 64, co-op refuses a Build list object as it is chosen
        and sends nothing). #751: the Go Here press hook (and a
        protocol message for recordings and co-op; #784 found it still
        has no caller; #840, Batch 66, wired it offline as
        `Game::press_floor`, and a co-op press still does nothing). #753:
        the relationship-icon hook (slot-2 dirty
        event, slot → file → build, `sims-vm`'s temporary person and its
        random draws, the `BMP_` 2003 file write, 5-5-5 displays); #774
        deferred it. #754's tutorial marker's 167 ms cell and 1 px
        placement (#757) and its kept phase and anchor rect (#774) are
        closed. #755's interface sound batches are ported (batch 1 by
        #758, 2 and 3 by #765, 4 to 6 by #770). Batch 67 closed #765's
        Build catalog popup sound and the popup from the hover (#853)
        and its help triggers, inventory items and volume sliders (#860);
        Batch 68 closed the Options help labels (#864) and co-op picks'
        L2 and L4 (#870).
        Still open: Raise/Lower auto-repeat, the object tool's double error,
        co-op build edits and sounds played at submission, and Escape out
        of several windows (#770); #796 (Batch 61) closed the Wall, Pool
        and Water presses and Escape out of Bulldoze and Rezone; #802
        (Batch 62) closed the Wall press's edge and lock refusals and a Pool
        or Water press off the inner edge or refused by its build check
        starting a drag (left: the Pool and Water removal checks
        `0x48fe8b`/`0x498127`, so a refused removal press still starts a
        drag; #821 and #823, Batch 65, refuse its plan, and #847, Batch 66,
        refuses it at the press, silently, as 1.91 does). The upper floor's
        support refusals are closed: `sims-vm`
        answers them as `Lot::wall_press` (Batch 63, #808), and Wave 19
        (#813, Batch 64) asks it from `press_build` and plays the
        Shift+Control press sound (`0x48b1a4`); Wave 20 (#816) rounds the
        Wall tool's corner in the view (`0x48b717`, #811). #776 moved the destination
        picker's clicks to the press; #796 made its Enter and Escape
        silent; #806 (Batch 63) clicks at the press on every lot and made
        the map's browse-mode Escape do nothing. #806 traced the release
        past message `0x10`: a residential main-map lot opens UIText
        `STR# 260`'s message box over the open picker, and the kind 13
        picker's lots 90 to 92 open it with `STR# 261`. Wave 19 (#813,
        Batch 64) ports that message box: silent, drawn above the picker
        and taking its input first. Still open from #813: the OK
        button's press sound on a map, the box's position (both need a
        capture), and a main-map lot of another zoning (untested). #787:
        the co-op build ID does not cover `sims-game`, so builds from
        either side of its zoom-global change can join with different
        worlds (a `sims-net` fix), and the queue tooltips are kept but not
        drawn (no generic window tooltip yet). #783:
        an Escape repeat with no pie open, a Space repeat while a co-op
        re-press is pending, and Raise and Lower terrain (not ported).
      - The ratchet (#705): the redraw-region history (log `[view+0x88]`
        with each capture and model the back buffer), the pointed object
        recorded with each capture, and recorded frames for the 08:16 and
        `near-r2-0805` scenes.
      - `sims-render` / `sims-people` / `sims-core` (#710): `Ext::atan2`
        and the unrounded 64-bit uses, and `Depth::point` above level 1
        for the build preview. (#725 closed `split_light`'s parity rule.)
        #735: the scene's terrain highlight caller hook (the scene builds
        `Grass::with_detail`; wiring the build tools' flags needs a scene
        input and a `GrassKey` field), no ratchet scene of the `Blue`
        rim, and outer tiles' stale corners. #733: the censor's depth
        position, a scaled person's screen bounds and `+0x109`, a scaled
        body's normals and low-bit rounding, and readers of the skin's
        `+0x1c` and a node's `+0x68` outside the node's code. #738: bones
        held across poses (`sims-people`) are ported by #797 (Batch 61)
        behind `People::set_hold_bones`, off by default; `sims-game` turns
        it on in the window and poses the pie's and speech balloon's
        portraits without moving held bones (Batch 62, #802). Still open:
        re-pinning the ratchet with holding on, posing every update
        between scenes; and #797's residuals: the initial walk pose,
        loads restarting at rest, superset skins, and one sample per
        animator state. `sims_sim::animator::Layer`'s
        claim and policy fields (`+0x58`, `+0x78`, `+0x7c`) need nothing:
        the fade branches of `0x592878`/`0x586c9f` they waited on never run
        in 1.91, since byte `0x6f6bd0` is never written (Batch 60, #784).
        #781: the render half of the full-body still `0x592e07` (camera,
        pose, lights, draw) and the family web export's pictures
        (`html_export` draws none, so nothing calls `finish_full_body`;
        #796 records that wiring it also needs a JPEG writer). #784's S4
        (`0x585555`) is closed by #791 (Batch 61): only a forced reload
        rebuilds a graphic, and a bob keeps its own mesh detail; a taking
        off and placing with no draw between them is missed. S2
        (`0x4cea33`) is closed: `sims-render` by #786, the `sims-game`
        feed by #790.
        #743: the blend arithmetic (now known to run at single precision,
        #753; `0x5a8260`'s kernels or the steps after skinning are next),
        the install's non-unit normals, `0x58a178`'s two early exits, and
        the strict loader's built-in names. #753: smooth zoom and high-DPI
        are designed, not built.
      - `sims-audio` (#703): a patch queued on a preloaded voice. The
        downloads' module order is closed (Batch 60: #761 ports it, #774
        wires the host). #761: `test1`–`test4` and the other opcodes no
        install program uses still fault; MP3 pitch needs a run-time
        capture. `sims-sim` (#703): `BoundSlot` provenance, which needs a
        `Saved` format bump. `sims-sim` (#742): nothing calls
        `World::generate_grass` until the resize `0x4778fc` is ported,
        with its shrink path `0x477940..0x477c03`; #784 read that path
        and records the resize as its open rule S1 (owner `sims-sim`,
        caller `sims-vm`). Closed by #792 (Batch 61):
        `World::resize_architecture` regrows the lawn with seed 0 and
        `Interpreter::resize` resizes a lot with arrays. Still open: sizes
        over 64, the arrays the port does not model, a shrink across a
        wall (refused), event `0x105`, and a resize with objects on the
        lot.
    - **Interactive tick residual (#599, #614):** Batch 48 (#614) closed
      the `World` deep-copy and small-buffer allocation overhead (`World`
      clone `< 0.7 µs`); remaining interactive vs. headless gap is
      per-object rollback bookkeeping and the 1.6 ms base-index copy on
      cached entries with character files.
  - **Travel follow-ups:**
    - The strand when a marker's Find Location places nobody (#464); the
      original most likely strands too.
    - The original caches clothing lists (`0x6e4890`), keyed by skin tone
      and `child*2 + (gender != 0)`, so a pet shares a slot with a
      light-skinned adult woman. The cache appears to last for the
      process, across lots (#519's correction to #514). The port builds
      each wearer's own list, which matches only when the list is built
      from scratch. A port of the cache would have to outlive a lot.
    - From #519:
      - `0x428687` deletes neighborhood characters that no family lists
        and whose words 61 and 67 are both 0 — **ported in Batch 50 (#622)**
        inside the residential lot save's single checked commit (fenced
        against co-op hosts and staged saves);
      - saving a live community lot gives its funds to the selected Sim's
        family natively (`0x4f26cf`, full selector `[sim + 0x50]` = global
        32 == 0 traced in Batch 50, #625; intentionally not ported because
        direct trip saves are refused and the trip merge fences the
        budget);
      - a trip on led by a Sim of no family arrives alone with family 0
        natively (`0x4f1c87`); the port refuses it;
      - the open's portraits (`0x4e8c5d`);
      - a return or a trip on writes the visit's outfit rows over rows
        that another writer changed during the trip;
      - with another writer beside a trip, a member whose record named no
        family at the departure stays listed in a family it left on the
        visited lot.
    - From #523, #529 and #539:
      - a tail held by a frame outside the asking one does not count, and
        that return still emulates (#529);
      - the return to an empty family follows the disassembly; no native
        capture shows it (#539);
      - family 0's funds are not in `Saved`, so a lot restored from its
        bytes alone loses a cleared value never written to the
        neighborhood (#539; Batch 34, #559, tested the vacated lot's
        drop of a pending request);
      - a person's animator refresh on leaving the lot (`0x58da12`) is
        unported; a visitor leaving lot 22 after a trip on reaches it
        (#539);
      - the web page export's family flag bit 3 is not set on export
        (nothing in the simulation reads the bit; Batch 49, #618, ported
        `Export HTML` (`opt+5`) in `crates/sims-game/src/html_export.rs`)
        (#539);
      - the visit's reset still uses its first port, not the raw
        `0x431be1` form.
      (Batch 31, #546, closed the `GROWN` registration flag, `0x44010d`.)
  - **Outfit rows:** written at the edit in `sims-vm` (#519) and committed
    by `sims-game` after each tick (#529). A Save Manager recovery or an
    in-place restore still persists them at save time. Legacy rows in
    other saved lots can still shadow a newer character file until those
    lots are saved once (the one-time migration).
  - **Scenario 1 follow-ups (#523–#529):**
    - Through seg1s update 408, the full-state comparison still differs
      in: global 18 at updates 28 to 31 (host timing, which no state
      records); motive 13 at update 1 for three people (the u1 room
      score); and person 29's word 45 from update 380 (a head countdown,
      not traced).
    - Walkers' walk-cycle frames on lot 96 differ from the original's
      (likely real-time animation phase between updates).
    - Ratchet (#528, #538): the grass dither rows 304–326 and `+0x188`.
      #538 wired the pointer, moving and tint APIs into the game. Still
      not covered: the bit-3 (0.8) light for objects with no
      interactions, the Control-hover mark of the door/window drag (#747/#749;
      ported by #802 in Batch 62 as the pointer's bit 0, since bit 4 has
      no reader, but no scene records it), co-op
      previews, and persons in Buy
      mode. Checking them in a ratchet scene needs a recording that notes
      the pointer, and checking the tints' pixels needs a capture with
      person words 68, 74 or 84 set.
    - The need bars' trend arrows on legs without recorded frames (#537,
      #574): #574 ported the interface clock and recorded-frame replay
      for legs with recorded frames, but lot 96 and the home leg after
      the portal have no frame schedules in their captures, so they run
      no interface passes (62, 18 and 62 pixels on the lot 96 frames, 45
      on the return-home frame; the default schedule would gain up to
      +0.04 panel on lot 96 but lose 0.03 on the home scene, where the
      Help System question was answered in real time).
    - Community visits (#537): the Build rectangle keeps five corner
      pixels different on the last community frame. (Batch 32, #553,
      gates the keyboard mode shortcuts.) `+0x64` is computed from a
      vector at `[[[0x6e48bc]]+0x14]+0x38` that is not identified. The
      port uses the zoning and money rule, which matches every capture
      so far.
  - **Scenario 2 and 4 follow-ups (#546, #547, #549):**
    - The global stream: the original's interface draws from it at
      frames, and the port does not model that. On lot 21 this happens at
      zoom 1, every 30 ticks. On lot 26 the wardrobe preview takes 31 and
      then 29 draws. On the home lot at night there are 53 moves, 5,940 of
      them in the help window's frame. Nothing on the lot reads the
      stream there.
    - Global 12 (the hovered object) is not modelled. Global 2 (the
      camera zoom) is written by `sims-vm`'s `Lot::set_zoom_global`
      (Batch 60, #781), called by `sims-game` on every zoom change,
      house opening and restore (#787).
    - The pet picker's preview presumably builds a skeleton the way the
      wardrobe's does, but no recording opens it. A custom title table
      missing from a picker's install would put the port one draw ahead.
      A reread loads skeletons only, not lazy appearance catalogs.
    - The father's animator refresh at seg4a u2693 (`0x58da12`) is
      replayed through `Lot::refresh_animator`. Its cause, most likely a
      presentation effect, is not ported.
    - One object word that the checks set clears in the original between
      seg4a u11500 and u12000, with no input that explains it. It is
      probably a presentation-timed listing (`0x48c834`).
    - The animator refresh after a marker is put in a person's head
      (`0x4477ae` and others) changes no recording. Porting it would move
      the strict `OLD_TOWN_69` and `IMPORTED_69` pins, so it waits for a
      recording that tells the two apart.
    - Ratchet (#547, #551, #553, #568):
      - the lawn's dither parity at near zoom (#568): the original clips
        each grass column to the port rectangle (`0x49dacd`), which
        depends on its redraw history; clipping to fixed 128-row strips
        lowered twelve earlier scenes, so a model of which strip last drew
        each tile is needed (#705 traced `pet-dog-near-1` and
        `pet-dog-near-3`'s surface loss to it: 99.99 % with the two bands
        left out);
      - the money box over a person (#570): the port draws every box
        over the lot, where the original's can be covered by an object
        drawn after its person; whether the original draws it for a
        hidden, off-lot or upper-level person is unknown; a person
        replaced at the same ID within one update keeps the box; whether
        its age is off by one tick is not checked; the sound kind no longer
        fails the tick (#751 plays its sound and emits the value), and
        `sims-ui`'s `Overhead::of` draws it as `−10000 − v`, yellow on
        black (Batch 60, #757);
      - the lot 69 scenes (#568): walkers' phases (`pet-dog-near-1`
        people 2.97%; interpolation was tried again and lowered every
        scene), one- or two-step RGB565 noise across the person in the
        kitchen scenes, and the selection marker's spin phase;
      - the needs trend arrows (#574, #576; 8 of 12 framed Needs-panel
        scenes now match at 0 Needs-panel diff px, and 5 scenes reach
        100.00% panel match):
        - unrecorded guest-CPU frame durations: the capture frame watch
          records which updates ended with a frame, not the guest's
          `timeGetTime()` delta on each pass, leaving 26–27 px
          arrow-fade residuals on four framed scenes (lot 21 near, lot
          21 near 2, `pie-open-a` and `pet-kneel`);
        - frame schedules for lot 96 and the home leg after the portal
          (their captures lack frame hooks, so #576's gains there come
          from `0x513c39` meter rounding and `f32` color mixing);
        - real-time play is not checked against a real-time capture;
      - the ratchet cannot place a scene inside the funds flash's 450 ms,
        since the capture does not log the original's milliseconds clock
        (#568);
      - the floor-up button's drawn state follows the per-frame update,
        so a press in the same frame as a wall commit sees the old state
        (#558);
      - portrait badges (#553): when the career row is out of range, the
        original keeps the previous overlay and the port draws nothing;
      - the sign (#570, traced in #579, `0x528c9c` wired in #583):
        `0x4ea693` is now wired for `0x528c9c` (Relationships cards),
        while `0x51cd09` (Personality panel selection) still applies to
        on-lot household members until off-lot portrait selection is
        supported in the live panel; co-op skips both writes; the
        selection hook is not run again on a press of the selected
        portrait or a trip out of live mode and back between frames;
        the write does not mark the lot as changed (untraced in the
        original);
      - the pointer's highlight cannot be set from a recording that
        never put the pointer on the object, so lot 26's display box is
        left out (#561);
      - captures without the frame watch keep their scenes' ticks, whose
        frame may be up to 29 updates before the shot (#561);
      - the pie head's 40 outline pixels, skill-progress bars over
        people (unported), two animations' phases at `pie-open-a` and
        `panel-job`, and an ellipse over object 27 in every night scene
        (724 of 740 pixels) are untraced (#561);
      - whether the original keeps a dark lamp's marks until the room is
        counted again is not compared (#561);
      - after the return, the original's panel funds read `$0` (explained
        in Batch 49, #619: wall-clock I/O race in `0x4fc6cc` → `0x428843`
        → `0x42833b` → `0x53aeb4..0x53af96`; intentionally not emulated);
      - the night scenes (#551):
        - walkers' positions and phases (`panel-job` people 21.76%;
          #561 raised `panel-house` to 99.79%; #705's table has
          `panel-job` people at 98.57%);
        - a lawn speckle;
        - the help window over the house panel, not a scene;
      - (Batch 32, #553, closed the portrait action icons, the floor-2
        drop and #551's leaked test temp folders. Batch 33, #556, closed
        the portrait tooltips, the follow marker and `ratchet.rs`'s
        `held_lists`; #555 closed the `.antics` runner's leaked FIFO
        folders. Batch 34, #558, closed the Build-mode floor-up byte
        `+0x81`. Batch 35, #561, closed lot 26's flower display and
        `panel-job`'s living-room floor. Batch 38, #570, closed the
        expense balloon and the portrait tips' sign. Batch 39, #574,
        closed the Scenario 4 panel clock at `panel-house` and ported
        the needs trend arrows on recorded legs. Batch 40, #576, closed
        the pets' second bar set (`+0x134`), `pet-dog-near-3`'s arrow
        and fade parity, `OnIdle` pass order and latched `[esi + 0x194]`
        meters, `0x513c39` meter rounding and need-bar end pixels,
        `OBJECT_COLUMN` / `POINT_RIGHT`, and co-op snapshot
        needs-history reset. Batch 41, #579, closed the pie-menu modal
        loop hold (generalized across `cGZWinMgr::DoModal`, `0x5dab4b`)
        and traced the remaining zodiac-sign write sites (`0x4ea693`,
        `0x528c9c`). Batch 42, #583, closed the Relationships card
        balloon, `0x528c9c` zodiac-sign write (including `0x4ea693`
        off-lot fallback there), selection-change balloon refresh, and
        Interests panel balloons. Batch 43, #586 and #588, unified
        `sims-people` person and pie-head rendering onto authoritative
        `World::person_outfits` and ported rotated container-slot
        animator offsets (`0x454ceb -> 0x58933b -> 0x5921f0`), beating
        pre-#586 floors on `lot96-vendor-1031` (`99.65%` frame /
        `34.56%` people) and `lot96-vendor-1046` (`99.53%` frame /
        `29.35%` people).)
    - The camera follow (#556):
      - unfollow sites not ported: `0x5254b1` (needs the inset view) and
        `0x4d4f19`'s Alt grab-pan. Batch 56, #716, ported the Live tool's
        Space unfollow (`0x48dead..0x48debf` → `0x51ea7a`). Batch 35, #562, ported the edge scroll's
        (`0x4d4b06` → `0x4d53f7`); Batch 41, #579, closed `Enter` during
        an edge scroll (`Game::edge_scroll` preserves `camera_pan` and
        view while panning or following, and `is_edge_scrolling`
        suppresses redundant wakeups once follow owns an edge band);
      - inferred, not traced: the per-frame follow through virtual
        `0xa4`. (Batch 58, #741, traced message `0x1b`: the follow toggle
        is a right press on the portrait, not a double-click.)
      - Tab and the Page keys change the floor without unfollowing, so
        the next frame's follow moves the view back.
  - **Scenario 3 follow-ups (#564):**
    - three pinned residuals, none read by a stream:
      - one person's head mode (word 42) reaches its limit one dump
        early (seg5p u130), cause not found;
      - the floor-click marker (object 284) made with the dog selected:
        the floor's menu is not ported;
      - the Sim's word 50 (the checks' mark) in four runs: the original
        lists again under the resting cursor as objects move, which the
        recording cannot time;
    - the three replayed animator refreshes have no ported cause, and
      refreshing everyone at every unpause is not the rule (Scenario 4's
      refresh falls on no pause);
    - a pet listing a marker's menu, and the cheat-console flag
      `0x6e4f68`, have no recording.
  - **Co-op (#539):**
    - a host press and the host's timer in the same frame can send a
      second answer, which is ignored as already answered;
    - an object deleted and its id reused, whose new object shows the same
      operands before the next sync, can keep the old prompt id, so an
      answer to the old prompt reaches it (the same on every peer).
  - **Drawing what a Sim holds (#502, #506):**
    - captures of the date and star bobs and of a pet carrying something;
    - the damage rectangles compared with the pixels directly, and a test
      that opens the pet picker's panel;
    - an animated graphic whose suit picks no mode is not drawn (none in
      the install). (Batch 27, #520: slot 1's bone is verified as `HEAD`,
      and pets' posture clips come from the type's own table or the global
      ones, `0x590430` and `0x59db2f`.)
  - **Dialogs (#511; the co-op timer and prompt identity are done in
    #539):**
    - (Batch 34, #559, closed the real-install non-modal test and the
      shared kind-3 text: each caller keeps its records' texts.)
    - a deleted object's dialog records remain and read an empty text
      (#559);
    - texts are matched to records by order, not identity, so a removal
      from the middle would shift them; none is known (#559);
    - the 40 s timer is tested on a real record only after changing its
      kind (#559);
    - a choice whose text cannot be read (broken content) draws nothing
      and sets no timer; a fallback widget from the record's buttons is
      left for later;
    - a peer that joins after an informing notice's caller has gone on
      draws nothing for it.
  - **Interface (#516, #548):**
    - the help window (#548, which closes `kHelpBtn`):
      - empty rows are not buttons, so a press there is silent; whether
        the original's spare rows sound the error was not traced
        (#556 closed the press click, the silent scrollbars and the
        held-arrow and track repeat);
      - the original may draw a cut line at the article's foot; the port
        draws only whole lines, and no capture has an article long enough
        to compare (#562);
      - (Batch 34, #558, closed scrollbar cells 6 to 11, the 16 down-arrow
        corner pixels and language 0x13's narrower article, which has no
        effect. Batch 35, #562, found the article has no scrollbar
        (`0x5e9b3f`). Batch 41, #579, closed the 40 s auto-answer timer
        during Help Topics — `DoModal` keeps pumping timers, without
        modeling the separate 200 ms button-up phase — and made Help
        Topics mouse wheel a no-op matching `0x5dd9b8`.)
    - the job panel's gadget balloons (#558 closed them, and #556 the
      family-portrait balloon):
      - (Batch 35, #562, closed the per-frame balloon text, the
        `0x52f418` offsets and the overlap at x 93–97; #561 closed the
        viewer's help guard. Batch 41, #579, verified and implemented
        `JobHelpPress` balloon retention across resident switches on the
        Job tab via `help_stays_open`.)
      - the tall-script language tables (`0x52f418`): since Batch 60
        (#766) `Controls::language` and the subpanel's height pick the job
        panel's tables, but the tall ones apply only in a subpanel 150 or
        more high, and the port's strip is 100 high (the tall strip 4918
        is not ported), so they stay inert (#562; #716 keeps the language
        byte in `Hud::language`, and since #727 the host hands it to the
        draw as `Controls::language`);
    - (Batch 58, #734, closed the Relationships card's camera centring
      (`0x528bbf` → `0x434ced(1)`), which 1.91 runs on a **right press**,
      not the double-click #583 recorded; #741 closed the panel's other
      right presses.)
    - the neighborhood lot button's marker offset (`0x54f192`, +50 px); no
      lot button takes a UI Effect yet;
    - the port checks a marked control's visibility when it draws, the
      original when the highlight arrives;
    - to check on the harness: which clipboard keys 1.91 binds, and the
      double-click reading of slot `0xa8` (`0x5f2c21`).
  - **Goth day early-day audit (#513):** the state differences that move
    no stream (see Progress).
  - **The `.antics` v2 toolchain:**
    - Breaking Syntax Modernization: Batch 43 (#589) completed PR A
      (`#[bcon] mod`, `#[bcon] extern mod`, `#[strings] const`,
      `.has_bit`/`.set_bit`/`.clear_bit`) and Batch 44 (#593) completed
      PR B (`const ...: Sound`, `const ...: Slot`, overridable template
      `const`, `for _ in 0..N` / `for i in a..b`), both with zero legacy
      parser compatibility aliases and full 1,191-object relift +
      `open-pack/` byte-identity. PR C is queued next.
    - v2.8 is done (#541–#544, Batch 30): behavioral inline raw 3,009,
      `padN:` 527 and lint 22; strict inline raw 28,205; 0 DIFFERENT.
      #542 closed #534's re-lift under #533's lint, and gave behavioral
      `restore_idioms` 64 builds (strict stays at 24, Dud 2). #541 closed
      `has_function[N] as i16` and the lifecycle calls (`init()` /
      `main()`), and #544 wires both into the lift.
    - Track 9 (#544): the guid search loops (544 `while set_to_next(guid
      ..`) need a per-statement switch, so a converted loop that fails its
      proof stops dropping its tree's whole `wave3` switch. The other way
      is for v2 to accept a by-name tree call over a zero-local cursor.
      Only then is #542's `for .. else` worth another look.
    - Track 9 / Track 7 (#544, closed by #555 in Batch 33): `person[8]` →
      `suit` was starved of lint budget. `me.person[8]` in an
      object-context tree stays numeric, because `me` is the object there.
    - Track 9 (#544 baseline, not re-counted since; v60's totals are in
      the Batch 62 v2.33 entry): 2,029 behavioral and 11,222 strict raw
      temps calls remained. Nearly all were inside raw blocks kept raw by other
      statements, or called callees wider than 8 words.
    - The strict gap (#534, unchanged by #542 and #544; Batch 39, #573,
      took strict raw trees to 1,165 and strict raw statements from
      27,144 to 17,011; Batch 40, #577, to 1,164 and 16,757): the 1,166
      strict raw-fallback trees are the node-layout gap. Of the 1,021
      the census parsed, 979 lift cleanly in behavioral mode, so strict
      pins cannot match their layout. 540 objects still stop at the
      24-build strict cap, and #544's one strict object went 21 → 50 raw
      statements. From #505's census, still open: a partial-sharing
      mode, and a per-node dead-false marker for mixed trees.
    - Track 9 / verifier (#542): `without_unused_operands` could ignore
      the pad opcodes' unread bytes, so trees proven only by their bytes
      could drop their pads too. This needs its own soundness review.
    - Track 8 (#541's review items, closed by #555 in Batch 33; #565
      closed the flag-method and `with lock` items in Batch 36). Still
      open:
      - the "may move the cursor" scan reads every parameter default of
        a called helper, even one the call supplies, so a flag-method
        argument, `random_into` range or `inc_lt` bound calling such a
        helper is refused although nothing moves (#565);
      - `f(temps)` still trusts a tree with a single declaration, a
        library's declared types, declarations in another object of the
        same file, and alias calls with explicit arguments. (Batch 70:
        the form is now `call_with_temps!`, which runs the same
        `check_temps_pass_through`, #913, #916.)
    - Track 9 (#517, not re-counted since #534): `set_to_next(.., dest:
      local[N])` in trees written without their extra idioms, and
      translator spellings for pinned trees whose other statements stay
      raw (`my.data[11]` reads, inherit spellings). The local-findings
      filter is gone (#531).
    - The 4 behavioral raw-fallback trees (#534): a kind-4 tree (#567
      added `no_trailing_return` and #571 its classic string table; it
      waits on the next lift rebaseline),
      two trees that read Global 34 (the verifier does not model the scratch
      pointer, deferred in #532), and a 193-node irreducible tree whose
      splitting passes the 245-node budget.
    - Track 8 (#532, #534): unwrapping labelled loops in a single pass.
      (Batch 38, #571, closed `expr(cmp, padN:)`.)
    - #571, #573 and #577 follow-ups (Batch 39, #573, closed #571's +37
      strict raw-statement regression, the clothing-rack padded
      assignments — correcting #571 that `dialog(kind: 6, ..)` was
      already spelled — and both advisory lint blind spots; Batch 40,
      #577, eliminated all 16 of #573's strict regressions and removed
      the verifier's 2,048-instruction loop timeout on literal-bounded
      `inc_lt`/`dec_gt` loops across non-aliasing opaque writes):
      - one tree in the indexed-tree object stays inconclusive because
        its rebuilt label differs in case (a lifter label issue, #571);
      - `sims-vm` still reports classic tables as unported strings, so a
        tree that shows one's text is checked by its bytes alone (#571);
      - retrying `keep_layout` after `copy_tails`: clothing-rack callee
        tree 4141 now finishes verification directly under #577's
        non-aliasing write havoc, but stays `RawLabeled` in strict mode
        because v2 merges two distinct exit nodes unless `keep_layout`
        is tried after `copy_tails` (#577);
      - cross-context call spelling for callers of Sim-context callees:
        clothing-rack caller tree 4134's `if dialog(kind: 6, ..)` stays
        raw even when callee 4141 lifts idiomatically, because tree 4134
        runs in object context while tree 4141 reads `sim.suit` in Sim
        context (#577);
      - the optimizer cannot see inside a `#[pad4]` store (opaque to MIR
        passes, like a `raw` padded line), so a `let` copy feeding one
        is not forwarded (#573);
      - `#[pad4]` refuses a local variable or `stack_obj` target, so
        shipped padded stores writing `stack_obj` stay `raw` (#573);
      - lint: `sure_callables` and the return-kind table (`returns`)
        remain file-set wide (no rule has hit a case where that matters,
        #573).
    - Option bindings still keep their copies under a kept layout and
      beside frame-word (`$Local:N`) text; in #503's probe, raw blocks
      kept the layout in 46 behavioral and 58 strict trees.
    - Track 8 (#503): a tree that names `local[N]` keeps its whole layout
      (raw, or native since #512), and a `keep_layout` that also covers
      lowering (inline branches).
    - Semi-global calls: the 27 files that call semi-globals with no
      `GLOB` chunk.
    - `std::bcon` is deferred until the BCON slots have checkable
      clean-room names (#453).
    - `std::globals`: #512's 19 clean-room renames and the 4 it deferred
      (#517) are done. Lifted files that call the four renamed in #517 by
      their old names must be lifted again.
    - Lint (#507, #530): the GUID-constant advice, the extra cells and
      joint rounds are done (#530). Still open: a file is capped at 16
      checked local blocks, because batching blocks of one object needs
      lowering to expose its facts; exact rewrites for `set_to_next`,
      `reach` and `find_best_object` as a test; and a joint trial if a
      tree ever has more than one anchor.
  - **Legacy mining backlog:** see
    `docs/legacy-mining-audit.md#porting-backlog`.
    - Batch 64: #811 ported item 15's catalog group arming (`0x463050`)
      and #816 wired it from the Build lists offline (co-op refuses
      it); the audit's items 12, 14 and 15 are refreshed for #808, #811
      and #816.
    - Batch 63: #808 closed item 15's occupied door slot under the
      placement bypass (`0x43544c`; the audit's row cited #801's kept
      section until Batch 64 refreshed it) and recorded the portal
      group's constructor (`0x463050`) as a boundary: porting it alone
      opens the catalog door and window purchase, so item 15's catalog
      group arming stayed open until #811 checked that path against 1.91
      (Batch 64).
    - Closed in Batch 62: item 16's `sims-vm` splice hook (#801) and the
      `sims-game` hooks of items 5 and 15 (#802). The legacy `sims-sim` is
      removed (#804), the last of the ten legacy crates; every one is
      read at `legacy-final:crates/<crate>/`.
    - Closed in Batch 61: `sims-sim`'s S1 (#792), S2's `sims-game` feed
      (#790), S3's last case (#795) and S4 (#791), R1 (#794) and R2
      (#791); items 6(b) (#792), 14's offsets (#790, #791; the grab
      offset by #796) and 20's caller (#792); items 5 (#797, opt-in), 15
      (#797) and 16 (#794) in their owning crates, with `sims-game` or
      `sims-vm` hooks that Batch 62 closed (#801, #802). The legacy
      `sims-vm` is removed (#799). Nothing was left to mine from the legacy
      `sims-sim` (removed in Batch 62, #804).
    - Closed in Batch 59: built-in materials, the wiggle and the
      skinning-order test (#743); build-tool classes and pointer bits
      (#747, #749); the object cache key (#748); preview fitting edges and
      the person icon (#750), so the legacy `sims-render` had nothing left
      to mine and is removed (at `legacy-final:crates/sims-render`); the
      floor marker and the sting in `sims-vm` (#751);
      the FPU word and the smooth-zoom design (#753); `sims-app`'s
      tutorial marker, dialog timer, anchored-dialog spec and PORT
      verdicts (#754).
    - Closed in Batch 60: `sims-content` items 5 (#762), 8's third style
      with `sims-sim` item 9 (#757), 10's cell (#757), 12 and 13 (#756),
      14 (#769, #776) and 15 (#769, #775) and its 34-address rescan
      (#769), so the legacy `sims-content` is removed (#782); `sims-app`
      items 1 and 2's host halves (#774) and 3 and 4 as specification
      (#772), with its 45-address rescan (#772, #775), so the legacy
      `sims-app` is removed (#779); the legacy `sims-render` removed
      (#760); `sims-vm`'s rescan and item 8 (#773), with its open items
      2 (#778), 3 (#776), 4 and 5 (#777) closed and item 1's `sims-vm`
      (#781, #787), leaving nothing to mine;
      `sims-sim`'s rescan (#784), which settles items 5 and 6(b)'s save
      question, reads item 20's shrink and closes both "Checks, not
      ports", and opens S1–S4, of which #786 closed S3 and S2's
      `sims-render` half; most of `sims-sim` items 16 and 19's #748
      leftovers (#785; a folder on both library lists and `0x5c2f41`'s
      outside callers stay open; the splice's cache bypass was closed by
      #794 and #801).
    - Ported in Batch 58: body scale (#733, draw side), the terrain
      gates (#735), the star's flag and the calendar (#736), layer
      masking and the portrait light (#738), path normalization (#739),
      the refusal codes and bypass flag (#740), and the fresh lot's lawn
      (#742).
    - Ported in Batch 25: the dialogs' 40-second auto-answer timer (legacy
      `widget_setting`, #504).
    - Ported in Batch 21: walk animator states 5/7/8/12 and footstep and
      clip sounds (#485); the wall draw order, the camera glide and the
      censor mosaic (#486); non-modal and anchored dialogs and the
      currency formatter (#484).
    - Ported since Batch 15: route-cache invalidation (#443), catalog
      eligibility and naming (#441, #452), and the determinism fuzzer
      (#441, #449).
    - Tooling item still open: the oracle comparator (parked by the
      2026-12-07 triage).
- **Needs from other crates:**
  - `sims-vm`: Done — all three failing Goth pie listings (#296) are
    now closed, and every person's pie menu on every object of the Goth
    house lists cleanly at ticks 0, 1500 and 6000 (3,834 pairs):
    - offer to join the listing person's running interaction (#300,
      `0x45866d`, `0x41ee99`,
      `docs/decisions/20261120-the-offer-to-join-a-running-interaction.md`);
    - visitor actions on category 4 and 7 objects checking the Vacation
      hotel-key token (#303, `0x458319`, `0x41f660`,
      `docs/decisions/20261121-visitor-category-4-and-7-hotel-key-check.md`);
    - Call Cab's `Add/Change Action String` wired onto the shared
      `0x44bf1a` formatter (`0x44cc07`, `0x4061e3` CTSS slot-1 lookup,
      `0x5fe51e` `$TimeLocal`, #316,
      `docs/decisions/20261121-action-string-uses-dialog-formatter.md`).
  - Done (#296,
    `docs/decisions/20261120-check-tree-faults-and-failed-play-steps.md`):
    a check tree's fault keeps its trap (`Trap::CheckTree`, and
    `Trap::Within` through other work), and `sims-game` reads
    `Trap::unported()` rather than parsing the text. In play mode,
    `StepError::Tick` carries in its `update` field (None in strict
    mode) the caught errors, the sounds and, if the frame before the
    first tick was skipped, its `SkippedFrame` error. Each `SkippedFrame`
    records the tick it follows, with 0 for the frame before the first
    tick. `StepError::Asking` still rolls back the tick. Strict-mode
    results are unchanged.
  - Done (#310, #311): `Game::run_while` syncs `pace.speed` and drops
    stale timing credit on mid-tick speed changes (`0x10c` Special
    Effect reset and wake-up), and pie menu entries choose on left
    release (`0x5eb3d1`, `0x5eb433`).
  - `sims-people`: the pie head's camera, light and size compared with
    the original's. (Batch 35, #561: they match; 40 outline pixels
    remain.)

## Working rules

- Work in branches, open PRs, and merge when CI is green on both platforms.
  Squash merges only, no force-pushes, and run
  `scripts/check_repository.py --history HEAD` before every push.
- The screenshot ratchet (#289; see the drawing-people track): the
  coordinator's merge gate (`catchup.sh`) runs it beside the
  43,200-tick boot, and tracks run it before handing off any PR that
  touches drawing or people. A drop below a class's floor fails;
  lowering a floor is a hand edit with the reason in the PR body.
- Nothing from the original game is committed. Fixtures that need game data
  stay private and are skipped when the data is absent.
- Choices about format details, unverified guesses, and the order of work
  are made in the PR and recorded as a new file under `docs/decisions/`
  (see its README). Guesses are marked unverified in the code until the
  harness confirms them.
- Only the coordinator edits this roadmap. A track's PR does not touch it;
  its body ends with a **Roadmap** section saying which lines should change.
  After merging, the coordinator applies those changes in one docs commit.
- Claude agents do the coordination, merging, divergence hunting,
  recordings and other long-horizon work. Narrow, well-specified ports
  (one function or branch, its addresses, the files it may touch, tests
  that fail on today's code, an unchanged strict hash, and a clause to
  stop and report if the work turns structural) go to GPT-6.2 Sol
  implementers. A Claude agent reviews each Sol PR against the original
  before it merges, and Sol reviews each Claude PR. The maintainer
  adopted this split on 2026-11-18 after a two-task pilot (#249, #250).
- Stop and ask the maintainer only when:
  - something only they can provide is needed (a login, or files not on
    this machine);
  - a choice would change `docs/vision.md` or the product scope;
  - something destructive outside the repository is needed;
  - the original cannot be observed in the emulator closely enough for the
    harness, which means the strategy has to change.
