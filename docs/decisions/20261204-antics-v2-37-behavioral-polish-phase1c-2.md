# `sims-antics`: `for event in Anim::..`, Object-Iterator Combinators and Void `fn`s (Phase 1C-2)

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `for event in Anim::..` (item 1):
    - parser (`src/v2/parser/loops.rs`, `src/v2/ast.rs`: `ForEachIter::Anim`);
    - lowering (`src/v2/lower/builders/anim.rs`, `lower_anim_for`);
    - `manual_anim_loop` (`src/v2/lint/anim_loop.rs`), applied by the lifter
      (`Model::anim_loops`, `src/v2/decompile/polish.rs`).
  - Combinators `.find`, `.any` and `.take(n)` (item 2):
    - parser (`src/v2/parser/exprs.rs` closures, `loops.rs`; `ForEachIter::Take`);
    - lowering (`src/v2/lower/stmt/combinators.rs`, `dispatch.rs`, `ast_facts.rs`);
    - `manual_any` (`src/v2/lint/manual_any.rs`), applied by the lifter
      (`Model::iter_anys`).
  - Void `fn`s (item 3): `prefer_void_fn` (`src/v2/lint/void_fn.rs`, `body_facts.rs`),
    applied by the lifter (`Model::void_fns`). The decompiler's own rewrite
    (`Model::void_const_helpers`, `src/v2/decompile/idioms.rs`) is retired.
  - Tests:
    - new: `tests/integration/v2_37_behavioral_polish_phase1c2.rs`;
    - updated: the tests that expected a lifted always-`true` helper to keep `-> bool`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261204-antics-v2-36-behavioral-polish-phase1c-1.md`](20261204-antics-v2-36-behavioral-polish-phase1c-1.md)
  (v2.36, Phase 1C-1, #824). It keeps the #817 §1 rule: each surface cleanup lives once, as a
  byte-checked `--fix` lint in `v2/lint`, which the lifter applies in batched rounds.
- **Not touched:**
  - the verifier and the lift's checks;
  - every other crate;
  - `docs/roadmap.md`;
  - `open-pack/`.

This is the last non-breaking polish step before consolidation and v3.0. Every change
adds a spelling: all v2.36 source still builds the same bytes.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. `for event in Anim::..`

**Before.** An animation's events were read by a step loop over a local of its own:

```rust
let mut ev: i16;
while !Anim::new(9).events(1).step(&mut ev) {
    match ev { .. }
}
```

**Now.** The animation is the loop's iterator, as in Rust:

```rust
for event in Anim::new(9).events(1) {
    match event { .. }
}
```

- It lowers to the step loop above (`{ let event: i16; while !CHAIN.step(&mut event) { .. } }`),
  so the bytes are the same. `.play_events(|e| ..)` stays.
- `for _ in Anim::..` needs `.ignore_events()` (or `.event_local(slot)`), and it is then
  `while !CHAIN.step() { .. }`. An animation stepped with no event local stores its events
  in the tree's first argument word, so the error says so.
- The binding is read-only, as a Rust `for` binding is. A `let` of the same name in the body
  shadows it from there on (the check is shadow-aware).
- The chain is the loop's iterator, so its arguments are read in the scope around the loop:
  `for event in Anim::new(9).events(event)` names the `event` outside, through a hidden
  alias. Every chain argument must be a compile-time constant, so in practice that only
  changes which error is reported.
- `Anim::X as i16..10` (a user enum named `Anim`) is still a range.

**Lint.** `manual_anim_loop` reports `let [mut] v: i16;` whose only uses are one step
loop's test and reads in its body. Its fix is the `for` loop, and it drops the `let`.
- The binding is `event`, or `v` where the loop already names `event`.
- Left alone: a `#[slot(N)]` binding; one that a raw block or a `$Local:N` token reads; one
  the body writes or lends as `&mut`; one read after the loop; one that two loops share.
- The fix is kept only where the file builds the same bytes. The loop's local is declared
  where the loop is, so it is kept where that holds the local's frame word.

## 2. Object-iterator combinators

`.find`, `.any` and `.take(n)` now work on the object iterators: `self.parts()`,
`lot.sims()`, `lot.objects()`, `objects_by_guid(g)` and `objects_of::<T>()`. Each lowers to
the `for` loop it stands for, so it builds the loop's bytes.

| Form | Lowers to |
| --- | --- |
| `if ITER.any(\|p\| t) { .. }`, `let b = ITER.any(..);` | `let hit = false; for p in ITER { if t { hit = true; break; } }`, then the test or value reads `hit` |
| `return ITER.any(\|p\| t);` (or the tail) | `for p in ITER { if t { return true; } } return false;` (`!ITER.any(..)` swaps the values) |
| `let Some(x) = ITER.find(\|p\| t) else { .. };`, `if let Some(x) = ITER.find(..) { .. } else { .. }` | the search, which also stores the object that passed in `x` |
| `for b in ITER.take(n) { .. }` | a counter that leaves the loop after `n` passes |

- **Where they may appear.** `.any` is an `if` test, a value, or a function's result. `.find`
  is the initializer of a `let Some(..) else` or an `if let Some(..)`. Anywhere else, the
  error lists those forms.
- **`.take(n)` reads `n` once, before the loop**, as Rust's `take` reads its argument:
  - A literal count is its own limit. Any other count is copied into a hidden local, and
    the loop runs only when that local is positive.
  - The loop counts each pass after the pass's body, and leaves at the limit before the
    iterator steps again. The binding (which may share the count's name) and body writes
    cannot change the bound.
  - `take(0)` (or a negative literal) is an error: the loop would never run.
  - A `continue` of the loop ends a hidden pass block, so a continued pass still counts.
    The loop then gets a hidden label for its own `break`s. A `continue` or `break` inside a
    value block is refused there.
  - `for .. else` takes no `.take(n)`: the loop may stop before the iterator ends.
- **Hidden locals.** The generated locals and labels are named by keys that start with a
  digit, so no source identifier can name them or be captured by them.
- **`self` in Sim trees.** A search moves the object cursor, as its `for` loop does, so a Sim
  tree that searches saves `self` around it.
- A closure's parameter is visible only in its closure: `|LIMIT| ..` no longer hides a
  `const` named `LIMIT` after it.

**Lint.** `manual_any` reports a search loop whose result is the tree's result:
`for p in ITER { if t { return b; } }` followed by `return !b;` (or a tail `!b`). Its fix is
`return ITER.any(|p| t);` (`!ITER.any(..)` when `b` is `false`; a tail stays a tail).
- It also reads the `SetToNext` cursor loop that lowering writes for the `for`:
  `stack_obj = 0; while SetToNext::guid(g).step(&mut stack_obj) { if t { return b; } }`. The
  fix becomes `objects_by_guid(g).any(|p| t)`, with `stack_obj` in the test named by the
  binding.
  - `::person()` and `::all()` map to `lot.sims()` and `lot.objects()`. Their lowered loop
    differs from the cursor loop, so the byte check withholds them; none survive (§5).
- Left alone: a loop with a label, an `else`, a `_` binding, any other body, a head or test
  over several lines, a comment in the loop, or anything but blank space before the return.
- The fix is kept only where the file builds the same bytes.

**Other search idioms.** No byte-checked fix applies to them:
- **Bounded `inc_lt` loops.** The engine's counted loops do not lower like `.take(n)`'s
  counter, so a `.take` fix never builds the same bytes.
- **Raw `set_to_next(..)` loops.** All of them are inside `raw { }` blocks, where no lint
  applies.

## 3. Void `fn`s

A private tree whose every exit returns `true`, and that the file only ever calls as a
statement, is now written as a void `fn`.

**Lint.** `prefer_void_fn` applies to a `#[bhav(id = N)]` tree in the private range:
- every exit is `return true;` or a tail `true`;
- the file names it only as the callee of a call statement, `f(..);` or `let _ = f(..);`,
  also as `self.f(..)`.

The fix does four things:
- `-> bool` goes;
- the tail `true` goes;
- an earlier `return true;` becomes `return;`;
- each `let _ = f(..);` becomes `f(..);`.

A void tree returns `true` where its body ends, as the `-> bool` tree did, so nothing that
runs it sees another result. The fix is kept only where the file builds the same bytes.

**Left alone:**
- a tree the file never calls (an entry point: whatever runs it reads its result);
- a tree a caller runs as `f(..)?;`;
- one a `raw { }` block names;
- a semi-global or global tree (another file may call it, and a `let _ =` there would no
  longer build);
- a file whose object takes a template from another file, whose trees may call it.

**One source.** The decompiler used to make a narrower version of this rewrite itself
(`Model::void_const_helpers`). It ran in the behavioral mode only, and only where both
libraries had been fully audited, since it relied on its own list of trees that something
else may run (`Model::entry_trees`). Both are retired. The lint is now the only place that
makes the rewrite, and the lifter applies the lint's fix (the #817 §1 rule).
- The lint needs no such list. A void tree still returns `true` to whatever runs it, and a
  tree the file never calls is left alone.
- So the rewrite now applies in both modes.

## 4. Lints

| Rule | Change |
| --- | --- |
| `manual_anim_loop` | new warning with a byte-checked fix (§1) |
| `manual_any` | new warning with a byte-checked fix (§2) |
| `prefer_void_fn` | new warning with a byte-checked fix (§3) |

The lifter applies each fix in its own rounds, after the final gated fixes:
`iter_anys`, then `anim_loops`, then `void_fns`. Each lint has its own single-rule mode
(`LintMode::IterAnys`, `AnimLoops`, `VoidFns`). Hand-written code gets these too. The open
pack lints clean.

## 5. Results: v64 relift (1,191 objects, `cache/track8/v64`)

RESULTS_TABLE

## 6. Review fixes

The first review found these. Each is fixed and has a test:

- **`self` in Sim trees.** `.any` and `.find` move the object cursor, but the lowering did
  not save `self` for them as it does for a `for` loop. A Sim tree's later `self.x` could
  read the searched object.
- **`.take(n)`'s count.**
  - The count was read on every pass, so a body write or a binding of the same name changed
    the bound.
  - The loop stepped the iterator once more after the last pass.
  - `take(0)` still stepped the iterator once.
- **Hidden local names.** Generated `__iter_*` locals could capture a user local of that
  name. Generated names now start with a digit.
- **`for event in Anim::..`.** The chain could not name an outer `event`, and a `let event`
  in the body was taken for a write (§1).
- **`Anim::X as i16..10`.** A user enum named `Anim` made the range parse as an animation
  loop.
- **Closure parameters.** A closure's parameter stayed in scope after the closure, so
  `const CHECK = LIMIT;` after `|LIMIT| ..` failed.

## 7. Later

- **`.take(n)` from `inc_lt` loops.** The engine's counted loops would need `.take`'s
  counter to lower to `inc_lt`, a change to every `.take` loop's bytes.
- **`.any` from the `person` and `all` cursor loops.** Their `for` lowering differs from
  the cursor loop the lift writes, so the byte check withholds them.
- **`prefer_void_fn` across several objects in one file.** The call scan covers the whole
  file. A helper that another object of the file declares under the same name is left alone.
  That is safe but misses some trees; scoping the scan to each object would convert them.
- **`.find` / `.any` on other iterators** (ranges, `Anim`), and `.take` on `.find` / `.any`
  over ranges.
