# `sims-antics-lift`: `.antics` v3.3 Wave 6H: Caller Contexts and Dead Pinned Locals

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the lifter only: `crates/sims-antics-lift/src/decompile/{ladder, model, idioms,
  unpin}.rs`, its unit tests (`decompile/tests/ladder.rs`, `decompile/unpin.rs`) and the new
  `tests/integration/v3_3_wave6h_lift.rs`. `sims-antics`, `sims-antics-lint`,
  `sims-antics-verify` and `open-pack/` are not changed.
- **Builds on:** the behavioral caller contexts (`contexts_from_callers`) and the behavioral
  unpin pass (`unpin.rs`).
- **Policy:** every change is behavioral-mode only and gated by the behavioral checker, so
  strict lifts are unchanged and every behavioral tree stays proven.

## 1. Problem

In the v93-6g behavioral corpus, 715 of the 856 raw calls between trees of the same file
were raw only because the caller and callee were written in different contexts (`sim`,
`me` or `self`). They sat in 150 trees in 72 files and accounted for most of its 1,118
`raw { }` blocks. The corpus also kept 5,515 `#[slot(N)]` pins, many on locals that nothing
reads.

## 2. Decision

### 2.1 Why a Sim tree falls back to the object's context

A tree whose operands prefer the Sim's context is lifted at `Level::Idiomatic` with a
`sim: &mut Sim` parameter. When that lift is not proven, the ladder lowers the tree to
`Level::IdiomaticObject`. The traces show one main cause:

1. The compiler gives a Sim-context tree that may move `stack_obj` an entry save
   (`let __self_obj = stack_obj;`). It drops the save only where no raw op may name a frame
   word. A raw block that stays raw (an animation loop with flag `0x20`, say) keeps the save.
2. The save is an extra `Expression` node at the tree's entry. The verifier reports a
   scratch-pointer difference before the first event, or a `$Local` text frame difference,
   so the tree is `Inconclusive`.
3. `fix_locals` then reverts the tree's grown locals. The build fails with "declares N
   locals but requires at least N+1", `grow_locals` refuses because the locals are fixed,
   and `lower_tree` writes the tree in the object's context.

Keeping such a tree in the Sim's context needs either a compiler that drops the save there
or a verifier that proves it unread. Both crates are outside this wave, so it is left as a
recommendation (§4).

What the lifter can fix is the effect on other trees. Before the fallback, every callee of
the tree had been given the Sim's context through `contexts_from_callers`. After it, each
call between the fallen-back tree and its callees is a context mismatch, which builds only
raw.

### 2.2 Re-lift with the fallen-back trees in the object's context (behavioral)

`decompile_iff_to_v2_report_inner` now collects the trees a lift wrote at
`Level::IdiomaticObject` (`object_fallbacks`). It lifts the file again with those trees in
the object's context from the start (`Model::build_with`):

- `contexts_from_callers` treats them as decided object trees, so their callees follow them;
- a callee of both contexts starts `context = inherit` (`me: &mut Actor`).

A re-lift is kept only when `fewer_raw_statements` holds, as for the existing inherit
retry. If it lowers more trees, they are added and the file is lifted once more, for at most
`OBJECT_FALLBACK_LIFTS = 2` extra lifts. The existing inherit retry then runs on top, with
the same object trees.

### 2.3 Trees that run an object hook are written as the object (behavioral)

A tree that calls the object's init or main tree (or a variant's) runs as the object, so
`runs_object_hooks_as_object` writes it in the object's context, whatever its operands
prefer. A Sim tree's call into an object hook builds only raw, and object context never
saves an entry object. An init helper that calls `init` now lifts as
`fn prime_tray(&mut self, lot: &Lot) { self.init()?; .. }`. A helper that only Sim trees call
still follows them (`me: &mut Actor`, or the Sim's context).

### 2.4 One tree's new lint finding no longer costs every tree its proven rewrites

`Model::behavioral_fixes_in` proves rewrites per tree. It then required that no gated lint
rule report more in the whole file, and if one did it dropped every tree's rewrites. In
the sample, one tree whose whole-declaration drops added a `separate_let_init` cost all
the others theirs. That object kept 29 pins where 25 were needed.

The file-wide test still decides. Where it fails, each kept tree that the grown rules
report more in gives up all of its rewrites, and the others are tried again, for at most
`LINT_DROP_ROUNDS = 3` rounds. A grown count that no kept tree shows gives up the lot, as
before: a finding outside any tree, or one that moved between trees. The verdict and proof
checks after it are unchanged. Every caller of `behavioral_fixes_in` is a behavioral pass,
so strict mode is unchanged.

### 2.5 Dead pinned locals go with their writes (behavioral)

`unpin_slots` gains a third pass, `dead_locals_pass`. The pin pass keeps a pin when
dropping it would make the lint report `unused_decl`, since nothing reads the local and the
pin is the local's only use. The new pass deletes such a local outright (`dead_local_fix`):

- its declaration `#[slot(N)] let [mut] name[: T][ = v];`;
- each write `name = v;` that is a whole line;
- an `unsafe { }` block that its deleted writes fill, so no empty block is left
  (`with_emptied_unsafe_blocks`).

Every value must be pure (`pure_value`): a literal, a name or path, a field or index read,
or `unsafe { stack_obj }`, negated or not. A call could run a tree or draw a random number,
so any call keeps the local, as does a compound assignment or a write that shares its line.

The lint decides what counts as read, so a slot that something observes keeps its local.
A `raw { }` block naming `local[N]` makes `unused_decl` skip the tree, and a `$Local:N`
string token counts as a read. The lint matches a token to a local through the frame it
lays out, and the scan for unused locals drops the pins first, so a local could move off
the slot a token names. That needs no guard of its own. The compiler keeps every word the
file's tokens may read live (`mir/text_reads.rs`), and the checker reports a difference
when text may format a local whose state differs. A file-wide guard on token slots was
tried and kept 79 more pins for no change in verdicts, so it was dropped. Each deletion is
kept only per tree, through `behavioral_fixes_in`.

Some dead stores stay. Deleting a store of `stack_obj` into a local removes an
`Expression` node, which changes the scratch-pointer state a later primitive may read. The
verifier reports that as `Inconclusive` (one example: a repair tree's
`slot_0 = obj;` before a sound and an effect), so the store is kept.

### 2.6 Measured and dropped: `#[ret(temp = 0)]` on more helpers

Pass 1D (`zero_temp/value_returns.rs`) already lifts the helpers that return a value in
`temp[0]` on every `return true` (189 files of v93-6g use `#[ret(temp = 0)]`). The ones it
leaves out are mostly void helpers that write `temp[0]` and fall through:

| | 46-object sample | v93-6g corpus |
|---|---:|---:|
| void helpers writing `temp[0]` | 60 | 763 |
| … ending in a lone `temp[0] = v` write, with no `return` | 13 | 215 |
| call sites reading `temp[0]` on the next line (all shapes) | 18 | 108 |
| … of those tail-shaped helpers | 3 | 27 |

Most of these helpers are check trees, callbacks or library entry points whose `temp[0]`
the engine or another file reads, so their signatures are fixed. The few same-file sites
that would fold do not justify a new pass. Dropped.

## 3. Results

Full 1,191-object lift (`-j4`, toolchain 1.99.0), v93-6g → v94-6h:

| Behavioral corpus | v93-6g | v94-6h | Change |
|---|---:|---:|---:|
| lines | 865,750 | 857,974 | −7,776 (−0.9%) |
| `raw { }` blocks | 1,118 | 869 | −249 (−22%) |
| raw calls | 1,364 | 691 | −673 (−49%) |
| raw calls to private trees | 883 | 338 | −545 (−62%) |
| same-file raw calls with a context mismatch | 715 (150 trees, 72 files) | 190 (64 trees, 40 files) | −525 (−73%) |
| `unsafe` lines | 27,204 | 27,091 | −113 |
| `local[N]` lines | 3,296 | 2,144 | −1,152 (−35%) |
| `#[slot(N)]` pins | 5,515 | 3,541 | −1,974 (−36%) |
| `temp[N]` lines | 17,022 | 16,839 | −183 |
| lint warnings | 6,991 (774 files) | 7,013 (774 files) | +22 |

The strict corpus is byte-identical to v93-6g: 967,124 lines, 11,305 raw blocks and
18,428 pins.

Behavioral verdicts: 2,399 identical and 23,807 equivalent, so 26,206 of 26,206 trees are
proven, with 0 inconclusive, 0 omitted and 0 different. Strict: 24,278 identical, 1,917
equivalent, 10 inconclusive, 1 omitted and 0 different, so 26,195 are proven, as before.
`check-corpus` on both corpora: 0 check failures, 0 unformatted files, 0 lint errors and 0
`--fix` diffs.

The 22 extra warnings, counted by rule in the 36 files whose count changed:
`always_returns_const` +36, `needless_if` −16 and `separate_let_init` +2.

The `always_returns_const` rise comes from always-true helpers that are now called safely in a condition
(`if self.leave_world()`): `always_returns_const` now sees them. The behavioral void-helper
rewrite takes only `f(..);`, `f(..)?;` and `let _ = f(..);` call sites. Before, those calls
were raw, so the lint did not report them.

## 4. Recommended outside this crate

- **Compiler (`sims-antics`):** drop a Sim tree's entry save when no raw op may read the
  saved word and the save is the only frame write, or let the lifter mark the save unread.
  Most of the remaining raw context calls come from trees that fall back to the object for
  this reason (§2.1).
- **Verifier (`sims-antics-verify`):** prove an `Expression` node's scratch-pointer state
  dead when the next primitive that may read it overwrites it first. That would let the
  remaining dead stores of `stack_obj` go (§2.5) and would keep more trees in the Sim's
  context.

## 5. Tests

- `decompile/tests/ladder.rs`:
  - `trees_forced_into_the_objects_context_take_their_callees_with_them`: a forced object
    tree's callee follows it in behavioral mode, and strict mode ignores the forcing;
  - `a_tree_that_runs_the_init_tree_is_written_as_the_object`: behavioral mode only, and
    a tree that calls no hook keeps its Sim context.
- `decompile/unpin.rs`, five unit tests:
  - a dead local goes with its pure writes and its emptied `unsafe { }`;
  - a raw block that names `local[0]` keeps the local, with a control that names no slot;
  - a `$Local:0` string keeps it, with a token-free control;
  - a write that runs something or shares its line keeps it;
  - `pure_value`.
- `tests/integration/v3_3_wave6h_lift.rs`: a behavioral lift drops a pinned dead store
  that strict keeps; a dead store whose drop would leave a state field unused stays.
