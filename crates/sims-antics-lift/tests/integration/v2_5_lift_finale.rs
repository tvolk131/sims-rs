//! `lift --v2` (v2.5 Step 2B): a raw block refused alone because it is the last that keeps
//! its tree's layout is written native with `#[bhav(.., keep_layout)]`. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::compile_bytes;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

fn lift(source: &str, behavioral: bool) -> DecompileV2Report {
    lift_with(source, behavioral, DecompileV2Options::default())
}

fn lift_with(source: &str, behavioral: bool, options: DecompileV2Options) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral,
        ..options
    };
    let iff = Iff::parse(compile_bytes(source)).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report
}

#[test]
fn the_last_layout_anchor_is_written_native_with_keep_layout() {
    // Without a pin the optimizer merges the arms' equal tails; the raw block keeps the
    // layout, so the original keeps both. Spelled native alone, the block would let the
    // optimizer in; with `keep_layout` the tree keeps its layout. A label that holds the
    // word is not a pin.
    for label in ["", ", label = \"Holds keep_layout\""] {
        let source = format!(
            "use std::engine::RefreshMode;\n\nstruct V25LiftFinaleAnchor {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V25LiftFinaleAnchor {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V25LiftFinaleAnchor {{\n    const NAME: &str = \"V2.5 Lift Finale Anchor\";\n    const GUID: u32 = 0x7E00_01D1;\n}}\n\nimpl V25LiftFinaleAnchor {{\n    #[bhav(id = 4200{label}, dead_false = error)] fn t(&mut self, sim: &mut Sim) -> bool {{\n        if self.n == 0 {{\n            self.m = 2;\n            raw {{ scope(27, 0) := 1; }}\n            stack_obj.refresh(RefreshMode::Redraw);\n            return true;\n        }} else {{\n            stack_obj.refresh(RefreshMode::Redraw);\n            return true;\n        }}\n    }}\n}}\n"
        );
        // Strict only: a behavioral proof does not need the original's nodes, so that lift
        // writes the tree native (tails merged) with no anchor to pin.
        let report = lift(&source, false);
        let lifted = &report.source;
        assert!(lifted.contains(", keep_layout)]"), "{lifted}");
        assert!(!lifted.contains("raw {"), "{lifted}");
        let t = report.trees.iter().find(|t| t.id == 4200).expect("tree");
        assert_eq!(t.raw_statements, 0, "{lifted}");
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "{t:?}\n{lifted}"
        );
        // The pin is what keeps the layout: without it the arms' tails merge.
        assert_ne!(
            compile_bytes(lifted),
            compile_bytes(&lifted.replace(", keep_layout", "")),
            "{lifted}"
        );
        let behavioral = lift(&source, true);
        assert!(
            !behavioral.source.contains("raw {"),
            "{}",
            behavioral.source
        );
    }
}

#[test]
fn a_catalog_arity_wider_than_a_byte_is_declared_unknown() {
    // `#[frame(args = N)]` takes a byte. No install gives a wider arity, but a caller's
    // catalog may; the declaration is then `unknown`, which proves no more.
    let source = "extern \"Finale Probe Lib\" mod probe {\n    #[id(8205)] fn wide() -> Result;\n}\n\nstruct V25LiftFinaleWideArity {\n    n: i16,\n}\n\nimpl Default for V25LiftFinaleWideArity {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V25LiftFinaleWideArity {\n    const NAME: &str = \"V2.5 Lift Finale Wide Arity\";\n    const GUID: u32 = 0x7E00_01D2;\n    const SEMI_GLOBAL: &str = \"Finale Probe Lib\";\n}\n\nimpl V25LiftFinaleWideArity {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        probe::wide()?;\n        self.n = 1;\n    }\n}\n";
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            library_arities: [(8205, 300)].into(),
            ..DecompileV2Options::default()
        };
        let report = lift_with(source, behavioral, options);
        let lifted = &report.source;
        assert!(
            lifted.contains("#[id(8205)] #[frame(args = unknown)] fn "),
            "{lifted}"
        );
        let t = report.trees.iter().find(|t| t.id == 4200).expect("tree");
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "{t:?}\n{lifted}"
        );
    }
}
