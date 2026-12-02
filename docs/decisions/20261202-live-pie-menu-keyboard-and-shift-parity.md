# Live Mode Pie Menu: Tab, Escape, Space and Shift-Held Picks

*Decided 2026-12-02.*

- **Status:** Accepted
- **Closes:** the host residuals for Tab, Escape and Space (`0x51ba1c`) and
  for Shift keep-open (`0x48dd67`) listed in
  `20261201-live-mode-pie-autonomy-queue-parity.md`. That entry stays as it
  was; this one replaces only those residuals.
- **Scope:**
  - `crates/sims-game/src/game/pointer/pie_keys.rs` (new: `PieKey`,
    `Game::pie_key`)
  - `crates/sims-game/src/menu.rs` (`Menu::next_page`, `escape`, `rerun`,
    `keep_open_after_pick`, `opened_at`, `page`, `in_submenu`)
  - `crates/sims-game/src/game/commands.rs` (`Game::cycle_next_sim`, the
    unguarded body of `select_next_sim`)
  - `crates/sims-game/src/game/coop_shell.rs` (a co-op batch resolves
    Space's waiting press)
  - `crates/sims-game/src/hud/pointer.rs` (`Hud::release_menu_keeping`)
  - `crates/sims-game/src/game/pointer/release.rs` (Shift at the pick)
  - `crates/sims-game/src/game/buy_mode.rs` (`escape_lot` asks the pie
    first)
  - `crates/sims-game/src/app/{input,shell}.rs` (key routing, pointer warp
    after Escape, Shift synced before a left release)
  - `crates/sims-ui/src/pie.rs` (`Pie::back`, shared by a dead-zone press
    and Escape)
- **Tests:**
  - `game/tests/pie_keys.rs`: eight open-pack tests, including two on a
    co-op host.
  - `app/tests/hotkeys.rs`: `an_open_pie_takes_tab_and_space_before_the_lot_hotkeys`.
  - Three `menu.rs` unit tests.
  - None of them needs the private install or captures.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. Nothing saved or
sent on the wire changes. Every changed path is player keyboard input, or a
release while Shift is held, and no recording or ratchet scene drives either.
The strict recordings, Scenarios 1–4 / 3B and the 28-scene ratchet stay
byte-identical, and `ratchet.txt` is untouched. No sound is added: the pick
and error sounds `0x4d2cb7` / `0x492a72` stay out of scope.

## Where the keys go while a pie is open (verified, 1.91)

The picker runs the pie modally: `0x48d56c` → `vf+0x258` `0x5eba78` (sets
`+0x18c`) → window manager `0x5dab4b`, which moves keyboard focus
(`[0x6fe944]+0x20`) to the menu window.

`cTSPieMenu` (vtable `0x674b54`) keeps the base window's message hook,
`vf+0x12c = 0x5dda73`. That hook hands every message to the window's owner
`[+0x40]`, here the Live Mode people panel `cWinLive` (vtable `0x66c618`,
handler `vf+0x12c = 0x51b7f6`). Message `0x12` reaches `0x51ba1c`, which works
like this:

| Key | Code | What `0x51ba1c` does |
|---|---|---|
| Tab | 9 | Answers −3 to the visible menu: the submenu `+0xe0` if `vf+0x1f4` `0x5eb7c2` (byte `+0x14c`) says it is shown, otherwise the first menu `+0xdc`. Nothing happens when neither is shown. |
| Escape | 0x1b | The same, with −1. |
| Space | 0x20 | Calls `0x445501` on `[[0x6e48bc]]+0x14` (next Sim) **unconditionally** (`0x51ba53`..`0x51ba5d`), then answers −2 to the visible menu. |
| Z / z | 0x5a / 0x7a | `0x40760d(0xd8, 0)`. |
| Any other key | | Swallowed: `0x51c4b0` returns 1. |

The answer goes through `vf+0x268` `0x5eb762`. While the modal flag `+0x18c`
is set, it posts message `0x10` with the code through `0x5dad37`, clears
`+0x14c`/`+0x14d` and so ends the modal loop. The picker reads the answer
at `0x48da80`.

The lot window's key handler, `0x4d12b1`, never sees these keys while a pie
is open. Its Tab steps the floor (`0x4d1324` → `0x4d150c`). Its Escape hides
the tutorial marker and cancels tools (`0x4d14a5`).

### The picker's answers

- **−3, the next page** (`0x48dac2`): `+0x64 = (count >= +0x64 + 12) ?
  +0x64 + 12 : 0`, which is what `Pie::next_page` does. The picker then jumps
  to its loop head, `0x48d8d0`. That refills the open menu (`vf+0x1a4`) and
  runs it again, and placement (`0x5ebab2`) and the cursor read
  (`0x5ebd05`..`0x5ebd29`) run with it. Each run reads the left button
  first (`0x48d992`, `GetAsyncKeyState(VK_LBUTTON)`), and placement
  (`0x5ebadd`..) clears moved (`+0x154`, then set again if the menu had to
  move to stay on screen) and sets click-to-choose (`+0x14e`) to "the
  button is up". So a rerun with the button down waits for that button's
  release, as a newly opened menu does.
- **−1, Escape** (`0x48daf4`): if a submenu is open (`[+0x5c] > 0`) and the
  menu's dead zone (int `+0x160`, `vf+0x1d0` `0x5eb9af`) is at least the
  pointer's distance from its middle (float `+0x164`, `vf+0x1c8` `0x5eb9a1`):
  - set `[+0x5c] = 0`;
  - close the submenu head (`0x587cb0` → `0x46213e`);
  - loop.

  Otherwise go to `0x48dc2a`, which calls `0x48dce2(0)` and returns 0, closing
  the pie.
- **−2, Space** (`0x48dc0d`): if a submenu is open, reset `+0x5c` and call
  `0x587cb0`. Then call `0x48dce2(-2)` and return −2. The caller then runs
  `0x48d09e`..`0x48d103`:
  - `[esi+0x2e] = -1`;
  - `0x48c834(old, -1, -1)` and `0x48c834(0, -1, -1)` (the object under the
    pointer becomes none, `+0xfc = 0`);
  - the tool's `vf+0x1c` gets the **same** press event (`ebp+8`, `+0xc`,
    `+0x10`, `edi`);
  - it jumps back into the press handler at `0x48cc2e`, which reads the
    selected Sim (`0x49293c` → `0x4456e4`).

  So the pie closes and the original click runs again for the Sim just
  selected. That click opens the same object's pie at the same place.

### A pick with Shift held (`0x48dd67`, verified)

A pick reaches this function as `cWinLive` message `0xf` → `0x51bb2b`.

1. `shift = GetKeyState(VK_SHIFT) < 0` (IAT `0x666354`).
2. `idx = [+0xd4] + [+0x64]`. An index out of range fails.
3. A submenu entry (`entry+0x14 != 0`) closes through `vf+0x26c` and returns
   1, so the picker opens the submenu, Shift or not.
4. An action with no object, or one that `0x45d20b` refuses, fails.
5. **Success:** play `0x4d2cb7`. With Shift held, call `0x587cba` and leave
   the menu open; otherwise close through `vf+0x26c` (`0x5eb79e`, which
   answers `[+0xd4]`). Return 1.
6. **Failure** (`0x48de33`): close through `vf+0x26c` only when Shift is
   **not** held, then play `0x492a72` and return 0. With Shift held, a
   refused pick also leaves the pie open.

The menu that stays open is the same menu. It is not listed again, its level
and page stay, and its highlighted entry `[+0xd4]` stays. The pick is a
notice the menu sends its owner from inside the still-running modal loop: the
choosing release (`0x5eb433` → `0x5eb47f`) calls `vf+0x1ac`, which reaches
`cWinLive` and `0x51bb6b` → `0x48dd67`. The menu is therefore **not** run
again: the release leaves click-to-choose (`+0x14e`) as it was (only the
settling path `0x5eb476` sets it) and clears moved (`+0x154`, `0x5eb4b3`). `0x587cba` is
`mov ecx, 0x6f6cc8; jmp 0x462f28`, which acts on the pie-head controller:

- `+0x58 = [0x6e52cc]`;
- `+0x40 = now` (`[0x6e54e0]`);
- `+0x44 = now + [0x6e52c8]`.

While `+0x44` is non-zero, the head draw (`0x462366`, `0x46240b`) treats the
highlight as none and zeroes the pointer tilt. It clears `+0x44` once `now`
passes it (`0x462a09`..`0x462a18`). `+0x58` is the target of the smoothed
lean `+0x54` (`0x462a1c`).

## What the port does

- **Tab.** `App::key` sends Tab and Space to `Game::pie_key` before
  `classify_lot_hotkey` whenever a pie is open, unless Alt is held. `0x51ba1c`
  reads no modifier, but Alt chords stay the system's.
  - `Menu::next_page` pages the open level (the first menu or a submenu) and
    lays the menus out again at once, so the next hover, press or draw hits
    the new page.
  - If placement had to move the menu, the pointer warps to its middle, as
    when backing out, and the optional animated backdrop is re-anchored on
    the new centre (as for a resize).
  - `Menu::rerun` takes the menu's mode from the button, which the menu's
    `held` follows: with the button up the menu is settled, with it down it
    is on its opening press again. `moved` is the new layout's.
  - The game's highlight is found again at once from the current pointer
    (`Game::highlight`, event `0xe` → `0x48df28`), so a release there
    chooses what is now under it.
  - The floor does not change. With no pie open, Tab is still
    `LotHotkey::ToggleFloor`.
- **Escape.** `Game::escape_lot` asks `Game::pie_key(Escape)` first, so an
  open pie takes Escape before the tutorial marker, the Camera strip, help
  balloons and tool cancelling. `Menu::escape` goes back to the first menu's
  first page through `Pie::back`, exactly as a press in the submenu's dead
  zone does. It does that only when a submenu is open and the pointer is
  within `DEAD_ZONE` of its middle. Otherwise the pie closes. After a
  submenu opens, the pointer is warped to its middle, so the usual Escape
  goes back. A pointer outside the window counts as past the dead zone. The
  App moves the pointer after Escape, in case backing out warped it. The
  menu then runs again from the button (`Menu::rerun`) and the highlight is
  found again, as for Tab.
- **Space.** `Game::pie_key(Space)` remembers where the pie opened
  (`Menu::opened_at`) and whether the button is down (`Menu::held`), calls
  `Game::cycle_next_sim` (the body of `select_next_sim` without its hotkey
  guards, as `0x51ba53` calls `0x445501` unconditionally, so an open Camera
  strip does not stop it; it closes the pie and plays `UI_click`, as
  before), closes the pie, and presses again at that point. When the next
  Sim is the one already selected (a one-Sim household), `0x445449`
  returns at once (`0x445460`..`0x445465`): nothing is selected, centred or
  clicked, and the pie opens again for the same Sim.
  - `Game::under`, then `Game::open_menu`, for the Sim now selected.
  - The new pie runs from the button (`Menu::rerun`), as the picker runs
    any pie: after a finished click (button up) it is settled, so the next
    click chooses; with the opening button still down, its release in the
    dead zone settles it.
  - The pointer stays where the player has it, not at the press point,
    unless placement moved the menu; the highlight is found again from it.
  - **Co-op.** Selecting is a lockstep command (`SelectPerson`), so the
    local selection has not changed when Space returns. The press again
    waits (`Game::pie_repress`) until a batch runs the local player's
    `SelectPerson` **for the Sim Space chose**. An earlier selection of
    another Sim still in flight does not count. `apply_coop_batch_side_effects`
    then opens the pie if that Sim is selected, Live Mode is up, no pie is
    open and no dialog or travel is in front. A refused selection drops it.
  - It is forgotten by a press, Escape, another pie key, another selection,
    any mode change (`set_mode`, so Buy and back to Live does not revive
    it) and a restored co-op snapshot.
  - A left release while it waits marks the button up, so the pie it opens
    is settled.
  - The App applies the new pie's placement warp on its tick
    (`App::move_pointer`), since no input event follows the batch.
  - `open_menu` lists through `coop_entries` as usual.
- **Shift.** `Game::release` passes `shift_held` (from `set_shift`, which
  winit's `ModifiersChanged` already drives) to `Hud::release_menu_keeping`.
  - A choice with Shift held still runs `Command::ChooseInteraction`
    (`Game::order`), queued or refused.
  - The menu stays open on the same level and page with the same entries
    (`Menu::keep_open_after_pick`: button up, not moved). Click-to-choose
    stays as the release left it: a pick dragged off the opening press
    leaves the menu on that press, so a release in the dead zone then
    settles it; a pick from a settled menu leaves it settled.
  - The game's highlighted entry is kept, so no new hover check runs.
  - A submenu entry still opens its submenu.
  - Without Shift every choice closes the pie, as before.
  - The App syncs Shift into the game before every left release, so a game
    attached after the modifiers last changed reads the key as it is now
    (`GetKeyState` at the pick).
- **Co-op.** Keep-open is the local interface's alone. The pick goes out as
  `SimActionPick` exactly as without Shift, and the shared world does not
  change until lockstep runs it. The co-op test checks the world hash.
- **Repeats.** A held Tab or Space's auto-repeats are used up with no effect
  while a pie is open. They neither page again nor fall through to the floor
  or next-Sim keys. Escape already ignores repeats.
- **Focus precedence.** `pie_key` returns `None`, and the key goes on to the
  lot's hotkeys as before, in three cases: no pie is open, a dialog is in
  front (`Game::has_dialog`), or the travel splash is up. Modal dialogs, text
  entry, the co-op lobby, shell overlays and the cheat console still take
  their keys first in `App::window_event`, as they did.

## Residuals

- **The pie head on a Shift pick** (`0x587cba` → `0x462f28`) is not ported.
  - The two globals it reads, `[0x6e52cc]` and `[0x6e52c8]`, are zero in the
    image, and no code writes them; the only references are `0x462f29` and
    `0x462f3a`.
  - So the hold runs out the same millisecond (`now + 0`), and the head's
    next frame recomputes `+0x58` at `0x46280d`/`0x462815` before it is used.
  - At most one frame, drawn in the same millisecond as the pick, shows the
    head unhighlighted. The port leaves `PieAnimState` as it is rather than
    model a hold of zero length.
- **Keys other than Tab, Escape, Space and Z are swallowed** in the original
  while a pie runs (`0x51c4b0` returns 1). The port still lets the remaining
  lot hotkeys through: speed, pause, camera, modes and so on.
  - Whether the modal loop really delivers *every* key to the menu window,
    rather than letting accelerators through, is **unverified**. The
    focus-to-owner chain above is verified only for message `0x12`.
  - Closing this needs a harness run with a pie open. It is left for that.
- **Z / z** (`0x40760d(0xd8, 0)`) is not wired. It is neither a pie answer
  nor in scope.
- **Repeat handling** is **unverified** against `0x5dab4b`'s key path: the
  original may page once per auto-repeat. The port uses a held key once.
- **The pointer distance** the original tests on Escape is `+0x164`, the
  distance stored at the last mouse move (`0x5eb7c9`). The port measures
  from the game's current pointer, which is the same point unless the
  pointer left the window; the port then closes.
- **Space with stale pick buffers** does not press again: the pie closes and
  the new Sim is selected. The buffers are stale, for example, after a
  camera pan that has not been drawn yet (`press_pick_buffers_stale`). The
  original picks from its last drawn buffers, so the two can differ only in
  that frame.
- **Space in co-op** opens the new pie when the selection's batch runs,
  one lockstep round trip after the key, rather than within the same
  message as the original does. Until then no pie shows, never one for the
  old Sim.
- **The button state** for a rerun is the menu's `held`, which follows the
  host's left button only over the open pie (it is set at the opening
  press and by presses on the pie, and cleared by releases). The original
  reads the physical button (`GetAsyncKeyState`). They differ only if the
  button changed while the pie had no mouse events, which the host routes
  to the open pie anyway.
- **A co-op Space whose selection never goes out** (`submit_command`
  failed; the note says so) leaves its waiting press armed. Only a batch
  carrying the local `SelectPerson` for that Sim fires it, so it opens
  nothing, and the next press, key, selection or mode change forgets it.
- **The lot's own Space hotkey on a one-Sim lot** still centres the camera
  through the portrait path, as before this change. The pie's Space
  follows `0x445449` and does nothing; the hotkey's existing behaviour was
  not re-audited here.
- **Sounds** (`0x4d2cb7` on a queued pick, `0x492a72` on a refused one) are
  still not played, as `20261201-live-mode-pie-autonomy-queue-parity.md`
  records. Adding them would change recorded audio.

Reopen this if a harness capture with a pie open shows other hotkeys acting
or Tab auto-repeating, or if the pie-head globals turn out to be written at
run time.
