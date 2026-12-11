//! v3.3 Wave 9C-2: the behavioral lift writes a `#[temp(k)] let` on a temp its tree leaves
//! dead on every exit (the original's `live_out_temps` mask) as a plain `let` where the tree
//! is proven as before, and a temp a caller reads afterwards keeps its binding; the strict
//! lift keeps every binding. These hold for the whole ladder (an earlier pass may already
//! drop such a pin); which pins [`Model::dead_temp_pins`] itself tries, by tree, is pinned in
//! `unpin.rs`'s tests. All sources are synthetic.

use super::*;

/// An object whose private tree 4300 runs `body` (at the tree body's indent, 8 spaces), and
/// whose tree 4301 calls it, runs `after`, and writes temp 1 before it returns (so only
/// `after` may read the temp 1 tree 4300 leaves).
fn object(body: &str, after: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_9C21;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4301)]\n    fn g(&mut self) -> bool {{\n        self.f();\n{after}        unsafe {{\n            temp[1] = 0;\n        }}\n        true\n    }}\n}}\n"
    )
}

fn behavioral() -> DecompileV2Options {
    DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    }
}

const BODY: &str = "        #[temp(1)]
        let v = self.a + 1;
        self.b = v;
        self.c = v;
        true
";

#[test]
fn a_binding_on_a_temp_no_caller_reads_is_a_plain_let() {
    let lifted = lift_source_with(&object(BODY, ""), &behavioral());
    assert!(!lifted.contains("#[temp(1)]"), "{lifted}");
}

#[test]
fn a_binding_on_a_temp_a_caller_reads_keeps_its_temp() {
    let lifted = lift_source_with(
        &object(BODY, "        self.a = unsafe { temp[1] };\n"),
        &behavioral(),
    );
    assert!(lifted.contains("#[temp(1)]"), "{lifted}");
}

#[test]
fn the_strict_lift_keeps_every_binding() {
    let lifted = lift_source_with(&object(BODY, ""), &DecompileV2Options::default());
    assert!(lifted.contains("#[temp(1)]"), "{lifted}");
}
