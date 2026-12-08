//! `.antics` v3.2 Wave 6F-1: the compiler refuses a write to a `let` without `mut` where the
//! binding may already hold a value (a reassignment, a compound assignment, `&mut`, a flag
//! method, a closure's write), at the write, and accepts a deferred `let` set once on each
//! path, a shadowing `let` and a write it cannot judge (after a raw edge). Adding the `mut` it asks for builds.
//! All sources are synthetic.

use crate::v2_helpers::try_compile;

/// An object whose tree `t` (4200) runs `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Cells {{
    n: i16,
}}

impl Object for Cells {{
    const NAME: &str = "Cells";
    const GUID: u32 = 0x7E00_6F20;
}}

impl Cells {{
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim) -> bool {{
{body}
        true
    }}
}}
"#
    )
}

/// The line of `obj`'s first body line.
const BODY_LINE: usize = 14;

/// `(body, write, its line in the body, the column of the write)`: a `let` without `mut`
/// that the body writes, what the error says of the write, and where it is.
const REFUSED: &[(&str, &str, usize, usize)] = &[
    (
        "        let x: i16 = 1;\n        x = 2;\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        1,
        9,
    ),
    (
        "        let x: i16 = 1;\n        x += 2;\n        self.n = x;\n",
        "a compound assignment writes it",
        1,
        9,
    ),
    (
        "        let x: i16 = 0;\n        random(&mut x, 4);\n        self.n = x;\n",
        "'&mut' lends it to be written",
        1,
        16,
    ),
    (
        "        let x: i16 = 0;\n        x.set_bit(2);\n        self.n = x;\n",
        "a flag method writes it in place",
        1,
        9,
    ),
    (
        "        let x: i16 = 4;\n        x.clear_bit(2);\n        self.n = x;\n",
        "a flag method writes it in place",
        1,
        9,
    ),
    (
        "        let x: i16 = 0;\n        let g = on_drop(|| {\n            x = 1;\n        });\n        drop(g);\n        self.n = x;\n",
        "a closure assigns it",
        2,
        13,
    ),
    (
        "        let x: i16;\n        x = 1;\n        x = 2;\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        2,
        9,
    ),
    (
        "        let x: i16;\n        loop {\n            x = 1;\n            if self.n > 0 {\n                break;\n            }\n        }\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        2,
        13,
    ),
    (
        "        let x: i16;\n        if self.n > 0 {\n            x = 1;\n        }\n        x = 2;\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        4,
        9,
    ),
    // A closure's body runs as written: its second assignment reassigns.
    (
        "        let x: i16;\n        let g = on_drop(|| {\n            x = 1;\n            x = 2;\n        });\n        drop(g);\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        3,
        13,
    ),
    // A closure write the rule cannot place does not hide a later reassignment.
    (
        "        let x: i16;\n        let g = on_drop(|| {\n            x = 1;\n        });\n        x = 2;\n        x = 3;\n        drop(g);\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        5,
        9,
    ),
    // A raw block's comment names nothing.
    (
        "        let x = 1;\n        raw {\n            /* x */ temp[0] := 1;\n        }\n        x = 2;\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        4,
        9,
    ),
    // A word that holds `goto` is no raw edge.
    (
        "        let x = 1;\n        raw {\n            gotoish: temp[0] := 1;\n        }\n        x = 2;\n        self.n = x;\n",
        "it is assigned where it may already hold a value",
        4,
        9,
    ),
    (
        "        #[temp(0)] let t = 3;\n        t += 1;\n        self.n = t;\n",
        "a compound assignment writes it",
        1,
        9,
    ),
    (
        "        #[slot(3)] let s = 1;\n        s = 2;\n        self.n = s;\n",
        "it is assigned where it may already hold a value",
        1,
        9,
    ),
];

#[test]
fn a_write_that_needs_mut_is_refused_at_the_write_and_builds_with_mut() {
    for &(body, write, line, column) in REFUSED {
        let err = match try_compile(&obj(body)) {
            Ok(_) => panic!("expected a compile error\n{body}"),
            Err(e) => e,
        };
        let name = if body.contains("let t") {
            "t"
        } else if body.contains("let s") {
            "s"
        } else {
            "x"
        };
        assert!(
            err.contains(&format!(
                "cannot mutate immutable local '{name}' ({write}): declare it 'let mut {name}'"
            )),
            "{err}\n{body}"
        );
        let at = format!("{}:{column}:", BODY_LINE + line);
        assert!(
            err.starts_with(&at),
            "expected the write at {at}: {err}\n{body}"
        );
        let fixed = body.replacen(&format!("let {name}"), &format!("let mut {name}"), 1);
        if let Err(e) = try_compile(&obj(&fixed)) {
            panic!("with 'mut' it must build: {e}\n{fixed}");
        }
    }
}

/// Bodies whose `let`s need no `mut`.
const ACCEPTED: &[&str] = &[
    // A deferred `let` set once on each path.
    "        let x: i16;\n        if self.n > 0 {\n            x = 1;\n        } else {\n            x = 2;\n        }\n        self.n = x;\n",
    "        let x: i16;\n        match self.n {\n            0 => x = 1,\n            _ => x = 2,\n        }\n        self.n = x;\n",
    // An out-parameter sets a deferred `let`.
    "        let x: i16;\n        random(&mut x, 4);\n        self.n = x;\n",
    // A deferred `let` set in a loop that leaves at once.
    "        let x: i16;\n        loop {\n            x = 1;\n            break;\n        }\n        self.n = x;\n",
    // A shadowing `let` is a new binding.
    "        let x: i16 = 1;\n        let x: i16 = x + 1;\n        self.n = x;\n",
];

#[test]
fn a_let_set_once_per_path_or_shadowed_builds_without_mut() {
    for body in ACCEPTED {
        if let Err(e) = try_compile(&obj(body)) {
            panic!("must build: {e}\n{body}");
        }
    }
}

#[test]
fn a_raw_edge_gives_no_verdict() {
    let body = "        let x: i16 = 1;\n        raw {\n            temp[0] := 1 -> true: 1, false: 1;\n        }\n        x = 2;\n        self.n = x;\n";
    let built = try_compile(&obj(body));
    assert!(
        !built
            .as_ref()
            .is_err_and(|e| e.contains("cannot mutate immutable local")),
        "{built:?}"
    );
}
