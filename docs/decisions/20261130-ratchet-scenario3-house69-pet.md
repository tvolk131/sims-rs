# Scenario 3 in the ratchet: house 69 with its dog, and the funds box's change flash

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/tests/ratchet.rs`, `ratchet.txt`
  - `crates/sims-ui/src/hud.rs`: `Controls::funds`, `FundsShown`, `FUNDS_OLD_US`, `FUNDS_NEW_US`, `FUNDS_LIT`
  - `crates/sims-game/src/hud.rs`: the funds flash
- **Track:** Game parity wave, Scenario 3 visual parity.
- **Recording:** the Scenario 3 capture (private). It continues the Scenario 4 recording on the home lot (house 5), then opens house 69 from the neighborhood view, as in [the Scenario 3 parity record](20261130-scenario3-house69-pet-parity.md).

No snapshot, store, envelope or protocol format changes. In `sims_ui::hud`, `Controls` has a new field (`funds`), and `FundsShown` and three constants are new.

The ratchet goes from 21 scenes to 28. No floor is lowered: the 21 earlier scenes keep their hashes and floors.

## Result

| scene | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- |
| `pet-overview` | 99.87% | 99.91% | 99.86% | 55.59% | 99.99% |
| `pet-dog-near-1` | 97.55% | 96.78% | 99.31% | 2.97% | 99.39% |
| `pet-dog-near-3` | 97.65% | 96.77% | 99.23% | 98.73% | 99.38% |
| `pet-kneel` | 99.56% | 99.89% | 99.00% | 74.68% | 99.66% |
| `pet-kitchen` | 99.44% | 99.92% | 99.57% | 53.78% | 99.92% |
| `pet-groceries` | 99.60% | 99.94% | 99.74% | 78.43% | 99.23% |
| `pet-plate` | 99.37% | 99.93% | 98.91% | 63.97% | 99.33% |

Two runs give the same hashes. Every scene's streams hold in strict mode, the global stream included.

The dog standing (`pet-dog-near-3`, people 98.73%) shows that the pet's skeleton, coat, lighting and depth match. The carried groceries (`pet-groceries`) and the kneel (`pet-kneel`) draw in the original's order; what differs on the people there is listed under Residuals.

## Decision 1: a leg can be a house opened from the neighborhood view

The Scenario 3 recording does not travel to house 69. The player goes home to the neighborhood view and opens the house, and the game loads it in the same game as the legs before (`HeldGame`), from a house file no save wrote.

`Via::Load { crt, tree_bits }` is the new way into a leg. The replay:

1. reads the lot's snapshot from the recording's store, and requires that it has no saved lot;
2. loads `UserData/Houses/House69.iff`, which must be the snapshot's base house;
3. runs `Lot::load_in_game` with the neighborhood as the store holds it, the leg's frames, the C runtime stream the recording logs at the load (220836183), and the saved frames whose arena words had bit 15 set as the original read them (`tree_bits`, 73 entries, from the recording's entry dump).

The house-5 leg now ends at update 18847 (`leaves_after`), the end of seg4k (tick 119145), and gets a check there. It also gets the unpause the recording made at update 18427, after the last pause of seg4k, which it had never needed while its last scene was earlier.

Update 18847 is where the replay hands off, not where the recording left the lot. In the capture, seg5a runs house 5 on to tick 119265, and the player leaves it in seg5b, declining the save prompt, for the neighborhood view (seg5c). The replay skips those segments and loads house 69 from house 5 as it stood at 18847. Every check on house 69 still holds all three streams, so nothing the skipped updates changed reaches house 69 in a way the streams measure.

The checks on the legs are stricter now:

- **Trips.** Along a recording, `Via::On` and `Via::Home` need a trip under way, and `Via::Load` needs none, since the neighborhood view is reached only from home. The self-check walks the legs for this. The replay holds the trip's session only from the departure to the trip home, and refuses a trip on or home without one.
- **Leaving.** A leg reached by `Via::Load` must follow one that asked no trip. No check, answer, panel or input may come after the update a leg leaves after, and no scene either. The replay also requires the departing lot to stand at that update before it hands the game on.
- **The last leg.** Every input must come by the last scene, like the checks, answers and panels, or the replay would skip it. So the recording's last unpause on house 69 (update 15326, after `pet-plate`) is left out of the leg.

## Decision 2: the house-69 leg replays the player's input, pie menus included

The leg's update *u* of a segment is *u* plus the updates of the segments before it:

| segment | offset |
| --- | --- |
| seg5d | 0 |
| seg5e | 210 |
| seg5f | 766 |
| seg5g | 1296 |
| seg5h | 1486 |
| seg5i | 2058 |
| seg5j | 2658 |
| seg6e | 12381 |
| seg6f | 13031 |
| seg6g | 14691 |
| seg6h | 14731 |

The table above is a sample; the leg's comments give every input's segment and update.

**Inputs.** As the sims-vm replay of the same recording does (`tests/integration/scenario3.rs`):

- the pauses and unpauses (key p): 30 pauses and 29 unpauses, the recording's last unpause being left out (see Decision 1);
- the selections from the portraits (`Select`);
- the animator refreshes no input explains (`Refresh`);
- the pie menus listed (`List`), the entries the pointer passed over (`Highlight`) and the entries picked (`Pick`);
- the two queued actions the player cancelled from the action queue in seg5u (`Cancel`, by the action's ID).

`Highlight` and `Pick` are new. They name the entry by its routine in the menu the last `List` made. That listing must be for the same person, and a pick uses it up, as the menu closes. `Pick` fails the replay unless the lot queues the action.

**Answers.** The load's dialog (update 3, object 3) is answered with its second button and no press, as the sims-vm replay answers it.

**Checks.** The leg checks the tick and the three streams at update 1 and at the end of each segment through seg6g. The global stream holds throughout (`global_from: None`). The interface's draws from it on this lot come from inputs the replay makes: listing the dog's pie menu draws six numbers and highlighting one of its entries (routine 8290) one, as the Scenario 3 parity record found. So the `List` and `Highlight` inputs are needed for the stream checks, not only the picks.

**Frames.** The leg gives the 556 updates after which the original drew a frame, from each segment's frame watch.

## Decision 3: which screenshots, and which updates

Each scene is the update the capture logs for its exact screenshot. All are paused, at level 1, with the walls cut away, and leave out the pause notice and the pause button.

| scene | segment, update | leg update | tick | camera | strip |
| --- | --- | --- | --- | --- | --- |
| `pet-overview` | seg5d, 127 | 127 | 227328 | far, rotation 3, origin 815 −269 | closed |
| `pet-dog-near-1` | seg5f, 164 | 930 | 227951 | near, rotation 3, origin 2063 −1826 | needs |
| `pet-dog-near-3` | seg5f, 435 | 1201 | 228132 | near, rotation 3, origin 2063 −1826 | needs |
| `pet-kneel` | seg5j, 234 | 2892 | 229463 | near, rotation 3, origin 2063 −1890 | needs |
| `pet-kitchen` | seg6e, 475 | 12856 | 237721 | near, rotation 0, origin −113 −854 | needs |
| `pet-groceries` | seg6f, 728 | 13759 | 238454 | near, rotation 0, origin −113 −854 | needs |
| `pet-plate` | seg6h, 543 | 15274 | 239569 | near, rotation 0, origin −113 −854 | needs |

The origin is the capture's scroll x minus 1, as for every scene.

## Decision 4: a change of the funds flashes the funds box

At `pet-groceries` the original's funds box shows the old amount (1358) in cyan, while ours showed the new one (1348) in green. The money was spent at the same update in both: the streams hold. At the next screenshot, 43 updates later, the original shows 1348 in green.

The control panel's update (`0x53aeb4..0x53b03b`) runs a small state machine in `[panel + 0x17c..0x194]` whenever the funds' text changes:

- **State 0.** A text that differs from the box's keeps the old text in the box, stores the new one (`[+0x194]`), lights the box (`0x5e480a(1)`) and arms a deadline 250 ms on (`[+0x18c]` = 250, set at `0x537fcd`). This is state 1.
- **State 1.** At the deadline the box takes the stored text and a new deadline 200 ms on (`[+0x190]` = 200, `0x537fd7`). This is state 2. Before it, a change only replaces the stored text.
- **State 2.** At the deadline the box goes back to its own color (`0x5e480a(0)`) and to state 0. Before it, a change goes into the box at once.

An empty text, in the box or new, goes into the box at once and ends in state 0 (`0x53b020`). The clock is the game's milliseconds (`[0x6e54e0]`).

The update runs only under the flag `0x4000`, which marks a funds update: the funds' text is rewritten only while it is set (`0x4ce88d` -> `0x4cecf5`). The flash keeps it set while it runs (`0x53af4c`) and clears it at its end (`0x53af96`). So a change on the update that ends state 2 is consumed there: the box keeps the amount before it, unlit, until the funds change again. The port treats a frame whose funds differ from the last frame's as a funds update.

The text is written from the funds capped at 9,999,999 (`0x4cecf5`, which also sets the update's flag `0x4000`), and is not capped below. So a change wholly above the cap changes no text and does not flash. The port's funds box now shows the capped amount too, flash or not; before, it showed any amount.

The game's HUD now runs this (`FundsFlash`) on its presentation clock and passes what the box shows to the layout (`Controls::funds`). The lit color is RGB565 `0x07FF`, measured on the capture. The next deadline joins the HUD's wakeups, and a due step marks the frame for drawing (through the clock controls' sync), since the flash steps when a frame is drawn. As with the need trends and the tips, a still frame (`clock_us == 0`) shows the funds as they stand and ends any flash, so the ratchet's frames, which have no milliseconds clock, are unchanged. The capture does not log the original's milliseconds clock per frame, so the ratchet cannot place a scene inside the flash's 450 ms. A game test and a layout test pin the steps and the colors.

## Residuals (for other owners)

- **The lawn's dither parity at near zoom.** At `pet-dog-near-1` and `-3` (surface 96.8%), the lawn's two dither halves are swapped over whole tiles above row 255 and row 383. The swapped areas run from a tile's top down to those rows, or to the top edge of the tile below. The far `pet-overview` shows short bands that are not on those rows. The original's grass tile (`0x49dacd`) clips each column to the port rectangle's top and bottom (`[0x6f0c10]`, `[0x6f0c14]`) and takes the parity from the clipped end. Many strip loops rewrite that rectangle (`0x4ad1f6..0x4b300d`), so which rectangle last drew a tile depends on the original's redraw history, which a still frame does not give. Clipping the port's columns to fixed 128-row strips left the near scenes unchanged and lowered the surface of twelve earlier scenes (`far-r1-cut-0816` from 99.93% to 97.23%) and of `pet-overview`, so it was not kept.
- **The expense balloon over the person.** At `pet-groceries` the original shows the money spent in a small box over the person's head, which stays for at least one more frame. It falls inside the pause notice's left-out rectangle, so it is not counted. Not ported.
- **Walkers' animation phase.** The dog walking at `pet-dog-near-1` (people 2.97%) and the visitor at `pet-overview` are in other phases of their walk cycles, as in the earlier Downtown and Scenario 4 records. Interpolating between frames was tried again (`pose_with_layer_interpolation`) and lowered the people class everywhere, as it did before.
- **The needs' trend arrows.** Still frames at clock 0 draw none, and the original's do (see the Scenario 4 ratchet record).
- **People.** Pixels differ by one or two RGB565 steps across the person in the kitchen scenes, from rasterizing. The plumb bob's spin phase differs.
