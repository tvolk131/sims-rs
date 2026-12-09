# `sims-antics`: `.antics` v3.3 Wave 7C-1: Compiler `unsafe` Killers (Object Arguments, `Option` Tree Returns, `try_lock()?`)

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **`#[stack_obj]` object arguments** (§2): `v2/cursor.rs`.
  - **`-> Option<T>` tree returns** (§3): `v2/lower/{capabilities, callable, stack}.rs`,
    `v2/lower/stmt/random_value.rs`.
  - **`try_lock()?` alignment** (§6): `v2/lower/stmt/{guard, option_helper}.rs`.
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7c1_unsafe_killers.rs`.
- **Builds on:** [Wave 7A-1](20261209-antics-v3-3-wave7a1-option-try-and-fields.md) (`Option`
  helpers, `?` returning `None`) and [Wave 7B-1](20261209-antics-v3-3-wave7b1-compiler-ergonomics.md)
  (§7 there lists the `try_lock()?` alignment).
- **Not in scope:** the lifter (`sims-antics-lift`), the lint (`sims-antics-lint`), the
  verifier (`sims-antics-verify`) and the standard library's `extern` signatures. None of them
  changes here: this wave gives the lifter spellings to write.
- **Policy:**
  - The IFF, WAV and PACK bytes of all 2,382 v95-6i files (`beh`, `strict`) and of open-pack
    stay identical, and so does their `.air`.
  - `check-corpus` on them keeps 0 failures.
  - Each new spelling builds the same bytes as the `unsafe` spelling it replaces.
  - An idea that cannot meet that, or would misstate what the engine does, is dropped and
    recorded here.

## 1. Problem

The v95-6i corpus still writes two common patterns through `unsafe`:

1. **Moving the cursor for a call.** A tree whose parameter is `#[stack_obj]` reads the
   object the caller's cursor holds. A caller passing any other object writes
   `unsafe { stack_obj = X; }` and then `f(stack_obj, ..)`. The `beh` half has 2,822 such
   stores. Their values are `self.id` (839), `0` (542), the two object slots (456), `me.id`
   (167) and a long tail.
2. **Returning a value from a tree.** A `-> bool` tree whose true exit leaves a value in a
   temp writes `unsafe { temp[k] = X; } return true;`. A `#[ret(temp = k)] -> Option<T>` tree
   already spells that as `Some(X)`.

The brief also asked for:

- a `match` on an object's GUID;
- a typed `generic_call(GenericRoutine::..)`;
- aligning `try_lock()?` with `try_get()?`.

## 2. `#[stack_obj]` object arguments

### 2.1 Kept: a call moves the cursor to the object it passes

In a tree's own body, a call may pass any object value as its `#[stack_obj]` argument:

```rust
self.poke(self.id, 3);       // stack_obj = self.id; self.poke(stack_obj, 3);
zap(me, lot, 11, 1)?;        // stack_obj = 11;      zap(me, lot, stack_obj, 1)?;
if !self.pair(4, self) { .. } // stack_obj = self;    if !self.pair(4, stack_obj) { .. }
```

`expand_stack_obj_args` rewrites the statement to the move and the call passing the cursor.
This is what `.on(o)` already does for a primitive. Passing the cursor itself, or a handle in
scope, is unchanged and emits no store. Each form builds the same bytes as its written-out
`stack_obj = X;` spelling, with no scratch local.

Where it applies:

- The call is at the root of a statement, under `!`, `?` or `unsafe`: an expression
  statement, a `let` initializer, an assignment's value, an `if` condition or a `return`
  value.
- A call nested in a larger expression, a `while` condition, or a `temps(..)`-staged call
  keeps the old rule: the argument must be the cursor or a handle.

The move stays visible after the call, as `.on(o)`'s does. A call does not run the callee on
another frame's cursor: the callee inherits the caller's stack object.

**Soundness.** The move happens before the call, so every check below protects code that
would otherwise read the moved cursor where the source meant the old one.

- **Where the move is allowed.** Only in a tree's own body, not entered with a Sim.
  - In a tree entered with a Sim, and in a guard, `self` *is* the cursor's object (`stack.`):
    a move would retarget every later `self` read and write.
  - An inline helper or a hook may be lowered into such a tree, so it keeps the old rule.
  - In those bodies the caller writes the move itself.
- **The argument.** It is a value: no call, no `&mut`, no block or closure, and no read of
  the cursor or of a handle.
- **The other operands.** The other arguments, the callee (but not a tree call's `self`
  receiver) and an assignment's target are values that neither read nor move the cursor.
  - A call is refused there outright: a helper such as `fn read(&self) -> i16 {
    stack_obj.attr[0] }` or a builtin such as `is_using_stack_obj()` reads the cursor without
    naming it.
- **Live handles.** The move is refused while a handle in scope is read after the call. That
  covers:
  - later statements of the same list;
  - later statements of an enclosing list;
  - another turn of an enclosing loop.

  Without this rule, cursor allocation would save that handle before the move and put it
  back after it. That is a hidden local, which the brief rules out. A handle no longer read
  is no obstacle.
- **Every cursor analysis sees the move.** `MovingFns::passes_target` makes `moves_cursor` and
  `moves_cursor_expr` count a call that passes a non-cursor, non-handle object in a
  `#[stack_obj]` slot. That matters for:
  - an object walk's body check (which runs before its nested lists are rewritten);
  - handle allocation;
  - the lint's readers.
- **Scope.** Slots resolve per scope, as `Strip` resolves them (`CursorParams::note_targets`),
  so another object's same-named tree never counts. A name the body binds as a handle
  anywhere reads as one, and passing it outside its scope is refused.
  - `CursorParams::note_tree` replaces a tree's slot on an incremental rebuild.
  - Inline helpers' move summaries take no slots: a helper cannot pass an object.

### 2.2 Recorded: the standard library's `extern` declarations

The corpus's own uses of the new spelling sit mostly before `extern` calls that declare no
`#[stack_obj]` parameter:

| Callee before the `stack_obj` store (`beh`) | Sites |
| --- | --- |
| `globals::` externs | 319 |
| name-run trees | 104 |
| animation externs | 76 |
| `more_globals::` | 67 |
| `semi_globals::` | 55 |
| same-file trees reading the cursor on entry | about 105 |
| trees already declaring `#[stack_obj]` | 5 |

Giving those externs a `#[stack_obj]` parameter would change the arity of every existing
call. The lifter also reads `std/globals.antics` line by line. That is a coordinated lift and
standard-library change (§7), not a compiler gap. The compiler side is complete: any callable
that declares the slot takes an object there.

Two existing gaps limit the feature:

- An `extern mod` imported from another module loses its `#[stack_obj]` slot. Its calls keep
  the one-argument spelling, as before this wave.
- A call that leaves out its object argument resolves the slot onto a context (`zap(me, lot,
  1)` moves `lot`). That call is refused, but only by the type check, whose message names the
  context.

## 3. `-> Option<T>` tree returns

A probe rewrote every `-> bool` tree whose true exits all store the same temp to
`#[ret(temp = k)] -> Option<i16>`:

- `beh`: 315 trees, 359 sites, `k` 0 and 1;
- `strict`: 388 trees, 434 sites, `k` 0, 1 and 3.

It found three compiler gaps, fixed below. After the fixes, every rewritten tree builds its
original bytes:

- `beh`: 1,188 files the same, 0 byte differences;
- `strict`: 1,185 files the same, 0 byte differences.

The remaining 9 files failed on artifacts of the probe's rewriter: a `return None` put inside
raw code, a `Some(param[N])` outside `unsafe`, and a `bool` tail.

### 3.1 Kept: `Some(v)` needs no write capability

The capability pass counted `Some(..)` as an unknown call, which counts as a write of the
runner. So `Some(5)` in a tree declaring `me: &Actor` asked for `&mut Actor` (11 probe
refusals).

`Some` is now a builtin whose payload escapes wherever it stands, as a returned value does,
including in a returned `if` or `match` arm. So `Some(me.id)` still needs the capability
`return me.id;` needs.

### 3.2 Kept: `Some(random(n))` draws into the return word

`return Some(random(n));` (and `return random(n);` of a `-> T` tree) now lowers as the
assignment `temp[N] = random(n)` does: the draw writes the return word directly, with no
scratch local and copy. No corpus source has either form. A source outside the corpus that
used it builds one node shorter than before.

### 3.3 Kept: `return Some(p)` in a Sim walk

A `for p in lot.sims()` walk keeps its stack-cursor mode when its body returns `Some(p)`, as
it already did for `temp[N] = p; return true;` (`cursor_expr_ok`). A source outside the
corpus that already compiled that form (with `me: &mut Actor`) now walks in the cursor
instead of a local, like its `temp[N]` spelling.

## 4. Dropped: `match` on an object's GUID

Opcode 32 (Test Object Type, `sims-vm` `primitives/object_type.rs`):

- is true for the object's own GUID **or** its multi-tile master's catalog GUID;
- faults (native 0x17) on a missing object.

A `match x.guid() { G1 => .., G2 => .. }` would read as plain equality on one word and
hide both behaviours.

The corpus's `is_type` chains are large: 3,938 `obj.is_type(..)` sites and 1,234
`} else if ..is_type(..)` lines. But a `match` would misstate the primitive, so the idea is
dropped.

## 5. Dropped: typed `generic_call(GenericRoutine::..)` staging

`generic_call(R, [a0, ..])` already stages its words in the temps, for every routine. Only
about 50 bare `generic_call(R)` sites have temp stores next to them:

| Routine | Sites | Temp stores next to it |
| --- | --- | --- |
| `SetPendingFootprintExtension` | 25 | `temp[0]` (243 calls in all, most already `[N]`) |
| `SetOutfit` | 12 | `temp[1]` only |
| `RequestTrip` | mixed | partial `temp[0..=3]` |
| `RestoreSavedState` | 3 | — |
| `ClassifyLot` | 2 | — |
| `JoinFamily` | 1 | — |
| `BringBackCompanion` | 1 | — |

Several routines read *and* write the temps (`ClassifyLot`, `BringBackCompanion`,
`SetOutfit`). A partial staging is not expressible as `[..]`. What remains is lift folding,
not a compiler gap.

## 6. Kept: `try_lock()?` follows `try_get()?`

`try_lock()?` in a helper returning no `Option` took the error exit, where `try_get()?` is
refused (7B-1 §6, finding 4). It is now refused there too, and in an `Option` tree's body.
The message is the same one, naming `Option<MutexGuard>`.

A tree body returning `bool` keeps the error exit, and an `Option` helper returns `None`. No
corpus or open-pack source writes `try_lock`, and the lifter, lint and verifier suites pass
unchanged.

## 7. Verification

- **Parity:** IFF, WAV and `.air` byte-identical on all 2,382 v95-6i files (`beh`, `strict`),
  the open-pack objects and the 81 open-pack PACK hashes, compared with `main` (`f7f096a68`).
- **`check-corpus --jobs 4 --allow-warnings`:** `beh`, `strict` and `open-pack/objects`
  give 0 failures.
- **Gates:**
  - `cargo +1.99.0` fmt, clippy (`-D warnings`), and the tests of `sims-antics`,
    `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`;
  - `RUSTDOCFLAGS="-D warnings" cargo +1.99.0 doc --locked -p sims-antics --no-deps
    --document-private-items`;
  - open-pack `test` (604/604) and `verify` (0 violations);
  - `scripts/check_repository.py --history HEAD`.
- **Tests:** `v3_3_wave7c1_unsafe_killers` covers:
  - each §2.1 form against its written-out move (byte-equal);
  - the cursor and handle arguments kept as written;
  - each refusal: operands, Sim trees and helpers, live handles, staged calls, nested
    positions, walk bodies and names bound as handles elsewhere;
  - multi-object scoping and the incremental slot change;
  - §3 forms against their `temp[N]` spellings (byte-equal);
  - the §6 refusals and kept forms.

## 8. Review

One Sol (GPT-6.2, high) round. Each valid finding is fixed, with a regression test:

| # | Finding | Fix | Test |
| --- | --- | --- | --- |
| 1 | High: `Some(me.id)` in a returned `if` arm let a read-only runner escape | `Some`'s payload escapes wherever it stands (§3.1) | `some_needs_no_write_capability` |
| 2 | High: in a tree entered with a Sim, `self` is the cursor's object, so the move retargeted `self.n` in the call and in an assignment's target | the move only in a tree's own body; Sim trees, guards, helpers and hooks keep the old rule (§2.1) | `only_a_tree_s_own_body_moves_the_cursor_for_a_call` |
| 3 | High: an operand calling a helper or builtin that reads the cursor read the moved one | the other operands are values: no call (§2.1) | `operands_that_read_or_move_the_cursor_are_refused` |
| 4 | High: a same-named tree of another object (another slot) made a walk refuse and added a save around a helper | per-scope slots, none in helper summaries (§2.1) | `another_object_s_slots_do_not_count` |
| 5 | Medium: an incremental rebuild kept a moved tree's old slot | `note_tree` replaces it | `an_incremental_rebuild_takes_the_new_slot` |
| 6 | Byte change for sources outside the corpus (§3.2, §3.3) | kept: no corpus source uses either form, and both remove a scratch local or copy | §3.2, §3.3 |
| 7 | An imported `extern mod`'s `#[stack_obj]` slot is lost | existing gap, recorded (§2.2, §9) | — |

The full gate run also showed two lifter tests that expect a refusal for `self.poke(self.id,
5)` with a handle read after it, and for `self.poke(4, temps(1, 2))`. Both refusals now stand
on their own grounds:

- a handle read after the move would need a hidden save (§2.1);
- a staged call keeps the old rule.

Sol found no problem with handle restoration through a labelled block, `if let Some(o:
Object)` handles, imported inline helpers' moves, context-prefixed calls, or the `try_lock()?`
forms.

## 9. Follow-ups

- **Lift:** write the §2.1 spelling where a tree's own body stores `stack_obj` right before a
  call taking it, and §3's `Option` tree returns where every true exit stores one temp.
  Check both with `check-corpus --fix` parity.
- **Lift + standard library:** give the `extern` declarations that read the caller's cursor
  a `#[stack_obj]` parameter, with the lift writing the new arity in the same change (§2.2).
- **Compiler:**
  - keep an imported `extern mod`'s `#[stack_obj]` slots in its module signature;
  - name the slot in the error when a call leaves out its object argument (§2.2).
