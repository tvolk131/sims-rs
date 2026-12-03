# sims-vm checks a star's head-slot flag and works out an object's age in minutes as 1.91 does

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/placement/stars.rs`: `mark_star`, and
    `head_slot_flag`, moved here from `selection.rs`
  - `crates/sims-vm/src/selection.rs`: `refresh_star`, and the comment in
    `move_indicators`
  - `crates/sims-vm/src/daily.rs`: new `day_number` and
    `minutes_since_made`
  - `crates/sims-vm/src/buy/mode.rs`: `update_comeandsee`
  - tests: `tests/interpreter/selection.rs`, `person_factory.rs` and
    `factory.rs`, and `daily.rs`'s unit tests
- **Closes:**
  - the "Not modeled" note on `mark_star`: the popping paths also lose
    the star when the head slot lacks flag 2 (`0x447094..0x4470a8`)
  - item 13 of `docs/legacy-mining-audit.md`, the calendar arithmetic
    (`0x473574`, `0x43520d`)

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. Every strict pin is
unchanged (see Verification).

## The star marker and record 2's flag 2

A person's object records are 0x24 bytes each, from `+0x130`. Record 2
(slot 1 as scripts count it) holds its object ID at `+0x10` and its flags
at `+0x1c`. The selection already asked record 2's flag 2 before it put
the first indicator there (`0x44678d..0x4467a1`,
`Interpreter::head_slot_flag`, from #721 and #731). The star paths ask
the same flag.

| Path | Pops the star | Tile check | Flag 2 check | Without the flag |
| --- | --- | --- | --- | --- |
| Refresh, fame 10 or more (`0x446ee9`) | `0x447012`, before the tile | `0x44702e` | `0x447094..0x4470a8`, `je 0x4471b5` | returns: the popped star is in neither pool (lost) |
| Arrival (`0x447a2d`) | `0x447b63`, before the tile | `0x447b7f` | `0x447c00..0x447c14` | returns: lost |
| Deselection (`0x446bf0`) | `0x446ed9`, after placing | `0x446d17` | `0x446d98..0x446dac`, `je 0x446ee5` | returns: the star stays available |

With the flag, each path hands what record 2 holds to `0x4481eb`
(through `0x40743b`), puts the star there, and pushes it to the in-use
pool (`0x4483e7`). `0x4481eb` lets go only an indicator or a star marker;
an ordinary object stays, and the forced placement chains it behind the
star through record 0, as the port's `put` also does. Record 2 is whatever the constructor made it: with two or
more container entries in the definition's SLOT, it is the second entry's
record, not the person's head. The port's `object.slots[2]` is that same
record. `mark_star` used to fail with `Unsupported` for a definition
with container entries of its own; it now asks `head_slot_flag` after the
tile and goes on into record 2, as 1.91 does.

The refresh for a Sim with fame below 10 (`0x4471ba`) reads record 2 the
same way before it lets the date indicator go: record 2 null → return
(`0x44721f`), flag 2 clear → return (`0x447228..0x447239`), object ID 0 or
not found → return (`0x447244`, `0x447260`), then the GUID check
(`0x44727c`). `refresh_star` used `head_slot`, which fails on any
container entry. It now asks `head_slot_flag` and reads record 2
directly.

`head_slot_flag` has one home, `placement/stars.rs`, used by
`selection.rs` (`move_indicators`, `refresh_star`) and by `mark_star`. Its
rule is unchanged:

- no container entries (or definition word 20 of 0, no SLOT): flag set;
- one entry: record 2 is the person's first record, flags 0;
- two or more: the second entry's loaded word `+0x14`
  (`Slot::unknown`) bit 2.

No installed person definition has a container entry, so no install
lot reaches the new branches.

### Tests

- `a_star_goes_onto_a_head_only_when_record_2_has_flag_2`: refresh
  (pops first) and deselection (pops after), with SLOTs `[]`, `[0, 2]`,
  `[1, 6]` and word 20 of 0 (flagged: star on record 2, 3 available, 1
  in use), and `[2]`, `[0, 0]`, `[2, 1]`, `[0, 1, 2]` (not flagged: the
  refresh loses one, the deselection leaves 4 available).
- `a_refresh_below_fame_10_lets_the_date_indicator_go_only_with_flag_2`:
  the date indicator in record 2 leaves only when the flag is set.
- `a_person_gets_a_record_for_each_container_entry_and_five_of_its_own`
  (`tests/interpreter/person_factory.rs`): the factory makes 6, 7 and 8
  records for 0, 1 and 2 container entries. The port's records carry no
  kind, so the test checks the count; record 2 is slot 1 to every
  reader, which with two entries is the second entry's. The selection tests change the SLOT of
  Sims already made, so they rely on this layout rather than making it.

Both are synthetic (no install). The arrival path shares `mark_star`'s
code with the refresh (`pops_first = true`).

## Calendar arithmetic (`0x473574`, `0x473548`, `0x43520d`)

`0x473574(year, month, day)`:

- `year < 0x76c` (1900), `month < 1` or `month > 12` → 0;
- otherwise `days = day - 1`, plus `30 * month - 30` when `month > 1`;
  return `(year - 1900) * 0x168 + days`.

The day is not checked, so day 31 of a month is day 1 of the next and day
0 the last of the month before.

`0x473548(y1, m1, d1, y2, m2, d2)` returns `0x473574(y1, m1, d1) -
0x473574(y2, m2, d2)`.

`0x43520d` (`this` = an object) reads, all `movsx` from 16 bits:

- the object's data words 21 (minute, `+0x74`), 24 (hour, `+0x7a`) and
  45 to 47 (year, month, day, `+0xa4..+0xa8`);
- the lot's globals 5 (minute), 0 (hour), 8 (year), 7 (month) and 1
  (day), through `[[obj+0xdc]+0x7c]`.

Then `minutes = now - made`, `hours = now - made`, `days = 0x473548(now,
made)`. A negative minute difference takes 60 more and an hour off, once
(`0x435266`); a negative hour difference takes 24 more and a day off, once
(`0x43526e`). The result is `(days * 24 + hours) * 60 + minutes`
(`0x435276..0x43527f`), in 32 bits.

A scan of the image for `call` and `jmp` rel32 finds one direct caller
of each: `0x473574` only from `0x473548`, `0x473548` only from
`0x43520d`, and `0x43520d` only from the come-and-see pass (`0x40726a`,
at `0x407374`): `test eax, eax; jne` skips an object whose result is not 0.
The port compared the five words for equality instead. The two differ
only:

- when a date gives day 0 (a year before 1900 or a month outside 1 to
  12): it is then the same day as any other such date, and as 1 January
  1900, so 1.91 compares only the hour and minute;
- for an aliased day (day 31 of June against July 1);
- for unnormalized words (minute 60 of hour 10 against 11:00; hour 35 of
  the 15th against 11:00 on the 16th);
- when the minutes wrap 32 bits: 1 January 1900 00:00 and 2^32 minutes
  later (year 10185, within a 16-bit year) give 0.

The factory stamps the five words from the same globals
(`factory.rs`), and the clock keeps them normalized, which rules out all
but the wrap; the wrap needs stamps over 8,000 years apart. No install
lot reaches any of these cases.

`daily::day_number` and `daily::minutes_since_made` now port the three
functions, and `update_comeandsee` tests `minutes_since_made(..) == 0`.
The 32-bit products wrap as the original's `imul` and `lea` do.
`a_day_number_counts_30_day_months_from_1900` and
`the_minutes_since_made_borrow_once_and_alias_like_the_original` cover
the epoch, the 360-day year, December 30 to January 1, days 0 and 31,
the invalid dates, both borrows (once each), missing words and the
wrap. `the_come_and_see_pass_takes_day_31_as_the_next_months_first`
(`tests/interpreter/factory.rs`) checks the call site: a widget stamped
June 31 11:00 gets a marker at July 1 11:00, as one stamped July 1
does, and one stamped a minute earlier does not.

`daily::age` (`0x4322e7`, ages in years and months) is a separate
function and was already ported. It does not call `0x473574`.

## Verification

- `cargo test --release -p sims-vm --no-fail-fast` with every `SIMS_*`
  variable unset, and again with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the
  five Scenario captures set. `cargo test --release -p sims-game
  --no-fail-fast` with the same variables set. Every strict Goth, import
  and Scenario pin passes unchanged.
- `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` 12: nothing saved or
  sent changed.

## Residuals

- **`head_slot` and `put_in_head`.** These still fail with `Unsupported`
  for a definition with container entries of its own. Their callers are
  the selected Sim's indicator on arrival (`0x44769c`, `0x4476a2`) and the
  date indicator (`0x446a4a`, `0x446a6e`, `0x4478d0`). Each reads record
  2's flag too, but what each does without it was not checked here.
  `find_location::what_the_selected_sim_coming_onto_the_lot_does_not_port_fails_loudly`
  pins the failure.
- **A null record 2.** 1.91 sets record 2 to null when the record count
  less 1 is at most 1 (`0x446d6c`). The star paths then read `+0x1c`
  through null, with no check. The fame-below-10 path checks
  (`0x44721f`). A person always has at least six records (`0x45962b`), so
  only a corrupt object could reach this. The port's `slots.get(2)`
  returns early instead.
