//! End-to-end prototypes (Camp Cot, Retro TV, Floor Lamp, Frost Fridge) and multi-tile objects.

use super::*;

// ===========================================================================
// 3. End-to-End Prototypes: Camp Cot, Retro TV, Floor Lamp, Frost Fridge Chain
//    (Compiled .antics -> .air -> .iff, Verified 0 Violations, Executed in VM)
// ===========================================================================

pub(super) const COMMON_HELPERS_V2: &str = r#"
pub fn restore_motive_loop(
    sim: Sim,
    motive: Motive,
    cycles: i16,
    ticks: i16,
    step: i16,
    cap: i16,
    completed: &mut i16,
) {
    for _ in 0..cycles cancel_on_abort {
        sleep(ticks);
        sim.motive[motive] += step;
        *completed += 1;
        if sim.motive[motive] >= cap {
            break;
        }
    }
}
"#;

pub(super) const REST_TEMPLATE_V2: &str = r#"
use proto_pack::common::restore_motive_loop;

pub template RestFurniture {
    const nap_cycles: i16 = 3;
    const nap_ticks: i16 = 2;
    const energy_step: i16;
    const comfort_step: i16 = 5;
    const max_energy: i16 = 80;
    const energy_ad: i16 = 60;
    const comfort_ad: i16 = 20;

    state occupied: bool = false;
    state total_cycles: i16 = 0;

    const settle: Sound = Sound::preset("soft_thud");

    const side_entry: Slot = Slot {
        kind: routing,
        offset: [0.75, 0.0, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: east,
    };

    interaction "Take a Nap" {
        autonomy: 65,
        attenuation: 0.015,
        advertises: [
            energy +energy_ad (min: -100),
            comfort +comfort_ad (min: -100),
        ],
        guard(&self, sim) => !self.occupied && sim.motive.energy < max_energy,
        run(&mut self, sim) {
            with lock(self.occupied) {
                play_sound(settle, self);
                for _ in 0..nap_cycles cancel_on_abort {
                    sleep(nap_ticks);
                    sim.motive.energy += energy_step;
                    sim.motive.comfort += comfort_step;
                    self.total_cycles += 1;
                }
            }
            return true;
        }
    }
}
"#;

pub(super) const CAMP_COT_V2: &str = r#"
use proto_pack::templates::RestFurniture;

object "Open Camp Cot V2" from RestFurniture {
    guid: 0x7F20_0002;
    price: 210;
    category: seating;
    description: "A v2 clean-room folding camp cot instantiated from RestFurniture.";
    sprite: Sprite::procedural("cot", #587C60, #E4E0D2, #404844);

    const energy_step: i16 = 20;

    // Extra interaction added directly on top of the template!
    interaction "Quick Power Nap" {
        autonomy: 40,
        attenuation: 0.02,
        advertises: [
            energy +25 (min: -100),
        ],
        guard(&self, sim) => !self.occupied && sim.motive.energy < max_energy,
        run(&mut self, sim) {
            with lock(self.occupied) {
                play_sound(settle, self);
                sleep(1);
                sim.motive.energy += energy_step;
                self.total_cycles += 1;
            }
            return true;
        }
    }
}
"#;

pub(super) const RETRO_TV_V2: &str = r#"
use proto_pack::common::restore_motive_loop;

object "Open Retro Television V2" {
    guid: 0x7F20_0052;
    price: 380;
    category: electronics;
    description: "A v2 cabinet television with power state, helper watch loop, and cancel-safe lock.";
    sprite: Sprite::procedural("television", #765438, #364856, #423022);

    const watch_ticks: i16 = 2;
    const max_cycles: i16 = 4;
    const fun_step: i16 = 24;
    const max_entry_fun: i16 = 95;

    state occupied: bool = false;
    state power: bool = false;
    state watch_cycles: i16 = 0;

    const switch_click: Sound = Sound::preset("ui_click");
    const jingle: Sound = Sound::preset("chime");

    const viewer: Slot = Slot {
        kind: routing,
        offset: [0.0, -1.25, 0.0],
        standing: true,
        sitting: true,
        ground: true,
        facing: north,
    };

    interaction "Turn On" {
        autonomy: 30,
        attenuation: 0.02,
        guard(&self, sim) => !self.power,
        run(&mut self, sim) {
            self.power = true;
            play_sound(switch_click, self);
            return true;
        }
    }

    interaction "Turn Off" {
        autonomy: 20,
        attenuation: 0.02,
        guard(&self, sim) => self.power && !self.occupied,
        run(&mut self, sim) {
            self.power = false;
            play_sound(switch_click, self);
            return true;
        }
    }

    interaction "Watch TV" {
        autonomy: 60,
        attenuation: 0.02,
        advertises: [
            fun +75 (min: -100),
        ],
        guard(&self, sim) => !self.occupied && sim.motive.fun < max_entry_fun,
        run(&mut self, sim) {
            with lock(self.occupied) {
                if !self.power {
                    self.power = true;
                    play_sound(switch_click, self);
                }
                play_sound(jingle, self);
                restore_motive_loop(
                    sim,
                    Motive::Fun,
                    max_cycles,
                    watch_ticks,
                    fun_step,
                    100,
                    &mut self.watch_cycles,
                );
            }
            return true;
        }
    }
}
"#;

pub(super) const FLOOR_LAMP_V2: &str = r#"
object "Open Floor Lamp V2" {
    guid: 0x7F20_0070;
    price: 110;
    category: lighting;
    description: "A v2 floor lamp with multi-graphic off/on states and Room score boost.";
    graphics: [
        Sprite::procedural("floor_lamp", #988C74, #B4A890, #604E34),
        Sprite::procedural("floor_lamp", #F2E0AE, #FCF0CE, #745E3E),
    ];

    const room_boost: i16 = 35;
    const enjoy_ticks: i16 = 1;

    state occupied: bool = false;
    state lit: bool = true;

    const lamp_switch: Sound = Sound::preset("ui_click");

    const front: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.65, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    impl Object {
        fn init(&mut self) {
            set_graphic(1);
        }
    }

    interaction "Turn On Light" {
        autonomy: 40,
        attenuation: 0.02,
        advertises: [ room +40 (min: -100) ],
        guard(&self, sim) => !self.lit,
        run(&mut self, sim) {
            self.lit = true;
            set_graphic(1);
            play_sound(lamp_switch, self);
            sim.motive.room += room_boost;
            return true;
        }
    }

    interaction "Turn Off Light" {
        autonomy: 15,
        attenuation: 0.02,
        guard(&self, sim) => self.lit,
        run(&mut self, sim) {
            self.lit = false;
            set_graphic(0);
            play_sound(lamp_switch, self);
            return true;
        }
    }

    interaction "Enjoy Warm Light" {
        autonomy: 30,
        attenuation: 0.02,
        advertises: [ room +45 (min: -100) ],
        guard(&self, sim) => !self.occupied && self.lit,
        run(&mut self, sim) {
            with lock(self.occupied) {
                sleep(enjoy_ticks);
                sim.motive.room += room_boost;
            }
            return true;
        }
    }
}
"#;

const OAK_COUNTER_V2: &str = r#"
object "Open Oak Counter V2" {
    guid: 0x7F20_0021;
    price: 260;
    category: surfaces;
    description: "A v2 kitchen prep counter advertising functional prep.";
    sprite: Sprite::procedural("counter", #A67A4E, #E8E4DA, #583E2A);

    const prep_score: i16 = 50;
    const prep_nutrition_bonus: i16 = 10;

    state meals_prepped: i16 = 0;
    state occupied: bool = false;

    const chop: Sound = Sound::preset("wood_creak");

    const top_surface: Slot = Slot {
        kind: container,
        offset: [0.0, 0.0, 0.64],
        standing: false,
        sitting: false,
        ground: false,
        facing: north,
    };

    const front: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    functional prep {
        score: prep_score,
        guard(&self, sim) => !self.occupied,
        run(&mut self, sim) {
            self.meals_prepped += 1;
            temp[3] = prep_nutrition_bonus;
            play_sound(chop, self);
            return true;
        }
    }
}
"#;

const HEARTH_STOVE_V2: &str = r#"
object "Open Hearth Stove V2" {
    guid: 0x7F20_0022;
    price: 490;
    category: appliances;
    description: "A v2 kitchen range scaling nutrition with Cooking skill and spawning Meal Plate.";
    sprite: Sprite::procedural("stove", #DADEE4, #949CA6, #2E343C);

    const cook_score: i16 = 60;
    const cook_ticks: i16 = 2;
    const base_hunger_value: i16 = 30;
    const skill_divisor: i16 = 20;
    const max_nutrition: i16 = 95;

    state meals_cooked: i16 = 0;
    state occupied: bool = false;
    state force_fail: bool = false;

    const sizzle: Sound = Sound::preset("sizzle");

    const front: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    functional cook(cooking_skill: i16, sim_id: ObjectId, plate_slot: i16, prep_bonus: i16) {
        score: cook_score,
        guard(&self, sim) => !self.occupied,
        run(&mut self, sim) {
            if self.force_fail {
                return false;
            }
            play_sound(sizzle, self);
            sleep(cook_ticks);

            let mut nutrition = cooking_skill / skill_divisor + base_hunger_value + prep_bonus;
            if nutrition > max_nutrition {
                nutrition = max_nutrition;
            }

            let Some(plate) = CreateObject::new(0x7F20_0023).at(stack_ahead).flags(0x40).spawn() else {
                return false;
            };
            plate.attr[0] = nutrition;
            plate.attr[1] = 1;
            self.meals_cooked += 1;
            temp[2] = plate;
            return true;
        }
    }
}
"#;

const MEAL_PLATE_V2: &str = r#"
object "Open Meal Plate V2" {
    guid: 0x7F20_0023;
    price: 0;
    description: "A v2 cooked meal plate spawned on-lot by the stove.";
    sprite: Sprite::procedural("meal_plate", #F2F0EA, #C48044, #58924C);

    const default_nutrition: i16 = 40;
    const bite_ticks: i16 = 1;
    const bites: i16 = 2;

    state nutrition: i16 = default_nutrition;
    state is_full: bool = true;

    const eat_sfx: Sound = Sound::preset("chime");
    const dispose_sfx: Sound = Sound::preset("ui_click");

    impl Object {
        fn init(&mut self) {
            self.data[4] = 1;
            self.data[42] = 3;
        }
    }

    const front: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.55, 0.0],
        standing: true,
        sitting: true,
        ground: true,
        facing: north,
    };

    interaction "Eat Meal" {
        autonomy: 40,
        attenuation: 0.02,
        advertises: [ hunger +70 (min: -100) ],
        guard(&self, sim) => self.is_full,
        run(&mut self, sim) {
            let per_bite = self.nutrition / bites;
            let remainder = self.nutrition % bites;
            for _ in 0..bites {
                sleep(bite_ticks);
                sim.motive.hunger += per_bite;
            }
            sim.motive.hunger += remainder;
            play_sound(eat_sfx, self);
            self.is_full = false;
            play_sound(dispose_sfx, self);
            destroy_self();
            return true;
        }
    }
}
"#;

const FROST_FRIDGE_V2: &str = r#"
object "Open Frost Fridge V2" {
    guid: 0x7F20_0020;
    price: 550;
    category: appliances;
    description: "A v2 fridge coordinating Counter + Stove with defer rollback and auto stack_obj safety.";
    sprite: Sprite::procedural("fridge", #E4EAEE, #B0BCC6, #5C6670);

    const initial_stock: i16 = 5;
    const meal_cost: i16 = 15;
    const max_entry_hunger: i16 = 90;
    const cooking_xp: i16 = 20;

    state stock: i16 = initial_stock;
    state meals_cooked: i16 = 0;
    state last_plate: ObjectId = 0;

    const door: Sound = Sound::preset("soft_thud");

    const front: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    interaction "Cook Meal" {
        autonomy: 55,
        attenuation: 0.02,
        advertises: [
            hunger +75 (min: -100),
        ],
        guard(&self, sim) => self.stock > 0 && sim.motive.hunger < max_entry_hunger && can_afford(meal_cost),
        run(&mut self, sim) {
            if self.stock <= 0 {
                return false;
            }
            let Some(counter) = find_best_object(prep) else {
                return false;
            };
            let Some(stove) = find_best_object(cook) else {
                return false;
            };
            if !debit_funds(meal_cost) {
                return false;
            }
            self.stock -= 1;
            play_sound(door, self);

            let mut committed = false;
            defer {
                if !committed {
                    self.stock += 1;
                    credit_funds(meal_cost);
                }
            }

            if !counter.run_functional(prep, sim.skill.cooking, sim.id, 0, 0) {
                return false;
            }
            if !stove.run_functional(cook) {
                return false;
            }

            self.last_plate = temp[2];
            self.meals_cooked += 1;
            sim.skill.cooking += cooking_xp;
            committed = true;
            return true;
        }
    }
}
"#;

#[test]
fn prototypes_camp_cot_retro_tv_floor_lamp_and_frost_fridge_verify_and_run_in_vm() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "proto_pack::common".to_owned(),
        COMMON_HELPERS_V2.to_owned(),
    );
    cfg.virtual_modules.insert(
        "proto_pack::templates".to_owned(),
        REST_TEMPLATE_V2.to_owned(),
    );

    let cot = compile_v2_source("open-cot.antics", CAMP_COT_V2, &cfg).expect("compile cot");
    let tv = compile_v2_source("open-tv.antics", RETRO_TV_V2, &cfg).expect("compile tv");
    let lamp =
        compile_v2_source("open-floor-lamp.antics", FLOOR_LAMP_V2, &cfg).expect("compile lamp");
    let counter =
        compile_v2_source("open-counter.antics", OAK_COUNTER_V2, &cfg).expect("compile counter");
    let stove =
        compile_v2_source("open-stove.antics", HEARTH_STOVE_V2, &cfg).expect("compile stove");
    let plate =
        compile_v2_source("open-meal-plate.antics", MEAL_PLATE_V2, &cfg).expect("compile plate");
    let fridge =
        compile_v2_source("open-fridge.antics", FROST_FRIDGE_V2, &cfg).expect("compile fridge");

    // 1. Formal safety verification (0 violations across all 7 compiled v2 objects!)
    for obj in [&cot, &tv, &lamp, &counter, &stove, &plate, &fridge] {
        let rep = verify_object_safety(obj).expect("verify_object_safety");
        assert!(
            rep.is_ok(),
            "v2 object '{}' failed safety verification: {:?}",
            obj.name,
            rep.violations
        );
    }

    // Verify multi-graphic lamp OBJD.num_graphics == 2 and DGRP chunks 100 & 101 exist.
    let lamp_iff = Iff::parse(lamp.iff_bytes.clone()).expect("lamp iff");
    assert!(lamp_iff.get(b"DGRP", 100).is_some());
    assert!(lamp_iff.get(b"DGRP", 101).is_some());
    let objd_data = lamp_iff.data(lamp_iff.get(b"OBJD", 128).expect("lamp OBJD"));
    let num_graphics = u16::from_le_bytes([objd_data[8], objd_data[9]]);
    assert_eq!(num_graphics, 2, "Floor Lamp must declare 2 graphic states");

    // 2. Live `sims-vm` execution for Camp Cot (normal + mid-nap player cancel!)
    let mut vm =
        V2VmFixture::from_objects(&[&cot, &tv, &lamp, &counter, &stove, &plate, &fridge], 1000);
    let cot_id = vm.spawn(0x7F20_0002, 3, 3);
    let tv_id = vm.spawn(0x7F20_0052, 5, 3);
    let lamp_id = vm.spawn(0x7F20_0070, 7, 3);
    let fridge_id = vm.spawn(0x7F20_0020, 3, 6);
    let counter_id = vm.spawn(0x7F20_0021, 5, 6);
    let stove_id = vm.spawn(0x7F20_0022, 7, 6);

    // Camp Cot: full nap restores +60 Energy (+15 Comfort), releases lock.
    let cot_menu = vm.pie_menu_labels(cot_id);
    assert!(cot_menu.contains(&"Take a Nap".to_owned()));
    assert!(cot_menu.contains(&"Quick Power Nap".to_owned()));
    let energy_before = vm.sim_motive(MOTIVE_ENERGY);
    let sounds = vm.run_interaction(cot_id, "Take a Nap", None);
    assert!(!sounds.is_empty(), "Camp Cot should emit settle SFX");
    assert_eq!(vm.obj_attr(cot_id, 0), 0, "Camp Cot lock released");
    assert_eq!(vm.obj_attr(cot_id, 1), 3, "Camp Cot completed 3 cycles");
    assert!(
        vm.sim_motive(MOTIVE_ENERGY) >= energy_before + 59.0,
        "Energy should rise by ~60"
    );

    // Camp Cot: cancel_on_abort mid-nap releases occupancy lock immediately!
    vm.world
        .objects
        .get_mut(&vm.sim_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_ENERGY] = -60.0;
    let cycles_before_cancel = vm.obj_attr(cot_id, 1);
    vm.run_interaction(cot_id, "Take a Nap", Some(1));
    assert_eq!(
        vm.obj_attr(cot_id, 0),
        0,
        "cancel_on_abort must release Camp Cot lock"
    );
    assert_eq!(
        vm.obj_attr(cot_id, 1),
        cycles_before_cancel,
        "cancel_on_abort on first sleep yield must abort before completing cycle"
    );

    // 3. Retro TV: Watch TV auto-turns on power, runs imported helper `restore_motive_loop`, releases lock!
    assert_eq!(vm.obj_attr(tv_id, 1), 0, "TV starts powered off");
    let fun_before = vm.sim_motive(MOTIVE_FUN);
    vm.run_interaction(tv_id, "Watch TV", None);
    assert_eq!(vm.obj_attr(tv_id, 0), 0, "TV viewer lock released");
    assert_eq!(vm.obj_attr(tv_id, 1), 1, "TV power toggled on");
    assert!(
        vm.obj_attr(tv_id, 2) >= 3,
        "TV watch_cycles incremented via &mut"
    );
    assert!(vm.sim_motive(MOTIVE_FUN) > fun_before + 50.0);
    // Now Turn Off is offered in pie menu!
    assert!(vm.pie_menu_labels(tv_id).contains(&"Turn Off".to_owned()));
    vm.run_interaction(tv_id, "Turn Off", None);
    assert_eq!(vm.obj_attr(tv_id, 1), 0, "TV turned off");

    // 4. Floor Lamp: starts lit (graphic 1), Turn Off switches graphic to 0, Turn On restores 1 & boosts Room!
    assert_eq!(vm.obj_attr(lamp_id, 1), 1, "Lamp starts lit");
    assert_eq!(vm.obj_data(lamp_id, 0), 1, "Lamp init set graphic 1");
    vm.run_interaction(lamp_id, "Turn Off Light", None);
    assert_eq!(vm.obj_attr(lamp_id, 1), 0);
    assert_eq!(vm.obj_data(lamp_id, 0), 0, "Turn Off set graphic 0");
    let room_before = vm.sim_motive(MOTIVE_ROOM);
    vm.run_interaction(lamp_id, "Turn On Light", None);
    assert_eq!(vm.obj_attr(lamp_id, 1), 1);
    assert_eq!(vm.obj_data(lamp_id, 0), 1, "Turn On set graphic 1");
    assert!(vm.sim_motive(MOTIVE_ROOM) >= room_before + 34.0);

    // 5. Frost Fridge cooking chain — SUCCESS path!
    assert_eq!(
        vm.obj_attr(fridge_id, 0),
        5,
        "Fridge initialized stock from BCON param"
    );
    let funds_before = vm.world.budget.funds;
    vm.world
        .objects
        .get_mut(&vm.sim_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[SKILL_COOKING] = 200;
    vm.run_interaction(fridge_id, "Cook Meal", None);
    assert_eq!(
        vm.world.budget.funds,
        funds_before - 15,
        "Fridge debited $15"
    );
    assert_eq!(
        vm.obj_attr(fridge_id, 0),
        4,
        "Fridge stock decremented to 4"
    );
    assert_eq!(
        vm.obj_attr(fridge_id, 1),
        1,
        "Fridge recorded 1 meal cooked"
    );
    assert_eq!(vm.obj_attr(counter_id, 0), 1, "Counter prepped 1 meal");
    assert_eq!(vm.obj_attr(stove_id, 0), 1, "Stove cooked 1 meal");
    assert_eq!(
        vm.sim_skill(SKILL_COOKING),
        220,
        "Sim gained +20 Cooking XP"
    );
    let plate_id = vm.obj_attr(fridge_id, 2) as u16;
    assert!(plate_id > 0, "Fridge saved spawned Meal Plate ID");
    // Expected nutrition = 200 / 20 + 30 + 10 = 50!
    assert_eq!(
        vm.obj_attr(plate_id, 0),
        50,
        "Skill-scaled + counter-bonus nutrition"
    );

    // Eat the spawned Meal Plate -> restores Hunger and destroys itself!
    let hunger_before = vm.sim_motive(MOTIVE_HUNGER);
    vm.run_interaction(plate_id, "Eat Meal", None);
    assert!(vm.sim_motive(MOTIVE_HUNGER) >= hunger_before + 49.0);
    assert!(
        vm.world.removals.contains(&plate_id),
        "Meal Plate must schedule itself for removal via destroy_self()"
    );

    // 6. Frost Fridge cooking chain — FAILURE + `defer` ROLLBACK path!
    // Force the Stove to fail -> Fridge's `defer { if !committed { self.stock += 1; credit_funds(meal_cost); } }`
    // MUST refund BOTH the $15 AND the pantry stock!
    vm.world.objects.get_mut(&stove_id).unwrap().attributes[2] = 1; // force_fail = true
    let funds_pre_fail = vm.world.budget.funds;
    let stock_pre_fail = vm.obj_attr(fridge_id, 0);
    let meals_pre_fail = vm.obj_attr(fridge_id, 1);
    vm.world
        .objects
        .get_mut(&vm.sim_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_HUNGER] = -50.0;
    vm.run_interaction(fridge_id, "Cook Meal", None);
    assert_eq!(
        vm.world.budget.funds, funds_pre_fail,
        "defer rollback must refund meal_cost on Stove failure"
    );
    assert_eq!(
        vm.obj_attr(fridge_id, 0),
        stock_pre_fail,
        "defer rollback must restore Fridge stock on Stove failure"
    );
    assert_eq!(
        vm.obj_attr(fridge_id, 1),
        meals_pre_fail,
        "meals_cooked must not increment on failed cook"
    );
}

#[test]
fn multi_tile_v2_object_emits_master_and_tile_objds() {
    let src = r#"
object "Open Double Bed V2" {
    guid: 0x7F20_0012;
    price: 680;
    description: "A v2 two-tile double bed.";
    sprite: Sprite::procedural("double_bed", #4C6C92, #ECE8DC, #5E3E2A);
    master_id: 1;
    tiles: [
        tile {
            name: "Open Double Bed V2 (Left Lead)",
            guid: 0x7F20_0010,
            objd_id: 129,
            offset: [0, 0],
            lead: true,
            interaction_group: -1,
            dgrp_id: 101,
            shape: "double_bed_left",
        },
        tile {
            name: "Open Double Bed V2 (Right Slave)",
            guid: 0x7F20_0011,
            objd_id: 130,
            offset: [1, 0],
            lead: false,
            interaction_group: 1,
            dgrp_id: 102,
            shape: "double_bed_right",
        },
    ];

    state occupancy_mask: i16 = 0;

    interaction "Sleep Left" {
        guard(&self, sim) => !self.occupancy_mask.has_bit(1),
        run(&mut self, sim) {
            self.occupancy_mask.set_bit(1);
            for part in self.parts() {
                part.attr[0] = self.occupancy_mask;
            }
            sleep(1);
            self.occupancy_mask.clear_bit(1);
            for part in self.parts() {
                part.attr[0] = self.occupancy_mask;
            }
            return true;
        }
    }
}
"#;
    let obj = compile_v2_source("double-bed.antics", src, &PackResolverConfig::default())
        .expect("compile multi-tile v2");
    assert_eq!(obj.tile_guids, vec![0x7F20_0010, 0x7F20_0011]);
    let report = verify_object_safety(&obj).expect("verify multi-tile");
    assert!(report.is_ok(), "violations: {:?}", report.violations);
    let iff = Iff::parse(obj.iff_bytes).expect("parse iff");
    assert!(iff.get(b"OBJD", 128).is_some());
    assert!(iff.get(b"OBJD", 129).is_some());
    assert!(iff.get(b"OBJD", 130).is_some());
    assert!(iff.get(b"DGRP", 101).is_some());
    assert!(iff.get(b"DGRP", 102).is_some());
}
