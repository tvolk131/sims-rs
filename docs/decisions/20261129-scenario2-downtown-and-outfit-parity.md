# Scenario 2: the Downtown trip and the outfit editor match the original

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/world.rs`
  - `crates/sims-vm/src/boot.rs`, `boot/save.rs`, `objects.rs`, `tick.rs`, `travel.rs`, `removal.rs`, `lifecycle.rs`, `coop.rs`
  - `crates/sims-vm/tests/integration/scenario2.rs` (new, in the merged integration binary)
  - `crates/sims-net/src/protocol.rs`, `tests/integration/lockstep_memory.rs`
  - `crates/sims-vm/tests/integration/scenario1.rs` and `crates/sims-game/tests/ratchet.rs`: the Magic Town departure constant (Decision 1)
  - `crates/sims-game/tests/integration/trip_requests_and_neighborhood_iff.rs` and `phone_go_downtown.rs`: the cab and phone calls (The cab tests)
- **Track:** Game parity wave, Scenario 2.
- **Recording:** `goth-downtown-date-outfit-20261127` (private). It covers Lot 5 → 21 → 26 → 5, with the date's kiss and its cancel, a cab with a map, Formalwear bought for $149, a second outfit editor cancelled, and the cab home.

Format changes, each read back from the version before:

- `Saved` goes from format 12 to 13.
- The travel envelope goes from version 7 to 8.
- The co-op protocol goes from 5 to 6.

Every strict pin is unchanged: `TICK_43200`, `GOTH_DAY_STREAMS`, `OLD_TOWN_69*`, `IMPORTED_69*`, the Scenario 1 pins, `coop_soak` with `skipped == 0`, and all 12 `SIMS_RATCHET` scenes.

## Result

`scenario2.rs` replays the whole route from the departure's neighborhood. It runs only when `SIMS_SCENARIO2_CAPTURE` and `SIMS_INSTALL` are set; otherwise it skips. Each update is compared with the recording on the tick, lot stream, global stream, C runtime stream and object count:

| Stretch | Updates compared | Matches | Differs |
| --- | --- | --- | --- |
| Lot 21, seg2l to seg3g u297 (97 unrecorded ticks stepped between seg3c and seg3e) | 3,972 | Lot stream, C runtime stream and object count on every update | 2,472 updates differ on the global stream only (residual 1) |
| Lot 26 arrival | 1 | Tick 277368, lot stream 8,846,399, global stream, C runtime stream 3,086,362,168, 739 objects, action serial 189 | |
| Lot 26, seg3h to seg3t u1890 | 3,710 | Lot stream, C runtime stream and object count on every update | 2,505 updates differ on the global stream only, from seg3p u269 (residual 2) |
| Home entry | 1 | Tick 101228, all three streams, budget 2268, action serial 268 | |
| seg3u, 52 updates home | 52 | Every update in full, global stream included | |

The test also checks:

- the funds: $50 for the cab (2467 → 2417) and $149 for the Formalwear (2417 → 2268);
- the three dialogs and how they were answered;
- the neighborhood the trip on wrote, against `at-lot26.tar`;
- the neighborhood the trip home wrote, against `after-return-home.tar` (`data`, and every family's record except flag bit 3, as Scenario 1 does);
- the four words, and the lot ticks since the load, at the three screenshot moments Track A's ratchet can use: `bella-centered` (seg2s u50, tick 248995), `post-outfit-sim` (seg3q u152, tick 278807, paused) and `home-after-return` (seg3u u47, tick 101275). These are the `SCENES` constant.

## Decision 1: the avatar registry's state goes on across a trip (envelope 8)

The avatar registry belongs to the game, not the lot. It holds the `.ndx`-indexed skeleton and appearance catalogs loaded so far (`0x5a0384`, `0x5a044d`), the appearances they added, and the appearance walk's first snapshot (`0x409255`). A lot reached by a trip finds catalogs the lots before it already loaded. So the Downtown arrival builds only the traveler's own copy (1,392 draws), and does not rebuild the catalog's skeletons.

`AvatarCaches` carries this state with the game thread. Envelope version 8 writes it after the arrival inputs, so a resumed trip replays the same draws. A version 7 trip keeps the arrival lot's own state, as before.

The C runtime moves 1,520 draws on the hop from 21 to 26 and 4,373 on the hop home. The port now matches both.

The registry is built once, when the game starts (`0x583660`), and torn down when it quits (`0x5845d2` → `0x59e295` → `0x5a04ec`). The only other teardown is the `reload_people` cheat (`0x587173` → `0x5a04ec`), which the port does not have. The purge `0x5a0585` (called at `0x4ceabd`) ages appearances only (tables +0x14 and +0x28), never skeletons. So no later lot reads a skeleton catalog again.

A saved destination's read and the home lot's reread at the end of a trip (`objects::reread_people`) draw on a copy of the world. They now give the world back the files and the registry state the read leaves, as well as the stream. A catalog the read loads is then loaded for the people created after it. A load strips a character deleted since the save before it reads, so the people a saved destination will strip (deleted, or without a neighborhood record) are worked out first: they draw nothing, and their actions do not raise the action serial (Decision 2). The frozen home already skipped its orphans this way.

Scenario 1's departure constant counted such a read. The recording holds only the total: 6,078 C runtime draws from seg1j's last update to lot 96's first. #523 split that into the map screen and the load by taking the port's load draws away, and the port's load then read the adult catalog again (1,392 draws). With the registry carried, the load makes 1,605 draws and the map screen 4,473. `CRT_AT_DEPARTURE` in `scenario1.rs` and `crt_at_departure` of the Magic Town recording in the ratchet move by exactly those 1,392 draws: 562,232,940 → 314,505,820. The draws after them are the same as before, so every Scenario 1 and ratchet comparison stays as strict as it was.

## Decision 2: the action serial is the game's (envelope 8)

`0x6e4904` numbers actions game-wide. A lot's read only raises it to the largest uid it reads (`0x41f320`, now `objects::raise_action_serial`). The recording shows 122 at departure and on entering lot 21, 189 on lot 26, and 268 back home.

`GameThread` now carries the serial. `carry_into` sets it and then raises it as a read does. The serial also goes into envelope 8's tail with the avatar state.

Without the carry, the date's kiss was uid 12 instead of 134, and the player's cancel of 134 did nothing. `Lot::set_action_serial` gives a replay the serial earlier play left, since no save holds it.

## Decision 3: the `GROWN` registry flag (0x44010d)

From house version `0x36`, the house read asks a type it does not let grow for its saved registry word (`0x464960`). A type in `GROWN` saved no word. The read sets flag 1 on the word that registration gave it (`entry |= 0x10000`). The scheduler runs only flagged objects, so the placeholders run from their first update. Lot 21 removes its 27 placeholders in seg2l's second update.

## Decision 4: a lot picker's title draw

All five neighborhood pickers draw one C runtime `rand()` for their title when they are built: `rand() % 3 + 1` into `UIText.iff`.

| Picker | Address | Table |
| --- | --- | --- |
| Downtown | `0x54ab7d` | `STR# 212` |
| Old Town | `0x55796b` | `STR# 212` |
| Studio Town | `0x56504f` | `STR# 212` |
| Magic Town | `0x551dfb` | `STR# 212` |
| Vacation | `0x569555` | `STR# 213` |

The draw is gated on `0x4fff1b` loading the table. The map shown on lot 21 makes it at seg3g u267.

`Interpreter::draw_panel_open` makes the draw on both paths that show a special panel: the informing one and the blocking one. Scenario 1's Magic Town picker is unchanged, because its pins hold the stream after the map.

## Decision 5: the wardrobe's preview builds the person's skeleton

The kind-6 wardrobe (`0x508f22`) shows the person in a preview. The preview's avatar builds its own copy of the person's skeleton: method `0x584a0d` (vtable `0x671d70`) → `0x5a06d4` → `0x598da3`.

The panel calls the preview at `0x509803` → `0x56d3d9`, which creates a copy of the person in the lot's registry from the person's type (`0x440b2d`). Closing the panel deletes the copy (`0x56d231`). The recording agrees: each wardrobe it opens on lot 26 moves the C runtime stream by exactly one adult copy, 1,392 draws, with nothing else drawing in that update:

- seg3p u269, the Formalwear purchase;
- seg3t u431, the editor cancelled while waiting for the cab.

`draw_panel_open` resolves the person's skeleton and runs `objects::build_skeleton` when a `WardrobeShop` panel opens, answered or not. The copy's constructor (`0x45962b`) then makes default interests when the type's neighborhood record holds none (`objects::draws_default_interests`), as any new person does; the recorded adult's record holds interests, so it draws none. The copy took the lowest unused object ID and leaves its slot in the table, so `draw_panel_open` frees that slot (`World::free_slot`, Decision 6). A panel whose person is gone (a stale slot after a reconciliation purge) shows no preview, draws nothing and does not fault.

## Decision 6: a scheduler pass runs to the registry table's length (`Saved` 13, protocol 6)

`0x46d553` takes its bound once, as the pass starts: `(registry +0x1c − registry +0x18) / 4 + 1`, the length of the registry's object table plus one. Deleting an object only clears its slot (`0x4438b4`, `and [slot], 0`), and nothing shrinks the table. So the table can reach past the highest object it holds. An object made during the pass with an ID up to that length gets its turn in the same pass.

On lot 26 at seg3i u48, the highest live ID was 739. The lot had held 754 objects at seg3h u12, so its table reached at least 754. The original gave the new person 742 its first turns in its creation update, which also made 744 and 745. The port stopped at 739, and 742 waited a tick.

Two changes model this:

- `World::highest_freed` records the highest ID freed since the load. Every place that removes an object from the world calls `World::free_slot`.
- `World::registry_len` returns the larger of `highest_freed` and the highest ID held. `pass()` uses it as its bound.

This replaces the note in `pass()` that called the difference "unverified".

Like the other auxiliary fields, `highest_freed` stays out of `World::encode`. Snapshot format 32 and every world hash are unchanged. Instead:

- `Saved` format 13 keeps it. A format 12 save migrates with 0, which makes the table as long as its highest object.
- A load starts the table again. Its clear erases the whole table (`0x44280e` → `0x448847`, which moves the end pointer at `0x4488e5`), so `Interpreter::clear` ends with `World::empty_table`. The loads that take a saved world without a clear do the same: entering a saved lot (`boot_from_saved_lot`, which a save slot's restore also goes through), a saved destination's arrival, and the home's reread at the end of a trip that left. What `Saved` keeps therefore matters only where play goes on without a load: a restore of the lot itself, a co-op snapshot or warm fork, a frozen home whose trip never left.
- The both-ways check (`both_ways::same_lot`) compares it, since two worlds with different bounds can schedule differently.
- It is in the co-op world fingerprint, so a joiner restored from a snapshot cannot lose it and desync from its host.
- The protocol goes to 6 for both changes.

## The trip waits for the shell

The original keeps running the lot after the trip request until the shell leaves:

- **Lot 21:** the request comes at seg3g u268; the original leaves after u297.
- **Lot 26:** the request comes at seg3t u1868; the original leaves after u1890.

The replay steps on to the same updates, then travels. Every update in between matches, and the state carried (motives, serial, C runtime stream) is the one the original left with.

## The cab tests

Two neighborhood-shell tests call a cab on lot 21: Go Home and Go Somewhere Else. With `GROWN`, the lot's saved visitors and placeholders run from the first update. The traveler's call then waits behind more of the lot's own activity, and the date reaches paths that are not ported: a head looking at a person queued for removal, and a person taken off the lot other than to remove it.

`call_cab` now waits for the traveler to be idle before each pick. It steps up to 6,000 frames instead of 3,000. Each frame answers a dialog or runs one tick, then pumps the trip request. For Go Somewhere Else, it moves on to the sign's next offer once the call has started and gone idle without a dialog.

`travel::tests::go_home_from_a_second_downtown_lot_asks_for_the_trip_home_in_time` may now also see one script error of the game's own. The Downtown controller's traffic tree (`DTController.iff` 0x1001) makes a drive-by car only while no cab is requested, and it sets the car's attribute 2 to 1. A drive-by taxi whose first turn comes after the traveler's Go Home passes the taxi's "Check if Requested" and runs "Home Main" (`CarTaxi.iff` 0x1004) as the called cab. Attribute 2 being 1 takes it to node 14, which notifies attribute 3, still −1: native error 0x15. Whether traffic makes a taxi then depends on the lot stream. The registry-length bound changes that stream here. The trip request still comes in time. The test excuses only that error: native 0x15 at `CarTaxi.iff` 0x1004 node 14, on a taxi whose attribute 3 names no object, at most once, and never on the traveler. The attributes are read after the error's reset, so they cannot tell a drive-by from a called cab whose target was cleared; the cab shell tests, which assert the trip each call asks for, cover the called cab.

`phone_go_downtown::a_trip_declined_in_coop_is_dropped_once_the_lot_plays_alone` makes a second Go Downtown call on the Goth house after leaving co-op. With the registry-length bound, the visitors meanwhile reach paths that are not ported. First, a head looks at a person queued for removal, whose animator refresh as it left the lot is not ported (0x58da12). That object stops. The call's "remove visitors" (`GoDowntownPhonePlugin.iff` 0x1009) then cannot remove it, and the caller stops too. The second call must now reach the map unless, during that call, both stops happened: a head on 0x58da12, and the caller at 0x1009 node 4 on that same visitor. Everything before it is checked as before: the declined trip is dropped and its tokens are taken back, and the phone offers Go Downtown again.

## Residuals

1. **Lot 21's global stream from tick 249,281.** While the camera is at zoom 1, the original's interface draws from the global stream every 30 ticks, at frames, and once more at seg3g u267. This is interface and render code the port does not model. Nothing the lot does reads the stream there: the lot stream, the C runtime stream and the object count match to the departure.
2. **Lot 26's global stream from seg3p u269.** The wardrobe's preview draws 31 values from the global stream as the first editor opens, and 29 as the second does (seg3t u431). The counts differ between the two, so they depend on presentation state. They are not modelled. The lot stream, the C runtime stream and the object count match to the departure. The trip home reseeds the stream, so home matches in full.
3. **Global 12 and global 2.** The original's global 12 holds the interface's hovered object (−1 when none). The port's stays 0, except where a dialog's wait check publishes a pressed button. Global 2 is the camera zoom. Neither is in the compared summary.
4. **The 97 unrecorded ticks of lot 21** (250670 to 250766: the capture's disk filled between seg3c and seg3e). The replay steps them with no input and with the frames the original draws every 30 ticks: after the gap's updates 7, 37, 67 and 97, 30 ticks from seg3c's last frame and to seg3e's first. seg3e's first update matches.
5. **Frames.** The replay passes the frames the original drew between updates (`watch.jsonl`, the frame hook's rows outside an update) as `TripDeparture::frames`. A frame's first draw snaps a walker's animation, as the earlier render decisions describe. A shell that draws at other times will not match these recordings.
6. **Pet Adoption's preview.** Pet Adoption shows its pet through the same preview factory (`0x521fd8` → `0x56d3d9`). It presumably builds the pet's skeleton and leaves a slot, as the wardrobe's does. No recording opens the panel, so it is not modelled: `PetPicker` draws nothing.
7. **A picker without its title table.** The pickers draw only when `0x4fff1b` loads their `STR#` table. Every install that offers a picker has the table in its `UIText.iff`, so the port draws unconditionally. A custom `UIText.iff` without `STR# 212` or `213` would put the port one draw ahead.
8. **A reread reads skeletons only.** `objects::reread_people` resolves each person's skeleton, not its appearances or accessories. A saved person wearing an accessory from a lazy `.bcf` catalog the registry has not loaded would load it in the original's read (and draw for any skeleton in it). The port loads it when a script first looks the appearance up. No recording reaches it.
