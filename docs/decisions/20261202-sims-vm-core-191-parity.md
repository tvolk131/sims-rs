# sims-vm core: 1.91 sweep of the `unverified` markers

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/` only:
  - interpreter, memory, loader and lifecycle markers in `memory.rs`,
    `orders.rs`, `interpreter/frames.rs`, `factory.rs`, `forget.rs`,
    `clip_events.rs`, `object_uses.rs`, `objects.rs`, `load.rs`,
    `program.rs` and `program/careers.rs`;
  - the follow-on edits in `primitives/{named_tree, reach,
    find_best_object, in_way, change_suit, animate, create}.rs`,
    `autonomy.rs`,
    `visits.rs` and `animator/{base, tick}.rs`;
  - `lifecycle/base_house.rs` (a comment);
  - tests in `tests/interpreter/{object_uses, autonomy, person_factory,
    objects, change_suit, create_person}.rs` and `tests/integration/{program,
    neighborhood_lifecycle}.rs`.

This is batch 2 of the 1.91 sweep, after the primitives in
[20261202-sims-vm-primitives-191-parity](20261202-sims-vm-primitives-191-parity.md).
Every marker it was given was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), and so was that sweep's
residual hook `0x474ae5`. Each marker now has one of three outcomes:

- **Fixed:** the port differed from the 1.91 code. It is changed, and an
  install-free synthetic test covers it.
- **Verified:** the port matches the 1.91 code. The doc comment cites the
  addresses. Unless it says otherwise, the check is against the
  disassembly only, and this ADR claims no new live-capture coverage.
- **Kept:** the port still differs, or a question stays open. The doc
  comment and the table give the addresses and the reason.

Every strict pin stays bit-exact: the Goth day, the Goth first ticks, the
imports and the scenarios. Two differences the audit found would move
those pins: the motive read's rounding and a new object's footprint. Both
are **Kept** below with the evidence, for a change that is allowed to
re-pin.

No save or protocol change: `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12.

## Fixes

### The pop hook after a refused synchronous push (`0x474ae5`)

When `0x47484a` refuses the tree, `0x4749b5` does three things. It pops the
mark it pushed as a frame (`0x474ada` → `0x4752f6`). It calls the thread's
virtual function 8 (`0x474ae5`). Then it returns false. The normal end of
a synchronous run makes the same call at `0x474a65..0x474a71`.

The thread is the object itself. For an object, slot +8 is a bare `ret`
(`0x46fb64`, in vtables `0x666d34` and `0x666c20`, and in the thread base
`0x6678cc`). For a person (vtable `0x667378`) it is `0x45e5fd`, the check
of the last object use (`Machine::release_use`). That check reads the
result byte the person already holds (+0x20) when it ends the action
(`0x45e6f0`).

The new `Machine::refuse_sync_run` writes the mark and runs
`release_use`. Every refused push now goes through it:

- Run Tree By Name modes 0 and 1
- Reach's move callback
- Find Best Object's check
- In Way's run at once
- the autonomy check tree, and the check of an action the player chose
- the load visit
- Animate Sim's missing-animation tree
- a new visitor's "init visitor" tree (`0x44e877` → `0x474afb` →
  `0x4749b5`, going on at `0x44e87c`)

The last four gave a tree with no instructions (or of kind 4 with a
negative first argument, `0x4748f8..0x474921`) to the interpreter, which
failed on it, or, for Animate Sim, declined it without writing the mark.
They now ask `can_push_behavior` first, as the other sites do. The load
visit also refuses a callback ID below 0x100, which names no tree in the
definition's scope (`0x402154`, `0x401ffb`), where the interpreter failed
on it.

A use the port makes always has a live frame at that point (one entry per
mode-2 push, released by its pop), so the hook can only end a use a save
brought in deeper than the thread is. The strict pins are unchanged.

One installed lot changes. House 56's object 302 names an empty Load tree
(`0x100e`). The load visit failed on it, so the house could not be
entered. Now PushTree refuses the tree, the visit goes on, and the house
opens, as it does in 1.91. The lifecycle test that expected the error now
expects the house to open
(`base_house_enter_lot_refuses_an_empty_load_tree_and_finishes`), and the
eviction path's comment no longer gives it as an example.

Tests:

- `a_tree_that_cannot_be_pushed_looks_at_the_last_use_too`: two uses were
  imported deeper than the thread. The hook ends one and the return ends
  the other. It fails without the hook.
- `the_pop_hook_of_a_refused_tree_ends_the_action_with_the_result_before_it`:
  one such use. The action ends at the hook, and the last action's flag
  0x20 holds the Sim's result from before the call, true or false.
- `an_empty_check_tree_rules_its_entry_out_as_a_missing_tree`: the same
  objects, frame storage and stream as for a tree the file lacks.
- `an_empty_init_visitor_tree_is_refused_and_the_visitor_is_still_made`.

### A resource map's flags pick a sprite header's byte order (`program/careers.rs`)

The test at `0x41d3a7` checks bit 4 of the resource entry's word at +4.
With a resource map, that word holds the map entry's flags
(`0x41b7fa..0x41b805`). Without one, it holds the chunk header's flags
(`0x41c597..0x41c59b`). `sprite_frames` read the chunk header's flags; it
now uses `Iff::resource_flags`, as the STR# loader already did. The
install's `Sprites.iff` has a map, but its SPR# entries and chunk headers
both have flags 0.

Test: `a_resource_maps_flags_choose_the_sprite_headers_byte_order`.

### A record with no scheduler word (`objects.rs`)

The house read asks a type outside `GROWN` for its word (`0x464960`)
without a record bound. The bit reader (`0x4645a8`, `0x4646b3`) reads on
into the record's padding, which the writer zeroes (`0x46474e`). A 0 bit is
the field encoding of 0, so the word is 0: countdown 0, no flags. The port
kept the registration's word instead. A record with no padding bit, or a
padding bit of 1, would read past its end, and that now fails. No save the
original wrote has such a record: every placeholder record is a `GROWN`
type, and its word is never read.

Tests: `a_saved_object_gets_the_constructors_storage_and_its_saved_fields`
(updated) and `a_record_without_a_scheduler_word_or_a_zero_padding_bit_fails`.

### A `GROWN` type's facing (`objects.rs`)

The flag the house read works out for the `GROWN` types
(`0x4400a7..0x4400ec`, passed at `0x4400ef`) also makes the object's read
(`0x4342ae`) clear data word 1, the facing (+0x4c), as its last step
(`0x4344c1..0x4344c7`). The port did not clear it. This was a side finding
of the audit, not one of the listed markers.

Test: `the_types_the_house_read_names_grow_their_attributes` (extended).
Another type keeps its saved facing.

### Change Suit and a type's own posture table read through the string loader

Two readers took `LibraryData::strings` instead of the table the loader
finds:

- Change Suit's table 304 (`0x45dacb` → `0x465a33` → `0x47028b` at
  `0x465a6b`, entry `0x4704fa`).
- A person type's own posture-clip table (`0x59db55` → `0x457b84` →
  `0x456840` → `0x401039` → `0x4702f9` → `0x46feac`).

Both now use the new `LibraryData::loader_strings`. It follows the same
rules as Run Tree By Name: tables that are not ported and legacy CST
fall-backs fail loudly.

Test: `an_accessory_is_named_as_the_string_loader_finds_the_table`. The
posture path shares the helper and has no test of its own.

## Kept differences that would move the strict pins

### The motive read rounds half to even; 1.91 rounds half away from zero (`memory.rs`)

All three scopes, 14, 15 and 17 (`0x453d88`, `0x453b84`, `0x453c68`),
read a motive float as a word the same way:

1. Load it (`0x45d117`).
2. Compare it with 0.0f (`fcom [0x66657c]`).
3. Subtract the double 0.5 (`0x667270`) below zero, and add it otherwise.
4. Truncate with `__ftol` (`0x636128`: `or ah, 0xc`, `fistp qword`).
5. Keep the low word.

The port rounds half to even, and traps on NaN and on values beyond i32.
Ties are common. In the Goth house's first tick the people read motives
of 98.5, and in tick 302 three people read motive 15 at 30.5, 22.5 and
18.5.

Rounding as 1.91 does was tried. The whole Goth day and every scenario
pin held. Two pins moved:

- the first-tick states from tick 333 on (`resize::first_tick`);
- a newbie's route state (`boot::player`).

At tick 333 the one difference is a word that a dead frame left in object
252's frame storage: 73 in place of 70, the sum of the three reads. The
full states of the day capture (`goth-day-frame-20261121`) hold each
object's live frames, but not the words a dead frame leaves behind. So no
capture decides that word, and the pins are kept. The change is one
expression in `Machine::value`.

### A new object's footprint (`factory.rs`)

The post-constructor (`0x431aaf`) moves the object off the lot
(`0x433e50` at `0x431b73`: (−16, −16), level 1). That works out the
footprint (`0x433d16`, width from `0x43519f`) facing 0:

- A person is 6 wide.
- Any other object is as wide as its definition says, or 16 when that is 0.
- Either way the definition's insets come off.

The port writes `[-24, -24, -8, -8]`, the footprint of a 16-wide object
with no insets, for every new object. Working it out with
`placement::footprint` was tried. Eight objects that the Goth house's load
creates have insets (0x4444, 0x2222 and 6), so their footprints change, and
with them every Goth and import pin from the load on. No capture holds a
footprint, so the constant is kept.

## The table

| # | Marker | Outcome | 1.91 addresses | Note |
|---|--------|---------|----------------|------|
| 1a | `memory.rs` slot scopes 16 and 20 | Verified | `0x453ab3`, `0x453afc`, `0x43189d`/`0x431ae2`, `0x4344d3`, `0x43451d..0x434537` | Bound: the vector length (+0x130..+0x134, 0x24-byte entries) less one, error 0x1b. The constructor sizes the vector from the definition and the save read only grows it, so the length is the larger of the two, as `construct_saved` does. The old comment ("only saved slots count") was wrong. |
| 1b | `memory.rs` motive read | **Kept** | `0x453d88`, `0x453b84`, `0x453c68`, `0x45d117`, `0x66657c`, `0x667270`, `0x636128` | See above. |
| 1c | `memory.rs` job field 22 | Verified | `0x4036b7`, `0x40330c`, `0x66651c`, `0x403224` | Vtable slot 0 returns the length word at +8, and `neg/sbb/neg` turns a nonzero length into 1. The field map and field 0 (`(end − begin) / 0x3c0`) also check out. |
| 2 | `orders.rs` tile of a held object | Verified | `0x48d428`, `0x431988`, `0x434238`, `0x433e50` (`0x433e69..0x433e95`, `0x433eee..0x433f5d`), `0x4334a3..0x4334ed` | Only these write +0xfc..+0xfe. The move passes the container's position on to each held object, as `move_tree` does. |
| 3 | `interpreter/frames.rs` frame block beyond the frames | Verified (new object, saves before 0x19) / Kept (saves from 0x19) | `0x4745b7` (`0x474605..0x47460f`), `0x474fc3`, `0x4752be`, `0x4750ed`, `0x4750fc`, `0x475128..0x475217`, `0x474694` | Growth zeroes the new tail. A version-0x19 read zeroes only the first 4 bytes of the block, and each frame reads only its header, parameters and locals, so the rest is uninitialized heap. Zero is the deterministic substitute. |
| 4 | `factory.rs` footprint, short, arena, relationship word | Kept (footprint, arena 512) / Verified (short, relationship word) | `0x431aaf`, `0x431b73`, `0x433e50`, `0x433d16`, `0x43519f`, `0x43428a`, `0x474762`, `0x4745e4`, `0x4650ee` (`0x4650f4`, `0x465105`, `0x465543`) | Footprint: see above. The short is the constant 1. The relationship serializer writes −1 first, as its format marker. The frame block starts empty and its first push takes at least 0x200 bytes; an object saved before any push would save 0, and one whose first push needs more than 0x100 would save more. The port does not track frame bytes. |
| 5 | `forget.rs` letting go | Verified | `0x444306`, `0x45e791` (`0x45e7a4..0x45e7c2`, `0x45e7e7..0x45e80e`, `0x45e7d0`, `0x45e856..0x45e86e`, `0x45eac7..0x45ebf6`, `0x45ecf1`, `0x45f744`, `0x45ebfb..0x45ec3a`, `0x45ec3d..0x45ec7e`, `0x45ec81..0x45ecbb`, `0x45ecd9`) | No capture holds a person letting go. |
| 6a | `clip_events.rs` layer anchor fields | Verified (static sweep) | `0x5978ef` (`0x597957`, `0x59795a`), `0x5913a9`, `0x5913c2`, `0x5913dd` | A linear sweep of `0x585000..0x5a0000` finds no other reader of the layer's +0x6c/+0x70. It is not a proof over indirect accesses. |
| 6b | `clip_events.rs` sound during the take-off refresh | Kept | `0x5912fd` (`0x591505..0x59175e`), `0x59155a` → `0x432595`, `0x591569..0x591571`, `0x57a54c`, `0x58900f` | Nothing gates on the refresh. A plain sound plays nothing for a person off the lot of kind 1 or less. Whether 1.91 makes the refresh at all is not kept (+0x109), and the sound writes nothing the lot reads, so the port leaves it out. A stale note in `animator/tick.rs` was corrected. |
| 7 | `object_uses.rs` end of a use and of an action | Verified | `0x45e5fd..0x45e6cc`, `0x45e6f0`, `0x45f949`, `0x45e6cd..0x45e78e`, `0x41f158`, `0x46085a`, `0x433d16` | No capture ends a use. |
| 8a | `objects.rs` record without a scheduler word | **Fixed** | `0x4400a7..0x440216`, `0x44010d`, `0x464960`, `0x4645a8`, `0x4646b3`, `0x46474e` | See above. The masking for versions 0x36–0x38 (`0x4401c4..0x44020f`) cannot be reached, because ObjM reads only 0x3e–0x49. |
| 8b | `objects.rs` skeleton files before the first load (both markers) | Kept | `0x598af7` (called only at `0x59f107`), `0x59f087`, `0x59fa98`, `0x59f844` (called only at `0x5843b6` and `0x587194`) | When and on which thread's stream these first run is not settled statically. It needs a live breakpoint on `0x598af7`. |
| 9a | `load.rs` saved type table | Verified (port), with parser residuals | `0x43dd76` (`0x43dd97`), `0x66702c`, `0x43f1c2`, `0x43a516`, `0x43a6fb`, `0x415751`, `0x43ac10`, `0x43a784`, `0x43a78d..0x43a7c4`, `0x43de14..0x43de89` | See residuals for `sims_formats::lot::ObjectTypes`. |
| 9b | `load.rs` duplicate controllers | Verified | `0x442bc5..0x442c0e`, `0x43ac3a`, `0x442c4b..0x442c63`, `0x442c73`, `0x442cf8`, `0x442cda` → `0x44123f`, `0x442ce5`, `0x442c70`/`0x442c7f`, `0x440b2d` (`0x442d0f`) | No capture has a duplicate. |
| 10a | `program/careers.rs` SPR# flags | **Fixed** | `0x41d3a7`, `0x41b7cb` (`0x41b7fa..0x41b813`), `0x41c597..0x41c59b`, `0x4c8f63` | See above. |
| 10b | `program/careers.rs` STR# flags | Verified | `0x41d3a7`, `0x41b7fa..0x41b805`, `0x41c597..0x41c59b`, `0x41d2fb` | `Iff::resource_flags` is right with a map and without one. |
| 11a | `program.rs` other readers of `strings` | **Fixed** (Change Suit, own posture table) / Kept (others, own-table case) | `0x45dacb`, `0x465a33`, `0x465a6b`, `0x4704fa`, `0x59db55`, `0x457b84`, `0x456840`, `0x401039` (`0x4010fa..0x401110`), `0x4702f9`, `0x46feac`, `[0x6f7698]` | See above and the residuals. In a pool, 1.91 still reads the own table, but the pool lookup always discards that name (a missing entry stores null at `0x59dbbc`; an empty one goes to the global tables at `0x59dbc2`), as the port does. |
| 11b | `program.rs` career token texts | Verified | `0x44ca7b`, `0x4035d0`, `0x4033d2`, `0x455750`, `0x404220`, `0x404269`, `0x4042c0`, `0x404310`, `0x40432e`, `0x403fe5`, `0x40404a`, `0x4040b0..0x4040fb` | The career's own names (+0x5c, +0x68) are entries 2 and 3 of its STR# `id`, read through `0x4704fa`. No image-wide sweep for other writers was made. |
| 12 | `0x474ae5` pop hook | **Fixed** (refused pushes) | `0x4749b5`, `0x47484a`, `0x4748f8..0x474921`, `0x474ada`, `0x4752f6`, `0x474ae5`, `0x46fb64`, `0x667378` → `0x45e5fd`, `0x474fb9` | See above. |

## Residuals

- **Motive rounding and new-object footprints** (1b, 4): verified, but
  each moves the strict pins. They are left for a change that may re-pin.
- **The pop hook at the normal end of a synchronous run**
  (`0x474a65..0x474a71`). After the last frame pops, 1.91 pops the mark
  and runs the hook again, with the result the return wrote
  (`0x474da0`/`0x474da6`). The port does not. For a use the port makes it
  is a no-op, as for a refused push.
- **Marks in the frame count.** The original's frame count (`0x474fb9`)
  counts the marks of the synchronous runs still open as frames. The
  port's counts leave them out: at every pop, in the hook and in the
  depths it notes for uses. That is consistent for uses the port makes.
  For a use a save brought in deeper than the thread, inside one
  synchronous run nested in another, the counts differ by the marks open.
- **The posture table's spelling.** The loader that copies a type's own
  posture table (`0x401039`) lowercases A to Z in each entry
  (`0x4010fa..0x401110`). The port keeps the file's spelling, which then
  names the layer's clip.
- **The type table's parser** (`sims-formats`, outside this PR's scope).
  It differs from `0x43a516` in three ways:
  - it reads on past a zero GUID, where the original stops (`0x43a67e`,
    `0x43a7f7`);
  - it rejects duplicate type IDs, which the original accepts;
  - it rejects table versions 0 and 1 (`0x43a68f`, `0x43a6ba`; the
    version-0 changed test is `0x4575d2`).
- **Untraced string readers.** The global posture tables, Reach's 154 and
  155, and the motive and score curves stay on `strings`.
- **Kept boundaries.** Items 3 (saves from 0x19), 4 (arena size), 6b and
  8b.
- **Live captures.** Everything above is verified against the disassembly
  only. No new capture coverage is claimed.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `cargo test --release -p sims-vm --no-fail-fast`, both with every
  `SIMS_*` variable unset and with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the
  five scenario captures set. Every pinned hash is bit-exact.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
