//! `lift --v2` writes the error exit as `panic!();` and a call whose result nothing tests as
//! `let _ = f();` (#475's forms), in strict and in behavioral mode. Each lifted file builds to
//! the same bytes as its older spelling (`if f() {}`), and `raw { }` keeps `.air`'s own syntax
//! (`return error;` there). Every object is synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::{compile_bytes, has, lacks};
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

/// Lifts `source`'s object: every tree proven, the text compiles again and lints clean.
fn lift(source: &str, behavioral: bool) -> String {
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let iff = Iff::parse(compile_bytes(source)).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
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
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report.source
}

fn lift_both(source: &str) -> [String; 2] {
    [lift(source, false), lift(source, true)]
}

/// `lifted` written back in the older spellings builds the same bytes.
fn same_bytes_as_older_spelling(lifted: &str) {
    let older = lifted
        .lines()
        .map(|line| match line.trim_start().strip_prefix("let _ = ") {
            Some(call) => {
                let indent = &line[..line.len() - line.trim_start().len()];
                format!("{indent}if {} {{}}", call.trim_end_matches(';'))
            }
            None => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    // `panic!()` has no older spelling any more (`return error;` returns a value named
    // `error`), so a file with no `let _` has nothing to compare.
    if older != lifted {
        assert_eq!(compile_bytes(&older), compile_bytes(lifted), "{older}");
    }
}

#[test]
fn the_error_exit_is_panic() {
    let source = r#"#[derive(Default)]
struct FableDiscardExit {}

impl Object for FableDiscardExit {
    const NAME: &str = "Fable Discard Exit";
    const GUID: u32 = 0x7E00_0175;
}

impl FableDiscardExit {
    #[bhav(id = 4300)]
    fn check(&mut self) {
        if temp[0] == 1 {
            panic!();
        }
        temp[1] = 2;
    }
}
"#;
    for lifted in lift_both(source) {
        // Indentation aside: a behavioral lift keeps the temps in `unsafe { }`.
        let flat: String = lifted.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        has(&flat, &["if temp[0] == 1 {\npanic!();\n}"]);
        lacks(&lifted, &["return error"]);
        same_bytes_as_older_spelling(&lifted);
    }
}

#[test]
fn an_unused_call_result_is_let_underscore() {
    let source = r#"#[derive(Default)]
struct FableDiscardCalls {}

impl Object for FableDiscardCalls {
    const NAME: &str = "Fable Discard Calls";
    const GUID: u32 = 0x7E00_0176;
}

impl FableDiscardCalls {
    #[bhav(id = 4300, label = "Serve")]
    fn serve(&mut self) {
        if self.make_food() {}
        if !self.make_food() {}
        if temp[0] == 1 {}
        temp[1] = 1;
    }

    #[bhav(id = 4301, label = "Make Food")]
    fn make_food(&mut self) -> bool {
        return temp[2] == 3;
    }
}
"#;
    for (behavioral, lifted) in [false, true].into_iter().zip(lift_both(source)) {
        has(&lifted, &["let _ = self.make_food();"]);
        lacks(
            &lifted,
            &["if self.make_food() {}", "if !self.make_food() {}"],
        );
        if behavioral {
            // `needless_if`: a pure test with nothing under it goes (behavioral mode compares
            // no bytes, so an identical tree takes it too).
            lacks(&lifted, &["if temp[0] == 1 {}"]);
        } else {
            // A comparison is no call: it keeps its `if`.
            has(&lifted, &["if temp[0] == 1 {}"]);
        }
        same_bytes_as_older_spelling(&lifted);
    }
}

#[test]
fn a_result_call_that_fails_out_is_still_the_question_mark() {
    let source = r#"#[derive(Default)]
struct FableDiscardTry {}

impl Object for FableDiscardTry {
    const NAME: &str = "Fable Discard Try";
    const GUID: u32 = 0x7E00_0177;
}

impl FableDiscardTry {
    #[bhav(id = 4300, label = "Serve")]
    fn serve(&mut self) {
        if !self.make_food() {
            panic!();
        }
        if self.make_food() {} else {
            panic!();
        }
        temp[1] = 1;
    }

    #[bhav(id = 4301, label = "Make Food")]
    fn make_food(&mut self) -> Result {
        if temp[2] == 3 {
            panic!();
        }
        return true;
    }
}
"#;
    for lifted in lift_both(source) {
        has(&lifted, &["make_food()?;"]);
        lacks(&lifted, &["return error", "let _ = make_food();"]);
    }
}

#[test]
fn raw_code_keeps_its_own_syntax() {
    let source = r#"#[derive(Default)]
struct FableDiscardRaw {}

impl Object for FableDiscardRaw {
    const NAME: &str = "Fable Discard Raw";
    const GUID: u32 = 0x7E00_0178;
}

impl FableDiscardRaw {
    #[bhav(id = 4300, label = "Count", locals = 0)]
    fn count(&mut self) {
        raw {
            @n0:
            call 4301(temps) -> true: @n1, false: @n1;
            @n1:
            scope(21, 3) := bcon[1];
            expr(temp[0] == 1) -> true: true, false: error;
        }
    }

    #[bhav(id = 4301, label = "Tick", locals = 0)]
    fn tick(&mut self) -> bool {
        return temp[2] == 3;
    }
}
"#;
    for lifted in lift_both(source) {
        // The raw block is `.air`, left as it is; the code around it takes the v2 forms.
        let raw = lifted.find("raw {").expect("a raw block");
        let end = raw + lifted[raw..].find('}').expect("its end");
        let body = &lifted[raw..end];
        has(body, &["scope(21, 3) :="]);
        lacks(body, &["panic!", "let _ ="]);
        has(&lifted[end..], &["panic!();"]);
        same_bytes_as_older_spelling(&lifted);
    }
}
