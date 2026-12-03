# `sims-antics`: The Whole Draw `place = random(n)?;`

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - Compiler: `place = random(n)?;` and `let [mut] x[: i16] = random(n)?;` lower as the
    statement `random(&mut place, n)?;`. The new
    `crates/sims-antics/src/v2/lower/stmt/random_value.rs` is hooked from
    `lower/stmt/dispatch.rs` (assignments) and `lower/stmt/lets.rs` (`let`). The shared range
    rule `is_plain_random_range` is in `crates/sims-antics/src/v2/ast.rs`.
  - Gated lint `prefer_random_value` and its autofix: the new
    `crates/sims-antics/src/v2/lint/random_value.rs`, registered in `src/v2/lint.rs`, walked
    from `lint/walk.rs`, with the lift's mode `LintMode::RandomValues` in `lint/entry.rs`.
  - `separate_let_init` folds `let x: i16; x = random(n)?;` (`lint/let_init.rs`), and
    definite initialization treats `x = random(n)?;` as the statement (`lint/definite_init.rs`).
  - Lifter: the final pass `random_values` in `src/v2/decompile/polish.rs`, run from
    `decompile/ladder.rs` (budget `POLISH_RANDOM_BUILDS` in `decompile/spelling.rs`).
  - Tests: `crates/sims-antics/tests/integration/v2_24_value_random.rs` (19 tests), and the
    expectations of one lift test in `v2_17_builders_and_mut_out_params.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:** [`20261202-antics-v2-23-ergonomics.md`](20261202-antics-v2-23-ergonomics.md)
  (v2.23, #704), §6.
- **Not touched:** the plain value `random(n)`, the statement form, `for` loops, the verifier,
  every other crate, `open-pack/` and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Decision

| Spelling | Before | Now |
| --- | --- | --- |
| `random(&mut place, n)?;` | the Random Number node into `place` | unchanged |
| `place = random(n)?;` | error (`?` on a value) | **the same node and bytes as the statement** |
| `let x = random(n)?;` / `let x: i16 = random(n)?;` | error | **`let x: i16;` and the statement** |
| `place = random(n);`, `let x = random(n);` | draw into a fresh local, then assign (v2.14) | unchanged |
| `random(n)` inside an expression or `op=` | draw into a fresh local (v2.14) | unchanged |
| `random(n)?` inside an expression or `op=` | error | error, with its own message |

The gated lint `prefer_random_value` writes `random(&mut place, n)?;` as `place = random(n)?;`,
and the lift writes it in both modes. In the behavioral relift 3,700 of 3,710 statement
draws are written as values, and in the strict relift 2,772 of 2,775.

## 2. Why the draw is spelled with `?`

§6 of v2.23 planned `place = random(n);` as the new form. That premise was wrong: since v2.14,
`random(n)` is already a value. It draws into a fresh compiler local and assigns that local,
in any position. Existing sources write it, and the `zero_temp` pass emits 13 of them in the
behavioral relift. Lowering it straight into `place` would change those sources in three
observable ways, which the first review round demonstrated:

- **Bytes and frame.** The fresh local is a frame word. Without it, a `$Local:N` token in a
  dialog or action label reads a different slot or reads past the frame.
- **Assignment rules.** An Expression assignment clamps a motive to its range. The Random
  Number node stores a motive unclamped, so `sim.motive.energy = random(200);` would gain values
  101 to 199.
- **Bookkeeping.** An assignment updates the compiler's saved-`self` facts, and the
  statement does not.

`random(n)?` was a compile error ("`?` in an expression needs a call to an `extern mod` fn or
`#[bhav] fn`"), so giving it a meaning changes no existing source. Every statement draw in
the corpus carries `?`: the false exit returns an error, though the node always takes its true
exit. The `?` form is therefore what the lift needs. It also reads as what it is: one node
that can fault (a zero range) and that writes its place.

## 3. What `random(n)?` accepts

`place = random(n)?;` is accepted only where it is exactly the statement. Each refusal is a
spanned error that names the statement form:

- **The place** must resolve to a direct, exactly `i16` word: a local, a parameter word
  (`param[N]`, a named or temp-pinned parameter), `temp[N]`, or an attribute (`self.<state>`,
  `me.attr[N]`, `stack_obj.attr[N]`). The node stores other cells by its own rules:
  - a motive, unclamped;
  - object data words 2, 3 and 11, which the store checks against the draw;
  - person and skill words, through the person store.

  So `sim.personality.nice = random(10)?;` is refused, and the statement keeps it. Engine
  `bitflags` types and enums are refused too.
- **The range** must be one operand word with no scratch and no cursor switch:
  - an integer literal or its negation, or a constant or enum path;
  - a local or parameter name;
  - `temp[N]`, `param[N]` or `bcon[N]`;
  - a word of `self`, `me` or `stack_obj`, or `me.attr[N]` / `stack_obj.attr[N]`, when no
    local shadows that name;
  - any of these `as i16`.

  A computed range (`self.m + 1`, `-k`, `if c { 3 } else { 5 }`) and a global word are
  refused. A global-34 range turns the draw onto the range cell.
- **`let x = random(n)?;`** declares `x` as `let x: i16;` does, then draws. It is refused when
  `n` names the outer `x` that the binding shadows. A path such as `Range::x` is not that `x`.
- **Compound assignment and nesting.** `self.n += random(3)?` is refused, as is
  `1 + random(3)?`.

Every corpus range passes this rule except `sim.person[N]` (one site). Every corpus place
passes except 12 engine cells: personality, skill, person and data words.

## 4. Lint, `let` fold and lift

- **`prefer_random_value`** (gated, warn) reports the statement `random(&mut place, n)?;` with a
  plain range. Its fix writes `place = random(n)?;`, taking the place and range text from the
  tokens, and accepts `& mut` and a trailing comma. Like every gated fix it is byte-trialled:
  a place the compiler refuses is never rewritten. It skips the statement without `?`, because
  `place = random(n);` is the plain value with its fresh local. It also skips:
  - conditions (`if random(&mut x, n)`);
  - a statement with a comment inside;
  - a file with a user `random`.
- **`separate_let_init`** now counts `let x: i16; x = random(n)?;` (plain range) as a fold with
  the same bytes, for one `let` or a run declared together.
- **Definite initialization** treats `x = random(n)?;` as `random(&mut x, n)?;`. The write
  happens before the `?` can exit, so a `defer` that reads `x` is fine.
- **The lift** runs `random_values` last, after every pass that reads the statement spelling
  (the `std::rng` idioms and the temp passes). It runs two byte-verified passes:
  1. `prefer_random_value`;
  2. `separate_let_init` for `let` runs whose assignments include a draw.

  In the behavioral relift 118 draws fold into their `let`, and in the strict relift 92.

## 5. Metrics: v51 compared with v50 (1,191 objects, `--jobs 12`)

Both modes lift 1,191/1,191 objects with 0 failed and 0 counterexamples. The verdicts equal
v50's exactly:

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different |
| --- | ---: | ---: | ---: | ---: | ---: |
| behavioral | 1,153 | 6,393 | 18,659 | 1 | 0 |
| strict | 4,807 | 2,739 | 18,659 | 1 | 0 |

Counts are outside `raw { }`:

| Measure | v51 behavioral | v51 strict | v50 behavioral | v50 strict |
| --- | ---: | ---: | ---: | ---: |
| `random(&mut ..)` (all) | 342 | 682 | 4,042 | 3,454 |
| … statement `random(&mut ..)?;` | 10 | 3 | 3,710 | 2,775 |
| … in a condition | 332 | 679 | 332 | 679 |
| `place = random(n)?;` | 3,582 | 2,680 | 0 | 0 |
| `let x = random(n)?;` | 118 | 92 | 0 | 0 |
| plain value `random(n)` | 13 | 0 | 13 | 0 |
| uninitialized `let x: T;` | 20,326 | 16,362 | 20,457 | 16,467 |
| `!(a op b)` | 13,813 | 18,428 | 13,813 | 18,428 |
| `raw {` blocks (all) | 2,687 | 13,190 | 2,687 | 13,190 |
| gated lints | 893 | 972 | 893 | 972 |
| lint errors | 0 | 0 | 0 | 0 |
| `fmt --check` / `check` | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 | 1,191 / 1,191 |

- **Draws.** `random(&mut ..)` falls by 3,700 behavioral and 2,772 strict: every statement
  draw except the 13 refused sites in §3 (10 behavioral, 3 strict): 12 engine cells and one
  `sim.person[N]` range. The
  condition forms test the node's exit, not its value, and stay.
- **Lets.** Uninitialized `let`s fall by 131 behavioral and 105 strict. That is more than the
  `let x = random(n)?;` count, because a run declared together folds whole, including its
  non-draw members.
- **Gated lints.** Every gated rule's count is unchanged. A first relift had left 13 `let` runs
  in each mode that `separate_let_init` reported once the draw became an assignment. The lift's
  fold pass now takes whole runs (§4).
- **Raw blocks.** No file has more `raw {` blocks than in v50.
- **`lint --fix --dry-run`.** Each output was measured with its own binary:
  - behavioral: 49 fixes in 38 files (v50: 49 in 38);
  - strict: 602 fixes in 86 files (v50: 602 in 86).
- **`!(a op b)`** is counted by a different pattern than v2.23 §7 used (13,828 / 18,442). It is
  the same pattern for both columns, and the count is unchanged.

All seven open-pack gates pass with no source change. The build is byte-identical to the v50
binary's in all 65 files. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. No other
crate is touched.

## 6. Census: counted loops (v2.25 planning)

All `inc_lt(&mut i, n)` / `dec_gt(&mut i, n)` sites outside `raw`: 1,921 behavioral and 1,444
strict.

| Shape | beh `inc_lt` | beh `dec_gt` | strict `inc_lt` | strict `dec_gt` |
| --- | ---: | ---: | ---: | ---: |
| Head-tested `i = K; while inc_lt(&mut i, N) { .. }`, literal K and N, body never writes `i`, no `break`/`continue` (what `for i in K+1..N` lowers to today) | 11 | 1 | 11 | 1 |
| Other head-tested `while step` | 27 | 19 | 23 | 14 |
| Bottom-tested `i = K; loop { ..; if !step { break; } }`, literal K and N, body never writes `i`, no other exit | 184 | 44 | 154 | 21 |
| Other bottom-tested loops (other init or bound, other exits, body writes `i`) | 216 | 116 | 89 | 94 |
| `if !step { break; }` not the last statement of a `loop`, or in a `while` / `match` arm | 113 | 199 | 72 | 183 |
| Guard `if !step { return ..; }` | 201 | 170 | 187 | 136 |
| Wrap-around counter `if !step { i = K; }` | 105 | 1 | 106 | 1 |
| Other `if` / `else if` bodies | 193 | 199 | 114 | 121 |
| In a compound condition (`&&` / `||`) | 40 | 82 | 39 | 78 |

`step` is `inc_lt` or `dec_gt`. "Literal" means an integer literal.

**Decision: no counted-loop sugar in v2.24.** The only shape `for` expresses today is the
head-tested one: 12 sites per mode. Even those match `for`'s bytes only when the bound is a
literal, because a non-literal bound is snapshotted into a fresh local. The dominant shape is
the bottom-tested loop. It runs its body before the first test, and `for` cannot express that
without a new lowering. Changing `for`'s lowering would change existing sources: open-pack
writes `for _ in 0..n cancel_on_abort` twice.

**v2.25 spec, if pursued.** A new bottom-tested form, for example
`for i in K..N do { body }`, distinct from `for`:

- **Lowering.** `i := K; L: body; if inc_lt(&mut i, N) goto L`, which is the corpus shape
  byte for byte. `dec_gt` covers `(K..N).rev()`.
- **Accepts** only literal `K` and `N` with `K < N` (for `dec_gt`, `K > N`), so the body
  provably runs at least once, as a `for` would. It also requires a body that never writes
  `i`, with `break` allowed and `continue` refused (a bottom-tested `continue` skips the
  step).
- **After the loop**, `i` holds `N` for both steps. It must stay readable, since the corpus
  reads it.
- **Lift reach:** 228 behavioral and 175 strict sites. A gated lint rewrites the
  `loop { ..; if !inc_lt(&mut i, N) { break; } }` shape.
- **Not covered:** the wrap-around counters (106 behavioral, 107 strict) and the guards (371
  behavioral, 323 strict), which are not loops. Non-literal bounds would need the snapshot rule settled first.

## 7. Census: observable `last_result` of `!(a op b)` (behavioral)

A compare node writes the Sim's `last_result` when it branches. Flipping `!(a op b)` to
`a op' b` swaps its exits and changes that value. The flip is unobservable only if the first
node on both exits overwrites `last_result` without reading it and without faulting. Such a
node is a quiet store (an Expression of locals, temps, parameters, attributes, literals and
constants), a quiet compare, or a draw into one with a non-zero literal range.

Several exits expose the value:

- a return or the tree's end: the frame pop reads `last_result` before the return value is
  written;
- a call, which can return into a reader (Run Tree By Name, `end_action`, `forget`, `reset`);
- a yield;
- a node that may fault;
- anything not recognised.

`break` and `continue` are followed to their targets. The census
(`cache/track8/v51/tools/lastres51.py`) is text-level and conservative.

| Trees (by v51 verdict) | Sites | Dead on both exits | One exit exposes | Both expose | In a compound condition |
| --- | ---: | ---: | ---: | ---: | ---: |
| proven (identical / equivalent) | 3,588 | 195 | 902 | 1,389 | 1,102 |
| inconclusive | 10,225 | 548 | 2,830 | 5,011 | 1,836 |
| **all** | **13,813** | **743** | **3,732** | **6,400** | **2,938** |

The largest exposed pairs (inconclusive trees) are:

| Exits | Sites |
| --- | ---: |
| other / other | 3,221 |
| other / return | 1,633 |
| other / store | 1,530 |
| return / store | 681 |

"Other" is mostly calls (idle waits, animation steps, Run Tree By Name, private trees),
engine-cell stores on `stack_obj`, and compares that read a cursor that may fault.

**Reading.** At most 743 sites (5.4%) can be flipped by a `last_result`-dead rule; the rest
expose the value on at least one exit. A frame-word model of `last_result` in the verifier
(v2.23 §8) would prove what the census can only estimate, but the ceiling is about 750
behavioral sites. That is not worth a new flip rule ahead of the verifier work.

## 8. What would reopen this

- **Places.** A store rule shared by the Random Number node and the Expression assignment
  for motives and person words would let `random(n)?` take those cells.
- **Pre-existing statement bookkeeping.** The second review found that an Expression
  assignment to a saved-`self` local clears that fact and the statement draw does not. The
  whole draw mirrors the statement byte for byte, so it inherits this. A fix belongs in the
  statement's lowering.
- **Counted loops.** The bottom-tested form of §6.
- **`last_result`.** A verifier frame word for `last_result` (§7).

## 9. Review notes

Two read-only review rounds (`gpt-6.2-sol`, high).

**Round 1.**
- Fixed (P0): the first draft lowered the plain `place = random(n);` and `let x = random(n);`
  straight into the place. That changed existing sources' bytes, frames and motive clamping
  (§2). Only `random(n)?` is now direct, and tests pin the plain form's bytes and the motive
  case.
- Fixed (P1): a computed range (`if` / `match`) needed scratch words the statement does not.
  The plain-range rule now refuses it.
- Fixed (P1): a `Range::x` path range tripped the shadowing check. Only a bare `x` counts now.
- Fixed (P1): `separate_let_init` marked byte-changing draw folds machine-applicable. It now
  requires `?` and a plain range.
- Fixed (P2): the lint missed `& mut` and a trailing comma.

**Round 2.**
- Fixed (P1): the assignment's saved-`self` bookkeeping ran before the draw. The whole draw now
  dispatches before it, as the statement does. A test pins the bytes.
- Fixed (P1): `-k` (a negated local needs a scratch word) and a range through a local that
  shadows `me` passed the range rule. Negation is now of literals only, and a shadowed
  `self` / `me` / `stack_obj` / `temp` is refused.
- Fixed (P1): definite initialization reported a `defer` read of `x` before `x = random(n)?;`.
- Fixed (P2): the destination type was `i16`-like (it took engine `bitflags`). It is now
  exactly `i16`.
- Declined (P2): the lint skips `random(&mut(a), n)?;` (no space after `mut`), and a file
  with a local named `random`. Neither spelling is written by the formatter or the lift, and
  the cost is a missed fix, never a wrong one.
