# `sims-antics-lint` / `sims-antics-lift`: `.antics` v3.3 Wave 8A-2: Spawns as `Option<Object>`, Dialog Fields

*Decided 2026-12-10.*

- **Status:** Accepted
- **Builds on:** [Wave 8A-1](20261210-antics-v3-3-wave8a1-spawn-option-flags-and-rel.md) §5 (the
  compiler forms this wave lifts onto) and
  [Wave 7G-2](20261210-antics-v3-3-wave7g2-set-to-next-first.md) (the same sweep for
  `SetToNext::..first()`).
- **Scope:**
  - **Lint:** `sims-antics-lint/src/builder_args.rs` (a `Dialog`'s `.flags(N)` under
    `untyped_engine_constant`), `cursor_handle.rs` (spawn handles unannotated; a spawn-guards-only
    mode), `entry.rs` / `lib.rs` (`LintMode::SpawnHandles`, `lint_v2_spawn_handles`),
    `body_facts.rs` (`keeps_entry_object` takes an object-form `spawn()`).
  - **Lift:** `decompile/spawn_forms.rs` (new pass `Model::spawn_forms`), `decompile/ladder.rs`
    (the places of both new passes), `decompile/polish.rs` (`Model::spawn_handles`: strict
    mode's spawn guards).
  - **Tests:** `sims-antics-lint` `tests/integration/v3_3_wave8a2_lint.rs` and
    `sims-antics-lift` `src/decompile/tests/wave8a2_spawn_forms.rs` (new); three lift
    assertions now expect `Some(obj)` for a spawn.
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and open-pack.
  Every rewrite writes a form the compiler already takes (Wave 8A-1).

## 1. Problem

Wave 8A-1 gave the compiler `CreateObject::new(..)..spawn()` as an `Option<Object>`, an
unannotated `Some(o)` handle for it, `PushFlags::NameFromRunning`, false-edge reads of a
`#[temp(k)]` binding, and named `Dialog` field methods. In `v106-8b1` the lift wrote none of
them:

| Site | beh | strict |
|---|---|---|
| `Some(obj: Object) = CreateObject::new(..)..spawn()` | 1,121 | 0 |
| `..spawn_into_stack()` | 1,066 | 1,778 |
| `Dialog::..().flags(N)` | 724 | 543 |

## 2. Kept

### 2.1 Spawn handles without `: Object`

`cursor_handle`'s guard fold writes a spawn's handle as `let Some(obj) = S.spawn() else { .. };`
/ `if let Some(obj) = S.spawn() { .. }`: the pattern's type is the spawn's `Option<Object>`, and
the bytes are the same. A search's handle (`find_best_object`, a tree's `-> Option<ObjectId>`)
keeps its `: Object`, which says which of its two forms the handle is.

### 2.2 Strict mode folds spawn guards

Strict mode keeps the cursor's spelling: `cursor_handle` is a behavioral pass because a handle
moves reads of `stack_obj` past nodes the strict proof pins. A spawn guard is the exception:
`if !S.spawn_into_stack() { leave } .. stack_obj ..` and `let Some(obj) = S.spawn() else { leave
};` lower to the same nodes, in the same order, as the guard the compiler desugars the latter
into. So strict mode now runs `cursor_handle` too, in a mode (`LintMode::SpawnHandles`,
`lint_v2_spawn_handles`) that folds a guard whose test is a spawn and proposes nothing else: no
fallback handle insert, no other guard. Each fold is kept where the object builds the same
bytes.

The strict pass (`Model::spawn_handles`) runs after the cursor passes (walks, `.on(o)` targets,
`mut_cursors`) and before `quarantine_registers`, so the reads it renames never get an
`unsafe { }`. Run before the cursor passes, as behavioral mode's `cursor_handles` is, a spawn's
`Some(obj)` took the file's `obj` first: `mut_cursors` then named its handle `obj_1` in that body,
which became the file's handle name (`for obj_1 in SetToNext::..` in 159 files), and some files'
handle rounds no longer settled (a tree kept its `unsafe` cursor). After them, a spawn's handle
takes a name its body leaves free.

Strict mode also leaves two guards to the passes after it:

- a guard that leaves a labelled block (`if !S { break 'b; }`): the block passes later write it
  `if S { .. }` (behavioral mode's `if let Some(obj) = S { .. }`), which the fold to
  `let .. else { break 'b; };` would keep a labelled block;
- a read under a `#[padN]` attribute, which stays the register's statement inside `unsafe { }`:
  a named read next to it splits that block in two.

### 2.3 The `Option` forms of a spawn nothing reads by name

A new pass, `spawn_forms`, writes the spawns left after the handles, where nothing reads the new
object through the cursor:

| Before | After |
|---|---|
| `S.spawn_into_stack()` in a test (`if`, `&&`, `\|\|`, `return`, a tail, a value) | `S.spawn().is_some()` |
| `!S.spawn_into_stack()` there | `S.spawn().is_none()` |
| the statement `S.spawn_into_stack();` | `let _ = S.spawn();` |

The forms follow Wave 7G-2's `.first().is_some()` / `.is_none()`, which drop a `!` and say what
the test asks. A site is written only where nothing then uses the object it leaves in the cursor:

- nothing after it in its tree's body reaches the cursor: no word naming a stack (`stack_obj`,
  `stack_slot`, `StackAhead`, ..), no raw block, and none of the builtins that act on the
  cursor's object (`FindLocation`, `Rel::from_me()` / `to_me()`, `PushInteraction`, `Route`,
  `GoToRelative`, `look_towards`, `notify_out_of_idle`);
- inside a loop, none anywhere in the loop (or in an enclosing one), which may come round to a
  use before the site; a loop's range is taken from the tree's AST, so a block in its
  condition (`while unsafe { .. } < 3 {`) does not cut it short;
- no `on_drop` or `try_lock` guard in the body, whose glue runs at the exit with the cursor;
- not in an inline helper (`fn` without a tree), which shares its caller's cursor;
- a body two interactions share is written once.

A call of another tree inherits the cursor and is not modelled, as in Wave 7G-2.

Elsewhere `spawn_into_stack()` says what the code relies on, the object in the cursor, and is
kept. A statement takes `let _ =` only where it is the last thing its tree does: nothing but a
`return` of a value that calls nothing, a `panic!()`, a literal tail, or the end of the body
follows it (an enclosing `if`'s `else` arms are skipped), and it is in no loop. `let _ =` says
the object is dropped, so nothing after it may act on the cursor's object without naming it. A
statement with more code after it keeps `spawn_into_stack();`.

The pass runs after the cursor handles and the first finds and before the final joins
(`final_common_tails`), whose `collapsible_same_arms` may then take the shorter test. Its change
counts as theirs, so the gated and late lint fixes run again and the lift stays at
`lint --fix`'s fixed point. It keeps the sites where the object builds the same bytes (together,
then in halves, at most 8 builds).

### 2.4 A `Dialog`'s flags as its fields

`untyped_engine_constant` now proposes a `Dialog::..().flags(N)` as the builder's field methods,
in `lint --fix` and (as a lift spelling rule) in the lift:

| Bits of `N` | Method |
|---|---|
| 0 (`0x01`) | `.inform()` |
| 1–3 (`0x0E`) | `.icon_mode(m)` |
| 4–6 (`0x70`) | `.temp(t)` |
| 7 (`0x80`) | `.non_modal()` |

So `.flags(6)` is `.icon_mode(3)`, and `.flags(135)` is `.inform().icon_mode(3).non_modal()`.
The fields pack into the same byte. The rule leaves `.flags(0)`, a value over 255, and a chain
that already sets a field another way (`.flags(..)` again, `.inform()`, `.icon_mode(..)`,
`.temp(..)`, `.non_modal()`), before or after the flags. `.flags(N)` ORs into the fields while
the field methods overwrite theirs, so the merge is the reader's to make.

### 2.5 `keeps_entry_object` and `spawn()`

A Sim tree that moves the cursor on purpose keeps `self` in a saved entry object, so
`stack_obj_clobber_after_self` does not walk it. The check matched `spawn_into_stack` only; it
now matches an object-form `spawn()` too (`.is_some()`, `.is_none()`, `let _ =`, `Some(o)`), so
a tree whose spawns the lift writes in `Option` form is still known to move the cursor. A spawn
bound to its id (`Some(id: ObjectId)`) or to another type restores the cursor, and so does not
count.

## 3. Already landed, or not kept

- **`PushFlags::NameFromRunning` (target 3):** `v106-8b1` already has it (416 beh, 312 strict
  sites) and no `PushFlags::from_raw(0x08)`: Wave 8A-1's lint proposal, applied by the lift's
  spelling rules, wrote it in Wave 8B-1's relift. The `.flags(8)` sites left are `Dialog`'s (§2.4).
- **False-edge `#[temp(k)]` reads (target 5):** also already in `v106-8b1`. `temp_binding` asks
  the compiler's `check_binding` whether a range holds, and Wave 8A-1 taught `check_binding` the
  false edge, so Wave 8B-1's relift (on top of #953) named them. Wave 8A-1 §5's example
  (`} else if temp[0] <= -50`) reads `roll` in all 10 `v106-8b1` files that had it in
  `v105-7j2`. A census of every binding `temp_binding` still tries and the compiler refuses in
  `v106-8b1` (`beh`) finds no false-edge read left. Of the refusals with a `try_*` between the
  store and the read (49 in all):
  - 33 read on the **true** edge of a `Rel::..try_get` into another place, inside a
    `for obj in SetToNext::person()` walk (refused by design: the store may have written the
    register);
  - 8 follow a statement-form `Rel::..try_get(&mut temp[0]);` (Wave 7J-1 §3.2, out of scope);
  - 5 bind a register again inside its own range (Wave 7J-2 §3.2);
  - 3 read after a call that may write the register.

  No lint change was needed; the census tool is not part of this change.
- **A bare spawn statement mid-body as `let _ = S.spawn();`:** not kept. With code after it, the
  cursor holds the new object for whatever follows (an engine primitive or a called tree may act
  on it), and `let _ =` would say it is dropped.

## 4. Measured

Full relift of all 1,191 objects, `v106-8b1` → `v107-8a2`:

| | beh | strict |
|---|---|---|
| Verdicts | 26,206/26,206 proven (2,395 identical, 23,811 equivalent); 0 inconclusive, 0 omitted, 0 different | 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different (unchanged) |
| `check-corpus` | 0 failures, 0 unformatted, 0 lint errors, 0 files `lint --fix` would change | the same |
| Lint warnings | 7,099 in 776 files (unchanged) | 8,387 in 897 files (unchanged) |
| Per-file idiom floors vs `v106-8b1` | 0 regressions | 0 regressions |

| Spelling | beh before | beh after | strict before | strict after |
|---|---|---|---|---|
| `..spawn_into_stack()` | 1,073 | 816 | 1,782 | 842 |
| `Some(obj: Object) = CreateObject::new(..)` | 1,121 | 0 | 0 | 0 |
| `Some(obj) = CreateObject::new(..)` | 0 | 1,121 | 0 | 703 |
| `.spawn().is_some()` / `.is_none()` | 0 / 0 | 215 / 15 | 0 / 0 | 201 / 14 |
| `let _ = CreateObject::new(..)..spawn();` | 1 | 25 | 0 | 22 |
| `Dialog::..().flags(N)` | 724 | 0 | 543 | 0 |
| `.icon_mode(..)` / `.inform()` / `.non_modal()` | 0 / 0 / 0 | 722 / 59 / 57 | 0 / 0 / 0 | 540 / 59 / 57 |
| `unsafe {` | 26,092 | 26,092 | 32,012 | 31,454 |
| `stack_obj` | 26,730 | 26,730 | 54,712 | 53,509 |
| `if let Some(` | 883 | 880 | 75 | 448 |

The three `if let Some(` fewer in beh are a join the unannotated pattern opens: in three
objects, `if roll == 0 { if let Some(obj) = S { .. } else { E } } else { E }` is now
`if roll == 0 && let Some(obj) = S { .. } else { E }`, one copy of `E` fewer. In strict mode a
spawn's handle is `obj_1` in 30 places (2 files) whose body's own cursor handle is `obj`, as
behavioral mode already names them. open-pack builds byte-identical to `main`, verifies with 0
violations, passes 604/604 tests, and is `check-corpus` clean.

## 5. Review

One review round on the full diff found five issues and three smaller ones, all fixed with
tests:

- a body two interactions share was scanned twice (duplicate rewrites, a panic): bodies are
  deduplicated;
- the cursor use criterion was `stack_obj` only: it now takes raw blocks, every word naming a
  stack, the builtins acting on the cursor's object, and refuses a body with an `on_drop` /
  `try_lock` guard (§2.3);
- a loop's range was cut short by a block in its condition: ranges now come from the AST;
- running last, the pass could reopen a `lint --fix` edit (`collapsible_same_arms`' line limit):
  it now runs before the final joins, inside their rerun window;
- a spawn bound to its id counted as moving the cursor, silencing
  `stack_obj_clobber_after_self` (§2.5);
- a parenthesized `Dialog` chain followed by a field method, a compound tail
  (`a && !S.spawn_into_stack()`), and `lint_v2_spawn_handles` returning other rules' findings.

The first full relift after the review also found strict-mode floor regressions in 15 files
from the spawn fold's placement and two guard shapes; §2.2 records the fix (the fold after the
cursor passes; the labelled-exit and `#[padN]` guards left), after which all 1,191 files hold
their floors in both modes.
