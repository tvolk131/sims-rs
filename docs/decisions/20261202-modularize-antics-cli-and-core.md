# Split the `sims-antics` binary, structured lifter, parser and lowering into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/bin/sims-antics.rs`, now `crates/sims-antics/src/bin/sims-antics/main.rs`;
  - `crates/sims-antics/src/structure_lift.rs`, `crates/sims-antics/src/parser.rs` and `crates/sims-antics/src/lower.rs`;
  - their new modules in `bin/sims-antics/`, `structure_lift/`, `structure_lift/tests/`, `parser/` and `lower/`.

This change only moves code. None of these changed:

- any command, flag, exit code, output line or error message of the `sims-antics` binary;
- what the structured lifter emits;
- what the `.air` parser accepts or rejects, and its diagnostics;
- what lowering produces;
- any test assertion.

`Cargo.toml` is untouched. Cargo finds `src/bin/sims-antics/main.rs` as the `sims-antics` binary on its own. `v2/`, `verify/`, `lift.rs`, `encode.rs`, `test_runner/`, `tests/` and every other crate are also untouched.

## Context

| File | Lines | Code | Tests |
| --- | --- | --- | --- |
| `bin/sims-antics.rs` | 5,073 | 4,505 | 568 (7 tests) |
| `structure_lift.rs` | 5,024 | 3,820 | 1,204 (9 tests) |
| `parser.rs` | 3,345 | 3,345 | none |
| `lower.rs` | 2,719 | 2,719 | none |

Each file mixed several separate jobs.

## Decision

Each file is now a root plus one module per job. Each root keeps:

- its module doc, byte for byte;
- its imports;
- the `mod` declarations and the re-exports;
- the types whose private fields several modules use.

A child module can see its parent's private items. So a field-shared type stays in the root, and none of its fields needed a raise. Its impl can still move to the module that does the work. The tables give each file's size after `cargo fmt`.

### `bin/sims-antics.rs` → `bin/sims-antics/main.rs` (5,073 → 276 lines)

The file moved with `git mv`, and its directory holds the new modules. The root keeps:

- `TMP_COUNTER`;
- `CliError`, `OutWriter` and `LiftSummary`, with their impls;
- the field-shared types: `ArityOptions`, `LiftV2LibraryInfo`, `BatchSpec`, `PreparedBatchItem`, `CachedFarDir`, the `CachedInstallCatalog` alias (still behind `install-catalog`) and the `BatchLiftRuntime` struct;
- `main`.

| Module | Lines | Holds |
| --- | --- | --- |
| `args` | 200 | OS argument checks, `BUDGET_ASSUMPTION`, `print_usage`, tree ids, display sanitizing, FAR entry lookup |
| `arities` | 251 | lift failure reasons, `resolve_lift_arities`, both `cfg` variants of `catalog_arities`, `read_override_iff` |
| `inputs` | 215 | exact FAR entry lookup, FAR directory and member reads, `bhav_matches_filter`, bounded regular-file reads |
| `lift` | 752 | `emit_lifted_bhavs` and `cmd_lift` (one 529-line function) |
| `files` | 420 | `duplicates_note`, contained directories and files, `parse_path_and_optional_pack`, `read_regular_text_file`, `write_stdout_line` |
| `dispatch` | 459 | `run` |
| `lift_v2` | 257 | `lift_v2`, the report summary, `lift_v2_library_info` |
| `batch` | 582 | the batch caches, `BatchLiftRuntime`'s impl, `BatchItemOutcome`, manifest parsing, output targets, protected inputs |
| `batch_command` | 309 | `cmd_lift_v2_batch` |
| `commands` | 452 | `cmd_expand`, `cmd_fmt`, `cmd_test`, `cmd_lint` |
| `verify_equiv` | 421 | `cmd_verify_equiv` |
| `tests` | 566 | the 7 unit tests and their helpers, moved whole from `mod tests { … }` |

### `structure_lift.rs` (5,024 → 363 lines)

The root keeps:

- `LiftOptions` and `LiftSymbols`, with their impls;
- `collect_canonical_chunks`, `loaded_str_order` and `extract_lift_symbols_from_iff`;
- the field-shared types `LiftedNodes`, `SplitGraph`, `Labeller` and `StructEmitter`. Their impls are in `split_graph`, `labeller` and `emitter`;
- `LoopCtx`, a private type in the signature of `emit_region` (in `emitter`), which `lift_structured` calls;
- `lift_structured`. The doc comment on `LiftedNodes` links to it, and the link resolves only where `lift_structured` is in scope.

| Module | Lines | Holds |
| --- | --- | --- |
| `comments` | 309 | comment previews, canonical names, operand notes, `instruction_comment` |
| `entry` | 382 | `StructuredLiftOutcome`, the public `lift_bhav_*structured*` entry points, `UnsupportedHeaderReason`, the header precheck, `lift_nodes` |
| `decode` | 276 | operand formatting, `LiftedIns`, `DecodedIns`, `decode_instruction_for_labeled_air`, `lift_instruction` |
| `decode_named` | 864 | `decode_named` (one 860-line function) |
| `split_graph` | 239 | the labelled limits, `lift_bhav_structured_labelled`, `LEdge`, `SplitGraph`'s impl |
| `labeller` | 397 | `LStmt`, `Labeller`'s impl, the labelled-statement cleanup passes |
| `label_printer` | 283 | `LabelPrinter` and `lift_labelled` |
| `dominators` | 240 | dominators, immediate postdominators, loop postdominators |
| `emitter` | 534 | `StructEmitter`'s impl, including `emit_region` |

The tests moved from `mod tests { … }` into `tests.rs` (11 lines) plus five topic files under `structure_lift/tests/`:

| Topic | Lines | Tests |
| --- | --- | --- |
| `roundtrip` | 181 | if/else and while round trips, inline raw ops, loop structuring |
| `primitives` | 332 | the wave 1 and wave 2 primitive round trips; the wave 2 test also covers relaxed padding |
| `padding` | 264 | strict and relaxed padding, inline call arguments |
| `comments` | 180 | symbol comments |
| `regressions` | 256 | `sol_wave2_r1_zero_instruction_while_true_and_localized_str_order_regressions` |

### `parser.rs` (3,345 → 283 lines)

The root keeps:

- the OBJf function table (`FunctionKind`, `FunctionSearch`, `FUNCTION_KINDS`, `function_kind`, `unknown_function_kind`);
- `parse_module`, `parse_module_lenient` and their stack helpers;
- `Parser` and `ConstValue`;
- `CATEGORY_FUNCTION` and `MAX_NESTING_DEPTH`;
- the first block of `impl Parser`, the token helpers `peek` to `expect_u32`. The impl blocks in the child modules use them, and a child sees its parent's private methods, so they needed no raise.

The 3,103-line `impl Parser` (old line 158) is cut into seven `impl Parser {` blocks, at `parse_module`, `parse_block`, `parse_string_ref`, `parse_primitive_call`, `parse_operand_pad` and `parse_condition`.

| Module | Lines | Holds |
| --- | --- | --- |
| `items` | 382 | `parse_module` to `parse_const_decl`: `bcon`, `str` tables, trees, constants |
| `stmts` | 567 | `parse_block` to `parse_primitive_stmt`: statements, raw ops, dead nodes, branches, targets, `if`, `while`, `return`, `idle`, calls |
| `params` | 517 | `parse_string_ref` to `parse_args`, and `parse_operand_pad` to `parse_assign_stmt` |
| `primitive` | 1,229 | `parse_primitive_call` (one 1,223-line function) |
| `operands` | 320 | `parse_condition` to `parse_scoped_member` |
| `names` | 88 | `const_operand`, `is_reserved_ident`, `motive_by_name`, `skill_by_name`, `person_field_by_name` |

`parser/primitive.rs` is the one module over 1,000 lines. It holds a single 1,223-line function. Splitting that function would change code, not just move it, so it is out of scope here.

### `lower.rs` (2,719 → 328 lines)

The root keeps:

- `MAX_BHAV_NODES`, the `TARGET_*` constants, `LoweredModule` and `ModuleSymbols`;
- `bcon_id_to_table`, `lower_module`, `lower_module_with_symbols`, `lower_single_tree_with_symbols` and `lower_module_on_stack`;
- the field-shared `PendingTarget`, `PendingNode`, `TreeUsage`, `JumpScope` and `TreeBuilder`.

The 1,545-line `impl TreeBuilder` (old line 631) is cut into three `impl<'a> TreeBuilder<'a> {` blocks, at `encode_primitive` and `encode_call_operands`.

| Module | Lines | Holds |
| --- | --- | --- |
| `usage` | 320 | `AirLocalUsage`, `air_local_usage`, the tree usage scans |
| `builder` | 255 | `TreeBuilder::new` to `resolve_call_target` |
| `primitive` | 592 | `encode_primitive` (586 lines once rustfmt wraps its `pub(super)` signature) |
| `structured` | 720 | `encode_call_operands` to `resolve_target`: blocks, jump scopes, structured statements, conditions, edges |
| `checks` | 302 | sentinel patching, expression operands, sibling-frame and inline-call checks, node rewrites, trailing targets |
| `tree` | 255 | `lower_tree` |

Every other module is under 800 lines, except `decode_named` (864 lines), which holds a single 860-line function.

### Visibility and paths

- Every `pub` and `pub(crate)` item of the four files keeps its visibility. An item that moved is re-exported from its root, so every `crate::…` and `sims_antics::…` path is unchanged. The `pub` and `pub(crate)` name sets of the four roots and `lib.rs` are identical before and after: 13 in `lower.rs`, 11 in `parser.rs`, 18 in `structure_lift.rs`, 85 in `lib.rs`, and 0 in the binary.
- A private item that another module of the same file needs became `pub(super)`. Its reach is the old module, which is what the private item reached before. There are 85 item raises: 51 in the binary, 22 in `structure_lift/`, 11 in `lower/` and 1 in `parser/`.
- A private method called from another module also became `pub(super)`. There are 58 method raises:
  - 32 `Parser` methods, called across the impl cuts;
  - 15 `TreeBuilder` methods, called across the impl cuts;
  - 8 in `structure_lift/`: `SplitGraph::{nodes_after, rpo, dominators, make_reducible}`, `Labeller::tree`, `StructEmitter::emit_region` and `DecodedIns::{always_true, branching}`;
  - 3 in the binary: `BatchLiftRuntime::{new, far_directory, lift_one}`, called from `batch_command`.
- No struct field was raised.
- The binary's `fn catalog_arities` matched the name of `BatchLiftRuntime`'s method, so the first pass raised it. Only `arities` calls it, so that raise was reverted.

### Tests

The binary's 7 unit tests keep their paths (`tests::…`). The 9 `structure_lift.rs` unit tests keep their names and bodies, and each gained a topic segment, for example `structure_lift::tests::roundtrip::inline_raw_op_works_as_statement_and_if_while_condition`. No other test path changed.

## How it was checked

- **Token audit.** Each original file and its new files were lexed (raw strings, block comments and chars included) and cut into items and impl members. Then the item multisets were compared, ignoring only whitespace, `pub(super)` and trailing commas. Nothing was lost. The only additions are the new module docs, `mod` declarations, imports and re-exports, and the `impl … {` / `}` lines at the cuts. Every string literal matches byte for byte: 765, 523, 1,034 and 81. The test files were not dedented by script, because that would change the raw-string literals that tests compile. rustfmt dedented the code and left the literals alone.
- **Line audit.** The audit leaves out structural lines: the new module docs, `mod` declarations, imports and re-exports, the two inline `mod tests {` … `}` wrappers that became `mod tests;`, and the `impl … {` / `}` lines at the cuts. Outside those, every non-blank original line appears again (trimmed, `pub(super)` ignored). The only other differences are 13 rustfmt reflows:
  - 12 declarations that grew past the width with `pub(super)` and wrapped:
    - binary: `BUDGET_ASSUMPTION`, `read_regular_file_prefix`, `duplicates_note`, `ensure_real_dir`, `write_contained_file`, `summarize_v2_report`;
    - `lower/`: `encode_primitive`, `lower_block`, `slice_uses_sentinel`, `rewrite_nodes`;
    - `structure_lift/`: `format_operand`, `compute_dominators`;
  - one `let payload = read_far_member(…)` in the binary's tests, which fits on one line at the shallower indent.
- **API.** The `pub` and `pub(crate)` name-set diff above is empty.
- **Docs.** `cargo doc --release -p sims-antics --no-deps --lib` gives the same 12 warnings before and after, and 13 with `--document-private-items`, with the same messages. `cargo rustdoc --release -p sims-antics --bin sims-antics -- --document-private-items` adds no binary warnings, before or after. A first cut kept `lift_structured` in `entry`, and that left `LiftedNodes`' doc link to it unresolved. It moved to the root for that reason.
- **Release gate.** The gate ran on `main` (`92f2e3dca`) and on this branch, release builds only:
  - `cargo fmt --all -- --check`: clean;
  - `cargo check --release -p sims-antics --no-default-features`: clean;
  - `cargo test --release -p sims-antics --no-default-features --lib`: 181 passed;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: clean;
  - `cargo build --release -p sims-antics --bin sims-antics`: builds;
  - `cargo test --release -p sims-antics`: 1,844 passed, 0 failed, 0 ignored, on both `main` and the branch (229 lib + 7 binary + 1,608 integration, including the `cli_lift` tests, + 0 doctests). The (name, result) multisets match once the 9 moved tests drop their topic segment. Neither run left anything in `$TMPDIR`.

  The `open-pack/` gates all pass:
  - `build`: 65 of 65 files SHA-256-identical to the v41 reference pack;
  - `check`, `fmt --check` and `verify`, with 28 lock invariants proven and 0 violations;
  - `lint --deny-warnings`: 0;
  - `lint --fix --dry-run`: 0 files;
  - `test`: 156 of 156.

  `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** Two read-only review rounds by GPT-6.2 Sol (high).
  - Round 1 found no P0–P2 issues, and it judged the `parser/primitive.rs` exception acceptable. Its four P3 notes are fixed: this ADR's function and impl line counts, the parser root inventory, the `primitives` test topic's summary and module doc, and this review entry.
  - Round 2 found no P0–P2 issues: attributes and comments stayed with their items, and the new `use super::*` globs change no name resolution. It also ran `cargo build --release -p sims-antics --no-default-features --bin sims-antics` and `cargo clippy --release -p sims-antics --no-default-features --all-targets -- -D warnings`, and both were clean. Its five P3 notes are fixed: the caller of `emit_region` named here, the structural lines the line audit leaves out, the `lower::usage` and `parser::params` module docs, and this entry.
  - After round 2, the gate above ran again on the final commit.

## What would reopen it

A module growing past about 1,000 lines. Then split it the same way. `parser/primitive.rs` is already past that. Splitting `parse_primitive_call` into per-primitive helpers would be a separate change that alters code.
