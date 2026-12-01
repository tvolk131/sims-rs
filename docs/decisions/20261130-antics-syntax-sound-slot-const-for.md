# `.antics`: Rust-idiomatic `Sound` / `Slot` / overridable template `const`, and `for` range loops

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/{ast,parser,specialize,fmt,lint,decompile}.rs`
  - `crates/sims-antics/src/v2/lower/{actions,ast_facts,cond,object,stmt}.rs`
  - `crates/sims-antics/src/v2/std/motives.antics`
  - `open-pack/{common,templates,objects}/**/*.antics`
  - migrated unit & integration tests across `crates/sims-antics/` plus new
    `crates/sims-antics/tests/integration/v2_12_syntax_sound_slot_const_for.rs`.
- **Track:** Track 8 breaking `.antics` v2 syntax modernization (PR B).
- **Builds on:**
  [`20261130-antics-syntax-mod-bcon-strings-bits.md`](20261130-antics-syntax-mod-bcon-strings-bits.md)
  (#589).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Following PR A (#589), four custom declaration and control-flow keywords remained outside
standard Rust syntax in `.antics` v2:

1. `sound name = preset("...");` / `sound name = fwav(N);` instead of typed `Sound`
   constants.
2. `slot name = routing(...);` / `slot name { ... }` instead of typed `Slot` constants.
3. `param name: i16 [= val];` and bare `name: val;` template parameter bindings instead of
   overridable `const` declarations.
4. `repeat N [cancel_on_abort] { ... }` instead of standard Rust `for _ in 0..N` range loops.

To keep one canonical language grammar, formatter, linter, and lifter without split dialects,
this PR makes a clean breaking switch with **zero legacy parser compatibility aliases**, while
emitting crisp migration diagnostics for every removed keyword and for unsupported Rust `for`
iterator combinators / non-range iterables.

## 2. Syntax & Semantics

### 2.1 Typed `Sound` constants (`const NAME: Sound = Sound::...;`)

```rust
const click: Sound = Sound::preset("ui_click", wav: "demo_click");
const chime: Sound = Sound::fwav(7, wav: "demo_chime");
```

- Replaces `sound name = preset(...)` / `sound name = fwav(...)` / `sound name = "..."` /
  bare `sound name;`.
- Requires the explicit `: Sound` type annotation and `Sound::preset(...)` or
  `Sound::fwav(...)` constructor. Inheriting objects may override template `Sound` constants
  by redeclaring `const name: Sound = ...;`.
- **Removed:** the `sound` keyword is removed with a crisp migration diagnostic.

### 2.2 Typed `Slot` constants (`const NAME: Slot = Slot::...;` / `Slot { ... };`)

```rust
const front: Slot = Slot::routing([0.0, -0.75, 0.0], sitting: true);
const surface: Slot = Slot::container([0.0, 0.0, 0.64]);
const side: Slot = Slot {
    kind: routing,
    offset: [0.5, 0.0, 0.0],
    standing: true,
    facing: east,
};
```

- Replaces `slot name = routing(...)`, `slot name = container(...)`, and `slot name { ... }`.
- Requires the explicit `: Slot` type annotation and `Slot::routing(...)`,
  `Slot::container(...)`, or `Slot { ... }`. Inheriting objects may override template `Slot`
  constants by redeclaring `const name: Slot = ...;`.
- `#[slot(N)]` attributes on `state` and `let` declarations remain unchanged.
- **Removed:** the `slot` keyword is removed with a crisp migration diagnostic.

### 2.3 Overridable template `const` (replacing `param` and bare bindings)

```rust
pub template SeatBase {
    const sit_ticks: i16 = 2;
    const sit_cycles: i16 = 3;
    const required_step: i16;
    const initial_power: bool = false;
}

object "Demo Bench" from SeatBase {
    guid: 0x7F90_0001;
    const sit_cycles: i16 = 4;       // typed override
    const required_step = 20;        // untyped i16 override
    const initial_power = true;      // untyped bool override
}
```

- Typed `const NAME: i16 [= val];` and `const NAME: bool [= val];` declare overridable tuning
  constants (`BCON 4096` for `i16`, compile-time folded `bool`).
- Abstract `const NAME: i16;` / `const NAME: bool;` without `=` are allowed only in
  `template` declarations and must be supplied by every inheriting concrete `object`.
- Inheriting objects may override a template `const` with either a typed
  (`const NAME: i16 = val;` / `const NAME: bool = val;`) or untyped (`const NAME = val;`)
  declaration; both emit identical `BCON 4096` entries in the template's declaration order.
- Untyped `const NAME = <int>;` that does not override a template tuning constant remains an
  inlined compile-time `i64` constant (e.g., 32-bit GUIDs) and does not allocate `BCON 4096`.
- **Removed:** the `param` keyword and bare `name: val;` / `name = val;` parameter bindings
  are removed with crisp migration diagnostics.

### 2.4 Range `for` loops with `cancel_on_abort` (replacing `repeat`) & iterator diagnostics

```rust
for _ in 0..cycles cancel_on_abort {
    sleep(ticks);
    ...
}

for i in 1..=4 cancel_on_abort {
    ...
}
```

- `V2Stmt::Repeat` is removed; `V2Stmt::ForEach` gains `cancel_on_abort: bool` (supported on
  range iterators `a..b`, `a..=b`, and `(a..b).rev()`, rejected on object iterators and inside
  `init`/`main`/`defer`).
- `for _ in 0..N [cancel_on_abort]` (when `!inclusive && !rev && temp.is_none()`) lowers via a
  compact counted-loop path matching the previous `repeat N` BHAV layout byte-for-byte while
  automatically snapshotting any upper bound that the loop body could mutate (e.g. a mutated
  local, field, index, or deref) so `for _ in 0..n { n += 1; }` preserves Rust's single
  evaluation of the range bound.
- `(a..b).rev()` and `(a..=b).rev()` remain supported.
- **Crisp diagnostics for unsupported Rust `for` forms:** tuple destructuring
  `for (i, x) in ...`, `.step_by(...)`, `.enumerate()`, `.take(...)`, `.skip(...)`,
  `.filter(...)`, `.map(...)`, chained adapters after `.rev()`, `(a..b)` without `.rev()`,
  `a..b.rev()` without parentheses, `.iter()` / `.into_iter()`, array/slice literals
  `[...]` / `&[...]`, open-start `..n` / `..=n`, open-ended `a..`, bare collection names, and
  adapters on object iterators all produce direct, actionable parse diagnostics.
- **Removed:** `repeat` and `'label: repeat` are removed with a crisp migration diagnostic.

## 3. Formatter, Linter, and Lifter Details

- **Formatter (`fmt.rs`):** removes `"repeat"` from `is_space_keyword` and `"param"`,
  `"sound"`, `"slot"` from `member_keyword`; classifies `const NAME: Sound` as member kind
  `"sound"` and `const NAME: Slot` as `"slot"` in `member_kind` so blank-line grouping in
  authored packs and lifted objects remains unchanged and canonical.
- **Linter (`lint.rs`):** tracks `in_cancel_loop` on `V2Stmt::ForEach { cancel_on_abort, .. }`,
  registers `Param`/`ParamAssign`/`Sound`/`Slot`/`Strings` constants in `const_scopes`
  `member_consts` (including same-file and unambiguous cross-file inherited templates for
  `shadowed_const`), and checks template tuning parameter sets across same-file and cross-file
  lint runs so untyped template overrides never trigger false-positive `unused_decl` while
  unrelated unused constants in inheriting objects are still caught (conservatively skipping
  `unused_decl` only when an inherited foreign template is absent from a single-file lint run).
- **Lifter (`decompile.rs`):** emits `const <ident>: Sound = Sound::fwav(<id>, wav: "<wav>");`
  and registers `Slot`/`Param`/`ParamAssign` names in `BranchSymbols`.

## 4. Verification

- **Unit, CLI, & integration tests:**
  - `cargo test --release -p sims-antics`: 218 unit + 2 bin + 1,508 integration = 1,728/1,728
    passing (including new `v2_12_syntax_sound_slot_const_for` covering `Sound`/`Slot`/template
    `const` compilation, formatting, lifting, overrides, `BCON 4096` byte identity, counted
    `for _ in 0..N [cancel_on_abort]` bound snapshotting and VM replay, crisp diagnostics for
    every removed keyword and unsupported Rust `for` iterator/combinator, plus Round 1 &
    Round 2 review regressions).
  - `cargo test --workspace --exclude sims-antics`: 0 failures across all other workspace
    crates.
  - `cargo fmt --all -- --check`, `cargo check -p sims-antics --no-default-features`,
    `cargo clippy --workspace --all-targets -- -D warnings`: all pass with 0 warnings.
- **`open-pack/` parity:**
  - 100% byte-identical FAR/IFF/WAV output vs `d54fcf1dc` (#589) (65/65 files SHA-256
    identical).
  - `sims-antics fmt --check open-pack`: exit 0.
  - `sims-antics lint --deny-warnings open-pack`: 0 warnings.
  - `sims-antics test open-pack`: 156/156 passing.
  - Exercises 36 `const ...: Sound`, 22 `const ...: Slot`, 95 `const ...: i16|bool`, and 4
    `for _ in 0..N cancel_on_abort` loops across `open-pack/` and `std/motives.antics`.
- **Independent review rounds (`gpt-6.2-sol`, `reasoningEffort: "high"`):**
  - **Round 1 (1 High, 2 Medium, 2 Low — fixed in `70f9314e1`):** hardened
    `lower_counted_for` bound snapshotting against `#[slot(N)]` locals, `Binding::Operand`,
    direct `local[...]` aliasing, and inline helpers calling `raw { ... }` / `local[...]`;
    allowed `cancel_on_abort` as a range upper-bound identifier; unified the object/template
    `const` namespace across all 6 const kinds (`Const`, `Param`, `ParamAssign`, `Sound`,
    `Slot`, `Strings`) for both same-scope and inherited collisions; narrowed `repeat`
    migration detection so variables/functions named `repeat` keep working; extended
    `shadowed_const` to include same-file inherited template constants.
  - **Round 2 (0 High, 2 Medium, 2 Low — fixed in `0899213da`):** tightened
    `at_removed_repeat_stmt` so `repeat + 1` / `repeat - 1` / `repeat as i16` parse as normal
    expressions while legacy `repeat <count> { ... }` still produces the removed-keyword
    diagnostic; tracked template tuning parameter sets across same-file and cross-file lint
    runs so untyped overrides of required/defaulted template constants never trigger
    `unused_decl` while unrelated unused constants still warn; extended `shadowed_const` to
    unambiguous cross-file inherited template constants; added lookahead in
    `parse_range_bounds` so closure adapters like `values.iter().map(|x| x)` and
    `values.filter(|x| x > 0)` report crisp iterator diagnostics instead of a `Pipe` syntax
    error.
- **Full 1,191-object relift (behavioral + strict, 26,206 trees each, vs `d54fcf1dc` baseline):**

| Metric | Behavioral (baseline -> new) | Strict (baseline -> new) |
| --- | --- | --- |
| Objects lifted / errors | 1,191 / 0 | 1,191 / 0 |
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (0 diffs) | 4,808 / 2,738 / 18,659 / 1 / **0** (0 diffs) |
| `raw { }` blocks | 2,716 -> 2,716 (0 regressions) | 13,243 -> 13,243 (0 regressions) |
| Legacy syntax outside `raw { }` | **0** | **0** |
| `sims-antics fmt --check` | 1,191 / 1,191 canonical (exit 0) | 1,191 / 1,191 canonical (exit 0) |
| Standalone `sims-antics check` | 1,191 / 1,191 ok (0 failures) | 1,191 / 1,191 ok (0 failures) |
| `sims-antics lint --json` per-file delta | 1,087 -> 1,087 (**0** per-file diffs) | 1,077 -> 1,077 (**0** per-file diffs) |

- **New syntax exercised across the 1,191 lifted objects:** 16,074 `const ...: Sound = Sound::fwav(...)` declarations and 151 `for ... in ...` loops (both behavioral and strict).
