# sims-vm reports Buy Mode's pickup and delete refusal codes, asks slots last first, and puts indicators into record 2 as 1.91 does

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/buy/rules.rs`: new `pick_up_check` and
    `delete_check`; `can_pick_up` and `can_delete` now wrap them
  - `crates/sims-vm/src/buy/types.rs`: new `BuyRefusal`, re-exported
    from `buy.rs` and `lib.rs`
  - `crates/sims-vm/src/boot/buy_mode.rs`: new `Lot::pick_up_check` and
    `Lot::delete_check`; `can_pick_up` and `can_delete` wrap them
  - `crates/sims-vm/src/placement/stars.rs`: `head_slot`, `put_in_head`,
    the `mark_selected` and `head_slot_flag` docs
  - `crates/sims-vm/src/selection.rs`: `move_indicators` puts the first
    indicator through `put_in_head`
  - tests: `buy/tests.rs`, `tests/interpreter/find_location.rs` and
    `selection.rs`
- **Closes:**
  - item 12 of `docs/legacy-mining-audit.md`: the refusal codes
    `0x25`/`0x26`/`0x27`, the order slots are asked in, and the
    placement bypass flag at `0x6e4ad4`
  - the `Unsupported` fault that #736 left in `head_slot` for a person
    whose definition has container slots of its own

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. No crate outside `sims-vm` changes, and the
`bool` signatures `sims-game` calls are kept.

## Pickup: `cTSObject::CanPickUp` (`0x4352e8`, vtable `+0x68`)

1. It clears the error global `0x6e4acc` and the collision global
   `0x6e4ad0` (`0x4352ec`, `0x4352f3`).
2. If the bypass flag at `0x6e4ad4` is set, it returns true
   (`0x4352fa`, `0x435306`). Nothing else is asked: no flag, no use, no
   child and no tile.
3. If data word 43 (`+0xa0`) has bit `0x02` clear, it sets code `0x25`
   and refuses.
4. If data word 62 (`+0xc6`, signed) is above 0, or data word 8
   (`+0x5a`) has bit `0x20` set, it sets code `0x26` and refuses.
5. It walks the slot records (0x24 bytes from `+0x130`) from the last
   down to record 1. Record 0 is never asked. Each occupant (`+0x10`,
   looked up in the registry, `id > 0`) gets its own virtual `+0x68`, and
   the first refusal ends the check. The child cleared the global and set
   its own code, so that code stands.
6. If the cached tile (`+0xfc`, `+0xfd`) is on the lot and its
   ground-level flags have bit `0x20` set, it sets code `0x27` and
   refuses.

The multi-tile wrapper (`0x422fc9`) asks each part, starting at the lead
(`+0x190`) and following `+0x18c`, and stops at the first refusal. The
Hand Tool reads the global after a refused pickup (`0x4861d1` →
`0x4862c2`) and passes it to the refusal message (`0x4863ba`, called at
`0x4862ce`). A refused sell (`0x487e3d` → `0x487eda` → `0x492a72`) shows
a message of its own, without the code.

The port's check already asked the same things, in the same order except
for the children, which it walked forward from slot 1. It changes in
three ways:

- **The code.** `pick_up_check` returns
  `Result<Result<(), BuyRefusal>, Fault>`: the outer error is a port
  fault (a missing definition or a malformed lot array), the inner one
  the refusal. `BuyRefusal::code` gives the value 1.91 leaves in
  `0x6e4acc`. `can_pick_up` maps the inner result to a `bool` and passes
  a fault through.
- **The order.** Slots are now asked from the last down to slot 1
  (`0x43535b..0x4353d9`), and the new API returns the first refusal in
  that order. On a valid lot this only changes which refusal is reported
  when two children would refuse: the code 1.91's Hand Tool would show.
  The port's interface still asks the `bool` methods, so nothing it shows
  changes yet. On a lot where one child faults and another
  refuses, the order also decides whether the fault or the refusal comes
  out. The `visited` set only skips repeated checks of a group already
  asked, and ends a containment cycle, which 1.91 never builds.
- **The bypass.** A part passes as soon as the flag is set. The port used
  to walk its children anyway and refuse on the port guard below. That
  could only differ with the flag set, and the flag starts off.

### The port's guard, kept

Before 1.91's checks, the port refuses persons, indicators, the tile and
wall cursors, the come-and-see object, and controllers (definition word 9
of 7, or word 42 nonzero). It refuses them even when the flag is set, and
reports `BuyRefusal::Uncoded` (code 0).

1.91 has no such test. The person class (vtable `0x667378`, set at
`0x45941e`) uses the base `0x4352e8` and `0x435440` itself. Its Hand Tool
never offers these objects, though, and the port's API can be called on
any ID. So the guard stays, as a port API guard.

## Delete: `cTSObject::CanDelete` (`0x435440`, vtable `+0x70`)

1. If the bypass flag is set, it returns true at once (`0x435440`,
   `0x43544c`).
2. Otherwise it asks `0x4352e8`, and refuses if that refuses. The pickup
   code stands.
3. It refuses if data word 43 has bit `0x08` clear.
4. It refuses if any record from the last down to record 1 holds a
   registered object (`0x40743b`).

Steps 3 and 4 set no code, so the global keeps the 0 that step 2 left.
The port reports both as `BuyRefusal::Uncoded`. The multi-tile wrapper
(`0x423122`) asks each part.

`delete_check` follows the same structure, with one kept divergence.
With the bypass flag set, the port passes the pickup and delete-flag
checks but **still refuses a part whose slots 1 and up are occupied**.
1.91 would let it be sold.

The port's sell (`buy_sell`) records no children for Undo: it clears
`origin.children` on the grounds that `can_delete` saw empty slots.
Letting a loaded surface be sold would need that record and Undo to
carry the children. That is left for a change to the sell path, and it
only matters with the flag set.

## The bypass flag itself

The flag already exists as `Interpreter::move_objects` and
`Lot::move_objects`. It defaults to false, and the lockstep interpreter
never sets it (`coop.is_none()` in `Lot`). It is not saved and not on the
wire, so it was not renamed.

1.91 sets it from one typed text command (`0x4f89c7`). During the
simulation it is saved, cleared and restored around each tick
(saved at `0x4b2b5b..0x4b2b60`, cleared at `0x4b2b73`, restored at
`0x4b30a5`). That is why the placement search
(`placement/find.rs`) already reads it as 0.

## Head slots: record 2 by its fixed place

Every path that puts a marker into a person's head reads record 2 at a
fixed offset, `records + (1 + 1) * 0x24`. It does not look up "slot 1"
through the definition's container entries:

| Path | Record 2 | Null record | Flag 2 | Skip on clear flag | Put |
| --- | --- | --- | --- | --- | --- |
| selection | `0x446772` | `0x44676c` | `0x446790` | `0x4467a1` → `0x4468c3` | `0x44681b` |
| date on select | `0x446a4a` | `0x446a44` | `0x446a6e` | `0x446a7f` → `0x446bae` | `0x446af9` |
| date refresh | `0x4473f6` | `0x4473f0` | `0x447414` | `0x447425` → `0x44752a` | `0x44748d` |
| arrival | `0x44766d` | `0x447667` | `0x44768b` | `0x44769c` → `0x4477be` | `0x447716` |
| date on arrival | `0x4478d6` | `0x4478d0` | `0x4478fa` | `0x44790b` → `0x447a2d` | `0x447985` |

On each path the border check (`0x422632`) comes first. Then:

- With two records or fewer, the record pointer is null and the flag
  read faults.
- With flag 2 clear, the path skips the release (`0x4481eb`), the put
  (virtual `+0x58` with slot 1, which is record 2 again) and the drawing.

So a person whose definition has container slots of its own does not
fail in 1.91. Its record 2 is either the person's own first record, which
has no flag, or its second container record, flagged as that SLOT entry
says. Both are already what `head_slot_flag` computes.

The port now matches:

- `head_slot` returns record 2's occupant without asking about container
  slots.
- `put_in_head` asks `head_slot_flag` after the border check, and returns
  without changing anything when the flag is clear.
- An object with no record 2 still fails loudly, naming the null-record
  addresses.

The selection path in `selection.rs` (`move_indicators`) already asked
the flag, but it asked even on the border tiles, which 1.91 skips first
(`0x446731`). With no record 2 it carried on silently where 1.91 faults
(`0x44676c`). It now goes through `put_in_head` too, so all five paths
share one implementation.

The `find_location` test that pinned the old `Unsupported` fault
(`what_the_selected_sim_coming_onto_the_lot_does_not_port_fails_loudly`)
now pins the null-record fault instead. A new test,
`the_selected_sims_record_two_takes_the_marker_only_with_flag_two`, covers
0, 1, 2 and 3 container slots of the person's own.

## Tests

All tests are install-free and synthetic.

- `buy::tests::permissions`:
  - The codes `0x25`, `0x26` and `0x27`, plus 0. Data words 43, 62 and
    8, and the ground-level tile flag. A negative use count passes.
  - Last-slot-first order: two refusing children report the last slot's
    refusal, and slot 0's occupant is never asked. A child's refusal comes
    before the parent's tile.
  - The delete refusals: a pickable but undeletable object, and an
    occupied surface.
  - The bypass flag: off by default; when set, pickup passes at once
    while delete still refuses occupied slots.
- `find_location`: the arrival path with container slots of the person's
  own, a clear flag keeping what record 2 held, and a person with no
  record 2.
- `selection`:
  `the_date_indicator_goes_onto_a_date_only_when_its_record_2_has_flag_2`.
  Under the old code, its one-container-slot case faulted.

## Verification

- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-vm`, with and
  without `--document-private-items`
- `cargo test --release -p sims-vm --no-fail-fast`, run with no
  `SIMS_*` variables and again with the install, the ud2 bound and all
  five Scenario captures. Every strict pin is bit-exact.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations
