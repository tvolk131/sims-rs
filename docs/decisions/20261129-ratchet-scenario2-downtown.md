# Scenario 2 in the ratchet: Downtown lot 21, the clothing shop, the trip home; the floor-up button

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/tests/ratchet.rs`, `ratchet.txt`
  - `crates/sims-ui/src/hud.rs`: `CameraState::floor_up`
  - `crates/sims-viewer/src/hud.rs`: the viewer's camera leaves it enabled
  - `crates/sims-game/src/hud.rs`, `game/commands.rs`, `game/pointer.rs`: the floor-up state and the floor moves
- **Track:** Game parity wave, Scenario 2 visual parity.
- **Recording:** `goth-downtown-date-outfit-20261127` (private), as in [the Scenario 2 parity record](20261129-scenario2-downtown-and-outfit-parity.md).

No snapshot, store, envelope or protocol format changes. `CameraState` gains a field (`floor_up`, `true` in its default), and `Game::floor_up_enabled` is new.

The ratchet goes from 12 scenes to 16, and no floor is lowered:

- The 8 Goth house scenes and `home-1002-after-portal` keep their hashes and floors.
- The three lot 96 scenes change only in the floor-up button (Decision 2). They are re-pinned with their floors raised.

## Result

| scene | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- |
| `lot96-fair-1016` before | 99.77% | 99.89% | 99.88% | 65.11% | 99.71% |
| `lot96-fair-1016` after | 99.82% | 99.89% | 99.88% | 65.11% | 99.92% |
| `lot96-vendor-1031` before | 99.50% | 99.78% | 99.73% | 38.25% | 99.45% |
| `lot96-vendor-1031` after | 99.54% | 99.78% | 99.73% | 38.25% | 99.65% |
| `lot96-vendor-1046` before | 99.32% | 99.75% | 99.61% | 25.95% | 99.23% |
| `lot96-vendor-1046` after | 99.37% | 99.75% | 99.61% | 25.95% | 99.43% |
| `downtown-bella-mortimer-near` (new) | 99.29% | 99.89% | 99.74% | 65.76% | 99.96% |
| `downtown-bella-mortimer-near-2` (new) | 98.53% | 99.34% | 99.61% | 34.90% | 98.95% |
| `downtown-post-outfit-sim` (new) | 99.28% | 99.99% | 98.39% | 94.20% | 99.31% |
| `downtown-home-after-return` (new) | 99.76% | 99.91% | 99.88% | – | 99.25% |

Two runs give the same hashes. Every scene's streams hold in strict mode.

## Decision 1: the replay runs the whole Downtown recording

The Scenario 1 replay knew one shape: a departure by the hole, then the trip home. The Downtown recording goes Lot 5 → 21 → 26 → 5. To replay it, the ratchet now has the following.

**How each leg is reached.** Each leg says how it is reached (`Via`):

- the departure (first leg only, checked);
- a trip on, through `travel_on_from_request`, with the host clock the destination's streams are seeded from;
- the trip home.

**The trip request.**

- It can come from a tree (`from_tree`, so the trip home runs the rest of that tree).
- The home lot's action serial can be given, since no save holds it.
- Each leg but the last names the update that asks for the trip (`asks_trip_at`: 4040 on lot 21, 3688 on lot 26, 2492 on lot 96). The replay fails if the request first appears at any other update, or if no request has appeared when the leg leaves.
- The original runs on after a trip request until its shell leaves. So the replay steps the lot directly past the request (`Game::run` stops at it) up to the leg's `leaves_after`. No dialog or special panel is recorded there, so a step that shows one fails the replay.

**New inputs.**

- A pie entry by name (`Named`) or by routine (`Routine`).
- A cancel by action number.
**Special panels.** Each leg lists its special-panel answers by the update that shows the panel and the request it shows (`panels`). Nothing is queued: the lot asks, and the replay answers through `Game::answer_special_panel` as a click would, which replays the update.

- On lot 21, the map's lot picker (the Downtown picker) picks house 26 at update 4039.
- On lot 26, the first outfit editor (formal wear, for the traveler, person 739) takes the second outfit at update 1206. The second editor, the cab's wait, is the same request and is cancelled at update 2251.

The replay fails on any of these:

- a panel at another update;
- another request, such as a wardrobe for another Sim or mode;
- a panel that does not accept the answer;
- an answer whose panel ours does not show by its update.

**Self-checks.**

- Each leg but the last asks for a trip by the update it leaves after.
- No check, answer or panel comes after a leg leaves. Two panels may share an update; the list's order holds them to theirs.
- Every recording has a scene, and its last scene is on its last leg, so no leg is skipped.
- No scene comes after its leg asks for the trip. Past the request the replay steps the lot itself, without the game's refresh of the people and the lot's shape that a frame draws from.

**Frames.** A leg can give the updates after which the original drew a frame (`frames`, from the capture's frame hook): a frame's first draw snaps a walker's animation, so the lot's streams follow them.

- Lot 21's table fills the 97 updates the capture lost (2891 to 2987) with a frame every 30 updates, as around them.
- The strict checks at updates 4040 and 4069 hold with that.

**The global stream.** From `global_from` on, a leg's checks and scenes skip the global stream: from lot 21 update 1501 and lot 26 update 1206. These are the residuals the Scenario 2 parity record names, the original interface's draws that the port does not model. The tick, the lot stream and the C runtime stream are still checked.

**What the replay does not read.** The archive and the frames are in `SIMS_RATCHET` and the source. The replay does not read `SIMS_SCENARIO1_CAPTURE` or `SIMS_SCENARIO2_CAPTURE`: the run is the same with them set or unset. Without `SIMS_RATCHET` it skips as before.

**Temporary folders.** The archive is unpacked into a `TempDir` whose `Drop` removes it. A count of `$TMPDIR` before and after two runs was the same.

## Decision 2: the floor-up button is greyed where the upper level is empty

The original greys the panel's floor-up button on lots 96, 21 and 26, and not on the Goth house. Ours always drew it enabled.

The panel's update (`0x53ac5c..0x53ad36`) does the following:

- It selects floor-down at floor 1 and floor-up at floor 2.
- It always enables floor-down.
- It enables floor-up (the button's byte `+0x168`) when the lot's byte `+0x80` is set (`0x4cfab1`). In Build mode only (the controller's `+8` is zero, `0x416920`), the lot's byte `+0x81` (`0x4cfabd`) also enables it.
- If floor-up ends up disabled while the view is on floor 2, it moves the view to floor 1 (`0x4cee08(1, 0)`).

The lot is the world at `0x6e552c`. The room rebuild (`0x479d9a`) clears both bytes at level 2. It sets `+0x80` for the first level-2 tile, inside the lot's size, that has:

- a first object (`0x432500`, the object grid, array 103),
- a floor (array 101), or
- a wall cell with segments (array 102's first byte).

That is the check at `0x479efe..0x479f3e`. It sets `+0x81` from the tile flags it rebuilds for level 2 (`0x47aedf`, `0x47af54`).

**What the port does.** The floor-up rule is ported as follows:

- `upper_level_holds_anything` reads those three arrays as they are. It differs from the original's byte only for an object put on a bare upper-level tile since the rooms were last rebuilt.
- `floor_up_enabled` is that check in Live and Buy modes.
- The HUD's `CameraState::floor_up` carries it, and a disabled button gives no command.
- `Game::apply(Move::LevelUp)` does nothing while it is false. The original's PageUp sets the floor and its next panel update puts it back.
- Tab (`0x4d150c`) plays `UI_error` instead (`0x4d1524..0x4d156d`).

Unit tests cover:

- the button's enabled and disabled cells and commands;
- each array, a tile outside the lot's size, and a wall cell with styles but no segments;
- the modes.

**Not modeled:**

- **Byte `+0x81`.** In Build mode the button stays enabled. Reopen with Build mode on community lots or empty lots.
- **A view already on floor 2 when floor-up turns disabled.** It stays there until a floor move, where the original drops it at the next panel update. No scene reaches this.

## Decision 3: four scenes, the update chosen within the screenshot's window

The capture logs each screenshot's `before` and `after` moments. While the clock runs, the screenshot was taken somewhere in that window of updates:

- `bella-mortimer-near`: 1288 to 1302;
- `-near-2`: 1402 to 1411;
- `home-after-return`: 47 to 50.

Each scene is the update in its window whose frame matches best. For `home-after-return` that is also the update whose clock (1:37 PM) the original shows. `post-outfit-sim` is paused (its window is one tick).

The camera follows the convention: origin x is the capture's minus 1.

| scene | lot | update | zoom, rotation | origin | paused |
| --- | --- | --- | --- | --- | --- |
| `downtown-bella-mortimer-near` | 21 | 1288 | near, 2 | 1599 −2064 | no |
| `downtown-bella-mortimer-near-2` | 21 | 1409 | near, 2 | 1599 −2064 | no |
| `downtown-post-outfit-sim` | 26 | 1482 | medium, 0 | −145 −128 | yes |
| `downtown-home-after-return` | 5 | 47 | far, 1 | 183 −252 | no |

Only `downtown-post-outfit-sim` leaves anything out:

- **The pause notice and the pause button**, as in every paused scene.
- **The original's tooltip, 241 373 800 500.** It is Bella's description, shown for her portrait. The recorded click at (251, 527) leaves the pointer on the portrait, and ours draws no portrait tooltips.

`bella-centered` (lot 21, update 1215 to 1228) is not added: it is not one of the scenes asked for, and it shows the same view as the two near scenes.

**Left counted on purpose.** These are kept in the shares rather than left out:

- **The plumb bob** over the selected Sim, as in the Scenario 1 scenes.
- **The fountain** on the home lot.
- **The animation phases** of walkers and the bartender.

## Residuals (for other owners)

- **`sims-ui`, need-bar trend arrows.** Our still frames at clock 0 draw none; the original's do.
- **`sims-ui`, portrait tooltips.** Not drawn (Decision 3).
- **Lot 26, the flower display.** In `post-outfit-sim` the original draws it brighter. The recorded pointer never rests on it on lot 26 (the moves are dialog buttons and the panel), so a pointed highlight does not explain it. Unexplained; counted (objects 98.39%). Later explained as the pointed highlight after all, the outfit editor having been closed by hand; see `20261130-pie-head-and-lighting-parity.md`.
- **Home lot, the panel's funds.** After the return the original shows "$0", though the budget is 2268. Magic Town's later home shot shows the real funds. Unexplained.
- **Home lot, the portrait's action icons.** Drawn only by the original.
- **`near-2`'s panel (98.95%).** Beyond what `near` shares, it differs in the need bars (about x 538–700, y 537–597) and at x 100–144, y 543. Not yet attributed.
