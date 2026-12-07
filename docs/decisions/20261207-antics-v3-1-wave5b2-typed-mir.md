# `sims-antics`: `.antics` v3.1 Wave 5B-2: Typed MIR Instructions and Passes

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Typed MIR lines** (§2.1): `sims-antics/src/v2/mir/code.rs` (new). It holds `Code<F>`,
    `Inst` and `Cond`, plus the `Line` trait that the passes read through.
  - **Typed bodies** (§2.2, §2.3): `v2/mir/typed.rs` (new). It holds `Finished`, `Body`,
    `body_ast`, `with_body_tokens` and the shared body parse (`parse_body_shared`). `parser.rs` gains `LineParser`.
  - **Typed trees** (§2.4): `v2/lower/air_tree.rs` (new). It holds `AirTree`, `TreeHead`
    and `HeaderField`. `air_module.rs` stores `AirUnit::Tree(AirTree)`.
  - **Producers:** `lower/trees.rs` (standalone, framed, guard and hook trees),
    `lower/object/expand.rs` (functional and interaction trees), `lower/tree.rs`
    (`finish`).
  - **Passes on nodes** (§3): `mir/pipeline.rs`, `mir/frame.rs`, `mir/option_alias.rs`,
    `mir/effects.rs`, `mir/entry_save.rs`, `opt.rs`, `lower/trees.rs` and `lower/tree.rs`.
  - **Trials** (§2.5): `lower/incremental/trial.rs` `compile_tree_air`.
- **Tests:** five new tests in `air_module.rs`, one in `mir/tests.rs` and one in
  `lower/tree.rs` (§4, §8). The open-pack test in `air_module.rs` is stronger. Every other test
  is unchanged in what it checks.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261207-antics-v3-1-wave5b1-direct-mir-backend.md`](20261207-antics-v3-1-wave5b1-direct-mir-backend.md).
  Its §6.1 and §6.2 shopping lists are this wave's scope.
- **Not touched:** `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify` need no
  change. Also untouched: `open-pack/`, `sims-game`, `sims-render`, `sims-vm`,
  `docs/roadmap.md`, the `.air` language, the `.air` lowering and the encoder.

## 1. Problem

After Wave 5B-1, the module was typed, but each finished tree in it was still a string. The
backend read every tree in one of two ways:

- `parse_tree_shared` lexed and parsed the tree's text;
- an incremental trial (`compile_tree_air`) ran `parse_module` on the relowered tree's text.

The MIR passes also lexed the `.air` text of the lines they read: frame-slot planning,
`count_frame_locals`, `may_read_global_34`, the stack-object and option-alias target scans,
`canonical_locals` and `names_token`. `body_local_usage` even wrapped a whole body in a tree
and parsed it as a module.

## 2. Decision: MIR lines carry their typed form, and trees are built from it

### 2.1 Typed instructions (`Code<F>`)

A MIR `Inst` is `Code<StmtForm>` and a `Cond` is `Code<CondForm>`. A `Code` is an `Arc`
holding two things:

- the line's spelling, exactly as written. It derefs to `str`, so the raw text stays exact
  and printing a body is unchanged;
- a typed form, built lazily and memoized. This is the line's tokens and its parse
  (statements for an `Inst`, a `Condition` for a `Cond`), plus facts the passes need, such
  as whether the line names a constant.

The emitter still writes text lines. `parse_body` still splits them into nodes. What changes
is that each distinct line is lexed and parsed once, wherever it appears. A pass, the
`.air` builder and the trial compiler all read the same typed form.

`parser::LineParser` parses one line exactly as the tree parser would parse it in place.
Two things carry over from the lines around it:

- the tree's named constants, declared by earlier lines;
- the names the tree declares as locals, which a constant name never resolves to.

A tree with no `const` token shares line parses across trees. A tree that has one reads its
lines in text order with its own `LineParser`.

### 2.2 Finished bodies (`mir::Finished`)

`lower::tree::finish` returns a `Finished` instead of a `String`:

- `Mir(nodes)`: canonical MIR, printed on demand by `print_nodes`;
- `Laid { nodes, text }`: MIR nodes whose text has a layout of its own (indentation, blank
  lines). The nodes feed the reads; the text is what gets printed;
- `Text(String)`: a body outside the MIR subset, such as a raw node graph (`@nN: .. ->
  ..`) or a line with a comment.

`parse_body` of a finished body is memoized process-wide by spelling (`read_body`, a
256 MiB `TextMemo` like 5B-1's), together with whether the nodes print as the body is. The
lowering reads the same body several times: for its frame facts, `names_token`, the passes
and the built tree. A `check-corpus` run builds each tree once for each of its four checks.
Shared nodes also share their lines' `Code` handles, so a line's typed form is looked up
once per process rather than once per read. Without this memo the wave was slower than
5B-1 (§5.3).

The pipeline (`finish_body`) applies its passes to nodes. Each node pass returns `None`
exactly when its text form would have returned the body unchanged. `Finished::map_nodes`
turns `Some` into a canonical `Mir` body, which is what printing and re-reading the text
used to give. Two passes keep their text forms for `Laid` and `Text` bodies:

- `drop_entry_save`, because the rest of the layout must survive;
- `assign_frame_slots`, for the same reason.

So the printed `.air` of every tree is byte-identical to Wave 5B-1's.

### 2.3 MIR to `ast::Stmt` (`body_ast`)

`body_ast` builds the `ast::Stmt`s that a body's text parses to, spans included, from the
nodes' typed forms. It never lexes or parses the body text. Spans come from the layout:

- `Layout::Printed` puts each node on the line `print_nodes` would give it;
- `Layout::Text` walks the `Laid` text's own lines.

Nesting follows the parser's limit (`MAX_NESTING_DEPTH`, 300), exactly as the text parse
would apply it:

- an `if` arm `k` checks `level + k`;
- an `else` block checks `level + arms − 1`;
- a `while` or labelled block checks `level`.

A body at or past the limit gives `None`, and the caller takes the text's parse, so the
error is the text's own. `parse_body` admits no brace outside a string, so no instruction
holds a block. A guard still sends any line with `{` tokens to the text parse if it might
reach the limit.

The builder recurses, but every caller runs it under `deep_stack::run`, as `to_ast` and the
parser do. #879's deep-nesting test still passes on a small stack, and a new test builds a
299-deep typed tree on a 512 KiB thread.

### 2.4 Typed trees (`AirTree`)

`AirUnit::Tree` holds an `AirTree`. Its `TreeHead` has:

- the keyword (`tree` or `interaction`);
- the id;
- the label, and whether the text escapes it;
- the header as `HeaderField` values. Their `Display` writes the strings the lowering used
  to format by hand.

`AirTree::decl(line)` builds the `TreeDecl` the tree's text parses to, and the number of
lines the text takes. It returns `None`, and `typed_ast` parses that one tree's text with
`parse_module_shared` and shifts the spans, in these cases:

- a label whose spelling `escape_str` would change. `.air` would read the label with its
  escapes, so the typed label would differ. Four corpus trees fall back this way;
- an `args` value that does not fit `u8`, or a `min_locals` value that does not fit `u16`.
  The parser rejects these;
- a repeated `dead_false`, `loop_draws` or `dead_nodes` field. The parser rejects these too;
- a body outside the MIR (`Finished::Text`), or one whose nodes `body_ast` will not build
  (§2.3).

`AirUnit::TreeText` holds a tree that only exists as text. This is what
`tree_texts_mut` leaves, for the lifter's `without_locals` edits. It parses as before.

`AirModule::text()`, `expand`, diagnostics and lint print each tree on demand, and their
output is unchanged.

`parse_tree_shared` is removed.

### 2.5 Trials

`compile_tree_air` takes the relowered tree as an `AirTrees` holding one `AirTree`. It
builds the tree with `decl(1)` under `deep_stack::run`. Only when that returns `None` does it
parse the tree's text with `parse_module`. Errors keep the `AirErr` message they had, and
the id and label checks are unchanged.

## 3. Typed reads in the passes (§6.2)

Each scan that lexed `.air` text now reads each instruction's and condition's memoized
tokens, through `Line::typed_tokens` or `with_body_tokens`. This holds because none of these
scans matches a pattern that spans a line boundary: every MIR line ends at a `;`, `{` or
`}`, which no pattern crosses. A line that does not lex makes the scan fall back to the text,
which gives the old answer.

| Read | Now reads |
|---|---|
| `frame.rs` `assign_frame_slots`, `body_local_usage`, `plan_frame_slots`, `frame_occupancy` | `Body::Nodes`: line tokens. The `parse_module` of a wrapped body is gone. |
| `frame.rs` `count_frame_locals`, `frame_words` | line tokens |
| `frame.rs` `may_read_global_34` (and `const_numbers`) | line tokens |
| `frame.rs` `place_locals` | per line (`place_locals_nodes`); a line left blank goes |
| `frame.rs` `pin_in_place` | nodes (`pin_in_place_nodes`) |
| `effects.rs` `names_stack_obj_as_target` | line tokens |
| `option_alias.rs` `names_as_target`, `alias_option_temps` | line tokens, nodes |
| `entry_save.rs` `drop_unread_entry_save` | nodes for MIR bodies |
| `opt.rs` `optimize_tree_body` | nodes (`optimize_nodes`) |
| `lower/trees.rs` `canonical_locals`, `same_up_to_locals` | declaration order from tokens; renames through `map_lines` |
| `lower/tree.rs` `names_token` | line tokens |

The text forms of `alias_option_temps`, `pin_in_place` and `optimize_tree_body` remain as
`#[cfg(test)]` wrappers, so the existing tests keep checking them.

**`out_operand_write_with` stays on text.** Its literal read uses `parse_int` on the
spelling. A token-based read cannot match it for every spelling: the lexer and `parse_int`
read `1_0`, `-0x10` and `+5` differently. The function also builds the instruction's `rest`
as text, which it would have to do anyway. Its input is one short instruction, so reading
the spelling costs nothing worth removing.

## 4. Tests

- `air_module.rs`:
  - `built_trees_are_the_parse_of_their_text`: trees built in every MIR shape (`if` /
    `else if` / `else`, `while`, `while true`, labelled loops and blocks), with every header
    field, an interaction with an escaped label, an empty body, constants and a `Laid` body.
    For each, `decl` equals the text's parse, spans and line count included. The module
    holding it equals `parse_module` of its text.
  - `irregular_built_trees_take_their_texts_parse`: escaped labels, `args: 256`,
    `min_locals: 70000`, repeated fields, and bodies with a comment or a line that does not
    parse. Each falls back, and the module's result (errors included) equals the text's
    parse.
  - `built_trees_nest_as_their_text_parses`: on a 512 KiB stack, depths 290, 298 and 299
    build directly. Depth 300 falls back and gives the text's error.
  - `open_pack_objects_build_their_modules_directly` now also requires that every tree of
    the 27 open-pack objects builds without the text.
- `mir/tests.rs` `typed_frame_reads_are_the_text_reads`: for canonical bodies,
  `count_frame_locals`, `frame_words`, `may_read_global_34` (with and without constants),
  `place_locals` and `drop_unread_entry_save` give the same result on nodes as on text.
- `lower/tree.rs` `names_token_reads_each_line_as_the_text`: `names_token` equals a scan of
  the whole text, MIR body or not. A body that does not lex still counts as naming the
  token.

- `air_module.rs` `a_raw_else_after_an_if_takes_the_texts_parse`: a v2 tree whose `raw`
  block starts with an `else:` label right after a structured `if`. Both with and without
  `keep_layout`, the module gives the text's error (§8).

## 5. Verification

### 5.1 Byte-exact parity

The corpus was dumped with the before (`c449decd3`) and after builds:

- 2,382 v78 files (`strict4` and `beh4`), and the 27 open-pack objects plus the pack FAR;
- for each file, the `.air` text hash, every IFF and WAV hash, and the errors.

The two dumps (33,208 lines) are **identical**.

A one-off cross-check (an environment switch, since removed) compared every typed tree's
`decl` with `parse_tree_text` of its text. It also checked that each node pass's result,
printed, matched its text pass. There were 0 mismatches.

### 5.2 How many trees build without their text

Over the corpus check (56,492 finished trees):

| Body | Trees | Share | Path |
|---|---|---|---|
| `Mir` (canonical) | 52,201 | 92.4 % | typed |
| `Laid` (own layout) | 3,042 | 5.4 % | typed |
| `Text` (outside the MIR) | 1,245 | 2.2 % | that tree's text is parsed |
| `Mir` with an escaped label | 4 | < 0.1 % | that tree's text is parsed |

97.8 % of trees build directly. Nearly all of the `Text` bodies are raw node graphs
(`@nN: .. -> ..`).

### 5.3 `check-corpus --jobs 8` (release)

Each figure is the best of three interleaved runs of the before (`c449decd3`) and after
binaries. The machine was under heavy load from other work (load average about 20–80), so
single runs vary by up to 50 %; the best runs agree to within a few percent.

| Corpus | Before real / user | After real / user | Change |
|---|---|---|---|
| `v78/strict4` (1,191 files) | 17.22 s / 118.6 s | 16.14 s / 111.8 s | −6 % / −6 % |
| `v78/beh4` (1,191 files) | 21.52 s / 151.0 s | 20.42 s / 143.0 s | −5 % / −5 % |

A first measurement, before the shared body parse (§2.2), was **slower** than 5B-1. Best of
three gave strict4 20.87 s / 146.4 s and beh4 27.94 s / 196.2 s. A `sample` profile put the
difference in `parse_body` (`strip_strings`, `names_local_slot` and the substring checks).
`TreeLowerer::finish` and `names_token` each called it on text that 5B-1 had only lexed
through the shared token memo. Memoizing the body parse removed that cost. It also made each
line's typed form a field read instead of a memo lookup.

Both before and after, on both corpora: 0 check failures, 0 unformatted files, 0 lint
errors and 0 `--fix` changes. The warning counts are unchanged (8,395 and 7,264).

### 5.4 Gates

- `cargo fmt --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo doc --no-deps`: clean. So is `--document-private-items` for `sims-antics` and for
  the `sims-antics-lift` bins.
- `cargo test --no-fail-fast` for `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and
  `sims-antics-verify`: 2,436 passed, 0 failed.

## 6. Shopping list: what still reads `.air` text

### 6.1 A typed `raw { .. }` reader (5B-1's §6.3, unchanged)

`raw` blocks are `.air` by definition. Their readers would need a parsed, typed `raw`
block kept in the v2 AST:

- `lower/raw.rs`:
  - `parse_raw_air_stmts`, `raw_reserved_declarations`, `validate_raw_air_stmts`;
  - `raw_inline_callees`, `raw_block_is_layout_free`.
- `lower/raw_consts.rs`: `collect_raw_consts`.
- `lower/capabilities.rs`: `Walker::raw`.
- `lower/stmt/dispatch.rs`: the two `parse_module` checks of a wrapped `raw` block.
- `raw_facts.rs`: the strict and lenient parses.
- `analysis/flow.rs`: `raw_locals` and the `raw` parse.
- `analysis/air_text.rs`: `analyze_raw_air_jumps`.
- `specialize.rs`: `raw_names`.

A typed `raw` reader would also cover the 1,245 `Text` bodies of §5.2, which are mostly
raw node graphs spliced into a tree.

### 6.2 What 5B-2 leaves in the MIR

- **The emitter writes text.** Each MIR line is still formatted as `.air` and then lexed
  and parsed once, memoized by spelling. Emitting `ast::Stmt` (or an `ir` form) directly
  would remove that one parse per distinct line. It needs a printer for every statement
  form the emitter writes, to keep `.air` printing identical.
- **`Laid` bodies** (5.4 %) are MIR whose text indents some lines differently from
  `print_nodes`, most often a `return` one level deeper than its block. They build typed,
  but the text-form passes still run on them (§2.2). Normalizing the layout would make them
  canonical `Mir`, but the printed `.air` would change.
- **`out_operand_write_with`** reads its literal from text (§3).
- **Escaped labels** take the text's parse (§2.4). Building them typed needs
  `unescape(escape_str(label))` to be checked equal to the parser's reading.

### 6.3 Consumers outside `sims-antics` (5B-1's §6.4)

- `sims-antics-lint/src/air_frames.rs`: `parse_air_frames` reads `AirModule::text()`. It
  needs the BCON and STR# headers as well as the trees. Typed frames would replace it.
- `sims-antics-lift/src/decompile/compile.rs`: `try_locals_needed` edits tree text
  (`without_locals`) through `tree_texts_mut()`. That turns the edited trees into
  `AirUnit::TreeText`, which parses as before. A typed edit, which drops a header field
  and the declarations, would keep them typed.
- `sims-antics-lift/src/decompile/model.rs`: decompile parses `.air` that it produces from
  bytecode. That is the lifter's own input format and keeps the parser.

## 7. Consequences

- `AirModule` units are `Tree(AirTree)` or `TreeText(String)`. `tree_texts()` returns
  `Cow<str>` and prints typed trees on demand. `tree_texts_mut()` turns them into text.
- `lower::tree::finish` returns `mir::Finished`. The tree emitters push `AirTree`s into an
  `AirTrees` rather than appending text.
- The MIR passes take `Body` (nodes or text) or nodes. Their text forms remain only where a
  layout must be kept, or as test wrappers.
- `MIR` line forms are memoized per `Code`, so a line cloned across passes is parsed once.
  The 5B-1 process-wide memos are unchanged.

## 8. Review

One Sol review round (GPT-6.2 Sol, high effort). A first run was stopped by the provider's
content filter and produced no review. A reworded run found three issues, all fixed with
regression tests:

1. **An `else` on the line after an `if`.** The tree parser reads an `else` token after an
   `if`'s closing brace as that `if`'s `else`, even on the next line. A `raw` block that
   starts with an `else:` label right after a structured `if` therefore makes the text
   fail (`expected '{', found Colon`). `body_ast` read the label as its own statement and
   built a tree. `Builder::block` now returns `None` (the text's parse) when an `if` with no
   `else` is followed by an instruction whose first token is `else`. The two bodies are in
   `irregular_built_trees_take_their_texts_parse`. The v2 source case is
   `a_raw_else_after_an_if_takes_the_texts_parse`.
2. **A raw op whose operand list a line cuts short.** In `raw_op_may_read_global_34`, a
   condition such as `my.op 2 (0, 0, 0, 0, 0, 0, 0, 0 {` ran out of tokens before `)`. The
   whole-text scan reaches `{` and counts the op as a read, but the per-line scan did not.
   An unclosed list now counts as a read. The `.air` parser rejects such a line anyway. The
   body is in `typed_frame_reads_are_the_text_reads`.
3. **`names_token` and structural keywords.** The MIR keeps `if`, `else`, `while` and a
   `while true` loop's `true` in its structure, not in any line's tokens. Those names now
   scan the text. The only production query is `__self_obj`, so no output changed.

The reviewer found no other difference between the typed and text paths:

- postfix and branch-target lookahead ends at the line's `;`;
- spans and line counts match for tabs, blank lines, labelled blocks and loops, and
  multibyte strings;
- a body without a final newline falls back;
- in-order constants match, including one declared in an `if` arm and a later `let` that
  shadows a constant;
- `const_numbers` and `count_frame_locals` are the same per line as over the whole text.
