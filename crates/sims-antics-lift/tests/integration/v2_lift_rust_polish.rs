//! `lift --v2` in plainer Rust: `else if` for an `else` holding one `if` chain, trees called by
//! their own short name (the `_{id}` suffix only on a clash), `Motive::` indices, `Table::entry`
//! constants, braced `use` lines, `!call()` without parentheses, and, in behavioral mode only,
//! `!(a op b)` written as the flipped comparison where the tree stays proven. Each is lifted in
//! strict and in behavioral mode. Every object is synthetic (GUIDs in the clean-room 0x7E00_xxxx
//! range).

use crate::v2_helpers::{compile_iff, has, lacks};
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics_lint::lint_v2_source;

fn report(source: &str, behavioral: bool) -> DecompileV2Report {
    report_allowing(source, behavioral, &[])
}

/// [`report`], with lint findings of the `allowed` rules accepted.
fn report_allowing(source: &str, behavioral: bool, allowed: &[&str]) -> DecompileV2Report {
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&compile_iff(source), &options).expect("lift");
    assert!(report.compiled);
    compile_iff(&report.source);
    let lints: Vec<_> = lint_v2_source(&report.source, "lifted.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| !allowed.contains(&d.rule))
        .collect();
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report
}

/// Lifts `source`'s object: every tree proven, the text compiles again and lints clean.
fn lift(source: &str, behavioral: bool) -> String {
    let report = report(source, behavioral);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    report.source
}

fn lift_both(source: &str) -> [String; 2] {
    [lift(source, false), lift(source, true)]
}

#[test]
fn an_else_holding_only_an_if_is_else_if() {
    let source = r#"#[derive(Default)]
struct FablePolishGate {}

impl Object for FablePolishGate {
    const NAME: &str = "Fable Polish Gate";
    const GUID: u32 = 0x7E00_0170;
}

impl FablePolishGate {
    #[bhav(id = 4300)]
    fn gate(&mut self) {
        if temp[0] == 1 {
            temp[1] = 1;
        } else {
            if temp[2] > 3 {
                temp[1] = 2;
            }
        }
        temp[3] = 4;
        if temp[0] == 5 {
            temp[1] = 5;
        } else {
            if temp[2] < 6 {
                temp[1] = 6;
            }
            temp[3] = 7;
        }
    }
}
"#;
    for lifted in lift_both(source) {
        // Indentation aside: a behavioral lift keeps the temps in `unsafe { }`.
        let flat: String = lifted.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        has(
            &flat,
            &["} else if temp[2] > 3 {", "} else {\nif temp[2] < 6 {"],
        );
        lacks(&flat, &["} else {\nif temp[2] > 3 {"]);
    }
}

#[test]
fn trees_are_called_by_their_own_name_and_keep_the_id_on_a_clash() {
    let source = r#"#[derive(Default)]
struct FablePolishNames {}

impl Object for FablePolishNames {
    const NAME: &str = "Fable Polish Names";
    const GUID: u32 = 0x7E00_0171;
}

impl FablePolishNames {
    const CHIME: Sound = Sound::fwav(0, "fable_chime");

    #[bhav(id = 4300, label = "Have A Meal")]
    fn first(&mut self) {
        if self.check_for_food() {
            temp[0] = 1;
        }
        self.open_a();
        self.open_b();
        self.sleep_tree();
        self.chime_tree();
    }

    #[bhav(id = 4301, label = "Check For Food")]
    fn check_for_food(&mut self) -> bool {
        return temp[1] == 2;
    }

    #[bhav(id = 4302, label = "Open")]
    fn open_a(&mut self) {
        temp[2] = 1;
    }

    #[bhav(id = 4303, label = "Open")]
    fn open_b(&mut self) {
        temp[2] = 2;
    }

    #[bhav(id = 4304, label = "Sleep")]
    fn sleep_tree(&mut self) {
        temp[3] = 1;
    }

    #[bhav(id = 4305, label = "Fable Chime")]
    fn chime_tree(&mut self) {
        play_sound(CHIME, stack_obj);
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "fn have_a_meal(&self) {",
                "if self.check_for_food() {",
                "fn check_for_food(&self) -> bool {",
                // Two trees share the label: both keep their IDs.
                "fn open_4302(&self) {",
                "fn open_4303(&self) {",
                "        self.open_4302();",
                // A builtin's name keeps its ID; the sound's const is SCREAMING_CASE, so the
                // tree takes the plain name.
                "fn sleep_4304(&self) {",
                "fn fable_chime(&self) {",
                "stack_obj.play_sound(FABLE_CHIME);",
            ],
        );
        lacks(&lifted, &["have_a_meal_4300", "check_for_food_4301"]);
    }
}

#[test]
fn motives_constants_and_imports_take_their_paths() {
    let source = r#"use std::flags::Expansions;
use std::flags::ObjectFlags;

#[derive(Default)]
struct FablePolishPaths {}

impl Object for FablePolishPaths {
    const NAME: &str = "Fable Polish Paths";
    const GUID: u32 = 0x7E00_0172;
}

impl FablePolishPaths {
    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const E0: i16 = 5;
        const E1: i16 = 10;
    }

    #[bhav(id = 4300)]
    fn feed(&mut self, sim: &mut Sim, world: &World) {
        sim.motive[Motive::Hunger] = Tuning::E1;
        sim.motive[2] = 1;
        stack_obj.motive[Motive::Comfort] = 3;
        if inc_lt(&mut sim.motive[Motive::Fun], Tuning::E0) {
            temp[0] = 1;
        }
        raw {
            temp[1] := Tuning.E0;
        }
        if stack_obj.flags.has_bit(ObjectFlags::InUse) {
            temp[2] = 1;
        }
        if world.expansions.has_bit(Expansions::Magic) {
            temp[3] = 1;
        }
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                // v2.2 writes a named motive as a field.
                "sim.motive.hunger = Tuning::E1;",
                "sim.motive[2] = 1;",
                "stack_obj.motive.comfort = 3;",
                "inc_lt(&mut sim.motive.fun, Tuning::E0)",
            ],
        );
        lacks(&lifted, &["sim.motive[7]", "Tuning.E1", "use std::flags"]);
    }
}

#[test]
fn a_negated_call_drops_its_parentheses() {
    let source = r#"#[derive(Default)]
struct FablePolishCount {}

impl Object for FablePolishCount {
    const NAME: &str = "Fable Polish Count";
    const GUID: u32 = 0x7E00_0173;
}

impl FablePolishCount {
    #[bhav(id = 4300)]
    fn count(&mut self) {
        temp[0] = 0;
        while !inc_lt(&mut temp[0], 6) {
            temp[1] = 1;
        }
    }
}
"#;
    for lifted in lift_both(source) {
        lacks(&lifted, &["!(inc_lt("]);
        has(&lifted, &["!inc_lt(&mut temp[0], 6)"]);
    }
}

/// A tree the lift renumbers (its nodes are out of order), so it is proven equivalent rather
/// than identical; behavioral mode writes its negated test flipped.
const RENUMBERED: &str = r#"#[derive(Default)]
struct FablePolishFlip {}

impl Object for FablePolishFlip {
    const NAME: &str = "Fable Polish Flip";
    const GUID: u32 = 0x7E00_0174;
}

impl FablePolishFlip {
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self) {
        raw {
            @n0:
            expr(temp[0] > 1) -> true: @n1, false: @n2;
            @n1:
            expr(temp[2] := 3) -> true: true, false: error;
            @n2:
            expr(temp[1] := 2) -> true: @n1, false: error;
        }
    }
}
"#;

#[test]
fn behavioral_mode_flips_a_negation_only_where_the_tree_stays_proven() {
    // Strict mode keeps the node: the lint's own finding stands there.
    let strict = report_allowing(RENUMBERED, false, &["negated_comparison"]);
    has(&strict.source, &["if !(temp[0] > 1) {"]);
    let behavioral = report(RENUMBERED, true);
    let check = |r: &DecompileV2Report| {
        r.trees
            .iter()
            .find(|t| t.id == 4300)
            .map(|t| t.check.clone())
    };
    assert!(
        matches!(check(&behavioral), Some(TreeCheck::Equivalent)),
        "{:?}\n{}",
        behavioral.trees,
        behavioral.source
    );
    has(&behavioral.source, &["if temp[0] <= 1 {"]);
    lacks(&behavioral.source, &["!(temp[0] > 1)"]);
}
