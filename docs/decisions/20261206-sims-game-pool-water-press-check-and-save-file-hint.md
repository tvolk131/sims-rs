# The Pool and Water presses run their check, and a refused save format names the save file

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build/{pools_roofs.rs, water.rs, lot_plans.rs, tests.rs}`
  - `crates/sims-game/src/game/build_mode.rs`, `game/tests/{build_bypass.rs, ui_sounds.rs}`
  - `crates/sims-game/src/neighborhood/{save_file_hint.rs (new), mod.rs, opening.rs, lots_and_families.rs, travel_shell.rs}`
  - `crates/sims-game/tests/integration/neighborhood_shell/saves_and_exports.rs`

This closes the press residual of
[the lot's Build planners](20261204-sims-game-wave21-lot-build-planners-and-bypass.md)
("The removal press"), which is one of the press items (11–15) of
[the Build bypass and Pool/Water entry](20261204-sims-vm-build-bypass-pool-water-coop-mask.md).
No format or protocol changes: `Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT`
32 and `PROTOCOL_VERSION` 12. The public API only grows, with
`Lot::pool_drag_refused` and `Lot::water_drag_refused`.

All addresses are Complete Collection 1.91, read statically from
`cache/harness-runtime/sims-image-00400000.bin`.

## 1. The Pool and Water presses

Pool `OnMouseDown` (`0x48effb`) and Water (`0x497774`) call the tool's
validator on a one-tile drag at the press's tile (`0x48ef64` sets the
rectangle):

| Tool, mode | Validator | Refused | Then |
|---|---|---|---|
| Pool dig | `0x48fa7b` (`0x48f15b`) | message, limited `UI_error` (`0x48f175`) | returns, no drag (`0x48f17a`) |
| Pool remove | `0x48fe8b` (`0x48f17f`) | message, no sound | returns, no drag (`0x48f190` → `0x48f28f`) |
| Water paint | `0x498310` (`0x4978d4`) | message, limited `UI_error` (`0x4978ee`) | returns, no drag (`0x4978f3`) |
| Water remove | `0x498127` (`0x4978f8`) | message, no sound | returns, no drag (`0x497909` → `0x497a08`) |

A press that passes starts the drag (`0x48f195..0x48f262`). The drag tool's
press plays only when the tile count `+0x48` is not 0 and the tool is not
removing (`0x48f265..0x48f27f`).

A validator accepts a drag that changes no tile. Removal accepts dry land
once it passes the tile gate and the object test. Dig and paint skip a
tile that is already dug: the count is 0 and the funds test passes. The
port's planners call both kinds of plan invalid. So before this change
the press could not tell them from a refusal. It started a drag on every
removal press and on every press over a dug tile, and the release then
found the plan refused.

**The port.** `pools_roofs::pool_drag` and `water::water_drag` are the
planners' walk. They return `None` when the validator refuses, and a plan
that is not `valid` when it accepts a drag that changes nothing.
`plan_pool` and `plan_water` map `None` to the same empty plan as before,
so every planner result is unchanged. `pool_drag_refused` and
`water_drag_refused` (and the `Lot` methods, with the lot's bypass and
definitions) report the refusal alone. `water_press` in `build_mode.rs`
takes that refusal and the plan's `affordable`, and returns one of four
outcomes:

- `Drag`: drag, with the press sound;
- `Quiet`: drag, silent;
- `Refused`: no drag, limited `UI_error`;
- `Stopped`: no drag, silent.

The checks a press now runs are the port's validator for the press tile:

- the tile gate (bounds and the lock, under the masked bypass);
- for a removal, the object test (Pool: a pool fixture or a swimmer in
  the pool room; Water: any object);
- for a dig or paint on dry land, the planner's ground checks;
- for a dig over a dug tile, the Pool dig's flatness.

## 2. Naming the save file

The stores read only their current format and refuse every other
version. The refusal reaches `NeighborhoodShell` as text, which did not
say which file held the record. `save_file_hint::with_save_file_hint`
appends `(save file: <path>; ... start fresh with --saves <new file>.)`
when the text reads as a refused format or version. The store's own
words stay first and unchanged. It wraps:

- `NeighborhoodShell::open`: the store's open and its read of the stored
  neighborhood record. The launcher prints the error on stderr. A failed
  import from the install's files gets no hint, because a fresh file would
  fail the same way.
- `enter_lot`. The click handler's note and the Save Manager banner show
  the error.
- `resume_active_trip`.

`enter_lot` used to drop the travel inspection's error and decode the lot
as a `Saved` lot. A travel envelope that does not decode then showed up
only as a lot format mismatch on its `TRVL` magic. Now, when the lot's
record starts with `TRVL`, `enter_lot` returns the envelope's own error.
For another envelope version, that error takes the hint. For a corrupt
envelope of the current version, it does not.

The hint is added once, so `enter_lot` resuming a trip does not repeat
it.

The test is on the wording because the error is a `String` by the time
the shell sees it. Every wording the stores use today matches:

- `"{record}: format N, expected M"`;
- `"save format N with world format W, expected ..."`;
- `"unsupported ... format|version ..."`;
- the database's own `"Manual upgrade required. Expected file format
  version ..."`.

A corrupt payload, a stale instance and a missing record do not match.

## Tests

- `sims-vm` `build::tests::the_press_check_tells_a_refused_drag_from_one_that_changes_nothing`.
  It covers dry removal and a dig or paint over a dug tile (accepted,
  plan invalid), the edge, a locked tile with and without the bypass, and
  the removal object tests on a dry tile.
- `sims-game` `build_bypass::a_pool_or_water_press_its_check_refuses_starts_no_drag`
  (open pack, Pool and Water):
  - a removal pressed on clear land beside the pool drags and plans;
  - over a locked dug tile, the removal press is refused in silence, the
    dig press is refused with `UI_error`, and the release changes
    nothing;
  - a dig over an open dug tile drags in silence;
  - with `move_objects`, the removal drags, commits, and undoes and
    redoes.

  It fails before the change, where the removal press starts a drag.
- `build_bypass::the_pool_tool_refuses_a_removal_around_a_pool_fixture`
  (installed) now expects the press to refuse, with no sound, rather than
  a drag whose plan is refused.
- `neighborhood::save_file_hint::tests`: the formatted message, every
  store wording, and the errors that stay as they are.
- `neighborhood_shell::saves_and_exports::a_lot_saved_in_another_format_names_the_save_file_on_entry`
  (installed). A saved lot with an older layout header refuses
  `enter_lot`, and the error names the `--saves` file.
- `neighborhood_shell::saves_and_exports::a_travel_envelope_that_does_not_decode_refuses_entry_in_its_own_words`
  (installed). Envelope version 0 refuses with its own words and the hint.
  A corrupt envelope of the current version refuses as corrupt, with no
  hint. Before the change, both read as a lot format mismatch.

## Residuals

- The port's validators still differ from 1.91 as the earlier ADR lists:
  - the dig and paint object whitelist (item 5);
  - Water flatness (item 7);
  - the dig's object test over a dug tile.

  The press inherits these.
- 1.91 shows the validator's message at a refused press (`0x4863ba`). The
  port shows no Build message there, as before.
- The hint matches wording. A store message that drops "format",
  "version", "unsupported" and ", expected" would lose the hint. The unit
  test lists the wordings it relies on.

## What would reopen this

- A live trace in which the Pool or Water press starts a drag that its
  validator refused.
- A typed store error that carries the format refusal, which the shell
  could then match instead of the wording.
