# sims-sim 1.91 parity verification

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/{rooms.rs, speed.rs, load.rs, neighbors.rs, head.rs}`
  - `crates/sims-sim/src/world/construction.rs`
  - `crates/sims-sim/tests/integration/{rooms.rs, world.rs}`

This pass checks the claims that `crates/sims-sim/src/` marked
**unverified** against the Complete Collection 1.91 code, at
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). Each item
ends in one of three states:

- **Verified:** the code is read and the port matches it. The doc comment
  now gives the addresses.
- **Fixed:** the port did not match. The port now matches, with a synthetic
  test.
- **Kept:** the claim is still open. The reason is given.

One behaviour changes: `World::selected` now walks the person vector rather
than the registration list. The two orders differ only when two people are
marked selected, which no recording does. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. `crates/sims-game/tests/ratchet.txt` is
unchanged, and every strict recording hash is unchanged.

## Summary

| Item | Address | Status |
| --- | --- | --- |
| Daylight factor | `0x46740f`, `[0x6f015c]` | **Verified**: always 1.0 |
| Split-tile room | `0x433bc5` | **Verified**, test added |
| Pause guard `[0x6f2a58]+0x7c` | `0x46d813` | **Verified**: the travel picture |
| Global 25, free will, global 29 at load | `0x46cfb3` | **Verified** |
| Arry arrays 4, 6, 7 | `0x478599` | **Verified**: generic reader |
| Ground grid repair | `0x443cb3` | **Verified** |
| Family 0 and pre-v9 records at selection | `0x428041`, `0x410af6` | **Verified** |
| Selected Sim order | `0x4456e4` | **Fixed** |
| Reload step 4 record synthesis | `0x424d40..0x424e82`, `0x4257a5` | **Verified** |
| Trig precision (`head.rs`) | `0x636de4`, `0x637154` | **Kept**, reworded |
| Lot statistics, global 22 (`load.rs`) | `0x416085`, `0x444cb9` | **Kept**: not ported |
| Curve text that is not well formed (`motives.rs`) | `0x461423`, `0x46137b` | **Kept** |
| Unkept presentation state (`animator.rs`) | — | **Kept** |
| `World::empty` at startup (`construction.rs`) | — | **Kept** |
| Motive 11 name (`speed.rs`) | `0x45edc5` | **Kept** |

## Verified

**Daylight factor (`rooms.rs`, `World`'s `daylight`).**
- 0x46740f picks 0.5, 0 or 1 by period, then multiplies by the float at
  0x6f015c (`fmul` at 0x46742f).
- That float is field +0xc of a static object at 0x6f0150. Its C runtime
  static constructor (0x4b4565 → 0x4b457c) stores 1.0 there with
  `fld1; fstp [eax+0xc]`, and it never keeps the object's address.
- No other instruction writes +0xc. The others that name the object's
  first fields only read them: +4 at 0x4b4ca4, +0 at 0x4b4caa and
  0x4b4cb3, and the multiply. The one write by address, at 0x4e5fb6, is
  to +0x38 (0x6f0188), which the same constructor also sets.
- So the factor is the constant 1.0, and leaving it out changes no bit.

**Split-tile room (`rooms.rs`, `World::room_at`).**
- Coordinates:
  - The caller (0x4426f5) passes the object's +0xf4 and its level +0x110.
  - 0x433bc5's first tile byte is `[+0xf8] >> 4`. 0x434238 stores that
    same value as the object's first tile byte (+0xfc), which is
    `World::tile`'s first coordinate. So the port's `position[0]` is the
    original's +0xf8.
- Bounds: both tile bytes must be `1 <= n < size - 1`, or the result is
  0xfffb. The map is `map[first][second]` (0x435b25).
- On `NO_ROOM` the rule reads the cell's segments (0x4795c5):
  - Segment 0x10 steps -1 on both axes when `fx + fy < 16`, and +1 on both
    otherwise.
  - Segment 0x20 steps (-1, +1) when `fx < fy`, and (+1, -1) otherwise, so
    a tie takes the second.
- The neighbour in the first coordinate is tried first, if it is in
  bounds. The neighbour in the second coordinate is tried only when the
  first gives no room and is itself in bounds.
- The port matched already. The test
  `an_object_on_a_split_tile_takes_a_neighbours_room` writes the room map
  by hand and checks every branch: both slopes, the tie, the fallback and
  both bounds stops.

**Pause guard (`speed.rs`, `World::pause`).**
- 0x46d813 refuses while `[[0x6f2a58]+0x7c] != 0` or while global 17 is
  already set. Otherwise it sets global 17 and posts interface event 0xc2
  (`0x40760d`).
- The field points to the full-screen travel picture
  (`cWinPictureSplashDialog`). Every writer of +0x7c on the interface
  object:
  - its constructor clears it (0x4eebcc);
  - 0x4fc40c stores the picture it opens there (0x4fc4e9). Its callers,
    0x441799, 0x442147 and others, load `ecx` from `[0x6f2a58]`;
  - 0x4fc3ca clears it as the picture closes (0x4fc3e2). Its callers are
    Generic Sims Call 3 (0x44fb47) and 0x4fc40c itself, when a picture is
    already up.
- A scan found 72 `[reg+0x7c]` stores. Apart from those three, none
  runs in the interface's methods or goes through a base loaded from
  `[0x6f2a58]`. The one near such a load, 0x4a91c3, writes through
  `esi`, an object with fields up to +0x4f8, while the interface is in
  `eax`.
- So the field is not a modal counter. It is presentation, and the host
  owns it (`sims_game`'s travel splash).
- **For the host:** `sims_game` swallows presses and most panel commands
  while the splash is up, so the pause hotkey never reaches
  `Lot::pause()` then. Focus loss still can: `Game::set_paused_for_focus`
  calls `Lot::pause()` with no check of the splash. In 1.91 focus loss
  asks the panel to pause (0x4f7655 → 0x4cee4a), and the panel applies it
  through the guarded 0x46d813 (0x4ce5b8). So losing focus during the
  splash may pause where the original refuses. The check belongs on the
  host path that applies the pause, a `sims-game` follow-up outside this
  pass's scope.

**Global 25, free will and global 29 at load (`load.rs`,
`Context::COMPLETE_COLLECTION`).**
- The SIMI reader (0x46cfb3, for version 0x12 and later) keeps global 25
  across the read of the saved words (0x46cff4, 0x46d00c). Global 15
  becomes `[[0x6e48bc]+0x64]`, sign-extended (0x46d010).
- The lot load makes a new simulator before that read:
  - 0x413ccc builds the house (0x4142ac);
  - its setup (0x415c65) constructs a simulator (0x415cc0 → 0x46cdc6);
  - 0x46ceb9 (0x415d00) zeroes its globals.
- So on a first load global 25 is 0. The one setter of global 25 by number
  is an interface command (0x4f97dc), which
  sets or clears its mask 0x2 by the command's value (0x4f97e9,
  0x4f97f0) on an open lot. It sits behind jump-table entry
  0x4fa98c.
- Global 30 is the free-will option, the byte at 0x6c2980 (0x46d24c). It
  is 1 in the program's data. Its setter (0x432220) also writes global 30
  on a running lot, and the options record's reader passes the saved byte
  to that setter (0x4e66eb to 0x4e6704).
- So `free_will = 1` is right for the default options only. With free
  will saved off, the original's reader already has 0 at 0x46d24c, while
  the port loads with 1 and `sims_game` then calls `Lot::set_free_will`
  after the load (`opening.rs`). Whether anything runs between the two
  that reads global 30 is an open host parity question, outside this
  scope.
- Global 29 comes from 0x473544, which always returns 30. The port's
  constant is right.
- Not settled here: whether a trip makes a new simulator too. If it does,
  global 25 would be 0 after every trip. Today
  `sims_vm::travel::game::HeldGame` carries it across, after
  `20261130-scenario3-house69-pet-parity.md`. That question belongs to
  `sims-vm`.

**Arry arrays 4, 6, 7 (`load.rs`, `World::read_arrays`).**
- 0x478599 reads them through the generic reader 0x431005, whole, into
  the lot's +0x18, +0x1c and +0x20 (0x4785d2, 0x47888e, 0x4788a1). Array 4
  is read for every version, after array 0; arrays 6 and 7 from version
  0x11 (0x47887d).
- That is the same reader and path as arrays 0 and 8, which captures
  compared. A failed read ends the step.

**Ground grid repair (`load.rs`, `World::repair_grid`).**
- 0x443cb3 walks level 1 only: its loop runs from 1 while below 2.
  Within the level it goes column by column, over cells below the scene's
  size (+0x10).
- It reads each cell with 0x432500 (`grid[first][second]`, the port's
  layout).
- It looks the ID up in the registry's table. There is no object for an
  ID of 0 or less, one past the table, or a freed slot.
- It compares the object's tile bytes +0xfc to +0xfe with (column, row,
  1). On a mismatch it clears the cell at once with 0x4327d9.
- No cleared cell is read again, so clearing at the end gives the same
  grid. The log lines are not kept.

**Family 0 and pre-version-9 records (`load.rs`, `World::select_family`).**
- 0x428041's second argument is a family to move in:
  - four callers pass -1 (0x4273e7, 0x4278d9, 0x428844, 0x4e2fb3);
  - the interface's 0x4f1ae9 passes its own;
  - only a positive ID moves a family in (0x4280b3) and charges for the
    lot (0x4282ba). Neither branch is ported.
- For house 0, or a house with no family, the family is the record with
  ID 0 (0x42827c). Then:
  - global 9 takes that ID and global 10 the house (0x42830d, 0x42831c);
  - the funds are 0 for ID 0, else the record's +0x118 (0x428328).
- Routine 43's history restore (0x410af6) needs the record's +0x14c byte,
  a non-zero ID, and that ID in global 9:
  - the constructor clears the byte (0x4100d2);
  - the FAMI reader sets it only for a record of version 9 or later read
    without error (0x410618 to 0x410647).
- So family 0 and older records have no history, which is `None` in the
  port.
- Not modelled: 0x410af6 also needs the record's +0x128, the lot pointer
  it was built with (0x410066), to be non-zero. Several constructor calls
  pass `[[house]]+0x14`. In the neighborhood reload (0x424bde, 0x424cb0)
  it comes through `[ebp-0x34]`, loaded from the house's +0x14 at
  0x424b54. The temporary record an import builds (0x428f9d) gets 0.
  Whether the reload's house value can be 0 is not checked. This belongs
  to `sims-vm`'s routine 43.

**Reload step 4 (`neighbors.rs`, `World::read_neighbors`).**
- 0x424d40 asks 0x43ac3a for registry entries 0, 1, 2 and so on until
  none is left.
- It skips a definition whose OBJD type is not one of the five recorded
  kinds, or that a record links to (record +8).
- For each other definition, 0x4257a5 with slot -1 takes the last empty
  slot (0x425821 to 0x42584b), or appends one (0x425851). The record is
  built with its slot's place plus one (0x4237a1).
- The port matches. The registry's order was already compared with a
  capture (`neighbors::registry`).

## Fixed

**Selected Sim order (`world/construction.rs`, `World::selected`).**
- 0x4456e4 walks the lot's person vector (+0x84) and returns the first
  person whose +0x114 has mask 0x2 set (0x44572a). Set To Next walks the same vector
  (0x44efbd).
- RegisterObject appends each person to it (0x4436b8..0x4436d9), so the
  vector is `World::people`. The port walked `World::order`, where
  `sims_vm`'s factory puts a new object at the head.
- With one person read with the lot and one made since, both marked, the
  port picked the new one and the original the old one. It now walks
  `people`.
- `the_selected_sim_is_the_first_marked_person` now sets the two orders
  apart.

## Kept

- **`head.rs`: arc tangent, sine and cosine.**
  - The original runs `FPATAN`, `FSIN` and `FCOS`, and the C runtime's
    `sin` and `cos` are 0x636de4 and 0x637154. These keep a 64-bit
    significand.
  - The port uses double-precision libm. The results are not always
    stored at once: the arc tangent at 0x5906e9 is divided (0x5906f7)
    before any float store. So bit equality is not proven for every
    input, and this stays an open approximation.
  - The doc comment now says this. The approximation is `sims-core`'s
    (`Ext::atan2`, `Ext::cos`, `Ext::sin`), outside this scope.
- **`load.rs`: lot statistics (`World::update_statistics`).**
  - Global 22 and two family-record flags, which 0x416085 and 0x444cb9
    also write, are not ported.
  - Porting them would change the strict recordings' lot value, so it
    needs its own pass with a capture where the values differ from the
    saved ones.
- **`motives.rs`: `Curve::parse` on text that is not well formed.**
  - Every shipped curve is well formed, and the old prototype compared the
    parse with 0x461423 and 0x46137b run alone.
  - Malformed text reaches neither the port nor the game, so the claim is
    left open.
- **`animator.rs`: no simulation read depends on unkept presentation
  state.** This is a claim about the whole program. No single address
  settles it. It stays open until a recording shows a difference.
- **`world/construction.rs`: `World::empty`.**
  - The game's state before any house loads has a clock and two indicator
    objects.
  - Every load replaces this state before a tick runs. A comparison needs
    a capture at startup, which no harness takes yet.
- **`speed.rs`: which motive is motive 11 (+0x7b8).** This is a naming
  question with no effect on behaviour.

## How it was checked

- `cargo test --release -p sims-sim -p sims-vm -p sims-game`, with captures
  unset and with `SIMS_INSTALL` and the Scenario 1–4, 3B, UD2 and UI oracle
  captures set, on this change and on its base, main at `a8ed158e6`
  (#685). Unset: 2327 passed here, 2326 on the base. Set: 2326 passed and
  1 failed here, 2325 and the same 1 on the base. The difference is the
  new test, and every strict recording hash is unchanged.
- The one failure,
  `goth::buy_hand_tool::buy_mode_hand_tool_guards_depreciation_undo_redo_and_followups`
  (`!lot_p1b.buy_redo().unwrap()`), fails the same way on the base, and
  already did on `7636d917a` (#684). It is not this change's, and it
  sits in `sims-game`, outside this scope.
- `SIMS_RATCHET`: 28/28, with a table identical to the base's.
  `ratchet.txt` is untouched.

What would reopen this:
- a recording where two people are marked selected and the original picks
  by registration order;
- a trace where `[0x6f015c]` is not 1.0;
- an object on a split tile whose room differs from the rule above.
