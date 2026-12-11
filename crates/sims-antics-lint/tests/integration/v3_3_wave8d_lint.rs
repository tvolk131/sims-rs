//! `.antics` v3.3 Wave 8D under the linter: `collapsible_if_chain` writes a chain whose
//! bodies hold comments with them (an arm testing several values stays a chain); `manual_while` writes a loop holding only its test as
//! `while !c {}`. Each is reported only where it builds the same bytes. All sources are
//! synthetic.

use crate::v2_helpers::{compile_bytes, fix_rule, none, one};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics_lint::{COLLAPSIBLE_IF_CHAIN, MANUAL_WHILE};

/// An object with field `u` and a public tree `t` (4200) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Abacus {{
    u: i16,
    w: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = 0x7F40_0813;
}}

impl Abacus {{
    #[bhav(id = 4200)]
    pub fn t(&mut self) {{
{body}
    }}
}}
"#
    )
}

/// `src` with every `rule` fix applied (the same bytes), checked formatted.
#[track_caller]
fn fixed(src: &str, rule: &str) -> String {
    let (_, out) = fix_rule(src, rule);
    assert!(is_v2_formatted(&out).expect("fmt"), "{out}");
    none(&out, rule);
    out
}

#[test]
fn an_arm_testing_two_values_stays_a_chain() {
    // `x == a || x == b` would be the or-pattern `a | b`; the lift's idiom floors count the
    // `||` test, so the chain stays (a decision for the floors, v3.3 Wave 8D's record).
    let src = obj("        if self.u == 1 || self.u == 2 {
            self.w = 1;
        } else if self.u == 3 {
            self.w = 2;
        } else if self.u == 4 {
            self.w = 3;
        } else {
            self.w = 4;
        }");
    compile_bytes(&src);
    none(&src, COLLAPSIBLE_IF_CHAIN);
}

#[test]
fn a_comment_in_a_body_is_written_with_its_arm() {
    let src = obj("        if self.u == 1 {
            // the first
            self.w = 1;
        } else if self.u == 2 {
            self.w = 2; // the second
        } else if self.u == 3 {
            self.w = 3;
        } else {
            /* the rest */
            self.w = 4;
        }");
    one(&src, COLLAPSIBLE_IF_CHAIN);
    let out = fixed(&src, COLLAPSIBLE_IF_CHAIN);
    assert!(
        out.contains(
            "            1 => {
                // the first
                self.w = 1;
            }
            2 => {
                self.w = 2; // the second
            }"
        ) && out.contains(
            "            _ => {
                /* the rest */
                self.w = 4;
            }"
        ),
        "{out}"
    );
}

#[test]
fn a_comment_the_match_would_drop_keeps_the_chain() {
    // A ladder's arm is written as the range its bound leaves: a comment in its test has
    // nowhere to go.
    let ladder = |note: &str| {
        obj(&format!(
            "        if self.u < 5{note} {{
            self.w = 1;
        }} else if self.u < 10 {{
            self.w = 2;
        }} else if self.u < 20 {{
            self.w = 3;
        }} else {{
            self.w = 4;
        }}"
        ))
    };
    one(&ladder(""), COLLAPSIBLE_IF_CHAIN);
    let src = ladder(" /* low */");
    compile_bytes(&src);
    none(&src, COLLAPSIBLE_IF_CHAIN);
    // A nested comment in a body is one comment: its inner `*/` does not end it, so the
    // body's comments are not taken for the bound's.
    let src = ladder(" /* low */").replace(
        "            self.w = 1;",
        "            /* outer /* inner */ \" */\n            self.w = 1;",
    );
    compile_bytes(&src);
    none(&src, COLLAPSIBLE_IF_CHAIN);
}

#[test]
fn a_loop_holding_only_its_test_is_an_empty_while() {
    let src = obj("        loop {
            if self.u == 3 {
                break;
            }
        }
        self.w = 1;");
    one(&src, MANUAL_WHILE);
    let out = fixed(&src, MANUAL_WHILE);
    assert!(
        out.contains("        while !(self.u == 3) {}\n        self.w = 1;"),
        "{out}"
    );
}
