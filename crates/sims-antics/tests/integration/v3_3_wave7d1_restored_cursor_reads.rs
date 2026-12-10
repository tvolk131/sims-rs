//! `.antics` v3.3 Wave 7D-1: reads of the cursor around a handle's restore, and bare handles in
//! closures.
//!
//! - A restore goes before the whole statement holding a handle's use. A read of `stack_obj`
//!   between the restore and the use (in a step that assigns a mutable handle after the read,
//!   or after a step that uses the handle on some paths only) is refused: the compiled cursor
//!   would hold the handle's object where the source holds the one it moved the cursor to.
//! - A bare handle in a closure (`|| h == 11`) reads the cursor where the closure runs.
//!
//! All sources are synthetic.

use crate::v2_helpers::{air, compile_err};

/// An object whose tree `t` (one argument `c`) runs `body`, after `head` (items of the file).
fn ledger(head: &str, body: &str) -> String {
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
{head}
impl Ledger {{
    #[bhav(id = 4302)]
    #[ret(temp = 0)]
    fn maybe(&mut self) -> Option<bool> {{
        None
    }}

    #[bhav(id = 4300)]
    fn t(&mut self, lot: &Lot, c: i16) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

/// The `.air` lines of tree `t`, trimmed.
fn tree_t(src: &str) -> Vec<String> {
    let code = air(src);
    let tree = &code[code.find("tree 4300").expect("tree t")..];
    let end = tree.find("\n}").expect("the tree's end");
    tree[..end].lines().map(|l| l.trim().to_owned()).collect()
}

#[track_caller]
fn refused(body: &str) {
    let err = compile_err(&ledger("", body));
    assert!(
        err.contains("this statement reads 'stack_obj', which the source last moved, but the compiler has already put the cursor back to 'h'"),
        "{body}\n{err}"
    );
}

// ---- a step that assigns a mutable handle ------------------------------------------------------

/// The step reads the moved cursor before it assigns the handle: the restore before the step
/// would make that read see object 11. Before, this built `my.attr[0] := stack.attr[2]` on
/// object 11.
#[test]
fn a_read_before_the_assignment_in_the_step_is_refused() {
    refused(
        "let mut h: Object = 11;\n        stack_obj = self.id;\n        if c == 1 {\n            self.n = stack_obj.attr[2];\n            self.m = h.attr[0];\n            h = 22;\n        }\n        h.attr[1] = 1;",
    );
}

/// The step assigns the handle first: the cursor holds its new object at the read, in the
/// source and in the build alike (the order Wave 7C-3 §4.4 kept).
#[test]
fn a_read_after_the_assignment_in_the_step_builds() {
    let lines = tree_t(&ledger(
        "",
        "let mut h: Object = 11;\n        stack_obj = self.id;\n        if c == 1 {\n            h = 22;\n            self.n = stack_obj.attr[2];\n            self.m = h.attr[0];\n        }\n        h.attr[1] = 1;",
    ));
    let at = lines
        .iter()
        .position(|l| l == "stack_obj := 22;")
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert_eq!(lines[at + 1], "my.attr[0] := stack.attr[2];", "{lines:#?}");
}

// ---- a step that uses the handle on some paths only ----------------------------------------------

/// The restore before the `if` runs on both paths; the source puts the handle's object back
/// only where the branch runs, so the read after it sees `self` there.
#[test]
fn a_read_after_a_use_on_some_paths_is_refused() {
    refused(
        "let h: Object = 11;\n        stack_obj = self.id;\n        if c == 1 {\n            self.m = h.attr[0];\n        }\n        self.n = stack_obj.attr[2];",
    );
    // After the handle's own block ends, too.
    refused(
        "if c == 2 {\n            let h: Object = 11;\n            stack_obj = self.id;\n            if c == 1 {\n                self.m = h.attr[0];\n            }\n        }\n        self.n = stack_obj.attr[2];",
    );
    // A handle bound to the cursor as it is reads it.
    refused(
        "let h: Object = 11;\n        stack_obj = self.id;\n        if c == 1 {\n            self.m = h.attr[0];\n        }\n        let g: Object = stack_obj;\n        g.attr[0] = 1;",
    );
}

/// A use on every path, or a move before the read, leaves the source and the build with the
/// same cursor: these build as before.
#[test]
fn a_use_on_every_path_or_a_move_before_the_read_builds() {
    for (body, read) in [
        (
            "let h: Object = 11;\n        stack_obj = self.id;\n        if c == 1 {\n            self.m = h.attr[0];\n        } else {\n            self.m = h.attr[1];\n        }\n        self.n = stack_obj.attr[2];",
            "my.attr[0] := stack.attr[2];",
        ),
        (
            "let h: Object = 11;\n        stack_obj = self.id;\n        if c == 1 {\n            self.m = h.attr[0];\n        }\n        stack_obj = self.id;\n        self.n = stack_obj.attr[2];",
            "my.attr[0] := stack.attr[2];",
        ),
        (
            "let h: Object = 11;\n        stack_obj = self.id;\n        self.m = h.attr[0];\n        self.n = stack_obj.attr[2];",
            "my.attr[0] := stack.attr[2];",
        ),
    ] {
        let lines = tree_t(&ledger("", body));
        assert!(lines.iter().any(|l| l == read), "{body}\n{lines:#?}");
    }
}

// ---- bare handles in closures ------------------------------------------------------------------

/// A bare handle in a closure names the cursor, also where a constant of the same name is in
/// scope (the 7C-3 ADR §8 listed this as open; it builds on main).
#[test]
fn a_bare_handle_in_a_closure_reads_the_cursor() {
    for head in ["", "const h: i16 = 5;\n"] {
        let lines = tree_t(&ledger(
            head,
            "let h: Object = 11;\n        if self.maybe().unwrap_or_else(|| h == 11) {\n            self.n = 2;\n        }",
        ));
        assert_eq!(lines[1], "stack_obj := 11;", "{lines:#?}");
        assert!(
            lines.iter().any(|l| l == "if stack_obj == 11 {"),
            "{head}\n{lines:#?}"
        );
    }
    // An iterator's test compares each object with the handle, read before the walk moves
    // the cursor.
    let lines = tree_t(&ledger(
        "",
        "let h: Object = 11;\n        if lot.objects().any(|p| p == h) {\n            self.n = 2;\n        }",
    ));
    let saved = lines
        .iter()
        .find_map(|l| {
            l.strip_prefix("let ")
                .and_then(|r| r.strip_suffix(" = stack_obj;"))
        })
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("if __v_p_") && l.ends_with(" == stack_obj {")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|l| *l == format!("stack_obj := {saved};")),
        "{lines:#?}"
    );
}

/// The bare handle in a closure after a move gets its restore before the statement, where
/// nothing reads the moved cursor.
#[test]
fn a_bare_handle_in_a_closure_after_a_move_is_restored() {
    let lines = tree_t(&ledger(
        "",
        "let h: Object = 11;\n        stack_obj = self.id;\n        if self.maybe().unwrap_or_else(|| h == 11) {\n            self.n = 2;\n        }",
    ));
    let test = lines
        .iter()
        .position(|l| l == "if stack_obj == 11 {")
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(
        !lines[..test].iter().any(|l| l == "stack_obj := my.id;"),
        "{lines:#?}"
    );
}
