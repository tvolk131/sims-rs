# #528's highlights and tints wired into the game, and the open-pack house scheduled

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/src/game/{highlights.rs, pointer.rs, drawing.rs, mod.rs, opening.rs, shell_state.rs, ticking.rs}`
  - `crates/sims-game/src/main.rs`: one more reason to redraw
  - `crates/sims-render/src/{cache.rs, scene.rs, lib.rs}`: plumbing, and `TransientMoving::next_expiry_ms`
  - `crates/sims-people/src/{lot.rs, raster.rs, tint.rs, bob.rs}`
  - `crates/sims-antics/src/house.rs`: the open-pack house builder
  - `crates/sims-game/tests/integration/{render_wire_528.rs, coop_soak.rs, non_modal_dialogs.rs}`
- **Track:** Game parity wave, lane 1.
- **Follows:** [20261129-ratchet-hover-moving-and-tints.md](20261129-ratchet-hover-moving-and-tints.md),
  which added the APIs this wires up and left them unused.

#528 added `Highlights`, `TransientMoving` and `sims_people::tint`, but
nothing in the game called them. This entry wires them in, and fixes the
open-pack house that #529's co-op soak found built with every object
unscheduled.

Every addition to the public API is additive:

- `LotCache::draw_lot_with_preview_options_and_highlights`;
- `draw_held_by_highlighted` and `draw_held_except_highlighted`;
- `Target::read`, which by default reads nothing;
- `sims_people::tint::{Tint::lit, Blended}`;
- `Game::pointed_objects`, `Game::moving_for_now` and `Game::moving_due`;
- `TransientMoving::next_expiry_ms`.

No snapshot, store or save format changes. The ratchet's 12 scenes keep
their hashes and floors.

## Decision 1: what the game points

`Game::pointed` names what the original sets object `+0x114` bit 0 on.

**Live mode.** It is the object the pie menu was listed on when the
pointer reached it, but only if that listing has entries (`0x48c834`).
While a pie menu is open, it is the menu's object. This is the rule
`pointed_person` already followed, now applied to objects as well. A
person stays lit by the people pass's full light (`People::set_pointed`),
not by the sprite palette. With nothing to do, the original sets bit 3 (a
light of 0.8) instead; that is still not ported.

**Buy mode.** Pointing is not Live-only. The buy tool (`0x485a2e`) calls
`0x486d95`, which clears bit 0 on the old object and sets it on the new
one:

- With an object in hand, the held object (tool `+0x3c` → `+0x1ac`) is
  pointed while the pointer is over the house (`0x485cbd`). It is pointed
  as it is picked up (`0x4870b9`) and cleared as it is put down
  (`0x48716c`). A drag that leaves the window keeps its preview, but the
  held object is no longer pointed.
- Once it is put down, nothing is in hand, so the object under the
  pointer is pointed on the next frame. That is usually the object just
  placed, as in the original, whose tool runs every frame.
- With nothing in hand, the object under the pointer is pointed, whatever
  it is (`0x485aee..0x485b15`).
- Build mode with a catalog object in hand uses the same tool, so the
  held object is pointed there too.

Not followed:

- the shift-pick (`0x485a8b`, flag `0x10`);
- a co-op preview (Track B owns co-op);
- a person under the pointer in Buy mode.

The redraw checks in `hover`, `leave` and `render` compare `pointed()`,
which covers both persons and objects. A blocked preview keeps its red
palette, because the blitter takes it before the pointer's (#528).

**Multi-tile and dynamic groups.** `Highlights::point` lights the whole
group, unless the group is dynamic. A group is dynamic when its type's
callback 8 names a tree (`0x42344e`). The game reads this from the
callback table its own program loaded, the same way `0x455fa9(8)` does.

## Decision 2: what counts as moving, and when

The original calls `0x434101` from 25 places: a move, a new graphic, a
slot taken or emptied, a placement, and others. Porting each of these
would scatter hooks through `sims-vm`, which this lane does not own.

Instead, each frame compares every object's look with the look it had
when the last frame was drawn. A look is:

- its GUID and position;
- the data words the lot's draw reads (0, 1, 2, 3, 4, 8, 13, 34 and 51);
- its dynamic sprites, multipart link and slot list.

An object that changed, or is new, starts moving
(`TransientMoving::changed`). A tile that becomes pointed or stops being
pointed starts moving too, because `0x4320da` calls `0x434101` on each
tile.

Other rules:

- An object that is gone is dropped (`removed`).
- `expire` runs before each draw, on the presentation clock in
  milliseconds (`clock_us / 1000`, as `0x6e54e0` is).
- Objects the frame drew are marked drawn afterwards (`0x4378ef`), read
  from the canvas's per-ID rects, which include what a cached surface
  restores.
- The floor guard and the hold for trees containing a person are
  `TransientMoving`'s own (#528).
- People are left out of the looks. What they hold already moves with
  them (`holds_person`).

**Unverified:** that a change seen between frames stands in for every
`0x434101` call. A change that comes and goes between two frames is
missed. The moving set only reorders the draw; it changes no colour.

**Still frames track nothing.** While `clock_us` is 0 (headless runs,
the ratchet), no look is kept and nothing moves. That keeps still frames
exactly as they were. The same `clock_us > 0` rule already gates the
bob's fade.

`clear_lot_cache` drops the moving state and the looks, because a lot
that is restored or rebuilt can reuse its IDs for other objects.
`Game::lot_mut` does the same, because its callers (travel, co-op
restaging, tests) can restore the lot without going through
`Game::restore`. A moving ID kept across such a restore could land in
the slot of a still holder, where no time-out ever reaches it.

Both also clear the pointed mark. The original sets and clears object
`+0x114` bit 0 and calls `0x434101` on each change, and a lot loaded
anew has no object marked. So the game keeps the set of marked IDs
apart from what the last frame drew:
- after a restore, the object under the pointer is marked anew on the
  next frame and moves once;
- an ID marked before the restore is never cleared, because it may name
  another object now;
- what the last frame pointed is still reported (`pointed_objects`).

If anything was moving, both owe one frame (`moving_due`) to draw it
still. A still frame marks what it points, so the first running frame
after it counts a pointer change against that.

Two cheats also call `clear_lot_cache`, so they clear the marks too,
though they keep every ID. `SetHour` edits the clock in place, and
`PrepareLot` resets the tool state and refreshes the render data. The
object pointed before such a cheat is then not cleared, which costs at
most one second of draw order.

**Waking for the time-out.** The original's presenter checks every
frame. This window draws only when something asks it to, and Buy mode
with the pointer still asks for nothing. So the soonest time-out that a
frame would act on (`TransientMoving::next_expiry_ms`) is a wake in
`next_wake_us`, and `moving_due` is a reason to redraw. A tree that holds
a person, and an object above the shown floor that is never drawn, never
time out, so they schedule nothing and cannot keep the window spinning.

## Decision 3: highlights in the cached surface

The highlights are part of `LotKey`. A change to them repaints the
objects over the cached level-1 environment (Tier 1), which the
highlights never touch. The same highlights again restore the full
surface. The held passes (`draw_held_by_highlighted`,
`draw_held_except_highlighted`) take them too, so a bench a Sim sits on,
or a plate a Sim carries, lights when pointed.

`lot_cache_follows_highlights` checks this against the uncached draw, at
every tier.

## Decision 4: the tints in the people's draw

A person's words give a `Tint` (`Tint::of_person`). The bob takes
`Tint::of_bob` from its holder's words, the holder's hidden word and
whether it is the standard bob.

**Lighting.** A tinted vertex is `m + m·L`, held to 0..1 (`Tint::lit`):

- `m` is the material colour;
- `L` is the light the white material takes, before any hold. For a
  person this is their unheld standard light plus lamps. For the bob it
  is the bob's own light, `bob::shade`.

This is Direct3D's emissive term plus its ambient and diffuse terms when
all three materials are the one colour. A white material is drawn as
before, bit for bit.

**Blending.** When the tint blends (`a` or `b`), the part draws through
`Blended`. Each pixel takes `s·s + d·(1 − s)` of the lit texel `s` over
what the target reads at that pixel (`d`), and writes its depth. The
result is written opaque, so a texel with partial alpha is not blended a
second time by the canvas.
Textured parts still quantize to 5-6-5 first (`Packed565` outside
`Blended`).

A target that cannot read draws unblended. Only the lot's canvases and
the people's own canvas can read.

**Unverified:** no capture has these words set, so the colours are the
file's floats and Direct3D's formulas, not a pixel comparison.

## Decision 5: the open-pack house saves its objects READY

**The bug.** `sims-antics`' house builder wrote every object's
scheduler registry word as 0. The reader takes a word of fewer than 8
bits for absent and falls back to the registration default: no flags,
countdown −1. The scheduler's pass (`0x46d553`) runs only objects with
READY set, so in the open-pack house:

- no object ran;
- its Sims took no orders;
- its phone showed no dialogs.

#529's soak worked around this by setting the flags after boot
(`wake`).

**The fix.** The real houses save every object READY. House05 and
House01 have flag 1 set on all of theirs: `(1, 1)` and `(9, 1)` pairs
with live stacks. So the builder now writes `READY << 16`: flag 1 with
countdown 0, which runs the object on the first tick.

The fix is in the Rust house builder, `crates/sims-antics/src/house.rs`.
That is where the brief allowed the fix to go, even though the file is
outside `sims-game`.

**What still holds.**

- The open pack's `.antics` sources and compiled trees are unchanged.
- The 161-case spec runner (`every_open_pack_spec_passes`) passes, as
  does all of `sims-antics` (1,313 tests).
- `coop_soak` drops `wake` and passes in debug and release, with
  `skipped == 0` and full orders, modals and non-modals.
- `the_open_pack_house_schedules_every_object_from_the_first_tick` checks
  every object is READY after boot and has run after one tick.
- **Old open-pack saves no longer load.** A save made of the open-pack
  house before this change records the old house's load. Restoring it
  now fails with `SaveError::OtherLoad`, the same as for any house file
  that changed under a save. Those saves come from a world where no
  object ever ran, so they are not worth migrating.
- `non_modal_dialogs` had relied on the bug: its callers' frames, which
  it points at other files' strings, never ran on. Its `set_owner` now
  takes the caller off the scheduler too, so the frame it sets is the one
  the record reads.

## What would reopen this

- A recording that notes the pointer position, which could show the
  pointer palette and the moving order in a ratchet scene.
- A capture with person words 68, 74 or 84 set.
- A `0x434101` trigger that changes nothing the look covers.
