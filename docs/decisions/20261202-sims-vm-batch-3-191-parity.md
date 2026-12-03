# sims-vm batch 3: 1.91 sweep of the primitives, day, selection, people and routing markers

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/` only:
  - `primitives/{find_best_object, go_to_slot, drop_onto, object_type,
    burn}.rs`, `daily.rs`, `selection.rs`, `people.rs` and
    `routing/{rooms, planner, slot}.rs`;
  - tests in `tests/interpreter/{selection, visits}.rs`.

This is batch 3 of the 1.91 sweep, after
[the primitives](20261202-sims-vm-primitives-191-parity.md) and
[the core](20261202-sims-vm-core-191-parity.md). Each of the 19 markers it
was given was checked against the 1.91 image (`sims-image-00400000.bin`,
base `0x400000`). Each has one of three outcomes:

- **Fixed:** the port differed from the 1.91 code. It is changed, and an
  install-free synthetic test covers it.
- **Verified:** the port matches the 1.91 code. The doc comment cites the
  addresses. The check is against the disassembly unless the row says a
  capture covers it too. Where it does, the row says how far.
- **Kept:** the port still differs, or a question stays open. The doc
  comment and the table give the addresses and the reason.

Every strict pin stays bit-exact: the Goth day, the Goth first ticks, the
imports and the scenarios. None of the three fixes is reached by them.

No save or protocol change: `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12.

## Fixes

### The house view answers the house's announcement before the registry (`selection.rs`)

Load step 16 sends signal 0xf6 (`0x42864d`). Two subscribers answer it:

- the house view (`0x4a8497` → `0x4a85a2`), whose answer ends with the
  interface's indicator refresh (`0x4a8679` → `0x4464db`);
- the object registry (`0x4431b2`). If nobody is selected (`0x4456e4`), it
  makes the indicators (`0x445e4a`) and sends 0xe4 with 0 (`0x4431cd`).
  The view's answer to 0xe4 (`0x4a86f4` → `0x4ab992`) does not refresh
  the indicators.

The port refreshed after the registry. The order is the subscriber
list's:

- A subscriber's constructor puts it at the head of the list `[0x6de858]`
  (`0x407577`).
- A signal walks the list from the head (`0x40760d`), so the last one made
  answers first.
- The startup (`0x4142ac`) makes the registry (`0x415ced` in `0x415c65`,
  through `0x43f3e6`, whose subscriber base is at `0x43f3ff`) before the
  house view (`0x4144ff` → `0x4a6b15`, base at `0x4a6b38`).
- Neither is made anywhere else.

`announce_house` now refreshes first. The two orders differ only when a
refresh was queued during the load:

- The refresh's callbacks now run before the registry clears global 3,
  as in 1.91, and can read it.
- A load normally makes the indicators before this step (load steps 13
  and 14 call `0x445e4a` too). When it has not, and the registry makes
  them here:
  - A date refresh in 1.91 finds no indicators (`0x4472a2`), does
    nothing, and the queue is emptied. The port used to take the new
    second indicator off the lot (its function 10).
  - A star refresh with the Superstar pack, whose pool has to make a new
    star marker, makes it before the indicators in 1.91, so the objects'
    IDs differ from the port's old order.

Test: `the_house_view_refreshes_the_indicators_before_the_registry_makes_them`.
It fails with the old order.

### The head slot's flag 2 comes from the constructor's records (`selection.rs`)

Selecting a Sim puts the first indicator into record 2 (slot 1 as scripts
count it), but only if that record's flags (+0x1c) have bit 2
(`0x44678d..0x4467a1`). Otherwise it jumps to the date part
(`0x4468c3`), as for a Sim on the border tiles. The port took the bit to
be always set.

The bit is the constructor's. A save restores only a record's object ID
(`0x4344d3`), and the lot keeps no flags. How the records are made:

- The base constructor (`0x431aaf`) makes record 0 (`0x431aee`).
- It then makes one record for each container entry (kind 0) of the
  definition's SLOT, in order (`0x46e2d1`, `0x46e348..0x46e36c`).
- Such a record's flags are the entry's loaded word +0x14 (`0x46debb`).
  The SLOT reader fills that word from the field after the maximum size
  (`0x46e0de`, at `0x46e210`), which `sims_formats` calls
  `Slot::unknown`.
- The person's constructor (`0x45962b`) then adds five records. Only its
  second has flag 2 (`0x45966d`). A new record starts with flags 0
  (`0x46de93`).

So record 2 has the bit:

| Container entries | Record 2 | Flag 2 |
|---|---|---|
| 0 | the person's second record | set |
| 1 | the person's first record | clear |
| 2 or more | the second container entry | that entry's `unknown & 2` |

A definition whose word 20 (+0x28) is 0 names no SLOT, whatever the
file holds (`0x431afb`), so it has no container entries.

`Interpreter::head_slot_flag` works this out, and `move_indicators` asks
it.

No installed person definition has a container entry. A scan of the
install's 426 person definitions (type 2), base game and every pack,
found none. So no pin can move.

Test: `the_indicator_goes_into_slot_1_only_when_the_constructor_flagged_it`
covers 0, 1, 2 and 3 entries, and a word 20 of 0 with a SLOT 0 in the
file. In every case the date part still runs.

### A body string's age wraps as the C runtime's `atoi` does (`people.rs`)

A reset reads the age with `atoi` (`0x588b97` → `0x636029` →
`0x635f9e`) and keeps the low word (`0x588ba3`). The runtime has no
overflow check:

- each digit makes `total * 10 + digit`, wrapping at 32 bits
  (`0x63600e..0x636011`);
- a `-` negates the total (`0x63601b..0x636022`).

The port failed on a total beyond `i32::MAX`. It now wraps the same way.
The white space (ctype bit 8) and the sign were already as 1.91 reads
them.

Test: `a_body_strings_age_wraps_as_the_c_runtimes_atoi_does`.

## The table

| # | Marker | Outcome | 1.91 addresses | Note |
|---|--------|---------|----------------|------|
| 1 | `primitives/find_best_object.rs:62` | Verified | `0x44f2bf..0x44f63e`, `0x44f641`, `0x44f394..0x44f3bb`, `0x44f3f2..0x44f42c`, `0x44f431..0x44f4fc`, `0x466fcc`, `0x46876f`, `0x44f502..0x44f5a4`, `0x4749b5`, `0x44f5a6..0x44f60e`, `0x666748`, `0x666578`, `0x6c4394` | Function table, room flags, check tree and weighing match. A room the lot lacks gives a null room, which passes flags 1 and 2. The best is replaced only when a score is strictly higher. No capture isolates the primitive. |
| 2 | `primitives/go_to_slot.rs:145` | Verified (table choice) / Kept (route coverage) | `0x45ac22..0x45acd5` | Errors 8 and 0x25; 0x3c-byte records at +0x13c. Past tick 1000 the Goth day recording constrains routes only as far as they move the lot's and C runtime's random streams: one digest of both after each of the 44,200 updates (`the_goth_day_under_the_frames_the_original_drew_keeps_its_streams`). No path is compared. |
| 3 | `primitives/drop_onto.rs:35` | Verified | `0x44e96a..0x44eadd`, `0x44e977..0x44e9e2`, `0x44eab4`, `0x44eac9`, `0x44e9ed..0x44ea29`, `0x44ea2e..0x44ea57`, `0x44ea5c`, `0x44ea78`, `0x44ea7d..0x44ea9d`, `0x44ea9f..0x44eab2` | Matches step for step, including the unchecked null of a held ID that names no object (the port fails loudly). No capture covers it. |
| 4 | `primitives/object_type.rs:45` | Verified | `0x44ad8c` (table `0x45246a`, entry 32), `0x44adc8`, `0x4572af`, `0x45728d`, `0x43ae0a`, `0x43ac3a`, `0x5c18e3`, `0x43adf7`, `0x44adf2` | With no catalog master, `0x43ae0a` returns null and `0x44adf2` reads `[null + 0x60]`: 1.91 crashes, so the port's loud failure is the faithful equivalent. That the loaded types keep one file's resource order is taken from the loader. |
| 5a | `primitives/burn.rs:63` | Verified | `0x44d96f..0x44e0bb`; steps at `0x44d996..0x44da73`, `0x44da79..0x44dafa`, `0x44dafe..0x44db55`, `0x44db57..0x44dbc6`, `0x44dbcb..0x44dec9`, `0x44ded5..0x44df1d`, `0x44df1f..0x44df88`, `0x44df90..0x44e0a5`; `0x6f4690`, `0x43517c`, `0x42344e`, `0x6c2934`, `0x6c2958` | Every step matches. The doc's wall-bit table address is corrected (`0x6f4690 + 0x100 * (dir / 2)`, column 8 of `0x6f4670`). No capture covers a Burn. |
| 5b | `primitives/burn.rs:333` | Verified | `0x44df51`, `0x44df73`, `0x44df7a`, `0x433340` | No place test before the person's put, and its result is not read. A taken centre is left to the put, as in the port. |
| 6a | `daily.rs:17` (history record) | Kept | `0x429f14` (`0x429f92..0x429fe5`, `0x42a127..0x42a20d`), `0x416622`, `0x46d8c9`, `0x46dad8`, `0x46509c`, `0x464f74`, `0x4109a9`, `0x410f87`, `0x4107c7..0x410811` | The record's only outside write is the append to the family's history list (+0x144), which the family file writes back as `FAMh`. The port keeps no such list, so a neighborhood saved after a day's turn lacks that day's record. Other readers of +0x144 were not swept. |
| 6b | `daily.rs:32` (0xdc subscribers) | Verified | `0x4a82db` (default `0x4a869e`), `0x4c3ea5` (default `0x4c41ea`), `0x4f65bf` (`0x4f66fa`, `0x4f66cb`, `0x4f67ff..0x4f68c2`) | The view and the panels have no case. The interface sets only its redraw byte +0x8f, which the port does not keep. |
| 6c | `daily.rs:35` (the day's turn) | Verified (disassembly; live capture in part) | `0x46d3e9..0x46d49f`, `0x473544` | `goth-day-frame-20261121` turns the day at update 31478. The port matches its lot and C runtime streams after every update to 44,200. The full states at 31400 and 31600 agree on the date globals, and on data words 18 and 48 as `age` works them out. Object values and statistics were not compared word for word. |
| 7a | `selection.rs:99` | **Fixed** | `0x42864d`, `0x407577`, `0x40760d`, `0x4142ac`, `0x415c65`, `0x415ced`, `0x43f3e6`, `0x4144ff`, `0x4a6b15`, `0x4a8497`, `0x4a85a2`, `0x4a8679`, `0x4464db`, `0x4431b2..0x4431cd`, `0x445e4a`, `0x4a86f4` | See above. |
| 7b | `selection.rs:139` | Verified (portraits, switch) / Kept (+0x13c) | `0x4f2403`, `0x4e97dc`, `0x4e9753`, `[0x6f2698]`, `0x4e989b`, `0x4e8c35`, `0x4408d4`, `0x4e994e`, `0x4e8b3d`, `0x4fb21a`, `0x4e8a44`, `0x6e4f64`, `0x4f961d`, `0x4f21ec..0x4f21fb`, `0x4f2394..0x4f23af`, `0x4252cc` | The portrait list holds every loaded person definition, so a lookup by GUID gives the same Sim. A GUID named twice fails loudly. The switch starts at 0 (past `.data`'s raw bytes) and only a typed command sets it. The family field +0x13c matters only after a stay on lots 40 to 49 and is not modeled. |
| 7c | `selection.rs:358` | Verified (static sweep) | `0x434101`, `0x4325b5`, `0x434657`, `0x434726`, `0x43473a`, `0x434744`, `0x438f1b`, `0x4a68dd`, `0x4378d8`, `0x437e07`, `0x4aaea0`, `0x4ab377` | The redraw writes only draw fields (+0x154, +0x158, +0x15c), read only by the object's draw and the house view. A linear sweep is not a proof over indirect accesses. |
| 7d | `selection.rs:429` | **Fixed** | `0x44678d..0x4467a1`, `0x4468c3`, `0x431aaf`, `0x431aee`, `0x431afb`, `0x46e2d1`, `0x46debb`, `0x46e0de` (`0x46e210`), `0x45962b`, `0x45966d`, `0x46de93`, `0x4344d3` | See above. No installed person definition reaches the new cases. |
| 7e | `selection.rs:658` | Kept | `0x5dce19`, `0x5dd0c6..0x5dd0de`, `0x53a01f`, `0x53a02c..0x53a033`, `0x4cfcdb` | The panel counts only on a pass that marked it for redraw. What marks it is not traced, so the port counts on every pass. |
| 8a | `people.rs:134` | **Fixed** | `0x588b97`, `0x636029`, `0x635f9e` (`0x635fa6..0x635fe7`, `0x63600e..0x636022`), `0x588ba3` | See above. |
| 8b | `people.rs:810` | Verified (choice) / Kept (when read) | `0x459d23`, `0x459d2c`, `0x416920`, `0x459d54`, `0x5ed65e`, `0x4212f7`, `0x4598e8` (`0x459a8f`), `0x459d07` | The table choice matches. 1.91 loads the curves once, at a reset and at the load visit's end, and keeps them (+0xaec). The port chooses again at each weighing. They differ only if a script changes word 58 in between. The old note that nothing used the choice was stale: autonomy does. |
| 9a | `routing/rooms.rs:17` | Kept | `0x46795a` (`0x482820`), `0x482347`, `0x4818af`, `0x4678b7` (`0x46790a`, `0x4689f8`; called at `0x466d01`, `0x467027`, `0x467377`, `0x4673ac`, `0x46780a`, `0x46784a`, `0x4681e3`), `0x468761`, `0x467436`, `0x41637f` (`0x4164ca`, `0x4164e1`, `0x41650e`), `0x46746d`, `0x4a557e`, `0x416534` (`0x4cea9e`), `0x466ba3`, `0x4b1d4a..0x4b2ad8`, `0x466c3c`, `0x466b55`, `0x466b07`, `0x451dac` | 1.91 keeps a room's rectangles until the room is next reset or counted (`0x4678b7`), or emptied as dirty: when the game goes live, or on the lot's signal 0x106, which only the lot-shift cheat sends. Signals 0xdd, 0xf0, 0xf1 and 0xf3 mark a room dirty. The port works them out on every use. They differ only if what the rectangles read changes in between. Which recounts run between two routes was not traced. |
| 9b | `routing/planner.rs:36` | Verified (disassembly; streams of the Goth day) | `0x48242b`, `0x482437..0x482451`, `0x4824a0`, `0x48258f`, `0x4827e3`, `0x4828ba`, `0x4828e9` | The first such route (tick 30321) is inside the recorded Goth day. Its streams match at every update, but no path is compared. |
| 9c | `routing/slot.rs:341` | Verified (disassembly and #710's exhaustive check) | `0x455070` (`0x455074..0x455090`), `0x5c3a20` (`0x5c3a38`, `0x5c3a3c`, `0x5c3a48`, `0x5c3b5a`, `0x5c3b7d`), `0x483d83`, `0x454bae` | The cosine and sine are stored as floats. Every caller passes a direction reduced to eighths or a raw 16-bit word. Any 16-bit word's angle is within 25736 in magnitude, where libm rounded to a float equals the FPU except for `sin` at `0x46199998`, which no word's angle is. |

## Residuals

- **The family's daily history** (6a). A neighborhood saved after a day's
  turn lacks the day's `FAMh` record.
- **A room's kept rectangles** (9a), and **when 1.91 reads the motive
  curves** (8b). Both differ from the port only across a change the
  pinned runs are not shown to make.
- **Definition word 20 of 0 elsewhere.** `Program::slots` and
  `Program::containers` look up SLOT 0 for such a definition, where 1.91
  looks up none (`0x431afb`). Only the selection's flag test guards it
  here. The other readers (the head slot, Reach, Snap, Find Location, the
  stars) are left as they are, as a general change could move pins.
- **What marks the family panel** (7e), and **the family field +0x13c**
  (7b).
- **The SLOT reader, in `sims-formats`** (outside this PR's scope):
  - The field it calls `Slot::unknown` is a container slot's flags in 1.91
    (`0x46e210` → `0x46debb`).
  - 1.91 reads the proximities, the maximum size and that word from
    version 5 (`0x46e1da`). `sims_formats` reads them from version 6. No
    installed SLOT chunk is version 5 (versions 4, 6, 7, 8, 9 and 10 only),
    so nothing installed reads differently. A custom person whose
    version-5 SLOT had two container entries, the second with that word's
    bit 2 set, would get the indicator in 1.91 and not in the port
    (`head_slot_flag` sees the word as 0).
- **Live captures.** Rows 6c, 9b and 2 cite the Goth day recording only
  as far as its streams and full states go. Everything else is checked
  against the disassembly only.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `cargo test --release -p sims-vm --no-fail-fast`, both with every
  `SIMS_*` variable unset and with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the
  five scenario captures set. Every pinned hash is bit-exact.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
