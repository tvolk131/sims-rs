# The Pool and Water commits re-check the whole drag, and the Build popup whooshes

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build.rs`, `crates/sims-vm/src/build/{types.rs, pools_roofs.rs, water.rs, land_commit.rs, tests.rs}`
  - `crates/sims-ui/src/build/panel_layout.rs`
  - `crates/sims-game/src/hud/{draw.rs, state.rs, open.rs}`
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
- After planning, an object the validator refuses appeared on such a tile:
  a pool fixture for a Pool removal, or any object for a Water removal.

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

Requiring the same changes also refuses a plan whose surroundings have
changed since it was made. One example is a Water paint planned while a
lock beside it pinned two basin vertices: once the lock is gone, the walk
depresses those vertices too, so the stale plan does not commit.

**The free Pool planner.** `plan_pool_edit` has no definitions, so it
cannot tell a pool fixture from another object. A removal from it refuses
any object on a pool tile and does not see a fixture on a dry tile. The
commit re-checks with the definitions, so such a plan is valid but now
refused at the commit. That is the 1.91 rule (`0x4900a6..0x4900cc` asks
every tile). `Lot::plan_pool_edit`, which `sims-game` uses, plans with
the same definitions and refuses the drag when planning.

**Short arrays.** A commit can re-walk a plan against a world it was not
made on. The Water walk read every cell of the height and grass arrays,
so a short array panicked. It now treats an array shorter than the full
grid as absent.

## 2. The Build catalog popup whooshes as it comes up (L7)

`cWinCatalogPopup::Show` (`0x508387`) plays `UI_whoosh` (`0x5083e3`) only
when the popup is not already up (vtable `+0x38`, `0x5083b3..0x5083b8`).
In Build Mode one popup serves the whole panel. cWinArch holds it at
`+0x15c` and hands it to its Roof panel (`cWinRoofPanel`, `+0x124`;
`0x500afc..0x500b02`). The callers are:

| Caller | When |
| --- | --- |
| cWinArch's hover, message `0x13` (`0x500f87` → `0x500fdf`) | the pointer reaches a catalog entry |
| cWinArch's refresh (`0x501177`) | only when the popup is already up (`+0xf0`, `0x501164`) |
| cWinRoofPanel's hover, message `0x13` (`0x529bb8` → `0x529c5e`) | the pointer reaches one of four Roof controls (`+0xd4..+0xec`, indices 0, 1, 2 and 5), or a roof pattern entry (`0x529c68..0x529ccb`) |
| cWinRoofPanel's refresh (`0x529f2b`) | only when the popup is already up (`0x529edf`) |

The refreshes only re-show a card that is already up, so they never
whoosh.

The port lays the Build card out from the pointer (`Hud::layout_build`).
It shows one card at a time:

- `BuildLayout::popup` for a catalog entry;
- `BuildLayout::subtool_popup` for a subtool or Roof control.

`layout_build` can run between frames (a press, a resize, a panel toggle),
and the frame can draw the dispose prompt in the strip's place instead of
the card. So the whoosh follows what is drawn, not what is laid out. The
HUD's draw records whether it drew a card (`Hud::build_card_drawn`). It
plays `WHOOSH` when it draws one and the frame before drew none. The sound
goes out with the frame's other interface sounds. So:

- The card coming up whooshes once.
- These play nothing: moving from one entry to the next with no frame in
  between that draws no card, a redraw with the card up, and a layout no
  frame draws.
- No card is drawn under the dispose prompt, so none whooshes there.
- Moving off the strip, leaving Build Mode, collapsing the panel, or the
  prompt taking the strip puts the card down. So does loading a lot
  (`Hud::forget`). The next card to come up whooshes again.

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

  Each case would commit without the re-check.
- `sims-vm` `build::tests::the_pool_and_water_commits_refuse_a_walk_that_plans_differently`
  covers three cases:
  - the pinned basin vertices above: every diff still matches, the stale
    plan is refused, and the fresh one commits;
  - a free-planner Pool removal around a ladder on a dry tile, refused at
    the commit;
  - a Water plan committed against a short height array: no panic, and
    nothing changes. Without the length guard this case panics.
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
  - these are silent: moves within a slot, onto the next slot or the next
    Roof control, redraws, and layouts between frames that take the card
    down and up again;
  - the card whooshes again when it comes up after the pointer left the
    strip, and on the first frame back in Build Mode.
- `sims-game` `ui_sounds::no_build_popup_whooshes_under_the_dispose_prompt`.
  While an object picked up in Build Mode is held, a pointer on a slot
  plays no whoosh. Once the object is put back, the card comes up with its
  whoosh.

  Both whoosh tests fail with a whoosh tied to the layout rather than to
  the drawn frame.

## Residuals

- **History replay** is unchanged. Pool and Water Undo/Redo re-check the
  changed tiles with the current bypass. 1.91 restores the arrays with no
  validator. A removal Undo still restores the pool under an object that
  came back afterwards, for example by Buy Undo. That is the third case
  of the #821 residual, and it belongs to history, not to a plan.
- **The validators' own differences** from 1.91 stay as #821 lists them
  (items 5–8 and 10). The re-check inherits them.
- **When the Build card shows.** The port shows a card only while the
  pointer is on an entry or control. 1.91's leave handling was not traced.
  It decides whether moving across the gap between two buttons puts the
  card down. In the port, a frame drawn in such a gap puts it down, and
  the next entry whooshes.
- **A same-mode co-op snapshot restore** keeps a card that stays drawn
  across the restore, so it does not whoosh again. A lot load
  (`Hud::forget`) starts afresh.

## What would reopen this

- A live trace in which the Build popup whooshes while it is already up,
  or stays silent as it comes up from a hover.
- A co-op Build command for Pool or Water. Peers would then replay plans,
  and the re-check would need to agree across them.
