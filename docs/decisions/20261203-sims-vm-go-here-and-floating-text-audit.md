# sims-vm puts down the floor's marker as 1.91 does, and person word 1's middle kind plays its sound

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/go_here.rs` (new):
    - `Interpreter::place_floor_marker` and `Interpreter::remove_floor_marker`;
    - `FLOOR_MARKER` (`0x7c4`), re-exported from `lib.rs`;
    - the module documents `0x48cbec`'s floor path and what happens to
      the marker after.
  - `crates/sims-vm/src/boot/interactions.rs`: new `Lot::place_floor_marker`
    and `Lot::remove_floor_marker`. `crates/sims-vm/src/boot/types.rs`:
    new `FloorClick`, re-exported from `boot`.
  - `crates/sims-vm/src/pick.rs`: `turn_tile_back` is now `pub(crate)`.
  - `crates/sims-vm/src/tick/ticks.rs`: person word 1 from −20000 up to
    −10000 no longer fails the tick. It plays `sting_char_winner` for the
    person, and then goes to the interface like the other kinds.
    `tick.rs` adds the sound's name constant. The doc of
    `UiEffectEvent::Overhead` now describes all three kinds.
  - Tests:
    - `crates/sims-vm/tests/interpreter/go_here.rs` (new, 9 tests);
    - `tick/passes.rs`: the fault test is replaced by
      `person_word_1_plays_the_sting_for_its_middle_kind`;
    - `tick/play_mode.rs`: two tests used the sting fault to stand for
      "a fault outside the thread". They now use the animator's
      missing contained slot (`0x589fce`) instead.
- **Closes:** items 4 ("Go Here" ground click) and 9 (floating text over
  a person) of `docs/legacy-mining-audit.md`, as far as `sims-vm` goes.
  Hooking them up in `sims-game` and `sims-ui` is listed under Caller
  hooks.

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage.

Every existing caller keeps its behaviour, with one exception. Before,
the sting kind faulted every time; now it plays a sound and shows the
value. No capture or strict pin reaches that kind: had one done so, its
tick would have failed. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12.

## 1. The floor's marker (`0x48cbec`)

`0x48cbec` is the live mode's press handler (the left press on the lot).
It runs these steps:

1. It sets `+0xfc` (marker placed) to 0.
2. It drops the hovered object (`0x48c834` with 0).
3. It picks (the virtual call at `0x48cc23`).
4. Only then does it read the selected person from `0x4456e4` (`+0x100`,
   `0x48cc35`). With none, it returns.
5. It reads the picked ID (`+0x2e`) and stores it in `+0xf8`, and the
   object in `+0xf4` (`0x48cc81`, `0x48cc8d`).

The cursor and age branches are the interface's. Mouse flags `0x300`
take a debug path (`0x48d108`). Menu mode 1 (`+0x3c`) takes the picked
object as a person (`0x48ce46`..`0x48ce66`), and modes 2 and 3 reach the
debug list box (`0x48d1d1`). None of these is ported.

### The floor path (`+0xf4` null, mode 0: `0x48ce9e`..`0x48d021`)

1. `+0xfd` is set, and the marker's definition is looked up by GUID
   `0x7c4` (`0x43ac10`). With none, nothing is made and nothing is
   listed: the handler jumps to `0x48d021`, past the listing at
   `0x48d01c`.
2. `0x440b2d` makes the marker (Init, then its first turn). Its ID goes to
   `+0xf8`. When the ID names no object (the factory made nothing,
   `0x48ceea`..`0x48cef8`), the search and the placing are skipped, and
   the listing at `0x48d013` is handed that ID, which lists nothing. The
   port uses `try_create`, which models the factory's refusals.
3. The press point is turned from the view to the lot (`0x47bc1f` with
   `(-rotation) & 3` and `0x400`), on the viewed level (`0x49295d`).
4. The lot's search runs as the selected person (`0x4347f0`).
   - The record (`0x4347d1`, then `0x48cf3a`..`0x48cf56`) has a start,
     no direction (`+0x10` = −1, a spiral) and no random start.
   - It sets `+0x14` (the start's room only) and clears `+0x15` and
     `+0x16`. So an occupied tile and a tile with ground flag `0x20` are
     both allowed: the record turns off the tests at `0x434afa` and
     `0x434b49`.
   - With no place found (`0x48cf5f`), each coordinate goes to the middle
     of its tile: `(n & ~7) | 8` (`0x48cf63`..`0x48cf74`).
5. On house 99 (simulator `+0x24`, global 10; `0x48cf7f`), `0x48d346`
   reads the lot's grass value (array 6, a signed byte).
   - The tile it reads is the position's `>> 4`, cut to bytes, then
     turned by `0x434f58` with `(-rotation) & 3`. That turn expects a view
     tile, but this tile is already the lot's, so the view's rotation is
     applied twice. This is a 1.91 quirk, and it is kept.
   - A value below 10 (`cmp al, 0xa; jl`) removes the marker at once
     (`0x48d1c9` → `0x44123f`), and the press ends with no menu.
6. The marker's place test runs (virtual `+0x54`, with the position and
   level). A marker that does not fit is removed at once
   (`0x48cfe4`..`0x48cff3`).
7. A marker that fits is put there (virtual `+0x58` with the position,
   the level, 0, 0 and 1), as `in_way` puts an asked-to-move marker.
   `+0xfc` is set. The marker becomes the hovered object, and its pie menu
   is listed for the selected person (`0x48c834` → `0x48d392`). When the
   marker's own listing offers nothing, the objects on its tile are listed
   instead (`0x48d423`..`0x48d489`). `Interpreter::pie_menu` already ports
   that (step 5 of `orders.rs`).

### After the listing

- A listing with nothing in it at all (`0x48d1a9` → `0x492a72`) removes
  the placed marker at once.
- The menu window (`0x48d56c`) does the rest:
  - A pick queues its action through the menu's choice callback
    (`0x48ddcb` → `0x45d20b`; the `0x4431ed` call at `0x48d309` is only
    for the debug modes 2 and 3). The marker stays, whether the action is
    the marker's or, through the tile's listing, another object's.
  - A menu closed with no pick (`0x48d310`) removes the marker by
    `+0xf8`.
  - A press outside the menu (its answer −2, `0x48d0c4`) clears `+0xfc`
    and handles the press from the start. It does **not** remove the
    marker, which stays on the lot. This is a 1.91 quirk, and callers
    keep it.

### What was already ported

- The search (`Interpreter::search`, `placement/find.rs`).
- The place test and put (`fits`, `put`).
- Making and removing objects (`create`, `remove_now`).
- The listing and the pick (`Lot::pie_menu`, `Lot::pick`).
- The marker type's rule in the listing (`orders.rs`, `PET_MARKER`).

`selection.rs` and `boot/` had no floor path: `sims-game`'s press found no
object and did nothing.

### Decision

`Interpreter::place_floor_marker(world, person, at, level)` is steps 1 to
7, up to the listing. `at` is the lot position in sixteenths of a tile,
already turned from the view, and `level` is the viewed level.

- It returns the placed marker, or None: no marker type, a factory
  that made nothing, house 99's grass, or a failed place test.
- A marker that was made but does not stand has already been removed.
- An object that is not a person is refused with a fault.

`Interpreter::remove_floor_marker` is the removal at once. It refuses any
object that is not of type `0x7c4`, so a stale ID cannot remove an
object of another type. It checks the object that has that ID now. The
factory takes the first free ID, so a later marker can reuse the ID of a
removed one. Callers should drop the ID once its marker is removed.

The `Lot` wrappers run each step on a clone of the world. They keep the
clone only on success, as `Lot::pie_menu` does.

- `FloorClick::sounds` holds the requests to the sound system made by the
  marker's Init, its first turn, and any removal at once.
- `Lot::remove_floor_marker` returns the removal's sound requests: it
  stops the marker's sounds (`0x4323c9`).
- Both wrappers add a removed marker to `Lot::take_removed` (`0x87`,
  `0x441009`), as the buy-mode edits do.

## 2. Floating text over a person (`0x4a69aa`)

The person's tick (`0x45ce61`..`0x45ce7e`) hands a nonzero person word 1
to `0x4a69aa`, then clears it. `0x4a69aa` sorts the value into three
kinds:

| Value `v` | Text | Drawn by | Colours |
|---|---|---|---|
| `v < −20000` | `"%d"` of `−20000 − v` | `0x4d356a` | magenta on black |
| `−20000 ≤ v < −10000` | `"%d"` of `−10000 − v` | `0x4d3516` | `(0xff, 0xcb, 0x17)` on `(0, 0, 0)`, both through the display's colour function (vtable `+0x38`) |
| `v ≥ −10000` | money, from the locale's formatter (`[0x6fe90c]`, vtable `+0x7c`) | `0x4d34f7` | green on navy |

For the middle kind, `sting_char_winner` (`0x6c7234`) is played first,
through the sound system (`0x57a54c`, `[[0x6e48bc]+0x10]`), with the
person's ID (`+0xf0`). That happens at `0x4a6a30`..`0x4a6a5b`.

All three kinds, the sound included, happen only while the interface
object `[0x6f2a58]+0x84` is there (`0x4a69ec`..`0x4a6a01`). The tick
clears the word either way.

### Already ported

`sims-ui::overhead` has:

- the lifetime (100 ticks, `0x437e9f`);
- the number and money styles;
- the surface (`0x4d322c`) and the placement (`0x437ea8`..`0x437f04`).

`sims-game` feeds it from `UiEffectEvent::Overhead`.

### Decision

The tick now asks for `SoundEvent::Play { object: person, name:
"sting_char_winner" }` before emitting `UiEffectEvent::Overhead` with
the raw value. The word is cleared as for the other kinds. The interface
object's test is presentation, and stays with the caller: in the port,
the interface is there whenever a lot is played.

## Caller hooks (not changed here)

**`sims-game` (pointer, live mode):**

- On a left press whose pick finds no object, with a selected person and
  no menu open:
  1. Turn the press to the lot's fine position (`0x47bc1f`) at the viewed
     level.
  2. Call `Lot::place_floor_marker(selected, at, level)`, and play
     `FloorClick::sounds`. Play the sounds `remove_floor_marker` returns
     too.
  3. If the call gives a marker, list `Lot::pie_menu(selected, marker)`.
     - An empty listing: call `Lot::remove_floor_marker(marker)`.
     - A pick: call `Lot::pick`, and leave the marker. The pick can be
       another object's action, from the tile's listing.
     - A menu closed with no pick: call `remove_floor_marker`.
     - A press outside the menu: leave the marker, and handle that press
       as a new one.
- Recordings and co-op have to carry the press. That needs a new
  protocol message, which needs a `PROTOCOL_VERSION` bump. This change
  does not add one.

**`sims-ui::overhead`:**

- `Overhead::of` returns None from −20000 to −10001. It should return a
  third style:
  - the text is `"%d"` of `−10000 − v`;
  - the ink is `(0xff, 0xcb, 0x17)` and the fill `(0, 0, 0)`, both
    through the same 16-bit conversion the other styles use;
  - the surface and the placement are the same as the other kinds'.
- The module doc's "the port's tick refuses that kind" is now out of
  date.

**`sims-game` audio:** the tick's sound requests already reach the
player, so the sting needs nothing new there.

## Verification

- `cargo test --release -p sims-vm`, with no `SIMS_*` variables set and
  again with the install, `SIMS_UD2_AFTER` and all five scenario
  captures set: every test passes, and the strict pins are unchanged.
- New synthetic tests (`tests/interpreter/go_here.rs`):
  - no marker type;
  - a marker placed at the search's place, including from outside the
    border;
  - the tile-middle fallback, which on a tile outside the border ends in
    removal;
  - a place-test refusal, which removes the marker;
  - house 99's grass, with a signed `0x80` and the doubled rotation;
  - a non-person, which is refused;
  - a factory that makes nothing (definition types 8 and 9);
  - `remove_floor_marker`'s type guard, its stop sound and its `Removed`
    event.
- Unit tests in `go_here.rs`:
  - the tile middle;
  - the grass read, turned again by the view's rotation.
- `tick/passes.rs`: all seven value classes, with the sound only for
  −20000 to −10001, and the word cleared every time.

## Residuals

- The synthetic tests do not tell apart all three search rules (the
  search itself is pinned by `find_location.rs`). They do not run the
  `Lot` wrappers either, since those need a booted lot. The sting test
  checks the sound and the overhead in separate buffers, so the order
  between them is pinned only at the emission site.

- The scenario pins that list the floor's marker as not ported are left
  as they are:
  - `crates/sims-vm/tests/integration/scenario3.rs:235`, object 284;
  - `crates/sims-vm/tests/integration/scenario3b.rs:207`, object 19;
  - the transient markers at `scenario3b.rs:223`.

  Re-pinning them needs the `sims-game` press hook above, and recordings
  of the press.
- The debug menus (modes 1 to 3, mouse flags `0x300`) are not ported.
- The interface's hovered-object bookkeeping (`+0xf4`, `+0xf8`, `+0xfc`,
  `+0xfd`) belongs to the caller.
