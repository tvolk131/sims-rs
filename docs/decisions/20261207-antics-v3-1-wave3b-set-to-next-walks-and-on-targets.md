# `sims-antics`: `.antics` v3.1 Wave 3B: `SetToNext` Walks and `.on(o)` Cursor Targets

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Walks** (§1): `sims-antics/src/v2/{ast,cursor}.rs`, `v2/parser/loops.rs`,
    `v2/lower/{capabilities,cond/last_result,stmt/dispatch}.rs`;
    `sims-antics-lint/src/cursor_walk.rs` (new) and its wiring (`entry.rs`, `lib.rs`,
    `linter.rs`, `walk.rs`, `cursor_handle.rs`).
  - **Targets** (§2): `sims-antics/src/prim_schema.rs` (a `target` column),
    `sims-antics/src/v2/cursor.rs`, and `sims-antics-lint/src/cursor_target.rs` (new).
  - **Lift** (§3): `sims-antics-lift/src/decompile/{polish,ladder}.rs`.
- **Tests:**
  - `sims-antics-lift/tests/integration/v3_1_wave3b.rs` (new).
  - Two expectations move from the step loop to the walk:
    `v2_32_raw_reduction.rs` and `v3_stage2b_cursor_handles.rs`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261206-antics-v3-1-wave3a-prim-schema-and-option-object.md`](20261206-antics-v3-1-wave3a-prim-schema-and-option-object.md)
    (Wave 3A: the primitive schema and `Some(o: Object)`);
  - the v3 Stage 2B cursor handles (`let o: Object = E;`, `#[stack_obj] o: Object`).
- **Not touched:**
  - `open-pack/` and its three Track A test files. Its specs pass unchanged.
  - `sims-game`, `sims-vm` (read for reference only), `Cargo.toml` and CI.
  - MIR cursor allocation, which is Wave 3C.

## 1. `SetToNext` walks, in every mode and with any exit

**Problem.** The behavioral lift wrote a lot's objects as `lot.objects()` style loops only
where an explicit-cursor tree could keep its own cursor. Every other walk stayed the step
loop, its reads of the cursor raw:

```rust
unsafe {
    stack_obj = 0;
}
while SetToNext::guid(GUID).step() {
    let obj: Object = unsafe { stack_obj };
    ..
}
```

**Decision.** A `for` over a `SetToNext` chain walks the cursor:

```rust
for obj in SetToNext::guid(GUID) {
    obj.attr[1] = 2;
}
#[stack_obj] 'w: for _ in SetToNext::all() { .. }
```

- **Meaning.** `['l:] for o in SetToNext::X(..) { B }` is
  `stack_obj = 0; ['l:] while SetToNext::X(..).step() { let o: Object = stack_obj; B }`.
  `#[stack_obj] for` steps with `.step(&mut stack_obj)`, which sets flag 0x80 and is other
  bytes. `for _` binds no handle.
- **Desugar** (`cursor::expand_cursor_walks`, in `desugar_block` before the option handles).
  The binding is an ordinary Stage 2B handle. The rewrite runs in every mode, so strict
  sources get the walk too.
- **Exits.** `return`, `break`, `continue` and labels behave as in the `while` loop they
  stand for. After the loop the cursor holds whatever the step left: 0 for some modes, the
  last object for others.
- **The body cannot move the cursor.** The step goes on from the object the cursor holds,
  so a move would change the walk. Anything `moves_cursor` sees is refused: an assignment,
  a nested walk, a `.on(o)`, a `Some(o: Object)`, or a call of an inline helper that may
  move it. The error tells the author to name the object with a value or walk with
  `while`.
- **Refused shapes:** `.step()` or `.take(n)` in the chain, `cancel_on_abort`, `for .. else`,
  a binding named `stack_obj` or `self`, `#[stack_obj]` on any other loop, and a walk in an
  expression position (only statement lists of trees, hooks and helpers lower it).

**Lift rule** (`cursor_walk`, both modes). It applies to `stack_obj = 0;` alone on its line,
directly followed by a `while` whose condition is a `SetToNext` step and whose body does not
move the cursor:

- the head becomes the walk;
- a leading `let o: Object = stack_obj;` in the body becomes the binding;
- the body's other reads of the cursor are renamed to the binding (the file's handle name,
  `obj` by default). Field names, path segments (`Mode::stack_obj`), struct fields and
  `#[stack_obj]` are left alone;
- with no reads, the binding is `_`.

A loop whose initializer is not adjacent, not 0 (part mode), or whose body moves the cursor
keeps its step-loop spelling.

## 2. `.on(o)`: the object a primitive acts on

**Problem.** Primitives that act on the cursor's object were preceded by a raw move:

```rust
unsafe {
    stack_obj = me.id;
}
PushInteraction::new(1, slot_0).priority(PushPriority::High).run();
```

**Decision.** The schema gains a `target` column (`Cursor`, `Operands`, `Unstated`), with
`Prim::targets_cursor(ops)` as its decoder. `.on(o)` on a primitive whose row says it acts
on the cursor names that object:

```rust
PushInteraction::new(1, slot_0).on(me.id).priority(PushPriority::High).run();
if !Route::to_global(4).on(obj.container).run() { .. }
look_towards(2).on(val);
```

| Primitive | Row | Acts on the cursor |
|---|---|---|
| Push Interaction (13) | `Cursor` | the person the interaction is pushed to (`push.rs:83,99`) |
| Go To Relative (27), Go To Routing Slot (45) | `Cursor` | where to go (`go_to_slot.rs:340,455`) |
| Notify Idle (49) | `Cursor` | the object to wake (`notify.rs:38`) |
| Look Towards (22) | `Operands` | modes 0, 2 and 3; mode 1 turns to the camera and other modes trap |
| Relationship (26), Old Relationship (24) | `Operands` | every direction, unless flag 2 makes the cursor a neighbor ID |

The rest are `Unstated`, and `.on` refuses them.

- **Meaning.** The statement holding `P.on(o)` is `stack_obj = o;` followed by the statement
  without the step. The cursor holds `o` afterwards, as with any move.
- **Where.** On the root primitive of the whole expression of:
  - an expression statement;
  - `let _ =`;
  - an `if`'s whole condition;
  - a `return`'s value;
  - and each of these under `!` or `?`.

  A `.on` anywhere else (`a && P.on(o)`, a `while` condition) is refused.
- **What it refuses:**
  - an `o`, or operands of `P`, that read or move the cursor;
  - operands that name a cursor handle (the handle's read would come after the move);
  - a second `.on`, or type arguments on it;
  - a non-literal `look_towards` mode, and `Rel::..neighborhood()` or a non-literal
    `Rel::..flags(f)`;
  - a tree, helper or import named `look_towards` or `notify_out_of_idle`, which takes the
    call. Like a shadowing `find_best_object` (Wave 3A), such a name joins the file's
    cursor-moving helpers.
- **`PlaySound::..on(o)`** is the sound's own operand, as before; the desugar claims `.on`
  only on the six target roots.

**Lift rule** (`cursor_target`, both modes). It folds `stack_obj = o;` alone on its line,
`o` on one line with no comment, into the next statement's root call as `.on(o)`, when that
statement is a target site of an `.on` primitive, and neither `o` nor the chain reads or
moves the cursor or names a handle. The fold puts `.on(o)` right after the root call's
arguments.

**Deadness.** The fold does not require the cursor to be dead after the statement. `.on(o)`
is defined as a move, so a later read of the cursor still means `o`, and such a read stays
`unsafe { stack_obj }` in behavioral output, flagged for the reader.

## 3. Lift ladder

The ladder now runs `cursor_handles` (behavioral) → `cursor_walks` → `cursor_targets` →
the argument words → `quarantine_registers`. Both new passes are
`apply_verified_lint_fixes` passes: a proposal is kept only when the object still builds the
recompiled bytes. The walks take two passes, so a walk nested in another's body is written
once the outer one is.

The cursor desugar (`desugar_file`, `desugar_members`) now runs on the crate's deep-stack
thread, like the parser and the lowering. The module loader called it on the caller's
stack, and 300 nested blocks overflowed a test thread's 2 MiB in an unoptimized build.

## 4. Results: v75 → v76, 1,191 objects, `--install --overlay`

Both modes are relifted with `lift --v2 --install --overlay --jobs 8`, and per-file verdicts
are compared with v75.

| Mode | identical / equivalent / inconclusive / omitted / different | failed | counterexamples |
|---|---|---|---|
| strict v75 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| strict v76 | 24,201 / 1,909 / 95 / 1 / 0 | 0 | 0 |
| behavioral v75 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |
| behavioral v76 | 2,797 / 23,313 / 95 / 1 / 0 | 0 | 0 |

No file changes verdict in either mode (0 of 1,191 per-file lines differ), so no proven
tree becomes inconclusive. The raw counts are unchanged too:

- strict: 25,043 idiomatic, 14,376 raw statements, 1,162 raw trees;
- behavioral: 26,201 idiomatic, 1,329 raw statements, 4 raw trees.

| Lifted source | strict v75 | strict v76 | Δ | behavioral v75 | behavioral v76 | Δ |
|---|---|---|---|---|---|---|
| `for o in SetToNext::..` walks | 0 | 895 | +895 | 0 | 1,106 | +1,106 |
| … of them `#[stack_obj] for` | 0 | 653 | +653 | 0 | 836 | +836 |
| `.on(o)` targets | 0 | 1,355 | +1,355 | 0 | 2,028 | +2,028 |
| quarantined cursor moves (`unsafe { stack_obj = ..; }`) | 9,459 | 8,492 | −967 | 9,738 | 7,512 | −2,226 |
| `unsafe { stack_obj }` | 1,334 | 1,334 | 0 | 3,297 | 3,157 | −140 |
| lines with `unsafe` | 40,323 | 39,869 | −454 | 38,317 | 36,340 | −1,977 |

The behavioral `.on(o)` targets by primitive: Push Interaction 1,080, Route 247, Notify Idle
202, `Rel::from_me` 182, Look Towards 156, Go To Relative 140, `Rel::to_me` 23. Strict mode
writes no cursor handles, so its `unsafe { stack_obj }` reads stay as they were.

`check-corpus --jobs 8` passes on both v76 trees:

- 0 check failures, 0 unformatted files, 0 lint errors, 0 `lint --fix` diffs;
- the warnings equal v75's (behavioral 7,264 in 793 files; strict 8,395 in 889).

**Code.** The four crates change by +1,769 / −74 lines; the tests account for +432 / −2.

**Review.** One Sol review. Its valid findings are fixed, each with a regression test in
`v3_1_wave3b.rs`:

- A handle among a target primitive's operands read the object back into the cursor
  between the move and the primitive. The desugar now refuses it, and the lift rule
  leaves such a chain alone.
- A tree, helper or import named `look_towards` or `notify_out_of_idle` was taken for the
  builtin. Such a name now joins the shadowing names, and `.on` refuses it.
- The walk rule renamed a `Mode::stack_obj` path segment. It now skips path segments and
  struct fields.
- Look Towards accepted modes above 3, which trap. Relationship's neighborhood flag
  makes the cursor a neighbor ID, and `.legacy()` builds Old Relationship (24). The schema
  now decodes all three, and `.on` refuses the neighbor forms.
- `.on::<T>(o)` dropped its type arguments, and a constant `look_towards` mode got the
  generic message. Both now get errors of their own.
- Two doc lines were wrong: where the cursor is left after a walk, and what a labelled
  `break` skips. Both are corrected.
- The added tests cover a labelled `continue`, `let _ =`, `?`, nested walks, `.on` in a
  walk, and a moving helper in a walk.

## 5. Consequences

- `unsafe { stack_obj = .. }` before a walk or a target primitive, the largest remaining
  source of raw cursor moves in lifted code, is now written in safe syntax.
- Wave 3C (MIR cursor allocation) can take the moves that remain: those before primitives
  whose rows are still `Unstated`, and walks whose initializer is not adjacent.
- A primitive gains `.on(o)` by moving its row to `Cursor` (or `Operands` plus one decoder
  arm) and adding its root to the desugar's six names.
