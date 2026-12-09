# `sims-antics`: `.antics` v3.3 Wave 7C-3: Compiler `#[stack_obj]` Follow-Ups (Imported `extern mod` Slots, Missing-Argument Diagnostic, Condition Positions)

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **Imported `extern mod` slots** (§2): `v2/cursor.rs`, `v2/loader.rs`,
    `v2/lower/incremental/build.rs`.
  - **Missing-argument diagnostic** (§3): `v2/cursor.rs`.
  - **Condition positions** (§4): `v2/cursor.rs` (two soundness fixes; the positions
    themselves were already in place) and `v2/mir/cursor.rs` (a cursor-allocation fix, §4.4).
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

A module signature now carries the slots of its `pub extern mod` fns and of its `pub`
templates' member blocks (`LoadedModuleData::extern_slots`, a `cursor::ExportedExterns`). They
are read by `cursor::exported_externs` before the desugar removes the parameters.

`moving_imports` binds them by the name the importer calls them through, as the loader binds
the blocks:

- **Explicit or aliased import:** `use crate::shared::lib;` and `use crate::shared::{lib as gl};`.
- **Glob:** `use crate::shared::*;` binds a block unless another item of the file or an import
  already holds the name, or the name is a prelude type name (`Height`), which the loader's glob
  skips too.
- **Merging:** a block named like a block of the file's own (or one already imported) merges
  with it, as `merge_extern_mods` merges the declarations.

An imported trait's member blocks are bound by the trait's local name. An object made from the
trait notes them as it notes a local trait's (`note_extern_blocks`), so a member block of the
same name as an imported block merges with it by the rule below.

`desugar_file` notes these slots beside the file's own blocks (`note_imported_externs`). From
there the slots work like a local block's:

- `Strip` removes the argument;
- `expand_stack_obj_args` moves an object value into the cursor;
- `MovingFns::passes_target` sees the move.

The cursor and handle checks of Wave 7C-1 §2.1 apply unchanged. The incremental build reads
the same slots (`ResolvedModule::imported_extern_slots`, passed to `params_in_source`).

Two declarations of one fn merge to one slot when they put the argument at the same place.
Otherwise (including one with the slot and one without) the fn has no slot, and its calls keep
every argument. That is the rule `note_slot` already applied to trees. Lowering merges the
blocks the same way (or refuses two that differ), so a call that keeps its object argument
fails the arity check instead of moving the cursor.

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
'#[stack_obj] target', the object the cursor holds ('zap' takes it as argument 1 of the 2 after
its Sim and contexts): pass 'stack_obj', a handle, or an object value there
```

A Sim tree's short call (`self.hop(sim, 3)`) gets the same message. Before, its slot fell on
`sim`. The message for a wrong object argument also names the slot (`'lib::poke' takes it as
argument 1 of the 2 after its Sim and contexts, as '#[stack_obj] o'`).

Both messages carry the same clause naming the slot's place (`'poke' takes it as argument 1 of
the 1 after its Sim and contexts`), and keep the wording the lifter's tests match
(`'poke' takes 2 argument(s)`, `takes it as argument 1 of the 1 after its Sim`). A Sim tree's
call `o.poke(sim)` used to get the wrong-object message (its slot fell on `sim`); it now gets
the missing-argument one, which still holds that clause.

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

Two refinements came out of the review (§7):

- **A read is a read** (`reads_handle`): a branch that only assigns a mutable handle
  (`if self.poke(32, 3) { h = 22; }`) defines it again and is no obstacle.
- **Closures count.** The cursor pass's name scans (`mentions`, `reads_handle`,
  `mentions_expr`) now look into closure bodies and diverging block expressions
  (`names_in_expr`), unless the closure's parameter shadows the name. A closure's
  `h.attr[0]` reads the cursor where the closure runs, after the move.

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

### 4.4 Kept: a restore goes after a condition that reads the moved cursor

The refusals of §4.2 suggest moving the cursor first. That spelling miscompiled. In
`let h: Object = 11; stack_obj = self.id; if self.poke(stack_obj, 3) { h.attr[0] = 1; }`, the
cursor allocator (Wave 3C) restored `h` before the whole `if`, so the condition's call ran on
object 11:

```text
stack_obj := 11;
stack_obj := stack_obj;        // the restore; the move to my.id was dropped as dead
if call 4301(3) { stack.attr[0] := 1; }
```

A handle names the object the cursor holds, and a use of it puts the cursor back *at the use*.
The use here is in the branch, after the condition read the cursor the source set. The
allocator works per statement, though, and looked into a branch only when it both used the
handle and moved the cursor.

Allocation now knows one more effect, `reads_cursor`: the statement reads `stack_obj` itself,
other than as the target of `stack_obj = E;`. It is used in two ways:

- **Looked into.** A branch, guard or loop whose head reads the moved cursor, and whose nested
  lists use the handle, is looked into. Its restores go before the uses inside it, reading a
  save taken before the move:

  ```text
  stack_obj := 11;
  let __v___cursor_h_0_0 = stack_obj;
  stack_obj := my.id;
  if call 4301(3) { stack_obj := __v___cursor_h_0_0; stack.attr[0] := 1; }
  ```

- **Refused.** A statement that would need a restore right before a read of the moved cursor
  (`self.n = stack_obj.attr[2] + h.attr[0];`, `if self.poke(stack_obj, h.attr[0])`) is
  refused. There is no place for the restore. `verify` checks the same rule.

A step that also assigns or steps a mutable handle keeps the Stage 2B placement. In
`if c { obj = 0; loop { .. step(&mut obj) .. stack_obj .. } }` (v96-7b2 strict
`SocialPetSolo`), the cursor reads come after the handle's new definition, where the cursor
holds it. Telling the two orders apart needs an ordered walk of the step (§8).

Corpus impact: none (§6). A first version that also looked into a region whose *nested* lists
read the cursor added a dead save to one v96-7b2 `beh` tree and overflowed its declared locals.
Only the head matters: a raw read in a nested list is a step of its own, which the rule above
covers.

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
  - the §4.2 refusals (`if` branch, `else`, `if let` body, `let .. else`, a closure), a dead
    handle and a handle only assigned in a branch;
  - the §4.3 refusals;
  - the §4.4 placement (the restore inside the branch) and its two refusals;
  - an object of an imported trait whose own block declares the fn without the slot;
  - a lifted call passing the cursor before a bare `temps` tail.

  The `cursor` unit tests cover `moving_imports`' binding rules (prelude type names and
  imported traits included) and `params_in_source`.

## 7. Review

One round (Codex Sol, GPT-6.2 Sol, high effort) on the first commit. Every finding was checked
against a probe build before it was fixed.

| # | Finding | Severity | Outcome |
| --- | --- | --- | --- |
| 1 | An object of an imported trait whose own `extern mod lib` declares `poke` without the slot took the imported `lib::poke` slot: `lib::poke(32, 3)` moved the cursor and called the trait's fn | High | Fixed (§2): templates' member blocks are part of the signature. Test `an_object_of_an_imported_trait_reads_the_trait_s_blocks` and a unit test |
| 2 | A handle read only inside a closure was not seen, so the §4.2 check let the move through | High | Fixed (§4.2): `names_in_expr` looks into closures. Test `a_handle_read_in_a_closure_keeps_the_move_explicit`. Allocation already restored before such a statement. A bare `h` in a closure does not resolve to the handle (it resolves to a constant of that name, or fails): that is lowering's, and pre-existing (§8) |
| 3 | The explicit spelling the refusals suggest (`stack_obj = X; if f(stack_obj) { h.. }`) restored `h` before the condition | High | Fixed (§4.4), in the allocator: pre-existing since Wave 3C. Test `a_condition_reading_the_moved_cursor_keeps_it_until_the_branch` |
| 4 | The `lead` check refused a lifted `self.hop(sim, stack_obj, temps)`, whose bare `temps` tail is not one of the staged forms | Medium | Fixed: an unstaged call needs `count` arguments, and the slot must fall at or after `lead`. Test `a_bare_temps_tail_passes_the_cursor_through` |
| 5 | A glob bound a block under a prelude type name (`Height`) that the loader's glob skips | Medium | Fixed (§2). Unit test |
| 6 | A top-level helper's scope merges every object's blocks, so an object's own block of an imported block's name erases the imported slot for the helper | Medium | Kept. Lowering merges the two blocks (or refuses two that differ), so the object's tree sees one block whose declarations disagree. No slot means the call keeps its arguments and fails the arity check: a refusal, never a wrong cursor, and the same as the object's own scope |
| 7 | A branch that only assigns a mutable handle was refused as a read | Medium | Fixed (§4.2): `reads_handle`. Test `a_handle_only_assigned_in_a_branch_is_no_obstacle` |
| 8 | A unit test named for the incremental build did not run one | Low | Renamed `params_in_source_takes_the_imported_slots` |

## 8. Follow-ups

- **Lift:** write the Wave 7C-1 spelling in the §4.1 positions where a tree's own body stores
  `stack_obj` right before a call taking it, keeping the §4.2 rule.
- **Lift + standard library:** Wave 7C-1 §2.2. The §4.3 audit shows this is what the 567
  condition-position stores wait on.
- **Lint:** `params_in_unresolved_source` binds no imports, so the lint's cursor rules do not
  see an imported fn's slot. Resolving it needs the module loader.
- **Compiler (open):** a store-free forward of an `Option` tree (`self.pick()` as an `Option`
  tree's tail) when the two return temps agree.
- **Compiler (open):** a bare cursor handle inside a closure (`|| h == 11`) does not resolve to
  the handle in lowering (`h.attr[..]` does). A constant of the same name is read instead, or the
  name is unknown. The cursor pass now sees the read (§4.2). Binding the name needs lowering's
  closure scope.
- **Compiler (open):** an ordered walk of a step that assigns a mutable handle, so that a read
  of the moved cursor *before* the assignment refuses a restore placed ahead of it (§4.4).
