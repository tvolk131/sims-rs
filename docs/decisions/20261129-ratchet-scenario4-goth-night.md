# Scenario 4 in the ratchet: the home lot into the night; the house panel counts every indoor room

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/tests/ratchet.rs`, `ratchet.txt`
  - `crates/sims-game/src/game/commands.rs`: `Game::live_panel`
  - `crates/sims-ui/src/house.rs`: `House::read`
- **Track:** Game parity wave, Scenario 4 visual parity.
- **Recording:** the Scenario 4 capture (private). It continues the Scenario 2 recording's trip home, as in [the Scenario 4 parity record](20261129-scenario4-goth-night-parity.md).

No snapshot, store, envelope or protocol format changes. `Game::live_panel` is new.

The ratchet goes from 16 scenes to 21. No floor is lowered: the 16 earlier scenes keep their hashes and floors.

## Result

| scene | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- |
| `night-interior-1` (new) | 99.67% | 99.85% | 98.63% | 59.22% | 99.81% |
| `pie-open-a` (new) | 99.08% | 99.35% | 97.74% | 76.91% | 99.25% |
| `panel-job` (new), before Decisions 2 and 3 | 94.00% | 93.42% | 88.68% | 0.00% | 99.30% |
| `panel-job` (new) | 97.78% | 97.80% | 95.62% | 0.00% | 99.30% |
| `panel-house` (new), before Decisions 2 and 3 | 91.53% | 90.82% | 84.49% | 0.00% | 98.61% |
| `panel-house` (new) | 98.49% | 98.92% | 95.31% | 0.00% | 99.79% |
| `panel-needs-exact` (new), before Decisions 2 and 3 | 91.95% | 90.71% | 85.42% | 70.00% | 99.68% |
| `panel-needs-exact` (new) | 99.10% | 99.05% | 98.43% | 70.00% | 99.68% |

Two runs give the same hashes. Every scene's streams hold in strict mode.

## Decision 1: the trip home's leg runs on through Scenario 4

The Scenario 4 recording starts from the Scenario 2 recording's last handoff on the home lot (house 5). So the ratchet's last leg of the Scenario 2 recording does not end at the return: it runs on through the 11 Scenario 4 segments. The leg's updates are the return's 52, then each segment's:

| segment | leg update its first update follows |
| --- | --- |
| seg4a | 52 |
| seg4b | 13319 |
| seg4c | 13634 |
| seg4d | 13807 |
| seg4e | 13899 |
| seg4f | 14081 |
| seg4g | 14714 |
| seg4h | 15190 |
| seg4i | 15837 |
| seg4j | 16094 |
| seg4k | 17555 |

**Inputs.** The leg replays what the recording did and what the parity record found it to mean:

- a refresh of person 21's animator at update 2745;
- the view turned to rotation 0 (13343);
- person 18 selected (13441), and later person 16 (14794);
- the pauses and unpauses the recording's key presses made;
- person 18's pie menu on person 21 listed (13744).

Four inputs are new to the ratchet: `Select`, `Rotate`, `List` and `Refresh`. `Select` fails the replay unless the lot then has that person selected.

**Held instance lists.** The parity record found that the original keeps one object type's instance list as it was across the trip home (`hold_instance_lists`). A leg can now name such objects (`held_lists`). The home leg names object 6, and the replay holds its type's list on the lot the trip reaches, both when it opens a replay and when a trip arrives.

**Answers.** The dialogs the game's timer closed are answered as the recording left them (none pressed): six on the leg, at updates 2534, 2565, 4788, 6786, 10824 and 13319.

So a segment's update *n* is leg update offset + *n*: seg4b's update 216 is leg update 13535.

**Checks.** Besides the return's checks at updates 1 and 18, the leg checks the tick and the three streams at nine updates: 2744, and the update each of seg4b, seg4c, seg4d, seg4g, seg4h, seg4i, seg4j and seg4k starts from (the last of the segment before, where the capture handed off). The segments seg4e and seg4f are covered by the next check, at seg4g's first update. From update 2745 on, the checks and scenes skip the global stream (`global_from`). This is where the original's frames start to draw from it, the interface's draws that the port does not model.

**Frames.** The leg gives the updates after which the original drew a frame (693 in all), from the capture's frame hook. The replay stops at the last scene (leg update 18379, inside seg4k), so the table's last 17 entries are not reached; they are kept so the table is the capture's whole. The Help window in seg4j stops the lot's updates while frames go on. So one update can be followed by several frames, and the self-check now asks only that the frames do not go back.

**What the replay does not read.** As before, the archive and frames are in `SIMS_RATCHET` and the source. The replay does not read `SIMS_SCENARIO4_CAPTURE`. Without `SIMS_RATCHET` it skips.

**Temporary folders.** The archive is unpacked into a `TempDir` whose `Drop` removes it. The ratchet run leaves nothing in `$TMPDIR`. With `SIMS_INSTALL` set, three other `sims-game` tests (`ui_oracle_tour`, `ui_wave2_snapshots`, `downtown_arrival`) leave 16 folders a run, as on main; see the residuals.

## Decision 2: a scene can name its live-mode panel, a pie press and the pointer's path

Three optional scene settings are new:

- **`panel`** (only with `strip = yes`): the live-mode panel the strip shows (needs, interests, relationships, personality, job, gifts or house). The scene opens it with its own button, as the player does, and fails if it does not open.
- **`pie`** (only on a recording): the point the player pressed to open the selected Sim's pie menu on the object under it. The scene presses there, requires a menu to open, draws the frame, then closes the menu. The recording's menu stayed open longer, and no entry was picked from it.
- **`pointer`** (only on a recording): points the pointer moves to, in order, before the frame.

The cutaway opens the last rooms the pointer passed over, as well as the selected Sim's room. A scene's camera starts with none. The original's pointer passed over the living room in seg4h (moves to 250 300 and 248 312), before the presses on the panel's buttons, which do not move the cutaway. Its screenshots after that keep the living room's front walls cut away. Without `pointer`, ours kept them up, which was the largest part of what the three panel scenes lost.

The path's lot points must have no object under them. Reaching an object lists the selected Sim's pie menu on it, which changes the lot. So the scene fails if a point is on one, or if a menu is listed after any move. The scenes use a bare floor point of the living room (200 290) for the moves the original made over the fish tank. `panel-needs-exact` also passes over the lawn at 398 466, where the original's pointer was when the Help window's OK was clicked. Each path ends on the panel, where the original's pointer rested.

**What a scene does for its frame goes back.** After the frame, the scene:

- closes the pie menu it opened;
- reopens the panel shown before it, if it showed another;
- takes the pointer off the view;
- puts back the view's rotation and centre.

The pointer is taken off before the panel's button is pressed, so the frame that press draws lists no menu. The scene then fails if the tick or any of the three streams moved since its check. Scenes that no recording reaches also show their panel again after the frame.

The pixel classes are read after this. A pie menu takes every press while it is open, so it is not counted as panel: its pixels go to the classes of what they cover, and the frame's class and hash cover them. Opening the pie menu runs its entries' checks on the lot, as the original's press did. The original pressed earlier in seg4h, its script waiting 150 steps before the screenshot, and its menu stayed open until seg4j. The checks after the scene still hold.

## Decision 3: the house panel counts every indoor room

The house panel's facts (square feet, bedrooms, bathrooms) come from `0x416622`. It walks the rooms and counts each one that is indoors (`0x46876f`) and whose word `+0x34` is not zero.

The port read `+0x34` as the room's mark to be counted again (`Room::dirty`), so it counted only the rooms still marked. That mark is the byte `+0x70`:

- `0x466b55` sets it.
- The room update `0x466c3c` tests it and clears it (`0x466cbe`, `0x466d06`).

The word `+0x34` is set to 1 when a room is made (`0x467077`) and again whenever the update counts it (`0x466d0a`). The count zeroing (`0x4678b7`) clears it only on the way, and its caller sets it again at once. So every room the lot holds passes the test.

`House::read` now counts every indoor room. This supersedes the facts' room test in [the house panel record](20261115-house-panel-size-yard-and-facts.md). On the home lot at `panel-house` that gives 1836 square feet, 2 bedrooms and 1 bathroom, as the original shows. The Size gauge follows. Before, ours showed 1008, 1 and 0. The unit test now keeps a room the last update counted and left unmarked, and counts it.

## Decision 4: which screenshots, and which updates

Each scene is the update the capture logs for its screenshot:

| scene | segment, update | leg update | tick | paused |
| --- | --- | --- | --- | --- |
| `night-interior-1` | seg4b, 216 | 13535 | 114728 | yes |
| `pie-open-a` | seg4h, 350 | 15540 | 116018 | no |
| `panel-job` | seg4j, 383 | 16477 | 116955 | no |
| `panel-house` | seg4j, 666 | 16760 | 117238 | no |
| `panel-needs-exact` | seg4k, 824 | 18379 | 118724 | yes |

The camera is the same in every scene: medium zoom, rotation 0, level 1, origin 343 −508 (the capture's scroll x minus 1), cutaway, the strip open. The paused scenes leave out the pause notice and the pause button, as every paused scene does.

**Not added:**

- **The Help window over the house panel.** The window is pinned by its own oracle test (see the Help Topics record). Adding it here would need a scene setting that opens and closes a modal for the frame only.
- **The other screenshots.** They show no pie (the paused and the early pie attempts), repeat a scene, or were taken over long windows.

## Residuals (for other owners)

- **`sims-ui`, need-bar trend arrows.** Still frames at clock 0 draw none; the original's do.
- **The living room's floor at `panel-job`.** At 10:20 PM the original draws it brighter than ten minutes later at `panel-house`, where ours matches it. Ours draws it the same at both. Not traced; counted. Later explained by the frame tick: see `20261130-pie-head-and-lighting-parity.md`.
- **People and the plumb bob.** Walkers' positions and animation phases differ in the scenes taken over several ticks (`panel-job`, `panel-house`: people 0.00%).
- **The panel's clock.** At `panel-house` the original shows 10:29 and ours 10:30.
- **The need bars.** A few pixels differ at the bars' ends (one dark pixel in ours on the Room bar). Not attributed.
- **The lawn.** A one-step speckle on some tiles near the house. Not attributed.
- **Test temporary folders.** With `SIMS_INSTALL` set, `ui_oracle_tour`, `ui_wave2_snapshots` and `downtown_arrival` leave 16 folders in `$TMPDIR` a run. Not changed here.
