//! Tiers 1 and 2: compact slots, lock clauses, templates, value returns, skills and diagnostics.

use super::*;

// ===========================================================================
// 7. `.antics` v2 Tiers 1 + 2 Ergonomics & Language Extensions
// ===========================================================================

#[test]
fn tiers_1_2_compact_slots_defaults_and_autosized_attributes() {
    let cfg = PackResolverConfig::default();
    let src = r#"struct CompactDefaultsProbe {
    uses: i16,
    flag: bool,
}

impl Default for CompactDefaultsProbe {
    fn default() -> Self {
        Self {
            uses: 0,
            flag: false,
        }
    }
}

impl Object for CompactDefaultsProbe {
    const NAME: &str = "Compact Defaults Probe";
    const GUID: u32 = 0x7F40_0001;
    const PRICE: u16 = 150;
    const CATEGORY: Category = Category::Misc;
    const DESCRIPTION: &str = "Tests compact slot syntax, interaction defaults, auto-sized attributes, and play_sound default target.";
    const SPRITE: Sprite = Sprite::procedural("cot", #556677, #8899AA, #223344);
}

impl CompactDefaultsProbe {
    const DING: Sound = Sound::preset("chime", "compact_ding");

    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);
    const SIDE: Slot = Slot::routing([0.5, 0.25, 0.0]).facing(east).sitting().standing(false).ground(false).min_dist(16).max_dist(48).optimal_dist(32);
    const TOP: Slot = Slot::container([0.0, 0.0, 0.64]);

    #[interaction("Ping", autonomy = 60, advertises = [hunger +75, energy +40 (min: -50)])]
    fn ping(&mut self, sim: &mut Sim) {
        self.uses += 1;
        self.flag = true;
        play_sound(DING);
        sim.motive.hunger += 20;
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects("compact.antics", src, &cfg)
        .expect("expand compact defaults");
    assert_eq!(expanded.len(), 1);
    let obj_exp = &expanded[0];
    // Auto-sized attributes defaults to state_count.max(8) = 8.
    assert_eq!(obj_exp.manifest.attributes, 8);
    // Interaction defaults: attenuation == 0.02, advertises min defaults to -100 while explicit -50 is preserved.
    assert_eq!(obj_exp.manifest.interactions.len(), 1);
    let inter = &obj_exp.manifest.interactions[0];
    assert!((inter.attenuation - 0.02).abs() < 1e-6);
    assert_eq!(inter.motives.len(), 2);
    assert_eq!(inter.motives[0].delta, 75);
    assert_eq!(inter.motives[0].minimum, -100);
    assert_eq!(inter.motives[1].delta, 40);
    assert_eq!(inter.motives[1].minimum, -50);
    // Compact slots produce exact SlotSpec fields.
    assert_eq!(obj_exp.manifest.slots.len(), 3);
    assert_eq!(obj_exp.manifest.slots[0].kind, 3);
    assert_eq!(obj_exp.manifest.slots[0].offset, [0.0, -0.75, 0.0]);
    assert_eq!(
        (
            obj_exp.manifest.slots[0].standing,
            obj_exp.manifest.slots[0].sitting,
            obj_exp.manifest.slots[0].ground,
            obj_exp.manifest.slots[0].facing
        ),
        (1, 0, 1, 0)
    );
    assert_eq!(obj_exp.manifest.slots[1].kind, 3);
    assert_eq!(obj_exp.manifest.slots[1].offset, [0.5, 0.25, 0.0]);
    assert_eq!(
        (
            obj_exp.manifest.slots[1].standing,
            obj_exp.manifest.slots[1].sitting,
            obj_exp.manifest.slots[1].ground,
            obj_exp.manifest.slots[1].facing
        ),
        (0, 1, 0, 2)
    );
    assert_eq!(obj_exp.manifest.slots[1].proximity, [16, 48, 32]);
    assert_eq!(obj_exp.manifest.slots[2].kind, 0);
    assert_eq!(obj_exp.manifest.slots[2].offset, [0.0, 0.0, 0.64]);
    assert_eq!(
        (
            obj_exp.manifest.slots[2].standing,
            obj_exp.manifest.slots[2].sitting,
            obj_exp.manifest.slots[2].ground,
            obj_exp.manifest.slots[2].height
        ),
        (0, 0, 0, 5)
    );
    // play_sound(ding) defaults to stack_obj in interaction context.
    assert!(
        obj_exp.air_source.contains("play_sound(1, stack_obj);"),
        "{}",
        obj_exp.air_source
    );

    let compiled = compile_v2_source("compact.antics", src, &cfg).expect("compile compact");
    let report = verify_object_safety(&compiled).expect("verify compact");
    assert!(report.is_ok(), "{:?}", report.violations);

    let mut vm = V2VmFixture::from_objects(&[&compiled], 100);
    let oid = vm.spawn(0x7F40_0001, 4, 4);
    let hunger_before = vm.sim_motive(7);
    let sounds = vm.run_interaction(oid, "Ping", None);
    assert_eq!(vm.obj_attr(oid, 0), 1);
    assert_eq!(vm.obj_attr(oid, 1), 1);
    assert!((vm.sim_motive(7) - (hunger_before + 20.0)).abs() < 1e-4);
    let sound_names: Vec<&str> = sounds
        .iter()
        .filter_map(|e| match e {
            SoundEvent::Play { name, .. } => Some(name.as_str()),
            SoundEvent::Stop { .. } => None,
        })
        .collect();
    assert_eq!(sound_names, vec!["compact_ding"]);

    // Auto-sized attributes grows above 8 when > 8 states are declared, and respects explicit attributes.
    let ten_states = r#"struct TenStates {
    s0: i16,
    s1: i16,
    s2: i16,
    s3: i16,
    s4: i16,
    s5: i16,
    s6: i16,
    s7: i16,
    s8: i16,
    s9: i16,
}

impl Default for TenStates {
    fn default() -> Self {
        Self {
            s0: 0,
            s1: 0,
            s2: 0,
            s3: 0,
            s4: 0,
            s5: 0,
            s6: 0,
            s7: 0,
            s8: 0,
            s9: 0,
        }
    }
}

impl Object for TenStates {
    const NAME: &str = "Ten States";
    const GUID: u32 = 0x7F40_0002;
}
"#;
    let exp_ten = sims_antics::v2::expand_v2_source_to_objects("ten.antics", ten_states, &cfg)
        .expect("expand ten states");
    assert_eq!(exp_ten[0].manifest.attributes, 10);

    let explicit_four = r#"struct ExplicitFour {
    s0: i16,
}

impl Default for ExplicitFour {
    fn default() -> Self {
        Self {
            s0: 0,
        }
    }
}

impl Object for ExplicitFour {
    const NAME: &str = "Explicit Four";
    const GUID: u32 = 0x7F40_0003;
    const ATTRIBUTES: u16 = 4;
}
"#;
    let exp_four = sims_antics::v2::expand_v2_source_to_objects("four.antics", explicit_four, &cfg)
        .expect("expand explicit four");
    assert_eq!(exp_four[0].manifest.attributes, 4);
}

#[test]
fn tiers_1_2_declarative_lock_clause_guard_and_unlock_on_all_paths() {
    let cfg = PackResolverConfig::default();
    let src = r#"struct DeclarativeLockProbe {
    occupied: bool,
    completed: i16,
    fail_early: bool,
}

impl Default for DeclarativeLockProbe {
    fn default() -> Self {
        Self {
            occupied: false,
            completed: 0,
            fail_early: false,
        }
    }
}

impl Object for DeclarativeLockProbe {
    const NAME: &str = "Declarative Lock Probe";
    const GUID: u32 = 0x7F40_0010;
}

impl DeclarativeLockProbe {
    // 1. No explicit guard -> auto-generates `!self.occupied`
    #[interaction("Lock Only", lock = self.occupied)]
    fn lock_only(&mut self, sim: &mut Sim) {
        if self.fail_early {
            return false;
        }
        for _ in 0..3 cancel_on_abort {
            sleep(2);
            self.completed += 1;
        }
    }

    // 2. Expression guard -> conjoins `!self.occupied && sim.motive.energy < 80`
    #[interaction("Lock And Guard", lock = self.occupied, guard = Self::can_lock_and_guard)]
    fn lock_and_guard(&mut self, sim: &mut Sim) {
        self.completed += 10;
    }

    fn can_lock_and_guard(&self, sim: &Sim) -> bool {
        sim.motive.energy < 80
    }

    // 3. Redundant leading `!self.occupied` in guard -> deduplicated cleanly
    #[interaction("Lock Redundant Guard", lock = self.occupied, guard = Self::can_lock_redundant_guard)]
    fn lock_redundant_guard(&mut self, sim: &mut Sim) {
        self.completed += 100;
    }

    fn can_lock_redundant_guard(&self, sim: &Sim) -> bool {
        !self.occupied && sim.motive.energy < 80
    }

    // 4. Block guard -> prepends `if self.occupied { return false; }`
    #[interaction("Lock Block Guard", lock = self.occupied, guard = Self::can_lock_block_guard)]
    fn lock_block_guard(&mut self, sim: &mut Sim) {
        self.completed += 1000;
    }

    fn can_lock_block_guard(&self, sim: &Sim) -> bool {
        if sim.motive.energy >= 80 {
            return false;
        }
        return true;
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects("lock_probe.antics", src, &cfg)
        .expect("expand lock probe");
    // Verify redundant guard does not emit duplicate `stack.attr[0] != 0` checks inside `Can_LockRedundantGuard`.
    let air = &expanded[0].air_source;
    let redundant_tree = air
        .split("tree ")
        .find(|s| s.contains("Can_LockRedundantGuard"))
        .expect("Can_LockRedundantGuard tree");
    assert_eq!(
        redundant_tree.matches("stack.attr[0] == 0").count()
            + redundant_tree.matches("stack.attr[0] != 0").count(),
        1,
        "redundant leading !self.occupied must be deduplicated:\n{redundant_tree}"
    );

    let compiled = compile_v2_source("lock_probe.antics", src, &cfg).expect("compile lock probe");
    let report = verify_object_safety(&compiled).expect("verify lock probe");
    assert!(
        report.is_ok(),
        "declarative lock interactions must pass safety: {:?}",
        report.violations
    );

    let mut vm = V2VmFixture::from_objects(&[&compiled], 100);
    let oid = vm.spawn(0x7F40_0010, 4, 4);
    let sim1_id = vm.sim_id;
    let sim2_id = 10u16;
    vm.world.order.push(sim2_id);
    vm.world.people.push(sim2_id);
    vm.world.objects.insert(sim2_id, make_sim_object(sim2_id));

    // Early `return false;` releases lock!
    vm.world.objects.get_mut(&oid).unwrap().attributes[2] = 1; // fail_early = true
    vm.run_interaction(oid, "Lock Only", None);
    assert_eq!(vm.obj_attr(oid, 0), 0, "early return false must unlock");
    assert_eq!(vm.obj_attr(oid, 1), 0);

    // Normal execution with 2-Sim contention & cancel releases lock!
    vm.world.objects.get_mut(&oid).unwrap().attributes[2] = 0; // fail_early = false
    let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
    let entries1 = interp.pie_menu(&mut vm.world, sim1_id, oid).unwrap();
    assert_eq!(entries1.len(), 4, "all 4 interactions offered when vacant");
    let uid1 = interp
        .pick(&mut vm.world, sim1_id, entries1[0].action.clone())
        .unwrap()
        .unwrap();
    vm.world.objects.get_mut(&sim1_id).unwrap().data[25] = 1;
    let st = interp.turn(&mut vm.world, sim1_id, 4_000).unwrap();
    assert!(matches!(st, Status::Yielded));
    assert_eq!(
        vm.world.objects[&oid].attributes[0], 1,
        "locked while running"
    );

    // While Sim 1 holds `self.occupied`, Sim 2 sees ZERO of the 4 interactions (including block-guarded)!
    let entries2_busy = interp.pie_menu(&mut vm.world, sim2_id, oid).unwrap();
    assert!(
        entries2_busy.is_empty(),
        "all 4 lock: interactions must hide while occupied, got {}",
        entries2_busy.len()
    );

    // Cancel Sim 1 -> lock releases -> Sim 2 sees all 4 again!
    assert!(interp.cancel(&mut vm.world, sim1_id, uid1).unwrap());
    for _ in 0..16 {
        vm.world.objects.get_mut(&sim1_id).unwrap().data[25] = 1;
        let _ = interp.turn(&mut vm.world, sim1_id, 4_000).unwrap();
        if vm.world.objects[&sim1_id].stack.len() == 1 {
            break;
        }
    }
    assert_eq!(
        vm.world.objects[&oid].attributes[0], 0,
        "cancel must unlock"
    );
    let entries2_free = interp.pie_menu(&mut vm.world, sim2_id, oid).unwrap();
    assert_eq!(entries2_free.len(), 4);

    // Block guard & expression guard still respect `energy < 80` when vacant.
    vm.world
        .objects
        .get_mut(&sim2_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[5] = 90.0;
    let entries2_energetic = interp.pie_menu(&mut vm.world, sim2_id, oid).unwrap();
    assert_eq!(
        entries2_energetic.len(),
        1,
        "only 'Lock Only' should pass when energy >= 80"
    );
}

#[test]
fn tiers_1_2_template_interactions_hook_overrides_and_minimal_params() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "test_pack::tpl".to_owned(),
        r#"
pub fn add_bonus(sim: &mut Sim, amount: i16) {
    sim.motive.room += amount;
}

pub trait SmartGadget: Object {
    const INITIAL_POWER: bool = false;
    const BOOST: i16 = 10;
    const UNUSED_DEFAULT: i16 = 99;

    const CLICK: Sound = Sound::preset("ui_click");
    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);

    fn on_power_changed(&mut self, sim: &mut Sim, on: bool) {}

    #[interaction("Power On", autonomy = 30, guard = Self::can_power_on)]
    fn power_on(&mut self, sim: &mut Sim) {
        self.power = true;
        play_sound(CLICK);
        self.on_power_changed(sim, true);
    }

    fn can_power_on(&self, sim: &Sim) -> bool {
        !self.power
    }

    #[interaction("Power Off", autonomy = 20, guard = Self::can_power_off)]
    fn power_off(&mut self, sim: &mut Sim) {
        self.power = false;
        play_sound(CLICK);
        self.on_power_changed(sim, false);
    }

    fn can_power_off(&self, sim: &Sim) -> bool {
        self.power && !self.occupied
    }

    #[interaction("Inspect", autonomy = 10, lock = self.occupied)]
    fn inspect(&mut self, sim: &mut Sim) {
        add_bonus(sim, BOOST);
    }
}
"#
        .to_owned(),
    );

    let obj_src = r#"
use test_pack::tpl::SmartGadget;

fn record_hook(counter: &mut i16) {
    *counter += 1;
}

struct CustomLamp {
    occupied: bool,
    power: bool,
    hook_calls: i16,
}

impl Default for CustomLamp {
    fn default() -> Self {
        Self {
            occupied: false,
            power: Self::INITIAL_POWER,
            hook_calls: 0,
        }
    }
}

impl Object for CustomLamp {
    const NAME: &str = "Custom Lamp";
    const GUID: u32 = 0x7F40_0020;
}

impl SmartGadget for CustomLamp {
    // Minimal overrides: omit `initial_power` (defaults false) and `unused_default` (defaults 99)!
    const BOOST: i16 = 25;

    const CLICK: Sound = Sound::preset("chime", "custom_lamp_click");

    // Override inherited hook (calling local module helper + reading overridden param `boost`)!
    fn on_power_changed(&mut self, sim: &mut Sim, on: bool) {
        record_hook(&mut self.hook_calls);
        if on {
            set_graphic(1);
            sim.motive.room += BOOST;
        } else {
            set_graphic(0);
        }
    }

    // Override inherited "Inspect" interaction in-place!
    #[interaction("Inspect", autonomy = 15, lock = self.occupied)]
    fn inspect(&mut self, sim: &mut Sim) {
        self.hook_calls += 10;
    }

    // Add a new object-specific interaction!
    #[interaction("Pulse", autonomy = 25, lock = self.occupied, guard = Self::can_pulse)]
    fn pulse(&mut self, sim: &mut Sim) {
        sim.motive.fun += 30;
    }

    fn can_pulse(&self, sim: &Sim) -> bool {
        self.power
    }
}
"#;
    let compiled = compile_v2_source("custom_lamp.antics", obj_src, &cfg).expect("compile");
    let report = verify_object_safety(&compiled).expect("verify");
    assert!(report.is_ok(), "{:?}", report.violations);

    let mut vm = V2VmFixture::from_objects(&[&compiled], 100);
    let oid = vm.spawn(0x7F40_0020, 4, 4);
    assert_eq!(
        vm.obj_attr(oid, 1),
        0,
        "inherited default initial_power=false"
    );
    let room0 = vm.sim_motive(13);
    let sounds = vm.run_interaction(oid, "Power On", None);
    let sound_names: Vec<&str> = sounds
        .iter()
        .filter_map(|e| match e {
            SoundEvent::Play { name, .. } => Some(name.as_str()),
            SoundEvent::Stop { .. } => None,
        })
        .collect();
    assert_eq!(sound_names, vec!["custom_lamp_click"]);
    assert_eq!(vm.obj_attr(oid, 1), 1);
    assert_eq!(vm.obj_attr(oid, 2), 1, "on_power_changed hook ran");
    assert_eq!(vm.obj_data(oid, 0), 1, "graphic updated by hook");
    assert!((vm.sim_motive(13) - (room0 + 25.0)).abs() < 1e-4);

    // Overridden "Inspect" adds 10 instead of template body.
    vm.run_interaction(oid, "Inspect", None);
    assert_eq!(vm.obj_attr(oid, 2), 11);

    // Added "Pulse" works when powered on.
    let fun0 = vm.sim_motive(15);
    vm.run_interaction(oid, "Pulse", None);
    assert!((vm.sim_motive(15) - (fun0 + 30.0)).abs() < 1e-4);

    // Inherited "Power Off" runs hook with on=false.
    vm.run_interaction(oid, "Power Off", None);
    assert_eq!(vm.obj_attr(oid, 1), 0);
    assert_eq!(vm.obj_attr(oid, 2), 12);
    assert_eq!(vm.obj_data(oid, 0), 0);
}

#[test]
fn tiers_1_2_value_returning_i16_named_and_default_parameters() {
    let cfg = PackResolverConfig::default();
    let src = r#"pub fn add_scaled(base: i16, step: i16 = 10, mult: i16 = 2) -> i16 {
    return base + step * mult;
}

pub fn count_cycles(limit: i16, ticks: i16 = 2) -> i16 {
    let mut done: i16 = 0;
    for _ in 0..limit cancel_on_abort {
        sleep(ticks);
        done += 1;
    }
    return done;
}

pub fn return_before_defer(val: &mut i16) -> i16 {
    *val = 42;
    defer {
        *val = 99;
    }
    return *val;
}

struct FnI16AndNamedArgsProbe {
    r0: i16,
    r1: i16,
    r2: i16,
    r3: i16,
    r4: i16,
    r5: i16,
    r6: i16,
    defer_target: i16,
}

impl Default for FnI16AndNamedArgsProbe {
    fn default() -> Self {
        Self {
            r0: 0,
            r1: 0,
            r2: 0,
            r3: 0,
            r4: 0,
            r5: 0,
            r6: 0,
            defer_target: 0,
        }
    }
}

impl Object for FnI16AndNamedArgsProbe {
    const NAME: &str = "Fn I16 And Named Args Probe";
    const GUID: u32 = 0x7F40_0030;
}

impl FnI16AndNamedArgsProbe {
    const default_step: i16 = 7;

    // Local helper whose default references object param `default_step` (must not be hijacked by caller local).
    fn use_param_default(x: i16, inc: i16 = default_step) -> i16 {
        return x + inc;
    }

    #[interaction("Test Math")]
    fn test_math(&mut self, sim: &mut Sim) {
        // Positional + defaults: 5 + 10 * 2 = 25
        self.r0 = add_scaled(5);
        // Named out-of-order: 5 + 4 * 3 = 17
        self.r1 = add_scaled(5, 4, 3);
        // Positional + default: 5 + 10 * 4 = 45
        self.r2 = add_scaled(5, 10, 4);
        // Positional + default mult=2: 1 + 7 * 2 = 15
        self.r3 = add_scaled(1, 7);
        // Discarded i16 return value as statement + expression composition
        add_scaled(100);
        if add_scaled(5) > 20 {
            self.r4 = add_scaled(1, 2, 3) + add_scaled(2, 10, 1);
        }
        // Hygiene: caller local named `default_step` must NOT hijack callee's default param `default_step = 7`!
        let default_step: i16 = 500;
        self.r5 = use_param_default(10) + (default_step - 500);
        // Return expression evaluated BEFORE defer mutates `*val`!
        self.r6 = return_before_defer(&mut self.defer_target);
    }

    #[interaction("Test Cancel Count")]
    fn test_cancel_count(&mut self, sim: &mut Sim) {
        self.r0 = count_cycles(4, 2);
    }
}
"#;
    let compiled = compile_v2_source("fn_i16.antics", src, &cfg).expect("compile fn_i16");
    let report = verify_object_safety(&compiled).expect("verify fn_i16");
    assert!(report.is_ok(), "{:?}", report.violations);

    let mut vm = V2VmFixture::from_objects(&[&compiled], 100);
    let oid = vm.spawn(0x7F40_0030, 4, 4);
    vm.run_interaction(oid, "Test Math", None);
    assert_eq!(vm.obj_attr(oid, 0), 25);
    assert_eq!(vm.obj_attr(oid, 1), 17);
    assert_eq!(vm.obj_attr(oid, 2), 45);
    assert_eq!(vm.obj_attr(oid, 3), 15);
    assert_eq!(vm.obj_attr(oid, 4), 19); // (1 + 2*3) + (2 + 10*1) = 7 + 12 = 19
    assert_eq!(
        vm.obj_attr(oid, 5),
        17,
        "default param hygiene: 10 + 7 = 17"
    );
    assert_eq!(vm.obj_attr(oid, 6), 42, "return captured before defer ran");
    assert_eq!(vm.obj_attr(oid, 7), 99, "defer ran after capturing return");

    // Full run returns 4 cycles; canceling after 1 yield returns 0 completed cycles (aborted during first sleep).
    vm.run_interaction(oid, "Test Cancel Count", None);
    assert_eq!(vm.obj_attr(oid, 0), 4);
    vm.run_interaction(oid, "Test Cancel Count", Some(1));
    assert_eq!(vm.obj_attr(oid, 0), 0);
}

#[test]
fn tiers_1_2_dynamic_skill_indexing_all_six_skills() {
    let cfg = PackResolverConfig::default();
    let src = r#"pub fn train_skill(sim: &mut Sim, sk: Skill, gain: i16 = 25, cap: i16 = 1000) -> i16 {
    if sim.skill[sk] < cap {
        sim.skill[sk] += gain;
    }
    return sim.skill[sk];
}

struct SkillTrainer {
    last_level: i16,
}

impl Default for SkillTrainer {
    fn default() -> Self {
        Self {
            last_level: 0,
        }
    }
}

impl Object for SkillTrainer {
    const NAME: &str = "Skill Trainer";
    const GUID: u32 = 0x7F40_0040;
}

impl SkillTrainer {
    #[interaction("Train All")]
    fn train_all(&mut self, sim: &mut Sim) {
        train_skill(sim, Skill::Cooking, 10);
        train_skill(sim, Skill::Charisma, 20);
        train_skill(sim, Skill::Mechanical, 30);
        train_skill(sim, Skill::Creativity, 40);
        train_skill(sim, Skill::Body, 50);
        self.last_level = train_skill(sim, Skill::Logic, 60);
    }
}
"#;
    let compiled = compile_v2_source("skills.antics", src, &cfg).expect("compile skills");
    let mut vm = V2VmFixture::from_objects(&[&compiled], 100);
    let oid = vm.spawn(0x7F40_0040, 4, 4);
    vm.run_interaction(oid, "Train All", None);
    assert_eq!(vm.sim_skill(10), 10, "Cooking = person.data[10]");
    assert_eq!(vm.sim_skill(11), 20, "Charisma = person.data[11]");
    assert_eq!(vm.sim_skill(12), 30, "Mechanical = person.data[12]");
    assert_eq!(vm.sim_skill(15), 40, "Creativity = person.data[15]");
    assert_eq!(vm.sim_skill(17), 50, "Body = person.data[17]");
    assert_eq!(vm.sim_skill(18), 60, "Logic = person.data[18]");
    assert_eq!(vm.obj_attr(oid, 0), 60, "returned new Logic skill level");
}

#[test]
fn tiers_1_2_error_diagnostics() {
    let cfg = PackResolverConfig::default();

    let cases: &[(&str, &str, &str)] = &[
        (
            "lock_non_bool",
            r#"struct BadLockType {
    count: i16,
}

impl Default for BadLockType {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for BadLockType {
    const NAME: &str = "Bad Lock Type";
    const GUID: u32 = 0x7F41_0001;
}

impl BadLockType {
    #[interaction("Go", lock = self.count)]
    fn go(&mut self, sim: &mut Sim) {
        sleep(1);
    }
}
"#,
            "requires a bool state",
        ),
        (
            "lock_unknown",
            r#"#[derive(Default)]
struct BadLockField {}

impl Object for BadLockField {
    const NAME: &str = "Bad Lock Field";
    const GUID: u32 = 0x7F41_0002;
}

impl BadLockField {
    #[interaction("Go", lock = self.missing)]
    fn go(&mut self, sim: &mut Sim) {
        sleep(1);
    }
}
"#,
            "unknown state 'missing'",
        ),
        (
            "lock_not_self",
            r#"#[derive(Default)]
struct BadLockBase {}

impl Object for BadLockBase {
    const NAME: &str = "Bad Lock Base";
    const GUID: u32 = 0x7F41_0003;
}

impl BadLockBase {
    #[interaction("Go", lock = sim.occupied)]
    fn go(&mut self, sim: &mut Sim) {
        sleep(1);
    }
}
"#,
            "'lock' must name a bool field of 'self'",
        ),
        (
            "lock_reentrant",
            r#"struct DoubleLock {
    busy: bool,
}

impl Default for DoubleLock {
    fn default() -> Self {
        Self {
            busy: false,
        }
    }
}

impl Object for DoubleLock {
    const NAME: &str = "Double Lock";
    const GUID: u32 = 0x7F41_0004;
}

impl DoubleLock {
    #[interaction("Go", lock = self.busy)]
    fn go(&mut self, sim: &mut Sim) {
        with lock(self.busy) {
            sleep(1);
        }
    }
}
"#,
            "re-entrant",
        ),
        (
            "dup_named_arg",
            r#"fn f(a: i16, b: i16 = 1) -> i16 {
    return a + b;
}

#[derive(Default)]
struct DupNamed {}

impl Object for DupNamed {
    const NAME: &str = "Dup Named";
    const GUID: u32 = 0x7F41_0005;
}

impl DupNamed {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = f(1, a: 2);
    }
}
"#,
            "named call argument 'a: ...' is not supported",
        ),
        (
            "pos_after_named",
            r#"fn f(a: i16, b: i16) -> i16 {
    return a + b;
}

#[derive(Default)]
struct PosAfterNamed {}

impl Object for PosAfterNamed {
    const NAME: &str = "Pos After Named";
    const GUID: u32 = 0x7F41_0006;
}

impl PosAfterNamed {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = f(a: 1, 2);
    }
}
"#,
            "named call argument 'a: ...' is not supported",
        ),
        (
            "unknown_named_arg",
            r#"fn f(a: i16) -> i16 {
    return a;
}

#[derive(Default)]
struct UnknownNamed {}

impl Object for UnknownNamed {
    const NAME: &str = "Unknown Named";
    const GUID: u32 = 0x7F41_0007;
}

impl UnknownNamed {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = f(bogus: 1);
    }
}
"#,
            "named call argument 'bogus: ...' is not supported",
        ),
        (
            "missing_required_arg",
            r#"fn f(a: i16, b: i16 = 2) -> i16 {
    return a + b;
}

#[derive(Default)]
struct MissingReq {}

impl Object for MissingReq {
    const NAME: &str = "Missing Req";
    const GUID: u32 = 0x7F41_0008;
}

impl MissingReq {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = f();
    }
}
"#,
            "missing required argument 'a'",
        ),
        (
            "req_after_default",
            r#"fn f(a: i16 = 1, b: i16) -> i16 {
    return a + b;
}

#[derive(Default)]
struct ReqAfterDefault {}

impl Object for ReqAfterDefault {
    const NAME: &str = "Req After Default";
    const GUID: u32 = 0x7F41_0009;
}
"#,
            "cannot follow a parameter with a default value",
        ),
        (
            "mutref_default",
            r#"fn f(x: &mut i16 = 0) {}

#[derive(Default)]
struct MutRefDefault {}

impl Object for MutRefDefault {
    const NAME: &str = "MutRef Default";
    const GUID: u32 = 0x7F41_000A;
}
"#,
            "cannot have a default value",
        ),
        (
            "functional_default",
            r#"
object "Func Default" {
    guid: 0x7F41_000B;
    functional prep(a: i16 = 1) { run(&mut self, sim) {} }
}
"#,
            "functional parameter 'a' cannot have a default value",
        ),
        (
            "i16_fn_returns_bool",
            r#"fn bad() -> i16 {
    return true;
}

#[derive(Default)]
struct WrongRet {}

impl Object for WrongRet {
    const NAME: &str = "Wrong Ret";
    const GUID: u32 = 0x7F41_000C;
}

impl WrongRet {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = bad();
    }
}
"#,
            "returning 'i16' cannot return 'bool'",
        ),
        (
            "i16_fn_missing_return",
            r#"fn bad(c: bool) -> i16 {
    if c {
        return 1;
    }
}

#[derive(Default)]
struct MissingRet {}

impl Object for MissingRet {
    const NAME: &str = "Missing Ret";
    const GUID: u32 = 0x7F41_000D;
}

impl MissingRet {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = bad(true);
    }
}
"#,
            "does not return on all control-flow paths",
        ),
        (
            "i16_fn_used_as_bool",
            r#"fn num() -> i16 {
    return 1;
}

#[derive(Default)]
struct I16AsBool {}

impl Object for I16AsBool {
    const NAME: &str = "I16 As Bool";
    const GUID: u32 = 0x7F41_000E;
}

impl I16AsBool {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        if num() {
            sleep(1);
        }
    }
}
"#,
            "returns 'i16' and cannot be used directly as a bool condition",
        ),
        (
            "unknown_skill",
            r#"fn train(sim: &mut Sim, sk: Skill) {
    sim.skill[sk] += 10;
}

#[derive(Default)]
struct BadSkill {}

impl Object for BadSkill {
    const NAME: &str = "Bad Skill";
    const GUID: u32 = 0x7F41_000F;
}

impl BadSkill {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        train(sim, Skill::Alchemy);
    }
}
"#,
            "unknown Skill::Alchemy",
        ),
        (
            "shadowed_skill_ident",
            r#"#[derive(Default)]
struct ShadowSkill {}

impl Object for ShadowSkill {
    const NAME: &str = "Shadow Skill";
    const GUID: u32 = 0x7F41_0010;
}

impl ShadowSkill {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let cooking: i16 = 5;
        sim.skill[cooking] += 10;
    }
}
"#,
            "variable 'cooking' is not a Skill",
        ),
        (
            "unknown_slot_ctor",
            r#"#[derive(Default)]
struct BadSlotCtor {}

impl Object for BadSlotCtor {
    const NAME: &str = "Bad Slot Ctor";
    const GUID: u32 = 0x7F41_0011;
}

impl BadSlotCtor {
    const FRONT: Slot = Slot::magic([0.0, 0.0, 0.0]);
}
"#,
            "unknown Slot constructor 'Slot::magic'",
        ),
    ];

    for &(name, src, expected_substr) in cases {
        // A functional's own parameter list with a default (`functional prep(a: i16 = 1)`) is a
        // retired v2 form: v3.0 functional methods have no default syntax to reject.
        let _legacy = (name == "functional_default").then(sims_antics::v2::legacy_syntax_scope);
        let err = compile_v2_source(name, src, &cfg)
            .expect_err(&format!("case '{name}' must fail to compile"));
        assert!(
            err.message.contains(expected_substr),
            "case '{name}' expected error containing {expected_substr:?}, got: {err}"
        );
    }
}
