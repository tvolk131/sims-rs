//! `.antics` v3.4 Wave 10D-2 under the linter: `hoist_common_tail` reads a brace-less match
//! arm (`pat => S,`) as it reads the arm's braced layout (`pat => { S; }`): a bare exit or an
//! assignment is the statement `S;`, an expression the arm's value. All sources are synthetic.

use crate::v2_helpers::compile_bytes;
use sims_antics::v2::format_v2_source;
use sims_antics_lint::{
    HOIST_COMMON_TAIL, LintFix, apply_fix_plan, lint_v2_common_tail_candidates,
    select_non_overlapping_fixes,
};

/// An object with `level` and `mood` fields, a tree `t` (4220) running `body` and a helper
/// `u` (4221).
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Abacus {{
    level: i16,
    mood: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = 0x7F40_10D2;
}}

impl Abacus {{
    #[bhav(id = 4220)]
    fn t(&mut self) {{
{body}
    }}

    #[bhav(id = 4221)]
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

const EXPANDED: &str = "            _ => {\n                self.mood = 3;\n                self.level = 4;\n            }\n";

#[test]
fn a_braceless_arm_tail_is_hoisted_as_its_braced_layout_is() {
    for (braceless, braced) in [
        // An assignment, with its comma.
        (
            format!("            0 => self.level = 4,\n{EXPANDED}"),
            format!("            0 => {{ self.level = 4; }}\n{EXPANDED}"),
        ),
        // The last arm, without its comma.
        (
            "            0 => {\n                self.mood = 3;\n                self.level = 4;\n            }\n            _ => self.level = 4\n".to_owned(),
            "            0 => {\n                self.mood = 3;\n                self.level = 4;\n            }\n            _ => { self.level = 4; }\n".to_owned(),
        ),
        // Every arm brace-less, one leaving the chain (left as it is).
        (
            "            0 => self.level = 4,\n            1 => return,\n            _ => self.level = 4,\n".to_owned(),
            "            0 => { self.level = 4; }\n            1 => return,\n            _ => { self.level = 4; }\n".to_owned(),
        ),
    ] {
        let (braceless, braced) = (matched(&braceless), matched(&braced));
        compile_bytes(&braceless);
        assert_eq!(compile_bytes(&braceless), compile_bytes(&braced));
        let (found, found_braced) = (candidates(&braceless), candidates(&braced));
        assert_eq!(found.len(), 1, "{braceless}\n{found:#?}");
        assert_eq!(found_braced.len(), 1, "{braced}");
        assert_eq!(found[0].suggestion, found_braced[0].suggestion);
        let out = hoisted(&braceless);
        assert_eq!(out, hoisted(&braced), "{braceless}");
        assert!(out.contains("        }\n        self.level = 4;\n        self.level = 7;"), "{out}");
        compile_bytes(&out);
    }
}

#[test]
fn a_braceless_arm_value_comment_or_other_statement_stays() {
    for one in [
        // An expression: the arm's value, never a statement to hoist.
        "            0 => self.u(),\n",
        // A comment after it, or on the line above.
        "            0 => self.level = 4, // why\n",
        "            // why\n            0 => self.level = 4,\n",
        // Another statement.
        "            0 => self.level = 5,\n",
    ] {
        let tail = if one.contains("self.u()") {
            "self.u();"
        } else {
            "self.level = 4;"
        };
        let multi = format!(
            "            _ => {{\n                self.mood = 3;\n                {tail}\n            }}\n"
        );
        let src = matched(&format!("{one}{multi}"));
        compile_bytes(&src);
        assert!(
            candidates(&src).is_empty(),
            "{src}\n{:#?}",
            candidates(&src)
        );
    }
}

/// An object with `level` and `mood` fields and the trees `items`.
fn trees(items: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Abacus {{
    level: i16,
    mood: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = 0x7F40_10D2;
}}

impl Abacus {{
{items}
}}
"#
    )
}

#[test]
fn a_braceless_arm_tail_value_split_call_or_nested_match_is_left_alone() {
    for src in [
        // A bare value at a body's tail is an implicit `return`: `false;` is no statement.
        trees(
            "    #[bhav(id = 4220)]\n    fn t(&mut self) -> bool {\n        match self.level {\n            0 => false,\n            _ => false,\n        }\n    }\n",
        ),
        // A `,` inside a call's arguments that go on to the next line ends no arm.
        trees(
            "    #[bhav(id = 4220)]\n    fn t(&mut self) {\n        match self.level {\n            0 => self.level = self.pick(1,\n                2),\n            _ => self.level = self.pick(1,\n                3),\n        }\n        self.level = 7;\n    }\n\n    #[bhav(id = 4221)]\n    #[ret(temp = 0)]\n    fn pick(&mut self, a: i16, b: i16) -> i16 {\n        a + b\n    }\n",
        ),
        // A `match` that is a brace-less arm's body: its tail after it would be a second
        // statement in that arm.
        trees(
            "    #[bhav(id = 4220)]\n    fn t(&mut self) {\n        match self.level {\n            0 =>\n                match self.mood {\n                    0 => self.level = 4,\n                    _ => self.level = 4,\n                }\n            _ => {}\n        }\n        self.level = 7;\n    }\n",
        ),
    ] {
        compile_bytes(&src);
        assert!(
            candidates(&src).is_empty(),
            "{src}\n{:#?}",
            candidates(&src)
        );
    }
}
