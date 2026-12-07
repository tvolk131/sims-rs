# The Pool and Water commits re-check the whole drag, and the Build popup whooshes

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build.rs`, `crates/sims-vm/src/build/{types.rs, pools_roofs.rs, water.rs, land_commit.rs, tests.rs}`
  - `crates/sims-ui/src/build/panel_layout.rs`
  - `crates/sims-game/src/hud/catalogs.rs`
  - `crates/sims-game/src/game/tests/{build_bypass.rs, ui_sounds.rs}`

This closes two residuals:

- "Commit re-checks cover the changed tiles only" from
  [the Build bypass and Pool/Water entry](20261204-sims-vm-build-bypass-pool-water-coop-mask.md)
  (#821), which
  [the lot's Build planners](20261204-sims-game-wave21-lot-build-planners-and-bypass.md)
  (#823) carried.
- "Build popup (L7)" from
  [the interface sounds, batches 2–3](20261203-sims-game-ui-sounds-batch2-3-and-clickability.md),
  item L7 of [the 1.91 sound audit](20261203-ui-sound-events-191-xref-audit.md).

`Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT` 32 and `PROTOCOL_VERSION` 12.
Plans are not saved, sent or stored in history. The public API changes in
two places:

- `PoolPlan` and `WaterPlan` gain a public `drag` field. No crate outside
  `sims-vm` builds these structs.
- `sims_ui::build::BuildLayout::card_shown` is new.

All addresses are Complete Collection 1.91, read statically from
`cache/harness-runtime/sims-image-00400000.bin`.

## 1. The Pool and Water commits re-check the whole drag

Each 1.91 validator (Pool dig `0x48fa7b`, Pool remove `0x48fe8b`, Water
paint `0x498310`, Water remove `0x498127`) walks the whole rectangle. 1.91
runs it while the drag is live, so the release applies a plan that was
just checked. The port plans first and commits later. Until now its
commits (`land_diffs.rs`) re-checked only the tiles a plan turns wet or
dry. A plan made earlier could therefore still commit in two cases:

- It was made under the bypass and committed after the bypass went off,
  or after co-op attached. Some locked tile of its drag was one the plan
  leaves as it is: a dry tile of a removal, or an existing pool tile of a
  dig, whose connectivity byte alone it rewrites.
- A fixture or object appeared on such a tile after planning.

**The port.** Each plan now carries its rectangle (`drag`). The planners
fill it in, the public free ones too. `build_commit_pool` and
`build_commit_water` then run `pool_drag_still_plans` or
`water_drag_still_plans` before any staging or charge. These re-run the
planner's walk over `plan.drag` with the committing interpreter's checks:

- the interpreter's placement bypass (masked on a `Lot`);
- its definitions, so Pool removal refuses only a pool fixture.

The commit refuses unless the walk accepts the whole drag and makes the
same changes:

- Pool: the same `Arry 9` changes and array creation.
- Water: the same `Arry 10`, height and grass changes and array creation.

The earlier diff, mask and transition checks stay. Funds are left out of
the re-check, as at the press: the plan's `affordable` and the commit's
funds test cover them.

Requiring the same changes also refuses a plan whose drag another edit
has touched outside the plan's own tiles. One example is a dig whose
existing pool tile was removed since, which the mask check mostly caught
already. A plan the walk would make again unchanged still commits.

## 2. The Build catalog popup whooshes as it comes up (L7)

`cWinCatalogPopup::Show` (`0x508387`) plays `UI_whoosh` (`0x5083e3`) only
when the popup is not already up (vtable `+0x38`, `0x5083b3..0x5083b8`).
cWinArch's hover (message `0x13`, `0x529be3`) calls it at `0x529c5e` on
its shared popup (`+0x124`). It does so for:

- four of its six tool buttons (`+0xd4..+0xec`, indices 0, 1, 2 and 5,
  `0x529c33..0x529c44`);
- its catalog and subtool entries (`0x529c68..0x529ccb`).

The other caller, `0x529f2b`, runs only when the popup is already up
(`+0xf0`, `0x529edf`), so it never whooshes.

The port lays the Build card out from the pointer on each frame
(`Hud::layout_build`). It shows one card at a time:

- `BuildLayout::popup` for a catalog entry;
- `BuildLayout::subtool_popup` for a subtool or Roof control.

`Hud::layout_build` now plays `WHOOSH` when its new layout shows either
card and the layout before it showed neither (`BuildLayout::card_shown`).
The sound goes out with the frame's other interface sounds. So:

- The card coming up whooshes once.
- Moving from one entry to the next, with no frame in between that
  shows no card, plays nothing.
- A frame redrawn with the card up plays nothing.
- Moving off the strip, leaving Build Mode, collapsing the panel or
  loading a lot puts the card down. The next card to come up whooshes
  again.

The Buy popup's whoosh (`Game::layout_buy`) was already ported and is
unchanged.

## Tests

- `sims-vm` `build::tests::the_pool_and_water_commits_recheck_the_whole_drag`
  covers four cases:
  - a Pool removal planned under the bypass over a locked dry tile, which
    commits only with the bypass;
  - a ladder placed on the removal's dry tile after planning, which
    refuses, while a chair there does not;
  - a dig planned under the bypass over a locked existing pool tile whose
    byte it rewrites (`0x02` → `0x0a`);
  - a Water removal over a locked dry tile, and one planned before a chair
    came onto its dry tile.

  The first case fails without the re-check.
- `sims-game` `build_bypass::a_pool_or_water_commit_rechecks_the_whole_drag_under_the_lots_bypass`
  (open pack, Pool and Water). A removal planned through the lot with
  `move_objects` over a locked dry tile:
  - is refused with the bypass off, and under a co-op session, with the
    tiles and funds unchanged;
  - commits while the bypass holds.

  It fails without the re-check.
- `sims-game` `ui_sounds::the_build_popup_whooshes_when_it_comes_up`
  (open pack: the Floor tool's built-in floors and the Roof controls)
  checks that:
  - the card coming up whooshes once;
  - moves within a slot, onto the next slot, onto the next Roof control,
    and redraws are silent;
  - the card comes up again with a whoosh after the pointer leaves the
    strip, and after a mode change.

  It fails without the change.

## Residuals

- **History replay** is unchanged. Pool and Water Undo/Redo re-check the
  changed tiles with the current bypass. 1.91 restores the arrays with no
  validator. A removal Undo still restores the pool under an object that
  came back afterwards, for example by Buy Undo. That is the third case
  of the #821 residual, and it belongs to history, not to a plan.
- **The validators' own differences** from 1.91 stay as #821 lists them
  (items 5–8 and 10). The re-check inherits them.
- **When the Build card shows.** The port shows a card only while the
  pointer is on an entry or control. 1.91's leave handling, which
  decides whether moving across the gap between two buttons puts the
  card down, was not traced. In the port, a frame drawn in such a gap
  puts it down, and the next entry whooshes.
- **The tool buttons' card.** 1.91 also shows the popup for four of
  cWinArch's tool buttons. The port lays out no card for its tool
  buttons, so they do not whoosh.

## What would reopen this

- A live trace in which the Build popup whooshes while it is already up,
  or stays silent as it comes up from a hover.
- A co-op Build command for Pool or Water. Peers would then replay plans,
  and the re-check would need to agree across them.
