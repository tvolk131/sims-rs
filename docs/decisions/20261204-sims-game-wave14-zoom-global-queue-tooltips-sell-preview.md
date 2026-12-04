# The camera zoom reaches global 2, the queue icons keep the tooltip they were made with, and the sell popup reads its preview graphic

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:**
  - [Global 2 is the camera zoom: the boundary](20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md) §4 (#776), whose writer `Lot::set_zoom_global` landed in #781;
  - the `sims_ui` pieces #778 left for `sims-game` to call: `QueueTooltips` and `Thumbnails::read_dialog_preview`.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged and `ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | 1.91 | Result |
| --- | --- | --- |
| Global 2 | The zoom setter `0x4a7b92` signals `0xf9` on a new zoom, and the house load calls it forced (`0x4a8610`) | **Wired**; in co-op the global is 1 for the session and follows no camera |
| Queue icon tooltips | Set when the icon is made (`0x4d2cfd` → `0x4caaa3`), never refreshed | **Wired**; not drawn (§2) |
| The sell popup's picture | `0x50cd37` draws the preview graphic (`0x4e52e4`) | **Read** when the popup is laid out |

## 1. The camera zoom reaches global 2 (#781)

**The mapping, checked.** `0x4a7b92(zoom, force, …)` compares `zoom` with
`[0x6f00d8]` and returns at once when they match and `force` is 0
(`0x4a7ba5..0x4a7bb3`). Otherwise it stores the new zoom in `[0x6f00d8]`
(`0x4a7c9f`), sizes the tiles with `shl …, cl` by it (`16 << zoom` wide), and
signals `0x40760d(0xf9, [0x6f00d8])` at `0x4a7db0`. The house load pushes
`force = 1` and the current `[0x6f00d8]` and calls the setter at
`0x4a8610`. So the value is the zoom number, 1 far, 2 medium and 3 near:
`sims_render::Zoom::level`.

**The port.** `Game::sync_zoom_global` writes `Zoom::level` through
`Lot::set_zoom_global`. It runs:

- in `Game::move_camera`, when a zoom in or out left the camera at another
  zoom. A zoom in at Near, a zoom out at Far, a zoom the screen-centre pick
  refuses, and every other move (rotate, scroll, floor, walls) write
  nothing, as the setter's early return;
- at the end of each house opening (the four `opening.rs` constructors),
  after `sync_view`. The house opens at Far, so global 2 is 1;
- in `Game::restore`, a load in 1.91. The restored lot's global 2 becomes
  the zoom shown, whatever it was saved at.

`Game::mutate_world_via_saved` (the cheats' in-place edit) is not a load,
and keeps the global as it is. A caller that sets `view.camera` itself calls the now public
`Game::sync_zoom_global` after it, as a load would. The screenshot ratchet's
runner does so after it restores a branch and after it puts the scene's
camera on it, so the global does not keep the zoom of an earlier scene.

**Co-op: the global follows no camera.** Each player has a camera, but
the simulation has one global. A local zoom writing it would make the
peers' worlds differ, and carrying it as a command would bump
`PROTOCOL_VERSION`. So:

- **At the start of a session** (hosting or joining, over memory or
  `iroh`) the global is set to 1, the far zoom every house opens at and so
  the value each house opening writes (`Game::zoom_global_for_coop`). It
  cannot be either player's zoom. A peer that joins a host that has not
  ticked yet takes no snapshot and runs the world it opened. Both worlds
  must then agree, though each player may have zoomed before the session.
  A peer that takes a snapshot gets the host's value, which is the same 1.
  A start refused because a session is already running or starting writes
  nothing.
- **During the session** (`is_active_or_starting`) `sync_zoom_global`
  writes nothing, whatever either camera does. A co-op snapshot restore
  does not write it either.
- **When the session ends, fails to start or is left** (the co-op
  teardown, and a poll that leaves the controller neither active nor
  starting), the global follows the camera again: it is written from the
  zoom shown, as a load would. The teardown writes it first, before a
  dialog answered meanwhile is replayed, so the replay reads the same value
  whichever way the session ended.

This differs from 1.91, where one player's zoom always drives it.
Shipped scripts read global 2 in trees 0x1004 and 0x1008. In co-op they
read 1, the far zoom.

**Residual: mixed builds.** The co-op build ID does not cover
`sims-game`, so a build from before this change can join one after it. The
older build does not set the global to 1 at the start, so a tick-zero join
between the two can begin with different worlds, and an older host's
snapshot can carry another value. Covering `sims-game` in the build ID is a
`sims-net` change and is left out of this scope. Players on the same build
agree.

**Tests** (`game/tests/zoom_global.rs`):

- A house load writes 1, and a restore writes the zoom shown over the
  saved value and over any other value (forced).
- Zooming in and out writes 2, 3, 2, 1. A zoom at either end, a rotate, a
  scroll and a floor change leave a marker value alone.
- In co-op the host and the peer zoom their cameras to different zooms.
  Both keep 1, and their globals stay equal. Leaving, each global follows
  its own camera again.
- A host at Near and a peer at Medium, zoomed before the session, join at
  tick zero. The peer attaches its own world and takes no snapshot, then or
  later. Both worlds start at 1 and stay equal.
- A second start, hosting or joining, refused during a session leaves the
  shared global as it was on both peers.
- A join left before it connects: 1 while it starts, whatever the camera
  does, and the camera's zoom once it is left.

## 2. The queue icons' tooltips (#778)

In 1.91 the queue builder (`0x4d28df`, Live Mode only, `0x4d2903`) makes
an icon for each new action. It sets the icon's tooltip once, to the label
`0x41f167` gives the action (`0x4e87b7` → `0x4caaa3`). The refresh at
`0x4d2b2c` is gated by flag `0x80`, which the record's copy has just
cleared (`0x4e88be`), so it never runs. An icon that stays keeps its tooltip,
and the tooltip goes with its icon (`0x4d2bd3`).

The port:

- `Hud` keeps a `sims_ui::queue::QueueTooltips`.
- After each draw of the lot, `Game` syncs it with the queue just drawn
  (`Hud::sync_queue_tooltips`). That happens only in Live Mode, so nothing
  changes while the queue is hidden.
- `menu::action_label` gives a new icon its label:
  - the target object's TTAs string for the action's menu number, or else
    the menu number;
  - with `*` before a debug entry's, unless the action carries the entry's
    stored name (`entry_label`, as for the pie).
- `Hud::forget`, which runs at every restore, starts the tooltips afresh.
  A co-op snapshot restore drops them too (`Hud::forget_queue_tooltips`):
  an action ID of the world it replaces may name another action in the
  host's. A new `Hud`, made at each house opening, starts empty. Selecting
  another Sim rebuilds the queue, which drops the gone icons' tooltips.

**Tests** (`game/tests/queue_tooltips.rs`):

- a new icon's label, and no later label asked for an icon that stays;
- Options mode keeps the tooltips and gives none to the action ordered
  meanwhile, which gets its label on the return to Live Mode;
- another Sim and a restore leave no stale tooltip;
- a co-op snapshot restore drops every tooltip, and the icons are labelled
  anew.

**Residuals:**

- **Not drawn.** The port has no generic window tooltip, so
  `Hud::queue_tooltip` is read by tests only.
- **The name a tree gives an action** (`0x41f1ae`, kept at `+0x28`, which
  the label getter prefers) is not kept by the simulation yet.
  `action_label` falls back to the TTAs string, as the getter does without
  one.

## 3. The sell popup reads its preview graphic (#778)

The sell popup draws the object definition's preview graphic (`0x50cd37`
→ `0x4e52e4`, OBJD word 75). The port drew it only after some dialog had
read that graphic. Otherwise it fell back to graphic 0's balloon picture.

The HUD's draw now calls `Thumbnails::read_dialog_preview` for the popup's
object, beside the balloon read, in Buy mode and in Build mode's dispose
popup.

**Test** (`game/tests/dialogs.rs`): in both modes, a cold cache has no
preview for the held object before the draw and has it after.
