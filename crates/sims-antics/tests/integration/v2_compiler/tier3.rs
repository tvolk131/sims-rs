//! Tier 3: `match`, enums and bitflags, placement, guards, lifecycle hooks, arithmetic and diagnostics.

use super::*;

#[test]
fn tier3_match_dialog_and_auto_interned_strings_in_vm() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source(
        "dialog_match_test.antics",
        r#"
object "Dialog Tester" {
    guid: 0x7F50_0001;
    state choice: i16 = 0;

    #[strings(id = 301, label = "ExistingDialogs")]
    const EXISTING_DIALOGS: &[&str] = &[
        "Dialog Tester",
    ];

    interaction "Three Way" {
        run(&mut self, sim) {
            match Dialog::yes_no_cancel("Dialog Tester", "Pick an option").buttons(("Alpha", "Beta", "Gamma")).icon_mode(1).show() {
                Button1 => { self.choice = 11; }
                Button2 => { self.choice = 22; }
                Button3 => { self.choice = 33; }
            }
        }
    }

    interaction "Two Way" {
        run(&mut self, sim) {
            match Dialog::yes_no("Dialog Tester", "Confirm action?").buttons(("Confirm", "Abort")).icon_mode(1).show() {
                Yes => { self.choice = 44; }
                No => { self.choice = 55; }
            }
        }
    }
}
"#,
        &cfg,
    )
    .expect("compile dialog tester");

    // Verify STR# 301 preserved explicit entry AND deduplicated "Dialog Tester" across all dialogs!
    let iff = Iff::parse(obj.iff_bytes.clone()).expect("parse iff");
    let str301 =
        StringTable::parse(iff.data(iff.get(b"STR#", 301).expect("STR# 301"))).expect("parse 301");
    let texts: Vec<&str> = str301.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "Dialog Tester",
            "Pick an option",
            "Alpha",
            "Beta",
            "Gamma",
            "Confirm action?",
            "Confirm",
            "Abort",
        ],
        "STR# 301 must preserve explicit entries first and deduplicate repeated inline strings"
    );

    let report = verify_object_safety(&obj).expect("verify safety");
    assert!(report.is_ok(), "{:?}", report.violations);

    // Execute all 5 button paths live in sims-vm!
    let mut vm = V2VmFixture::from_objects(&[&obj], 100);
    let oid = vm.spawn(0x7F50_0001, 4, 4);

    for (label, answer_status, expected) in [
        ("Three Way", 2u8, 11i16),
        ("Three Way", 3u8, 22i16),
        ("Three Way", 4u8, 33i16),
        ("Two Way", 2u8, 44i16),
        ("Two Way", 3u8, 55i16),
    ] {
        vm.run_interaction_with_dialog(oid, label, answer_status);
        assert_eq!(
            vm.obj_attr(oid, 0),
            expected,
            "{label} with dialog answer {answer_status} must set choice={expected}"
        );
    }
}

#[test]
fn tier3_enums_and_bitflags_with_1_based_bits_and_module_imports_in_vm() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::shared::types".to_owned(),
        r#"
pub enum Mode {
    Idle,
    Active = 5,
    Done,
}

pub bitflags Channels {
    Left = 1,
    Right = 2,
    Center = 3,
    Sub = 8,
}

pub fn enable_channel(ch: &mut Channels, bit: Channels) {
    ch.set(bit);
}

pub fn toggle_channel(ch: &mut Channels, bit: Channels) -> bool {
    if ch.contains(bit) {
        ch.clear(bit);
        return false;
    }
    ch.set(bit);
    return true;
}

pub fn next_mode(m: Mode) -> Mode {
    match m {
        Mode::Idle => { return Mode::Active; }
        Mode::Active => { return Mode::Done; }
        _ => { return Mode::Idle; }
    }
}
"#
        .to_owned(),
    );

    let src = r#"
use crate::shared::types::{Mode, Channels, enable_channel, toggle_channel, next_mode};

object "Typed Device" {
    guid: 0x7F50_0002;

    enum LocalStatus {
        Ok = 1,
        Warn = 2,
    }

    state mode: Mode = Mode::Idle;
    state channels: Channels = Channels::Left | Channels::Center;
    state status: LocalStatus = LocalStatus::Ok;
    state runtime_check: i16 = 0;

    interaction "Exercise Types" {
        run(&mut self, sim) {
            // Advance enum twice: Idle(0) -> Active(5) -> Done(6)
            self.mode = next_mode(self.mode);
            if self.mode == Mode::Active {
                self.mode = next_mode(self.mode);
            }
            if self.mode == Mode::Done {
                self.status = LocalStatus::Warn;
            }

            // Bitflags 1-based bits: starts with Left(bit1=1) | Center(bit3=4) = 5.
            // Clear Left (bit1 -> 4), set Sub (bit8=128 -> 132), enable Right via &mut state (bit2=2 -> 134).
            self.channels.clear(Channels::Left);
            self.channels.set(Channels::Sub);
            enable_channel(&mut self.channels, Channels::Right);

            // Toggle on a local `&mut Channels` exercises both set and clear branches cleanly.
            let mut scratch: Channels = Channels::Center;
            let first = toggle_channel(&mut scratch, Channels::Right);
            let second = toggle_channel(&mut scratch, Channels::Right);

            // Runtime mask variable + multi-bit contains / clear!
            let mask: Channels = Channels::Center | Channels::Sub;
            if first
                && !second
                && self.channels.contains(mask)
                && self.channels.contains(Channels::Right)
                && !self.channels.is_empty()
            {
                self.runtime_check = 1;
            }
        }
    }
}
"#;

    let expanded = sims_antics::v2::expand_v2_source_to_objects("typed_device.antics", src, &cfg)
        .expect("expand typed_device");
    let air = &expanded[0].air_source;
    // Verify single-bit constant flag ops emit compact 1-based SimAntics flag ops!
    assert!(
        air.contains("flag_clear 1") && air.contains("flag_set 8") && air.contains("flag_test 2"),
        "expected compact 1-based flag_set/flag_clear/flag_test in .air:\n{air}"
    );

    let obj = compile_v2_source("typed_device.antics", src, &cfg).expect("compile typed_device");
    let report = verify_object_safety(&obj).expect("verify");
    assert!(report.is_ok(), "{:?}", report.violations);

    let mut vm = V2VmFixture::from_objects(&[&obj], 100);
    let oid = vm.spawn(0x7F50_0002, 4, 4);
    // Initial states: mode=0, channels=1|4=5, status=1
    assert_eq!(vm.obj_attr(oid, 0), 0);
    assert_eq!(vm.obj_attr(oid, 1), 5);
    assert_eq!(vm.obj_attr(oid, 2), 1);

    vm.run_interaction(oid, "Exercise Types", None);
    assert_eq!(vm.obj_attr(oid, 0), 6, "Mode::Done == 6");
    assert_eq!(
        vm.obj_attr(oid, 1),
        (1 << 2) | (1 << 7) | (1 << 1),
        "Center(4) | Sub(128) | Right(2) == 134"
    );
    assert_eq!(vm.obj_attr(oid, 2), 2, "LocalStatus::Warn == 2");
    assert_eq!(
        vm.obj_attr(oid, 3),
        1,
        "multi-bit .contains(mask) succeeded"
    );
}

#[test]
fn tier3_named_placement_properties_and_typed_cross_object_refs_in_vm() {
    let mut cfg = PackResolverConfig::default();
    let widget_src = r#"
object "Open Widget" {
    guid: 0x7F50_0010;
    state charge: i16 = 10;
    state ready: bool = false;

    impl Object {
        fn init(&mut self) {
            self.allowed_heights = Height::Floor | Height::Table;
            self.placement = Placement::Floor | Placement::Terrain;
        }
    }

    functional prep(boost: i16) -> i16 {
        score: 40,
        run(&mut self, sim) {
            self.charge += boost;
            self.ready = true;
            return self.charge;
        }
    }
}
"#;
    cfg.virtual_modules.insert(
        "crate::objects::open_widget".to_owned(),
        widget_src.to_owned(),
    );

    let hub_src = r#"
use crate::objects::open_widget::OpenWidget;

object "Open Hub" {
    guid: 0x7F50_0011;
    state last_charge: i16 = 0;
    state spawned_id: ObjectId = 0;

    interaction "Orchestrate" {
        run(&mut self, sim) {
            for w in objects_of::<OpenWidget>() {
                w.charge += 5;
            }
            let Some(found) = find_best_object::<OpenWidget>(prep) else {
                return false;
            };
            let Some(total) = found.run_functional(prep, 7) else {
                return false;
            };
            self.last_charge = total;

            let Some(spawned) = CreateObject::typed::<OpenWidget>().at(stack_ahead).flags(0x40).spawn() else {
                return false;
            };
            spawned.charge = total;
            spawned.ready = true;
            self.spawned_id = spawned;
        }
    }
}
"#;

    let widget = compile_v2_source("open_widget.antics", widget_src, &cfg).expect("compile widget");
    let hub = compile_v2_source("open_hub.antics", hub_src, &cfg).expect("compile hub");

    let mut vm = V2VmFixture::from_objects(&[&widget, &hub], 100);
    let wid = vm.spawn(0x7F50_0010, 3, 4);
    let hid = vm.spawn(0x7F50_0011, 5, 5);

    // Verify named object-data properties initialized data[4] and data[42]!
    assert_eq!(
        vm.world.objects[&wid].data[4], 5,
        "Height::Floor(1) | Height::Table(4) == 5"
    );
    assert_eq!(
        vm.world.objects[&wid].data[42], 3,
        "Placement::Floor(1) | Placement::Terrain(2) == 3"
    );

    vm.run_interaction(hid, "Orchestrate", None);
    // 10 (init) + 5 (objects_of loop) + 7 (prep boost) = 22!
    assert_eq!(vm.obj_attr(wid, 0), 22);
    assert_eq!(vm.obj_attr(wid, 1), 1, "ready == true");
    assert_eq!(
        vm.obj_attr(hid, 0),
        22,
        "hub.last_charge received typed prep return"
    );

    let spawned_id = vm.obj_attr(hid, 1) as u16;
    assert!(spawned_id > 0 && spawned_id != wid);
    assert_eq!(vm.obj_attr(spawned_id, 0), 22, "spawned.charge == 22");
    assert_eq!(vm.obj_attr(spawned_id, 1), 1, "spawned.ready == true");
}

#[test]
fn tier3_guard_is_autonomous_runtime_vm() {
    let cfg = PackResolverConfig::default();
    let src = r#"
object "Autonomy Gate" {
    guid: 0x7F50_0020;
    state occupied: bool = false;
    state uses: i16 = 0;

    interaction "Smart Nap" {
        autonomy: 50,
        lock: self.occupied,
        guard(&self, sim, is_autonomous) => !is_autonomous || sim.motive.energy < 20,
        run(&mut self, sim) {
            self.uses += 1;
        }
    }

    interaction "Manual Only" {
        autonomy: 50,
        guard(&self, sim, is_auto) {
            if is_auto {
                return false;
            }
            return true;
        }
        run(&mut self, sim) {
            self.uses += 10;
        }
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects("autonomy_gate.antics", src, &cfg)
        .expect("expand");
    assert!(
        expanded[0].air_source.contains("(args: 1)"),
        "guard(sim, is_autonomous) must emit (args: 1):\n{}",
        expanded[0].air_source
    );

    let obj = compile_v2_source("autonomy_gate.antics", src, &cfg).expect("compile");
    let iff = Iff::parse(obj.iff_bytes.clone()).expect("parse iff");
    let ttab = InteractionTable::parse(iff.data(iff.get(b"TTAB", 128).expect("TTAB"))).unwrap();
    let smart_nap_guard = ttab.interactions[0].test;
    let manual_only_guard = ttab.interactions[1].test;
    assert!(smart_nap_guard != 0 && manual_only_guard != 0);

    let mut vm = V2VmFixture::from_objects(&[&obj], 100);
    let oid = vm.spawn(0x7F50_0020, 4, 4);
    let sim_id = vm.sim_id;

    // Set energy = 50 (above autonomous threshold of 20).
    vm.world
        .objects
        .get_mut(&sim_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_ENERGY] = 50.0;

    // 1. Player pie menu (`param[0] == 0`): BOTH interactions must be offered!
    let labels = vm.pie_menu_labels(oid);
    assert_eq!(labels, vec!["Smart Nap", "Manual Only"]);

    // 2. Direct VM guard invocation with autonomous probe `param[0] == 1`:
    //    - Smart Nap rejected while energy == 50, Manual Only always rejected autonomously!
    assert!(
        !vm.eval_guard_tree(oid, smart_nap_guard, 1),
        "autonomous probe must fail when energy == 50"
    );
    assert!(
        !vm.eval_guard_tree(oid, manual_only_guard, 1),
        "Manual Only must reject autonomous probe"
    );
    assert!(
        vm.eval_guard_tree(oid, smart_nap_guard, 0),
        "user probe must pass for Smart Nap"
    );
    assert!(
        vm.eval_guard_tree(oid, manual_only_guard, 0),
        "user probe must pass for Manual Only"
    );

    // 3. Lower energy to 10 (< 20): autonomous probe for Smart Nap now passes!
    vm.world
        .objects
        .get_mut(&sim_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_ENERGY] = 10.0;
    assert!(
        vm.eval_guard_tree(oid, smart_nap_guard, 1),
        "autonomous probe must pass when energy == 10"
    );

    // 4. Lock held (`occupied = true`) must reject BOTH user and autonomous probes!
    vm.world.objects.get_mut(&oid).unwrap().attributes[0] = 1;
    assert!(!vm.eval_guard_tree(oid, smart_nap_guard, 1));
    assert!(!vm.eval_guard_tree(oid, smart_nap_guard, 0));
    assert!(!vm.pie_menu_labels(oid).contains(&"Smart Nap".to_owned()));
}

#[test]
fn tier3_lifecycle_hooks_load_reset_cleanup_objf_slots() {
    let cfg = PackResolverConfig::default();
    let src = r#"
template LifecycleBase {
    state base_loads: i16 = 0;

    impl Object {
        fn load(&mut self) {
            self.base_loads += 1;
        }
    }
}

object "Lifecycle Widget" from LifecycleBase {
    guid: 0x7F50_0030;
    state obj_loads: i16 = 0;
    state resets: i16 = 0;
    state cleanups: i16 = 0;

    impl Object {
        fn load(&mut self) {
            self.obj_loads += 10;
        }

        fn reset(&mut self) {
            self.resets += 1;
        }

        fn cleanup(&mut self) {
            self.cleanups += 1;
        }
    }


}
"#;
    let obj = compile_v2_source("lifecycle_widget.antics", src, &cfg).expect("compile lifecycle");
    let report = verify_object_safety(&obj).expect("verify");
    assert!(report.is_ok(), "{:?}", report.violations);

    let iff = Iff::parse(obj.iff_bytes.clone()).expect("parse iff");
    let objf = ObjectFunctions::parse(iff.data(iff.get(b"OBJf", 128).expect("OBJf"))).unwrap();
    assert!(objf.entries.len() >= 5, "OBJf must have slots 0..=4");
    assert!(objf.entries[0].action >= 4096, "OBJf[0] Init");
    assert!(objf.entries[1].action >= 4096, "OBJf[1] Main");
    assert!(objf.entries[2].action >= 4096, "OBJf[2] Load");
    assert!(objf.entries[3].action >= 4096, "OBJf[3] Reset");
    assert!(objf.entries[4].action >= 4096, "OBJf[4] Cleanup");

    // Execute Load (OBJf[2] via real vm.visit), Reset (OBJf[3] via real vm.reset),
    // and Cleanup (OBJf[4] via vm.run_tree) live in sims-vm!
    let mut vm = V2VmFixture::from_objects(&[&obj], 100);
    let oid = vm.spawn(0x7F50_0030, 4, 4);
    let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);

    interp
        .visit(&mut vm.world, oid, &Default::default())
        .expect("vm.visit should run OBJf[2] Load");
    assert_eq!(vm.obj_attr(oid, 0), 1, "template load ran via vm.visit");
    assert_eq!(vm.obj_attr(oid, 1), 10, "object load ran via vm.visit");

    interp
        .reset(&mut vm.world, oid, false)
        .expect("vm.reset should run OBJf[3] Reset");
    assert_eq!(vm.obj_attr(oid, 2), 1, "reset hook ran via vm.reset");

    assert!(
        interp
            .run_tree(&mut vm.world, oid, objf.entries[4].action, 0, &[], 4_000)
            .unwrap()
    );
    assert_eq!(vm.obj_attr(oid, 3), 1, "cleanup hook ran");
}

#[test]
fn tier3_compound_arithmetic_compact_lowering_and_aliasing_in_vm() {
    let cfg = PackResolverConfig::default();
    let src = r#"
fn calc_chain(a: i16) -> i16 {
    return (a * 24) / 5 + 1;
}

object "Math Lab" {
    guid: 0x7F50_0040;
    state out_chain: i16 = 0;
    state out_self_update: i16 = 10;
    state out_alias_rhs: i16 = 7;
    state out_alias_mul: i16 = 4;
    state out_neg: i16 = 13;
    state out_nested: i16 = 0;
    state out_cond: i16 = 0;

    interaction "Compute" {
        run(&mut self, sim) {
            let a: i16 = 10;
            // Compact in-place chain: zero scratch locals!
            let chain_let = (a * 24) / 5 + 1;
            self.out_chain = (a * 24) / 5 + 1;

            // Self-updating chain where target is leftmost operand only: 10*24/5+1 = 49
            self.out_self_update = (self.out_self_update * 24) / 5 + 1;

            // Aliasing RHS: (10 + 1) + 7 = 18 (must NOT overwrite out_alias_rhs before reading it!)
            self.out_alias_rhs = (a + 1) + self.out_alias_rhs;

            // Compound aliasing RHS: (4 + 1) * (4 + 2) = 30
            self.out_alias_mul = (self.out_alias_mul + 1) * (self.out_alias_mul + 2);

            // Unary negation aliasing target: -13
            self.out_neg = -self.out_neg;

            // Nested binary + bitwise: (10 + 2) * (9 - 4) + ((10 & 6) | (5 ^ 3)) = 12*5 + (2 | 6) = 66
            let b: i16 = 2;
            let c: i16 = 9;
            let d: i16 = 4;
            self.out_nested = (a + b) * (c - d) + ((a & 6) | (5 ^ 3));

            // Condition + helper return using compound arithmetic
            if chain_let == 49 && calc_chain(10) == (a * 24) / 5 + 1 {
                self.out_cond = 1;
            }

            // Motive assignment must NOT clamp intermediate `* 24` before `/ 5`!
            // 10 * 24 = 240 (would clamp to 100 if done in-place on motive!), 240 / 5 = 48!
            sim.motive.energy = (a * 24) / 5;
        }
    }
}
"#;
    let expanded =
        sims_antics::v2::expand_v2_source_to_objects("math_lab.antics", src, &cfg).expect("expand");
    let air = &expanded[0].air_source;
    // Verify compact in-place lowering for `let chain_let = (a * 24) / 5 + 1;` and `self.out_chain = (a * 24) / 5 + 1;`!
    assert!(
        air.contains("stack.attr[0] := __v_a_0;\n    stack.attr[0] *= 24;\n    stack.attr[0] /= 5;\n    stack.attr[0] += 1;"),
        "expected zero-scratch in-place chain lowering into stack.attr[0]:\n{air}"
    );
    assert!(
        air.contains("stack.attr[1] *= 24;\n    stack.attr[1] /= 5;\n    stack.attr[1] += 1;"),
        "expected self-updating chain without redundant self-copy on stack.attr[1]:\n{air}"
    );

    let obj = compile_v2_source("math_lab.antics", src, &cfg).expect("compile math_lab");
    let mut vm = V2VmFixture::from_objects(&[&obj], 100);
    let oid = vm.spawn(0x7F50_0040, 4, 4);
    vm.run_interaction(oid, "Compute", None);

    assert_eq!(vm.obj_attr(oid, 0), 49, "out_chain");
    assert_eq!(vm.obj_attr(oid, 1), 49, "out_self_update");
    assert_eq!(vm.obj_attr(oid, 2), 18, "out_alias_rhs");
    assert_eq!(vm.obj_attr(oid, 3), 30, "out_alias_mul");
    assert_eq!(vm.obj_attr(oid, 4), -13, "out_neg");
    assert_eq!(vm.obj_attr(oid, 5), 66, "out_nested");
    assert_eq!(vm.obj_attr(oid, 6), 1, "out_cond");
    assert!(
        (vm.sim_motive(MOTIVE_ENERGY) - 48.0).abs() < 1e-4,
        "motive energy must be 48.0 (not prematurely clamped to 100/5=20), got {}",
        vm.sim_motive(MOTIVE_ENERGY)
    );
}

#[test]
fn tier3_compile_time_error_diagnostics() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::objects::peer".to_owned(),
        r#"
object "Peer Box" {
    guid: 0x7F50_0099;
    state count: i16 = 0;
}
"#
        .to_owned(),
    );

    let cases: &[(&str, &str, &str)] = &[
        (
            "mismatched_enum_assign",
            r#"
enum A { X = 1 }
enum B { Y = 1 }
object "E1" {
    guid: 0x7F51_0001;
    state a: A = A::X;
    interaction "Go" { run(&mut self, sim) { self.a = B::Y; } }
}
"#,
            "cannot assign",
        ),
        (
            "enum_assign_raw_i16",
            r#"
enum A { X = 1 }
object "E2" {
    guid: 0x7F51_0002;
    state a: A = A::X;
    interaction "Go" { run(&mut self, sim) { self.a = 1; } }
}
"#,
            "cannot assign",
        ),
        (
            "mismatched_bitflags_set",
            r#"
bitflags F1 { A = 1 }
bitflags F2 { B = 1 }
object "B1" {
    guid: 0x7F51_0003;
    state f: F1 = F1::None;
    interaction "Go" { run(&mut self, sim) { self.f.set(F2::B); } }
}
"#,
            "type mismatch",
        ),
        (
            "bitflags_out_of_range_zero",
            r#"
bitflags Bad { Zero = 0 }
object "B2" { guid: 0x7F51_0004; }
"#,
            "1..=16",
        ),
        (
            "unknown_cross_object_field",
            r#"
use crate::objects::peer::PeerBox;
object "X1" {
    guid: 0x7F51_0005;
    interaction "Go" {
        run(&mut self, sim) {
            for p in objects_of::<PeerBox>() {
                p.missing_field = 1;
            }
        }
    }
}
"#,
            "no state field 'missing_field'",
        ),
        (
            "invalid_match_dialog_arm_for_yes_no",
            r#"
object "D1" {
    guid: 0x7F51_0006;
    interaction "Go" {
        run(&mut self, sim) {
            match Dialog::yes_no("T", "M").show() {
                Button1 => {}
                Button2 => {}
                Button3 => {}
            }
        }
    }
}
"#,
            "invalid for 2-button 'yes_no'",
        ),
        (
            "non_exhaustive_match_dialog",
            r#"
object "D2" {
    guid: 0x7F51_0007;
    interaction "Go" {
        run(&mut self, sim) {
            match Dialog::yes_no_cancel("T", "M").show() {
                Button1 => {}
                Button2 => {}
            }
        }
    }
}
"#,
            "non-exhaustive 'match dialog'",
        ),
        (
            "functional_guard_rejects_is_autonomous",
            r#"
object "G1" {
    guid: 0x7F51_0008;
    functional prep {
        guard(&self, sim, is_auto) => !is_auto,
        run(&mut self, sim) {}
    }
}
"#,
            "functional guards do not support",
        ),
        (
            "typed_functional_missing_return",
            r#"
object "F1" {
    guid: 0x7F51_0009;
    functional prep -> i16 {
        run(&mut self, sim) {
            let x = 1;
        }
    }
}
"#,
            "must return a value on all control-flow paths",
        ),
    ];

    for (name, src, expected_substr) in cases {
        let err = compile_v2_source(&format!("{name}.antics"), src, &cfg)
            .expect_err(&format!("expected compile error for {name}"));
        assert!(
            err.message.contains(expected_substr),
            "case '{name}': expected error containing {expected_substr:?}, got: {}",
            err.message
        );
    }
}
