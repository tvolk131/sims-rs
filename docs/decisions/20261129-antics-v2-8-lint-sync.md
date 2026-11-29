# `.antics` v2.8 lint sync: #541's words and constants, and `create_object` mode names

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lint.rs`;
  - new `tests/integration/v2_8_lint.rs` (19 tests);
  - two expected strings in `v2/decompile.rs`'s test module, and one fixture in
    `v2_2_lint_polish.rs` (see "Tests that pinned the old spelling").

  No change to lowering, the parser, `v2/fmt.rs`, the lift's code (`v2/decompile.rs` outside
  its tests, `v2/structure_lift.rs`), `open-pack/` or `docs/roadmap.md`.
- **Track:** Track 7, `.antics` v2.8 lint sync (#541's follow-up)
- **Builds on:** [`20261129-antics-v2-8-compiler-stdlib.md`](20261129-antics-v2-8-compiler-stdlib.md)
  (#541: the object and person words, `GenericRoutine`, `InterfaceMode`, `temps`
  pass-through, `init()` / `main()`, scope 37, create modes 10–14).

Every source in the tests is synthetic. The corpus checks below are not committed. They ran on
Track 9's `lift-v2-7-final-{beh,strict}`, 1,191 files each.

## Decision 1: the lint names #541's object and person words

#541's ADR left the lint's word lists to Track 7. They now hold every word lowering names:

- **`OBJECT_WORDS`** gains the 15 object-data words: `graphic` 0, `pace` 17, `in_use` 25,
  `prep_score` 31, `cook_score` 32, `surface_score` 33, `hidden` 34, `dispose_score` 36,
  `wash_dish_score` 37, `eating_surface_score` 38, `clean_score` 39,
  `serving_surface_score` 61, `use_count` 62, `gardening_score` 64 and `wash_hands_score` 65.
  All are writable `i16`s.
  - `self.` still finds `graphic`, `in_use`, `prep_score` and `cook_score` in the static
    `SELF_FIELDS` first.
  - A Sim, `stack_obj` and handles reach all 15 through `OBJECT_WORDS`.
- **`SIM_WORDS`** gains the person words `show_request` 1, `suit` 8, `tick_count` 27,
  `no_motive_decay` 29, `neighbor_id` 31 and `no_idle_interrupt` 71. **`HANDLE_WORDS`** gains
  the same six.
- **`visitor_kind`** (person 32) is now writable in `SIM_FIELDS` and `HANDLE_WORDS`.
  - #541's lowering stores to it.
  - `sim.visitor_kind = 0` and `sim.person[32] = 0` expand to the same `.air`.

### The usual rules apply

The new words use `untyped_engine_field`'s existing safeguards:

- **Trial build.** A word outside the static tables is a proposal. It stands only if the
  rewritten file builds the same bytes.
- **Shadowing.** On `self` and typed handles, a state of the same name wins. `stack_obj`
  never names a state.
- **Text shape.** The cell must be the whole text up to its `]`, on one line.

### A state now shadows the static `self.` names too

The static `SELF_FIELDS` path (no trial build) used to skip the state check. `self.data[0]`
in an object with `state graphic` was spelled `self.graphic`, which reads the state. The check
now uses the object's own members and its template's (`body_scope`, as `raw_local_form`
does):

- **A state of the name in either:** the cell stays as written.
- **A template in another module** (its states are unknown here): the name goes to the trial
  build and stands only if the bytes match. The static field is handed to the trial as it is,
  so `self.id` and `self.room` (static names only) are still proposed.
  - Before, `self.data[7]` in an object built from such a template with `state room_impact`
    became `self.room_impact`. That compiled, but wrote the state.
- **`me.` with a template in another module** goes to the trial build too. Such a template
  may declare a BCON table `me` whose entry `me.<name>` reads. The lint usually sees that
  table, but not when it lints the object without the template's file, beside an unrelated
  template of the same name. In that case `me.person[32] = 1` became `me.visitor_kind = 1`,
  a read-only BCON entry. `raw_local_form` spells `me.` cells by number in that case.
- **A template of the file the object does not build from** shadows nothing. The trial path
  keeps its file-wide state check, which is conservative (it only withholds a proposal) and
  byte-checked anyway.

### `local[N]` blocks spell the new names

`manual_raw_has_builtin` writes a raw `my.data[N]` in its `local[N]` statements with
`raw_local_form`. That spelling now uses `OBJECT_WORDS` too, limited to its `i16` words:

- no flags word (`data_flags`);
- no enum (`ENUM_WORDS`);
- no `ObjectId`.

So the rewrite says `self.surface_score` where the lint would otherwise ask for it next. The
block's finding is still byte-checked as a whole.

## Decision 2: `GenericRoutine` and `InterfaceMode` constants

`untyped_engine_constant` names two more `std::engine` enums:

- **`generic_call(N)`.** The routine argument, positional or `routine:`, becomes
  `GenericRoutine::<V>`. This does not apply when a tree of the file is named `generic_call`.
- **`world.interface_mode == N`.** Also `!=`, `global[19]`, and the literal on either side.
  `N` becomes `InterfaceMode::<V> as i16`, because the global is an `i16`.
- **Imports.** Both use `engine_type_scope`, like `BudgetCategory` and `RefreshMode`. The
  help adds `use std::engine::<Ty>;` unless the file already imports the type or globs
  `std::engine::*`. An item or import of that name blocks the finding.
- **Byte check.** Each finding is proposed and stands only if it builds the same bytes.

### Not covered

- **Orderings** (`world.interface_mode < 2`) are left alone. Modes have no meaningful
  order.
- **`match world.interface_mode { 2 => .. }` arms** are not looked at.

## Decision 3: a `create_object` mode name reads no binding

`create_object(G, mode: stack_slot_2)` passes the identifier to `.air` as written, and the
`.air` parser maps it to the mode number (12). A v2 binding of that name is never read: the
expansion shows `mode: stack_slot_2` either way.

The lint used to count the mention as a read. Two false results followed:

- **A false `uninitialized_local_read`.** `let stack_slot_2: i16; create_object(G, mode: stack_slot_2);`
  reported a read of `stack_slot_2` before any write. Initialising the binding, as the
  finding suggests, adds a node that does nothing.
- **A missed `unused_decl`.** A binding used only as a mode name looked used, so it was never
  reported.

This held for all 14 mode names. #541 added 5 of them (`my_slot_2`, `my_slot_3`,
`stack_slot_2` to `stack_slot_4`); the others were already affected.

**The fix.** For the builtin `create_object`, an identifier `mode:` argument is not a read.
This applies only when the call surely is the builtin (`call_free`):

- no user function of that name may take it (`user_fn`, which counts a glob import as one
  that may);
- the body is not a template's, since an object in another file extending the template may
  declare `create_object`.

It applies in two places:

- `reads_ident`, which the local `unused_decl` uses;
- `first_unassigned_read`, which `uninitialized_local_read` uses. Its other builtins ask
  whether a user function surely takes the call (`sure_user_fn`). `create_object` asks
  whether one may, so an imported or template-provided `create_object` that reads `mode` keeps
  the finding.

`local:` (read by `local_pos` / `turned`) and every other argument still count.

**Left as is.** `const_used` counts the mention by name. So a `const` used only as a mode name
still counts as used, and `unused_decl` stays quiet for it. This is conservative (a missed
warning, never a false one) and was not changed.

## Decision 4: what the v2.8 audit found correct

These rules were checked against #541's additions with synthetic probes. Each case is pinned
by a test, and none needed a change:

- **`temps` pass-through** (`f(temps)`, `f(sim, temps)`):
  - The contextual word is no local, so neither `unused_decl` nor
    `uninitialized_local_read` fires.
  - A scoped `let temps` is its own binding: unused in its scope, and not read by a
    pass-through after the scope.
  - An unwritten `let temps: i16;` passed as an ordinary argument is a read.
- **`init()` / `main()`:** no `unreachable_code`, `unused_decl` or read finding.
- **`h.type_attr[N]`, `h.has_function[N] as i16`:**
  - Lowering saves and restores `stack_obj` around a handle's cell, so
    `stack_obj_clobber_after_self` correctly ignores them.
  - An unwritten handle is a read.
- **`stack_obj.type_attr[N]`:** writes no `stack_obj`, so no clobber.

### Skipped as a dud: `scope(35 | 37, N)` in raw `local[N]` blocks

`raw_local_form` could spell `.air`'s `scope(37, N)` as `stack_obj.type_attr[N]` and
`scope(35, N)` as `stack_obj.has_function[N] as i16`. In the corpus:

- 35 behavioral and 49 strict raw blocks hold both a `scope(35 | 37, N)` and a `local[N]`.
- None of them is made only of `DST OP SRC` lines (most test the cell in an `if`).

So the spelling would add no finding. Track 9's re-lift is the place to turn those cells
native, and the spelling was not added.

## Verification

- **`cargo test --release -p sims-antics`:** passes, including the 19 new tests.
- **`cargo fmt --all -- --check`** and **`cargo clippy -p sims-antics --all-targets -- -D warnings`:** clean.
- **`open-pack/`:**
  - `lint --deny-warnings`: 0 findings.
  - `fmt --check`: clean.
  - The build is byte-identical to #541's.
  - 161/161 specs pass (`open-pack/tests` plus `crates/sims-antics/tests/test_runner`).
- **Corpus lint:** see the next section.

## Tests that pinned the old spelling

Two existing tests assumed a cell had no name, and #541 gave it one:

- **Two lift tests in `v2/decompile.rs`** expected `stack_obj.data[25] = 100;`. The lift
  applies the lint's suggestions, so it now writes `stack_obj.in_use = 100;`.
  - Their point (the cell is named on `stack_obj`, not `self`) is unchanged.
  - One of them now also checks for no `self.in_use`.
  - Only the test module changed. This file is Track 9's: the edit touches two lines, so a
    merge with their work should be clean.
- **`v2_2_lint_polish.rs`'s "unnamed person words" fixture** used person word 8, which is
  now `suit`. It uses word 30 instead.

## Corpus lint

The corpus is Track 9's `lift-v2-7-final-{beh,strict}`, 1,191 files each, linted before (#541's
binary) and after:

| mode | total before | total after | `untyped_engine_field` | `untyped_engine_constant` | other rules |
|---|---:|---:|---|---|---|
| behavioral | 1,541 | 8,383 | 1,003 → 7,568 | 365 → 642 (+248 `GenericRoutine`, +29 `InterfaceMode`) | unchanged (148 `prefer_method_syntax`, 24 `manual_raw_has_builtin`, 1 `collapsible_if_chain`) |
| strict | 1,382 | 6,383 | 751 → 5,557 | 258 → 453 (+166 `GenericRoutine`, +29 `InterfaceMode`) | unchanged (283 `manual_raw_has_builtin`, 89 `prefer_method_syntax`, 1 `prefer_question_mark`) |

- **No finding was lost.** Every finding before is still reported, matched by rule, place and
  message, so the new proposals did not crowd any out of the trial budget.
- **The largest new names:**
  - behavioral: `graphic` (174 → 1,391), `tick_count` 685, `surface_score` 621, `hidden` 585,
    `pace` 515, `clean_score` 495, `in_use` 428;
  - strict: `graphic` (174 → 1,103), `tick_count` 660, `hidden` 420, `clean_score` 400.
- **Why so many.** The corpus was lifted before #541 named these cells. Track 9's Step 2 sweep
  with this linter should take them back toward 0.

**Spot check.** 48 files were picked: the ones with the most new findings, ones with the new
constants, and a spread across the corpus. Every `untyped_engine_field` finding and every new
constant finding was applied to them (1,272 edits, imports included). Each file expands to the
same `.air` as before.

- The only textual difference is `.air`'s `stack.person.priority` against
  `stack.person[33]`, from the existing `priority` name.
- The `.air` parser reads both as the same operand (scope 19, index 33).
