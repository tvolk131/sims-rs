# `sims-antics-lift` + `open-pack/`: `.antics` v3.2 Wave 6A-2: Wave 6A Adoption and `assert!` Lift

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** `open-pack/` (the 27 objects, `common/helpers.antics` and `tests/README.md`), and
  the lifter's statement writer (`crates/sims-antics-lift/src/decompile/{translate, chains,
  branch_units, strings}.rs`), with tests in `sims-antics-lift`.
- **Builds on:** [Wave 6A-1](20261207-antics-v3-2-wave6a1-rust-ergonomics.md).
- **Bound:** the lifted corpus keeps its proofs: behavioral 26,206 / 26,206 trees proven, and
  strict 26,195 / 26,206 with no tree lost. In `open-pack/`, compiled bytes change only in
  the 17 `init` trees `#[derive(Default)]` shortens, which behave the same wherever an
  object is created, rebuilt or loaded (§2.1).

## 1. Problem

Wave 6A-1 added `assert!(cond);`, `#[cancel_on_abort]`, typed shape and sound preset names,
ID-less `#[bhav]` / `Sound::fwav`, and `-> bool` interaction methods. Two places still used
the older forms:

- `open-pack/` named shapes and presets by strings, put `cancel_on_abort` between a loop's
  header and its body, spelled out all-zero `impl Default` blocks, and had void interaction
  methods that `return false;`.
- The lifter wrote every error-exit check as `if c {} else { panic!(); }` or
  `if c { B } else { panic!(); }`. The v2 corpus held 6,361 `panic!();` lines and no
  `assert!`.

It also still reserved `repeat` when it picked names, though Wave 6A-1 freed the word.

## 2. Decision

### 2.1 `open-pack/` adopts the Wave 6A forms

| Change | Count | Compiled bytes |
|---|---|---|
| `"name"` → `SpriteShape::Name` | 30 | same |
| `"name"` → `SoundPreset::Name` | 58 | same |
| `for .. cancel_on_abort {` → `#[cancel_on_abort]` on the loop | 26 (24 in objects, 2 in `common/helpers.antics`) | same |
| void method with `return false;` → `-> bool` with a `true` tail | 57 | same |
| `impl Default` → `#[derive(Default)]` | 19 objects | same for 2, changed for 17 (see below) |

- **`#[derive(Default)]`** replaces an `impl Default` whose fields are all zero, `false`,
  `None` or an empty `#[bitflags]` set. Two objects (archway, window) had an empty `Self {}`,
  and their bytes are unchanged. The other 17 lose `init`'s explicit zero writes:
  basin, bench, bookshelf, chess table, cot, counter, dining chair, dining table, double
  bed, easel, front door, mirror, shower, sofa, stereo, stove and toilet.
  - **Why creation, rebuild and saves see no change.** An object's attributes are zero
    when it is created, and a rebuild runs `reset()`, which zeroes them before `init`
    (`crates/sims-vm/src/factory.rs`, `attributes.fill(0)`). So on those paths, writing
    zero to a zero attribute changes nothing. No open-pack object has a Reset entry point
    or calls its own `init`.
  - **The one difference: `init` re-run on a live object.** Run Tree By Name (opcode 28)
    finds a tree by name, ignoring case, in the stack object's file. If another object's
    name table holds that tree's name and targets an open-pack object, it re-runs `init`
    without a reset. The old `init` cleared the fields it wrote, and the derived one leaves
    them as they were. This is what `#[derive(Default)]` means in v2: fields start at zero
    when the object is made, and `init` does not reset them. Nothing in `open-pack/` does
    this, and the review reproduced it only by calling `init` directly (§7).
  - The open-pack gates confirm it: `check`, `fmt --check`, `lint --deny-warnings`,
    `verify` (27 objects, 247 trees, 56 lock invariants, 0 violations) and `test` (508
    passed). No `sims-game` test pins open-pack bytes.
- **Kept `impl Default`:** floor lamp, fridge, houseplant, mailbox, meal plate, trash can
  and TV (non-zero starting values), and wall phone. Wall phone's `last_outcome` is a
  `CallOutcome` enum, and v2 requires an explicit initializer for an enum-typed field, so
  `derive` is refused there.
- **Tree IDs stay pinned.** Every open-pack tree keeps `#[bhav(id = N)]` (4200–4300). The
  allocator starts at 4096, so dropping a pin would renumber the tree. A saved game (slot
  format v7) resumes a running thread at a tree by its ID, so a renumbered tree would break
  saves made with the pack. The pins are not redundant.
- **No `Sound::fwav` in open-pack**, so there are no FWAV IDs to drop.
- **Tile `shape:` stays a string.** The `Tile { shape: .. }` field in a `const TILES` list
  accepts only a string. Archway's two tiles keep `shape: "meal_plate"` until the parser
  takes `SpriteShape::Name` there (§6).

### 2.2 The lifter writes `assert!(test);`

`Translator::assert_guard` writes an `if` whose one arm is just the error exit as
`assert!(test);`, followed by the other arm's statements:

| Tree shape | Lift |
|---|---|
| `if c { B } else { panic!(); }` | `assert!(c);` then `B` |
| `if !c { panic!(); } else { B }` | `assert!(c);` then `B` |
| `if f(..) { panic!(); } else { B }` | `assert!(!f(..));` then `B` |
| test is a call: `if f(..) { B } else { panic!(); }` | `f(..)?;` then `B` |

`B` may be empty, a return or any block.

- **Same bytes by construction.** The v2 parser reads `assert!(c);` as
  `if c {} else { panic!(); }` and `assert!(f(..))` as `f(..)?;`. The test is the same
  node, its false edge is the same error exit, and `B` follows the true edge as before.
  `!` swaps a node's exits and adds no node, so `assert!(c)` for `if !c { panic!() }` is
  the `!`'s node with its exits swapped back.
- **Where it stays an `if`:**
  - where `panic!()` may not stand for the error exit (`may_panic`: inside an animation
    event handler with cleanup around it, where `return error;` stays);
  - where the error exit is forced to raw code;
  - where negating the `then`-arm test would need parentheses (`!(a == b)`, `!(x < 3)`).
    `!(a == b)` is not `a != b`: it is the `==` node with its exits swapped, while `!=` is
    a different node. So the only exact spelling would be `assert!(!(a == b));`, and
    `negated_comparison` lint flags that. The `if` reads better.
- **Chains.** A chain whose last `else` holds just an `if` with an error arm keeps it
  inside the `else` as `assert!(..)` and does not fold it into `else if` (`chains.rs`,
  `if_rest`). The fold would hide the assert in a branch condition.
- **Gated** with the Wave 3 idioms. `assert_test` checks `wave3()` itself, last, so the
  chain fold and `assert_guard` make the same call. A tree whose wave 3 spellings are
  dropped gets the older `if` back, with the same bytes.

### 2.3 `#[cancel_on_abort]`: no lifter change

The lifter never wrote `cancel_on_abort`: the v2 corpus has no file with it. The compiler
lowers a cancellable loop with a fresh abort-flag local and
`if my.person.priority == 0 { flag = 1; break; }` at the top of each pass. The original
trees do not contain that pattern, so there is nothing to recognize. A loop that the
lifter writes still lifts without the keyword (test
`a_cancel_on_abort_loop_lifts_without_the_keyword`).

### 2.4 `repeat` is a free name

`repeat` is removed from the lifter's reserved-word lists in `strings.rs` (string entry
names) and `branch_units.rs` (keywords and non-constant names). A string entry named
"Repeat" is now `repeat`, not `s1`.

## 3. Tests

- `tests/integration/v3_2_wave6a2_assert_lift.rs` (8 tests):
  - an `else` error arm lifts to `assert!` and then the other arm;
  - an empty `then` arm lifts to `assert!`;
  - a negated test with an error `then` arm asserts the inner test;
  - a chain ending in the error exit asserts its last test inside the `else`;
  - a call with an error arm lifts to `f(..)?;`;
  - a comparison whose error is the `then` arm stays an `if`;
  - each lifted `assert!` builds the same bytes as its `if` (byte comparison);
  - a `#[cancel_on_abort]` loop lifts without the keyword.
- `decompile/tests/passes.rs`: `repeat_names_a_string_entry`.
- `decompile/tests/branches.rs`:
  `a_tree_without_its_wave3_spellings_keeps_its_error_guard_an_if`. With the tree's wave 3
  spellings dropped, its chain keeps the guard `if`, has no `assert!`, and rebuilds the
  original bytes.
- `tests/integration/v2_lift_panic_and_discard.rs`: `raw_code_keeps_its_own_syntax` now
  expects `assert!(temp[0] == 1);` after the raw block, and none inside it.

## 4. Verification

### 4.1 Corpus

The before build (`933bc06db`, main after #891) and the after build each lifted the 1,191
objects of the full install, with `--jobs 4`, in behavioral and strict modes. After
rebasing onto Wave 6B-1 (#892), the lift ran again. Its output is the same as the
after build's, file for file, in both modes.

| Mode | Build | Identical | Equivalent | Inconclusive | Omitted | Different | Proven |
|---|---|---|---|---|---|---|---|
| behavioral | before | 2,803 | 23,403 | 0 | 0 | 0 | 26,206 / 26,206 |
| behavioral | after | 2,781 | 23,425 | 0 | 0 | 0 | **26,206 / 26,206** |
| strict | before | 24,278 | 1,917 | 10 | 1 | 0 | 26,195 / 26,206 |
| strict | after | 24,278 | 1,917 | 10 | 1 | 0 | **26,195 / 26,206** |

- **Strict:** every file's counts are unchanged (0 of 1,191 files differ). No tree was lost.
- **Behavioral:** 22 trees, one in each of 22 files, are now `Equivalent` instead of
  `Identical`. Each is a helper that returns `true` on every exit. Its callers used to test
  it as `} else if !f() { panic!(); }`, and now write `f()?;` inside the `else`. That lets
  the existing behavioral rewrite make the helper void (`fn f(..)` with `return;`), with
  its callers calling it as `f();`. The checker proves each one, as before. Behavioral
  mode compares no bytes.
- **`check-corpus --jobs 4`** on both outputs: 1,191 files each, with 0 check failures,
  0 unformatted files, 0 fmt errors, 0 lint errors and 0 files `lint --fix` would change.
  - Behavioral warnings fall from 7,270 to 7,234.
  - Strict warnings rise from 8,395 to 8,399: 4 new `if_same_then_else` in 4 files. One
    tree had `if f() { g()?; return true; } else if !g() { panic!(); } else { return true; }`.
    It now reads `if f() { g()?; } else { g()?; } return true;`. The two arms were the
    same before, but the new spelling makes that visible. Strict mode keeps both, because
    they are two nodes in the original.
- **`unsafe` blocks:** behavioral goes from 31,015 to 31,324 and strict from 38,617 to
  38,722. These are narrower blocks, not new unchecked code. A tree-wide `unsafe { .. }`
  now splits so that its chain can end in tail values:
  `unsafe { while .. }` followed by `if unsafe { stack_obj.x > 600 } { .. } else { f()?; false }`.

### 4.2 `assert!` vs `panic!()`

Lines in the lifted text (`assert!(` and `panic!();` at the start of a line, `?;` at
the end):

| Mode | Build | `assert!(..)` | `panic!();` | `..?;` |
|---|---|---|---|---|
| behavioral | before | 0 | 6,361 | 28,325 |
| behavioral | after | **155** | **3,726** | 29,673 |
| strict | before | 0 | 7,007 | 21,555 |
| strict | after | **121** | **6,128** | 22,300 |

Most of the drop is not `assert!`. Most guards in the corpus test a call, so they become
`f(..)?;` (+1,348 behavioral, +745 strict). The commonest shape is
`} else if f() { return false; } else { panic!(); }`. It is now
`} else { f()?; false }`, and its returns become tail values.

In behavioral mode, `panic!();` lines fall by 2,635. In strict mode they fall by 879,
because strict keeps more trees in their original node order.

### 4.3 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- `clippy --locked -p sims-antics-lift --all-targets -- -D warnings` passes.
- `rustdoc -D warnings` passes for `sims-antics-lift`: `--bins`, the library, and the
  library with `--document-private-items`.
- `cargo test -p sims-antics-lift`: 84 unit, 7 binary and 1,349 integration tests passed,
  0 failed.
- The `sims-game` open-pack integration tests (`-- open_pack`): 73 passed, 0 failed.
- On `open-pack/`: `check`, `fmt --check`, `lint --deny-warnings` and
  `lint --fix --dry-run` all pass.
  - `verify`: 27 objects, 247 trees, 56 lock invariants proven, 0 violations.
  - `test`: 508 passed, 0 failed.
- `check_repository.py --history HEAD`: 0 violations.

## 5. Consequences

- Lifted code writes a precondition as `assert!(c);` or `f(..)?;`, which is how v3.2 code
  is written by hand. The remaining `panic!();` lines are error exits that are not a guard:
  the last `else` of a multi-arm chain, an error exit after a loop, or a check left as an
  `if` (§2.2).
- `open-pack/` is the reference for the Wave 6A forms. Its compiled IFFs differ only in the
  dropped zero writes of 17 `init` trees.

What would reopen this: a lifted `assert!(c)` whose bytes differ from the `if` it replaces,
or something that re-runs an open-pack `init` on a live object (a Reset entry point, or a
Run Tree By Name that reaches it) and expects the fields cleared.

## 6. Follow-ups

- **Typed tile shapes.** The parser could take `SpriteShape::Name` in `Tile { shape: .. }`
  (`sims-antics`); archway would then drop its last two strings.
- **Retire the string forms** of shapes and presets and the suffix `cancel_on_abort`
  (`sims-antics`). `open-pack/` and the lifter no longer use them, except for the tile
  field.
- **Void interactions that return a result.** `open-pack/` no longer relies on
  `return false;` in a void interaction method, so `sims-antics` can decide whether to
  refuse it.
- **ID-less lifts.** The lifter still writes every `#[bhav(id = N)]` and
  `Sound::fwav(N, "wav")`. Dropping an ID needs a proof that the allocator would pick the
  same one, which is a lift-wide change.

## 7. Review

One review round (GPT-6.2 Sol, high effort) ran the full `sims-antics-lift` suite and a
seven-tree strict probe. The probe covered a swapped-call guard, loop exits, and an assert
before raw code and before local writes, and every tree rebuilt byte for byte. The review
also compared both open-pack builds: only the 17 `init` trees and their container
bookkeeping differ, and the `-> bool` methods compile to the same bytecode. It made two
findings:

1. **`init` re-run on a live object** (`#[derive(Default)]`). The review made a basin with
   each build, set `uses` to 7 and ran `init` by name. The old build cleared it and the new
   one kept it. This is accepted and now documented in §2.1, with the reopen condition in
   §5. Deriving `Default` is what the brief asks for where the state is zero, and no
   open-pack path re-runs `init`.
2. **The Wave 3 gate sat in `assert_guard`, not `assert_test`.** With the wave 3 spellings
   dropped, the chain fold could step aside for an `assert!` that `assert_guard` then
   declined. Fixed: `assert_test` checks `wave3()` itself (§2.2), with the regression test
   in §3. No byte change was found either way. The structurer writes these chains as a
   guard followed by the arm, so the lone `if` with both arms that the fold handles does
   not come out of the chains tested.
