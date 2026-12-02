# Neighborhood Screen, Move-In / Evict / Bulldoze & Photo Album 1.91 Parity Pass

- **Date:** 2026-12-01
- **Status:** Accepted
- **Scope:** `sims-sim` (`album_store.rs`), `sims-ui` (`album.rs`), `sims-vm` (`lifecycle.rs`), `sims-game` (`neighborhood/mod.rs`, `neighborhood/commands.rs`, `neighborhood/lots_and_families.rs`, `neighborhood/photo_album.rs`, `neighborhood/shell_state.rs`)

## Context

The Neighborhood map shell (`cWinNeighborhood`, `cWinMagicTown`, and destination map views), Move-In / Evict / Bulldoze confirmation and validation flows, and the Photo Album / Scrapbook (`cWinScrapbook`) were audited directly against 1.91 (`Sims.exe`) and `UIText.iff` string tables (`STR# 131`, `STR# 132`, `STR# 144`) to close remaining gameplay, modal, hover-eligibility, concurrency-fencing, and scrapbook parity gaps.

## Disassembly-Backed Parity Fixes

### 1. Move-In Refusal Notices & Active Tutorial Lot Guard (`0x558614..0x5586ab`, `0x5560d7..0x5562d9`)
- **Tutorial lot guard (`0x558614`, `0x556128`):** Active tutorial lots (`SIMI` global 26 != 0) reject Move-In before zoning, occupancy, and affordability checks.
  - Added `LifecycleError::LotIsTutorial { house }` and `lot_price_and_tutorial(...)` in `crates/sims-vm/src/lifecycle.rs`, enforcing `LotIsTutorial` before `LotOccupied` and `InsufficientFunds` in `move_in_inner`.
  - Updated `NeighborhoodShell::activate_lot` (`NeighborhoodMode::MoveIn`) to show native `STR# 132[16..17]` notice when `meta.tutorial` is true.
- **Non-residential lot notice on `NeighborhoodKind::MagicTown` (`0x5560d7..0x5560e5 -> 0x5562d9`):** Clicking a non-residential lot outside `90..=92` on `NeighborhoodKind::MagicTown` during Move-In opens the dedicated `STR# 132[22..23]` notice before generic zoning checks.
- **Unaffordable lot notice (`0x5586ab -> 0x558686`, `0x55618b..0x5561bc -> 0x55623a`):** Clicking a lot the household cannot afford (insufficient Simoleons or secondary currency) opens the native 1-button `STR# 132[2..3]` notice instead of silently ignoring the click.
- **Design note (empty residential lot secondary currency on lots `90..=92`):** Native `cWinMagicTown::MoveInClick` (`0x556256..0x5562a9`) skips secondary-currency check/deduction on unbuilt residential lots (`has_house == 0`), while the native hover card (`0x550fa1..0x550fc0`) displays the currency cost for lots `90..=92`. We keep currency enforcement consistent across the hover card, shell Move-In click check, and `lifecycle::move_in`, while matching native `0x555ff1..0x556080` on hover highlight.

### 2. Fenced Evict & Bulldoze Two-Step Chains, Vacation Visitor Return, and Prompt Tables (`0x558817..0x558a65`, `0x552a00..0x552c98`, `0x554943..0x55496a`, `0x55c787..0x55c790`, `0x54b688..0x54b6bc`, `0x565a12..0x565a46`, `0x56a317..0x56a3a6`)
- **End-to-end confirmation fencing:** Added `lifecycle::evict_fenced`, `lifecycle::bulldoze_fenced`, `lifecycle::clean_destination_fenced`, and `travel::abort_active_trip_fenced` taking `expected_origin: Option<(u128, u64)>` and verifying `(instance_id, revision)` against the loaded snapshot before mutating (in addition to checked REDB commits). `NeighborhoodMode::Bulldoze` reads one consistent store snapshot when opening a confirmation dialog and carries `RezoneFence` through every confirmation step (`ConfirmEvict`, `ConfirmEvictBulldoze`, `ConfirmBulldoze`, `ConfirmVacationEvict`, `ConfirmVacationEvictBulldoze`), chaining every multi-step write strictly from the original fence or the exact `(instance_id, revision)` returned by the prior checked commit.
- **Tutorial refusal (`0x55c787..0x55c790`):** Active tutorial lots refuse Bulldoze/Evict with native `STR# 131[12..13]`.
- **Active trip & visitor guards (`0x558817..0x55885b`, `0x552a20..0x552abe`, `0x5602e1..0x560379`, `0x56a317..0x56a3a6`, `0x427920..0x4279d3`):**
  - If a household living on `lot_id` is away (`secondary_house != 0` or persisted `TRVL` blob), Bulldoze/Evict refuses with `STR# 131[17]` / `[16]`.
  - On `NeighborhoodKind::Vacation`, if a household is visiting destination `lot_id`, Bulldoze opens the native 2-button Yes/No confirmation (`STR# 131[19]` title, `STR# 131[18]` body, `0x56a317..0x56a329`), optionally chains into `STR# 131[14..15]` when `built` is set (`0x56a335..0x56a357`), clears both `secondary_house` and family flag bit 3 (`0x427920..0x427932`), and runs destination eviction cleanup with optional demolition (`0x4279d3`).
  - On other destination maps, a visiting household refuses with 1-button `STR# 131[19]` / `[20]`.
- **Two-step Evict → Bulldoze confirmation chain & `built_flag` (`0x5589bc..0x558a2f`, `0x552be6..0x552c2f`, `0x554943..0x55496a`):**
  - Added `built_flag` (`SIMI` global 22 != 0, `0x427f37`) on `LotMeta` and used `lot_built_flag` from the snapshot for Bulldoze and chained-prompt branching rather than positive value heuristics.
  - Confirming Evict on a built lot chains into `ConfirmEvictBulldoze` (`STR# 131[0..1]` on main maps, `STR# 131[14..15]` on destination maps including `NeighborhoodKind::MagicTown` per `0x554943..0x55496a`): Yes executes fenced bulldoze (evict + demolish); No/Escape executes fenced evict only.
- **Empty & built vacant prompt tables:**
  - Empty vacant lots (`!built`): `NeighborhoodKind::Vacation` exits without opening a modal (`0x56a1ab..0x56a1e2`); main maps (`0x55888b..0x558897`, regardless of zoning) and `NeighborhoodKind::MagicTown` lots `90..=92` (`0x552a7a`) use `STR# 132[4..5]`; other destination lots (`0x54b688`, `0x565a12`) use `STR# 131[4..5]`.
  - Built vacant lots (`built`): main maps (`0x5588be`, regardless of zoning) prompt `STR# 131[0..1]`; destination maps (`0x54b6bc`, `0x554943..0x55496a`, `0x565a46`) prompt `STR# 131[14..15]`.
- **HTML export on Evict + Bulldoze (`0x4e29c8 -> 0x4e18b5`):** `execute_bulldoze_fenced` now invokes `export_html_after_evict` whenever `report.evicted_family` is `Some(id)`, matching `execute_evict`.
- **Error notices (`0x558936`, `0x558a59`):** Move-In, Evict, Bulldoze, Vacation eviction, and Delete Family failures open native error notice dialogs (`STR# 132[18..19]`, `STR# 131[10..11]`) in addition to setting `self.note`.

### 3. Per-Lot Hover Highlight Parity & Modal Cleanup Across Map Switches (`0x55c6df..0x55c7c6`, `0x555ff1..0x5560c2`)
- Updated `NeighborhoodShell::should_highlight_hovered_lot()` to preserve its mode-level boolean when no lot is hovered while enforcing 1.91 per-lot eligibility when `hovered_lot_id` is `Some(lot_id)`:
  - Move-In: non-tutorial, residential (`90..=92` on `NeighborhoodKind::MagicTown`), vacant, and affordable in Simoleons (`0x555ff1..0x556080`).
  - Bulldoze (main bar and destination bar): non-tutorial and either occupied or `built_flag`.
  - Rezone: rezonable, non-tutorial, and either occupied or `built_flag` (`0x55c792 -> 0x55c775`).
  - Community Filter: hovered lot is contained in `travel_filtered_lot_ids()`, preventing non-matching lots from receiving an explicit highlight.
- Updated `NeighborhoodShell::switch_kind` (and `switch_neighborhood`) to clear `dialog`, `dialog_fade`, `album_dialog`, `travel_dialog_state`, `save_manager`, `coop_lobby`, `import_picker`, and `credits` so no stale modal survives across map switches.

### 4. Photo Album / Scrapbook Parity (`0x52a689..0x52b280`, `STR# 144[20..22]`)
- **4096-character caption limit (`0x52a9b1`):** Raised `MAX_ALBUM_CAPTION_CHARS` (`sims-sim`) and `MAX_CAPTION_LEN` (`sims-ui`) from `512` to `4096` (`cTSWinTextEdit2::SetMaxLength(0x1000)`), and raised `MAX_ALBUM_PHOTO_ENCODED_BYTES` text headroom from `8 KiB` to `24 KiB` so a full 4096-character multi-byte UTF-8 caption fits alongside a maximum-size photo while preserving `ALBUM_FORMAT == 2`.
- **Native `STR# 144[20..22]` strings (`0x52abf4..0x52ac7a`, `0x52b07a..0x52b091`):** Loaded `delete_confirm_title` (`STR# 144[20]`), `delete_confirm_body` (`STR# 144[21]`), and `empty_album` (`STR# 144[22]`) into `AlbumStrings`, rendering `empty_album` in the empty viewport and rendering both `delete_confirm_title` and `delete_confirm_body` in the delete confirmation bar across both native and fallback layouts.
- **Empty-album editor & focus state (`0x52b119..0x52b280`):** `PhotoAlbumDialog::sync_snapshot` clears `self.focus = None` when `snapshot.entries.is_empty()`, and `draw_multiline_caption` leaves the disabled caption box blank when empty.
- **Household selection filtering:** `NeighborhoodShell::album_family()` rejects family `0` (townie pool) and empty households across active-lot, hovered-lot, and fallback lookups.

## Invariants Preserved
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, `ALBUM_FORMAT == 2` (V1 and V2 album records remain backwards-compatible).
- `crates/sims-game/tests/ratchet.txt` untouched; all 28 visual ratchet scenes, `ui_oracle_tour`, and `wire_golden` 3/3 bit-exact tests preserved.
- Zero overlap with protected files and zero copyrighted game strings or identifiers committed.
