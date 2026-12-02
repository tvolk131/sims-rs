//! Helpers shared by the integration test modules.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Held for the whole of each `SIMS_INSTALL` sweep, so at most one runs at a time.
///
/// Each sweep keeps up to 64 install archives open. As separate test binaries the
/// sweeps ran one after another; in one process they would otherwise run in parallel
/// and could exhaust the file descriptor limit. Each module has at most one sweep, so
/// this keeps the old one-at-a-time order. A panicking sweep does not block the rest.
pub fn install_sweep_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `diags` without the advisory rules: the purity rules (`direct_temp_access`, `raw_stack_obj`)
/// report every `temp[N]` and `stack_obj` a lift keeps, and `if_same_then_else` and
/// `always_returns_const` every twin branch and always-`true` tree a lift cannot prove it may
/// rewrite. They are tracked, not gated, so a lift or fix test that expects a clean lint asserts
/// it of the other rules.
pub fn without_advisory(
    diags: Vec<sims_antics::v2::LintDiagnostic>,
) -> Vec<sims_antics::v2::LintDiagnostic> {
    diags
        .into_iter()
        .filter(|d| !sims_antics::v2::lint::is_advisory_rule(d.rule))
        .collect()
}
