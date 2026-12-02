# Split `sims-antics`'s v2 linter into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics/src/v2/lint.rs` and the new `v2/lint/`
  module. Every other file is unchanged, including `v2/decompile*`,
  `v2/lower*`, `v2/parser.rs`, `v2/zero_temp.rs`, `verify*` and `tests/`.

This change only moves code. Nothing changed in:

- rules, diagnostics (their wording and spans), autofixes or fix plans;
- the byte-checked trials and budgets;
- the public or crate API;
- any test.

## Context

`v2/lint.rs` was 16,800 lines in one file. It held:

- the public rule table and diagnostic types;
- the entry points;
- `FileLinter` and its two `impl` blocks, of 5,449 and 1,904 lines;
- 187 module-level free functions;
- `first_unassigned_read`, the 1,578-line definite-initialization check.

Every new lint rule touched this one file, so lint waves kept conflicting with
each other and with the lift tracks.

## Decision

`lint.rs` is now a 906-line root. It keeps:

- the module docs, unchanged;
- the imports;
- the public diagnostic, fix and rule types (`Severity` through
  `LintRule`), every rule-name constant and `LINT_RULES`;
- `REL_TRY_HELPERS` and `is_std_rel_try`, the purity and advisory
  predicates, `rule` and `LintInput`;
- `FileLinter` and the shared context types (`DrawSites`, `AirFrame`,
  `TreeCx`, `BodyCx`);
- `VoidHelperCandidate`. It stays in the root because it is `pub(crate)` and
  nothing outside `lint` names its path; re-exporting it from a submodule
  would be an unused import.
- the three `include_str!` tables: `builtin_rel_try`, `std_engine_types`
  (with `StdEngineTypes`) and `std_globals`. Their paths are relative to
  `v2/`, so they stay byte-identical only in the root.
- the `mod` declarations, and the `use` lines that bring shared items back
  into the root's scope. The `pub use` / `pub(crate) use` lines re-export
  the 22 `pub`/`pub(crate)` functions that moved.

The first `impl FileLinter<'_>` block was cut at method boundaries into ten
blocks, and the second into three.

| Area | Modules (lines) |
| --- | --- |
| Entry and directives | `entry` 474, `directives` 512 |
| Shared facts | `symbols` 446, `ast_walk` 411, `file_scope` 490, `air_text` 471, `syntax` 420, `engine` 696, `body_facts` 619, `flow` 433, `consts` 283, `fields` 469, `air_frames` 274 |
| `FileLinter` walk and rules | `linter` 582, `decls` 685, `walk` 690, `collapsible` 615, `control` 665, `raw_forms` 403, `raw_native` 456, `unused` 386, `if_cleanups` 535, `let_init` 503 |
| Prefer rules | `prefer` 580, `prefer_std` 720 |
| Byte-checked trials and fixes | `trials` 442, `layout` 374, `fixes` 745 |
| Definite initialization | `definite_init` 1,662 |
| Output | `render` 104 |

`definite_init` is the only module over 800 lines. Almost all of it is the
single 1,578-line `first_unassigned_read`, whose nested helper items stay
inside it. Each module's `//!` line says what it holds. The old file's
`// ----` section banners each stay attached to the item that follows them.
So a banner opens the module, or the run of items, that it names.

`LintMode` moved from the root into `entry`, beside
`lint_v2_sources_inner`. Only `entry` uses it: that function and the entry
points that pick a mode. Its doc links to that function. In the root, the link would not resolve, and the
`--document-private-items` build would gain one warning.

Each new module starts with `use super::*;`. Some items, methods and fields
are defined in one module and used in another. Those became `pub(super)`,
285 raises in all:

- 146 items: 122 functions, 11 constants, 9 structs, 3 enums and 1 type
  alias;
- 84 methods;
- 55 fields.

`pub(super)` gives each one the reach it had as a private item of the old
file: `lint` and its descendants. No other code text changed, with one
exception: **rustfmt reflows.** In 12 signatures, the added `pub(super)`
pushed the line past the width limit:

- `control::clobber_walk`;
- `layout::wide_strings` and `layout::apply_fixes`;
- `prefer_std::propose_method`;
- `walk::lint_guard`;
- `file_scope::file_enums`;
- `flow::raw_parse`;
- `if_cleanups::constant_slot_param`;
- `let_init::frame_headroom`;
- `linter::restore_scope`;
- `raw_forms::lifecycle_pin`;
- `trials::pack_config`.

rustfmt broke each over several lines and added a trailing comma before `)`.
It made no other changes to moved code.

Every `pub` path under `sims_antics::v2::lint` and every `pub(crate)` path
still resolves unchanged, through a definition or a re-export in the root.
The new submodules are private.

## Verification

- **Item-exact.** The lexer-based checker
  (`cache/modularize-antics-v2-lint/tools/itemcheck.py`) handles raw strings,
  nested comments, and chars versus lifetimes. It cuts both versions into
  items, and keys each `impl` block's members by the `impl` header. It
  compares the item multisets token by token. It ignores only whitespace
  between tokens, `pub(super)`, and trailing commas before a closer.
  - All 454 original items reappear token-exact, section banners
    included.
  - All 1,792 string literals are byte-identical.
  - The added items are:
    - 30 `//!` module docs;
    - 30 `mod` declarations;
    - 53 `use` lines: 30 `use super::*;`, 15 imports into the root and 8
      re-exports.
- **API.** The root's `pub`/`pub(crate)` set has the same 90 names as the
  original. All 22 `pub`/`pub(crate)` items defined in submodules are
  re-exported with the same visibility. rustdoc warnings match the base
  exactly:
  - 12 for the public lib docs;
  - 13 with `--document-private-items`;
  - 12 for the binary's docs.
- **Gates.** Every build and test ran with `--release`, on base `origin/main` `2821e3371` (the squash
  of #690) and on this commit, with the same results:
  - `cargo fmt --all -- --check` passes.
  - `cargo check -p sims-antics --no-default-features` passes, and its lib
    tests pass `181/181`.
  - `cargo clippy --workspace --all-targets -- -D warnings` passes.
  - `cargo test -p sims-antics` gives the same per-binary counts:
    - `229` lib;
    - `7` and `1,668` in the two test binaries;
    - 0 failed, 0 ignored.
  - The 1,904 test names are an identical multiset, and no files are left
    in `$TMPDIR`.
  - open-pack, 7/7:
    - `build`: 65/65 files SHA-identical to the base build;
    - `check`, `fmt --check`;
    - `lint --deny-warnings` with 0 warnings, `lint --fix --dry-run` with 0
      fixes;
    - `verify`: 28 invariants, 0 violations;
    - `test`: 156/156.
  - `scripts/check_repository.py --history HEAD` reports 0 violations.
  - The commit was then rebased onto `origin/main` `13df5841f` (#691, which
    changes only `sims-ui`), and every gate above was rerun on the rebased
    head with the same results.
- **Lifts.** The split binary relifted the 1,191-object v49 manifest in
  both modes, `--behavioral` and strict. All 2,382 output files are
  byte-identical to the v49 outputs (`cache/track8/v49/beh` and `strict`),
  with `diff -rq` reporting no differences. The batch summaries match:
  - strict: 4,807 identical, 2,739 equivalent, 18,659 inconclusive, 1
    omitted, 0 different;
  - behavioral: 1,153 identical, 6,393 equivalent, 18,659 inconclusive, 1
    omitted, 0 different.

  The base and split binaries also give identical lint metrics on those
  outputs: 910 (behavioral) and 982 (strict) gated findings, with the same
  per-rule and advisory counts.

## Review

Round 1 (GPT-6.2 Sol, high) of the split found no P0, P1 or P2 issues. It
ran its own token comparison and checked every claim above. It matched:

- all 454 items and 1,792 string literals, and every comment byte for byte;
- the module line counts, the raise counts and the 12 reflows;
- the 90-name API set, including the 22 re-exports.

It also compared all 1,757 release-mode MIR definitions against the base,
normalized for source locations, allocation IDs and path spelling. They
matched, including every resolved function and method call. So the
`use super::*;` globs changed no name resolution.

It raised three P3 notes, all fixed:

- **Module doc.** The `directives` module doc named the wrong suppression
  syntax, `#[allow(..)]`. It now names the `antics-lint: allow(..)`
  comment.
- **Section banners.** Six `// ----` banners were left at the end of the
  module before the one they name. Each now heads the item it introduced,
  so every item matches the original token for token.
- **Context figures.** This ADR misstated the original's size breakdown.
  The figures are corrected under Context.

Round 2 (GPT-6.2 Sol, high) re-checked those fixes and every figure in this
ADR. Its own comparison again matched:

- every item, comment and banner, and all 1,792 string literals;
- the 285 raises and 12 reflows;
- the module line counts and the API set.

It found no P0, P1 or P2 issues. It raised two P3 wording notes about this
ADR, both fixed: the `--release` note excludes `cargo fmt`, and the
`LintMode` paragraph now names every user of it in `entry`. Those are the only
changes since round 2.

## Reopen if

A later change pushes a module well past 1,000 lines. Also reopen if the
root's `include_str!` tables move into a module of their own.
