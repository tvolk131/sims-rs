//! The helpers of the `sims-antics` integration tests, with the lint ones.

#[path = "../../../sims-antics/tests/integration/common.rs"]
mod base;

pub use base::*;

/// `diags` without the advisory rules: the purity rules (`direct_temp_access`, `raw_stack_obj`)
/// report every `temp[N]` and `stack_obj` a lift keeps, and `if_same_then_else` and
/// `always_returns_const` every twin branch and always-`true` tree a lift cannot prove it may
/// rewrite. They are tracked, not gated, so a lift or fix test that expects a clean lint asserts
/// it of the other rules.
pub fn without_advisory(
    diags: Vec<sims_antics_lint::LintDiagnostic>,
) -> Vec<sims_antics_lint::LintDiagnostic> {
    diags
        .into_iter()
        .filter(|d| !sims_antics_lint::is_advisory_rule(d.rule))
        .collect()
}
