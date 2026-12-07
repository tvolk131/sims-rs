//! `lift --v2` writes v2 PR H's spellings: lifecycle `#[frame]`, in-place `set_to_next`,
//! the error exit (`panic!()`), `#[slot]` lets, `const` branch specialization and `#[context(inherit)]`.
//! Every object is synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::{compile_iff, has};
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::{ChunkData, Iff};

/// Lifts `source`'s object: every tree proven, the text compiles again and lints clean.
fn lift(source: &str) -> (String, Vec<sims_antics_lift::DecompiledTree>) {
    lift_iff(&compile_iff(source))
}

fn lift_iff(iff: &Iff) -> (String, Vec<sims_antics_lift::DecompiledTree>) {
    let report = decompile_iff_to_v2_report(iff, &DecompileV2Options::default()).expect("lift");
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
    compile_iff(&report.source);
    let lints = lint_v2_source(&report.source, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    (report.source, report.trees)
}

/// The lifted text from the object's own `impl <name> {` block (its trees) on: past the
/// `impl Object for <name>` header, whose `const NAME`/`GUID`/... items always say `const`.
fn trees_of<'a>(lifted: &'a str, name: &str) -> &'a str {
    let header = format!("impl {name} {{");
    let start = lifted
        .find(&header)
        .unwrap_or_else(|| panic!("missing {header:?} in:\n{lifted}"));
    &lifted[start..]
}

/// `iff` with BHAV `id` relabelled `label`.
fn relabel(iff: &Iff, id: u16, label: &str) -> Iff {
    let chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: if &c.tag == b"BHAV" && c.id == id {
                label.to_owned()
            } else {
                c.label.clone()
            },
            data: iff.data(c).to_vec(),
        })
        .collect();
    Iff::parse(sims_formats::iff::write(&chunks).expect("write IFF")).expect("parse IFF")
}

#[test]
fn lifecycle_trees_stay_blocks_with_their_header() {
    let (lifted, trees) = lift(
        r#"#[derive(Default)]
struct FableKiln {}

impl Object for FableKiln {
    const NAME: &str = "Fable Kiln";
    const GUID: u32 = 0x7E00_0120;

    #[id(4200)]
    #[frame(args = 4, locals = 1)]
    fn run(&mut self) {
        unsafe {
            temp[0] = param[1];
        }
    }

    #[id(4201)]
    fn init(&mut self) {
        temp[1] = 2;
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "#[bhav(id = 4200, args = 4, locals = 1, format = 0x8002, revision = ",
            ")]\n    fn run(&self) {",
            // The default header reproduces `init`, so it takes no `#[frame]`.
            "#[id(4201)]\n    fn init(&self) {",
            // A hook takes no parameters: its argument word is read in `unsafe { }`.
            "unsafe {\n            temp[0] = param[1];\n        }",
        ],
    );
    assert!(!lifted.contains("written as a plain tree"), "{lifted}");
    assert!(trees.iter().all(|t| !t.standalone_lifecycle), "{trees:?}");
}

#[test]
fn cursor_steps_and_error_returns_lift_as_builtins() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableSieve {}

impl Object for FableSieve {
    const NAME: &str = "Fable Sieve";
    const GUID: u32 = 0x7E00_0121;
}

impl FableSieve {
    const PROBE = 0x7E00_0121;

    #[bhav(id = 4300, locals = 0)]
    fn step(&mut self, lot: &Lot) -> bool {
        if !SetToNext::part().step(&mut stack_obj) {
            return false;
        }
        while SetToNext::guid(PROBE).step(&mut stack_obj) {
            if temp[0] > 3 {
                panic!();
            }
            temp[0] += 1;
        }
        return true;
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "if !SetToNext::part().step(&mut stack_obj) {",
            "while SetToNext::guid(",
            ").step(&mut stack_obj) {",
            "panic!();",
        ],
    );
    assert!(!lifted.contains("raw"), "{lifted}");
}

#[test]
fn builtin_locals_are_pinned_with_slot() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FablePlumb {}

impl Object for FablePlumb {
    const NAME: &str = "Fable Plumb";
    const GUID: u32 = 0x7E00_0122;
}

impl FablePlumb {
    #[bhav(id = 4300, locals = 3)]
    fn pinned(&mut self) {
        raw {
            local[2] := 14;
            find_location(mode: 1, flags: 1, local: 2);
        }
        temp[4] = 2;
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "#[slot(0)] let slot_0: i16;",
            "#[slot(2)] let slot_2: i16 = 14;",
            "FindLocation::new(FindLocationMode::OffLot).flags(FindLocationFlags::NearLocal).local(slot_2).run();",
        ],
    );
    assert!(!lifted.contains("raw"), "{lifted}");
}

#[test]
fn a_tail_if_with_literal_only_differences_is_one_assignment_or_branches() {
    // One differing operand: the `if` becomes the assignment's value.
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableScale {}

impl Object for FableScale {
    const NAME: &str = "Fable Scale";
    const GUID: u32 = 0x7E00_0122;
}

impl FableScale {
    #[bhav(id = 4300, locals = 0)]
    fn weigh(&mut self) {
        temp[2] = 1;
        if temp[0] > 3 {
            temp[1] = 5;
        } else {
            temp[1] = 6;
        }
        temp[4] = 7;
    }
}
"#,
    );
    has(
        &lifted,
        &["temp[1] = if temp[0] > 3 { 5 } else { 6 };", "temp[4] = 7;"],
    );
    assert!(
        !trees_of(&lifted, "FableScale").contains("const"),
        "{lifted}"
    );
    // Two differing operands: no runtime `const` (Rust's `const` is compile-time only), so
    // the branches stay.
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableScale {}

impl Object for FableScale {
    const NAME: &str = "Fable Scale";
    const GUID: u32 = 0x7E00_0123;
}

impl FableScale {
    #[bhav(id = 4300, locals = 0)]
    fn weigh(&mut self) {
        temp[2] = 1;
        if temp[0] > 3 {
            temp[1] = 5;
            temp[3] = 50;
        } else {
            temp[1] = 6;
            temp[3] = 60;
        }
        temp[4] = 7;
    }
}
"#,
    );
    has(&lifted, &["temp[3] = 50;", "temp[3] = 60;", "temp[4] = 7;"]);
    assert!(
        !trees_of(&lifted, "FableScale").contains("const"),
        "{lifted}"
    );
    // An `if` whose arms differ in more than literals stays an `if`.
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableScale {}

impl Object for FableScale {
    const NAME: &str = "Fable Scale";
    const GUID: u32 = 0x7E00_0124;
}

impl FableScale {
    #[bhav(id = 4300, locals = 0)]
    fn weigh(&mut self) {
        if temp[0] > 3 {
            temp[1] = 5;
        } else {
            temp[2] = 6;
        }
    }
}
"#,
    );
    assert!(
        !trees_of(&lifted, "FableScale").contains("const"),
        "{lifted}"
    );
}

#[test]
fn a_tree_both_contexts_call_is_written_inherit() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableBell {}

impl Object for FableBell {
    const NAME: &str = "Fable Bell";
    const GUID: u32 = 0x7E00_0125;
}

impl FableBell {
    #[bhav(id = 4300, label = "Ring", locals = 0)]
    fn ring(me: &mut Actor) {
        me.person[3] = 1;
        me.motive[2] = 4;
        temp[0] = stack_obj.attr[1];
    }

    #[bhav(id = 4301, label = "From Object", locals = 0)]
    fn from_object(&mut self) {
        ring(me);
    }

    #[bhav(id = 4302, label = "From Sim", locals = 0)]
    fn from_sim(&mut self, sim: &mut Sim) {
        sim.motive[1] = 2;
        ring(sim);
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "label = \"Ring\"",
            "revision = 0)]\n    fn ring(me: &mut Actor) {",
            "ring(me);",
            "ring(sim);",
            "me.personality.active = 1;",
            "me.motive[2] = 4;",
            "temp[0] = stack_obj.attr[1];",
        ],
    );
}

#[test]
fn argless_calls_between_sim_trees_name_the_sim() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableLute {}

impl Object for FableLute {
    const NAME: &str = "Fable Lute";
    const GUID: u32 = 0x7E00_0126;
}

impl FableLute {
    #[bhav(id = 4300, label = "Tune", locals = 0)]
    fn tune(&mut self, sim: &mut Sim) {
        sim.motive[1] = 2;
        sim.motive[2] = 3;
    }

    #[bhav(id = 4301, label = "Play", locals = 0)]
    fn play(&mut self, sim: &mut Sim) {
        sim.motive[3] = 1;
        self.tune(sim);
    }
}
"#,
    );
    has(&lifted, &["tune(sim)"]);
    assert!(!lifted.contains("raw"), "{lifted}");
}

/// `iff`'s lift report, every tree checked.
fn report(iff: &Iff) -> sims_antics_lift::DecompileV2Report {
    let report = decompile_iff_to_v2_report(iff, &DecompileV2Options::default()).expect("lift");
    assert!(report.compiled);
    compile_iff(&report.source);
    report
}

fn check_of(report: &sims_antics_lift::DecompileV2Report, id: u16) -> &TreeCheck {
    &report
        .trees
        .iter()
        .find(|t| t.id == id)
        .expect("tree")
        .check
}

#[test]
fn a_relabelled_lifecycle_tree_keeps_its_label() {
    // Run Tree By Name finds a tree by its label, and v2 names a block after its kind
    // unless `#[bhav(label = ...)]` says otherwise: the lift keeps the label on the hook,
    // so the rebuilt tree has the original's name and both trees are proven.
    let iff = relabel(
        &compile_iff(
            r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_0127;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }

    #[id(4201)]
    fn init(&mut self) {
        temp[1] = 2;
    }
}
"#,
        ),
        4200,
        "Tick",
    );
    let report = report(&iff);
    assert!(
        report
            .source
            .contains("#[bhav(id = 4200, label = \"Tick\")]\n    fn run(&self) {"),
        "{}",
        report.source
    );
    assert!(
        matches!(check_of(&report, 4200), TreeCheck::Identical),
        "{:?}",
        report.trees
    );
    assert!(
        matches!(check_of(&report, 4201), TreeCheck::Identical),
        "{:?}",
        report.trees
    );
}

#[test]
fn labels_keep_quotes_spaces_and_western_letters() {
    let source = r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_012D;
}

impl FableClock {
    #[bhav(id = 4300, label = "A", locals = 0)]
    fn a(&mut self) {
        temp[0] = 1;
    }
}
"#;
    for label in ["Caf\u{e9} \"Test\"", "Grill ", "   "] {
        let (lifted, _) = lift_iff(&relabel(&compile_iff(source), 4300, label));
        let written = label.replace('"', "\\\"");
        assert!(
            lifted.contains(&format!("label = \"{written}\"")),
            "{label:?}:\n{lifted}"
        );
    }
    // A label the compiler cannot store (64 bytes) is cut to fit; the lift goes on.
    let long = format!("T{}", " ".repeat(62)) + "X";
    let report = report(&relabel(&compile_iff(source), 4300, &long));
    assert!(
        matches!(check_of(&report, 4300), TreeCheck::Inconclusive(why) if why.contains("labelled")),
        "{:?}",
        report.trees
    );
}

#[test]
fn a_lifecycle_revision_is_kept() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableLedger {}

impl Object for FableLedger {
    const NAME: &str = "Fable Ledger";
    const GUID: u32 = 0x7E00_0128;

    #[id(4200)]
    #[frame(revision = 7)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}
"#,
    );
    has(&lifted, &["revision = 7)]\n    fn run(&self) {"]);
}

#[test]
fn signed_literals_lift_as_const_bindings_of_one_sign() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableGauge {}

impl Object for FableGauge {
    const NAME: &str = "Fable Gauge";
    const GUID: u32 = 0x7E00_0129;
}

impl FableGauge {
    #[bhav(id = 4300, locals = 0)]
    fn dip(&mut self) {
        if temp[0] > 3 {
            temp[1] = -5;
        } else {
            temp[1] = -6;
        }
        temp[4] = 7;
    }
}
"#,
    );
    has(&lifted, &["= if temp[0] > 3 { -5 } else { -6 };"]);
    // Opposite signs differ by a token: the `if` stays.
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableGauge {}

impl Object for FableGauge {
    const NAME: &str = "Fable Gauge";
    const GUID: u32 = 0x7E00_012A;
}

impl FableGauge {
    #[bhav(id = 4300, locals = 0)]
    fn dip(&mut self) {
        if temp[0] > 3 {
            temp[1] = -5;
        } else {
            temp[1] = 6;
        }
        temp[4] = 7;
    }
}
"#,
    );
    assert!(
        !trees_of(&lifted, "FableGauge").contains("const"),
        "{lifted}"
    );
}

#[test]
fn an_inherit_tree_reads_the_stack_objects_person_kind() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableGong {}

impl Object for FableGong {
    const NAME: &str = "Fable Gong";
    const GUID: u32 = 0x7E00_012B;
}

impl FableGong {
    #[bhav(id = 4300, label = "Ring", locals = 0)]
    fn ring(me: &mut Actor) {
        me.person[3] = 1;
        temp[0] = stack_obj.person[65];
    }

    #[bhav(id = 4301, label = "From Object", locals = 0)]
    fn from_object(&mut self) {
        ring(me);
    }

    #[bhav(id = 4302, label = "From Sim", locals = 0)]
    fn from_sim(&mut self, sim: &mut Sim) {
        sim.motive[1] = 2;
        ring(sim);
    }
}
"#,
    );
    // The lift names the word `untyped_engine_field` suggests.
    has(&lifted, &["temp[0] = stack_obj.gender_kind;"]);
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn a_beside_step_names_its_local() {
    let (lifted, _) = lift(
        r#"#[derive(Default)]
struct FableHinge {}

impl Object for FableHinge {
    const NAME: &str = "Fable Hinge";
    const GUID: u32 = 0x7E00_012C;
}

impl FableHinge {
    #[bhav(id = 4300, locals = 3)]
    fn near(&mut self, lot: &Lot) -> bool {
        #[slot(2)] let side: i16 = 1;
        if !SetToNext::beside(side).step(&mut stack_obj) {
            return false;
        }
        return true;
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "#[slot(2)] let slot_2: i16 = 1;",
            "SetToNext::beside(slot_2).step(&mut stack_obj)",
        ],
    );
    assert!(!lifted.contains("raw {"), "{lifted}");
}

#[test]
fn a_tree_run_by_name_keeps_its_name_table() {
    // Run Tree By Name reads the name from this file's `STR#` 303: the lift writes the
    // table, and keeps the label of a hook the name finds.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_012E;
}

impl FableBellows {
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["Pump"];

    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 1;
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0); }
    }
}
"#;
    let (lifted, _) = lift(source);
    has(&lifted, &["#[strings(id = 303", "\"Pump\","]);
    // `main` labelled `Tick` keeps its label: the name `Tick` still finds it.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_012F;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["Tick"];

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0); }
    }
}
"#;
    let report = report(&relabel(&compile_iff(source), 4200, "Tick"));
    assert!(
        matches!(check_of(&report, 4301), TreeCheck::Identical)
            && report.source.contains("label = \"Tick\""),
        "{:?}",
        report.trees
    );
}

/// `iff`'s chunks (without its resource map), edited by `edit`, plus `extra` at the end.
fn rebuild(iff: &Iff, mut edit: impl FnMut(&mut ChunkData), extra: Vec<ChunkData>) -> Iff {
    let mut chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        })
        .collect();
    chunks.iter_mut().for_each(&mut edit);
    chunks.extend(extra);
    Iff::parse(sims_formats::iff::write(&chunks).expect("write IFF")).expect("parse IFF")
}

fn proven(check: &TreeCheck) -> bool {
    matches!(check, TreeCheck::Identical | TreeCheck::Equivalent)
}

/// The rebuilt object's file.
fn rebuilt(report: &sims_antics_lift::DecompileV2Report) -> Iff {
    compile_iff(&report.source)
}

#[test]
fn a_tree_run_by_name_is_proven_only_with_the_tree_it_runs() {
    // `Pump` reads a string table the lift cannot reproduce (its chunk is marked
    // deleted), so it is not proven; neither is a caller that runs it by name, nor
    // primitives that look up a fixed name (Go To Relative Position, Go To Routing
    // Slot, Reach) finding it.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0130;
}

impl FableBellows {
    #[strings(id = 300, label = "Lines")]
    const LINES: &[&str] = &["A"];
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["Pump"];

    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        raw { op 0x0015 (0x2c, 0x01, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0); }
    }

    #[bhav(id = 4302, label = "route ask to move animation", locals = 0)]
    fn ask(&mut self) {
        raw { op 0x0015 (0x2c, 0x01, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4303, label = "Route", locals = 0)]
    fn route(&mut self) {
        raw { op 0x002d (0, 0, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4304, label = "CT - Grab", locals = 0)]
    fn grab(&mut self) {
        raw { op 0x0015 (0x2c, 0x01, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4305, label = "Reach", locals = 0)]
    fn reach(&mut self) {
        raw { op 0x002f (0, 0, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4306, label = "Relative", locals = 0)]
    fn relative(&mut self) {
        raw { op 0x001b (0, 0, 0, 0, 0, 0, 0, 0); }
    }
}
"#;
    let original = rebuild(
        &compile_iff(source),
        |c| {
            if &c.tag == b"STR#" && c.id == 300 {
                c.flags |= sims_formats::iff::DELETED;
            }
        },
        Vec::new(),
    );
    let report = report(&original);
    for id in [4300, 4302, 4304] {
        assert!(!proven(check_of(&report, id)), "{:?}", report.trees);
    }
    // A lookup may also fall through to another file's tree, which sees this object's
    // texts; either reason leaves the caller unproven.
    for id in [4301, 4303, 4305, 4306] {
        assert!(
            matches!(check_of(&report, id), TreeCheck::Inconclusive(why)
                if why.contains("not proven") || why.contains("outside this file's private trees")),
            "{id}: {:?}",
            report.trees
        );
    }
}

#[test]
fn a_lookup_tries_exact_names_before_ignoring_case() {
    // Labelled `mAiN`, the original's `main` is found for `Main` only after every file's
    // exact pass (a global `Main` would win); the lift keeps the label `mAiN`.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0131;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["Main"];

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0); }
    }
}
"#;
    let report = report(&relabel(&compile_iff(source), 4200, "mAiN"));
    assert!(
        matches!(check_of(&report, 4301), TreeCheck::Identical)
            && report.source.contains("label = \"mAiN\""),
        "{:?}",
        report.trees
    );
}

#[test]
fn a_deleted_last_chunk_names_its_tree() {
    // The VM keeps the last BHAV chunk of an ID, deleted or not, so this file's tree
    // 4300 is labelled `Gone`: the caller is proven only if the rebuilt file agrees.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0132;
}

impl FableBellows {
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["Pump"];

    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 1;
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0); }
    }
}
"#;
    let iff = compile_iff(source);
    let pump = iff.all(b"BHAV").find(|c| c.id == 4300).expect("pump");
    let gone = ChunkData {
        tag: *b"BHAV",
        id: 4300,
        flags: sims_formats::iff::DELETED,
        label: "Gone".to_owned(),
        data: iff.data(pump).to_vec(),
    };
    let original = rebuild(&iff, |_| {}, vec![gone]);
    let report = report(&original);
    let rebuilt = rebuilt(&report);
    let label = rebuilt
        .chunks
        .iter()
        .rev()
        .find(|c| &c.tag == b"BHAV" && c.id == 4300)
        .map(|c| c.label.clone());
    // The lift keeps the VM's chunk, so the name finds nothing in either file.
    assert_eq!(label.as_deref(), Some("Gone"));
    assert!(proven(check_of(&report, 4301)), "{:?}", report.trees);
}

/// The trees an object's `init` and `main` callbacks run, the VM's way: its OBJf
/// table when it has one, else the OBJD's own words.
fn init_and_main(iff: &Iff) -> (u16, u16) {
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD").expect("OBJD");
    if let Some(table) = iff.get(b"OBJf", objd.id) {
        let entries = sims_formats::execution::ObjectFunctions::parse(iff.data(table))
            .expect("OBJf")
            .entries;
        let action = |i: usize| entries.get(i).map_or(0, |f| f.action);
        return (action(0), action(1));
    }
    let data = iff.data(objd);
    let word = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    (word(0x56), word(0x0a))
}

/// An OBJf table with `entries` (condition, action).
fn objf_table(entries: &[(u16, u16)]) -> Vec<u8> {
    let mut table = Vec::new();
    table.extend(0u32.to_le_bytes());
    table.extend(0u32.to_le_bytes());
    table.extend(b"fJBO");
    table.extend((entries.len() as u32).to_le_bytes());
    for &(condition, action) in entries {
        table.extend(condition.to_le_bytes());
        table.extend(action.to_le_bytes());
    }
    table
}

/// `iff` with its OBJD's callback table replaced by `entries` (OBJf and OBJD words).
fn with_callbacks(iff: &Iff, entries: &[(u16, u16)]) -> Iff {
    let objd = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"OBJD")
        .expect("OBJD")
        .id;
    let had_table = iff.get(b"OBJf", objd).is_some();
    let extra = if had_table {
        Vec::new()
    } else {
        vec![ChunkData {
            tag: *b"OBJf",
            id: objd,
            flags: 0,
            label: String::new(),
            data: objf_table(entries),
        }]
    };
    rebuild(
        iff,
        |c| {
            if &c.tag == b"OBJf" && c.id == objd {
                c.data = objf_table(entries);
            }
            if &c.tag == b"OBJD" && c.id == objd {
                let word = |n: usize| entries.get(n).map_or(0, |&(_, a)| a).to_le_bytes();
                c.data[0x56..0x58].copy_from_slice(&word(0));
                c.data[0x0a..0x0c].copy_from_slice(&word(1));
            }
        },
        extra,
    )
}

#[test]
fn a_callback_tree_is_proven_only_where_the_rebuilt_object_runs_it() {
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0133;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 2;
    }
}
"#;
    let iff = compile_iff(source);
    // One tree as both `init` and `main`.
    let shared = with_callbacks(&iff, &[(0, 4200), (0, 4200)]);
    assert_eq!(init_and_main(&shared), (4200, 4200));
    let lifted = report(&shared);
    if proven(check_of(&lifted, 4200)) {
        assert_eq!(init_and_main(&rebuilt(&lifted)), (4200, 4200));
    }
    // `Pump` as `main`.
    let overridden = with_callbacks(&iff, &[(0, 4096), (0, 4300)]);
    assert_eq!(init_and_main(&overridden).1, 4300);
    let lifted = report(&overridden);
    for id in [4200, 4300] {
        if proven(check_of(&lifted, id)) {
            assert_eq!(
                init_and_main(&rebuilt(&lifted)).1,
                4300,
                "{id}: {:?}",
                lifted.trees
            );
        }
    }
}

#[test]
fn a_functional_call_is_proven_with_the_callback_it_runs() {
    // Function 0 runs the stack object's callback 18 (`functional prep`'s action). The
    // lift registers the action and its guard again, so the call is proven.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0134;
}

impl FableBellows {
    #[functional(prep, score = 10, guard = Self::can_prep)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {
        return 3;
    }

    fn can_prep(&self, sim: &Sim) -> bool {
        true
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0014 (0, 0, 0, 0, 0, 0, 0, 0); }
    }
}
"#;
    let report = report(&compile_iff(source));
    assert!(
        report
            .source
            .contains("#[functional(prep, guard = Self::can_prep)]"),
        "{}",
        report.source
    );
    assert!(
        matches!(check_of(&report, 4301), TreeCheck::Identical),
        "{:?}\n{}",
        report.trees,
        report.source
    );
}

#[test]
fn a_semi_global_link_is_kept_or_no_tree_is_proven() {
    // Semi-global calls and constants resolve through `GLOB`, and so do the global trees
    // a tree calls (they run with this object as their owner): with another link, no
    // tree of the object is proven, whatever it calls. Since v2.4 the lift writes the link
    // as `const SEMI_GLOBAL: &str = "Name";` when v2 can spell the name.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0135;
}

impl FableBellows {
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x2000 (0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff); }
    }

    #[bhav(id = 4302, label = "Plain", locals = 0)]
    fn plain(&mut self) {
        temp[0] = 1;
    }
}
"#;
    let glob = |data: &[u8]| ChunkData {
        tag: *b"GLOB",
        id: 128,
        flags: 0,
        label: String::new(),
        data: data.to_vec(),
    };
    let link = |iff: &Iff| {
        iff.all(b"GLOB")
            .next()
            .map(|c| sims_formats::execution::global_link(iff.data(c)).expect("GLOB name"))
    };
    // Terminated, as v2 writes it, and length-prefixed, as most shipped files do: the
    // rebuilt object links the same name either way.
    for data in [&b"FableGlobals\0"[..], &b"\x0cFableGlobals"[..]] {
        let original = rebuild(&compile_iff(source), |_| {}, vec![glob(data)]);
        let linked = report(&original);
        assert!(
            linked
                .source
                .contains("    const SEMI_GLOBAL: &str = \"FableGlobals\";\n"),
            "{}",
            linked.source
        );
        assert_eq!(link(&rebuilt(&linked)), link(&original));
        // The caller too: the owner environment compares the link, not the chunk's bytes.
        for id in [4301, 4302] {
            assert!(proven(check_of(&linked, id)), "{id}: {:?}", linked.trees);
        }
    }
    // A name v2 cannot write is left out, so 8192 resolves nowhere in the rebuilt object.
    let original = rebuild(&compile_iff(source), |_| {}, vec![glob(b"Fable/Globals\0")]);
    let unlinked = report(&original);
    assert!(
        !unlinked.source.contains("const SEMI_GLOBAL:"),
        "{}",
        unlinked.source
    );
    assert_ne!(link(&rebuilt(&unlinked)), link(&original));
    for id in [4301, 4302] {
        assert!(
            matches!(check_of(&unlinked, id), TreeCheck::Inconclusive(why) if why.contains("semi-global")),
            "{id}: {:?}",
            unlinked.trees
        );
    }
    // An empty name links nothing, like no `GLOB` at all.
    let empty = report(&rebuild(&compile_iff(source), |_| {}, vec![glob(b"\0")]));
    assert!(
        !empty.source.contains("const SEMI_GLOBAL:"),
        "{}",
        empty.source
    );
    assert!(proven(check_of(&empty, 4302)), "{:?}", empty.trees);
}

#[test]
fn definitions_sharing_a_chunk_id_share_its_callbacks() {
    // The VM keeps one callback table per OBJD chunk ID (the last one's), so neither
    // definition runs 4200 as `main` here.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0136;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 2;
    }
}
"#;
    let iff = compile_iff(source);
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD").expect("OBJD");
    let mut second = iff.data(objd).to_vec();
    second[0x0a..0x0c].copy_from_slice(&4300u16.to_le_bytes());
    second[0x1c..0x20].copy_from_slice(&0x7E00_0137u32.to_le_bytes());
    // The flags' high byte is part of a resource's key, so both definitions are live.
    let second = ChunkData {
        tag: *b"OBJD",
        id: objd.id,
        flags: objd.flags | 0x0100,
        label: "second".to_owned(),
        data: second,
    };
    let original = rebuild(
        &iff,
        |c| {
            if &c.tag == b"OBJf" {
                c.tag = *b"XOBf";
            }
        },
        vec![second],
    );
    assert_eq!(
        original.resource_order(b"OBJD").expect("resources").len(),
        2
    );
    // The rebuilt object gives each definition its own ID, so the first runs 4200.
    let report = report(&original);
    assert!(
        matches!(check_of(&report, 4200), TreeCheck::Inconclusive(why) if why.contains("callback")),
        "{:?}",
        report.trees
    );
}

#[test]
fn a_global_table_name_keeps_this_files_entry() {
    // A name from the global file's table is not known here, but this file may be the
    // global file: its own entry must not change.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0138;
}

impl FableBellows {
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["Pump"];

    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 7;
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0, global: true); }
    }
}
"#;
    // The lift writes `STR#` 303 only for this file's own names, so it drops it here.
    let original = compile_iff(source);
    let report = report(&original);
    let table = |iff: &Iff| iff.get(b"STR#", 303).map(|c| iff.data(c).to_vec());
    assert_ne!(table(&rebuilt(&report)), table(&original));
    assert!(
        matches!(check_of(&report, 4301), TreeCheck::Inconclusive(why) if why.contains("names table")),
        "{:?}",
        report.trees
    );
}

#[test]
fn reads_of_definitions_and_callbacks_need_the_same_tables() {
    // Expression scope 21 reads the stack object's definition words, scope 35 whether
    // its callback table names a tree; the stack object may be this object.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0139;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 2;
    }

    #[bhav(id = 4301, label = "Words", locals = 0)]
    fn words(&mut self) {
        raw { op 0x0002 (0, 0, 2, 0, 0, 5, 8, 21); }
    }

    #[bhav(id = 4302, label = "Slots", locals = 0)]
    fn slots(&mut self) {
        raw { op 0x0002 (0, 0, 18, 0, 0, 5, 8, 35); }
    }

    #[bhav(id = 4303, label = "Mine", locals = 0)]
    fn mine(&mut self) {
        raw { op 0x0002 (0, 0, 0, 0, 0, 5, 8, 36); }
    }

    #[bhav(id = 4304, label = "Theirs", locals = 0)]
    fn theirs(&mut self) {
        raw { op 0x0002 (0, 0, 0, 0, 0, 5, 8, 37); }
    }

    #[bhav(id = 4305, label = "Neighbor", locals = 0)]
    fn neighbor(&mut self) {
        raw { op 0x0002 (0, 0, 2, 0, 0, 5, 8, 38); }
    }

    #[bhav(id = 4306, label = "Break on slot", locals = 0)]
    fn break_on_slot(&mut self) {
        raw { op 0x000f (18, 0, 35, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4307, label = "Break on word", locals = 0)]
    fn break_on_word(&mut self) {
        raw { op 0x000f (2, 0, 21, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4308, label = "Measure", locals = 0)]
    fn measure(&mut self) {
        raw { op 0x000b (0, 0, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4309, label = "Portrait", locals = 0)]
    fn portrait(&mut self) {
        raw { op 0x0002 (68, 0, 1, 0, 0, 5, 18, 7); }
    }

    #[bhav(id = 4310, label = "Look", locals = 0)]
    fn look(&mut self) {
        raw { op 0x0002 (0, 0, 68, 0, 0, 5, 8, 18); }
    }
}
"#;
    let iff = compile_iff(source);
    let (init, main) = init_and_main(&iff);
    // Callback 18 runs `Pump`: the lift registers it again, and the tables match.
    let mut entries = vec![(0, 0); 19];
    entries[0] = (0, init);
    entries[1] = (0, main);
    entries[18] = (0, 4300);
    let slots = report(&with_callbacks(&iff, &entries));
    assert!(
        slots.source.contains("#[functional(prep)]"),
        "{}",
        slots.source
    );
    // Any primitive's operand reads through the scopes, not only Expression's: here
    // Breakpoint's condition.
    for id in [4302, 4306] {
        assert!(
            matches!(check_of(&slots, id), TreeCheck::Identical),
            "{id}: {:?}",
            slots.trees
        );
    }
    // Callback 18 runs a global tree, which the lift does not register.
    entries[18] = (0, 256);
    let slots = report(&with_callbacks(&iff, &entries));
    for id in [4302, 4306] {
        assert!(
            matches!(check_of(&slots, id), TreeCheck::Inconclusive(why) if why.contains("callback table")),
            "{id}: {:?}",
            slots.trees
        );
    }
    // A definition word the lift does not keep (a callback word an OBJf overrides).
    let objd = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"OBJD")
        .expect("OBJD")
        .id;
    let original = rebuild(
        &with_callbacks(&iff, &[(0, init), (0, main)]),
        |c| {
            if &c.tag == b"OBJD" && c.id == objd {
                c.data[0x5e..0x60].copy_from_slice(&4300u16.to_le_bytes());
            }
        },
        Vec::new(),
    );
    let report = report(&original);
    assert!(
        report
            .resources_not_reproduced
            .iter()
            .any(|r| r.starts_with("OBJD")),
        "{:?}",
        report.resources_not_reproduced
    );
    // Scope 21 reads the words; 36 and 37 the type-attribute record words 92 and 93
    // may name; 38 a neighbor's linked definition.
    for id in [4301, 4303, 4304, 4305, 4307] {
        assert!(
            matches!(check_of(&report, id), TreeCheck::Inconclusive(why) if why.contains("definition's words")),
            "{id}: {:?}",
            report.trees
        );
    }
    // Get Distance To and a person write read only the object-type word, which this
    // difference leaves alone.
    for id in [4300, 4308, 4309, 4310] {
        assert!(
            matches!(check_of(&report, id), TreeCheck::Identical),
            "{id}: {:?}",
            report.trees
        );
    }
    // The object type (word 9): Get Distance To reads it of the object it measures to (type
    // 7 is no distance), and a write of person word 68 of the running object (its portrait
    // table check); a person read does not. The lift keeps a type other than the default,
    // so each stays proven (`definition_read`'s unit tests cover a type that differs).
    let original = rebuild(
        &with_callbacks(&iff, &[(0, init), (0, main)]),
        |c| {
            if &c.tag == b"OBJD" && c.id == objd {
                let other = if c.data[18] == 7 { 8 } else { 7 };
                c.data[18..20].copy_from_slice(&[other, 0]);
            }
        },
        Vec::new(),
    );
    let typed = self::report(&original);
    assert!(
        typed.source.contains("const OBJECT_TYPE: u16 = "),
        "{}",
        typed.source
    );
    for id in [4300, 4308, 4309, 4310] {
        assert!(
            matches!(check_of(&typed, id), TreeCheck::Identical),
            "{id}: {:?}",
            typed.trees
        );
    }
}

#[test]
fn primitives_that_run_callbacks_need_the_same_tables() {
    // Create Object Instance runs the new object's `init` (and more), whether or not it
    // creates from a record: it may create this object. Remove Object Instance runs the
    // removed object's Leaving callback, Drop and Grab its container's Placed callback,
    // Push Interaction and Idle For Input a cancelled action's target's Cancelled
    // callback, a Dialog with a portrait its temporary person's `init`, and Find Best
    // Object the check tree of each candidate's function table, and Generic Sims Call 13 the
    // Cancelled callback of the stack object's queued actions' targets; any of them may be
    // this object.
    for (n, op) in [
        "0x002a (0x3a, 0x01, 0x00, 0x7e, 0, 0, 0, 0)",
        "0x0012 (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x0005 (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x0004 (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x000d (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x0011 (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x0024 (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x000e (0, 0, 0, 0, 0, 0, 0, 0)",
        "0x0001 (13, 0, 0, 0, 0, 0, 0, 0)",
    ]
    .iter()
    .enumerate()
    {
        let source = format!(
            r#"#[derive(Default)]
struct FableBellows {{}}

impl Object for FableBellows {{
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_{:04X};

    #[id(4200)] fn run(&mut self) {{ temp[0] = 1; }}
}}

impl FableBellows {{
    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {{ temp[0] = 2; }}
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {{
        raw {{ op {op}; }}
    }}
}}"#,
            0x013A + 0x20 * n
        );
        let iff = compile_iff(&source);
        let (init, main) = init_and_main(&iff);
        // Callback 18 runs `Pump`: the lift registers it again, and the tables match.
        let mut entries = vec![(0, 0); 19];
        entries[0] = (0, init);
        entries[1] = (0, main);
        entries[18] = (0, 4300);
        let same = report(&with_callbacks(&iff, &entries));
        assert!(
            matches!(check_of(&same, 4301), TreeCheck::Identical),
            "{op}: {:?}",
            same.trees
        );
        // Callback 18 runs a global tree, which the lift does not register.
        entries[18] = (0, 256);
        let report = report(&with_callbacks(&iff, &entries));
        assert!(
            matches!(check_of(&report, 4301), TreeCheck::Inconclusive(why) if why.contains("may run object callbacks")),
            "{op}: {:?}",
            report.trees
        );
    }
}

#[test]
fn an_objf_table_overrides_the_definition_words() {
    // The VM reads callbacks from OBJf when there is one: `Pump` is `main` here though
    // the OBJD words still name 4200.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_013B;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 2;
    }
}
"#;
    let iff = compile_iff(source);
    let (init, main) = init_and_main(&iff);
    assert_eq!(main, 4200);
    let objd = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"OBJD")
        .expect("OBJD")
        .id;
    let table = objf_table(&[(0, init), (0, 4300)]);
    let original = if iff.get(b"OBJf", objd).is_some() {
        rebuild(
            &iff,
            |c| {
                if &c.tag == b"OBJf" && c.id == objd {
                    c.data = table.clone();
                }
            },
            Vec::new(),
        )
    } else {
        let objf = ChunkData {
            tag: *b"OBJf",
            id: objd,
            flags: 0,
            label: String::new(),
            data: table,
        };
        rebuild(&iff, |_| {}, vec![objf])
    };
    let objd_data = |f: &Iff| {
        f.data(f.chunks.iter().find(|c| &c.tag == b"OBJD").unwrap())
            .to_vec()
    };
    assert_eq!(objd_data(&original), objd_data(&iff));
    let report = report(&original);
    for id in [4200, 4300] {
        if proven(check_of(&report, id)) {
            assert_eq!(
                init_and_main(&rebuilt(&report)).1,
                4300,
                "{id}: {:?}",
                report.trees
            );
        }
    }
    assert!(!proven(check_of(&report, 4300)), "{:?}", report.trees);
}

#[test]
fn non_private_code_the_lift_drops_leaves_no_tree_proven() {
    // Lifting the global file itself: tree 4301 calls this file's global tree 256,
    // which the lift does not write. Any tree may also reach it by a name another file
    // supplies, so none is proven.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_013C;
}

impl FableBellows {
    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        temp[0] = 2;
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0100 (0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff); }
    }
}
"#;
    let iff = compile_iff(source);
    let pump = iff.all(b"BHAV").find(|c| c.id == 4300).expect("pump");
    let global = ChunkData {
        tag: *b"BHAV",
        id: 256,
        flags: 0,
        label: "Global pump".to_owned(),
        data: iff.data(pump).to_vec(),
    };
    let trees = report(&rebuild(&iff, |_| {}, vec![global]));
    assert!(
        trees
            .resources_not_reproduced
            .contains(&"BHAV 256".to_owned()),
        "{:?}",
        trees.resources_not_reproduced
    );
    for id in [4300, 4301] {
        assert!(
            matches!(check_of(&trees, id), TreeCheck::Inconclusive(why) if why.contains("BHAV 256")),
            "{id}: {:?}",
            trees.trees
        );
    }
    // A global constant table (256) this file holds as the global file.
    let table = ChunkData {
        tag: *b"BCON",
        id: 256,
        flags: 0,
        label: "Global constants".to_owned(),
        data: vec![1, 0, 77, 0],
    };
    let constants = report(&rebuild(&iff, |_| {}, vec![table]));
    assert!(
        constants
            .resources_not_reproduced
            .contains(&"BCON 256".to_owned()),
        "{:?}",
        constants.resources_not_reproduced
    );
    assert!(
        matches!(check_of(&constants, 4300), TreeCheck::Inconclusive(why) if why.contains("BCON 256")),
        "{:?}",
        constants.trees
    );
    // The VM loads the last chunk of each constant table ID, deleted or not.
    let deleted = ChunkData {
        tag: *b"BCON",
        id: 256,
        flags: sims_formats::iff::DELETED,
        label: "Global constants".to_owned(),
        data: vec![1, 0, 77, 0],
    };
    let deleted = report(&rebuild(&iff, |_| {}, vec![deleted]));
    assert!(
        matches!(check_of(&deleted, 4300), TreeCheck::Inconclusive(why) if why.contains("BCON 256")),
        "{:?}",
        deleted.trees
    );
}

#[test]
fn a_global_tree_runs_with_this_object_as_owner() {
    // Caller 4301 runs global tree 256, which this file does not hold. It runs with
    // this object as owner, so it may run any private tree by name: the caller is
    // proven only while every private tree is, in the same environment.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_013F;
}

impl FableBellows {
    #[strings(id = 300, label = "Lines")]
    const LINES: &[&str] = &["A"];

    #[bhav(id = 4300, label = "Pump", locals = 0)]
    fn pump(&mut self) {
        raw { op 0x0015 (0x2c, 0x01, 0, 0, 0, 0, 0, 0); }
    }

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0100 (0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff); }
    }
}
"#;
    let iff = compile_iff(source);
    let same = report(&iff);
    assert!(proven(check_of(&same, 4300)), "{:?}", same.trees);
    assert!(proven(check_of(&same, 4301)), "{:?}", same.trees);
    // A callback table padded with empty entries reads as the rebuilt object's trimmed
    // one: the global tree sees the same environment.
    let (init, main) = init_and_main(&iff);
    let padded = report(&with_callbacks(
        &iff,
        &[(0, init), (0, main), (0, 0), (0, 0)],
    ));
    assert!(proven(check_of(&padded, 4301)), "{:?}", padded.trees);
    // Pump reads a string table the lift cannot reproduce (its chunk is deleted).
    let gap = report(&rebuild(
        &iff,
        |c| {
            if &c.tag == b"STR#" && c.id == 300 {
                c.flags |= sims_formats::iff::DELETED;
            }
        },
        Vec::new(),
    ));
    assert!(!proven(check_of(&gap, 4300)), "{:?}", gap.trees);
    assert!(!proven(check_of(&gap, 4301)), "{:?}", gap.trees);
    // A private tree whose label the rebuilt file cannot store: the global tree may
    // look it up by that label.
    let long = format!("P{}", " ".repeat(62)) + "X";
    let renamed = report(&relabel(&iff, 4300, &long));
    assert!(!proven(check_of(&renamed, 4300)), "{:?}", renamed.trees);
    assert!(
        matches!(check_of(&renamed, 4301), TreeCheck::Inconclusive(why) if why.contains("outside this file's private trees")),
        "{:?}",
        renamed.trees
    );
}

#[test]
fn a_name_entry_zero_looks_nothing_up() {
    // Entry 0 names no tree in either table, so a changed label is not seen.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_013D;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 0, mode: 0, global: true); }
    }
}
"#;
    let report = report(&relabel(&compile_iff(source), 4200, "Tick"));
    assert!(proven(check_of(&report, 4301)), "{:?}", report.trees);
}

#[test]
fn a_deleted_definition_does_not_stand_in_for_the_live_one() {
    // The VM reads the live OBJD: a deleted copy with the rebuilt bytes after it does not
    // make a changed definition word look reproduced.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_013E;

    #[id(4200)]
    fn run(&mut self) {
        temp[0] = 1;
    }
}

impl FableBellows {
    #[bhav(id = 4301, label = "Words", locals = 0)]
    fn words(&mut self) {
        raw { op 0x0002 (0, 0, 47, 0, 0, 5, 8, 21); }
    }
}
"#;
    let iff = compile_iff(source);
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD").expect("OBJD");
    // The VM's words start at the chunk's first word (the version), so word 47 is at
    // byte 94.
    let at = 47 * 2;
    let stale = ChunkData {
        tag: *b"OBJD",
        id: objd.id,
        flags: objd.flags | sims_formats::iff::DELETED,
        label: objd.label.clone(),
        data: iff.data(objd).to_vec(),
    };
    let original = rebuild(
        &iff,
        |c| {
            if &c.tag == b"OBJD" {
                c.data[at..at + 2].copy_from_slice(&123u16.to_le_bytes());
            }
        },
        vec![stale],
    );
    let report = report(&original);
    assert!(
        matches!(check_of(&report, 4301), TreeCheck::Inconclusive(why) if why.contains("definition's words")),
        "{:?}",
        report.trees
    );
}

/// `source` compiled, with its OBJD's VM word 47 (byte 94) set to 123.
fn with_definition_word(source: &str) -> Iff {
    rebuild(
        &compile_iff(source),
        |c| {
            if &c.tag == b"OBJD" {
                c.data[94..96].copy_from_slice(&123i16.to_le_bytes());
            }
        },
        Vec::new(),
    )
}

fn runs_outside(report: &sims_antics_lift::DecompileV2Report, id: u16) {
    assert!(
        matches!(check_of(report, id), TreeCheck::Inconclusive(why)
            if why.contains("outside this file's private trees")),
        "{:?}",
        report.trees
    );
}

#[test]
fn a_name_this_file_lacks_may_run_another_files_tree() {
    // No tree here is labelled `GlobalOnly`, so the VM goes on to the semi-global and
    // global files, and runs what it finds there with this object as owner. That tree
    // may read this object's definition, which the rebuilt object gives differently.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0140;
}

impl FableBellows {
    #[strings(id = 303, label = "Tree names")]
    const TREE_NAMES: &[&str] = &["GlobalOnly"];

    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { run_tree_by_name(table: 303, index: 1, mode: 0); }
    }
}
"#;
    runs_outside(&report(&with_definition_word(source)), 4301);
}

#[test]
fn a_global_tree_sees_the_owners_slots() {
    // Global tree 256 may create another object of this type, whose slots come from
    // this file's SLOT table; the rebuilt object drops a container entry.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0141;
}

impl FableBellows {
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0100 (0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff); }
    }
}
"#;
    let iff = compile_iff(source);
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD").expect("OBJD");
    let slots = u16::from_le_bytes([iff.data(objd)[40], iff.data(objd)[41]]);
    let original = rebuild(
        &iff,
        |c| {
            if &c.tag == b"SLOT" && c.id == slots {
                c.data = [
                    0u32.to_le_bytes().as_slice(),
                    &4u32.to_le_bytes(),
                    b"TOLS",
                    &1u32.to_le_bytes(),
                    &[0; 34],
                ]
                .concat();
            }
        },
        Vec::new(),
    );
    assert!(
        original
            .chunks
            .iter()
            .any(|c| &c.tag == b"SLOT" && c.id == slots),
        "no SLOT {slots}"
    );
    runs_outside(&report(&original), 4301);
}

#[test]
fn a_functional_call_may_run_another_objects_callback() {
    // The stack object may be another object, whose callback (a global tree) runs on
    // this thread and may read this object's definition.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0142;
}

impl FableBellows {
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0014 (0, 0, 0, 0, 0, 0, 0, 0); }
    }
}
"#;
    runs_outside(&report(&with_definition_word(source)), 4301);
}

#[test]
fn a_global_call_waits_on_every_private_tree() {
    // The owner's data is unchanged, but its `init` is not proven (its header is edited
    // past what the lift writes), so a caller of a global tree, which may run `init`
    // by name, is not proven either.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0143;
}

impl FableBellows {
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0100 (0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff); }
    }
}
"#;
    let iff = compile_iff(source);
    let (init, _) = init_and_main(&iff);
    let original = rebuild(
        &iff,
        |c| {
            if &c.tag == b"BHAV" && c.id == init {
                c.data[..2].copy_from_slice(&0x8000u16.to_le_bytes());
                c.data[5] = 5;
            }
        },
        Vec::new(),
    );
    let report = report(&original);
    assert!(!proven(check_of(&report, init)), "{:?}", report.trees);
    assert!(
        matches!(check_of(&report, 4301), TreeCheck::Inconclusive(why) if *why == format!("calls tree {init}, which is not proven the same")),
        "{:?}",
        report.trees
    );
}

#[test]
fn catalog_strings_and_the_portrait_are_owner_data() {
    // The VM loads `CATS` and `\0CST` presence, `BMP_` 2002 and `FWAV` event names with
    // the object; a global tree running with it as owner may see any of them. The lift
    // writes none of these chunks as given here.
    let source = r#"#[derive(Default)]
struct FableBellows {}

impl Object for FableBellows {
    const NAME: &str = "Fable Bellows";
    const GUID: u32 = 0x7E00_0144;
}

impl FableBellows {
    #[bhav(id = 4301, label = "Caller", locals = 0)]
    fn caller(&mut self) {
        raw { op 0x0100 (0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff); }
    }
}
"#;
    let iff = compile_iff(source);
    assert!(proven(check_of(&report(&iff), 4301)));
    for (tag, id) in [
        (*b"CATS", 300),
        (*b"\0CST", 301),
        (*b"BMP_", 2002),
        (*b"FWAV", 5),
    ] {
        let extra = ChunkData {
            tag,
            id,
            flags: 0,
            label: "Extra".to_owned(),
            data: vec![0; 8],
        };
        let with = report(&rebuild(&iff, |_| {}, vec![extra]));
        let name = format!("{} {id}", String::from_utf8_lossy(&tag));
        assert!(
            with.resources_not_reproduced.contains(&name),
            "{name}: {:?}",
            with.resources_not_reproduced
        );
        runs_outside(&with, 4301);
    }
}
