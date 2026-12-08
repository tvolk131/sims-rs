# `sims-antics`: `.antics` v3.2 Wave 6A-1: Rust-Native Ergonomics

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the `.antics` v2 front end (`crates/sims-antics/src/v2/{ast, attrs, parser*,
  lower/{expr, inline, mod, scope, object/expand, stmt/*}}.rs`), with tests in
  `sims-antics`, `sims-antics-lint` and `sims-antics-lift`.
- **Builds on:** [Wave 5C-2](20261207-antics-v3-1-wave5c2-typed-builders.md).
- **Policy:** blank slate. The only compatibility bound is the compiled output: the IFF,
  WAV and FAR bytes of all 2,382 v78 files, the 27 open-pack objects and the open-pack FAR
  must not change. The v78 corpus and `open-pack/` are not edited.

## 1. Problem

Some common patterns still took more ceremony than the Rust they imitate:

- A precondition was `if cond {} else { panic!() }`, or `cond?` on a bool.
- A cancellable loop put the keyword `cancel_on_abort` between the loop's header and its
  body.
- Shapes and sound presets were named only by strings.
- A top-level `const` took no type.
- `Sound::fwav` required an ID.
- An interaction method could not be declared `-> bool`, though its body could
  `return false;`.
- The removed `repeat` loop still had a parser path that reserved the word for a migration
  error.

## 2. Decision

### 2.1 `assert!(cond);`

`assert!(cond);` is a statement. It takes one `bool` condition: a comparison, a call, `!`,
`&&`, `||`, or any bool expression. Its false edge is the error exit (253), and its true
edge falls through to the next statement.

- **Lowering.** It lowers as `if cond {} else { panic!() }`.
  - A single primitive or comparison is one node whose false edge is the error exit.
  - A compound condition keeps its short-circuit branches. No temporary `bool` is stored.
  - `assert!(call)` builds the same bytes as `call?`.
- **`assert!(false);`** parses as the error exit itself (`V2Stmt::ReturnError`). Every
  analysis already treats that as leaving the tree:
  - `-> bool` trees need no return after it;
  - a local read after it need not be set;
  - lint reports the statements after it as `unreachable_code`, as it does after
    `panic!()`.
- **Other conditions.** `assert!(cond);` is the `Try` statement (`V2Expr::Try { assert:
  true }`). Every pass reads it as it reads `cond?`. Its fall-through path is the path on
  which `cond` held.
- **Refused:**
  - `assert!()`;
  - a message (`assert!(c, "..")`): the error exit carries none;
  - value use (`let x = assert!(c);`);
  - `defer { assert!(..) }`, as `?` already is.
- **Plain name.** `assert` without `!` stays an ordinary name.
- **Formatting.** The formatter writes `assert!(cond);` tight.

### 2.2 Tree and sound IDs are optional

These were already in the compiler. This wave pins them with tests:

- **Tree IDs.**
  - `#[bhav] fn` without `id` takes a free ID in 4096..=8191, and so do interaction
    actions and guards.
  - Pinned IDs are reserved first.
  - Then `init` and `main` take the first free IDs (they prefer 4096 and 4097). The
    `#[bhav] fn`s follow in declaration order, then the interaction trees.
  - Pinning the IDs the allocator chose builds the same bytes.
  - A plain `fn` is inlined and takes no ID.
- **Sound IDs.**
  - `Sound::fwav("name")` and `Sound::fwav()` take the next free FWAV ID, as a
    `Sound::preset` without `.id(N)` does. Explicit IDs are reserved first.
  - `Sound::fwav(N, "name")` is unchanged.
  - The error for two unpinned sounds that share a WAV name now names the current
    spellings, `Sound::fwav(N, "name")` or `.id(N)`.

### 2.3 Typed names and constants

- **Typed shape and preset names.**
  - `Sprite::procedural(SpriteShape::FloorLamp)` and
    `Sound::preset(SoundPreset::UiClick, ..)` name a shape or preset by its canonical
    name in UpperCamelCase. Canonical means the first name for that value in
    `FurnitureShape::NAMES` / `SoundPreset::NAMES`.
  - Aliases are strings only. `SpriteShape::Bed` is refused because `bed` is another name
    of the cot.
  - An unknown variant is an error that lists every typed name.
  - The string forms stay in this wave.
- **Typed top-level `const`.**
  - `const NAME: i16 | u16 | u32 = N;` bounds the value by its type, as Rust does.
  - The untyped form keeps its old range (an `i16` or a 32-bit GUID).
  - `&str` and other types are refused with a message. Top-level constants are integers;
    an object's string constants live in its `impl` (`const NAME: &str`).
  - The formatter normalizes the spacing to `const NAME: i16 = N;`.
  - Lint already reads one-token typed constants.

### 2.4 `#[cancel_on_abort]`

`#[cancel_on_abort]` goes on a `while`, a `loop` or a range `for`, alone or with
`#[temp(N)]`, and a label may follow it. It builds exactly the bytes of the suffix form
(`while c cancel_on_abort { .. }`): the same abort flag and checks.

It is refused in these cases:

- on any other statement, such as a `let`, a block, or an object `for`;
- with arguments;
- when it is written twice;
- in a tree with no Sim (`init`, `main`, object-context trees): "requires a Sim interaction
  context".

The suffix form stays because the corpus uses it.

### 2.5 `repeat` is gone

The `repeat` loop was already removed. This wave deletes the rest:

- the `REMOVED_REPEAT` diagnostic;
- `at_removed_repeat_stmt`, the ~90-line lookahead that told the old loop apart from an
  identifier;
- the statement and labelled-loop arms.

`repeat` is now an ordinary name everywhere. `repeat 3 { .. }` is a plain syntax error
("expected ';'"). The tests that checked the migration message are removed, and the tests
that use `repeat` as a variable or function stay.

### 2.6 `-> bool` interaction methods

Methods, helpers, lifecycle hooks, `#[bhav]` callbacks and functionals already took
`-> bool`, and guards require it. Interaction methods now take it too:

- `#[interaction(..)] fn go(&mut self, sim: &mut Sim) -> bool { .. }`.
- The tail expression is the result.
- Every path must return a `bool`. The error is "interaction 'Go' declares '-> bool' and
  must return a boolean value on all control-flow paths".
- A bare `return;` is refused, and any other return type is refused.

The bytes are those of the void spelling with explicit `return true;` / `return false;`,
with or without a `lock`.

A void interaction method keeps its looser contract: `return false;` early, success at its
end. The open-pack objects rely on it.

## 3. Tests

- **`sims-antics`:** `tests/integration/v3_2_wave6a1_ergonomics.rs` (18 tests).
  - `assert!`:
    - one node with false→253;
    - `&&` / `||` / `!` the same bytes as `if/else panic!()`, and `&&` with two error edges;
    - `assert!(call)` the same as `call?`;
    - `assert!(false)` diverging in `-> bool` trees and definite-init;
    - the refusals;
    - formatting;
    - `assert` as a plain name.
  - Tree IDs: the exact allocation order with pinned IDs, determinism, no ID for helpers,
    and pinning the chosen IDs building the same bytes.
  - `SpriteShape::` / `SoundPreset::`: matching their strings, and the alias, case and
    unknown refusals.
  - Typed `const`: same bytes as untyped, the range refusals, `&str` / `f32` refused, and
    formatter normalization.
  - `Sound::fwav` without an ID: same as `fwav(1, ..)`, skipping a pinned ID, and the
    malformed form.
  - `#[cancel_on_abort]`: equivalence on `while`, `for _`, `for i` and labelled loops; `loop`
    and `#[temp]`; every refusal, including no Sim.
  - `repeat` as a plain name.
  - `-> bool` interactions: equivalence with and without `lock`, and the three refusals.
- **`sims-antics-lint`:** `tests/integration/v3_2_wave6a1_lint.rs`.
  - A source using all the new syntax formats canonically and lints clean.
  - `assert!(false)` makes the statements after it `unreachable_code`, as `panic!()` does.
- **`sims-antics-lift`:** the `repeat` migration-error cases are removed from
  `v2_12_syntax_sound_slot_const_for.rs`.

## 4. Verification

### 4.1 Byte-exact parity

The before build (`95ece27b8`, main after #890) and the after build were each dumped over
the 2,382 v78 files (`strict4` and `beh4`), the 27 open-pack objects and the pack FAR. The
two dumps (30,707 lines) are identical:

| Output | Same | Different |
|---|---|---|
| IFF | 2,382 | **0** |
| open-pack objects | 27 | **0** |
| WAV | 28,297 | **0** |
| open-pack FAR | 1 | **0** |
| errors | 0 | 0 |

### 4.2 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- `clippy` on `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`
  (`--all-targets -D warnings`) passes.
- `rustdoc -D warnings` passes for `sims-antics` and `sims-antics-lint`, with and without
  `--document-private-items`.
- The tests of the four crates pass: 2,505 passed, 0 failed.
- `check-corpus --jobs 4`: 1,191 files each, 0 failures. Warnings are unchanged at 8,395
  (strict4) and 7,264 (beh4).
- `check_repository.py --history HEAD`: 0 violations.

## 5. Consequences

- A precondition is `assert!(cond);`. `cond?` stays for calls that may fail, and
  `if c {} else { panic!() }` is no longer the idiom.
- New code can omit tree and FWAV IDs. A pinned ID is needed only where another file or the
  game names the tree.
- `repeat` is free for use as a name. The lifter still treats it as a reserved word when it
  picks names; that list belongs to the lift track.

What would reopen this: a compiled byte that differs between `assert!(c)` and its
`if/else panic!()` spelling, or between `#[cancel_on_abort]` and the suffix form.

## 6. Follow-ups (Wave 6A-2)

- **Retire the string forms** of shapes and presets, and the suffix `cancel_on_abort`,
  once the lifter writes the typed forms and `open-pack/` is migrated.
- **Lift spellings.** The lifter can write `assert!(c)`, `#[cancel_on_abort]`, typed names,
  ID-less `#[bhav]` / `Sound::fwav` where the allocator would pick the same ID, and
  `-> bool` interaction methods.
- **Void interactions that return a result.** Once `open-pack/` uses `-> bool`, decide
  whether a void interaction method may still `return false;`.
- **String constants.** A top-level `&str` constant needs substitution wherever a string
  literal is expected, such as labels and WAV names.
