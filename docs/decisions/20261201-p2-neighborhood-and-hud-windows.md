# P2 Neighborhood and HUD Windows: Lot Card, Tile Info, Sweep Meter, Radio Dialog

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{neighborhood,dialog,edit_bio}.rs`
  - `crates/sims-game/src/neighborhood/{mod,commands,keys,pointer,shell_state,lots_and_families,rezone_and_import}.rs`
  - `crates/sims-game/src/destination_picker.rs`
  - Tests: `crates/sims-ui/tests/integration/neighborhood.rs`,
    `crates/sims-ui/src/dialog.rs` (unit), `crates/sims-game/tests/ui_oracle_tour.rs`,
    `crates/sims-game/tests/integration/polish_tryon_books_nb_and_fast_saves.rs`
  - **Explicitly untouched:** the tutorial icon click (`0x444c73`), the simulator auto-save
    (`cSimulator+0xe0`, `0x46dab4`) and the 3D people / censor draw order in `drawing.rs`, which
    other tracks own.
- **Track:** 1.91 VM→UI parity audit, remaining P2 windows.

Every address below is in the 1.91 executable (image base `0x400000`). String tables are cited by
`STR#` id and entry only; no game text, cheat or debug command name appears in code, tests or
this document.

## 1. `cWinLotPopup` (vtable `0x6703c4`): the hovered-lot card

**Player-facing; ported.** The card's frame, tiling, slide and portrait row were already native
(`0x54f939`, `0x4ba004`, `0x550b02`); its *text* was not. The builder is `0x54fa2a..0x550723`:

1. **Address line** (`0x54faaa..0x54ffe4`). Lots in the expansion number ranges always take their
   range's `STR# 134` template; only the other lots read the street-name file (`STR#` 2001/2000,
   `0x471411`), falling back to `STR# 134[7]`. Ported as `special_address_template` and
   `format_lot_address`.
2. **Description** (`0x550144..0x5502db`). The lot's name and description come from the lot's
   description file (`0x50e14b..0x50e253`); a missing table *or a missing entry* takes
   `STR# 134[22]`/`[23]` (`0x550144..0x550165`), an empty entry stays empty. The description is
   always followed by `"\n "` (`0x5502db`), which is the blank line above an empty lot's cost.
   Ported as `NeighborhoodDescriptions { by_file, defaults }`.
3. **Body selector.** Two selectors pick the `STR# 134` entry: `0x550d85` for every lot (Visit
   mode first, then the tutorial flag, then the family / vacancy / community cases) and
   `0x550efe` for the magic map's residential lots 90–92 (`0x5500e8..0x55013c`), whose price
   checks are `cost <= what the family has` for both money and coins (`0x556362`). Ported as
   `lot_popup_selector`.
4. **Tutorial lots.** The tutorial flag is house global 26, read into the lot record's `+0x14`
   by `0x427ec9`. Both selectors test it right after Visit mode, whatever the lot's kind
   (`0x550de5`, `0x550f63`): entry 8 in Move-In, 9 in Bulldoze, else 6. Ported as
   `LotInfo.tutorial` (from `LotMeta.tutorial`).
5. **Visit wrap.** In Visit mode an occupied lot's family text is wrapped in `STR# 134[20]`
   (`[28]` for the magic lots) (`0x550458..0x5504a7`, `0x55067b..0x5506bd`).
6. **Destination lots** (`is_destination_lot`): the expansion destination lots 21–30, 40–48,
   81–89 and 93–99 show only their name and description, in every mode (`0x5502e8..0x550330`);
   the destination picker now passes the catalog's own name and description through untrimmed,
   falling back to the lot number only for a lot missing from the catalog.
7. **Interface Effects.** No caller of the Interface Effects getter (`0x4e5ff2`) lies in the
   neighborhood window or the card, so the card is not gated by it, as ours already was not.

**Tests:** `lot_popup_text_follows_the_native_selectors` (all selector branches, magic lots,
tutorial, Visit wraps, empty/missing descriptions) and the lot-4 vacant case added to
`neighborhood_lot_cards_match_the_oracle` (card ≥ 0.97 against the vacant-lot capture; measured
0.9816, with lots 5 and 7 at 0.9845 / 0.9848).

## 2. `cWinTileInfo` (vtable `0x66eb90`): debug only, not ported

- Built once by `cDDDSimsView`'s init (`0x4d0178`, constructor `0x53542f`) and stored at view
  `+0x11c0`, hidden.
- Its only show/hide path is `0x4d3cfb`, whose only caller is the cheat handler `0x4f84e5`,
  case 55 at `0x4f9968` (jump table `0x4fa8d0`; the command is registered at `0x4f7f04`).
- Paint `0x53565a`; keys `0x53578f` (refresh) and `0x53580b` (arrow keys change the font size,
  7..18); text builder `0x535981` prints room/tile scores with **hard-coded, unlocalized English
  labels** that are in no string table.

A cheat-only developer readout with untranslated labels is not gameplay UI. No code is added.

## 3. `cWinSweepMeter` (vtable `0x66e850`): debug only, not ported

- Constructed by `0x532f8a` (vtable stored at `0x532fe1`, `0x53304a`) from `cWinCPanel`'s init
  `0x509a95`, call at `0x50a04e`, stored at control panel `+0xf8`, and hidden right away through
  its virtual slot `0x98` (`0x50a06c`); sized to the panel width less the left inset, 100 high
  (`0x50a072..0x50a08a`).
- The only code that shows it is the control panel's `0x50a269(bool)`, which swaps it with the
  `0x50a9fb` widget. The only caller of `0x50a269` is `0x4a5735`, inside the engine debug-console
  handler `0x4a5325` (index 8 of a 17-entry command table registered by `0x4a52f5`, called from
  `0x4f774c`, names at `0x6c68d0`, help at `0x6c6914`). That handler takes an on/off word
  (`0x6c7120` / `0x6c711c`, compared with `stricmp` `0x634d50`).
- Its paint (`0x533138`, `0x533255`) advances one pixel per frame: a frame-time sweep, not game
  state.

Only reachable from the developer debug console; no code is added.

## 4. `cWinRadioDialogBox` (vtable `0x66d3d4`): the Rezone zoning picker, ported

### 4.1 Proof that it is player-facing

`cSimsApp` slot `0x3c` (`0x4f6a71`, vtable `0x669884`) is the only constructor call site
(`0x526dda`). Its only caller is the neighborhood window's Rezone-mode lot press `0x558b1c`
(call at `0x558bbb`): every Rezone click on an eligible lot opens it.

### 4.2 Flow (`0x558b1c`, `0x558bdb..0x558f51`)

1. **Picker:** title `STR# 250[0]`, text `STR# 250[1]` with the lot's current zoning label
   (`0x558b56..0x558b74`), one row per zoning label of `STR# 251`, the first row checked, OK and
   Cancel from `STR# 152[0]`/`[1]`.
2. Picking the lot's own zoning does nothing (`0x558bdb..0x558c19`); `execute_rezone` checks
   this against the live snapshot too, before staging anything.
3. A lot whose family is away on a trip shows `STR# 131[16]`, titled `[17]`.
4. **Occupied lot:** asks to evict (`STR# 131[7]` with the family's name and worth, titled
   `[6]`, `0x558d50`), then, if there is a house, asks to bulldoze it (`STR# 131[9]`, titled
   `[8]`, `0x558c8e`, `0x558dc6`).
5. **Unoccupied lot with a house:** asks only the bulldoze question. "Has a house" here is the
   lot record's built flag (`+0x18`, house global 22, tested at `0x558c64` and `0x558dc1`), not
   the lot's object or architecture value; ported as `LotMeta.built`.
6. Yes to all: `0x4e2991(lot, bulldoze)` then `0x42ba13` set the zoning; failure shows
   `STR# 131[11]`, titled `[10]` (`0x558d06`, `0x558e57`). No to any question cancels.

Ported as `ShellDialogKind::{ChooseZone, ConfirmRezoneEvict, ConfirmRezoneBulldoze}`,
`prompt_rezone_lot` → `rezone_lot_to` → `confirm_rezone_bulldoze` → `finish_rezone`. The fence
(`RezoneFence`: instance, revision, occupant) is taken when the first question is asked and checked
at commit, so a neighborhood that changed in between gets the failure notice, not a stale write.
`execute_rezone_checked` evicts or bulldozes on a staging store (`lifecycle::evict` /
`lifecycle::bulldoze`, the latter = native `0x42737e` with bulldoze set), saves lot, neighborhood and
removed character files in one `save_lot_and_neighborhood_checked`, then drops the lot's stored map
thumbnail under the live instance that commit returns (the staged neighborhood carries the staging
store's own instance).

### 4.3 Widget (`0x526dda..0x5278dc`)

- **Frame and text:** the generic confirmation's (`0x5e542f`) text calls and frame slot 5
  (`0x52700e`); height is the generic's with `0x40` in place of `0x38` plus `row + 8` per choice
  (`0x52747a..0x527505`), where `row` is the taller of the box and a text line.
- **Rows** (`0x5279dc`): right above the buttons, 32 up from the bottom, one row height apart;
  each 20×20 box and its label, 8 apart, centered together across the dialog by the widest label.
  Labels do not widen the dialog.
- **Art:** unchecked boxes are 4-cell strip 4820 (`0x527257..0x527305`), the checked box strip
  4821 (`0x527400`, `0x527874`); cell 2 while hovered.
- **Input:** only a box takes a press (`0x52780f`), and the release on the same box checks it,
  unchecking the others; a press let go outside the window is dropped. Enter answers OK with the checked row, Escape answers Cancel, no other
  key (`0x5277ca`). OK returns the checked row, Cancel none (`0x5278b0..0x5278dc`).

Ported as `Message::radio`, `Message.choices`, `Layout.choices`, `DialogState::{choice,
pressed_choice}`, `choice_at` and `draw_choice` in `sims-ui`, with the shell's key and pointer
routing.

**Tests:** `a_radio_dialog_stacks_its_rows_above_ok_and_cancel` (height formula, row placement,
box-only hit test, checked/hover cells) and the rewritten Rezone half of
`neighborhood_rezone_import_family_credits_and_web_actions_work_end_to_end` (OK on the current
zoning is a no-op; a row press released outside the window does not swallow the OK click;
Community via a box click; occupied lot evict → bulldoze; No cancels; a revision bump between the
questions and the last Yes yields the failure notice with no eviction and no rezone; the
active-trip refusal; `execute_rezone` to the lot's own zoning keeps its family; the final eviction
to the Family Bin, with the lot's stored thumbnail gone). The clean-room procedural art gains
both radio strips.

## 5. Invariants

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` is untouched (12, as #615 left it on main): rezone is a neighborhood-screen action
outside any running lot, and the dialog state is local UI. `crates/sims-game/tests/ratchet.txt` is
unchanged and `SIMS_RATCHET` stays 28/28.

## 6. Review

One independent cross-model review round found no P0/P1. Its five P2/P3 findings are fixed: the
bulldoze-on-rezone thumbnail was deleted under the staging instance (and so never deleted);
`execute_rezone` to the lot's own zoning could bulldoze; the bulldoze question followed object
value rather than the built flag; a row press released outside the window swallowed the next
button click; the tutorial flag was dropped for the magic and community lots.

A second round found no P0/P1; its P2/P3 findings are recorded as residuals 10–14 below.

## 7. Residuals

Lot card:

1. The card's "has a house" wording still counts object and architecture value as well as global
   22 (Rezone now uses global 22 alone).
2. A card with an empty body shows the address only; native behavior for that case is not traced.
3. The magic selector's move-in family of −1 is not modelled.
4. The expansion street-address file is absent from the install, so those ranges always use their
   `STR# 134` templates (as native does for them anyway).

Radio dialog:

1. No oracle capture of the picker exists; title font, title alignment and label vertical
   alignment follow the generic confirmation and are inferred.
2. Button width uses the generic dialog's maximum; the minimum assumes an initial width of 0; text
   wraps with the generic's line-width measure rather than the widget's own width.
3. No pressed cell is drawn for a held row (hover only).
4. The evict and bulldoze sounds (`0x6cda44`, `0x6cdd70`) are not played.
5. Our failure notice also covers fence conflicts, which native cannot have.
6. The pre-existing "cannot be rezoned" notice is kept for lots our model marks ineligible; the
   native eligibility test is not traced.
7. The away-on-trip check reuses `active_trip_blocking_rezone`, which also refuses saved trip lots
   and destination endpoints.
8. The 200 ms button flash on Enter/Escape is not modelled.
9. Interface Effects (`0x526fdd`) gates the dialog's fade; the shell already fades all dialogs.
10. The picker itself carries no fence: if the neighborhood is re-imported while it is open, OK
    takes its fence from the replacement, and a stale evict/bulldoze fence is not checked before
    the same-zone early return. The shell is the only writer while the picker is modal.
11. `execute_rezone` (the direct, non-dialog entry) reads the built flag from the shell's cached
    lot data rather than from the snapshot that supplies the commit fence.
12. The stored map thumbnail is deleted in its own transaction right after the fenced rezone
    commit, not inside it: a crash between the two leaves the old house's thumbnail.
13. An explicitly emptied saved lot name or description still falls back to the description file's
    text on the card (pre-existing `build_lot_meta` behavior).
14. The integration test accepts either branch for lot 2 (bulldoze question or none), since its
    built flag comes from the install's house; the built-flag-only rule is covered by the code path
    and the ADR's address proof, not by a dedicated fixture.
