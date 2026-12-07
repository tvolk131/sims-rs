//! `lift --v2` (v2.8 Step 2 finale): the lift writes #541's spellings. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::{compile_iff, lift_report};
use sims_antics::compile_v2_source;
use sims_antics::v2::{PackResolverConfig, lift_syntax_scope};
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, TreeStyle, decompile_iff_to_v2_report,
};

fn check(report: &DecompileV2Report, id: u16) -> &TreeCheck {
    let t = report
        .trees
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no tree {id}: {:?}", report.trees));
    assert_eq!(t.style, TreeStyle::Idiomatic, "{}", report.source);
    &t.check
}

/// Lifts `source` in both modes; strict mode must rebuild tree `id` byte for byte.
fn both(source: &str, id: u16) -> [DecompileV2Report; 2] {
    let iff = compile_iff(source);
    let strict = lift_report(&iff, false);
    assert!(
        matches!(check(&strict, id), TreeCheck::Identical),
        "{}",
        strict.source
    );
    let behavioral = lift_report(&iff, true);
    assert!(
        matches!(
            check(&behavioral, id),
            TreeCheck::Identical | TreeCheck::Equivalent
        ),
        "{}",
        behavioral.source
    );
    [strict, behavioral]
}

/// The text of the function named `name` in `source`, up to its closing brace.
fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no fn {name}\n{source}"));
    let rest = &source[start..];
    &rest[..rest.find("\n    }\n").map_or(rest.len(), |e| e + 6)]
}

/// A temps call of a tree with parameters (one some other call passes literals to) is
/// `f(temps)`: the native `call ID(temps)`, byte for byte, in every call position.
#[test]
fn a_temps_call_passes_the_temps_through() {
    let source = r#"struct V28FinaleTemps {
    n: i16,
}

impl Default for V28FinaleTemps {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28FinaleTemps {
    const NAME: &str = "V2.8 Finale Temps";
    const GUID: u32 = 0x7E00_0420;
}

impl V28FinaleTemps {
    #[bhav(id = 4300)] fn add(&mut self, a: i16, b: i16) -> bool {
        self.n = a + b;
        return true;
    }

    #[bhav(id = 4301)] fn caller(&mut self) {
        temp[0] = 3;
        temp[1] = 4;
        self.add(temps)?;
        if self.add(temps) {
            self.n += 1;
        }
        self.add(1, 2)?;
    }
}
"#;
    for report in both(source, 4301) {
        let caller = function(&report.source, "caller");
        // v3.1 Wave 4A: the stores right before the first call are its `temps(..)`.
        assert_eq!(caller.matches("add(temps").count(), 2, "{caller}");
        assert!(caller.contains("self.add(temps(3, 4))?;"), "{caller}");
        assert!(!caller.contains("call 4300"), "{caller}");
        assert!(!caller.contains("add(temp[0]"), "{caller}");
    }
}

/// A Sim tree names the Sim first: `f(sim, temps)`.
#[test]
fn a_sim_tree_passes_the_sim_and_the_temps() {
    let source = r#"struct V28FinaleSimTemps {
    n: i16,
}

impl Default for V28FinaleSimTemps {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28FinaleSimTemps {
    const NAME: &str = "V2.8 Finale Sim Temps";
    const GUID: u32 = 0x7E00_0421;
}

impl V28FinaleSimTemps {
    #[bhav(id = 4300)] fn helper(&mut self, sim: &mut Sim, a: i16) -> bool {
        sim.person[40] = a;
        return true;
    }

    #[bhav(id = 4301)] fn caller(&mut self, sim: &mut Sim) {
        sim.person[41] = 2;
        self.helper(sim, temps)?;
        self.helper(sim, 5)?;
    }
}
"#;
    for report in both(source, 4301) {
        let caller = function(&report.source, "caller");
        // A behavioral lift drops the `?` of a helper that never returns `false`.
        assert!(caller.contains("helper(sim, temps)"), "{caller}");
    }
}

/// A callee whose frame reads past the 8 temps cannot take them through (v2 refuses it). Its
/// frame is too wide for a literal call too, so the lift never declares it with parameters:
/// its temps call is the plain `wide()`, never `wide(temps)`.
#[test]
fn a_wide_callee_never_takes_the_temps_by_name() {
    let source = r#"struct V28FinaleWide {
    n: i16,
}

impl Default for V28FinaleWide {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28FinaleWide {
    const NAME: &str = "V2.8 Finale Wide";
    const GUID: u32 = 0x7E00_0422;
}

impl V28FinaleWide {
    #[bhav(id = 4300, args = 9)] fn wide(&mut self, a: i16) -> bool {
        self.n = a;
        return true;
    }

    #[bhav(id = 4302)] fn literal(&mut self) {
        self.wide(5)?;
    }

    #[bhav(id = 4301)] fn caller(&mut self) {
        temp[0] = 1;
        raw { if !call 4300(temps) { return error; } }
        self.n += 1;
    }
}
"#;
    for report in both(source, 4301) {
        assert!(
            report.source.contains("fn wide(&mut self)"),
            "{}",
            report.source
        );
        let caller = function(&report.source, "caller");
        assert!(caller.contains("self.wide()?;"), "{caller}");
        assert!(!caller.contains("wide(temps)"), "{caller}");
    }
}

const LIFECYCLE: &str = r#"#[derive(Default)]
struct V28FinaleInit {
    n: i16,
}

impl Object for V28FinaleInit {
    const NAME: &str = "V2.8 Finale Init";
    const GUID: u32 = 0x7E00_0423;

    #[bhav(id = 4103, args = 0, locals = 0, format = 0x8002, revision = 0KIND)]
    fn init(&mut self) { self.n = 1; }
}

impl V28FinaleInit {
    #[bhav(id = 4300)] fn again(&mut self) {
        raw { if !call 4103(temps) { return error; } }
        self.n += 2;
    }
}"#;

/// A temps call of the object's own `init` block is `init()`.
#[test]
fn a_call_of_the_init_block_is_init() {
    let source = LIFECYCLE.replace("KIND", "");
    for report in both(&source, 4300) {
        let again = function(&report.source, "again");
        assert!(again.contains("init()"), "{again}");
        assert!(!again.contains("call 4103"), "{again}");
    }
}

/// A kind-4 block is entered at the node `temp[0]` names, so v2 refuses `init()` for it.
#[test]
fn a_kind_4_init_block_keeps_its_call() {
    // Its raw call of a block entered at a numbered node may change every context.
    let source = LIFECYCLE.replace("KIND", ", kind = 4").replace(
        "fn again(&mut self) {",
        "fn again(&mut self, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {",
    );
    let iff = compile_iff(&source);
    for behavioral in [false, true] {
        let report = lift_report(&iff, behavioral);
        assert!(
            !function(&report.source, "again").contains("init()"),
            "{}",
            report.source
        );
    }
}

/// A tree labelled `init` is named apart from the block (`init_4301`), so the block's call is
/// still `init()`.
#[test]
fn a_tree_labelled_init_leaves_the_block_its_name() {
    let source = LIFECYCLE.replace("KIND", "").replace(
        "#[bhav(id = 4300)] fn again(&mut self) {",
        "#[bhav(id = 4301, label = \"init\")] fn other(&mut self) { self.n = 4; }\n    #[bhav(id = 4300)] fn again(&mut self) {",
    );
    for report in both(&source, 4300) {
        assert!(report.source.contains("fn init_4301("), "{}", report.source);
        assert!(
            function(&report.source, "again").contains("self.init()"),
            "{}",
            report.source
        );
    }
}

/// `self.init()` is an object-tree call: a Sim tree keeps its temps call of the block numbered.
#[test]
fn a_sim_tree_keeps_its_init_call() {
    let source = LIFECYCLE.replace("KIND", "").replace(
        "#[bhav(id = 4300)] fn again(&mut self) {\n        raw {",
        "#[bhav(id = 4300)] fn again(&mut self, sim: &mut Sim) {\n        sim.person[40] = 1;\n        raw {",
    );
    assert!(source.contains("again(&mut self, sim: &mut Sim)"));
    let iff = compile_iff(&source);
    for behavioral in [false, true] {
        let report = lift_report(&iff, behavioral);
        let again = function(&report.source, "again");
        assert!(again.contains("sim: &mut Sim)"), "{again}");
        assert!(!again.contains("self.init()"), "{again}");
    }
}

/// The stack object's type attributes (scope 37), through `stack_obj` and a loop cursor.
#[test]
fn stack_object_type_attributes() {
    let source = r#"struct V28FinaleCells {
    n: i16,
}

impl Default for V28FinaleCells {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28FinaleCells {
    const NAME: &str = "V2.8 Finale Cells";
    const GUID: u32 = 0x7E00_0424;
}

impl V28FinaleCells {
    #[bhav(id = 4300)] fn cells(&mut self) {
        stack_obj.type_attr[2] += 3;
        if stack_obj.type_attr[7] == 1 {
            self.n = 1;
        }
        stack_obj.type_attr[4] = self.n;
    }

    #[bhav(id = 4301)] fn scan(&mut self, lot: &Lot) {
        for o in lot.objects() {
            if o.type_attr[1] == 2 {
                self.n += 1;
            }
        }
    }
}
"#;
    for report in both(source, 4300) {
        let cells = function(&report.source, "cells");
        for text in [
            "stack_obj.type_attr[2] += 3;",
            "stack_obj.type_attr[7] == 1",
            "stack_obj.type_attr[4] = self.attr_0;",
        ] {
            assert!(crate::common::spells(cells, text), "{text}\n{cells}");
        }
        assert!(!cells.contains("scope("), "{cells}");
        let scan = function(&report.source, "scan");
        assert!(scan.contains(".type_attr[1] == 2"), "{scan}");
        assert!(!scan.contains("scope("), "{scan}");
    }
}

/// v2 refuses `&mut stack_obj.type_attr[N]`, so `inc_lt` on one stays raw.
#[test]
fn a_type_attribute_is_never_borrowed() {
    let source = r#"struct V28FinaleBorrow {
    n: i16,
}

impl Default for V28FinaleBorrow {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28FinaleBorrow {
    const NAME: &str = "V2.8 Finale Borrow";
    const GUID: u32 = 0x7E00_0425;
}

impl V28FinaleBorrow {
    #[bhav(id = 4300)] fn bump(&mut self) {
        raw { if scope(37, 1) inc_lt 5 { my.attr[0] := 1; } }
    }
}
"#;
    let iff = compile_iff(source);
    for behavioral in [false, true] {
        let report = lift_report(&iff, behavioral);
        assert!(
            !report.source.contains("&mut stack_obj.type_attr"),
            "{}",
            report.source
        );
    }
}

/// A type attribute is a word, not a handle: `test_object_type` on one stays raw (v2's
/// `.is_type` needs an object handle).
#[test]
fn a_type_attribute_is_never_an_is_type_receiver() {
    let source = r#"struct V28FinaleIsType {
    n: i16,
}

impl Default for V28FinaleIsType {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for V28FinaleIsType {
    const NAME: &str = "V2.8 Finale Is Type";
    const GUID: u32 = 0x7E00_0427;
}

impl V28FinaleIsType {
    #[bhav(id = 4300)] fn probe(&mut self) {
        stack_obj.type_attr[1] = 2;
        raw { if test_object_type(0x7E00_0499, scope(37, 0)) { my.attr[0] := 1; } }
    }
}
"#;
    let iff = compile_iff(source);
    for behavioral in [false, true] {
        // Unchecked, so the spelling itself must compile: no rebuild check falls back.
        let options = DecompileV2Options {
            behavioral,
            validate: false,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        // No polish runs unchecked, so the tree keeps its ID suffix.
        let probe = function(&report.source, "probe_4300");
        assert!(!probe.contains(".is_type("), "{probe}");
        assert!(probe.contains("stack_obj.type_attr[1] = 2;"), "{probe}");
        // The unchecked lift writes its object in the retired `object` spelling.
        let _legacy = lift_syntax_scope();
        compile_v2_source(
            "unchecked.antics",
            &report.source,
            &PackResolverConfig::default(),
        )
        .unwrap_or_else(|e| panic!("{e}\n{}", report.source));
    }
    both(source, 4300);
}

/// `create_object` modes by name, slots 10 to 14 included; mode 2 keeps its number.
#[test]
fn create_object_modes_by_name() {
    let source = r#"#[derive(Default)]
struct V28FinaleCreate {}

impl Object for V28FinaleCreate {
    const NAME: &str = "V2.8 Finale Create";
    const GUID: u32 = 0x7E00_0426;
}

impl V28FinaleCreate {
    #[bhav(id = 4300)] fn make(&mut self, lot: &mut Lot) {
        CreateObject::new(0x7E00_0499).at(stack_slot_2).spawn_into_stack();
        CreateObject::new(0x7E00_0499).at(my_slot_3).spawn_into_stack();
        CreateObject::new(0x7E00_0499).spawn_into_stack();
        CreateObject::new(0x7E00_0499).at(2).spawn_into_stack();
    }
}
"#;
    for report in both(source, 4300) {
        let make = function(&report.source, "make");
        for expected in [
            ".at(stack_slot_2).spawn_into_stack()",
            ".at(my_slot_3).spawn_into_stack()",
            "CreateObject::new(GUID_7E000499).spawn_into_stack()",
            ".at(2).spawn_into_stack()",
        ] {
            assert!(make.contains(expected), "{expected}\n{make}");
        }
    }
}
