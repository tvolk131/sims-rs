//! The `sims-antics` integration tests, built as one test binary with one module per
//! former test binary. A test's full name is now `<module>::<test>`
//! (`cargo test -p sims-antics --test integration <module>::`).
//!
//! Modules that need an optional feature are gated here rather than with `[[test]]
//! required-features`, so a `--no-default-features` build still runs the rest.

mod air_pad;
mod antics_test_cli;
#[cfg(feature = "vm-replay")]
mod antics_test_runner;
mod behavioral_equiv;
#[cfg(feature = "install-catalog")]
mod cli_lift;
mod common;
mod compiler_and_encoders;
mod dependency_weight;
mod equiv_helpers;
mod equiv_pilot_upgrades;
mod equiv_round2;
mod equiv_round3;
mod install_roundtrip;
#[cfg(feature = "vm-replay")]
mod live_equiv;
#[cfg(feature = "vm-replay")]
mod live_equiv_corpus;
mod open_objects_vm;
mod open_pack_behavioral;
mod open_pack_helpers;
mod open_pack_household_sim;
#[cfg(feature = "install-catalog")]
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
mod v2_26_lint_cleanup_and_slots;
mod v2_27_pack_bcon_by_number;
mod v2_28_direction_builtins;
mod v2_29_raw_reduction;
mod v2_2_bitflags_and_return_error;
mod v2_2_lift_polish;
mod v2_2_lint_polish;
mod v2_2_step2_lint;
mod v2_2_temps_and_flags;
mod v2_30_raw_reduction;
mod v2_31_raw_reduction;
mod v2_32_raw_reduction;
mod v2_33_raw_reduction;
mod v2_34_behavioral_polish;
mod v2_35_behavioral_polish_phase1b;
mod v2_36_behavioral_polish_phase1c1;
mod v2_37_behavioral_polish_phase1c2;
mod v2_3_if_let_and_fixes;
mod v2_3_lift_strict_leap;
mod v2_3_step2_node_order_and_tails;
mod v2_4_compiler_upgrades;
mod v2_4_dead_false;
mod v2_4_lift_finale;
mod v2_5_compiler;
mod v2_5_lift_finale;
mod v2_5_lift_locals;
mod v2_5_lint;
mod v2_6_compiler;
mod v2_6_lift_finale;
mod v2_6_lint;
mod v2_7_compiler;
mod v2_7_label_lint;
mod v2_7_lift_step1;
mod v2_7_lint_prep;
mod v2_7_step3;
mod v2_8_compiler;
mod v2_8_lift_step1;
mod v2_8_lint;
mod v2_8_step2_finale;
mod v2_9_cursor_soundness;
mod v2_9_indexed_tail;
mod v2_9_label_break_lint;
mod v2_9_ladder_cost_and_loop_check;
mod v2_9_mac_strings_expr_pad;
mod v2_9_pad4_assign;
mod v2_9_soundness;
mod v2_compiler;
mod v2_fmt_and_decompile;
mod v2_helpers;
mod v2_lift_panic_and_discard;
mod v2_lift_pilot;
mod v2_lift_pr_h_idioms;
mod v2_lift_rust_polish;
mod v2_lift_wave2;
mod v2_lift_wave3;
mod v2_lint;
mod v2_lint_wave2;
mod v2_lint_wave3;
mod v2_lint_wave4;
mod v2_lint_wave5;
mod v2_lint_wave6;
mod v2_panic_and_discard;
mod v2_pr_g;
mod v2_pr_h;
mod v2_pr_h_context;
mod v2_pr_h_cursor;
mod v2_pr_h_inline;
mod v2_pr_h_review;
mod v2_pr_i4_and_std_utils;
mod v2_r3_fixes;
mod v2_rust_syntax;
mod v2_typed_std;
mod v3_stage1_contexts_and_range_match;
mod v3_stage2_allocators_and_quarantine;
mod v3_stage2b_cursor_handles;
mod v3_stage2b_extern_contexts;
mod v3_stage2b_multi_return;
mod v3_stage2b_unsafe_expr;
mod v3_stage3a_struct_trait_impl;
