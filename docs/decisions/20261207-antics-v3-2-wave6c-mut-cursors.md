# `sims-antics`: `.antics` v3.2 Wave 6C: `mut` Cursor Handles

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 front end (`crates/sims-antics/src/v2/{ast, cursor, mir/cursor,
  parser/{decls, loops, stmts}, lower/stmt/combinators}.rs`), one `Let` construction in
  `sims-antics-lint` (`temp_binding.rs`), and tests in `sims-antics` and `sims-antics-lint`.
  One case of one `sims-antics-lift` test is removed (§4).
- **Builds on:** [Wave 3C: MIR cursor allocation](20261207-antics-v3-1-wave3c-mir-cursor-allocation.md)
  and [Wave 6B-2](20261207-antics-v3-2-wave6b2-enums-and-names.md).
- **Policy:** blank slate. The only compatibility bound is the compiled output: the IFF,
  WAV and FAR bytes of all 2,382 v78 files, the 27 open-pack objects and the open-pack FAR
  must not change. The v78 corpus and `open-pack/` are not edited. The lifter does not emit
  the new forms yet, and no lint rule starts to fire: both are Wave 6C-2.

## 1. Problem

A cursor handle (`let o: Object = E;`, a `#[stack_obj] o: Object` parameter) names the object
the frame's stack-object register holds. Since Stage 2B it has been immutable. Code that moves
the cursor on purpose had to drop to the register:

```rust
let obj: Object = unsafe { stack_obj };
unsafe { stack_obj = self.target; }
if !SetToNext::part().step(&mut stack_obj) { return false; }
```

The lifted behaviour corpus (`v87-6a2/out3-rebased-beh`) has, outside the handle forms Wave 3C
already covers:

| Site | Count |
|---|---:|
| `stack_obj = E;` statements | 12,194 |
| `SetToNext::..step(&mut stack_obj)` | 4,807 |
| `let obj: Object = unsafe { stack_obj };` | 2,544 |

The steps appear as `if !step` (2,401), `while step` (650), a bare statement (434),
`if step` (423), `while !step {}` (249), `assert!(step)` (37) and inside larger conditions.

## 2. Decision

### 2.1 `mut` on a handle

`let mut o: Object = E;` and `#[stack_obj] mut o: Object` declare a **mutable handle**. It
reads like an immutable one (`o.attr[1]`, `self.f(o)`), and it may also be written in two
ways:

- **Assigned whole:** `o = E;` is `stack_obj = E;`. `E` may read `o` (`o = o.attr[3];`).
- **Stepped:** `SetToNext::X(..).step(&mut o)` is `SetToNext::X(..).step(&mut stack_obj)`. It
  works in every position the cursor spelling does: `while`, `if` / `if !`, a statement, `?;`
  and `assert!(..)`.

Each builds exactly the nodes of its `stack_obj` spelling: the step is the same one
`SetToNext` node with the cursor as its destination. No temp, local or save is added unless the
cursor moves between two uses of the handle (§2.3).

The AST records `mut` only on a handle (`V2Stmt::Let::mut_handle`). Every other binding gets
its frame word whether it says `mut` or not, so its `mut` stays the lint's business
(`missing_mut` / `needless_mut`). No v78 or open-pack source declares `let mut x: Object`, so
recording it cannot change existing bytes.

### 2.2 The step spelling

We kept the stdlib terminal: `SetToNext::part().step(&mut o)`. The alternatives were
`o.step(SetToNext::part())` and `o.step_next(..)`:

- It is the spelling the corpus already uses with `&mut stack_obj`. After the handle is
  rewritten to the cursor it *is* that spelling, so its lowering, its lint rules and the
  lifter's matching all apply unchanged.
- `&mut o` says what Rust says: the call writes `o`. The `&mut` makes the write visible where
  it happens, like `inc_lt(&mut slot_1, 3)`.
- `o.step(..)` would read as a call of a tree named `step` on `o`. Trees named `step` exist
  and `o.f(..)` already means "call `f` with the cursor on `o`".
- Nothing new is parsed, so the formatter keeps the form with no change.

### 2.3 Allocation: definitions, not moves

The handle's own writes leave its object in the cursor: the fact "the cursor holds `o`" is
true after them. So for `o`'s own allocation they are **definitions**, not moves
(`mir::cursor::Effects::{defines, redefines}`). For every *other* handle they are moves, as
`stack_obj = E;` is.

A save taken before a write holds the old object. The analysis carries a second fact next to
"the cursor holds the object": "a save taken before this region may be stale" (`stale`, joined
with *or*). The rules are:

- At the top of the handle's list, an assignment ends the current stretch, and the next move
  takes a fresh save. `o = 3; stack_obj = 4; o.attr[1] = 1;` saves after `o = 3`.
- Inside a region (an `if`, a `match`, a loop body), allocation still has one save, taken
  before the region. A restore that would read it after a write is refused with this error:
  "'o' is assigned or stepped and then the cursor moves before this use, so no saved copy of
  its new object is left to restore: save it yourself ('let s = o;' .. 'o = s;'), or assign
  'o' again after the move".
- A region that writes the handle on some paths and moves the cursor on others leaves the
  handle unknown. Its next use is refused with the same error.
- `verify` checks that every restore reads a save taken since the handle was last written.
- A `while` whose condition reads a mutable handle (`while SetToNext::..step(&mut o)`) is a
  loop region. Every path that goes round must leave the cursor on the object, because a
  restore cannot go before the next evaluation of the condition. Otherwise the existing
  "moves the cursor while it uses 'o'" error applies. An immutable handle's `while` keeps
  its Wave 3C behaviour.

The `let s = o; .. o = s;` form in the error is also how the corpus saves the cursor
(`slot_1 = stack_obj; .. stack_obj = slot_1;`). It is therefore what the 6C-2 lifter emits for
the original trees' manual saves, and it compiles to their exact bytes.

### 2.4 Refusals

- An immutable handle that is assigned or stepped: "cursor handle 'o' is immutable: declare it
  'mut' ('let mut o: Object = ..;', or '#[stack_obj] mut o: Object' for a parameter) to assign
  or step it, or bind another handle". This keeps the Stage 2B "is immutable" wording.
- A compound assignment (`o += 1`): "assign it whole".
- `&mut o` anywhere but as a `SetToNext` step's destination: "'&mut o' only steps cursor
  handle 'o'".
- A write of the handle inside a closure.
- `#[stack_obj] mut` on a bodiless `extern` fn stays refused, as every `mut` there is.

### 2.5 Writes seen from elsewhere

- A walk body (`for o in SetToNext::..`) that assigns an outer mutable handle moves the
  cursor (`MovingFns::handles`), so it is refused like any other move in a walk.
- An inline helper whose body assigns a mutable handle of its own moves its caller's cursor.
- The mutable handles are found by name across the whole body. A local in another block
  that reuses the name of a mutable handle counts as a cursor write too. That is
  conservative: it can add a save or refuse a statement, but it never drops a restore.

### 2.6 The two Wave 3C gaps

- **A walk whose initializer is not next to its loop** can now be written as it runs:
  `let mut o: Object = 0; ..; while SetToNext::part().step(&mut o) { .. }`. The test
  `a_walk_initialized_away_from_its_loop_compiles_as_written` pins the bytes.
- **Moves before `Unstated` primitives** need rows in `prim_schema.rs`, outside the v2 front
  end. They stay open.

## 3. Verification

- **Parity:** byte-exact on all 2,382 v78 files (IFF/WAV), the 27 open-pack objects and the
  open-pack FAR, compared with `origin/main`.
- **`check-corpus --jobs 4`:** 0 failures on v78 strict4 and beh4. Warnings are unchanged at
  8,395 / 7,264.
- **`sims-antics` tests (`v3_2_wave6c_mut_cursors`):**
  - assignment from a value, from the cursor and from the handle itself, and a `mut`
    parameter;
  - assignment in both arms, one arm, a loop and a `match`;
  - steps in `while`, `if !`, `assert!`, a statement, a `loop` with `break`, and `?`, for a
    `let mut` and for a parameter. Each is compared byte for byte with its `stack_obj`
    spelling.
  - the non-adjacent walk initializer;
  - two live handles with an assignment between them, compared with a second immutable
    handle, and a walk beside another handle saved by hand;
  - the stale-save refusals;
  - the immutable-handle and write-form refusals;
  - a fmt round trip that compiles to the same bytes.
- **`sims-antics-lint` test (`v3_2_wave6c_lint`):** the new forms format canonically and lint
  clean, with no `needless_mut` / `missing_mut`.

### 3.1 Review

One GPT-6.2 Sol review (high effort) found four bugs. Each is fixed and has a regression test:

1. **A numbered raw branch could skip `o = E;`.** Allocation assumes every write of the handle
   runs where it is written, so it placed no save, and the branch-by-number refusal only
   checked trees that had a save. A tree with a numbered raw branch now also refuses a
   mutable handle that is written in its scope.
2. **False refusal: a region that moves the cursor and then assigns the handle**
   (`if c { stack_obj = 4; o = 3; }`). Allocation did not look into a region that never reads
   the handle. It now looks into any region that moves the cursor and writes the handle
   (`Effects::looked_into`).
3. **A step inside a cursor assignment** (`stack_obj = if SetToNext..step(&mut o) { .. };`)
   reached `verify` as an internal error. It now gets the plain stale-save refusal.
4. **Pre-existing (Wave 3C): a `SetToNext` walk body could name a handle bound outside it**
   (`for q in SetToNext::part() { p.attr[1] = 1; }`). The compiler restored `p` inside the
   body, and the next step then went on from `p`. The walk now refuses this and suggests
   reading the value before the walk. No v78 or open-pack source does this: parity and
   check-corpus are unchanged.

## 4. Consequences

- **6C-2 target:** 17,001 cursor write sites (12,194 assignments and 4,807 steps), plus the
  2,544 `let obj: Object = unsafe { stack_obj };` bindings that become handles. These are the
  sites the lifter can rewrite as `mut` handle writes when a tree names its cursor. 6C-2 also
  decides the lint rule that suggests them.
- `sims-antics-lift`'s `stack_obj_parameter_forms_are_checked` listed
  `#[stack_obj] mut o: Object` as refused. That case is removed, because the form now
  compiles. The `i16` case still checks the message.
- **Known residual:** `p = q;` with `q` another handle builds a `stack_obj = stack_obj;`
  self-assignment node after both are rewritten. It is correct but redundant. No corpus source
  writes it, and 6C-2's lifter does not emit it.
- **Follow-up:** in-region saves. A save taken after a write inside a region, such as a walk
  body that moves the cursor, would remove the manual save from the error. It needs
  path-addressed saves in `mir::cursor::Plan`.
