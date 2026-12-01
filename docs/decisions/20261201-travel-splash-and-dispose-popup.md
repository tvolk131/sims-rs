# Travel Splash Picture (`cWinPictureSplashDialog`) and Buy/Build Dispose Popup (`cWinDisposePopup`)

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/{coop.rs, travel.rs, primitives/{ui_effect.rs, generic.rs}}`, `crates/sims-vm/tests/interpreter/ui_effect.rs`
  - `crates/sims-ui/src/{loading.rs, buy.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs, game/{mod.rs, opening.rs, buy_mode.rs, build_mode.rs, ticking.rs, drawing.rs, pointer.rs, commands.rs, coop_shell.rs, tests.rs}, neighborhood/{mod.rs, travel_shell.rs, keys.rs}}`
  - `crates/sims-game/tests/integration/downtown_arrival.rs`
- **Track:** 1.91 VM→UI parity audit — P2 UI presentation parity.

Both features are pure UI presentation wired to verified 1.91 hooks. Neither alters `World`, simulation hashes, `Saved::FORMAT` (`18`), `PROTOCOL_VERSION` (`11`), `crates/sims-net/`, or `crates/sims-game/tests/ratchet.txt`.

## Decision 1: Travel Splash Picture (`cWinPictureSplashDialog` / `0x4fc416` & Generic Sims Call 3 `0x44fb41` → `0x4fc3ca`)

### Verified 1.91 Behavior

- **Opening (`0x4fc40c` → `0x4fc416`):**
  - If a travel splash dialog is already open (`[esi + 0x7c] != 0`), closes it first via `0x4fc3ca`.
  - Maps the integer `kind` parameter through the jump table at `0x4fc57b` (`0x4fc424..0x4fc496`) to a pair of `UIGraphics` bitmap resource IDs `(width <= 800, width > 800)`:
    - `0`: `0x1530` (`5424`) / `0x1531` (`5425`) — called at `0x4415e8` for destination lots `21..=30`.
    - `1`: `0x157c` (`5500`) / `0x157d` (`5501`) — called at `0x441f58` for destination lots `40..=48` when departing from a non-residential lot (`0x40745f == 0`).
    - `2`: `0x157e` (`5502`) / `0x157f` (`5503`) — called at `0x441f49` for destination lots `40..=48` when departing from a residential lot (`0x40745f == 1`).
    - `3`: `0x15e0` (`5600`) / `0x15e1` (`5601`) — called at `0x441799` for zoned community lots `50..=79` (`zoning == 2`).
    - `4`: `0x1614` (`5652`) / `0x1615` (`5653`) — called at `0x442147` for destination lots `81..=89` (standard transport, caller does not satisfy `person_data[80] > 0 && person_data[56] == 0`).
    - `5`: `0x1612` (`5650`) / `0x1613` (`5651`) — called at `0x442147` for destination lots `81..=89` (star transport, caller satisfies `person_data[80] > 0 && person_data[56] == 0`).
    - `6`: `0x1616` (`5654`) / `0x1617` (`5655`) — called at `0x44230b` for destination lots `90..=98` when `globals[34] != 0`.
    - `7`: `0x1618` (`5656`) / `0x1619` (`5657`) — called at `0x44230b` for destination lots `90..=98` when `globals[34] == 0`.
    - `> 7`: uses `kind` directly as the `UIGraphics` bitmap resource ID (`0x4fc493`).
  - Screen-size selection (`0x4fc4aa`): compares root window width against `0x320` (`800`); `width > 800` selects the high-resolution bitmap, `width <= 800` selects the standard bitmap.
  - Allocates `cWinPictureSplashDialog` (`0x5259d3`, vtable `0x66d074`, `0x108` bytes), sets presentation frame-pace word `[[0x6e48bc]+0x2c]+0x60 = 15`, attaches the modal full-screen picture dialog (`0x525b68..0x525bcf`), and swallows normal pointer/key input (`0x525bd2..0x525be3`) while open.
- **Dismissal (`0x44fb41` → `0x4fc3ca`):**
  - Generic Sims Call routine `3` (`0x44fb41`) invokes `0x4fc3ca` on `[0x6f2a58]`, removing `cWinPictureSplashDialog` (`[esi + 0x7c]`), clearing `[[0x6e48bc]+0x2c]+0x60 = 0`, releasing the splash bitmap (`[esi + 0x78]`), and taking the true branch.
  - Destination arrival scripts invoke routine `3` once the arriving household has been placed on the destination lot.

### Port Architecture & Safe Fallback Guards

- **`sims-vm`:**
  - Adds `UiEffectEvent::DismissTravelSplash` (`crates/sims-vm/src/primitives/ui_effect.rs`) emitted by Generic Sims Call `3` (`crates/sims-vm/src/primitives/generic.rs`) into the existing presentation-only `ui_effects` sink with zero mutation to `World` or world hashes.
  - Records `origin_is_residential: bool` (from the departing lot's actual residential status on both home departures and `travel_on`) as a backward-compatible trailing byte in the REDB `TRVL` active-trip envelope (version `12`; versions `1..=11` default to `true`, leaving `Saved::FORMAT` `18` untouched) so resuming an interrupted leg (`40..=48`) restores the exact `0x441f49` vs `0x441f58` splash variant.
  - Allows `PlayerMode::Buy | PlayerMode::Build` for authoritative co-op `BuyBuildEdit::MoveObject` and `BuyBuildEdit::SellObject` (`crates/sims-vm/src/coop.rs`), matching the native Hand Tool working in both Buy and Build Mode.
- **`sims-ui`:** Adds `TravelSplashKind` (all 8 native cases `0..=7` plus direct `Resource(i32)`) and `draw_travel_splash` in `crates/sims-ui/src/loading.rs`. Bitmaps are loaded dynamically from `UIGraphics` by numeric resource ID (never committed to the repo). Unlike `LoadingScreen`, `draw_travel_splash` blits the destination picture 1:1 (`0x525b89..0x525bbb`) centered with signed offsets (`0x525b41` → `0x5dc247`, zero resampling) over an opaque backdrop, with a clean fallback panel when art is absent.
- **`sims-game`:**
  - `NeighborhoodShell::depart` and `resume_active_trip` (which always boots a fresh destination arrival even when a destination snapshot carries prior `saved.ticks`, using `resumed.origin_is_residential`) select the exact 1.91 `TravelSplashKind` from the answered special lot picker (`picker_splash_kind`) or departure metadata (`travel_splash_kind_for_house`) and open it on the destination `Game` via `Game::show_travel_splash_with_art`.
  - `Game::draw_frame` preserves `save_selected_sign()` timing before returning early with the splash frame so `World::hash()` is identical with or without the splash.
  - `Game::keep_ui_effects` dismisses the splash immediately upon receiving `UiEffectEvent::DismissTravelSplash`.
  - Blocks pointer, drag, wheel, camera `Move`, and mode-hotkey input while the splash is open.
  - **Safe fallback guards (`Game::check_travel_splash_fallback`):** So a lot lacking a Generic Sims Call 3 arrival script (e.g. open-pack, custom lot, or aborted/paused arrival) can never get stuck behind the opaque splash, the splash auto-dismisses when:
    1. `TRAVEL_SPLASH_FALLBACK_TICKS` (`90` simulation ticks) elapse without routine `3`;
    2. `TRAVEL_SPLASH_FALLBACK_US` (`4_000_000` µs / 4 s) of presentation clock elapse;
    3. The lot stops or opens any modal dialog, UI-owned dialog (`hud.has_ui_dialog()`), special panel, co-op session, or shell dialog (`shop`, `book`, `phonebook`, `budget`, `help`);
    4. The lot is restored (`Game::restore`) or the player presses `Escape`.

## Decision 2: Buy/Build Sell / Dispose Popup (`cWinDisposePopup`, vtable `0x66b25c`)

### Verified 1.91 Behavior

- **Ownership & Geometry (`0x50a0c6..0x50a162`, `0x50a2e1..0x50a388`, `0x4cf90b`):**
  - Constructed inside the control panel's right-hand subpanel host (`cWinBuyMode`, vtable `0x66ad44`) as subpanel `4` (`[esi + 0xf0]`), shared across both **Buy Mode** and **Build Mode** whenever the Hand Tool holds a picked-up existing lot object (`0x487d7a` → `0x4cf90b` → `0x50a343`).
  - Positioned at `x = [0x6f3640] = 220` (`0xdc`, flush with the 220 px left mode cluster), `y = panel_top + [0x6f3644] = height - 100`, `width = viewport_width - 220`, `height = 100` (`0x64`).
- **Rendering (`0x50cba3..0x50d044`):**
  - Renders into its own offscreen window surface starting from `kUniversalCPBkg` (`4910` / `0x132e`, loaded at `0x509af5`).
  - Clears and draws the held object's isometric preview (`0x4e52e4` → `0x4384c8`) into `[0x6f3698]` = `(0, 0, 168, 100)` (`0xa8 × 0x64`, centered at `x = 220 + 84 = 304`, `y = strip_y + 50`).
  - Reads `GameData/UIText.iff STR# 136` (`0x88`, 6 US-English entries): checks `OBJD` word `+0x8a` (`build_mode_type` at `0x50cdf1`) to select entries `0..=2` (Buy objects) vs `3..=5` (Build objects), substitutes `%` with the object display name (`"<Unknown>"` when empty, `0x50ce80`) and `$` with the locale currency string (`0x50cec3..0x50ced4`), and draws in `[0x6f3670]` = `(178, 12, 568, 52)` (`x = 220 + 178 = 398`, `y = strip_y + 12`).
  - Animates vertically upward (`0x50cf8b..0x50d031`, interpolator `0x473390` at `[esi + 0xe4]`) when `GraphicsOptions::interface_effects` (`0x4e5ff2` checked at `0x50a7b2`) is enabled, and snaps immediately when disabled.
- **Input (`0x50d047` → `0x4cf97a` → `0x487e18`):**
  - Clicking anywhere inside `cWinDisposePopup` (`vtable + 0xf4`) calls `0x4cf97a` → `0x487e18` to sell/dispose the held object in either Buy Mode or Build Mode.

### Port Architecture

- **`sims-ui` (`crates/sims-ui/src/buy.rs`):**
  - Extended `SellLabels` to load all 6 `STR# 136` entries (`dispose`/`sell`/`cannot_delete` + `build_dispose`/`build_sell`/`build_cannot_delete`) with fallback to entries `0..=2` and `"<Unknown>"` empty-name fallback.
  - Added `SellInfo::is_build_object` (read from the held tile's own `OBJD + 0x8a != 0` via `Program::definition`, matching `0x50cdf1`), native geometry constants (`DISPOSE_POPUP_X = 220`, `DISPOSE_THUMB_RECT = (0, 0, 168, 100)`, `DISPOSE_TEXT_X = 178`, `DISPOSE_TEXT_Y = 12`), `DisposeSlideState` (`Idle`/`Snapped`/`Sliding` state machine so `clock_us == 0` stays snapped without jumping out of view at `1 µs`), `layout_dispose_popup`, `draw_dispose_popup`, and `draw_with_slide`.
  - `draw_dispose_popup` draws its own `hud::id::STRIP` (`4910`) window background (with clean navy + bevel fallback when art is absent), clipped vertically during slide-up.
- **`sims-game` (`hud.rs`, `game/{buy_mode.rs, build_mode.rs, pointer.rs}`):**
  - Wired `cWinDisposePopup` across both Buy Mode and Build Mode (and co-op held-object previews), respecting `GraphicsOptions::interface_effects` for slide animation, clipping hit-testing (`over_dispose_popup` / `over_buy_catalog`) to the popup's currently visible rectangle so a visibly empty strip cannot prematurely trigger a sale, guarding co-op `sell_held` on `Lot::can_delete` before submitting `SellObject`, and routing both click-on-popup and drag-drop-onto-popup to `Game::sell_held()`.

## Residuals

- **Native pause/modal checks against `[cTSUI + 0x7c]`:** In 1.91, `World::pause` and `Dialog` also query whether `[cTSUI + 0x7c]` is open to refuse pausing during arrival. The port keeps `World` free of UI pointers; instead, the shell blocks pointer/hotkey input while `travel_splash` is open and auto-dismisses the splash if a modal VM dialog opens or the fallback budget expires.
- **Native frame-pace word `[[0x6e48bc]+0x2c]+0x60 = 15`:** In 1.91, opening `cWinPictureSplashDialog` temporarily sets the renderer frame-pace word to `15` ms until `0x4fc3ca` clears it. The port drives destination arrival at standard simulation speed without modifying `World` timing.
- **Hand Tool 0.8× multiplier flag (`[tool + 0x77]`, `0x667cc8`):** Resale value continues to come from `Lot::resale_value` (`0x43219a`), which already computes the authoritative depreciated refund.
