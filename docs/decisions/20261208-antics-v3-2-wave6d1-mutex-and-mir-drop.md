# `sims-antics`: `.antics` v3.2 Wave 6D-1: Scope-Exit Drop, `Mutex<T>` and `on_drop`

*Decided 2026-12-08.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 front end (`crates/sims-antics/src/v2/{ast, fmt, cursor,
  specialize, temp_bindings, parser/*, analysis/*, lower/*}`), the walkers of
  `sims-antics-lint` that match on statements, and tests in both crates.
- **Builds on:** [Wave 6C](20261207-antics-v3-2-wave6c-mut-cursors.md) and the cleanup engine
  `with lock` and `defer` already use (`v2/lower/scope.rs`).
- **Policy:** blank slate. The only compatibility bound is the compiled output: the IFF, WAV
  and FAR bytes of all 2,382 v78 files, the 27 open-pack objects and the open-pack FAR must
  not change. `#[interaction(.., lock = ..)]`, `with lock(..)` and `defer { .. }` still
  compile exactly as before. Wave 6D-2 moves open-pack to the new forms, updates the
  verifier and the lifter, and deletes the old forms.

## 1. Problem

Three forms in the language do the same job: run some code on every way out of a scope.

- `#[interaction(.., lock = self.occupied)]` sets a word on entry and clears it on exit.
- `with lock(self.occupied) { .. }` does the same around a block.
- `defer { .. }` runs a block when its scope ends.

Each one has its own syntax and its own lowering rules. Rust does this job with one model:
a value that has drop glue. Wave 6D replaces the three forms with that model. This PR adds
the model next to the old forms.

## 2. Decision

### 2.1 Guards and their scope

A **guard** is a value with drop glue. Its glue runs on every exit from its scope, newest
guard first (LIFO). There are two kinds:

| Kind | Made by | Glue |
|---|---|---|
| `MutexGuard<T>` | `place.try_lock()` / `place.try_lock(holder)` | `place = 0` |
| `ScopeGuard` | `on_drop(\|\| { .. })` | the closure's body |

The guard forms are:

```rust
let Some(_g) = self.occupied.try_lock() else { return false; };  // else block must leave
let _g = self.occupied.try_lock()?;                              // error exit when held
if let Some(_g) = self.occupied.try_lock() { .. } else { .. }    // scope = the if block
let _g = on_drop(|| { self.n = 0; });
let rollback = on_drop(|| { .. }); ..; rollback.defuse();
drop(g);                                                         // glue runs now
```

The parser nests the statements after a `let` guard in its block into the guard's scope
(`V2Stmt::Guard::body`). For `if let`, the scope is the `if` block. A guard is **not a
value**. Its name may appear only in `drop(g);` and `g.defuse();`, which the parser turns into
`V2Stmt::Release`. Any other mention is refused when the file is parsed: reading the guard,
assigning it, passing it, returning it (`return g`), moving it (`let h = g`), or binding the
name again in the guard's scope. `let _ = ..try_lock()` / `let _ = on_drop(..)` is refused,
because Rust would drop the value at once. A guard takes no `mut` and no type annotation.

### 2.2 The drop engine

Guards reuse the cleanup frames that `with lock` and `defer` already use. A guard pushes a
`ScopeFrame` whose first `CleanupAction` is its glue: `Unlock(place)` for a mutex, `Defer{..}`
for `on_drop`. A `defer` later at the top level of the guard's scope adds its own action after
it. The frame also holds a `GuardFrame` (the guard's name, its mutex, and the glue a release
took). Each kind of exit already emits the frames it leaves, newest first:

| Exit | Emission |
|---|---|
| fall off the end of the scope | the frame pops and runs its glue |
| `return` | every frame (`emit_all_cleanups`) |
| `break` / `continue`, with or without a label | the frames up to the target loop or block |
| `?`, `assert!`, `panic!()` | every frame, then the error exit |
| a `#[cancel_on_abort]` loop that propagates its abort | the frames up to the enclosing loop |

When a body always returns, its frame is discarded rather than popped. Every path out of it
has already run the glue. Guards and `defer` blocks share these frames, so they drop in one
LIFO order.

### 2.3 Releases: no drop flags

`drop(g)` runs the glue at that point. `g.defuse()` forgets the glue (`ScopeGuard` only: a
`MutexGuard` is released with `drop`). Either one consumes the guard. The compiler decides
statically which paths have consumed it:

- **A release takes only its guard's glue** out of the frame. A `defer` written after the
  guard still runs when the scope ends.
- **A release at the top level of the guard's scope** consumes the guard for the rest of the
  scope. Later exits emit nothing for it.
- **A release in a nested block** (an `if` arm, a loop or a block) must be followed by a
  `return` on every path, up to the end of the block that holds it. Nothing after it in that
  block may `break` or `continue` out of the block (`flow::jumps_out`). So no path where the
  guard is consumed joins a path where it is live. The glue is restored for the code after
  that block.
- **Any other conditional release** is refused: "must be followed by a return on every path,
  with no 'break' or 'continue' out of that block".

No drop-flag local is ever allocated. So an unconditional `defuse` leaves no code on the
commit path. A defuse in a branch that then returns costs nothing either. Two releases of
one guard are refused ("a guard is consumed once").

### 2.4 `Mutex<T>` fields

```rust
#[derive(Default)]
struct Bench {
    occupied: Mutex<()>,      // 0 free, 1 held
    user: Mutex<ObjectId>,    // 0 free, else the holder's object ID
}
```

**Supported `T`:** `()` and `ObjectId`. Each mutex is one attribute word. Any other `T` is a
parse error.

| Method | Meaning |
|---|---|
| `m.try_lock()` (`Mutex<()>`) | if the word is 0, set it to 1 and make a guard; otherwise `None` |
| `m.try_lock(holder)` (`Mutex<ObjectId>`) | the same, but store `holder` |
| `m.is_locked()` | `word != 0` (a `bool`, normalized to 0/1 when used as a value) |
| `m.holder()` (`Mutex<ObjectId>`) | `Option<ObjectId>`: `Some(word)` when `word != 0` |
| `m.lock()` | refused: see §2.6 |

- **The holder** must be the ID of a live object, read in place: `sim.id`, `self.id`,
  `sim`, or a cursor handle's `.id` (lowered to `my.id`, `stack.id`, `stack_obj`, `me.id`,
  or `*.data[11]`). A stored ID (`let h = sim.id; m.try_lock(h)`) could be 0. A holder of 0
  would leave the mutex reading as free while it is held, so a stored ID is refused. So are
  the raw cursor words `stack_obj` and `stack.id` when written as the holder, since `unsafe`
  code may have set the cursor to 0. `self.id` is accepted by its spelling: inside an object
  `for` loop it lowers to the local that saved it, and it is still the running object.
- **A mutex field is not a value.** You cannot read it, assign it, or use it in arithmetic:
  "a 'Mutex<()>' field is no value: lock it with 'try_lock(..)' and test it with
  'is_locked()'".
- **Initial value.** A mutex starts free. It takes no value in `impl Default`, and
  `#[derive(Default)]` gives it 0.
- **Clearing on init and reset.** `Init` stores 0 into every mutex word, even when the field
  default would otherwise skip the zero store. A declared `reset` hook runs in place of the
  engine's rebuild, which zeroes the attributes and runs `Init` again, so the hook starts by
  clearing every mutex. The trees that held them are gone. Without a declared hook, the
  engine's rebuild zeroes the words.
- **Re-entry.** Taking a mutex while a guard on the same field is in scope is refused, because
  it could never succeed: "already locked by a guard in scope". The check compares the places
  as written, after the cursor facts the lowering tracks. It does not see through a copied
  handle (`let q: Bench = other;` and then `other.m` and `q.m`). That second `try_lock`
  compiles and always takes its held path at run time, which is safe: it never unlocks a
  mutex it did not take. A cursor move the lowering cannot follow can make two different
  objects' places look equal, and then a valid acquisition is refused. Both are conservative.
- **Receivers.** `.try_lock(..)` makes a guard only on a field (`self.m`, `o.m`). On any other
  receiver (`self.try_lock(sim)`) it is a call of a method with that name, as before this
  wave.

### 2.5 Zero-cost emission

`let Some(_g) = self.occupied.try_lock() else { return false; }; self.n = 1; true` builds:

```text
if stack.attr[0] != 0 { return false; }
stack.attr[0] := 1;
stack.attr[2] := 1;
stack.attr[0] := 0;
return true;
```

This uses no locals. The `?` form ends in `return error;` instead, and the `if let` form puts
the `else` block on the held path. `is_locked()` in a guard method is the comparison in
place.

**Cursor handles.** A guard taken on a cursor handle (`other.occupied.try_lock()`) points
the cursor at the handle before its unlock, the same as any write through a handle. A guard
on a stack-object cell whose body may move the cursor snapshots `stack_obj` into one local
first (`lock_obj`), as `with lock` does. A guard on `self` in a body that does not move the
cursor needs no local.

### 2.6 Why `.lock()` is refused

A Sims 1 tree runs on one thread, cooperatively. Nothing else runs while a tree waits, so a
blocking `lock()` on a held mutex could only wait forever. Use `try_lock()` and handle the
held case.

### 2.7 Refusals that keep drop sound

| Combination | Why refused |
|---|---|
| `return` / `?` / `assert!` / `panic!()` / an escaping `break`, `continue` or labelled jump in an `on_drop` closure | the closure runs as a scope ends, on whatever exit was taken. Checked when the file is parsed, so a closure that is defused on every path (and never emitted) is still checked |
| `raw { .. }`, `defer`, or a guard inside an `on_drop` closure | same reason |
| a guard inside a `defer` block | a `defer` runs as a scope ends, where no new scope can open |
| a tree that takes a guard and also has a `raw { .. }` block with an edge out of the block (a numbered edge `-> true: 4`, or an edge to a label the block does not define) | the edge could skip the guard's acquire or its glue. The check does not depend on order: the raw block may come before or after the guard |
| an `on_drop` guard inside the range of a `#[temp(N)]` binding | its closure runs on every path out of the scope, where it may write the register |
| a guard name used as a value, moved, returned, reassigned, or bound again | §2.1 |
| a conditional release that does not return, or whose block can `break` / `continue` out after it | §2.3 |
| assigning a `let mut` handle in the scope of a guard taken through it (`let _g = q.m.try_lock()?; q = other;`) | the unlock would land on the object the handle names when the scope ends. Rust refuses assigning a borrowed binding for the same reason |
| `stack_obj` / `stack.id` as a `Mutex<ObjectId>` holder | §2.4 |

Every `on_drop` closure is lowered once where its guard is taken, and the code is thrown away.
So a closure that `defuse()` keeps from ever running is still type-checked and
jump-checked (a `continue` in a `for .. else` block inside it, for example).

A raw block inside a guard's scope was already checked by the cleanup engine: no `return`,
no `break` to a loop outside it, no jump to a label outside it.

### 2.8 Analyses

The analyses that walk control flow without knowing about guards see a guard through
`V2Stmt::guard_view`. It rewrites the guard as the statements it means:

- `try_lock` becomes `if place.try_lock(holder) { else-block / error exit } else { body }`.
- `on_drop` becomes `unsafe { defer { closure } body }`. A `drop(g)` in the body becomes the
  closure inline. If the guard is defused on any path, the deferred closure runs under an
  opaque test, so its writes do not count as definite.

Definite initialization (`definite_init`), `flow::stmt_leaves`, and the lint's `mut` and slot
dataflow use this view. Two consequences follow, and both match Rust. A closure that reads a
binding not yet initialized is refused even when it is defused at once (Rust refuses
capturing an uninitialized binding). The `mut` lints stand aside for a binding an `on_drop`
closure assigns, as they already do for any closure or `defer` that assigns one. So a write in a `let .. else` block, in one `if let` arm, or in a
defusable closure does not initialize anything after the guard. Lint rules that already treat
`defer` as running code before each exit also treat a guard that way
(`redundant_bool_return`, collapsible branches, the label-unwrap and `unsafe`-unwrap fixes,
the range-loop rewrite, and same-exit folding).

## 3. Consequences

- **Byte parity.** Nothing in the v78 corpus or in open-pack uses the new forms. The 30,707
  output hashes match `origin/main`, and `check-corpus` reports no regressions.
- **Formatting.** `fmt` prints `Mutex<()>`, `Mutex<ObjectId>` and `on_drop(|| { .. })` in
  canonical form, and the linter is clean on every form. A guard is never a binding, so
  `unused_decl` never fires on `_g`, or on `g` when it is used only in `g.defuse()`.
- **VM behaviour.** `crates/sims-antics/tests/vm/wave6d1-guards.antics` is a synthetic
  object with 18 `sims-antics test` cases. They run the compiled trees in the VM and check
  that nested locks clear on fallthrough, early return, `break`, every loop pass, `?` and
  `assert!`, and that `drop(g)` clears the lock at once. They also check that a held mutex
  takes the `else` arm and stays held, that the `ObjectId` holder is stored, and that
  `on_drop` runs on the early return and is skipped once `defuse()` has run. Two more check
  that a `defer` written after a guard still runs at the scope's end when the guard is
  dropped or defused first. The compile
  tests in `tests/integration/v3_2_wave6d1_mutex_drop.rs` pin the exact emitted sequence for
  the remaining exits (labelled jumps, `continue`, cancel loops).
- **Lifter.** `sims-antics-lift` matches on every `V2Stmt` variant, so the two new variants
  need arms there for the workspace to build. `zero_temp::common::stmt_span` returns the
  guard's span, and `zero_temp::source_index::stmt_range` returns `None`, so the zero-temp
  pass never rewrites inside a guard. The lifter does not emit guards yet. That arrives with
  Wave 6D-2.
- **Not in this PR.** Wave 6D-2 moves open-pack to the new forms: `lock =` becomes a
  `try_lock` guard, and the three `defer` sites become `on_drop` (the fridge site becomes
  `let rollback = on_drop(..); ..; rollback.defuse();`). It also adds open-pack behavioural
  specs and the verifier support with the migration, then deletes `lock =`, `with lock` and
  `defer`. Those specs live in `open-pack/tests` and the verifier in `sims-antics-verify`;
  both are outside this PR's crates.
