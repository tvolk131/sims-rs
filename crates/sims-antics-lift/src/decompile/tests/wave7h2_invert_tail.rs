//! v3.3 Wave 7H-2: a plain `if c { T } else { B; T }` written `if !c { B } T`
//! ([`Model::final_common_tails`]), `!c` as plain as `c` (a flipped comparison, a `!`
//! dropped or added). The original's two copies of `T` merge into one, so the bytes differ:
//! behavioral keeps it where the tree's proof holds, strict keeps the chain.

use super::*;

/// An object whose tree 4300 (`keep_layout`: each copy of a statement a node of its own, as
/// the original objects build them) has `body`, with a helper tree 4301.
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Stage {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for Stage {{\n    const NAME: &str = \"Stage\";\n    const GUID: u32 = 0x7E00_7D72;\n}}\n\nimpl Stage {{\n    #[bhav(id = 4300, keep_layout)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4301)]\n    fn ready(&mut self) -> bool {{\n        self.c > 2\n    }}\n}}\n"
    )
}

/// `if TEST { self.b = 0; } else { self.a = 1; self.c = 2; self.b = 0; }`.
fn shape(test: &str) -> String {
    object(&format!(
        "        if {test} {{\n            self.b = 0;\n        }} else {{\n            self.a = 1;\n            self.c = 2;\n            self.b = 0;\n        }}\n        true\n"
    ))
}

fn behavioral() -> DecompileV2Options {
    DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    }
}

#[test]
fn behavioral_inverts_a_test_whose_then_is_the_shared_tail() {
    for (test, want) in [
        ("self.c == 0", "self.attr_2 != 0"),
        ("self.c < 3", "self.attr_2 >= 3"),
        ("self.ready()", "!self.ready()"),
    ] {
        let lifted = lift_source_with(&shape(test), &behavioral());
        assert!(
            lifted.contains(&format!(
                "        if {want} {{\n            self.attr_0 = 1;\n            self.attr_2 = 2;\n        }}\n        self.attr_1 = 0;\n"
            )),
            "`{test}`:\n{lifted}"
        );
    }
}

#[test]
fn strict_keeps_the_chain_whose_tail_is_two_nodes() {
    let lifted = lift_source(&shape("self.c == 0"));
    assert!(
        lifted.contains("            self.attr_1 = 0;\n        } else {\n"),
        "{lifted}"
    );
}

#[test]
fn a_compound_test_is_never_inverted() {
    let lifted = lift_source_with(&shape("self.c == 0 && self.ready()"), &behavioral());
    // Other passes may reshape it (a guard), but its test stays as written: no De Morgan.
    assert!(
        !lifted.contains("!(") && lifted.contains("if self.attr_2 == 0 && self.ready() {"),
        "{lifted}"
    );
}
