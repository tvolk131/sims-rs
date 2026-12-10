# `sims-antics-lint` / `sims-antics-lift`: `.antics` v3.3 Wave 7H-3: Mixed `if` Joins, Live Ranges and Relationship Registers

*Decided 2026-12-10.*

- **Status:** Accepted
- **Builds on:**
  - [Wave 7H-1](20261210-antics-v3-3-wave7h1-mixed-bool-cfg.md): mixed `&&` / `||` / `!` conditions lower as test-node jumps;
  - [Wave 7H-2](20261210-antics-v3-3-wave7h2-invert-common-tail.md): the final common-tail rounds;
  - [Wave 6I](20261209-antics-v3-3-wave6i-let-if-match-init.md): `let_branch_init`, a declaration folded with the `if` / `match` assigning it on every arm.
- **Scope:** `sims-antics-lint` (`collapsible.rs`, `temp_binding.rs`, the lint modes) and `sims-antics-lift` (`live_ranges.rs`, `guards.rs`, `idioms.rs`, `frames.rs`, the ladder).
  - `sims-antics`, `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** as in Wave 7D-2. `lint` reports a rewrite only where it builds the same bytes. Strict keeps a rewrite only where the object builds the same bytes. Behavioral also keeps a candidate whose tree is proven equivalent, where every verdict stands as it did and no gated lint rule reports more.

## 1. Problem

Three shapes were left as the lifter first wrote them:

1. **A guard nested over a `||` test.** `collapsible_if` joined levels whose tests were `&&`s alone, so `if a { if b || c { X } }` stayed nested. Wave 7H-1 made the joined form build the same test-node jumps.
2. **A binding read once.** `#[temp(1)] let mut roll_1 = random(100); if roll_1 > 75 && a { roll_1 = -1; } else { roll_1 = 0; }` names a value only to test it and then overwrites it. The register keeps the draw's word, so only a behavioral proof can drop the binding.
3. **A relationship register.** About 490 `unsafe { }` blocks per mode wrap `try_daily(&mut temp[0])` and its kin (`try_lifetime`, the `_to_me` forms, `Rel::..try_get`), only because the register is named by number.

The base relift of `main` (after #943 and #944) also showed a regression against v102-7h2. `!(a op b)` tests rose from 93 to 577, and `if !(!..)` from 7 to 141, with 59 per-file floor regressions. The cause was `flip_negations` (behavioral), which builds the flips of a round of trees together. Since #943 one tree's flip could fail to build on its own (`declares 0 locals but requires at least 1`). That failure split every chunk of the round in half, and the bisection ran out of rounds before the single-flip trees were retried, so they kept `!(..)`.

## 2. Decision

### 2.1 Guarded mixed joins (`collapsible_if`)

A level whose test is, or holds, a flat `||` group joins with the group parenthesized:

| nest | joined |
|---|---|
| `if a { if b \|\| c { X } }` | `if a && (b \|\| c) { X }` |
| `if a \|\| b { if c { X } }` | `if (a \|\| b) && c { X }` |

A join writes at most one group, among at most five atomic tests (`MAX_MIXED_JOIN_TESTS`). A group never holds a group or a `&&` (`a && (b || (c && d))` is never written), and a negated compound or a test holding a block, `if`, `match` or closure does not join. A deeper level that would go past those limits stays nested inside the joined `if`. Joins of `&&`s alone are unchanged and have no cap.

The lift's early modes (`CommonTailHoists`, `CommonTailCandidates`) propose no mixed join (`FileLinter::mixed_ifs`). Mixed joins wait for the final rounds, as Wave 7H-2's inversions do. `guard_chain_spellings` still refuses a chain whose conditions mix `&&` and `||`, and `nested_if_spellings` refuses an `||`-holding test, so a guard chain is never respelled into a mixed join with more nesting.

`iter_anys` runs again after `final_common_tails` when those rounds changed the text: a join can expose a `manual_any` loop that `check-corpus` would otherwise fix.

### 2.2 Live ranges (`live_ranges.rs`, behavioral only)

`let x = v;` (pinned or not, `mut` or not), where `v` is a draw `random(n)` of a plain range or a place read (`obj.attr[2]`, `self.attr_1`, `y`, never the cursor), and the next statement evaluates `x` first (an `if`'s test, a `match`'s scrutinee, a `let`, assignment or `return` value, leftmost operand first). The right operand of `&&` or `||` is never that first read, since the test may skip it:

- **Read once:** nothing else names `x`. The `let` goes and `v` takes the read's place: `let roll = random(4); if roll == 0 { .. }` becomes `if random(4) == 0 { .. }`.
- **Overwritten:** the statement is an `if` / `match` assigning `x` on every arm. The live range splits: `v` takes the read's place, the `let` becomes `let mut x: T;` (keeping its pin), and Wave 6I folds the `if` into it. The split is proposed only where that fold follows.
- **Reassigned:** the statement is `x = <expr>;`, which becomes the `let`.

Nothing is keyed to a shape: the pass looks only at which statement first reads the binding, and what else names it. It runs up to three rounds, each proposing the rewrites no earlier round tried. A chain (`let a = x; let b = a; if b == 2 ..`) therefore moves one link per round, and a candidate that an earlier rewrite overlapped gets its turn.

Each rewrite changes the tree's code: a draw in value position lowers through a scratch `__rand` local, and the register no longer holds the value. So each candidate is kept only where its tree's behavioral proof holds (with its `locals = N` pin dropped, since the draw needs a local) and the tree takes no more nodes. The pass runs late, after `final_common_tails` and before `let_branch_inits`. A `#[temp(k)]` draw whose register a caller may read after the tree returns is not proven, and stays.

### 2.3 Naming relationship registers (`temp_binding`)

`temp_binding`'s declared shape (a statement whose branches store `temp[k]`) also takes an `if` whose own test stores the register and which then reads it itself: `if try_daily(&mut temp[0]) { temp[0] -= 2; .. }` becomes

```rust
#[temp(0)]
let mut value: i16;
if try_daily(&mut value) {
    value -= 2;
    ..
}
```

It is byte-exact (`sims_antics::v2::temp_bindings` rewrites the name back to `temp[0]`), and the quarantine that runs after it wraps no `unsafe { }` around the named statement.

An `if` that stores the register only on its branches is not named over itself. The first full relift did that, and five files lost a `let value = if ..` fold: the declaration moved above the outer `if`, so Wave 6I could no longer fold the inner one. Such an `if` keeps the binding inside, as before.

A test-storing `if` with a branch that opens on an `if` testing the register is not named either. For example: `if !try_daily(&mut temp[0]) { .. } else { if temp[0] > 80 { break; } .. }`. The lift's later passes hoist the common tail, flip the test and join the two tests into `stack_obj != 0 && try_daily(&mut temp[0]) && temp[0] > 80`. With the name in place, that join is impossible (compiler refusal 1 below), and the first rebased relift lost the `&&` chain in four strict files. Naming the register there would cost the chain.

Two more changes make the rule apply:

- A name need only be new to its member (header and block), not to the whole file: a tree's locals are its own. A file that already uses `value` in one tree no longer keeps every other tree's register unnamed.
- Of two nested proposals renaming the same reads (one inside an `unsafe { }` block, one before it), only the outer one is kept, so the two never apply together. A nested proposal that renames other reads (another register) stays.

Most relationship blocks stay. The compiler's check of a binding (`check_binding`, in `sims-antics`) refuses two shapes:

1. **A read on the right of `&&` after a `&mut` store on its left:** `if try_daily_to_me(&mut value) && value == 1 { .. }`.
2. **A read as an argument of a call in the same statement:** `Rel::to_me().set(value)`, since the call "may write temp[0] first".

Both are sound to accept for these calls: `&&` sequences its operands, and `std::rel`'s inlined writers take their argument before they write. This is left to `sims-antics` (Track 8).

### 2.4 `flip_negations` failure attribution and whole-test De Morgan flips

When a round's joint build fails in one tree that holds flips, only that tree's chunk is bisected. The tree is the one the `.air` compiler names, or the one holding the line the front end names. The other chunks go back on the queue untried. Any other failure splits every chunk, as before. A failed build proves nothing, so it costs no proof round: the pass takes up to 12 proof rounds within 24 builds, and trees whose flips fail one at a time cannot use up the rounds of the others. This recovers the trees that #943's failure had cost (§1).

`negated_comparisons` also offers a whole test `!( .. || .. )` or `!( .. && .. )` written by De Morgan (`branch_polish::negated`), where that spells fewer `!`. For example `!(!a || !(b == c))` becomes `a && b == c`, and `!(x != 1 && y != 2)` becomes `x == 1 || y == 2`. It applies only to single-line ASCII tests with no comment, and each flip is proven tree by tree like any other flip. `negated` writes a term that holds an operator of its own (`a + b`, or a comparison without spaces) as `!(..)`, never with the `!` on its first operand.

This moves tests between the `&&` and `||` counts (`!(!a || !b)` counts as an `||` test, `a && b` as an `&&` test), so the per-file floors count `&&` and `||` tests together.

## 3. Results

Full relift v102-7h2 to v103-7h3 (1,191 objects, on main with #945). Behavioral: 26,206/26,206 proven. Strict: 10 inconclusive, 1 omitted, 0 different. Both corpora have 0 `lint --fix` changes.

| Behavioral | v102-7h2 | v103-7h3 |
|---|---|---|
| mixed `if` joins | 1 | 122 |
| `!(` tests | 202 | 198 |
| `if random(` | 62 | 194 |
| `try_*(&mut temp[k])` | 556 | 542 |
| `unsafe {` | 26,534 | 26,448 |

The full metrics and the per-file floors are in the PR description.

## 4. Review

One Sol round (GPT-6.2 Sol, high) found six issues, all fixed with tests. It found no path by which a strict or lint rewrite could skip its byte check. In order:

1. The De Morgan scan split a test by bytes before checking for non-ASCII text, so a comment holding `é` could panic.
2. `negated`'s fallback could put `!` on the first operand of a compact comparison (`!self.level==1`). The build and proof would refuse the result, but it cost trials.
3. Live ranges read past `&&` / `||` to the right operand: `false && roll > 2` could take a draw that every path makes onto a path that skips it. The proof would refuse it.
4. Failed negation builds used up proof rounds, so trees whose flips failed one at a time could starve a valid flip elsewhere. The front end's failure line was also not attributed to its tree.
5. A nested `temp_binding` proposal for another register was dropped with the outer one.
6. Overlapping live-range candidates had no later round.

Items 2 and 3 were already refused by the build or the proof; the fixes save trials and keep the candidates honest.
