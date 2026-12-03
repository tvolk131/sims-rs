# Game and viewer 1.91 residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` (not `tests/ratchet.txt`) and
  `crates/sims-viewer/` only.
- **Amends:** the Residuals of
  - `20261202-vm-and-game-191-cross-crate-followups.md` (#700: `/` and
    `?`),
  - `20261202-ui-and-render-191-parity-residuals.md` (#698: picking on
    level 2),
  - `20261202-content-and-people-191-followups.md` (#694: the person
    depth doc in `sims-game`).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and every scene's
`ratchet:` line is byte-identical to main's. No public API changes.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| `/` `?` held-object keys | `app/input.rs` | 0x4d0ef0, 0x4d0fb9..0x4d0fd1, vtable 0x667cd0 +0x50 = 0x486b9e, 0x486bd7 | Verified (doc) |
| Live tool's keys | — | vtable 0x667f1c +0x50 = 0x48de56 | Kept (space, `n`, `N`) |
| Level classification | `pick.rs` `place`, `classify` | 0x4b07b3, 0x4b0870..0x4b0890 | **Fixed** |
| Level-2 offset taken off | `pick.rs` `place` | 0x4a990a..0x4a99a1 | **Fixed** |
| Terrain under the point | `pick.rs` `terrain` | 0x4b0805..0x4b0861, 0x422632 | **Fixed** (inner tiles only) |
| Fallback when not the view's level | `pick.rs` `sprite` | 0x4a99b1, 0x4a99f9, 0x4a955d | Gate verified; ground point Kept |
| Person mesh depth doc | `people.rs` | 0x49b8c4, 0x5ce959, 0x5d3ac6, 0x5d3aa1 | Doc updated |
| Goth test comments | `goth/play.rs`, `goth/replays.rs` | 0x570c3e, 0x458319 | One verified, two reworded |
| Viewer rotate buttons | `sims-viewer/src/hud.rs` | 0x53a369, 0x53a383, 0x537c3d, 0x537c52 | Verified (not inverted) |

## Decision 1: `/` and `?` go to the cursor tool, and the Buy tool cycles the slot (Verified)

#700 left open where `/` and `?` go, since 0x4d0ef0's switch has no case
for them. 0x4d0ef0 runs in two steps.

1. **First switch.** It handles `+ - 1 2 3 = _`, `` ` `` and `p x z ~` itself
   (0x4d0f2c..0x4d0fb3).
2. **The cursor tool.** It passes any other character to the current
   cursor tool (`[0x6e54fc]`, set by 0x476a35): virtual `+0x50` with the
   character and `[lot+0x170]` (0x4d0fb9..0x4d0fd1). A true result ends
   the key there.
3. **Second switch.** Only after the tool declines does its own switch
   run: `, <` turn the camera −1 (0x4ced90), `. >` turn it +1
   (0x4cedac), plus `q s t v`. Anything else goes to 0x5dd809.

Eleven tool vtables are built (0x484814 … 0x49c28d). Two override
`+0x50`; every other one returns false (0x525bd2).

- **Buy tool** (vtable 0x667cd0, built at 0x48586a; its `+0x14` is
  0x486f5a, the preview the port's `hover_buy` cites). Its `+0x50` is
  0x486b9e:
  - `/` and `?` go to 0x486bd7. With a held object in a container
    whose slot count, less one, is at least two (0x486c0e; `/` and `?`
    only), it takes the
    object off, tries the slots after its own and wraps, and puts it back
    in the first that fits (0x486c72, 0x486c95). It returns true.
    Otherwise it returns false.
  - `,` `<` call the held object's `+0x4c` with −1 (0x486caf), and
    `.` `>` call it with +1 (0x486ca2). Without a held object it returns
    false, so the camera turns.
  - After either, a set `[0x6e57d0]` sends signal 0x91 once (0x486cc4).
    This is the known unported placement event in
    `20261201-buy-mode-catalog-and-refund-parity.md`.
- **Live tool** (vtable 0x667f1c, built at 0x48c657). See Residuals.

The port already does all this: `LotHotkey::CycleHeldSlot` →
`Game::cycle_held_slot` → `sims_vm`'s `buy_cycle_slot` (0x486bd7, a
search that stops after one round instead of looping for ever), and
`RotateHeldOrCamera` turns the held object, else the camera. A key that
does nothing leaves nothing behind in either. The doc on
`LotHotkey::CycleHeldSlot` now gives the dispatch. No code change; the
existing `hotkeys.rs` and `buy_cycle_slot` tests cover it.

## Decision 2: the pick classifies one unprojected point (Fixed, #698)

1.91's point to tile (0x4a97c3) in depth mode works as follows.

1. **Unproject once.** It reads the depth at the pixel and builds
   (x, y, depth, 1). It multiplies that by the view's inverse matrix
   (`[view+0x54]+0xa8`, 0x4a98b3..0x4a9900) and divides by w. There is
   one unprojection, whatever the level.
2. **Classify.** 0x4b07b3 classifies the point.
   - It rounds the point to a lot position (0x454fb9).
   - It reads the terrain there as the mean of the tile's four corner
     bytes (×0.25, then 0x454f29, then ×3). Only for a tile from 1 to
     size − 2 on both axes (each cut to a signed byte, the test 0x422632
     makes); 0 elsewhere.
   - It compares height − terrain with word 1 of the view's level-offset
     table (`[view + 0x170 − 12·zoom + 4]`, 9.300511 units at every zoom;
     `sims_people::lot::LEVEL_OFFSET`). Not below twice it is level 3,
     not below once level 2, else level 1. A NaN compares below.
3. **Level 2 only.** It subtracts (0.5, 0, 0.5), turned by −rotation
   quarter turns about the vertical (0x4a9913..0x4a99a1, the same turn
   as the model matrix's offset). That is half a unit, 8/3 fine, toward
   the viewer on each view axis: what `sims_people`'s `View::place_on`
   adds to a person upstairs. Level 3 is not adjusted.
4. **Use or fall back.** It rounds the point (0x454fb9). The point is
   used only when its level is the view's (0x4a99b1) and it is on the
   lot (0x422632). Otherwise the ground point under the pixel on the
   view's floor is used (0x4a99f9).

The port tried levels 3, 2 and 1 in turn. Each try undid that level's
lot offset (`floor_height` rows and −967 depth) before unprojecting, and
the first level whose height classified as itself won, against
`floor_height`. That differs in four ways:

- **Threshold.** `floor_height` (232 near pixels) against the offset's
  9.300511 units (243.00 near pixels, `NEAR_PIXELS_PER_UNIT`).
- **A flat floor upstairs.** It is drawn `floor_height` higher with the
  lot's −967 and the floor draw's 0x41 (0x4c833e, `Depth::floor`).
  Unprojected once, it stands 6.5 near pixels under 243.0 at every
  zoom, so 1.91 calls it level 1 and falls
  back to the ground point. The port called it level 2 and started the
  walk from the depth's tile.
- **Position.** The port undid the lot's level step, which moves a
  point 2.22 fine toward the viewer, where 1.91 takes off 8/3. So the
  port's level-2 position was 0.44 fine nearer the viewer on each view
  axis than 1.91's.
- **Terrain.** The port read terrain on any tile of the 64-tile array,
  edge tiles included.

`place` is now 1.91's: one `Depth::unproject(.., 1)`, which the #698 ADR
verified as the inverse matrix. Then `classify` against the offset's
height in this zoom's pixels, 8/3 fine off on level 2 only, and
`terrain` on inner tiles only. `Lot::sprite_pick` (in `sims-vm`) already
takes the position only on the view's level, else `ground`. That ground
point is lifted by `floor_height` per level, as 0x4a99f9 does with
`[view + (0x4c − zoom)·4]`, and is unchanged here. It is a flat
unprojection; 0x4a99f9 instead searches the tiles near the pixel with
their terrain (0x4a955d, hit tests 0x4a9c50) and refines the point
(0x4a9a6c). That is a Residual, and upstairs floor pixels now reach it,
as they reach 0x4a99f9 in 1.91.

New install-free tests in `pick.rs`:

- `the_level_offset_is_the_views_table`: f32 bits 0x4114CEE5, and the
  sideways halves.
- `a_flat_floor_upstairs_is_level_one_and_an_object_on_it_level_two`:
  every zoom and rotation, the floor's depth from `Depth::floor`. A
  pixel 16 pixels up is level 2 and lands within one fine of its tile.
- `a_flat_floor_upstairs_stands_below_the_offsets_height`: the 6.5
  near pixels above, at every zoom, to a quarter pixel.
- `level_two_takes_the_half_unit_toward_the_viewer_off_and_level_three_does_not`:
  a point drawn as `sims_people` draws a person upstairs (8/3 fine
  toward the viewer, built with its own 8/3, the offset's height up)
  comes back exactly to its fine position on level 2, at every zoom and
  rotation; the lot's 2.22 would not. A point twice as high is level 3
  and keeps its position.
- `the_height_is_taken_above_the_mean_of_the_tiles_four_corners`: one
  tile's corners 1, 2, 3 and 5 (2.75 steps, 44 near pixels) beside a
  flat mirror tile, picks 6 pixels either side of the threshold above
  it, every zoom and rotation. No terrain, one corner, or swapped axes
  would call one of them the other level.
- `the_threshold_is_the_level_offsets_height_not_the_floors`: 236 near
  pixels is level 1, 250 is level 2, 490 is level 3.
- `terrain_is_read_on_the_lots_inner_tiles_only`: edges, beyond the
  size, negative, and signed-byte wrap.

The ratchet's scenes are all on level 1, and their lines are unchanged.

## Decision 3: the person depth doc in `sims-game` (Updated, #694)

`people.rs` called a person's mesh depth unverified. It now gives #694's
verified chain:

- the lot pass, then people into the same depth surface (0x4a9262,
  0x5ce76a);
- ZFUNC LESSEQUAL (0x5ce959..0x5ce977);
- the orthographic projection 0x49b8c4 (depth 65535 × z_view / far,
  `Depth::point` on level 1);
- the model's level offset above level 1 (0x5922d2..0x592394).

It keeps #694's two open points: opaque materials set ZWRITEENABLE to 1
(0x5d3ac6) and alpha-blended ones to 0 (0x5d3aa1), against a depth dump
without people; and the driver's 16-bit conversion.

## Decision 4: the Goth tests' comments

- **`play.rs`, ambience.** The walk is 0x570c3e
  (`sims_audio::ambience::view`, ported from the code). The Goth views'
  values were never compared with a capture of the original's, so the
  test checks only their order. The comment says that now. No capture
  holds them, so this stays open.
- **`replays.rs`, the snack-bob replay at 643 (Verified).**
  `goth-snack-bob-20261120`'s word-50 watch catches each entry check at
  643 (0x458319 writes word 50 at 0x458387). There ebx is the check's
  target (`[args+8]`, 0x45832b): 215842304, which that update's full
  state gives as object 383. Object 383 is the plumb bob (`orders.rs`
  asserts it). So the listing under the still pointer is the bob's, not
  "most likely".
- **`replays.rs`, the talk replay at 521.** `goth-talk-order-20261118`
  has no watch (no registers at the check), and its page dumps hold no
  globals. So which object was listed is not recorded. The comment says
  so and points at the snack case.

No test behaviour or hash changed. The rewritten comments name no
characters.

## Decision 5: the viewer's rotate buttons are not inverted (Verified)

The control panel's handler 0x53a2c3 does the following:

- **[panel+0xd8].** Pressing it calls 0x4cedac (0x53a369), which does
  rotation + 1, and 3. Its static place is (9, 127) (0x537c3d, read at
  0x53889c): kRotRight, `sims_ui`'s `ROTATE_RIGHT` at (9, 127).
- **[panel+0xdc].** Pressing it calls 0x4ced90 (0x53a383), which does
  rotation − 1, and 3. Its place is (43, 127) (0x537c52).

Shift+Right goes to 0x4cedac too (0x4d1615). The viewer maps
`RotateRight` to `Rotate(true)`, which is +1 (`view.rs`), as `sims-game`
does. The `unverified` comment now gives these addresses.

## Residuals

- **The Live tool's space, `n` and `N`** (vtable 0x667f1c `+0x50` =
  0x48de56). All three are taken (true) whatever happens, but act only
  when the second argument `[lot+0x170]` is 1 (0x48de7f, 0x48de94):
  - `n` and `N` select the next Sim (0x445501) without centring.
  - Space selects the next Sim and centres on it (0x434ced), first
    ending the follow (0x51ea7a) when that Sim isn't the one followed.
  - The port binds space to the next Sim without that gate, and has no
    `n` binding. What sets `[lot+0x170]` was not found statically: only
    the constructor's zero at 0x4cff21 writes it there.
- **Signal 0x91** after a slot cycle or a held turn, with `[0x6e57d0]`
  set (0x486cc4). Already a residual of the Buy Mode ADR.
- **Second-switch keys `q s t v`** (0x4d1014, 0x4d1194, 0x4d117a,
  0x4d104b) are not checked against the port's bindings.
- **`sims-render`'s `Depth::unproject` doc** still lists the level-2
  pick as Kept (sims-game). It is fixed here; `sims-render` was out of
  scope.
- **The viewer turns about the screen's middle.** `sims-game` turns
  about the native origin (`with_native_origin`, 0x4a7af0). The
  direction is the same; the pivot is not ported to the viewer.
- **The ambience values** (above), and **the talk replay's listing at
  521** (above).
- **The ground point** (0x4a955d, 0x4a9c50, 0x4a9a6c): the port's
  `ground` is a flat unprojection of the pixel lifted to the view's
  floor, not 1.91's tile search with terrain and its refinement. Before
  this change it served pixels with no depth and depth points off the
  view's level; it now also serves upstairs floor pixels, as 1.91's does.
- **Margins.** A flat floor upstairs misses level 2 by 6.5 near pixels
  at every zoom. Floor sprites whose depth bytes stand them higher could
  cross it. In 1.91 the same depths would cross it the same way.

## Roadmap

- **Closed:** `/` and `?` (verified); picking on level 2 (0x4b07b3,
  0x4a990a, 0x4a99b1); the person depth doc in `sims-game`; the viewer's
  rotation direction; the snack replay's listing at 643.
- **Next:** the ground point's tile search (0x4a955d); the Live tool's
  space, `n`, `N` and `[lot+0x170]`; `sims-render`'s `Depth::unproject` doc.
