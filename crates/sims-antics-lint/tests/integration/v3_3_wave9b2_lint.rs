//! `.antics` v3.3 Wave 9B-2 under the linter: `collapsible_if_chain` writes an arm testing
//! several values of its key (`x == a || x == b`) as the or-pattern `a | b`, and
//! `unused_label` takes a label off a `while let` loop whole (`'l: while let ..` to `while
//! let ..`). Each is reported only where it builds the same bytes. All sources are synthetic.

use crate::v2_helpers::{compile_bytes, fix_rule, none, one};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics_lint::{COLLAPSIBLE_IF_CHAIN, UNUSED_LABEL};

/// An object with fields `u` and `w` and a public tree `t` (4200) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Abacus {{
    u: i16,
    w: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = 0x7F40_09B2;
}}

impl Abacus {{
    #[bhav(id = 4200)]
    pub fn t(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{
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
fn an_arm_testing_two_values_is_an_or_pattern() {
    let src = obj("        if self.u == 1 || self.u == 2 {
            self.w = 1;
        } else if self.u == 3 {
            self.w = 2;
        } else if self.u == 4 || self.u == 5 || self.u == 6 {
            self.w = 3;
        } else {
            self.w = 4;
        }
        true");
    one(&src, COLLAPSIBLE_IF_CHAIN);
    let out = fixed(&src, COLLAPSIBLE_IF_CHAIN);
    assert!(out.contains("match self.u {"), "{out}");
    assert!(out.contains("1 | 2 => "), "{out}");
    assert!(out.contains("4 | 5 | 6 => "), "{out}");
    assert!(!out.contains("||"), "{out}");
}

#[test]
fn an_or_over_two_keys_or_one_value_twice_stays_a_chain() {
    for test in ["self.u == 1 || self.w == 2", "self.u == 1 || self.u == 3"] {
        let src = obj(&format!(
            "        if {test} {{
            self.w = 1;
        }} else if self.u == 3 {{
            self.w = 2;
        }} else if self.u == 4 {{
            self.w = 3;
        }} else {{
            self.w = 4;
        }}
        true"
        ));
        compile_bytes(&src);
        none(&src, COLLAPSIBLE_IF_CHAIN);
    }
}

#[test]
fn an_unused_label_on_a_while_let_goes_with_its_colon() {
    let src = obj(
        "        'l: while let Some(o: Object) = find_best_object(clean) {
            o.attr[1] = 2;
        }
        false",
    );
    one(&src, UNUSED_LABEL);
    let out = fixed(&src, UNUSED_LABEL);
    assert!(
        out.contains("        while let Some(o: Object) = find_best_object(clean) {\n"),
        "{out}"
    );
}

#[test]
fn a_used_label_on_a_while_let_stays() {
    let src = obj(
        "        'l: while let Some(o: Object) = find_best_object(clean) {
            if o.attr[1] == 2 {
                break 'l;
            }
            o.attr[1] = 2;
        }
        false",
    );
    compile_bytes(&src);
    none(&src, UNUSED_LABEL);
}

#[test]
fn a_guarded_fallback_testing_two_values_stays_the_fallback_block() {
    // A guard `!(x == 4 || x == 5)` is no or-pattern arm (Sol review: the chain before it is
    // still written, with the block as its `_` arm).
    let src = obj("        if self.u == 1 {
            self.w = 1;
        } else if self.u == 2 {
            self.w = 2;
        } else if self.u == 3 {
            self.w = 3;
        } else {
            if !(self.u == 4 || self.u == 5) {
                return false;
            }
            self.w = 4;
        }
        true");
    compile_bytes(&src);
    one(&src, COLLAPSIBLE_IF_CHAIN);
    let out = fixed(&src, COLLAPSIBLE_IF_CHAIN);
    assert!(out.contains("3 => "), "{out}");
    assert!(out.contains("if !(self.u == 4 || self.u == 5) {"), "{out}");
    assert!(!out.contains("4 | 5"), "{out}");
}
