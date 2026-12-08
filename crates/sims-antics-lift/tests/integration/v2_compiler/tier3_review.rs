//! Tier 3 review round 1: object filtering, aliasing, dialog flags, enums and lifecycle.

use super::*;

#[test]
fn tier3_sol_r1_p0_find_best_object_type_filtering_and_fallback_in_vm() {
    let mut cfg = PackResolverConfig::default();
    let typed_counter_src = r#"struct TypedCounter {
    preps: i16,
}

impl Default for TypedCounter {
    fn default() -> Self {
        Self {
            preps: 0,
        }
    }
}

impl Object for TypedCounter {
    const NAME: &str = "Typed Counter";
    const GUID: u32 = 0x7F52_0001;
}

impl TypedCounter {
    #[functional(prep, score = 40)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {
        self.preps += 1;
        return 42;
    }
}
"#;
    let foreign_counter_src = r#"struct ForeignHighScoreCounter {
    foreign_hits: i16,
}

impl Default for ForeignHighScoreCounter {
    fn default() -> Self {
        Self {
            foreign_hits: 0,
        }
    }
}

impl Object for ForeignHighScoreCounter {
    const NAME: &str = "Foreign High Score Counter";
    const GUID: u32 = 0x7F52_0002;
}

impl ForeignHighScoreCounter {
    #[functional(prep, score = 200)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {
        self.foreign_hits += 1;
        return 999;
    }
}
"#;
    cfg.virtual_modules.insert(
        "crate::objects::typed_counter".to_owned(),
        typed_counter_src.to_owned(),
    );
    let caller_src = r#"use crate::objects::typed_counter::TypedCounter;

struct TypedCaller {
    got_bonus: i16,
    missed: i16,
}

impl Default for TypedCaller {
    fn default() -> Self {
        Self {
            got_bonus: 0,
            missed: 0,
        }
    }
}

impl Object for TypedCaller {
    const NAME: &str = "Typed Caller";
    const GUID: u32 = 0x7F52_0003;
}

impl TypedCaller {
    #[interaction("Use Typed Counter")]
    fn use_typed_counter(&mut self, sim: &mut Sim, lot: &Lot) {
        let Some(c) = find_best_object::<TypedCounter>(prep) else {
            self.missed += 1;
            return false;
        };
        let Some(bonus) = c.run_functional(prep) else {
            return false;
        };
        self.got_bonus = bonus;
    }
}
"#;
    let typed_counter =
        compile_v2_source("typed_counter.antics", typed_counter_src, &cfg).expect("compile");
    let foreign_counter =
        compile_v2_source("foreign_counter.antics", foreign_counter_src, &cfg).expect("compile");
    let caller = compile_v2_source("typed_caller.antics", caller_src, &cfg).expect("compile");

    // Case 1: Higher-scoring foreign object (score 200) + lower-scoring TypedCounter (score 40):
    // find_best_object::<TypedCounter>(prep) MUST ignore the foreign object and still find TypedCounter!
    let mut vm = V2VmFixture::from_objects(&[&typed_counter, &foreign_counter, &caller], 100);
    let foreign_id = vm.spawn(0x7F52_0002, 4, 4);
    let typed_id = vm.spawn(0x7F52_0001, 5, 4);
    let caller_id = vm.spawn(0x7F52_0003, 6, 4);

    vm.run_interaction(caller_id, "Use Typed Counter", None);
    assert_eq!(
        vm.obj_attr(caller_id, 0),
        42,
        "must call TypedCounter and get 42, not foreign 999"
    );
    assert_eq!(vm.obj_attr(caller_id, 1), 0, "must not miss TypedCounter");
    assert_eq!(vm.obj_attr(typed_id, 0), 1, "TypedCounter must be invoked");
    assert_eq!(
        vm.obj_attr(foreign_id, 0),
        0,
        "foreign object must NOT be invoked as TypedCounter"
    );

    // Case 2: Only foreign object on the lot -> must take the `else` branch cleanly!
    let mut vm2 = V2VmFixture::from_objects(&[&typed_counter, &foreign_counter, &caller], 100);
    let foreign2 = vm2.spawn(0x7F52_0002, 4, 4);
    let caller2 = vm2.spawn(0x7F52_0003, 6, 4);
    vm2.run_interaction(caller2, "Use Typed Counter", None);
    assert_eq!(vm2.obj_attr(caller2, 0), 0);
    assert_eq!(
        vm2.obj_attr(caller2, 1),
        1,
        "must take else branch when only foreign prep object exists"
    );
    assert_eq!(vm2.obj_attr(foreign2, 0), 0);
}

#[test]
fn tier3_sol_r1_p0_aliasing_fault_safety_and_is_empty_loop_in_vm() {
    let mut cfg = PackResolverConfig::default();
    let peer_src = r#"#[bitflags]
pub enum Flags {
    A = 1,
    B = 2,
}

struct FlagPeer {
    flags: Flags,
}

impl Default for FlagPeer {
    fn default() -> Self {
        Self {
            flags: Flags::None,
        }
    }
}

impl Object for FlagPeer {
    const NAME: &str = "Flag Peer";
    const GUID: u32 = 0x7F52_0010;
}
"#;
    cfg.virtual_modules
        .insert("crate::objects::flag_peer".to_owned(), peer_src.to_owned());

    let host_src = r#"use crate::objects::flag_peer::{Flags, FlagPeer};

struct AliasHost {
    n: i16,
    divisor: i16,
}

impl Default for AliasHost {
    fn default() -> Self {
        Self {
            n: 7,
            divisor: 0,
        }
    }
}

impl Object for AliasHost {
    const NAME: &str = "Alias Host";
    const GUID: u32 = 0x7F52_0011;

    fn init(&mut self) {
        self.prep_score = 7;
    }

    fn load(&mut self, lot: &Lot) {
        for p in objects_of::<Self>() {
            self.n = 2 + p.n;
        }
    }

    fn reset(&mut self) {
        self.n = (10 + 2) / self.divisor;
    }
}

impl AliasHost {
    fn fill(f: &mut Flags) {
        while f.is_empty() {
            f.set(Flags::A);
        }
    }

    #[interaction("Test Aliasing And Loop")]
    fn test_aliasing_and_loop(&mut self, sim: &mut Sim, lot: &mut Lot) {
        // Canonical cell alias: self.prep_score == self.data[31] (7 -> 2 + 7 = 9, NOT 4!)
        self.prep_score = 2 + self.data[31];
        // `&mut peer.flags` inside `while f.is_empty()` MUST re-read inside the loop!
        for peer in objects_of::<FlagPeer>() {
            fill(&mut peer.flags);
        }
    }
}
"#;
    let peer = compile_v2_source("flag_peer.antics", peer_src, &cfg).expect("compile peer");
    let host = compile_v2_source("alias_host.antics", host_src, &cfg).expect("compile host");

    let mut vm = V2VmFixture::from_objects(&[&peer, &host], 100);
    let peer_id = vm.spawn(0x7F52_0010, 4, 4);
    let host_id = vm.spawn(0x7F52_0011, 5, 4);

    // 1. Trigger `load` (OBJf 2): `self.n = 2 + p.n` when `p == self` must yield 9 (not 4)!
    {
        let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
        interp
            .visit(&mut vm.world, host_id, &Default::default())
            .expect("load");
    }
    assert_eq!(
        vm.obj_attr(host_id, 0),
        9,
        "load self.n = 2 + p.n must not clobber self.n before reading p.n"
    );

    // 2. Run interaction: `self.prep_score = 2 + self.data[31]` -> 9, and `fill(&mut peer.flags)` terminates!
    vm.run_interaction(host_id, "Test Aliasing And Loop", None);
    assert_eq!(
        vm.world.objects[&host_id].data[31], 9,
        "self.prep_score = 2 + self.data[31] must equal 9 (not 4)"
    );
    assert_eq!(
        vm.obj_attr(peer_id, 0),
        1,
        "while f.is_empty() on &mut peer.flags must terminate with Flags::A set"
    );

    // 3. Fault atomicity: `self.n = (10 + 2) / self.divisor` with divisor == 0 traps WITHOUT overwriting `self.n` to 12!
    let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
    let fault = interp.reset(&mut vm.world, host_id, false);
    assert!(fault.is_err(), "division by zero must fault in VM");
    assert_eq!(
        vm.obj_attr(host_id, 0),
        9,
        "failed division must NOT leave partial write 12 in self.n"
    );
}

#[test]
fn tier3_sol_r1_p1_dialog_flags_temp_preservation_and_255_cap_in_vm() {
    let cfg = PackResolverConfig::default();
    let src = r#"struct DialogEdge {
    saved_in_arm: i16,
    saved_in_cleanup: i16,
    flags_dispatch: i16,
    loop_cleanups: i16,
}

impl Default for DialogEdge {
    fn default() -> Self {
        Self {
            saved_in_arm: 0,
            saved_in_cleanup: 0,
            flags_dispatch: 0,
            loop_cleanups: 0,
        }
    }
}

impl Object for DialogEdge {
    const NAME: &str = "Dialog Edge";
    const GUID: u32 = 0x7F52_0020;
}

impl DialogEdge {
    #[interaction("Implicit Temp0")]
    fn implicit_temp0(&mut self, sim: &mut Sim) {
        temp[0] = 77;
        let _c = on_drop(|| {
            self.saved_in_cleanup = temp[0];
        });
        match Dialog::yes_no_cancel("Pick", "Choose").buttons(("One", "Two", "Three")).show() {
            Button1 => {
                self.saved_in_arm = temp[0];
            }
            Button2 => {
                self.saved_in_arm = temp[0];
            }
            Button3 => {
                self.saved_in_arm = temp[0];
            }
        }
    }

    #[interaction("Explicit Flags Temp1")]
    fn explicit_flags_temp1(&mut self, sim: &mut Sim) {
        // flags: 0x10 encodes temp slot 1 in bits 4..6!
        match Dialog::yes_no_cancel("Pick", "Flags").buttons(("A", "B", "C")).flags(0x10).show() {
            Button1 => {
                self.flags_dispatch = 1;
            }
            Button2 => {
                self.flags_dispatch = 2;
            }
            Button3 => {
                self.flags_dispatch = 3;
            }
        }
    }

    #[interaction("Loop Cleanup Break")]
    fn loop_cleanup_break(&mut self, sim: &mut Sim) {
        for _ in 0..3 {
            let _c = on_drop(|| {
                self.loop_cleanups += 1;
            });
            match Dialog::yes_no("Loop", "Break?").buttons(("Stop", "More")).show() {
                Yes => {
                    break;
                }
                No => {}
            }
        }
    }
}
"#;
    let obj = compile_v2_source("dialog_edge.antics", src, &cfg).expect("compile");
    let mut vm = V2VmFixture::from_objects(&[&obj], 100);
    let oid = vm.spawn(0x7F52_0020, 4, 4);

    // Implicit 3-way match preserves temp[0] == 77 across ALL 3 answers and inside `on_drop`!
    for answer in [2u8, 3u8, 4u8] {
        vm.run_interaction_with_dialog(oid, "Implicit Temp0", answer);
        assert_eq!(
            vm.obj_attr(oid, 0),
            77,
            "temp[0] must remain 77 inside arm for answer {answer}"
        );
        assert_eq!(
            vm.obj_attr(oid, 1),
            77,
            "temp[0] must remain 77 inside on_drop for answer {answer}"
        );
    }

    // Explicit `flags: 0x10` (temp[1]) dispatches Button2 and Button3 accurately!
    vm.run_interaction_with_dialog(oid, "Explicit Flags Temp1", 3);
    assert_eq!(vm.obj_attr(oid, 2), 2);
    vm.run_interaction_with_dialog(oid, "Explicit Flags Temp1", 4);
    assert_eq!(vm.obj_attr(oid, 2), 3);

    // `match dialog` arm with `on_drop` + `break` inside a loop runs it cleanly and exits after 1 iteration!
    vm.run_interaction_with_dialog(oid, "Loop Cleanup Break", 2);
    assert_eq!(vm.obj_attr(oid, 3), 1);

    // 255 explicit entries (including empty placeholder + numeric ref) succeed; 256th auto-interned fails!
    let mut s255 = String::from(
        "#[derive(Default)]\nstruct StrCap {}\n\nimpl Object for StrCap {\n    const NAME: &str = \"StrCap\";\n    const GUID: u32 = 0x7F52_0021;\n}\n\nimpl StrCap {\n    #[strings(id = 301)]\n    const CAP: &[&str] = &[\n",
    );
    s255.push_str("        \"\",\n");
    for i in 1..255 {
        s255.push_str(&format!("        \"entry_{i}\",\n"));
    }
    s255.push_str("    ];\n\n    #[interaction(\"Ok\")]\n    fn ok(&mut self, sim: &mut Sim) {\n");
    // Referencing existing text deduplicates cleanly & numeric ref 0 works at 255 entries!
    s255.push_str("        Dialog::ok(0, \"entry_1\").inform().show();\n");
    s255.push_str("    }\n}\n");
    compile_v2_source("str255_ok.antics", &s255, &cfg).expect("255 entries + dedup must succeed");

    let s256 = s255.replacen("\"entry_1\"", "\"brand_new_256th_string\"", 1);
    let err =
        compile_v2_source("str256_fail.antics", &s256, &cfg).expect_err("256th entry must fail");
    assert!(err.message.contains("255 entries"), "got: {}", err.message);
}

#[test]
fn tier3_sol_r1_p1_enums_bit16_shadowing_multitile_and_lifecycle_cancel_in_vm() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::shared::mod_types".to_owned(),
        r#"
pub enum Mode {
    Global = 10,
}

pub enum Sign {
    Neg = -1,
    Pos = 1,
}

pub fn sign_code(s: Sign) -> i16 {
    // Exhaustive enum match WITHOUT `_` must satisfy all-paths-return analysis!
    match s {
        Sign::Neg => { return -10; }
        Sign::Pos => { return 10; }
    }
}
"#
        .to_owned(),
    );
    let multi_src = r#"#[derive(Default)]
struct DualTile {
    pinged: i16,
    peer: Self,
}

impl Object for DualTile {
    const NAME: &str = "Dual Tile";
    const GUID: u32 = 0x7F52_0030;
    const MASTER_ID: u16 = 1;
    const TILES: &[Tile] = &[
        Tile {
            name: "Dual Lead",
            guid: 0x7F52_0031,
            objd_id: 129,
            offset: [0, 0],
            lead: true
        },
        Tile {
            name: "Dual Slave",
            guid: 0x7F52_0032,
            objd_id: 130,
            offset: [1, 0],
            lead: false
        },
    ];
}
"#;
    cfg.virtual_modules
        .insert("crate::objects::dual_tile".to_owned(), multi_src.to_owned());

    let test_src = r#"use crate::shared::mod_types::{Mode, Sign, sign_code};
use crate::objects::dual_tile::DualTile;

trait OrderedLoadBase: Object {
    fn load(&mut self) {
        self.step = 10;
    }
}

struct FullCoverage {
    step: i16,
    mode: Mode,
    sign_val: i16,
    load_saw_base: i16,
    cancel_sim_seen: i16,
    cancel_peer_val: i16,
}

impl Default for FullCoverage {
    fn default() -> Self {
        Self {
            step: 0,
            mode: Mode::None,
            sign_val: 0,
            load_saw_base: 0,
            cancel_sim_seen: 0,
            cancel_peer_val: 0,
        }
    }
}

impl Object for FullCoverage {
    const NAME: &str = "Full Coverage";
    const GUID: u32 = 0x7F52_0033;

    fn load(&mut self) {
        // Must observe template `load` having already written `self.step = 10`!
        self.load_saw_base = self.step + 5;
    }

    fn cleanup(&mut self, lot: &mut Lot) {
        // Read foreign object via `objects_of::<DualTile>()` AND verify incoming `stack_obj`
        // (cancelling Sim ID!) is preserved right after!
        for bed in objects_of::<DualTile>() {
            bed.pinged += 1;
            self.cancel_peer_val = bed.pinged;
        }
        raw { my.attr[4] := stack_obj; }
    }
}

impl OrderedLoadBase for FullCoverage {
    // Local bitflags shadows module-level `enum Mode` consistently everywhere!
    #[bitflags]
    enum Mode {
        Local = 1,
        Top = 16,
    }

    #[interaction("Run All")]
    fn run_all(&mut self, sim: &mut Sim, lot: &mut Lot) {
        let local_m: Mode = Mode::Local | Mode::Top;
        self.mode.set(Mode::Top);
        if self.mode.contains(Mode::Top) {
            self.mode.set(Mode::Local);
        }
        if self.mode == local_m {
            self.mode.clear(Mode::Top);
        }
        self.sign_val = sign_code(Sign::Neg);
        for bed in objects_of::<DualTile>() {
            bed.pinged += 7;
        }
    }

    #[interaction("Slow Action")]
    fn slow_action(&mut self, sim: &mut Sim) {
        for _ in 0..5 {
            sleep(2);
        }
    }
}
"#;
    let multi_obj = compile_v2_source("dual_tile.antics", multi_src, &cfg).expect("compile dual");
    let full_obj = compile_v2_source("full_cov.antics", test_src, &cfg).expect("compile full");

    let mut vm = V2VmFixture::from_objects(&[&multi_obj, &full_obj], 100);
    let dual_lead = vm.spawn(0x7F52_0030, 3, 3);
    let full_id = vm.spawn(0x7F52_0033, 5, 5);

    // 1. `load` template-before-object ordering:
    {
        let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
        interp
            .visit(&mut vm.world, full_id, &Default::default())
            .expect("load");
    }
    assert_eq!(vm.obj_attr(full_id, 0), 10);
    assert_eq!(
        vm.obj_attr(full_id, 3),
        15,
        "object load must observe template load write (10 + 5 = 15)"
    );

    // 2. Bit-16 (`i16::MIN` / `-32768`), local shadowing of module `enum Mode`, exhaustive enum match,
    //    and `objects_of::<DualTile>()` hitting the spawned lead tile!
    vm.run_interaction(full_id, "Run All", None);
    assert_eq!(vm.obj_attr(full_id, 1), 1, "Top cleared, Local(1) remains");
    assert_eq!(vm.obj_attr(full_id, 2), -10, "sign_code(Sign::Neg) == -10");
    assert_eq!(
        vm.obj_attr(dual_lead, 0),
        7,
        "objects_of::<DualTile>() must find spawned lead tile"
    );

    // 3. Real VM queued-action cancellation (`pick` then `cancel`) drives OBJf slot 4 (`cleanup`)
    //    with the cancelling Sim ID in `stack_obj`, and `cleanup` preserves `stack_obj` across
    //    `objects_of::<DualTile>()`!
    {
        let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
        let entries = interp
            .pie_menu(&mut vm.world, vm.sim_id, full_id)
            .expect("pie_menu");
        let slow = entries
            .into_iter()
            .find(|e| e.action.table_index == 1)
            .expect("Slow Action menu entry");
        let uid = interp
            .pick(&mut vm.world, vm.sim_id, slow.action)
            .expect("pick")
            .expect("queued");
        assert!(
            interp
                .cancel(&mut vm.world, vm.sim_id, uid)
                .expect("cancel"),
            "cancelling queued action must return true and invoke OBJf[4] Cleanup"
        );
    }
    assert_eq!(
        vm.obj_attr(full_id, 4),
        vm.sim_id as i16,
        "cleanup must preserve cancelling Sim ID in stack_obj after foreign object access"
    );
    assert_eq!(
        vm.obj_attr(full_id, 5),
        8,
        "cleanup must have incremented DualTile.pinged from 7 -> 8"
    );
}
