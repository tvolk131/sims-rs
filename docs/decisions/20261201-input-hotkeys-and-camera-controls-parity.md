# 1.91 Keyboard Shortcuts, Hotkeys, and Camera/Build Controls Parity

Date: 2026-12-01

Branch: `t3/input-hotkeys-and-camera-controls-parity`

## Summary

This decision record audits the complete Complete Collection 1.91 lot keyboard and camera/build control surface against `sims-rs`, documents every verified binary entry point, records what was already wired, and specifies the parity and safety fixes landed in this change.

## Verified Complete Collection 1.91 Hotkey Table

All addresses below were verified directly against Complete Collection 1.91 (`Sims.exe`, image base `0x00400000`):

### `cTSLotView::OnChar` (`0x4d0ef0..0x4d12ae`)

| Input | 1.91 Address | 1.91 Behavior | `sims-rs` Status |
|---|---|---|---|
| `+` / `=` (and Numpad `+`) | `0x4d0f39`, `0x4d0f4d` → `0x4d0f67` → `0x4cedc0(1)` | Zoom camera in | Wired (`LotHotkey::Move(Move::ZoomIn)`) |
| `-` / `_` (and Numpad `-`) | `0x4d0f35`, `0x4d0f3e` → `0x4d0f79` → `0x4cede1(1)` | Zoom camera out | Wired (`LotHotkey::Move(Move::ZoomOut)`) |
| `1` / `2` / `3` | `0x4d0f42..0x4d0f62` → `0x53b92b(1/2/3)` → `0x53a5c9`/`0x53a64c`/`0x53a6c3` | Set speed 1/2/3; unpause (`0x4cee4a(0)`) **only when `mode == Live (2)`** (`0x53a620`, `0x53a6a3`, `0x53a723`) | **Fixed:** `Game::set_speed` now unpauses (single-player and co-op) only in `Mode::Live`, preserving pause state in Buy/Build/Options |
| `` ` `` / `~` / `p` / `P` | `0x4d0f8d..0x4d0fb3` → `0x4d1280` → `0x53b92b(0)` → `0x53a56b` | Toggle pause (`0x4cee4a`) | Wired (`LotHotkey::TogglePause`, physical `Backquote` + char) |
| `z` / `Z` | `0x4d0fa8` → `0x4d11b5` → `0x50193f` (Build) / `0x507db9` (Buy) | Previous Buy/Build catalog page | Wired (`LotHotkey::CatalogPage(-1)`) |
| `x` / `X` | `0x4d0f9f` → `0x4d1224` → `0x50196e` (Build) / `0x507de8` (Buy) | Next Buy/Build catalog page | Wired (`LotHotkey::CatalogPage(1)`) |
| `,` / `<` | Tool `OnChar` (`0x4d0fc3` → `0x486b9e` → `0x486cb8`) else `0x4d0fde` → `0x4ced90(1)` | Rotate held object CCW (leaving stored commit facing `tool[0x10]` unchanged until commit at `0x486af6`), else rotate camera CCW | Wired (`Game::rotate_held` / `Move::Rotate(false)`; `[` also aliased; isolated in Camera Mode so `,` rotates camera) |
| `.` / `>` | Tool `OnChar` (`0x4d0fc3` → `0x486b9e` → `0x486ca2`) else `0x4d0fe3` → `0x4cedac(1)` | Rotate held object CW (leaving stored commit facing `tool[0x10]` unchanged until commit at `0x486af6`), else rotate camera CW | Wired (`Game::rotate_held` / `Move::Rotate(true)`; `]` also aliased; isolated in Camera Mode so `.` rotates camera) |

### `cTSLotView::OnKeyDown` (`0x4d12b1..0x4d18a5`) & Panel/Tool Handlers

| Input | 1.91 Address | 1.91 Behavior | `sims-rs` Status |
|---|---|---|---|
| `F1` | `0x4d1826..0x4d1869` | If Live enabled (`0x4cea2f == 0`): enter Live Mode, or toggle control panel expand/collapse (`0x4cfc75`) when already in Live Mode | Wired (`Game::hotkey_mode(Mode::Live)`) |
| `F2` | `0x4d1787..0x4d1824` | If Buy enabled (`0x4cea1d == 0`): expand panel and enter Buy Mode, or cycle Buy sort (`0x4cf3af`) when already in Buy Mode | Wired (`Game::hotkey_mode(Mode::Buy)`) |
| `F3` | `0x4d1750..0x4d1782` | If Build enabled (`0x4cea1d == 0`): expand panel and enter Build Mode | Wired (`Game::hotkey_mode(Mode::Build)`) |
| `F4` | `0x4d1712..0x4d174e`, `0x53b25a` | If Live/Camera enabled (`0x4cea2f == 0`) **and `!alt`** (`0x4d1725`): expand panel and open Camera Mode (`SetMode(4, 0)`) | **Fixed:** `Alt` chords suppressed (`Alt+F4` never opens Camera strip), `Game::open_camera_strip` keeps Camera Mode open on a second `F4` press, checks `mode_enabled(Mode::Live)` + `travel_splash`, and isolates Live/Buy/Build hotkeys (`1`–`3` unpause, `Enter`, `Space`, `Z`/`X`, `Delete`, held-object rotation) while open |
| `F5` | `0x4d16e2..0x4d170d` | Expand panel and enter Options Mode | Wired (`Game::hotkey_mode(Mode::Options)`) |
| `Home` / `End` | `0x4d135b..0x4d1404` | Step walls `Down ↔ Cutaway ↔ Up`, playing `UI_error` (`0x4d13d7`) at boundaries; ignored in Roof view | Wired (`Game::step_walls`), now also guarded under `travel_splash` |
| `PageUp` / `PageDown` | `0x4d1409..0x4d14a3` | Step floor up (`2`) / down (`1`), playing `UI_error` (`0x4d148f`) at boundaries or when upper floor is disabled | **Fixed:** Added `Game::step_floor(up)` + `LotHotkey::StepFloor(bool)` emitting `UI_error` at boundaries/disabled upper floor |
| `Tab` | `0x4d150c..0x4d1579` | Toggle floor `1 ↔ 2`, playing `UI_error` when upper floor is disabled | Wired (`Game::toggle_floor`), now also guarded under `travel_splash` |
| `Enter` | `0x4d14d2..0x4d1507` | **Only in Live Mode (`mode == 2`, `0x4d14dd`)**: toggle camera follow on selected Sim (`0x51c4c3`) | **Fixed:** `Game::toggle_follow_selected` now requires `Mode::Live` (and no `travel_splash`) |
| `Space` | `0x51ba2d..0x51baa0` (`cWinLive::OnKeyDown`) | In Live Mode: close pie menu and select next resident Sim | Wired (`Game::select_next_sim`), now also guarded under `travel_splash` |
| `ArrowLeft` / `Right` / `Up` / `Down` | `0x4d157b`, `0x4d4e40..0x4d4fb0` | Pan camera (ending active follow) | Wired (`LotHotkey::Move(Move::Scroll(..))`) |
| `Shift+ArrowLeft` / `Shift+ArrowRight` | `0x4d1600..0x4d1634` | Rotate camera CCW (`0x4ced90(1)`) / CW (`0x4cedac(1)`); `Shift+Up/Down` do not scroll | **Fixed:** `classify_lot_hotkey` maps `Shift+ArrowLeft/Right` to `Move::Rotate(false/true)` and suppresses `Shift+ArrowUp/Down` |
| `Delete` (and `Backspace`) | `0x486b52..0x486b60` → `0x487e18` | Sell/delete held Buy/Build object (or cancel unpaid preview), honoring `can_delete`, refund, and cooldown audio | **Fixed:** `Game::sell_held` now also clears `hud.build_state.selected` in Build Mode |
| `Shift` hold | `0x4864f9`, `0x48680f` | Continuous Buy placement + Build room-box / room-fill | Wired (`Game::set_shift`); **Fixed:** focus loss now clears `shift_held` / `ctrl_held` / `alt_held` |
| `Ctrl` hold | `0x486b4a`, `0x48b626` | Build drag-remove (walls, fences, floors, wallpaper, pool) + `Ctrl+click` Edit Bio | Wired (`Game::set_ctrl`); **Fixed:** focus loss now clears held modifiers |
| `Escape` | `0x4d14a5..0x4d14cd`, `0x486b4d`, `0x517904` | Hide tutorial marker, close pie menu / Camera strip / help balloon, cancel active Buy/Build tool or Options subpanel (never exits the application) | **Fixed:** Lot Escape (`Game::escape_lot`) cancels right-drag pan, dismisses help balloons (`Game::dismiss_help`), cancels Buy cursors (preserving refused snapbacks) and Build drags/tools (`Game::cancel_build_tool`), closes Options subpanels, and never exits the desktop window or discards unsaved work |

## Additional Modal & Co-op Safety Fixes

1. **Co-op Authoritative Speed/Pause & Local Mutation Prevention:**
   - `Game::set_speed` submits `NetCommand::SetSpeed` **before** any `NetCommand::SetPaused { paused: false }` release and checks `CoopController::expected_explicit_pause()`, so a nearly full command queue can never consume the last slot with an unpause at the old speed and a same-tick queued pause is released cleanly in Live Mode.
   - `Game::open_shop_with_items` refuses while `self.coop.is_active()`, preventing local `World` fund mutations during lockstep co-op.
   - `NeighborhoodShell::return_home` refuses while `session.game.coop_active()`, preventing `Ctrl+H` from tearing down a live co-op session locally.
2. **Shell Modal Priority, Synthetic Focus Presses & Non-Modal Text Entry:**
   - `NeighborhoodShell` gives any visible shell dialog (`self.dialog`) consistent top priority across keyboard (`main.rs`, `keys.rs`), pointer (`pointer.rs`), and drawing (`drawing.rs`, `shell_state.rs`) over Album, Lot dialogs/text fields, Create Family, and Neighborhood.
   - `KeyboardFocus` tracks `has_non_modal_entry`, preventing `F6`/`Ctrl+M`, `Ctrl+Shift+C`, and bare lot hotkeys from firing over active non-modal text entry prompts.
   - `WindowEvent::KeyboardInput` ignores `is_synthetic` focus-regain presses so keys held while switching back to the window never fire shortcuts or type into dialogs, while `WindowEvent::ModifiersChanged` keeps modifier state synchronized.
   - `App` tracks `alt_held` (suppressing all `Alt` chords on lot hotkeys, co-op/cheat toggles, and neighborhood `F10`) and resets `shift_held`, `ctrl_or_cmd_held`, `alt_held`, and `Game`'s `shift`/`ctrl` state on `WindowEvent::Focused(false)`.

## Modern Desktop Extensions & Intentional Exclusions

- **Retained Desktop Shortcuts:** `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` (Buy/Build undo/redo), `Ctrl+S` (quick save), `Ctrl+L` (Save Manager), `F6` / `Ctrl+M` (Co-op Lobby), `F7` / `Ctrl+T` (Travel dialog), `Ctrl+H` (Return Home), `F8` (Community Shop), `F9` (Restore Save), `F10` (Lot panel toggle / Neighborhood Photo Album), `C` (Snapshot), `[` / `]` (rotate aliases), `Ctrl+Shift+C` (Cheat Console).
- **Intentionally Excluded 1.91 Developer/Diagnostic Keys:**
  - `OnChar` `'q'` (`0x4d1014`), `'s'` (`0x4d1194`), `'t'` (`0x4d117a`), `'v'` (`0x4d104b`, Build Version popup), `cHandTool::OnChar` `'/'` (`0x486bd7`, internal debug variant cycle), `VK_F8` (`0x4d167b`), and `VK_F10` raw timestamped JPEG dump (`0x4d2e5b`) are intentionally excluded in favor of the clean desktop bindings above.
- **Residual Desktop Notes:**
  - Plain arrow keys step camera pan per key-down/repeat event rather than polling `GetAsyncKeyState` on idle ticks; `Shift+ArrowLeft/Right` rotate the camera directly as in `0x4d1600..0x4d1634`.
  - `Ctrl+Arrows` capture-frame nudging in Camera Mode (`0x4d158e..0x4d15fb`) is not applicable because `sims-game` captures photos directly at the viewport click point without a separate movable capture reticle.
