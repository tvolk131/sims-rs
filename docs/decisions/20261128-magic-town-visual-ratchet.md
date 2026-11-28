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

A scene can now say `trip = magic-hole <house> <person> <home tick> <hour>`. The ratchet then:

1. opens the install's neighborhood with a new save store in a fresh temporary folder, removed afterwards, so the install is never written;
2. enters the Goth house and runs it to `<home tick>`;
3. sends `<person>` to `<house>` by the magic hole;
4. sets the lot's hour to `<hour>`, the same as the hour cheat: minute and second cleared, time of day updated.

All scenes with the same trip share one boot, in tick order. Goth scenes run first, so their order is unchanged. Each trip scene puts the view's rotation and centre, which the simulation reads, back after its frame, so one scene's camera does not steer the next. A trip scene may not use `paused_ticks`, and runs at least one tick: the drawn lot takes up the set hour on the next tick.

- **Play mode.** The trip boots in play mode. Strict mode stops the destination at tick 1001: an animation that two expansion packs define differently is picked, and choosing between them needs the animation library. Reopen when that is ported.
- **The hour.** Our VM's magic-hole arrival lands at night. The original arrives at 10:00, so the scene sets hour 10. This works around a `sims-vm` gap (below); reopen when the arrival time is fixed, and drop the hour from the scene.

## Decision 3: three lot 96 scenes, and what they leave out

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

- **`sims-vm`, arrival time:** the magic-hole arrival lands at hour 19 (time of day 2). The original lands at 10:00. `arrival_time` in `travel.rs` gives 13:00–14:59.
- **`sims-vm`, the home lot after the trip:** loading the Goth house saved during or after the trip fails. The traveller's restored animation layer reaches a timed event in the load's skin update (0x5992b3), which is not ported. This blocks the home scenes (buy mode after the hole, and the paused shot later that day).
- **`sims-vm`, strict mode:** the animation picked at tick 1001 on lot 96 (Decision 2).
- **`sims-ui`:** on a community lot the original greys out the Buy and Build buttons; ours leaves them enabled. The original's pie labels have a dark drop shadow offset down and right; ours have none.

## Reference frames

The three reference frames are private and are not committed. They sit in the ratchet's asset folder (`SIMS_RATCHET`) next to the Goth frames. With `SIMS_RATCHET` unset the test skips, as before (CI has no assets). Once it is set, every scene's reference frame must be there; a missing one fails the run.
