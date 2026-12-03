# `sims-antics`: The Counted `do` Loop `for i in K..N do { .. }`

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Language: the bottom-tested counted loop `['l:] for i in K..N do { body }`, with
    `K..=N`, `(K..N).rev()` and `(K..=N).rev()`. The parser
    (`crates/sims-antics/src/v2/parser/loops.rs`) desugars it into
    `V2Stmt::CountedFor { span, lowered }` (`src/v2/ast.rs`). The compiler checks it in
    `lower_counted_do` (`src/v2/lower/stmt/loops.rs`), then lowers `lowered`. Every AST walker
    (lint, definite initialization, `zero_temp`, specialization, slot parameters, the lifter's
    spelling passes) recurses into `lowered`. `fmt` keeps the `do` form.
  - Gated lint `manual_counted_loop` and its byte-trialled autofix: the new
    `src/v2/lint/counted_loop.rs`, registered in `src/v2/lint.rs` and walked from
    `lint/walk.rs`, with the lift's mode `LintMode::CountedLoops` in `lint/entry.rs`.
    `lint/fields.rs` sees a `do` loop's first node (its `counter = K`), and `lint/control.rs`
    treats a `do` loop as the `loop` it is written as.
  - The emitted-code check shared with `#[temp(N)] for` (`air_writes_cell`,
    `counter_only_read` in `src/v2/lower/stmt.rs`) now matches whole names only, so a local
    `__v_i_1` is not found inside `__v_i_10`.
  - Lifter: two final passes in `src/v2/decompile/polish.rs`, `counted_loops` and
    `final_else_ifs`, run from `decompile/ladder.rs` (budgets `POLISH_COUNTED_LOOP_BUILDS`
    and `POLISH_ELSE_IF_BUILDS` in `decompile/spelling.rs`).
  - Saved-`self` bookkeeping: the statements `random(&mut x, n)`, `x = random(n)?;`,
    `inc_lt(&mut x, n)` and `dec_gt(&mut x, n)` forget that `x` holds `self`
    (`lower/builtins.rs`, `lower/tree.rs`).
  - Tests: `crates/sims-antics/tests/integration/v2_25_counted_loops.rs` (16 tests).
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:** [`20261202-antics-v2-24-value-random.md`](20261202-antics-v2-24-value-random.md)
  (v2.24, #709), §6 and §8.
- **Not touched:** the head-tested `for` (its parsing, lowering and bytes), the verifier,
  every other crate, `open-pack/` and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

| Spelling | Builds |
| --- | --- |
| `for i in K..N do { body }` | `i = K; loop { body; if !inc_lt(&mut i, N) { break; } }` |
| `for i in K..=N do { body }` | `i = K; loop { body; if !inc_lt(&mut i, N + 1) { break; } }` |
| `for i in (K..N).rev() do { body }` | `i = N - 1; loop { body; if !dec_gt(&mut i, K - 1) { break; } }` |
| `for i in (K..=N).rev() do { body }` | `i = N; loop { body; if !dec_gt(&mut i, K - 1) { break; } }` |
| `'l: for i in .. do { .. }` | the same, with the label on the `loop` |

The `do` loop is the hand-written loop byte for byte: one Expression node for the start, the
body, and one `inc_lt` / `dec_gt` node whose false exit leaves the loop. `inc_lt` stores
`i + 1`, then tests it `< N`; `dec_gt` stores `i - 1`, then tests it `> B`. After the loop the
counter holds the bound (`N`, or `K - 1` for `.rev()`), and it stays readable.

`for i in K..N { .. }` (no `do`) is the head-tested loop of earlier versions and is unchanged.
It tests before the first pass and runs `K + 1..N` as its corpus shape does. The `do` keyword
marks the other shape: the body runs before the first test, as SimAntics loops do.

## 2. What a `do` loop accepts

Each refusal is a spanned error.

- **Bounds** are integer literals, the range is non-empty (the body runs once before any
  test), and the step past the last value fits `i16`.
- **The counter** is an `i16` local or parameter declared before the loop, or `temp[N]`
  with `N` in `0..=7`. `_` and a fresh name are refused: the counter is read after the loop,
  so it is the program's own binding.
- **The body never writes the counter**, under its own name or another spelling of the same
  frame word:
  - an assignment or `&mut` to the counter;
  - `temp[N]` written as `temp[N as i16]` or `temp[k]` (an unknown index may be the counter);
  - `local[N]`, or a second local pinned to the counter's `#[slot(N)]`;
  - `param[N]` for a named parameter counter;
  - a nested `#[temp(N)] for` that reuses a temp counter;
  - any `raw { }` block.
- **The code the body emits never writes the counter.** After the loop is lowered, the code
  between its head and its step may only read the counter's cell, and no `raw { }` may be
  lowered on the way. This is the check `#[temp(N)] for` runs on its body, and it catches what
  the source cannot show: an inlined helper that writes `temp[N]` or `local[N]`, a helper
  holding `raw { }`, a builtin that stages its operands in temps, or the counter passed to a
  primitive that may write it.
- **A `defer` at the top of the body** is refused. It belongs to the body's own scope, which
  ends after the step, so it would run on the next value. A `defer` in an `if` runs before
  the step and is fine.
- **A body `let` of the counter's name** is refused, so the counter stays the loop's.
- **`continue`** to the loop is refused: the step is at the bottom, and `continue` would
  skip it. `break` is allowed.
- **The step's builtin** must be the builtin: a fn of the file named `inc_lt` / `dec_gt`
  is refused.
- **No `else`, no `cancel_on_abort`, no `#[temp(N)]`** (the counter is named in the header).

A call into another tree is trusted. It can write a temp counter without the compiler seeing
it, exactly as with the existing `#[temp(N)] for`. A local or parameter counter is the
caller's own frame word, which another tree cannot reach. The bytes are those of the
hand-written loop either way: the checks are about what the source says, not what it builds.

## 3. Lint and lift

- **`manual_counted_loop`** (gated, warn) reports `counter = K; ['l:] loop { ..; if
  !inc_lt(&mut counter, N) { break ['l]; } }` (and `dec_gt`) with literal `K` and `N`, a
  non-empty range and a `break` of this loop. The start may also be the counter's own
  `let [mut] i[: T] = K;`. The fix keeps the declaration (`let [mut] i: T;`; an untyped one
  gets `: i16`) on its own line and writes the `do` loop. Like every gated fix it is
  byte-trialled: a body the compiler refuses is never rewritten. It skips a statement with a
  comment inside, and a file whose fn or binding takes the step's name.
- **The lift** runs `counted_loops` after `random_values`, then `final_else_ifs`. The second
  pass is `collapsible_else_if` once more, byte-trialled, at most two passes. It folds the
  25 behavioral and 3 strict `else { if .. }` that v51 left for the lint (§6).

## 4. Saved `self`

A local that holds `self` lets `self.callee(..)` follow a `stack_obj` move in a tree without
an explicit cursor. An Expression assignment to that local clears the fact. The statement
draw `random(&mut x, n)` and the whole draw `x = random(n)?;` (v2.24 §8) did not, and nor did
`inc_lt` / `dec_gt`, so a later `stack_obj = x; self.callee(..)` compiled as if `x` still held
`self`. Each statement now forgets `x`, and a synthetic test pins the refusal for all four.

## 5. Metrics: v52 compared with v51 (1,191 objects, `--jobs 12`)

Both modes lift 1,191/1,191 objects with 0 failed and 0 counterexamples. The verdicts equal
v51's exactly:

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different |
| --- | ---: | ---: | ---: | ---: | ---: |
| behavioral | 1,153 | 6,393 | 18,659 | 1 | 0 |
| strict | 4,807 | 2,739 | 18,659 | 1 | 0 |

Counts are outside `raw { }`:

| Measure | v52 behavioral | v52 strict | v51 behavioral | v51 strict |
| --- | ---: | ---: | ---: | ---: |
| `do` loops (all) | 236 | 178 | 0 | 0 |
| … `for i in K..N do`, a local or parameter | 92 | 56 | 0 | 0 |
| … `for temp[N] in K..N do` | 91 | 92 | 0 | 0 |
| … `for i in (B..=K).rev() do` | 53 | 30 | 0 | 0 |
| files with a `do` loop | 121 | 95 | 0 | 0 |
| `inc_lt(&mut ..)` / `dec_gt(&mut ..)` sites | 1,685 | 1,266 | 1,921 | 1,444 |
| uninitialized `let x: T;` | 20,333 | 16,362 | 20,326 | 16,362 |
| `direct_temp_access` (advisory) | 32,006 | 26,860 | 32,188 | 27,044 |
| `raw {` blocks (all) | 2,687 | 13,190 | 2,687 | 13,190 |
| gated lints | 868 | 969 | 893 | 972 |
| lint errors | 0 | 0 | 0 | 0 |
| `fmt --check` / `check` | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 |

- **Loops.** The step sites fall by exactly the `do` loop count: 236 behavioral and 178
  strict. v2.24 §6 estimated 228 and 175 with a text-level census, which did not count a
  start that is the counter's own `let`. No lifted loop is labelled, and no `.rev()` loop
  counts in a temp.
- **Lets.** Seven behavioral `let i = K;` starts keep their declaration as `let i: i16;`
  (§3), so uninitialized `let`s rise by 7.
- **Temps.** `direct_temp_access` falls by 182 behavioral and 184 strict. The header names the
  temp once where the loop named it in its start and its step: two fewer per temp loop.
- **Gated lints.** `collapsible_else_if` falls 25 → 0 behavioral and 3 → 0 strict (§6). No rule
  rose, and `manual_counted_loop` reports 0.
- **Raw blocks.** No file has more `raw {` blocks than in v51.
- **`lint --fix --dry-run`.** Each output was measured with its own binary:
  - behavioral: 24 fixes in 17 files (v51: 49 in 38);
  - strict: 599 fixes in 86 files (v51: 602 in 86).

All seven open-pack gates pass with no source change (`lint --fix --dry-run`: 0 fixes). The
build is byte-identical to the v51 binary's in all 65 files. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. No other crate is touched.

## 6. The remaining gated lints

v51 left 893 behavioral and 972 strict gated findings. v52 leaves 868 and 969:

| Rule | v51 beh | v52 beh | v51 strict | v52 strict | Fix | Why the lift leaves it |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| `unused_decl` | 844 | 844 | 698 | 698 | none | all are BCON entries (below) |
| `manual_raw_has_builtin` | 16 | 16 | 264 | 264 | machine | trees the locals pass blamed whole |
| `collapsible_else_if` | 25 | **0** | 3 | **0** | machine | folded by `final_else_ifs` |
| `collapsible_guard_chain` | 6 | 6 | 0 | 0 | machine | not taken jointly with the other spellings |
| `prefer_if_let` | 0 | 0 | 5 | 5 | machine | as above |
| `separate_let_init` | 1 | 1 | 1 | 1 | maybe incorrect | one five-name run; the fold is not byte-proven |
| `collapsible_if_chain` | 1 | 1 | 1 | 1 | none | advisory, no fix |
| `manual_counted_loop` | — | 0 | — | 0 | machine | taken by `counted_loops` |

- **`unused_decl`.** Every finding is "BCON entry `eN` of table T is never read". Behavioral:
  844 in 113 files, of which 470 in table 4096 and 222 in table 4099, then 4101 (56), 4097
  (34), 4100 (31), 4098 (23) and 4102 (8). Strict: 698 in 97 files (436 in 4096, 194 in
  4099). These are the object's numbered tuning tables, which a global or semi-global tree
  can read by index. The file cannot show that read, so neither renaming the entry `_eN` nor
  deleting it is a safe lift-side fix: the table's bytes would survive the rename, but the
  diagnostic would be hidden rather than answered. **v2.26:** have the lint treat a table that
  a shared tree can index as read, or have the lift write the table with an allow and a reason.
- **`manual_raw_has_builtin`.** Every fix is a frame-word store: `local[N] = <cursor or
  attribute word>` or the reverse, sometimes with a `stack_obj` move. The lifter writes
  these itself only in trees that keep the wave 2 and 3 idioms
  (`decompile/rewrites.rs::raw_builtin_spellings`). These blocks sit in trees the locals pass
  blamed whole, so they stay raw by design. The lint's fix is byte-proven. **v2.26:** let the
  lift apply it in blamed trees too.
- **`collapsible_guard_chain` and `prefer_if_let`.** The lint's fix is machine-applicable,
  but the lift keeps a spelling only where the whole file still builds the same bytes with
  it (v2.23 §5 saw these counts fall as more spellings held jointly). The same 6 and 5 sites
  were left in v51. Not investigated further here.
- **`lint --fix --dry-run`** (each output measured with its own binary; the counts include
  findings that appear only after an earlier fix):
  behavioral 24 in 17 files (v51: 49 in 38), strict 599 in 86 files (v51: 602 in 86). The
  difference is the `collapsible_else_if` fixes the lift now takes.

The only fix taken here is `collapsible_else_if`: it is AST-only and byte-trialled, and the
pass is one more run of a rule the lift already uses.

## 7. What would reopen this

- **Non-literal bounds.** A `do` loop over `K..n` needs the snapshot rule for a computed bound
  settled first (the head-tested `for` copies it into a fresh local).
- **Attribute counters.** `self.<state>` and `stack_obj.attr[N]` counters are a different
  frame (the object) and need their own write analysis.
- **Calls that write temps.** A call into another tree is trusted today (§2). An effect
  summary per tree would close it.
- **Branch-sensitive saved `self`.** A draw on a branch that returns still clears the fact
  for the branch that survives. That is the same as an Expression assignment: the facts have
  no join. A conservative join would accept more sources, and changes no bytes.
- **BCON `unused_decl`** (§6).

## 8. Review notes

Two read-only review rounds. Round 1 was `gpt-6.2-sol` (high). Round 2 was
`claude-opus-5-5` (high), after the `gpt-6.2-sol` run stopped on a content filter.

**Round 1.**
- Fixed (P0): a fn of the file named `inc_lt` / `dec_gt` took the desugared step call. It is
  now refused, and the lint checks only the step it matched.
- Fixed (P0): the body could write the counter's frame word under another spelling
  (`temp[0 as i16]`, `temp[k]`, `local[N]` against a `#[slot(N)]` counter, a second name
  pinned to the slot, `param[N]` against a named parameter, a nested `#[temp(N)] for`,
  `raw { }`). Each is refused (§2).
- Fixed (P0): `temp[8]` was accepted as a counter. The parser takes `temp[0]` to `temp[7]`.
- Fixed (P1): a body `let` of the counter's name is now a clear error.
- Declined (P1): a draw on a branch that returns clears the saved-`self` fact for the branch
  that survives. That is the existing rule for an Expression assignment (§7).

**Round 2.**
- Fixed (P1): an inlined helper, a helper's `raw { }`, or a builtin staging its operands in
  temps could write the counter, which the source checks cannot see. The emitted body is now
  checked as `#[temp(N)] for` checks its own (§2).
- Fixed (P1): a `defer` at the top of the body ran after the step. It is refused.
- Fixed (P2): `lint/control.rs` treated the hand-written `loop` as endless but not the `do`
  loop. Both are treated the same now.
- Confirmed: the round-1 fixes, the four range mappings and their `i16` limits, `fmt`
  idempotence, the byte trial of every lint fix, and that the head-tested `for` is
  unchanged.
