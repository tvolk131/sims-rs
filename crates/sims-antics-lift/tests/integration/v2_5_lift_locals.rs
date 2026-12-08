//! `lift --v2` (v2.5 Step 1B): a local the tree leaves by number is read as `local[N]`, and
//! the `if let` statements of a tree short of locals are tried after the others. Every
//! object is synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::common::assert_contains_all;
use crate::v2_helpers::compile_bytes;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, TreeStyle, decompile_iff_to_v2_report,
};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

fn lift(source: &str, behavioral: bool) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let iff = Iff::parse(compile_bytes(source)).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report
}

/// The lifted body of tree `name`, from its `fn` line to its closing brace.
fn body<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no fn {name}\n{source}"));
    let end = source[start..].find("\n    }\n").expect("end of fn") + start;
    &source[start..end]
}

#[test]
fn a_tree_whose_raw_stores_kept_its_layout_names_its_locals() {
    // Named, the tree is the optimizer's to rewrite (it forwards the stored values). v2.5
    // left its locals by number, with the raw stores keeping its layout. Since v2.6 the
    // tree is tried with `keep_layout` before its names are dropped, so the stores and reads
    // name their frame words. `v2_6_lift_finale` covers a tree that still leaves its
    // locals by number.
    let source = "struct V25LiftLocalsReads {\n    n: i16,\n}\n\nimpl Default for V25LiftLocalsReads {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V25LiftLocalsReads {\n    const NAME: &str = \"V2.5 Lift Locals Reads\";\n    const GUID: u32 = 0x7E00_01C1;\n}\n\nimpl V25LiftLocalsReads {\n    #[bhav(id = 4200, locals = 2)] fn t(&mut self, sim: &mut Sim) {\n        raw {\n            local[0] := 5;\n            local[1] := stack_obj;\n        }\n        temp[0] = local[0];\n        stack_obj = local[1];\n        self.n = temp[0];\n    }\n}\n";
    let report = lift(source, false);
    let t = body(&report.source, "t");
    for statement in [
        "let slot_0: i16 = 5;",
        // The entry object is a `mut` handle parameter (Wave 6C-2).
        "let slot_1: i16 = obj;",
        "#[temp(0)]\n        let value = slot_0;",
        "obj = slot_1;",
    ] {
        assert!(t.contains(statement), "{statement}\n{}", report.source);
    }
    assert_contains_all(&report.source, &[", keep_layout)]"]);
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(tree.style, TreeStyle::Idiomatic, "{}", report.source);
    assert_eq!(tree.raw_statements, 0, "{}", report.source);
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(&report.source), compile_bytes(source));
    let behavioral = lift(source, true);
    let tree = behavioral
        .trees
        .iter()
        .find(|t| t.id == 4200)
        .expect("tree");
    assert_eq!(tree.style, TreeStyle::Idiomatic, "{}", behavioral.source);
}

/// Thirty trees whose `if let` needs a frame word their header lacks, then `free`, after
/// `head` (more trees, ahead of them).
fn short_trees_source(guid: u32, head: &str) -> String {
    let mut trees = String::new();
    for i in 0..30 {
        trees.push_str(&format!(
            "    #[bhav(id = {})] fn short_{i}(&mut self, sim: &mut Sim) {{\n        raw {{\n            expr(stack_obj := 0) pad 0xff;\n        }}\n        if globals::find_companion() {{\n            stack_obj = temp[0];\n        }}\n    }}\n",
            4200 + i
        ));
    }
    format!(
        "use std::globals::*;\n#[derive(Default)]\nstruct V25LiftLocalsIfLet{guid:x} {{}}\n\nimpl Object for V25LiftLocalsIfLet{guid:x} {{\n    const NAME: &str = \"V2.5 Lift Locals If Let {guid:x}\";\n    const GUID: u32 = 0x{guid:x};\n}}\n\nimpl V25LiftLocalsIfLet{guid:x} {{\n{head}{trees}    #[bhav(id = 4250)] fn free(&mut self, sim: &mut Sim) {{\n        if globals::find_companion() {{\n            stack_obj = temp[0];\n        }}\n    }}\n}}\n"
    )
}

#[test]
fn if_lets_in_short_trees_do_not_starve_the_others() {
    // Each `short` tree keeps its layout (a padded raw `stack_obj` store, which `#[pad4]` does
    // not take), so an `if let` binding there needs a frame word its header does not declare.
    // Thirty of them ahead of `free` used to spend the whole build budget before `free`'s
    // statement was tried.
    let source = short_trees_source(0x7E00_01C2, "");
    let report = lift(&source, false);
    assert!(
        body(&report.source, "free").contains("let Some(companion) = globals::find_companion()"),
        "{}",
        report.source
    );
    assert!(
        body(&report.source, "short_0").contains("if !globals::find_companion()"),
        "{}",
        report.source
    );
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn if_lets_all_in_short_trees_get_the_whole_budget() {
    // Every statement is in a tree the census calls short, so they are searched as one group
    // with the whole budget, as before the split (review round 1: they used to get 8 builds,
    // which the four refused loops spend before the four reads are reached). The last read is
    // the tree's tail, written `let..else`.
    let mut ifs = String::new();
    for i in 0..4 {
        ifs.push_str(&format!(
            "        if globals::find_companion() {{
            while temp[0] > {i} {{
                temp[0] -= 1;
            }}
        }}
"
        ));
    }
    for _ in 0..4 {
        ifs.push_str(
            "        if globals::find_companion() {
            stack_obj = temp[0];
        }
",
        );
    }
    let source = format!(
        "use std::globals::*;\n#[derive(Default)]\nstruct V25LiftLocalsIfLetBudget {{}}\n\nimpl Object for V25LiftLocalsIfLetBudget {{\n    const NAME: &str = \"V2.5 Lift Locals If Let Budget\";\n    const GUID: u32 = 0x7E00_01C4;\n}}\n\nimpl V25LiftLocalsIfLetBudget {{\n    #[bhav(id = 4200, locals = 0)] fn probe(&mut self, sim: &mut Sim) {{\n{ifs}    }}\n}}\n"
    );
    let report = lift(&source, false);
    assert_eq!(
        report
            .source
            .matches("Some(companion) = globals::find_companion()")
            .count(),
        4,
        "{}",
        report.source
    );
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn a_statement_that_breaks_the_census_build_leaves_the_rest_counted() {
    // `poison`'s `let..else` candidate does not build (its else block falls through), which
    // fails the one build of every statement; the halves still name the short trees (review
    // round 2: the census used to name none, and `free` starved again).
    let poison = "    #[bhav(id = 4199)] fn poison(&mut self, sim: &mut Sim) {\n        if !globals::find_companion() {\n            raw {\n                expr(my.data[40] flag_set 8) pad 0xff;\n            }\n        }\n        stack_obj = temp[0];\n        temp[1] = stack_obj;\n    }\n";
    let source = short_trees_source(0x7E00_01C5, poison);
    let report = lift(&source, false);
    assert!(
        body(&report.source, "free").contains("let Some(companion) = globals::find_companion()"),
        "{}",
        report.source
    );
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}
