# `.antics` v2 soundness fixes and the test runner's temp folders

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lower/{inline,builtins,ast_facts,env,callable}.rs`;
  - `src/v2/lint.rs` (the build budget);
  - `src/test_runner/tests.rs`;
  - new `tests/integration/v2_9_soundness.rs`.
- **Track:** Track 8 (compiler), follow-ups to #541 and #544
- **Builds on:** [`20261129-antics-v2-8-compiler-stdlib.md`](20261129-antics-v2-8-compiler-stdlib.md) (#541)

Every source and name in the tests is synthetic.

**Byte identity.** Every fix below builds the same bytes as before for all 2,382 v2.8 lifts
(`cache/track9/lift-v2-8-final-{beh,strict}`) and for the open pack. Only sources that hit
the fixed hazards change.

## 1. The test runner's unit tests leave `$TMPDIR` as they found it

**Problem.** `src/test_runner/tests.rs` made 53 `sims-antics-test-runner-<pid>-*` folders
(packs, specs and FIFOs) under the system temp folder on every run, and never removed them.

**Fix.** Each folder is now a `ScratchDir` guard that removes the folder when it drops. Test
bodies keep the guard alive while they use the path. A `cargo test --release -p sims-antics`
run now leaves the `$TMPDIR` entry count unchanged.

## 2. `&mut` borrows of a stack object's cells snapshot the cursor

**Problem.** #541 refused `&mut stack_obj.type_attr[i]` (scope 37). The same hazard was still
open for the other `stack.*` cells: `stack_obj.person[i]`, `stack_obj.attr[i]` and a Sim tree's
`self.n`.

A helper (or a later argument) that moves `stack_obj` before writing through the borrow would
write the object the cursor had moved to.

**Fix.** When a `stack.*` cell is borrowed and the callee may move the cursor, the borrow
records `stack_obj` first and writes like a foreign cell: set, store, restore. "May move" is
true when any of these holds:
- the callee's body or its parameter defaults, or the call's arguments, contain an explicit
  move;
- the conservative self-save scan flags them;
- an argument names a `&mut ObjectId` parameter bound to `stack_obj` itself. A helper that
  writes through such an alias moves the cursor where no scan of its body can see it.

A call that cannot move the cursor is unchanged. That includes a Sim tree's own Sim words in
an argument, and the default of a parameter the call supplies (it never runs).

A snapshot borrow is still the stack cell it was taken from for `with lock`, so locking it
again in the helper stays a re-entrant lock. Stepping one in place (`inc_lt(&mut *p, n)`,
`random_into`) inside a helper that moves the cursor is refused with that reason.

`inc_lt` / `dec_gt` evaluate the bound before the compare. A bound that may move the cursor
(including one that names such an alias), with a `stack.*` cell as the counter, is refused
with advice to compute the bound into a local.

**Not changed.** These predate this change:
- A flag method on a stack cell, `stack_obj.x.set(f())`, still evaluates the argument before
  the store, as `stack_obj.x |= f()` does.
- `with lock(x)` on a stack cell resolves `x` once. A body that moves the cursor unlocks the
  cell on the new object.

## 3. A handle named like a BCON table is a cursor move

**Problem.** In a Sim tree, the self-save scan took `name.person[i]` or `name.type_attr[i]` for
a BCON read whenever `name` matched a table's snake-case name. A parameter or local with that
name then hid its cursor move, and `self.n` after it wrote the handle's object.

**Fix.** The scan treats only a whole `Table.entry` as a constant read. Any other field or index
of a table-named handle counts as a move. Direct `table.entry` reads are unchanged.

## 4. `f(temps)` consults every declaration of the callee's tree

**Problem.** #541 checked only the declaration the call names. An `extern` alias with `i16`
parameters could pass the temps to a tree that another declaration of the same id types as a
`bool` or a closed enum.

**Fix.** The pass-through is refused when any other declaration of the id that the calling
object sees takes a parameter not every word is a value of. Those declarations are an own
tree with that id or an `extern` fn in a block the object sees. A parameter type that does not
resolve also counts as refusing.

**Still trusted.** These cases are trusted:
- a tree with a single declaration, and its library's declared types (the compiler cannot see
  a library tree's real parameter use);
- declarations in another object of the same file;
- calls with explicit arguments to an alias, whose values the caller writes out.

`std::globals` declares only `i16` parameters.

## 5. Other rules' refusals no longer starve `untyped_engine_field`

**Problem.** The lift asks the lint for `untyped_engine_field` suggestions and applies the ones
that build the same bytes. The lint byte-checks findings in groups under one 48-build budget,
halving failing groups. Untried findings are silently dropped.

In large files, about thirty `prefer_if_let` findings that each build other bytes (the
binding takes a frame word) took the whole budget. The last engine-field finding was then
never tried. That is why some object-data `person[8]` sites in the lifts stayed numeric where
`suit` builds the same.

**Fix.** `untyped_engine_field` findings group apart from other rules' findings and have their
own 48-build budget.

**Result.** Relifting the affected objects names every such site. The relift verdicts are
unchanged, as is `DIFFERENT: 0`.

**Remaining.** `me.person[8]` in an object-context tree (no Sim parameter) stays numeric:
`me` is the object there, and a Sim name does not apply.
