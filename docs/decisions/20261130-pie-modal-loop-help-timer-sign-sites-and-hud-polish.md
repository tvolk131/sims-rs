# `cGZWinMgr::DoModal` hold, Help Topics 40 s auto-answer timer, zodiac-sign sites, and `#562` HUD polish

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{help.rs, hud.rs}`
  - `crates/sims-game/src/{hud.rs, game/{dialogs.rs, drawing.rs, ticking.rs, coop_shell.rs, tests.rs}}`
  - `crates/sims-game/tests/integration/{help.rs, non_modal_dialogs.rs}`
  - `crates/sims-viewer/src/hud.rs`
- **Track:** Game parity wave.
- **Follows:**
  - `20261129-help-system-dialog.md` (Help Topics vs 40 s auto-answer timer)
  - `20261130-hud-residuals-polish.md` (`JobHelpPress` across selection change, Help topic list mouse wheel, `Enter` during edge scroll)
  - `20261130-overhead-money-box-and-zodiac-sign.md` (remaining zodiac-sign write sites `0x528c9c`, `0x4ea693`)
  - `20261130-pet-need-bars-pass-order-meter-rounding-and-object-column.md` (pie menu modal loop vs live-panel update)

Public API changes:

- `sims_ui::hud::help_stays_open` (keeps an open balloon alive separately from press-guarding `help_matches_snapshot`);
- `sims_game::hud::Hud::{set_external_modal, do_modal_held}`.

There are no snapshot, store, or save format changes.

## Decision 1: `cGZWinMgr::DoModal` skips `0x604ae6` → `0x4ce390` for every modal loop

In the 1.91 executable, the normal main loop (`0x604a64..0x604af0`) dispatches Win32 messages, runs `cSimsApp::vtable[+0x24](0)` at `0x604ae6` (`0x4f59d5` → `0x4ce390`, which performs live-panel needs sampling, need-bar re-pointing, and the selection sign hook `0x51d23f`), and then runs `cSimsFramework::OnIdle` (`0x5d5e49`: interface clock tick `0x473509`, lot updates `0x46d9d6` when `[game+0x118] == 0 && [game+0x119] == 0`, window timers `0x5da820`, posted messages `0x5da782`, and window tree redraw / arrow fade `0x5d98a4` → `0x50c2fa`).

`cGZWinMgr::DoModal` (`0x5dab4b`, idle branch `0x5dac72..0x5dac77`) calls `cSimsFramework::OnIdle` (`0x5d5e49`) directly, **skipping `0x604ae6` (`0x4ce390`) completely**:

- The pie menu (`0x48d060..0x48d0bc` → `0x48d56c` → `0x5eba78` → `0x5dab4b`) sets the simulator pie-menu flag (`[0x6e48bc]->+0x1c->+0xd4 = 1`, checked at `0x46da75`) without calling `0x4d3d98(1)`, so lot ticks continue while `0x4ce390` is skipped.
- Help Topics (`0x53aaad` → `0x4f6b95` → `0x5dab4b`) calls `0x4d3d98(1)` (pausing lot ticks) and runs `DoModal`, so `0x4ce390` is skipped there too.
- Modal UI dialogs, blocking simulation dialogs (`0x436e32` → `0x4f6b95`, where `0x4f6bf1` calls `DoModal`), and modal special panels similarly run inside `DoModal` and skip `0x4ce390`.
- Non-modal simulation dialogs (`0x4f6c0e`) are regular child windows in the main tree, not `DoModal`, so `0x4ce390` keeps running while they are open.

The port generalizes the previous pie-menu-only hold (`menu_open`) into `Hud::do_modal_held()` (combining `menu`, `has_dialog()`, and `Game`-synced `external_modal` for Help Topics, blocking prompts, special panels, shop/book/phonebook, destination picker, co-op lobby, and shell overlays). While `do_modal_held()` is true:

- `update_needs_trend` and `sign_to_save` do not run (`0x4ce390` is skipped);
- `needs_sample_due`, `needs_sample_ready`, and `Hud::next_blink_us` (via `next_blink_us_with_modal`) suppress needs-sample wakeups so the window does not wake for skipped samples;
- for native `DoModal` loops (pie menu, Help Topics, modal UI dialogs, blocking simulation prompts, and special panels), the interface clock still ticks and visible need-bar arrows still fade while latched meters stay frozen;
- port-owned shell overlays (Save Manager, Photo Album, and travel confirmation dialogs) intentionally suspend `Game::advance_while` in single-player (holding the lot clock and timers beneath the shell overlay) while continuing co-op lockstep with `shell_modal` synced before `advance_while` so `external_modal` holds `0x4ce390`;
- non-modal simulation dialogs do not set `do_modal_held()`.

## Decision 2: Help Topics does not hold the 40-second simulation dialog auto-answer timer

Help Topics (`0x53aaad` → `0x4f6b95`) pauses lot ticks via `0x4d3d98(1)` and enters `cGZWinMgr::DoModal` (`0x5dab4b`). `DoModal` does not pause or cancel `[cGZWinMgr + 0x1cc]` timers: on every idle pass (`0x5dac77` → `0x5d5e49` → `0x5d5eb5` → `0x5ef849`), `0x5da820` checks wall-clock `timeGetTime()` against every registered timer deadline and sends message `0x1a` (`OnTimer` → `0x5248a8`) to expired dialog windows behind Help Topics. On timeout, `0x5248a8` presses the button down at 40 s and releases it after a 200 ms button-up phase (`0x524811` posts message `0x10` via `0x5da70c`, dispatched by `0x5da782` at `0x5ef86b` on the same pass), answering and closing the underlying non-modal simulation dialog while Help Topics stays open.

The port removes the single-player Help Topics exception from `Game::auto_answer_held()` and removes `Hud::delay_auto_answer` from `Game::advance_while`. Single-player now matches both the 1.91 binary and co-op on whether the timer runs: a non-modal simulation dialog behind Help Topics continues counting down and answers at 40 s while Help Topics stays open and lot ticks stay paused (without modeling the separate 200 ms button-up phase).

## Decision 3: `JobHelpPress` balloon stays open across selection changes on the Job tab

Every reference to the balloon pointer `[live_panel + 0x158]` in `cTSWinLivePanel` (`0x51bc00..0x51d400`), all 29 callers of `cTSWinBalloon::Dismiss` (`0x50fb7f`), `cTSWinLivePanel::SelectPerson` (`0x51c5a6`), `cTSWinJobPanel::Update` (`0x531050`), `cTSWinJobPanel::Hide` (`0x5de727`), and `cTSWinBalloon::Draw` (`0x50f882`) were traced:

- `cTSWinBalloon` is stored in `[live_panel + 0x158]` and attached to the game window at `0x51a0a2..0x51a0b5`, not as a child of `cTSWinJobPanel` (`[live_panel + 0x110]`). Its owner pointer `[balloon + 0x114]` (`cTSWinJobPanel`) is used only to position the balloon rectangle (`0x51004b`); neither `Draw` nor `Layout` checks whether the job subpanel or gadget button is visible.
- On selection change (`0x51c5a6`), panel 5 (Relationships, `0x51cb1e`) and panel 6 (Interests, `0x51cb76`) refresh an open balloon via `0x50fbdf`. Panel 3 (Job/School/Pet/Fame, `0x51cb81..0x51ccfc`) only hides/shows subpanels and never calls `0x50fb7f`, `0x50fbdf`, or `0x530af1`.
- `cTSWinJobPanel::Update` (`0x531050`) hides the Friends gadget when the family has enough friends, but never calls `0x50fb7f`.
- Dismissal occurs on switching panels (`0x51d375` → `0x50fb7f`), clicking outside `cTSWinLivePanel` (`0x51d2ee`/`0x51d32c` → `0x50fb7f`), or pressing the same gadget again (`0x530a12`).

The port separates press guarding (`help_matches_snapshot`, which still rejects presses on hidden gadgets or non-adult Job subpanels) from open-balloon retention (`help_stays_open`, which keeps an open `Help::JobGadget(_)` alive with its press-time `JobHelpPress` text while `Panel::Job` stays open for any selected resident, including switching to another adult, a child, a pet, or a Fame panel, or when the Friends gadget hides).

## Decision 4: Help Topics mouse-wheel input is a no-op

In 1.91, `WM_MOUSEWHEEL` (`0x20a`) translates at `0x5d68a7..0x5d68df` to GZ message `0xe`, which `cGZWin::DoMessage` (`0x5dcbcc`) dispatches to `vtable[+0x104]`. All three Help Topics controls — the dialog (`0x66b928`), the topic list (`0x675734`), and its scrollbar (`0x675ac8`) — inherit `0x5dd9b8` (pass-through no-op), unlike other windows that override `+0x104` (such as `0x4cb469` and `0x4d20a2`).

`HelpDialog::wheel` now returns `false` without scrolling or releasing a held scrollbar thumb over either pane.

## Decision 5: `Enter` during an ongoing edge scroll completes its 250 ms glide and holds follow

Tracing `0x4d53f7`, `0x4d5100..0x4d5165`, `0x4a81cc`, `0x4a8a18..0x4a8a32`, and `0x4a8b3e..0x4a8b6c`:

- Entering edge-scroll mode (`0x4d53f7`) unfollows once (`0x586db2(0)`).
- Subsequent edge-scroll steps (`0x4d5160`) call `0x4a81cc(new_x, new_y, 0)`, which moves the camera origin without clearing `[view + 0x1a4]` (the 250 ms smooth-glide flag) and without unfollowing.
- On every frame (`0x4a8a18..0x4a8b6c`), an active smooth glide (`[view + 0x1a4] != 0`) interpolates and overwrites the camera origin until its 250 ms finishes, after which per-frame follow (`[0x6f6bac] != 0 && [view + 0x1a4] == 0`) snaps the camera onto the followed person.

`Game::edge_scroll` previously routed steps through `move_camera`, which unconditionally cleared `self.camera_pan` and displaced the view before render. `edge_scroll` now leaves the camera and `self.camera_pan` untouched while a smooth pan or live follow is active, and `is_edge_scrolling` suppresses redundant display-cadence wakeups once follow owns an already-entered edge band (while still waking for the first edge entry that ends follow and letting `camera_panning()` drive the glide), so pressing `Enter` during an ongoing edge scroll runs the full 250 ms glide uninterrupted and holds follow on the person without single-frame jitter; toggling follow off resumes edge scrolling immediately.

## Decision 6: Remaining zodiac-sign write sites traced (`0x4ea693`, `0x528c9c`)

All four callers of `0x4841fc` were verified; the two write sites not yet wired in the port are:

- **`0x4ea693`** (neighbor-record fallback lookup inside `0x4ea662(neighbor_id)`, which `cTSWinLivePanel::SelectPerson` calls at `0x51cd09`, computing the sign at `0x51cd3e` and writing `data[70]` at `0x51cd44`): when the selected family member has no person object on the lot (`0x4e9608` returns null), `0x4ea662` falls back at `0x4ea693` to `0x4ea192(neighbor_id)` and returns `&neighbor->data[0]` (`nbr + 0x74`), so `0x51cd44` writes `data[70]` into the neighborhood record. In the port, `Snapshot::residents` and `world.selected` currently represent on-lot people only, so an off-lot family member cannot be selected in the live panel.
- **`0x528c9c`** (Relationships card tip `0x528bdd`, `0x528c50..0x528ca7`): when a relationship card balloon opens for neighbor `[esi + 0x194]`, `0x4e9af8` checks that traits are present, `0x4ea662` fetches the person or neighbor data array, and if `word [eax + 0x8c]` (`data[70]`) is `0`, `0x4841fc` computes the nearest sign and writes `word [ebx + 0x8c], ax` at `0x528c9c`. In the port, `Kind::Relation` cards currently have `command: None` and no card balloon UI surface.

Both sites stay documented as exact residuals until off-lot portrait selection and Relationships card tooltips are built.

## Residuals

- **Off-lot family member zodiac write (`0x4ea693`):** requires selecting an off-lot family member in the live panel and writing `data[70]` to the matching `world.neighbors` record when on-lot lookup misses.
- **Relationships card tooltip & zodiac write (`0x528c9c`):** requires implementing the Relationships card balloon (`0x51c08d..0x51c0ef` → `0x528bdd`), which writes `data[70]` via `0x4ea662` + `0x4841fc` when `0`.
- **Guest wall-clock delta in `pie-open-a` (27 px):** unchanged from `#576`; exact `DoModal` semantics are now in place while the unrecorded guest `timeGetTime()` delta between capture frames remains a replay input limitation.

## Roadmap

- Wire `0x528c9c` when Relationships card balloons (`0x528bdd`) are implemented.
- Wire `0x4ea693` when off-lot family member selection is supported in the live panel.
- Continue closing remaining HUD/presentation parity items against the 28-scene ratchet and 1.91 captures.
