//! `.antics` v3.3 Wave 7C-2 under the linter: `prefer_rel_value` writes a `Rel` read's
//! out-parameter as the value form that names it, where the file builds the same bytes. All
//! sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, fixed, none, one, rewrites};
use sims_antics_lint::PREFER_REL_VALUE;

/// An object with a `u` field and a public tree `t` (4200) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    u: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0712;
}}

impl Ledger {{
    #[bhav(id = 4200)]
    pub fn t(&mut self, #[stack_obj] obj: Object) -> bool {{
        let a: i16 = self.u;
{body}
    }}
}}
"#
    )
}

#[test]
fn get_out_parameter_is_the_value_of_get() {
    let src = obj("        let mut x: i16 = 0;
        if self.u > 1 {
            Rel::between(a, obj).get(&mut x);
        }
        self.u = x;
        true");
    let fixed = rewrites(
        &src,
        PREFER_REL_VALUE,
        "Rel::between(a, obj).get(&mut x);",
        "x = Rel::between(a, obj).get();",
    );
    check_fmt_and_lint("get value", &fixed);
}

#[test]
fn try_get_with_a_leaving_else_is_let_else() {
    let src = obj("        let x: i16;
        if !Rel::between(a, obj).try_get(&mut x) {
            return false;
        }
        self.u = x;
        true");
    let d = one(&src, PREFER_REL_VALUE);
    assert_eq!(
        d.suggestion.as_deref(),
        Some("let Some(x) = Rel::between(a, obj).try_get() else { .. };")
    );
    let fixed = fixed(&src);
    assert!(
        fixed.contains(
            "let Some(x) = Rel::between(a, obj).try_get() else {\n            return false;\n        };\n        self.u = x;"
        ),
        "{fixed}"
    );
    assert_eq!(compile_bytes(&src), compile_bytes(&fixed));
    check_fmt_and_lint("let else", &fixed);
}

#[test]
fn try_get_read_only_in_the_if_is_if_let() {
    let src = obj("        let x: i16;
        if Rel::between(a, obj).try_get(&mut x) {
            self.u = x;
        } else {
            self.u = 4;
        }
        true");
    let d = one(&src, PREFER_REL_VALUE);
    assert_eq!(
        d.suggestion.as_deref(),
        Some("if let Some(x) = Rel::between(a, obj).try_get() { .. }")
    );
    let fixed = fixed(&src);
    assert!(
        fixed.contains("        if let Some(x) = Rel::between(a, obj).try_get() {\n            self.u = x;\n        } else {"),
        "{fixed}"
    );
    assert!(!fixed.contains("let x: i16;"), "{fixed}");
    assert_eq!(compile_bytes(&src), compile_bytes(&fixed));
    check_fmt_and_lint("if let", &fixed);
}

#[test]
fn try_get_question_mark_is_let_value() {
    let src = obj("        let x: i16;
        Rel::between(a, obj).try_get(&mut x)?;
        self.u = x;
        true");
    let fixed = rewrites(
        &src,
        PREFER_REL_VALUE,
        "let x: i16;\n        Rel::between(a, obj).try_get(&mut x)?;",
        "let x = Rel::between(a, obj).try_get()?;",
    );
    check_fmt_and_lint("try value", &fixed);
}

#[test]
fn kept_forms_are_not_proposed() {
    for body in [
        // Read after the `if`: the `if let` binding would end with it.
        "        let y: i16;
        if Rel::between(a, obj).try_get(&mut y) {
            self.u = y;
        }
        self.u = y;
        true",
        // The `else` arm of a `let .. else` must leave.
        "        let x: i16;
        if !Rel::between(a, obj).try_get(&mut x) {
            self.u = 1;
        }
        true",
        // `Rel::legacy()` writes a parameter word.
        "        let x: i16;
        if Rel::legacy().try_get(&mut x) {
            self.u = x;
        }
        true",
        // The relationship's arguments read the binding.
        "        let mut x: i16 = 2;
        Rel::between(x, obj).get(&mut x);
        self.u = x;
        true",
        // A `#[slot(N)]` binding: `let Some` takes no pin.
        "        #[slot(3)]
        let x: i16;
        if !Rel::between(a, obj).try_get(&mut x) {
            return false;
        }
        self.u = x;
        true",
    ] {
        none(&obj(body), PREFER_REL_VALUE);
    }
}

#[test]
fn get_into_a_fresh_let_folds_to_one_let() {
    // `lint --fix` writes the value form; `separate_let_init` then offers the fold.
    let src = obj("        let x: i16;
        Rel::between(a, obj).get(&mut x);
        self.u = x;
        true");
    let once = fixed(&src);
    assert!(once.contains("x = Rel::between(a, obj).get();"), "{once}");
}
