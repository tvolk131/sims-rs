# `.antics`: Rust-idiomatic `#[bcon] mod`, `#[strings] const`, and `.has_bit`/`.set_bit`/`.clear_bit`

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/{ast,attrs,parser,fmt,lint,decompile}.rs`
  - `crates/sims-antics/src/v2/lower/{mod,object,schema,dialog,stmt,cond,expr}.rs`
  - `crates/sims-antics/src/v2/std/flags.antics`
  - migrated unit & integration tests across `crates/sims-antics/` plus new
    `crates/sims-antics/tests/integration/v2_11_syntax_mod_bcon_strings_bits.rs`.
- **Track:** Track 8 breaking `.antics` v2 syntax modernization (PR A).
- **Builds on:**
  [`20261130-antics-const-branch-specialization.md`](20261130-antics-const-branch-specialization.md)
  (#584).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

`.antics` v2 has progressively converged on Rust syntax across attributes, `extern mod`,
`bitflags`, `enum`, `const`, `if let`, and bitflags methods (`.set`/`.clear`/`.contains`).
Three custom legacy DSL forms remained outside Rust grammar:

1. Custom declaration keywords `bcon <id> "<label>" { name = val, }` and
   `extern bcon <name> { #[addr(N)] name; }` instead of attributed `mod` / `extern mod`
   blocks containing `const` items.
2. Custom declaration keyword `strings <id> "<label>" { entry = "text", }` instead of an
   attributed `const` string slice `&[&str]`.
3. Custom infix keyword operators `lhs flag_test rhs`, `lhs flag_set rhs`, and
   `lhs flag_clear rhs` instead of standard method-call syntax.

Keeping legacy parser aliases would split the grammar, formatter, linter, and lifter across
two spellings. We therefore make a clean breaking switch to single-path Rust-idiomatic syntax
with **no legacy parser compatibility aliases**, while providing crisp diagnostic errors that
direct authors from each removed spelling to its replacement.

## 2. Syntax & Semantics

### 2.1 `#[bcon(...)] mod` and `#[bcon] extern mod`

- **Local private BCON table** (replaces `bcon <id> "<label>" { ... }`):
  ```rust
  #[bcon(id = 4097, label = "Tuning")]
  mod Tuning {
      const e0: i16 = 10;
      const e1: i16 = 20;
  }
  ```
  - `id = N` is required (validated in `4096..=4159`, as before).
  - `label = "..."` is optional and defaults to the `mod` identifier. When provided, the
    emitted `BCON` chunk preserves the exact `label` while `mod` references resolve by the
    module identifier (`Tuning::e0` and `Tuning.e0`).
  - Only `const <name>[: i16] = <i16>;` entries are permitted inside `#[bcon(...)] mod`.
    Non-`const` items or non-`i16` type annotations produce a crisp parse error. `: i16` is
    emitted by the lifter and optional in source. Optional `pub` is permitted.
- **Extern BCON table** (replaces `extern bcon <name> { ... }`):
  ```rust
  #[bcon]
  extern mod library_consts {
      #[addr(16514)] const g257_2: i16;
      #[bcon(257, 3)] const g257_3: i16;
  }
  ```
  - Takes bare `#[bcon]` with no arguments (passing arguments or a semi-global library string
    is rejected).
  - Only `#[addr(N)]` / `#[bcon(T, E)] const <name>[: i16];` entries are permitted; `: i16`
    is emitted by the lifter and optional in source. Optional `pub` is permitted.
- **Removed:** `bcon ...` and `extern bcon ...` are removed from the parser with explicit
  migration diagnostics.

### 2.2 `#[strings(...)] const`

- **String table declaration** (replaces `strings <id> "<label>" { ... }`):
  ```rust
  #[strings(id = 300, label = "Dialog")]
  const DIALOG: &[&str] = &[
      "Hello",
      "World",
  ];
  ```
  - `#[strings]` arguments: optional `id = N` (defaults to `301`), optional `label = "..."`
    (defaults to synthesized `<Object>Strings_<id>`).
  - Stacks with `#[mac_resource]` in either order.
  - Type annotation `: &[&str]` is emitted by the lifter and optional in source; any other type
    annotation is rejected. Empty tables are written `&[];`. Optional `pub` is permitted.
  - Dialog references may pass an inline string literal `"..."`, a 1-based integer index, or a
    0-based constant index into the object's table-301 const (`DIALOG[0]`, checked against
    bounds and tracked by the linter's `$Local:N` checker).
  - Internal `.air` entry names are generated uniquely per table (`s<id>_<idx>`) so multiple
    tables in an object never collide while emitting byte-identical `STR#` chunks.
- **Removed:** the `strings` keyword is removed from the parser with an explicit migration
  diagnostic.

### 2.3 `.has_bit(n)`, `.set_bit(n);`, `.clear_bit(n);`

- **Bit operations** (replaces infix `flag_test`, `flag_set`, `flag_clear`):
  - `lhs.has_bit(rhs)` in boolean expression / condition position (including `!x.has_bit(n)`
    without parentheses, `(-1).has_bit(n)`, and `expr(x.has_bit(n), pad4: 0xNN)`).
  - `lhs.set_bit(rhs);` and `lhs.clear_bit(rhs);` as statements (including `#[pad4(0xNN)]`).
  - Each requires exactly 1 positional argument. Using `.set_bit`/`.clear_bit` in a value or
    condition expression is rejected with a crisp diagnostic.
  - Directly lowers through the existing `V2BinOp::FlagTest` and
    `V2AssignOp::FlagSet` / `FlagClear` AST nodes, preserving 100% of cursor-safety,
    bitflags-constant checking, specialization, and byte emission.
  - `.air` inside `raw { ... }` keeps its own `.air` grammar untouched (`flag_test` /
    `flag_set` / `flag_clear`), while v2 suggestions and rewrites emitted from `raw { }`
    (`manual_raw_has_builtin`, `raw_builtin_line`) emit `.set_bit(...)` / `.clear_bit(...)`.
  - `prefer_method_syntax` and `cell_spellings` recognize `.set_bit(T::F)` /
    `.clear_bit(T::F)` / `.has_bit(T::F)` on typed flag words and suggest/rewrite them to
    `.set(T::F)` / `.clear(T::F)` / `.contains(T::F)`.
- **Removed:** infix `flag_test`, `flag_set`, and `flag_clear` are removed from the parser
  with explicit migration diagnostics.

## 3. Formatter, Linter, and Lifter Details

- **Formatter (`fmt.rs`):** drops `"strings"`, `"flag_set"`, `"flag_clear"`, `"flag_test"`
  from `is_space_keyword`; recognizes `mod` and `#[strings] const` as member kinds; treats
  multi-line `&[ ... ];` on `#[strings] const` as block-like for blank-line separation.
- **Linter (`lint.rs`):**
  - `const_bindings(tokens)` skips `mod Name { ... }` blocks and `#[strings] const`
    declarations, and only classifies `const <name>:` as a `const` parameter when preceded by
    `(` or `,`, preventing false `unused_decl` / shadowing warnings on BCON and strings
    constants.
  - `print_expr` prints `V2BinOp::FlagTest` as `<lhs>.has_bit(<rhs>)`.
  - `flag_method` matches `.set_bit(...)` / `.clear_bit(...)` / `.has_bit(...)` including the
    closing `)` in its `Fix` span.
- **Lifter (`decompile.rs`):**
  - Emits `#[bcon]\nextern mod library_consts { #[addr(N)] const name: i16; }`,
    `#[bcon(id = N, label = "Name")]\nmod Name { const e0: i16 = val; }`, and
    `[#[mac_resource]\n]#[strings(id = N, label = "Label")]\nconst STR_N: &[&str] = &[...];`
    (or `&[];`).
  - Emits `.set_bit(...)`, `.clear_bit(...)`, and `.has_bit(...)` (wrapping unary-negated
    receivers in parens), and updates `is_plain_compare`, `pads_as_cell_assignment`,
    `raw_builtin_line`, `temp_slot_writes`, and `cell_spellings`.

## 4. Verification

- **Unit & integration suites:**
  - `cargo test --release -p sims-antics`: 218 unit + 1,500 integration = 1,718/1,718 passing
    (including new `v2_11_syntax_mod_bcon_strings_bits` covering positive forms, byte identity,
    `#[mac_resource]` ordering, `TABLE[idx]` dialog indexing, single-statement match arms,
    `#[pad4]` on `.set_bit`/`.clear_bit`, formatting idempotency, linting, lifting, crisp
    rejection of every removed and malformed syntax form, plus Round 1 & Round 2 review
    regressions).
  - `cargo fmt --all -- --check`, `cargo check -p sims-antics --no-default-features`,
    `cargo clippy --workspace --all-targets -- -D warnings`: all pass cleanly.
- **`open-pack/` parity:**
  - 100% byte-identical FAR/IFF/WAV output vs `ec9b3c6af` (#584).
  - `sims-antics fmt --check open-pack`: exit 0.
  - `sims-antics lint --deny-warnings open-pack`: 0 warnings.
  - `sims-antics test open-pack`: 156/156 passing.
- **Independent review rounds:**
  - Two independent review rounds completed (`gemini-4-neon` fallback after 2× HTTP 400 from
    `gpt-6.2-sol`), addressing all Medium and Low findings: template-declared `#[strings]`
    `$Local:N` tracking in `lint.rs`, receiver parenthesization for `Deref`/`MutRef`/negative
    `Int` in `print_expr`, `const_uses` vs `indexed_const_uses` separation so scalar `const`
    collisions with `#[strings]` tables are caught without regressing block `const` index bases
    (`bank[0]`), `"World"` BCON chunk label sanitization in `decompile.rs`, object-local
    `pub extern mod` unused checks, `#[addr]` + `#[bcon]` conflict diagnostics, `#[strings]`
    `const self` rejection, and `split_bit_call` open-call tracking.
- **Full 1,191-object relift (behavioral + strict, 26,206 trees each, vs `ec9b3c6af` baseline):**

| Metric | Behavioral (baseline -> new) | Strict (baseline -> new) |
| --- | --- | --- |
| Objects lifted / errors | 1,191 / 0 | 1,191 / 0 |
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (0 diffs) | 4,808 / 2,738 / 18,659 / 1 / **0** (0 diffs) |
| `raw { }` blocks | 2,716 -> 2,716 (0 regressions) | 13,243 -> 13,243 (0 regressions) |
| Legacy syntax outside `raw { }` | **0** | **0** |
| `sims-antics fmt --check` | 1,191 / 1,191 canonical (exit 0) | 1,191 / 1,191 canonical (exit 0) |
| `sims-antics lint --json` per-file delta | 1,087 -> 1,087 (**0** per-file diffs) | 1,077 -> 1,077 (**0** per-file diffs) |

- **New syntax exercised across the 1,191 behavioral lifts:** 736 `#[bcon] extern mod`, 3,631
  `#[bcon(id = ...)] mod`, 1,059 `#[strings(id = ...)] const` (14 `#[mac_resource]`, 7 empty
  `&[];`), 1,574 `.has_bit(...)`, 2,549 `.set_bit(...)`, 500 `.clear_bit(...)`.
