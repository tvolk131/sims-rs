//! `.antics` v3.3 Wave 9C-2 under the linter: the quarantine writes a value that ends its
//! block (a tail) as the bare `unsafe { expr }`, which the parser reads as a value, with no
//! `( )` around it. All sources are synthetic.

use crate::v2_helpers::compile_bytes;
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics_lint::{QUARANTINE_RAW_REGISTERS, apply_fix_plan, lint_v2_quarantine};

/// An object with field `u` and a public tree `t` (4200) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Probe {{
    u: i16,
}}

impl Object for Probe {{
    const NAME: &str = "Probe";
    const GUID: u32 = 0x7F40_09C2;
}}

impl Probe {{
    #[bhav(id = 4200)]
    pub fn t(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{
{body}
    }}
}}
"#
    )
}

/// `src` with its quarantine fixes applied: the same bytes, formatted.
#[track_caller]
fn quarantined(src: &str) -> String {
    let found: Vec<_> = lint_v2_quarantine(src, "synthetic.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert!(!fixes.is_empty(), "{found:#?}");
    let out = apply_fix_plan(src, &fixes).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    assert!(is_v2_formatted(&out).expect("fmt"), "{out}");
    out
}

#[test]
fn a_tail_reading_a_register_is_a_bare_unsafe_value() {
    let out = quarantined(&obj("        self.u = 1;\n        local[0] == 1"));
    assert!(
        out.contains("        unsafe { local[0] == 1 }\n    }"),
        "{out}"
    );
    assert!(!out.contains("(unsafe {"), "{out}");
}

#[test]
fn a_tail_in_an_if_value_is_a_bare_unsafe_value_too() {
    let out = quarantined(&obj(
        "        if self.u == 4 {\n            local[0] == 1\n        } else {\n            self.u == 2\n        }",
    ));
    assert!(out.contains("unsafe { local[0] == 1 }"), "{out}");
    assert!(!out.contains("(unsafe {"), "{out}");
}

#[test]
fn a_closure_body_reading_a_register_is_a_bare_unsafe_value() {
    let out = quarantined(&obj(
        "        lot.sims().any(|p| p.room == self.u && local[0] == 1)",
    ));
    assert!(
        out.contains("any(|p| unsafe { p.room == self.u && local[0] == 1 })"),
        "{out}"
    );
    assert!(!out.contains("(unsafe {"), "{out}");
}

#[test]
fn a_tail_opening_with_a_statement_word_keeps_its_brackets() {
    // `unsafe { loop == local[0] }` would open a statement block: `loop` starts one there,
    // even as a binding's name.
    let out = quarantined(&obj(
        "        let loop = self.u;\n        match self.u {\n            0 => false,\n            _ => loop == local[0],\n        }",
    ));
    assert!(out.contains("(unsafe { loop == local[0] })"), "{out}");
}
