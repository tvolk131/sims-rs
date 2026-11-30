# Relationships card balloon, `0x528c9c` zodiac-sign write, and Interests balloon parity

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/neighborhood.rs`
  - `crates/sims-vm/src/boot.rs`
  - `crates/sims-ui/src/{balloon.rs, household.rs, hud.rs}`
  - `crates/sims-game/src/{hud.rs, game/{commands.rs, drawing.rs, opening.rs, pointer.rs, ticking.rs, tests.rs}, neighborhood/travel_shell.rs}`
  - `crates/sims-game/tests/integration/goth.rs`
  - `crates/sims-viewer/src/hud.rs`
- **Track:** Game parity wave.
- **Follows:**
  - `20261130-overhead-money-box-and-zodiac-sign.md` (personality panel sign hook `0x51cd44`)
  - `20261130-pie-modal-loop-help-timer-sign-sites-and-hud-polish.md` (traced `0x528c9c` and `0x4ea693` zodiac-sign write sites)

Public API changes:

- `sims_content::Neighborhood::{family_surnames_from_file, family_surnames}` (shared `FAMs` lookup for registered families with localized fallback);
- `sims_vm::boot::Lot::save_sign_for_guid` (writes `data[70]` when `0` via `0x4ea662` on-lot person / off-lot neighbor-record fallback);
- `sims_ui::household::{nearest_zodiac_sign, relation_zodiac, person_data_for_guid}`, `Snapshot::with_relation_surnames`, and `Relation::{sign, surname_family, surname}`;
- `sims_ui::balloon::{Help::Relation(u16), Help::Interest(u8), Help::same_balloon, Texts::set_relations, Texts::set_interests, Texts::relation, format_relation_full_name}`;
- `sims_ui::hud::{Kind::RelationHelp, visible_relations, clamp_pages, relation_at}`;
- `sims_game::{Game::set_families, hud::Hud::relation_sign_to_save}`.

There are no snapshot, store, or save format changes.

## Decision 1: Relationships card balloon trigger, highlight, and dismissal (`0x51c050..0x51c1b0`, `0x5281c6`, `0x52838f`)

Disassembly of `cTSWinRelationshipCard` (`vtable 0x66d574`) and `cTSWinLivePanel::OnMessage` (`0x51b7f6`, panel 5 branch `0x51c050..0x51c1b0`):

- `cTSWinRelationshipCard::Init` (`0x5281c6`) configures `cGZWinBtn` toggle mode (`[+0xf8] = 1`) and press-notification mode (`[+0xf4] = 1`), and `vtable[+0xe4]` (`0x50e854`) delegates directly to `0x5e4478`, so a card activates on **mouse press** (not release or hover).
- `cTSWinLivePanel` owns a pool of `per_page` reusable card widgets (`[live_panel + 0x14c..0x150]`) sharing one `cTSWinBalloonInfo` (`[live_panel + 0x2f0]`) with no picture slots (`0x5100db(0, 0, ...)`). Pressing card slot `k` (`0x51c08d..0x51c0ef`):
  - if the balloon is closed (`[balloon + 0xe0] == 0`), points `[info + 0x14]` at `card[k]`, calls `0x528bdd`, and opens `cTSWinBalloon` (`0x50fa95(info, live_panel)`, anchored to the live strip's top/right edge and playing `UI_whoosh`);
  - if the balloon is open on the same card (`[info + 0x14] == card[k]`), calls `0x50fb7f(1)` to toggle it closed with `UI_whoosh`;
  - if the balloon is open on a different card, clears the previous card's toggle state (`0x5e480a(0)`), points `[info + 0x14]` at `card[k]`, calls `0x528bdd`, and calls `0x50fbdf(info)` to replace the balloon in place without `UI_whoosh`.
- `cTSWinRelationshipCard::Draw` (`0x52838f`, branch `0x5285c7`) draws the brighter bar colors (`LIT_GREEN` / `LIT_RED`) when either hovered (`[+0x169] != 0`) or toggled open (`[+0xe0] != 0`).
- Pressing either page arrow (`0x51c0f2`, `0x51c112`) calls `0x50fb7f(1)` before paging. Pressing any of the four filter buttons (`0x51c12f..0x51c1e0`, with the fourth filter branch starting at `0x51c1b0` and closing at `0x51c1e0`) resets the page to `0` (`[live_panel + 0x190] = 0`) and calls `0x50fb7f(1)`. Switching tabs (`0x51d375`) and moving/clicking outside the subpanel (`0x51d2ee`) dismiss via `0x50fb7f`.

The port adds `Help::Relation(u16)` (untruncated visible card slot `0..per_page`, compared via typed `Help::same_balloon` so wide viewports up to 16,384 px never alias slots 190/191/256), emits `Command::Help(Help::Relation(slot))` on each `Kind::Relation` item, lights the card while hovered or open, resets `relations_page = 0` on `Command::ShowRelations`, clears `controls.help` on both `Command::ShowRelations` and `Command::RelationsPage`, rebuilds Live-mode hit layouts on `Game::resize`, and carries the hit card's resolved `(guid, sign)` directly from `Hud::press` into `Game::command`.

## Decision 2: Exact `0x528bdd` balloon formatting and `0x528c9c` zodiac-sign write (`0x4e9af8`, `0x4ea662`)

Decompiling `0x528bdd`, `0x527ef7`, `0x4e9af8`, `0x4e9a81`, and `0x4ea042` established the exact text layout and corrected an earlier assumption in `#579`'s ADR:

- **String table (`Live.iff STR# 132`, `0x51d756` -> `0x527ef7`):** entry `0` is the panel title; pairs `[1..=10]` hold five `(title, body)` score-band entries (`0x6f3bf8` / `0x6f3c0c`); `[11..=12]` hold the friends pair (`0x6f3bb8` / `0x6f3bd8`); `[13..=14]` hold the pink-heart pair (`0x6f3ba8` / `0x6f3bc8`).
- **Lifetime band selection (`0x528bfd..0x528e19`):** `[card + 0x19c]` (lifetime score, clamped `-100..=100` from `0x4ea042`) is matched against `ftol((i + 1) * 40.0f - 100.0f + 0.5)` for `i in 0..5` -> upper bounds `[-59, -19, 20, 60, 100]`, permuted through `[0, 3, 1, 4, 2]`. In the top band (`lifetime >= 61`, index `2`), `[card + 0x1a5]` (`pink_heart`) overrides `[card + 0x1a4]` (`friends`), which overrides `bands[2]`.
- **`0x4e9af8` is full-name formatting, not a traits-present check:** `0x4e9af8(neighbor_id, &out)` copies the neighbor's first name (`0x4e893e` -> `0x457d3b`) and appends `" "` plus the family surname (`0x425d69(data[61])`, `0x4e9b8b`) when `data[32] != 0 && data[32] != 4 && data[61] != 0` — keeping the leading `" "` even if the first name is empty. File-backed lots (`sims-game` and `sims-viewer`) share `Neighborhood::family_surnames_from_file`, while store-backed and travel lots (`open_from_store_cached`, `travel_shell.rs`) populate the same family map from `StoredNeighborhood.family_surnames`.
- **Zodiac-sign read/write (`0x528c67..0x528d14`):** when `0x4e9af8` returns an **empty** name, `0x528bdd` skips the zodiac lookup/write, skips `" (Sign)"`, and skips `" -- "`. When non-empty, it calls `0x4ea662(neighbor_id)` (`0x4e9608` first live person on the lot, else `0x4ea192` first neighbor record). Unlike `0x51cd11` on the Personality panel, `0x528c6d` has **no `data[65] < 2` pet guard**: if `data[70] == 0`, `0x528c96` calls `0x4841fc(data)` and writes `data[70]` at `0x528c9c` for humans and pets alike, on-lot or off-lot. If the resulting `data[70] > 0`, `" ("`, the sign name (`0x4842de`, clamped `1..=12`), and `")"` are appended; `" -- "` (`0x6cc6c8`) follows, then the neighbor's character bio (`0x4e9a81`). Finally, if the relationship description is non-empty, `"\n\n"` (`0x6c2b6c`) separates it from the name/sign/bio block.
- **Co-op safety:** matching `0x51cd44` (`Game::save_selected_sign`), `0x528c9c` (`Game::save_relation_sign`) runs only in single-player so local HUD clicks never diverge co-op lockstep world hashes, while the balloon still computes and renders the resolved sign.

## Decision 3: Selection-change refresh (`0x51cb1e`) and Interests balloon parity (`0x50f171`, `0x51c20d`, `0x51cb76`)

- **Relationships refresh (`0x51ce79` -> `0x51d756` -> `0x51c5a6` at `0x51cb04..0x51cb23`, `0x51bd8f`, `0x51db4b`):** when selection changes via `Space` (`select_next_sim`), direct portrait press (`Command::Select` without prior pointer-leave dismissal, which preserves only `Help::Relation`/`Help::Interest`/`Help::JobGadget` and clears `Help::Sign`/`Help::Portrait`), or before a live lot tick (`advance_while`), `sync_live_selection_refresh` commits any clamped `relations_page` / `interests_page` (`0x51db4b` / `0x51e1cc`), immediately dismisses any vanished card slot or invalid balloon with `UI_whoosh`, and runs `0x528bdd` (including `0x528c9c`) + `0x50fbdf` synchronously before the next tick or render. `Hud::press` also validates the hit `Kind::Relation` item's `(slot, guid)` (`relation_at`) against the live slot before opening or writing so stale presses after page/filter/selection/score changes before redraw are rejected. During `cGZWinMgr::DoModal` (`0x5dab4b`), the HUD retains both `last_live_snapshot` and `modal_held_relation` so background selection changes and viewport resizes neither rebind/hide an open balloon nor write `data[70]` until `DoModal` ends.
- **Interests balloons (`0x50f171`, `0x50f440`, `0x51c20d..0x51c2f5`, `0x51cb37..0x51cb81`):** `Live.iff STR# 140[1..=19]` (titles) and `STR# 142[1..=19]` (bodies) populate `Help::Interest(0..19)` with no picture slots, anchored to the live strip. Paging (`Command::InterestsPage`) and switching between human household members keep the open Interests balloon alive (`0x51cb76`), while switching to a pet switches away from panel 6 (`0x51ce13`) and dismisses it.

## Residuals

- **Off-lot family member selection zodiac write (`0x4ea693` in `0x51cd09`):** `0x4ea693` is now wired for `0x528c9c` (Relationships cards), while `0x51cd09` (Personality panel selection) still applies to on-lot household members until off-lot portrait selection is supported in the live panel.
- **Relationship card double-click (`0x528bbf`):** double-clicking an on-lot neighbor's relationship card calls `0x434ced(1)` to center the camera on that neighbor; left out of this balloon-focused PR.
- **Guest wall-clock delta in `pie-open-a` (27 px):** unchanged from `#576`/`#579`.

## Roadmap

- Wire `0x528bbf` double-click camera centering on on-lot Relationships cards when revisiting camera/HUD interactions.
- Wire `0x4ea693` in `0x51cd09` if off-lot family member portrait selection is added to the live panel.
- Continue closing remaining HUD/presentation parity items against the 28-scene ratchet and 1.91 captures.
