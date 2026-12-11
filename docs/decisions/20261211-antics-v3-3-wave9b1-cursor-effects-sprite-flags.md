# `sims-antics`: `.antics` v3.3 Wave 9B-1: Cursor Effects, `while let`, Sprite Flags and Event Sinks

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:** `v2/parser/loops.rs` (`while let`, a parser desugar), `v2/parser/stmts.rs`
    (`let_some_stmt` visible to the loop parser) and a doc line in `v2/cursor.rs`.
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave9b1_while_let.rs` (new).
- **Not in scope:** the lift, the lint, the verifier, `sims-vm`, `docs/roadmap.md` and
  open-pack. No corpus file is rewritten. Section 6 lists the lifter's follow-ups.
- **Builds on:** the cursor handles of Waves 7C–7D and 8A-1, `SetToNext::..first()` of Wave
  7G-1, the `let` chains of Wave 7E-1 (also a parser desugar), and the walk and handle surveys
  of Waves 8C-1 and 8C-2
  ([`20261211-antics-v3-3-wave8c1-walks-raw-and-handles.md`](20261211-antics-v3-3-wave8c1-walks-raw-and-handles.md),
  [`20261211-antics-v3-3-wave8c2-for-mut-raw-and-handles.md`](20261211-antics-v3-3-wave8c2-for-mut-raw-and-handles.md)).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Callee cursor-effect signatures | **Discarded** (section 2): a call never moves its caller's cursor. |
| `while let Some(o: Object) = find_best_object(f) { .. }` | **Kept** (section 3): in `beh`, 34 of the 37 find loops build the same bytes with it. |
| Remaining `scope(27, 0)` sprite flags | **No compiler gap** (section 4): today's spellings build the raw blocks' bytes. Left to the lift. |
| Event-sink `Animate` | **Discarded** (section 5): a 0-argument tree has no parameter 0 for the event to go to. |
| Nested `#[temp(k)]` re-binding | **Skipped** (section 5): it needs a scope model for registers. |

## 2. Discarded: callee cursor-effect signatures

`beh` has 2,560 `let x = unsafe { stack_obj };` reads. The plan was a signature for a tree
that leaves an object in its caller's cursor, so the read after the call could name it.
Where the 2,560 reads sit:

| What sets the cursor before the read | Sites |
| --- | --- |
| Nothing in the tree: the tree's entry value | 1,724 |
| A `SetToNext` step, outside a `while` / in a `while` | 328 / 67 |
| A handle `let` (`let o: Object = E;`) | 163 |
| `CreateObject::..spawn()` | 96 |
| A store to `stack_obj` | 90 |
| `find_best_object(..)`: in a `while` / in an `if` / elsewhere | 37 / 12 / 3 |
| Another `stack_obj` read | 26 |
| An `.on(..)` call | 8 |
| `make_new_character(..)` / `find_best_interaction(..)` | 5 / 1 |

None of them follows a tree call. This is not a gap in the census but how the VM works.
`sims-vm` `frames.rs` copies the caller's stack object into the new frame when it enters a
tree, and `pop_frame` throws the callee's frame away, its stack object with it. A callee can
change only its own copy, so a signature saying a call returns an object in the caller's
cursor would be false for every tree. Only primitives move the cursor (`find_best_object`,
`create_object`, `make_new_character`, `find_best_interaction`, a `SetToNext` step), and the
compiler already models each of them (`prim_schema.rs`, `v2/cursor.rs`).

## 3. Kept: `while let Some(p) = init { body }`

The largest group of producer reads is the `find_best_object` loop. The lift writes it today as:

```rust
while find_best_object(dirty) {
    let o: Object = unsafe { stack_obj };
    o.in_use = 30;
}
```

Rust's own form for this loop is `while let`, which the compiler now takes:

```rust
while let Some(o: Object) = find_best_object(dirty) {
    o.in_use = 30;
}
```

**Meaning.** The parser reads `while let Some(p) = init { body }` as what Rust defines it to
be:

```rust
loop {
    let Some(p) = init else { break; };
    body
}
```

The `let`-`else` statement and the `loop` already exist, so every later pass (the cursor
desugar, the handle checks, `#[temp]` bindings, the lint and the lowering) reads the loop
exactly as it reads that spelling. No pass gains a new rule.

- `init` runs at the top of every pass. `p` is bound for that pass's body only.
- With `Some(o: Object)`, `o` is a cursor handle under the rules for
  `let Some(o: Object) = P else { .. };`. So `init` must be a call that leaves the object it
  finds in the cursor (`find_best_object(..)`, `CreateObject::..spawn()`,
  `SetToNext::..first()`). The cursor desugar refuses any other producer, including a walk's
  `.step()`, as it does in the `let`-`else` form; `for o in SetToNext::..` is the walk's form.
- Every `Some(..)` pattern a `let`-`else` takes works as it does on the spelled-out loop:
  `Some(mut o: Object)`, `Some(v)` and `Some(_)` of any `Option` call, and `Some((a, b))`.
  So do a label (`'w: while let .. { continue 'w; }`, which runs `init` again) and
  `#[stack_obj]`, which pins the pattern's handle as it does on the `let`.
- `p` is in scope for the loop only. After the loop, the names in scope are those before it.
- Only `let`, a pattern and `=` open the form. A condition that reads a variable or helper
  named `let` (`while let() { .. }`, `while let as i16 > 0 { .. }`) is still a condition, as
  it was before.

**What it refuses, each with an error naming the fix:**

- a pattern other than `Some(name)`;
- a second link (`while let Some(o) = f() && c`, or `||`, including after an
  `unsafe { .. }` scrutinee): test `c` in the body;
- a `try_lock` guard, including one inside `unsafe { .. }`: take it with `if let` inside the
  loop;
- `cancel_on_abort`, as the keyword or the `#[cancel_on_abort]` attribute. No corpus find
  loop is `cancel_on_abort`, so this version doesn't give the combination a meaning that no
  site would check. The error points to the `loop` spelling, which takes the attribute.

**Span.** The loop's span is the `let`'s, not the `while`'s. The lint's `while_true` reads
the source at a `while true` loop's span to tell `while true` from `loop`. Spanned at the
`let`, the desugared loop is neither, and the lint is quiet. With the `while` span, it reported
34 new findings on the corpus.

One side effect: the lint's `unused_label` looks for a loop's label just before the loop's
span. On `'l: while let ..`, it finds `while` there instead. It still reports the unused
label, at the `let`, but offers no fix. The fix belongs in the lint crate (section 6).

**Corpus effect (prototype; no corpus file is rewritten):**

- `beh`: rewriting the 37 `while find_best_object(f) { let o: Object = unsafe { stack_obj }; .. }`
  loops gives the same IFF and `.air` for 34. In the other 3, a call that reads the cursor
  sits between the loop's head and a nested read. The handle checks refuse those 3 soundly,
  as they refuse the `let`-`else` spelling.
- A further rewrite, renaming `unsafe { stack_obj }` reads to the handle in find loops whose
  body has no other producer, adds 4 `beh` loops and 41 of 80 `strict` loops. In the other
  `strict` loops, 27 build different bytes and 12 hit a raw block naming the cursor. Those stay
  as they are.
- `check-corpus` on the rewritten files: 0 failures, 0 unformatted, no lint-fix changes, and
  the same lint findings as before.

## 4. Sprite flags: no compiler gap

`beh` has 135 `scope(27, 0)` sites in 6 files (`strict` has 511 in 47). All of them sit in
raw blocks that write the index into `temp[0]` between flag stores:

```text
unsafe {
    temp[0] = 0;
}
raw {
    if local[1] == 1 {
        scope(27, 0) := 1;
        temp[0] := 1;
        scope(27, 0) := 0;
    } else { .. }
}
```

`obj.sprite_flags[i]` addresses scope 27. With `temp[k]` or a `#[temp(k)]` binding as the
index it is `scope(27, k)` with nothing staged. Both of these spellings build the `.air` of the
store and the block byte for byte (checked on the largest of the 6 files, with 0 lint findings):

```rust
#[temp(0)]
let mut index = 0;
if unsafe { local[1] == 1 } {
    obj.sprite_flags[index] = 1;
    index = 1;
    obj.sprite_flags[index] = 0;
} else { .. }
```

The second spelling keeps the `temp[0] = 0;` store and writes the block as
`unsafe { obj.sprite_flags[temp[0]] = 1; temp[0] = 1; .. }`.

The raw blocks are the lift's structural fallback for these trees, not a missing form, so the
compiler gains nothing here (section 6).

## 5. Discarded and skipped

**Event-sink `Animate`.**

- The candidates are the raw Animate nodes that read no event local: 15 per object, in 2
  objects per mode (14 blocks). Their byte 2 is 12, their flags are 0 (no 0x20) and they take
  2 events, all in trees that declare no arguments.
- Without flag 0x20, Animate stores an event in parameter 0 (`sims-vm` `animate.rs`
  `store_event`). `frames.rs` sizes the parameters to the tree's argument count, so a
  0-argument tree has no parameter 0, and the store fails with native error 8.
- A sink form would have to name a parameter that does not exist and pad a byte that nothing
  reads. Dead-byte pads are already on the list of forms not to attempt. A tree that does
  declare the argument already has `Anim::new(id).events(n).play()`.

**Nested `#[temp(k)]` re-binding (4–5 sites).**

- The sites bind `temp[k]` again inside an outer binding of the same register whose name is
  still read afterwards. `check_binding` (`v2/temp_bindings.rs`) refuses this, because the
  inner `let` overwrites the register the outer name reads.
- Accepting it soundly means letting an inner binding shadow a register for its block and
  then refusing every outer read until the outer name is stored again. That is a scope model
  for registers, beside the one for names: too invasive for 4–5 sites, so the existing
  refusal stays.

## 6. For the lifter

- Write `while let Some(o: Object) = find_best_object(f) { .. }` for the 34 `beh` find loops
  that build the same bytes. Also write it for the renamed loops (4 in `beh`, 41 in `strict`),
  checking each one by its bytes as the prototype did.
- Replace the `scope(27, 0)` raw blocks with the `#[temp(0)] let mut index` spelling of
  section 4, where the block's other nodes lift.

For the lint (outside this wave's scope): `unused_label` should step back over `while` from
a `while let` loop's span (the `let`) to find the label, so the unused label gets its fix as
on other loops. `while_true` keeps reading the `let`.

## 7. Verification

- **Byte identity:** IFF, WAV, PACK and `.air` match `main` for `v108-8c2/beh`,
  `v108-8c2/strict` and `open-pack/objects`.
- **Corpus checks:** `check-corpus` on all three.
- **Tests:** the new integration tests check:
  - byte identity with the lift's loop and with the `loop`-`let`-`else` spelling;
  - labels with `break` and `continue`, a nested loop, `Some(mut o: Object)` and an `Option`
    helper;
  - the refusals for `cancel_on_abort` (keyword, attribute, labelled), a second link, a
    pattern other than `Some`, `try_lock` and a `.step()` producer;
  - the loop's span;
  - the review regressions (section 8).

  Also run: fmt, workspace clippy, docs with and without private items, the `sims-antics`,
  lint, lift and verify tests, the open-pack specs, and `check_repository.py --history`.

## 8. Review

GPT-6.2 Sol reviewed the first version. It found that the accepted forms build the same bytes
as their `loop` spelling, and that the formatter round-trips them. Its findings and what was
done with each:

- **The pattern's name stayed in scope after the loop.** A module constant `N` read after
  `while let Some(N) = ..` was taken for the variable.
  - Fixed: the parser restores the names in scope after the loop.
  - Test: `the_binding_goes_out_of_scope_after_the_loop`.
- **Conditions reading a variable or helper named `let` were taken for the form.** This
  covered `while let() { .. }`, `while let as i16 > 0`, `while let cancel_on_abort` and the
  labelled `#[cancel_on_abort]` path.
  - Fixed: only `let`, a pattern and `=` open the form.
  - Test: `a_condition_named_let_is_still_a_condition`.
- **A second link after an `unsafe { .. }` scrutinee gave a bare parse error.** Fixed: the
  scrutinee ends before `&&` / `||`, as an `if let` link's does, and the one-link error names
  it. Tested in `a_while_let_takes_one_some_link`.
- **A `try_lock` inside `unsafe { .. }`.** The compile parse already refused it. The
  source-keeping parse used by the formatter and the lint now refuses it too.
- **`unused_label` offers no fix on a labelled `while let`.** This is in the lint crate,
  outside this wave's scope. It is recorded in sections 3 and 6.
- **Documentation.** The ADR now lists `Some(_)` and tuple patterns, and the sprite example
  shows the `temp[0] = 0;` store before the raw block.
- **Missing tests.** Added: `Some(_)`, `#[stack_obj]`, and a `continue` to a labelled
  `while let` from a nested loop.
