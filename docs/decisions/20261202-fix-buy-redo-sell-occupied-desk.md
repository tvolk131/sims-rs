# Redo of a Buy Mode sale with an occupied container

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/buy/commit.rs` (doc only)
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof{.rs, /buy_history.rs}`
  - `crates/sims-game/tests/integration/goth/buy_hand_tool.rs` (the `lot_p1b`
    and `lot5` blocks' Redo Sell expectations)
- **Amends:** `20261121-buy-mode-move-and-sell.md`, whose Sell Redo
  required `can_delete`. `20261202-vm-portal-pick-and-routing-residuals.md`
  (#682) already dropped that check from the code; this entry settles the
  case it left failing.

No behaviour changes. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12. `crates/sims-game/tests/ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

## Context

After #682, `goth::buy_hand_tool::buy_mode_hand_tool_guards_depreciation_undo_redo_and_followups`
failed with `SIMS_INSTALL` set (`buy_hand_tool.rs:888`,
`!lot_p1b.buy_redo().unwrap()`), and, once past that, in its `lot5` block
(`!lot5.buy_redo().unwrap()`, "desk1 sell refused"). Both run the same
scenario:

1. Buy desk 1, desk 2 and a lamp on desk 1. Move the lamp to desk 2.
2. Sell desk 1. Its record holds no occupant: desk 1 is empty.
3. Undo the sale, then Undo the lamp's Move, so the lamp is back on desk 1.
4. Hold a new lamp over desk 2, so Redo of the lamp's Move is refused.
5. Redo the sale of desk 1.

The test, added with the Hand Tool (#337), expected step 5 to be refused by
`CanDelete`, which fails for a container with an occupied slot. #682 took
that check out of `buy_redo_purchase`, citing `0x48be3c` → `0x48c0ea`, and
did not run this install-gated test.

## What 1.91 does

Redo of a Buy Mode record is `0x48bdfe`. For a sale (kind 3,
`0x48be20`):

- It redoes the record's own occupant records (`0x48be25..0x48be37`), the
  ones the sale made at `0x48bb79`. Here there are none.
- It calls `0x48c0ea` on the record's object. That asks only that the
  record placed the object (byte `+0x20`) and that the object is still
  registered (`0x48c17c`). It then calls the object's virtual function
  `+0x6c` with 1 (`0x48c112`), `UserPickup` (`0x435751`, group
  `0x422ff5`), sets the entry's detached byte (`0x48c13c`) and returns
  true.
- `0x435751` runs `USER_PICKUP` (function 12, `0x422d46`) on the object
  and on each object in its slots, then takes the object off with its
  virtual function `+0x50` and 1 (`0x435835`). The take-off moves what
  the object holds with it.
- On success it refunds the record's price (`0x48be4b`).

There is no `CanDelete` and no test of the slots. So step 5 succeeds
whatever desk 1 holds: anything in its slots goes off the lot with it,
and the desk's price comes back.

Leaving Buy Mode clears the history. When an object's last history
reference goes (`0x48c2ff`), `0x48c20e` deletes it (`0x44123f`) if it no
longer stands on the lot (`0x432595`). The lamp's Buy and Move records name
it, so the desk and the lamp are both deleted, and the lamp's money is not
returned.

**The refused Move Redo before it.** Redo of a Move is `0x48bfab` on the
record's `after` placement. It picks the object up first (`UserPickup(0)`,
`0x48bfcb`), turns it, then tests the destination (virtual function
`+0x60`, `0x48c02f`). A refusal returns 0 (`0x48c04c`) without putting the
object back. So in 1.91 the lamp is already off the lot, in no container,
when Redo Sell runs, and desk 1 is empty.

## Decision

In this scenario the port's results already match 1.91: Redo Sell succeeds
and refunds the record's price (`buy_redo_purchase`), and both objects are
gone after Live (`buy_purge_detached`). The rules differ elsewhere (see
Residuals). The test's expectation was wrong, so it changes:

- step 5 Redo returns true;
- desk 1 and the lamp are off the lot;
- funds rise by the record's price (the desk refunds in full, so it equals
  the sale's refund);
- after Live, neither object exists.

One assertion is labelled port behaviour: the lamp is still in desk 1's
slot. The port rolls a refused Move Redo back (`boot/buy_mode.rs`, "do NOT
publish the detached intermediate world"), a choice the Hand Tool made
(#337, `20261121-buy-mode-move-and-sell.md`) so that a refused Move Redo
does not itself leave paid furniture off the lot for the purge. (The desk's
later sale and the purge still delete the lamp here.) In 1.91 the lamp is
detached by then, as above.

The `lot5` block ran the same steps to reach a Buy Redo with too little
money: with the desk's Sell Redo refused, the expensive item's Redo
overdrew the household. Its Sell Redo now succeeds and refunds the desk,
so the item's Redo charges its price from that and stays above zero. That
Buy Redo tests no funds (`0x48be6b` → `0x48bdbd`) moves to a synthetic
test, `a_buy_redo_charges_its_price_with_no_test_of_the_funds`, which
undoes a Buy, lowers the funds below its price and redoes it.

A synthetic test,
`redoing_a_sale_takes_an_unrecorded_occupant_off_with_its_container`
(`sims-vm`), pins the Sell rule without an install, on an occupied desk
built directly (in 1.91 the Goth sequence leaves desk 1 empty). The empty desk passes `can_delete` (data word 43
`0x0a`), and the lamp in its slot makes it fail. Redo still succeeds: both
run `USER_PICKUP` and go off the lot, the lamp stays in the desk's slot,
and the price comes back. The code before #682 refuses it.

## Residuals

Not changed here, for `sims-vm`:

- **Refused Move Redo.** 1.91 leaves the object picked up (above); the port
  restores it. Porting it means the paid lamp in this scenario is lost,
  as in 1.91, and moves several Hand Tool tests. That is a product choice,
  not taken in this fix.
- **History purge rules.** 1.91 counts references per object (`0x48c2ff`),
  counts Move records too, reads no detached marker and tests the lot's
  real bounds (`0x432595`). Deleting an object also deletes what its slots
  still hold (`0x441196` → `0x44123f`). The port's `buy_purge_detached`
  skips Move records and tests the 64-tile array's bounds. The two agree
  here; a regression would be an off-lot object only a Move names.
- **Sell Redo preconditions.** 1.91's Redo (`0x48bdfe`) replays the
  record's occupants first (`0x48be25..0x48be37`), then `0x48c0ea` accepts
  an object that is registered but already off the lot and leaves the
  record's placed byte set. The port requires the object on the lot before
  it replays the occupants, and clears `placed`. The refund matches: the record keeps the unscaled
  value (`0x487e85`) and Redo refunds it (`0x48be4b`).

## Verification

- `cargo test --release -p sims-vm -p sims-game`, with captures unset and
  with `SIMS_INSTALL` and the Scenario 1–4, 3B, UD2 and UI oracle captures
  set: 0 failures.
- `SIMS_RATCHET` 28/28, table identical to main's. `ratchet.txt`
  untouched.
