//! `lift --v2` (v2.2 polish) writes motives and skills by name (`sim.motive.hunger`,
//! `sim.skill.cooking`), typed flags by method (`.set(..)`, `.clear(..)`, `.contains(..)`),
//! and in behavioral mode locals without `#[slot(N)]` and arguments by name, wherever the
//! object builds the same bytes. Every object is synthetic (GUIDs in the clean-room
//! 0x7E00_xxxx range).

use crate::v2_helpers::{compile_bytes, has, lacks};
use sims_antics::v2::lift_syntax_scope;
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

/// Lifts `source`'s object: every tree proven, the text builds the same bytes as the
/// original and lints clean.
fn lift(source: &str, behavioral: bool) -> String {
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let original = compile_bytes(source);
    let iff = Iff::parse(original).expect("parse IFF");
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report.source
}

fn lift_both(source: &str) -> [String; 2] {
    [lift(source, false), lift(source, true)]
}

/// `lifted` with each `(new, old)` pair written back in the older spelling builds the same
/// bytes.
fn same_bytes_as(lifted: &str, older: &[(&str, &str)]) {
    let mut text = lifted.to_owned();
    for (new, old) in older {
        assert!(text.contains(new), "missing {new:?} in:\n{lifted}");
        text = text.replace(new, old);
    }
    assert_eq!(compile_bytes(&text), compile_bytes(lifted), "{text}");
}

#[test]
fn motives_and_skills_are_written_by_name() {
    let source = r#"#[derive(Default)]
struct FablePolishCells {}

impl Object for FablePolishCells {
    const NAME: &str = "Fable Polish Cells";
    const GUID: u32 = 0x7E00_0179;
}

impl FablePolishCells {
    #[bhav(id = 4300, label = "Read", locals = 0)]
    fn read(&mut self, sim: &mut Sim) {
        raw {
            temp[0] := my.motive[7];
            temp[1] := my.person[10];
            my.motive[5] += 2;
            temp[2] := my.motive[1];
            temp[3] := my.person[2];
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift(source, behavioral);
        has(
            &lifted,
            &[
                "temp[0] = sim.motive.hunger;",
                "temp[1] = sim.skill.cooking;",
                "sim.motive.energy += 2;",
                // An index no motive name covers stays a number.
                "temp[2] = sim.motive[1];",
                "temp[3] = sim.personality.nice;",
            ],
        );
        lacks(&lifted, &["Motive::", "person[10]"]);
        same_bytes_as(
            &lifted,
            &[
                ("sim.motive.hunger", "sim.motive[Motive::Hunger]"),
                ("sim.motive.energy", "sim.motive[Motive::Energy]"),
                ("sim.skill.cooking", "sim.person[10]"),
            ],
        );
    }
}

#[test]
fn typed_flags_are_written_by_method() {
    let source = r#"use std::flags::ObjectFlags;

#[derive(Default)]
struct FablePolishFlags {}

impl Object for FablePolishFlags {
    const NAME: &str = "Fable Polish Flags";
    const GUID: u32 = 0x7E00_017A;
}

impl FablePolishFlags {
    #[bhav(id = 4300, label = "Mark", locals = 0)]
    fn mark(&mut self) {
        self.flags.set(ObjectFlags::InTheWay);
        self.flags.clear(ObjectFlags::NotSolid);
        if self.flags.contains(ObjectFlags::InUse) {
            temp[0] = 1;
        }
        if !self.flags.contains(ObjectFlags::Passable) {
            temp[1] = 1;
        }
        temp[2].set_bit(3);
        if temp[3].has_bit(2) {
            temp[4] = 1;
        }
    }
}
"#;
    for behavioral in [false, true] {
        let lifted = lift(source, behavioral);
        has(
            &lifted,
            &[
                "self.flags.set(ObjectFlags::InTheWay);",
                "self.flags.clear(ObjectFlags::NotSolid);",
                "if self.flags.contains(ObjectFlags::InUse) {",
                "if !self.flags.contains(ObjectFlags::Passable) {",
                // A bit number on an untyped cell keeps `.set_bit` / `.has_bit`.
                "temp[2].set_bit(3);",
                "temp[3].has_bit(2)",
            ],
        );
        lacks(
            &lifted,
            &["set_bit(ObjectFlags", "clear_bit(", "has_bit(ObjectFlags"],
        );
        same_bytes_as(
            &lifted,
            &[
                (
                    "self.flags.set(ObjectFlags::InTheWay);",
                    "self.flags.set_bit(ObjectFlags::InTheWay);",
                ),
                (
                    "self.flags.clear(ObjectFlags::NotSolid);",
                    "self.flags.clear_bit(ObjectFlags::NotSolid);",
                ),
                (
                    "self.flags.contains(ObjectFlags::InUse)",
                    "self.flags.has_bit(ObjectFlags::InUse)",
                ),
                (
                    "!self.flags.contains(ObjectFlags::Passable)",
                    "!self.flags.has_bit(ObjectFlags::Passable)",
                ),
            ],
        );
    }
}

#[test]
fn behavioral_arguments_are_named_where_only_read() {
    let source = r#"#[derive(Default)]
struct FablePolishArgs {}

impl Object for FablePolishArgs {
    const NAME: &str = "Fable Polish Args";
    const GUID: u32 = 0x7E00_017B;
}

impl FablePolishArgs {
    #[bhav(id = 4300, label = "Pick", args = 2, locals = 0)]
    fn pick(&mut self) {
        raw {
            temp[0] := param[1];
            temp[1] := param[1];
            temp[1] += 2;
        }
    }

    #[bhav(id = 4301, label = "Bump", args = 1, locals = 0)]
    fn bump(&mut self) {
        raw {
            param[0] += 1;
            temp[0] := param[0];
        }
    }
}
"#;
    let strict = lift(source, false);
    has(
        &strict,
        &[
            // v2.22: a word outside `raw { }` is named, its number the name's; v2.36: the
            // named words are the tree's positional parameters (`_` for one it never names,
            // `mut` for one it writes).
            "fn pick(&self, _: i16, param_1: i16) {",
            "temp[0] = param_1;",
            "fn bump(&self, mut param_0: i16) {",
            "param_0 += 1;",
        ],
    );
    let behavioral = lift(source, true);
    has(
        &behavioral,
        &[
            "fn pick(&self, _p0: i16, p1: i16) {",
            "temp[0] = p1;",
            // An argument the tree writes keeps its number (v2.36: as a `mut` parameter).
            "fn bump(&self, mut param_0: i16) {",
            "param_0 += 1;",
            "temp[0] = param_0;",
        ],
    );
    lacks(&behavioral, &["param[1]", "param_1"]);
    // v2.34: the header leaves out the argument count its signature gives, so the
    // `#[param]` spelling names it.
    // The older spelling is the retired `#[param(N)] let`.
    let _legacy = lift_syntax_scope();
    same_bytes_as(
        &behavioral,
        &[(
            "#[bhav(id = 4300, label = \"Pick\")]\n    pub fn pick(&self, _p0: i16, p1: i16) {",
            "#[bhav(id = 4300, label = \"Pick\", args = 2)]\n    fn pick(&self) {\n#[param(1)] let p1: i16;",
        )],
    );
}

#[test]
fn behavioral_locals_lose_their_slot_where_the_bytes_stay() {
    let source = r#"#[derive(Default)]
struct FablePolishLocals {}

impl Object for FablePolishLocals {
    const NAME: &str = "Fable Polish Locals";
    const GUID: u32 = 0x7E00_017C;
}

impl FablePolishLocals {
    #[bhav(id = 4300, label = "Count", locals = 1)]
    fn count(&mut self) {
        #[slot(0)] let slot_0: i16;
        if temp[1] == 2 {
            slot_0 = 3;
        } else {
            slot_0 = 4;
        }
        if temp[2] > slot_0 {
            temp[0] = 1;
        }
    }
}
"#;
    let strict = lift(source, false);
    let behavioral = lift(source, true);
    has(
        &strict,
        &[
            "#[slot(0)] let slot_0: i16 = unsafe {\n            if temp[1] == 2 {\n                3\n            } else {\n                4\n            }\n        };",
        ],
    );
    has(
        &behavioral,
        &["let slot_0: i16 = unsafe {\n            if temp[1] == 2 {"],
    );
    lacks(&behavioral, &["#[slot("]);
    same_bytes_as(
        &behavioral,
        &[("let slot_0: i16 =", "#[slot(0)] let slot_0: i16 =")],
    );
}

#[test]
fn raw_code_keeps_its_own_syntax() {
    let source = r#"#[derive(Default)]
struct FablePolishRaw {}

impl Object for FablePolishRaw {
    const NAME: &str = "Fable Polish Raw";
    const GUID: u32 = 0x7E00_017D;
}

impl FablePolishRaw {
    #[bhav(id = 4300, label = "Keep", args = 1, locals = 1)]
    fn keep(&mut self, sim: &mut Sim) {
        raw {
            @n0:
            call 4301(temps) -> true: @n1, false: @n1;
            @n1:
            scope(21, 3) := my.motive[7];
            local[0] := param[0];
            scope(21, 4) := local[0];
            temp[0] := param[0];
            expr(temp[0] == 1) -> true: true, false: error;
        }
    }

    #[bhav(id = 4301, label = "Tick", locals = 0)]
    fn tick(&mut self) -> bool {
        return temp[2] == 3;
    }
}
"#;
    for (lifted, p) in lift_both(source).iter().zip(["param_0", "p0"]) {
        // The raw blocks are `.air`, left as they are.
        has(
            lifted,
            &[
                "raw {\n            scope(21, 3) := my.motive[7];\n        }",
                "raw {\n            scope(21, 4) := local[0];\n        }",
                // Raw code reads the local's word by number: its pin stays.
                "#[slot(0)] let slot_0: i16;",
                &format!("slot_0 = {p};"),
                // The register it stores is named for the compare (v3.1 Wave 4B).
                &format!("#[temp(0)]\n        let value = {p};"),
            ],
        );
    }
}

#[test]
fn behavioral_arguments_a_primitive_writes_keep_their_numbers() {
    // Old Relationship stores the value in its `param:` argument; `random_into` writes its
    // first argument; animation events land in argument 0.
    let source = r#"#[derive(Default)]
struct FablePolishWriters {}

impl Object for FablePolishWriters {
    const NAME: &str = "Fable Polish Writers";
    const GUID: u32 = 0x7E00_017E;
}

impl FablePolishWriters {
    #[bhav(id = 4300, label = "Review", args = 1, locals = 0)]
    fn review(&mut self, sim: &mut Sim) {
        raw {
            if test_sim_interacting_with() {
                old_relationship(write: false, column: 0, param: 0, dir: 0, flags: 0);
            }
            temp[0] := param[0];
        }
    }

    #[bhav(id = 4301, label = "Roll", args = 1, locals = 0)]
    fn roll(&mut self, mut param_0: i16) {
        random(&mut param_0, 10);
        temp[0] = param_0;
    }

    #[bhav(id = 4302, label = "Wave", args = 1, locals = 0)]
    fn wave(&mut self, sim: &mut Sim, param_0: i16) {
        Anim::new(3).table(1).events(2).play();
        temp[0] = param_0;
    }
}
"#;
    let lifted = lift(source, true);
    lacks(&lifted, &["p0: i16", "= p0;"]);
    has(&lifted, &["temp[0] = param_0;"]);
}

#[test]
fn behavioral_sleeping_trees_keep_their_argument_numbers() {
    // Sleep counts down in argument 0. The build restores it only for a tree that reads it,
    // and that tree lifts with the restore written out (`param_0 = slot_0;`).
    let source = r#"#[derive(Default)]
struct FablePolishSleepers {}

impl Object for FablePolishSleepers {
    const NAME: &str = "Fable Polish Sleepers";
    const GUID: u32 = 0x7E00_017F;
}

impl FablePolishSleepers {
    #[bhav(id = 4300, label = "Probe", args = 2, locals = 1)]
    fn probe(&mut self, sim: &mut Sim, _: i16, param_1: i16) {
        sleep(3);
        temp[0] = param_1;
    }

    #[bhav(id = 4301, label = "Nap", args = 2, locals = 1)]
    fn nap(&mut self, sim: &mut Sim, param_0: i16, param_1: i16) {
        sleep(3);
        temp[0] = param_0;
        temp[1] = param_1;
    }
}
"#;
    let lifted = lift(source, true);
    has(
        &lifted,
        &[
            "temp[0] = param_1;",
            "param_0 = slot_0;",
            "temp[1] = param_1;",
        ],
    );
    lacks(&lifted, &["p0: i16", "p1: i16"]);
}
