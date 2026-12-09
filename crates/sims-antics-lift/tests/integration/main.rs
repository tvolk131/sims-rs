//! The `sims-antics-lift` integration tests: the decompiler and the `sims-antics` command.
//! They build as one test binary with one module per former test binary. A test's full name
//! is `<module>::<test>` (`cargo test -p sims-antics-lift --test integration <module>::`).
//!
//! The shared helpers build on those of the crates this one depends on: `common` and
//! `v2_helpers` include the upstream test binaries' files with `#[path]` and add their own.

mod antics_test_cli;
mod antics_test_runner;
mod behavioral_equiv;
mod check_corpus_cli;
mod cli_lift;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod common;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod equiv_helpers;
mod equiv_pilot_upgrades;
mod equiv_round2;
mod live_equiv;
mod open_pack_behavioral;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod open_pack_helpers;
mod open_pack_household_sim;
mod structured_equiv;
mod v2_10_const_branch_specialization;
mod v2_10_readability_guards_and_engine_words;
mod v2_11_syntax_mod_bcon_strings_bits;
mod v2_12_syntax_sound_slot_const_for;
mod v2_13_syntax_self_impl_object_state;
mod v2_14_zero_temp_phase1;
mod v2_15_zero_temp_phase2;
mod v2_16_structured_autofix;
mod v2_17_builders_and_mut_out_params;
mod v2_18_explicit_bool_and_init_strictness;
mod v2_19_std_expansion_and_idiom_lints;
mod v2_20_purity_pass_and_std_followups;
mod v2_21_ergonomics_lints_and_if_expr;
mod v2_22_params_slots_and_if_cleanups;
mod v2_23_ergonomics;
mod v2_24_value_random;
mod v2_25_for_loop_inversion;
mod v2_28_direction_builtins;
mod v2_29_raw_reduction;
mod v2_2_bitflags_and_return_error;
mod v2_2_lift_polish;
mod v2_2_lint_polish;
mod v2_30_raw_reduction;
mod v2_31_raw_reduction;
mod v2_32_raw_reduction;
mod v2_33_raw_reduction;
mod v2_34_behavioral_polish;
mod v2_35_behavioral_polish_phase1b;
mod v2_37_behavioral_polish_phase1c2;
mod v2_3_lift_strict_leap;
mod v2_3_step2_node_order_and_tails;
mod v2_4_lift_finale;
mod v2_5_lift_finale;
mod v2_5_lift_locals;
mod v2_6_lift_finale;
mod v2_7_compiler;
mod v2_7_lift_step1;
mod v2_7_step3;
mod v2_8_compiler;
mod v2_8_lift_step1;
mod v2_8_step2_finale;
mod v2_9_cursor_soundness;
mod v2_9_indexed_tail;
mod v2_9_ladder_cost_and_loop_check;
mod v2_9_mac_strings_expr_pad;
mod v2_9_pad4_assign;
mod v2_9_soundness;
mod v2_compiler;
mod v2_fmt_and_decompile;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod v2_helpers;
mod v2_lift_panic_and_discard;
mod v2_lift_pilot;
mod v2_lift_pr_h_idioms;
mod v2_lift_rust_polish;
mod v2_lift_wave2;
mod v2_lift_wave3;
mod v2_lint;
mod v2_pr_i4_and_std_utils;
mod v3_1_wave1;
mod v3_1_wave2b;
mod v3_1_wave2c;
mod v3_1_wave3a;
mod v3_1_wave3b;
mod v3_1_wave3c;
mod v3_1_wave4a;
mod v3_1_wave4b;
mod v3_1_wave5d0;
mod v3_2_wave6a2_assert_lift;
mod v3_2_wave6b_lift;
mod v3_2_wave6c2_lift;
mod v3_2_wave6d_lift;
mod v3_2_wave6f2_lifter_polish;
mod v3_2_wave6g2_lift;
mod v3_3_wave6h_lift;
mod v3_3_wave7c2_lift;
mod v3_stage2_allocators_and_quarantine;
mod v3_stage2b_cursor_handles;
mod v3_stage2b_extern_contexts;
mod v3_stage2b_multi_return;
mod v3_stage2b_unsafe_expr;
mod v3_stage3a_struct_trait_impl;
mod v3_stage3b_cutover;
