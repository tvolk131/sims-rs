# `sims-antics-lint` / `sims-antics-lift`: `.antics` v3.3 Wave 8B-1: Control-Flow Cleanup

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - **Lint:** `sims-antics-lint/src/redundant_else.rs` (new rule `redundant_else`), wired in
    `lib.rs` (rule, `LINT_RULES`, `gates_lift_rewrites` exemption), `walk.rs` and `entry.rs`
    (the loop bodies `never_loop` would write with a negated comparison).
  - **Lift:** `decompile/polish.rs` (`redundant_elses`, the `final_tails_bytes` rounds,
    `settled_temp_arg_notes`), `decompile/self_id_args.rs` (new), `decompile/label_blocks.rs`
    (strict mode, the `Negate` parameter), `decompile/branch_polish.rs`
    (`unflipped_negated`, `unflipped_guard_negated`), `decompile/ladder.rs` (the new passes'
    places, a late negation flip), `decompile/spelling.rs` (budgets).
  - **Tests:** `sims-antics-lint` `tests/integration/v3_3_wave8b1_lint.rs` and
    `sims-antics-lift` `src/decompile/tests/wave8b1_cleanup.rs` (new).
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and open-pack.
  Nothing new is spelled in the language; every rewrite writes a form the compiler already takes.

## 1. Problem

The lift's output still read like a control-flow graph in places a Rust reader would not write
it that way:

1. **`else` after a block that leaves:** `if c { ..; return false; } else { B }`, about
   2,350 sites in `beh` (Clippy's `redundant_else`).
2. **`f()?; true` tails** and **`if c { return false; } true`**.
3. **`if c { x = a; } else { x = b; }`** where `x = if c { a } else { b };` reads better.
4. **Unfolded `let` + compound assignments** (`let mut slot_2: i16 = obj.facing; slot_2 += 2;`),
   which Wave 7F's fold missed.
5. **`let obj: Object = self.id;`** right before the one call that reads it.
6. **Labelled blocks with a single guard exit**, and a `// N argument(s), passed in temps`
   comment on 3,088 `extern` declarations, most of which say nothing true: `0 argument(s)`, or
   every argument already spelled as a `#[temp(k)]` parameter.

## 2. Kept

### 2.1 `redundant_else` (lint rule, applied by the lift)

`if c { ..; jump } else { B }` becomes `if c { ..; jump } B`, where the `then` block's last
statement is written as a jump: `return`, `break`, `continue` or `panic!()`. A block ending in a
tail value (`{ ..; false }`) is the `if`'s value, not a jump, and is left alone. The fix deletes
` else {` and the `else`'s closing line. It does not reindent; the formatter lays the text out
again. The rule leaves alone, as not reading better or as meaning something else:

- an `if` of an `else if` chain, which reads as the dispatch it is;
- an `else` holding only an `if` (`collapsible_else_if`'s) or only a jump (two exits side by
  side);
- both blocks ending in the same jump (`hoist_common_tail`'s);
- a `then` block whose last statement is parsed as a jump but not spelled as that jump (a
  tail value named `panic`, say);
- an `else` declaring a guard (`on_drop`, `try_lock`) or a pinned binding (`#[slot(N)]`,
  `#[temp(N)]`), which would then hold to the end of the enclosing block;
- an `else` declaring a `const` (the statements after the `if` would see it), or binding a name
  those statements spell (they would read it);
- an `else` whose last statement has no `;` (a tail `assert!(..)`), where statements follow the
  `if`;
- an `else` ending in a jump, whose `if` ends a loop body that has a guard testing an operator
  expression (`if a == b { break; }`). Flattened, the body always leaves, and `never_loop`
  writes the loop as an `if` testing `!(a == b)`, which strict mode cannot flip;
- a comment between `}`, `else` and `{`, an `else {` not ending its line, or a closing `}` not
  starting one.

The lift applies it in its own byte-checked pass (`redundant_elses`, 4 passes of up to 32
builds, as `lint --fix` bisects), run after the final common-tail joins. Run inside the joins'
budget, an object with many `else`s in layout-pinned trees spent the budget before
`collapsible_duplicate_else` got its trial, and lost an `&&`. Dropping an `else` may make a hoist
or a never-looping loop, so `final_tails_bytes` runs joins, `else`s and `never_loops` round after
round (at most 4) until one changes nothing. In behavioral mode the `else`s go only after
the proven joins: `if a { if b { .. } else { E } } else { E }` is `if a && b { .. } else { E }`
only while the inner `else` stands.

A loop body ending in a jump once its `else` goes is a loop that never goes round again
(`while c { if a == b { break; } .. }`), which `never_loops` writes as `if c && !(a == b) { .. }`.
Where the final tails changed the text, the ladder then runs the gated fixes and the late
`lint --fix` fixes again, each kept where the object builds the same bytes. A dropped `else` may
set two guards with the same jump side by side (`collapsible_guard_chain`), or end a void tree
in the `return;` its block ended in (`needless_return`). The first full relift found that
second case in 11 objects (2 behavioral, 9 strict), which `lint --fix` would still have changed. In behavioral mode it also runs `flip_negations` when the rounds added a negated
comparison, so the test reads `a != b` wherever the tree's proof holds. In both modes, a kept
negation then gets its `allow`, and an `allow` whose compare went is dropped.

### 2.2 `self.id` in the call that reads it

`let obj: Object = self.id;`, read exactly once, as a call argument in the head of the next
statement (before its block or `;`), becomes `self.id` there: `if !g(me, self.id) { .. }`.
A `#[stack_obj]` parameter takes `self.id` and moves the cursor the same way (Wave 7C-1). The
rewrite is refused for:

- a second read;
- a read in a later statement or inside the next statement's block;
- a read that is not a call argument;
- an attribute on the `let`;
- a comment between the two statements;
- a raw block that may name the handle (or any `local[N]`).

Each rewrite is kept where the object builds the same bytes and no gated lint rule reports more.

### 2.3 Temps notes that say nothing

`settled_temp_arg_notes` drops the note where the tree takes no argument, or where the
declaration spells as many `#[temp(k)]` parameters as the note counts. It stays where temps the
declaration does not spell remain (`fn f(me: &mut Actor, #[temp(0)] arg_0: i16) -> bool; // 2
argument(s), passed in temps`). A comment builds no byte; the final full build checks the text
anyway.

### 2.4 Labelled blocks in strict mode

Wave 7B-2's labelled-block rewrite (`'b: { if c { break 'b; } R }` as `if !c { R }`, runs of
guards joined with `&&`) was behavioral only, because its negation flips comparisons. Strict
mode now runs it too, with a negation that keeps the tests' nodes: no comparison flipped,
`!a` as `a`, De Morgan only where it spells fewer `!`. It never spells more `!` than the guard,
so a labelled block is not traded for a `!(a == b)` test. Each rewrite is kept where the object
builds the same bytes:

```rust
// before (strict)
'b1: {
    if !(self.group_id == 0) && !(self.sub_index == 256) {
        break 'b1;
    }
    ..
}
// after
if self.group_id == 0 || self.sub_index == 256 {
    ..
}
```

A lone test is no longer wrapped in parentheses (`if (a || b) {`) when nothing joins it.

The strict rewrite runs late, after the cursor, temp and pass-through spellings and just before
the late `lint --fix` fixes, which tidy what it writes. Run where the behavioral rewrite runs,
its `if` hid shapes those spellings read: a guard right after the cursor's move
(`stack_obj = o; if !Route::..run() { break 'b; }`, spelled `Route::..on(o)`), and a temp that
a later guard reads (`#[temp(k)] let value`). Each of these cost a per-file floor.

## 3. Discarded

- **`expr?; true` as `expr` (target 2):** not the same program. `f()?` sends `f`'s false exit
  to the tree's error exit, while `f()` as a tail returns false: 0 of 62 sample files built the
  same bytes. `if c { return false; } true` as `!c` swaps the test's exits, so it builds
  other bytes; `redundant_bool_return` keeps same-polarity forms only. A per-tree behavioral
  proof of the inverted form was not tried in this wave.
- **`x = if c { a } else { b };` (target 3):** the compiler stages the value through a scratch
  local (`local[N] := a` / `:= b`, then the store), one more node and one more local. 3 of 112
  sample sites built the same bytes (locals and parameters only); the rest differ. This needs a
  compiler lowering that stores each arm into the place directly (Track 8).
- **More `let` + `op=` folds (target 4):** the sites Wave 7F left are not folds the compiler
  builds the same:
  - `let mut slot_2: i16 = obj.facing; slot_2 %= 8;` (the brief's example) does not
    compile as one expression: `obj.facing` is a `Direction` and the compiler refuses
    arithmetic on an enum operand. The typed `let` is the only conversion, so the fold needs a
    cast form (Track 8).
  - A call init (`let mut r = random(40); r += 80;`, 383 sites) builds other bytes as
    `random(40) + 80`, which stages the draw in a scratch local.
  - A literal-first chain (`let mut v = 20; v -= obj.attr[3];`) builds other bytes as
    `20 - obj.attr[3]`.
- **Strict labelled blocks whose guard negation adds a `!`:** `'b: { if a == 0 { break 'b; } R }`
  as `if !(a == 0) { R }` builds the same bytes, but trades one non-idiom for another and
  raised the per-file `!(` floor in 4 of 128 sample files. Not kept.

## 4. Measured

Full relift of all 1,191 objects, `v105-7j2` → `v106-8b1`:

| | behavioral | strict |
|---|---|---|
| trees | 26,206/26,206 proven (2,395 identical, 23,811 equivalent) | 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different |
| check-corpus | 0 failures, 0 unformatted, 0 lint errors, 0 `lint --fix` changes | the same |
| per-file idiom floors | 0 regressions | 0 regressions |
| `} else {` | 18,692 → 17,242 (−1,450) | 25,413 → 24,362 (−1,051) |
| `else if` | 9,499 → 9,511 (+12) | 6,502 → 6,518 (+16) |
| `&&` tests | 5,552 → 5,572 (+20) | 3,948 → 4,030 (+82) |
| `\|\|` tests | 3,837 → 3,837 | 2,612 → 2,607 (−5) |
| `!(` tests | 195 → 195 | 17,479 → 17,289 (−190) |
| labelled blocks | 888 → 888 | 1,150 → 1,056 (−94) |
| `while` / `loop {` | 9,508 / 7,991 → 9,426 / 7,987 (−82 / −4) | 14,130 / 6,476 → 14,083 / 6,445 (−47 / −31) |
| temps notes | 3,088 → 868 (−2,220) | 3,088 → 936 (−2,152) |
| `let obj: Object = self.id;` | 647 → 542 (−105) | 0 → 0 |
| lines | 837,806 → 835,927 (−1,879) | 959,499 → 957,394 (−2,105) |

The relift ran on this change rebased onto Wave 8A-1 (#953), whose compiler change binds 20
more temps in each mode (`temp[k] =` 10,231 → 10,211 and 11,443 → 11,423, two `unsafe {` fewer
in each). Against the same change before the rebase, every count above but `lines` is
unchanged.

`redundant_else` still reports 164 behavioral sites and 29 strict ones, all of which build
different bytes when flattened. These are warnings with a fix `lint --fix` refuses, like the
corpus's `if_same_then_else` and `needless_if` findings. The check-corpus warning totals rise for
the same reason (behavioral 6,937 → 7,099, strict 8,364 → 8,387): the v105 run predates the rule.

Open Starter Pack: all 93 built files are byte-identical to `main`, 604/604 tests pass,
`verify` reports 0 violations, and check-corpus is clean.

## 5. Review

One review round (GPT-6.2 Sol) found five real issues, all fixed with tests:

1. An `else` declaring a block `const` would put it in scope for the statements after the `if`.
   The rule now leaves such an `else`.
2. An `else` ending in a statement without `;` (`assert!(..)` as its tail) would run into the
   next statement once flattened. The rule now requires `;` or `}` before the `else`'s `}`
   unless the `if` ends its list. The jump check now also matches the parsed jump to its
   spelling (`return` for a return, `return` or `panic!(` for the error exit, `break`,
   `continue`).
3. Flattening may expose a `collapsible_guard_chain` the lift had already passed, which
   `lint --fix` would then find. The ladder reruns `final_gated_fixes` whenever the final
   tails changed the text. No v105 file has the shape (a lone-jump `then` with an `else`
   opening on a guard with the same jump), so this is defensive; a lint test pins the premise.
4. The late negation cleanup ran only in behavioral mode and only when the negation count
   grew. `allow_kept_negations` and `drop_stale_negation_allows` now run in both modes whenever
   the tails changed the text; `flip_negations` stays behavioral.
5. An `else` declaring a `#[slot(N)]` or `#[temp(N)]` binding would keep that frame word pinned
   to the end of the enclosing block. The rule now leaves it.

The first full relifts found what the 128-object sample had not, each fixed and pinned:

- 11 objects where `lint --fix` would still drop a `return;` ending a void tree, left by an
  `else` the lift flattened (above);
- 4 behavioral floors (an `&&` lost where an inner `else` went before the join that needed it);
- 5 strict floors: a `.on(o)` and three `#[temp(k)]` bindings lost to the early strict label
  rewrite, and one `!(a == b)` from a loop flattened into `never_loop`'s shape.

The review also asked for the `label_blocks` module doc to describe the strict path (done),
for `on_drop` / `try_lock` lint tests and a CRLF case (added), and for each refusal to be shown
to bite: dropping any one of the new checks fails a test.
