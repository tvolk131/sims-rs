# Scenario 4: the Goth house into the night matches the original

*Decided 2026-11-29.*

- **Status:** Accepted. Decision 3 is superseded by `20261130-travel-carry-instance-lists.md`: the trip now carries the lists.
- **Scope:**
  - `crates/sims-sim/src/world.rs` (`World::reread_instance_lists`)
  - `crates/sims-vm/src/boot.rs` (`Lot::hold_instance_lists`, `Lot::refresh_animator`)
  - `crates/sims-vm/tests/integration/scenario4.rs` (new, in the merged integration binary), `scenario2.rs` (the trip as a helper, temporary directories made afresh)
- **Track:** Game parity wave, Scenario 4.
- **Recording:** `goth-night-ui-chrome-20261127` (private). It follows on from Scenario 2's seg3u: the home lot from 13:37 (tick 101280) to 23:30 (tick 119145), through six dialogs the game's timer closes, the night and the lamps, two portrait clicks, a camera turn, pie menus, the job, house and needs panels, and the Help topics window.

No format changes. Every strict pin is unchanged: `TICK_43200`, `GOTH_DAY_STREAMS`, `OLD_TOWN_69*`, `IMPORTED_69*`, the Scenario 1 and Scenario 2 pins, `coop_soak` with `skipped == 0`, and all 12 `SIMS_RATCHET` scenes.

## Result

`scenario4.rs` replays Scenario 2's trip home (`scenario2::trip_home`), then seg4a to seg4k on the home lot. It runs when `SIMS_SCENARIO4_CAPTURE` is set, and then fails unless `SIMS_SCENARIO2_CAPTURE` and `SIMS_INSTALL` are set too. The frames are the recording's (`FRAMES`, 689 rows). A schedule draws one frame after an update, and the recording drew more than one only while the Help topics window stopped the updates: 45 after seg4j's u861, with no update between them. The first does the frame's work (the queue listing, the rooms, the indicator refreshes, the animator placing), and the test pins that this is the only repeat.

| What | Compared | Result |
| --- | --- | --- |
| Tick, lot stream, C runtime stream | Every update: 18,795 | All match, through tick 119145 |
| Global stream | Every update | Ours never moves (11,154,055 all night); the original's moves 53 times, each right after a frame it drew (residual 2) |
| Full dumps: the globals; every object's data, temps, attributes, frames (tree and node) and person data | 875 dumps | All match, except Mortimer's object data word 50 in 839 of them, seg4a u12000 to seg4i u3 (residual 3), and three known fields the test leaves out: global 2 (the camera's zoom), global 12 (the hovered object), and person word 37 where the port marks it unknown (`Routing::unknown_words`, memory the original never set; the test pins whose, with the original's value and the dumps: Bella 3644 in 3, Cassandra 3749 in 12, Mortimer 4786 in 853, the cat 4682 in 1). The dumps are the ones the update rows name (`saved`), each of which must open |
| Dialogs | 6 | Mortimer's five (statuses 2, 3, 2, 2, 2) and object 8's (2), at the recording's updates |
| Funds | | 2268 → 2958 at seg4a u2483 (Mortimer's pay) |

The test pins the four words (tick, lot stream, C runtime stream) after each screenshot's update (`SHOTS`):

- `seg4b/night-interior-1` (EXACT, u216, tick 114728, paused);
- `seg4h/pie-open-a` and `pie-open-b` (u350, tick 116018; u477, tick 116145);
- `seg4j/panel-job` and `panel-house` (u383, tick 116955; u666, tick 117238);
- `seg4j` u861, tick 117433, where the Help topics window stopped the updates (`help-topics-house-panel`, shot by hand);
- `seg4k/portrait-balloon-exact` (u373, tick 118363) and `panel-needs-exact` (EXACT, u824, tick 118724).

The night needs nothing of its own. The lamps the family turns on (123, 131, 194) match in every dump, as does everything else the lot does from 13:37 to 23:30.

## Decision 1: the player's inputs, as the recording shows them

The replay gives the lot what the player did, at the updates the recording shows them taking effect:

- **Portrait clicks** (`SELECTED`): Bella before seg4b u122, Cassandra before seg4g u80. The clicks were released at u83 and u52; the selected Sim (global 3) changes between the full dumps of the update before and of this one, and those dumps are taken every update there. Under the dense capture the game works through queued pointer events slowly (the recording's notes), so the delay is the host's.
- **The camera turn** (`TURNED`): seg4b's first click is the panel's rotate button, turning the view from 1 to 0 (pressed at u4, released at u24). The simulation reads the rotation: Find Location For's mode 5 turns its random start by the inverse of the view's rotation (0x43491c). In seg4j a visiting cat places its route marker (type 0x7c4, object 45) that way. With the view left at 1, the marker lands at (648, 232) instead of the original's (648, 696). The cat then walks on toward it, keeps the marker and object 36 alive past seg4k u1, and the lot stream differs from seg4k u1241. Nothing reads the rotation between u4 and the cat, so which update the turn lands on does not show.
- **The pie menu listed in seg4c** (`LISTED`): paused, the cursor moves onto Mortimer, and the original lists Bella's menu on him (0x48c834 lists when the cursor reaches an object, not on the click). The dumps of u103 and u110 show nothing changed but Bella's object data word 50, which the listing's last check leaves clear.

Not replayed:

- The pie menus the cursor listed in seg4f to seg4h: Cassandra, and the aquarium, partly by hand. The recording cannot time them, and their dumps show nothing they would change: the selected Sim's word 50 is already clear.
- A pie menu does not open while the game is paused by key p (seg4d, seg4e), and none was picked from (seg4h). So there is no order to replay.

## Decision 2: `Lot::refresh_animator` replays a refresh the recording does not explain

Between seg4a's updates 2692 and 2693, the original refreshes Mortimer's animator (0x58da12 with 0). No input of the recording explains it. The refresh reads the clock one step ahead, ends his clip before his next script, and moves his whole clip chain a tick earlier for good. Without it, the lot stream differs from u2694.

Ruled out as the cause:

- the indicator queues (Mortimer selected, no date);
- portrait invalidation (none in range);
- the other Sims' primitives in u2693;
- the first draw;
- the censor pass (it only reads);
- the dialog's 3D head (dialogs only);
- the per-frame refresh: frame 2662 has the same setup, and there the original does not refresh;
- a pie menu listing by Mortimer on himself or on the piano (`Lot::pie_menu` refreshes no animator);
- reselecting him.

What the recording does show is that the same update starts the frame-time draws from the global stream (residual 2). That stream's first move is 360 draws in the frame after u2692. So the refresh is presentation's, most likely an effect drawn on Mortimer from then on, and it is not ported.

`Lot::refresh_animator(person)` makes the refresh between steps, returning the sounds its clip events play, as `Interpreter::refresh_animator` does for a deselected Sim. The test gives it before u2693 (`REFRESHED`). A host of its own play has no use for it.

## Decision 3: the portal's instance list is held, and the trip does not carry it yet

The original keeps a type's instance list in the game, not the lot (the registry by definition, +0x70). A load's clear deletes the objects without dropping the lists (0x44279a), and a read appends each object it makes, in registration order (0x445857). So, back home after Scenario 2's trip, the portal's list is in registration order, where the port, loading the lot afresh, builds it in ID order. Set To Next mode 4 then picks another portal.

`World::reread_instance_lists` builds the lists as such a read leaves them, and `Lot::hold_instance_lists(types)` gives a lot the lists of `types`. The test holds the portal's (object 6's type) on the home lot as the return loads it, before any update (`scenario2::trip_home` with `hold_portal`). It must be then: an object made later goes to the head of the registration order, where a read would not have put it.

Carrying the lists across a trip would need them in `TravelSession` and the travel envelope. That is a format change this record does not make. It is left to a follow-up, with this test to show it.

## Residuals

1. **Mortimer's refresh at seg4a u2693** (Decision 2): replayed through `Lot::refresh_animator`, cause not ported.
2. **The global stream**: nothing on the lot draws from it all night, in ours or the original. The original's moves only in the frames it draws: 53 moves, each right after a frame the recording noted:
   - seg4a u2693 to u3186: about 370 draws a frame;
   - seg4a u3816 to u4918 and u8566 to u8806: 6 to 250 a frame;
   - seg4j u772 to u1072: 120 to 160 a frame, and 5,940 in the frame of the Help topics window (u862);
   - seg4k u151 to u271: about 120 a frame.

   That is presentation. Ours stays at 11,154,055 and the test pins that.
3. **Mortimer's object data word 50**: the checks' mark. Each check clears it before its check tree runs, and reads it only right after (`autonomy.rs`, `Machine::autonomy_allows` and `Machine::check_chosen`). The original clears it between seg4a's dumps of u11500 and u12000, with no input the recording shows and no check of Mortimer's in ours there. He is playing the piano throughout, and the lot stream is the same. Mortimer is selected, and the cursor stays where seg3u left it. A listing as his piano animation moves him under the cursor would leave it clear. That would be presentation-timed (0x48c834 lists whenever the object under the pointer changes). His own checks set it again by seg4j, after which every dump matches in full.
4. **The Help topics window** stopped the lot's updates at seg4j u861, until OK was clicked by hand. The recording counts updates, so the replay has no gap to fill.
5. **A marker put in a person's head, and the person's animator.** The disassembly reads as if every put of an interface marker into a person's head is followed by the person's animator refresh with 0:
   - the selected Sim's indicator: 0x4477ae;
   - a date: 0x446b9e and 0x44751a;
   - a star: 0x446e9a, 0x447190 and 0x447d02;
   - the selection's move: 0x4468b3.

   The person's class (vtable 0x667378, function +0x2c at 0x4594de) returns the person, and virtual function 0x54 (0x58da12) refreshes it. Ported, it changes no recording here: Scenarios 1, 2 and 4 match with or without it. It does change the strict `OLD_TOWN_69` and `IMPORTED_69` hashes, the Goth house's load-to-first-tick state and a selection fixture, none of which this record may move. So it is not ported. A follow-up should settle it against a recording that tells it apart.
