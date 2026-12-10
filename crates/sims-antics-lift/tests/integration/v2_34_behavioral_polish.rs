//! Integration tests for v2.34 (Phase 1A behavioral polish): plain `#[bhav]` headers, bare
//! tail expressions, `else` guards written as `else if`, single-shot `while` loops written
//! as `if` (the `never_loop` lint), and `let` declarations moved onto their first
//! assignment.
//!
//! Every object, identifier and GUID (`0x7E34_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use crate::v2_helpers::compile_bytes;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics_lint::{NEVER_LOOP, apply_fix_plan, lint_v2_source};
use sims_formats::iff::Iff;

/// An object holding `trees`.
fn object(trees: &str) -> String {
    format!(
        "struct SynthLamp {{\n    mood: i16,\n    glow: i16,\n}}\n\nimpl Default for SynthLamp {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            glow: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLamp {{\n    const NAME: &str = \"Synth Lamp\";\n    const GUID: u32 = 0x7E34_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLamp {{\n{trees}\n}}\n"
    )
}

fn lift(src: &str, behavioral: bool) -> DecompileV2Report {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    decompile_iff_to_v2_report(&iff, &options).expect("lift")
}

/// The `never_loop` diagnostics of `src`, its fixes applied, and the fixed text, which
/// builds the bytes `src` does.
fn never_loop_fixed(src: &str) -> (Vec<String>, String) {
    let found = lint_v2_source(src, "nl.antics").expect("lint");
    let found: Vec<_> = found.into_iter().filter(|d| d.rule == NEVER_LOOP).collect();
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert_eq!(fixes.len(), found.len(), "{found:#?}");
    let out = apply_fix_plan(src, &fixes).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    (found.iter().map(|d| d.message.clone()).collect(), out)
}

/// `shine` (tree 4300) holding `body`.
fn shine(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn shine(&mut self) {{\n{body}    }}\n"
    ))
}

#[test]
fn never_loop_writes_a_single_shot_while_as_if() {
    // A leading guard joins the test.
    let (found, out) = never_loop_fixed(&shine(
        "        while self.mood == 1 {\n            if self.glow == 2 {\n                break;\n            }\n            self.glow = 3;\n            break;\n        }\n        self.mood = 5;\n",
    ));
    assert_eq!(
        found,
        ["this loop never goes round again: its body always leaves it"]
    );
    assert!(
        out.contains(
            "        if self.mood == 1 && !(self.glow == 2) {\n            self.glow = 3;\n        }\n        self.mood = 5;\n"
        ),
        "{out}"
    );
    // A later guard nests the rest; a final `return` leaves too.
    let (found, out) = never_loop_fixed(&shine(
        "        while self.mood < 4 {\n            self.glow = 1;\n            if self.glow == 2 {\n                break;\n            }\n            self.glow = 3;\n            return;\n        }\n        self.mood = 5;\n",
    ));
    assert_eq!(found.len(), 1);
    assert!(
        out.contains(
            "        if self.mood < 4 {\n            self.glow = 1;\n            if !(self.glow == 2) {\n                self.glow = 3;\n                return;\n            }\n        }\n"
        ),
        "{out}"
    );
    // A lone `if` that is all of the body joins the test.
    let (found, out) = never_loop_fixed(&shine(
        "        while self.mood == 1 {\n            if self.glow == 2 {\n                self.glow = 4;\n            }\n            break;\n        }\n",
    ));
    assert_eq!(found.len(), 1);
    assert!(
        out.contains(
            "        if self.mood == 1 && self.glow == 2 {\n            self.glow = 4;\n        }\n"
        ),
        "{out}"
    );
}

#[test]
fn never_loop_unwraps_a_single_shot_loop() {
    let (found, out) = never_loop_fixed(&shine(
        "        loop {\n            self.glow = 1;\n            if self.mood == 2 {\n                break;\n            }\n            self.glow = 3;\n            return;\n        }\n        self.mood = 5;\n",
    ));
    assert_eq!(found.len(), 1);
    assert!(
        out.contains(
            "    fn shine(&mut self) {\n        self.glow = 1;\n        if !(self.mood == 2) {\n            self.glow = 3;\n            return;\n        }\n        self.mood = 5;\n    }\n"
        ),
        "{out}"
    );
}

#[test]
fn never_loop_keeps_a_statement_s_attributes() {
    let (found, out) = never_loop_fixed(&shine(
        "        loop {\n            #[temp(3)] for i in 0..3 {\n                self.mood += i;\n            }\n            break;\n        }\n",
    ));
    assert_eq!(found.len(), 1);
    assert!(
        out.contains(
            "    fn shine(&mut self) {\n        #[temp(3)] for i in 0..3 {\n            self.mood += i;\n        }\n    }\n"
        ),
        "{out}"
    );
}

#[test]
fn never_loop_leaves_loops_that_go_round() {
    for body in [
        "        while self.mood < 3 {\n            self.mood += 1;\n        }\n",
        // `continue` goes round again.
        "        while self.mood < 3 {\n            if self.glow == 2 {\n                continue;\n            }\n            break;\n        }\n",
        // The guard is the last thing kept: nothing to run under it.
        "        while self.mood < 3 {\n            self.glow = 1;\n            if self.glow == 2 {\n                break;\n            }\n            break;\n        }\n",
        // A nested loop's `break` is its own.
        "        while self.mood < 3 {\n            while self.glow < 2 {\n                self.glow += 1;\n                if self.glow == 1 {\n                    break;\n                }\n            }\n        }\n",
    ] {
        let (found, _) = never_loop_fixed(&shine(body));
        assert!(found.is_empty(), "{found:?}\n{body}");
    }
}

/// Tree 4300 lifts to an `else` opening with a guard, a declared-then-assigned local, and a
/// trailing `return false;`.
fn polished_tree() -> String {
    object(
        "    #[bhav(id = 4300)]\n    fn shine(&mut self) -> bool {\n        let mut level: i16;\n        if self.mood == 1 {\n            self.glow = 2;\n        } else {\n            if !(self.glow == 3) {\n                return false;\n            }\n            self.mood = 4;\n        }\n        level = self.glow;\n        level += 1;\n        self.mood = level;\n        if self.mood == 5 && !(self.glow == 6) {\n            self.glow = 7;\n            return false;\n        }\n        return true;\n    }\n",
    )
}

#[test]
fn behavioral_lift_writes_plain_trees() {
    let report = lift(&polished_tree(), true);
    let lifted = &report.source;
    assert!(report.compiled);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{lifted}",
        report.trees
    );
    for want in [
        // Defaults and inferred header fields go.
        "    #[bhav(id = 4300)]\n    pub fn shine(&mut self) -> bool {\n",
        // The guard opening the `else` is its own `else if`: the merge runs before the
        // flips, which would write the guard `!=` (Wave 6C-2).
        "        } else if self.attr_1 == 3 {\n            self.attr_0 = 4;\n        } else {\n            return false;\n        }\n",
        // The declaration moves onto its first assignment, its sum folds into one expression
        // and moves into its one use (v3.3 Wave 7F).
        "        self.attr_0 = self.attr_1 + 1;\n",
        // A bare tail.
        "        self.attr_1 = 7;\n        false\n    }\n",
    ] {
        assert!(lifted.contains(want), "missing {want:?}:\n{lifted}");
    }
    let tree = &lifted[lifted.find("#[bhav(id = 4300)]").expect("tree 4300")..];
    for not in ["format", "revision", "locals", "#[slot(0)] let", "loop {"] {
        assert!(!tree.contains(not), "unexpected {not:?}:\n{lifted}");
    }
    compile_bytes(lifted);
    let lints = lint_v2_source(lifted, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{lifted}");
}

#[test]
fn strict_lift_keeps_its_headers() {
    let src = polished_tree();
    let report = lift(&src, false);
    let lifted = &report.source;
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "{:?}\n{lifted}",
        report.trees
    );
    assert_contains_all(lifted, &["locals = 1", "#[slot(0)] let"]);
    assert_eq!(compile_bytes(lifted), compile_bytes(&src));
}

#[test]
fn behavioral_headers_keep_revisions_and_wide_frames() {
    // A revision feeds the signatures a save keeps per object type: one that is not 0 stays,
    // and the tree is still `Identical`. A header comment (the lift's `frame_headroom`
    // allow) between a header and its `fn` keeps the tree its header names.
    let src = object(
        "    #[bhav(id = 4300, revision = 7)]\n    fn helper(&self) -> bool {\n        return false;\n    }\n    #[bhav(id = 4301, args = 2, locals = 13)]\n    fn wide(&mut self, _: i16, p1: i16) {\n        self.mood = p1;\n    }\n    #[bhav(id = 4302)]\n    fn plain(&mut self) {\n        self.glow = 1;\n    }\n",
    );
    let report = lift(&src, true);
    let lifted = &report.source;
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "{:?}\n{lifted}",
        report.trees
    );
    for want in [
        "    #[bhav(id = 4300, revision = 7)]\n    pub fn helper(&self) -> bool {\n        false\n    }\n",
        "    #[bhav(id = 4301, locals = 13)]\n",
        "    pub fn wide(&mut self, _p0: i16, p1: i16) {\n",
        "    #[bhav(id = 4302)]\n    pub fn plain(&mut self) {\n",
    ] {
        assert!(lifted.contains(want), "missing {want:?}:\n{lifted}");
    }
    assert!(!lifted.contains("revision = 0"), "{lifted}");
    let strict = lift(&src, false);
    assert!(
        strict.source.contains("revision = 7") && strict.source.contains("revision = 0"),
        "{}",
        strict.source
    );
    assert_eq!(compile_bytes(&strict.source), compile_bytes(&src));
}
