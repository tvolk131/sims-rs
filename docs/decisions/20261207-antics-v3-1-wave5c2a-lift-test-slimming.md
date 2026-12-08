# `sims-antics-lift`: `.antics` v3.1 Wave 5C-2A: Slimming the Lift Tests

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics-lift/tests/` only. No crate source changed: not
  `sims-antics`, `sims-antics-verify`, `sims-antics-lint` or `sims-antics-lift/src/`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:** [`20261207-antics-v3-1-wave5d0-100pct-proof.md`](20261207-antics-v3-1-wave5d0-100pct-proof.md)
  (#884, the base of this wave).

## 1. Result

| | files | lines | integration tests | lib + bin tests |
|---|---:|---:|---:|---:|
| `origin/main` (#884) | 135 | 74,628 | 1,345 | 82 + 7 |
| this wave | 135 | 69,984 | 1,341 | 82 + 7 |
| change | 0 | **−4,644** | −4 | 0 |

The diff is 104 files changed, +4,301 / −8,945. `cargo test -p sims-antics-lift` stays green;
the integration binary runs in about 10 to 20 s, depending on machine load.

Calls into the `.air` text, before and after:

| call | before | after |
|---|---:|---:|
| `.air_source()` (v2 → `.air` text) | 74 | 18 |
| `air(..)` (shared v2 → `.air` helper) | 71 | 30 |
| local `tree_air(..)` helpers and calls | 38 | 0 |
| `lower_air(..)` | 2 | 0 |
| `expand_air(..)` | 6 | 2 |
| `compile_air(..)` (the `.air` front end) | 20 | 19 |

**The −25k to −40k target was not met.** The redundancy sweep found very little strict
redundancy. Almost every test turned out to be a distinct lifter edge case, a distinct
diagnostic, a TreeCheck/verifier soundness case or a distinct compiler shape, and the brief
protects all of those. What could be removed without losing a check is the boilerplate around
the tests, which is about 4.6k lines. Cutting further would mean dropping distinct negative or
bytecode cases, and this wave does not do that.

## 2. Method

1. **Shared helpers** in `tests/integration/common.rs`:
   - `wrap_probe` / `wrap_probe_with` build the standard `Probe` object from its fields, its
     `impl Object` items and its own items.
   - `wrap_object(_with)`, `wrap_tree(_with)`, `wrap_main` and `wrap_sim_main` build a
     one-tree object.
   - `assert_contains_all` asserts that a text holds each of several needles.
   - `assert_same_bytes` asserts that two sources build the same IFF bytes. It replaced six
     local copies.

   A script moved about 400 single-object raw-string fixtures in 42 files onto these helpers.
   It skipped every fixture whose struct name, `NAME` or GUID the test reads elsewhere, and every
   fixture inside a `const` or `format!`. The compiled bytes are unchanged; the full suite
   checks that.
2. **Assertion runs:** a run of `assert!(x.contains(..))` lines on one text became one
   `assert_contains_all` or `lacks` call. Only runs that got shorter were rewritten, and their
   messages were kept as comments.
3. **Redundancy:** five read-only analyses covered the lift waves, the compiler waves, the
   `v2_compiler/` directory, the lint waves and the v2.9/v3 waves. A case was deleted only
   when a named test exercises the same input with an equal or stronger assertion. Each
   covering test was checked before the delete.
4. **`.air` text → compiled checks:** each `.air` substring check became one of:
   - equality of the compiled tree (`format!("{:?}", behaviors[&id])`) or of the IFF bytes
     with a hand-desugared v2 spelling of what the lowering adds (cursor saves, lock
     snapshots, argument copies, loop restores);
   - a direct check on the BHAV: `locals`, `args`, instruction count, operand words, or a
     tree's label;
   - nothing, where the check only fed a failure message or a stronger assertion sat beside
     it.

   "Absence" checks (no snapshot, no copy) became equality with the plain spelling or a
   `locals` count, so they still catch a regression.

## 3. What was removed

Four whole tests, each covered as named:

| removed | covered by |
|---|---|
| `v2_2_bitflags_and_return_error::lint_and_lift::lint_suggests_the_methods` | three `v2_2_step2_lint` tests, which also check that the rewrite builds the same bytes |
| `v3_1_wave3c::a_loop_head_reading_a_moved_handle_is_refused` | `v3_stage2b_cursor_handles::handles_are_immutable_and_not_rebound`, case 3 (same input and message) |
| `v3_stage2_allocators_and_quarantine::unpacked_source_builds_the_bytes_it_did` | `packed_shares_one_word_between_locals_that_never_meet` (same source, same `locals == 3`) |
| `v3_stage2b_multi_return::direct_stores_and_none_match_the_handwritten_tree` | `all_destructuring_forms_bind_the_expected_temps` (the same typed/hand pair, compared byte for byte) |

One test was renamed when its `.air` comparison went:
`formatting_open_pack_keeps_expanded_air_identical` is now
`formatting_open_pack_keeps_compiled_bytes_identical`, and it compares the compiled bytes
before and after formatting.

About 20 single cases inside other tests were also removed, each covered by an identical case
elsewhere:
- three `v2_compiler` negative cases, covered by the same message in `self_binding`, the
  readability flags case and the interop sparse-enum case;
- four lint style cases, covered in `sims-antics-lint` v2_36;
- two `v3_1_wave4b` temp-binding pairs, covered by `temp_binding_names_branch_stores`;
- the omitted-default half of `v3_1_wave3c::a_supplied_default_does_not_move_the_cursor`,
  covered by `v3_stage2b_cursor_handles`;
- the `v2_8` lifecycle `self.run()?` case, covered by the v2_13 hook loop;
- and several more of the same kind.

Every remaining distinct negative diagnostic, bytecode check, open-pack VM run, `equiv*`,
verifier and install-lock test is kept.

## 4. `.air` uses kept

Each of these still needs the `.air` text or the `.air` front end. When Wave 5C retires
`.air`, each should go with it or be rewritten:

- **Tests of the `.air` front end itself (`compile_air`):**
  - `v2_7_compiler`: `air_labels`, `air_counts_blocks`
  - `v2_3_step2_node_order_and_tails`: `node_order_applies_to_lifecycle_trees_and_air`,
    `rewrites_keep_calls_that_read_the_nodes_after_them`, `review_round_1_rewrite_soundness`,
    `review_round_2_callee_libraries_and_frames`
  - `v2_9_mac_strings_expr_pad::mac_strings::the_air_form_names_the_layout`
  - `v2_9_indexed_tail::the_air_field_checks_its_tree`
  - the `.air` library fixtures in `v2_compiler.rs`
- **CLI `expand` and open-pack round trips:** `v2_compiler/cli_pack.rs`,
  `v2_compiler/open_pack.rs`, `sol_r1.rs` and `sol_r2.rs`, plus the CLI `.air` lift mode in
  `v2_fmt_and_decompile::cli_lift_v2_prints_compiling_source`.
- **Exact-lowering tests with many shape needles and no cheap compiled twin:**
  - interop (`v2_compiler/interop.rs`): the extern-calls test and its two save-placement scans;
  - `readability_builtins_animate_frame_and_raw_lower_exactly`;
  - `v2_21`'s nine-case `__ifv` test;
  - `v2_pr_i4_and_std_utils`'s cursor-save-strategy tests, which tell save strategies apart by
    local name, plus its motive-loop, make-new-character, pure-helper and `#` comment tests;
  - the `global[19]` → `[20]` comparison in `v2_2_bitflags_and_return_error`;
  - the tests restored after review (§6), which keep their original `.air` assertions.

## 5. Gates

- `cargo +1.99.0 fmt --all --check`
- `cargo +1.99.0 clippy --locked -j4 -p sims-antics-lift --all-targets -- -D warnings`
- `cargo +1.99.0 test --locked -j4 -p sims-antics-lift`: 82 lib, 7 bin and 1,341 integration
  tests pass.
- `python3 -B scripts/check_repository.py --history HEAD`: 0 violations.

## 6. Review

One review round looked for distinct coverage that had been dropped. It found eleven places
where a port or a delete lost something:
- **Cursor restore:** the `v2_28` direction-builtin twin would still match if the cursor
  restore disappeared.
- **Bridge case:** the `functional → Sim bridge → inherit tree → Sim tree` negative case in
  `v2_pr_i4` was gone.
- **`.air` front end:** the direct header inputs in two `v2_3_step2` tests were gone.
- **`find_best_object`:** the no-clobber pair in `v3_1_wave3a` was gone.
- **Frame size:** frame-size-only checks in `v2_14::round1_review_regressions` and
  `v2_3_step2::locals_and_parameters_beside_temps_already_need_no_copy` would miss a
  staging-order bug.
- **Counts instead of operands:** count-only ports in `pr_e`/`pr_f`, the `for_inversion` and
  `readability` loop tests, `v2_19` sleeps and the `v2_pr_i4` inline tail no longer checked
  the operation itself.
- **Mac strings:** the standalone `.air` Mac-strings parser check was gone.
- **GUIDs:** two lift fixtures (`v2_lift_wave3`, `v2_lift_pr_h_idioms`) whose new owning GUID
  no longer matched the GUID operand they test.

Each of these tests was restored to its original form from `origin/main`, apart from wrapping
one fixture in a shared helper, which keeps its bytes. The restored tests keep their `.air`
assertions until Wave 5C ports them with exact operand checks. Restoring them cost about 420
of the lines removed.
