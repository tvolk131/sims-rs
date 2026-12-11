//! `.antics` v3.3 Wave 9D-1: bare `unsafe { expr }` values against `unsafe { .. }` statement
//! blocks (a tail, `unsafe { e }?;` and `unsafe { e };` build the bytes of their parenthesized
//! spellings, and an operator after a statement block is refused with its own message), and
//! the formatter's compact layout: a short one-statement `unsafe { stmt; }` block on one line,
//! and a `fn`'s attributes on their own lines. All sources are synthetic.

use crate::v2_helpers::{compile_named, expect_err};
use sims_antics::v2::{format_v2_source, format_v2_source_expanded};

/// An object with the attribute `n`, the trees `g` (4097) and `h` (4098, returning a value in
/// `temp[0]`), and `members`.
fn obj(members: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Lamp {{
    n: i16,
}}

impl Object for Lamp {{
    const NAME: &str = "Lamp";
    const GUID: u32 = 0x7F40_09D1;
}}

impl Lamp {{
    #[bhav(id = 4097)]
    fn g(&mut self) -> bool {{
        self.n > 1
    }}

    #[bhav(id = 4098)]
    #[ret(temp = 0)]
    fn h(&mut self) -> Option<i16> {{
        if self.n > 1 {{
            return None;
        }}
        Some(self.n)
    }}

{members}
}}
"#
    )
}

#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (a, b) = (obj(a), obj(b));
    assert!(
        compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes,
        "{case}: the spellings build different bytes:\n{a}\n----\n{b}"
    );
}

#[test]
fn a_bare_unsafe_tail_builds_its_parenthesized_bytes() {
    let cases = [
        (
            "fn tail",
            "    #[bhav(id = 4300)]\n    fn t(&mut self) -> bool {\n        self.n = 1;\n        unsafe { local[0] == 1 }\n    }",
        ),
        (
            "Option tail",
            "    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n    fn t(&mut self) -> Option<i16> {\n        unsafe {\n            stack_obj = self.id;\n        }\n        unsafe { Some(stack_obj) }\n    }",
        ),
        (
            "branch tail",
            "    #[bhav(id = 4300)]\n    fn t(&mut self) -> bool {\n        if self.n > 0 {\n            unsafe { self.g() }\n        } else {\n            self.n = 2;\n            false\n        }\n    }",
        ),
        (
            "both arms",
            "    #[bhav(id = 4300)]\n    fn t(&mut self) -> bool {\n        if self.n > 0 { unsafe { local[0] > 4 } } else { unsafe { local[1] > 4 } }\n    }",
        ),
        (
            "match arm",
            "    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n    fn t(&mut self) -> i16 {\n        match self.n {\n            0 => unsafe { local[0] },\n            _ => 2,\n        }\n    }",
        ),
    ];
    for (case, bare) in cases {
        let paren = bare
            .replace("unsafe { local[0] == 1 }", "(unsafe { local[0] == 1 })")
            .replace("unsafe { Some(stack_obj) }", "(unsafe { Some(stack_obj) })")
            .replace("unsafe { self.g() }", "(unsafe { self.g() })")
            .replace("unsafe { local[0] > 4 }", "(unsafe { local[0] > 4 })")
            .replace("unsafe { local[1] > 4 }", "(unsafe { local[1] > 4 })")
            .replace("unsafe { local[0] },", "(unsafe { local[0] }),");
        assert_ne!(paren, bare, "{case}");
        same(case, bare, &paren);
    }
}

/// A tail `unsafe { s; e }` is the statement `s` and the tail `e`, each unsafe.
#[test]
fn an_unsafe_block_ending_in_a_value_is_its_statements_and_tail() {
    same(
        "stmts then tail",
        "    #[bhav(id = 4300)]\n    fn t(&mut self) -> bool {\n        unsafe {\n            local[0] = self.n;\n            local[0] == 1\n        }\n    }",
        "    #[bhav(id = 4300)]\n    fn t(&mut self) -> bool {\n        unsafe { local[0] = self.n; }\n        unsafe { local[0] == 1 }\n    }",
    );
}

/// As in Rust, `unsafe { f() };` is the expression statement `(unsafe { f() });`, which is
/// also the statement block `unsafe { f(); }`.
#[test]
fn unsafe_expr_then_semicolon_is_an_expression_statement() {
    let body = |stmt: &str| {
        format!(
            "    #[bhav(id = 4300)]\n    fn t(&mut self) {{\n        {stmt}\n        self.n = 1;\n    }}"
        )
    };
    let block = body("unsafe { call_with_temps!(self.g()); }");
    for spelling in [
        "unsafe { call_with_temps!(self.g()) };",
        "(unsafe { call_with_temps!(self.g()) });",
    ] {
        same(spelling, &body(spelling), &block);
    }
    // A value with no effect is refused either way.
    expect_err(
        &obj(&body("unsafe { local[0] == 1 };")),
        "expression has no effect as a statement",
    );
}

/// A statement's `unsafe { .. }` block ends the statement: a `;` or an operator after its
/// `}` is refused with a message that says how to write the value.
#[test]
fn an_operator_after_an_unsafe_statement_block_is_refused() {
    for tail in [
        "unsafe { local[0] } + 1",
        "unsafe { self.g() } && self.n == 1",
        "unsafe { local[0] }.max(2)",
        "unsafe { local[0] } == 1",
    ] {
        let src = obj(&format!(
            "    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n    fn t(&mut self) -> i16 {{\n        {tail}\n    }}"
        ));
        expect_err(
            &src,
            "an 'unsafe { .. }' block of statements ends its statement",
        );
    }
    let src = obj(
        "    #[bhav(id = 4300)]\n    fn t(&mut self) {\n        unsafe { local[0] = 1; };\n        self.n = 1;\n    }",
    );
    expect_err(&src, "no ';' or operator follows its '}'");
    // Parenthesized, the value is an operand.
    same(
        "parenthesized operand",
        "    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n    fn t(&mut self) -> i16 {\n        (unsafe { local[0] }) + 1\n    }",
        "    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n    fn t(&mut self) -> i16 {\n        unsafe { local[0] + 1 }\n    }",
    );
}

/// The refusal is a block's: a match arm's `unsafe { .. }` body may be followed, with no
/// comma, by the next arm's pattern, which can start with `+` or `..`.
#[test]
fn an_arm_block_before_a_signed_or_range_pattern_parses() {
    for pattern in ["+1", "..0", "..=-1"] {
        let arms = |comma: &str| {
            format!(
                "    #[bhav(id = 4300)]\n    fn t(&mut self) {{\n        match self.n {{\n            0 => unsafe {{ local[0] = 2; }}{comma}\n            {pattern} => self.n = 3,\n            _ => self.n = 4,\n        }}\n    }}"
            )
        };
        same(pattern, &arms(""), &arms(","));
    }
}

// ---- formatter -----------------------------------------------------------------------------

/// Formats `src` twice, checking the second pass changes nothing.
#[track_caller]
fn fmt(src: &str) -> String {
    let once = format_v2_source(src).unwrap_or_else(|e| panic!("format: {e}\n{src}"));
    let twice = format_v2_source(&once).expect("reformat");
    assert_eq!(once, twice, "not idempotent:\n{once}");
    once
}

/// The object around a tree `t` with `body` (8-space indented statements).
fn tree(body: &str) -> String {
    obj(&format!(
        "    #[bhav(id = 4300)]\n    fn t(&mut self) {{\n{body}\n    }}"
    ))
}

#[test]
fn a_short_one_statement_unsafe_block_prints_on_one_line() {
    let multi =
        tree("        unsafe {\n            local[0] = self.n;\n        }\n        self.n = 1;");
    let one = tree("        unsafe { local[0] = self.n; }\n        self.n = 1;");
    assert_eq!(fmt(&multi), one);
    assert_eq!(fmt(&one), one);
    // The old layout, for tools that rewrite lines.
    assert_eq!(format_v2_source_expanded(&one).expect("expanded"), multi);
    assert_eq!(format_v2_source_expanded(&multi).expect("expanded"), multi);
    // Nested, and with a `?`.
    let nested = tree(
        "        if self.n > 1 {\n            unsafe { call_with_temps!(self.g())?; }\n        }",
    );
    assert_eq!(fmt(&nested), nested);
    // Formatting changes no byte.
    assert_eq!(
        compile_named("a.antics", &multi).iff_bytes,
        compile_named("b.antics", &one).iff_bytes
    );
}

#[test]
fn unsafe_blocks_that_stay_multiline() {
    for kept in [
        // Two statements.
        "        unsafe {\n            local[0] = 1;\n            local[1] = 2;\n        }",
        // A nested block.
        "        unsafe {\n            if local[0] == 1 {\n                self.n = 1;\n            }\n        }",
        // A loop.
        "        unsafe {\n            while local[0] < 4 {\n                local[0] += 1;\n            }\n        }",
        // A comment inside.
        "        unsafe {\n            // why\n            local[0] = 1;\n        }",
        "        unsafe {\n            local[0] = 1; // why\n        }",
        // A comment after its `}`, on its line.
        "        unsafe {\n            local[0] = 1;\n        } // why",
        // An attribute.
        "        unsafe {\n            #[temp(0)]\n            let x = 1;\n        }",
        // A group broken over lines.
        "        unsafe {\n            call_with_temps!(\n                self.g()\n            );\n        }",
    ] {
        let src = tree(kept);
        let out = fmt(&src);
        assert!(
            !out.lines()
                .any(|l| l.trim_start().starts_with("unsafe {") && l.ends_with('}')),
            "inlined:\n{out}"
        );
    }
    // A comment after the `,` its `}` takes ends the line too: it goes after `{`.
    let src = obj(
        "    #[bhav(id = 4300)]\n    fn t(&mut self) {\n        match self.n {\n            0 => unsafe { local[0] = 2; }, // arm\n            _ => self.n = 4,\n        }\n    }",
    );
    assert!(
        fmt(&src).contains(
            "            0 => unsafe { // arm\n                local[0] = 2;\n            },\n"
        ),
        "{}",
        fmt(&src)
    );
    // An `antics-lint: allow(..)` directive above covers the `unsafe {` line alone: on one
    // line, it would cover the statement too.
    for directive in [
        "        // antics-lint: allow(unused_decl)\n",
        "        // antics-lint: allow(unused_decl)\n        // why\n\n",
    ] {
        let src = tree(&format!(
            "{directive}        unsafe {{\n            let x = local[0];\n        }}"
        ));
        assert_eq!(fmt(&src), src);
    }
    // A comment that is no directive, or one on a line of code, changes nothing.
    let src = tree(
        "        // allow(unused_decl)\n        unsafe {\n            let x = local[0];\n        }\n        self.n = 1; // antics-lint: allow(unused_decl)\n        unsafe {\n            local[0] = 1;\n        }",
    );
    assert_eq!(
        fmt(&src),
        tree(
            "        // allow(unused_decl)\n        unsafe { let x = local[0]; }\n        self.n = 1; // antics-lint: allow(unused_decl)\n        unsafe { local[0] = 1; }"
        )
    );
    // A comment after a one-line block goes inside it, with its statement (where an
    // `antics-lint: allow(..)` in it keeps covering the statement's line).
    let out = fmt(&tree("        unsafe { local[0] = 1; } // why"));
    assert!(
        out.contains("        unsafe { // why\n            local[0] = 1;\n        }\n"),
        "{out}"
    );
}

/// The line ends within 100 characters, counting its indentation and what follows `}`.
#[test]
fn a_wide_unsafe_block_stays_multiline() {
    // `        unsafe { local[0] = ` is 28 characters, ` }` 2: the name fills the rest.
    let line = |width: usize| {
        let name = "a".repeat(width - 28 - "; }".len());
        format!("        unsafe {{ local[0] = {name}; }}")
    };
    for width in [99, 100, 101, 102] {
        let one = line(width);
        assert_eq!(one.chars().count(), width);
        let name = one
            .trim_start()
            .trim_start_matches("unsafe { local[0] = ")
            .trim_end_matches("; }")
            .to_owned();
        let src = obj(&format!(
            "    const {name}: i16 = 1;\n\n    #[bhav(id = 4300)]\n    fn t(&mut self) {{\n{one}\n    }}"
        ));
        let out = fmt(&src);
        assert_eq!(
            out.contains(&format!("{one}\n")),
            width <= 100,
            "{width}:\n{out}"
        );
    }
}

#[test]
fn a_fns_attributes_end_their_line() {
    let src = obj(
        "    #[bhav(id = 4300)]\n    #[ret(temp = 0)] fn t(&mut self) -> Option<i16> {\n        Some(self.n)\n    }\n\n    #[bhav(id = 4301)] #[ret(temp = 1)] pub fn u(&mut self) -> Option<i16> {\n        Some(self.n)\n    }",
    );
    let out = fmt(&src);
    assert!(
        out.contains("    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n    fn t(&mut self)"),
        "{out}"
    );
    assert!(
        out.contains("    #[bhav(id = 4301)] #[ret(temp = 1)]\n    pub fn u(&mut self)"),
        "{out}"
    );
    // No blank line parts them.
    let parted = obj(
        "    #[bhav(id = 4300)]\n    #[ret(temp = 0)]\n\n    fn t(&mut self) -> Option<i16> {\n        Some(self.n)\n    }",
    );
    assert!(
        fmt(&parted).contains("    #[ret(temp = 0)]\n    fn t(&mut self)"),
        "{}",
        fmt(&parted)
    );
    // Nor does a comment between them, on the attribute's line or its own.
    for (between, kept) in [
        (" // why\n\n", " // why\n"),
        (" /* why */\n\n", " /* why */\n"),
        ("\n    // why\n\n", "\n    // why\n"),
        ("\n\n    /* why */\n", "\n    /* why */\n"),
    ] {
        let src = obj(&format!(
            "    #[bhav(id = 4300)]{between}    fn t(&mut self) {{\n        self.n = 1;\n    }}"
        ));
        assert!(
            fmt(&src).contains(&format!(
                "    #[bhav(id = 4300)]{kept}    fn t(&mut self) {{"
            )),
            "{}",
            fmt(&src)
        );
    }
    // The expanded layout keeps the source's line.
    let kept = format_v2_source_expanded(&src).expect("expanded");
    assert!(
        kept.contains("    #[ret(temp = 0)] fn t(&mut self)"),
        "{kept}"
    );
    // A declaration keeps its one line.
    let decl = format!(
        "extern mod helpers {{\n    #[id(300)] #[ret(temp = 0)] fn lookup(me: &Actor) -> Option<i16>;\n}}\n\n{}",
        obj("")
    );
    assert!(
        fmt(&decl)
            .contains("    #[id(300)] #[ret(temp = 0)] fn lookup(me: &Actor) -> Option<i16>;\n"),
        "{}",
        fmt(&decl)
    );
}
