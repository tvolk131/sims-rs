# A co-op lot refuses local Undo/Redo, and a Family Bin member shows the hand cursor

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/boot/{modes.rs, build_mode.rs, buy_mode.rs, tests/live.rs}`
  - `crates/sims-ui/src/family_bin.rs`
  - `crates/sims-game/src/neighborhood/{mod.rs, shell_state.rs, tests/family_bin.rs}`
  - `crates/sims-game/src/app/{events.rs, launch.rs, mod.rs, shell.rs, window.rs, tests.rs, tests/cursor.rs}`

This closes two residuals:

- The first residual of
  [Pool and Water history](20261206-pool-water-history-reads-no-lock-and-pre848-store-test.md)
  (#856): `Lot::undo()` and `Lot::redo()` were not gated under co-op.
- Item 2 of the `sims-game` hook in
  [the portrait atlas entry](20261204-sims-ui-portrait-atlas-dest-picker-and-residuals.md)
  (#802): show the hand cursor while a member's button is hovered.

`Saved::FORMAT`, `SNAPSHOT_FORMAT` and `PROTOCOL_VERSION` are unchanged.

## 1. A co-op lot replays no local history

The lockstep protocol has no Undo or Redo command, so a replay on one peer
would split the shared world. The game already refused Undo/Redo during a
session (`Game::apply_buy_history`), but a direct `sims-vm` caller could
still replay history on an attached lot.

**Now.** `Lot::undo`, `Lot::redo`, `Lot::buy_undo` and `Lot::buy_redo`
return `Err(OrderError::Refused(_))` while `Lot::coop` is `Some`. The gate
sits after the `ready` check and before the emergency check, so a lot that
is not ready (a blocking dialog asking, a halted lot) still answers with
`ready`'s error first. These four are every
public history entry point (`undo` and `redo` reach `buy_undo` and
`buy_redo` through `HistoryKind::Buy`).

When they refuse:

- the world is untouched;
- all six stacks are untouched (`buy_undo`, `buy_redo`, `build_undo`,
  `build_redo`, `undo_order`, `redo_order`);
- once co-op detaches, the entry is still on top and replays under the
  usual checks. A co-op edit that changed what the entry recorded can
  still make it return `Ok(false)`, as any later edit can offline.

`can_undo` and `can_redo` still report what is on the stacks.

**Why a refusal and not `Ok(false)`.** `Ok(false)` already means "nothing to
undo" or "the entry did not apply". The other co-op gates on `Lot`
(`buy_cycle_slot`, `buy_sell_wall_object`) refuse the same way.

## 2. The hand cursor over a Family Bin member

**1.91.** Each member's button is made with `0x5e4b80(1)` at `0x542cbc`.
That sets `+0x16e`, so the button shows cursor `0x1a` (`0x5e4bb4`) while
hovered. Whether any other Family Bin control sets the flag was not read
here, so only the member buttons ask for the hand.

**Now.**

- `FamilyBin::wants_hand_cursor()` (`sims-ui`) is true while a member is
  hovered (`hovered_member()` is `Some`).
- `NeighborhoodShell::cursor()` returns `ShellCursor::Hand` only when all of
  these hold:
  - the screen is the Family Bin;
  - the shell has a pointer;
  - no shell modal is open;
  - the bin wants the hand.
- In every other case it returns `ShellCursor::Default`.

A modal keeps the bin's last hover, which is why the modal check is needed.

**The window.** `App::sync_cursor_icon` runs in `about_to_wait`, after
each batch of events and the tick. It calls `Window::set_cursor` only when
the wanted cursor differs from the last one set. `Hand` maps to winit's
`CursorIcon::Pointer` and `Default` to `CursorIcon::Default`.

Moving off the button, leaving the window, a modal opening and the bin
closing each put the arrow back. The last two need no pointer move.

A wheel scroll under a still pointer measures the hover again
(`FamilyBin::relayout`), so the member button the scroll brings under the
pointer lights and keeps the hand. `FamilyBin::scroll` alone still drops
the member hover, as before; the shell re-measures after it.

**Left as is.**

- A focus loss during a press clears the bin's hover
  (`release_outside`). If focus comes back without a pointer move, the
  arrow shows until the next move.
- A thumb drag over a window resized so small that the scrollbar goes
  (under 36 pixels high) can record a member hover while the drag is held.

The port uses the system's pointing hand, not 1.91's own cursor art.

## What would reopen this

- A co-op Undo/Redo command in the protocol.
- Porting 1.91's cursor art. The shell would then pass its cursor id
  instead of the system icon.
