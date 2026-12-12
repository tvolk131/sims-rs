//! The `sims-antics` integration tests: the compiler, formatter and encoders. They build as
//! one test binary with one module per former test binary. A test's full name is
//! `<module>::<test>` (`cargo test -p sims-antics --test integration <module>::`).

#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod common;
mod compiler_and_encoders;
mod dependency_weight;
mod v2_2_temps_and_flags;
mod v2_4_compiler_upgrades;
mod v2_4_dead_false;
mod v2_5_compiler;
mod v2_6_compiler;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod v2_helpers;
mod v2_panic_and_discard;
mod v2_pr_g;
mod v2_pr_h_cursor;
mod v2_pr_h_inline;
mod v2_pr_h_review;
mod v2_r3_fixes;
mod v2_shape_and_sound_names;
mod v3_2_wave6a1_ergonomics;
mod v3_2_wave6b1_expr_option;
mod v3_2_wave6b2_enums_and_names;
mod v3_2_wave6c_mut_cursors;
mod v3_2_wave6c_types1;
mod v3_2_wave6c_types2;
mod v3_2_wave6d1_mutex_drop;
mod v3_2_wave6d2b_prep;
mod v3_2_wave6e1_inline_tests;
mod v3_2_wave6f1_const_branch;
mod v3_2_wave6f1_let_mut;
mod v3_2_wave6g1_call_with_temps;
mod v3_2_wave6g3_retired_temps;
mod v3_3_wave7a1_option_try_and_fields;
mod v3_3_wave7b1_compiler_ergonomics;
mod v3_3_wave7c1_unsafe_killers;
mod v3_3_wave7c3_stack_obj_followups;
mod v3_3_wave7d1_restored_cursor_reads;
mod v3_3_wave7e1_let_chains;
mod v3_3_wave7g1_first;
mod v3_3_wave7h1_mixed_bool;
mod v3_3_wave7i1_raw_killers_and_words;
mod v3_3_wave7j1_temp_binding_rel;
mod v3_3_wave8a1_false_edge;
mod v3_3_wave8a1_mut_alias;
mod v3_3_wave8a1_spawn;
mod v3_3_wave8c1_for_mut_walks;
mod v3_3_wave9a1_in_place_if;
mod v3_3_wave9b1_while_let;
mod v3_3_wave9c1_min_max_and_heads;
mod v3_3_wave9d1_unsafe_and_fmt;
mod v3_3_wave9e1_match_arms_and_temp;
mod v3_4_wave10a1_shortcircuit_targets_braceless;
mod v3_4_wave10d1_zerocopy_temp_calls_let_else_find;
mod v3_4_wave10e1_engine_words_and_frame_uses;
mod v3_4_wave11a2_me_words_facing_id_footguns;
