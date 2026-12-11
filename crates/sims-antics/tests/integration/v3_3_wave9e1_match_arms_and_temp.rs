//! `.antics` v3.3 Wave 9E-1: the formatter's compact layout for a short one-statement match
//! arm (`pat => { stmt; }` on one line) and for a `let`'s binding attribute (`#[temp(k)] let
//! ..`, `#[slot(k)] let ..`, `#[stack_obj] let ..` on one line). All sources are synthetic.

use crate::v2_helpers::compile_named;
use sims_antics::v2::{format_v2_source, format_v2_source_expanded};

/// An object with the attribute `n`, the tree `g` (4097), and the tree `t` (4300) with
/// `body` (8-space indented statements).
fn tree(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Lamp {{
    n: i16,
}}

impl Object for Lamp {{
    const NAME: &str = "Lamp";
    const GUID: u32 = 0x7F40_09E1;
}}

impl Lamp {{
    #[bhav(id = 4097)]
    fn g(&mut self) -> bool {{
        self.n > 1
    }}

    #[bhav(id = 4300)]
    fn t(&mut self, lot: &Lot) {{
{body}
    }}
}}
"#
    )
}

/// Formats `src` twice, checking the second pass changes nothing.
#[track_caller]
fn fmt(src: &str) -> String {
    let once = format_v2_source(src).unwrap_or_else(|e| panic!("format: {e}\n{src}"));
    let twice = format_v2_source(&once).expect("reformat");
    assert_eq!(once, twice, "not idempotent:\n{once}");
    once
}

#[track_caller]
fn same_bytes(a: &str, b: &str) {
    assert!(
        compile_named("a.antics", a).iff_bytes == compile_named("b.antics", b).iff_bytes,
        "the layouts build different bytes:\n{a}\n----\n{b}"
    );
}

/// `match self.n { 0 => <arm> _ => { self.n = 4; } }`, with the arms at 12 spaces.
fn arms(arm: &str) -> String {
    tree(&format!(
        "        match self.n {{\n{arm}\n            _ => {{\n                self.n = 4;\n            }}\n        }}"
    ))
}

// ---- match arms ----------------------------------------------------------------------------

#[test]
fn a_short_one_statement_arm_prints_on_one_line() {
    let multi = arms("            0 => {\n                self.n = 2;\n            }");
    let one = tree(
        "        match self.n {\n            0 => { self.n = 2; }\n            _ => { self.n = 4; }\n        }",
    );
    assert_eq!(fmt(&multi), one);
    assert_eq!(fmt(&one), one);
    // The old layout, for tools that rewrite lines.
    assert_eq!(format_v2_source_expanded(&one).expect("expanded"), multi);
    assert_eq!(format_v2_source_expanded(&multi).expect("expanded"), multi);
    same_bytes(&multi, &one);
    // An exit, a compound assignment, a call, and a `,` after the block.
    for stmt in [
        "return;",
        "self.n += 1;",
        "self.g();",
        "unsafe { local[0] = 1; }",
    ] {
        let braces = usize::from(stmt.contains('{'));
        let src = arms(&format!(
            "            0 => {{\n                {stmt}\n            }}"
        ));
        let out = fmt(&src);
        assert_eq!(
            out.contains(&format!("            0 => {{ {stmt} }}\n")),
            braces == 0,
            "{stmt}:\n{out}"
        );
    }
    let comma = arms("            0 => {\n                self.n = 2;\n            },");
    assert!(
        fmt(&comma)
            .contains("            0 => { self.n = 2; },\n            _ => { self.n = 4; }\n"),
        "{}",
        fmt(&comma)
    );
    // A value `match`'s arm too.
    let value = tree(
        "        self.n = match self.n {\n            0 => {\n                return;\n            }\n            _ => 3,\n        };",
    );
    assert!(
        fmt(&value).contains("            0 => { return; }\n            _ => 3,\n"),
        "{}",
        fmt(&value)
    );
}

#[test]
fn arms_that_stay_multiline() {
    for kept in [
        // Two statements.
        "            0 => {\n                self.n = 1;\n                self.n = 2;\n            }",
        // A nested block, loop, or one-line `unsafe` block.
        "            0 => {\n                if self.n > 1 {\n                    self.n = 1;\n                }\n            }",
        "            0 => {\n                while self.n < 4 {\n                    self.n += 1;\n                }\n            }",
        "            0 => {\n                unsafe { local[0] = 1; }\n            }",
        // A comment inside.
        "            0 => {\n                // why\n                self.n = 1;\n            }",
        "            0 => {\n                self.n = 1; // why\n            }",
        "            0 => {\n                self.n = 1;\n                // why\n            }",
        // An attribute.
        "            0 => {\n                #[temp(0)] let x = 1;\n            }",
        // A group broken over lines.
        "            0 => {\n                self.n = (\n                    self.n + 1\n                );\n            }",
    ] {
        let src = arms(kept);
        let out = fmt(&src);
        assert!(out.contains(&format!("{kept}\n")), "inlined:\n{out}");
    }
    // A comment after a multi-line arm's `}` stays there; after a one-line arm's `}` it goes
    // after `{` (where an `antics-lint: allow(..)` in it keeps covering the statement's line).
    for (arm, want) in [
        (
            "            0 => {\n                self.n = 1;\n            } // why",
            "            0 => {\n                self.n = 1;\n            } // why\n",
        ),
        (
            "            0 => { self.n = 1; } // why",
            "            0 => { // why\n                self.n = 1;\n            }\n",
        ),
        (
            "            0 => { self.n = 1; }, // why",
            "            0 => { // why\n                self.n = 1;\n            },\n",
        ),
    ] {
        let out = fmt(&arms(arm));
        assert!(out.contains(want), "{arm}:\n{out}");
    }
    // An own-line `antics-lint: allow(..)` directive above an arm covers its first line
    // alone: on one line, it would cover the statement too.
    // Comment-only lines between them do not end its reach, as the linter reads it.
    for directive in [
        "            // antics-lint: allow(unused_decl)\n",
        "            // antics-lint: allow(unused_decl)\n            // why\n\n",
        "            // antics-lint: allow(unused_decl)\n            /* why */\n",
        "            // antics-lint: allow(unused_decl)\n            /* why,\n               at length */\n",
        "            /// antics-lint: allow(unused_decl)\n",
    ] {
        let src = arms(&format!(
            "{directive}            0 => {{\n                let x = self.n;\n            }}"
        ));
        assert!(fmt(&src).contains(&format!(
            "{directive}            0 => {{\n                let x = self.n;\n            }}\n"
        )));
    }
    // A comment that is no `allow(..)` directive changes nothing.
    for note in [
        "// allow(unused_decl)",
        "// antics-lint: rationale",
        "//! antics-lint: allow(x)",
    ] {
        let src = arms(&format!(
            "            {note}\n            0 => {{\n                let x = self.n;\n            }}"
        ));
        let out = fmt(&src);
        assert!(
            out.contains(&format!(
                "            {note}\n            0 => {{ let x = self.n; }}\n"
            )),
            "{out}"
        );
    }
}

/// The line ends within 100 characters, counting its indentation and a `,` after `}`.
#[test]
fn a_wide_arm_stays_multiline() {
    // `            0 => { self.n = ` is 28 characters, `; }` 3: the name fills the rest.
    for comma in ["", ","] {
        for width in [99, 100, 101, 102] {
            let name = "a".repeat(width - 28 - 3 - comma.len());
            let one = format!("            0 => {{ self.n = {name}; }}{comma}");
            assert_eq!(one.chars().count(), width);
            let src = tree(&format!(
                "        match self.n {{\n            0 => {{\n                self.n = {name};\n            }}{comma}\n            _ => {{}}\n        }}"
            ))
            .replace("impl Lamp {\n", &format!("impl Lamp {{\n    const {name}: i16 = 1;\n\n"));
            let out = fmt(&src);
            assert_eq!(
                out.contains(&format!("{one}\n")),
                width <= 100,
                "{width}:\n{out}"
            );
        }
    }
}

// ---- binding attributes --------------------------------------------------------------------

#[test]
fn a_lets_binding_attribute_shares_its_line() {
    let body = |sep: &str| {
        format!(
            "        #[temp(0)]{sep}let x = self.n + 1;\n        self.n = x;\n        #[slot(1)]{sep}let y = self.n;\n        self.n = y;\n        #[stack_obj]{sep}let Some(o) = SetToNext::guid(0x7F40_09E1).first() else {{\n            return;\n        }};\n        self.n = o.graphic;"
        )
    };
    let multi = tree(&body("\n        "));
    let one = tree(&body(" "));
    assert_eq!(fmt(&multi), one);
    assert_eq!(fmt(&one), one);
    same_bytes(&multi, &one);
    // The expanded layout keeps the source's line.
    assert_eq!(format_v2_source_expanded(&multi).expect("expanded"), multi);
    assert_eq!(format_v2_source_expanded(&one).expect("expanded"), one);
    // A blank line between them goes too.
    let parted = tree("        #[temp(0)]\n\n        let x = self.n + 1;\n        self.n = x;");
    assert!(
        fmt(&parted).contains("        #[temp(0)] let x = self.n + 1;\n"),
        "{}",
        fmt(&parted)
    );
}

#[test]
fn binding_attributes_that_keep_their_line() {
    for kept in [
        // A comment between them.
        "        #[temp(0)] // why\n        let x = self.n + 1;",
        "        #[temp(0)]\n        // why\n        let x = self.n + 1;",
        "        #[temp(0)] /* why */\n        let x = self.n + 1;",
        // A block comment inside the `let`'s first line.
        "        #[temp(0)]\n        let x = /* why */ self.n + 1;",
        // Not a `let`.
        "        #[stack_obj]\n        if SetToNext::guid(0x7F40_09E1).first().is_some() {\n            self.n = 1;\n        }",
        "        #[temp(0)]\n        for i in 0..3 {\n            self.n += i;\n        }",
    ] {
        let src = tree(&format!("{kept}\n        self.n = 2;"));
        assert_eq!(fmt(&src), src, "joined");
    }
    // An own-line `antics-lint: allow(..)` directive above the attribute covers its line
    // alone: on one line, it would cover the `let` too.
    for directive in [
        "        // antics-lint: allow(unused_decl)\n",
        "        // antics-lint: allow(unused_decl)\n        // why\n\n",
        "        // antics-lint: allow(unused_decl)\n        /* why */\n",
    ] {
        let src = tree(&format!(
            "{directive}        #[temp(0)]\n        let x = self.n;"
        ));
        assert_eq!(fmt(&src), src);
    }
    // A directive at the end of the `let`'s line covers that line alone: on one line, it
    // would cover the attribute too.
    let src = tree(
        "        #[temp(0)]\n        let x = self.n + 1; // antics-lint: allow(unused_decl)\n        self.n = 2;",
    );
    assert_eq!(fmt(&src), src);
    // Another trailing comment is not counted, and stays; so is an ordinary comment above.
    for (note, trailing) in [("", " // why"), ("        // antics-lint: rationale\n", "")] {
        let src = tree(&format!(
            "{note}        #[temp(0)]\n        let x = self.n + 1;{trailing}"
        ));
        let out = fmt(&src);
        assert!(
            out.contains(&format!(
                "{note}        #[temp(0)] let x = self.n + 1;{trailing}\n"
            )),
            "{out}"
        );
    }
}

/// The `let`'s first line ends within 100 characters, with its indentation and attribute.
#[test]
fn a_wide_let_keeps_the_sources_line() {
    // `        #[temp(0)] let x = ` is 27 characters, `;` 1: the name fills the rest.
    for width in [99, 100, 101, 102] {
        let name = "a".repeat(width - 27 - 1);
        let one = format!("        #[temp(0)] let x = {name};");
        assert_eq!(one.chars().count(), width);
        let multi = format!("        #[temp(0)]\n        let x = {name};");
        let with_const = |body: &str| {
            tree(&format!("{body}\n        self.n = x;")).replace(
                "impl Lamp {\n",
                &format!("impl Lamp {{\n    const {name}: i16 = 1;\n\n"),
            )
        };
        assert_eq!(
            fmt(&with_const(&multi)),
            with_const(if width <= 100 { &one } else { &multi }),
            "{width}"
        );
        // A wide line written on one line keeps it too.
        assert_eq!(fmt(&with_const(&one)), with_const(&one), "{width}");
    }
    // The first line of a `let` whose value spans lines is the one measured.
    let src = tree(
        "        #[temp(0)]\n        let x = if self.n > 1 {\n            2\n        } else {\n            3\n        };\n        self.n = x;",
    );
    assert!(
        fmt(&src).contains("        #[temp(0)] let x = if self.n > 1 {\n"),
        "{}",
        fmt(&src)
    );
}
