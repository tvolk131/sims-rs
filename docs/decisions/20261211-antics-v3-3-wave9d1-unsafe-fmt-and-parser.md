# `sims-antics`: `.antics` v3.3 Wave 9D-1: Bare `unsafe { expr }` Values and the Compact Formatter Layout

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:** `v2/parser/stmts.rs` (`at_unsafe_try`, `continues_value`,
    `UNSAFE_BLOCK_ENDS_STMT`), `v2/fmt.rs` (`Frame::UnsafeLine`, `one_line_unsafe`,
    `unsafe_line_fits`, `under_lint_directive`, `ends_item_attrs`,
    `format_v2_source_expanded`) and `v2/mod.rs`.
  - **Lift (call sites only):** `decompile.rs`, `decompile/polish.rs`, `decompile/late_forms.rs`
    and `decompile/for_mut_walks.rs` format between passes with `format_v2_source_expanded`
    (section 5).
  - **Lint:** `cursor_handle.rs` `line_insert` binds a cursor read inside a one-line block,
    and `common_tail.rs` (`own_line`, `statement_line`) reads an `unsafe { .. }` block of one
    statement as one line in either layout (section 5).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave9d1_unsafe_and_fmt.rs` and
    `sims-antics-lint` `tests/integration/v3_3_wave9d1_lint.rs` (new); seven lift snapshots
    take the one-line spelling, and the late-forms test helper formats as the pipeline does.
- **Not in scope:** the lift's passes and the other lint rules (Track A), the verifier,
  `sims-vm`, `docs/roadmap.md`. No corpus file is rewritten here, and the open-pack sources are already
  in the new layout.
- **Builds on:** the `unsafe { expr }` tail and `unsafe { expr }?;` statement of v3.2
  (Waves 6D-2B-Prep and 6G-1), and the token-reflow formatter of
  [`20261123-antics-v2-fmt-and-decompiler.md`](20261123-antics-v2-fmt-and-decompiler.md).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| Bare tail `unsafe { expr }` | **Already parsed** (section 2). All 308 `(unsafe { .. })` sites of the Wave 9B-2 relift (307 `beh`, 1 `strict`) build the same IFF, WAV and `.air` without their parentheses. Track A's Wave 9C-2 already lifts them bare, so the 9C-2 relift has none. |
| `unsafe { expr };` | **Kept** (section 2): the expression statement, as in Rust. |
| An operator after a statement block | **A clearer error** (section 2). |
| One-line `unsafe { stmt; }` | **Kept** (section 3): 27,806 lines fewer in `beh`, 26,078 in `strict`. |
| `#[ret(..)]` on its own line | **Kept** (section 4): every attribute before a `fn` with a body ends its line. |
| The lifter's line passes | **`format_v2_source_expanded`** (section 5) keeps the old layout for them. |

## 2. `unsafe { .. }` as a value and as a statement block

At the start of a statement, `unsafe {` opens either a value (`unsafe { expr }`) or a block of
statements. The parser decides from the braces' contents and from the token after `}`. The
braces hold one expression when no `;` sits directly inside them and no statement keyword,
label, attribute or raw block opens them. Such braces are a value when `}` is followed by:

| After `}` | Reading | Since |
| --- | --- | --- |
| the block's `}` (or the tree's `dead_nodes` footer) | the block's tail value | v3.2 |
| `?` | the statement `unsafe { expr }?;` | v3.2 Wave 6G-1 |
| `;` | the expression statement `(unsafe { expr });` | this wave |

Everything else is a block of statements, as in Rust, where a block-like expression at the
start of a statement ends it. A `;` or an operator directly after its `}` (`.`, `?`, `+`,
`/`, `%`, `|`, `^`, a comparison, `&&`, `||`, an assignment or a range) was always refused
with a generic message ("expected expression, found Plus"). It is now refused with one that
says how to write the value: all of it inside one `unsafe { .. }`, or the block in
parentheses (`(unsafe { a }) + b`). `-`, `*`, `&` and `!` can start a statement, so they keep
the old message. The check runs between a block's statements, not after every `unsafe { .. }`
statement: a match arm's block may be followed, with no comma, by the next arm's pattern,
which can start with `+` or `..` (`0 => unsafe { s; } +1 => ..`, `..0 => ..`).

Braces opened by a statement keyword stay a statement block, as they have since v3.2, so
`unsafe { unsafe { f() } };` is still refused (`unsafe { f() };` is its spelling).

`unsafe { e };` reads as Rust reads it. It was refused before, so no source changes meaning.
A value with no effect is refused as `(unsafe { e });` is ("expression has no effect as a
statement").

**Corpus check.** Every `(unsafe { X })` in the Wave 9B-2 relift was rewritten to `unsafe { X }`, and
both trees were built with the compiler on `main`. The hashes of every file's `.air`, IFF and
WAV, and the open-pack FAR, match (33,208 lines, 0 differences). All 308 sites are tails, so
the parser needed no change for them.

## 3. One-line `unsafe { stmt; }` blocks

`format_v2_source` prints an `unsafe { .. }` block of statements on one line,
`unsafe { call_with_temps!(self.f(sim))?; }`, when:

- it holds one statement, ending at its `}` (the only `;` in it);
- no brace, raw block or attribute is inside it, so no nested `if`, `match`, loop, `let ..
  else` or closure body;
- no group inside it breaks over lines;
- no comment sits between its `{` and the end of the line after its `}` (and the `,`, `;`
  or `)` it takes);
- no own-line `antics-lint: allow(..)` directive covers its line (the next line of code):
  on one line, the directive would cover the statement too;
- the line, with its indentation and any `,` / `;` / `)` after `}`, is at most 100
  characters (`MAX_WIDTH`).

Every other block keeps its lines. Each condition but the width and the directive is a fact
about the tokens and comments, which the output keeps. The width and the directive depend
only on what precedes `unsafe` on its line and the lines above, which no choice of this block
changes. So a second pass makes the same choice.

A comment after a one-line block (`unsafe { x = 1; } // why`) is moved inside it, after `{`,
as for any other one-line block the formatter breaks (`if c { return; } // why`). So an
`antics-lint: allow(..)` in it keeps covering the statement's line. A multi-line block with a
comment after its `}` stays multi-line.

For every rule that reads an enclosing frame, the new frame (`Frame::UnsafeLine`) counts as a
block. This covers whether a group breaks, whether an `unsafe { expr }` value fits inline,
and blank lines between members. The printer turns it back into a block when the line is
too wide, so nothing outside it depends on the width check.

## 4. A `fn`'s attributes end their line

The last attribute before a `fn` (or `pub fn`) that has a body now ends its line, so
`#[ret(temp = 0)] fn f(..) {` becomes two lines, as `#[bhav(..)]` and `#[interaction(..)]`
already are. No blank line is kept between them, with or without a comment between them
(`#[bhav(..)] // why`). A declaration (`#[id(300)] #[ret(temp = 0)]
fn f(..) -> i16;`, in an `extern mod`) keeps its one line. In the corpus this moves the 602
`#[ret(..)]` attributes of bodied `fn`s.

## 5. `format_v2_source_expanded`

The lifter runs `format_v2_source` between passes. Several of those passes rewrite the text
line by line and look for a line that is exactly `unsafe {`:

- `decompile/late_forms.rs` (two passes)
- `decompile/branch_polish.rs`
- `decompile/sprite_indexes.rs`
- `decompile/tidy.rs`
- `decompile/unpin.rs`

`format_v2_source_expanded` is the same formatter with both new rules off, which is the
layout before this wave: one internal flag, no second printer. The lifter's six formatting
calls between passes (`decompile/polish.rs` three, `decompile/late_forms.rs` two,
`decompile/for_mut_walks.rs` one) use it, so those passes see the lines they match. The
lifted text leaves through `decompile/ladder.rs`, which still calls `format_v2_source`, so
every lifted file is in the canonical layout.

A full relift (both modes) against the Wave 9C-2 relift gives the same verifier verdicts
(`beh` 2,401 identical and 23,805 equivalent; `strict` 24,278 identical, 1,917 equivalent,
10 inconclusive, 1 omitted, 0 different), the same per-object summaries and raw statement
counts, and a clean `check-corpus` in both modes (0 failures, 0 unformatted, 0 files that
`lint --fix` would change). Formatted with this wave's formatter, the two relifts differ only
by hoisted branch tails (below): 31 `beh` files (801,957 → 801,779 lines) and 15 `strict`
files (926,654 → 926,600). Their `strict` IFF and WAV hashes match. Warnings are the same in
`beh` (6,937). In `strict` there are 4 more (8,387 → 8,391), all `stale_lint_allow` in one
file: the hoists there remove a negated comparison, but the lifter keeps the file's
`allow(negated_comparison)` directives because dropping them would expose other findings.
Track A can take that up.

`lint --fix` formats once, after its edits. Its `cursor_handle` fix (`--cursor-handles`)
inserts `let obj: Object = stack_obj;` on the line before a statement, which a one-line
block's statement does not start. `line_insert` now puts it right before such a statement,
after its `{` or `;`, and the fix's formatting lays the block out on its lines. The byte
check gates it as before.

`hoist_common_tail` hoists a branch's last statement only where it has a line to itself, and
already took a one-line `unsafe { .. }`. In the canonical layout a branch ending in
`unsafe { temp[0] = x; }` is such a line, so the lint now found byte-checked hoists in 28
lifted files (32 sites) that the lifter's hoist rounds, reading the expanded layout, had
never seen: `lint --fix` would have changed them. `own_line` now reads a block of one
statement written over three lines (`unsafe {` / `S` / `}`, no comment) as the one-line
`unsafe { S }`: the lint finds the same hoists in either layout, and the lifter's existing
rounds take them.

## 6. Verification

- **Formatting.** `fmt` on copies of the Wave 9C-2 relift (`beh`, `strict`) and open-pack,
  then `fmt --check` on the result: rc 0 on all three, so a second pass changes nothing.
  Lines: `beh` 829,763 → 801,957, `strict` 952,732 → 926,654. Open-pack is unchanged. No
  one-line block passes 100 characters.
- **Bytes.** IFF, WAV and PACK hashes of the reformatted trees match the originals (33,208
  lines). Four `.air` texts differ only in a let-chain desugar's label
  (`'__l_0let_chain_526_9_1` → `_525_9_1`), which names the source line and column of its
  `let`. With the label's numbers masked, the `.air` is identical. The new compiler on the
  original trees matches the old one on every line.
- **Checks.** `cargo fmt --check`, workspace `clippy -D warnings`, both doc builds
  (`-D warnings`, with and without private items), and the `sims-antics` (147 + 728),
  `sims-antics-lift` (350 + 26 + 1,398), `sims-antics-lint` (10 + 589) and
  `sims-antics-verify` (111 + 191) suites pass. The 515 open-pack specs pass and
  `check-corpus` on open-pack is clean. One external review: its match-arm, comment,
  directive, attribute-comment and cursor-handle findings are fixed above. A nested
  `unsafe { unsafe { f() } };` stays refused (section 2).
