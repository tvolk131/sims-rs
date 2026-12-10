# `sims-antics-lift`: `.antics` v3.3 Wave 7I-2: Lifting the `raw {}` Forms Wave 7I-1 Unlocked

*Decided 2026-12-10.*

- **Status:** Accepted
- **Builds on:**
  - [Wave 7I-1](20261210-antics-v3-3-wave7i1-raw-killers-and-words.md): in-place sprite-flag tests, `FindLocation::pad`, and the scope-35 `as i16 > 0` spelling (§2, §4);
  - [Wave 7H-3](20261210-antics-v3-3-wave7h3-mixed-if-live-range-rel.md): live ranges and the post-pass ladder this pass joins.
- **Scope:** `sims-antics-lift` only (`exprs.rs`, `builtins.rs`, `builtin_calls.rs`, the new `sprite_indexes.rs`, `ladder.rs`).
  - `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** as in Wave 7D-2. Strict keeps a rewrite only where the object builds the same bytes. Behavioral also keeps a candidate whose tree is proven equivalent, where every verdict stands as it did and no gated lint rule reports more.

## 1. Problem

Wave 7I-1 gave the compiler the spellings for three forms the lift still wrote as `raw {}`:

- a scope-35 `> 0` test;
- `FindLocation` operand byte 1 when it is not a local;
- a sprite-flag store with a literal index.

The lift did not use them yet:

- **Scope 35.** `if scope(35, N) > 0` stayed raw. The translator spelled only `!= 0` / `== 0` as the `bool` cell `h.has_function[N]`, and `> 0` differs from those for a negative word. In v103-7h3 (behavioral) there were 44 such blocks: 42 `> 0`, 2 `== 0`.
- **`FindLocation`.** Byte 1 was always spelled `.local(var)`. The VM reads that byte only for a `NearLocal` search (flag bit 0). Under any other flag a nonzero byte named a local nothing reads, and the lift refused it (52 blocks).
- **Sprite-flag indexes.** `obj.sprite_flags[N] = v;` lowers to `temp[0] := N;` plus the scope-27 store, so the lift named the index register:

  ```text
  #[temp(0)]
  let mut value = 1;
  obj.sprite_flags[value] = 1;
  if c {
      value = 0;
      obj.sprite_flags[value] = 0;
  }
  ```

  The binding exists only to carry the index. In behavioral there were 95 such sites in 20 files: 44 pinned declarations, 23 unpinned, 28 assignments.

## 2. Decision

### 2.1 Scope-35 `> 0` (`exprs.rs`)

`scope(35, N) > 0`, with `N` in `0..=255` and a known definition handle, lifts as `h.has_function[N] as i16 > 0`. This is the 7I-1 spelling and builds the same node. The negated form comes out as `!(.. > 0)` (or `<= 0` after the later flips). The bool form (`!= 0` / `== 0`) is unchanged. Where no handle is known (inside a cursor loop, `definition_handle()` is `None`), the test stays raw as before.

A padded test keeps its pad, `expr(h.has_function[N] as i16 > 0, 0xNN)`: the plain-compare check behind `expr(.., pad4)` accepts the `as i16` operand. Without that, the strict lift would have written the test without byte 4 and been proven only equivalent.

### 2.2 `FindLocation` byte 1 (`builtin_calls.rs`)

- With flag bit 0 set, byte 1 is `.local(var)`.
- Without it, a nonzero byte is `.pad(1, v)`. This is one of the pads a behavioral tree may leave out (`Translator::pads`); the identity pass gives it back where that makes the tree identical.
- A zero byte is written as nothing.
- A `FindLocation` the decoder wraps in a pad (`find_location(..) pad(i: v, ..)`) keeps every unread byte as `.pad(i, v)`: byte 1 outside `NearLocal`, and bytes 3 to 7. The plain call used to leave them out.
- The local pre-scan (`builtin_local`) counts byte 1 only under `NearLocal`, so an unread byte no longer declares a frame slot.

### 2.3 Sprite-flag index bindings (`sprite_indexes.rs`, ladder after live ranges)

A binding qualifies only where every use of its name in its block is one of these pairs:

- the declaration `let [mut] x = N;` (pinned `#[temp(0)]`, or not pinned at all) followed directly by a same-indent store `h.sprite_flags[x] = v;`;
- an assignment `x = N;` followed directly by such a store;
- the declaration followed directly by an `unsafe {` block whose first line is such a store (the store keeps its block; the declaration goes).

The stored value `v` must read neither `x` nor a temp, because the index setup writes `temp[0]` before `v` is read. Each pair becomes `h.sprite_flags[N] = v;`.

How the rewrite is kept depends on the binding:

- **Pinned binding.** It builds the same bytes, so it is kept in both modes by a joint byte trial (`same_bytes` + `lint_counts_kept`, at most 16 builds).
- **Unpinned binding.** Its local goes away, so it is kept in behavioral mode only, where its tree's proof holds (`behavioral_fixes`).

Anything else leaves the binding as it is. That covers another read, a loop test, a comment between the pair, an assignment in a deeper block, and a pin to another register.

Scopes are read from indentation. A comment line does not end a scope, and a text with a block comment is left alone.

### 2.4 `RemoveObject` in a Sim tree that moves `stack_obj` (`exprs.rs`)

`remove_object(1, ..)` (the stack object) in a Sim tree was always spelled `destroy_self(..)`. That holds only while `stack_obj` stays put. In a Sim tree that moves it, `destroy_self` builds a save of `stack_obj`, a point back at the tree's object and a restore around the node, which needs two frame locals the tree does not have. The `.air` build then failed, and the ladder dropped every wave 2 spelling of the tree.

Until now this showed up rarely, because the statements around such a call were raw for other reasons. The scope-35 spelling (§2.1) lifted one such loop body in full and exposed it. One strict file went from 14 raw blocks to 15 before the fix.

The test now follows the rule `sound_target` and `definition_handle` already use. In a Sim tree that moves `stack_obj`, the node removes whatever the stack object holds, by its handle: `stack_obj.remove(..)`, or the cursor. That file now has 13.

### 2.5 Investigated, left as they are

- **`create_object` (target 4).** Of the 118 behavioral raw blocks:
  - 96 sites are mode 6 (`off_lot`) with no local, a shape the translator already spells.
  - They stay raw for two reasons:
    - The cursor gate: inside a cursor loop, `spawn_into_stack` would move the loop's live cursor, so the gate is correct.
    - Tree-level wave drops: the ladder drops wave 2 after a proof or build failure, and `restore_idioms` gives statements back one at a time.
  - Mode 255 with a pad byte (9 sites) is malformed and stays raw.
  - `CreateFlags` names are already written by the lint.
- **`flag_test`, `set_to_next`, `push_interaction`, `animate` (targets 5–6).**
  - A debug survey of the 40 objects with the most raw blocks (308 of 803) attributed the final raw statements by tree drop level. Most refusals happen under tree-level drops (levels 2–7), not at level 0. For example:
    - `while !animate(..)` refuses at level 7 (`DROP_WAVE3 | WAVE2 | EXTRAS`);
    - `while set_to_next(.., dest: stack_obj)` refuses in a whole tree written `unsafe { stack_obj = 0 }` + raw cursor.
  - A statement-level restore cannot give back a cursor loop's structure. That is a ladder change (a per-loop restore unit) for its own wave.
  - `while !op 0x..` (malformed operands) stays raw.
- **`away_badge` (target 7).** The 4 behavioral sites (7 strict) are in two interaction trees that declare no Sim; there `me` is the frame's runner and takes raw cells only. Declaring the Sim would rename every `me` use in two large trees and pass it at their calls, for 4 stores. They keep `unsafe { me.person[87] = .. }`.

## 3. Results

Full relift v103-7h3 → v104-7i2 (1,191 objects, rebased on main at #948, Wave 7J-1). The `unsafe {` and line counts below include #948's own temp-binding gains; the raw counts are the same with and without it.

- **Behavioral:** 26,206/26,206 proven (2,395 identical, 23,811 equivalent).
- **Strict:** 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different (as in v103-7h3).
- **Both corpora:** `check-corpus` reports 0 failures, 0 unformatted, 0 lint errors and 0 `lint --fix` changes.

| | Behavioral v103-7h3 | Behavioral v104-7i2 | Strict v103-7h3 | Strict v104-7i2 |
|---|---:|---:|---:|---:|
| `raw {}` blocks | 803 | 553 | 11,283 | 10,972 |
| raw with `scope(35` | 44 | 7 | 131 | 97 |
| raw with `find_location` | 52 | 15 | 189 | 147 |
| raw with `set_to_next` | 211 | 93 | 1,148 | 1,043 |
| raw with `create_object` | 118 | 28 | 336 | 235 |
| raw with `flag_test` | 56 | 46 | 338 | 329 |
| sprite-index bindings | 95 | 49 | 44 | 4 |
| `unsafe {` | 26,448 | 26,106 | 32,197 | 32,017 |
| Option trees | 405 | 420 | 260 | 261 |
| `&self` | 7,410 | 7,446 | 6,845 | 6,868 |
| lines | 841,337 | 839,028 | 962,603 | 960,683 |

Most of the drop in the `set_to_next`, `create_object` and `find_location` rows comes from §2.4. A tree whose `remove_object` used to fail its build lost its wave 2 spellings, and now keeps them.

The 49 behavioral sprite-index sites left are all in one tree. Its binding also holds a random roll, so §2.3 leaves it alone. The tree was raw in v103-7h3.

**Per-file floors.**

- **Strict:** 70 files raised a counted form (`unsafe {`, `#[slot(N)]`, `temp[k] =`, `loop {` ..). 68 of them have fewer raw blocks than before: the trees that came out of `raw {}` now count what they hold. The other 2 move the same way on main at #948 without this wave, so they belong to #948.
- **Behavioral:** 59 files moved. 46 of them have fewer raw blocks. One more moves the same way on main at #948 without this wave. The other 12 are this wave's regression, reported here.
  - They are 10 social-interaction files and 2 others. Between them:
    - `unsafe {` rose in 9 files (+2 to +15, net +49 across the 12);
    - `#[slot(N)]` rose by 1 in two files, which each have 3 fewer `unsafe {`;
    - one file has one `&self` fewer, and one has one `me: &Actor` fewer.
  - All 12 come from §2.4. On main, a shared private tree that moves `stack_obj` failed to build in its Sim-method form (the `destroy_self` bug). The ladder then fell back to the inherit form (`me: &mut Actor, #[stack_obj] obj: Object`), which happened to read well.
  - With the bug fixed, the Sim-method form builds, and the ladder's existing order prefers it. In some trees that gains `sim.` names for raw person words. In others it adds `unsafe { stack_obj }` reads, and a caller loses its `#[stack_obj]` handle.
  - Keeping the old shape would mean keeping a spelling that does not build, or changing the ladder's context order. That is out of this wave's scope.

## 4. Review

One Sol round (GPT-6.2 Sol, high) found four issues, all fixed with tests. Each new test fails without its fix. It found no path by which the sprite-index pass could skip its byte trial or proof.

1. **Padded scope-35 tests lost byte 4 in strict mode.** `is_plain_compare` refused the `as i16` operand, so `expr(.., 0xff)` was written without its pad and proven only equivalent. It now accepts the cast (§2.1).
2. **A padded `FindLocation` dropped its unread bytes.** This was already true before this wave; the generic `Padded` path wrote the plain call. The bytes are now written back as `.pad(i, v)` (§2.2).
3. **The local pre-scan counted an unread byte 1.** In a tree with frame locals, the pre-scan could declare slots nothing reads. It now counts the byte only under `NearLocal` (§2.2).
4. **The sprite-index scanner read comments as scope.** A flush-left comment ended a binding's scope early, and a block comment could hide a pair. The first edit fails to compile, so the trial refused it. The second builds the same bytes and changes only comment text, so the trial would have kept it. Both are now refused before a trial (§2.3).

The `RemoveObject` fix (§2.4) came after the review, from the strict relift's one file whose raw count rose. Its unit test fails without it.

The review also tightened two tests. The scope-35 integration test now pins each mode's spelling, and new unit tests cover a Sim tree's `self` handle and an unpinned binding through the behavioral proof.
