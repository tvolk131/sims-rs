# Scenario 3: lot 69 with its dog matches the original

*Decided 2026-11-30.*

- **Status:** Accepted. Decision 1 replaces the "fails loudly: a pet's menu" point of `20261115-pie-menu-listed-original-lists-listing-changes.md`.
- **Scope:**
  - `crates/sims-vm/src/orders.rs`: the pet gate of the listing.
  - `crates/sims-vm/tests/interpreter/push.rs` and `crates/sims-game/src/menu.rs`: tests that used a pet's menu as the unported case.
  - `crates/sims-vm/src/travel.rs` (`HeldGame`) and `crates/sims-vm/src/boot.rs` (`Handoff::game`, `Lot::load_in_game`).
  - `crates/sims-vm/tests/integration/scenario3.rs`: new.
    - `scenario4.rs`: the replay as `played()`, its checks as `matches_the_recording()`.
    - `scenario2.rs`: `TripHome::store`.
  - `crates/sims-antics/src/test_runner/tests.rs`: the listing-fault cases.
- **Track:** Game parity wave, Scenario 3.
- **Recording:** `house69-pet-20261127` (private).
  - It continues Scenario 4's game. The game leaves the home lot by the neighborhood view (seg5c) and loads lot 69: a Sim and a dog, with visitors.
  - It runs seg5d to seg6h, ticks 227244 to 239665.
  - It covers pie menus on the dog, picks and cancels, portrait clicks, the dog selected, a meal with its plate, and 30 pauses (34 runs of updates, as four run across a segment's end).

No format changes. Every strict pin is unchanged:
- `TICK_43200`, the home lot's day stream pins, and the lot 69 pins (loaded from the neighborhood and imported);
- the Scenario 1, 2 and 4 pins;
- `coop_soak` with `skipped == 0`;
- all 21 `SIMS_RATCHET` scenes.

## Result

`scenario3.rs` plays Scenario 4 through (`scenario4::played`) and checks it as Scenario 4's own test does. It then loads lot 69 in that game and replays seg5d to seg6h.
- It runs when `SIMS_SCENARIO3_CAPTURE` is set.
- It then fails unless `SIMS_SCENARIO4_CAPTURE`, `SIMS_SCENARIO2_CAPTURE` and `SIMS_INSTALL` are set too.

| What | Compared | Result |
| --- | --- | --- |
| Entry dump, the frames' whole tree words, and C runtime state | Once | Match. The only state the recording gives the load is the frames' bit 15 (`frame_tree_bits`), as Scenario 4's does |
| Tick, lot stream, C runtime stream, global stream | Every update: 15,421 | All match |
| Full dumps: the globals, then each object's data, temps, attributes, frames and person data (values and lengths) | Every dump the rows name: 1,683 | All match except the three residuals below (194 dumps) |

The global stream moves 21 times, each time from an interface event the replay gives (Decision 3).

`SHOTS` pins tick, lot stream and C runtime stream at each listed shot's update: the first update that reaches the shot's tick, where the game stood paused. The shots are:

| Segment | Update | Tick |
| --- | --- | --- |
| seg5d | 84 | 227328 |
| seg5f | 121 | 227951 |
| seg5f | 392 | 228132 |
| seg5i | 98 | 229040 |
| seg5i | 369 | 229221 |
| seg5j | 10 | 229372 |
| seg5j | 191 | 229463 |
| seg6e | 436 | 237721 |
| seg6f | 699 | 238454 |
| seg6h | 504 | 239569 |

## Decision 1: a pet's pie menu lists only the marker type

The listing (0x45859c) gates pets at 0x4585b1..0x4585e7:
- The gate applies to a person whose word 65 has bit 1 or 2 set.
- Such a person is offered entries only when the listing's target has a definition whose GUID is 0x7c4: the route marker type, made at 0x440b2d. The target is the object's interaction target (0x4582cf), not the object the cursor is on.
- Any other target lists nothing (a jump to 0x4586f4).
- The entries the gate lets through still need the person's kind in their flags, as before (dogs 0x400, cats 0x200).
- The gate is skipped while 0x6e4f68 is set. Only a cheat-console command writes that flag (case 85 of the switch at 0x4f8815, the store at 0x4fa5b6), so the port takes it as clear.

The recording lists menus with the dog selected five times (seg5u). The test asserts each offers nothing; none changes anything.

Tests:
- The runner tests that used a pet to make the listing fault now use a check that calls a tree the file lacks. A new case pins that a pet's menu leaves the entry unavailable.
- The interpreter tests pin that a pet is offered nothing on another type, and only its kind's entries on a marker. Another case pins that a lamp tile whose group targets a marker tile offers that marker's entries.

## Decision 2: a load in a running game keeps what the game holds

A lot loaded after other lots in the same game starts from what that game holds, not from a fresh game. This is `Handoff::game`, a `HeldGame` taken from the lot left by the neighborhood view (`Lot::load_in_game`). It holds:
- the skeleton files read and the avatar registry;
- the action serial;
- the types with instance lists;
- the type attributes. The original keeps these game-wide, so they win over the neighborhood file's. They are copied type by type, not read as a saved file's rows, so a row the file reader would stop at cannot cut the copy short. Of two records with one GUID only the first is read, so only the first is carried;
- global 25, which the load keeps (0x46cfb3), and free will (global 30), the game's option. A first load still takes both from the Complete Collection context. The recording leaves both as a fresh game has them, so no pin moves; carrying them keeps a game where the player turned free will off from turning it back on at the next load.

The game made the two indicators before this load (`indicators_made`). From the state seg5c's last update left, the load draws 3,264 numbers and reaches the original's entry state exactly:

| Draws | For |
| --- | --- |
| 1,776 | The dog's skeleton copy |
| 1,392 | The Sim's skeleton copy |
| 32 | The Sim's default interests. Its record holds none above 10, so 0x4598d4 runs. |
| 64 | The indicators the load makes |

## Decision 3: the player's inputs, timed by frames and the global stream

The test replays portrait clicks, menu listings, entry highlights, picks and cancels (`INPUTS`). Each input lands on the update after the first recorded frame at or after its command's end (a move is seen a frame early). The global stream fixes the timing where frames alone do not:
- Listing the dog's menu draws 6 numbers.
- Highlighting routine 8290 draws 1.
- A pick checks its entry again first (0x5eb433 → 0x48df28), and that check draws as the highlight does. The pick of routine 8276 draws 1, the controller's first `random(…, 100)`.

Pies left open across a handoff (seg5q, seg6d), and a harness click that failed (seg6b), list nothing.

A listing sets or clears the selected Sim's word 50, the checks' mark. The recording shows where:
- listing object 384 sets it;
- listing the dog clears it;
- listing the door leaves it as it was.

The Sim's cancels act on the press, not the release.

## Decision 4: three animator refreshes at pauses and unpauses

`REFRESHED` replays three refreshes (0x58da12 with 0) that no input explains, as Scenario 4 did one:
- before seg5s u434, for a visitor;
- before seg5s u615, for another visitor;
- before seg5w u28, for the second visitor again.

Each falls on a pause or an unpause. A refresh reads the clock again, which can end a clip and step the head a tick early:
- **Without u434 or u28:** the visitor's clip ends a tick late and the lot stream differs from the next update.
- **Without u615:** the visitor's head countdown (person word 45) stands one higher through the pause.

Refreshing everyone at every unpause is not the rule. It matches here, but Scenario 4's refresh falls on no pause at all.

## Residuals

These are pinned exactly: each run's first and last dump, and every dump between them shows the residual and nothing else. All 1,683 dumps are counted. No stream reads any of them.

1. **One person's head mode (word 42).** It reaches its limit one dump earlier here (seg5p u130). The cause is not found.
2. **The floor-click marker (object 284, type 0x7c4), seg5u u230–350.** The interface makes it for a floor click with the dog selected, and removes it when that menu closes. The floor's menu is not ported.
3. **The Sim's word 50, in four runs:** 45 dumps from seg5x u480, 1 at seg6b u210 and 5 from seg6c u1 (set in ours, clear in the original), then 129 from seg6f u830 (the other way). The original lists again under the resting cursor as objects move under it. The recording cannot time those listings.

## What would reopen this

- A recording where a pet lists a marker's menu, or where 0x6e4f68 is set.
- A port of the floor's menu.
- Finding what makes the three refreshes and the late head mode.
