# VM Primitive Edge-Case Parity Pass 3: Make New Character, UI Effect and Generic Sims Call

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/primitives/make_character.rs`
  - `crates/sims-vm/src/primitives/ui_effect.rs`
  - `crates/sims-vm/src/primitives/generic.rs`
  - `crates/sims-vm/src/primitives/generic/outfit_editor.rs`
  - `crates/sims-vm/tests/interpreter/` (`make_character.rs`, `portrait.rs`,
    `ui_effect.rs`, `services.rs`, `neighbors.rs`, `outfit_editor.rs`)
  - `crates/sims-vm/tests/integration/generic_routines.rs` (the residual list)

Every `Trap::Unsupported` site in the four modules was audited against the
1.91 executable. A guard is closed only where the disassembly fixes the
behaviour. It is kept where the original has undefined behaviour (a null or
undefined pointer, memory outside a table), where the port does not model
what the original reads, or where the behaviour is not verified.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. No saved or wire
type changes. Every closed path used to fail loudly, so no recorded run
reaches it, and strict recordings, Scenarios 1–4 / 3B, `wire_golden` and the
ratchet are unchanged. One answer that used to succeed changes: routine 31
for an unnamed gender now counts cat entries (code 5) where it used to count
none, so custom content that calls it with cat bodies present sees a
different temp 1. The stock install makes no routine 31 call (see the
2026-11-27 outfit editor ADR's install scan).

## Make New Character

### Closed: a template byte past 2 with a non-negative age (`0x44afa6`)

Before this change, the port failed loudly when the template byte (the
species) was not 0, 1 or 2. In the original:

- `0x44af6f..0x44afa6`: only bytes 1 and 2 clear the child flag
  (`0x44af89`). Any other byte keeps the flag from the age, as byte 0 does.
- The gender code passed to `0x40ce41` is the handler's first argument
  (`edi = [ebp+8]`, `0x44afa6`). That argument is a pointer, so it is never
  0 to 5, and `0x40ce41` takes its default (`0x40ce9f`): `[ebp+0xc]`, the 0
  pushed at `0x44aff1`.
- `0x58767c(0xd, NULL)` → `0x4703ad` tests for null and writes an empty
  gender string.
- `0x40ccac` maps a string it does not know to gender code 5
  (`0x40ce27..0x40ce3c`).
- At `0x44b00c` a template byte that is not 0 to 2 gives a head count of 0.
  Code 5 takes the pet branch at `0x44b051` with cat suits, through
  `0x44b02c`.

The port now writes an empty gender row and takes the cat path for any byte
past 2: the cat body count and the cat suit pick. The template, the lot
draw, the declined word and global 34 follow as they do for a cat. The
skeleton is picked from the child flag, as for byte 0.

Test: `a_template_byte_past_two_makes_a_person_type_on_the_cat_path` covers
bytes 3 and 255, both sexes, adult and child ages, the dialog's answer, no
cat suits (`Ok(false)`) and skin 9 (native error 0x3b).

### Kept (15 sites)

| Site | Address | Why it is kept |
| --- | --- | --- |
| local check wrapper | `check_local` | A shared scope check, not a Make New Character edge case. Making each local's check lazy (skin and sex read only on their paths) is possible but not done. |
| negative age, not a person definition | `0x457f76` → `0x40934b` | null dereference |
| negative age, pet or unnamed gender (code 5) | `0x40d408`, `0x40d42e` | null head list dereference |
| cleanup of live clones | `0x426fcd` | Deleting live lot objects of the cloned GUID is not ported. `0x426fcd` first tests `0x423f30` (`[+0xb4] & 0xc == 4`), which is not verified for a fresh clone. |
| template not registered | `0x426335`, `0x44aec1` | On clone failure `0x4260e1` never writes its output, and `0x44aebe` reads the slot; `0x634cd4` leaves a code address there. The result is a fixed pointer that means nothing. |
| template with no record | `0x426335`, `0x44aec1` | as above |
| several definitions | `0x42571f` | which definition the record links to is not ported |
| shared file | `0x47249d` | every definition in the copy gets a new GUID; not ported |
| no file number free | `0x4262c0`, `0x44aec1` | undefined pointer |
| new GUID collides | `0x43bda9` | re-registering over another type is not ported |
| wardrobe order | — | needs the install's native-ordered wardrobe |
| suit names unread (×2) | — | install data the port did not read |
| catalog unreadable (×2) | — | install data the port did not read |

## UI Effect

### Fixed: a placement that faults on every tile (`0x4e9652`)

Before this change, a check-tree fault while making a person for a portrait
or an effect could report the camera-dependence message (`0x4e96dd`) even
when every tile faulted the same way. The original has no try block around
the make (`0x4e9652`), so the fault goes through.

- Candidates and Starts now keep each tile's `Result`.
- When every tile ends the same way (the same lot and cells, or the same
  fault), the port takes that outcome. A fault is passed on with
  `0x4e9652` in its message.
- When the tiles differ, the port still reports camera dependence.

`same_outcome` and `alike_or_same_fault` compare outcomes. Each tile's
fault is kept as a `TileFault`: the trap plus, for a script fault, the
object and the tree and node it happened at. Two tiles that fault with the
same trap at different nodes therefore differ, and fail loudly.

Tests:

- `runs_from_different_tiles_agree_only_when_they_end_alike` (unit test of
  the generic comparator).
- `ui_effect_passes_on_a_tile_fault_only_when_every_tile_gives_it` runs UI
  Effect (opcode 34) with no view centre across two rooms, with a PLACED
  callback that faults on every tile (passed on, no `0x4e96dd`), only in
  room 1 (`0x4e96dd`), or at a different node per room (`0x4e96dd`).
- `a_portrait_whose_removal_faults_on_every_tile_passes_the_fault_on` runs
  the same case through Dialog, which has its own tile loops.

**Residual.** Dialog's portrait fallback (`dialog.rs`, out of this pass's
scope) keeps its own Candidates/Starts loops and comparison. They were not
changed here.

### Kept (10 sites)

| Site | Address | Why it is kept |
| --- | --- | --- |
| suit binds HEAD (×2) | `0x4e7824` | not known for the type or a runtime-made type |
| global 34 read | `0x45412b` → `0x4541d5`/`0x4541db` | writes through null or stack-corrupting object +0x128 |
| refresh pending changed (×3) | `0x4e9652`, `0x58da2c` | animator +0x109 refresh is not modeled mid-make |
| fault inside the make | `0x4e9652` | passed on as unsupported; the port's make is not transactional |
| view centre (×2) | `0x4e96dd`, `0x4347d1`/`0x4347f0`, `0x4a677c`, `0x4a7b58` | the tile depends on the camera |
| tiles disagree | `0x4e96dd` | camera dependence (see above) |

## Generic Sims Call

The dispatcher (`0x44f7b0`) bounds the routine with `cmp eax, 0x2b; ja
0x45141f` on the sign-extended word (an unsigned compare) and jumps through
the table at `0x45143a`. The default result is 1 (`[ebp-0x30]`).

### Closed

- **7, numbers past 43, and negative numbers.** These go to `0x45141f`
  (the table's entry for 7 and 22, and the `ja`), which throws native
  error 0x2a. Routine 22 keeps its earlier message.
- **41.** The table sends it to `0x44f7f0`, so it does nothing and takes
  the true branch.
- **37** (`0x4511a2..0x4511ff`). The stack object goes through the lot's
  object table by place plus one and is cast to a person
  (`0x635abe`). Missing, out of range, a null slot or not a person → native
  error 0x1c. Nothing else happens; the routine takes the true branch. It
  reuses `stack_person`, now `pub(super)`.
- **16** (`0x44fea8..0x44ff69`). The running object is cast to a person
  (0x1c otherwise), and the editor loads (`0x408b3b`, `0x409315`). With the
  body count (`0x40d077`) not 0, `(place(row 1) or -1) + 1` modulo the count
  (`0x40d0a4`, `cdq; idiv`) is written into row 1 without committing
  (`0x40d10b` with 0). The commit then runs with `count != 0`
  (`0x44ff2c..0x44ff38`, `0x409492`). With no bodies, the commit with 0
  puts back the strings as loaded, as for routine 31. Either way
  `0x45810c(1)` then runs on the person's type (`0x44ff3d..0x44ff45`): a
  type in the interface's person table (`listed_person_type`) has its
  portrait dropped and marked dirty (`0x4eb0eb`, `0x4e895e`), as a write of
  person data word 68 does. The control-panel redraw (`0x4ceceb`) is
  presentation.
- **Outfit editor gender code** (`0x40ccac`). Row 12 names gender codes 0
  to 4. Any other string, an empty or missing row included, is code 5
  (`0x40ce27..0x40ce3c`; a null row reads as empty at `0x46f754`). The
  port's shared `profile_gender_code` answers -1 there; the editor now maps
  that to 5. Code 5's body list is a cat's (`0x408bf5`), so no gender
  leaves the body list null, and the two guards in routines 24/29/30 for
  a null body list are gone (closed, not kept).
- **38** (`0x451204..0x4512fa`).
  - Temp 0 becomes 0. If it was 0, the routine takes the true branch.
  - Otherwise it loads STR# temp 0 of the running code's file (`0x47028b`)
    and reads string `temp 1 + 1`, a 16-bit sum, counting from 1
    (`0x4704fa`: 1 to count, else null).
  - For a missing table, `0x46fae6` gives count 0: the constructor
    `0x46fbad` zeroes +0x60/+0x64.
  - No string: temp 0 = -1 and the false branch (`0x451261..0x451276`).
  - Otherwise it reads up to seven runs of ASCII digits
    (`0x4512a8..0x4512e2`), each a wrapping 32-bit decimal sum stored as 16
    bits in temps 1 onwards, skipping one character after each run or
    non-digit. Temp 0 becomes the count; true branch.
  - Legacy CST tables and unported loader paths still fail loudly through
    `string_table`.
- **13** (`0x44fdd6..0x44fe1d`). The stack object must be in the lot's
  object table (native error 0xa). Then `0x444306` (`drop_references`) runs
  on it, and the routine takes the true branch. The install's callers set
  the stack object to the running object first, so the running object is
  skipped. The running person's action is compared before and after the
  broadcast; a cancel that ended or replaced it fails loudly (kept, below).
  A cancel that restarts the running thread is already caught by the
  interpreter's thread-place check.
- **33** (`0x450f8a..0x45100f`). This is routine 4 with the family that
  temp 0 names (`0x425d69`: the first family in the neighborhood's list
  whose +0x10c equals temp 0).
  - No record → 0x37 (`0x450fbd`).
  - No family → false (`0x450fd3`).
  - Otherwise leave, then routine 4's join tail (`0x450ffb` → `0x425f66`).
  - Temp 0 of 0 names the list's family 0, which the loader always adds to
    `world.families`. While global 9 is 0 that family is also the one the
    game holds, so routine 4's check applies (`hold_family_zero`).
  - `join_family` is factored into `stack_record`, `hold_family_zero` and
    `join_family_with_id`. Routine 4 runs the same code as before.
- **Leave/join before a failing visitor pass.** Routines 4, 6 and 33 run
  the visitor pass (`0x42a2b4`) after changing the roster. If the pass
  would fail (global 9 names a family that is gone, or is 0 with no held
  family), the port used to leave a half-done leave or join behind the
  fault. `visitor_pass_can_run` now makes the pass's checks just before the
  first change. The false branches before it are unchanged.
- **Tile turn, used by 12** (`turn_tile`, `0x434f58`, table `0x6de86c`
  built by `0x407704`).
  - The index is `((rotation - 1) * 64 + x) * 64 + y`, unchecked, from the
    signed bytes.
  - `0x40770e..0x4077a4` fills all 3 × 64 × 64 entries.
  - An off-lot tile whose index is still in the table reads that entry:
    tile `(index / 64 % 64, index % 64)` turned by rotation
    `index / 4096 + 1`.
  - Only an index outside the table still fails loudly.

The install scan's residual list (`generic_routines.rs`) drops 13, 33, 38
and 41.

### Kept

| Site | Address | Why it is kept |
| --- | --- | --- |
| routines 0, 8, 9 | `0x44f7da..0x44f7eb` → `0x429c7d` | neighborhood file I/O |
| routine 5 | `0x44fce6` | family +0x118/+0x11c not modeled |
| routine 27 | `0x450c45` | second house (+0x13c) not modeled |
| routines 34, 36 | `0x451014`, `0x4510a8` | interface camera |
| routine 1 | `0x44f804` | complex swap not ported |
| routines 4/18/26/32 with global 9 at 0 | `0x4282a2` | the held family (game +0x10) is not kept; `0x4282a2` is unreachable |
| routine 26, family 0's first member off the lot | `0x450764` | null dereference |
| routine 32 placement | `0x450d65` | null |
| routine 33 with temp 0 at 0 and global 9 at 0, held roster differs from family 0 | `0x425d69`, `0x4282a2` | which family the game holds is not kept (as routine 4) |
| routine 13, running person ends its own action | `0x45e814`, `0x45ec3d` | Fails loudly when the running object is a person that uses the stack object, or whose running action names it as target or icon. The original resets or ends the thread mid-primitive, which the port's frames do not model. |
| routine 13, a cancel deletes the running object | `0x444306` | fails loudly |
| routine 13, a cancel ends or replaces the running action | `0x444306`, `0x45e814` | the action is compared before and after the broadcast; the frame cannot carry on |
| routine 13 faults | `0x444306` | a fault inside `drop_references` is passed on as unsupported |

Tests:

- `services.rs`:
  - `generic_call_41_does_nothing`;
  - `generic_call_7_and_numbers_past_the_table_throw_0x2a`;
  - the three `generic_call_13_*` tests;
  - the three `generic_call_38_*` tests;
  - `generic_call_12_off_the_lot_reads_the_neighbouring_table_entry`.
- `neighbors.rs`: the three `generic_call_33_*` tests and
  `a_join_the_visitor_pass_would_fail_changes_nothing`.
- `outfit_editor.rs`: the four `generic_call_16_*` tests (including the
  portrait reset and an unnamed gender cycling cat bodies),
  `generic_call_37_only_checks_the_stack_object_is_a_person`, and the two
  unnamed-gender `generic_call_31_*` tests.

## Residuals

- Routine 13 is verified from the disassembly only. No capture holds a
  routine 13 call.
- Routine 38's file is the running code's file, through the frame's
  resource (`[ebp+8]+0xc`, `0x47536b`, its method 0). This is the same file
  `string_table` uses for Dialog; the vtable call is not traced.
- Routine 16's control-panel redraw is not emitted as a UI effect.
- Routines 24, 29, 30 and 31 also end in `0x45810c(1)` natively; the port
  does not reset the portrait there. That is older behaviour, left alone
  in this pass so that recorded runs that reach those routines keep their
  hashes.
- Routine 13's after-the-broadcast action check has no synthetic test: no
  fixture makes another object's cancel end the running person's action
  without also tripping the check made before the broadcast.

### Review round 2 (cap reached): P2/P3 left as residuals

Sol's second and last review found no P0 or P1. These were not fixed in
this pass:

- **P2, UI Effect trials and character names.** Every tile's trial now runs
  even after the first faults. A PLACED callback that makes a character
  writes the live `character_names` cell, which `Cells` does not copy,
  compare or commit, so a discarded trial can leave a name behind. Fix:
  carry `character_names` in the trial's cells.
- **P2, routine 33 order.** With temp 0 and global 9 both 0 and no family
  0 in `world.families`, `hold_family_zero` fails loudly before the
  missing-family false branch (`0x450fd3`) could answer. The loader always
  adds family 0, so this needs a hand-built world. Fix: look up the family
  first, then check the held family.
- **P2, routine 16 with unread wardrobe data.** When the native-ordered
  wardrobe did not load and the fallback texture list is empty, the routine
  counts no bodies and resets the portrait instead of failing loudly. Fix:
  pass on the load error when the fallback cannot build the list.
- **P2, routine 13 re-entry.** The check before the broadcast ignores the
  broadcast's re-entry guard (`letting_go`, `forget.rs`). A Cancel callback
  that calls routine 13 again for the same object, while the outer
  broadcast is still letting go, fails loudly where the nested broadcast
  would skip that person. Fix: honour `letting_go` in the check.
- **P3, routine 13 NaN.** `Interaction` equality treats a NaN attenuation
  as unequal to itself, so a broadcast that changes nothing can trip the
  after-check. Fix: use the VM's bitwise interaction comparison.
- **P3, UI Effect fault location.** When every tile faults the same way,
  the fault passed on keeps only the trap, so its reported place is the
  opcode 34 caller, not the callback's node. Fix: pass on the nested
  fault whole and assert its location in the test.
