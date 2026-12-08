# `sims-antics-lint`: `.antics` v3.1 Wave 5C-2B: Lint Walker Unification

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics-lint/` only (`src/` and `tests/integration/`). `sims-antics`,
  `sims-antics-lift` and `sims-antics-verify` are untouched.
- **Builds on:** [Wave 5C-1](20261207-antics-v3-1-wave5c1-typed-atoms.md) (the base is
  `54d144f6b`, after #886).
- **Policy:** a cleanup that does not change behaviour. Every diagnostic, every `--fix` edit
  and every public item the lift uses stay exactly as they were.

## 1. Problem

The linter grew one rule at a time. Each rule carried its own copy of the same small pieces:

- **Bracket matchers:** ten hand-written token scans for "the `}` / `)` closing this one" and
  "the `{` opening this statement's block".
- **Diagnostic builders:** 23 single-file entry points, each building its own one-input
  `LintInput` list.
  - Six rules pushed the same `MaybeIncorrect` behavioral candidate field by field.
  - 21 `emit` calls passed `None, None` for the suggestion and the note.
- **AST predicates:** `walk_expr` + `found` flag loops.
- **Duplicate helpers:**
  - a second copy of `stmt_span`;
  - a `writes_arg` stub that only returned `false`;
  - `block_binds_const` and `unsafe_binds_const`, which differed only in their brace lookup;
  - a local `literal` that was the same function as `range_loop::int_literal`.
- **Repeated work:**
  - `dead_tree` and `void_fn` tokenized (and `void_fn` re-parsed) a source the linter
    already holds.
  - `only_called` scanned every token of the file once for each tree it was asked about.

A profile of `check-corpus` on the ExpansionPack (59 files, samply) puts most of the time in
compiles and byte trials: `trials::verified` 17.5% and `fix_v2_inputs_with` 15.4% inclusive.
The AST walk itself is small (`lint_body` ≈1.4%, `lint_list` ≈0.9%). The lint-only hotspots
were these:

| Function | Share | Cause |
|---|---|---|
| `dead_tree` | 2.8% | re-tokenized the source |
| `always_returns_const` | 2.6% | `only_called` scanned all tokens per tree |
| `void_helper_candidates` | 1.3% | re-parse and re-tokenize |

## 2. Decision

### 2.1 Shared helpers

| Helper | Replaces |
|---|---|
| `syntax::group_close(toks, open, opener, closer)` | 8 copies: `never_loop::closing_brace`, the inline scans in `range_loop`, `cursor_target`, `cursor_handle`, `positional_params` and `if_cleanups`, `body_facts`' `close_of`, `syntax::if_chain_end`'s `group` |
| `syntax::head_brace(toks, at)` | `never_loop::head_brace` and `manual_while`'s inline copy |
| `lib::expr_any(e, pred)` | `walk_expr` + `found` loops (`range_loop`, `temp_args::walk_finds`, `control`) |
| `entry::lint_one` | the one-input `LintInput` boilerplate of the 23 single-file entry points |
| `FileLinter::behavioral_candidate` | the hand-built `MaybeIncorrect` candidates of `if_same_then_else`, `constant_slot_param`, `needless_if`, `short_same_exit_guard`, `prefer_std_rng`, `manual_range_loop` |
| `FileLinter::warn` | `emit(.., None, None)` (21 sites) |
| `FileLinter::binds_const(block)` | `block_binds_const` and `quarantine::unsafe_binds_const` |
| `sims_antics::v2::specialize::stmt_span` | the lint crate's own copy |
| `any_expr` / `for_each_stmt` | the hand-rolled walks in `body_facts::keeps_entry_object`, `symbols::declares` and `slot_params::collect_param_lets` |

**Why the bracket helper is exact.** Every copy starts at its opening token, so the depth
cannot go below zero before the match. That makes `i32`, `usize`, `checked_sub` and
`saturating_sub` behave the same. `group_close` keeps the `Eof` stop, which was the only
remaining difference. The copies that do differ in behaviour are left alone:

- `syntax::block_end` returns `tokens.len()` when the braces are unbalanced.
- `prefer::block_end` looks its start up by byte offset.
- The head scans of `control`, `collapsible`, `if_cleanups` and `same_exit` stop at different
  tokens.

### 2.2 Work done once per file

- `FileLinter::only_called` is a `OnceCell<BTreeSet<&str>>`, filled by one pass over the
  tokens the first time it is asked. Before, each tree rescanned the file.
- `dead_tree` reads `FileLinter::tokens` instead of tokenizing again.
- `void_fn` calls `body_facts::void_helper_candidates_in` with the AST and tokens the linter
  already has. The public `void_helper_candidates(source)` keeps its signature for the lift.

### 2.3 Deleted

- `fields::stmt_span` and `fields::writes_arg`
- `decls`' re-tokenize
- `slot_params::literal`
- `temp_args::walk_finds`
- `quarantine::unsafe_binds_const`
- In the tests:
  - `try_iff` (now `try_compile(..).ok()`);
  - `legacy_object` and `pair_in` (both only wrapped `object`);
  - the twin `rewrite` of `v2_5_lint` / `v2_6_lint`, now `v2_helpers::native_pinned`.

### 2.4 What was looked at and left alone

- **Merging walkers.** A survey of every custom walker found no other merge that is exactly
  equivalent. Most of them track scope or flow, or stop early. These stay as they are:
  - `lint_list`
  - `control`'s exits
  - `mut_bindings` and `slot_params` flow
  - `temp_binding`'s `Rename`
  - `cursor_handle::walk_list`
  - `range_loop`'s `jumps_out` / `find_all`
  - `anim_events`' count
- **A lint memo across `check-corpus`'s lint and fix passes.** Rejected: thread-local state in
  `sims-antics` (`TRIAL_BUDGET`, lift syntax, ambient parameters, overlay lowering) makes a
  cached result unsound.
- **Test slimming.** The tests already share `v2_helpers` (`lint`, `of`, `one`, `none`,
  `fixed`, `rewrites`, ..). The 14 file-local `obj` fixtures build different objects. Every
  rule test, false-positive guard and `--fix` regression is kept; no test was removed, and
  `cargo test` still runs 426 lint tests.

## 3. Results

### 3.1 Lines of code

| | Added | Deleted | Net |
|---|---|---|---|
| `src/` (production) | 342 | 741 | **−399** |
| `tests/` | 41 | 82 | **−41** |
| Total | 383 | 823 | **−440** |

This is far below the −5,000 hoped for. The crate had no large duplicated walker to delete:
the survey in §2.4 found the remaining walkers each do something different. A rewrite that
merged them would have changed behaviour, which this wave's parity bar rules out.

### 3.2 Parity

All of these were run with release builds of base `54d144f6b` and of this branch:

- **`check-corpus --jobs 4` on v78 `strict4` and `beh4`:** the same summary on both.
  - strict4: 8,395 warnings in 889 files.
  - beh4: 7,264 warnings in 793 files.
  - Both: 0 failures and 0 files `lint --fix` would change.
- **Per-file `lint --json` on all 2,382 v78 files:** byte-identical output, every diagnostic
  with its message, help, suggestion, note and fix edits.
- **End-to-end `--fix`:** `lift --v2 --batch` of 119 objects (every tenth line of the v77
  manifest), strict and `--behavioral`. The lift drives every `lint_v2_*` mode and applies
  their fixes. The output trees are byte-identical:
  - strict: 2,150 identical and 167 equivalent trees;
  - behavioral: 216 identical and 2,101 equivalent trees;
  - both: 0 different.

### 3.3 Speed

`check-corpus --jobs 4` with release builds: the best of 3 interleaved runs, in seconds.

| Corpus | Base runs | New runs | Base best | New best | Change |
|---|---|---|---|---|---|
| v78 `strict4` | 31.46, 26.52, 28.50 | 24.98, 35.37, 25.95 | 26.52 | 24.98 | −5.8% |
| v78 `beh4` | 36.92, 38.31, 43.83 | 35.80, 35.77, 43.30 | 36.92 | 35.77 | −3.1% |

All 12 runs print the summary of §3.2. The spread between runs (up to ±20%) is larger than
the change, so the speedup is modest and only indicative. It matches the profile: the lint
work this wave removed (§2.2) was about 5% of a run, and the rest is compiling and byte
trials.

The one-pass `only_called` reads every raw block's words once per file, on the first query.
The old per-tree scan could return early without reading them. Either way the cost grows
linearly with the file. Before, it was paid once per queried tree.

## 4. Follow-ups

None required. The rest of `check-corpus`' time is in `sims-antics` (compiles and byte
trials) and in the lift's fix pass, which belong to other tracks.
