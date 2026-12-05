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

/// A behavioral lift's `source` spelled with the explicit cursor, the way it was spelled before
/// the lift named cursor objects (`docs/decisions/20261205-antics-v3-stage2b-cursor-multiret-extern-abi.md`).
///
/// The lift's `cursor_handle` pass names the object in the cursor: `let obj: Object = E;` for
/// `stack_obj = E;`, `let obj: Object = stack_obj;` for a handle that names a move nothing
/// named, and a `#[stack_obj] obj: Object` parameter (with the caller passing its cursor or
/// handle last) for the object a tree is entered with. The compiler's cursor desugar undoes
/// each of these to the same bytes. A test that checks some other spelling of a behavioral
/// lift matches against this text, so it checks what it was written for whichever object
/// spelling the lift picks; the handle spellings themselves are checked by
/// `v3_stage2b_cursor_handles`.
pub fn cursor_spelling(source: &str) -> String {
    const PARAM: &str = "#[stack_obj] ";
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    // A handle name: `obj` or `obj_N`.
    let handle_at = |s: &str| -> usize {
        let Some(rest) = s.strip_prefix("obj") else {
            return 0;
        };
        let digits = rest
            .strip_prefix('_')
            .map(|r| r.len() - r.trim_start_matches(|c: char| c.is_ascii_digit()).len())
            .unwrap_or(0);
        let len = if digits > 0 { 4 + digits } else { 3 };
        if s[len..].starts_with(is_word) {
            0
        } else {
            len
        }
    };
    let mut promoted: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        if let Some(rest) = trimmed.strip_prefix("let ") {
            let len = handle_at(rest);
            if len > 0 && rest[len..].starts_with(": Object = ") {
                let init = &rest[len + ": Object = ".len()..];
                if init != "stack_obj;" {
                    lines.push(format!("{indent}stack_obj = {init}"));
                }
                continue;
            }
        }
        let mut line = line.to_string();
        // `, #[stack_obj] obj: Object` (or the only parameter) goes, and its tree is noted.
        if let Some(at) = line.find(PARAM) {
            let after = &line[at + PARAM.len()..];
            let len = handle_at(after);
            if len > 0 && after[len..].starts_with(": Object") {
                let end = at + PARAM.len() + len + ": Object".len();
                let start = if line[..at].ends_with(", ") {
                    at - 2
                } else {
                    at
                };
                if let Some(name) = line[..at]
                    .rsplit_once("fn ")
                    .and_then(|(_, n)| n.split('(').next())
                {
                    promoted.push(name.trim().to_string());
                }
                line.replace_range(start..end, "");
            }
        }
        lines.push(line);
    }
    let mut text = lines.join("\n");
    if source.ends_with('\n') {
        text.push('\n');
    }
    // Handle names read as the cursor.
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let prev_word = text[..i].chars().next_back().is_some_and(is_word);
        let len = if prev_word { 0 } else { handle_at(&text[i..]) };
        if len > 0 {
            out.push_str("stack_obj");
            i += len;
        } else {
            let c = text[i..].chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
    }
    // A promoted tree's callers pass the cursor last: drop that argument.
    for name in promoted {
        for (open, sep) in [(format!("{name}("), ", "), (format!("{name}("), "")] {
            let arg = format!("{sep}stack_obj)");
            let mut from = 0;
            while let Some(at) = out[from..].find(&open).map(|a| a + from) {
                let args = at + open.len();
                let Some(close) = out[args..].find(')').map(|c| c + args) else {
                    break;
                };
                let end = close + 1;
                let whole = &out[args..end];
                if whole.ends_with(&arg) && (sep == ", " || whole == arg) {
                    out.replace_range(end - arg.len()..end, ")");
                }
                from = args;
            }
        }
    }
    out
}

/// Whether `lifted` spells `want`, as written or in its [`cursor_spelling`].
pub fn spells(lifted: &str, want: &str) -> bool {
    lifted.contains(want) || cursor_spelling(lifted).contains(want)
}
