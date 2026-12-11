# `sims-antics`: `.antics` v3.3 Wave 9C-2: the Lift Writes `min` / `max`, Random Offsets, BCON `match` Arms and Staged `while` Heads

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lift:**
    - `decompile/late_forms.rs`: `min_max_lets`, `min_max` and `while_heads`. Comments
      inside a `raw { }` block are opaque to the finders.
    - `decompile/arith_lets.rs`: a `random(n)` draw folds one `+ c` / `- c`.
    - `decompile/label_blocks.rs`: `match_arms`, the guards inside the arms of a labelled
      block's last `match`.
    - `decompile/unpin.rs` and `decompile/ladder.rs`: `dead_temp_pins`.
  - **Lint:** `quarantine.rs`: a tail value takes no `( )` around its `unsafe { }`.
  - **Tests:**
    - `sims-antics-lift`: `decompile/tests/wave9c2_late_forms.rs` and
      `decompile/tests/wave9c2_dead_temps.rs` (new). Also unit tests in `label_blocks.rs` and
      `unpin.rs`, one case of `wave7f_arith.rs`, and the expected tail in
      `tests/integration/v3_stage2b_unsafe_expr.rs`.
    - `sims-antics-lint`: `tests/integration/v3_3_wave9c2_lint.rs` (new).
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and
  open-pack (byte-identical). The corpus moves from `v110-9b2` to `v111-9c2`.
- **Builds on:** Wave 9C-1 (the compiler forms,
  [`20261211-antics-v3-3-wave9c1-min-max-flags2-and-while.md`](20261211-antics-v3-3-wave9c1-min-max-flags2-and-while.md)),
  the live-out temps audit
  ([`20261211-antics-verify-live-out-temps-audit.md`](20261211-antics-verify-live-out-temps-audit.md)),
  and Wave 9B-2 (`late_forms`, its gates).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `x.min(b)` / `x.max(b)` | **Kept** (section 2.1). 170 `beh` and 118 `strict` clamps, all building the same bytes. |
| `random(n) ± c` | **Kept** (section 2.2). 333 `beh` and 313 `strict` draws. |
| BCON `match` arms | **Kept** (section 2.3). The lift on `main` already writes them with Wave 9C-1's compiler. This wave fixes the 13 `beh` files whose label floor that rewrite broke. |
| Staged `while` heads | **Kept** (section 2.4). 28 `.on(o)` heads in each mode. No `first()` head-break loop is left in the corpus. |
| Redundant `(unsafe { .. })` | **Dropped** (section 2.5). 307 `beh` sites and 1 `strict` site. |
| `#[temp(k)]` pins on dead temps | **Measured and reaped** (section 3). `beh` 7,102 → 7,096; `strict` 4,983 → 4,983. |

## 2. Kept

Every rewrite is kept only where the object builds the same bytes. No `fn` item's idiom
floors may get worse, and no gated lint rule may report more (`late_bytes`, Wave 9B-2). The
pin pass of section 3 is the one exception: it is behavioral only and kept per tree where the
proof holds.

### 2.1 `.min` / `.max`

- **Statement.** `min_max` writes `if x > b { x = b; }` as `x = x.min(b);`, and `<` as
  `.max`.
- **Chain tail.** A clamp ending an `if` chain, `} else if x > b { x = b; }`, becomes
  `} else { x = x.min(b); }`.
- **`let`.** `min_max_lets` writes `let mut x = e;` followed by that clamp as
  `let x = e.min(b);`. `mut` stays only where a later write still needs it
  (`lets_needing_mut`). `e` is put in brackets where it has a top-level operator or opens
  with a prefix operator, as in `(*p).min(7)`.

The `x` and the `b` must be simple: one line, no top-level operator, no block, string,
comment or `?`. A negative literal bound such as `.max(-100)` is allowed.

Only in-place cells are tried: a binding, a register, and this object's own words
(`self.`, `me.attr`). Wave 9C-1 builds a clamp on another place in the value form, which
gives other bytes, so the byte check would refuse every such site. The finder skips them to
save trial builds.

### 2.2 `random(n) ± c`

`arith_lets` folds a draw and the one offset after it:

```rust
let mut x = random(6);    // becomes `let x = random(6) + 2;`
x += 2;
```

The same applies to the `x = random(n); x += c;` assignment. Only one `+` or `-` folds
(Wave 9C-1 lowers one offset), and an offset reading `x` never does. A second operator stays
a statement after the folded `let`.

### 2.3 BCON `match` arms

With Wave 9C-1's compiler, the lift on `main` already writes chains on `self.facing` (42 `beh`,
10 `strict`) and on extern BCON tables (`match` statements: `beh` 2,754 → 2,817, `strict` 706 → 734).
The final lint fixes run `collapsible_if_chain` for this, and `--fix` proposes nothing more.

That rewrite broke one floor. In 13 `beh` files (a fence and column family), a labelled block
ended in such a `match`, its arms held the `break 'l` guards, and the label floor rose from 4
to 5. `label_blocks.rs` now rewrites the guards inside the `=> {` arms of a block's last
`match`, as it rewrites a list that runs to the block's end. Falling out of an arm leaves the
`match`, and so the block. A one-line arm, a `p => {}` arm and a comment stay as they are. A
block arm may close with `}` or `},`. Any other arm shape keeps the label. Labelled blocks in
`beh` went from 901 in `main`'s own lift to 842.

### 2.4 Staged `while` heads

`while_heads` wraps the lint's `loop_head_whiles` one site at a time. It writes
`loop { if !Route::..on(o) { break; } .. }` as `while Route::..on(o) { .. }`, and does the same
for `SetToNext::..first()`. It also writes `while !X.first().is_some()` as
`while X.first().is_none()` (and the reverse) where the test has no `&&` or `||`.

With the Wave 9C-1 compiler, `main`'s own lift already writes the 28 `.on(o)` heads in each
mode. This pass leaves no `loop` whose head breaks on `.on(` or `first()` in either mode.

### 2.5 No `( )` around a tail `unsafe { }`

The parser on `main` reads a block's tail `unsafe { expr }` as a value. The quarantine fix
(`quarantine_values`) now writes a value directly before a `}` or a `)` without the `( )`.
A `}` ends a block's tail and a `)` ends a closure body. All 307 `beh` sites and the 1
`strict` site go.

The parser reads `unsafe {` as a statement block when the braces open with a statement word,
even one used as a name: `loop`, `let`, `if`, `match`, `return`, `panic`, a `{`, a label or
an attribute. A value opening with one keeps its `( )` (`opens_statement`).

## 3. `#[temp(k)]` pins on dead temps

The live-out audit (#968) found that 55 pins in 25 private trees of `v109-8d/beh` now sit on
a temp their tree leaves dead. The lift's slot-unpin pass runs before the `#[temp(k)] let`
bindings exist (`temp_bindings`), so nothing tried those pins.

`dead_temp_pins` runs in behavioral mode, after the temp bindings and before the `let` folds.
It drops `#[temp(k)]` from a `let` only where all of these hold:

- the original tree's `live_out_temps` mask has bit `k` clear (a tree without a mask, or with
  the bit set, is never tried);
- the attribute holds no comment;
- `behavioral_fixes_in` proves the tree as before.

A temp a callee or a later read sees is the checker's to refuse.

| | `v110-9b2` | `main`'s own lift | `v111-9c2` |
| --- | --- | --- | --- |
| `beh` `#[temp(` | 7,102 | 7,098 | **7,096** |
| `strict` `#[temp(` | 4,983 | 4,983 | **4,983** |

The masks free few pins in practice. Four go in `main`'s lift with the new masks, through
the existing passes, and this pass takes two more. The audit counted pins on a dead bit of
the mask. A dead bit at the tree's exits is necessary but not enough: the checker also
compares what the tree's own reads and its callees see of the temp. It refused the other
candidates; they were not examined one by one. Strict mode compares every temp and keeps
every pin.

## 4. Measured

Full relift of all 1,191 objects, `v110-9b2` → `v111-9c2`:

| | beh | strict |
|---|---|---|
| verdicts | 2,401 identical + 23,805 equivalent = 26,206 proven; 0 inconclusive, 0 omitted, 0 different | 24,278 identical + 1,917 equivalent; 10 inconclusive, 1 omitted, 0 different |
| files changed | 436 | 279 |
| per-file idiom floor regressions | 0 / 1,191 | 0 / 1,191 |
| `.min(` | 0 → 79 | 0 → 72 |
| `.max(` | 0 → 91 | 0 → 46 |
| `= random(n) ± c` | 0 → 333 | 0 → 313 |
| `while … .on(` | 0 → 28 | 0 → 28 |
| `loop {` | 7,986 → 7,958 | 6,444 → 6,416 |
| `match self.facing` | 0 → 42 | 0 → 10 |
| `match … {` | 2,754 → 2,817 | 706 → 734 |
| `(unsafe {` | 307 → 0 | 1 → 0 |
| `} else if` | 9,370 → 9,034 | 6,433 → 6,285 |
| labelled blocks (`'l: {`) | 888 → 842 | 1,056 → 1,055 |
| `#[temp(` | 7,102 → 7,096 | 4,983 → 4,983 |
| `unsafe {` / `raw {` | unchanged (25,694 / 518) | unchanged (31,187 / 10,941) |

`check-corpus` on `beh`, `strict` and `open-pack/objects` reports 0 failures, 0 unformatted
files, 0 lint errors and 0 files `lint --fix` would change. Open-pack builds byte-identical to
`main`, its 604 specs pass and verify reports 0 violations.

## 5. Left, with the reason each stays

- **Clamps on another place (about 300 sites in each mode).** These are Sim motives and
  skills, another object's words and the stack object's words. Wave 9C-1 builds them in the
  value form, which writes the place on every run and gives other bytes. Only a behavioral
  proof could keep them, and this wave holds clamps to the same bytes.
- **Draws the fold leaves (38 `beh`, 28 `strict`).** These are a draw bound to a pinned temp
  (`#[temp(0)] let mut roll = random(5); roll += 5;` builds other bytes), a draw with a
  second operator, or an offset reading the binding.

## 6. Review

GPT-6.2 Sol reviewed the change. It found no runtime behaviour change past the byte and
proof gates. It reported five low-severity findings, each fixed with a test:

- **A dereferenced `let` value lost its meaning in the clamp.** `let mut v = *p;` became
  `*p.min(7)`.
  - Fixed: a value opening with `*` or `&` is put in brackets, and a place opening with one
    is no clamp.
  - Test: `a_dereferenced_value_is_bracketed_before_its_clamp`.
- **A clamp inside a `raw { }` block's comment could be rewritten.** A `raw` block is one
  token, so `opaque_spans` did not see its comments. A rewrite inside the comment builds the
  same bytes, so the byte gate cannot catch it.
  - Fixed: the comments inside a token spanning several lines are opaque.
  - Test: `a_clamp_in_a_raw_block_comment_stays`.
- **A braced arm closed with `},`, or a `p => {}` arm, kept the label.**
  - Fixed: both shapes are read.
  - Test: `a_braced_arm_closed_with_a_comma_rewrites_too`.
- **A tail opening with a statement word lost its needed `( )`.** `unsafe { loop == local[0] }`
  parses as a statement block when `loop` is a binding.
  - Fixed: `opens_statement`.
  - Test: `a_tail_opening_with_a_statement_word_keeps_its_brackets`.
- **A comment inside `#[temp(..)]` would be dropped with the pin.** Tree selection also had
  no direct test.
  - Fixed: an attribute holding anything but `#[temp(k)]` stays.
  - Tests: `a_temp_pin_holding_a_comment_stays` and
    `a_temp_pin_goes_only_in_a_tree_leaving_its_temp_dead`. The second gives two trees the
    same temp and clears the mask bit in only one.

## 7. Verification

- **Full relift:** both modes, with the gates of section 4.
- **Per-file idiom floors:** 0 regressions in either mode against `v110-9b2`.
- **`check-corpus`:** run on `beh`, `strict` and `open-pack/objects`.
- **Open-pack:** byte-identical, its specs pass, and verify reports 0 violations.
- **Toolchain:**
  - `cargo +1.99.0 fmt --check`;
  - workspace clippy with `-D warnings`;
  - docs for the two crates, with and without private items;
  - the `sims-antics`, lint, lift and verify tests;
  - `check_repository.py --history`.
