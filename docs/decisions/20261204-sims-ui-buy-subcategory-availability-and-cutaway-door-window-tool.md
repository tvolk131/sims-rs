# Buy Mode Subcategory Availability, and the Cutaway's Door/Window Tool Exemption

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `sims-ui`: `buy::BuyAvailability` (new, `crates/sims-ui/src/buy/availability.rs`),
    `BuyCatalog::availability` and `BuyCatalog::subcategory_enabled`
    (`src/buy/catalog.rs`). The Buy layout's subcategory buttons now take
    their `enabled` from it (`src/buy/panel_layout.rs`).
  - `sims-render`: `cutaway::Focus::door_or_window_tool` (`src/cutaway.rs`), read by the
    shared object hide test (`src/scene/objects.rs`) and keyed by the full-lot cache
    (`src/cache.rs`).
  - Tests:
    - `src/buy/tests.rs`: five synthetic tests.
    - `tests/integration/buy.rs`: the installed matrices, also against the loaded image.
    - `src/scene/tests/sprites.rs`: a synthetic render test.
    - `tests/integration/`: an installed render test on `House05.iff`, with the lot cache.
  - `sims-game`, test only: `reselecting_the_current_buy_subcategory_keeps_the_armed_item`
    (`src/game/tests/hotkeys.rs`), because its open-pack subcategory buttons are now
    disabled (section 1).
- **Closes:** open rule S3 and the `sims-render` half of S2 in the legacy `sims-sim`
  rescan, `20261204-legacy-sims-sim-rescan-and-residuals-audit.md` (#784).
- **Not touched:**
  - `sims-game` code: its follow-up is in section 2.
  - `sims-content`, `sims-vm`, `sims-people`, `sims-antics`.
  - `crates/sims-render/src/assets/objects.rs`, `legacy/`, `docs/roadmap.md` and
    `docs/legacy-mining-audit.md`.

The addresses are in the 1.91 image
(`cache/harness-runtime/sims-image-00400000.bin`, base `0x400000`).

## 1. Buy Mode enables a subcategory button only where its matrix holds an item (S3)

### What 1.91 builds

The catalog window's constructor `0x5050e4` builds seven 8×8 byte matrices at
`0x6f2c68..0x6f2e27`:
- They lie past the end of the data section's file contents, so the loader zero-fills them,
  and the constructor then writes the cells. Only a dump of the loaded process holds the
  built values.
- There is one matrix per catalog: 0 by room, 1 by function, 2 to 6 the five commercial
  catalogs (the order of `BuyZone::catalog`).
- They are laid out in reverse: catalog `k`'s cell `(row, column)` is byte
  `0x6f2c68 + (6 − k)·64 + 8·row + column`.

The constructor loops over the catalog list (`0x4ce31a`, loop `0x50590a..0x505d73`).
Every predicate it calls first requires the entry's `+0x24` to be 1, an object definition.
For each definition it marks cells:

| Catalog | Condition | Row | Column | Write |
|---|---|---|---|---|
| 0, by room | room word nonzero (`0x4cb905`) | first room bit (`0x5070c3`) | first function bit (`0x507152`) | `0x50592d` |
| 2 to 6 | zone word nonzero (`0x4cba72`, `0x4cba8d`, `0x4cbaa8`, `0x4cbac3`, `0x4cbade`) | every set zone bit `0x01`, `0x02`, `0x04`, `0x08`, `0x80` (`0x4cb9cd` and twins), as rows 0–3 and 7 | first function bit | `0x5059f3`…, `0x505ac1`…, `0x505b8f`…, `0x505c5d`…, `0x505d2b`… |
| 1, by function | function word and subsort word nonzero (`0x4cb99a`, `0x4cb9b2`) | first function bit | subsort column (`0x5071e5`) | `0x505d61` |

The bit orders are code, not tables:

| Helper | Bit order | Result |
|---|---|---|
| `0x5070c3` | `ROOM_BITS` | position |
| `0x507152` | `FUNCTION_BITS` | position |
| `0x5071e5` | `0x01 0x02 0x04 0x08 0x20 0x40` | columns 0–5 |
| `0x5071e5` | `0x10` and `0x80` | column 6 (`0x50726e..0x507276`) |

Each helper returns −1 when no listed bit is set. The byte write still goes to the flat
block: a column of −1 lands one byte back (the previous row's column 7, or the next
catalog's row 7 for row 0), and a row of −1 lands eight bytes back (the row above, or the
next catalog's row 7).

A definition can mark cells in several matrices in one pass. It marks one cell in each
residential matrix, and in a commercial matrix one cell per category bit it has.

### What 1.91 enables

The button layout `0x506765` shows all 8 buttons and enables them (`0x5068cf..0x5068fb`).
Inside a category it then sets each button's enabled byte (`+0x168`) from the matrix
(`0x506f26`, `0x506fee`). The matrix row is the open category:
- `+0xa8` (by room) and `+0xb0` (by function) are the residential category.
- A commercial catalog's row (`+0xb8…+0xd8`) is the index of the category button that was
  pressed (`0x5064fb..0x5065b1`).
  - The root hides buttons 4 to 6 on a commercial lot, so the fifth category is row 7.
  - That is where the constructor marks bit `0x80`.

| Catalog | Buttons | Enabled when |
|---|---|---|
| By room (`0x506fe7`) | all 8 | the cell is marked |
| Commercial (`0x506a19`, `0x506ad1`, `0x506b89`, `0x506c41`, `0x506cfc`) | all 8 | the cell is marked |
| By function | 0–3 (`0x506f1f`) and 6 (`0x506dd3`) | the cell is marked |
| By function | 4 and 5 | in row 7 (`0x506e97`, `0x506e1a`): the cell is marked. In other rows they are hidden and stay enabled |
| By function | 7 (`0x506d79..0x506da2`) | always: it reads no matrix |

### The port

`BuyAvailability::build` keeps the native flat block and its −1 writes. One write would
land outside the block: catalog 6, row 0, column −1, which is byte `0x6f2c67`. That byte
is not part of any matrix, so the port drops the write.

`BuyCatalog` builds the matrices in `load` and in `from_items`. In `load`, they follow the
native list, not the catalog's items:
- The native list (`0x4ce31a`) is built from the registration vector (walked at
  `0x4cd81d..0x4cd836`). Registration appends every definition there (`0x43bd8b`) and keeps
  one per GUID in a separate map (`0x43bda9..0x43bdb1`).
- `BuyCatalog`'s items are the GUIDs' registered definitions. A listed definition that a
  later one replaced under its GUID still marks its cells, from its own sort words.
- The list appends (`0x4cd8a6`) whatever passes the eligibility tests
  (`0x4cd840..0x4cd86b`), whether or not its text reads. The port marks a definition that
  `buy_entries` lists, which needs its text, or whose eligibility is `Listed`. The
  damaged-text fallback that keeps a few items in the grid marks nothing of its own.
- A definition without a sort word marks nothing, and one listed under several GUIDs only
  marks the same cells again.

One case is not covered. A definition that needs an interaction table to be listed, and
whose catalog text cannot be read, marks nothing in the port. 1.91 marks it when its table
passes. `buy_entries` does not report its listing apart from its text; that would take a
`sims-content` change.

Whether that replaced definition also shows in the native catalog grid is not traced here;
the grid is unchanged.

`subcategory_enabled` maps a commercial category to its button's column
(`COMMERCIAL_BITS`' bit position) and applies the button rules above. The layout sets
`BuyWidgetKind::Button { enabled }` from it.

`sims-game` already plays the error sound for a disabled Buy button and drops its command
(`crates/sims-game/src/hud/pointer.rs:813-831`), so its code needed no change.
`BuyLayout::press` still returns a disabled button's command: the HUD checks `enabled`
first, and the held-item sell test (`crates/sims-game/src/game/pointer/press.rs`) reads
`press(..).is_none()` as "not over a button".

The open pack's definitions set no function subsort, so by function only button 7 is
enabled in each of its categories. The `sims-game` test that switched between two
subcategories by pressing them now reselects button 7. It checks that a disabled button's
press errors and keeps the armed item, and it switches through the command path.

**Native tables:** nothing was registered in `native_tables`.
- That registry holds `[x, y]` pairs that static initializers set. These matrices are
  built from the installed content, so they hold one install's values.
- The bit orders are immediates in `0x5070c3`, `0x507152` and `0x5071e5`, not tables.
- Instead, `installed_buy_availability_matrices` compares the port's 448 bytes with
  `SIMS_BINARY`'s (`0x6f2c68..0x6f2e27`) when it is set. The dump was taken with the
  same install, and all 448 bytes match: 271 cells are marked.

A consequence that the port keeps: an item's subsort can match the filter in two
subcategories while the constructor marks only its first column. For example, subsort
`0x11` matches subcategory 0 (`0x01`) and subcategory 6 (`0x90`), but only column 0 is
marked. Button 6 then stays disabled although its list would show the item.

On the installed catalog, the matrices are pinned in
`installed_buy_availability_matrices`.
- In each commercial catalog, rows 4 to 6 are empty except row 6 column 7. That cell is
  the −1 spill of fifth-category definitions that have no function bit.
- By room, the first category disables buttons 4 to 6.
- One commercial catalog's fourth category disables buttons 0 and 4.

## 2. The cutaway hides no walled object while the Door or Window Tool is in hand (S2, `sims-render` half)

`0x4cea33` returns 1 when both of these hold:
- The control panel (`[[0x6f2a58]+0xb0]`) is in Build Mode: `+8` is 0.
- Its tool `+0x68` is 8 or 9. That is the button index `0x4cf12a` stores, and in
  `BuildTool` order 8 is the Door Tool and 9 the Window Tool.

Both object hide tests call it, and skip the walls-down or cutaway hide when it returns 1:
- the tile walk `0x4aea88` calls it at `0x4aeaa8`, before its walls-down and cutaway checks
  (`0x4aeab8..0x4aeaee`);
- the moving pass `0x4aa446` calls it at `0x4aa48d`, after its check.

Either way, a true result reaches the ordinary draw call.

So with either tool in hand, walls down or cut away hide no object that hides with them.
The other draw gates still apply.

In the port, both passes reach one hide test: `Painter::emit_object`
(`crates/sims-render/src/scene/objects.rs`). It now skips the hide when
`camera.focus.door_or_window_tool` is set. The field is new; `Focus` derives `Default`
and `sims-game` builds it only through `Focus::default()`, so `sims-game` compiles
unchanged.

1.91 flushes its lot cache when, in Build Mode, the tool crosses into or out of 8 and 9
(`0x4cf0e6..0x4cf10a`, calling `0x4b0bd1`). The
port's full-lot cache (`LotCache`, `src/cache.rs`) keys on the flag instead. A hit there
skips `emit_object`, and its wall checks ignore the focus with walls down. The
level-one environment cache needs no key: it holds no objects.

**`sims-game` follow-up:** set `self.view.camera.focus.door_or_window_tool` where the
frame sets `focus.tool` (`crates/sims-game/src/game/drawing.rs:307-308`). It should be
true when the controls are in Build Mode and `hud.build_state.tool` is
`Some(BuildTool::Doors)` or `Some(BuildTool::Windows)`. Until then the flag is false,
and the frame draws as before.

## Verification

- Release gates:
  - `cargo fmt --check`.
  - `cargo clippy --release --workspace --all-targets -- -D warnings`.
  - `cargo test --release -p sims-ui -p sims-render`, both with no environment and with
    `SIMS_INSTALL` and `SIMS_BINARY` set.
  - `cargo test --release -p sims-game`.
  - `SIMS_RATCHET=… cargo test --release -p sims-game --test ratchet` with the screenshot
    folder: 28/28 scenes `ok`, `ratchet.txt` untouched.
  - The three workspace rustdoc builds with `-D warnings`.
- `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are unchanged.
- `python3 scripts/check_repository.py --history HEAD` reports 0 violations.

## What would reopen this

- A catalog list entry (`0x4ce31a`) with a sort word that `BuyCatalog` leaves out, or the
  reverse.
- A caller of `0x4cea33` other than `0x4aeaa8` and `0x4aa48d`.
- A ratchet scene that shows a Buy category whose disabled buttons differ from the
  original's.
