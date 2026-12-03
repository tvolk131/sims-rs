# VM and game 1.91 cross-crate follow-ups

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/` and `crates/sims-game/` only.
- **Amends:** the Residuals and Next sections of
  - `20261202-vm-portal-pick-and-routing-residuals.md` (#682),
  - `20261202-sims-sim-191-parity-verification.md` (#686),
  - `20261202-audio-and-game-191-parity-verification.md` (#688),
  - `20261202-sims-ui-191-parity-verification.md` (#691),
  
  for the items that needed both `sims-vm` and `sims-game`, or `sims-game`
  alone.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and all 28 ratchet
scenes still match. The strict Scenario 1–4 and 3B hashes and
`wire_golden` stay bit-exact. One public function is added:
`sims_vm::plan_wall_drag_with_definitions`. One public enum gains a
variant: `sims_game::sound::Input::ClockSet`.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

## Decision 1: the wall plan reads the portals' definitions (Fixed, #682)

The take-off `0x463564` skips a portal tile whose definition has word 46
(wall style, +0x5c) at 0, and leaves that tile's wall as it is. #682
ported the skip at commit only. The plan still showed such a tile's wall
plain, and priced any later segment of the same drag from that planned
style.

The plan now gets the definitions:

- `plan_portal_take_off` takes `Definitions { catalog, program }`, both
  optional. With both present it skips a part whose definition's word 46
  is 0, as the commit does.
- The new `plan_wall_drag_with_definitions(world, catalog, program, ..)`
  plans with both. `plan_wall_drag`, `plan_wall_drag_with_catalog` and
  `plan_wall_drag_in_view` keep their signatures and plan without them.
- Build Mode's drag preview (`Game`, `build_mode.rs`) and co-op's
  `PlaceWall` and `RemoveWall` (`coop/buy_build.rs`) now plan with the
  definitions, so the preview, the price and the commit agree.
- When the commit rebuilds the planned cells it still replays the take-off
  without the definitions, then corrects word-46 tiles itself. A plan made
  with the definitions already holds those tiles as they are, so the
  commit's correction leaves it unchanged. A side the drag demolishes
  keeps its cell's style bytes as the take-off left them, since the drag
  writes no style for a side without a segment, so the correction there
  is right for both plans.

Co-op peers all plan from their own copy of the same catalog and program,
so the change is lockstep-safe, and no wire field changes.

**Tests:**

- `a_wall_plan_with_the_definitions_keeps_the_wall_of_a_tile_without_a_style`
  checks that the preview and the commit both keep the style-3 wall.
- `a_wall_plan_with_the_definitions_prices_a_later_span_by_the_wall_the_take_off_left`
  covers the price. Without the definitions a later span is priced as a
  refund. With them it is valid, sells the portal, and costs 0. It then
  commits both plans: the walls equal the preview, and the plan without
  the definitions commits to the same walls.
- `a_wall_the_drag_builds_on_a_tile_without_a_style_keeps_the_drags_style`
  covers a side with no wall but a style left behind that the drag
  builds. No take-off writes a style there, so the commit keeps the
  drag's style.

## Decision 2: #682's untested paths now have tests (Fixed)

- **Snap's portal place test** (`0x455200` → `0x463314`):
  `snap_asks_a_door_groups_own_place_test_for_plain_walls` (interpreter,
  synthetic). A two-tile type-8 group against a style-3 west wall makes
  Snap return false and leaves the group where it was. With the wall at
  style 1 it snaps. A type-4 group snaps against the style-3 wall, so the
  refusal comes only from the portal test.
  - The fixture creates its widgets as type 4 and sets type 8 afterwards,
    because the port has no factory for object type 8. Only the place test
    reads the type.
- **Co-op build-over sale:**
  `coop_place_wall_over_a_portal_sells_it_and_keeps_the_wall_on_every_peer`
  (integration, needs the install). On the stock house, a host and a peer
  run `PlaceWall` over the first north wall whose plan sells exactly one
  door or window. Both peers apply it, remove the same portal, keep the
  wall at style 1, add the 80 % refund, and end with the same fingerprint
  and world hash.

## Decision 3: losing focus under the travel picture doesn't pause (Fixed, #686)

0x4f7608 acts only in Live with Sim In Background off. On blur it calls
0x4cee4a(1), which records the request and runs the people refresh
(0x4b1bda). The panel applies the request at 0x4ce59e through 0x46d813.
That call pauses only if `[[0x6f2a58]+0x7c]` is 0, meaning no travel
picture is up, and only if the game isn't already paused. When it refuses,
the request is not deferred. The unpause, 0x46d83a, has no guard.

`Game::set_paused_for_focus(true)` now leaves the lot running while
`travel_splash` is up. The refresh still runs. Unpausing is unchanged.
The deferred focus pause after an unfocused co-op exit
(`reconcile_offline_blur_fallback`) has the same guard.

**Test:** `losing_focus_under_a_travel_splash_does_not_pause`, with a
control game that pauses.

## Decision 4: a new lot loads global 25 at 0 (Fixed, #686)

The original builds every house through 0x4d0178 → 0x4d1e2e → 0x413ccc →
0x415b91 → 0x415c65 → 0x415cc0 → 0x46cdc6, which creates a new simulator.
Its init, 0x46ceb9, zeroes global 25 (`[sim+0x42]`, 0x46cf37), and the
load (0x46cfb3) keeps that 0. Trips take the same path. `HeldGame` carried
the left lot's global 25 into the next load. It no longer does: its
`context()` gives `Context::COMPLETE_COLLECTION`'s 0. Free will is still
carried; see Decision 5.

The only writer of global 25 found is the interface command 0x4f97dc, and
every recording holds 0, so no strict hash moves. This also amends the
remark in `20261130-scenario3-house69-pet-parity.md` that the hand-off
carries both values: it now carries only free will.

**Test:** `the_next_lot_loads_global_25_at_zero_and_keeps_free_will`.

## Decision 5: free will at lot load is verified (no change, #686)

The original sets global 30 from the option byte 0x6c2980 at the end of
the SIMI read (0x46d24c). The port loads it as 1 and the host applies the
option after the load, because `Options.iff` is read only after the first
lot opens (`Game::load_options`).

The two differ only if a tree run during the load reads global 30. A scan
of the decompiled corpus found global 30 read only by interaction trees.
These include the school bus's go-to-school, the food's call-to-eat, and
the DJ's request. None runs during the load, so nothing observable
differs. Verified.

## Decision 6: routine 43's +0x128 lot pointer is verified (no change, #686)

The test at 0x410af6 needs all of these:

- +0x14c set;
- +0x10c equal to global 9;
- zoning 1;
- +0x128 non-null.

+0x128 is the object manager `[[0x6e48bc]]+0x14` (set at 0x415cfd), which
is non-null whenever a house exists. Only the import's temporary record
(0x428f9d) gets 0, and the port's routine 43
(`primitives/generic.rs`) never sees that record. No gap was found.

**Uncertain:** a record built at reload under an earlier house was not
traced.

## Decision 7: `[` and `]` don't rotate the camera (Fixed, #688/#691)

The lot's character handler, 0x4d0ef0, first remaps the key through the
table at `[this+0x11d0]` (0x4d0f07..0x4d0f29). 0x4d0aae builds that table
from string table 0xa1 for localized keyboards, and it is empty in
English. Rotation then matches only `,`/`<` (0x4ced90) and `.`/`>`
(0x4cedac). `[` and `]` fall through to the default, 0x5dd809. The
accelerator tables (225, 227) hold only Ctrl+Shift letters.

`app/input.rs` no longer binds `[` or `]`. The hotkeys test expects `None`
for them.

## Decision 8: setting the clock sends kind 33 (Fixed, #688/#691)

The tick, 0x46d345, raises 0xdb every minute and 0xdc at midnight
(0x46d3fe). The listener, 0x4f66b4, sends kind 33 on 0xdb only at minute
0. Its 0xdc case sends nothing. So the mixer is right to skip hour 0 on
the rollover.

The setter, 0x46d86f, always raises 0xdb (0x46d87a). A set at minute 0
therefore always sends kind 33: to 00:00, and to the hour already shown.
Its callers:

- 0x4f91ba, the hour cheat, which is the port's `SetHour`;
- 0x4f1c28, 0x42849e and 0x4f2347, on lot entry. The port already covers
  these: `Feed::reset_for_lot` clears the shot, which sends `Camera`.

`SetHour` now marks the game's clock as set. The sound feed takes the
mark and sends `View`, then `Input::ClockSet(hour)`. The mixer sets the
hour and the ambience as `Hour` does, then always runs kind 33.

**Test:** `setting_the_clock_runs_kind_33_even_to_midnight_or_the_same_hour`
covers Hour(23) → ClockSet(0) and Hour(9) → ClockSet(9).

## Residuals

- **Selection follow** (0x4cf9c4 / 0x4cfa47 → 0x434ced, 0x4e986d): the
  camera call that centres on the selected Sim, and the follow that reads
  the live selection, are still `sims-ui`'s `Controls::follow`, which the
  host calls from `hud/interface.rs`. Matching them needs a `sims-ui`
  change, which was out of scope. The ratchet effect is unknown.
- **`/` and `?`** (`CycleHeldSlot`): these keys aren't in 0x4d0ef0's
  character switch. They may be handled by the held object's handler at
  `[0x6e54fc]+0x50`, which was not checked.
- **Routine 43 at reload:** see Decision 6.
- **`sims-sim` doc:** `Context::global25` (`crates/sims-sim/src/load.rs`)
  is still documented as kept from before the load, which Decision 4
  contradicts. `sims-sim` was out of scope.
- **The clock-set mark** is taken only by the sound feed. Without a feed
  it stays set until the next feed update.
- **From #682, still open:**
  - multi-level portal groups (the history's cells hold only the plan's
    level);
  - the commit's re-checks of segments the plan left alone;
  - Buy Mode's per-tile test of non-portal groups;
  - Redo of a record left off the lot;
  - mixed plans.
- **From #682, closed here:** the plan preview and the refund of word-46
  = 0 tiles (Decision 1), and the two untested paths (Decision 2).

## Roadmap

- **Closed:**
  - the wall plan's definitions (`0x463564`), in the preview, the price
    and co-op;
  - Snap's portal place test (`0x455200` → `0x463314`);
  - the co-op build-over sale;
  - the focus pause under the travel picture (`0x46d813`);
  - global 25 at lot load (`0x46cf37`);
  - free will at load and routine 43's `+0x128`, both verified;
  - `[` and `]` (`0x4d0ef0`);
  - the clock set's kind 33 (`0x46d87a`).
- **Next:** the selection follow in `sims-ui`; the `/` and `?` held-object
  keys; #682's multi-level and re-check items.
