# Special Effect's presentation: picture-in-picture, Auto-Center and Auto-Snapshot

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/{primitives/special_effect.rs, primitives/ui_effect.rs, interpreter.rs, boot.rs, coop.rs, lifecycle.rs, travel.rs, lib.rs}`
  - `crates/sims-vm/tests/{interpreter/special_effect.rs, integration/coop.rs}`
  - `crates/sims-ui/src/{pip.rs, lib.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs, game/{special_effect.rs, drawing.rs, event_icon.rs, mod.rs, opening.rs, pointer.rs, ticking.rs, tests.rs}, neighborhood/photo_album.rs}`
- **Track:** 1.91 VM→UI parity audit, P1 items (Special Effect, opcode 35).

Public API changes:

- `sims_vm::SpecialEffect` (new) and `UiEffectEvent::SpecialEffect`. `UiEffectEvent` is no longer `Copy`, because the event carries the caption.
- `sims_vm::Interpreter::live_pip` and `sims_vm::Lot::{set_live_pip, live_pip}`.
- `sims_ui::pip` (new): `side`, `place`, `close_rect`, `draw_chrome` and the window's constants.
- `sims_people::People::draw_on_lot_in_second_viewport`.
- `sims_game::{AutoSnapshot, SNAPSHOT_SOUND}` and `Game::{take_auto_snapshots, pip_window, pip_caption, pip_takes, pip_due, lot_window_takes}`.
- `Shell::pump_auto_snapshots`.

`Saved::FORMAT`, `PROTOCOL_VERSION`, the snapshot formats and `crates/sims-game/tests/ratchet.txt` are unchanged. With Live PiP on (the default, and always in co-op), every world and simulation hash is as before. Nothing in the presentation writes to the world. The one way it reaches the simulation is the original's own: an Auto-Center jump moves the camera, and the camera's centre is a single-player input (Decision 2).

## Decision 1: the primitive notes the effect for the view, and Live PiP is a VM input

The primitive (`0x44aaa6`) runs as before. When it shows an effect, it reaches the view through `0x4a6950` → `0x4d3816` (`0x44ac86..0x44acd3`). The port notes that hand-off as `UiEffectEvent::SpecialEffect` through `Interpreter::ui_effects`, after the speed reset (message `0x10c`) and before the yield. The event carries:

| Field | Source |
| --- | --- |
| `target` | the stack object |
| `show` | flag 1 |
| `centre` | flag 8 |
| `only_unseen` | flag 4 clear |
| `snapshot` | flag 0x10 |
| `duration_ms` | the signed duration word × 1000; scope 25 with flag 0x20, scope 7 without (`0x453141`) |
| `size` | operand byte 2 |
| `style` | operand byte 3 (the picture's zoom) |
| `caption` | entry byte 5 (1-based, `0x4704fa`) of the tree's `STR#` 0x131 (`0x47028b`), formatted through `0x44bf1a` (`0x44abf5..0x44ac86`) |

The caption is presentation. A missing table or entry gives none, and a text whose tokens are not ported is kept as it is. It never traps the script.

**Live PiP.** The gate at `0x44ab49` reads the Options panel's Live PiP box (options +4, `0x4cfe18`; setter `0x4e62fa`). An unforced effect (flag 8 clear) is shown only while the box is on. A shown effect yields once more before the script goes on. A hidden one takes the true branch at once, so the box changes how long scripts wait and is a simulation input:

- `Interpreter::live_pip` holds it. Every interpreter a `Lot` builds takes `Lot::live_pip`.
- `Game::run_while` sets it from `OptionsPanel.live_pip` before every step, as it does for the non-modal dialog switch. No save holds it, so a restore or a trip cannot leave it stale.
- A lot in lockstep co-op runs with it on whatever the player's box says (`coop.is_some() || live_pip`). Every player then waits alike, and the co-op hashes do not depend on a local option.
- A lot that is built anew (load, travel, restore) starts with it on, which is also the frozen game's value (options +4 is 1 in the running image).

## Decision 2: flag 8 centres the view (Auto-Center) or plays the error cue

`0x4d3816`, in order:

- `snap = flag 0x10 && Auto-Snapshot` (`0x4e62ec`, options +3; `0x4d3823..0x4d3835`).
- With flag 8:
  - Auto-Center on (`0x4e6211`, `[0x6c2981]`): `0x434ced(0)` jumps the camera to the target with no slide. The port calls `centre_on_with_pan(target, false)`, the same code the follow uses. The follow is left as it is.
  - Auto-Center off: `snap` is cleared and `UI_error` plays (`0x4d3859..0x4d3885`).
  - Then a snapshot, if `snap` is still set and the target's tile is 1 to size − 2 both ways (`0x433067`/`0x433087`). The view does nothing else: no window.
- Without flag 8: flag 1 shows the window (`0x525132`); otherwise the window is taken down if it shows the target (`0x525390`).

**The camera is an input.** In single player the tile at the view's centre is the simulation's view-centre input (`Lot::set_view_centre`, read where a placement starts its search from the view, as the original's does). The jump changes it as the original's jump changes the view the original reads. So with Auto-Center on, a later placement that starts from the view starts from the target, in the port as in the original. The co-op tick path takes its camera inputs from the host and is not affected.

## Decision 3: the centred snapshot

The rectangle (`0x4d38be..0x4d3b1b`), at the view's zoom `z` (1 far … 3 near):

1. For each part of the target (a multi-tile object's lead `[+0x190]`, then `[+0x18c]` in turn), take a box `8 << z` wide each way and `4 << z` high each way around the screen point of its tile's top vertex. Take the union of the boxes.
2. `d = 1 << (3 − z)`, `W = max(200 / d, 200)`, `H = max(300 / d, 150)`. The 200 and 150 are the first snapshot size at `0x6f0f00`/`0x6f0f04`, written only by the static initialiser `0x4cfac9`.
3. `left = cx − W / 2`, `bottom = cy + union height`, `top = bottom − H`, `right = left + W`, where `(cx, cy)` is the middle of the union.

`0x4b15d6` keeps the rectangle less the scroll origin, plays the camera sound (`0x57a54c` with the name at `0x6c73cc`), and marks the view. The view's next draw takes it:

- the origin as it is then is added back;
- the rectangle is slid into the view: left, top, right, bottom, in that order;
- it is copied 1:1 from the house view drawn alone, before the frame (`0x4a8f76..0x4a91e9`), with the camera as the request left it (a follow does not move it first);
- it goes to the album with the caption (`0x4ed79c`, `0x4ed8b0`).

## Decision 4: the picture-in-picture window (`cWinPictureInPicture`)

- **Class.** Vtable `0x66cec4`, base `cTSWin`, ctor `0x524e69`. It is made with the view at `0x4d00da` (`0x4d0976`) and kept at `[view+0x11bc]`.
- **Show (`0x525132`).**
  - A timed window refuses a different target; the same target restarts it (`0x52513b..0x52515c`).
  - It refuses a target on the lot's outer ring (`0x422632`).
  - With `only_unseen`, it refuses a target whose drawn bounds lie wholly inside the viewport (`0x5251dd..0x52522b`). The bounds are the last frame's: the target's sprites, and a person's mesh pixels.
  - The side is 100, 200 or 300 for size byte 0, 1 or more (`0x525234..0x525255`, table `0x6f3b60`).
  - The window sits 5 in from the house viewport's right and bottom (`0x52534b..0x52535a`, `0x5252d8`, `0x525347`). For US English that is the viewport the strip leaves, whether or not the strip is collapsed (`CPState+0x230`, `0x4cfc6e`).
  - The timer (`0x5daf06`) is set for any duration other than 0 (`0x525366..0x525379`), its milliseconds taken unsigned, so a negative duration is all but never. A window whose timer has run out is gone before a new show is weighed, drawn or not.
- **Chrome (`sims_ui::pip`).**
  - The close button is UI bitmap 30, four cells, keyed 0xf81f, loaded in Init `0x524f31` by `0x5a578d`, 4 in from the top right (`0x52527f..0x525296`).
  - The caption uses font 12 (`[0x6f2af4]`), wrapped to the width less 10 and left aligned, its last line ending 5 above the bottom (`0x525639..0x525675`). It is skipped while a snapshot is pending.
  - A black 2-pixel frame (`0x52573c` → `0x5e2a22`).
  - The chrome is drawn on the window's own surface, as the original's child window is, so a caption too long for it is clipped to it.
- **Picture (`0x525540` → `0x4b30da`).**
  - It uses the effect's zoom (byte 3), the target's floor and the view's rotation, at side by side.
  - It is centred on the target's point (`0x525756`; a multi-tile object's parts averaged). A person is raised by the main view's rise; an object by its drawn height `>> (main zoom − zoom + 3)` (`0x525931`).
  - It is drawn again each frame while the effect was unforced (`+0xe6`) and Live PiP is on (`0x5250be`), and kept otherwise.
  - Its people are drawn as the main view's are (the open pack's sprites for the open pack), with the censor mosaic over its censored people (`0x4b3510`), so neither the window nor its snapshot shows what the main view censors. The mosaic's depth test reads the picture's lot depth from before the people, and it draws from a copy of the mosaic's stream, so the main view's mosaic is as it would have been. What the main view's people draw recorded (attach points, censored people, level fades) is kept across it, so the main view's held objects and censor still read the main view.
  - With a snapshot pending, the picture goes to the album with the caption, and the window drops both (`0x5256b0..0x5256fb`).
- **Closing.**
  - Its timer runs out (`0x5254fd`).
  - Its target is removed (`0x4d2de7`).
  - Its close button is clicked (`0x525103` → `0x525128` → `0x525390`).
  - It is clicked anywhere else (`0x52547b`). This ends the follow and slides the camera to the target (`0x4a7996`) first.
- **Presses.** Mouse moves and message 8 are swallowed too (`0x525be1`), so no press on it reaches the lot or starts a camera drag, and the lot under it is never under the pointer: no hover lists an object it hides. (The event owner's icon keeps the hover it had.) As with the event owner's icon, a pie menu or a dialog that holds the lot gets the press first. Presses go by the showing of the window the last frame drew: a press on a window replaced, or taken down and shown again, since is swallowed and acts on nothing.
- **Timer.** The timer counts the system's milliseconds, not the lot's updates. In play that is the game's clock; the event loop wakes when the timer runs out and draws the frame that takes the window down. A replay of a capture gives the system's count itself (`Game::interface_draw`, `Game::set_system_clock_ms`), and the timer takes whichever clock is further on.
- **The screenshot ratchet.** The reference house's scripts show the window several times (for instance at update 2748, for 10 s), and none of the ratchet's screenshots shows it: in the captures the debugger stopped the game at every update, so far more system time passed than the updates' own periods. The ratchet's still-frame replay (`run_to`) now moves the system's clock 1000 ms an update, a full pass's `CAPTURE_FRAME_MS` over its 30 updates, as its pass-by-pass replay already does. Each window then runs out before the next screenshot, as in the captures, and all 28 scenes stay exact. `ratchet.txt` is unchanged.
- **Drawing.** It is drawn over the lot, under the panel and the dialogs, after the event owner's icon. Its rectangle joins the frame's dynamic and full-restore rectangles, as the icon's does, so the Tier-2 restore puts the cached lot back when it goes. A frame with no window never touches those pixels, and a frame with one is never steady.

## Decision 5: Auto-Snapshot goes to the household's album

Both snapshots go to the open lot's household album, each tick before a co-op restage or a trip can replace the lot (a centred snapshot still waiting for its draw, or a window's first picture not yet drawn, is taken then), and under the shell's modals too, as ordinary photos through the same path as a Camera Mode photo (`Shell::pump_auto_snapshots` → `NewAlbumPhoto::with_image`), titled as Camera Mode titles them, with the effect's caption and the sim day. A house opened alone, or a lot with no household, keeps none.

## Residuals

- **Esc.** Esc on the window (`0x52551e`) is not wired.
- **Transition.** The show/hide animation is not drawn: the window appears and goes at once. When interface effects are on, the original eases it over about 333 ms along a curve that has not been read.
- **Visibility check.** The `only_unseen` check reads `0x70e33b`, which is encrypted. The port infers it from the target's drawn bounds in the last frame.
- **Other languages.** Placement offsets for the other languages (`0x4cfde1`) are not ported.
- **Caption colour.** The caption is drawn in the HUD label colour; the original's colour argument was not confirmed.
- **Zoom.** Zoom bytes outside 1 to 3 are taken as the nearest of the renderer's three zooms.
- **Held objects.** Objects a person holds by attachment are not drawn in the picture.
- **Album storage.** The album stores the snapshot in the store's own format. The original's JPEG quality (20/50/90), its 100 × 75 thumbnail and its caption `.txt` file are not reproduced.
- **Button states.** The close button's pressed and hover cells are not drawn.
- **Shell modals.** In single player the lot's clock stands still under the shell's modals (Save Manager, Photo Album, travel), so a window's timer runs out only after the modal closes. In co-op the clock runs on and the window goes on time.
- **Load and travel.** The scripts a load or a trip runs before the game re-syncs the box run with Live PiP on.
- **Projection.** The centred snapshot's rectangle uses the port's projection of the tile vertex, which may sit a pixel from the original's.
