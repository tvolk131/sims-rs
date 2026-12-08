# `.antics` v3.2 Wave 6D-2B: Delete `lock =`, `with lock` and `defer`

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics` (AST, parser, lowering, analyses, cursor and temp-binding
  checks, specialization, formatter), `crates/sims-antics-lint`, `crates/sims-antics-lift`,
  `crates/sims-antics-verify`, and the tests of all four.
- **Builds on:** [Wave 6D-1](20261208-antics-v3-2-wave6d1-mutex-and-mir-drop.md), which added
  `Mutex<T>`, `try_lock`, `is_locked`, `on_drop` and `defuse` as MIR drop glue, and
  [Wave 6D-2A](20261208-antics-v3-2-wave6d2a-open-pack-mutex.md), which moved every
  `open-pack/` object off the old forms.

## 1. Problem

After Wave 6D-2A, nothing in `open-pack/` used the three old locking and cleanup forms:

- `#[interaction(.., lock = self.field)]`;
- `with lock(place) { .. }`;
- `defer { .. }`.

The compiler still carried all three beside the guard model: two `V2Stmt` variants
(`WithLock`, `Defer`), the interaction attribute's `lock` argument, and an arm for each in
the parser, lowering, analyses (definite initialization, flow, cursor handles, temp bindings,
specialization), the formatter, the linter and the lifter. That meant two models for one job.
Every new analysis had to handle both, and the old `lock =` form had the double-take bug that
Wave 6D-2A §2.2 describes.

## 2. Decision

### 2.1 One model

`Mutex<T>` fields with `try_lock` / `is_locked` guards, and `on_drop(|| { .. })` scope guards,
both lowered as MIR drop glue, are the only locking and cleanup model. A guard lives to the
end of its block. `drop(g)` releases it early, and `g.defuse()` forgets an `on_drop`.

### 2.2 The old forms are deleted

Removed from the language and from every crate that handled them:

- `V2Stmt::WithLock`, `V2Stmt::Defer` and the interaction attribute's `lock` field;
- their parser rules, lowering, analysis, cursor, temp-binding and specialization arms;
- their formatter, lint and lifter handling;
- the lifter's `with lock` text mutation and its keyword-list entries (`with`, `defer`,
  `lock`, `unlock`).

There is no compatibility path. The parser rejects each form with an error that names its
replacement:

| Written | Error |
|---|---|
| `with lock(..) { .. }` | `'with lock(..) { .. }' was removed: make the field a 'Mutex<()>' and take it for the rest of the block ('let Some(_guard) = self.occupied.try_lock() else { return false; };')` |
| `defer { .. }` | `'defer { .. }' was removed: bind an 'on_drop' guard for the rest of the block ('let _cleanup = on_drop(\|\| { .. });')` |
| `#[interaction(.., lock = ..)]` | `'#[interaction(.., lock = ..)]' was removed: make the field a 'Mutex<()>', take it in the action (..) and test '!self.occupied.is_locked()' in the guard` |

`with` and `defer` are not reserved. They stay plain names (`let defer = 1;` compiles, and so
does `unsafe { defer }` as a block's tail value), and the removal errors fire only on the old
statement shapes: `with` followed by `lock`, and `defer` followed by `{`. A test pins both
(`the_removed_lock_and_defer_forms_name_their_replacements`).

`.try_lock()` on an indexed word (`other.attr[0].try_lock()`), which `with lock(..)` used to
accept and refuse in lowering, now reaches the same check as any non-`Mutex` place: `'.try_lock()'
needs a 'Mutex<()>' or 'Mutex<ObjectId>' field, found 'i16'`. Before, it fell through to a method
call and failed with a less helpful `let Some(..) = .. else` error.

The messages for jumps out of a cleanup are now the `on_drop` ones, for example `'return'
cannot leave an 'on_drop' closure` and `'cancel_on_abort' is not allowed inside an 'on_drop'
closure`.

### 2.3 Linter: scope-exit cleanups for `on_drop`

The `stack_obj` clobber lint (`clobber_walk_list` in `sims-antics-lint/src/control.rs`) used to
run each `defer` body when control left its list. A guard's scope is the rest of its block,
nested inside the `Guard` statement (an `if let` lock's scope is its `then` block). The walk
therefore:

- follows that nesting as the rest of the list, for `on_drop` guards and for locks taken by
  `let .. else` or `?` (whose `else` is walked as a branch that leaves);
- keeps the pending closures on the linter as a stack, so a nested block sees its enclosing
  lists' closures;
- runs a closure at `drop(g)` and forgets it at `g.defuse()`, at the top level or in a nested
  block (where the release holds on that path only);
- skips a closure at its scope's end when every path releases it first;
- runs the pending closures last first where control leaves the block;
- gives a closure the binding it names: an assignment after registration changes what it sees,
  while a later `let` of the same name hides the new binding from it.

A labelled block whose last statement (inside a guard's scope) is its own `break 'b;` still
hands its state past the block. The ported label-lint tests pin all of this, and three new ones
cover branch releases, lock scopes and reassigned handles. Other lint passes
(`mut_bindings`, `slot_params`, `temp_binding`) read an `on_drop` guard through `guard_view`,
as the compiler's analyses do.

### 2.4 Verifier

The lock prover's description of untested takes no longer names the legacy shapes. A tree that
stores into a lock word without testing it first can now come only from raw bytecode. The rule
itself is unchanged.

The `wave5a` busy-stereo proof fixture now uses a `Mutex<()>` field and a `try_lock` guard.

### 2.5 Tests

Every test of the old syntax was read:

- **Deleted, because it tested nothing else:**
  - the deduplication of `lock =` guard trees;
  - `P1-2` (a guard nested inside a `defer`, which `on_drop` cannot express);
  - `a_lock_sets_its_local_without_reading_it`;
  - the `&self` `with lock` refusal (Wave 6D-1 covers the `Mutex` one).
- **Ported to `Mutex<()>` / `on_drop`:** every test of something other than the syntax. This
  covers:
  - definite initialization and LIFO cleanup order;
  - cursor-handle and `stack_obj` snapshot unlocks (`v2_9_cursor_soundness::locks`, now
    checked against the written-out `try_lock` take);
  - temp-binding ranges;
  - label and clobber lints;
  - slot analysis;
  - for-loop inversion with a cleanup on `continue`;
  - VM behaviour specs (LIFO order, rollback on failure, guards hiding interactions while
    locked, autonomy guards);
  - the VM spec file `tests/vm/wave6d1-guards`;
  - a lock held across a cancel inside a helper: the R1 probe's helper now takes its own
    mutex, so unwinding a guard the helper acquired stays covered;
  - lock re-entry across a helper (`a_helper_retaking_its_callers_mutex_is_refused`), in place
    of `a_snapshot_borrow_of_a_locked_cell_is_re_entrant`, which needed a `&mut bool` alias of
    a lock word;
  - lock-target diagnostics (`a_try_lock_needs_a_declared_mutex_field`): a missing field, a
    plain word, and a foreign object's `attr[0]` or unknown field, in place of `bad_lock`.
- **Renamed:** test, object and file names that said `defer` or `lock` now say `on_drop` or
  `cleanup`.

### 2.6 Formatter: one-line `if` arguments reach the fixed point in one pass

`fmt(fmt(src)) != fmt(src)` for any one-line `if .. { a } else { b }` value used as a call's
argument, `foo(if c { 1 } else { 2 })` included. The formatter chose each group's frame before
it marked the `if`'s arms as inline. The arms counted as blocks, which broke the group and
put the `if` on its own line. The next pass then saw an `if` that was no longer written on one
line, and split it.

The inline arms are now marked before frames are chosen. A one-line `if` value then stays on
one line in its group, as the rule in `fmt.rs` already said it should. If its group breaks for
another reason (a comment, a block) and the `if` starts an element of it (after `(` or `,`),
the `if` goes on its own line and is split in the same pass.

Only the `if`'s own arms are marked: braces in its test (`if unsafe { .. } {`) keep their own
layout. A value after `=` in a broken group (a parameter default,
`x: i16 = if true { 1 } else { 2 },`) stays on its line, as before. The regression test
`a_one_line_if_argument_is_formatted_in_one_pass` covers:

- four kept shapes;
- an `unsafe` test in a broken call;
- a parameter default in a broken signature (unchanged output);
- the broken-group split;
- idempotence.

The lift's `format_settled` loop, which formatted up to four times to reach the fixed point, is
removed: one `format_v2_source` call settles.

## 3. Verification

- **Parity:** all 30,707 compiled IFF / WAV / pack hashes are byte-identical to `origin/main`.
  These cover `open-pack/` and the strict and behavioral lift corpora.
- **`sims-antics test open-pack`:** 604 passed (89 inline, 515 spec).
- **`sims-antics verify open-pack`:** 27 objects, 247 BHAVs, 99 lock invariants proven,
  0 violations.
- **check-corpus:** identical, file for file, to `origin/main` (post-#908) on both lift corpora:
  - strict: 10,021 warnings in 973 files, 409 files `lint --fix` would change;
  - behavioral: 9,031 warnings in 915 files, 422 files;
  - both: 0 check failures, 0 unformatted, 0 lint errors, 0 fix errors.
- **Gates:**
  - `cargo +1.99.0 test` of `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and
    `sims-antics-verify`: all pass;
  - `cargo fmt --check` and `clippy --all-targets -D warnings`: clean;
  - the three `cargo doc -D warnings` builds: clean;
  - `scripts/check_repository.py --history HEAD`: 0 violations.

## 4. Size

Measured against `origin/main` with `git diff --shortstat`, this ADR excluded:
**+1,717 / −1,808, net −91 lines** across 110 files.

The deletions in the compiler, the lifter and the old tests are mostly offset by the linter's
new guard-scope walk (§2.3), the formatter fix (§2.6), and the tests that port and extend
coverage (§2.5).

| Area | Added | Deleted |
|---|---|---|
| `sims-antics` src (38 files) | 568 | 820 |
| `sims-antics-lint` src (16 files) | 327 | 125 |
| `sims-antics-lift` src (13 files) | 15 | 127 |
| `sims-antics-verify` src (1 file) | 2 | 2 |
| tests (42 files) | 805 | 734 |
