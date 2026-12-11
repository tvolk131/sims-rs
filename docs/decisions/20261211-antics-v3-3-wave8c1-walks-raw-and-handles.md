# `sims-antics`: `.antics` v3.3 Wave 8C-1: Resuming Walks, Raw Blocks and Cursor Handles

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:** `v2/ast.rs` (`ForEachIter::SetToNext::is_mut`), `v2/parser/loops.rs`
    (`for mut`), `v2/cursor.rs` (the walk desugar and the handles a body may move) and
    `v2/cursor/mut_walk.rs` (new: the back-edge rule).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave8c1_for_mut_walks.rs` (new).
- **Not in scope:** the lift, the lint, the verifier, `docs/roadmap.md` and open-pack. No
  corpus file is rewritten in this wave: Wave 8C-2 (lifter) writes the new form where it builds
  the same bytes (section 5).

## 1. Problem

The survey of the v106 corpus (`v106-8b1`, 1,191 objects per mode) looked at three shapes that
still read like the VM rather than Rust:

1. **Resuming `SetToNext` walks.** `beh` has 1,211 `for o in SetToNext::X(..)` walks and 1,092
   `while SetToNext::X(..).step(..)` loops. Most of the loops are a walk written by hand
   because the body moves the cursor or reassigns the handle:

   ```rust
   obj = 0;
   while SetToNext::X(..).step(&mut obj) {
       ..
       obj = obj.attr[3];   // or a call that moves the cursor
       ..
       obj = saved;         // back to the walk's object
   }
   ```

   147 such loops in `beh` (123 in `strict`) start from a `x = 0;` reset of a `let mut`
   handle. `for o in` refuses them: a `for` binding is not reassignable, and its body may not
   move the cursor.
2. **`raw {}` blocks.** 553 in `beh` (309 `if`-headed, 99 `while`-headed, 55 holding an
   Animate).
3. **`stack_obj` handle sites.** About 5,043 `unsafe { stack_obj = .. }` blocks holding only a
   cursor store, and 1,898 `let obj: Object = unsafe { stack_obj };` reads.

## 2. Kept: `for mut o in SetToNext::X(..)`

```rust
#[stack_obj] 'l: for mut obj in SetToNext::X(..) {
    ..
    let s = obj;
    obj = obj.attr[3];
    ..
    obj = s;
}
```

desugars, as `for o in` does, to `stack_obj = 0; 'l: while SetToNext::X(..).step([&mut
stack_obj]) { let mut obj: Object = stack_obj; .. }`, so it builds the bytes of the loop it
replaces. The binding is a mutable cursor handle (Wave 6C's `let mut o: Object`): the body may
reassign it, step it and move the cursor.

### 2.1 The back-edge rule

The step goes on from the object the cursor holds when a pass ends. A Rust `for mut` binding is
the loop's value, and reassigning it leaves the iterator where it was. So the compiler takes a
`for mut` walk only where **every path that goes round** (the end of the body, a `continue` of
the walk, from any depth) leaves the walk's object in the cursor. The step then goes on from
it, as the iterator would. Paths that leave the walk (`return`, `break`, a `break` of an outer
loop) are not checked. Otherwise:

> a pass of this 'for mut' walk can go round with the cursor on another object than the one the
> walk found, and the walk's step goes on from the object the cursor holds: put the walk's
> object back in 'o' ('let s = o;' .. 'o = s;') on every path that goes round, or walk with
> 'while'

The rule is a forward pass over the body that tracks:

- **the names holding the walk's object:** `o` until it is reassigned or stepped, plus each local
  that copied it (`let s = o;`, `s = o;`, `s = stack_obj;` while the cursor holds the walk's
  object, or a copy of a copy);
- **whether the cursor holds `o`, and whether it holds the walk's object.**

Joins intersect the copies and AND the cursor facts. A loop in the body goes round until its
state settles. A jump drops the names of the scopes it leaves.

A copy is forgotten where the rule cannot follow its word:

- **a plain `let`:** a write by name; a frame write by number (`local[N] = ..`, `param[N]`); a
  call of an inline helper holding raw code;
- **`#[slot(N)] let`:** also a write or binding of another name on the same `local[N]`;
- **`#[temp(N)] let`:** also any statement that calls anything (a call may write `temp[N]`),
  and `temp[N]` or another name on it being written.

A copy is only taken in a local bound one way in the body (not also a pattern, a loop
binding, a guard or a closure parameter).

The cursor's facts are cleared by a statement that moves the cursor (Wave 6C's `moves_cursor`) or
that names another handle bound in the body. `o = E;` puts `E` in both; `stack_obj = E;` puts it
in the cursor only. A read of `o` where the cursor no longer holds it puts `o` back (as the
compiler's cursor allocator does).

The rule refuses outright, with a message each:

- a raw block in the body;
- a guard (`on_drop`, `try_lock`);
- `o` bound again (`let o`, `if let Some(o)`);
- a `break`/`continue` inside an expression block or closure;
- `for mut` on anything other than `SetToNext` (`'for mut' binds a mutable cursor handle, so it
  walks 'SetToNext::X(..)' only`);
- `for mut _`.

The outer-handle refusal of `for o in` (a handle bound outside the walk named in its body)
holds for `for mut` too.

### 2.2 Measured

Each class-1 loop was rewritten alone, as `[#[stack_obj]] ['l: ]for mut x in SetToNext::X(..)
{`, then built and compared with the original tree's bytes:

| | `beh` | `strict` |
|---|---|---|
| sites | 147 | 123 |
| same bytes | **110** | **89** |
| refused by the back-edge rule | 24 | 25 |
| refused otherwise (`o` bound again, cursor reads, raw code, an `i16` `Rel` local) | 11 | 8 |
| other bytes | 2 | 1 |

("Same bytes" means the same `.air` from `expand`.) The three "other bytes" sites also build
other bytes as the scoped `{ let mut x: Object = 0; while .. }` form. There, the cursor
allocator saves the scoped handle in a frame local the original never used. The difference
comes from the scoping, not from `for mut`, and the lifter must compare per site
(section 5).

The 24/25 back-edge refusals are walks that genuinely resume from another object:

- fence-type walks that go on from a neighbor tile (`continue 'l` after moving to `beside`/`on_tile`);
- walks that, on one branch, go on from `obj.attr[3]` without restoring;
- a neighbor walk restored by a computed value (`obj = obj.neighbor_id`), which is not a copy.

A `for mut` would hide the resume, so these stay `while` loops.

The positive tests compare `for mut` with the `unsafe { stack_obj = 0; while .. }`, unflagged,
scoped-`let mut` and `for o` forms. They cover `return`/`break` exits, a `continue` after a
restore, a labelled `continue` from a nested loop, a copy of a copy, `stack_obj = s`,
`#[temp(1)]` and `#[slot(2)]` copies, and a re-read of `o` after another handle.

The negative tests cover:

- a path that goes round unrestored: plain, one-branch, `continue`, `continue 'w`;
- stepping `o`;
- naming another handle;
- a cursor copy taken too late, and a last `stack_obj = 3`;
- a copy written by `=`, `set_bit`, `+=`, `local[0] =`, a call (a temp copy), `temp[1] =`, or a
  second `#[temp(1)]` binding;
- a copy shadowed in a scope;
- `o` bound again, raw code, `for mut` over a range, `for mut _` and `for mut self`.

Corpus parity: 0 IFF, `.air`, WAV and PACK diffs against `main` (`705197f6f`) across `beh`,
`strict` and open-pack, which spell no `for mut` yet. check-corpus reports 0 check, fmt and
lint errors on all three.

## 3. Discarded

- **An Animate `.pad()` modifier for the 14 raw Animate blocks per mode** (7 in each of two
  pet-social objects). These blocks write operand byte 2 without flag `0x20`, and the VM reads
  that byte only under `0x20` (`sims-vm` `primitives/animate.rs`: events then go to parameter 0).
  - The `.air` pad check refused the modifier, since byte 2 is an operand the primitive reads.
  - Teaching `canon.rs` that byte 2 is a pad without `0x20` got past the check, but the
    named `animate` form then builds other bytes in `beh`. It shows the parameter-0 event
    store to frame analysis, which changes the tree's argument count. In `strict` it is refused
    outright ("declares 0 args but requires at least 1").

  Both changes were reverted. The blocks stay raw until an event-sink form keeps the tree's
  declared argument count (Track 8).
- **`.after(o)` / `.from_cursor()` resuming walks:** they read an outer handle, or the cursor
  implicitly, at the walk's head. A `for` header would hide where the walk starts. Not a
  Rust-like win.
- **Negated `while !X.step(&mut obj) {}` searches:** already a Rust `while` with an empty body.
  A `for` form would add a binding.
- **Raw `0x0002` blocks with odd scopes and `0x0012` blocks with garbage operands:** they are
  ABI boundaries (the bytes are what the original tools wrote, and no typed form describes
  them), so they stay raw.
- **Unflagged walks (`unsafe { stack_obj = 0; } while X.step() {`)**, 12 sites in one object
  family. As `for mut`, 6 are refused because the body binds `let obj: Object = unsafe {
  stack_obj };` again, and 6 because a nested reset resumes another object.
  Shadowing `o` inside a `for mut` is refused on purpose, since it is where the back-edge rule
  would lose track. The lifter must first name the inner value otherwise (section 5).
- **Unflagged `loop { if !X.step() { return; } let obj = stack_obj; .. }` walks:** a Rust
  `for mut` without `#[stack_obj]` covers those whose exit is the walk's end. The `return`
  exits are a lift shape (section 5), not a compiler gap.

## 4. Raw blocks and handle sites

No compiler change in this wave removes a raw block or an `unsafe { stack_obj = .. }` site
byte-exactly. The forms they need already exist (`scope(..)`, `local[N] :=`, `stack.attr[N]`,
`stack.person[N]`, `stack_obj = self.id`). The lift does not yet write them. They are listed
for Wave 8C-2.

## 5. For Wave 8C-2 (lifter)

1. **`for mut` walks:** rewrite each `x = 0; [#[stack_obj]] while SetToNext::X(..).step([&mut
   x]) {` whose body passes the back-edge rule. That is 110 `beh` and 89 `strict` sites, each
   byte-checked; 3 sites build other bytes when scoped (section 2.2).
2. **The `unsafe { stack_obj = 0; while ..step(&mut stack_obj) }` handle form:** the same
   rewrite with `stack_obj` as the handle.
3. **Unflagged walks:** rename the inner `let obj: Object = unsafe { stack_obj };` (12 sites),
   then try `for mut`.
4. **Raw Animate blocks with `0x20`:** `event_local(0)` under `#[frame(locals = 0)]`
   (23 sites).
5. **Raw blocks with typed forms:** `scope(27, 0)`, `stack.attr[N]` flag tests, `local[N] :=`
   and `stack.person[N]`.
6. **`unsafe { stack_obj = self.id; }` / `= slot_N` cursor stores** (about 5,043 blocks) as
   handle assignments where a `let mut` handle already holds the value.
7. **`let obj: Object = unsafe { stack_obj };`** (1,898 sites) as a handle binding of the walk
   or call that set the cursor.

## 6. Review

One review round (GPT-6.2 Sol). The reviewer wrote 79 probe programs against the CLI before the
run ended early. Every accepted probe was then checked against its lowered `.air`. One real
issue was found and fixed with tests:

1. **An inline helper writing a frame word by number** (`fn clobber(&mut self) { unsafe {
   local[0] = 77; } }`) is lowered into the walk's frame, so it can overwrite a copy of the
   walk's object. The rule forgot copies for a raw helper but not for this one. `MovingFns` now
   also names the helpers that write `local[N]`/`param[N]`, directly or through another helper
   (to a fixed point, as for raw helpers). A call of one forgets every copy. The tests cover a
   plain copy, a `#[slot(0)]` copy and a helper reaching the write through another helper.

Not changed: statements after a `break`/`return` in the same list are not checked (the
`continue` inside an expression there is unreachable and builds nothing). The other accepted
probes were confirmed correct:

- a read of `o` restoring the cursor in a loop condition;
- a `#[temp]` copy across arithmetic the compiler stages in frame scratch;
- range loops and Animate event loops in the body;
- a raw block before the walk.
