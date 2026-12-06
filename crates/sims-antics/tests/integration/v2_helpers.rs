//! Compile, lint and assertion helpers shared by the `v2_*` integration test modules.
//!
//! Each helper compiles or lints an in-memory source with the default pack resolver, under
//! [`SOURCE_NAME`] unless it takes a `name`, and panics with the source on failure
//! ([`try_compile`] returns the error's text instead). Every helper that asserts or panics on
//! behalf of a test is `#[track_caller]` and panics in its own body (not in a closure), so a
//! failure points at the test's line.

use sims_antics::CompiledObject;
use sims_antics::v2::decompile::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics::v2::lint::{
    LintDiagnostic, LintInput, Severity, apply_fix_plan, fix_v2_input, lint_v2_source,
};
use sims_antics::v2::{
    PackResolverConfig, compile_expanded_v2_object, compile_v2_source, expand_v2_source_to_objects,
    format_v2_source, is_v2_formatted,
};
use sims_formats::iff::Iff;

/// The file name every unnamed helper compiles and lints its source under.
pub const SOURCE_NAME: &str = "probe.antics";

// ---- compile -------------------------------------------------------------------------------

/// Compiles `src`, or returns the error's text.
pub fn try_compile(src: &str) -> Result<Vec<u8>, String> {
    compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .map_err(|e| e.to_string())
}

/// The IFF bytes `src` compiles to.
#[track_caller]
pub fn compile_bytes(src: &str) -> Vec<u8> {
    compile_object(src).iff_bytes
}

/// The object `src` compiles to.
#[track_caller]
pub fn compile_object(src: &str) -> CompiledObject {
    match compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default()) {
        Ok(object) => object,
        Err(e) => panic!("expected compile ok, got: {e}\n--- source ---\n{src}"),
    }
}

/// The parsed IFF `src` compiles to.
#[track_caller]
pub fn compile_iff(src: &str) -> Iff {
    Iff::parse(compile_bytes(src)).expect("parse IFF")
}

/// The object `src` compiles to under the file name `name`.
#[track_caller]
pub fn compile_named(name: &str, src: &str) -> CompiledObject {
    match compile_v2_source(name, src, &PackResolverConfig::default()) {
        Ok(object) => object,
        Err(e) => panic!("{name} must compile: {e}\n{src}"),
    }
}

/// The bytes of every object `src` declares, in order.
#[track_caller]
pub fn compile_each(src: &str) -> Vec<Vec<u8>> {
    let compiled = expand_v2_source_to_objects(SOURCE_NAME, src, &PackResolverConfig::default())
        .and_then(|objects| {
            objects
                .into_iter()
                .map(|o| compile_expanded_v2_object(o).map(|c| c.iff_bytes))
                .collect()
        });
    match compiled {
        Ok(bytes) => bytes,
        Err(e) => panic!("must compile: {e}\n{src}"),
    }
}

/// The text of the error `src` fails to compile with.
#[track_caller]
pub fn compile_err(src: &str) -> String {
    match compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default()) {
        Ok(_) => panic!("expected a compile error\n--- source ---\n{src}"),
        Err(e) => e.to_string(),
    }
}

/// Asserts `src` fails to compile with a message containing `needle`.
#[track_caller]
pub fn expect_err(src: &str, needle: &str) {
    expect_err_named(SOURCE_NAME, src, needle);
}

/// Asserts `src`, compiled under the file name `name`, fails with a message containing `needle`.
#[track_caller]
pub fn expect_err_named(name: &str, src: &str, needle: &str) {
    let err = compile_v2_source(name, src, &PackResolverConfig::default())
        .expect_err(&format!("{name} must fail:\n{src}"));
    assert!(
        err.message.contains(needle),
        "{name}: expected '{needle}' in: {err}"
    );
}

// ---- lower ---------------------------------------------------------------------------------

/// The `.air` of the first object `src` declares.
#[track_caller]
pub fn air(src: &str) -> String {
    air_named(SOURCE_NAME, src)
}

/// The `.air` of the first object `src`, under the file name `name`, declares.
#[track_caller]
pub fn air_named(name: &str, src: &str) -> String {
    let objects = match expand_v2_source_to_objects(name, src, &PackResolverConfig::default()) {
        Ok(objects) => objects,
        Err(e) => panic!("{name} must expand: {e}\n{src}"),
    };
    objects.into_iter().next().expect("one object").air_source
}

/// The `.air` of the one object `src`, under the file name `name`, declares, once `src` is
/// known to compile.
#[track_caller]
pub fn expand(name: &str, src: &str) -> String {
    compile_named(name, src);
    air_named(name, src)
}

/// The trimmed lines of the tree labelled `name` in `air`, from its header up to its closing
/// `}`.
#[track_caller]
pub fn tree_lines(air: &str, name: &str) -> Vec<String> {
    let Some(at) = air.find(&format!("\"{name}\"")) else {
        panic!("tree {name} in .air:\n{air}");
    };
    let start = air[..at].rfind('\n').map_or(0, |i| i + 1);
    air[start..]
        .lines()
        .take_while(|l| *l != "}")
        .map(|l| l.trim().to_owned())
        .collect()
}

// ---- lint ----------------------------------------------------------------------------------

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

/// The 1-based number of the first line of `src` containing `needle`.
#[track_caller]
pub fn line_of(src: &str, needle: &str) -> usize {
    let Some(index) = src.lines().position(|l| l.contains(needle)) else {
        panic!("{needle:?} not in source");
    };
    index + 1
}

/// The 1-based line and column of the first `needle` in `src`.
#[track_caller]
pub fn position(src: &str, needle: &str) -> (usize, usize) {
    let found = src
        .lines()
        .enumerate()
        .find_map(|(i, l)| l.find(needle).map(|c| (i + 1, c + 1)));
    let Some(at) = found else {
        panic!("{needle:?} not in source");
    };
    at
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

// ---- lift ----------------------------------------------------------------------------------

/// The lift of `iff`, asserted to recompile and to lint clean of the gated rules.
#[track_caller]
pub fn lift_report(iff: &Iff, behavioral: bool) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    let lints = lint_v2_source(&report.source, SOURCE_NAME).expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report
}

/// Asserts `lifted` contains every one of `spellings`.
#[track_caller]
pub fn has(lifted: &str, spellings: &[&str]) {
    for s in spellings {
        assert!(
            crate::common::spells(lifted, s),
            "missing {s:?} in:\n{lifted}"
        );
    }
}

/// Asserts `lifted` contains none of `spellings`.
#[track_caller]
pub fn lacks(lifted: &str, spellings: &[&str]) {
    for s in spellings {
        assert!(!lifted.contains(s), "unexpected {s:?} in:\n{lifted}");
    }
}

/// Lifts `source`'s object in strict or behavioral mode: every tree proven, the text compiles
/// again and lints clean of the gated (non-advisory) rules.
#[track_caller]
pub fn lift_source(source: &str, behavioral: bool) -> String {
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&compile_iff(source), &options).expect("lift");
    assert!(report.compiled);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    compile_iff(&report.source);
    let lints = lint_v2_source(&report.source, SOURCE_NAME).expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report.source
}

/// Lifts `src` in both modes: every tree is proven identical, the text has no `raw { }` and
/// holds each of `want`, and it builds and lints clean of the gated (non-advisory) rules.
#[track_caller]
pub fn lifts_to(src: &str, want: &[&str]) {
    lifts_to_in_each_mode(src, want, want);
}

/// [`lifts_to`] with what the strict text must hold (`strict`) apart from what the
/// behavioral text must (`behavioral`): a behavioral lift may name the cursor as a handle
/// where a strict one reads it in `unsafe { }`.
#[track_caller]
pub fn lifts_to_in_each_mode(src: &str, strict: &[&str], behavioral_want: &[&str]) {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    for (behavioral, want) in [(false, strict), (true, behavioral_want)] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(report.compiled);
        let lifted = &report.source;
        // A behavioral lift holds Identical and Equivalent as one proven standing.
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)
                    || (behavioral && matches!(t.check, TreeCheck::Equivalent))),
            "{:?}\n{lifted}",
            report.trees
        );
        for w in want {
            assert!(crate::common::spells(lifted, w), "missing {w:?}:\n{lifted}");
        }
        assert!(!lifted.contains("raw {"), "{lifted}");
        compile_bytes(lifted);
        let lints = lint_v2_source(lifted, SOURCE_NAME).expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{lifted}");
    }
}

/// Lifts `src` unchecked (every spelling on) and in both checked modes: `kept` stays a raw
/// line, and every checked tree is proven identical.
#[track_caller]
pub fn keeps_raw(src: &str, kept: &str) {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let unchecked = DecompileV2Options {
        validate: false,
        ..DecompileV2Options::default()
    };
    let lifted = decompile_iff_to_v2_report(&iff, &unchecked)
        .expect("lift")
        .source;
    assert!(lifted.contains(kept), "missing {kept:?}:\n{lifted}");
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        let lifted = &report.source;
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)),
            "{:?}\n{lifted}",
            report.trees
        );
        assert!(lifted.contains(kept), "missing {kept:?}:\n{lifted}");
    }
}
