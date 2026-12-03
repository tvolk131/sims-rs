# sims-vm classifies what the object tool holds as 1.91 does; the Hand Tool's pointer bits are pinned

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/buy/tool.rs` (new):
    - `ToolClass` (`EMPTY`, `armed`, `with_word_96`, `picked_up`,
      `sell_refund`), `CatalogSource` and `PointerBits`;
    - the module documents `0x485870`, `0x4878f3`, `0x487ae6`,
      `0x487191` and `0x487241`.
  - `crates/sims-vm/src/buy/rules.rs`: new `Interpreter::buy_start_from`,
    `arm_class`, `pick_up_class` and `build_list_of`.
    - `buy_start` now calls `buy_start_from` with `CatalogSource::Buy`.
    - `sell_refund_mode` now goes through `ToolClass::picked_up`; its
      results are unchanged.
  - `crates/sims-vm/src/boot/buy_mode.rs`: new `Lot::buy_start_from`;
    `Lot::buy_start` calls it with `CatalogSource::Buy`.
  - `crates/sims-vm/src/lib.rs`: re-exports the three new types.
  - New tests in `crates/sims-vm/src/buy/tests.rs` (`tool_classes`).
- **Closes:** items 14 ("build-tool classification") and 15 ("Hand-tool
  hover flags") of `docs/legacy-mining-audit.md`, as far as `sims-vm`
  goes. Wiring them up in `sims-game` is listed under Caller hooks.

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. Every existing caller keeps
its behaviour: `buy_start` arms from the Buy catalog exactly as before.

## Context

Buy and Build Mode place catalog objects with one tool (`cMoveTool`,
vtable `0x667cd0`). Whenever it arms an object (`0x4878f3`, virtual
`+0x30`) or picks one up (`0x487ae6`), it classifies the object. The
class sets:

- its mode (`+0x34`);
- whether the object is a new purchase (`+0x75`);
- whether to arm another after putting it down (`+0x76`);
- how a sale refunds it (`+0x77`, `+0x78`);
- two flags for build types 1/2 (`+0x28`) and 4 (`+0xad`).

The port had the refund part (`SellRefund`, `sell_refund_mode`) and the
budget category. It had no class. It derived the repeat flag from word 96
alone.

The audit's legacy notes (`object_catalog/move_tool.rs`) and its two
rules were re-read from the disassembly. Item 14's rule is "mode = group
+ 3; flags; door/window special; stairs subtype; door/window camera
offsets `0x487241`; first registered master wins `0x43ae0a`". Item 15's is
"`0x486d95`: clear `&0xe` on the old object, set `(f & 0x1e) | (0x11 or
1)` on the new one".

## 1. Build-tool classification

### The build lists (`0x485780` → `0x485870`)

The constructor fills seven GUID lists once. It walks every registered
definition (`0x43ab85`, `0x43ac3a`), not only masters. A definition goes
into list `type − 1` when its room word `+0x4e` is 0 and its build type
`+0x8a` is 1 to 7 (`0x4858b5`..`0x485966`). The lists sit at
`0x6e57a8`, `0x6e5790`, `0x6e5778`, `0x6e5760`, `0x6e5748`, `0x6e5730`
and `0x6e5718`. List `n`'s indices start at `−20000 + 2000·n`
(`0x48563d`..`0x485756`). Pickup asks whether a GUID is in a list
(`0x48692b`). Arming asks which GUID sits at an index (`0x487ab6`: the
index minus the list's first, within the list's length; the end of the
range is not checked). The existing `Interpreter::build_list` uses the
same test on an object's master, and the new `build_list_of` uses it on
a GUID's definition.

### Arming (`0x4878f3`)

The deactivate first (virtual `+0x60`, `0x487191`) clears the held
definition `+0x44`. So the "definition changed" test at `0x487a65` always
passes for a definition in hand. The index then decides:

| Index | Mode | `+0x75` | `+0x76` | `+0x77` | `+0x78` | `+0x28` | `+0xad` |
|---|---|---|---|---|---|---|---|
| −1 | 1 | 0 | 0 | 0 | 1 | 0 | 0 |
| list 0 (type 1) | 3 | 1 | 1 | 1 | 1 | 1 | 0 |
| list 1 (type 2) | 4 | 1 | 1 | 1 | 1 | 1 | 0 |
| list 2 (type 3) | 5 | 1 | 1 | 1 | 1 | 0 | 0 |
| list 3 (type 4) | 6 | 1 | 1 | 1 | 0 | 0 | 1 |
| lists 4–6 (types 5–7) | 7–9 | 1 | 1 | 1 | 1 | 0 | 0 |
| a Buy catalog row (`0x43ac3a`) | 2 | 1 | 0 | 0 | 1 | 0 | 0 |
| nothing found | 1 | 0 | 0 | 0 | 1 | 0 | 0 |

For a definition in hand, word 96 (`+0xc0`) equal to 1 sets `+0x76`
when the tutorial global 26 (simulator `+0x44`) is 0
(`0x487a71`..`0x487a8d`). For a definition in hand, the budget
category `+0x24` is 7 for a nonzero build type and 6 otherwise. With
nothing in hand (−1, or nothing found), the held definition is already
null after the deactivate. The jump at `0x487a68` then skips the store,
so the previous category stays.

### Pickup (`0x487ae6`)

Pickup classifies the master (`0x45728d`) by list membership, with
`+0x75` and `+0x76` always 0:

| List | Mode | `+0x77` | `+0x78` | `+0x28` | `+0xad` | Sale |
|---|---|---|---|---|---|---|
| types 1, 2 | 3, 4 | 1 | 1 | 1 | 0 | 80 % |
| types 3, 5, 6 | 5, 7, 8 | 1 | 1 | 0 | 0 | 80 % |
| type 4 | 6 | 1 | 0 | 0 | 1 | nothing |
| type 7 | 9 | 0 | 1 | 0 | 0 | full |
| none | 1 | 0 | 1 | 0 | 0 | full |

This is the mapping `sell_refund_mode` already had.

### The repeat flag

After a new purchase (`+0x75`) is put down, the tool arms another of the
same when `+0x76` or Shift is set and the household can still pay
(`0x486806`..`0x48684c`). An object armed from a build list therefore
always repeats. Before this change, `BuyCursor::keep_buying` held only the
word-96 rule. That was right for the Buy catalog but wrong for every
build list object whose word 96 is not 1.

### The master rule (`0x43ae0a`): already ported

`0x43ae0a` returns the definition itself when its group word (`+0x14`)
is 0. Otherwise it walks the whole registry in registration order
(`0x43ac3a`) and returns the first definition that:

- is from the same file (`0x5c18e3` compares the definitions' first
  dword);
- has the same group;
- is a master (`0x43adf7`: group nonzero and word 11 equal to −1).

`Program::master_definition` (`group_master`, over the file's
`definition_order`) is that rule. The other callers already cite it:
`sims-content`'s `master_of`, and `sims-ui`'s thumbnails and icons.
Nothing changes here.

### Door and window offsets (`0x487241`): not ported

On a view change (virtual `+0x3c`, called through `0x4cee3d`), with an
object in hand in mode 3 or 4, `0x487241` sets the held sprite's screen
offset (`+0x50`/`+0x54`). It takes the globals `0x6e57c0`..`0x6e57cc`,
shifts them right by 2, 1 or 0 for zoom 1, 2 or 3 (`0x4a6736`), and
negates them by quarter turns of the view's rotation (`0x4a679f`) against
a direction word of the held wall part (`0x487323`..`0x48734e`). Every
other mode clears the offset. The `cmp eax, 5` at `0x487271` sets flags
that nothing reads. This is screen drawing, which `sims-vm` does not
model. It belongs with the interface's held-object drawing.

### Decision

- `ToolClass` holds the seven fields. `ToolClass::armed` and
  `ToolClass::picked_up` are the two tables above, and
  `ToolClass::with_word_96` is the word-96 rule.
- `Interpreter::arm_class(world, guid, source)` classifies a catalog
  object armed from a `CatalogSource`:
  - With `Build`, the GUID's list comes from its definition
    (`build_list_of`).
  - With `Buy`, or with a GUID in no list, it is a catalog row. Given an
    index outside every list, 1.91 would hold nothing. A caller that
    names a GUID always has a definition.
- `Interpreter::buy_start_from` and `Lot::buy_start_from` take the
  source and set `keep_buying` from `arm_class`.
  - `buy_start` keeps its signature and calls them with `Buy`, so every
    existing caller, the co-op wire and every test behave as before.
- `pick_up_class` gives a picked-up object's class.
  `sell_refund_mode` now derives from it, with the same results.

## 2. Hand-tool pointer bits (`0x486d95`)

`0x486d95(id, drag)`:

1. When `id` is not the tool's pointed object (`+0x4c`), it looks up the
   old object (`0x492947`). If there is one, it writes `flags & 0xe`
   through `0x4320da`, which clears bits 0 and 4.
2. It stores `id` in `+0x4c`.
3. It looks up the new object. If there is one, it writes
   `(flags & 0x1e) | (drag ? 0x10 : 0) | 1`.

Both reads use `+0x114` of the object looked up.

Five of the six callers pass 0:

- `0x485b15`, and `0x485b08` when reached through `0x485b00` (the
  pointer moving with nothing in hand);
- `0x485cbd` (the object in hand while over the house);
- `0x4865ff`, `0x4870b9` and `0x48716c` (put down, cleared).

`0x485b08` passes 1 when reached from `0x485ae7`, the door/window drag.
That path runs when Control is held (VK `0x11`, `0x485a43`; the Shift
read at `0x485a3f` is thrown away) in mode 3 or 4 with `+0x77` set, so
`+0x79` is set (`0x485a7c`). There `id` is the object on the wall cell
that `0x4a68a5` finds, or 0 when there is none. So bit 4 marks the wall
object a door or window would be dragged onto. The pointer moving
normally sets bit 0 only.

`0x4320da(bits)` masks `bits` to 5 bits. It writes them over bits 0–4 of
`+0x114` and keeps the rest of the word. It writes nothing, and starts
no moving, when bits 0–4 already match. When it does write, `0x434101`
first climbs to the outermost holder and marks that moving. Where it
writes:

- For an object of a multi-tile group (definition `+0x14` nonzero), it
  writes to every part, from the lead (`+0x190`, or the object itself
  when that is null, `0x432135`..`0x432141`) along `+0x18c`. The
  exception is a type with a dynamic multi-tile update function
  (callback 8, `0x42344e`), where it writes only to the tile itself.
- Every part gets all five bits computed from the pointed tile's flags.
  A part whose bits 1–3 differ from the pointed tile's takes the pointed
  tile's (`0x432145`..`0x432169`). Only the pointed tile keeps its own
  bits 1–3.

Bit 0 is the pointed light. Bit 1 is the selected person
(`sims_sim::Object::selected`). Neither mask changes the pointed tile's
bit 1, so a hover never changes the selection.

### What is already ported, outside `sims-vm`

- `sims-game`'s `Game::pointed` and `FrameHighlights` (`pointer/hover.rs`,
  `highlights.rs`) keep the pointed object's bit 0 and its moving start.
- `sims-render`'s `Highlights::point` / `multi_tile_group` apply the
  group and dynamic-type rule.

They model bit 0, the only bit the pointer moving normally changes. They
do not model bit 4, the door/window drag mark, because the drag (`+0x79`)
is not ported. `sims-vm` keeps no `+0x114` word, and `orders.rs` says so.

### Decision

`PointerBits` gives:

- the five bits of a flags word (`of`);
- the leave and reach values (`left`, `reached`);
- the write of `0x4320da` (`store`, which returns `None` when nothing
  changes).

The tests run every one of the 32 values. Nothing in the simulation reads
these bits, so no state, save format or protocol changes.

## Caller hooks (not changed here)

- **`sims-game` Build Mode.** An object chosen from the Build catalog
  should start through `Lot::buy_start_from(guid, level, direction,
  CatalogSource::Build)`. That covers both its first arming
  (`game/buy_mode.rs`, `hover_buy`) and the re-arm after a commit
  (`buy_mode.rs`, the `keep_buying` branch). A Buy catalog object keeps
  `buy_start`. Until then, doors, windows and the other build list
  objects stop repeating after one placement unless Shift is held or
  their word 96 is 1.
- **The co-op wire.** `coop/buy_build.rs` calls `buy_start` (Buy). A
  Build-armed co-op purchase would need the source on the wire, which
  would mean a `PROTOCOL_VERSION` change and is left alone.
- **`sims-game`'s hover doc** (`pointer/hover.rs`) says a shift-pick
  (`0x485a8b`) sets flag `0x10`. The flag is right, but the key is
  Control, not Shift. The bit is set only during the door/window drag
  (modes 3 and 4 with `+0x77`, `0x485a43`..`0x485a7c`), and only on the
  wall object `0x4a68a5` finds, not on the pointed object. Correcting
  that doc is for its track.

## Verification

- New install-free tests (`buy/tests.rs`, `tool_classes`):
  - `arming_sets_the_originals_fields`
  - `word_96_repeats_outside_the_tutorial`
  - `pickup_sets_the_originals_fields`
  - `pointer_bits_are_the_originals_masks`
  - `arming_classifies_by_the_definitions_lists`, on synthetic
    definitions
- `cargo test --release -p sims-vm` passes with `SIMS_*` unset, and
  again with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the five scenario
  captures set.
- `Saved::FORMAT` is 18 and `PROTOCOL_VERSION` is 12, both unchanged.

## Residuals

- **`0x487241`'s offsets** wait for the interface's held-object drawing.
- **`+0x79`, the door/window drag**, is not ported, along with its bit 4
  mark. It runs with Control held in modes 3 and 4
  (`0x485a43`..`0x485a7f`, `0x486d0d`..`0x486d2e`).
- **An index outside every list** arms nothing in 1.91 (mode 1). The
  port takes GUIDs, not indices, so it cannot reach that case.
  - `0x487ab6` bounds an index by the list's length, not by the next
    list's first index. A list longer than 2,000 entries would overlap
    the next one's indices, and the first list to match would win.
- **A GUID registered more than once.** The constructor appends the GUID
  of every qualifying registration, and pickup searches those GUIDs
  (`0x48692b`). `build_list_of`, and the older `build_list`, test only
  the definition the GUID resolves to.
  - If an earlier registration qualifies and the winning one does not
    (or the reverse), 1.91 and the port can disagree on the list.
  - Matching 1.91 needs its registry's duplicate-GUID behaviour checked
    first, and a membership test over every registration.
