# Pet need bars, main-loop pass order, meter rounding, and `OBJECT_COLUMN`

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{needs_history.rs, hud.rs, overhead.rs}`
  - `crates/sims-render/src/scene.rs`
  - `crates/sims-game/src/{hud.rs, coop.rs}` and
    `crates/sims-game/src/game/{drawing.rs, ticking.rs, coop_shell.rs, tests.rs}`
  - `crates/sims-game/tests/{ratchet.rs, ratchet.txt}`
- **Track:** Game parity wave. Closes four HUD/render residuals deferred
  from the overhead money box and needs-trend records of 2026-11-30:
  1. the pets' second need-bar set (`+0x134`) and `pet-dog-near-3`'s arrow/fade
     mismatch;
  2. clearing live-panel need histories/bars on co-op snapshot restore;
  3. need-bar end-pixel rounding (`0x513c39`) and color mixing (`0x5138a2`),
     plus exact `cSimsFramework::OnIdle` (`0x604ae6` → `0x5d5e49`) pass order
     and latched `[esi + 0x194]` meter integers;
  4. the origin of `POINT_RIGHT = 1` in `sims_render::object_screen` across
     camera rotations `0..=3`.

Public API changes:

- `sims_ui::needs_history`: added `meter_value`, `NeedsTrend::pet_bars`,
  `NeedsTrend::meters`, `NeedsTrend::draw_for`, and `NeedsTrend::animating_for`;
  `PanelFrame::members` now pairs each resident's object ID with its motives
  (`&'a [(u16, [f32; 16])]`);
- `sims_ui::hud::Controls`: added `meters: Option<[i32; 8]>`;
- `sims_ui::overhead`: removed `POINT_RIGHT` (folded into
  `sims_render::object_screen`);
- `sims_render::object_screen`: now includes `OBJECT_COLUMN` (`+1` screen x)
  across all rotations `0..=3` and all three zooms;
- `sims_game::hud::Hud`: added `clear_needs_trend`, `prepare_needs_trend_pass`,
  `interface_update`, `interface_draw`, `interface_frame_for`, and
  `needs_sample_ready`;
- `sims_game::coop::CoopController`: added `step_next_batch_with`;
- `sims_game::Game`: added `interface_update` and `interface_draw`.

No snapshot, store, save, envelope, or protocol format changes.

## Result

| scene | frame | panel |
| --- | --- | --- |
| lot 96 (10:16) | 99.82% | 99.92% → 99.93% |
| lot 96 (10:31) | 99.54% → 99.61% | 99.65% → 99.95% |
| lot 96 (10:46) | 99.43% → 99.45% | 99.43% → 99.53% |
| lot 5 (home after the portal) | 99.53% → 99.55% | 99.74% → 99.82% |
| lot 21, near (first) | 99.88% → 99.87% | 99.98% → 99.97% |
| lot 21, near (second) | 99.79% → 99.88% | 99.51% → 99.97% |
| lot 26, after the outfit | 99.81% → 99.95% | 99.60% → 100.00% |
| lot 5, home after return | 99.86% | 99.67% → 99.68% |
| `night-interior-1` | 99.67% → 99.71% | 99.82% → 99.99% |
| `pie-open-a` | 99.13% → 99.28% | 99.25% → 99.97% |
| `panel-needs-exact` | 99.14% → 99.17% | 99.87% → 99.99% |
| `pet-dog-near-1` | 97.56% → 97.68% | 99.44% → 100.00% |
| `pet-dog-near-3` | 97.65% → 97.78% | 99.39% → 100.00% |
| `pet-kneel` | 99.57% → 99.63% | 99.66% → 99.97% |
| `pet-kitchen` | 99.44% → 99.45% | 99.94% → 100.00% |
| `pet-groceries` | 99.61% → 99.66% | 99.28% → 99.51% |
| `pet-plate` | 99.37% → 99.51% | 99.35% → 100.00% |

Surface, objects, and people floors are unchanged across all 28 scenes.
Five scenes now reach `100.00%` panel match (`pet-dog-near-1`,
`pet-dog-near-3`, `pet-kitchen`, `pet-plate`, and lot 26 after the outfit),
and eight of the twelve framed Needs-panel scenes have `0` differing pixels
in the entire Needs panel (`night-interior-1`, `panel-needs-exact`,
`pet-groceries`, and the five `100.00%` scenes). The Help Topics dialog test
stays at `0` differing pixels.

### Intentional `-0.01%` floor adjustment on lot 21, near (first)

Lot 21, near (first) moves from `frame 99.88% / panel 99.98%` to
`frame 99.87% / panel 99.97%` (+9 differing pixels out of 480,000; panel
28/90,000 vs 19/90,000). All nine added differing pixels lie in one Energy
arrow slot where the port draws `DARK_RED` (`0xd10000`) and the capture shows
`RED` (`0xff0000`); all eight need meters match pixel-for-pixel (`0` diff px).
On the previous baseline, two bugs cancelled on this scene:

1. `meter()` truncated floats toward zero instead of rounding half away from
   zero (`0x513c39`), accidentally turning post-tick Comfort (`-11.50`) into
   `-11` (hiding the 300-pixel pre-tick vs post-tick meter mismatch);
2. the replay ran `0x4ce390` after the pass's lot updates (`U_k`) rather than
   before them (`U_{k-1}`), accidentally feeding post-tick Energy (`2.12`)
   into the frame and flipping that 9-pixel Energy arrow from `DARK_RED` to
   `RED`.

Fixing the Options-pass mode transition on lot 21 ruled out pass-1 sampling
as a cause. Because the capture's frame watch records only which updates
ended with a frame and not the guest's `timeGetTime()` delta on each pass,
an unrecorded guest-clock step below the interface clock's `2000 ms` per-tick
cap (reached by `CAPTURE_FRAME_MS = 30_000 ms` on full 30-update passes) is a
plausible explanation for the single fade-step difference on lot 21, near
(first), though not directly measured by the frame watch. Meanwhile, 16 other
scenes improve by more than 3,800 pixels total.

## Decision 1: Pets' second need-bar set (`+0x134`)

`cTSWinLivePanel` (`0x5196f0..0x5199c3`) builds two 8-element
`cTSWinNeedMeter*` vectors:

- human bars at `[esi + 0x128]` inside container `[esi + 0x100]`;
- pet bars at `[esi + 0x134]` inside container `[esi + 0x104]`.

Both vectors use the same eight motive indices (`[0x66c5e0] = [7, 5, 6, 15, 8, 14, 9, 13]`)
and are driven in lockstep:

- `cTSWinLivePanel::Update` (`0x51d149..0x51d166`) calls `0x513b41` on all 8
  bars of `+0x128` and all 8 bars of `+0x134`;
- selection change (`0x51c9f4..0x51ca78`) and the Needs button press
  (`0x51d694..0x51d705`) check `word [person + 0x60e] <= 1` (human) vs `> 1`
  (pet), show one container and hide the other, and call `0x513aa8` (`point`)
  on both vectors;
- on draw (`0x50c2fa`), only the visible container's bars draw and advance
  their `RED → DARK_RED` / `GREEN → DARK_GREEN` / settle transitions.

`NeedsTrend` now models both `bars: [TrendBar; 8]` (`+0x128`) and
`pet_bars: [TrendBar; 8]` (`+0x134`), updating and pointing both in lockstep
while `draw_for(now, pet)` and `animating_for(now, pet)` operate only on the
visible set.

## Decision 2: Exact `cSimsFramework::OnIdle` pass order (`0x604ae6` → `0x5d5e49`) and latched meters (`[esi + 0x194]`)

The 2026-11-30 needs-trend record misattributed `0x4ce390` to `0x5d5e79`.
Disassembly of `cSimsApp` (`0x4eecda`) and `cSimsFramework::OnIdle`
(`0x604a64..0x604af0` → `0x5d5e49..0x5d5ec2`) establishes the exact order of
every idle pass `k`:

1. **Win32 messages (`0x604a64..0x604ade`):** pointer/key input runs while the
   lot is at `U_{k-1}` and `[0x6e54e0]` is `T_{k-1}` (closing the prior record's
   press-clock residual: both the Needs press and `0x4ce390` read `T_{k-1}`).
2. **Interface update (`0x604ae6` → `0x4f59d5` → `0x4ce390` → `0x51ce79` → `0x513b41`):**
   runs *before* the clock tick and *before* the lot updates. It reads
   `[0x6e54e0] = T_{k-1}` and motives at `U_{k-1}`, samples histories, latches
   the displayed meter integers `[esi + 0x194]` via `0x513c39` → `0x5138a2`
   (resolved by pointed object ID via `0x4ea6a6([edi + 0x198])`, immune to
   roster index shifts when an earlier resident leaves), and calls
   `TrendBar::update` at `T_{k-1}` (fades start at `T_{k-1}`, deadline
   `T_{k-1} + 500`). Re-pointing (`0x513aa8`) resets the arrows and updates
   `[edi + 0x198]` while retaining `[edi + 0x194]` until the next sample
   overwrites it; `NeedsTrend::meters` mirrors this retention (starting `None`
   before the first pointed sample so unframed stills and initial pre-sample
   renders match `0x51a0bc` live panel initialization).
3. **Clock tick (`0x5d5e51` → `0x473509`):** advances `[0x6e54e0]` from
   `T_{k-1}` to `T_k` (capped at `+2000 ms`).
4. **Lot updates (`0x5d5e79` → `0x4f734e` → `0x4d1901` → `0x46d9d6`):** runs
   up to 30 lot updates `U_{k-1} + 1 ..= U_k`.
5. **Window draw (`0x5d5eb5` → `cGZWinMgr::Update`):** draws the 3D lot at
   `U_k`, draws need meters using the latched `[esi + 0x194]` from `U_{k-1}`,
   and calls `TrendBar::draw` (`0x50c2fa`) at the *new* clock `T_k`.

Porting this exact order resolves three distinct residuals at once:

- `pet-dog-near-3` now matches `100.00%` (all 5 bright green arrows on
  Bladder, dark red on Hunger/Energy, settled Room), because `TrendBar::draw`
  runs at `T_k` after `TrendBar::update` ran at `T_{k-1}` rather than at the
  same timestamp;
- `pie-open-a` jumps from `99.25%` to `99.97%`, because latched
  `[esi + 0x194]` meters remain frozen while the pie menu holds `0x4ce390`;
- `night-interior-1` and `panel-needs-exact` both drop to `0` differing pixels
  in the entire Needs panel.

In `Hud`, `step_needs_trend` splits into `update_needs_trend` (at
`interface_clock.now()`) and `draw_needs_trend` (after `interface_clock.tick`),
exposed as `Hud::interface_update` / `Hud::interface_draw` and
`Game::interface_update` / `Game::interface_draw` (all honoring co-op's local
selection override via `Game::panel_selected_override()`). In interactive play,
`Game::advance_while` (before standalone `run_while`) and
`Game::advance_coop_while` (via `CoopController::step_next_batch_with` before
the first ready co-op batch mutates the lot) call `Hud::prepare_needs_trend_pass`
once ahead of the tick batch, recording `(mode, panel, selected, menu_open)` so
`draw_for_lot_at` publishes the pre-tick latch when unchanged and re-updates if
interactive input changed mode, panel, selection, or menu state before redraw
(and `Game::render` reuses the first draw's needs pass on any internal redraw
triggered by `follow()` / `pointed()` changing). `Hud` also tracks
`needs_trend_drawn_owner` and `needs_trend_meters_drawn` separately from
`needs_trend_owner`, so stopping mid-pass (on a paused scene between two
recorded frames) renders the exact arrows and latched meters from the last
completed frame without perturbing subsequent passes. `Game::next_wake_us_with_window`
checks `Hud::needs_sample_ready()` when `!frame_dirty` so a frame that ticks
the interface clock past a period boundary always schedules a follow-up pass
without busy-spinning.

In `ratchet.rs`, `Replay` uses `Game::set_mode(Mode::Options)` /
`Game::set_mode(Mode::Live)` for `Input::Options` so the recorded Options pass
skips sampling as non-Live and the next Live pass takes the forced sample,
initializes `interface_ms = 0` per leg (resetting on leg transitions where a
fresh `Game` starts with `InterfaceClock::default()`), and computes pass 1's
update count from `0` (`at.saturating_sub(framed.unwrap_or(0))`).

## Decision 3: Need-bar meter rounding (`0x513c39`) and `f32` color mixing (`0x5138dd` / `0x513927`)

Disassembly of `0x513c39` → `0x5138a2` → `0x5137e2` and `0x513585..0x513795`
shows two differences from the prior `meter()` helper in `crates/sims-ui/src/hud.rs`:

1. `0x513c39` converts the float motive to integer `[esi + 0x194]` by rounding
   **half away from zero** (`+ 0.5` if `>= 0.0`, `- 0.5` if `< 0.0`, then
   `_ftol` at `0x636128` truncating toward zero, clamped to `-100..=100` in
   `0x5138a2`), not `.trunc()`.
2. `0x5138dd` and `0x513927` store both `left_t = clamp(factor, 0, 1)` and
   `right_t = 1 - clamp(factor, 0, 1)` as `f32` (`fstp dword ptr [esp]`) before
   passing them to `0x5137e2`.

`needs_history::meter_value` implements `0x513c39` → `0x5138a2`, shared by
both `NeedsTrend::sample` (latching `[esi + 0x194]`) and `hud::meter` (live
fallback when `Controls::meters` is `None`).

## Decision 4: `OBJECT_COLUMN` in `sims_render::object_screen` across rotations `0..=3`

Disassembly of `0x4b3c88`, `0x4a9c50`, `0x4a9dc7`, `0x4b9613`, `0x4b97ea`,
`0x47bc1f`, and `0x437ea8..0x437f04` confirms why overhead money boxes sat
one pixel right of the old `sims_render::object_screen`:

- the 1.91 executable projects tiles, objects, people, and overhead boxes from
  the same horizontal camera origin `[0x6f00d0]`, while shifting floor/wall
  tile sprites `-1` column left (`0x4ac14b`, `0x4ac25d`, `0x53e89f`);
- `sims-render` stores `camera.origin[0] = [0x6f00d0] - 1` (fitted to tile
  art) and adds `OBJECT_COLUMN = 1` in post-rotation screen space when drawing
  objects (`crates/sims-render/src/scene.rs:31, 4193`), matching `sims-people`
  and sprite picking (`ORIGIN_COLUMN = 1`);
- `sims_render::object_screen` returned `project_fine_terrain(...)` without
  adding `OBJECT_COLUMN`, which was the sole source of the empirical
  `sims_ui::overhead::POINT_RIGHT = 1` constant;
- because `OBJECT_COLUMN` is applied in post-rotation screen space, the `+1`
  pixel offset is identical across all four camera rotations `0..=3` and all
  three zooms (`Far`, `Medium`, `Near`).

`sims_render::object_screen` now adds `OBJECT_COLUMN` directly, and
`sims_ui::overhead::POINT_RIGHT` is removed.

## Decision 5: Co-op snapshot restore clears live-panel need histories and bars

`Game::sync_after_coop_snapshot_restore` (`crates/sims-game/src/game/coop_shell.rs`)
replaces the entire world from a remote snapshot and already clears ephemeral
per-world HUD state (`clear_overheads()`, `cancel_portrait_tip()`,
`clear_vm_dialog()`), but left `needs_trend` histories, bars, drawn arrows,
owner, and latched meters populated. `Hud::clear_needs_trend()` resets all of
that state (while keeping `interface_clock` monotonic) and is now called from
both `Hud::forget()` and `Game::sync_after_coop_snapshot_restore()`.

## Tests

- `sims_ui::needs_history::tests`:
  - `pet_bars_sample_in_lockstep_but_only_the_visible_set_draws`;
  - `meter_value_rounds_half_away_from_zero_and_clamps`;
  - `removing_an_earlier_resident_still_latches_selected_sim_by_object_id`;
  - extended `opening_the_panel_samples_before_the_frame_and_a_new_selection_after`
    to assert pet-bar lockstep and meter retention across re-pointing until the
    next sample replaces it.
- `sims_ui::hud::tests::mood_segments_and_meters_follow_the_original`:
  - half-away-from-zero tie rounding on positive and negative motives and
    `Controls::meters` layout override.
- `sims_render::scene::tests::object_screen_includes_object_column_across_rotations_and_zooms`:
  - verifies `+OBJECT_COLUMN` across all 4 rotations (`0..=3`) and all 3 zooms.
- `sims_game::game::tests`:
  - `coop_snapshot_restore_clears_needs_trend_and_latched_meters`;
  - `split_interface_update_and_draw_latch_pre_tick_meters_and_freeze_under_pie_menu`;
  - `interactive_advance_while_and_render_latch_pre_tick_meters_across_rounding_boundary`;
  - `render_internal_redraw_reuses_pre_tick_meters_without_resampling`;
  - `prepared_pass_reupdates_when_input_changes_mode_or_selection_before_render`;
  - `split_hud_interface_methods_honor_coop_local_selection_override`;
  - `options_mode_pass_skips_sampling_and_following_live_pass_takes_forced_sample`;
  - updated `money_shows_over_the_person_for_100_ticks` to use
    `sims_render::object_screen` directly.
- Full 28-scene release ratchet (`crates/sims-game/tests/ratchet.txt`) and
  `the_help_topics_dialog_matches_the_191_capture` (`0` diff px).

## Residuals

- **Unrecorded guest-CPU frame durations:** the capture harness records which
  updates ended with a frame, not the guest's `timeGetTime()` delta on each
  pass. Under the replay's `CAPTURE_FRAME_MS` (`30_000 ms`, clamped to the
  `2000 ms` interface-clock cap) full-pass / `ran * period` partial-pass
  approximation, four framed scenes retain small 26–27 px arrow-fade residuals
  (lot 21 near first/second, `pie-open-a`, and `pet-kneel`).
- **Pie-menu modal loop:** still modeled via the measured `menu_open` hold on
  `0x4ce390` (now also keeping latched `[esi + 0x194]` meters frozen, raising
  `pie-open-a` panel match from `99.25%` to `99.97%`; capture call stacks show
  the modal loop running through `0x48d0a3` → `0x5eba8d` instead of `0x5d6018`).
- **Unframed legs:** lot 96 and the home leg after the portal still run no
  interface passes because their captures did not record frame hooks; their
  panel improvements here come from `0x513c39` meter rounding and `f32` color
  mixing.

## Roadmap

- Closed: pets' second bar set (`+0x134`), `pet-dog-near-3` arrow/fade parity
  (`100.00%` panel match), exact `0x604ae6` → `0x5d5e49` pass order and
  latched `[esi + 0x194]` meters (in both replay and interactive standalone /
  co-op loops), `0x513c39` meter rounding and `f32` color mixing,
  `OBJECT_COLUMN` in `sims_render::object_screen` across rotations `0..=3`,
  and co-op snapshot restore clearing needs trend state.
- Next: trace the pie menu's modal loop in the 1.91 executable (to replace
  the measured hold) and capture frame schedules for lot 96 and the post-portal
  home leg if further arrow parity is needed there.
