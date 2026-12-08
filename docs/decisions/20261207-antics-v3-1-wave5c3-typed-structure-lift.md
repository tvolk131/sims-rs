# `sims-antics`: `.antics` v3.1 Wave 5C-3: Typed Structure Lift

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** `structure_lift/` (`decode`, `decode_named`, `emitter`, `labeller`,
  `label_printer`, `split_graph`, `entry`), and `sims-antics-lift`'s `decompile/model.rs`
  (and its import list in `decompile.rs`).
- **Builds on:** [Wave 5C-2](20261207-antics-v3-1-wave5c2-typed-builders.md), which typed the
  compile side's builders. This wave does the same for the lift's first step.
- **Policy:** the lift output must not change: every file `lift --v2 --batch` writes for the
  1,191 objects is byte-identical, in strict and behavioral modes.

## 1. Problem

The structured lifter wrote `.air` text. The v2 decompiler then read that text back:
`ordered_lift` (`decompile/model.rs`) called `sims_antics::parser::parse_module` on every
structured lift of every tree to get its statements. That is up to five lifts per tree:

- node order;
- true branch first;
- tails copied, in each order;
- the labelled fallback.

The text was built from instructions the lifter had already decoded, so the parse only
recovered what the lifter knew.

## 2. Decision

### 2.1 The lifter builds the statements

Each decoded instruction carries a `Typed` form next to its text (`decode.rs`):

| Form | Typed statement |
|---|---|
| a primitive | `PrimitiveCall` |
| an expression assignment | `(lhs, AssignOp, rhs)` |
| an expression compare | `(lhs, CompareOp, rhs)` |
| a call | `(id, args, temps)` |
| a raw opcode | `(opcode, operands)` |

The padded spelling of each form is the matching `PrimitiveCall::Padded`. `decode_named`
builds each primitive's `PrimitiveCall` beside its format string, field for field as the
parser reads it.

The emitters (`emitter.rs` for the clean structurer, `label_printer.rs` for labelled loops
and blocks) build the `Vec<ast::Stmt>` as they write each line: `If`, `While`, `Loop`,
`Block`, `Break`, `Continue` and `Return`. Each emitter counts the lines it writes, so every
span is the one the parser gives the same token:

- a statement starts at its line, column `depth * 4 + 1`;
- a condition starts 3 columns after `if ` or 6 after `while `, plus one for a `!`;
- a labelled loop's span is its `while` keyword, after the `'l1: ` prefix.

`!` becomes `Condition::Not`.

Where the parser would refuse the text, the typed lift has no body, as before. That covers
an assignment to a literal (`1 = temp[0]`) and an unlabelled `{` block. An empty tree has an
empty body.

### 2.2 API

New, in `sims_antics::structure_lift`:

- `TypedLift { text, body: Option<Vec<Stmt>> }`;
- `StructuredSpelling { node_order, joins }`;
- `lift_bhav_structured_typed(chunk, opts, arities, spelling) -> Option<TypedLift>`;
- `lift_bhav_structured_labelled_typed(chunk, opts, arities) -> Option<TypedLift>`.

The untyped entry points (`lift_bhav_structured_with_arities`, `_in_node_order`,
`_copying_tails`, `_labelled`, `_with_context`) keep their signatures and text. They are
the typed lift with the body dropped. `sims-antics-verify` and the CLI are unchanged.

### 2.3 The decompiler reads the statements

`ordered_lift` takes a `TypedLift` and keeps its body. A tree no structurer lifts falls back
to its labeled-CFG text with no body, which is what the old parse produced after it filtered
out `@nN:` label bodies. `decompile/model.rs` no longer calls `parse_module`. No production
caller of `parse_module` remains in `sims-antics-lift/src`.

## 3. Tests

`structure_lift/tests/typed.rs`:

- `check` lifts a tree in every typed way: 4 option sets × (4 spellings + labelled). Every
  typed body must equal `parse_module` of its text, and every text must equal the untyped
  entry point's.
- Hand-built trees:
  - `if_else_and_early_return`
  - `while_loop`
  - `loop_break_and_continue`
  - `primitive_call_and_raw_op`: Sleep, a 4-argument call, and an opcode with no named
    spelling
  - `literal_left_hand_side_has_no_body`
  - `empty_tree_has_an_empty_body`
- `random_trees_build_the_parsed_statements`: 4,000 seeded random trees, with operands, branch
  targets, argument and local counts all random. The test asserts that the bodies reach
  every statement kind: `If`, `While`, `Loop`, `Block`, `Break`, `Continue`, `Return`,
  `Primitive`, `Call`, `InlineRawOp`, `Assign`, `Not`, and a loop label.

## 4. Verification

### 4.1 Typed equals parsed, corpus-wide

A check build added an assertion to `ordered_lift` (not committed). It aborted the process
if the typed body differed from `parse_module` of the text. That build lifted all 1,191
objects in both modes. Every structured lift of every tree passed through it, about 120,000
typed-lift calls per mode:

| Mode | Objects | Typed ≠ parsed | Exit | Output vs base |
|---|---|---|---|---|
| strict | 1,191 | **0** | 0 | 1,191 files identical |
| behavioral | 1,191 | **0** | 0 | 1,191 files identical |

The batch summaries match base too:

- strict: 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different;
- behavioral: 2,803 identical, 23,403 equivalent, 0 different.

### 4.2 Byte-identical lift output

The before build is `95ece27b8`, main after #890. The after build is this branch. The
compared output is every file `lift --v2 --batch m1191.tsv --jobs 4 --overlay` writes:

| Mode | Before files | After files | Different | Batch summary |
|---|---|---|---|---|
| strict | 1,191 | 1,191 | **0** | same |
| behavioral | 1,191 | 1,191 | **0** | same |

The after build here is the final one, including the Sol fix (§7). Every comparison is
`diff -rq` of the two output trees. The check build (§4.1) and the instrumented build (§4.3)
match base byte for byte too.

### 4.3 Speed (release, `--jobs 4`)

**The replaced step.** An instrumented build, not committed, timed each typed lift. On the same
call it also timed the untyped lift plus `parse_module` of its text, which is the old path.
The figures are thread CPU summed over the 4 jobs, strict mode, 119,800 structured-lift calls:

| Path | Lift | `parse_module` | Total |
|---|---|---|---|
| old: text, then parse | 8.03 s | 1.69 s | 9.72 s |
| new: typed lift | 8.38 s | — | 8.38 s |
| **change** | +4.3% | −100% | **−1.35 s (−13.8%)** |

The typed lift ran before the untyped one each time, so its cache was colder. The +4.3% is
an upper bound.

**The whole batch.** `lift --v2 --batch`, wall clock and user CPU. Track 8 ran its own lift
batches on the machine throughout, so run-to-run noise is about ±8%:

| Mode | Build | Wall | User |
|---|---|---|---|
| strict | base (first run) | 11:15 | 2,086.6 s |
| strict | base (A/B run) | 10:43 | 2,084.0 s |
| strict | after (A/B run) | 11:49 | 2,075.6 s |
| strict | check build (after + a parse per lift) | 9:13 | 1,951.6 s |
| behavioral | base (first run) | 12:14 | 2,627.8 s |
| behavioral | base (A/B run) | 11:25 | 2,561.7 s |
| behavioral | after, before the Sol fix (A/B run) | 10:51 | 2,526.4 s |
| behavioral | after (final) | 12:19 | 2,682.8 s |
| behavioral | check build | 13:56 | 2,734.4 s |

The step was 9.7 s of the strict batch's ~2,084 s user time (0.5%), and the saving is 0.07%.
The batch is dominated by the equivalence checker, compiling, and the v2 passes, so the
saving does not show in end-to-end time. The check build does a parse per lift on top of
the typed lift. It ran both the fastest and the slowest batches, which shows the noise is
larger than the step. The gain is structural: the decompiler no longer goes through `.air`
text for its statements.

### 4.4 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- `clippy -p sims-antics -p sims-antics-lift --all-targets -D warnings` passes.
- `rustdoc -D warnings` passes with and without `--document-private-items`, and for
  `-p sims-antics-lift --bins`.
- `cargo test -p sims-antics -p sims-antics-lift`: 1,824 passed, 0 failed.
- `check_repository.py --history HEAD`: 0 violations.

## 5. Consequences

- A new primitive spelling in `decode_named` needs its `PrimitiveCall` too. The fuzz test
  fails if the two disagree.
- The parser stays the reference: the tests check the typed lift against it, and the
  untyped text is unchanged.

What would reopen this: a typed body that differs from the parse of its text, or a lift
byte that depends on the typed path.

## 6. Remaining (no change needed now)

- The labeled-CFG lift (`format_bhav_labeled_air_with_arities`) is still text only. The
  decompiler writes it raw, so it needs no typed body.
- `TypedLift` still carries the text: `decompile/model.rs` keeps the lines for raw fallback,
  line ranges and the two-order comparison.

## 7. Review

One Sol round (`gpt-6.2-sol`, high).

- **P2, fixed.** An empty tree that no structurer takes, such as an indexed (kind 4) one,
  fell back to labeled text with no `@nN:` nodes. The old parse gave it an empty body, but
  the first commit gave `None`. `labeled_lift` (`model.rs`) keeps the empty body. The
  regression test `labeled_fallback_body_matches_the_parse` pins it to `parse_module`. It
  covers 5 formats × 2 kinds × 3 argument and trailing-byte headers × 0, 1 and 2 nodes. No
  corpus tree hit this case, and §4.2's output is identical with and without the fix.
- **Test coverage, addressed.** The typed-vs-untyped text check uses the same emitter on
  both sides, so it cannot catch a text regression. The corpus byte comparison (§4.2) covers
  that. The random test now also requires at least 40 `PrimitiveCall` forms (44 reached)
  and both pad forms (`Fill`, `Bytes`).
