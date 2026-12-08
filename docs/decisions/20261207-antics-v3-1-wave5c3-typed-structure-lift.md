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
objects in both modes:

PARITY_CHECK_TABLE

### 4.2 Byte-identical lift output

The before build is `95ece27b8`, main after #890. The after build is this branch. The
compared output is every file `lift --v2 --batch m1191.tsv --jobs 4 --overlay` writes:

BYTE_TABLE

### 4.3 Speed (release, `--jobs 4`)

BENCH_TABLE

### 4.4 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- `clippy -p sims-antics -p sims-antics-lift --all-targets -D warnings` passes.
- `rustdoc -D warnings` passes with and without `--document-private-items`, and for
  `-p sims-antics-lift --bins`.
- `cargo test -p sims-antics -p sims-antics-lift`: TEST_COUNT passed, 0 failed.
- `check_repository.py --history HEAD`: 0 violations.

## 5. Consequences

- A new primitive spelling in `decode_named` needs its `PrimitiveCall` too. The fuzz test
  fails if the two disagree.
- The parser stays the reference: the tests check the typed lift against it, and the
  untyped text is unchanged.

What would reopen this: a typed body that differs from the parse of its text, or a lift
byte that depends on the typed path.

## 6. Remaining

- The labeled-CFG lift (`format_bhav_labeled_air_with_arities`) is still text only. The
  decompiler writes it raw, so it needs no typed body.
- `TypedLift` still carries the text: `decompile/model.rs` keeps the lines for raw fallback,
  line ranges and the two-order comparison.
