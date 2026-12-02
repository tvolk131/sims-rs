# VM parity residuals from #634 and #637

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/{build.rs, buy.rs}`
  - `crates/sims-vm/src/primitives/{ui_effect.rs, generic.rs, generic/outfit_editor.rs}`
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof.rs`
  - `crates/sims-vm/tests/interpreter/{neighbors.rs, outfit_editor.rs, services.rs, ui_effect.rs}`
- **Amends:** the "Wall demolition" residual of
  `20261201-buy-mode-catalog-and-refund-parity.md`, and the routine 24/29/30/31
  portrait residual and the Review round 2 P2/P3 residuals of
  `20261201-vm-primitives-make-char-ui-generic-parity.md`.

There are no public API changes. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. `crates/sims-game/tests/ratchet.txt` is
unchanged. Every strict recording, Scenario 1–4 and 3B hash, `wire_golden`
and the 28 ratchet scenes stay bit-exact.

All addresses are Complete Collection 1.91.

## Decision 1: a wall demolition sells its portals for 80 %, in the wall's cost

`#634` left open whether objects a wall demolition takes away get the Buy
tool's build-list refund. They do not.

- The range `#634` named (`0x4950ee..0x495322`) is the demolition's
  block check, not the sale. The sale is `0x496f84`, found through the
  callers of the value function `0x43219a`.
- `0x496f84` is called from the demolish branch at `0x4960dc`. It walks
  the tile's objects and keeps the type 8 portals whose edge nibble (`+0x64`)
  matches the segment's direction.
- For each one it computes `ftol(value * 0.8f + 0.5f)` (`0x49707a..0x497099`:
  `0x43219a`, `fmul [0x6681ec]` = 0.8, `fadd [0x666578]` = 0.5, `ftol`
  `0x636128`). It applies no build-list test, so the `+0x77`/`+0x78` flags
  that the Buy tool's sale reads (`0x487e71..0x487eac`) play no part.
- It adds the refund to the caller's accumulator. `0x4960e9..0x4960f1`
  then folds it into the segment's cost (`[ebp-0x1c]`), and `0x49622d` adds
  that to the tool's cost tracker (`0x4929e7`). No separate funds change
  happens.
- Its Undo record is `0x48ba19(id, kind 3, price 0, [esi+0xe044])` at
  `0x4970c5`, so the record keeps price 0, unlike the Buy tool's raw value
  (`0x487e85`). The object is then deleted through its vtable `+0x50(1)`.

**In the port.** `build_commit_wall` sells each removed portal through the
new `Interpreter::wall_sell` (crate-private). It shares the pick-up/delete
path with `buy_sell` (`Sale::BuyTool` / `Sale::WallTool`), but refunds
`SellRefund::Scaled` whatever the build list and hands the refund back
instead of spending it. It also records price 0. The wall's `net_cost`
subtracts the refund and is spent once on the architecture budget, and
`BuildHistory::Wall` keeps that `net_cost`.

Before this change the portal got the Buy tool's build-list refund on its
own budget line, and Undo charged its full raw value back. Undo and Redo of a
demolition therefore did not balance. Now Undo reverses `net_cost` (refund
included) and charges nothing for the object, and Redo matches the
demolish exactly.

**Assumed:** the record's budget word `[esi+0xe044]` is the architecture
slot the wall tool's cost already goes to. The port books the folded cost
there. A capture of a demolition that books the refund on another budget
line, or whose refund depends on the build list, would reopen this.

Undo and Redo of a wall stage the portal records with the world. A portal
that refuses partway leaves every record as it was, so a later retry puts
back or sells every portal the wall's cost pays for. Before this, a refused
Redo left an earlier portal marked sold: the retry skipped it, kept it on
the lot and still refunded it through the wall's cost. Test:
`a_refused_wall_redo_leaves_every_portal_record_as_it_was`.

**Test.** `a_wall_demolition_sells_its_window_for_80_percent_in_the_walls_cost`
(install-gated, Goth `House05`) demolishes the wall holding window 72. It
checks funds and the architecture line against `net_cost - refund`, then
that Undo restores both exactly with the window back and Redo matches. Before
the fix, funds came out at 2502 instead of 2542.

## Decision 2: the #637 Generic and UI Effect residuals

- **UI Effect trials and character names.** Each tile's trial now runs
  against its own copy of `character_names`, carried in the trial alongside
  the world and cells. `same_outcome` compares the copies too. Only the kept
  run's names are written back to the live cell, so a discarded trial that
  ran Make New Character leaves no name behind. Test:
  `ui_effect_keeps_only_the_kept_runs_character_names`. On the old code a
  room-only callback left `{288: "Bella"}` behind.
- **UI Effect fault location.** When every tile faults the same way, the
  fault is passed on whole (`TileFault::pass_on`, `Trap::within`). It names
  the callback's tree and node and making a person (`0x4e9652`), not the
  opcode 34 caller, and keeps its own kind: a script's explicit error stays
  a script's error, so a pie-menu check does not mistake it for something
  unported. The placement search's faults are passed on the same way. The
  existing every-tile test asserts the place and the kind.
- **Routine 33 order.** The native routine checks the record (`0x450fa1`),
  then looks up the family (`0x450fc2` → `0x425d69`) and takes the false
  branch when it is missing (`0x450fd3`). Only then does it leave and join
  (`0x42601e`, `0x425f66`). The port now answers false for a missing family
  before checking the held family, so a world without family 0 while global 9
  is 0 answers false and changes nothing.
- **Routine 13 re-entry.** The check before the broadcast now skips a person
  in the outer broadcast's `letting_go` set, as the nested broadcast does. A
  Cancel callback that calls routine 13 again for the same object
  therefore succeeds. Test:
  `generic_call_13_skips_a_running_person_an_outer_call_is_letting_go_of`.
- **Routine 13 NaN.** The after-the-broadcast check compares the running
  action field by field, with `attenuation` compared by bits, so a NaN
  attenuation no longer looks changed.
- **Outfit editor with no wardrobe.** Routines 16, 24, 29, 30 and 31 fail
  loudly, before the editor's load, when the texture list is empty and the
  native-ordered wardrobe did not load. Without this check they would build
  empty lists the original never sees. Test:
  `the_outfit_editor_fails_loudly_without_a_wardrobe_to_list`.
- **Portraits on routines 24, 29, 30 and 31.**
  - 30 (`0x45062e`) and 31 (`0x4504ff`) call `0x45810c(1)` →
    `0x4eb0eb` → `0x4e895e`. That drops the type's portrait and marks it
    dirty, as routine 16 already did.
  - 24 (`0x45016c..0x45018a`) and 29 (`0x4503a1..0x4503bf`) instead call
    `0x4572af` (the type GUID, `[ecx+0x60]+0x1c`), then `0x4e90c9` and
    `0x4eb0cc` → `0x4e897e`. That drops the portrait and clears the dirty
    mark.
  - `0x4eb0cc` and `0x4eb0eb` share the same person-table lookup
    (`0x4e9753`, `0x4e8c0d`), so both are gated on `in_portrait_table`.
    That finds a registered person type even when a later non-person
    definition shadows its GUID. Routine 16 now uses it too.
  - Tests: `generic_calls_30_and_31_reset_the_portrait` and
    `generic_calls_24_and_29_drop_the_portrait_and_clear_its_dirty_mark`.

No recorded run's hash moved with these portrait changes: the strict
recordings, Scenarios 1–4 and 3B, `wire_golden`, `coop_soak` and the 28
ratchet scenes all pass unchanged.

## Residuals

- **Build-over-door removal.** `0x496f84` has a second caller, `0x496050`.
  Drawing a wall over an existing segment of type 3, 5, 6, 0xf, 0x16 or 0x17
  sells the doors on it for 80 % the same way. The port's wall planner does
  not remove portals when building over a wall, so this path is not ported.
- **Segment refund rounding.** The demolish commit (`0x4961f3`) computes the
  wall's own refund as `ftol(cost - price * 0.8)` with no `+0.5`. The
  preview (`0x4938c9`) uses `ftol(-0.5 - v * 0.8)`. Stock wall prices are
  multiples of 5, where the two agree, so the port's rounding is unchanged.
- **`BMP_` deletion.** Routines 24 and 29 also delete `BMP_` 2002 to 2007
  from a writable person file (`0x4e90c9`). The port does not model it, so
  `saved_portraits` and the persisted-bitmap set are not cleared there.
- **Control panel redraw.** Routines 16, 24, 29, 30 and 31 mark the control
  panel for redrawing (`[0x6f2a58]+0xb0`, `0x4ceceb(0x20000000)`). That is
  presentation and is not emitted as a UI effect.
- **One portal per segment.** `0x496f84` returns right after its first
  take-off (`0x4970ee` → `0x49710c`), so the binary sells at most one
  matching portal per demolished segment, the first in the tile's object
  order. The port's planner removes every portal on the segment. Two
  portals on the same edge of the same tile cannot be placed in normal play.
- **Pick-up before the sale.** The port takes a portal off through the Buy
  tool's pick-up, which runs its `USER_PICKUP` callback before
  `resale_value` reads the value. The native sale reads the value first
  (`0x49707a`) and deletes directly. A callback that changes the value, or
  makes the portal undeletable after the pick-up, diverges. No stock portal
  does either.
- **Portrait setup and character names.** Each UI Effect trial copies
  `character_names`, but the temporary person's factory and the overlap
  probe still run against the live cell. A character made there survives a
  discarded setup. The full fix carries `character_names` in `Cells`
  (`both_ways.rs`, outside this change).
- **Explicit view centre search.** With an explicit view centre the
  placement search runs before the trials. Its faults now keep their place
  too, but no test drives an `ALLOW_OVERLAP` callback fault through that
  path.
- **Verification.** Routines 13, 24, 29, 30 and 31 and the UI Effect name
  handling are verified from the disassembly and synthetic fixtures only.
  No capture was compared against them.
