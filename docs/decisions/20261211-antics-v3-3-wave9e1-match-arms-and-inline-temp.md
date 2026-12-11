# `sims-antics`: `.antics` v3.3 Wave 9E-1: One-Line Match Arms and a `let`'s Binding Attribute on Its Line

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:** `v2/fmt.rs` only. `one_line_block` (was `one_line_unsafe`),
    `Frame::LineBlock` (was `Frame::UnsafeLine`), `line_block_fits` (was `unsafe_line_fits`)
    and the new `Printer::joins_let_attrs`.
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave9e1_match_arms_and_temp.rs` (new).
    In `sims-antics-lift` and `sims-antics-lint`, 29 expected strings in 15 test files now
    spell the new layout. They are text only, approved by the coordinator. No `src/` file
    of either crate changes.
  - **Open-pack:** two hand-written sources take the new layout. Their built bytes are
    unchanged.
- **Not in scope:** the lift's passes and the lint rules (Track A), the parser, the verifier.
- **Builds on:** the one-line `unsafe { stmt; }` block and `format_v2_source_expanded` of
  [`20261211-antics-v3-3-wave9d1-unsafe-fmt-and-parser.md`](20261211-antics-v3-3-wave9d1-unsafe-fmt-and-parser.md).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| One-line `pat => { stmt; }` | **Kept** (section 2): 4,927 arms in `beh`, 1,324 in `strict`. |
| `pat => stmt,` without braces | **Not a formatter change** (section 3). |
| `#[temp(k)] let ..` on one line | **Kept** (section 4), with `#[slot(k)]` and `#[stack_obj]`. |
| Lines | `beh` 801,779 → 786,301 (−15,478), `strict` 926,600 → 920,117 (−6,483). |
| Bytes, lints | IFF, WAV and PACK identical; `lint` diagnostics identical (section 5). |

## 2. One-line match arms

`format_v2_source` prints a match arm's block on one line, `0 => { self.n = 2; }`, under
exactly the conditions Wave 9D-1 set for `unsafe { stmt; }`. The rule is the same function,
`one_line_block`, which now accepts `=>` before the `{` as well as `unsafe`:

- the block holds one statement, ending at its `}` (the only `;` in it);
- no brace, raw block or attribute is inside it (no nested `if`, `match`, loop, `let ..
  else`, closure body or one-line `unsafe` block);
- no group inside it breaks over lines;
- no comment sits between its `{` and the end of the line after its `}` (and the `,` it
  takes);
- no own-line `antics-lint: allow(..)` directive covers the arm's line;
- the line, with its indentation and a `,` after `}`, is at most 100 characters.

A block whose last item is a value, not a statement (`0 => { self.g() }`), keeps its
lines. Short arms that are already brace-less (`1 => 4,`, 1,111 in `beh`) are unchanged.
The idempotence argument of Wave 9D-1 section 3 holds as it stands. Every condition except
the width and the directive is a fact the output keeps. The width and the directive depend
only on what precedes the arm on its line and on the lines above.

A comment after a one-line arm's `}` moves inside it, after `{`, as for every one-line
block. A multi-line arm with a comment after its `}` stays as written.

## 3. Brace-less arms are a token change

The parser accepts a statement arm without braces (`1 => x = 2,`, `_ => return false,`,
`0 => f(),`: `parse_short_arm`), so `0 => { x = 2; }` has a shorter spelling. The
formatter does not write it, because it changes tokens (`{`, `;`, `}` become `,`). Every
format call checks that it does not change tokens. An arm without `;` can also become the
arm's value (`_ => f() }`), so dropping the braces is not purely a matter of layout. If
that spelling is wanted, it belongs to the lift or to a lint fix.

## 4. A `let`'s binding attribute on its line

`#[temp(k)]`, `#[slot(k)]` and `#[stack_obj]` directly before `let` share its line
(`#[temp(0)] let roll = random(100);`, `#[stack_obj] let Some(o) = .. else {`) when:

- every attribute from the line's start to `let` is one of the three;
- no comment sits between the attributes and `let`;
- no own-line `antics-lint: allow(..)` directive covers the attributes' line (on one line it
  would cover the `let` too);
- the `let`'s first line ends within 100 characters, with no block comment in it (a
  trailing line comment is not counted).

Otherwise the `let` keeps the line the source gave it, which is how `#[slot(k)] let` was
already kept on one line everywhere. That keeps two existing `#[slot(k)] let ..` lines
wider than 100 characters as they are. A `#[stack_obj]` before an `if` or loop, and a
`#[temp(k)]` before a range `for`, are not `let`s and keep their lines. The width
depends only on the attribute's line, which no choice here changes, and on the `let`'s own
first line, so a second pass makes the same choice.

In the corpus this joins 5,623 of 5,644 `#[temp(k)]` lines in `beh` and 3,727 of 3,733 in
`strict`, all 1 + 108 `#[stack_obj] let` lines, and one `#[slot(0)]` line in open-pack.
The 27 left are `let`s too wide to join.

## 5. Lint and lift

The lift's line passes see `format_v2_source_expanded`, which keeps the old layout for both
rules. Its output still leaves through `format_v2_source` in `decompile/ladder.rs`, so lifted
files are in the new layout.

Lint rules read the parsed file. The ones that read the text were checked against the new
layout:

- `collapsible.rs` compares the text before `let` with `#[temp(k)]` after `trim_end`, so
  either layout matches.
- `temp_binding.rs` writes `#[temp(k)]\n<indent>let ..`. `lint --fix` formats after its
  edits, so its output is in the new layout.
- `common_tail.rs`: the case below.

On both reformatted corpora, `lint --json` gives the same diagnostics as on the originals:
the same file, rule, severity, message, help and fix. That is `beh` 1,936 and `strict`
3,193. `check-corpus` finds 0 files that `lint --fix` would change.

**Residual (Track A).** `hoist_common_tail` leaves alone "a `T` that shares its line". A
one-line arm's statement shares its line with `pat => {`. With some arms multiline, the
rule loses its machine-applicable fix: it cannot empty `0 => { return true; }`, where the
expanded layout gives `0 => {}`. When every arm is one line (`0 => { self.n = 2; }` and
`_ => { self.n = 2; }`), it reports nothing. Its fix stays byte-checked when it fires. No
lifted file or open-pack object has such a match, because the lift's hoist rounds read the
expanded layout. The rule therefore reports the same on every corpus. Teaching
`common_tail::own_line` and its arm edit to read a one-line arm, as Wave 9D-1 did for
`unsafe { S }`, is a follow-up for `sims-antics-lint`. This wave leaves lint source
untouched.

## 6. Directive reach

An `antics-lint: allow(..)` directive covers lines, so neither rule may move a statement
into or out of one's reach. The printer follows the linter's own reading:

- An own-line directive covers the next line holding code, past comment-only lines
  (`/* .. */` included). The printer notes it when it writes the directive and binds it to
  the next code line it starts. That line keeps a multiline arm, and does not join a
  binding attribute.
- Only `// antics-lint: allow(..)` (or `///`) counts. `//!` and other `antics-lint:` notes
  do not, so they do not block either rule.
- A directive at the end of the `let`'s line covers that line alone. The attribute stays
  on its own line, where a diagnostic at the attribute is reported.

A review stress-tested the match-arm grammar and the binding rule on 62,600 synthetic
inputs: commas, final arms, ranges, `A | B`, value matches, closures, `on_drop`, nesting,
comments at each position, and the 100/101-column boundary. All passed the token and
comment self-checks, reparsed, and were idempotent. It found the three directive cases
above, which are now fixed with regression tests, and the residual in §5.

## 7. Verification

- **Formatting.** `fmt` on copies of the Wave 9D-1 relift (`cache/track8/v112-9d1`, `beh`
  and `strict`) and on open-pack, then `fmt --check` on the result: rc 0 on all three, so a
  second pass changes nothing. Lines: `beh` 801,779 → 786,301, `strict` 926,600 →
  920,117.
- **Bytes.** IFF, WAV and PACK hashes of the reformatted trees match the originals (33,208
  lines). Four `.air` texts (`beh` and `strict`, two files each) differ only in the
  let-chain label, which encodes the source line (`'__l_0let_chain_525_9_1` → `_524_9_1`).
- **Corpus checks.** `check-corpus` on `beh`, `strict` and open-pack: 0 failures, 0
  unformatted, 0 files `lint --fix` would change. Warnings match the originals file by file
  (`beh` 6,937, `strict` 8,391, open-pack 0).
- **Gates.** `cargo fmt --check`, workspace `clippy -D warnings`, both doc builds, the
  `sims-antics`, `sims-antics-lift`, `sims-antics-lint` and `sims-antics-verify` suites,
  and the open-pack specs pass.
