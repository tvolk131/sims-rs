# `sims-antics`: `.antics` v3.1 Wave 5B-3: Typed `raw { .. }`, No `Laid` Bodies, Typed Consumers

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Typed `raw` blocks** (§2.1): `sims-antics/src/v2/raw_code.rs` (new) holds `RawCode`.
    `V2Stmt::RawAir::code` is a `RawCode`. Its readers move onto it: `lower/raw.rs`,
    `lower/raw_consts.rs`, `lower/capabilities.rs`, `lower/stmt/dispatch.rs`,
    `lower/ast_facts.rs`, `lower/tree.rs`, `raw_facts.rs`, `analysis/flow.rs`,
    `analysis/air_text.rs` and `specialize.rs`.
  - **Bodies and headers** (§2.2, §2.3): `v2/mir/typed.rs` (no `Laid`), `v2/mir/frame.rs`,
    `v2/mir/pipeline.rs`, `v2/lower/air_tree.rs` (no `escape_label`) and `v2/lower/trees.rs`.
  - **Module** (§2.4): `v2/lower/air_module.rs` (no `TreeText`, `tree_texts_mut` or
    `tree_texts`; new `take_tree_locals`, `tree_frames` and `AirTreeFrame`).
  - **Consumers** (§2.5): `sims-antics-lint` (`air_frames.rs`, `entry.rs`, `decls.rs`,
    `lib.rs`) and `sims-antics-lift` (`decompile/compile.rs`; `without_locals` deleted).
- **Builds on:** [Wave 5B-2](20261207-antics-v3-1-wave5b2-typed-mir.md). Its §6 lists what
  still read `.air` text. This wave covers §6.1, §6.3, and the `Laid` and escaped-label
  items of §6.2.
- **Policy (user-approved for this wave):** `.air` text (`expand`) no longer has to be byte
  for byte the same. The invariant is the compiled output: the IFF, WAV and FAR bytes of all
  2,382 v78 files, the 27 open-pack objects and the open-pack FAR. Tests, diagnostics and
  warnings must also not regress.

## 1. Problem

After 5B-2, the v2 compile path still read `.air` text in four ways:

1. **`raw { .. }` blocks were plain strings.** About a dozen readers each tokenized the
   block, or wrapped it in a tree and parsed it (strict, shape-only, or after a prelude of
   constants). They kept results in process-wide text memos, keyed by the wrapped text, so
   every read paid for formatting and hashing the text.
2. **`Laid` bodies** (5.4 % of trees) were MIR whose text was laid out differently from the
   printer. They kept their own text so that `expand` printed it unchanged.
3. **Escaped labels** made a tree fall back to its text's parse.
4. **Consumers outside `sims-antics` edited or scanned text.**
   - Lint's `parse_air_frames` scanned `AirModule::text()`.
   - Lift's `try_locals_needed` edited tree text through `tree_texts_mut()`. That turned each
     tree into an `AirUnit::TreeText`, which the module then parsed again.

## 2. Decision

### 2.1 `RawCode`: a raw block lexed and parsed once

`RawCode` holds the block's text (`Arc<str>`) and an `Arc<Reads>`. `Reads` fills each read
once, the first time a pass asks for it:

| Read | What it is | Replaces |
|---|---|---|
| `tokens()` | the block's `.air` tokens | `tokenize_shared(code)` |
| `stmts()` | the strict parse in a tree with no constants | `parse_raw_air_stmts`, `analyze_raw_air_jumps`'s parse |
| `lenient_stmts()` | the shape-only parse | `parse_module_lenient_shared(wrapped)` |
| `parse_after(prelude)` | the strict parse after a prelude of `const` lines, or the error | the two `dispatch.rs` checks, `raw_facts`' strict parse, lint's `raw_parse` |
| `lenient_after(prelude)` | the shape-only parse after a prelude | `raw_facts`' shape-only parse |

- **Shared reads.** Blocks with the same text share one `Reads` across the process. A file is
  parsed again by every build of it: `check`, `lint`, and each lift trial. So `RawCode::new`
  takes the `Reads` from one text memo, with one lookup per block when the file is parsed,
  not one per read.
- **Prelude parses.** A parse after a prelude is shared by its whole wrapped text, in a
  strict and a shape-only text memo, as before this wave. The memo weighs the whole text,
  prelude included, so a large prelude counts against its budget and is not kept past it.
  The reads without a prelude stay with the block.
- **Same parse as before.** The wrapper text is the one every reader used before: a tree
  header line, the prelude, the code, then `}`. Spans and errors are therefore unchanged, and
  `validate_raw_air_stmts` and the error messages read the same statements as before.
- **Readers moved.**
  - `raw_air_may_clobber_stack_obj`, `raw_air_frame_writes`, `raw_reserved_declarations`,
    `raw_inline_callees` and `raw_block_is_layout_free`;
  - `collect_raw_consts`, `Walker::raw` and `forget_saved_self_in_raw`;
  - `raw_moves_cursor`, `raw_defines_label` and `raw_jumps_by_number`;
  - `raw_facts` (with `opcode_by_name`, which lexes the prelude and the block separately
    instead of a joined text);
  - `flow::raw_locals`, `raw_parse`, `raw_own_consts`, `raw_guesses` and `raw_balanced`;
  - `analyze_raw_air_jumps` and `specialize::raw_names`.
  The public ones (`raw_air_frame_writes`, `raw_defines_label`, `raw_jumps_by_number` and
  the `flow::raw_*` functions) take `&RawCode`.
- **Deleted.** `parse_raw_air_stmts`, `RawAirStmts` and `parser::parse_module_lenient_shared`
  have no callers left and are gone.
- **Text-equivalent behaviour.** `RawCode` derefs to `str`, and equality, `Debug` and
  `Display` are those of the text. Pattern matches, the formatter, the lifter and AST
  `Debug` output therefore behave as before.
- **Not moved.** `ast_walk::raw_names` splits the text on non-identifier characters, and
  lint's `raw_index_words` scans text with comments removed. Neither parses `.air`, and
  each has its own matching rules (a name inside a string counts), so they stay as they
  are.

### 2.2 No `Laid` bodies

`Finished` is now `Mir(Arc<Vec<Stmt>>)` or `Text(String)`. A body that parses as MIR is
`Mir`, whatever its layout. It prints canonically (`print_nodes`), and the node passes run on
it. Layout never reaches the IFF, since spans and indentation are not encoded. The text
parse of a body is memoized by `parse_body_shared`, which replaces `read_body` / `BodyRead`.
`body_ast` no longer takes a `Layout`. `Builder` numbers lines from the printed form, and the
checks for the text's own layout are gone.

**Whitespace `.air` refuses.** `parse_body` trims Unicode whitespace, but the `.air` lexer
accepts only a space, a tab and line breaks. A body that holds any other whitespace (U+00A0,
a form feed) therefore stays `Text`, so `.air` still refuses it. Printing it as nodes would
drop the character and compile what the lexer rejects (§7).

**What changes in `expand`.** In 896 of 2,415 files, a tree that was `Laid` now prints with
canonical indentation. No test asserted the old whitespace. The one test that built a `Laid`
body (`built_trees_are_the_parse_of_their_text`) now checks that it becomes `Mir` and prints
canonically.

### 2.3 Labels are always escaped

`TreeHead::escape_label` is gone. `write_line` always writes `escape_str(label)`, and
`lexer::lex_string` reads it back exactly. The labels that were written unescaped come from
identifiers (`Functional_X`, `Can_X`, a base identifier), so escaping leaves their text
unchanged. `decl_header` still returns `None` for `args > 255`, `min_locals > 65535`, or a
repeated `dead_false` / `loop_draws` / `dead_nodes`, so the module gives the text's own error
for those.

### 2.4 The module holds built trees only

`AirUnit::TreeText`, `tree_texts_mut()`, `tree_texts()` and the test-only
`AirTrees::push_text` are removed. Every unit is a table or a built `AirTree`. Two typed
APIs replace what consumers did through text:

- **`AirModule::take_tree_locals() -> Option<BTreeMap<u16, u16>>`** drops the
  `HeaderField::Locals` of every `tree` header, but not of an `interaction`, and returns the
  count each declared.
  - It returns `None` and leaves the module unchanged when a `tree` header has `min_locals`.
    This matches the old text edit, which found `locals: ` inside `min_locals: N`, broke the
    header and so failed the trial build. The lifter's result (no locals information for
    that object) is the same as before.
  - Fixing that is a lift behaviour change and is left out of this wave (§6).
- **`AirModule::tree_frames() -> Result<Vec<AirTreeFrame>>`** gives each tree of `to_ast()`
  as `.air` allocates its frame: `id`, `label`, the header's `args`, the slots named by
  number, and the `let` / `local` names in order (`lower::air_local_usage`, the backend's own
  scan). It runs on the deep stack like `to_ast`: the scan and the module's drop recurse as
  deep as a tree nests.

### 2.5 Consumers

- **Lint.** `air_frames(&AirModule)` builds `AirFrame`s from `tree_frames()`, and
  `parse_air_frames` is deleted. The frames now follow the compiler's rule instead of the
  old text scan's. A side-by-side run over both corpora found two differences, both fixes:
  - The text scan treated `bcon ID "L" {` and `str ID "L" {` headers as trees. In each
    corpus, 1,274 lint runs had such an extra frame. Tables are not trees.
  - The text scan saw only `local[N]` spellings, so it missed a primitive's `local: N` field
    (36 frames in `strict4`). The compiler counts those slots.
  Frames are still kept only when their slot count equals the compiled tree's
  (`verified_frames`). Lint output over both corpora is identical, file by file.
  Outside the corpus, a tree whose only numbered slots come from a primitive's `local:`
  field now gets the detailed `frame_headroom` message ("13 raw slot(s) up to
  `local[12]` before the named locals") instead of the generic one, because its frame now
  matches the compiled count.
- **Lint `raw_syntax`.** It keeps its blocks as `RawCode`, so its three prelude parses per
  block share the block's reads. A run of blocks joined into one text is wrapped in a
  `RawCode` of its own.
- **Lift.** `try_locals_needed` calls `expanded.air.take_tree_locals()?`. `without_locals`,
  together with the stale doc lines above it, is deleted. The lift model's own `.air` parse
  (`decompile/model.rs`) is left for Wave 5C, as the brief scoped it.

## 3. Tests

- `air_module.rs`:
  - `built_trees_are_the_parse_of_their_text`: a laid-out body is `Mir`, prints
    canonically, and builds typed. Labels with `"`, `\`, a tab, a newline and `\u{1}` build
    typed, and `decl` reads each back unchanged.
  - `irregular_built_trees_take_their_texts_parse`: the escaped-label cases are gone (they
    are typed now); the out-of-range and repeated header fields remain.
  - `typed_module_is_the_parse_of_its_text`, `irregular_modules_take_the_texts_parse`: the
    trees are built trees, not pushed text. A body with a comment, or a block comment left
    open across two trees, still falls back to the whole text's parse with its error.
  - `preambles_that_do_not_end_a_line_take_the_texts_parse`: this replaces
    `units_that_do_not_end_a_line_take_the_texts_parse`. Its tree-text half tested
    `tree_texts_mut`, which is gone.
  - `deeply_nested_trees_build_on_a_small_stack`: the deep tree is now a built `Text` body,
    one with a comment, so it still covers the deep-stack span shift of a parsed tree.
  - `take_tree_locals_drops_tree_frames_only` (new): drops `locals` from `tree` headers
    only, returns the counts, and leaves the module unchanged when it returns `None` on
    `min_locals`.
  - `tree_frames_are_the_allocations_slots` (new): explicit slots from `local[N]` and from
    a primitive's `local:` field, `let` / `local` names in order (nested ones included), and
    no frame for a table.
- `raw_facts.rs` `facts_follow_the_parse_not_the_text`: the same cases, on `RawCode`.
- Review regressions (§7):
  - `raw_blocks_refuse_whitespace_air_refuses` (integration): a labelled raw block with
    U+00A0 or a form feed before its `{` fails to compile, and with a space it compiles.
  - `built_trees_are_the_parse_of_their_text`: such bodies are `Text` and take the text's
    parse, error included.
  - `deeply_nested_tree_frames_scan_on_a_small_stack`: `tree_frames` of a 299-deep tree on
    a 64 KiB thread. It overflows without the deep stack.
  - `raw_code::parses_after_preludes_are_the_wrapped_texts`: shared reads per text, and
    strict and shape-only parses after ten preludes, alternated twice, equal fresh parses.
  - `frame_headroom_names_a_primitives_raw_slots` (lint): pins the detailed message for
    `scope(25, 12)`.

## 4. Verification

### 4.1 Byte-exact parity

Both the before build (`3154bfee0`, main after #880) and the after build were dumped. The
dump covers 2,382 v78 files (`strict4` and `beh4`), and the 27 open-pack objects plus the
pack FAR. For each file it records the `.air` text hash, every IFF and WAV hash, and the
errors.

| Output | Same | Different |
|---|---|---|
| IFF (incl. 12 identical errors) | 2,415 | **0** |
| WAV | 28,350 | **0** |
| open-pack FAR / object list | 2 | **0** |
| `.air` text (no longer required) | 1,519 | 896 (the `Laid` bodies, §2.2) |

### 4.2 How many trees build without their text

Each object of the corpus and open-pack was lowered once (56,245 trees; 5B-2 counted 56,492
over a `check-corpus` run, with the same 1,245 `Text` bodies):

| Body | 5B-2 | 5B-3 | Path |
|---|---|---|---|
| `Mir` | 52,201 | 55,000 | typed |
| `Laid` | 3,042 | — | typed, now `Mir` |
| escaped label | 4 (text) | — | typed, now `Mir` |
| `Text` | 1,245 | 1,245 (2.2 %) | that tree's text is parsed |

97.8 % of trees build typed, and none falls back for its layout or its label. The 1,245
`Text` bodies are trees whose raw blocks MIR does not model, such as node graphs
(`@nN: .. -> ..`) and `op` lines. 98 % of them are explained by such a raw block. The rest
also hold a lowered `op 0x002c (..)` / `op 0x0002 (..)` line that MIR refuses (§6).

### 4.3 `check-corpus --jobs 8` (release)

Each figure is the best of three interleaved runs of the before (`3154bfee0`) and after
binaries. Other work kept the machine loaded (load average about 16–40), so run-to-run
spread was about ±10 %.

| Corpus | Before | After | Change |
|---|---|---|---|
| v78/strict4 | 16.26 s | 15.85 s | −2.5 % |
| v78/beh4 | 20.86 s | 20.46 s | −1.9 % |

This is flat within noise. A first round, before `Reads` was shared per text across builds,
was +4 % on strict4: `check` and `lint` each parsed every raw block once. Sharing per text
(§2.1) brought that back.

After the review fixes (§7), with the prelude parses in text memos again, the bench was run
once more. The load average fell from about 65 to 17 during the run, so the spread was wider:

| Corpus | Before | After | Change |
|---|---|---|---|
| v78/strict4 (best of 3) | 15.12 s | 14.31 s | −5.4 % |
| v78/beh4 (best of 3) | 19.52 s | 20.31 s | +4.0 % |
| v78/beh4 (3 more interleaved runs, load about 17–24) | 21.05 s | 21.12 s | +0.3 % |

The two beh4 rounds disagree in sign, so this too reads as flat within noise.

Both corpora: 1,191 files, 0 check failures, 0 failed. Warnings were 8,395 (strict4) and
7,264 (beh4), the same file by file as before.

### 4.4 Gates

All pass with `+1.99.0`:

- `cargo fmt --all --check`;
- `clippy --locked --workspace --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps` for `sims-antics`,
  `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`, with and without
  `--document-private-items`, plus `-p sims-antics-lift --bins`;
- full tests of the four crates (2,442 passed);
- `python3 -B scripts/check_repository.py --history HEAD` with 0 violations.

## 5. Consequences

- `V2Stmt::RawAir::code` is a `RawCode`. Code that builds one from a string uses
  `RawCode::from`. Code that reads it as text keeps working through `Deref<Target = str>`.
- `AirModule` is tables plus built trees. Anything that edits a tree does so through a
  typed method (`take_tree_locals`), not text.
- `expand` prints every MIR body canonically and every label escaped.
- These process-wide memos remain:
  - `parse_body_shared`, the MIR body parse by text;
  - `tokenize_shared`, for text-body scans;
  - `parse_module_shared`, for a `Text` tree's parse;
  - the new `RawCode` reads memo, and its two after-prelude parse memos.

What would reopen this: a compiled byte that depends on a body's layout or a label's
spelling (neither reaches the IFF today), or a lint rule that needs the text scan's view of
a frame rather than the compiler's.

## 6. Left for Wave 5C

- **Direct typed emission (5B-2's §6.2, the brief's §6.2).**
  - The emitter still writes each MIR line as `.air` text (about 400 `line(format!(..))`
    sites and some 15 splice and rewind sites). The text is then parsed once per distinct
    line (`parse_body_shared`, `Code<F>`).
  - Emitting typed instructions needs a printer for every form, so that `expand` keeps
    working, and the splice, rewind and `split_off` sites need typed counterparts.
  - `layout_free_raw_lines` and `raw_arms_end_alike` (`mir::parse_body` of the reprinted
    block) belong to the same job.
  - `out_operand_write_with` still reads its literal from text.
- **The 1,245 `Text` bodies.**
  - Typing them needs MIR to carry a raw region as typed `.air` statements: the block's
    `RawCode` statements, parsed with the tree's constants and locals in text order.
  - The keep-layout passes that run on such trees would also need node forms:
    `may_read_global_34`, `drop_entry_save`, the raw-constants prepend and
    `assign_frame_slots`.
  - About 2 % of them would also need MIR to accept the lowered `op 0x002c` / `op 0x0002`
    lines it now refuses.
  - The deep-stack span shift and `parse_tree_text` go once these are typed.
- **Lift.**
  - `decompile/model.rs` parses the `.air` the lifter writes. That is its own input format,
    and the brief scopes it for 5C.
  - `take_tree_locals` keeps the old outcome for objects with `min_locals` (§2.4). Giving
    such objects their locals counts is a lift behaviour change, to be measured on its own.

## 7. Review

One review round (GPT-6.2 Sol, read-only) found three issues and a nit. Each fix has a
regression test (§3).

1. **Whitespace `.air` refuses.** With `Laid` gone, `Finished::from_text` turned any
   MIR-parsable body into nodes. `parse_body` trims Unicode whitespace, so a raw block with
   U+00A0 between `'outer:` and `{` compiled, though the `.air` lexer refuses it. Such a body
   now stays `Text` (§2.2).
2. **`tree_frames` on a small stack.** The usage scan (and the module's drop) ran on the
   caller's stack. The old frame scanner was iterative. It now runs on the deep stack
   (§2.4).
3. **Prelude cache outside the memo budget.** The per-block cache of six preludes was not
   weighed, so six huge preludes for one short block stayed in memory. The parses after a
   prelude now go to text memos keyed and weighed by the whole wrapped text (§2.1).
4. **Nit: a more detailed lint message** for `local:`-field slots outside the corpus. It is
   accurate, so it is kept, pinned by a test and noted in §2.5.

The review found no other parity issue in the dispatch validation parses, `opcode_by_name`
with generated preludes, the escaped labels, or `take_tree_locals` on production headers.
After the fixes the parity dump is unchanged: `.air` text equals the reviewed build's for
all 2,415 files, so the coverage counts in §4.2 stand.
