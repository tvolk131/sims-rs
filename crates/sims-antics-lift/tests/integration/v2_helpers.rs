//! The compile and lint helpers of the `sims-antics` and `sims-antics-lint` integration
//! tests, with the lift helpers the `v2_*` lift test modules share. Each lift is asserted to
//! recompile and to lint clean of the gated rules.

#[path = "../../../sims-antics-lint/tests/integration/v2_helpers.rs"]
mod lint;

pub use lint::*;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

/// `f` run while this thread accepts the lifter's intermediate forms
/// ([`sims_antics::v2::lift_syntax_scope`]), such as the staged `f(temps(..))` v3.2 Wave 6G-3
/// retired in a user's file: for the tests of what those forms build inside the lift.
pub fn lifted<T>(f: impl FnOnce() -> T) -> T {
    let _lift = sims_antics::v2::lift_syntax_scope();
    f()
}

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
