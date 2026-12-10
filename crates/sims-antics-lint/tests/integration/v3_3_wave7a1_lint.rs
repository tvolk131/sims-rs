//! `.antics` v3.3 Wave 7A-1 under the linter: inline helpers returning `Option<T>` format and
//! lint clean, `prefer_question_mark` offers `let v = f(..)?;` for a `let .. else { return
//! None; }` inside one, and `untyped_engine_field` proposes `object_version` (since v3.3 Wave
//! 7C-2, which relifts the corpus with it). All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, none, rewrites};
use sims_antics_lint::{PREFER_QUESTION_MARK, UNTYPED_ENGINE_FIELD};

/// An object with an `Option` helper `pick`, the `members`, and a public tree `t` (4200)
/// running `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
    m: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0711;
}}

impl Ledger {{
    fn pick(&self, k: i16) -> Option<i16> {{
        if self.n > k {{
            return Some(self.n - k);
        }}
        None
    }}
{members}
    #[bhav(id = 4200)]
    pub fn t(&mut self, sim: &mut Sim) {{
{body}
    }}
}}
"#
    )
}

#[test]
fn option_helpers_and_their_callers_lint_clean() {
    let members = "
    fn plus_one(&self) -> Option<i16> {
        let v = self.pick(1)?;
        Some(v + 1)
    }
";
    for body in [
        "        if let Some(v) = self.plus_one() {\n            self.m = v;\n        }",
        "        let Some(v) = self.pick(2) else {\n            return;\n        };\n        self.m = v;",
        "        self.m = self.plus_one().unwrap_or(4);",
        "        if self.pick(3).is_none() {\n            self.m = 2;\n        }",
    ] {
        check_fmt_and_lint("option helper", &obj(members, body));
    }
}

#[test]
fn let_else_returning_none_in_an_option_helper_prefers_question_mark() {
    let original = "let Some(v) = self.pick(1) else {\n            return None;\n        };";
    let src = obj(
        &format!(
            "
    fn plus_one(&self) -> Option<i16> {{
        {original}
        Some(v + 1)
    }}
"
        ),
        "        self.m = self.plus_one().unwrap_or(4);",
    );
    rewrites(
        &src,
        PREFER_QUESTION_MARK,
        original,
        "let v = self.pick(1)?;",
    );
}

#[test]
fn let_else_elsewhere_keeps_its_spelling() {
    // A tree's `?` is the error exit, and an `else` doing more than `return None;` is no `?`.
    none(
        &obj(
            "",
            "        let Some(v) = self.pick(1) else {\n            return;\n        };\n        self.m = v;",
        ),
        PREFER_QUESTION_MARK,
    );
    none(
        &obj(
            "
    fn plus_one(&mut self) -> Option<i16> {
        let Some(v) = self.pick(1) else {
            self.m = 0;
            return None;
        };
        Some(v + 1)
    }
",
            "        self.m = self.plus_one().unwrap_or(4);",
        ),
        PREFER_QUESTION_MARK,
    );
}

#[test]
fn object_version_is_proposed() {
    rewrites(
        &obj(
            "",
            "        unsafe {\n            if self.data[58] < 3 {\n                self.m = 1;\n            }\n        }",
        ),
        UNTYPED_ENGINE_FIELD,
        "self.data[58]",
        "self.object_version",
    );
    check_fmt_and_lint(
        "object_version",
        &obj(
            "",
            "        if self.object_version < 3 {\n            self.object_version = 2;\n            self.m = 1;\n        }",
        ),
    );
}
