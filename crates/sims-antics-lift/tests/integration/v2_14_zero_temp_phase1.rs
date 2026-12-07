//! Zero-`temp` Phase 1 compiler & lifter integration tests:
//! - `run_tree_by_name(..., args: [...])` and `generic_call(routine, [...])`
//! - `Inventory::new(0, 0, 0).run()` named temp arguments (`owner:`, `count:`, `index:`, `neighbor:`)
//! - `random(n)` value expression
//! - Zero-local `#[temp(N)]` parameter `option_alias` optimization + post-clobber soundness
//! - Single-arg in-place arithmetic temp staging + temp-aliasing soundness
//! - Lifter Stage 1 (byte-identical strict & behavioral): builtin temp folding, extern &
//!   private `#[temp(k)]` / positional param inference, value-returning `#[ret(temp = 0)]`,
//!   `distance_to(...)` condition folding, compound arithmetic chain folding, and `if/else`
//!   temp-assign folding.
//! - Lifter Stage 2 (behavioral only): dead `random_into` -> `random(...)` / direct dest,
//!   single-use dead `temp[k]` expression folding, multi-use dead `temp[k]` local promotion,
//!   and preservation of live-out `temp[k]` under unchanged `verify/live.rs`.
//!
//! Every source, name, GUID, and string in this file is synthetic.

use crate::v2_helpers::compile_named;
use crate::v2_helpers::{check_fmt_and_lint, expect_err_named};
use sims_antics::v2::{PackResolverConfig, expand_v2_source_to_objects};
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_content::Catalog;
use sims_core::GameRng;
use sims_formats::execution::ObjectFunction;
use sims_formats::iff::Iff;
use sims_formats::saved_objects::Slot as SavedSlot;
use sims_sim::{Object, World};
use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Stream};
use std::collections::BTreeMap;

fn cfg() -> PackResolverConfig {
    PackResolverConfig::default()
}

fn air_of(name: &str, src: &str) -> String {
    expand_v2_source_to_objects(name, src, &cfg())
        .unwrap_or_else(|e| panic!("{name} must expand: {e}\n{src}"))
        .remove(0)
        .air_source()
}

/// Runs a compiled object's `BHAV` `tree_id` in `sims_vm` with initial `temps` and returns
/// `(returned_true, attributes, final_temps)`.
fn run_tree_in_vm(
    compiled: &sims_antics::CompiledObject,
    tree_id: u16,
    init_temps: [i16; 8],
) -> (bool, Vec<i16>, [i16; 8]) {
    let guid = compiled.guid;
    let iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");
    let mut lib = Library::default();
    for chunk in &iff.chunks {
        if &chunk.tag == b"BHAV" {
            let bhav =
                sims_formats::behavior::Behavior::parse(iff.data(chunk)).expect("parse BHAV");
            lib.behaviors.insert(chunk.id, bhav);
        }
    }
    let mut words = [0i16; DEFINITION_WORDS];
    words[9] = 4; // normal object
    words[14] = guid as u16 as i16;
    words[15] = (guid >> 16) as u16 as i16;
    lib.definitions.insert(128, words);
    lib.definition_order.push(128);
    lib.callbacks.insert(
        128,
        vec![ObjectFunction {
            condition: 0,
            action: 0,
        }],
    );

    let program = Program {
        global: 0,
        libraries: BTreeMap::from([(0, Library::default()), (1, lib)]),
        semi_globals: BTreeMap::from([(1, None)]),
        careers: None,
        career_texts_end: true,
        labels_hold_no_token: true,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let catalog = Catalog {
        global: 0,
        objects: vec![sims_content::Object {
            guid,
            resource: 1,
            chunk: 128,
            kind: 4,
            master: 0,
        }],
        by_guid: BTreeMap::from([(guid, 0)]),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let obj = Object {
        id: 1,
        guid,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: vec![0; 16],
        temps: init_temps.to_vec().into(),
        data: vec![0; 72],
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: vec![SavedSlot {
            unknown: 0,
            object: 0,
        }],
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    };
    let mut world = World {
        globals: vec![0; 64],
        lot_rng: GameRng::from_state(0x1234_5678),
        global_rng: GameRng::from_state(0x8765_4321),
        order: vec![1],
        people: Vec::new(),
        types: BTreeMap::from([(1, guid)]).into(),
        objects: BTreeMap::from([(1, obj)]).into(),
        ..World::empty()
    };
    let vm = Interpreter::new(&program, &catalog, Stream::Lot);
    let ok = vm
        .run_tree(&mut world, 1, tree_id, 0, &[], 500)
        .expect("vm run_tree");
    let obj_after = &world.objects[&1];
    let mut temps = [0i16; 8];
    temps.copy_from_slice(&obj_after.temps[..8]);
    (ok, obj_after.attributes.clone(), temps)
}

#[test]
fn run_tree_by_name_and_generic_call_args_array_compile_roundtrip_and_diagnose() {
    let manual = r#"struct ArrayStage {
    a: i16,
    b: i16,
}

impl Default for ArrayStage {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
        }
    }
}

impl Object for ArrayStage {
    const NAME: &str = "Array Stage";
    const GUID: u32 = 0x7FA0_0001;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl ArrayStage {
    #[strings(id = 301)]
    const NAMES = &["Ping"];

    #[bhav(id = 4300, label = "Dispatch")]
    fn dispatch(&mut self) {
        temp[0] = self.a;
        temp[1] = self.b;
        let _ = RunTreeByName::new(301, 0).run();
        temp[0] = 3;
        temp[1] = 4;
        let _ = generic_call(7);
    }
}
"#;
    let folded = r#"struct ArrayStage {
    a: i16,
    b: i16,
}

impl Default for ArrayStage {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
        }
    }
}

impl Object for ArrayStage {
    const NAME: &str = "Array Stage";
    const GUID: u32 = 0x7FA0_0001;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl ArrayStage {
    #[strings(id = 301)]
    const NAMES = &["Ping"];

    #[bhav(id = 4300, label = "Dispatch")]
    fn dispatch(&mut self) {
        let _ = RunTreeByName::new(301, 0).args([self.a, self.b]).run();
        let _ = generic_call(7, [3, 4]);
    }
}
"#;

    let c_manual = compile_named("manual_args.antics", manual);
    let c_folded = compile_named("folded_args.antics", folded);
    assert_eq!(
        c_manual.iff_bytes, c_folded.iff_bytes,
        "args: [...] must lower byte-identically to manual temp[0..k] staging"
    );
    check_fmt_and_lint("folded_args.antics", folded);

    // Lifter (strict mode) lifts both calls to `args: [...]` byte-identically.
    let iff = Iff::parse(c_manual.iff_bytes.clone()).expect("parse iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(
        report.source.contains(".args([self.attr_0, self.attr_1])"),
        "expected run_tree_by_name args folding:\n{}",
        report.source
    );
    assert!(
        report.source.contains("generic_call(7, [3, 4])"),
        "expected generic_call args folding:\n{}",
        report.source
    );
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "expected all trees Identical: {:#?}",
        report.trees
    );
    check_fmt_and_lint("lifted_args.antics", &report.source);

    // Negative diagnostics for `args: [...]` and stray arrays.
    expect_err_named(
        "empty_args.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0002;

    fn init(&self) {
        let _ = generic_call(1, []);
    }
}
"#,
        "1 to 8",
    );
    expect_err_named(
        "too_many_args.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0003;

    fn init(&self) {
        let _ = generic_call(1, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    }
}
"#,
        "1 to 8",
    );
    expect_err_named(
        "non_array_args.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0004;

    fn init(&self) {
        let _ = generic_call(1, 1);
    }
}
"#,
        "bracketed list",
    );
    expect_err_named(
        "stray_array.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0005;

    fn init(&self) { let x = [1, 2]; }
}"#,
        "expected expression",
    );
}

#[test]
fn manage_inventory_named_temp_args_compile_lift_and_reject_conflicts() {
    let manual = r#"struct InvStage {
    who: i16,
    qty: i16,
    idx: i16,
}

impl Default for InvStage {
    fn default() -> Self {
        Self {
            who: 0,
            qty: 0,
            idx: 0,
        }
    }
}

impl Object for InvStage {
    const NAME: &str = "Inv Stage";
    const GUID: u32 = 0x7FA0_0010;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl InvStage {
    const ITEM_GUID = 0x7FA0_0010;

    #[bhav(id = 4300, label = "Inv")]
    fn inv(&mut self) {
        temp[4] = self.who;
        temp[1] = self.qty;
        temp[2] = self.idx;
        let _ = Inventory::new(2, 0, ITEM_GUID).flags(0x2206).run();
        temp[0] = self.who;
        let _ = Inventory::new(5, 0, 0).run();
    }
}
"#;
    let folded = r#"struct InvStage {
    who: i16,
    qty: i16,
    idx: i16,
}

impl Default for InvStage {
    fn default() -> Self {
        Self {
            who: 0,
            qty: 0,
            idx: 0,
        }
    }
}

impl Object for InvStage {
    const NAME: &str = "Inv Stage";
    const GUID: u32 = 0x7FA0_0010;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl InvStage {
    const ITEM_GUID = 0x7FA0_0010;

    #[bhav(id = 4300, label = "Inv")]
    fn inv(&mut self) {
        let _ = Inventory::new(InventoryOp::RemoveAt, 0, ITEM_GUID).flags(0x2206).owner(self.who).count(self.qty).index(self.idx).run();
        let _ = Inventory::new(InventoryOp::ReplaceKind1, 0, 0).neighbor(self.who).run();
    }
}
"#;

    let c_manual = compile_named("inv_manual.antics", manual);
    let c_folded = compile_named("inv_folded.antics", folded);
    assert_eq!(c_manual.iff_bytes, c_folded.iff_bytes);
    check_fmt_and_lint("inv_folded.antics", folded);

    let iff = Iff::parse(c_manual.iff_bytes.clone()).expect("parse iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    assert!(
        report.source.contains(".owner(self.attr_0)")
            && report.source.contains(".count(self.attr_1)")
            && report.source.contains(".index(self.attr_2)")
            && report.source.contains(".neighbor(self.attr_0)"),
        "expected manage_inventory named temp args:\n{}",
        report.source
    );
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "expected all trees Identical: {:#?}",
        report.trees
    );
    check_fmt_and_lint("inv_lifted.antics", &report.source);

    // Negative diagnostics: invalid flags / op / duplicate temp slot.
    expect_err_named(
        "inv_owner_no_flag.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0011;

    fn init(&mut self) {
        let _ = Inventory::new(0, 0, 0).owner(1).run();
    }
}
"#,
        "0x2000",
    );
    expect_err_named(
        "inv_count_no_flag.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0012;

    fn init(&mut self) {
        let _ = Inventory::new(0, 0, 0).count(1).run();
    }
}
"#,
        "Inventory::count()",
    );
    expect_err_named(
        "inv_index_bad_op.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0013;

    fn init(&mut self) {
        let _ = Inventory::new(0, 0, 0).index(1).run();
    }
}
"#,
        "Inventory::index()",
    );
    expect_err_named(
        "inv_neighbor_bad_op.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0014;

    fn init(&mut self) {
        let _ = Inventory::new(0, 0, 0).neighbor(1).run();
    }
}
"#,
        "Inventory::neighbor()",
    );
    expect_err_named(
        "inv_dup_slot.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0015;

    fn init(&mut self) {
        let _ = Inventory::new(2, 0, 0).flags(0x0002).count(1).index(2).run();
    }
}
"#,
        "temp[0]",
    );
}

#[test]
fn random_value_expression_compiles_runs_in_vm_and_rejects_bad_arity() {
    let src = r#"struct Dice {
    roll: i16,
    hit: i16,
}

impl Default for Dice {
    fn default() -> Self {
        Self {
            roll: 0,
            hit: 0,
        }
    }
}

impl Object for Dice {
    const NAME: &str = "Dice";
    const GUID: u32 = 0x7FA0_0020;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl Dice {
    #[bhav(id = 4300, label = "Roll")]
    fn roll_die(&mut self) {
        self.roll = random(4);
        if random(1) == 0 {
            self.hit = 7;
        }
    }
}
"#;
    let compiled = compile_named("dice.antics", src);
    check_fmt_and_lint("dice.antics", src);
    let (status, attrs, _) = run_tree_in_vm(&compiled, 4300, [0; 8]);
    assert!(status);
    assert!(
        (0..4).contains(&attrs[0]),
        "random(4) out of range: {}",
        attrs[0]
    );
    assert_eq!(attrs[1], 7, "random(1) must always equal 0");

    expect_err_named(
        "random_zero_args.antics",
        r#"struct Bad {
    r: i16,
}

impl Default for Bad {
    fn default() -> Self {
        Self {
            r: 0,
        }
    }
}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0021;

    fn init(&mut self) {
        self.r = random();
    }
}
"#,
        "expects 1 argument in value position",
    );
    expect_err_named(
        "random_two_args.antics",
        r#"struct Bad {
    r: i16,
}

impl Default for Bad {
    fn default() -> Self {
        Self {
            r: 0,
        }
    }
}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0022;

    fn init(&mut self) {
        self.r = random(1, 2);
    }
}
"#,
        "expects 1 argument in value position",
    );
    expect_err_named(
        "random_bool_arg.antics",
        r#"struct Bad {
    r: i16,
}

impl Default for Bad {
    fn default() -> Self {
        Self {
            r: 0,
        }
    }
}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0023;

    fn init(&mut self) {
        self.r = random(true);
    }
}
"#,
        "'n' must be an i16",
    );
    expect_err_named(
        "random_stmt.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7FA0_0024;

    fn init(&mut self) {
        random(4);
    }
}
"#,
        "returns a value",
    );

    // A user `fn random(...)` must shadow the builtin `random(n)`.
    let shadow_src = r#"struct ShadowRandom {
    out: i16,
}

impl Default for ShadowRandom {
    fn default() -> Self {
        Self {
            out: 0,
        }
    }
}

impl Object for ShadowRandom {
    const NAME: &str = "Shadow Random";
    const GUID: u32 = 0x7FA0_0025;

    #[id(4096)]
    fn init(&mut self) {
        self.out = random(4);
    }
}

impl ShadowRandom {
    fn random(x: i16) -> i16 {
        return x + 10;
    }
}
"#;
    let c_shadow = compile_named("shadow_random.antics", shadow_src);
    let (ok_s, attrs_s, _) = run_tree_in_vm(&c_shadow, 4096, [0; 8]);
    assert!(ok_s);
    assert_eq!(
        attrs_s[0], 14,
        "user fn random(4) must shadow builtin random(n)"
    );
}

#[test]
fn temp_param_option_alias_is_zero_local_when_safe_and_snapshots_when_clobbered() {
    // Read-only `#[temp(2)]` and leading-read-before-write `#[temp(0)]` both fit in `locals = 0`.
    let zero_local_src = r#"struct ZeroLocalTempParam {
    out_a: i16,
    out_b: i16,
}

impl Default for ZeroLocalTempParam {
    fn default() -> Self {
        Self {
            out_a: 0,
            out_b: 0,
        }
    }
}

impl Object for ZeroLocalTempParam {
    const NAME: &str = "Zero Local Temp Param";
    const GUID: u32 = 0x7FA0_0030;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl ZeroLocalTempParam {
    #[bhav(id = 4300, label = "ReadOnly", locals = 0)]
    fn read_only(&mut self, #[temp(0)] a: i16, #[temp(2)] b: i16) {
        self.out_a = a;
        temp[0] = 99;
        self.out_b = b;
    }
}
"#;
    let compiled = compile_named("zero_local_temp.antics", zero_local_src);
    assert_eq!(
        compiled.behaviors[&4300].locals, 0,
        "read-only / leading-read #[temp(N)] must use 0 locals"
    );
    let (status, attrs, temps) = run_tree_in_vm(&compiled, 4300, [11, 0, 22, 0, 0, 0, 0, 0]);
    assert!(status);
    assert_eq!(attrs[0], 11);
    assert_eq!(attrs[1], 22);
    assert_eq!(temps[0], 99);

    // Soundness: when `a` (`#[temp(0)]`) is read AFTER `temp[0] = 99;`, the compiler MUST
    // snapshot `a` into a local at entry so the post-write read sees the original value `11`.
    let clobbered_src = r#"struct ClobberedTempParam {
    before: i16,
    after: i16,
}

impl Default for ClobberedTempParam {
    fn default() -> Self {
        Self {
            before: 0,
            after: 0,
        }
    }
}

impl Object for ClobberedTempParam {
    const NAME: &str = "Clobbered Temp Param";
    const GUID: u32 = 0x7FA0_0031;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl ClobberedTempParam {
    #[bhav(id = 4300, label = "Clobber")]
    fn clobber(&mut self, #[temp(0)] a: i16) {
        self.before = a;
        temp[0] = 99;
        self.after = a;
    }
}
"#;
    let c_clob = compile_named("clobbered_temp.antics", clobbered_src);
    assert!(
        c_clob.behaviors[&4300].locals >= 1,
        "clobbered #[temp(0)] must allocate a snapshot local"
    );
    let (status, attrs, temps) = run_tree_in_vm(&c_clob, 4300, [11, 0, 0, 0, 0, 0, 0, 0]);
    assert!(status);
    assert_eq!(attrs[0], 11);
    assert_eq!(
        attrs[1], 11,
        "post-write read of #[temp(0)] param must still see original entry value"
    );
    assert_eq!(temps[0], 99);
}

#[test]
fn single_arg_in_place_arith_staging_is_zero_local_and_alias_sound() {
    let src = r#"struct ArithStage {
    val: i16,
    out1: i16,
    out2: i16,
}

impl Default for ArithStage {
    fn default() -> Self {
        Self {
            val: 0,
            out1: 0,
            out2: 0,
        }
    }
}

impl Object for ArithStage {
    const NAME: &str = "Arith Stage";
    const GUID: u32 = 0x7FA0_0040;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl ArithStage {
    #[bhav(id = 4300, label = "Store", locals = 0)]
    fn store(&mut self, #[temp(0)] x: i16) -> bool {
        self.out1 = x;
        return true;
    }

    #[bhav(id = 4301, label = "CallClean", locals = 0)]
    fn call_clean(&mut self) {
        self.val = 10;
        self.store(self.val - 3)?;
    }

    #[bhav(id = 4302, label = "CallTempAlias")]
    fn call_temp_alias(&mut self) {
        self.store(temp[1] + temp[0])?;
        self.out2 = self.out1;
    }
}
"#;
    let compiled = compile_named("arith_stage.antics", src);
    let air = air_of("arith_stage.antics", src);
    assert_eq!(
        compiled.behaviors[&4301].locals, 0,
        "single-arg in-place arith staging must use 0 locals when layout is not observable:\n{air}"
    );
    let (s1, a1, _) = run_tree_in_vm(&compiled, 4301, [0; 8]);
    assert!(s1);
    assert_eq!(a1[1], 7, "10 - 3 must stage directly into temp[0]");

    let (s2, a2, _) = run_tree_in_vm(&compiled, 4302, [5, 13, 0, 0, 0, 0, 0, 0]);
    assert!(s2);
    assert_eq!(
        a2[2], 18,
        "temp[1] + temp[0] must snapshot safely and produce 18"
    );
}

#[test]
fn lifter_stage1_folds_extern_private_params_value_returns_and_expressions() {
    let src = r#"struct Stage1Lift {
    x: i16,
    y: i16,
    res: i16,
}

impl Default for Stage1Lift {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            res: 0,
        }
    }
}

impl Object for Stage1Lift {
    const NAME: &str = "Stage1 Lift";
    const GUID: u32 = 0x7FA0_0050;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl Stage1Lift {
    extern mod semi_globals {
        #[id(8192)]
        fn helper_ext() -> bool;
    }

    #[bhav(id = 4300, label = "Caller")]
    fn caller(&mut self) {
        // 1B: extern temp param inference + call-site folding
        temp[0] = self.x;
        semi_globals::helper_ext()?;
        // 1C: private temp param inference + call-site folding
        temp[1] = self.y;
        self.use_y()?;
        // 1D: private value-returning helper folding
        self.compute_val()?;
        self.res = temp[0];
        // 1E: compound arithmetic chain & if/else expression folding
        temp[2] = self.x;
        temp[2] += 4;
        temp[2] *= 2;
        if self.x > 0 {
            temp[3] = 10;
        } else {
            temp[3] = 20;
        }
    }

    #[bhav(id = 4301, label = "UseY")]
    fn use_y(&mut self) -> bool {
        self.x = temp[1];
        return true;
    }

    #[bhav(id = 4302, label = "ComputeVal")]
    fn compute_val(&self) -> bool {
        if self.x == 0 {
            return false;
        }
        temp[0] = self.x;
        return true;
    }

    // Uncalled private tree reading temp[0] must NOT gain speculative #[temp(0)] params.
    #[bhav(id = 4303, label = "Uncalled")]
    fn uncalled(&mut self) {
        if temp[0] == 5 {
            self.y = 1;
        }
    }
}
"#;
    let compiled = compile_named("stage1_src.antics", src);
    let iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift");
    let lifted = &report.source;

    assert!(
        lifted.contains("#[temp(0)] arg_0: i16"),
        "expected extern #[temp(0)] inference:\n{lifted}"
    );
    assert!(
        lifted.contains("semi_globals::semi_global_8192(self.attr_0)?;"),
        "expected extern call-site folding:\n{lifted}"
    );
    assert!(
        lifted.contains("fn use_y(&mut self, #[temp(1)] t1: i16)"),
        "expected private #[temp(1)] inference:\n{lifted}"
    );
    assert!(
        lifted.contains("self.use_y(self.attr_1)?;"),
        "expected private call-site folding:\n{lifted}"
    );
    assert!(
        lifted.contains("#[ret(temp = 0)]") && lifted.contains("-> Option<i16>"),
        "expected private #[ret(temp = 0)] -> Option<i16>:\n{lifted}"
    );
    assert!(
        lifted.contains("self.attr_2 = self.compute_val()?;"),
        "expected value-return call-site folding:\n{lifted}"
    );
    assert!(
        lifted.contains("temp[2] = (self.attr_0 + 4) * 2;"),
        "expected compound arithmetic folding:\n{lifted}"
    );
    assert!(
        lifted.contains("temp[3] = if self.attr_0 > 0 { 10 } else { 20 };"),
        "expected if/else temp-assign folding:\n{lifted}"
    );
    assert!(
        lifted.contains("fn uncalled(&mut self) {"),
        "uncalled private tree must not get speculative temp params:\n{lifted}"
    );
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical)),
        "Stage 1 must keep every tree Identical: {:#?}",
        report.trees
    );
    check_fmt_and_lint("stage1_lifted.antics", lifted);
}

#[test]
fn lifter_stage2_behavioral_eliminates_dead_temps_and_preserves_live_out_temps() {
    let src = r#"struct Stage2Lift {
    a: i16,
    b: i16,
    c: i16,
}

impl Default for Stage2Lift {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
            c: 0,
        }
    }
}

impl Object for Stage2Lift {
    const NAME: &str = "Stage2 Lift";
    const GUID: u32 = 0x7FA0_0060;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl Stage2Lift {
    // Every dead temp[0] / temp[1] is overwritten before return. A non-linear raw node order
    // makes behavioral mode produce an `Equivalent` (non-`Identical`) tree so Stage 2
    // (`behavioral_zero_temp`) eliminates the dead temps while preserving live-out
    // `temp[0]`/`temp[1]` under unchanged `verify/live.rs`!
    #[bhav(id = 4300, label = "DeadTemps", locals = 1)]
    fn dead_temps(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] > 1) -> true: @n1, false: @n2;
            @n1:
            expr(temp[0] := my.attr[0]) -> true: @n3, false: error;
            @n2:
            expr(my.attr[0] := 2) -> true: @n1, false: error;
            @n3:
            expr(temp[0] == 0) -> true: @n4, false: @n5;
            @n4:
            expr(my.attr[0] := 1) -> true: @n5, false: error;
            @n5:
            expr(temp[1] := my.attr[0]) -> true: @n6, false: error;
            @n6:
            expr(my.attr[1] := temp[1]) -> true: @n7, false: error;
            @n7:
            expr(my.attr[2] := temp[1]) -> true: @n8, false: error;
            @n8:
            expr(temp[0] := 7) -> true: @n9, false: error;
            @n9:
            expr(temp[1] := 8) -> true: true, false: error;
        }
    }
}
"#;
    let compiled = compile_named("stage2_src.antics", src);
    let iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");

    // Strict mode keeps dead temps byte-identically (never mutates BHAV semantics).
    let strict = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("strict");
    assert!(
        strict
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "strict mode must be Identical/Equivalent: {:#?}",
        strict.trees
    );
    assert!(
        // Named (v3.1 Wave 4B), a store is still a store.
        strict
            .source
            .contains("#[temp(0)]\n        let value = self.attr_0;")
            && strict
                .source
                .contains("#[temp(1)]\n        let value_1 = self.attr_0;"),
        "strict mode must preserve dead temp assignments:\n{}",
        strict.source
    );

    // Behavioral mode eliminates the dead intra-tree temp live ranges and keeps live-out writes!
    let beh = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("beh");
    assert!(
        beh.source.contains("if self.attr_0 == 0"),
        "expected dead single-use temp[0] condition folding in behavioral mode:\n{}",
        beh.source
    );
    assert!(
        beh.source.contains("let tmp_1 = self.attr_0;")
            && beh.source.contains("self.attr_1 = tmp_1;")
            && beh.source.contains("self.attr_2 = tmp_1;"),
        "expected multi-use dead temp[1] local promotion in behavioral mode:\n{}",
        beh.source
    );
    assert!(
        beh.source.contains("temp[0] = 7;") && beh.source.contains("temp[1] = 8;"),
        "live-out temps must be preserved in Phase 1:\n{}",
        beh.source
    );
    assert!(
        beh.trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "behavioral mode must verify Identical/Equivalent: {:#?}",
        beh.trees
    );
    check_fmt_and_lint("stage2_lifted.antics", &beh.source);
}

#[test]
fn in_place_temp_if_and_match_preserve_self_referencing_arms_in_vm() {
    let src = r#"struct TempIfMatchAlias {
    out_add: i16,
    out_bool: i16,
    out_match: i16,
}

impl Default for TempIfMatchAlias {
    fn default() -> Self {
        Self {
            out_add: 0,
            out_bool: 0,
            out_match: 0,
        }
    }
}

impl Object for TempIfMatchAlias {
    const NAME: &str = "Temp If Match Alias";
    const GUID: u32 = 0x7FA0_0070;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl TempIfMatchAlias {
    #[bhav(id = 4300, label = "Eval")]
    fn eval(&mut self) {
        temp[0] = 7;
        temp[0] = if temp[0] > 0 { 1 + temp[0] } else { 0 };
        self.out_add = temp[0];

        temp[1] = 1;
        temp[1] = if temp[1] > 0 {
            if temp[1] == 1 {
                1
            } else {
                0
            }
        } else {
            0
        };
        self.out_bool = temp[1];

        temp[2] = 5;
        temp[2] = match temp[2] {
            5 => 10 + temp[2],
            _ => 0,
        };
        self.out_match = temp[2];
    }

    #[bhav(id = 4301, label = "BoolArm")]
    #[ret(temp = 0)]
    fn bool_arm(&self) -> bool {
        return if temp[0] > 0 { temp[0] == 7 } else { false };
    }
}
"#;
    let compiled = compile_named("temp_if_match_alias.antics", src);
    let (ok, attrs, _) = run_tree_in_vm(&compiled, 4300, [0; 8]);
    assert!(ok);
    assert_eq!(attrs[0], 8, "1 + temp[0] must evaluate to 8, not 2");
    assert_eq!(attrs[1], 1, "nested if reading temp[1] must evaluate to 1");
    assert_eq!(attrs[2], 15, "10 + temp[2] must evaluate to 15, not 20");

    let (ok_b, _, temps_b) = run_tree_in_vm(&compiled, 4301, [7, 0, 0, 0, 0, 0, 0, 0]);
    assert!(ok_b);
    assert_eq!(
        temps_b[0], 1,
        "return if temp[0] > 0 {{ temp[0] == 7 }} must not zero temp[0] before comparing"
    );
    let (ok_b2, _, temps_b2) = run_tree_in_vm(&compiled, 4301, [4, 0, 0, 0, 0, 0, 0, 0]);
    assert!(ok_b2);
    assert_eq!(temps_b2[0], 0);
}

#[test]
fn round1_review_regressions() {
    // H1: Observable layout / frame words (`raw` numbered branch targets, `$Local:0` dialog,
    // `kind = 4` indexed trees, `keep_layout`) must fall back to the copying form instead of
    // staging single-arg arith/if/match or `temp[k] = if/match` in place.
    let copy_raw = r#"struct CopyRaw {
    n: i16,
}

impl Default for CopyRaw {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for CopyRaw {
    const NAME: &str = "Copy Raw";
    const GUID: u32 = 0x7FA0_0080;

    #[id(4096)]
    fn init(&self) {}
}

impl CopyRaw {
    #[bhav(id = 4300, label = "Sink")]
    fn sink(&mut self, #[temp(0)] x: i16) -> bool {
        self.n = x;
        return true;
    }

    #[bhav(id = 4301, label = "RawTarget")]
    fn raw_target(&mut self) {
        raw { random(temp[2], 1) -> true: 3, false: 3; }
        self.sink(self.n + 1)?;
    }

    #[bhav(id = 4302, label = "Indexed", kind = 4)]
    fn indexed(&mut self) {
        self.sink(
            if self.n > 0 { 1 } else { 2 })?;
    }
}
"#;
    let air_raw = air_of("copy_raw.antics", copy_raw);
    assert!(
        air_raw.contains("let __arith_"),
        "raw numbered targets must trigger copy_staging for single-arg arith:\n{air_raw}"
    );
    assert!(
        air_raw.contains("let __ifv_"),
        "indexed kind=4 tree must trigger copy_staging for single-arg if:\n{air_raw}"
    );

    let copy_dialog = r#"struct CopyDialog {
    n: i16,
}

impl Default for CopyDialog {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for CopyDialog {
    const NAME: &str = "Copy Dialog";
    const GUID: u32 = 0x7FA0_0081;

    #[id(4096)]
    fn init(&self) {}
}

impl CopyDialog {
    #[bhav(id = 4300, label = "Sink")]
    fn sink(&mut self, #[temp(0)] x: i16) -> bool {
        self.n = x;
        return true;
    }

    #[bhav(id = 4301, label = "Show")]
    fn show(&mut self) {
        self.sink(self.n + 1)?;
        let shown = 7;
        let _ = Dialog::ok("T", "Value: $Local:0").show();
        self.n = shown;
    }
}
"#;
    let air_dlg = air_of("copy_dialog.antics", copy_dialog);
    assert!(
        air_dlg.contains("let __arith_"),
        "$Local:0 dialog must trigger copy_staging so local indices stay unchanged:\n{air_dlg}"
    );

    // L1: `return temp[0];` elides redundant self-store in normal trees, but keeps it when
    // `global[34]` is read (or in `copy_staging` objects / functionals).
    let ret_normal = r#"struct RetNormal {
    x: i16,
}

impl Default for RetNormal {
    fn default() -> Self {
        Self {
            x: 0,
        }
    }
}

impl Object for RetNormal {
    const NAME: &str = "Ret Normal";
    const GUID: u32 = 0x7FA0_0082;

    #[id(4096)]
    fn init(&mut self) {
        self.x = self.pass();
    }
}

impl RetNormal {
    #[bhav(id = 4300, label = "Pass", locals = 0)]
    #[ret(temp = 0)]
    fn pass(&self) -> i16 {
        return temp[0];
    }
}
"#;
    let air_ret_normal = air_of("ret_normal.antics", ret_normal);
    assert!(
        !air_ret_normal.contains("temp[0] := temp[0];"),
        "normal #[ret(temp = 0)] should elide redundant temp[0] := temp[0]:\n{air_ret_normal}"
    );

    let ret_g34 = r#"struct RetG34 {
    x: i16,
}

impl Default for RetG34 {
    fn default() -> Self {
        Self {
            x: 0,
        }
    }
}

impl Object for RetG34 {
    const NAME: &str = "Ret G34";
    const GUID: u32 = 0x7FA0_0083;

    #[id(4096)]
    fn init(&mut self, world: &World) {
        self.x = global[34];
        self.x = self.pass();
    }
}

impl RetG34 {
    #[bhav(id = 4300, label = "Pass", locals = 0)]
    #[ret(temp = 0)]
    fn pass(&self) -> i16 {
        return temp[0];
    }
}
"#;
    let air_ret_g34 = air_of("ret_g34.antics", ret_g34);
    assert!(
        air_ret_g34.contains("temp[0] := temp[0];"),
        "global[34]-reading object must preserve final temp[0] := temp[0] store:\n{air_ret_g34}"
    );

    // L2: `Inventory` unknown modifier diagnostic lists valid modifiers.
    expect_err_named(
        "inv_unknown_arg.antics",
        r#"#[derive(Default)]
struct BadInv {}

impl Object for BadInv {
    const NAME: &str = "Bad Inv";
    const GUID: u32 = 0x7FA0_0084;

    fn init(&mut self) {
        let _ = Inventory::new(0, 0, 0).args([1]).run();
    }
}
"#,
        "unknown Inventory modifier",
    );

    // Conditional / match / cast handles aliasing `self` must NOT bypass `&self` enforcement.
    expect_err_named(
        "if_self_alias.antics",
        r#"struct AliasIf {
    n: i16,
}

impl Default for AliasIf {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for AliasIf {
    const NAME: &str = "Alias If";
    const GUID: u32 = 0x7FA0_0085;

    fn init(&self) {
        temp[0] = if self.n > 0 { self.id } else { stack_obj };
        stack_obj = temp[0];
        stack_obj.attr[0] = 1;
    }
}
"#,
        "&self",
    );
    expect_err_named(
        "match_self_alias.antics",
        r#"struct AliasMatch {
    n: i16,
}

impl Default for AliasMatch {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for AliasMatch {
    const NAME: &str = "Alias Match";
    const GUID: u32 = 0x7FA0_0086;

    fn init(&self) {
        let h = match self.n {
            0 => self.id,
            _ => stack_obj
        };
        stack_obj = h;
        stack_obj.attr[0] = 1;
    }
}
"#,
        "&self",
    );

    // Boolean return arm with a potentially-faulting read must NOT zero `temp[0]` before reading.
    let bool_fault = r#"struct BoolFault {
    n: i16,
}

impl Default for BoolFault {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for BoolFault {
    const NAME: &str = "Bool Fault";
    const GUID: u32 = 0x7FA0_0087;

    #[id(4096)] fn init(&self) {}
}

impl BoolFault {
    #[bhav(id = 4300, label = "Check")]
    #[ret(temp = 0)]
    fn check(&self) -> bool {
        return if self.n > 0 { stack_obj.attr[0] == 1 } else { false };
    }
}
"#;
    let air_bf = air_of("bool_fault.antics", bool_fault);
    assert!(
        !air_bf.contains("temp[0] := 0;\n        if stack.attr[0] == 1"),
        "faulting bool arm must not zero temp[0] before reading stack.attr[0]:\n{air_bf}"
    );

    // Builtin temp staging must evaluate a faulting earlier operand before snapshotting a later one.
    let order_src = r#"#[derive(Default)]
struct StageOrder {}

impl Object for StageOrder {
    const NAME: &str = "Stage Order";
    const GUID: u32 = 0x7FA0_0088;

    #[id(4096)]
    fn init(&mut self) {
        let _ = generic_call(7, [stack_obj.attr[0], temp[0]]);
    }
}
"#;
    let air_order = air_of("stage_order.antics", order_src);
    let pos_stack = air_order
        .find("stack.attr[0]")
        .expect("expected stack.attr[0] read");
    let pos_temp = air_order
        .find("= temp[0]")
        .expect("expected temp[0] snapshot");
    assert!(
        pos_stack < pos_temp,
        "stack_obj.attr[0] must be evaluated before temp[0] snapshot:\n{air_order}"
    );
}

#[test]
fn round2_review_regressions() {
    // M1: ObjectSelf `&self` must reject `stack_obj`-mutating primitives after `stack_obj = self`.
    expect_err_named(
        "object_self_notify_stack_obj.antics",
        r#"#[derive(Default)]
struct AliasPrimNotify {}

impl Object for AliasPrimNotify {
    const NAME: &str = "Alias Prim Notify";
    const GUID: u32 = 0x7FA0_0090;

    fn init(&self) {
        stack_obj = self;
        notify_out_of_idle();
    }
}
"#,
        "&self",
    );
    expect_err_named(
        "object_self_refresh_stack_obj.antics",
        r#"#[derive(Default)]
struct AliasPrimRefresh {}

impl Object for AliasPrimRefresh {
    const NAME: &str = "Alias Prim Refresh";
    const GUID: u32 = 0x7FA0_0091;

    fn init(&self) {
        stack_obj = self;
        refresh(1, 0);
    }
}
"#,
        "&self",
    );

    // M2 & M3: Behavioral lifter preserves `distance_to` temp clobber and `for` range temp reads
    // while still compiling cleanly and verifying Equivalent/Identical.
    let src = r#"struct LivenessEdgeCases {
    a: i16,
    b: i16,
    c: i16,
}

impl Default for LivenessEdgeCases {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
            c: 0,
        }
    }
}

impl Object for LivenessEdgeCases {
    const NAME: &str = "Liveness Edge Cases";
    const GUID: u32 = 0x7FA0_0092;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&self) {}

    #[id(4097)]
    fn run(&self) {
        loop {
            sleep(1);
        }
    }
}

impl LivenessEdgeCases {
    #[bhav(id = 4300, label = "Dist Clobber")]
    fn dist_clobber(&mut self) {
        temp[0] = self.a;
        self.b = distance_to(stack_obj);
        self.c = temp[0];
        temp[0] = 0;
    }

    #[bhav(id = 4301, label = "For Bound Temp")]
    fn for_bound_temp(&mut self) {
        temp[0] = self.a;
        for _ in 0..temp[0] {
            self.b += 1;
        }
        temp[0] = 0;
    }
}
"#;
    let compiled = compile_named("liveness_edges.antics", src);
    let iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");
    let beh = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("behavioral lift succeeds");
    assert!(
        beh.trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "expected Identical/Equivalent trees: {:#?}",
        beh.trees
    );
    check_fmt_and_lint("liveness_edges_lifted.antics", &beh.source);

    // ObjectSelf `stack_obj = self.id` / `set_to_next` + `stack_obj` mutation / inherit call
    // must lift with `&mut self` and zero `raw { }` fallback.
    let obj_stack_src = r#"struct ObjectSelfStackLift {
    a: i16,
}

impl Default for ObjectSelfStackLift {
    fn default() -> Self {
        Self {
            a: 0,
        }
    }
}

impl Object for ObjectSelfStackLift {
    const NAME: &str = "ObjectSelf Stack Lift";
    const GUID: u32 = 0x7FA0_0093;
    const PRICE: u16 = 50;

    #[id(4096)]
    fn init(&mut self) {
        stack_obj = self.id;
        stack_obj.attr[0] = 1;
    }

    #[id(4097)]
    fn run(&mut self, lot: &Lot) {
        stack_obj = 0;
        while SetToNext::all().step(&mut stack_obj) {
            stack_obj.refresh(0);
        }
    }

    #[id(4098)]
    fn reset(&mut self) {
        stack_obj = self.id;
        helper_mut_stack(me);
    }
}

impl ObjectSelfStackLift {
    #[bhav(id = 4300, label = "Mut Stack")]
    fn helper_mut_stack(me: &mut Actor) {
        stack_obj.attr[0] = 2;
    }
}
"#;
    let obj_stack_compiled = compile_named("obj_stack_lift.antics", obj_stack_src);
    let obj_stack_iff = Iff::parse(obj_stack_compiled.iff_bytes.clone()).expect("parse iff");
    let obj_stack_lifted = decompile_iff_to_v2_report(
        &obj_stack_iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("object-self stack lift succeeds");
    assert!(
        !obj_stack_lifted.source.contains("raw {"),
        "expected zero raw fallback for ObjectSelf stack_obj mutations:\n{}",
        obj_stack_lifted.source
    );
    assert!(
        obj_stack_lifted.source.contains("fn init(&mut self)")
            && obj_stack_lifted
                .source
                .contains("fn run(&mut self, lot: &Lot)")
            && obj_stack_lifted.source.contains("fn reset(&mut self)"),
        "expected &mut self on all three hooks:\n{}",
        obj_stack_lifted.source
    );
    check_fmt_and_lint("obj_stack_lifted.antics", &obj_stack_lifted.source);
}
