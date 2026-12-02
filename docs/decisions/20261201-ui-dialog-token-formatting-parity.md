# UI dialog presenter token formatting parity (`0x44bf1a`)

## Context

PR `#630` (`docs/decisions/20261201-vm-dialog-token-substitutions-parity.md`) ported the remaining Complete Collection 1.91 `0x44bf1a` string-formatter passes into `sims-vm` (`$Attrib`, `$NameAttrib`, `$NameLocal`, `$TokenNameLocal`, `$CatalogLocal`, `$FameTitleLocal`, `$Grade`, `$JobOffer`, `$JobDesc`, `$Job`), and flagged the UI dialog presenter (`sims-ui`'s `format_dialog_text` + `Message::read_with_context`) as an explicit follow-up gap:

1. Missing `$TokenNameLocal:N` (`0x44c490..0x44c590`) and `$CatalogLocal:N` (`0x44c6ea..0x44c795`) passes.
2. Search resumption advancing past the whole replacement instead of 1.91's `inc` (`place + 1` char boundary).
3. Empty `$FameTitleLocal:N` and `$Grade:N` replacements left as raw tokens instead of writing `""`, plus `$FameTitleLocal` using the Fame panel's out-of-range fallback to level 1 (`0x52c014`) instead of `0x405241`'s empty string.
4. `$JobOffer` ignoring gender (`0x4035d0`) and falling back to job title or career name (`STR#` entry 0) instead of selecting female entry 2 / male entry 1 after validating the career level (`0x44ca42..0x44ca65`).

An end-to-end audit of `sims-vm`, `sims-ui`, and `sims-game` uncovered four additional discrepancies against Complete Collection 1.91:

5. `$NeighborLocal:N` (`0x44c590..0x44c65a` -> `0x4e9c46`) never writes `[ebp+0x14]` (`portrait_guid`), breaks the pass (`0x44c616: je 0x44c653`) when a resolved neighbor's type is not in the person-type table (`0x4e9753`), and joins the person's catalog name with their family surname (`0x4ea662` word 61 -> `0x425d69` -> `" " + family.name`). `sims-ui` was overwriting `portrait_guid`, continuing past unlisted types, and omitting the family surname.
6. `$Family` (`0x44c034`) searches plainly for `"$Family"` with no `"Assets"` guard (matching any unresolved `$FamilyAssets` prefix, as `sims-vm` notes) and writes empty family names as `""`.
7. `catalog_display_name` and `Faces::load` read `CATS` / `CTSS` inconsistently (`catalog_display_name` read the first C-string of `CATS` instead of `0x40631f..0x406352`'s `description\0name\0`, and `Faces::load` bypassed `CatalogText::read`), `Message::read_with_context` looked up the frame's `code_owner_type` directly in `catalog` instead of resolving runtime-made characters through `world.characters.definition(guid)`, and `STR# 301` readers lacked `0x46ffcc` multi-run loader order and `0x4702c7` legacy `\0CST` fallback.
8. Same-tick `Make New Character` + modal `Dialog` prompts: `Lot::step` dropped partway `character_names` when returning `Stop::Asks`, `sims-game` called `Hud::read_dialog` / `read_non_modal_shown` before syncing `lot.character_names()`, and `Hud::read_dialog_inner`'s same-key early return preserved stale pre-sync / pre-`Asking` messages (including co-op open/restore paths).

## Decision

1. **Full 18-pass `0x44bf1a` parity in `sims-ui` (`crates/sims-ui/src/dialog.rs`, `crates/sims-ui/src/household.rs`):**
   - Port all 18 passes in exact 1.91 order (`$FamilyAssets`, `$Family`, `$Me`, `$Object`, `$Local`, `$Attrib`, `$NameAttrib`, `$NameLocal`, `$TokenNameLocal`, `$NeighborLocal`, `$Neighbor`, `$CatalogLocal`, `$FameTitleLocal`, `$Grade`, `$TimeLocal`, `$JobOffer`, `$JobDesc`, `$Job`), remaining non-trapping and read-only on `World` for play-mode UI presentation.
   - Advance each pass by 1.91's `inc` (`place + 1` char boundary) while guarding `never_ends(token, replacement)` (a replacement containing `token` past its first character) by advancing past `replacement.len()` so adversarial/custom content cannot hang the UI.
   - Delegate catalog name and description lookup in both `dialog.rs` and `Faces::load` (`household.rs`) to `sims_content::CatalogText::read` (`0x457d3b` / `0x4061e3`) so `CATS` (`description\0name\0`), `CTSS` loader order (`0x46ffcc`), person multi-language fallback, and `*<OBJD label>` match 1.91.
   - Resolve `Message::read_with_context` code owners and `NamedIcon::Mine` callers through `world.characters.definition(guid)` so modals owned by runtime-made character types never get dropped.
   - Add `Fame::dialog_title` (`0x405241`: `0..=10` else `""`, leaving `Fame::level_title` intact for the Fame panel's `0x52c014` fallback) and `Careers::dialog_offer` / `dialog_description` / `dialog_title` (`0x4035d0` + `0x44cab9` female/male offers writing `""` when empty on a valid career/level without leaking into `$Job`, 10-level `STR#` cap at `0x404347`, 127-byte source-encoding title copy limit at `0x40413b..0x404310`, `CARR` `Level::strings[0]` fallback at `0x4035e7`, and `stored_level` carry-over on out-of-range dual suffixes at `0x44ca23`).
   - Share `load_dialog_strings` (`STR# 301` in `0x46ffcc` US English loader order, falling back to NUL-terminated legacy `\0CST 301` fields at `0x4702c7`) across both `Message::from_file` and icon mode 4, and apply `StringTable::parse_chunk` + `loaded_us_english` to `work.iff` and `fame.iff`.
2. **Same-tick runtime character name plumbing & cache invalidation (`crates/sims-vm/src/boot.rs`, `crates/sims-game/src/hud.rs`, `ticking.rs`, `drawing.rs`, `event_icon.rs`):**
   - Add transient `pub character_names: BTreeMap<u32, String>` to `sims_vm::Asking` (populated on `Stop::Asks`, never serialized in `Saved`, keeping `Saved::FORMAT == 18` and `PROTOCOL_VERSION == 12`).
   - Add `DialogContext::character_names` (checked before `Faces`) and `Hud::read_dialog_with_character_names`, so same-tick `Make New Character` names display immediately in modal dialogs without mutating committed `Faces`. Sync committed `lot.character_names()` before `read_non_modal_shown` / `read_shown_dialogs`.
   - Track `dialog_context_rev`, `synced_character_names`, `message_names_key`, and captured non-modal frame snapshots inside `Hud` so same-key modals re-format in place while preserving typed replies (`entry`/`secondary_entry`), captured non-modals refresh only when the caller is still in the exact captured stack frame (otherwise retaining the captured text), and dropping keys on world replacement resets `faces` back to `boot_faces`.

## Consequences & Residuals

- `sims-ui` dialog rendering (`Message::read_with_context` and `format_text`) now matches `sims-vm` `0x44bf1a` character-for-character on every ported pass, verified directly by a clean-room VM-to-UI integration test in `crates/sims-ui/tests/integration/dialog.rs`.
- Strict-mode VM semantics, traps, RNG draws, `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, and wire snapshots are unchanged.
- **Residual (same as PR `#630`):** `$FamilyAssets:N` uses cached neighborhood `FamilyInfo.assets` (falling back to live `world.budget.funds` for the active family when absent) rather than recomputing live lot architecture value during play; `Careers::load` loads all careers in `work.iff` rather than capping to 11/16 on pre-Unleashed expansion masks.
