# `sims-antics`: `.antics` v3.3 Wave 9D-2: Guard Joins, Proven `x = if` Values, Stale `allow`s Over a Never-Loop; Clamps on Other Places and Tuple Returns Measured and Left

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lift:**
    - `decompile/late_forms.rs`: `guard_joins` (new), `assign_ifs_proven` (new), and the
      `Form` table that runs them. A form with no byte trial runs in behavioral mode only.
    - `decompile/idioms.rs` and `decompile/ladder.rs`: `drop_stale_negation_allows` handles an
      `allow` whose removal shows a `never_loop`. `decompile/raw_animates.rs`:
      `worse_trees_past_negations`, the floors check that fallback uses.
  - **Tests:** `sims-antics-lift`: `decompile/tests/wave9d2_late_forms.rs` (new).
- **Not in scope:** the compiler (`sims-antics`), the lint crate, the verifier,
  `docs/roadmap.md` and open-pack (byte-identical). The corpus moves from `v112-9d1` to
  `v113-9d2`, formatted with Wave 9E-1's layout (#972).
- **Builds on:** Wave 9C-2 (`late_forms`, its byte and floor gates,
  [`20261211-antics-v3-3-wave9c2-minmax-random-match-while.md`](20261211-antics-v3-3-wave9c2-minmax-random-match-while.md)),
  Wave 9B-2 (the in-place `x = if` form), Wave 8D (the `collapsible_duplicate_else` guard),
  and Wave 7F (a behavioral rewrite kept only where its tree is no larger).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `if A { exit } if B { exit }` → `if A \|\| B { exit }` | **Kept** (section 2.1). 64 `beh` and 39 `strict` joins. |
| Proven `.min` / `.max` on other places | **Left** (section 3.1). The value form makes a store the original skips. No proof can hold, and none did. |
| `.clamp(lo, hi)` | **Left** (section 3.2). 3 `beh` pairs and none in `strict`. The compiler does not lower it. |
| Proven `x = if c { a } else { b };` | **Kept** (section 2.2). 786 more `= if` in `beh`. |
| `let x = if ..` from `let mut x: T; if ..` | **Left** (section 3.3). 2 `beh` and 6 `strict` sites, and the existing `let_branch_inits` pass already folds what proves. |
| Tuple returns `-> Option<(A, B)>` | **Measured and left** (section 3.4). No site is worth the form. |
| Strict `stale_lint_allow` | **Fixed** (section 2.3). `strict` warnings 8,391 → 8,387. |

## 2. Kept

Each rewrite is kept only where one of these holds:

- the object builds the same bytes (both modes, `late_bytes`); or
- in behavioral mode, the tree's proof holds (`late_proven`).

Either way, no `fn` item's idiom floors may get worse, and no gated lint rule may report more.

### 2.1 Guards that leave the same way

`guard_joins` finds a run of guards that each leave the same way:

```rust
if a == 1 {
    break;
}
if b == 2 {
    break;
}
```

It writes them as one guard:

```rust
if a == 1 || b == 2 {
    break;
}
```

- **Exits.** `break;`, `continue;` (each with or without a label) and `return v;` qualify. All
  guards in a run must have the same exit text.
- **Guards.** Each guard is an `if` with one exit statement and no `else`. Its test binds
  nothing (`if let`) and has no `?`, block, string or comment. A guard after an `else` or an
  attribute starts no run.
- **`&&` operands.** An operand with a top-level `&&` is put in brackets:
  `(a == 1 && b == 2) || c == 3`. Rust does not need the brackets, but they keep the reading
  order plain.
- **Line width.** A run grows only while the joined line fits 100 columns. Guards that would
  make it wider stay as they are and may start the next run.

The compiler lowers a flat `a || b` guard in place where it can. Otherwise it tests through a
`__cond_N` local of its own: in a 60-join `beh` sample, about 25 took one. A `&&` inside the
`||` lowers through labelled short-circuit blocks. Both give other bytes. So:

- **Strict mode** keeps a join only where the object builds the same bytes. Strict files also
  pin `node_order`, which a join that changes the node count cannot meet.
- **Behavioral mode** also keeps a join where the tree's proof holds and the tree is no
  larger, with no more nodes and no more locals (`Form::no_larger`, as Wave 7F's inline
  accept). A join that only builds through a new local is not worth its extra node.

The existing `collapsible_guard_chain` lint already joins flat guards that build the same
bytes, outside glue and cancel loops. This form finds what that lint left:

- guards testing `&&`;
- `return v;` exits;
- joins whose bytes differ but whose proof holds.

### 2.2 Proven `x = if c { a } else { b };`

Wave 9B-2's `assign_ifs` writes an `if` / `else` chain whose every branch is one assignment
to the same place as `x = if c { a } else { b };`. It keeps the rewrite only where the bytes
stay the same. That covers in-place cells; another place takes the value form, which gives
other bytes.

`assign_ifs_proven` proposes the same sites to the behavioral proof alone (`Form::proof_only`),
with two more limits:

- **One line.** The statement must fit 100 columns. A wider one stays an `if`.
- **Wave 8D's guard.** A chain that is the whole `then` of an `if` with an `else` stays:

  ```rust
  if c {
      if d { x = 0; } else { x = 1; }
  } else {
      x = 1;
  }
  ```

  That pair is `collapsible_duplicate_else`'s to join as `&&`.

The value form may stage the value through a local of its own, so each tree it tries drops its
`locals = N` pin (`unpin_tree_locals`, as `live_ranges` does). Behavioral mode compares no frame
storage. Without this, a tree pinned at its original count refused the build.

The new sites include 18 three-way chains (`if a { 1 } else if b { 2 } else { 3 }`). They also
include 96 yes/no dialogs, written as `x = if Dialog::yes_no(..).button1(..).button2(..).show()
{ 2 } else { 1 };`. Each of these is one call chain on one line, and the statement now says it
stores the answer.

### 2.3 A stale `allow` over a loop that never goes round

Four `strict` warnings came from one file, a family of four trees shaped like this:

```rust
// antics-lint: allow(negated_comparison): ..
while !(x > k0) {
    // antics-lint: allow(negated_comparison): ..
    if x >= k1 && y >= k2 {
        break;
    }
    unsafe { temp[0] = 1; }
    return false;
}
```

The inner `allow` is stale: its test is no negated compare. `drop_stale_negation_allows`
refused to drop it. A directive comment in the loop's body hides the body from `never_loop`,
so dropping the comment shows a `never_loop` finding, and the pass refuses any drop that
raises a count.

Now, where only `never_loop` rose, the pass runs the never-loop rewrite on the result
(`never_loops`, which builds the same bytes). It then keeps the negations that rewrite needs
(`allow_kept_negations`) and drops the `allow`s that went stale again. The pass keeps that
result only if all of these hold:

- the file has fewer findings;
- no rule reports more;
- no tree's idiom floors get worse, except for the `!(..)` count.

Otherwise it returns the text unchanged.

The `!(..)` exception is what the rewrite needs. The loop becomes
`if !(x > k0) && !(x >= k1 && y >= k2) { .. }`: the head's test joins the `if`, and the
`break` test it held is negated. Each such tree goes from one `!(` to two, and loses a loop
that never goes round. The corpus gate counts `if` / `while` lines that test a `!(`, and that
count is the same. In the corpus, that file's eight `allow`s all go, with its four loops.

## 3. Left, with the reasons

### 3.1 `.min` / `.max` on another place

The 303 `beh` and 275 `strict` clamps that stay as `if`s are on a Sim's motive or skill,
another object's word, or the stack object's word. Wave 9C-2 left them to "a behavioral proof".
This wave tried that, and no proof can hold:

- `if x > b { x = b; }` stores to `x` only when the test passes;
- `x = x.min(b);` in the value form stores to `x` on every run.

The checker sees the extra write as a trace event the original lacks, for example "A read vs B
write op5" on the motive's scope. Writing a motive is observable, so this is a real difference,
not a gap in the checker. On a 40-object sample, 0 of the 80 candidates proved. The form was
removed.

`a_clamp_on_another_place_stays` pins that no form proposes it, and the end-to-end test checks
that a behavioral lift leaves the clamp as its `if`.

### 3.2 `.clamp(lo, hi)`

Two clamps on one place in a row, `if x > hi { x = hi; } if x < lo { x = lo; }`, read as
`x.clamp(lo, hi)`. The census finds 3 such pairs in `beh` and none in `strict`. The compiler
does not lower `.clamp` on `i16`; only the capability analysis knows the name. Three sites do
not justify a compiler form, and this wave is limited to the lift and lint crates.

### 3.3 `let x = if ..`

`let mut x: T;` followed by an `if` that assigns `x` on every branch reads as
`let x = if ..;`. The census in `v112-9d1/beh`:

- **2,305** such declarations;
- **588** with an `if` straight after;
- **137** of those whose first arm assigns `x`;
- **2** where the whole `if` / `else` is one assignment per branch, the shape this form needs.
  `strict` has 6.

`let_branch_inits` (Wave 8) already folds these with byte and behavioral trials. Nothing more
was added.

### 3.4 Tuple returns

The compiler supports `#[ret(temp = [a, b])] -> Option<(A, B)>` on a bodied tree, read by
`if let Some((a, b)) = f() { .. }`. A site is worth it only where:

- the helper's every true exit writes the same two or more temps;
- it has a false exit (the `None`);
- its callers read both temps.

The census:

| | `beh` | `strict` |
| --- | --- | --- |
| trees writing two or more temps | 1,732 | — |
| non-interaction `-> bool` helpers whose every true exit writes the same two or more temps | 23 | 44 |
| … with a false exit | 10 | 10 |
| calls to those | 40 | 28 |
| calls whose caller reads both temps within 4 lines | 0 | 4 |

Four call sites in one mode are far below the bar of 10 to 15 clean sites. The experiment
stops at the census, and no lift code was written for it.

## 4. Measured

Full relift of all 1,191 objects, `v112-9d1` → `v113-9d2`:

| | beh | strict |
|---|---|---|
| verdicts | 2,401 identical + 23,805 equivalent = 26,206 proven; 0 inconclusive, 0 omitted, 0 different | 24,278 identical + 1,917 equivalent; 10 inconclusive, 1 omitted, 0 different |
| files changed (before #972's layout) | 289 | 35 |
| per-file idiom floor regressions | 0 / 1,191 | 0 / 1,191 |
| `= if` | 382 → 1,168 | 26 → 26 |
| one-line `if` / `else` assignments | 1,146 → 420 | 998 → 998 |
| `if … \|\| …` | 3,690 → 3,754 | 2,607 → 2,646 |
| adjacent same-exit guard pairs | 1,347 → 1,283 | 1,519 → 1,485 |
| `while` | 9,223 → 9,223 | 13,956 → 13,952 |
| `antics-lint: allow` lines | 0 → 0 | 235 → 227 |
| lines, before #972's layout | 801,779 → 798,387 | 926,600 → 926,460 |
| lines, with #972's layout | 782,909 | 919,977 |
| `check-corpus` warnings | 6,937 → 6,937 | 8,391 → **8,387** |
| `.min(` / `.max(`, `loop {`, `unsafe {`, `raw {`, `#[temp(` | unchanged | unchanged |

The first relift ran on `1929de655`. Wave 9E-1 (#972) then merged, and this branch is
rebased onto it:

- **Formatter check.** Reformatting that relift with the rebased binary changed 867 `beh` and
  788 `strict` files. 1,651 of the 1,655 expand to the same `.air`. The other 4 differ only in
  the names of compiler-generated labels, which carry a source line number.
- **Final relift.** After the review fixes (section 5), the rebased binary relifted all 1,191
  objects again. The output is byte-identical to the reformatted corpus in every file of both
  modes, with the same verdicts. `v113-9d2` is that final relift.

`check-corpus` on `beh`, `strict` and `open-pack/objects` reports 0 failures, 0 unformatted
files, 0 lint errors and 0 files `lint --fix` would change. Open-pack builds byte-identical to
`main`, its 604 specs pass, and verify reports 0 violations.

### Why most guard pairs stay

On a sample object, the guards that stay fell into three groups:

- **Inconclusive proofs.** The join renumbers the tree's locals, and a dialog or action string
  in the tree reads frame locals through `$Local` tokens.
- **Builds refused.** The guards test calls between temp reads, and the joined form reads a
  temp a call may have written (`'word_0' is read where temp[0] may no longer hold it`).
- **Larger trees.** The join builds a larger tree.

## 5. Review

GPT-6.2 Sol reviewed the change. It found no problem with the width arithmetic or with the
build the `no_larger` accept compares across retries. It reported three findings, each fixed
with a test:

- **The stale-`allow` fallback could add a finding or worsen a floor.** A never-loop that is
  an outer `if`'s only statement becomes an `if` that `collapsible_if` reports. The pass only
  compared the total count, which still fell.
  - Fixed: no rule may report more, and no tree's floors may get worse except for the loop's
    negations (section 2.3).
  - Test: `a_never_loop_whose_if_another_rule_reports_keeps_its_allows`.
- **A comment after the outer `}` hid Wave 8D's guard.** In `} // note`, the `else` moves to
  the next line, so `assign_ifs_proven` did not see it. It then folded the inner chain, which
  `collapsible_duplicate_else` should join.
  - Fixed: `whole_then_of_else` reads the line's code without its comment, and an `else` on
    the next line.
  - Test: the commented case in `a_long_if_value_or_a_parents_whole_then_stays`.
- **A comment after `else` let a guard run start in the `else`'s body.**
  `} else // note` / `if a { return false; }` / `if b { return false; }` joined `a || b`
  inside the `else`, which changes meaning. The byte and proof gates refused it, but the
  finder should not propose it.
  - Fixed: `after_else_or_attribute` reads past comments. `guard_joins` and `assign_ifs`
    both use it.
  - Test: the last case of `guards_that_leave_another_way_stay`.

The review also asked for tests of a labelled exit and a `return` value. Both are in
`labelled_exits_and_return_values_join_when_the_same`.

## 6. Verification

- **Full relift:** both modes, with the gates of section 4.
- **Per-file idiom floors:** 0 regressions in either mode against `v112-9d1`.
- **`check-corpus`:** run on `beh`, `strict` and `open-pack/objects`.
- **Open-pack:** byte-identical, its specs pass, and verify reports 0 violations.
- **Toolchain:**
  - `cargo +1.99.0 fmt --check`;
  - workspace clippy with `-D warnings`;
  - docs for the lift and lint crates, with and without private items;
  - the `sims-antics`, lint, lift and verify tests;
  - `check_repository.py --history`.
