# `sims-antics`: `.antics` v2 Lifter Speed — Incremental Trial Compiles, Single-Process Batch Mode, and Verifier/AST Caching

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - Incremental v2 trial compiler & check-build fast paths:
    `crates/sims-antics/src/v2/lower/incremental.rs`,
    `crates/sims-antics/src/v2/lower/object.rs`,
    `crates/sims-antics/src/v2/lower/env.rs`,
    `crates/sims-antics/src/v2/lower/mod.rs`,
    `crates/sims-antics/src/v2/lexer.rs`,
    `crates/sims-antics/src/v2/parser.rs`,
    `crates/sims-antics/src/v2/lint.rs`,
    `crates/sims-antics/src/v2/mod.rs`,
    `crates/sims-antics/src/lower.rs`,
    `crates/sims-antics/src/compile.rs`,
    `crates/sims-antics/src/art.rs`,
    `crates/sims-antics/src/manifest.rs`
  - Single-process batch lift CLI & single-file install deduplication:
    `crates/sims-antics/src/bin/sims-antics.rs`,
    `crates/sims-antics/src/arity_catalog.rs`
  - Zero-`temp` AST/token cache & projected verifier cache:
    `crates/sims-antics/src/v2/zero_temp.rs`,
    `crates/sims-antics/src/v2/decompile.rs`
- **Track:** Track 8 `.antics` v2 ergonomics & lifter performance.
- **Builds on:**
  [`20261201-antics-zero-temp-phase1.md`](20261201-antics-zero-temp-phase1.md) (#602) and
  [`20261201-antics-zero-temp-phase2.md`](20261201-antics-zero-temp-phase2.md) (#612).

Every source, name, GUID, and string in the tests and this document is synthetic. Benchmark
objects from the 1,191-object validation corpus are identified only by size rank (`rank4`,
`rank15`, `rank50`, `rank200`, `median`, `tiny`).

## 1. Context & Motivation

After Zero-`temp` Phases 1–2 (#602, #612), full-corpus validation of `sims-antics lift --v2`
across 1,191 objects took **22 minutes 42 seconds** (`714.2s` behavioral + `647.7s` strict at 12
workers), with individual large objects taking `89–131s` each. Profiling representative large,
medium, and small objects (`9b55fdb06`) showed four dominant, orthogonal bottlenecks:

1. **Repeated full-file recompiles during trial polish/lint (`~60–80%` of single-object time):**
   Each decompilation runs hundreds of single-tree or few-tree trial edits across `Model::polish`,
   `Model::lint_spellings`, `Model::flag_methods`, `Model::flip_negations`,
   `Model::behavioral_zero_temp`, and `v2/lint.rs` byte trials. Every trial previously re-lexed,
   re-parsed, re-resolved, re-lowered every tree in the object, re-generated procedural isometric
   sprites (`PALT`/`SPR2`/`DGRP`), re-synthesized WAV PCM audio, and re-encoded the entire IFF.
2. **Per-process startup and redundant install/library work in bulk relifts (`~15–25%` of corpus
   time):** Spawning 1,191 separate `sims-antics lift --v2` processes repeated `Install::detect`,
   `Index::build`, `InstallArityCatalog::load`, `Global.iff` + semi-global library parsing and temp
   effect auditing (`LiftV2LibraryInfo`), and FAR directory parsing on every object — and even
   single-file `lift --v2` called `Install::detect` + `Index::build` twice.
3. **Repeated full-file lex/parse/delimiter-indexing across zero-`temp` sub-passes:** Consecutive
   no-op sub-passes in `v2/zero_temp.rs` re-tokenized and re-parsed unchanged `.antics` text.
4. **Over-broad `TreeCheckCache` invalidation:** `Model::check_tree` previously invalidated cached
   verifier proofs whenever unrelated trees in the object changed `LiveContext` or recomputed
   `without_unused_operands`, original callee sets, and merged callee temp effects repeatedly.

**Hard invariant:** **100% SHA-256 bit-for-bit identical `.antics` output** across all 1,191 lifted
objects (both `--behavioral` and strict modes) and all 65 `open-pack/` build artifacts, with zero
verifier weakening and zero new crate dependencies.

## 2. Architecture of the Four Wins

### 2.1 Win 1 — Incremental Per-Tree / Affected-Subset Trial Compilation (`v2/lower/incremental.rs`)

`IncrementalV2Base` captures the converged object-level lowering state from one full compile of a
single template-free `.antics` object:

- **Source slicing (`split_single_object`):** A lexer-parity scanner (`b' ' | b'\t' | b'\r' | b'\n'`
  whitespace, nested `/* */` comments, strings, raw blocks) splits the source into preamble,
  object header, and per-member slices with exact `(start_line, start_col)` coordinates so partial
  reparses (`parse_v2_object_members_at` / `tokenize_at`) report identical error line numbers.
- **Memoized preamble resolution (`preamble_cache`):** Modified `use std::...;` / top-level `extern`
  preambles are resolved once per unique preamble text, ignoring `Span`-only shifts while rejecting
  owner changes, local-`extern` merge conflicts, or any name colliding with `old_scope.objects`.
- **Dirty-set propagation:** Unchanged members are skipped in O(1); edited standalone `#[bhav] fn`
  signatures or object-scoped `extern mod` entries (verified against `member_extern_mod_names` so
  renames fall back) dirty only mentioning standalone trees (falling back if any lifecycle or
  interaction member mentions a changed symbol).
- **Object-wide lowering-flag & dialog-order invariants:**
  - `TreeEmitFacts` records per-tree `saw_global_34`, `saw_layout_staging`, `saw_in_place`,
    `saw_keep_layout`, `saw_text_tree`, `dialog_len_before`, `added_dialog_strings`, and
    `inherit_calls`.
  - Before lowering each dirty tree, `env.dialog_strings` is restored to
    `dialog_strings_final.prefix(dialog_len_before)` so an earlier tree cannot falsely reuse a
    string interned by a later tree; any growth falls back to full compilation.
  - For objects converging with `copy_staging == true`, `object.rs` snapshots `Pass1StagingFacts`
    when pass 1 itself triggered `copy_staging = true`; incremental trials proceed only when
    untouched trees alone still witness that pass-1 trigger, otherwise falling back conservatively.
  - Cross-tree `check_inherit_calls` and `.air` `check_sibling_frames` (filtering cached
    `SiblingCall` entries by `!dirty_id_set.contains(&c.caller) && dirty_id_set.contains(&c.callee)`)
    run over the merged facts before accepting any incremental result.
- **Zero-IFF-encode `bytes_only` fast path & BHAV splicing:** Byte-equality trials (`bytes_only =
  true`) compare only dirty encoded BHAV chunks against `base` without re-encoding the IFF. Full
  incremental trials splice only changed BHAV chunks into `base_chunks` (reusing all non-BHAV
  chunks). Fallback compiles also reuse a thread-local `SPRITE_CHUNK_CACHE` (`BTreeMap`, bounded to
  32 entries) and skip unused WAV PCM synthesis (`compile_expanded_v2_object_for_check`).
- **Unconditional final full-file check:** `finish_finalize_lift` unconditionally runs
  `model.compile_full_unchecked(&text)` and `model.check_all(&recompiled, cache)` before emitting
  `DecompileV2Report`, failing loudly if the final full compile ever errors.

### 2.2 Win 2 — Single-Process Batch Lift CLI & Single-File Install Dedup (`bin/sims-antics.rs`)

Added `sims-antics lift --v2 --batch <manifest.tsv|-> [--out-dir <dir>] [--jobs <N>]` (2-column
`<src>\t<out>` for loose IFFs, 3-column `<src>\t<entry>\t<out>` for FAR members):

- **Shared read-only state across worker threads (`BatchLiftRuntime`):** Loads `InstallArityCatalog`
  once per install root, preloads explicit `--globals`/`--semiglobal` overrides once, caches
  `Arc<LiftV2LibraryInfo>` per `(global_source, semi_source, behavioral)`, and caches parsed FAR
  directories (`CachedFarDir`) validated against `(FileIdentity, file_len, header[..16],
  manifest_off, dir_bytes)` so in-place archive rewrites never hit stale offsets.
- **LPT work scheduling & deterministic reporting:** Preflight estimates payload sizes and dispatches
  largest objects first across `std::thread::scope` workers to eliminate straggler tails, while
  emitting summaries in exact manifest order and releasing `report.source` immediately after write
  to bound RSS.
- **Containment & collision preflight:** Rejects path traversal outside `--out-dir`, symlink
  ancestors (`ensure_real_dir`), parent-directory replacement (`write_contained_file_verified`
  re-verifying `ensure_real_dir` + `out_root` + `parent_id` before temp creation and before atomic
  rename), output-over-input collisions across all manifest rows / overrides / manifest file,
  case-folded duplicate outputs, and destination-filesystem filename aliases (e.g., APFS NFC vs NFD)
  via an `O_CREAT | O_EXCL` preflight probe whose temporary placeholders are removed via `Drop`
  before workers start.
- **Single-file dedup:** Single-file `sims-antics lift --v2` now reuses its resolved
  `InstallArityCatalog` handle instead of calling `Install::detect` + `Index::build` twice.

### 2.3 Win 3 — `ZeroTempCache` (`v2/zero_temp.rs`, `v2/decompile.rs`)

`ZeroTempCache` holds the latest `(V2File, SourceIndex)` (including owned source text, token
stream, line starts, matched delimiter pairs, and word set) across consecutive zero-`temp`
sub-passes, rebuilding only when the source text actually mutates.

### 2.4 Win 4 — Projected `TreeCheckCache` & Precomputed Tree/Beh Metadata (`v2/decompile.rs`)

`TreeCheckCache` keys `Model::check_tree` by `(id, BhavCheckKey, interned obj_ctx_id,
Vec<CalleeCtxKey>, live_out_temps, allow_locals_from_zero)`, projecting `LiveContext` onto only the
callee opcodes (`>= 256`) appearing in `t.original_callees` or the candidate's instructions.
`TreeModel` precomputes `original_without_unused` and `original_callees` once at `Model::build`, and
`RecompiledBehMeta` caches `merged_callee_temp_effects` once per `RecompiledFile`.

## 3. Benchmarks & 1,191/1,191 SHA-256 Parity Proof

Measured on macOS arm64 (`--release`, 12 workers for full corpus; baseline = `origin/main`
`9b55fdb06`, goldens in `cache/track8/v41/relift-final-{beh,strict}`):

### 3.1 Full 1,191-Object Corpus (`--batch --jobs 12`)

| Mode | Baseline (`9b55fdb06`, 12 procs) | After (`f3cbcd908`, `--batch --jobs 12`) | Speedup | SHA-256 Parity vs `9b55fdb06` | Verdicts (`Id / Eq / Inc / Om / Diff`) |
| --- | ---: | ---: | ---: | --- | --- |
| Behavioral (`--behavioral`) | `714.2s` (`11m 54s`) | **`204.47s`** (`3m 24s`) | **3.49×** (`-71.4%`) | **1,191 / 1,191** (`0` mismatches, `0` errors) | `1,153 / 6,393 / 18,659 / 1 / 0` |
| Strict | `647.7s` (`10m 48s`) | **`222.99s`** (`3m 43s`) | **2.90×** (`-65.6%`) | **1,191 / 1,191** (`0` mismatches, `0` errors) | `4,807 / 2,739 / 18,659 / 1 / 0` |
| **Combined (2,382 lifts)** | **`1,361.9s`** (`22m 42s`) | **`427.46s`** (`7m 07s`) | **3.19×** (`-68.6%`) | **2,382 / 2,382** (`0` mismatches) | `0` verdict diffs |

### 3.2 Individual Single-Process Objects (`sims-antics lift --v2`)

| Corpus Size Rank | Output Size | Beh (`9b55fdb06` -> `f3cbcd908`) | Beh Speedup | Strict (`9b55fdb06` -> `f3cbcd908`) | Strict Speedup | SHA-256 |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `rank4` (133 trees) | 313 KB | `89.25s -> 15.54s` | **5.74×** | `68.01s -> 14.31s` | **4.75×** | Match |
| `rank15` (189 trees) | 255 KB | `119.06s -> 11.75s` | **10.13×** | `131.01s -> 20.30s` | **6.45×** | Match |
| `rank50` | 103 KB | `13.62s -> 2.65s` | **5.14×** | `17.70s -> 3.40s` | **5.21×** | Match |
| `rank200` | 44 KB | `3.35s -> 0.76s` | **4.41×** | `5.15s -> 1.10s` | **4.68×** | Match |
| `median` (17 trees) | 14 KB | `1.92s -> 0.36s` | **5.33×** | `2.19s -> 0.36s` | **6.08×** | Match |
| `tiny` (0 trees) | 593 B | `0.06s -> 0.03s` | **2.00×** | `0.05s -> 0.03s` | **1.67×** | Match |

### 3.3 `open-pack/` & Workspace Gates

- `sims-antics build open-pack`: **65 / 65** output files SHA-256 identical to `v41/pack-final`.
- `sims-antics fmt --check open-pack`: exit `0`; `sims-antics lint --deny-warnings open-pack`: `0`
  warnings; `sims-antics verify open-pack`: `20 objects, 114 BHAVs, 28 lock invariants proven, 0
  violations`; `sims-antics test open-pack`: **156 / 156** passed.
- `cargo fmt --all -- --check`, `cargo check -p sims-antics --no-default-features`,
  `cargo test --release -p sims-antics --bin sims-antics --no-default-features` (7/7),
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --release --workspace`, and
  `python3 scripts/check_repository.py --history HEAD` (0 violations): all green.

## 4. Independent Cross-Model Review Summary

Two independent read-only review rounds were conducted by `gpt-6.2-sol` (`reasoningEffort: high`):

- **Round 1 (`9b55fdb06..dca6b6c0f`):** Found 4 P1s, 4 P2s, and 1 P3; confirmed zero issues in
  `ZeroTempCache` and `TreeCheckCache`. All 9 findings were fixed with regression tests in
  `04a4aaa19`:
  1. **P1 (`decompile.rs`):** Unconditionally run the final full-file compile + verify check in
     `finish_finalize_lift` and propagate errors instead of emitting `compiled: true`.
  2. **P1 (`v2/lower/{env,object,incremental}.rs`):** Restore `dialog_strings_final.prefix(dialog_len_before)`
     per dirty tree so early-tree dialog literal edits cannot hit later-tree interned slots.
  3. **P1 (`bin/sims-antics.rs`):** Reject batch outputs colliding with any input file (manifest
     rows, `--globals`, `--semiglobal`, or manifest file) in preflight.
  4. **P1 (`bin/sims-antics.rs`):** Deduplicate batch outputs case-insensitively by
     `(parent_dir_id, file_name.to_lowercase())`.
  5. **P2 (`v2/lower/incremental.rs`):** Track `member_extern_mod_names` (falling back on renames)
     and reject preamble bindings colliding with `old_scope.objects`.
  6. **P2 (`lower.rs`, `v2/lower/incremental.rs`):** Add `SiblingCall::caller` and exclude dirty
     callers when checking cached `base_sibling_calls`.
  7. **P2 (`bin/sims-antics.rs`):** Validate `CachedFarDir` against `(identity, file_len,
     header[..16], manifest_off, dir_bytes)` so in-place FAR rewrites invalidate stale offsets.
  8. **P2 (`bin/sims-antics.rs`):** Add `write_contained_file_verified` re-verifying ancestor
     directories, `out_root`, and `parent_id` immediately before temp creation and atomic rename.
  9. **P3 (`v2/lower/incremental.rs`):** Restrict `Scanner::skip_ws_and_comments` to the exact four
     ASCII whitespace bytes accepted by `v2/lexer.rs`.
- **Round 2 (`9b55fdb06..04a4aaa19`):** Confirmed all Round 1 compiler/cache/collision fixes and
  found 1 P1 and 1 P2:
  1. **P1 (`bin/sims-antics.rs`, fixed in `f3cbcd908`):** Detect destination-filesystem filename
     aliases (such as APFS Unicode NFC vs NFD `Caf\u{00e9}.antics` / `Cafe\u{0301}.antics`) using
     an `O_CREAT | O_EXCL` preflight probe cleaned up via `Drop` before workers run, with a
     dedicated regression test.
  2. **P2 residual (documented):** Because the workspace enforces `#![forbid(unsafe_code)]` and
     `std::fs` does not expose POSIX `openat`/`renameat`/`unlinkat` in safe Rust, a concurrent
     local attacker replacing an ancestor directory in the microsecond window between
     `verify_parent_unchanged()` and `std::fs::rename()` remains a theoretical TOCTOU window
     (matching existing `cmd_build` behavior).

## 5. Reopening Criteria

- Reopen `IncrementalV2Base` whenever a new object-wide lowering convergence flag or cross-tree
  validation pass is added to `v2/lower/object.rs` or `lower.rs`.
- Reopen `TreeCheckCache::make_key` whenever a new field is added to `verify::LiveContext` or
  `verify::LiveOptions` and exercised by `v2/decompile.rs`.
- Reopen `write_contained_file_verified` if Rust `std::fs` stabilizes safe directory-handle-relative
  (`openat`/`renameat`) file operations.
