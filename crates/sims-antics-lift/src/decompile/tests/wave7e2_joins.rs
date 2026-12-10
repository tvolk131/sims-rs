//! v3.3 Wave 7E-2: a chain that writes one branch twice, joined into one test
//! ([`Model::final_common_tails`]: `collapsible_duplicate_else` with `&&`,
//! `collapsible_same_arms` with `||`), and each `&mut` a signature no longer needs written `&`
//! ([`Model::narrow_contexts`]).

use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces), `attrs` after
/// its id, and a helper tree 4301 for a call in a test.
fn object_with(attrs: &str, body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Stage {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for Stage {{\n    const NAME: &str = \"Stage\";\n    const GUID: u32 = 0x7E00_7E20;\n}}\n\nimpl Stage {{\n    #[bhav(id = 4300{attrs})]\n    fn f(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4301)]\n    fn ready(&mut self) -> bool {{\n        self.c > 2\n    }}\n}}\n"
    )
}

fn behavioral() -> DecompileV2Options {
    DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    }
}

/// `if ready { if a == 2 { b = 1 } else { E } } else { E }`, `E` two statements.
const DUPLICATE_ELSE: &str = "        if self.ready() {
            if self.a == 2 {
                self.b = 1;
            } else {
                self.b = 0;
                self.c = 3;
            }
        } else {
            self.b = 0;
            self.c = 3;
        }
        true
";

/// The joined chain, as lifted (`a`, `b`, `c` are `attr_0` to `attr_2`).
const JOINED: &str = "        if self.ready() && self.attr_0 == 2 {
            self.attr_1 = 1;
        } else {
            self.attr_1 = 0;
            self.attr_2 = 3;
        }
";

#[test]
fn behavioral_joins_a_duplicated_else_its_proof_holds_for() {
    // The two copies of the `else` are nodes of their own: joined, the tree builds one copy,
    // so only the behavioral rounds keep it.
    for attrs in ["", ", keep_layout"] {
        let lifted = lift_source_with(&object_with(attrs, DUPLICATE_ELSE), &behavioral());
        assert!(lifted.contains(JOINED), "{lifted}");
    }
}

#[test]
fn strict_keeps_a_duplicated_else_that_builds_other_bytes() {
    let lifted = lift_source(&object_with("", DUPLICATE_ELSE));
    assert!(!lifted.contains(JOINED), "{lifted}");
    assert!(
        lifted.contains("            if self.attr_0 == 2 {\n"),
        "{lifted}"
    );
}

#[test]
fn both_modes_join_same_arms() {
    let body = "        if self.a == 1 {
            self.b = 1;
            self.c = 2;
        } else if self.a == 4 {
            self.b = 1;
            self.c = 2;
        } else {
            self.c = 3;
        }
        true
";
    for options in [DecompileV2Options::default(), behavioral()] {
        let lifted = lift_source_with(&object_with(", keep_layout", body), &options);
        assert!(
            lifted.contains(
                "        if self.attr_0 == 1 || self.attr_0 == 4 {\n            self.attr_1 = 1;\n            self.attr_2 = 2;\n        } else {\n"
            ),
            "{lifted}"
        );
    }
}

#[test]
fn a_tree_that_writes_through_a_handle_alone_narrows_to_self_by_reference() {
    // The lift first writes `&mut self` here; `narrow_contexts` proves the object builds the
    // same bytes with `&self`.
    let source = "#[derive(Default)]\nstruct Stage {\n    a: i16,\n}\n\nimpl Object for Stage {\n    const NAME: &str = \"Stage\";\n    const GUID: u32 = 0x7E00_7E21;\n}\n\nimpl Stage {\n    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &Sim, #[stack_obj] mut obj: Object) -> bool {\n        obj = obj.attr[0];\n        if obj.attr[3] != sim.id {\n            obj = obj.attr[1];\n            if obj.attr[3] != sim.id {\n                return false;\n            }\n        }\n        obj.attr[4] = 1;\n        true\n    }\n}\n";
    for options in [DecompileV2Options::default(), behavioral()] {
        let lifted = lift_source_with(source, &options);
        assert!(
            lifted.contains("(&self, sim: &Sim, #[stack_obj] mut obj: Object) -> bool {"),
            "{lifted}"
        );
    }
}
