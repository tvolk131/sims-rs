//! The compile helpers of the `sims-antics` integration tests, with the lint helpers the
//! `v2_*` lint test modules share. The lint helpers lint under [`SOURCE_NAME`] and, like the
//! compile helpers, are `#[track_caller]`.

#[path = "../../../sims-antics/tests/integration/v2_helpers.rs"]
mod compile;

pub use compile::*;
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_antics_lint::{
    LintDiagnostic, LintInput, Severity, apply_fix_plan, fix_v2_input, lint_v2_source,
};

/// Every lint diagnostic for `src`.
#[track_caller]
pub fn lint(src: &str) -> Vec<LintDiagnostic> {
    match lint_v2_source(src, SOURCE_NAME) {
        Ok(diags) => diags,
        Err(e) => panic!("lint failed: {e}\n{src}"),
    }
}

/// The lint diagnostics for `src` from `rule`.
#[track_caller]
pub fn of(src: &str, rule: &str) -> Vec<LintDiagnostic> {
    lint(src).into_iter().filter(|d| d.rule == rule).collect()
}

/// The diagnostics in `diags` from `rule`.
pub fn of_rule<'a>(diags: &'a [LintDiagnostic], rule: &str) -> Vec<&'a LintDiagnostic> {
    diags.iter().filter(|d| d.rule == rule).collect()
}

/// Asserts `rule` reports nothing in `src`.
#[track_caller]
pub fn none(src: &str, rule: &str) {
    let found = of(src, rule);
    assert!(found.is_empty(), "unexpected {rule} in\n{src}\n{found:#?}");
}

/// The one diagnostic `rule` reports in `src`; asserts there is exactly one.
#[track_caller]
pub fn one(src: &str, rule: &str) -> LintDiagnostic {
    let found = of(src, rule);
    assert_eq!(
        found.len(),
        1,
        "expected one {rule} in\n{src}\ngot {found:#?}"
    );
    found.into_iter().next().unwrap()
}

/// `src` with every lint fix applied.
#[track_caller]
pub fn fixed(src: &str) -> String {
    let input = LintInput {
        name: SOURCE_NAME.to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    fix_v2_input(&input).expect("fix").fixed_source
}

/// `src` with every `rule` fix applied; the fixed text builds the bytes `src` does.
#[track_caller]
pub fn fix_rule(src: &str, rule: &str) -> (Vec<LintDiagnostic>, String) {
    let found = of(src, rule);
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert_eq!(fixes.len(), found.len(), "{found:#?}");
    let out = apply_fix_plan(src, &fixes).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    (found, out)
}

/// The `use` line a finding's help asks for, if any.
pub fn import_of(d: &LintDiagnostic) -> Option<String> {
    let help = d.help.as_deref()?;
    let at = help.find("add `use ")?;
    let rest = &help[at + 5..];
    Some(rest[..rest.find('`')?].to_owned())
}

/// Asserts that `source` has exactly one `rule` finding, on the first line of `original`,
/// whose suggestion is `want`, and that writing it in place of `original` (with the `use`
/// line its help names) builds the same bytes. Returns the rewritten source.
#[track_caller]
pub fn rewrites(source: &str, rule: &str, original: &str, want: &str) -> String {
    rewrites_in(source, rule, original, original, want)
}

/// [`rewrites`] where the finding replaces `original` within the unique text `context`.
#[track_caller]
pub fn rewrites_in(source: &str, rule: &str, context: &str, original: &str, want: &str) -> String {
    let d = one(source, rule);
    assert_eq!(d.suggestion.as_deref(), Some(want), "{d:#?}");
    let first = context.lines().next().unwrap_or(context);
    assert_eq!(d.line, line_of(source, first), "{d:#?}");
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(
        source.matches(context).count(),
        1,
        "{context:?} must be unique"
    );
    assert_eq!(
        context.matches(original).count(),
        1,
        "{original:?} in {context:?}"
    );
    let mut fixed = source.replacen(context, &context.replacen(original, want, 1), 1);
    if let Some(line) = import_of(&d) {
        fixed = format!("{line}\n{fixed}");
    }
    assert_eq!(
        compile_bytes(source),
        compile_bytes(&fixed),
        "rewrite builds other bytes:\n{fixed}"
    );
    fixed
}

/// Asserts `src` formats canonically and idempotently, and its formatted text lints clean of
/// the gated rules under the file name `name`.
#[track_caller]
pub fn check_fmt_and_lint(name: &str, src: &str) {
    let formatted = match format_v2_source(src) {
        Ok(formatted) => formatted,
        Err(e) => panic!("{name} fmt: {e}\n{src}"),
    };
    assert!(
        is_v2_formatted(&formatted).expect("is_v2_formatted"),
        "{name} formatted output not canonical"
    );
    assert_eq!(
        format_v2_source(&formatted).expect("reformat"),
        formatted,
        "{name} formatting not idempotent"
    );
    let diags = match lint_v2_source(&formatted, name) {
        Ok(diags) => diags,
        Err(e) => panic!("{name} lint: {e}"),
    };
    let diags = crate::common::without_advisory(diags);
    assert!(
        diags.is_empty(),
        "{name}: expected 0 lint warnings, got: {diags:#?}\n{formatted}"
    );
}

/// `source` with its raw block `raw` written as `native`, and the probe tree's attribute
/// `attr` as `pinned_attr` (with `keep_layout`).
#[track_caller]
pub fn native_pinned(
    source: &str,
    raw: &str,
    native: &str,
    attr: &str,
    pinned_attr: &str,
) -> String {
    assert_eq!(source.matches(raw).count(), 1, "{raw:?}");
    assert_eq!(source.matches(attr).count(), 1, "{attr:?}");
    source
        .replacen(raw, native, 1)
        .replacen(attr, pinned_attr, 1)
}
