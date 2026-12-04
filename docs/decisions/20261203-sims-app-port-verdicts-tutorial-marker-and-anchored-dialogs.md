# sims-app's last PORT verdicts are superseded; the tutorial marker and the dialog timer are closed; the anchored dialog's anchor is specified

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `docs/salvage-audit.md` and this record only. No code
  changes; no crate is touched.
- **Settles:** sims-app backlog item 5 (`docs/legacy-mining-audit.md`, the
  unexecuted PORT verdicts in the `### App` section of
  `docs/salvage-audit.md`).
- **Audits:** sims-app backlog items 1 (the tutorial highlight marker) and
  2 (the 40 s auto-answer timer and the anchored dialog placement).

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

## Decision 1: `owned_worker.rs` and `bin/inspector.rs` are superseded

Neither file holds a game rule, a format detail or an address that the
ported crates lack. Neither contains a hex constant, and neither has any
logic beyond plumbing and display.

- `legacy-final:crates/sims-app/src/original_viewer/owned_worker.rs` is a
  generic single-owner worker: one thread owns a mutable value, a
  capacity-one channel feeds it work, and the last immutable publication
  stays readable while an update runs. Its only imports are `std::sync`,
  `std::thread` and the legacy window-session monitor. It imports no sims
  crate.
  - **Superseded by** `sims-game`'s design: the sim runs on the main thread
    under `Game::advance`, the lot picture is cached by
    `sims_render::LotCache`, and the one piece of work that leaves the main
    thread, writing a save, goes to `sims_game::autosave_worker`.
  - Nothing in the port needs a second owner thread. A future
    render-thread split would start from the fixed-timestep plan in
    `docs/salvage-audit.md` ("Framework"), not from this worker.
- `legacy-final:crates/sims-app/src/bin/inspector.rs` is an iced asset browser.
  It lists a cabinet's resources, previews sprites by channel and scale, and
  shows an object's interaction table, behaviour trees and raw chunks. It
  holds no knowledge of its own: every read goes through `sims_content` and
  `sims_formats`.
  - **Superseded by** three tools:
    - `sims-cli` (`sims census` decodes every resource under a directory
      and tallies failures; `install`, `houses` and `boot` cover the
      install, the houses and a loaded lot);
    - `sims-antics` (`lift`, `compile`, `lint`, `verify`, `verify-equiv`:
      an object's behaviour trees and tables as checked source);
    - `sims-viewer` and `people-viewer` (sprites, objects and people as the
      game draws them).
  - An iced browser of raw chunks adds nothing that these tools lack, so
    it is not rebuilt.

Both PORT bullets in `docs/salvage-audit.md` become **SUPERSEDED**. The
other App verdicts are unchanged.

## Decision 2: the tutorial highlight marker (item 1) is closed, with two exact residuals

#516 ported `0x5de13f` (ADR `20261127-ui-hud-parity-polish.md`,
Decision 4). The port is `sims_ui::tutorial` (bitmap 4980, three cells,
sequence 0, 1, 2, 1), plus `sims-game`'s `TutorialMarker`, `MarkerTarget`
and `marker_target_rect`. The audit re-read every piece:

| Piece | 1.91 | Port | Verdict |
| --- | --- | --- | --- |
| Position | `0x5de13f`: `x = tx + (tw − mw) / 2` (cdq/sar), `y = ty − mh − 3` | `tutorial::origin` | Same |
| Show | vtable 0x6747b8 `+0x94` → `0x5e9a83` | `place_tutorial_marker` | **Differs** (residual B) |
| Hide | `+0x98` → `0x5e9ab5`; a modal hides it (`0x5dab61`) | `hidden_by_modal`, cleared target | Same |
| Animation store | `0x5e999a(bitmap, n, rate)`: bitmap `+0xd4`, count `+0xd8`, rate `+0xdc` | `MARKER`, `FRAMES` | Same |
| Step | `0x5e9a0a`: unregister (`0x5daf6c`); direction `+0xe0` flips to −1 at `count − 1` and to +1 at 0; index `+0xe4 += direction`; call `+0x168` (`0x5de715`); re-arm | `SEQUENCE`, `cell_at` | Same order |
| Period | `0x5e9aef`: armed only if rate > 0.0 (`0x66657c`); period `_ftol(1 / rate × 1000.0 (0x6687a0) + 0.5 (0x666578))`; `0x5daf06` sets the deadline at `timeGetTime` (`[0x666400]`) + period | `FRAME_US = 1_000_000 / 6` | **Differs** (residual A) |
| Targets | any window by id | any laid-out HUD button, toggle or cell by id, portraits, the first relationship control | Same |

The legacy target table (`legacy/.../ui_publication/view.rs`, which mapped
eight control ids and the needs panel) is superseded. The port looks up
any laid-out control by id; the needs id is a live-strip button.

**Residual A: the cell is 167 ms, not 166.667 ms.** With rate 6.0,
`0x5e9aef` rounds to a whole 167 ms. It re-arms after each step, at
service time, so the phase cannot drift back. In the port, `FRAME_US` should
become `167_000`. Then `cell_at` and `next_cell_us` follow, and the unit
test's multiples still hold. Over one 4-cell cycle the port is now 1.3 ms
early; over a minute, about 120 ms, or 0.7 of a cell.

**Residual B: moving a shown marker keeps its phase.** `0x5e9a83` resets
the index to 0 and the direction to +1, and arms the timer, *only when the
window is not visible*. A visible marker that `0x5de13f` moves to another
control keeps its cell and its timer. `Game::place_tutorial_marker`
(`crates/sims-game/src/game/ticking.rs`) instead builds a new
`TutorialMarker` with `shown_us = clock_us` whenever the target changes.
The fix: when a marker exists and is not `hidden_by_modal`, change only its
`target` and keep `shown_us`. The restart after a modal
(`draw_tutorial_marker`, which matches hide then show) and after a clear
stay as they are.

Both residuals are for `sims-ui` / `sims-game`, and neither changes save
data or the wire.

## Decision 3: the 40 s timer (item 2) is closed

#510 ported it (`sims_ui::dialog_timer`, ADR
`20261126-non-modal-dialogs-catalog-text-coop-build-id.md` Decision 2), and
the wiring lives in `sims-game`'s `hud/vm_dialogs.rs`. Re-verified:

- `0x436c89`: `push 0x9c40; push [ebp − 0x18]; call 0x523a76`, a 40000 ms
  timer, matching `AUTO_ANSWER_US = 40_000_000`.
- The guard before it (`0x436c76..0x436c84`) skips the timer for dialog
  kind 4, for the kind held in `ebx`, and for an anchored record
  (`[esi + 0x6c] != 0`). This matches `auto_answer_status(operands,
  anchored)`.
- The dialog object is cTSObjectDialog (vtable `0x666ddc`, constructed at
  `0x436dd8..0x436deb`).

Nothing remains to port for the timer.

## Decision 4: the anchored dialog's anchor and caller (item 2)

ADR `20261202-sims-ui-191-parity-verification.md` already recorded the
placement modes. The port keeps a corner placement because its layout is not
given the anchor. This record specifies the anchor and the caller, so
`sims-ui` and `sims-game` can pass it.

### The caller (`0x436cea..0x436d5e`)

1. `W = [[[0x6f2a58] + 0x84] + 0x11ac]` is the tutorial icon (cTutorialIcon,
   vtable `0x669c90`, built by `0x4ff69f` at `0x4d0759`; ported as
   `sims_ui::tutorial_icon`). The block runs only if `W` is set and the
   record's anchored byte `+0x6c` is set.
2. The anchor rect `A` comes from `0x4ff7fa(W, &A)`. It returns the icon's
   remembered rect `W + 0x10c..0x118` if that is non-empty (`right > left`
   and `bottom > top`). Otherwise the caller uses `W`'s own window rect
   `W + 0x7c..0x88`.
3. `dialog.0x5235f5(1, &A)` stores mode 1 at `+0x12c` and the anchor at
   `+0x130..0x13c`. A mode of 1 or 2 with a null rect becomes 0.
4. The dialog is shown (`+0x98`), then the icon is shown (`W.+0x94`).
5. `0x436d71(W)` tests `W`'s flag 0x2000 (`+0x8c`) and re-registers `W` with
   the root (`0x5d9987` if clear, `0x5d99ff` if set).
6. `0x4ffa01(W, dialog)` sets `W + 0x108 = dialog`, and `W + 0x100 = 1` if
   `W`'s rect equals its home rect (`+0xd8..0xe4`), else 5. This starts the
   icon's zoom states (`0x4ffbb3`), which the port does not draw (ADR
   `20261201-budget-dialog-and-tutorial-icon.md`).

### The remembered rect `W + 0x10c`

- The constructor (`0x4ff6fe`) sets all four words to −1, which is empty.
- **Closing** an anchored dialog (`0x437058`, called from `0x443aa9`,
  `0x444c4b` and `0x451581`) stores the dialog's rect `+0x7c` there
  through `0x4ff7d7`, guarded on `W` and `+0x6c` (`0x43708f..0x43709e`).
- **Answering** one (`0x4370be`, called from `0x435d74`) shows the icon,
  runs `0x436d71`, then `0x4ffa53(W, dialog)`. This moves `W` onto the
  dialog's rect (`+0x60`), stores that rect at `+0x10c`, and sets state 3,
  the zoom from the dialog back home.
- Two cases of the interface's signal handler (`0x4f65dd`) reset it to −1
  through `0x4ffd1d`, which also sets the state to 0. The calls are at
  `0x4f67a9` and `0x4f6838`; this audit did not name their signals.

So the first anchored dialog anchors on the icon's home. A later one,
before the reset, anchors on where the last anchored dialog stood, so it
reappears in the same place.

### Mode 1 placement (`0x523d3e..0x523ee2`, after sizing at `0x523fe3` and the dispatch at `0x523b43`)

- Let the root rect be `R = [0x6fe944] → 0x4b4491 ([this + 0x2c]) → +0x7c`,
  as (L, T, R, B). Then `cx = (R + L) / 2` and `cy = (B + T) / 2`, truncated.
- The quarters are q0 = (0, 0, cx, cy), q1 = (cx, 0, R, cy),
  q2 = (0, cy, cx, B) and q3 = (cx, cy, R, B). They start at 0, not at
  L and T; the root's L and T are 0 anyway.
- For each quarter, take `q ∩ A` (`0x5de95f`; all zeros if empty) and its
  area `(r − l)·(b − t)`. The strictly largest wins; ties keep the earlier
  quarter; no overlap gives q0.
- The dialog D, normalized to its size, is put by the anchor's corner for
  that quarter:
  - q0: left = A.l, top = A.t;
  - q1: right = A.r, top = A.t (`0x523e83`);
  - q2: left = A.l, bottom = A.b (`0x523e67`);
  - q3: right = A.r, bottom = A.b (`0x523e4b`).
- It is placed through vtable `+0x60(l, t, r, b)`. Nothing is clamped to
  the root.

### Expected result, and the port's gap

At 800×600 the icon's home is (754, 1)–(799, 46), with right and bottom
exclusive (`tutorial_icon.rs`: `view.x + view.width − 1 − 45`, `view.y + 1`,
side 45). It lies wholly in q1. So 1.91 puts a `w`-wide anchored dialog at
**x = 799 − w, y = 1**. The port (`crates/sims-ui/src/dialog/layout.rs`,
the `presentation.anchored` branch) puts it at x = 800 − w, y = 0, which is
1 px right and 1 px up.

### Caller spec for the port

- **`sims-ui`.** The dialog layout takes an optional anchor rect in window
  coordinates. When it is present, the layout applies the mode 1 rule above
  instead of the corner branch. Keep the port's existing guard for a dialog
  larger than the window, which is a recorded divergence.
- **`sims-game`.** The game owns the anchor:
  - it keeps the icon's remembered rect (starting empty);
  - it passes the remembered rect if non-empty, else the icon's current
    rect (its home unless the zoom has moved it);
  - on an anchored dialog's close it stores the dialog's rect, and on its
    answer it stores the rect and starts the zoom home;
  - it clears the rect where `0x4ffd1d` runs, once those two signals are
    named.
- An unanchored or modal dialog is unchanged (mode 0, centred via `+0x64`).
  Mode 2 (`0x523b5f..0x523d3b`) has no caller in this path and needs no
  port.

## Consequences

- `docs/salvage-audit.md`'s App section has no unexecuted PORT verdict
  left.
- Items 1 and 2 are closed except for the three residuals above:
  - the 167 ms cell;
  - the marker's kept phase;
  - the anchor rect and the 1 px placement.
  Each is a small `sims-ui` / `sims-game` change with this record as its
  spec.
