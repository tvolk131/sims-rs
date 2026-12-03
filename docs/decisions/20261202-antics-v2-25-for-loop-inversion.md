# `sims-antics`: Bottom-Tested Literal `for` Ranges (Loop Inversion)

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Compiler: `lower_range_for` (`crates/sims-antics/src/v2/lower/stmt/loops.rs`) lowers a
    `for` over a literal range that runs at least once bottom-tested. The step is the new
    `ContinueStep::Bottom` (`src/v2/lower/mod.rs`, emitted by `emit_continue_step` in
    `src/v2/lower/scope.rs`). A `#[temp(N)] for` counter now indexes temp-indexed scopes by
    its own temp (`Binding::Operand::temp_counter`, `TreeLowerer::temp_word_index` in
    `src/v2/lower/tree.rs`).
  - Gated lint `manual_range_loop` and its byte-trialled autofix: the new
    `src/v2/lint/range_loop.rs`, registered in `src/v2/lint.rs`, run once per tree body from
    `lint/walk.rs`, with the lift's mode `LintMode::RangeLoops` in `lint/entry.rs`.
    `runs_a_quiet_node` (`lint/fields.rs`, used by `negated_comparison`) counts a literal
    `#[temp(N)] for`'s first store.
  - Lifter passes:
    - `range_loops`, byte-checked, in `src/v2/decompile/polish.rs`;
    - `range_loops_behavioral`, behavioral only, in `src/v2/decompile/idioms.rs`;
    - `final_else_ifs`, in `polish.rs`.

    All three run from `decompile/ladder.rs`. Their budgets, `POLISH_RANGE_LOOP_BUILDS` and
    `POLISH_ELSE_IF_BUILDS`, live in `decompile/spelling.rs`.
  - Carried from the closed #724:
    - The saved-`self` bookkeeping. `random(&mut x, n)`, `x = random(n)?;`,
      `inc_lt(&mut x, n)` and `dec_gt(&mut x, n)` forget that `x` holds `self`
      (`lower/builtins.rs`, `lower/tree.rs`).
    - Whole-name matching in the emitted-code check `air_writes_cell` / `counter_only_read`
      (`lower/stmt.rs`).
  - Tests:
    - `crates/sims-antics/tests/integration/v2_25_for_loop_inversion.rs` (lint, lift,
      saved `self`);
    - `tests/integration/v2_compiler/for_inversion.rs` (live VM runs);
    - three existing tests whose expected `.air` held the head-tested text.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:** [`20261202-antics-v2-24-value-random.md`](20261202-antics-v2-24-value-random.md)
  (v2.24, #709).
- **Replaces:** the closed #724 proposal of a second loop form `for i in K..N do { .. }` that
  counted in an outer, already-declared variable. It was rejected because it is not Rust:
  `.antics` keeps one `for`, with Rust's meaning.
- **Not touched:** the `for` syntax and parser, `for _ in 0..n` (the head-tested repeat that
  replaced `repeat N`, byte for byte), non-literal ranges, `for` over objects, the verifier,
  every other crate, `open-pack/` and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

`for i in K..N { body }` is one syntax with one meaning: `i` is a fresh, read-only binding
scoped to the loop, and `continue` goes on to the next value. How it compiles depends only on
what the compiler can prove about the range.

A **literal** range that **runs at least once** counts bottom-tested. It must be one whose
head-tested one-node form fits `i16`. It must not be `cancel_on_abort`, sit in a tree whose
layout is kept, or hold a `raw { }` block that continues it or branches to a node by number. The counter starts at the first value, the body runs, and
one `inc_lt` / `dec_gt` node then steps the counter and tests it, leaving the loop on its
false exit:

| Range | Counter starts at | Step and test, last |
| --- | --- | --- |
| `K..N` (K < N) | `K` | `inc_lt N` |
| `K..=N` (K ≤ N, N < 32767) | `K` | `inc_lt N + 1` |
| `(K..N).rev()` (K < N, K > -32768) | `N - 1` | `dec_gt K - 1` |
| `(K..=N).rev()` (K ≤ N, K > -32768, N < 32767) | `N` | `dec_gt K - 1` |

The forms differ in where the test sits. The head-tested form (`i = K - 1; while i inc_lt N`)
tests before the first pass. The inverted form tests after the last, which SimAntics loops
in the game's own trees do. Both run the body for `K, K + 1, .., N - 1`. Both leave the
loop through the same false `inc_lt` / `dec_gt`, with the counter on the same value (the
bound), so nothing after the loop can tell them apart: not the exit node's result, and not
a `#[temp(N)]` counter's temp, which a later read or a called tree may see.

Every other range keeps the form it had:

- **A non-literal bound** keeps the one-node head-tested form, or the guarded form where the
  bound must be snapshotted.
- **An empty literal range** (`3..3`) keeps its old form and still runs zero times.
- **A range whose one-node form would leave `i16`** keeps the edge-safe guarded form
  `if lo <= hi { i = lo; loop { body; if i == last break; i += 1 } }`. Examples are
  `32760..=32767`, where `N + 1` overflows, `(-32768..K).rev()`, where `K - 1` underflows,
  and `(K..=32767).rev()`, whose head-tested form starts at `32768`. That last one could
  count bottom-tested (`dec_gt K - 1` fits), but it would end with the counter on `K - 1`
  and a false result where the guarded form ends on `K` and a true one, which a
  `#[temp(N)]` counter's later reader would see.
- **`cancel_on_abort`** keeps its form: the cancel test runs first in every pass.
- **A body with a `raw { }` block that continues the loop** keeps the head-tested form. Raw
  code's `continue` jumps to the loop's test, and the bottom-tested loop has no step there.
- **A body with a `raw { }` block that branches to a node by number** (`-> true: 4`), at
  any depth, event closures included, and
  any loop in a tree whose layout is kept (`#[bhav(keep_layout)]`, or an earlier raw block
  that keeps it), keeps the head-tested form. Inversion moves the step from the loop's second
  node to its last, which would retarget such a branch.

`#[temp(N)] for` inverts the same way. The step names the temp by scope, as `scope(8, N)`:
the same operand as `temp[N]`, in a spelling the emitted-code check does not count as a write
of the counter.

## 2. Rust semantics kept

- **`continue`.** `ContinueStep::Bottom` emits the step-and-test before jumping back. It
  runs after the body's own `defer`s, because `continue` first runs the cleanup of every
  scope it leaves, as before. A `continue` on the last value leaves through the test.
  `continue 'outer` from an inner loop runs the inner loop's cleanups, then the outer loop's
  `defer`s and step, and leaves through `break 'outer` when the outer range is done.
- **`defer`.** A `defer` at the top of the body belongs to the body's scope. That scope's
  cleanup is emitted before the step, at the bottom of the body and at every `continue`.
  So a `defer` runs once per pass, on that pass's value. This is the shape #724 had to
  refuse, and here it needs no rule.
- **The binding is read-only.** Writes are refused as they always were: an assignment,
  `&mut`, or a write of `temp[N]` in a `#[temp(N)]` loop. For `#[temp]`, the check of the
  emitted body (`check_temp_counter_untouched`) also still runs.
- **`last_result` and `ForEach`.** Only range `for` changes. Object iteration (`ForEach`) is
  untouched. The body's handling of `next_ignores_last_result` is the same as in the guarded
  form, which already ran its body before any test.

`tests/integration/v2_compiler/for_inversion.rs` checks each of these in a live `sims-vm`
run:

- all four range shapes;
- `continue`, `defer` with `continue`, labelled `continue` and `break`;
- `#[temp(2)]`;
- both `i16` edges, an empty range and a one-pass range;
- the loops that keep the head-tested form: a raw `continue`, and a numbered raw branch in
  the body or in an event closure (also under `let _ =`).

## 3. Temp-indexed scopes take a `#[temp]` counter

`obj.sprite_flags[i]` (scope 27) reads its index from a temp named by number. Before, an index
that was not literally `temp[k]` was copied into `temp[0]` first. That made
`#[temp(0)] for i in .. { stack_obj.sprite_flags[i] = 1; }` a write of its own counter (an
error), and made `#[temp(k)]` pay an extra node.

A `#[temp(k)] for` binding is now `temp[k]` to `temp_word_index`, which the sprite-flag cell
(scope 27) and the person cells (scopes 30 and 31) call. The binding's `Binding::Operand`
carries `temp_counter: true`, in the loop's body and in its second check (the loop is checked
again when its body moves the cursor). A helper argument forwarded as an operand carries
`false`, so no other code changes.

The old copy went through `temp[0]`, the compiler's scratch temp, so a `#[temp(k)]` loop over
a temp-indexed scope (k ≠ 0) no longer leaves its last index in `temp[0]`. That residue was
never part of the source's meaning: the compiler stages through `temp[0]` wherever it needs
to, and a read of it after the loop is a read of a value the source did not write. The lift
needs the direct form, since the game's own loops index by their counter's temp. A borrowed
cell (`&mut actor.person[i]`) does not take
the counter: a later argument may write that temp before the store, so the index must be a
constant there, as before.

## 4. The lint `manual_range_loop` and the lift

The lift writes hand-written bottom-tested loops (`counter = K; loop { body; if
!inc_lt(&mut counter, N) { break; } }`, or `dec_gt`). Where such a loop's counter does nothing
but count, the rule rewrites it as the `for` that now builds the same nodes. Loops whose
counter is used for more stay honest: they remain `i = K; loop { .. }`.

- **A local counter** is rewritten when all of the following hold:
  - every use of it in the tree is one of its loops' starts, body reads or steps;
  - it has exactly one binder in the tree: the first loop's own `let`, or a bare
    `let [mut] i: i16;` (with or without `#[slot]`), which goes;
  - no `raw { }` block or dialog string token names it, and the tree reads no frame word by
    number (`local[k]`, which may be the counter's).

  The loops of one counter are one finding. They all bind the same name, `_i` when no body
  reads it, because the backend gives one source name one frame local, as the shared counter
  had.
- **A `temp[N]` counter** becomes `#[temp(N)] for i in .. { .. }`, and the body's
  `temp[N]` reads read `i`. This happens only when nothing after the loop may read
  `temp[N]` by name before writing it. The check covers:
  - a `defer` registered before the loop, in its list or one around it, which runs after it;
  - the rest of its list and of each enclosing list;
  - an enclosing loop's test and body, which is its next pass, and what follows it when its
    test is not `true`;
  - a `break` or `continue` that may leave for code past a later write (or a labelled one
    in the loop's body), which counts as a read;
  - any `raw { }` block, which counts as a read;
  - an enclosing `defer` or object loop, which counts as live.

  A tree call may still see `temp[N]` holding the end bound, as it did. Temps are shared with
  callees, which the `#[temp]` attribute documents. The binding takes the first of `i`, `j`,
  `k`, `n`, `m` that the body does not use and that no enclosing `#[temp]` loop has bound.
- **Refused shapes:**
  - a body with `continue`, which skips the hand-written step but runs `for`'s;
  - a body whose own `defer` (at its top level) runs after the hand-written step but before
    `for`'s;
  - a counter an event closure in the tree may see: a local the closure names, or a
    `temp[N]` any closure in the tree reads (closure parameters are never chosen as the
    binding);
  - a body that writes the counter;
  - a parameter counter;
  - a non-literal start or bound, or an empty range;
  - a step that is not the last statement;
  - a comment an edit would drop;
  - a file defining `inc_lt` / `dec_gt`.
- **Byte trial.** A finding is reported, and its fix applied, only where the rewritten file
  builds the same bytes (the `verified` trials). Frame placement is the usual reason a local
  fails: a `for` counter is declared where its loop is, after any `let` the original counter
  preceded, so its frame word may move.
- **Behavioral lifts** also offer each rewrite to the existing behavioral pipeline
  (`behavioral_fixes`, as `prefer_std_rng`). Per tree, a rewrite is kept only where the tree
  proves `Equivalent`, every reported verdict is unchanged, and no lint rule that needs no
  build reports more. `Identical` trees take only rewrites that keep them `Identical`.
- **A `let` left alone.** Removing a counter's `let` can leave the `let` declared next to it
  right before its first assignment (`separate_let_init`, which the hand-written loop's
  `let` hid). After writing range loops, in either pass, `range_loops` folds those, also
  byte-checked.
- **`negated_comparison`** still sees the loop's first node. It reports `!(a == b)` only
  where both branches start with a node that cannot fault or call. A `#[temp(N)] for` over a
  literal range that runs at least once starts with the store `temp[N] := K`, as the
  hand-written loop did, so it counts (`runs_a_quiet_node` in `src/v2/lint/fields.rs`), and
  the lift's `allow(negated_comparison)` on such an `if` stays meaningful.

The lift runs `range_loops_behavioral` after `behavioral_zero_temp`. It runs `range_loops`
(byte-checked) and `final_else_ifs` last, after every pass that reads the hand-written loops.
`final_else_ifs` rewrites each `else { if .. }` that later passes leave as `else if ..`
(`collapsible_else_if`), kept where the bytes stay the same.

## 5. Sanity check (before implementing)

Measured on the v51 lifts and the v52 run-E `do` loops, which are exactly v51's crisp
bottom-tested literal loops.

| | Behavioral | Strict |
| --- | --- | --- |
| crisp bottom-tested literal loops | 236 | 178 |
| local counters: dead / read after | 143 / 2 | 84 / 2 |
| temp counters: dead / read after | 88 / 3 | 91 / 1 |
| simulated reach, plain `for`, no new attribute | 190 (80.5%) | 139 (78%) |
| simulated reach with a hypothetical `#[slot(N)] for` | 195 (82.6%) | 158 (88.8%) |

The gap between the two reach rows is frame placement of pinned locals. It is not closed with
a new attribute: those loops stay `loop`s.

## 6. Results: v52-opt2 relift (1,191 objects, `cache/track8/v52-opt2`)

Both passes are compared with the v51 lifts of the same 1,191 objects.

| | Behavioral v51 | Behavioral v52-opt2 | Strict v51 | Strict v52-opt2 |
| --- | --- | --- | --- | --- |
| objects lifted | 1191/1191 | 1191/1191 | 1191/1191 | 1191/1191 |
| identical / equivalent / inconclusive / omitted | 1153 / 6393 / 18659 / 1 | same | 4807 / 2739 / 18659 / 1 | same |
| different | 0 | 0 | 0 | 0 |
| `fmt --check` and `check` | 1191 | 1191 | 1191 | 1191 |
| files gaining `raw { }` | | 0 | | 0 |
| gated lint findings | 893 | 868 | 972 | 969 |
| of which `collapsible_else_if` | 25 | 0 | 3 | 0 |
| `for` over a literal range | 0 | 129 | 0 | 64 |
| `#[temp(N)] for` | 0 | 73 | 0 | 46 |
| `inc_lt` / `dec_gt` calls left | 1921 | 1719 | 1444 | 1334 |
| `lint --fix --dry-run` fixes, by this change's binary | 232 | 24 | 700 | 595 |

Every `for` replaces one hand-written loop: the `inc_lt` / `dec_gt` calls fall by exactly
the `for` count (202 and 110). No gated rule reports more than in v51. The dry-run row runs
the new lint on both sets of files: most fixes it would make to the v51 files, the relift
already made. Most of the hand-written
loops left either read their counter after the loop, keep a pinned frame word the byte trial
protects, or step from a non-literal bound.

The open pack builds 65/65 files SHA-identical to v51, and `check`, `fmt --check`,
`lint --deny-warnings`, `lint --fix --dry-run` (0 fixes), `verify` and `test` (156 passed)
all pass.

## 7. Compatibility

The change alters bytes only for the source this decision targets:

- a `for` over a non-empty literal range that fits the step;
- a `#[temp(k)] for` body that indexes a temp-indexed scope by the binding (k ≠ 0; k = 0 did
  not compile before).

The following do not change:

- the open pack: 65/65 BHAV SHA-identical, since it has no literal-range `for`;
- the v51 lifts, which have no head-tested literal `for`;
- `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12).

The three tests that pinned the head-tested `.air` now pin the inverted text. Their live-run
assertions are unchanged and pass.

## 8. Later

- **Non-literal bounds.** These would need a run-time emptiness guard around the inverted
  loop; that is the guarded form, which is already bottom-tested.
- **Frame placement.** Pinned counters whose `for` local lands in another word: place a
  compiler counter in the lowest free word only where no pin constrains the frame.
- **Temp counters read by a callee after the loop.** A call that reads the end bound is legal
  today. A later rule could flag the hidden data flow.
- **Saved `self` through a numbered alias.** The saved-`self` fact is keyed by the local's
  name, so a write through `local[k]` to the same word (`local[0] = 7;`, and now
  `inc_lt(&mut local[0], 9)`) does not clear it. This predates v2.25: the plain assignment
  behaves the same way on `main`.
