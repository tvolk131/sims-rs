//! `.antics` v3.3 Wave 9D-1 under the linter: the formatter's one-line `unsafe { stmt; }`
//! block, read as its three-line layout is. The `cursor_handle` fix binds a cursor read inside
//! it, and `hoist_common_tail` takes such a block as one statement in either layout. All
//! sources are synthetic.

use crate::v2_helpers::{compile_bytes, fix_rule, of};
use sims_antics_lint::{HOIST_COMMON_TAIL, LintInput, fix_v2_cursor_handles};

/// An object with a `level` field and a tree `t` (4200) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    level: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_09D1;
}}

impl Ledger {{
    #[bhav(id = 4200)]
    fn t(&mut self) {{
{body}
    }}
}}
"#
    )
}

#[test]
fn a_cursor_read_in_a_one_line_unsafe_block_takes_its_handle() {
    let want = obj(
        "        self.level = 2;\n        unsafe {\n            let obj: Object = stack_obj;\n            stack_obj = obj.attr[0] + obj.attr[1];\n        }",
    );
    for body in [
        "        self.level = 2;\n        unsafe { stack_obj = stack_obj.attr[0] + stack_obj.attr[1]; }",
        "        self.level = 2;\n        unsafe {\n            stack_obj = stack_obj.attr[0] + stack_obj.attr[1];\n        }",
    ] {
        let src = obj(body);
        let (outcomes, _) = fix_v2_cursor_handles(&[LintInput {
            name: "ledger.antics".to_owned(),
            source: src.clone(),
            ..LintInput::default()
        }])
        .expect("fix");
        let out = &outcomes[0].fixed_source;
        assert_eq!(out, &want, "{body}");
        assert_eq!(compile_bytes(out), compile_bytes(&src), "{out}");
    }
}

/// A chain whose branches end in `unsafe { temp[0] = 1; }`, each written `then` / `other`.
fn chain(then: &str, other: &str) -> String {
    obj(&format!(
        "        if self.level == 1 {{\n            self.level = 2;\n{then}        }} else {{\n            self.level = 3;\n{other}        }}"
    ))
}

const ONE_LINE: &str = "            unsafe { temp[0] = 1; }\n";
const THREE_LINES: &str = "            unsafe {\n                temp[0] = 1;\n            }\n";

#[test]
fn an_unsafe_tail_is_hoisted_in_either_layout() {
    let want = obj(
        "        if self.level == 1 {\n            self.level = 2;\n        } else {\n            self.level = 3;\n        }\n        unsafe { temp[0] = 1; }",
    );
    for (then, other) in [
        (ONE_LINE, ONE_LINE),
        (THREE_LINES, THREE_LINES),
        (ONE_LINE, THREE_LINES),
    ] {
        let (found, out) = fix_rule(&chain(then, other), HOIST_COMMON_TAIL);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(out, want);
    }
}

#[test]
fn an_unsafe_block_that_is_not_one_statement_stays() {
    for block in [
        // Two statements.
        "            unsafe {\n                temp[0] = 1;\n                temp[1] = 1;\n            }\n",
        // A comment.
        "            unsafe {\n                // why\n                temp[0] = 1;\n            }\n",
        "            unsafe {\n                temp[0] = 1; // why\n            }\n",
        "            unsafe { // why\n                temp[0] = 1;\n            }\n",
    ] {
        assert!(
            of(&chain(block, block), HOIST_COMMON_TAIL).is_empty(),
            "{block}"
        );
    }
    // Other statements.
    let other = "            unsafe {\n                temp[0] = 2;\n            }\n";
    assert!(of(&chain(THREE_LINES, other), HOIST_COMMON_TAIL).is_empty());
}
