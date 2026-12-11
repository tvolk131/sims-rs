//! `.antics` v3.3 Wave 8B-1 under the linter: `redundant_else` drops the `else` after a block
//! that always leaves (`return`, `break`, `continue`, `panic!()`), its statements written after
//! the `if`, where the file builds the same bytes. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, fix_rule, none, of, one};
use sims_antics::v2::format_v2_source;
use sims_antics_lint::{REDUNDANT_ELSE, Severity};

/// An object with fields `u` and `w` and a public tree `t` (4200) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    u: i16,
    w: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0812;
}}

impl Ledger {{
    #[bhav(id = 4200)]
    pub fn t(&mut self) -> bool {{
{body}
    }}
}}
"#
    )
}

/// `src` with every `redundant_else` fix applied (the same bytes), laid out again.
#[track_caller]
fn flattened(src: &str) -> String {
    let (_, out) = fix_rule(src, REDUNDANT_ELSE);
    format_v2_source(&out).expect("format")
}

#[test]
fn else_after_a_return_is_written_after_the_if() {
    let src = obj("        if self.u > 1 {
            self.w = 2;
            return false;
        } else {
            self.w = 3;
            self.u += 1;
        }
        true");
    let d = one(&src, REDUNDANT_ELSE);
    assert_eq!(d.severity, Severity::Warning);
    let out = flattened(&src);
    assert!(
        out.contains(
            "        if self.u > 1 {
            self.w = 2;
            return false;
        }
        self.w = 3;
        self.u += 1;
        true"
        ),
        "{out}"
    );
    check_fmt_and_lint("return", &out);
}

#[test]
fn else_after_a_break_or_a_panic_is_written_after_the_if() {
    let src = obj("        while self.u < 9 {
            if self.w == 3 {
                self.u = 0;
                break;
            } else {
                self.w += 1;
                self.u += 2;
            }
        }
        if self.u == 7 {
            self.w = 1;
            panic!();
        } else {
            self.w = 5;
            self.u = 6;
        }
        true");
    let out = flattened(&src);
    assert!(
        out.contains("                break;\n            }\n            self.w += 1;"),
        "{out}"
    );
    assert!(
        out.contains("            panic!();\n        }\n        self.w = 5;"),
        "{out}"
    );
}

#[test]
fn a_tail_value_is_not_a_jump() {
    // The `if` is the tree's value: `false` does not leave, it is what the `if` yields.
    none(
        &obj("        if self.u > 1 {
            self.w = 0;
            false
        } else {
            self.w = 1;
            self.u == 4
        }"),
        REDUNDANT_ELSE,
    );
}

#[test]
fn ladders_and_lone_jumps_stay() {
    // An `else if` chain reads as the dispatch it is.
    none(
        &obj("        if self.u == 1 {
            self.w = 2;
            return false;
        } else if self.u == 2 {
            self.w = 3;
            return true;
        } else {
            self.w = 4;
            self.u = 5;
        }
        true"),
        REDUNDANT_ELSE,
    );
    // An `else` holding only an `if` is `collapsible_else_if`'s.
    none(
        &obj("        if self.u == 1 {
            self.w = 2;
            return false;
        } else {
            if self.w == 2 {
                self.u = 3;
            }
        }
        true"),
        REDUNDANT_ELSE,
    );
    // Two exits side by side.
    none(
        &obj("        while self.u < 9 {
            if self.w == 3 {
                self.u = 0;
                break;
            } else {
                continue;
            }
        }
        true"),
        REDUNDANT_ELSE,
    );
    // Both blocks end in the same jump: `hoist_common_tail`'s.
    none(
        &obj("        if self.u == 1 {
            self.w = 2;
            return false;
        } else {
            self.w = 3;
            return false;
        }"),
        REDUNDANT_ELSE,
    );
}

#[test]
fn a_binding_the_rest_would_read_or_a_comment_keeps_the_else() {
    // After the `if`, `v` is the outer one; without the `else` it would be the inner one.
    none(
        &obj("        let v: i16 = 1;
        if self.u == 1 {
            self.w = 2;
            return false;
        } else {
            let v: i16 = 2;
            self.w = v;
        }
        self.u = v;
        true"),
        REDUNDANT_ELSE,
    );
    none(
        &obj("        if self.u == 1 {
            self.w = 2;
            return false;
        } else { // the slow path
            self.w = 3;
            self.u = 4;
        }
        true"),
        REDUNDANT_ELSE,
    );
}

/// `if self.u == 1 { ..; return false; } else { <else_body> }` followed by `rest`.
fn with_else(else_body: &str, rest: &str) -> String {
    obj(&format!(
        "        if self.u == 1 {{
            self.w = 2;
            return false;
        }} else {{
{else_body}
        }}
{rest}"
    ))
}

/// Whether `redundant_else` reports `src`, which must parse.
#[track_caller]
fn fires(src: &str) -> bool {
    sims_antics_lint::lint_v2_ast_only(src, "t.antics")
        .expect("parse")
        .iter()
        .any(|d| d.rule == REDUNDANT_ELSE)
}

#[test]
fn guards_pins_consts_and_open_tails_keep_the_else() {
    // The control: the same `else` with plain statements is flattened.
    assert!(fires(&with_else(
        "            self.w = 3;\n            self.u = 4;",
        "        true"
    )));
    for (else_body, why) in [
        // A guard would run its drop at the end of the tree, not at the `else`'s `}`.
        (
            "            let _g = on_drop(|| {\n                self.w = 9;\n            });\n            self.u = 4;",
            "on_drop guard",
        ),
        // A pinned binding would hold its frame word to the end of the tree.
        (
            "            #[slot(0)]\n            let v: i16 = 2;\n            self.w = v;",
            "slot pin",
        ),
        (
            "            #[temp(0)]\n            let v: i16 = 2;\n            self.w = v;",
            "temp pin",
        ),
        // A block `const` would be in scope for the statements after the `if`.
        (
            "            const STEP: i16 = 3;\n            self.w = STEP;",
            "block const",
        ),
        // `assert!(..)` without its `;` would run into the next statement.
        (
            "            self.w = 3;\n            assert!(self.u == 4)",
            "open tail",
        ),
    ] {
        let src = with_else(else_body, "        true");
        assert!(!fires(&src), "{why}");
    }
    // A `try_lock` guard in the `else`.
    let locked = obj("        if self.u == 1 {
            self.w = 2;
            return false;
        } else {
            let Some(_g) = self.busy.try_lock() else {
                return true;
            };
            self.u = 4;
        }
        true")
    .replace("    w: i16,\n", "    w: i16,\n    busy: Mutex<()>,\n");
    assert!(locked.contains("busy: Mutex"));
    assert!(!fires(&locked));
}

#[test]
fn the_jump_spelled_is_the_jump_parsed() {
    // A binding named `panic` read as the tail is a value, not `panic!()`.
    none(
        &obj("        let panic: bool = self.u == 3;
        if self.u > 1 {
            self.w = 0;
            panic
        } else {
            self.w = 1;
            self.u == 4
        }"),
        REDUNDANT_ELSE,
    );
}

#[test]
fn crlf_sources_are_flattened_as_lf_ones_are() {
    let src = with_else(
        "            self.w = 3;\n            self.u = 4;",
        "        true",
    );
    let (found, out) = fix_rule(&src.replace('\n', "\r\n"), REDUNDANT_ELSE);
    assert_eq!(found.len(), 1);
    assert_eq!(out.replace("\r\n", "\n"), fix_rule(&src, REDUNDANT_ELSE).1);
    assert!(!out.replace("\r\n", "").contains('\r'), "{out:?}");
}

#[test]
fn a_flattened_else_may_set_guards_side_by_side() {
    // The lift's tail rounds run the gated fixes again after this rule: its fix may leave
    // two guards with the same jump, which `collapsible_guard_chain` joins.
    let out = flattened(&obj("        if self.u == 1 {
            return false;
        } else {
            if self.w == 2 {
                return false;
            }
            self.w = 3;
        }
        true"));
    assert!(
        out.contains("        if self.u == 1 {\n            return false;\n        }\n        if self.w == 2 {"),
        "{out}"
    );
    let chain = of(&out, sims_antics_lint::COLLAPSIBLE_GUARD_CHAIN);
    assert_eq!(chain.len(), 1, "{out}");
}

#[test]
fn an_else_ending_a_loop_with_a_compared_guard_stays() {
    // Flat, the body always leaves: `never_loop` would write the loop as
    // `if self.u < 9 && !(self.w == 3) { .. }`, a negated comparison where one could not flip.
    let looped = |guard: &str| {
        obj(&format!(
            "        let stop: bool = self.w == 7;
        while self.u < 9 {{
            if {guard} {{
                break;
            }}
            self.u += 1;
            if self.w == 2 {{
                self.u = 0;
                return false;
            }} else {{
                self.w = 4;
                break;
            }}
        }}
        true"
        ))
    };
    assert!(!fires(&looped("self.w == 3")));
    // A guard testing one operand negates as `!stop`: the `else` goes.
    assert!(fires(&looped("stop")));
}
