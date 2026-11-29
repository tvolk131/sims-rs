# Magic Town lot 96: terrain presets, trip scenes in the render ratchet

*Decided 2026-11-28.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/grass.rs`, `scene.rs`, `cache.rs`
  - `crates/sims-game/tests/ratchet.rs`, `ratchet.txt`
- **Track:** Scenario 1 (Magic Town lot 96 and the magic hole), visual parity.

No snapshot, store or envelope format changes. Every existing ratchet floor is unchanged, and the 8 Goth scenes still pass. The new API is additive: `Ground`, `palette_of`, `Column::rows_on` and the `Grass::ground` field. `Column::rows` and `palette` keep their meaning as the grass ground.

## Decision 1: the terrain presets (0x4c4648) are ported for the ground colours and the sun

The capture of Scenario 1 was compared against our render of the same lot at the same tick, pixel by pixel in 5-6-5. Before this change, lot 96's ground came out green; the original draws it in autumn browns. The terrain was 36.5% of the original on the surface plane.

Native, 0x4c4648 runs on every lot load and on every time-of-day change. It picks a preset from the house number and the time of day, and each preset writes four end colours (its fields +0x50 to +0x5c, the greenest and the brownest grass) that the palette builder widens into the shade ramps; the port keeps them in `Ground::ends`:

| houses | preset | when |
| --- | --- | --- |
| 28–29, 46–48 | sand, or sand after dark | day = time of day 0 |
| 40–42 | snow, or snow after dark | the same |
| 95–96 | autumn | always |
| 90–94 | dim | always |
| 99 | blue | always |
| any other | grass | always |

Two presets also set the sun-angle override that 0x49e45e reads: dim gives 0.1, 0.15, 0.2, 0.15 π for times of day 0–3 and 0 after them, and blue always gives 0.1 π. Every other preset leaves the override clear, so the light table uses the latitude as before.

Since the presets depend only on `(house, time of day)`, the port keeps no state for them: our VM updates the time-of-day global at the change, and `Grass::new` picks the preset with `Ground::of` from that global and the house number whenever the renderer rebuilds its grass. Each ground has its own lazily built palette and widened palette, and the grass cache key gains the house so a trip's lot does not reuse the home lot's columns.

**Not ported:** the 12 bytes each setter also copies to 0x6c6290 (autumn takes them from 0x6c62a8; nothing was found reading them), the two further palettes at +0xbc..+0xc8 (built at 0x49cc06 and 0x49cc22 for the tools' highlight colours, not the live view), and lot 99's per-tile test of its flag at 0x49cf26. Reopen when a scene shows a terrain colour these do not explain.

## Decision 2: trip scenes in the ratchet

*Superseded by Decision 4: the `trip` key is gone, and the lot 96 scenes now replay the recording in strict mode.*

A scene can now say `trip = magic-hole <house> <person> <home tick> <hour>`. The ratchet then:

1. opens the install's neighborhood with a new save store in a fresh temporary folder, removed afterwards, so the install is never written;
2. enters the Goth house and runs it to `<home tick>`;
3. sends `<person>` to `<house>` by the magic hole;
4. sets the lot's hour to `<hour>`, the same as the hour cheat: minute and second cleared, time of day updated.

All scenes with the same trip share one boot, in tick order. Goth scenes run first, so their order is unchanged. Each trip scene puts the view's rotation and centre, which the simulation reads, back after its frame, so one scene's camera does not steer the next. A trip scene may not use `paused_ticks`, and runs at least one tick: the drawn lot takes up the set hour on the next tick.

- **Play mode.** The trip boots in play mode. Strict mode stops the destination at tick 1001: an animation that two expansion packs define differently is picked, and choosing between them needs the animation library. Reopen when that is ported.
- **The hour.** Our VM's magic-hole arrival lands at night. The original arrives at 10:00, so the scene sets hour 10. This works around a `sims-vm` gap (below); reopen when the arrival time is fixed, and drop the hour from the scene.

## Decision 3: three lot 96 scenes, and what they leave out

*The numbers and the queue tab are updated by Decision 4.*

| scene | our tick | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- | --- |
| `lot96-fair-1016` | 486 | 98.02% | 99.22% | 98.09% | 2.43% | 96.68% |
| `lot96-vendor-1031` | 942 | 98.04% | 99.13% | 98.14% | 1.67% | 96.69% |
| `lot96-vendor-1046` | 1395 | 97.72% | 98.94% | 97.96% | 2.39% | 96.27% |

All three are far zoom, rotation 0, level 1, walls cutaway, paused, with the strip open as in the capture. The frame was 51.3% before the presets, with the lot booted directly; after them, 89.2% that way, and 95.4% booted by the trip at hour 10.

Each scene leaves out the pause notice and the pause button: our VM's pause timing differs and the blink phase is not part of the render. The rest:

- **The fair scene leaves out the ride.** In that segment only, the original draws every tile of one multi-tile ride brightened by about +2.5/+5/+3 in 5-6-5 (about +22 per 8-bit channel). Ours draws the exact palette colours, and the room's light is full. The ride is not brightened in the later shots of the same lot, so this looks like a hover highlight under a pointer the capture did not record. **Unverified**: reopen once the harness records the pointer.
- **The vendor scenes leave out the queue tab.** It holds the interaction queue and a $5 balloon from a purchase our sim has not made at that tick. This is simulation state, not rendering.

The low people share is simulation state too: people and townies stand elsewhere, and one object's dynamic-sprite flags differ. None of it is a render difference.

## Pie heads

Our pie on the vendor cart at tick 676 matches the original's head and backdrop pixel for pixel. Neither magic-hole shot in the capture shows a pie, so there is nothing to compare there.

## Left for other owners

*The first three are fixed by #523 (Decision 4).*

- **`sims-vm`, arrival time:** the magic-hole arrival lands at hour 19 (time of day 2). The original lands at 10:00. `arrival_time` in `travel.rs` gives 13:00–14:59.
- **`sims-vm`, the home lot after the trip:** loading the Goth house saved during or after the trip fails. The traveller's restored animation layer reaches a timed event in the load's skin update (0x5992b3), which is not ported. This blocks the home scenes (buy mode after the hole, and the paused shot later that day).
- **`sims-vm`, strict mode:** the animation picked at tick 1001 on lot 96 (Decision 2).
- **`sims-ui`:** on a community lot the original greys out the Buy and Build buttons; ours leaves them enabled. The original's pie labels have a dark drop shadow offset down and right; ours have none.

## Reference frames

The three reference frames are private and are not committed. They sit in the ratchet's asset folder (`SIMS_RATCHET`) next to the Goth frames. With `SIMS_RATCHET` unset the test skips, as before (CI has no assets). Once it is set, every scene's reference frame must be there; a missing one fails the run.

## Decision 4: replay the recording, in strict mode (after #523)

*Added 2026-11-28.*

#523 fixed the strict-mode stop at tick 1001 and the home lot's load after the trip, and matched every update of lot 96 to the recording. Its arrival cleanup and the C runtime stream it carries moved the three `trip` scenes below their floors. Re-pinning the `trip` scenes would have kept a boot that differs from the original (play mode, the hour set by hand). Instead, the scenes now replay the capture itself, the way #523's test does:

- A scene says `recording = magic-town-portal <house>`. The test's `RECORDINGS` table holds the rest. The save archive is `magic-town-portal-after-departure.tar` in `SIMS_RATCHET`, the capture's `UserData` at the departure, with its SHA-256 pinned. The table also gives the host clock, the C runtime stream at the departure, the trip request's fields, and each lot's (leg's) inputs, dialog answers and the update its Go Home comes in.
- The archive is unpacked into a new temporary folder, removed afterwards, and imported into a save store of its own. The replay enters the Goth house, departs from the trip request, and runs lot 96 in strict mode. It applies each recorded input at its update: the options panel for one update, the pauses, the food cart and the hole. At update 2492 it returns home with `return_from_request` and runs the home lot.
- A scene's `streams` (world tick, lot, global and C runtime streams) must equal the recording's at its update, or the run fails. Each leg also has checks that must hold: lot 96 at update 2492, the home lot at updates 1 and 2. The play-mode boot and the hour are gone.
- Each leg says up to which update our lot is known to stay in step with the recording: all of lot 96, the home lot through update 2. A scene in that window must give `streams`, and one after it may not. Removing a scene's `streams` therefore fails the manifest instead of silently dropping the check.
- A dialog with a choice is answered from the leg's table, in order, each answer naming the update the dialog is shown in and the object that asks. A dialog that is not the table's next, or an answer whose dialog ours does not show by its update, fails the replay. No lot gets scripted answers (the destination departs with none), so no choice is answered behind the table's back. One-button notices take their only button, as the player's did.
- Each replay takes the recording's preferences (`UserData/Options.iff` in the archive), not the install's. Free Will steers the simulation and Shadows the drawing.
- The test checks its own archive reader on archives it builds: a member outside the folder, one running past the end, and an end that is not two zero blocks with zero padding are all refused.

### Lot 96: the re-pin

| scene | update | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- | --- |
| `lot96-fair-1016` | 530 | 98.11 → **99.37** | 99.24 → 99.89 | 98.09 → 99.88 | 2.31 → 65.11 | 96.68 → 97.88 |
| `lot96-vendor-1031` | 1072 | 97.94 → **99.12** | 99.00 → 99.78 | 98.10 → 99.73 | 0.93 → 38.25 | 96.69 → 97.65 |
| `lot96-vendor-1046` | 1617 | 97.71 → **98.94** | 98.95 → 99.75 | 97.74 → 99.61 | 0.64 → 25.95 | 96.27 → 97.43 |

The "before" column is the `trip` boot on main after #523, which is below the floors of Decision 3. Every floor rose (`SIMS_RATCHET_UPDATE=1`); none was lowered. The 8 Goth scenes are untouched: same hashes, same floors.

- **The queue tab now matches** pixel for pixel in all three scenes, so the vendor scenes no longer leave it out.
- **The ride stays left out** in the fair scene. It is still brightened in the original, about +19 per channel; 59% of its pixels match.
- **The walkers' poses still differ**, which is most of the people share left. Drawing one update earlier made them worse (fair 59.27%). Honouring each animation layer's interpolation flag also made them worse (the bench scene went from 99.67% to 71.63%). Our people are at the right spots, but a walk cycle's frame differs. This looks like the original's real-time animation phase between updates, which the capture cannot reproduce. **Open.**
- The rest is small: tree tops and ground leaves at the fair's right edge, the beanstalk's top, and the panel. On the panel, the original greys Buy and Build on a community lot, and its need bars have trend arrows (`sims-ui`).

### The home lot after the trip: `home-1002-after-portal`

The seg1s shot `home-later-paused` (AM 10:02, update 408 of the home lot) is now a scene: frame 99.15%, surface 99.31%, objects 99.40%, people 0.00%, panel 99.13%. Our home lot matches the recording for updates 1 and 2 (the leg's checks).

At update 3 the original shows the Help System's Yes/No, answered No, and draws its next lot number at update 6. Ours shows no dialog and draws that number at update 3. The scene therefore has no `streams`, and its people stand elsewhere. The house, the hole by the porch, the terrain and the 10:02 light match.

It leaves out the pause notice, the pause button and the queue tab. Our Sim has queued an action the original's has not; that is simulation state. The surface differences left are faint bands of grass noise along the lot's front edge and at tree bases.

**Not added:** seg1d2 `hole-buy-mode` (tick 90728). It comes before the trip, after segments whose inputs were given by hand and not recorded, and no save was snapshotted near it. The nearest is seg1b's, at tick 89123. It cannot be replayed to the shot's state.

### Left for other owners

- **`sims-vm`, the home lot after the trip:** the Help System's question at update 3 after the return (above). Once our lot asks it, give the scene the recording's streams: `94811 2695357782 3202590978 968249527`.
- **`sims-ui`:** Buy and Build greyed on a community lot, the needs' trend arrows, and the pie labels' drop shadow (listed above).

## Decision 5: hold the home scene to the recording (after #526)

*Added 2026-11-28.*

#526 showed the premise above was wrong: our home lot does show the Help System's question. What differed was the house as the departure froze it. With frozen travelers and Generic Sims Call 42, sims-vm's replay of seg1s matches the recording through update 408.

- **Every dialog asks, notices too.** The return resumes the answers the home lot held at the departure. The replay enters the Goth house with `[3]`, which its load leaves unused, so that 3 answered the question behind the table's back. Each leg's lot now starts with an empty explicit replay (`Lot::replay_dialogs(&[])`), so every dialog, a one-button notice included, stops the lot. The leg's `answers` list each one with its update and caller, which the replay checks before answering. A dialog not next in the list fails the run, and so does an answer whose dialog ours does not show by its update. An answer after the leg's last scene is refused, since it would never be checked. The answers follow #526: the question at update 3 (status 3) and the notice at update 31 (status 2) are answered as the window answers, with the button's bitmap published to global 12 (`Game::answer`). The four notices at update 101 (status 2) are answered with no bitmap (`Lot::answer`). The next frame reads the dialogs afresh, so no stale dialog is drawn.
- **Every recording scene gives `streams`.** The window rule (`matches_through`) is gone: `recording` and `streams` go together.
- **`home-1002-after-portal` re-pinned** with `streams = 94811 2695357782 3202590978 968249527`. The queue tab now matches pixel for pixel, so it is no longer left out. Every floor rose, none was lowered, and the 8 Goth and 3 lot 96 scenes are untouched (same hashes, same floors).

| scene | update | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- | --- |
| `home-1002-after-portal` | 408 | 99.15 → **99.45** | 99.31 → 99.48 | 99.40 → 99.79 | 0.00 → 82.84 | 99.13 → 99.34 |

The sims-vm follow-up listed under Decision 4 is closed.
