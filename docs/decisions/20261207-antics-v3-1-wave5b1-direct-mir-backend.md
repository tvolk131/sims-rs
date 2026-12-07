# `sims-antics`: `.antics` v3.1 Wave 5B-1: Direct v2 → Typed Backend

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Typed module** (§2): `sims-antics/src/v2/lower/air_module.rs` (new). It holds
    `AirModule` and `AirTrees`.
  - **Assembly** (§2): `v2/lower/object/expand.rs` builds an `AirModule` instead of one
    string. `ExpandedV2Object::air` replaces `air_source: String`, and so does
    `IncrementalBuilt::air`.
  - **Backend entry** (§2.3): `compile.rs` adds `compile_object_from_module` and
    `compile_object_from_air_module`. `v2/mod.rs` compiles through them.
  - **Shared reads** (§3): `text_memo.rs` (new); `lexer::tokenize_shared`;
    `parser::parse_module_shared` and `parse_module_lenient_shared`. The v2 passes that lex
    or parse `raw { .. }` code and MIR lines call these.
  - **Callers:** `sims-antics-lint/src/entry.rs`, `sims-antics-lift/src/decompile/compile.rs`,
    `analysis/domains.rs`. Tests across the four crates changed `.air_source` to
    `.air_source()`.
- **Tests:** five in `air_module.rs` and one in `text_memo.rs` (§4). Every existing test passes unchanged in what it
  checks.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  - [`20261206-antics-v3-1-lift-speedups-check-corpus.md`](20261206-antics-v3-1-lift-speedups-check-corpus.md),
    which made `check-corpus` the speed benchmark.
  - [`20261207-antics-v3-1-wave5a-sliced-lock-prover.md`](20261207-antics-v3-1-wave5a-sliced-lock-prover.md).
- **Not touched:** `open-pack/`, `sims-game`, `sims-render`, `sims-vm` and
  `docs/roadmap.md`. The `.air` language, the `.air` lowering (`lower/`) and the encoder are
  also unchanged.

## 1. Problem

The v2 compile path used to build one `.air` text per object. That text was the whole
module: a comment preamble, the `{Camel}Tuning` BCON, the BCON tables, the STR# tables and
every tree. The backend then ran:

1. `parser::parse_module(&text)`;
2. `lower::lower_module_with_symbols`;
3. encode.

So every build lexed and parsed every finished tree a second time, along with tables the
lowering had just built as values.

The v2 passes also lex or parse the same `.air` snippets again and again. These are a
`raw { .. }` block's code and the MIR lines of a tree. Every trial build of a lift, and every
`lint --fix` round, reads each `raw` block and each finished tree again, even when the text
has not changed.

## 2. Decision: the module is built, not printed and re-read

### 2.1 `AirModule`

`ExpandedV2Object::air` is an `AirModule`. It holds:

- the preamble text;
- its units, in output order:
  - `Bcon(BconDecl)` and `Str(StrDecl)`: the tables, as the typed `ast` values;
  - `Tree(String)`: one finished tree's `.air`, as the MIR printer wrote it.

`expand.rs` assembles it with `push_named_bcon`, `push_list_bcon`, `push_str` and
`push_trees`. Tree emission writes each tree into its own string (`AirTrees::tree`).

### 2.2 Text on demand

`AirModule::text()` prints the module. Its output is byte-for-byte the string the old
assembly built, which §5 checks over the whole corpus. The callers that need text get it
from there:

- `ExpandedV2Object::air_source()` and `expand_v2_to_air` (`sims-antics expand`);
- the `AirErr` diagnostics;
- the lint's `parse_air_frames`.

The lift's `try_locals_needed` edits trees in place through `tree_texts_mut()`.

### 2.3 Typed module without a text round-trip

`AirModule::to_ast()` builds the `ast::Module` directly:

- **Tables:** the BCON and STR# declarations are used as built. Their spans are the lines
  `text()` puts them on.
- **Trees:** each tree's text is parsed alone (`parse_tree_shared`, §3), and its spans are
  shifted to the tree's first line in the module text.

A tree's parse is independent of the rest of the module, so parsing it alone gives the same
result:

- the parser resets its constants and tree-wide locals at each tree;
- `scan_tree_locals` stops at the tree's closing brace.

This holds when each unit lexes alone as it does inside the whole text. That needs the text
before each unit to end a line with nothing left open. So `to_ast()` checks that:

- the preamble is empty, or only comments and blank lines ending in a newline;
- each tree text is empty or ends in a newline. Generated trees always do, but
  `tree_texts_mut()` can change them. Without the newline, a trailing `//` comment would
  swallow the next tree's header, or the next tree would start at the wrong column.

A comment or string left open inside a tree fails that tree's own parse.

Some modules are irregular:

- a table entry name that `.air` would not read back as one identifier;
- a tree that does not parse alone (for example, a `/*` left open that runs into the next
  tree);
- a preamble or tree that fails one of the line checks above. For example, a state name
  edited through the public resolved AST to hold a newline and a token puts that token in the
  preamble.

For these, `to_ast()` parses the whole `text()` instead. That way the result, or the error and
its span, is exactly the old one.

`to_ast()` runs on the deep stack (`deep_stack::run`), like the parser. Copying a tree and
shifting its spans recurse as deep as the tree nests.

`compile_object_from_air_module` feeds the `Module` to the unchanged
`lower::lower_module_with_symbols` and encoder.

### 2.4 Why the `.air` lexer and parser stay

`.air` text is not gone from the v2 path. Two of its inputs are still `.air`:

- MIR instructions are `.air` lines;
- `raw { .. }` blocks are `.air` by definition.

The trees are therefore still `.air` text, and each is parsed once (memoized). What this wave
removes is the module-level round-trip:

- printing the tables and then re-lexing them;
- re-reading the whole module from one string;
- re-parsing a tree that the same process already parsed.

Removing `lexer.rs` and the `.air` parser from the v2 path needs typed MIR instructions and a
typed `raw` reader. §6 lists them.

## 3. Shared reads (`text_memo`)

`TextMemo<V>` is a process-wide memo, `text → value`, for pure functions of a text. It works
like this:

- it uses an `RwLock<BTreeMap>` (the clippy configuration bans `HashMap`);
- each memo has a byte budget, 256 MiB for the lexer and parser memos;
- once a memo is over budget it starts over empty, so memory stays bounded in a long
  `check-corpus` or fuzzing run;
- a hit is the value a fresh call returns, `Err` included, because the functions are pure;
- a text is computed once while its entry stays in the memo, except that two threads that
  miss the same key at the same time both compute it. The first entry stored is kept, and the
  second neither replaces it nor counts against the budget.

| Shared read | Callers |
|---|---|
| `lexer::tokenize_shared` | `raw.rs`, `raw_consts.rs`, `capabilities.rs`, `tree.rs` (`names_token`), `trees.rs` (`canonical_locals`), `mir/effects.rs`, `mir/option_alias.rs`, `mir/frame.rs` (two scans), `raw_facts.rs`, `specialize.rs`, `analysis/flow.rs` |
| `parser::parse_module_shared` | `raw.rs` (`parse_raw_air_stmts`, now returning a shared `RawAirStmts`), `raw_facts.rs` (strict parse), `analysis/flow.rs` |
| `parser::parse_module_lenient_shared` | `raw.rs`, `raw_facts.rs` (shape-only parse) |
| `parse_tree_shared` (in `air_module.rs`) | `AirModule::to_ast` |

## 4. Tests

These are in `v2/lower/air_module.rs` unless noted:

- `typed_module_is_the_parse_of_its_text`: the typed module equals
  `parse_module(&text())`, spans included. The module has a preamble, both BCON forms, an
  empty list BCON, a STR# with escapes, control characters and `mac_resource`, and two trees.
  One tree has `if`, `while` and `else`; the other has a label that holds `#`, `//` and `\"`.
- `irregular_modules_take_the_texts_parse`: an entry name that is not an identifier, a tree
  that does not parse, and a block comment left open. All three fall back, and the result or
  error equals the whole text's parse.
- `open_pack_objects_build_their_modules_directly`: every `open-pack` object builds its
  module with no fallback, and that module equals its text's parse.
- `units_that_do_not_end_a_line_take_the_texts_parse`: two cases fall back, and the result
  equals the whole text's parse. In the first, a tree is edited through `tree_texts_mut()` to
  end in a `//` comment or with no newline. In the second, the preamble holds a token or does
  not end a line.
- `deeply_nested_trees_build_on_a_small_stack`: a tree nested 290 deep builds on a 512 KiB
  thread.
- `text_memo.rs` `a_key_stored_meanwhile_does_not_start_the_memo_over`: a key stored while
  this caller computed it does not clear the memo.

## 5. Byte comparison and speed

### 5.1 Output is unchanged

Two release builds were compared over all 2,382 lifted corpus files
(`cache/track8/v78/strict4` and `beh4`) and the 27 `open-pack` objects:

- the branch point, `803a7b5b0`;
- this change on that base.

The branch was later rebased onto `f9700bb21`. That rebase brings only `sims-game` and
`sims-render` changes, which none of these crates depend on. For each file, both dumped:

- the FNV-64 hash of `expand_v2_to_air` (the whole `.air` text);
- the hash of every compiled object's IFF bytes and WAVs;
- the compiled `open-pack` pack FAR and each object's pack IFF.

The two dumps (2,496 lines) are **identical**:

- 2,409 `.air` text hashes, 0 differences;
- every IFF and WAV hash, 0 differences;
- the pack FAR (`5943b3bc2a4916e1`, 2,843,205 bytes), 0 differences.

The 6 shared errors are `open-pack` files expanded without their pack directory. They are
the same in both builds.

### 5.2 `check-corpus --jobs 8` (release)

Each figure is the best of three interleaved runs of the same binaries. The machine was
under load (load average about 15–20).

| Corpus | Before real / user | After real / user | Change |
|---|---|---|---|
| `v78/strict4` (1,191 files) | 21.64 s / 149.4 s | 16.90 s / 116.8 s | −22 % / −22 % |
| `v78/beh4` (1,191 files) | 24.34 s / 169.2 s | 21.87 s / 152.6 s | −10 % / −10 % |

Both before and after, on both corpora: 0 check failures, 0 unformatted files, 0 lint
errors and 0 `--fix` changes. The warning counts are unchanged (8,395 and 7,264).

`beh4` gains less because more of its time goes to v2 work this wave does not touch. That
work is the specializer, the AST walks and the clones of `V2Expr` and `V2Stmt`.

## 6. Shopping list for Wave 5B-2: what still reads `.air` text

`lexer.rs` and `parser/` can leave the v2 path only once every reader below works on typed
data. The typed `ast.rs` and the `.air` lowering (`lower/`) stay: they are the backend that
§2.3 now feeds directly.

### 6.1 Typed MIR instructions (the producer)

As long as a MIR `Inst` carries an `.air` line, every finished tree is text that must be
parsed. Two changes are needed:

- MIR instructions lower to `ast::Stmt` (or `ir`) directly;
- the MIR printer becomes a debug formatter only.

Once that is done:

- `parse_tree_shared` goes away;
- `lower/incremental/trial.rs` `compile_tree_air` can stop calling `parse_module` on a
  relowered tree's text.

### 6.2 MIR passes that scan instruction text

These lex the `.air` text of MIR lines. They would read typed instructions instead:

- `mir/frame.rs`:
  - `assign_frame_slots` / `body_local_usage` (`parse_module` of a wrapped body);
  - `count_frame_locals` and `may_read_global_34` (token scans);
  - the literal read in `out_operand_write_with`.
- `mir/effects.rs`: `names_stack_obj_as_target`.
- `mir/option_alias.rs`: `names_as_target`.
- `lower/trees.rs`: `canonical_locals`.
- `lower/tree.rs`: `names_token`.

### 6.3 A typed `raw { .. }` reader (the other producer)

`raw` blocks are `.air` by definition. These readers would need to work on a parsed,
typed `raw` block that is kept in the v2 AST:

- `lower/raw.rs`:
  - `parse_raw_air_stmts`, `raw_reserved_declarations`, `validate_raw_air_stmts`;
  - `raw_inline_callees`, `raw_block_is_layout_free`.
- `lower/raw_consts.rs`: `collect_raw_consts`.
- `lower/capabilities.rs`: `Walker::raw`.
- `lower/stmt/dispatch.rs`: the two `parse_module` checks of a wrapped `raw` block in
  `lower_stmt_at`.
- `raw_facts.rs`: the strict and lenient parses.
- `analysis/flow.rs`: `raw_locals` and the `raw` parse.
- `analysis/air_text.rs`: `analyze_raw_air_jumps`.
- `specialize.rs`: `raw_names`.

Today a `raw` block is a string that is lexed or parsed again in each of these places. The
memo (§3) makes that cheap but does not remove it.

### 6.4 Consumers outside `sims-antics`

- `sims-antics-lint/src/air_frames.rs`: `parse_air_frames` reads `AirModule::text()`. It
  needs the BCON and STR# headers as well as the trees. Typed frames would replace it.
- `sims-antics-lift/src/decompile/compile.rs`: `try_locals_needed` edits tree text
  (`without_locals`) through `tree_texts_mut()`.
- `sims-antics-lift/src/decompile/model.rs`: decompile parses `.air` that it produces from
  bytecode. That is the lifter's own input format, not part of the v2 compile path. It keeps
  the parser whatever 5B-2 decides.

## 7. Consequences

- `ExpandedV2Object::air_source` and `IncrementalBuilt::air_source` were public fields and
  are gone. This is a source change for their users (all in this workspace):
  `ExpandedV2Object::air_source()` and `IncrementalBuilt::air.text()` print on demand, so
  callers that only compile never build the text.
- `compile_object_from_manifest_for_check` and `_with_symbols` are removed. Their only
  callers were the v2 path, which now goes through `compile_object_from_air_module`.
- The memos are process-wide. They make repeated work cheap across `check-corpus` jobs, lift
  trials and fuzz runs. Each memo has its own budget: four memos (tokens, strict parse,
  lenient parse, trees) of 256 MiB of estimated size each. The parse estimate is 8 bytes per
  source byte.
