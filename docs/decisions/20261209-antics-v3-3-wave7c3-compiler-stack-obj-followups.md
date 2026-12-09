# `sims-antics`: `.antics` v3.3 Wave 7C-3: Compiler `#[stack_obj]` Follow-Ups (Imported `extern mod` Slots, Missing-Argument Diagnostic, Condition Positions)

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **Imported `extern mod` slots** (§2): `v2/cursor.rs`, `v2/loader.rs`,
    `v2/lower/incremental/build.rs`.
  - **Missing-argument diagnostic** (§3): `v2/cursor.rs`.
  - **Condition positions** (§4): `v2/cursor.rs` (one soundness fix; the positions themselves
    were already in place).
  - **`#[temp(k)]` pass-through** (§5): an audit, no change.
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7c3_stack_obj_followups.rs`, the unit
    tests of `v2/cursor.rs`, and one updated assertion in `v3_3_wave7c1_unsafe_killers.rs`.
- **Builds on:** [Wave 7C-1](20261209-antics-v3-3-wave7c1-unsafe-killers.md) (§2.2 and §9 there
  list the first two items; §8 finding 7 is the first).
- **Not in scope:** the lifter (`sims-antics-lift`), the lint (`sims-antics-lint`), the verifier
  (`sims-antics-verify`) and the standard library's `extern` signatures.
- **Policy:**
  - The IFF, WAV and PACK bytes of all 2,382 v96-7b2 files (`beh`, `strict`) and of open-pack
    stay identical, and so does their `.air`.
  - `check-corpus` on them keeps 0 failures.
  - Each new spelling builds the same bytes as the spelling it replaces.
  - An idea that cannot meet that, or that is not sound, is dropped and recorded here.

## 1. Problem

Wave 7C-1 let a call pass any object value as its `#[stack_obj]` argument, moving the cursor
to it first. It left three gaps and one question:

1. **Imported blocks lose the slot.** `desugar_file` takes each `extern mod` fn's
   `#[stack_obj]` parameter out of the block, and a module exports the desugared block. So an
   importer's calls of such a fn had no slot: `lib::poke(self.id, 3)` failed the arity check,
   and only the one-argument spelling `lib::poke(3)` compiled.
2. **A call that leaves out its object argument named the wrong thing.** The argument is found
   by counting back from the end of the call. With contexts (or a Sim) first, a short call's
   slot fell on the last of them: `zap(me, lot, 1)` moved the cursor to `lot` and failed in the
   type check, naming `lot`.
3. **Condition positions.** The brief asked whether `if callee(X, ..)`, `if !callee(X, ..)`,
   `return callee(X, ..)` and a tail `callee(X, ..)` can move the cursor soundly. It also asked
   about `&&` / `||` chains and `while` conditions.
4. **`#[temp(k)]` forwarding.** It asked whether anything in the compiler blocks a caller from
   passing its `#[temp(k)]` parameter to a callee's `#[temp(k)]` parameter, or from calling a
   `#[ret(temp = k)] -> Option<T>` tree inside `if let Some(v) = ..` or `let v = ..?;`.

## 2. Kept: an imported `extern mod` keeps its `#[stack_obj]` slots

A module signature now carries the slots of its `pub extern mod` fns
(`LoadedModuleData::extern_slots`). They are read by `cursor::extern_slots` before the
desugar removes the parameters.

`moving_imports` binds them by the name the importer calls them through, as the loader binds
the blocks:

- **Explicit or aliased import:** `use crate::shared::lib;` and `use crate::shared::{lib as gl};`.
- **Glob:** `use crate::shared::*;` binds a block unless another item of the file or an import
  already holds the name.
- **Merging:** a block named like a block of the file's own (or one already imported) merges
  with it, as `merge_extern_mods` merges the declarations.

`desugar_file` notes these slots beside the file's own blocks (`note_imported_externs`). From
there the slots work like a local block's:

- `Strip` removes the argument;
- `expand_stack_obj_args` moves an object value into the cursor;
- `MovingFns::passes_target` sees the move.

The cursor and handle checks of Wave 7C-1 §2.1 apply unchanged. The incremental build reads
the same slots (`ResolvedModule::imported_extern_slots`, passed to `params_in_source`).

Two declarations of one fn merge to one slot when they put the argument at the same place.
Otherwise (including one with the slot and one without) the fn has no slot, and its calls keep
every argument. That is the rule `note_slot` already applied to trees.

**Spelling change.** An imported slot-taking fn now takes its object argument like a local
one: `lib::poke(stack_obj, 3)`, `lib::poke(o, 3)` with `o` a handle, or `lib::poke(self.id, 3)`.
The old one-argument spelling `lib::poke(3)` is refused (§3). No v96-7b2 or open-pack source
imports a block whose fns declare `#[stack_obj]`: no standard-library `extern` declares one
(Wave 7C-1 §2.2), so the corpus bytes do not change.

The lint resolves no imports (`params_in_unresolved_source`), so it sees no imported slots (§8).

## 3. Kept: a call that leaves out its object argument names the slot

A slot now records the number of arguments a call passes before the value parameters (its
`lead`):

- a tree entered with a Sim passes the Sim;
- a tree passes its contexts;
- an `extern mod` fn passes none, since the engine supplies a library call's contexts.

It also records the parameter's name. A call with fewer arguments than `lead` + the value
parameters has no object argument. `Strip` then says which one it leaves out:

```text
'zap' takes 2 argument(s) after its Sim and contexts, and this call passes 1: it leaves out
argument 1, '#[stack_obj] target', the object the cursor holds (pass 'stack_obj', a handle, or
an object value there)
```

A Sim tree's short call (`self.hop(sim, 3)`) gets the same message. Before, its slot fell on
`sim`. The message for a wrong object argument also names the slot (`'lib::poke' takes it as
argument 1 of the 2 after its Sim and contexts, as '#[stack_obj] o'`).

Both messages keep the wording the lifter's tests match (`'poke' takes 2 argument(s)`,
`takes it as argument 1 of the 1 after its Sim`).

When two declarations of one name merge (a template's tree and its object's), the merged slot
takes the smaller `lead` and the first name in order. So a call short for either is short for
the merged slot, and the result does not depend on the order.

## 4. Condition positions

### 4.1 Already in place: `if`, `if !`, `if let`, `let .. else`, `return` and the tail

Wave 7C-1's `stack_obj_site` already takes a call at the root (under `!`, `?` and `unsafe`) of
any of these:

- an `if` condition, `if let Some(v) = ..`, or `let Some(v) = .. else`;
- a `return` value;
- an expression statement, which is also how a tree's tail expression is lowered.

Each builds its written-out bytes. New tests pin the forms 7C-1 did not test:

- `if self.poke(self.id, 3)` without `!`;
- `if let Some(v) = self.pick(11)` and `let v = self.pick(11)?;` (an `Option` tree taking the
  object);
- a tail `self.poke(self.id, 3)` and a tail `!self.poke(self.id, 3)`.

### 4.2 Kept: a handle read in the statement's own branches keeps the move explicit

The move goes before the statement, so the statement's own blocks run after it:

- an `if`'s branches, its `else`;
- an `if let`'s body;
- a `let .. else`'s `else`.

Wave 7C-1 checked only the statements after the one holding the call for a live handle. So
`let h: Object = 11; if self.poke(self.id, 3) { h.attr[0] = 1; }` compiled to:

```text
stack_obj := 11;
stack_obj := stack_obj;
if call 4301(3) { stack.attr[0] := 1; }
```

This is wrong: the call ran on object 11, not on the tree's own object.

The check now also covers the handles the statement itself reads
(`expand_stack_obj_args`' `read_here`), and refuses with the live-handle message. A handle
read in the call's own operands was already refused (Wave 7C-1 §2.1). No corpus source writes
the 7C-1 spelling yet, so the fix changes no corpus bytes. It matters for the lifter's coming
use of the spelling.

### 4.3 Dropped: `&&` / `||` operands and `while` conditions

- **A `while` condition** runs again on every turn. A move before the loop happens once, so
  the second test would read whatever the body left in the cursor. A move in the loop is not
  the written-out bytes. The cursor rule stays.
- **An operand of `&&` / `||` after the first** may not run. A move before the `if` would happen
  even when the call does not. The cursor rule stays.
- **The first operand** always runs, so its move would be sound if the later operands were
  values that neither read nor move the cursor. But the corpus has no use for it:
  - in `beh`, one `if` chain has the `stack_obj` store before it with the store feeding the
    first operand (`!globals::stack_object_outdoors() && CreateObject::..spawn_into_stack()`);
  - its callee declares no `#[stack_obj]` parameter;
  - its second operand calls.

  A rule for one site, which would not apply even there, is not worth its weight.

**Corpus audit** (`unsafe { stack_obj = X; }` right before an `if` / `while`, v96-7b2 `beh`):

| Next statement | Sites |
| --- | --- |
| `if` (plain, `else if` included) | 258 |
| `while` | 225 |
| `if` chain, the store before a later operand | 50 |
| `if let` | 33 |
| `if` chain, the store before the first operand | 1 |

None of these 567 sites passes the object as an argument. The calls are:

- `extern` fns declaring no `#[stack_obj]` parameter (`globals::..`, `update_function_scores`);
- trees that read the cursor on entry;
- cursor primitives (`find_best_object`, `SetToNext` steps, `Anim` events).

Their move can become an argument only once those declarations take the parameter. That is
the lift and standard-library change of Wave 7C-1 §2.2, not a compiler gap.

## 5. `#[temp(k)]` forwarding: no compiler change

- **`if let Some(v) = self.pick()` and `let v = self.pick()?;`** of a `#[ret(temp = k)] ->
  Option<T>` tree compile with no scratch local. `v` reads `temp[k]` directly, and
  `Some(v + 1)` adds in place.
- **A caller passing its `#[temp(0)] x` to a callee's `#[temp(0)]` parameter** compiles to
  `temp[0] := temp[0]; call (temps)`.

  The self-store is by design. `emit_temp_moves` skips a self-move unless it is the call's last
  move, so the two byte forms each keep a spelling:
  - `f(x)` builds the call with one store (an original tree that has the store);
  - `call_with_temps!(f(..))` builds it with none (Wave 6G-2).

  Eliding the store would change the bytes of every lifted source that writes `f(x)` for the
  store. A forward with no store is spelled `call_with_temps!(self.g(..))`.
- **A tail `self.pick()` or `return self.pick();` in an `Option` tree** is refused ("returns
  'Some(value)' or 'None', not a bare value"). `let v = self.pick()?; Some(v)` builds a
  self-store, by the same rule. A store-free forward of an `Option` tree is not part of this
  wave (§8).

## 6. Verification

- **Parity:** IFF, WAV and `.air` byte-identical on all 2,382 v96-7b2 files (`beh`,
  `strict`), the open-pack objects and the 81 open-pack PACK hashes, compared with `main`
  (`f222b548a`).
- **`check-corpus --jobs 4 --allow-warnings`:** `beh`, `strict` and `open-pack/objects` give
  0 failures.
- **Gates:**
  - `cargo +1.99.0` fmt, clippy (`-D warnings`), and the tests of `sims-antics`,
    `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`;
  - `RUSTDOCFLAGS="-D warnings" cargo +1.99.0 doc --locked -p sims-antics --no-deps
    --document-private-items`;
  - open-pack `test` (604/604) and `verify` (0 violations);
  - `scripts/check_repository.py --history HEAD`.
- **Tests:** `v3_3_wave7c3_stack_obj_followups` covers:
  - imported blocks: explicit, glob and aliased imports, each byte-equal to its written-out
    move and to a block of the file's own;
  - the cursor and handle checks on imported calls, and the refused one-argument spelling;
  - merging with a block of the file's own;
  - the missing-argument message for contexts, a Sim, and the object first or last;
  - the §4.1 forms against their written-out moves;
  - the §4.2 refusals (`if` branch, `else`, `if let` body, `let .. else`), and a dead handle;
  - the §4.3 refusals.

  The `cursor` unit tests cover `moving_imports`' binding rules and the incremental build's
  `params_in_source`.

## 7. Review

<!-- filled in after the review round -->

## 8. Follow-ups

- **Lift:** write the Wave 7C-1 spelling in the §4.1 positions where a tree's own body stores
  `stack_obj` right before a call taking it, keeping the §4.2 rule.
- **Lift + standard library:** Wave 7C-1 §2.2. The §4.3 audit shows this is what the 567
  condition-position stores wait on.
- **Lint:** `params_in_unresolved_source` binds no imports, so the lint's cursor rules do not
  see an imported fn's slot. Resolving it needs the module loader.
- **Compiler (open):** a store-free forward of an `Option` tree (`self.pick()` as an `Option`
  tree's tail) when the two return temps agree.
