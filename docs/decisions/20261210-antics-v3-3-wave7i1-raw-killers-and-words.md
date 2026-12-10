# `sims-antics`: `.antics` v3.3 Wave 7I-1: `raw {}` Killers and Two Verified Engine Words

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - **Lowering:** `v2/lower/lvalue.rs` (`read_lvalue`: the stack object's `sprite_flags[N]`
    read in place), `v2/lower/builders/spatial.rs` (`FindLocation::pad`) and
    `v2/lower/tree.rs` (`OBJECT_DATA_WORDS` gains `runs_while_paused`, `SIM_PERSON_WORDS`
    gains `away_badge`).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7i1_raw_killers_and_words.rs`.
- **Builds on:** [Wave 7A-1](20261209-antics-v3-3-wave7a1-option-try-and-fields.md) (the
  `object_version` word, the model for a verified engine word) and the builder `.pad()`
  modifier `PlaySound`, `Breakpoint` and `PushInteraction` already take
  (`collect_pad_modifier`).
- **Not in scope:** the lifter (`sims-antics-lift`), the lint (`sims-antics-lint`), the
  verifier, `docs/roadmap.md` and open-pack. Section 4 lists what the lifter needs (Wave 7I-2).

## 1. Problem

The pinned corpus (`v101-7g2`, `beh`) still holds 803 `raw {}` blocks. A survey of the
primitives in them:

| In `raw {}` | Blocks | Uses |
|---|---:|---:|
| `set_to_next` | 211 | 257 |
| `create_object` | 118 | 176 |
| `op 0x..` (no builder) | 80 | 110 |
| `push_interaction` | 76 | 82 |
| `flag_test` | 56 | 103 |
| `animate` | 54 | 303 |
| `find_location` | 52 | 71 |
| `scope(35, N)` (has-function) | 44 | 44 |
| `scope(27, ..)` (dynamic sprite) | 28 | 135 |

For each, the question was whether the language lacks a spelling (a compiler change) or the
lifter does not write one yet (a lifter change). This wave makes the compiler changes that hold
up: each is zero-scratch, builds the bytes the `raw {}` form builds, and has corpus sites.

## 2. Kept

### 2.1 A test of `x.sprite_flags[N]` on the stack object reads in place

`x.sprite_flags[i]` is the dynamic-sprite cell, scope 27: the VM reads the stack object's
dynamic-sprite flag at the index in `temp[0]` (sims-vm `memory.rs`). With a literal index, a
read set `temp[0] := N;` and then copied the cell into a `__fdata` local. In a store the copy
folds away (`opt::forward_copies`), so `self.n = obj.sprite_flags[4];` already built the raw
form's bytes; in a test it did not, and the test read the local. The corpus never makes that
copy: its 28 `raw {}` blocks test `scope(27, 0)` in place.

Now a compare operand that is the **stack object's** cell at a **literal** index is tested in
place, after its setup (`lower_cmp_operand` marks the operand, `read_lvalue` reads it), when
the read order allows it. The Expression primitive reads its **right** operand first (sims-vm
`primitives/expression.rs`), and both a sprite read at a bad index and a person read on an
object that is no person fault. So a **left** cell is tested in place only against a constant
right side, which reads nothing; against a cell it keeps its copy, so the sprite read and its
fault still come first (`obj.sprite_flags[2] == obj.person[0]`). A **right** cell is always
read in place: the left operand is already in a local by then (`__cmp_l`), so a constant left
side still costs one (`1 == obj.sprite_flags[2]` keeps `let __cmp_l_0 = 1;`).

```rust
if obj.sprite_flags[2] == 1 { self.n = 1; }
// temp[0] := 2;
// if scope(27, 0) == 1 { .. }        no __fdata
```

The operand reads `temp[0]` and the stack object, which the existing hazard checks already
know (`reads_temp0`, `reads_stack_obj`):

- a compare whose other side reads `temp[0]` snapshots it before the setup
  (`temp[0] == obj.sprite_flags[2]` keeps `let __cmp_l_0 = temp[0];`);
- two sprite cells in one test read the first into a local before the second setup.

Every other read keeps its copy, so its bytes and `.air` do not move:

- a **variable** index (`obj.sprite_flags[k]`). The lifted corpus spells such tests with
  that copy; reading them in place changed the bytes of 4 objects. (An index that is a
  `#[temp(0)]` counter or the frame's own `temp[0]` needs no setup and was already read as
  before, in place or not.)
- a cell inside arithmetic (`obj.sprite_flags[2] + 1 == 2`) or on the right of a store
  (`obj.sprite_flags[3] = obj.sprite_flags[2];`): the copy is the local the arithmetic or the
  store's `temp[0]` hazard needs anyway, so an in-place read would rename it and save nothing.

Another object's cell (`h.sprite_flags[2]`) is tested in place when lowering makes `h` the
stack object for the read (a local handle); a handle read through a parameter word
(`h: ObjectId` tree parameter) keeps its `__fdata` copy, as any foreign cell does.

### 2.2 `FindLocation::pad(1, v)`

Find Location's operand byte 1 is the local a `NearLocal` search (flag bit 0) reads (sims-vm
`primitives/find_location.rs`); without that flag the VM never reads it. Thirteen corpus
blocks are `find_location(mode: 1, flags: 2, local: 3)`: byte 1 is 3, read by nothing. The
builder now takes `.pad(1, v)` for it, as `PlaySound` takes `.pad()`:

```rust
FindLocation::new(1).flags(2).pad(1, 3).run();
// find_location(mode: 1, flags: 2) pad(1: 0x03)    the raw form's bytes
```

`.pad(0, ..)` and `.pad(2, ..)` are refused (the mode and the flags are the builder's), and
`.pad(1, ..)` is refused with `.local()` or with flag bit 0, where the byte is read: there it
is the local, spelled `.local(var)`.

### 2.3 `runs_while_paused` (object data word 60)

When the engine refreshes an object's scheduler flags (when it makes the object, on a visit
and when buy mode places it), it copies `data[60] != 0` into scheduler flag 2 (sims-vm
`factory.rs` `refresh_flags`, 0x4457ef). A partial scheduler pass, one made while the game is
paused (global 17) or while globals 19 and 10 are both set, skips any object without that flag
(`tick/scheduler.rs` `IN_PARTIAL`, 0x46d553). So a nonzero word 60 means the object also runs
while paused; the sims-vm test `a_paused_goth_house_wakes_counter_117_at_idle_20000` relies on
it. Only zero and nonzero differ; the word is an `i16`, as `object_version` is, so every
existing use of the cell keeps its type. Corpus: 45 `data[60]` sites in 45 `beh`
files (45 in `strict`).

### 2.4 `away_badge` (person word 87)

The work and school vehicles' away trees set person word 87 to 1 while the Sim is off the lot
and clear it on return. A positive value marks the Sim away: a frozen home and an aborted away
tree bring the Sim back (sims-vm `travel/eligibility.rs` `PERSON_AWAY_BADGE`, read by
0x4ea78c; `people.rs`; `travel/frozen_home.rs`). Corpus: 4 sites in 1 `beh` file (7 in
`strict`). Those sites are in an interaction tree declared without a Sim parameter, where `me`
is the frame's `me` and takes raw cells only (`is_my_ident`), so they keep `me.person[87]`
until the lifter declares the Sim there (§4).

## 3. Ditched

- **A `has_callback` name for scope 35.** Scope 35 is exactly 0 or 1, and
  `!(h.has_function[N] as i16 > 0)` already builds the `raw` form
  `if !scope(35, N) > 0` byte for byte (tested). A second name would only duplicate it.
- **A new name for Find Location mode 2.** It is already `FindLocationMode::AtReference`
  (the object is put at the reference object's position, turned to face it; sims-vm
  `primitives/find_location.rs` `find_in_front`), so there is nothing to add.
- **`CreateObject::pad`** for the `0xffffffff` / mode 255 junk operand (9 uses): no corpus
  site needs it once the lifter spells the real modes, and it would make malformed operands
  writable.
- **New `animate` or `op 0x2c` spellings and a new dynamic-sprite API.** Earlier waves tried
  them and found nothing the existing builders and `sprite_flags[i]` / `set_dynamic_sprite`
  do not already cover.
- **Unverified person words.** Words 19, 28, 35, 59, 66, 75 and 76 appear in scripts only, and
  the VM does not read them in a way that fixes a meaning, so they stay unnamed.
- **In-place reads at a variable index, in arithmetic or in stores** (§2.1): at a variable
  index they would move existing bytes; elsewhere they would only rename a local.

## 4. For Wave 7I-2 (lifter)

What the lifter can now write, or needs to change, to clear `raw {}` blocks:

- **`scope(27, ..)`** (28 blocks, 135 uses): write `x.sprite_flags[N]` for a literal-index
  test or store of the stack object's cell. The 65 `#[temp(0)] let value = N;` bindings (22 files)
  that only feed a sprite index can become the literal `obj.sprite_flags[N]`. The remaining
  blocks need cursor or stack-object tracking.
- **`scope(35, N)`** (44 blocks): lift `if !scope(35, N) > 0` as
  `if !(h.has_function[N] as i16 > 0)`; the lifter currently refuses the `> 0` form.
- **`find_location`** (52 blocks, 71 uses): the 13 `mode: 1, flags: 2, local: 3` blocks can
  lift as `.pad(1, 3)`. The lifter now writes `.local(name)` whenever byte 1 is nonzero; it
  should write `.local()` only with flag bit 0, and otherwise `.pad(1, v)` for a nonzero byte
  and nothing for a zero one (`.pad()` refuses a value the byte already holds).
- **`create_object`** (118 blocks, 176 uses): mostly mode 6 with flags 0, 16 or 32. The
  builder already spells them; the lifter's `spawn_into_stack` gate requires no live cursor,
  and numeric `.flags(16)` / `.flags(32)` should name their `CreateFlags`.
- **`flag_test`** (56 blocks, 103 uses; 93 on a `stack.` cell): `obj.data[N].has_bit(b)`
  already builds them; the blocks need the stack object as a handle.
- **`set_to_next`** (211 blocks), **`push_interaction`** (76) and **`animate`** (54): no
  compiler gap found; they are lifter cursor and pattern work.
- **`runs_while_paused` / `away_badge`:** `lint --fix` proposes `runs_while_paused` for the 45
  `data[60]` sites now (§5). The 4 `me.person[87]` sites need the interaction to declare its
  Sim before `me.away_badge` resolves.

## 5. Measured

- **Corpus bytes** (`v101-7g2` `beh` and `strict`, open-pack; 2,409 objects built, 81 PACK
  entries): every IFF, WAV and PACK entry and every `.air` is identical to the base compiler's
  (0 `.air` lines differ).
- **`check-corpus`:** 0 check, fmt or lint errors on `beh`, `strict` and open-pack. The lint's
  `untyped_engine_field` now proposes `self.runs_while_paused` for `self.data[60]`: 45 more
  files in `beh` (38 → 83 with a `lint --fix` change; warnings 7,000 → 7,045) and 45 more in
  `strict` (14 → 59; 8,344 → 8,389). Nothing else is new. `away_badge` adds no finding (§2.4).
  Open-pack: 0 findings.
- **Tests:** 17 new integration tests: in-place tests and the raw bytes of a test and a store,
  the hazard cases (including the right-operand-first read order), the copies a variable
  index and arithmetic keep, `FindLocation::pad` (the raw form's bytes and its refusals), the two
  words against `data[60]` / `person[87]`, and the scope-35 spelling.
