# `sims-antics`: `.antics` v3.3 Wave 9B-2: `while let`, In-Place `if`s, Boolean Tails and Sprite Flags

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lift:**
    - `decompile/late_forms.rs` (new): the forms the lift writes once a file's control flow
      is settled.
    - `decompile/ladder.rs`: calls `late_forms` and `else_if_tail_hoists`.
    - `decompile/arith_lets.rs`: the `as i16` fold.
    - `decompile/raw_animates.rs`: an or-pattern arm counts as a logic test.
  - **Lint:**
    - `match_chain.rs`: or-pattern arms.
    - `unused.rs`: `unused_label` on a `while let`.
  - **Tests:**
    - `sims-antics-lift`: `decompile/tests/wave9b2_late_forms.rs` (new) and
      `tests/integration/v3_2_wave6d_lift.rs` (the joined tail).
    - `sims-antics-lint`: `tests/integration/v3_3_wave9b2_lint.rs` (new). The 8D test for a
      two-value arm moves there with the new expectation.
- **Not in scope:** the compiler (`sims-antics`, including `v2/fmt.rs`), the verifier,
  `docs/roadmap.md` and open-pack (byte-identical). The corpus moves from `v109-8d` to
  `v110-9b2`.
- **Builds on:** Wave 9B-1 (`while let`, the scope-27 spelling), Wave 9A-1 (the in-place
  `x op= if`), Wave 8D (the `match` chains, the floors' or-pattern question) and Wave 7H-2
  (the simple-negation rule).

## 1. Problem

Waves 9A-1 and 9B-1 gave the compiler forms the lift did not yet write. Wave 8D left two
questions, and the corpus had several readability items:

1. `while let Some(o: Object) = find_best_object(f) { .. }` for the find loops: about 38
   behavioral and 41 strict loops build the same bytes.
2. The in-place `x op= if c { a } else { b };` of #961: about 86 behavioral chains newly
   build the same bytes. Also the `let` + `op=` enum-cast fold Wave 9A-1 left to the lift.
3. The 135 behavioral `scope(27, 0)` sprite-flag stores in 6 files.
4. Readability:
   - `if C { return true; } E` written as `C || E` (470 sites);
   - `if C { return false; } E` written as `!C && E` (1,072 sites);
   - the duplicated `else if` tail;
   - adjacent `unsafe { }` blocks (387 pairs);
   - redundant `(unsafe { .. })` parentheses (306 sites).
5. The coordinator's decision on the Wave 8D floor question: an or-pattern arm (`a | b`)
   counts as the `||` test it replaces, so those chains may become `match`.

The bar is the usual one. A rewrite is kept only where the object builds the same bytes, or,
in behavioral mode, where its tree's per-tree proof holds. No gated lint rule may report
more, and no file may lose an idiom floor against `v109-8d`, in either mode.

## 2. Kept

Every form in `late_forms.rs` is found line by line on the formatted text. A site is skipped
where it overlaps another site, a comment or a string over several lines.

Each form's sites are kept in batches (`keep_joint_onto`, at most 16 builds a round). A site
is kept only where:

- the object builds the same bytes;
- no `fn` item's idiom floors get worse (`raw_animates::worse_trees`);
- no rule that gates the lift's rewrites reports more (`idioms::lint_counts_kept`).

The forms marked "proven" then run once more in behavioral mode. That run keeps a site where
its tree's proof holds (`behavioral_fixes_gated`) and is floor-gated per item.

### 2.1 `while let` over `find_best_object` (same bytes)

`find_loops` writes `['l: ]while find_best_object(f) { .. }` as `while let Some(o: Object) =
find_best_object(f) { .. }` in two cases:

- **A read of the cursor.** The body reads the cursor (`let [mut ]o: Object = unsafe {
  stack_obj };`) before anything moves it: no store, step, search, spawn or handle. That
  read becomes the pattern.
- **A body that reads `stack_obj`.** The body names no `obj` and holds no `raw { }` block. It
  reads the cursor as `obj`.

The `unused_label` fix now steps back from a `while let`'s span (its `let`) to `while`, so a
label left unused on one is removed whole.

### 2.2 In-place `x op= if` (same bytes)

`assign_ifs` writes an `if`/`else if`/`else` chain as `x op= if c { a } else if d { b } else
{ z };`. Every branch must be one assignment, all to the same place with the same operator.

Wave 9A-1's rule holds: the form builds the chain's bytes on locals, registers and `i16`
places, and the byte check keeps exactly those. Two cases are refused:

- **One value on every branch.** The strict lift writes twin arms for the test node alone, so
  `x = if c { 6 } else { 6 }` is never written.
- **The chain of an `else` or an attribute.** A chain after `else` or `#[` is left alone.

Wave 8D's `collapsible_duplicate_else` guard is unchanged.

**`let` + `op=` enum casts.** `arith_lets` folds `let mut s: i16 = w; s op= ..;`. It now has
a third try after the plain one and the `: i16` one: it reads the atom `as i16`, as in
`let s = (sim.facing as i16 + 4) % 8;`. `as` binds before every arithmetic operator.

### 2.3 Boolean tails (same bytes; behavioral: proven)

`bool_tails` covers an `if C { return true|false; }` right before a body's tail `E`, or before
a `return E;`:

- **`return true;`** becomes `C || E`. A `C` written `!(a == b)` comes out as `a != b`, but
  where only `!(a == b) || E` builds the bytes, `bool_tails_verbatim` keeps it as written.
- **`return false;`** becomes `!C && E`, under the Wave 7H-2 rule:
  - a comparison is flipped;
  - a `!` is added to a plain operand or taken off a negated one;
  - never De Morgan, and never a `!( .. )` group.

  An `E` testing `||` takes brackets.

`C` and `E` are each one line, with no `?`, block, string or comment. `C` binds nothing. `E`
is no statement and not `true` or `false`. Short-circuiting runs `E` only where the `if` did
not return, so the value and every effect are the same.

In strict mode a flipped comparison is another test instruction, so most `&&` sites build
other bytes. They are kept only in behavioral mode, where the tree is proven. Three rounds
join stacked `if`s into `A || B || E`.

### 2.4 Duplicate `else if` tails (same bytes; behavioral: proven)

`else_if_tails` writes `if a { P; if T { X } } else if T { X }` as `if a { P; } if T { X }`.
On every path that reaches the end of `P`, and on every path that skips it, `T` is tested and
`X` is run next. The rewrite applies only when:

- there is no further `else`;
- `P` declares nothing at its top level;
- `X` is the same text in both places.

Where `P` is a single `if b { .. }` with no `else`, the hoist writes `if a && b { .. }`
itself. Left as two nested `if`s, `P` would be the `collapsible_if` finding that the gate
counts, and the hoist would be refused (section 6). This pass runs before the final joins.

### 2.5 `unsafe` blocks (same bytes)

`unsafe_pairs` joins an `unsafe { }` block that comes right after another at the same indent
(each found by its `unsafe {` line and the `}` that closes it).

### 2.6 Sprite flags (same bytes)

The sprite-flag blocks are not a `LOCALS_SHORT` fallback. A traced build of the largest file
never fails, and the blocks are raw statements the emitter writes. 28 behavioral blocks hold
the 135 sites:

- **18 blocks** also hold primitives that have no spelling yet: `refresh`, `animate`, calls,
  `set_to_next` and others.
- **10 blocks (40 sites)** hold only flag stores, `temp[0]` copies and tests of locals. They
  sit in two runs of 5 in one tree, each block after an `unsafe { temp[0] = v; }`.

`sprite_runs` writes each run with `temp[0]` bound once, using Wave 9B-1's first spelling:

```rust
#[temp(0)]
let mut index = 0;
if unsafe { local[1] == 1 } {
    obj.sprite_flags[index] = 1;
    index = 1;
    obj.sprite_flags[index] = 0;
} else { .. }
index = 2;
..
```

Each run gets a name the file does not use (`index`, then `index_1`, ..). Binding `temp[0]`
again under the same name while the first name is in scope is refused by the compiler. The
`obj` handle is the tree's own, and the byte check holds it to the cursor.

The second spelling keeps the `temp[0] = v;` stores in `unsafe` blocks. That raises the
`temp[k] =` floor, so the floor refuses it: on the subset it kept none of the 10 blocks.

### 2.7 Or-pattern arms

`collapsible_if_chain` now writes an arm testing `x == a || x == b` as `a | b`. Every test
must name the chain's key, and the values must be new to the chain. A `<`/`<=` ladder takes
none.

A guard `!(x == a || x == b)` before the fallback stays inside the fallback's block. As an
or-pattern arm it builds other bytes, and the chain before it is still written (section 6).

The logic-test floor counts each or-pattern `|` before a `=>` as the `||` it replaces. This
was the coordinator's decision on the Wave 8D question.

## 3. Measured

Full relift of all 1,191 objects, `v109-8d` → `v110-9b2`:

| | beh | strict |
|---|---|---|
| verdicts | 2,401 identical + 23,805 equivalent = 26,206 proven; 0 inconclusive, 0 omitted, 0 different | 24,278 identical + 1,917 equivalent; 10 inconclusive, 1 omitted, 0 different |
| files changed | 497 | 454 |
| per-file idiom floor regressions | 0 / 1,191 | 0 / 1,191 |
| `while let Some(` | 0 → 34 | 0 → 9 |
| `while find_best_object` | 143 → 109 | 156 → 147 |
| `let o: Object = unsafe { stack_obj };` | 1,897 → 1,863 | 1,203 → 1,203 |
| `x = if` / `x op= if` | 311 → 382 | 25 → 26 |
| `let x = … as i16` enum-cast folds | 0 → 18 | 0 → 0 |
| `\|\|` | 5,492 → 5,954 | 3,921 → 4,232 |
| `&&` | 7,298 → 7,930 | 5,383 → 5,765 |
| or-pattern arms | 0 → 11 | 0 → 0 |
| `return true;` | 9,401 → 8,907 | 12,210 → 11,867 |
| `return false;` | 12,531 → 11,904 | 12,537 → 12,159 |
| `} else if` | 9,498 → 9,370 | 6,515 → 6,433 |
| `unsafe {` | 26,048 → 25,694 | 31,452 → 31,187 |
| `raw {` | 528 → 518 | 10,941 → 10,941 |
| `:=` | 1,308 → 1,248 | 26,504 → 26,504 |
| `scope(27, 0)` sprite-flag sites | 135 → 95 | 511 → 511 |

The sprite-flag fallback converts 40 of the 135 beh sites, all in one tree. The other 95 sit
in blocks that also hold a raw-only primitive (section 4). Strict lifts leave every sprite-flag
block as it was.

`check-corpus` on `beh`, `strict` and `open-pack/objects` reports 0 failures, 0 unformatted
files, 0 lint errors and 0 files `lint --fix` would change. Open-pack is byte-identical to
`main`: no file under it changes.

## 4. Left, with the reason each stays

- **Redundant `(unsafe { .. })` parentheses (306 sites).** The parser takes `unsafe {` at the
  start of a statement for a block statement. A tail written `(unsafe { x })` therefore needs
  its parentheses, and lint quarantine writes them (`quarantine.rs`). Dropping them needs a
  parser change, so they are left for the compiler wave (section 5).
- **The other 18 sprite-flag blocks (95 sites).** Each also holds a primitive the lift
  spells only in raw blocks. Writing those blocks needs the statement-level restore to reach
  into nested raw blocks. `restore_idioms` gives wave 3 back per top-level statement only.
- **Strict `!C && E` and `C || E` that build other bytes.** The node layout differs, and
  strict mode compares nodes.
- **A guard of several values before the fallback.** See section 2.7.

## 5. For the compiler

- A tail-position `unsafe { x }` read as an expression, so the lint's quarantine can drop the
  `( )` (306 sites).

## 6. Review

GPT-6.2 Sol reviewed the first version. It found no executable behaviour change past the byte
and proof checks. Its findings, and what was done with each:

- **A guard testing several values wrote a broken pattern.** The guarded fallback took the
  text after the first `==` (`4 || self.u == 5 =>`), and the fix failed to build.
  - Fixed: such a guard stays the fallback's block, and the chain before it is written as
    before.
  - Test: `a_guarded_fallback_testing_two_values_stays_the_fallback_block`.
- **The `else if` hoist exposed a `collapsible_if` finding that the gate refused.**
  `if a { if b { .. } if T { X } } else if T { X }` could not be hoisted.
  - Fixed: the hoist writes the lone `if` as `if a && b`.
  - Test: `a_lone_if_left_in_the_then_is_joined_with_the_hoist`.
- **A formatted statement in a `/* */` comment could be rewritten.**
  - Fixed: sites reaching into a comment or a multi-line string are skipped (`opaque_spans`).
  - Test: `a_form_in_a_block_comment_is_no_site`.
- **`1 | +2 =>` counted fewer logic tests than `1 | 2 =>`.**
  - Fixed: the floor's pattern scan accepts `+`.
  - Test: `an_or_pattern_counts_its_signed_values_as_tests`.

## 7. Verification

- **Full relift:** both modes, with the gates of section 3.
- **Per-file idiom floors:** 0 regressions in either mode against `v109-8d`.
- **`check-corpus`:** run on `beh`, `strict` and `open-pack/objects`.
- **Open-pack:** byte-identical, its specs pass, and verify reports 0 violations.
- **Toolchain:**
  - fmt;
  - workspace clippy with `-D warnings`;
  - docs for the two crates, with and without private items;
  - the `sims-antics`, lint, lift and verify tests;
  - `check_repository.py --history`.
