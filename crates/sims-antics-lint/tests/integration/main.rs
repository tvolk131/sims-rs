//! The `sims-antics-lint` integration tests: the linter. They build as one test binary with
//! one module per former test binary. A test's full name is `<module>::<test>`
//! (`cargo test -p sims-antics-lint --test integration <module>::`).
//!
//! The shared helpers build on those of the crates this one depends on: `common` and
//! `v2_helpers` include the upstream test binaries' files with `#[path]` and add their own.

#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod common;
mod v2_26_lint_cleanup_and_slots;
mod v2_27_pack_bcon_by_number;
mod v2_2_step2_lint;
mod v2_36_behavioral_polish_phase1c1;
mod v2_3_if_let_and_fixes;
mod v2_5_lint;
mod v2_6_lint;
mod v2_7_label_lint;
mod v2_7_lint_prep;
mod v2_8_lint;
mod v2_9_label_break_lint;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod v2_helpers;
mod v2_lint_wave2;
mod v2_lint_wave3;
mod v2_lint_wave4;
mod v2_lint_wave5;
mod v2_lint_wave6;
mod v2_pr_h;
mod v2_pr_h_context;
mod v2_rust_syntax;
mod v3_2_wave6a1_lint;
mod v3_2_wave6b1_lint;
mod v3_2_wave6b2_lint;
mod v3_2_wave6c_lint;
mod v3_2_wave6c_types1_lint;
mod v3_2_wave6c_types2_lint;
mod v3_2_wave6d1_lint;
mod v3_2_wave6d2b_prep_lint;
mod v3_2_wave6e1_lint;
mod v3_2_wave6f1_lint;
mod v3_2_wave6g1_lint;
mod v3_2_wave6g3_lint;
mod v3_3_wave7a1_lint;
mod v3_3_wave7c2_lint;
mod v3_3_wave7d2_common_tail_lint;
mod v3_3_wave7e2_lint;
mod v3_3_wave7h2_invert_tail_lint;
mod v3_3_wave7h3_lint;
mod v3_3_wave7j2_lint;
mod v3_3_wave8a2_lint;
mod v3_3_wave8b1_lint;
mod v3_3_wave8d_lint;
mod v3_3_wave9b2_lint;
mod v3_3_wave9c2_lint;
mod v3_3_wave9d1_lint;
mod v3_4_wave10b1_lint;
mod v3_4_wave10d2_lint;
mod v3_4_wave11b1_lint;
mod v3_stage1_contexts_and_range_match;
