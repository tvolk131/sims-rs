# `sims-antics`: Structured `LintFix`, `sims-antics lint --fix`, and Unified Verified Fix Engine

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - Structured autofix types, verified two-phase fixed-point engine, and JSON `"fix"` payloads:
    `crates/sims-antics/src/v2/lint.rs`,
    `crates/sims-antics/src/v2/mod.rs`
  - CLI `sims-antics lint --fix [--dry-run]` with atomic permission-preserving writes and preflight
    file-safety guards:
    `crates/sims-antics/src/bin/sims-antics.rs`
  - Unification of ad-hoc decompiler lint-fix scanners onto the shared `LintFix` engine:
    `crates/sims-antics/src/v2/decompile.rs`
  - Integration tests covering span validation, overlap resolution, import deduplication, all
    mechanical rules, multi-pass cascades, byte-parity bisection, CLI `--fix` / `--dry-run`,
    permission preservation, symlink/hard-link refusal, and path deduplication:
    `crates/sims-antics/tests/integration/v2_16_structured_autofix.rs`,
    `crates/sims-antics/tests/integration/main.rs`
- **Track:** Track 8 `.antics` v2 ergonomics & tooling.
- **Builds on:**
  [`20261124-antics-v2-lint.md`](20261124-antics-v2-lint.md) (#424),
  [`20261125-antics-v2-lint-wave3.md`](20261125-antics-v2-lint-wave3.md),
  [`20261125-antics-v2-lint-collapsible-else-if.md`](20261125-antics-v2-lint-collapsible-else-if.md),
  and [`20261201-antics-lifter-speed.md`](20261201-antics-lifter-speed.md) (#620).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Before this change, `sims-antics lint` already computed exact byte-range source edits internally
for its trial-verified lint rules, yet discarded those spans when emitting `LintDiagnostic`s
(keeping only human-readable `help` and `suggestion` text). As a result:

1. **No automated CLI fixer or machine-readable edit API:** Authors and tools had to apply lint
   suggestions manually, and `--json` emitted no structured byte offsets or required `use` imports.
2. **Duplicated, brittle text-slicing fixers in `v2/decompile.rs`:** Because `lint.rs` did not
   expose structured edits, `decompile.rs` maintained ~490 lines of ad-hoc string-slicing
   re-parsers (`EngineFieldFix`, `engine_field_fixes`, `apply_engine_field_fixes`, `LintSpelling`,
   `lint_spellings`, `question_mark_end`, `is_error_exit`, `group_end`, `apply_lint_spellings`,
   `insert_imports`, `collapse_else_if`, plus duplicate negation-flipping logic) to reconstruct
   byte offsets from rendered lint diagnostics and suggestions. That duplication could drift from
   `lint.rs` and missed newer mechanical spellings (such as flag-method `prefer_method_syntax`
   rewrites).

This decision introduces first-class structured `LintFix` payloads on `LintDiagnostic`, a shared
two-phase verified autofix engine, `sims-antics lint --fix [--dry-run]`, and routes
`decompile.rs` onto that shared engine.

## 2. Architecture

### 2.1 Part 1 — Structured `LintFix`, JSON Payload, and Mechanical Rules (`v2/lint.rs`, `v2/mod.rs`)

Public API added to `sims_antics::v2::lint` (and re-exported from `sims_antics::v2`):

- **`TextEdit { start: usize, end: usize, replacement: String }`** (replaces the previous private
  `struct Fix` inside `lint.rs`): exact UTF-8 byte range in the source file.
- **`Applicability::{ MachineApplicable, MaybeIncorrect }`:** separates mechanical rewrites safe
  for automatic application from advisory suggestions.
- **`LintFix { edits: Vec<TextEdit>, imports: Vec<String>, applicability: Applicability }`:**
  attached as `pub fix: Option<LintFix>` on `LintDiagnostic` and serialized as `"fix"` in
  `diagnostics_to_json` (`null` when absent, or
  `{"applicability":...,"edits":[{"start":...,"end":...,"replacement":...}],"imports":[...]}`).
- **13 mechanical lint rules carry `Applicability::MachineApplicable` `LintFix`es:**
  - **Phase A — byte-preserving rules (`11` rules):**
    `untyped_engine_field` (static tables + dynamic verified trials), `untyped_engine_constant`,
    `prefer_method_syntax` (calls + flag methods, including negated-paren unwrap
    `!(x.has_bit(F))` -> `!x.contains(F)`), `prefer_question_mark`, `prefer_if_let`,
    `collapsible_if`, `collapsible_guard_chain`, `collapsible_else_if`, `while_true`,
    `unused_label` (loop label drop + proven block unwrap), and `manual_raw_has_builtin` (proven
    native form + optional `#[bhav(..., keep_layout)]` pin from `layout_pins`).
  - **Phase B — intentionally byte-changing semantic rules (`2` rules):**
    `negated_comparison` (`!(a == b)` -> `a != b`, etc., via shared `find_negated_comparison_edit`)
    and `redundant_bool_return` (`if c { return true; } return false;` -> `return c;`, guarded
    against `else`-preceded `if` statements so `else if` chains are never corrupted).
- **Non-mechanical / advisory rules** (`unused_decl`, `dropped_bool_call`,
  `unbounded_loop_without_yield`, `stack_obj_clobber_after_self`, `frame_headroom`,
  `collapsible_if_chain`, `magic_guid_literal`, `stale_lint_allow`, `unreachable_code`, etc.) leave
  `fix: None` and are never touched by `--fix`.
- **AST-only fast path (`LintMode::AstOnly` / `lint_v2_ast_only`):** lets `decompile.rs` request
  pure syntactic rules (`collapsible_else_if`) without paying for unrelated trial compiles.

### 2.2 Fixed-Point Safety & Two-Phase Verification (`apply_fix_plan*`, `apply_verified_fixes`, `fix_v2_inputs`)

- **`select_non_overlapping_fixes`:** deterministically selects a maximal non-overlapping subset
  of candidate `LintFix`es (preferring outer spans on containment, earlier starts, and deduplicating
  identical multi-edit pins such as shared `keep_layout` insertions).
- **`apply_fix_plan_raw` / `apply_fix_plan`:** validates bounds, UTF-8 character boundaries, and
  non-overlapping spans before applying edits in reverse byte order, inserting deduplicated sorted
  `use ...;` lines after leading comments/`//!` directives (`insert_imports_dedup`), and running
  `format_v2_source` in `apply_fix_plan` whenever edits or imports were applied.
- **Two-phase fixed-point engine (`fix_v2_inputs`, bounded by `MAX_FIX_PASSES = 8` with a per-file
  `seen: BTreeSet<String>` oscillation guard):**
  - **Phase A (`FixVerifyMode::SameBytes`):** Applies all byte-preserving `MachineApplicable` fixes
    and verifies via `compile_v2_input_bytes` that every object in the file compiles to
    **byte-for-byte identical `.iff` bytes** as before the pass. If the joint batch changes bytes
    or fails to compile (for example, when two layout-pinning `raw { }` blocks in one tree each
    passed individual `layout_pins` trials against the original source without `keep_layout`, but
    removing both together changes node layout), incremental bisection (`AUTOFIX_BISECT_BUDGET =
    32`) accepts the valid prefix (block 1) and rejects the conflicting remainder on Pass 1; on
    Pass 2, `layout_pins` sees block 2 is now the last layout-pinning block and attaches
    `keep_layout`, allowing Pass 2 to apply block 2 with exact byte parity.
  - **Phase B (`FixVerifyMode::Compiles`):** Runs only on passes where Phase A makes no further
    changes, applying intentionally byte-changing semantic rewrites (`negated_comparison` and
    `redundant_bool_return`) with parse + format + compile verification and bisection rollback.
  - `fixes_skipped` tracks only the unverified fixes rejected on the latest pass (avoiding
    cross-pass double counting), and `fix_v2_inputs` rejects duplicate `LintInput.name` entries up
    front.

### 2.3 Part 2 — CLI `sims-antics lint --fix [--dry-run]` (`bin/sims-antics.rs`)

- **Flags & exit codes:**
  - `sims-antics lint --fix <file.antics|dir...>`: runs `fix_v2_inputs`, writes modified files
    atomically, re-lints the updated on-disk sources so cross-file pack resolution reflects any
    modified modules, and reports remaining findings (exiting `1` on errors or on remaining
    warnings with `--deny-warnings`).
  - `sims-antics lint --fix --dry-run <file.antics|dir...>`: computes all fixes without writing to
    disk, reports diagnostics matching the actual on-disk files (including structured `"fix"`
    payloads under `--json`), and exits `1` if any file would be modified (matching
    `sims-antics fmt --check`). `--dry-run` without `--fix` is rejected.
- **File safety & atomic writes:**
  - Deduplicates CLI paths by canonical path (so `a.antics` and `./a.antics` collapse to one entry
    without collapsing distinct hard-linked paths).
  - Runs an up-front preflight across every modified target before writing any file: rejects
    symlinks and non-regular files, refuses hard-linked targets (`nlink > 1` on Unix so atomic
    rename cannot silently sever a hard link), and verifies `(FileIdentity, len, mtime)` still
    matches the read snapshot (rejecting concurrent on-disk edits).
  - Writes through `write_contained_file_verified`, which re-verifies parent directory identity
    before temp creation and before atomic rename, creates temp files with `0o600` on Unix when
    replacing an existing file, and restores the original `Permissions` before `rename`.

### 2.4 Part 3 — Unification of `v2/decompile.rs`

- **Deleted `491` lines (`+207 / -491`, net `-284` lines in `crates/sims-antics/src/v2/decompile.rs`):**
  Removed `EngineFieldFix`, `engine_field_fixes`, `apply_engine_field_fixes`, `LintSpelling`,
  `lint_spellings` (free function), `question_mark_end`, `is_error_exit`, `group_end`,
  `apply_lint_spellings`, `insert_imports`, `collapse_else_if`, and the duplicated comparison
  negation flipper in `negated_comparisons` (now calling `lint::find_negated_comparison_edit`).
- **Unified verified application (`Model::apply_verified_lint_fixes`):** `Model::type_engine_fields`,
  `Model::lint_spellings`, and `Model::polish` (post-wave-3 `untyped_engine_field` and
  `collapsible_else_if` with `build_budget = 1`) all consume structured `LintFix`es directly from
  `v2/lint.rs`, apply them via `apply_fix_plan_raw`, and verify exact IFF byte parity through
  `IncrementalV2Base` (`self.same_bytes`).

## 3. Validation & 1,191-Object Corpus Metrics

Measured on macOS arm64 (`--release`, 12 workers via `sims-antics lift --v2 --batch --jobs 12`;
baseline = `origin/main` `6abe392b0` / PR #620 goldens in `cache/track8/v41/relift-final-{beh,strict}`):

### 3.1 Full 1,191-Object Corpus (`--batch --jobs 12`)

| Mode | PR #620 Wall Time | This PR Wall Time | Lifted / Errors / `Different` | Verdicts (`Id / Eq / Inc / Om / Diff`) | `raw { }` Blocks | Total Lint Warnings | Per-File Regressions | `fmt --check` & Standalone `check` |
| --- | ---: | ---: | --- | --- | --- | --- | ---: | --- |
| Behavioral (`--behavioral`) | `204.47s` | **`120.49s`** | `1,191 / 0 / 0` | `1,153 / 6,393 / 18,659 / 1 / 0` | `2,705 -> 2,705` (`0` reg) | **`1,076 -> 909`** (`-167`, `-15.5%`) | `0` | `1,191 / 1,191` ok |
| Strict | `222.99s` | **`140.60s`** | `1,191 / 0 / 0` | `4,807 / 2,739 / 18,659 / 1 / 0` | `13,190 -> 13,190` (`0` reg) | **`1,071 -> 985`** (`-86`, `-8.0%`) | `0` | `1,191 / 1,191` ok |

- **Why lint warnings dropped with zero regressions:** Routing `Model::lint_spellings` through the
  shared `LintFix` engine enabled `prefer_method_syntax` flag-method rewrites (including negated
  paren unwrap) that the deleted string-slicing scanner missed, all verified against exact compiled
  bytes:
  - Behavioral: `1,171 / 1,191` SHA-256 identical; all `20` changed files are pure
    `prefer_method_syntax` reductions (`173 -> 6`, `-167`), with `0` regressions on any rule.
  - Strict: `1,167 / 1,191` SHA-256 identical; all `24` changed files are pure
    `prefer_method_syntax` reductions (`86 -> 0`, `-86`), driving remaining strict
    `prefer_method_syntax` findings to `0`.
- **Corpus `lint --fix --dry-run` check:** Running `sims-antics lint --fix --dry-run` across every
  lifted behavioral file that still had fixable warnings (`51` files / `64` fixable findings ->
  `51` would modify, `0` errors) and strict file (`97` files / `287` fixable findings -> `97`
  would modify, `0` errors) completed cleanly.

### 3.2 `open-pack/` & Workspace Gates

- `sims-antics build open-pack`: **65 / 65** output files SHA-256 identical to `v41/pack-final`.
- `sims-antics fmt --check open-pack`: exit `0`.
- `sims-antics lint --deny-warnings open-pack`: `0` warnings (exit `0`).
- `sims-antics lint --fix --dry-run open-pack`: `0` files modified, `0` fixes applied (exit `0`).
- `sims-antics verify open-pack`: `20 objects, 114 BHAVs, 28 lock invariants proven, 0 violations`.
- `sims-antics test open-pack`: **156 / 156** passed.
- Workspace gates: `cargo fmt --all -- --check`, `cargo check -p sims-antics --no-default-features`,
  `cargo test --release -p sims-antics --bin sims-antics --no-default-features` (7/7),
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --release --workspace`
  (5,299 passed, 0 failed across 42 test suites including 13/13 in `v2_16_structured_autofix`),
  `python3 scripts/check_repository.py --history HEAD` (0 violations), and `0` `$TMPDIR`
  `sims-antics` leaks.

## 4. Independent Cross-Model Review Summary

Two independent read-only adversarial review rounds were conducted against the release binary
(Round 1 initially invoked `gpt-6.2-sol`, which tripped a provider content filter after noting the
`0600 -> 0644` mode reset and hard-link deduplication issues; fresh `claude-opus-5-5` with
`effort: high` completed both Round 1 and Round 2):

- **Round 1 (`6abe392b0..44e21004f`) — Changes requested (1 P1, 3 P2, 5 P3).** All P1/P2 findings
  and key P3s were fixed with regression tests in `4be4b7965`:
  1. **P1 (`v2/lint.rs`):** `fix_v2_inputs` previously verified candidate fixes only for
     compilation (`Compiles`), allowing two layout-pinning `raw { }` blocks in one tree to be
     rewritten jointly without `keep_layout` and silently alter compiled IFF bytes. Fixed by
     splitting `fix_v2_inputs` into Phase A (`FixVerifyMode::SameBytes` with exact IFF byte
     comparison and bisection rollback, enabling Pass 2 to discover `keep_layout` automatically)
     and Phase B (`FixVerifyMode::Compiles` for `negated_comparison` and `redundant_bool_return`).
  2. **P2 (`bin/sims-antics.rs`):** `write_contained_file_verified` reset existing file permissions
     (e.g., `0600` -> `0644`). Fixed by creating replacement temp files at `0o600` on Unix and
     restoring original `Permissions` before atomic rename.
  3. **P2 (`bin/sims-antics.rs`):** `cmd_lint --fix` deduplicated paths by inode (collapsing
     distinct hard-linked paths and silently skipping one) and allowed atomic rename to unlink
     hard links. Fixed by deduplicating by canonical path, refusing `nlink > 1` on Unix in
     preflight, checking `(FileIdentity, len, mtime)` before writing any file, and removing silent
     display-name skipping.
  4. **P2 (`bin/sims-antics.rs`):** `lint --fix --dry-run` previously exited `0` when edits were
     needed and reported post-fix diagnostics instead of on-disk diagnostics. Fixed to report
     on-disk diagnostics (with `"fix"` payloads under `--json`) and exit `1` when any file would
     be modified.
  5. **P3 (`v2/lint.rs`, `v2/decompile.rs`, `bin/sims-antics.rs`):** Fixed `fixes_skipped`
     cross-pass overcounting, capped `COLLAPSIBLE_ELSE_IF` in `Model::polish` to `build_budget =
     1`, and updated `--help` usage text.
- **Round 2 (`6abe392b0..4be4b7965`) — Approve (0 P0, 0 P1, 0 P2; 8 P3 residuals + 1 design note):**
  Verified all five Round 1 fix groups against the release binary. Documented P3 residuals:
  1. Single-file `SameBytes` validation does not recompile downstream object files that import a
     modified `pub template` library file (safe today because only syntactic rules fire inside
     templates).
  2. Narrow TOCTOU window between preflight and `rename` for concurrent edits or newly added hard
     links under `#![forbid(unsafe_code)]` (matching PR #620).
  3. Multi-file `--fix` preflights all targets before writing, but does not roll back earlier
     renames if a later rename fails mid-loop.
  4. `--fix --dry-run` skips write preflight (so it may report "would fix" on a hard-linked file
     that real `--fix` refuses).
  5. `fixes_skipped` does not count Phase B fixes when `MAX_FIX_PASSES` expires while Phase A is
     still changing, nor plans skipped by the oscillation `seen` guard.
  6. Non-mode metadata (macOS xattrs/ACLs/owner) is not copied across atomic rename, and read-only
     `0444` files can still be atomically replaced by owner when the parent directory is writable.
  7. Two distinct files whose sanitized display names collide (e.g., literal `\x01` vs control byte
     `0x01`) are rejected cleanly with `"duplicate lint input name"`.
  8. Public `apply_verified_fixes` validates compilation (`Compiles`); byte-exact enforcement is
     internal to `fix_v2_inputs` Phase A.
  9. *Design note:* Phase B (`negated_comparison`, `redundant_bool_return`) intentionally changes
     compiled node bytes while preserving semantics; a future `--byte-exact` flag could disable
     Phase B for mirror-exact lifted packs.

## 5. Reopening Criteria

- Reopen `fix_must_preserve_bytes` whenever a new `MachineApplicable` lint rule is added to
  `v2/lint.rs` (default is Phase A `SameBytes`; opt into Phase B only for proven semantic-only
  rewrites that intentionally alter compiled BHAV nodes).
- Reopen `fix_v2_inputs` if cross-file `pub template` edits ever gain byte-sensitive rewrites that
  require validating downstream dependent objects.
- Reopen `cmd_lint --fix` if a `--byte-exact` flag is requested to skip Phase B rewrites on
  mirror-exact lifted files, or if Rust `std::fs` stabilizes safe directory-handle-relative
  (`openat`/`renameat`) file operations.
