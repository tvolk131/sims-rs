# `sims-antics`: `.antics` v3.3 Wave 5C-4: Measured MIR Pass Speedups, One Statement Splitter

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **Per-object enum table** (§2.1): `v2/lower/{env, mod}.rs`.
  - **Liveness on demand** (§2.2): `v2/mir/liveness.rs`, `v2/opt.rs`.
  - **Copy-on-write speculation tables** (§2.3): `v2/lower/**` (the snapshot sites).
  - **One statement splitter** (§2.4): `v2/mir/{text, entry_save}.rs`, `v2/lower/raw.rs`,
    `v2/lower/stmt/dispatch.rs`.
- **Builds on:** [Wave 5C-2](20261207-antics-v3-1-wave5c2-typed-builders.md). Its §6 lists
  the `.air` text machinery this wave was asked to retire.
- **Policy:** as in 5C-2. The invariant is the compiled output: the IFF, WAV and PACK bytes
  of all 2,382 v93-6g files (`beh`, `strict`) and of open-pack. Measure first, and drop any
  change that does not pay for itself in speed or lines.

## 1. Problem

The brief named three targets from 5C-2 §6: type `classify` / `idents` / `plain_store`,
retire `layout_free_raw_lines`, and bypass any other `.air` re-reading on the hot path. The
goal was fewer production lines and a faster compile, with identical bytes.

A profile of main (`ba0faf1d8`, samply, compile-only dump of the corpus) showed different hot
spots from the ones the brief named:

| Self + callees, % of samples | main |
|---|---|
| `ObjectEnv::check_definite_init` (rebuilt the enum table for every tree) | 7.97 |
| `Liveness` (3 runs per tree, each also building interference edges and `live_out`) | 7.87 |
| `TextFacts` memo (first read of each distinct spelling) | 3.66 |
| `idents` (all callers) | 2.41 |
| `classify` (all callers) | 1.08 |
| dialog-string / inherit-call table clones (speculative lowering snapshots) | ≈ 2.2 |

Typing `classify` and `idents` would win at most their ~3.5% (§3). The table rebuilds and
the repeated liveness work cost more, and remove with fewer lines.

## 2. Decision

### 2.1 The enum table is built once per object

`check_definite_init` built a `BTreeMap` of every visible enum, per tree. The table depends
only on the tree's owner module and on whether locals are allowed. `ObjectEnv` now keeps
`enum_tables: RefCell<BTreeMap<(String, bool), Rc<EnumTable>>>`, filled on first use.
`check_definite_init` went from 7.97% to 2.93% of samples.

### 2.2 Liveness builds what its caller reads

`opt.rs` runs liveness three times per tree:

- dead-store removal reads `dead_defs`;
- forward copies read `live_out`;
- coalescing reads the interference `edges`.

Each run built all three. `Liveness::edges` and `Liveness::live_out` are now `Option`s,
`Some` only for the pass that reads them. The transfer functions also move sets instead of
cloning them where the old set is dead (`live_in = out` at an instruction, the `if` merge).
`Liveness` went from 7.87% to 5.39%.

### 2.3 Speculation snapshots share their tables

Speculative lowering (`try_lower_short_circuit_if`, `check_discarded`, the constant-branch
`EnvFacts`, discarded `let`s, inline trials) snapshots `ObjectEnv::dialog_strings` and
`ObjectEnv::inherit_calls` by value and restores them on failure. Both are now
`RefCell<Rc<..>>`: a snapshot is a reference-count bump, and the 4 mutation sites call
`Rc::make_mut`. A table is copied at the first mutation call after a snapshot, which may
be an `intern` that then finds its string already there. That copy is the one the snapshot
made before, so no path copies more than it did.
The incremental (lift) path converts at its boundaries (`Rc::unwrap_or_clone`), so
`TreeEmitFacts` and `CapturedObject` keep owned tables.

### 2.4 One statement splitter

Two functions split `.air` text into one statement per line:

- `layout_free_raw_lines` (`lower/raw.rs`) for layout-free raw blocks, read back as MIR
  events;
- `one_statement_per_line` (`mir/text.rs`) for `entry_save`'s flow analysis.

They differed in small ways. The first joined a statement split across lines and collapsed
its whitespace, but did not skip strings. The second skipped strings, split at line ends
and wrote `head {` with one space. `statement_lines(code, per_line)` (`mir/text.rs`)
replaces both. Both modes keep `{`, `}`, `;` and `//` inside strings as text, and rejoin
`} else`.

- `per_line: false` (layout-free raw blocks) joins across lines and collapses whitespace,
  as `layout_free_raw_lines` did. Those blocks have no strings, so their lines are
  unchanged.
- `per_line: true` (`entry_save`) keeps line ends and spacing and writes `head {`, as
  `one_statement_per_line` did. The entry-save analysis depends on both (§7).

## 3. Measured and dropped

| Idea | Measured | Verdict |
|---|---|---|
| Type `classify` / `idents` / `plain_store` (5C-2 §6) | `idents` 2.41% + `classify` 1.08% of samples is the upper bound. `Text` atoms, raw regions and the 5C-2 spelling memo still need the text versions, so a typed twin adds code. | **Dropped**: more lines for ≤ 3.5% |
| Drop the process-wide `TextFacts` memo (facts per atom only) | about 13% slower: equal spellings recur across trees and objects | **Dropped** |
| Hash-keyed `TextMemo` (`u64` buckets instead of `Box<str>` keys) | −0.6% instructions, cycles inside noise, +16 lines | **Dropped** |
| Share `ObjectDecl` in the loader instead of cloning it 2–3 times | ≈ 1–2% (clone + drop) | **Not done**: changes the public `ResolvedModule` / `ModuleScope` types that lint, verify and lift read |
| File reads (`read` 5% of samples) | the corpus itself: 72 MB of source | not compile work |

## 4. Verification

### 4.1 Byte-exact parity

The before build (`ba0faf1d8`, main after #917) and the after build were both dumped
(FNV hashes of every output). The dump covers the 2,382 v93-6g files and the open-pack
objects plus its PACK. The two dumps (30,793 binary lines) are identical after each step:

| Output | Same | Different |
|---|---|---|
| IFF (incl. identical errors) | 2,409 | **0** |
| WAV | all | **0** |
| open-pack PACK hashes | 81 | **0** |
| `.air` text (not required) | all | **0** |

### 4.2 Speed (release, `--jobs 4`, +1.99.0)

Other sessions kept the load average at 100–270 during every run, so wall and CPU times
move by more than the differences. Retired instructions (`/usr/bin/time -l`) do not depend
on load, and are the figure to read.

Compile-only dump of 2,382 v93-6g files + open-pack, interleaved runs:

| Build | Instructions (G) | Change |
|---|---|---|
| main `ba0faf1d8` | 222.1 | |
| + enum table (§2.1) + liveness on demand (§2.2) | 199.5 | −10.2% |
| + one splitter (§2.4) | 199.5 | 0 |
| + copy-on-write tables (§2.3) | 194.6 | −2.5% |
| + review fix (§7) | 194.4 | 0 |
| **after** | **194.4** | **−12.5%** |

Best of 3 interleaved base/after runs (lowest value of each column):

| Run | Measure | main | After | Change |
|---|---|---|---|---|
| Compile-only dump (2,382 files + open-pack) | wall s | 5.71 | 4.71 | **−17.5%** |
| | CPU s (user+sys) | 20.32 | 17.02 | **−16.2%** |
| | cycles (G) | 76.0 | 64.7 | −14.8% |
| | instructions (G) | 222.0 | 194.5 | **−12.4%** |
| `check-corpus --jobs 4` beh (1,191 files) | wall s | 54.92 | 58.37 | +6.3% (noise) |
| | CPU s | 190.77 | 180.96 | −5.1% |
| | instructions (G) | 1,806.6 | 1,586.2 | **−12.2%** |
| `check-corpus --jobs 4` strict (1,191 files) | wall s | 40.52 | 29.92 | −26.2% |
| | CPU s | 141.80 | 111.97 | −21.0% |
| | instructions (G) | 1,278.3 | 1,146.6 | **−10.3%** |

`check-corpus` also formats, lints and checks, so its share of compile work is smaller.
Warnings are unchanged: 6,991 in 774 files (beh), 8,399 in 889 files (strict), 0 failures.

### 4.3 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- Workspace `cargo clippy --all-targets -- -D warnings` passes.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` passes for `sims-antics`, for
  `sims-antics --document-private-items`, and for the four antics crates together.
- The tests of `sims-antics`, `sims-antics-lint`, `sims-antics-verify` and
  `sims-antics-lift` pass: 2,955 passed, 0 failed. Three tests are new: `statement_lines_split_join_and_keep_strings`
  and `statement_lines_per_line_keeps_line_ends` (`mir/tests.rs`), and
  `entry_save_reads_raw_lines_as_written` (`opt.rs`).
- `sims-antics test open-pack`: 604 passed. `sims-antics verify open-pack`: 99 lock
  invariants proven, 0 violations.
- `check_repository.py --history HEAD`: 0 violations.

### 4.4 Lines of code

Production code of `crates/sims-antics/src` (excluding `tests.rs`, `tests/` and trailing
`#[cfg(test)]` modules):

| | main `ba0faf1d8` | after | Change |
|---|---|---|---|
| `crates/sims-antics/src` | 103,410 | 103,405 | **−5** |
| of which `v2/` | 76,899 | 76,894 | −5 |

Most of the saving is the splitter merge: `layout_free_raw_lines` goes (−46). The enum
table, liveness gating and shared tables add the rest back. Tests add 78 lines (3 new
tests).

## 5. Consequences

- `ObjectEnv` caches derived tables per object. A table that depends on more than
  `(owner module, allow_local)` must not go into `enum_tables`.
- A new `Liveness` reader asks for the facts it reads. With `edges: None`, `interferes`
  reports no interference, so coalescing must keep `Some`.
- A new mutation of `dialog_strings` or `inherit_calls` goes through `Rc::make_mut`.
  Writing through a shared `Rc` would not compile.
- Raw-block and entry-save text go through `statement_lines` only. The two modes are not
  interchangeable: entry-save analysis must keep line ends.

What would reopen this: a compiled byte that depends on how a raw block's statements were
split, or a profile where `classify` / `idents` dominate.

## 6. Remaining legacy `.air` frontend

Unchanged from 5C-2 §6, except that `layout_free_raw_lines` is gone. Typing `classify`,
`idents` and `plain_store` only pays off together with a typed primitive table for raw and
padded calls, so `Text` atoms and their text fallbacks can go too.

## 7. Review

One review by GPT-6.2 Sol (Codex, effort high) of the branch against `ba0faf1d8`. It found
no issue in the liveness changes, the enum-table key or the `Rc` snapshots. It found two
problems in the first version of §2.4, which used the joined layout-free splitting for
`entry_save` too. Both are fixed:

1. **P1: a joined line could hide a raw `local` or label.** In a Sim tree, a raw `# note`
   line followed by `local x;` was joined into one statement, so the `local` prefix scan
   missed the declaration. A `@mark:` label followed by `let x;` did the same through the
   MIR parser. The entry save was dropped, and the read of `x` moved from frame word 1 to
   word 0, where an earlier frame's value may sit.
2. **P2: two more inputs changed bytes.** An unspaced `if c{ .. } else{ .. }` no longer got
   the space the MIR header reader needs, so the save stayed. A `let x =` split over two
   lines was read as a written local, so the save went. Each changed one node and one local.

The fix is the `per_line` mode, which reproduces `one_statement_per_line` exactly. Two
regression tests cover it:

- `entry_save_reads_raw_lines_as_written` (`opt.rs`) checks all four bodies. It fails with
  the joined mode.
- `statement_lines_per_line_keeps_line_ends` (`mir/tests.rs`) pins both modes' lines.

Dump parity (§4.1) and the gates (§4.3) were re-run after the fix. The review also asked
for the −2.5% step figure and for the copy-on-write wording in §2.3, both now fixed.
