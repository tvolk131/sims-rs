# `sims-antics-lift`: `.antics` v3.3 Wave 7B-2: Pads, Pins, Declarations and Labelled Blocks

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the lifter only. Two new text passes, `decompile/pads.rs` and
  `decompile/label_blocks.rs`, called from `finish_finalize_lift` in `decompile/ladder.rs`.
  Changes to the per-tree bisection in `decompile/idioms.rs` (`Model::behavioral_fixes_in`),
  the whole-declaration unpin pass in `decompile/unpin.rs`, and the declaration sink in
  `decompile/let_scopes.rs`. Two helpers in `decompile/branch_polish.rs` become `pub(super)`.
  Three integration-test expectations change (§6). `sims-antics`, `sims-antics-lint`,
  `sims-antics-verify` and `open-pack/` are not changed.
- **Policy:** every rewrite is behavioral only. It is kept per tree where the tree's proof
  holds and no lint rule that gates the lift reports more (`behavioral_fixes`). Strict output
  is unchanged.

## 1. Problem

After Wave 6I the behavioral corpus (v95-6i) still had these leftovers:

- pad clauses (`pad 0xNN`, `pad(k: 0xNN)`, `.pad(k, 0xNN)`) on primitives that do not read
  those bytes;
- 3,541 `#[slot(N)]` pins;
- 8,243 uninitialized `let x: T;` declarations, many at the top of a function, far from
  their first write;
- 1,279 labelled blocks (`'b: { .. break 'b; .. }`), 1,194 of them outside `raw { }`.

Each item below was tried on all 1,191 objects. What follows was kept. §4 lists what was
measured and dropped.

## 2. Decision

### 2.1 Pads (item 1)

The behavioral translation already writes no pad where a primitive has a high-level form
(`Translator::pads`). A pad clause survives in two cases. Either its statement is `raw` for
another reason (garbage operands, dropped extras, a loop body written raw as a whole), or
the identity restore (`pads_for_identity`) put it back because it makes the tree
`Identical`. None of the pads left came from `forced_raw`.

The new `drop_pads` pass offers one deletion per pad clause left, but only in trees reported
`Equivalent`. A tree reported `Identical` keeps its pads, because they are what make it
identical. This is the existing behavioral policy, and
`behavioral_mode_keeps_pad_bytes_that_make_a_tree_identical` tests it. With a clause
deleted, the compiler writes its default byte. The checker keeps a deletion only where the
tree is proven to behave as before: a byte the primitive reads changes what it does, and
that deletion is refused.

### 2.2 Pins: per-tree blame in the bisection (item 2)

A trace of every unpin candidate (each pin, each bare pinned declaration, each dead local)
across the corpus showed why 3,541 pins survived Wave 6H. Most of them never got a fair
proof:

| Outcome (v95-6i code, full corpus) | whole decl | pin | dead local | sink (`scope_lets`) |
|---|---:|---:|---:|---:|
| kept | 1,975 | 5,599 | 2,042 | 6,519 |
| left in the bisection when its 12 builds ran out | **2,578** | 54 | 50 | **1,125** |
| refused by the checker | 82 | 1,050 | 2,025 | 503 |
| dropped for a lint growth in its tree | 45 | 231 | 185 | 234 |
| not offered: the lint would report the local unused | | 4,443 | | |
| not offered: another new finding in its tree | | 1,126 | | |

The budget losses had one cause. `behavioral_fixes_in` tries every tree's next chunk in one
joint build. When that build failed, every tree's one-fix chunk was moved to a queue tried
**one fix per build**, and only after the per-tree bisection had finished. A single fix that
does not build in a 300-tree object therefore cost almost every other tree its fixes.

The fix: when a joint build fails, read the build error. If it names a tree (an `.air`
error's tree, or the tree holding a front-end error's line), only that tree's chunk is split
(or, a single fix, tried alone later), and every other tree goes again unchanged. An error
that names no tree falls back to the old split. The bisection's budget (12 builds) is
unchanged.

Two sources produced most of the failing fixes, and both are now gone:

- **The whole-declaration unpin offered declarations that still had writes.** The lint
  also calls a local unused when its tree only writes it, but dropping its declaration
  leaves the writes undeclared. That pass now keeps only declarations its tree names
  nowhere else, the check the dead-locals pass already makes (`dead_local_fix`). The
  written ones go to the dead-locals pass, which removes them with their writes.
- **A sunk declaration fused onto a write whose value is not an `i16`** (`let x = sim.id;`)
  is no longer an `i16` local, and a primitive taking an `i16` local
  (`FindLocation::local(x)`) refuses it. A fused `i16` declaration now keeps its `: i16`
  when a call takes the local bare (`f(x)`, `.local(x)`).

On the three largest social-interaction objects, scope-sink budget losses fell from 358 to
18 (kept: 183 → 517), and whole-declaration budget losses fell from 201 to 0 (kept: 90 →
479).

Three more fixes came from the one object whose pins rose in the first full run (67 → 166,
the corpus total only −5):

- **A lint finding on a comment line is in the tree below it.** The size `allow` that
  `write_frame_allow` writes sits between a tree's attributes and its `fn` line. An
  attribute's tokens carry the tree *before* it, so `gated_findings_in` blamed the previous
  tree when the `allow` went stale. The unpin pass then kept that innocent tree's pins, the
  real tree's pins still made the `allow` stale, and the whole file's pin pass was given up.
  A finding on a line with no token now belongs to the tree of the next token.
- **A size `allow` that pins kept in force becomes its note once they go.** Dropping a tree's
  pins can bring it back inside `frame_headroom`'s limits. Before, the stale `allow` counted
  as a new finding and the tree kept every pin. In behavioral mode, the candidate text now
  turns each stale size `allow` into its plain note (`stale_size_notes`, the rewrite
  `loop_allows` already makes), both in the unpin pass's lint rounds and in
  `behavioral_fixes_in`'s final lint check. Only an `allow` that suppresses nothing changes,
  so no finding is hidden.
- **The whole-declaration pass keeps one declaration, not the whole tree, for a
  `separate_let_init`.** Dropping every bare layout declaration between `#[slot(0)] let a: i16;`
  and `a = v;` puts the two side by side, and the lint grows. That tree used to keep all its
  declarations. Now the first dropped declaration after the reported `let` is kept, and the
  lint rounds repeat.

The pins still left are the ones the checker refuses. Most of those refusals (`$Local`
string tokens that may format the frame, expression or trace divergence after a frame
move) are verifier limits, outside the lifter's scope. Others are pins whose removal makes
the lint report `uninitialized_local_read` or `separate_let_init` in the tree; those are
genuine findings, so the pin stays.

### 2.3 Declarations: pinned and temp-bound sinks (item 3)

`scope_lets` (Wave 6C-2) moved only `let [mut] x: i16;` with no attribute. It now also
moves:

- a declaration whose `#[slot(N)]` pin is on the same line. The pin moves with it, so the
  local keeps its slot. Fused onto its first write, it reads `#[slot(N)] let x = v;`.
- a declaration whose `#[temp(k)]` binding is on the line before. The binding moves with
  it, re-indented.
- any one-word type. A fused declaration of another type keeps that type
  (`let o: ObjectId = v;`).

Any other attribute still stays in place. Two statement pairs are one to the later
rewrites, so a declaration whose first use is the second lands before the first:

- a walk's reset `stack_obj = 0;` and its loop `while SetToNext::X(..).step(..)`, which
  `cursor_walks` writes as `for obj in SetToNext::X(..)`;
- a cursor move `stack_obj = o;` and a statement `cursor_targets` can write with `.on(o)`:
  an expression, an `if`, a `return` or a `let _ =` whose chain starts with a primitive
  acting on the cursor's object (`PushInteraction`, `GoToRelative`, `Route`, `Rel`,
  `look_towards`, `notify_out_of_idle`).

The move may be bare or in `unsafe { }`. After any other cursor move the declaration still
lands next to its use, so it can fuse with an assignment or fold into an `if`. The pass
already ran before Wave 6I's `let_branch_inits`, so each new sink in front of an `if` /
`match` can now fold.

### 2.4 Labelled blocks (item 4)

The structure lift writes a forward jump to a region's end as `'b: { .. break 'b; .. }`.
In a statement list whose end runs on to the block's end, `if C { X; break 'b; }` followed
by the rest `R` is exactly `if C { X } else { R }`. With no `X` it is `if !C { R }`, and a
run of such guards joins with `&&`. The new `label_blocks` pass rewrites these guards. It
works on the block's own body and, recursively, on the arms of an `if` / `else` chain that
ends such a list. A block that no `break` names afterwards loses its label and is dedented
into the list around it. Inner blocks are rewritten first, then the whole block.

A joined test lowers to different nodes than the separate guards, so the rewrite is
behavioral only. These stay as they are:

- a block inside `raw { }`;
- a block whose body declares a local that the dedent would leave in scope after it;
- a test spread over lines;
- a block whose `break` is in a loop.

The pass runs before the behavioral `else if` merges and negation flips, which tidy what it
writes.

## 3. Results

Full 1,191-object lift (`-j4`, toolchain 1.99.0), v95-6i → v96-7b2.

Behavioral corpus:

| Measure | v95-6i | v96-7b2 | Change | Item |
|---|---:|---:|---:|---|
| pad clauses | 235 | 33 | −202 | 1 |
| lines holding a pad clause | 146 | 24 | −122 | 1 |
| `#[slot(N)]` pins | 3,541 | 3,388 | −153 | 2 |
| uninitialized `let x: T;` | 8,243 | 5,486 | −2,757 | 3 (and 2) |
| `let x = if ..` | 192 | 206 | +14 | 3, via Wave 6I's fold |
| `let x = match ..` | 47 | 56 | +9 | 3, via Wave 6I's fold |
| labelled blocks | 1,279 | 900 | −379 | 4 |
| `for obj in SetToNext::..` walks | 802 | 803 | +1 | (kept, §2.3) |
| cursor targets `.on(o)` | 3,382 | 3,397 | +15 | (kept, §2.3) |
| lines | 857,451 | 851,432 | −6,019 | all |
| `raw { }` blocks | 869 | 869 | 0 | |
| check-corpus warnings | 7,013 | 7,013 | 0 | |

- Verdicts are unchanged: 2,399 identical and 23,807 equivalent (26,206 of 26,206
  proven), with 0 inconclusive, 0 omitted and 0 different.
- Pins fell in 28 files (−155) and rose in one (+2, from a single tree whose pins the
  checker refuses once its declarations move).
- An intermediate full run, without the fixes from the end of §2.2 or the review fixes,
  showed the attribution split: there, items 2 and 3 alone reached 5,536 declarations and
  3,536 pins. The lint attribution, the stale size notes and the `separate_let_init` keep
  take the pins from 3,536 to 3,388.
- The behavioral lift with check-corpus took 12 min 7 s, against 12 min 11 s for v95-6i.

Strict corpus: the text is identical to v95-6i (`diff -r` is empty). Verdicts are 24,278
identical, 1,917 equivalent, 10 inconclusive, 1 omitted and 0 different, the same as before.
check-corpus is unchanged at 8,399 warnings.

## 4. Tried and dropped

- **A larger bisection budget.** With the per-tree blame in place, few candidates are left
  when the 12 builds run out, so more builds would buy little.
- **Fusing `separate_let_init` growth in the unpin and dead-local passes.** Dropping a pin
  or a dead local can leave a `let x: T;` next to `x = v;`, and the lint then grows. Fusing
  in the same fix would need the type rules of §2.3 in three more places for about 340
  trees. The pin stays instead (the whole-declaration pass keeps just the one declaration
  that separates them, §2.2), and the later sink fuses what it can.
- **Splitting a local's live ranges.** Some top-of-function declarations stay because the
  local is used in two separate regions (each region assigns it first). Giving each region
  its own binding is a rename, not a sink, and was left out.
- **`#[temp(k)]` declarations that look far from their uses.** Of those left in a 42-object
  sample, every one was already in the narrowest block holding its uses. A metric that
  counts "not adjacent to the first use" over-reports them.

## 5. Verification

- Full 1,191-object relift in both modes. check-corpus on each reports 0 check failures,
  0 unformatted files, 0 fmt errors, 0 files with lint errors and 0 `--fix` diffs.
- open-pack: the build is byte-identical to `main`'s, `test` passes 604 of 604, and
  `verify` reports 0 violations.
- `cargo +1.99.0` at `-j4`:
  - `test -p sims-antics-lift`: 204 unit tests and 1,391 integration tests pass;
  - `clippy --workspace --all-targets -D warnings` is clean;
  - `fmt --check` is clean;
  - `RUSTDOCFLAGS="-D warnings" doc --locked -p sims-antics-lift --no-deps
    --document-private-items` is clean.
- `scripts/check_repository.py --history HEAD`: 0 violations.

## 6. Tests

- `decompile/pads.rs`: each clause form becomes a candidate (`pad 0xNN`, `pad(k: ..)`,
  `.pad(k, ..)`). A field named `pad`, a function `.._pad`, a string, a comment and a
  malformed hex stay.
- `decompile/label_blocks.rs`: a join of guards (`if a <= 1 && b > 1 { .. } else { .. }`), a
  guard with statements (`else` / `else if` chain), a guard in an arm of the final chain
  (`} else if !g() {`), a `break` in a loop (the label stays), and the refusals (a `let` in
  the body, a multi-line test, `raw`).
- `decompile/let_scopes.rs`: a pinned declaration moves with its pin and fuses; another type
  keeps its type when fused; a local passed bare keeps `: i16`; a `#[temp(k)]` binding moves
  with its declaration; any other attribute stays; a declaration lands before a cursor
  walk's reset, not between it and its loop (`a_declaration_lands_before_a_cursor_walk_s_reset`),
  and before a cursor move, not between it and the primitive that reads it, while a
  statement after a move that no `.on(o)` takes still gets the declaration fused
  (`a_declaration_lands_before_a_cursor_move`).
- `decompile/idioms.rs`: a build error blames a line only when all of its tokens are one
  tree's; a finding on a comment line is in the tree the comment is over.
- `decompile/unpin.rs`: a declaration the dropped lines leave over its assignment is named;
  a size `allow` that suppresses nothing becomes its note.
- `decompile/pads.rs` and `decompile/label_blocks.rs` also cover each review finding of §7.
- Three integration expectations change. All three describe the behavioral lift's final
  text, which these passes now improve:
  - `raw_code_keeps_its_own_syntax`: the behavioral lift writes `#[slot(0)] let slot_0 = p0;`;
    the pin stays.
  - `a_spelling_given_after_the_lift_converges_keeps_its_pad_bytes_beside_ones_left_out` and
    `a_construct_written_raw_forgets_the_pads_its_discarded_text_left_out`: these `Equivalent`
    trees still converge with the pads (same proof and 0 raw statements as before), and the
    pad pass then drops each pad the checker proves nothing reads.

## 7. Review

One review round. Six findings, all fixed, each with a test:

1. **Pads in strings.** An escaped quote (`"\""`) fooled the odd-quote check, so a
   `.pad(..)` inside a later string on the line could be deleted. `pad_fixes` now takes only
   `pad` words the lexer reads, so strings and comments are never searched. A `raw { }`
   body is one opaque token, so its words are scanned with the `.air` lexer's own string
   and comment rules (`a_raw_body_is_read_as_air`).
2. **Exponential label recursion.** `rewrite_inner_blocks` walked every labelled block in its
   lines, and each `rewrite_block` walked its own inner blocks again. Thirty nested blocks
   that do not rewrite meant 2^30 walks. Now only the outermost blocks are walked, and each
   one's rewrite handles the blocks inside it, so each block is rewritten once
   (`deep_nesting_rewrites_each_block_once`).
3. **Blame by a line's first token.** A line can close one tree and open the next, so
   blaming the tree of the first token could pick the wrong tree and starve the right one's
   fixes. A build error now blames a line only when all its tokens belong to one tree, and
   otherwise falls back to the old split.
4. **`raw { }` in the recursion.** The recursion found labelled blocks inside `raw { }` that
   the top level skipped. `rewrite_inner_blocks` now applies the same raw mask.
5. **`#[slot(N)] let` in a dedented body.** The scope check looked only for lines starting
   with `let `, so dedenting a body could widen the scope of `#[slot(0)] let x`. A statement
   that opens with an attribute now also refuses the dedent.
6. **A comment between pin and `let`.** `#[slot(2)] /* .. */ let x: i16;` lost its comment
   when sunk. The sink now moves a same-line pin only when nothing but blanks separates it
   from `let`.

A coordinator check of the first behavioral relift found one more regression: 22 cursor
walks (`for obj in SetToNext::..`, 802 → 780 across 18 files) had stayed `while` loops,
because a pinned declaration was sunk between the reset and the loop. The same sink also
parted three cursor moves from their primitive (`.on(o)` 3,382 → 3,379). A first fix
landed every declaration before any `stack_obj = o;`. That brought both back but cost 511
fused declarations and 23 `let x = if` folds wherever the move did not feed a target. The
rule in §2.3 is the narrow one: the landing moves up only for a walk's loop or for a
statement that `.on(o)` can take. Final counts: 803 walks (no file has fewer than before), 3,397 targets (none
fewer), and the `let` numbers above are unchanged by the fix.
