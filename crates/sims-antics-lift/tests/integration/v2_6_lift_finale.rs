//! `lift --v2` (v2.6 Step 2B): an original's unreachable nodes go back as a
//! `dead_nodes { }` footer, a tree the optimizer would rewrite is tried with
//! `#[bhav(.., keep_layout)]` before its idioms are dropped, and a local the tree leaves by
//! number is written (not only read) as `local[N]`. Every object is synthetic (GUIDs in the
//! clean-room 0x7E00_xxxx range).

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
fn unreachable_nodes_go_back_as_a_dead_nodes_footer() {
    // Nodes 1 and 4 are never reached. They used to keep the whole tree raw.
    let source = "struct V26LiftFinaleDeadNodes {\n    n: i16,\n    m: i16,\n}\n\nimpl Default for V26LiftFinaleDeadNodes {\n    fn default() -> Self {\n        Self {\n            n: 0,\n            m: 0,\n        }\n    }\n}\n\nimpl Object for V26LiftFinaleDeadNodes {\n    const NAME: &str = \"V2.6 Lift Finale Dead Nodes\";\n    const GUID: u32 = 0x7E00_01E1;\n}\n\nimpl V26LiftFinaleDeadNodes {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        self.n = 1;\n        if self.m == 2 {\n            self.n = 3;\n        }\n        self.m = 0;\n        dead_nodes {\n            1: op 0x0002(0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00) -> true: 2, false: error;\n            4: op 0x0002(0, 0, 0, 0, 0, 0, 0, 0) -> true: 251, false: false;\n        }\n    }\n}\n";
    let report = lift(source, false);
    let lifted = &report.source;
    let t = body(lifted, "t");
    assert!(t.contains("dead_nodes {"), "{lifted}");
    assert!(!t.contains("raw {"), "{lifted}");
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(tree.style, TreeStyle::Idiomatic, "{lifted}");
    assert_eq!(tree.raw_statements, 0, "{lifted}");
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(lifted), compile_bytes(source));
    // A behavioral proof does not need the original's nodes; whatever it writes is proven.
    let behavioral = lift(source, true);
    let tree = behavioral
        .trees
        .iter()
        .find(|t| t.id == 4200)
        .expect("tree");
    assert!(
        matches!(tree.check, TreeCheck::Identical | TreeCheck::Equivalent),
        "{tree:?}\n{}",
        behavioral.source
    );
}

#[test]
fn identical_arms_keep_their_nodes_with_keep_layout() {
    // Both arms store the same value: the optimizer merges them unless the layout is kept.
    // The raw stores that kept it before the idioms were dropped are now native.
    let source = "struct V26LiftFinaleArms {\n    n: i16,\n    m: i16,\n}\n\nimpl Default for V26LiftFinaleArms {\n    fn default() -> Self {\n        Self {\n            n: 0,\n            m: 0,\n        }\n    }\n}\n\nimpl Object for V26LiftFinaleArms {\n    const NAME: &str = \"V2.6 Lift Finale Arms\";\n    const GUID: u32 = 0x7E00_01E2;\n}\n\nimpl V26LiftFinaleArms {\n    #[bhav(id = 4200, keep_layout)] fn t(&mut self, sim: &mut Sim) {\n        if self.n == 0 {\n            self.m = 1;\n        } else {\n            self.m = 1;\n        }\n        self.n = 2;\n    }\n}\n";
    let report = lift(source, false);
    let lifted = &report.source;
    assert!(lifted.contains(", keep_layout)]"), "{lifted}");
    assert!(!lifted.contains("raw {"), "{lifted}");
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(lifted), compile_bytes(source));
    assert_ne!(
        compile_bytes(lifted),
        compile_bytes(&lifted.replace(", keep_layout", "")),
        "{lifted}"
    );
}

/// A tree whose nodes are out of the compiler's order (so its lift is pinned with
/// `node_order`) that stores to and reads two locals, ending with a padded read of
/// `local[1]` that stays raw and keeps the locals by number (a padded `stack_obj` store:
/// `#[pad4]` takes only a cell target).
fn shuffled_locals_tree(id: u16, name: &str, padded_read: bool) -> String {
    shuffled_locals_tree_with(id, name, padded_read, true)
}

/// [`shuffled_locals_tree`], with the padded read of `local[1]` at the end of the body when
/// `tail`. Without it, a tree that builds the original's bytes natively once its layout is
/// kept is pinned and proven with its locals named.
fn shuffled_locals_tree_with(id: u16, name: &str, padded_read: bool, tail: bool) -> String {
    let read = if padded_read {
        "expr(temp[0] := local[0]) pad 0xff"
    } else {
        "expr(temp[0] := local[0])"
    };
    let (n2, n9) = if tail {
        (
            "@n9",
            "\n            @n9: expr(stack_obj := local[1]) pad 0xfe -> true: true, false: error;",
        )
    } else {
        ("true", "")
    };
    format!(
        "    #[bhav(id = {id}, locals = 2)] fn {name}(&mut self, sim: &mut Sim) {{\n        raw {{\n            @n0: expr(local[0] := 5) -> true: @n3, false: error;\n            @n1: expr(stack_obj := local[1]) -> true: @n2, false: error;\n            @n2: expr(my.attr[0] := temp[0]) -> true: {n2}, false: error;\n            @n3: expr(local[1] := stack_obj) -> true: @n4, false: error;\n            @n4: expr(local[0] += 2) -> true: @n5, false: error;\n            @n5: {read} -> true: @n1, false: error;{n9}\n        }}\n    }}\n"
    )
}

#[test]
fn a_local_left_by_number_is_written_as_local_n() {
    let source = format!(
        "struct V26LiftFinaleLocalWrites {{\n    n: i16,\n}}\n\nimpl Default for V26LiftFinaleLocalWrites {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for V26LiftFinaleLocalWrites {{\n    const NAME: &str = \"V2.6 Lift Finale Local Writes\";\n    const GUID: u32 = 0x7E00_01E3;\n}}\n\nimpl V26LiftFinaleLocalWrites {{\n{}\n}}\n",
        shuffled_locals_tree(4200, "t", false)
    );
    let report = lift(&source, false);
    let t = body(&report.source, "t");
    for statement in [
        "local[0] = 5;",
        "local[1] = stack_obj;",
        "local[0] += 2;",
        "#[temp(0)]\n        let value = unsafe { local[0] };",
        "stack_obj = local[1];",
    ] {
        assert!(t.contains(statement), "{statement}\n{}", report.source);
    }
    assert_eq!(t.matches("raw {").count(), 1, "{}", report.source);
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(tree.raw_statements, 1, "{}", report.source);
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn every_tree_a_failed_read_build_blames_keeps_its_reads_raw() {
    // Each `bad` tree's padded read builds other bytes as `local[N]`. One build names all four,
    // so the build after it writes `good`'s locals in place (v2.5 review round 1: one blamed
    // tree a build used to leave the budget spent before `good` was reached).
    let mut trees = String::new();
    for i in 0..4 {
        trees.push_str(&shuffled_locals_tree(4200 + i, &format!("bad_{i}"), true));
    }
    trees.push_str(&shuffled_locals_tree(4250, "good", false));
    let source = format!(
        "struct V26LiftFinaleBlame {{\n    n: i16,\n}}\n\nimpl Default for V26LiftFinaleBlame {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for V26LiftFinaleBlame {{\n    const NAME: &str = \"V2.6 Lift Finale Blame\";\n    const GUID: u32 = 0x7E00_01E4;\n}}\n\nimpl V26LiftFinaleBlame {{\n{trees}\n}}\n"
    );
    let report = lift(&source, false);
    let good = body(&report.source, "good");
    for statement in ["let value = unsafe { local[0] };", "local[1] = stack_obj;"] {
        assert!(good.contains(statement), "{statement}\n{}", report.source);
    }
    for i in 0..4 {
        let bad = body(&report.source, &format!("bad_{i}"));
        assert!(
            bad.contains("expr(temp[0] := local[0]) pad 0xff"),
            "{}",
            report.source
        );
    }
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn a_write_that_builds_other_bytes_costs_the_tree_no_reads() {
    // The padded store builds other bytes as `local[1] = stack_obj;`, so the tree keeps its
    // writes raw; its reads still go in place.
    let tree = shuffled_locals_tree_with(4200, "t", false, false).replace(
        "expr(local[1] := stack_obj) ->",
        "expr(local[1] := stack_obj) pad 0xff ->",
    );
    let source = format!(
        "struct V26LiftFinaleWriteBlame {{\n    n: i16,\n}}\n\nimpl Default for V26LiftFinaleWriteBlame {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for V26LiftFinaleWriteBlame {{\n    const NAME: &str = \"V2.6 Lift Finale Write Blame\";\n    const GUID: u32 = 0x7E00_01E5;\n}}\n\nimpl V26LiftFinaleWriteBlame {{\n{tree}\n}}\n"
    );
    let report = lift(&source, false);
    let t = body(&report.source, "t");
    for statement in ["let value = unsafe { local[0] };", "stack_obj = local[1];"] {
        assert!(t.contains(statement), "{statement}\n{}", report.source);
    }
    assert!(
        t.contains("expr(local[1] := stack_obj) pad 0xff"),
        "{}",
        report.source
    );
    assert!(!t.contains("local[0] = 5;"), "{}", report.source);
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn an_inherit_tree_measures_from_me() {
    // A Sim tree calls `gauge`, an object tree, so `gauge` is written `context = inherit`.
    // There `self` is refused; the runner's id is `me.id`.
    let source = "struct V26LiftFinaleInheritDistance {\n    n: i16,\n}\n\nimpl Default for V26LiftFinaleInheritDistance {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V26LiftFinaleInheritDistance {\n    const NAME: &str = \"V2.6 Lift Finale Inherit Distance\";\n    const GUID: u32 = 0x7E00_01E7;\n}\n\nimpl V26LiftFinaleInheritDistance {\n    #[bhav(id = 4300, locals = 0)] fn ring(&mut self, sim: &mut Sim) {\n        raw {\n            my.motive[1] := 2;\n            if call 4301(temps) {\n                temp[0] := 1;\n            }\n        }\n    }\n\n    #[bhav(id = 4301, locals = 0)] fn gauge(&mut self) {\n        raw {\n            my.attr[0] := 1;\n            get_distance_to(temp[0], from: my.data[11]);\n            stack.data[3] := temp[0];\n        }\n    }\n}\n";
    let report = lift(source, false);
    let gauge = body(&report.source, "gauge");
    assert!(
        gauge.contains("Distance::to(stack_obj).from(me.id).get()"),
        "{}",
        report.source
    );
    assert!(!gauge.contains("raw {"), "{}", report.source);
    assert!(
        report.source.contains("fn gauge(me: &mut Actor)"),
        "{}",
        report.source
    );
    let tree = report.trees.iter().find(|t| t.id == 4301).expect("tree");
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(&report.source), compile_bytes(source));
}

#[test]
fn a_handle_local_is_an_is_type_receiver() {
    // A local that only ever holds a handle is declared `ObjectId` (v2.30), so a type test
    // of the object it holds is `slot_1.is_type(..)`. The other local, which arithmetic
    // writes, stays `i16`.
    let tree = shuffled_locals_tree_with(4200, "t", false, false).replace(
        "@n2: expr(my.attr[0] := temp[0]) -> true: true, false: error;",
        "@n2: test_object_type(0x7E00_01E8, local[1]) -> true: true, false: false;",
    );
    let source = format!(
        "struct V26LiftFinaleTypeTest {{\n    n: i16,\n}}\n\nimpl Default for V26LiftFinaleTypeTest {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for V26LiftFinaleTypeTest {{\n    const NAME: &str = \"V2.6 Lift Finale Type Test\";\n    const GUID: u32 = 0x7E00_01E8;\n}}\n\nimpl V26LiftFinaleTypeTest {{\n{tree}\n}}\n"
    );
    let report = lift(&source, false);
    let t = body(&report.source, "t");
    for statement in [
        "let mut slot_0: i16 = 5;",
        "let slot_1: ObjectId = unsafe { stack_obj };",
        "slot_0 += 2;",
        "temp[0] = slot_0;",
        "stack_obj = slot_1;",
        "return slot_1.is_type(",
    ] {
        assert!(t.contains(statement), "{statement}\n{}", report.source);
    }
    assert!(!t.contains("raw {"), "{}", report.source);
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn a_raw_local_store_the_locals_pass_left_is_written_native() {
    // The tree's padded store builds other bytes as `local[1] = stack_obj;`, so the locals
    // pass keeps the tree's writes raw. The store to `local[0]` after it has a raw block of
    // its own (a native statement comes between them), which builds the same bytes written
    // natively, as lint `manual_raw_has_builtin` asks (#515).
    let tree = shuffled_locals_tree_with(4200, "t", false, false)
        // The `set_to_next` step below reads the lot.
        .replace("sim: &mut Sim) {", "sim: &mut Sim, lot: &Lot) {")
        .replace(
            "expr(local[1] := stack_obj) -> true: @n4,",
            "expr(local[1] := stack_obj) pad 0xff -> true: @n6,",
        )
        .replace(
            "            @n5:",
            "            @n6: expr(my.attr[1] := 3) -> true: @n7, false: error;\n            \
             @n7: set_to_next(guid, guid: 0x7E0001EA, dest: local[0]) -> true: @n8, false: @n8;\n            \
             @n8: expr(my.attr[1] := 4) -> true: @n4, false: error;\n            @n5:",
        );
    let source = format!(
        "struct V26LiftFinaleRawLocalBlock {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V26LiftFinaleRawLocalBlock {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V26LiftFinaleRawLocalBlock {{\n    const NAME: &str = \"V2.6 Lift Finale Raw Local Block\";\n    const GUID: u32 = 0x7E00_01E9;\n}}\n\nimpl V26LiftFinaleRawLocalBlock {{\n{tree}\n}}\n"
    );
    let report = lift(&source, false);
    let t = body(&report.source, "t");
    assert!(t.contains("local[0] += 2;"), "{}", report.source);
    assert!(
        t.contains("SetToNext::guid(GUID_7E0001EA).step(&mut local[0]);"),
        "{}",
        report.source
    );
    assert!(
        t.contains("expr(local[1] := stack_obj) pad 0xff"),
        "{}",
        report.source
    );
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(tree.raw_statements, 2, "{}", report.source);
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(&report.source), compile_bytes(&source));
}

#[test]
fn an_unchecked_lift_keeps_no_guid_constant_for_a_raw_step() {
    // Without validation no `polish` runs, so the raw step keeps its literal and the
    // constant kept for its native spelling goes (Sol review round 1).
    let source = "struct V26LiftFinaleUncheckedGuid {\n    n: i16,\n}\n\nimpl Default for V26LiftFinaleUncheckedGuid {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V26LiftFinaleUncheckedGuid {\n    const NAME: &str = \"V2.6 Lift Finale Unchecked Guid\";\n    const GUID: u32 = 0x7E00_01EB;\n}\n\nimpl V26LiftFinaleUncheckedGuid {\n    #[bhav(id = 4200, locals = 1)] fn t(&mut self, sim: &mut Sim, lot: &Lot) {\n        raw {\n            set_to_next(11, guid: 0x7E00FFA3, dest: local[0]);\n            my.attr[0] := local[0];\n        }\n    }\n}\n";
    let options = DecompileV2Options {
        validate: false,
        ..DecompileV2Options::default()
    };
    let iff = Iff::parse(compile_bytes(source)).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(!report.source.contains("const GUID_"), "{}", report.source);
    // Without validation the lift's own v3.0 pass never runs, so its output keeps the
    // lifter's retired spelling.
    let _legacy = sims_antics::v2::lift_syntax_scope();
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    assert!(
        lints.iter().all(|d| d.rule != "unused_decl"),
        "{lints:?}\n{}",
        report.source
    );
}

#[test]
fn a_tree_needing_keep_layout_and_dead_nodes_gets_both() {
    // Identical arms (kept by `keep_layout`) and an unreachable node: the pin predicted from
    // the build without the layout found nothing, so it is predicted again with it (Sol
    // review round 1).
    let source = "struct V26LiftFinaleArmsAndDeadNodes {\n    n: i16,\n    m: i16,\n}\n\nimpl Default for V26LiftFinaleArmsAndDeadNodes {\n    fn default() -> Self {\n        Self {\n            n: 0,\n            m: 0,\n        }\n    }\n}\n\nimpl Object for V26LiftFinaleArmsAndDeadNodes {\n    const NAME: &str = \"V2.6 Lift Finale Arms And Dead Nodes\";\n    const GUID: u32 = 0x7E00_01EC;\n}\n\nimpl V26LiftFinaleArmsAndDeadNodes {\n    #[bhav(id = 4200, keep_layout)] fn t(&mut self, sim: &mut Sim) {\n        if self.n == 0 {\n            self.m = 1;\n        } else {\n            self.m = 1;\n        }\n        self.n = 2;\n        dead_nodes {\n            1: op 0x0002(0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: error;\n        }\n    }\n}\n";
    let report = lift(source, false);
    let lifted = &report.source;
    let t = body(lifted, "t");
    assert!(lifted.contains(", keep_layout)]"), "{lifted}");
    assert!(t.contains("dead_nodes {"), "{lifted}");
    assert!(!t.contains("raw {"), "{lifted}");
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(tree.raw_statements, 0, "{lifted}");
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(lifted), compile_bytes(source));
}

#[test]
fn a_framed_lifecycle_tree_takes_keep_layout() {
    // A `main` written with its whole header (`revision = 1`) as `#[bhav(..)]` whose two
    // arms end alike: the backend pass merges the tails unless the layout is kept (Sol
    // review round 2).
    let source = "use std::engine::RefreshMode;\n\nstruct V26LiftFinaleLifecycleTail {\n    n: i16,\n    m: i16,\n}\n\nimpl Default for V26LiftFinaleLifecycleTail {\n    fn default() -> Self {\n        Self {\n            n: 0,\n            m: 0,\n        }\n    }\n}\n\nimpl Object for V26LiftFinaleLifecycleTail {\n    const NAME: &str = \"V2.6 Lift Finale Lifecycle Tail\";\n    const GUID: u32 = 0x7E00_01ED;\n\n    #[bhav(id = 4200, revision = 1, keep_layout)]\n    fn run(&mut self) -> bool {\n        if self.n == 0 {\n            self.m = 2;\n            stack_obj.refresh(RefreshMode::Redraw);\n            return true;\n        } else {\n            stack_obj.refresh(RefreshMode::Redraw);\n            return true;\n        }\n    }\n}\n";
    let report = lift(source, false);
    let lifted = &report.source;
    assert!(lifted.contains(", keep_layout)]"), "{lifted}");
    assert!(!lifted.contains("raw {"), "{lifted}");
    let tree = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(tree.style, TreeStyle::Idiomatic, "{lifted}");
    assert!(matches!(tree.check, TreeCheck::Identical), "{tree:?}");
    assert_eq!(compile_bytes(lifted), compile_bytes(source));
}
