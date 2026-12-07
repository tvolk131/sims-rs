# Terrain Undo/Redo read no lock, Build history tests no funds, and the Options help labels click

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build/{history.rs, land_commit.rs, land_diffs.rs, tests.rs}`
  - `crates/sims-game/src/hud/{pointer.rs, tests.rs}`
  - `crates/sims-game/src/game/tests/ui_sounds.rs`

This closes two residuals of
[the Pool and Water history entry](20261206-pool-water-history-reads-no-lock-and-pre848-store-test.md)
(#856): Terrain Undo/Redo and the history fund refusals. It also closes
the Options help labels that
[the help trigger entry](20261206-neighborhood-bar-press-capture-and-help-trigger-clicks.md)
(#860) left unchecked.

`Saved::FORMAT`, `SNAPSHOT_FORMAT` and `PROTOCOL_VERSION` are unchanged.
There are no public API changes.

All addresses are Complete Collection 1.91, read statically from
`cache/harness-runtime/sims-image-00400000.bin`. Class names come from the
image's run-time type information.

## 1. Terrain Undo/Redo read no lock

**1.91.** `TerrainUndoable` (vtable `0x6680f0`) has Undo `0x492217` and
Redo `0x492241`. Both call `0x4920f5`, which walks every tile of the lot
and swaps two things with the entry's copy:

- the tile's four heights (`[0x6e552c]+0x14`);
- its grass (`[0x6e552c]+0x1c`).

Each changed tile is marked for redraw (`0x49205a`), and then `0x85` is
sent. There is no validator. The lock bit and the placement bypass
(`0x6e4ad4`) are never read.

**Before.** The port's Terrain history re-checked every vertex the entry
moves through `terrain_changes_allowed` with the interpreter's bypass. As
a result:

- a raise made under the bypass beside a locked tile did not undo or
  redo once the bypass was off;
- a tile locked after an ordinary edit held that edit's history the same
  way.

**Now.** Terrain history passes `history_land_checks().bypass`, the same
lifted lock that Pool and Water history use (#856). The other checks
stay. They are the port's own, as for Pool and Water:

- the diff match;
- the road, pool, water, wall and floor tests on the vertex's tiles;
- the object guard.

Grass-only entries already read no lock (`is_grass_tile_editable`).

## 2. Build history tests no funds

**1.91.** Every Build undoable moves its cost through the owning tool:
`0x4929e7` adds and `0x4929f1` subtracts. The undoable then spends the
total (`0x4929fb` → `0x46d91c`). That spend has no refusal; it
returns early only when the budget mode word is 1. These are the handlers:

| Undoable | Undo | Redo |
| --- | --- | --- |
| `WallUndoable` | `0x493e5f` | `0x49409a` |
| `FloorUndoable` | `0x4881e6` | `0x488230` |
| `WallpaperUndoable` | `0x493547` | `0x49359c` |
| `TerrainUndoable` | `0x492217` | `0x492241` |
| `cPoolUndoable` | `0x48f2a7` | `0x48f36c` |
| `cWaterUndoable` | `0x497a4b` | `0x497ae2` |

None of them calls the tools' affordability test (`0x4929b8`). Its only
callers are the tool commits: `0x484ff0`, `0x488e56`, `0x488fee`,
`0x48fa56`, `0x491f14`, `0x493824`, `0x495e74` and `0x498102`. None of
them reads the funds either (`0x46d8c9`).

The `UndoManager`'s Undo (`0x4932fa`) and Redo (`0x493338`) do not test
the funds. Nor does the panel's command that calls them (`0x4cf2e0`,
`0x4cf317`).

Buy history was already ported this way: `buy_undo_purchase` and
`buy_redo_purchase` charge with no test.

**Before.** `build_undo_entry` and `build_redo_entry` refused an entry
whose replay costs more than the household has. Wall Undo also refused
when the walls' cost plus the demolished portals' prices was more than
the household had.

**Now.** Neither function tests the funds. A Redo that charges, or an
Undo that takes back a refund, goes through and may take the household
below zero, as `spend` already allows. The other refusals are unchanged:

- the diff match;
- the guards;
- a build-over portal that cannot go back.

**Staged whole.** With the funds test gone, a replay that writes and then
stops part way is easier to reach. Examples:

- a Wall Undo whose first build-over portal goes back and whose next one
  refuses;
- a fault in the spend after the cells are written.

`Lot` already throws its copy of the world away on a refusal or a fault.
Now `build_undo_entry` and `build_redo_entry` do the same for every kind
(`staged_replay`), so direct callers get it too. Before, only Terrain,
Pool and Water staged their own replay. The entry is changed only when
the replay goes through.

## 3. The Options help labels click

**1.91.** The setting names that open the Options panel's help balloon
are built at `0x514578` (Graphics toggles), `0x514867` (detail rows),
`0x515067` (Sound rows), `0x5155c3` (Play toggles) and `0x515b88` (Reset
Tutorial). Each one:

- is allocated at `0x194` bytes and built by `0x5e3844`, the `cTSWinBtn`
  constructor (vtable `0x673e38`), which sets sound mask 9 (`0x5e38a9`)
  and enables the button (`+0x168 = 1`);
- is given no picture (`+0x19c` with 0), the toggle type (`+0xf8 = 2`),
  a font (`0x5e418b`) and its help record (`+0xac`).

The panel never writes the mask (`+0x150`) or the enabled byte (`+0x168`)
of a label, and it never sets a label's sound names. So the press runs
`0x5e4478` and clicks (`0x5e44a8`, `UI_click`). The panel's answer then
(`0x516719..0x51679a`) does one of three things:

- the label of the open balloon closes it (`0x516732` → `0x50fb7f`, which
  whooshes);
- another label swaps the balloon in place (`0x50fa95` returns at
  `0x50fab1`), which is silent;
- with no balloon open, the label opens it (`0x50fa95`, which whooshes).

The Reset Tutorial button (`0x515954`) also carries a help record. It was
already a button in the port and already clicked.

**Before.** `button_sound` gave a `Kind::Text` item carrying
`Command::OptionsHelp` no sound. The balloon still whooshed.

**Now.** `button_sound` clicks for `Command::OptionsHelp`, as it does for
`Command::Help`. `Hud::press` plays the click before the command, so the
order is click then whoosh, or the click alone for a swap. A balloon
reopened while it is still fading out gets the click alone too: the
fade turns round and no whoosh plays (`balloon_whoosh`, unchanged).

**Stale labels.** A label laid out before one of these changes is no
longer on screen:

- the strip collapsed (`F10`);
- the mode changed;
- another tab opened.

`Hud::press` drops such a press before its click, as it already did for
the live help triggers and the inventory items. It neither clicks nor
opens a balloon. A label counts only while all three hold:

- the mode is Options;
- the strip is expanded;
- the label's own tab is open.

Each label's tab comes from the subpanel that builds it.

## Tests

- `sims-vm` `build::tests::terrain_undo_and_redo_read_no_lock_or_bypass`:
  - A raise made under the bypass at a corner of the locked tile undoes
    and redoes with the bypass off and on. The heights come back exactly.
  - An ordinary raise undoes and redoes over a vertex tile locked since,
    with another lock elsewhere on the lot.
  - A chair on the vertex's tile still refuses it, with or without the
    bypass.

  It fails before the change, at the first Undo with the bypass off.
- `sims-vm` `build::tests::build_undo_and_redo_never_test_the_funds`:
  - With no money, these go through: a Terrain Redo, a Pool removal's
    Undo, a Water Redo, a Floor Redo, a Wall Redo, a Wall demolition's
    Undo and a Wallpaper Redo.
  - Each leaves the funds at exactly the cost below zero.

  It fails before the change, at the Terrain Redo. With only the Wall
  Undo's own portal-price test put back, it fails at the demolition's
  Undo.
- `sims-vm` `build::tests::a_replay_that_faults_part_way_leaves_the_world_as_it_was`:
  - Floor, Wall and Wallpaper Undo and Redo fault in the spend, with the
    lot's globals cut short.
  - Each leaves the world's arrays, the funds and the entry as they
    were.

  It fails without `staged_replay`, at the Floor Undo.
- `sims-game` `game::tests::ui_sounds::options_help_labels_click_and_then_open_or_close_the_balloon`:
  - Every help label on the Graphics, Sound and Play tabs clicks and then
    whooshes when it opens its balloon.
  - Pressed again, the same label clicks and whooshes as it closes the
    balloon.
  - The release plays nothing.
  - A second label pressed while a balloon is open only clicks, and its
    balloon is the one shown.
- `sims-game` `game::tests::ui_sounds::a_stale_options_help_label_is_silent`:
  - A Graphics label pressed after one of these is silent and opens no
    balloon: the strip collapsed, the Sound tab opened, or Live Mode set.
  - Drawn again on its own tab, the label clicks and whooshes once more.

  It fails without the guard, at the collapsed strip.
- `sims-game` `hud::tests::help_triggers_and_inventory_items_click_and_the_sliders_are_silent`
  adds two cases: an Options help label clicks, and a text item with no
  command plays nothing.

The first and last `sims-game` tests fail without the `button_sound`
change.

## Residuals

- **The Grass tool keeps no history in 1.91.** `cGrassTool` (`0x667b54`)
  never calls `0x490864`, the only maker of a `TerrainUndoable`
  ([signal parity](20261201-signal-parity-0x87-0x106-0x85.md)). The port
  still files a grass-only Terrain entry that Undo and Redo replay.
  Removing it would change what players can undo, so it is left for a
  decision of its own.
- **1.91 swaps the whole terrain snapshot.** The port replays only the
  cells its entry changed, with its diff match and guards. It keeps them
  for the same reason as Pool and Water (#856): they stop history from
  overwriting edits made since.

- **The Options panel's other controls take a stale press.** Its tabs,
  checkboxes, radios and actions have no stale check yet in `Hud::press`.
  This was so before this change, and this change does not touch it.

## What would reopen this

- A live trace in which a Terrain Undo or Redo is refused over a locked
  tile.
- A live trace in which any Build Undo or Redo is refused, or greyed out,
  for want of funds.
- A live trace in which an Options help label is silent on its press.
