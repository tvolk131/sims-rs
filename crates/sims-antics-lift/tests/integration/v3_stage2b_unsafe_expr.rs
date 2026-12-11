//! Expression-level raw register quarantine and its byte-preserving lift rewrite.

use crate::common::assert_contains_all;
use crate::v2_helpers::{compile_bytes, lift_source, of};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics_lint::{
    Applicability, DIRECT_TEMP_ACCESS, QUARANTINE_RAW_REGISTERS, RAW_REGISTER, RAW_STACK_OBJ,
    UNUSED_UNSAFE, apply_fix_plan, lint_v2_quarantine,
};

fn source(body: &str) -> String {
    format!(
        r#"struct SyntheticUnit {{
    word: i16,
}}

impl Default for SyntheticUnit {{
    fn default() -> Self {{
        Self {{
            word: 0,
        }}
    }}
}}

impl Object for SyntheticUnit {{
    const NAME: &str = "Synthetic Unit";
    const GUID: u32 = 0x7E380029;
}}

impl SyntheticUnit {{
    #[bhav(id = 4300)]
    fn run(&mut self) -> bool {{
{body}
    }}
}}
"#
    )
}

fn assert_purity_quiet(src: &str) {
    for rule in [DIRECT_TEMP_ACCESS, RAW_REGISTER, RAW_STACK_OBJ] {
        assert!(of(src, rule).is_empty(), "{rule}: {src}");
    }
}

#[test]
fn unsafe_expression_formats_and_round_trips() {
    let src =
        source("let x = unsafe{temp[0]}; unsafe { temp[1] = x; } return unsafe{temp[1] == 0};");
    let formatted = format_v2_source(&src).expect("format");
    assert_contains_all(
        &formatted,
        &[
            "let x = unsafe { temp[0] };",
            "unsafe {\n            temp[1] = x;\n        }",
            "return unsafe { temp[1] == 0 };",
        ],
    );
    assert!(is_v2_formatted(&formatted).expect("format again"));
    assert_eq!(compile_bytes(&formatted), compile_bytes(&src));
}

#[test]
fn unsafe_initializer_matches_statement_quarantine() {
    let expr = source("let x = unsafe { temp[0] }; self.word = x; true");
    let stmt = source("let x: i16; unsafe { x = temp[0]; } self.word = x; true");
    assert_eq!(compile_bytes(&expr), compile_bytes(&stmt));
}

#[test]
fn unsafe_condition_argument_and_tail_keep_bytes() {
    let body = "if unsafe { local[0] == 0 || temp[1] == 1 } {\n\
                self.word = random(unsafe { temp[2] });\n\
                }\n\
                (unsafe { local[0] == 1 })";
    let wrapped = source(body);
    let plain = source(
        "if local[0] == 0 || temp[1] == 1 {\n\
         self.word = random(temp[2]);\n\
         }\n\
         local[0] == 1",
    );
    assert_eq!(compile_bytes(&wrapped), compile_bytes(&plain));
    assert_purity_quiet(&wrapped);
}

#[test]
fn unsafe_identifier_can_still_precede_a_statement_block() {
    let src = source(
        "let unsafe = self.word == 1;\n\
         if unsafe { self.word = 2; }\n\
         if unsafe { false } else { true }",
    );
    let renamed = src.replace("unsafe", "flag");
    assert_eq!(compile_bytes(&src), compile_bytes(&renamed));
    let formatted = format_v2_source(&src).expect("format");
    assert!(formatted.contains("if unsafe {\n"), "{formatted}");
    assert!(is_v2_formatted(&formatted).expect("format again"));
}

#[test]
fn unsafe_expression_quiets_all_purity_rules() {
    let src = source("return unsafe { stack_obj.data[0] + temp[0] == local[0] };");
    assert_purity_quiet(&src);
    assert!(of(&src, UNUSED_UNSAFE).is_empty());
}

#[test]
fn unused_unsafe_expression_fix_preserves_precedence_and_comments() {
    let src = source("let x = 3 * unsafe /* group */ { self.word + 2 }; self.word = x; true");
    let found = of(&src, UNUSED_UNSAFE);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    assert_eq!(fix.applicability, Applicability::MachineApplicable);
    let fixed = apply_fix_plan(&src, &[fix]).expect("apply").source;
    assert!(fixed.contains("/* group */ (self.word + 2)"), "{fixed}");
    assert!(of(&fixed, UNUSED_UNSAFE).is_empty());
    assert_eq!(compile_bytes(&fixed), compile_bytes(&src));
}

#[test]
fn nested_unsafe_expression_is_unused() {
    for body in [
        "return unsafe { unsafe { temp[0] } == 0 };",
        "unsafe { self.word = unsafe { temp[0] }; } true",
    ] {
        let src = source(body);
        let found = of(&src, UNUSED_UNSAFE);
        assert_eq!(found.len(), 1, "{found:#?}");
        let fix = found[0].fix.as_ref().expect("fix");
        let fixed = apply_fix_plan(&src, &[fix]).expect("apply").source;
        assert_eq!(fixed.matches("unsafe {").count(), 1, "{fixed}");
        assert_eq!(compile_bytes(&fixed), compile_bytes(&src));
        assert_purity_quiet(&fixed);
    }
}

#[test]
fn verified_quarantine_keeps_initializer_binding_and_tail_in_scope() {
    let src = source(
        "let x = (temp[0] + 1); // initializer\n\
         self.word = x;\n\
         if local[0] == 4 { temp[2] != x } else { self.word == x }",
    );
    let found: Vec<_> = lint_v2_quarantine(&src, "synthetic.antics")
        .expect("byte-checked lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("verified fix");
    assert_eq!(fix.applicability, Applicability::MachineApplicable);
    let fixed = apply_fix_plan(&src, &[fix]).expect("apply").source;
    for text in [
        "let x = unsafe { (temp[0] + 1) }; // initializer",
        "self.word = x;",
        "if unsafe { local[0] == 4 }",
        "unsafe { temp[2] != x }",
    ] {
        assert!(fixed.contains(text), "missing {text:?} in {fixed}");
    }
    // A value right before its block's `}` is the tail `unsafe { expr }`, which the parser
    // reads as a value: no parentheses (v3.3 Wave 9C-2).
    assert!(!fixed.contains("(unsafe {"), "{fixed}");
    assert_eq!(compile_bytes(&fixed), compile_bytes(&src));
    assert_purity_quiet(&fixed);
}

#[test]
fn behavioral_lift_checks_quarantined_tail_bytes() {
    // The tail reads a register it did not store, so it is quarantined.
    let src = source("temp[1] = 1; temp[0] == temp[1]");
    let lifted = lift_source(&src, true);
    assert_purity_quiet(&lifted);
    assert!(lifted.contains("unsafe {"), "{lifted}");
    assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
    // A tail reading only the register it stored names it (v3.1 Wave 4B).
    let src = source("temp[0] = 1; temp[0] == 1");
    let lifted = lift_source(&src, true);
    assert_purity_quiet(&lifted);
    assert_contains_all(
        &lifted,
        &["#[temp(0)]\n        let value = 1;\n        value == 1"],
    );
    assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
}

/// A bare `unsafe { expr }` ending a value body is its tail, as in Rust; a statement block
/// that ends one still parses as a block.
#[test]
fn a_bare_unsafe_tail_is_the_value() {
    let tail = source("unsafe { local[0] == 1 }");
    let plain = source("local[0] == 1");
    assert_eq!(compile_bytes(&tail), compile_bytes(&plain));
    let formatted = format_v2_source(&tail).expect("formats");
    assert_contains_all(&formatted, &["unsafe { local[0] == 1 }"]);
    assert_purity_quiet(&tail);
    let block = source("unsafe {\n    temp[1] = 2;\n}\ntrue");
    let plain = source("temp[1] = 2;\ntrue");
    assert_eq!(compile_bytes(&block), compile_bytes(&plain));
}

/// A trailing `unsafe { raw { .. } }` is a statement block, and an `unsafe` tail may end a
/// body before its `dead_nodes` footer.
#[test]
fn an_unsafe_raw_block_and_a_footer_tail_parse() {
    let void = |body: &str| {
        format!(
            "#[derive(Default)]\nstruct SyntheticUnit {{}}\n\nimpl Object for SyntheticUnit {{\n    const NAME: &str = \"Synthetic Unit\";\n    const GUID: u32 = 0x7E380029;\n}}\n\nimpl SyntheticUnit {{\n    #[bhav(id = 4300)]\n    fn run(&mut self) {{\n{body}\n    }}\n}}\n"
        )
    };
    assert_eq!(
        compile_bytes(&void("unsafe { raw { stack_obj := 11; } }")),
        compile_bytes(&void("raw { stack_obj := 11; }"))
    );
    let footer = "\ndead_nodes { 1: op 2(0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: true; }";
    assert_eq!(
        compile_bytes(&source(&format!("unsafe {{ temp[0] == 1 }}{footer}"))),
        compile_bytes(&source(&format!("temp[0] == 1{footer}")))
    );
}
