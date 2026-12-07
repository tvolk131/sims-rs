//! `lift --v2` (v2.4 Step 3) writes the `dead_false = error` pin a strict tree needs to
//! build the original's nodes, and an object's semi-global link: `semi_global: "Name";`
//! with its semi-global trees declared in `extern "Name" mod semi_globals`. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::compile_bytes;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, TreeStyle, decompile_iff_to_v2_report,
};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

fn lift(source: &str, behavioral: bool) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral,
        // The semi-global tree the link test calls, as an install's catalog gives it.
        library_arities: [(8201, 1), (8202, 6), (8204, 2)].into(),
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

/// The object's `GLOB` chunk payload.
fn glob(iff_bytes: Vec<u8>) -> Option<Vec<u8>> {
    let iff = Iff::parse(iff_bytes).expect("iff");
    iff.chunks
        .iter()
        .find(|ch| &ch.tag == b"GLOB")
        .map(|ch| iff.bytes[ch.payload.clone()].to_vec())
}

#[test]
fn a_strict_lift_pins_dead_false_error() {
    // Stores cannot fail: the original writes their false branches `error`, and numbers its
    // nodes in another order. A division by `temp[1]` faults at its own node, so only the
    // original's node numbers prove the tree.
    let source = "struct V24LiftFinaleDeadFalse {\n    n: i16,\n}\n\nimpl Default for V24LiftFinaleDeadFalse {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V24LiftFinaleDeadFalse {\n    const NAME: &str = \"V2.4 Lift Finale Dead False\";\n    const GUID: u32 = 0x7E00_01AB;\n}\n\nimpl V24LiftFinaleDeadFalse {\n    #[bhav(id = 4200, dead_false = error, node_order = [0, 2, 1, 3, 4, 5, 6, 8, 7])] fn t(&mut self, sim: &mut Sim) {\n        self.n = 3;\n        if self.n > temp[0] {\n            self.n -= 1;\n        }\n        temp[2] = self.n / temp[1];\n        temp[3] = temp[2] / temp[0];\n    }\n}\n";
    let report = lift(source, false);
    assert!(
        report
            .source
            .contains("dead_false = error, node_order = [0, 2, 1, 3, 4, 5, 6, 8, 7]"),
        "{}",
        report.source
    );
    let t = report.trees.iter().find(|t| t.id == 4200).expect("tree");
    assert_eq!(t.style, TreeStyle::Idiomatic, "{}", report.source);
    assert_eq!(t.raw_statements, 0, "{}", report.source);
    assert!(
        matches!(t.check, TreeCheck::Identical),
        "{t:?}\n{}",
        report.source
    );
    // The lifted text builds the original's bytes.
    assert_eq!(compile_bytes(&report.source), compile_bytes(source));
}

#[test]
fn a_semi_global_link_and_its_calls_are_lifted() {
    let source = "extern \"Finale Probe Lib\" mod probe {\n    #[id(8201)] fn narrow(a: i16) -> Result;\n}\n\nstruct V24LiftFinaleLink {\n    n: i16,\n}\n\nimpl Default for V24LiftFinaleLink {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V24LiftFinaleLink {\n    const NAME: &str = \"V2.4 Lift Finale Link\";\n    const GUID: u32 = 0x7E00_01AC;\n    const SEMI_GLOBAL: &str = \"Finale Probe Lib\";\n}\n\nimpl V24LiftFinaleLink {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        probe::narrow(1)?;\n        self.n = 1;\n    }\n}\n";
    for behavioral in [false, true] {
        let report = lift(source, behavioral);
        let lifted = &report.source;
        assert!(
            lifted.contains("    const SEMI_GLOBAL: &str = \"Finale Probe Lib\";\n"),
            "{lifted}"
        );
        assert!(
            lifted.contains("extern \"Finale Probe Lib\" mod semi_globals {"),
            "{lifted}"
        );
        assert!(!lifted.contains("extern mod semi_globals"), "{lifted}");
        // The call itself is kept, with its argument, and the tree proven.
        assert!(
            lifted.contains("semi_globals::semi_global_8201(1)?;\n"),
            "{lifted}"
        );
        let t = report.trees.iter().find(|t| t.id == 4200).expect("tree");
        assert_eq!(t.raw_statements, 0, "{lifted}");
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "{t:?}\n{lifted}"
        );
        assert_eq!(
            glob(compile_bytes(lifted)).as_deref(),
            Some(&b"Finale Probe Lib\0"[..])
        );
    }
}

#[test]
fn semi_global_trees_of_unknown_width_declare_it_in_the_library_block() {
    // A library block is trusted to declare a tree's whole frame, so a call to one of its
    // trees with four or fewer words is taken as narrow. A tree the lift only sees called
    // through the temps (no literal arguments) is declared with no parameters, and with its
    // width when it is not known to be narrow: `#[frame(args = 6)]` for 8202 (six catalog
    // arguments), `#[frame(args = unknown)]` for 8203 (not in the catalog). 8204 (catalog
    // arity 2) needs none. (v2.4 put 8202 and 8203 in an untagged `semi_globals_wide`
    // block; #503's extern frame widths let them join the library block.)
    let source = "extern \"Finale Probe Lib\" mod probe {\n    #[id(8202)] fn wide() -> Result;\n    #[id(8203)] fn unknown() -> Result;\n    #[id(8204)] fn pair() -> Result;\n}\n\nstruct V24LiftFinaleWide {\n    n: i16,\n}\n\nimpl Default for V24LiftFinaleWide {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V24LiftFinaleWide {\n    const NAME: &str = \"V2.4 Lift Finale Wide\";\n    const GUID: u32 = 0x7E00_01AE;\n    const SEMI_GLOBAL: &str = \"Finale Probe Lib\";\n}\n\nimpl V24LiftFinaleWide {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        probe::wide()?;\n        probe::unknown()?;\n        probe::pair()?;\n        self.n = 1;\n    }\n}\n";
    for behavioral in [false, true] {
        let report = lift(source, behavioral);
        let lifted = &report.source;
        let block = |head: &str| {
            let at = lifted
                .find(head)
                .unwrap_or_else(|| panic!("{head}\n{lifted}"));
            lifted[at..at + lifted[at..].find("\n}").expect("block end")].to_owned()
        };
        let library = block("extern \"Finale Probe Lib\" mod semi_globals {");
        for decl in [
            "#[id(8202)] #[frame(args = 6)] fn ",
            "#[id(8203)] #[frame(args = unknown)] fn ",
            "#[id(8204)] fn ",
        ] {
            assert!(library.contains(decl), "{decl}\n{lifted}");
        }
        assert!(!lifted.contains("semi_globals_wide"), "{lifted}");
        let t = report.trees.iter().find(|t| t.id == 4200).expect("tree");
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "{t:?}\n{lifted}"
        );
    }
}

#[test]
fn an_object_without_a_link_gets_none() {
    let source = "struct V24LiftFinaleNoLink {\n    n: i16,\n}\n\nimpl Default for V24LiftFinaleNoLink {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V24LiftFinaleNoLink {\n    const NAME: &str = \"V2.4 Lift Finale No Link\";\n    const GUID: u32 = 0x7E00_01AD;\n}\n\nimpl V24LiftFinaleNoLink {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        self.n = 1;\n    }\n}\n";
    let report = lift(source, false);
    assert!(
        !report.source.contains("const SEMI_GLOBAL:"),
        "{}",
        report.source
    );
    assert_eq!(glob(compile_bytes(&report.source)), None);
}
