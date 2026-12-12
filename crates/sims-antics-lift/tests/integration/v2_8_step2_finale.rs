//! `lift --v2` (v2.8 Step 2 finale): the lift writes #541's spellings. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::common::assert_contains_all;
use crate::common::{wrap_object, wrap_probe};
use crate::v2_helpers::lacks;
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
/// `call_with_temps!(f())`: the native `call ID(temps)`, byte for byte, in every call
/// position.
#[test]
fn a_temps_call_passes_the_temps_through() {
    let source = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4300)] fn add(&mut self, a: i16, b: i16) -> bool {
        self.n = a + b;
        return true;
    }

    #[bhav(id = 4301)] fn caller(&mut self) {
        temp[0] = 3;
        temp[1] = 4;
        unsafe { call_with_temps!(self.add())?; }
        if unsafe { call_with_temps!(self.add()) } {
            self.n += 1;
        }
        self.add(1, 2)?;
    }
"#,
    );
    for report in both(source, 4301) {
        let caller = function(&report.source, "caller");
        // v3.2 Wave 6G-2: a call staging literals is no literal call (that one passes no
        // temps), so it passes them through: `call_with_temps!(..)`. v3.4 Wave 10D-2: the
        // staged words are named in it, in place of the stores; the call staging nothing
        // stays bare.
        assert_eq!(
            caller.matches("call_with_temps!(self.add(3, 4))?;").count(),
            1,
            "{caller}"
        );
        assert_eq!(
            caller.matches("call_with_temps!(self.add())").count(),
            1,
            "{caller}"
        );
        lacks(
            caller,
            &["call 4300", "add(temp[0]", "(temps", "temp[0] = 3;"],
        );
    }
}

/// A Sim tree names the Sim first: `call_with_temps!(f(sim))`.
#[test]
fn a_sim_tree_passes_the_sim_and_the_temps() {
    let source = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4300)] fn helper(&mut self, sim: &mut Sim, a: i16) -> bool {
        sim.person[40] = a;
        return true;
    }

    #[bhav(id = 4301)] fn caller(&mut self, sim: &mut Sim) {
        sim.person[41] = 2;
        unsafe { call_with_temps!(self.helper(sim))?; }
        self.helper(sim, 5)?;
    }
"#,
    );
    for report in both(source, 4301) {
        let caller = function(&report.source, "caller");
        // A behavioral lift drops the `?` of a helper that never returns `false`.
        assert!(
            caller.contains("call_with_temps!(self.helper(sim))"),
            "{caller}"
        );
        assert!(!caller.contains("temps)"), "{caller}");
    }
}

/// A callee whose frame reads past the 8 temps cannot take them through (v2 refuses it). Its
/// frame is too wide for a literal call too, so the lift never declares it with parameters:
/// its temps call is the plain `wide()`, never `wide(temps)`.
#[test]
fn a_wide_callee_never_takes_the_temps_by_name() {
    let source = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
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
"#,
    );
    for report in both(source, 4301) {
        assert_contains_all(&report.source, &["fn wide(&mut self)"]);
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

/// `self.init()` is an object-tree call: a strict Sim tree keeps its temps call of the block
/// numbered. A behavioral lift writes a tree that runs the init tree as the object (v3.3
/// Wave 6H), so its call is `self.init()`.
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
        assert_eq!(again.contains("sim: &mut Sim)"), !behavioral, "{again}");
        assert_eq!(again.contains("self.init()"), behavioral, "{again}");
        assert_eq!(again.contains("raw {"), !behavioral, "{again}");
    }
}

/// The stack object's type attributes (scope 37), through `stack_obj` and a loop cursor.
#[test]
fn stack_object_type_attributes() {
    let source = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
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
"#,
    );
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
    let source = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4300)] fn bump(&mut self) {
        raw { if scope(37, 1) inc_lt 5 { my.attr[0] := 1; } }
    }
"#,
    );
    let iff = compile_iff(source);
    for behavioral in [false, true] {
        let report = lift_report(&iff, behavioral);
        lacks(&report.source, &["&mut stack_obj.type_attr"]);
    }
}

/// A type attribute is a word, not a handle: `test_object_type` on one stays raw (v2's
/// `.is_type` needs an object handle).
#[test]
fn a_type_attribute_is_never_an_is_type_receiver() {
    let source = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4300)] fn probe(&mut self) {
        stack_obj.type_attr[1] = 2;
        raw { if test_object_type(0x7E00_0499, scope(37, 0)) { my.attr[0] := 1; } }
    }
"#,
    );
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
    let source = wrap_object(
        r#"
    #[bhav(id = 4300)] fn make(&mut self, lot: &mut Lot) {
        CreateObject::new(0x7E00_0499).at(stack_slot_2).spawn_into_stack();
        CreateObject::new(0x7E00_0499).at(my_slot_3).spawn_into_stack();
        CreateObject::new(0x7E00_0499).spawn_into_stack();
        CreateObject::new(0x7E00_0499).at(2).spawn_into_stack();
    }
"#,
    );
    for report in both(source, 4300) {
        let make = function(&report.source, "make");
        for expected in [
            ".at(stack_slot_2).spawn_into_stack()",
            ".at(my_slot_3).spawn_into_stack()",
            "CreateObject::new(GUID_7E000499).spawn_into_stack()",
            // The tree's last statement: its object nothing reads (v3.3 Wave 8A-2).
            "let _ = CreateObject::new(GUID_7E000499).at(2).spawn();",
        ] {
            assert!(make.contains(expected), "{expected}\n{make}");
        }
    }
}
