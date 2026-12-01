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
  registers `Param`/`ParamAssign`/`Sound`/`Slot` constants in `const_scopes` `member_consts`,
  and skips `unused_decl` on untyped `ObjectMember::Const` when `self.foreign_template` is set
  so single-file linting of inheriting objects with untyped template overrides has zero false
  positives.
- **Lifter (`decompile.rs`):** emits `const <ident>: Sound = Sound::fwav(<id>, wav: "<wav>");`
  and registers `Slot`/`Param`/`ParamAssign` names in `BranchSymbols`.

## 4. Verification

*(To be updated with final verification numbers after full relift and both independent review rounds.)*
