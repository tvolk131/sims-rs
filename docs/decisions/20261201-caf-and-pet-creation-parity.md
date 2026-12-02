# Create-a-Family (CAF) and Pet Creation 1.91 Parity Pass

- **Date:** 2026-12-01
- **Status:** Accepted
- **Scope:** `sims-ui` (`caf.rs`), `sims-vm` (`caf.rs`), `sims-game` (`caf_screen.rs`, `neighborhood/pointer.rs`, `game/special_panels.rs`, `game/try_on.rs`)

## Context

Create-a-Family (`cWinDesignFamily`, vtable `0x66fd08`), Create-a-Sim (`cWinDesignCharacter`, vtable `0x66fb24`), and the pet adoption choice dialog (`cWinPetSelectDlg`, vtable `0x66c990`, paired with `Make New Character` at `0x44b051..0x44b23c` and `cWinClothingChoiceView` at `0x56d03a..0x56d51f`) were audited directly against Complete Collection 1.91 (`Sims.exe`) to close remaining gameplay, layout, state-management, and runtime-made character preview gaps.

In Complete Collection 1.91, Create-a-Family creates human Sims only (up to 8 household members, with at least 1 adult human Sim required to finish); pets are adopted in-game via `cWinPetSelectDlg` (`Dialog` kind `9`) and `Make New Character` (`0x44b051`).

## Disassembly-Backed Parity Fixes

### 1. Clickable Zodiac Badge Cycling and 25-Point Presets (`0x547357..0x5474dc`, `0x48428a`, `0x6c5bf8`)
- In 1.91, `cWinDesignCharacter`'s zodiac readout at `(129, 290, 120×20)` (`[0x6f4ff8]`) is a clickable button when at least one personality point is spent (`0x54737e` skips clicks when empty).
- Clicking the badge advances `sign = (sign % 12) + 1` (`0x5473b2..0x5473bc`) and calls `0x48428a`, setting all five traits to the exact 25-point profile in `0x6c5bf8`.
- **Change:** Added `Personality::from_zodiac(sign)` and `Personality::cycle_zodiac()` in `crates/sims-ui/src/caf.rs`, updated `zodiac_rect` to native `(129, 290, 120, 20)`, gated hit-testing on `zodiac().is_some()`, wired `ControlId::ZodiacBadge` clicks to `cycle_zodiac()`, and added hover/press color feedback.

### 2. Per-`(Gender, Age)` Head/Body Index Memory and Native Clamping (`0x547513..0x547575`, `0x547ba5..0x547c35`)
- `cWinDesignCharacter` saves the active `(head_index, body_index)` in a 4-slot table indexed by `age + 2 * gender` (`0x547513`) before switching age, gender, or skin tone (`0x547209..0x547330`), restores the destination slot (`0x54754c`), and clamps out-of-range indices to `count - 1` (`0x547bd2..0x547c15`) rather than wrapping with modulo.
- **Change:** Added `saved_look_indices: [(usize, usize); 4]` to `CafController`, saved/restored per `(Age, Gender)` on attribute switches, and changed `SimAppearance::set_catalog_counts` from modulo (`%=`) to clamping (`min(count - 1)`).

### 3. 1:1 3D Preview Viewport, Arrow Visibility, Remaining Bar, and `SimDone` Gate (`0x5464a9..0x5464d5`, `0x546dc6..0x546df4`, `0x547654..0x54771a`, `0x546ef1`)
- `cWin3DView` is positioned at `(618, 145)` with size `100×220` (`[0x6f5050]`). Previously `preview_rect` stretched the `100×220` canvas across `(574, 118, 182, 263)`, distorting the Sim horizontally and overlapping the arrows.
- `cWinDesignCharacter` hides head or body cycling arrows when fewer than 2 entries exist (`0x547654..0x5476dd`), requires both non-empty head and body catalogs in addition to a non-empty first name to enable Done (`0x5476dd..0x54771a`), computes the remaining-points bar width as `min(remaining * 6, 149)` (`0x546dc6..0x546df4`), and formats `%s` in the unspent-points confirmation body with the Sim's first name (`0x546ef1`).
- **Change:** Updated `preview_rect` to native `map_rect(618, 145, 100, 220)` with 1:1 blitting at `800×600`, hid and skipped hit-testing on arrows when count `< 2`, enforced `head_count > 0 && body_count > 0` on `SimDone`, implemented `draw_remaining_points_bar`, and formatted `%s` in `ConfirmKind::MorePersonality`.

### 4. `cWinDesignFamily` Controls and Text Limits (`0x5488f4`, `0x5465f2..0x5465f6`, `0x546773`, `0x5491d6`, `0x54921b..0x54924d`, `0x5494fe`, `0x54976a..0x54979d`, `0x549ab9..0x549af4`)
- Aligned text limits across `sims-ui::caf` and `sims-vm::caf`:
  - Family last name: `24` (`0x18` at `0x5488f4`).
  - Sim first name: `25` (`0x19` non-CJK branch at `0x5465f6`; native also has a `16`-character branch at `0x5465f2` for language `0x0f`).
  - Sim bio: `2048` (`0x800` at `0x546773`); reused for the port's optional family bio field for consistency (`cWinDesignFamily` has no native family bio text box).
- Gated `FamilyAdd` button enablement and click handling on `!last_name.trim().is_empty() && members.len() < 8` (`0x549ab9..0x549af4`).
- Added explicit `CafController::pointer_double_click` / `CafSession::double_click` routed from `NeighborhoodShell::double_click`, matching native `0x5491d6`'s distinct double-click dispatch to `0x54921b..0x54924d` without treating two ordinary single clicks as an edit trigger.
- Cleared `selected_member` to `None` after deleting a household member (`0x5494fe`).
- Updated `CancelFamily` confirmation to prompt only when the family has at least one member (`0x54976a`) and to display `OK` / `Cancel` buttons (`push 1` at `0x54978b`).

### 5. Live CAF Idle Animation and Non-Human Guard (`crates/sims-game/src/caf_screen.rs`)
- In 1.91, CAF spawns a Sim and invokes its `"design-a-person"` named tree (`0x4ea4b5..0x4ea514`) while `cWin3DView` sweeps yaw (`0x56cd1f..0x56cd5d`). Because `CafSession` renders via `sims-people::caf_preview` without booting a lot VM, `CafSession::open` loads `ADULT_IDLE_CLIPS[0]` and `CHILD_IDLE_CLIPS[0]` via `sims_people::animation::Library` and renders through `render_turntable_clip` with live phase advancement (falling back cleanly to rest pose if clips are unavailable).
- Rejected non-human `MemberKind` entries cleanly in `CafSession::build_sim_spec` so pet drafts cannot be silently committed as human Sims.

### 6. Runtime-Made Pet & Sim `STR# 200` Resolution in Choice Dialogs (`crates/sims-game/src/game/special_panels.rs`, `try_on.rs`)
- `person_body_string`, `person_skin_tone`, and `person_head_binding` previously looked up `obj.guid` directly in `catalog.by_guid`, missing characters cloned at runtime via `Make New Character` (`world.characters.made`), which broke skeleton and current-outfit resolution for runtime-made pets in `PetPicker` (`cWinPetSelectDlg`) and runtime-made Sims in `WardrobeShop`.
- **Change:** Added `person_body_string_matching(world, guid, index, parse)` checking `world.characters.string(guid, index)` -> `world.made_outfits` -> `catalog.by_guid[world.characters.definition(guid)]` while continuing past blank or unusable override values so valid base-definition head/skin/skeleton rows are never masked. Added a species-based fallback in `pet_preview_skeleton` using native skeleton names (`"dog"` at `0x40ce8a`, `"kat"` at `0x40ce61..0x40ce70`) when row `0` is absent or blank.

## Invariants Preserved
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, zero changes to `crates/sims-game/tests/ratchet.txt`, zero overlap with protected files, and zero copyrighted game strings or identifiers committed.
