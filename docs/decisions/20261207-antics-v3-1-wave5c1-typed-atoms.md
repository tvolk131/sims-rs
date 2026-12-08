# `sims-antics`: `.antics` v3.1 Wave 5C-1: Typed MIR Atoms

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Atoms** (§2.1): `v2/mir/atom.rs` (new, replaces `v2/mir/code.rs`), `v2/mir/typed.rs`,
    `v2/mir/raw_region.rs`.
  - **Emission sites** (§2.2): `v2/lower/{callable, direction, expr, inline, match_lower,
    scope}.rs`, `lower/cond/*`, `lower/stmt/*`, `lower/builders/*`.
  - **Typed scans** (§2.3): `v2/mir/{frame, liveness, entry_save, effects, option_alias}.rs`,
    `v2/opt.rs`, `v2/lower/{stmt, trees, tree, air_module, air_text}.rs`.
  - **Deleted** (§2.4): `parser::LineParser` (`parser.rs`), `lexer::tokenize_shared`
    (`lexer.rs`), `v2/mir/code.rs`, `mir::events_text`.
- **Builds on:** [Wave 5B-4](20261207-antics-v3-1-wave5b4-direct-emission.md), whose §6
  "Atom typing" and text-scan items this wave does. The rest is Wave 5C-2 (§6).
- **Policy:** as in 5B-3 and 5B-4, `.air` text may differ but must stay valid `.air`. The
  invariant is the compiled output: the IFF, WAV and FAR bytes of all 2,382 v78 files, the 27
  open-pack objects and the open-pack FAR. Corpus warnings, failures and tests must not
  regress.

## 1. Problem

After 5B-4, lowering wrote MIR events, but each instruction and condition was still a
`Code<F>`: its `.air` spelling, parsed on first use by `parser::LineParser` (memoized per
spelling). So:

1. **Lowering built spellings with `format!`.** 101 `inst(&format!(..))` sites, 106 header
   sites (`open_if` / `else_if` / `open_while`) and the operand-formatting helpers wrote
   strings that a parser then read back.
2. **The passes read text.** `out_operand_write_with` read its literal from text,
   `unread_entry_save_line` checked the printed body, and `counter_only_read` /
   `air_writes_cell`, `canonical_locals` / `differing_statement` and `names_token` scanned
   `events_text`, the events printed as `.air`.
3. **Workarounds for the text path:** `LineParser`, `tokenize_shared` and the per-form
   memos of `code.rs`.

## 2. Decision

### 2.1 Atoms are typed forms

`v2/mir/atom.rs` replaces `Code<F>`:

- **`Opnd`** is an operand: a named local, an `i16` literal, a cell (`scope`, index, and the
  spelling it prints as: `temp[0]`, `my.attr[2]`, `stack.motive.fun`, ..), a `bcon.Name`,
  or `Raw` text for anything else.
- **`InstForm`**: `Let { name, init }`, `Assign { lhs, op, rhs }`, `Return`, `Break` /
  `Continue` (with an optional label), `Call(Call)` and `Text`.
- **`CondForm`**: `Compare { not, lhs, op, rhs }`, `Call { not, call }` and `Text`.
- **`Call`** is a primitive call: `name`, positional `args` and `keyed` args
  (`animate(clip: 2, .., local: x)`).

A typed atom writes its spelling and its token stream through one `Writer`. It builds its
`ast::Stmt` / `ast::Condition` directly. A `Text` atom, a `Call`, and a form holding a `Raw`
operand read their facts (tokens, statements, modelled-ness) from the spelling, memoized
per spelling (`Text::facts`). A call reads as its primitive's own syntax, which only the
parser knows.

The spelling stays an atom's identity: atoms compare, order and hash by it, since the
passes' tables and the finish memo's digest are keyed by it. One `spelled!` macro gives
`Inst`, `Cond` and `Text` those traits.

`Inst::new(text)` / `Cond::new(text)` read a spelling into a typed form (`read_inst`,
`read_cond`, `Call::read`) only when the form prints that spelling back exactly. Anything
else is a `Text` atom, read as written: `x  := 1;`, `random(x,5);`, `f(a: 1, 2);`. Both are
memoized per spelling across the process, since the result depends on the spelling alone.
So are a typed atom's tokens (`shared_tokens`): they are the tokens `.air` lexes the
spelling to. An atom built from a form (`Inst::set(lhs, rhs)`) is not interned by its
spelling, because two forms can print alike (`Opnd::Raw("x")`, `Opnd::Local("x")`).

Parsing without `LineParser`: `stmts_alone(code)` and `cond_alone(cond)` (`mir/typed.rs`)
parse through `RawCode` (a tree of its own, code from line 2) and move the spans back to
line 1. A condition's column also loses the `if ` the wrapper adds. A body holding a `const`
token is parsed whole, as its printed text, by `whole_body_ast`, since a constant changes
how the lines after it parse.

### 2.2 Emission sites write forms

The 101 `inst(&format!(..))` sites and the 106 header sites write typed atoms:
`Inst::let_`, `Inst::set` / `store`, `Inst::prim` / `prim_from`, `Inst::jump`, `Cond::cmp`,
`Cond::negate`, `swap_exits` and so on. Two `inst(format!(..))` sites remain, both padded
forms that are `Text` atoms (`expr(..) pad 0x..;`, `clear_motive_changes() pad ..;`). The
string `swap_exits` and `negate_air_cond` helpers are gone: `Cond::swap_exits` and
`Cond::negate` work on forms. `format!` calls in `v2/lower/` went from 1,176 to 971. Most
that remain are names, labels and diagnostics, but some still build `.air` (§6).

### 2.3 The scans read forms

- **`out_operand_write_with`** (`mir/frame.rs`) takes a `&Call` and reads the out operand
  and the literal from its arguments: `random`'s first, `animate`'s keyed `local`,
  `relationship`'s keyed `value` with a literal `flags`. A range that may take a draw is an
  operand naming `global` or `scope`. Liveness `out_write` / `cond_effect` and opt.rs
  `collect_out_written` take the call too.
- **`counter_only_read` / `air_writes_cell`** (`lower/stmt.rs`) are one walk,
  `body_uses_cell`, over the loop body's events. It reads typed atoms by their parts.
  `Text` atoms, calls with a raw operand and raw regions fall back to the old text scans.
  Only a statement `idle(cell);` or `random(.., cell);` reads its input. A `from:` argument
  is a read and a `dest:` argument is a write.
- **Entry save** (`mir/entry_save.rs`): a body in the modelled subset is checked on its
  nodes (`modelled_save_unread`). No atom may hold `/*`, no instruction may start with
  `local `, `__self_obj` must be named exactly once, and every named local must be written
  before it is read. Other bodies keep the line check of the printed body.
- **Context probes** (`lower/trees.rs`): `canonical_lines` compares the probes' typed lines
  as (kind, label, tokens). It renames the entry-save names, then `let` / `local` names to
  `__ctx_local_N` by declaration order. A line that does not lex is compared by its
  spelling, and no local is renamed. `same_up_to_locals` and `differing_statement` use it,
  so neither prints `events_text` any more.
- **`names_token`** (`lower/tree.rs`) answers from the header events for `if` / `else` /
  `while` / `true`, and scans line tokens for the rest.
- **`tokenize_shared` users** (`effects.rs`, `option_alias.rs`, `air_module.rs`) now call
  `tokenize`.

### 2.4 Deleted

`parser::LineParser`, `lexer::tokenize_shared` (and its `Arc` import), `v2/mir/code.rs`
(the `Code<F>`, `Form` and per-form memos), `mir::events_text` (now a test helper),
`negate_air_cond`, the string `swap_exits`, the dead `_keep_furniture_shape_import`, the
unused atom helpers (`local_word`, `my_id`, `as_local`, `visit_locals`, `ret`), and the
`check_atoms` environment shadow check. `Inst::check` / `Cond::check`, which compare typed
reads with the spelling's reads, are now test-only. `lexer.rs` is outside this wave's
listed files. It was touched only to delete `tokenize_shared`, which the brief's deletion
list names.

## 3. Tests

New unit tests:

- `mir/tests.rs`:
  - `typed_atoms_read_as_their_spelling`: 18 instructions and 6 conditions read typed and
    print back. Their tokens and statements equal the spelling's (`check`). Six built atoms
    read back equal. Conditions survive `swap_exits` twice. Off-spelling text stays `Text`.
  - `out_operands_read_typed_calls`: `random`, `animate` and `relationship` out operands
    and their literals.
  - `lines_parse_alone_with_their_own_spans`: `stmts_alone` / `cond_alone` spans start at
    line 1, column 1 (line 2 keeps its indent). An extra block or a bad line is `None`.
- `lower/stmt.rs` `typed_counter_scans_match_the_spelling`: for 16 instructions and 6
  conditions, all typed, `counter_only_read` and `air_writes_cell` equal the text scans of
  the spelling.
- `lower/trees.rs` `differing_statement_compares_typed_lines_up_to_locals`: renamed locals
  and the two entry-save names compare equal. A changed value, a missing tail and a
  changed comparison map to the right statement.
- `mir/entry_save.rs` `modelled_save_check_matches_the_line_check`: for seven modelled
  bodies, the typed check equals the line check of the printed body.
- `lower/tree.rs`: the `names_token` test lexes with `tokenize`.

During development, temporary shadow asserts compared every typed answer with the old text
answer over the whole corpus. They are removed.

## 4. Verification

### 4.1 Byte-exact parity

The before build (`f8057c862`, main after #882) and the after build were dumped. The dump
covers 2,382 v78 files (`strict4` and `beh4`) and the 27 open-pack objects plus the pack
FAR. The two dumps (33,208 lines) are identical:

| Output | Same | Different |
|---|---|---|
| IFF (incl. identical errors) | 2,415 | **0** |
| WAV | 28,350 | **0** |
| open-pack FAR + object list | 28 | **0** |
| `.air` text (not required) | 2,415 | **0** |

### 4.2 Speed (release, `--jobs 4`)

Before (`f8057c862`) and after binaries, interleaved. The compile-only dump of all 2,415
files runs 4 threads. Each figure is the best of 10 dump runs and 6 `check-corpus --jobs 4`
runs, over two rounds after the review fixes. Other tracks kept the machine loaded
throughout (load average 30–118), so single runs varied by up to 50 %.

| Benchmark | Before | After | Change |
|---|---|---|---|
| compile-only dump (2,415 files) | 7.09 s | 7.16 s | +1.0 % |
| `check-corpus` v78/strict4 | 26.54 s | 26.60 s | +0.2 % |
| `check-corpus` v78/beh4 | 38.81 s | 36.15 s | −6.9 % (noise) |

There is **no measurable speed win**. Dump and strict4 are flat. The beh4 gain is within
these runs' noise: its single runs ranged from 36 s to 68 s.

A first version was slower. A clean round before the memos of §2.1 measured the dump at
6.95 s before and 7.66 s after (+10 %), and beh4 at 34.62 s before and 38.07 s after
(+10 %). Profiles (macOS `sample`) showed why. `Code<F>` had shared each form per
spelling, while the typed atoms printed their text and tokens once per instance and read
each `Inst::new` spelling again. Memoizing `Inst::new` / `Cond::new` and the typed tokens
per spelling (`shared_tokens`) closed the gap. The review's `agrees` check (§7) parses each
spelling `new` reads once, which `LineParser` did too.

### 4.3 Gates

All pass with `+1.99.0` and `-j4`:

- `cargo fmt --all --check`;
- `clippy --locked -p sims-antics -p sims-antics-lint -p sims-antics-lift
  -p sims-antics-verify --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --locked -p sims-antics --no-deps`, with and without
  `--document-private-items`;
- full tests of the four crates (2,452 passed, 0 failed);
- `check-corpus --jobs 4`: 1,191 files per corpus, 0 check failures, 0 failed. Warnings are
  8,395 (strict4) and 7,264 (beh4), the same as before.
- `python3 -B scripts/check_repository.py --history HEAD`: 0 violations.

### 4.4 Lines of code

`git diff --stat f8057c862 -- crates/`: 50 files changed, 3,157 insertions, 1,112
deletions, **net +2,045** lines. Of that, about 330 lines are new tests (§3). This wave did
**not** reach the net reduction it aimed for.

| Change | Lines |
|---|---|
| `mir/atom.rs` (new: operands, forms, readers, `Writer`, memos, `spelled!` / `line!`) | +1,867 |
| `mir/code.rs` deleted (`Code<F>`, `Form`, per-form memos) | −281 |
| `parser.rs` (`LineParser`) and `lexer.rs` (`tokenize_shared`) | −108 |
| tests (`mir/tests.rs` and in-file tests in `lower/stmt.rs`, `lower/trees.rs`, `mir/entry_save.rs`) | about +330 |
| typed scans (`body_uses_cell`, `canonical_lines`, `modelled_save_unread`) | about +250 |
| emission sites, `typed.rs`, `frame.rs`, `air_text.rs` and the rest | about −13 |

The text these atoms replace was short because the `.air` parser did the reading. A typed
form has to state each operand kind, how it prints, its tokens and its AST. `atom.rs` is
that model. The `format!` sites it removed were one line each, so the emission sites
themselves are about flat. The reduction should come in 5C-2, when the primitive builders,
the text fallbacks and the text-keyed MIR passes (§6) go too.

## 5. Consequences

- A new lowering site writes a typed atom. A spelling it cannot express as a form is a
  `Text` atom, read through the parser like before.
- The passes listed in §2.3 read forms. Text is read only for `Text` atoms, calls, raw
  operands and raw regions.
- Process-wide memos remaining: `TextMemo` for `RawCode` / `RawRegion` reads, the finish
  memo, `Text::facts`, and the `Inst::new` / `Cond::new` / `shared_tokens` memos (§2.1).

What would reopen this: a compiled byte that depends on an atom's spelling rather than its
form, or a typed read (`read_inst`, `read_cond`, `Call::read`) that accepts a spelling the
`.air` parser reads differently.

## 6. Left for Wave 5C-2

- **Primitive builders still build `.air` strings.** About 35 `format_*` helpers in
  `lower/builders/*` and `lower/*` (`format_builder_prim`, `format_anim_builder`,
  `format_dialog_builder`, `format_padded_compare_as`, ..) return a `String` that
  `Inst::call` / `Cond::from` then read into a typed `Call` with `Call::read`. They should
  build a `Call` directly. The same goes for the operand `String` helpers and `Opnd::of`,
  which reads an operand's spelling.
- **Padded forms** (`expr(..) pad 0x..;`, `clear_motive_changes() pad ..;`, `TailCondition`
  in `inline.rs`) and the `PIN_SLOT` unpin (`replace_outside_strings` in `lower/tree.rs`)
  are still text.
- **`Call` facts.** A call's tokens and statement come from parsing its spelling, because a
  primitive's syntax (keyed arguments, `from:`, `dest:`) lives in the parser. A typed
  primitive table would make calls fully typed.
- **The text fallbacks**: `text_only_reads` / `text_writes_cell` (for `Text` atoms and
  regions), `unread_entry_save_line` on the printed body for non-modelled bodies, and
  `with_body_tokens`' print fallback.
- **MIR passes still keyed on text**: `classify`, `idents` and `rename_idents`
  (`mir/inst.rs`, `mir/text.rs`).
- **`layout_free_raw_lines`** still reprints a layout-free raw block as lines before
  `raw_events` reads them. It needs a reader from `RawCode`'s `ast::Stmt`s to atoms, which
  this wave did not add.
- **From 5B-4:** the region depth bail, the 106 unmodelled-`Inst` trees, and the lift's
  `decompile/model.rs` `.air` parse (with the `parser/` directory, which 5C-2 owns).

## 7. Review

One review round (GPT-6.2 Sol, high, read-only) found five issues. All five are fixed,
and each has a regression test: `atoms_read_as_air_reads_them` (`mir/tests.rs`) for 1, 2, 4
and 5, and the field case in `differing_statement_compares_typed_lines_up_to_locals` for 3.
The corpus did not hit any of them: parity is unchanged after the fixes.

1. **`flags:4` read as a positional argument (high).** `Call::read` split keyed arguments
   only at `": "`, so `relationship(flags:4, value: x)` printed back with `flags:4` as a
   raw positional operand. The frame analysis then took the flags as 0 and treated `x` as
   written, though flag 4 reads it, which could drop a save or move a local. Now a part
   holding a `:` that is not `key: value` makes the call a `Text` atom.
2. **A typed form `.air` refuses (medium).** `1 := 2;` printed back as a typed assignment
   with an AST, though the `.air` parser rejects a statement that starts with a literal.
   `Inst::new` / `Cond::new` now keep a typed form only when its tokens, AST and modelled
   subset equal `.air`'s reads of the spelling (`agrees`). This runs once per spelling.
3. **`canonical_lines` renamed fields (medium).** `let a; temp[0] := bcon.a;` and
   `let b; temp[0] := bcon.b;` compared equal, because the field after `.` was renamed as a
   local. Fields now keep their names, as `rename_idents` kept them.
4. **`bcon.scope` as a draw-taking range (low).** `Opnd::names_any` matched field names,
   so a range `bcon.scope` or `bcon.global` kept an unread entry save. It now reads only
   the identifiers `idents` (`mir/inst.rs`) reads: a field
   after `.` names none.
5. **`random(x,5);` lost its write (low).** A spelling with unusual spacing is a `Text`
   atom, and `as_call` gave `None` for it, so the frame analysis no longer saw the definite
   write. A `Text` atom now carries the call it spells, read however it is spaced
   (`Call::read_loose`, in its per-spelling facts). That matches the old text scan's
   tolerance, and `as_call` returns it.
