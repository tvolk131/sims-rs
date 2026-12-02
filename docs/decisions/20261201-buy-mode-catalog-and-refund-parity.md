# Buy Mode catalog, sell refunds and placement feedback parity

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/{buy.rs, boot.rs, lib.rs}`
  - `crates/sims-ui/src/buy.rs`, `crates/sims-ui/tests/integration/{buy.rs, invariants.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs, game/{buy_mode.rs, commands.rs, coop_shell.rs, mod.rs, opening.rs, pointer.rs, tests.rs}}`
  - `crates/sims-game/tests/integration/goth.rs`, `crates/sims-vm/tests/integration/coop.rs`
- **Supersedes:** the funds checks on Sell Undo and Buy Redo in
  `20261121-buy-mode-move-and-sell.md` (its "Buy (`kind 0`)" and "Sell
  (`kind 3`)" bullets). Everything else in that entry stands.

Public API changes:

- `sims_vm::SellRefund` (new): `Full`, `Scaled`, `Nothing`, with `refund` and `shown`;
- `sims_vm::Interpreter::{build_list, sell_refund_mode, sell_refund, buy_cycle_slot}`;
- `sims_vm::boot::Lot::{build_list, sell_refund, buy_cycle_slot}`;
- `sims_ui::buy::{BuyPageMemory, BuyState::pages, BuyState::clear_page_memory, BuyState::buy_button_toggles_sort}`;
- `sims_game::Game::cycle_held_slot`;
- `sims_game::hud::{BUY_MONEYBACK, OBJECT_PLACE}`.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. `BuyState` and
`BuyCursor` are not serialized. `crates/sims-game/tests/ratchet.txt` is
unchanged.

## Decision 1: selling a build object refunds 80 %, nothing, or the whole value

`0x485870` builds seven lists from every catalog master whose room word
(`+0x4e`) is 0, one per build type (`+0x8a`, 1 to 7). Pickup (`0x487ae6`)
looks the held object's catalog master (`0x45728d`) up in them and sets two
flags on the tool:

| Build list | `[tool+0x77]` scale | `[tool+0x78]` refund |
|---|---|---|
| 1, 2, 3, 5, 6 | 1 | 1 |
| 4 | 1 | 0 |
| 7, or none | 0 | 1 |

The lookup helper (`0x48692b`) returns `[list+0xc] + index`, and every list's
base is -20000, so membership is never mistaken for absence.

Selling (`0x487e71..0x487eac`) reads the resale value (`0x43219a`) and:

- refunds 0 when `+0x78` is clear;
- refunds `ftol(value * 0.8f + 0.5f)` when `+0x77` is set (`0x667cc8` is
  `0x3f4ccccd`, `0x666578` is 0.5, `0x636128` truncates);
- refunds the value otherwise.

The Undo record keeps the unscaled value (`0x487e85`). Undo charges it back
and Redo refunds it, so selling a scaled object and undoing it costs the
household the difference. The sale sound follows the scaled refund
(`0x487eb8`).

The sell prompt (`0x50cd55..0x50cd6f`) shows `ftol(value * factor + 0.5f)`
with the factor `0x4cf90b` sets: 0, 0.8 or 1.0. For a fully refunded object
with a negative value, that is one closer to zero than what selling pays. The
port shows the same (`SellRefund::shown`). The prompt picks the sell wording
when that number is not 0 (`0x50ce27`), so a negative refund reads as a sale,
not as a disposal.

`BuyCursor::budget_category` now follows the catalog master's build type
(`0x487b09`), not the held tile's own definition. The two differ only for a
tile of a group whose master has a different `+0x8a`.

`resale_value` now reads the value the way the statistics already do
(`daily::value`). It is 0 for an object whose definition is grouped (word 10)
but which is not a multi-tile part (`0x4321c8`). It used to fall back to the
object's own `data[41]`.

## Decision 2: Undo and Redo never test the funds

Undo of a Sell (`0x48bd45`) and Redo of a Buy (`0x48be6b`) move money
through `0x48bdbd`. That only adds to or subtracts from the tool's running
total. The affordability test `0x4929b8` is not called anywhere in Undo or
Redo (`0x48bd21`, `0x48bdfe`, `0x4932fa`). So the household can go below zero.

The 2026-11-21 entry added funds checks there as a guard. They are removed,
and the Goth test that asserted the refusal now asserts the overdraft.

## Decision 3: placement and pickup feedback

- On release (`0x4864d0`), when there is no placement error (`0x6e4acc == 0`)
  and the tool holds a new catalog object outside the build lists (tool state
  2, `0x487a4a`), `UI_object_place` plays before the commit
  (`0x48652b..0x486548`).
- After a commit whose running total is not 0, `UI_buy_moneyback` plays at
  most every 400 ms on its own timer (`0x4867c2..0x4867dc`, `0x492aa3`).
- A refused pickup (CanPickUp, `0x435315`, `0x43532e`, `0x43542b`) only shows
  its reason through `0x4863ba(code, -1)`, which plays nothing. The port used
  to play `UI_error`, in Buy Mode, in Build Mode and in co-op previews. It is
  now silent. A co-op pickup preview now runs the same CanPickUp test
  (`Lot::can_pick_up`, which only reads the world) before it shows anything;
  it used to preview any non-person object. With a session attached that
  test runs without the `move_objects` cheat, as the lockstep interpreter
  does (and as `Lot::can_delete` already did).
- Entering the house view with an item armed that the household cannot
  afford creates no preview and leaves the item armed, silently
  (`0x486fb6..0x486fc6` jumps to the exit). The port used to play `UI_error`
  and disarm it.

## Decision 4: `/` and `?` move the held object to the next surface slot

The key handler `0x486b9e` maps `,` and `<` to turn -1, `.` and `>` to
turn +1, and `/` and `?` to `0x486bd7`. That handler:

1. Reads the held object's container and slot (`0x43265e`).
2. Does nothing unless the container has at least two container slots: its
   records (`+0x130`, 0x24 bytes each) minus the tile chain record.
3. Takes the held object off (`0x486c43`).
4. Tries the slots after its own in order, wrapping, until one takes it
   (`0x486c72`).
5. Puts it there with the cursor (`0x486c95`).

The original loops for ever when no slot takes the object. After the take-off
its own slot always does, so the port's search stops after one round, back
at that slot.

The container and slot come from the held object itself (`0x43265e`,
`capture`), not from the cursor. A hidden object (the pointer left the lot)
is in no container, so the key does nothing. Unless the object is in the
chosen slot after the put and its placement callbacks (read back with
`capture`), and on any fault, the port restores the world and the cursor
rather than let the general placement fall back to another spot.

`Lot::buy_cycle_slot` is refused while a co-op session is attached. No co-op
command carries the key, and a Buy cursor kept from before the attach must
not change the shared world outside lockstep.

## Decision 5: catalog strip

All of these were verified against the disassembly.

- **By-function listing.** Residential by-function lists only items whose
  room word is not 0. The fill loop (`0x5077bb..0x5079b2`) tests
  `0x4cb905` at `0x5078a3` before the function test. The earlier test cited
  `0x50765c`, which is the slot-release loop, and asserted the opposite.
- **Commercial subcategory 7.** It lists only items with that function bit
  (`0x4cb91d` at `0x5078f4`). The "function word is 0" fallback belongs to
  the residential subsort (`0x4cb93b`).
- **Re-selecting a subcategory.** Selecting the current subcategory does
  nothing (`0x4cf4c4`, `0x4cf547`, `0x4cf6aa` return before saving the page
  or notifying `0x4cef9b(7, -1)`; the button handler then only refreshes the
  button states, `0x507086`). The HUD swallows that press, so an armed item
  stays armed; any other subcategory still disarms it as before.
- **Page memory.**
  - The controller remembers a page for each category and subcategory: 64
    entries at `[ui+0xec]`, indexed `category * 8 + subcategory`, shared by
    sorts and zones.
  - Paging (`0x4cf83f`) saves the page being left.
  - A subcategory change saves the old page and loads the new one
    (`0x4cf3da`, `0x4cf47a`).
  - A category press lands on that category's subcategory-0 page
    (`0x5064fb..0x5065b1`).
  - Back shows page 0 without saving.
  - Entering Buy Mode keeps the memory (`0x4cebfc`).
  - It is zeroed when the controller is built, which is a new lot
    (`Hud::forget`), and by `0x4cfe1c`. That function is called from F2
    (`0x4d17db`) and from the Buy button in Buy Mode (`0x53a4eb`).
- **F2 on a collapsed panel.** It expands (`0x4cfc75(0, 0)`) and then toggles
  the sort (`0x4d179a..0x4d17e5`).
- **Buy button in Buy Mode.**
  - It expands a collapsed panel first (`0x53a49e..0x53a4ae`; `+0x1a0 == 1`
    is collapsed, as the Build button's toggle at `0x53a44a` shows).
  - It toggles the sort only for catalog modes 0 to 2: residential and
    Downtown (`0x53a4c2..0x53a4e0`). On Vacation, Old Town, Studio Town and
    Magic Town lots it skips the toggle, but still clears the page memory.
- **Lots missing from the zoning table.** They get the residential catalog:
  `0x42b9e3` reads 0, `0x40747c` is false, and entry falls through at
  `0x4cebf4`. The port used to treat lots 58 to 68 without zoning as
  community lots.

## Residuals (not changed)

- **Tooltips.** The price tooltip after a paid commit (`0x4863ba(0x1a,
  price)`) and the placement-error tooltips (STR# `0x89`: codes `0x15`
  funds, `0x25`/`0x26`/`0x27` CanPickUp) are not drawn. Only their sounds, or
  the lack of them, are matched.
- **Event `0x91` after placement.** A commit whose held object's master is
  build type 6 calls `0x40760d(0x91, 0)` (`0x4867e8..0x4867ff`). The slot
  keys end the same way when `[0x6e57d0]` is set. **Unverified** what it
  drives (probably a tutorial step); not ported.
- **Catalog membership.** The build lists hold only catalog entries. The port
  treats every object's catalog master as one. A master missing from the
  catalog would refund in full in the original and may be scaled here.
  **Unverified** that any such object can be picked up.
- **Wall demolition.** Demolishing a wall that holds objects sells them
  through `buy_pick_up`/`buy_sell` (`build.rs`, Track B). It now gets the
  scaled refund too. **Unverified** that the original refunds those the same
  way.
- **`move_objects`.** The original lets the cheat pick up and delete
  everything (`0x4352fa`, `0x435440`). The port still applies its stricter
  person/emergency guards, as before.
- **Co-op.**
  - Commit sounds stay presentational (`UI_object_move_place` when the
    command is sent). The sale sound likewise plays when the Sell command is
    sent, from the refund the local world predicts, before lockstep applies
    it.
  - Placements still send `container: None`.
  - The slot keys do nothing on a co-op preview.
- **Backspace.** It still sells like Delete. Not re-verified in this pass.
- **F8 shop.** Its price text bypasses the currency formatter. The shop is a
  port addition with no original to match.
- **Unaffordable valid release.** The original plays `UI_object_place` and
  then sets error `0x15` with its tooltip. The port's cursor is not valid
  when unaffordable, so it plays `UI_error` as before.
- **Paging past the last page.** Keyboard paging (`x`) past the last page
  saves the current page before the layout clamps it back. **Unverified**
  whether the original bounds-checks that key.
- **Mode pairs.** Each original catalog mode keeps its own
  category/subcategory pair (`+0xa8/+0xac` to `+0xd8/+0xdc`); the port keeps
  one. A category press always lands on the category's subcategory-0 page,
  so the shown pages match.
