//! SimAntics (`BHAV`) equivalence verifier and `.antics` spec test runner.
//!
//! - [`verify`]: static and symbolic safety proofs and bounded behavioral
//!   trace-equivalence checks, with every counterexample replayed in `sims-vm`.
//! - [`test_runner`]: the `sims-antics test` harness, which runs `.test.toml` specs against
//!   compiled objects in `sims-vm`, and ([`test_runner::inline`]) runs an object's inline
//!   `#[test] fn`s there.
//!
//! The static `BHAV` facts it shares with the compiler (operand canonicalization, frame
//! uses, local packing, string-table locals, parameter domains, [`LiveContext`]) live in
//! [`sims_antics::analysis`]. See `docs/decisions/20261206-sims-antics-crate-split.md`.

pub mod test_runner;
pub mod verify;

pub use test_runner::inline::{
    DEFAULT_SIM_TURNS, InlineTestOptions, InlineTestOutcome, InlineTestReport,
    run_compiled_inline_tests, run_inline_tests_dir, run_inline_tests_file,
    run_inline_tests_source,
};
pub use verify::{
    EquivMethod, EquivOptions, EquivResult, GUARANTEED_ATTRIBUTES, IffEquivOptions, IffEquivReport,
    IffVerdict, LiveContext, LiveOptions, PackSafetyReport, ResourceReport, ResourceVerdict,
    SafetyCategory, SafetyReport, SafetyViolation, TraceStep, check_bhav_equivalent,
    check_bhav_equivalent_combined, check_bhav_equivalent_with_arities, check_bhav_live_equivalent,
    check_iff_equivalent, verify_iff_safety, verify_object_safety, verify_pack_safety,
};
