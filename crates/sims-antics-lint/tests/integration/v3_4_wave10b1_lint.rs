//! `.antics` v3.4 Wave 10B-1 under the linter: `hoist_common_tail` reads a one-line match arm
//! (`pat => { S }`, v3.3 Wave 9E-1's layout) as it reads the arm's expanded layout, as Wave
//! 9D-1 did for a one-line `unsafe { S }`. All sources are synthetic.

use crate::v2_helpers::{compile_bytes, of};
use sims_antics::v2::format_v2_source;
use sims_antics_lint::{
    HOIST_COMMON_TAIL, LintFix, apply_fix_plan, lint_v2_common_tail_candidates,
    select_non_overlapping_fixes,
};

/// An object with `level` and `mood` fields, a tree `t` (4210) running `body` and a helper
/// `u` (4211).
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Abacus {{
    level: i16,
    mood: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = 0x7F40_10B1;
}}

impl Abacus {{
    #[bhav(id = 4210)]
    fn t(&mut self) {{
{body}
    }}

    #[bhav(id = 4211)]
    fn u(&mut self) {{
        self.mood = 0;
    }}
}}
"#
    )
}

/// A `match` on `self.level` whose arms are `arms`, then `self.level = 7;`.
fn matched(arms: &str) -> String {
    obj(&format!(
        "        match self.level {{\n{arms}        }}\n        self.level = 7;"
    ))
}

/// The `hoist_common_tail` candidates in `src` (byte-checked or not).
fn candidates(src: &str) -> Vec<sims_antics_lint::LintDiagnostic> {
    lint_v2_common_tail_candidates(src, "abacus.antics")
        .expect("candidates")
        .into_iter()
        .filter(|d| d.rule == HOIST_COMMON_TAIL)
        .collect()
}

/// `src` with every `hoist_common_tail` candidate applied, formatted.
fn hoisted(src: &str) -> String {
    let found = candidates(src);
    let fixes: Vec<&LintFix> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let picked = select_non_overlapping_fixes(&fixes);
    let out = apply_fix_plan(src, &picked).expect("apply").source;
    format_v2_source(&out).expect("format")
}

/// Arm `pat` holding `body` (statements, one a line), in the one-line layout where it has one
/// statement (`pat => { S }`), else expanded; and always expanded.
fn arm(pat: &str, body: &[&str]) -> (String, String) {
    let expanded = format!(
        "            {pat} => {{\n{}            }}\n",
        body.iter()
            .map(|s| format!("                {s}\n"))
            .collect::<String>()
    );
    let one = match body {
        [s] => format!("            {pat} => {{ {s} }}\n"),
        _ => expanded.clone(),
    };
    (one, expanded)
}

/// The `match` of `arms` in the one-line layout and in the expanded one.
fn layouts(arms: &[(&str, &[&str])]) -> (String, String) {
    let (one, expanded): (Vec<String>, Vec<String>) = arms.iter().map(|(p, b)| arm(p, b)).unzip();
    (matched(&one.concat()), matched(&expanded.concat()))
}

#[test]
fn a_one_line_arm_tail_is_hoisted_as_its_expanded_layout_is() {
    for arms in [
        // One arm one line, the other expanded.
        &[
            ("0", &["self.level = 4;"][..]),
            ("_", &["self.mood = 3;", "self.level = 4;"][..]),
        ][..],
        // Every arm one line, one leaving the chain.
        &[
            ("0", &["self.level = 4;"][..]),
            ("1", &["return;"][..]),
            ("_", &["self.level = 4;"][..]),
        ][..],
        // A call tail, the one-line arm last.
        &[
            ("0", &["self.mood = 1;", "self.u();"][..]),
            ("1", &["self.mood = 2;", "self.u();"][..]),
            ("_", &["self.u();"][..]),
        ][..],
    ] {
        let (one, expanded) = layouts(arms);
        assert_ne!(one, expanded);
        // The one-line layout is the formatter's own.
        assert_eq!(format_v2_source(&one).expect("format"), one);
        compile_bytes(&one);
        let (found_one, found_expanded) = (candidates(&one), candidates(&expanded));
        assert_eq!(found_one.len(), 1, "{one}\n{found_one:#?}");
        assert_eq!(found_expanded.len(), 1, "{expanded}");
        assert_eq!(found_one[0].suggestion, found_expanded[0].suggestion);
        let out = hoisted(&one);
        assert_eq!(out, hoisted(&expanded), "{one}");
        assert!(!out.contains("self.level = 4;\n            }"), "{out}");
        compile_bytes(&out);
        // The byte-checked report agrees across the layouts.
        assert_eq!(
            of(&one, HOIST_COMMON_TAIL).len(),
            of(&expanded, HOIST_COMMON_TAIL).len(),
            "{one}"
        );
    }
}

#[test]
fn a_one_line_arm_with_a_comma_is_hoisted() {
    let src = matched(
        "            0 => { self.level = 4; },\n            _ => {\n                self.mood = 3;\n                self.level = 4;\n            }\n",
    );
    compile_bytes(&src);
    let out = hoisted(&src);
    assert!(out.contains("            0 => {},\n"), "{out}");
    assert!(
        out.contains("        }\n        self.level = 4;\n        self.level = 7;"),
        "{out}"
    );
    compile_bytes(&out);
}

#[test]
fn a_one_line_arm_with_a_comment_or_other_statement_stays() {
    let multi = "            _ => {\n                self.mood = 3;\n                self.level = 4;\n            }\n";
    for one in [
        // A comment in the arm, after it, or on the line above.
        "            0 => { /* why */ self.level = 4; }\n",
        "            0 => { self.level = 4; } // why\n",
        "            // why\n            0 => { self.level = 4; }\n",
        // Another statement.
        "            0 => { self.level = 5; }\n",
    ] {
        let src = matched(&format!("{one}{multi}"));
        assert!(candidates(&src).is_empty(), "{src}");
    }
}

#[test]
fn a_one_line_arm_whose_string_holds_braces_is_hoisted_as_its_expanded_layout_is() {
    let tail = r#"Dialog::ok("T", "{x}").show();"#;
    let (one, expanded) = layouts(&[("0", &[tail][..]), ("_", &["self.mood = 3;", tail][..])]);
    assert_eq!(format_v2_source(&one).expect("format"), one);
    let (found_one, found_expanded) = (candidates(&one), candidates(&expanded));
    assert_eq!(found_expanded.len(), 1, "{expanded}");
    assert_eq!(found_one.len(), 1, "{one}");
    assert_eq!(hoisted(&one), hoisted(&expanded), "{one}");
}

#[test]
fn a_one_line_arm_of_two_statements_stays() {
    let src = matched(
        "            0 => { self.mood = 1; self.level = 4; }\n            _ => {\n                self.mood = 3;\n                self.level = 4;\n            }\n",
    );
    // Its last statement shares its line with another: the arm is not hoisted from.
    let found = candidates(&src);
    assert!(
        found
            .iter()
            .all(|d| !d.fix.as_ref().is_some_and(|f| f.edits.len() > 1)),
        "{src}\n{found:#?}"
    );
    assert!(found.is_empty(), "{src}\n{found:#?}");
}

#[test]
fn a_match_whose_scrutinee_holds_a_block_is_left_alone() {
    let src = obj(
        "        match unsafe { temp[0] }\n        {\n            0 => { self.level = 4; }\n            _ => { self.level = 4; }\n        }\n        self.level = 7;",
    );
    assert!(
        candidates(&src).is_empty(),
        "{src}\n{:#?}",
        candidates(&src)
    );
}
