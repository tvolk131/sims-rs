//! The `sims-antics-verify` integration tests: the equivalence checker, safety verifier and
//! test runner. They build as one test binary with one module per former test binary. A
//! test's full name is `<module>::<test>`
//! (`cargo test -p sims-antics-verify --test integration <module>::`).
//!
//! The shared helpers build on those of the crates this one depends on: `common` and
//! `v2_helpers` include the upstream test binaries' files with `#[path]` and add their own.

mod air_pad;
mod algebra_reads;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod common;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod equiv_helpers;
mod equiv_round3;
mod frame_wins;
mod inline_tests;
mod install_roundtrip;
mod live_equiv;
mod live_equiv_corpus;
mod live_out_audit;
mod local_names;
mod me_is_person;
mod open_objects_vm;
mod structure_lift;
#[allow(dead_code)] // Shared helpers: each test binary uses some of them.
mod v2_helpers;
mod v2_typed_std;
mod vm_diff_fuzz;
