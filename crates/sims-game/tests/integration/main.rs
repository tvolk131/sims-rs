//! `sims-game`'s integration tests, built as one binary.
//!
//! Each module was a `tests/<name>.rs` binary of its own. The screenshot
//! ratchet (`tests/ratchet.rs`, `harness = false`) and the UI oracle tour
//! (`tests/ui_oracle_tour.rs`) stay binaries of their own.

mod bobs_and_pets;
mod budget;
mod build_list_doors_windows;
mod cheats_cache_and_open_pack;
mod common;
mod coop_hardening;
mod coop_modals_and_travel;
mod coop_soak;
mod dialog_timer;
mod downtown_arrival;
mod edit_bio;
mod event_icon;
mod goth;
mod help;
mod install_non_modal_dialog;
mod magic_town_arrival;
mod native_hotkeys;
mod neighborhood_shell;
mod neighborhood_sounds;
mod non_modal_dialogs;
mod open_pack_autonomy;
mod open_pack_buy_placement;
mod open_pack_hobbies;
mod open_pack_repair;
mod open_pack_routing;
mod open_pack_skills;
mod open_pack_socials;
mod open_pack_windows_and_plants;
mod open_pack_work;
mod options_and_dialogs;
mod perf_part4;
mod phone_go_downtown;
mod playtest_regressions;
mod polish_tryon_books_nb_and_fast_saves;
mod render_wire_528;
mod save;
mod sound;
mod special_panels_camera_animations;
mod terrain_and_character_detail;
mod trip_requests_and_neighborhood_iff;
mod tuning;
mod ui_polish;
mod ui_wave2_snapshots;
mod wave1_integration;
mod wave2_integration;
mod wave3_coop_integration;
