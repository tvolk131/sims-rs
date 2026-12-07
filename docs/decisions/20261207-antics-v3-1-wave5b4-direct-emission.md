# `sims-antics`: `.antics` v3.1 Wave 5B-4: Direct Typed MIR Emission, 100 % Typed Trees

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - **Emitter** (§2.1): `v2/mir/emit.rs` (an event log), `v2/lower/tree.rs` (`finish`), and
    every lowering site that wrote or spliced `.air` lines: `lower/{actions, builtins,
    callable, consteval, dialog, direction, expr, inline, lvalue, match_lower, mod, raw,
    scope, stack, trees}.rs`, `lower/builders/*`, `lower/cond/*`, `lower/stmt/*` and
    `lower/object/expand.rs`.
  - **Raw regions** (§2.2): `v2/mir/raw_region.rs` (new), `v2/mir/{body, code, typed}.rs`.
  - **Keep-layout passes on nodes** (§2.3): `v2/mir/{frame, entry_save, effects, liveness,
    option_alias, pipeline, inst, text}.rs`, `v2/opt.rs`.
  - **Deleted text paths** (§2.4): `v2/lower/air_module.rs`, `parser.rs`.
- **Builds on:** [Wave 5B-3](20261207-antics-v3-1-wave5b3-direct-typed-mir.md). This wave
  does its §6 "Direct typed emission" and "The 1,245 `Text` bodies". The lift model and the
  remaining atom typing are Wave 5C (§6).
- **Policy (user-approved for this wave):** as in 5B-3, `.air` text (`expand`) may differ
  but must stay valid `.air`. The invariant is the compiled output: the IFF, WAV and FAR
  bytes of all 2,382 v78 files, the 27 open-pack objects and the open-pack FAR. Corpus
  warnings, failures and tests must not regress.

## 1. Problem

After 5B-3, lowering still produced each tree body as `.air` text:

1. **The emitter wrote lines.** About 400 `line(format!(..))` sites wrote a statement or a
   block header as a string, and some 15 sites spliced text: a mark into the string, a
   rewind (`truncate`), `split_off` of what one arm wrote, and a trial lowering whose text
   was taken out and put back. `finish` then parsed the whole body (`parse_body_shared`,
   memoized by text) to get MIR nodes.
2. **1,245 trees (2.2 %) stayed `Finished::Text`.** Their raw blocks held lines MIR does not
   model (node graphs `@nN: .. -> ..`, `op` lines, comments), so the whole body was kept as
   text and the module parsed that tree's text again (`parse_tree_text`, with a deep-stack
   span shift).
3. **The keep-layout passes had text forms** for those bodies: `place_locals`,
   `assign_frame_slots`, `drop_unread_entry_save`, `may_read_global_34` and the
   raw-constants prepend, plus `body_formats_text` on the printed body.

## 2. Decision

### 2.1 The emitter is a log of typed events

`mir::Emitter` holds a `Vec<Event>`:

| Event | `.air` it prints as |
|---|---|
| `Inst(Inst)` | one simple statement |
| `If(Cond)` / `ElseIf(Cond)` / `Else` / `End` | `if C {` / `} else if C {` / `} else {` / `}` |
| `While { label, cond }` | `'l: while C {` (`cond: None` is `while true {`) |
| `Block(label)` | `'l: {` |
| `Raw(RawRegion)` | a raw block's lines outside the modelled subset (§2.2) |

- **Writes.** `inst`, `open_if`, `else_if`, `open_else`, `close`, `open_while`,
  `open_block` and `raw_lines` replace `line(..)`. `inst` trims `.air` whitespace, skips a
  blank text and writes one instruction per line of a multi-line text, so callers that
  built a short sequence in one string keep working. A debug assertion refuses a header or a
  closer written as an instruction.
- **Splices.** A mark is an event index. `truncate`, `split_off`, `since`, `take`, `set`
  and `append` replace the string splices. A trial lowering takes the events out and puts
  them back. A probe that compared two lowerings (`ContextProbe`) keeps the events and their
  marks.
- **Assembly.** `assemble(events)` builds MIR nodes when headers and closers nest, each
  block closed by the matching kind. `finish` assembles the events once. No body is parsed
  from text. The statement and condition atoms (`Inst`, `Cond`, `Code<F>`) are still read
  from their spelling once per distinct text, by `LineParser` (§6).
- **Text scans keep working.** `events_text(events)` joins the events' lines for the few
  scans that still read across lines (§6). `events_format_text` replaces
  `body_formats_text`.

### 2.2 Raw blocks: typed events or one raw region

`Emitter::raw_lines` writes a raw block's lines (trimmed, blank ones skipped):

- **As MIR events** when each line is a MIR line (`raw_line_event`) and the lines nest alone
  (`raw_events`). A MIR line is a block header or closer, or one simple statement (exactly
  one `;`, at the end, no braces), checked with string contents removed. Node-graph and
  `op` lines are simple statements here: they become `Inst` events that MIR does not model
  (`Code::form().modelled == false`).
- **As one `RawRegion`** otherwise: a one-line `if c { x; }`, a dangling `}`, a comment, a
  block that does not nest alone.
- **Whitespace `.air` refuses.** `raw_line_event` returns `None` for a line holding
  whitespace other than a space, a tab or a line break (U+00A0, a form feed). Such a line
  stays in a region, which keeps its text, so `.air`'s lexer still refuses it. Without the
  guard, `'outer:\u{a0}{` would become a typed `Block` and compile what the lexer rejects
  (5B-3 §7.1). `StmtForm` and `CondForm` also carry `air_whitespace`, and a body with such
  an atom is not modelled.

**Blocks left open.** Raw blocks are joined by line breaks only, so `.air` reads a body's
tokens across them. A block may leave an operand, a label or a comment open into the next one
(`raw { temp[0] := global }` then `raw { [34]; }`). The passes read each node's tokens apart,
so they would not see `global[34]` or the label's `:`. Two rules keep this as `.air` reads it:

- A block reads alone (`tokens_read_alone`) when it lexes alone, its braces balance (never
  closing one it did not open), and it holds no tokens or ends in `;` or `}`. A block that
  does not is written as one region. A body holding such a region (`nodes_stand_alone`) is
  read whole, as one region of all its lines, as the old `Text` body was.
- A line becomes an event only if it lexes alone. A block comment or a string that runs on
  past a line keeps the block a region.

The typed builder's `else` check looks past regions of comments alone, which the parser also
reads past. No corpus body takes the whole-body read: the `.air` and the coverage below are
the same with and without these rules.

`RawRegion` (`mir/raw_region.rs`) holds the region's text (`Arc<str>`), its tokens and its
statements (the shape-only parse inside a tree), each read once and shared. `Stmt::Raw` is
a MIR node: it prints its text unchanged, and the node passes treat it as opaque, reading
its tokens and statements where they must (its reads, writes and frame slots).

`layout_free_raw_lines` and `raw_arms_end_alike` now produce events (`raw_events` +
`assemble`) instead of reprinting and parsing the block.

### 2.3 `Finished` is nodes

`Finished` is `{ nodes: Arc<Vec<Stmt>>, modelled: bool }`. `Finished::Text` is gone.

- `from_nodes` sets `modelled` when every atom is modelled and holds only `.air`
  whitespace. `nodes()` returns the nodes only when modelled. `stmts()` returns them
  always, for the passes that also run on unmodelled bodies.
- `from_events` assembles the log. If the log does not nest, which lowering never writes, it
  keeps the whole body as one region, so a malformed body still gets `.air`'s error.
- The keep-layout passes run on `stmts()`: `place_locals_nodes`,
  `assign_frame_slots_nodes`, `drop_unread_entry_save` (nodes), `may_read_global_34`,
  `count_frame_locals`, `frame_words` and the raw-constants prepend. The test
  `typed_frame_reads_are_the_region_reads` checks that each pass gives the same answer on a
  body's nodes as on the whole body held as one region.
- `finish` prepends the entry saves (`let __self_obj = stack_obj;`,
  `let __saved_stack_obj = stack_obj;`) and appends `let ANIM_EVENT_SCRATCH;` as nodes. It
  strips the slot pins from the events, not from text.
- **Finish memo.** Identical bodies share one `Finished` through a process-wide memo keyed
  by the body (`FinishKey`). Comparing deep MIR under the memo's lock serialized the eight
  `check-corpus` workers, and beh4 was 10 % slower. The key now starts with a 64-bit digest
  of the body, hashed outside the lock, and `Code` / `RawRegion` compare by `Arc` pointer
  first. That made the regression flat within noise (§4.3).

### 2.4 Deleted

- `Finished::Text`, `parse_body_shared` and `Body`, the body-by-text memo;
- `AirTree`'s text path: `parse_tree_text`, `shift_tree`, `shift_stmts`, `shift_cond`
  (the deep-stack span shift). `typed_ast` returns `None` only if a tree's header cannot be
  declared, and then the whole module's text is parsed;
- `parser::parse_module_shared`;
- the text forms of `place_locals`, `assign_frame_slots` and `drop_unread_entry_save`
  (a test-only wrapper of the last one remains for the old text tests);
- `body_formats_text`, `Emitter::push`, `Event::code` and `typed::any_cond`.

`LineParser` stays: it reads an `Inst` / `Cond`'s atoms from their spelling (§6).

### 2.5 What changes in `expand`

In 78 of 2,415 files the `.air` text differs. Every difference is whitespace. A comparison
with all whitespace removed is identical for all 78. These are raw blocks that were kept as
text before. Now they are nodes and print canonically. Some of them were wrongly indented
before, such as `} else {` arms one level too shallow.

## 3. Tests

Some tests checked the old `.air` formatting or the old `Text` path. They were updated as
follows:

- `opt.rs` (raw one-liner): the expected `.air` is now canonically indented
  (`if push ..` one level deeper). This is the same code with new whitespace.
- `air_module.rs`:
  - `irregular_built_trees_take_their_texts_parse`: bodies with a comment are now typed
    regions, so the cases that expected the text path now expect typed trees.
  - The nesting-depth test: a one-line block (`'o: { .. }`) is now a region rather than a
    `Text` body. A region under 296 nested `if`s still builds typed. Under 297, the module
    parses its whole text, so the parser's own nesting limit (300) applies, as before. Each
    of the region's braces counts as two levels, a conservative bound.
  - `deeply_nested_trees_build_on_a_small_stack`: the deep tree is dropped on the deep stack,
    since its nodes are recursive.
  - The test-only `parse_tree_text` (a whole-module parse with leading newlines) remains as
    a test helper.
- `mir/tests.rs` (new):
  - `emitter_writes_events_and_rewinds_to_marks`: writes, marks, `truncate`, `split_off`,
    `take` / `set`, and multi-line `inst`.
  - `raw_lines_are_events_or_one_region`: a node-graph line is an unmodelled `Inst`. A
    one-line `if`, a dangling `}` and lines holding U+00A0 each become one region.
  - `typed_frame_reads_are_the_region_reads` (see §2.3).
- `finish_body` tests build their bodies with the test-only `Finished::from_text`.
- Review regressions (§7):
  - `raw_blocks_read_across_their_boundaries` (integration). An `else:` label after an `if`,
    past a comment-only block, is refused. Three split bodies compile to the same bytes as the
    same `.air` in one block: a block comment over two lines with `#[slot(5)]`, a
    `global[34]` read split over two blocks (in a sibling tree's scratch choice), and a label
    split from its `:` after `#[slot(5)]`. Without the fixes, the first case compiles, the
    next two give different bytes, and the last fails to compile.
  - `raw_blocks_left_open_read_with_the_whole_body` (unit): which blocks read alone, and that
    a body holding one that does not is read as one region.

## 4. Verification

### 4.1 Byte-exact parity

The before build (`805357914`, main after #881) and the after build were dumped. The dump
covers 2,382 v78 files (`strict4` and `beh4`) and the 27 open-pack objects plus the pack
FAR.

| Output | Same | Different |
|---|---|---|
| IFF (incl. identical errors) | 2,415 | **0** |
| WAV | 28,350 | **0** |
| open-pack FAR / object list | 2 | **0** |
| `.air` text (no longer required) | 2,337 | 78 (whitespace only, §2.5) |

### 4.2 Typed coverage

Every tree of `check-corpus` (v78 `strict4` and `beh4`) and of open-pack was counted:
56,492 trees in all, 55,998 of them in v78.

| Tree | 5B-3 | 5B-4 | Path |
|---|---|---|---|
| typed, modelled (`Mir`) | 55,247 | 55,247 | typed nodes, all MIR passes |
| typed, with a raw region | — (`Text`) | 1,139 | typed nodes, keep-layout passes, the region opaque |
| typed, an unmodelled `Inst` | — (`Text`) | 106 | typed nodes, keep-layout passes only |
| `Text` (tree text parsed) | 1,245 | **0** | — |
| whole-module text fallback | 0 | **0** | — |

All 56,492 trees (100.0 %) are built from typed nodes by `AirTree::decl`. No tree's text is
parsed. The old 1,245 `Text` bodies are exactly the 1,139 region and 106 unmodelled-`Inst`
trees.

### 4.3 `check-corpus --jobs 8` (release)

Each figure is the best of three interleaved runs of the before (`805357914`) and after
binaries. Other work kept the machine loaded (load average 25–97). The third round ran at
the high end of that range, so its times are well above the first two.

| Corpus | Before | After | Change |
|---|---|---|---|
| v78/strict4 | 15.17 s | 15.25 s | +0.5 % |
| v78/beh4 | 20.61 s | 20.98 s | +1.8 % |

After the review fixes (§7), three more interleaved rounds ran, at load average 12–27:

| Corpus | Before | After | Change |
|---|---|---|---|
| v78/strict4 | 15.12 s | 15.53 s | +2.7 % |
| v78/beh4 | 20.44 s | 21.07 s | +3.1 % |

Both rounds are within the noise of these runs. The compile-only dump of all 2,415 files,
which removes `check-corpus`'s other work, is flat. Best of 5 interleaved runs, at load
average about 15: 4.21 s before, 4.27 s after. An earlier round, before the finish memo was
keyed by a digest (§2.3), measured beh4 at 19.79 s before and 21.85 s after (+10 %).

A first version of the review fix built a region and lexed every line of every raw block.
That cost about 6 % on strict4. The check now reads the block's own `RawCode` tokens, which
are already lexed once per text. A line is lexed alone only when it holds `/*`, `*/` or `"`.

Both corpora: 1,191 files, 0 check failures, 0 failed. Warnings were 8,395 (strict4) and
7,264 (beh4), the same as before.

### 4.4 Gates

All pass with `+1.99.0`:

- `cargo fmt --all --check`;
- `clippy --locked --workspace --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps` for `sims-antics`,
  `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`, with and without
  `--document-private-items`, plus `-p sims-antics-lift --bins`;
- full tests of the four crates (2,445 passed);
- `python3 -B scripts/check_repository.py --history HEAD` with 0 violations.

## 5. Consequences

- Lowering writes MIR. A new lowering site uses the emitter's typed writes, and a splice
  uses marks.
- Every tree in the module is built from nodes. The tree-text parse and its deep-stack span
  shift are gone. A module falls back to its whole text only when a tree's header cannot be
  declared.
- A raw block outside the modelled subset is one opaque node, not a reason to keep the tree
  as text.
- Process-wide memos remaining: `tokenize_shared`, the `RawCode` / `RawRegion` reads, the
  `LineParser` atoms, and the finish memo (now digest-keyed).

What would reopen this: a compiled byte that depends on a raw region being printed and
parsed again rather than kept as written, or a pass that needs a region's statements typed
inside the tree's MIR.

## 6. Left for Wave 5C

- **Atom typing.** `Inst` and `Cond` are still built from their spelling, and
  `Code<F>` / `LineParser` parse it once per distinct text. 101 `inst(&format!(..))` sites
  and 106 header sites (`open_if` / `else_if` / `open_while`) build that spelling with
  `format!`, including the operand-formatting helpers.
- **`out_operand_write_with`** still reads its literal from text.
- **Entry save.** `unread_entry_save_line` checks the printed body (`print_body`) for an
  unread save.
- **Text scans over `events_text`.**
  - `counter_only_read` and `air_writes_cell` (`lower/stmt.rs`);
  - `canonical_locals` and `differing_statement` (`lower/trees.rs`), which diff two
    lowerings by text;
  - `names_token` for keyword names (`lower/tree.rs`).
- **`tokenize_shared`** for the preamble check (`air_module.rs`) and `canonical_locals`.
- **Region depth bail.** A region nested `level + 2 * braces >= 300` deep makes the module
  parse its whole text. That keeps the lexer's nesting error.
- **The 106 unmodelled `Inst` trees** (op lines and node-graph lines in raw blocks). Their
  instructions are typed events, but MIR does not model their forms, so the MIR passes skip
  those trees.
- **`layout_free_raw_lines`** still reprints a layout-free block as lines before
  `raw_events` reads them. A typed reader of `RawCode` statements would replace it.
- **Lift.** `decompile/model.rs` still parses `.air` text. `take_tree_locals` still gives
  `min_locals` objects no locals counts (5B-3 §2.4).

## 7. Review

One review round (GPT-6.2 Sol, read-only) found four issues, all reproduced against
`805357914`. All four come from one cause: the old `Text` path parsed a body's text whole, so
`.air` read tokens across raw blocks, but the passes now read each node apart. Each issue has
a regression test (§3).

1. **A comment-only block hid an `else:`.** `if .. { .. }`, then `raw { /* spacer */ }`, then
   `raw { else: temp[1] := 2; }` compiled, but `.air` refuses it (`expected '{'`). The
   builder's `else` check looked only at the next node. It now skips token-empty regions.
2. **A block comment over two lines turned off `#[slot]` placement.** Each line became an
   instruction that does not lex alone, so placement gave up and the IFF changed. A line now
   becomes an event only if it lexes alone (§2.2).
3. **A `global[34]` read split over two blocks** was missed by the scan, which changed a
   sibling tree's code. A block that does not end a statement now makes the body read whole
   (§2.2).
4. **A label split from its `:`** (`raw { __slot5_x_0 }` then `raw { : temp[0] := 1; }`) was
   rewritten to `local[5]`, which is invalid `.air`. Same fix as 3.

The review found no splice, mark or memo-key defect. After the fixes, the IFF, WAV and FAR
parity in §4.1 is unchanged, and the `.air` text equals the pre-fix build's for all 2,415
files.
