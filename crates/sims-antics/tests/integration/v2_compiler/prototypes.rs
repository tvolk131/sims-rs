//! End-to-end prototypes (Camp Cot, Retro TV, Floor Lamp, Frost Fridge) and multi-tile objects.

use super::*;

// ===========================================================================
// 3. End-to-End Prototypes: Camp Cot, Retro TV, Floor Lamp, Frost Fridge Chain
//    (Compiled .antics -> .air -> .iff, Verified 0 Violations, Executed in VM)
// ===========================================================================

pub(super) const COMMON_HELPERS_V2: &str = r#"pub fn restore_motive_loop(
    sim: &mut Sim,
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

pub trait RestFurniture: Object {
    const NAP_CYCLES: i16 = 3;
    const NAP_TICKS: i16 = 2;
    const ENERGY_STEP: i16;
    const COMFORT_STEP: i16 = 5;
    const MAX_ENERGY: i16 = 80;
    const energy_ad: i16 = 60;
    const comfort_ad: i16 = 20;

    const settle: Sound = Sound::preset("soft_thud");

    const SIDE_ENTRY: Slot = Slot {
        kind: routing,
        offset: [0.75, 0.0, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: east,
    };

    #[
        interaction(
            "Take a Nap",
            autonomy = 65,
            attenuation = 0.015,
            advertises = [
                energy +energy_ad(min: -100),
                comfort +comfort_ad(min: -100),
            ],
            guard = Self::can_take_a_nap
        )
    ]
    fn take_a_nap(&mut self, sim: &mut Sim) {
        with lock(self.occupied) {
            play_sound(settle, self);
            for _ in 0..NAP_CYCLES cancel_on_abort {
                sleep(NAP_TICKS);
                sim.motive.energy += ENERGY_STEP;
                sim.motive.comfort += COMFORT_STEP;
                self.total_cycles += 1;
            }
        }
        return true;
    }

    fn can_take_a_nap(&self, sim: &Sim) -> bool {
        !self.occupied && sim.motive.energy < MAX_ENERGY
    }
}
"#;

pub(super) const CAMP_COT_V2: &str = r#"
use proto_pack::templates::RestFurniture;

struct OpenCampCotV2 {
    occupied: bool,
    total_cycles: i16,
}

impl Default for OpenCampCotV2 {
    fn default() -> Self {
        Self {
            occupied: false,
            total_cycles: 0,
        }
    }
}

impl Object for OpenCampCotV2 {
    const NAME: &str = "Open Camp Cot V2";
    const GUID: u32 = 0x7F20_0002;
    const PRICE: u16 = 210;
    const CATEGORY: Category = Category::Seating;
    const DESCRIPTION: &str = "A v2 clean-room folding camp cot instantiated from RestFurniture.";
    const SPRITE: Sprite = Sprite::procedural("cot", #587C60, #E4E0D2, #404844);
}

impl RestFurniture for OpenCampCotV2 {
    const ENERGY_STEP: i16 = 20;

    // Extra interaction added directly on top of the template!
    #[
        interaction(
            "Quick Power Nap",
            autonomy = 40,
            attenuation = 0.02,
            advertises = [
                energy +25 (min: -100),
            ],
            guard = Self::can_quick_power_nap
        )
    ]
    fn quick_power_nap(&mut self, sim: &mut Sim) {
        with lock(self.occupied) {
            play_sound(settle, self);
            sleep(1);
            sim.motive.energy += ENERGY_STEP;
            self.total_cycles += 1;
        }
        return true;
    }

    fn can_quick_power_nap(&self, sim: &Sim) -> bool {
        !self.occupied && sim.motive.energy < MAX_ENERGY
    }
}
"#;

pub(super) const RETRO_TV_V2: &str = r#"use proto_pack::common::restore_motive_loop;

struct OpenRetroTelevisionV2 {
    occupied: bool,
    power: bool,
    watch_cycles: i16,
}

impl Default for OpenRetroTelevisionV2 {
    fn default() -> Self {
        Self {
            occupied: false,
            power: false,
            watch_cycles: 0,
        }
    }
}

impl Object for OpenRetroTelevisionV2 {
    const NAME: &str = "Open Retro Television V2";
    const GUID: u32 = 0x7F20_0052;
    const PRICE: u16 = 380;
    const CATEGORY: Category = Category::Electronics;
    const DESCRIPTION: &str = "A v2 cabinet television with power state, helper watch loop, and cancel-safe lock.";
    const SPRITE: Sprite = Sprite::procedural("television", #765438, #364856, #423022);
}

impl OpenRetroTelevisionV2 {
    const WATCH_TICKS: i16 = 2;
    const MAX_CYCLES: i16 = 4;
    const FUN_STEP: i16 = 24;
    const MAX_ENTRY_FUN: i16 = 95;

    const switch_click: Sound = Sound::preset("ui_click");
    const jingle: Sound = Sound::preset("chime");

    const VIEWER: Slot = Slot {
        kind: routing,
        offset: [0.0, -1.25, 0.0],
        standing: true,
        sitting: true,
        ground: true,
        facing: north,
    };

    #[interaction("Turn On", autonomy = 30, attenuation = 0.02, guard = Self::can_turn_on)]
    fn turn_on(&mut self, sim: &mut Sim) {
        self.power = true;
        play_sound(switch_click, self);
        return true;
    }

    fn can_turn_on(&self, sim: &Sim) -> bool {
        !self.power
    }

    #[interaction("Turn Off", autonomy = 20, attenuation = 0.02, guard = Self::can_turn_off)]
    fn turn_off(&mut self, sim: &mut Sim) {
        self.power = false;
        play_sound(switch_click, self);
        return true;
    }

    fn can_turn_off(&self, sim: &Sim) -> bool {
        self.power && !self.occupied
    }

    #[
        interaction(
            "Watch TV",
            autonomy = 60,
            attenuation = 0.02,
            advertises = [
                fun +75 (min: -100),
            ],
            guard = Self::can_watch_tv
        )
    ]
    fn watch_tv(&mut self, sim: &mut Sim) {
        with lock(self.occupied) {
            if !self.power {
                self.power = true;
                play_sound(switch_click, self);
            }
            play_sound(jingle, self);
            restore_motive_loop(
                sim,
                Motive::Fun,
                MAX_CYCLES,
                WATCH_TICKS,
                FUN_STEP,
                100,
                &mut self.watch_cycles,
            );
        }
        return true;
    }

    fn can_watch_tv(&self, sim: &Sim) -> bool {
        !self.occupied && sim.motive.fun < MAX_ENTRY_FUN
    }
}
"#;

pub(super) const FLOOR_LAMP_V2: &str = r#"struct OpenFloorLampV2 {
    occupied: bool,
    lit: bool,
}

impl Default for OpenFloorLampV2 {
    fn default() -> Self {
        Self {
            occupied: false,
            lit: true,
        }
    }
}

impl Object for OpenFloorLampV2 {
    const NAME: &str = "Open Floor Lamp V2";
    const GUID: u32 = 0x7F20_0070;
    const PRICE: u16 = 110;
    const CATEGORY: Category = Category::Lighting;
    const DESCRIPTION: &str = "A v2 floor lamp with multi-graphic off/on states and Room score boost.";
    const GRAPHICS: &[Sprite] = &[
        Sprite::procedural("floor_lamp", #988C74, #B4A890, #604E34),
        Sprite::procedural("floor_lamp", #F2E0AE, #FCF0CE, #745E3E),
    ];

    fn init(&mut self) {
        set_graphic(1);
    }
}

impl OpenFloorLampV2 {
    const ROOM_BOOST: i16 = 35;
    const ENJOY_TICKS: i16 = 1;

    const lamp_switch: Sound = Sound::preset("ui_click");

    const FRONT: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.65, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    #[interaction("Turn On Light", autonomy = 40, attenuation = 0.02, advertises = [room +40 (min: -100)], guard = Self::can_turn_on_light)]
    fn turn_on_light(&mut self, sim: &mut Sim) {
        self.lit = true;
        set_graphic(1);
        play_sound(lamp_switch, self);
        sim.motive.room += ROOM_BOOST;
        return true;
    }

    fn can_turn_on_light(&self, sim: &Sim) -> bool {
        !self.lit
    }

    #[interaction("Turn Off Light", autonomy = 15, attenuation = 0.02, guard = Self::can_turn_off_light)]
    fn turn_off_light(&mut self, sim: &mut Sim) {
        self.lit = false;
        set_graphic(0);
        play_sound(lamp_switch, self);
        return true;
    }

    fn can_turn_off_light(&self, sim: &Sim) -> bool {
        self.lit
    }

    #[interaction("Enjoy Warm Light", autonomy = 30, attenuation = 0.02, advertises = [room +45 (min: -100)], guard = Self::can_enjoy_warm_light)]
    fn enjoy_warm_light(&mut self, sim: &mut Sim) {
        with lock(self.occupied) {
            sleep(ENJOY_TICKS);
            sim.motive.room += ROOM_BOOST;
        }
        return true;
    }

    fn can_enjoy_warm_light(&self, sim: &Sim) -> bool {
        !self.occupied && self.lit
    }
}
"#;

const OAK_COUNTER_V2: &str = r#"struct OpenOakCounterV2 {
    meals_prepped: i16,
    occupied: bool,
}

impl Default for OpenOakCounterV2 {
    fn default() -> Self {
        Self {
            meals_prepped: 0,
            occupied: false,
        }
    }
}

impl Object for OpenOakCounterV2 {
    const NAME: &str = "Open Oak Counter V2";
    const GUID: u32 = 0x7F20_0021;
    const PRICE: u16 = 260;
    const CATEGORY: Category = Category::Surfaces;
    const DESCRIPTION: &str = "A v2 kitchen prep counter advertising functional prep.";
    const SPRITE: Sprite = Sprite::procedural("counter", #A67A4E, #E8E4DA, #583E2A);
}

impl OpenOakCounterV2 {
    const PREP_SCORE: i16 = 50;
    const PREP_NUTRITION_BONUS: i16 = 10;

    const chop: Sound = Sound::preset("wood_creak");

    const TOP_SURFACE: Slot = Slot {
        kind: container,
        offset: [0.0, 0.0, 0.64],
        standing: false,
        sitting: false,
        ground: false,
        facing: north,
    };

    const FRONT: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    #[functional(prep, score = PREP_SCORE, guard = Self::can_prep)]
    fn prep(&mut self, sim: &mut Sim) {
        self.meals_prepped += 1;
        temp[3] = PREP_NUTRITION_BONUS;
        play_sound(chop, self);
        return true;
    }

    fn can_prep(&self, sim: &Sim) -> bool {
        !self.occupied
    }
}
"#;

const HEARTH_STOVE_V2: &str = r#"struct OpenHearthStoveV2 {
    meals_cooked: i16,
    occupied: bool,
    force_fail: bool,
}

impl Default for OpenHearthStoveV2 {
    fn default() -> Self {
        Self {
            meals_cooked: 0,
            occupied: false,
            force_fail: false,
        }
    }
}

impl Object for OpenHearthStoveV2 {
    const NAME: &str = "Open Hearth Stove V2";
    const GUID: u32 = 0x7F20_0022;
    const PRICE: u16 = 490;
    const CATEGORY: Category = Category::Appliances;
    const DESCRIPTION: &str = "A v2 kitchen range scaling nutrition with Cooking skill and spawning Meal Plate.";
    const SPRITE: Sprite = Sprite::procedural("stove", #DADEE4, #949CA6, #2E343C);
}

impl OpenHearthStoveV2 {
    const COOK_SCORE: i16 = 60;
    const COOK_TICKS: i16 = 2;
    const BASE_HUNGER_VALUE: i16 = 30;
    const SKILL_DIVISOR: i16 = 20;
    const MAX_NUTRITION: i16 = 95;

    const sizzle: Sound = Sound::preset("sizzle");

    const FRONT: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    #[functional(cook, score = COOK_SCORE, guard = Self::can_cook)]
    fn cook(&mut self, sim: &mut Sim, lot: &mut Lot, cooking_skill: i16, sim_id: ObjectId, plate_slot: i16, prep_bonus: i16) {
        if self.force_fail {
            return false;
        }
        play_sound(sizzle, self);
        sleep(COOK_TICKS);

        let mut nutrition = cooking_skill / SKILL_DIVISOR + BASE_HUNGER_VALUE + prep_bonus;
        if nutrition > MAX_NUTRITION {
            nutrition = MAX_NUTRITION;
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

    fn can_cook(&self, sim: &Sim) -> bool {
        !self.occupied
    }
}
"#;

const MEAL_PLATE_V2: &str = r#"struct OpenMealPlateV2 {
    nutrition: i16,
    is_full: bool,
}

impl Default for OpenMealPlateV2 {
    fn default() -> Self {
        Self {
            nutrition: Self::DEFAULT_NUTRITION,
            is_full: true,
        }
    }
}

impl Object for OpenMealPlateV2 {
    const NAME: &str = "Open Meal Plate V2";
    const GUID: u32 = 0x7F20_0023;
    const PRICE: u16 = 0;
    const DESCRIPTION: &str = "A v2 cooked meal plate spawned on-lot by the stove.";
    const SPRITE: Sprite = Sprite::procedural("meal_plate", #F2F0EA, #C48044, #58924C);

    fn init(&mut self) {
        self.data[4] = 1;
        self.data[42] = 3;
    }
}

impl OpenMealPlateV2 {
    const DEFAULT_NUTRITION: i16 = 40;
    const BITE_TICKS: i16 = 1;
    const BITES: i16 = 2;

    const eat_sfx: Sound = Sound::preset("chime");
    const dispose_sfx: Sound = Sound::preset("ui_click");

    const FRONT: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.55, 0.0],
        standing: true,
        sitting: true,
        ground: true,
        facing: north,
    };

    #[interaction("Eat Meal", autonomy = 40, attenuation = 0.02, advertises = [hunger +70 (min: -100)], guard = Self::can_eat_meal)]
    fn eat_meal(&mut self, sim: &mut Sim, lot: &mut Lot) {
        let per_bite = self.nutrition / BITES;
        let remainder = self.nutrition % BITES;
        for _ in 0..BITES {
            sleep(BITE_TICKS);
            sim.motive.hunger += per_bite;
        }
        sim.motive.hunger += remainder;
        play_sound(eat_sfx, self);
        self.is_full = false;
        play_sound(dispose_sfx, self);
        destroy_self();
        return true;
    }

    fn can_eat_meal(&self, sim: &Sim) -> bool {
        self.is_full
    }
}
"#;

const FROST_FRIDGE_V2: &str = r#"struct OpenFrostFridgeV2 {
    stock: i16,
    meals_cooked: i16,
    last_plate: ObjectId,
}

impl Default for OpenFrostFridgeV2 {
    fn default() -> Self {
        Self {
            stock: Self::INITIAL_STOCK,
            meals_cooked: 0,
            last_plate: 0,
        }
    }
}

impl Object for OpenFrostFridgeV2 {
    const NAME: &str = "Open Frost Fridge V2";
    const GUID: u32 = 0x7F20_0020;
    const PRICE: u16 = 550;
    const CATEGORY: Category = Category::Appliances;
    const DESCRIPTION: &str = "A v2 fridge coordinating Counter + Stove with defer rollback and auto stack_obj safety.";
    const SPRITE: Sprite = Sprite::procedural("fridge", #E4EAEE, #B0BCC6, #5C6670);
}

impl OpenFrostFridgeV2 {
    const INITIAL_STOCK: i16 = 5;
    const MEAL_COST: i16 = 15;
    const MAX_ENTRY_HUNGER: i16 = 90;
    const COOKING_XP: i16 = 20;

    const door: Sound = Sound::preset("soft_thud");

    const FRONT: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    #[
        interaction(
            "Cook Meal",
            autonomy = 55,
            attenuation = 0.02,
            advertises = [
                hunger +75 (min: -100),
            ],
            guard = Self::can_cook_meal
        )
    ]
    fn cook_meal(&mut self, sim: &mut Sim, lot: &Lot) {
        if self.stock <= 0 {
            return false;
        }
        let Some(counter) = find_best_object(prep) else {
            return false;
        };
        let Some(stove) = find_best_object(cook) else {
            return false;
        };
        if !debit_funds(MEAL_COST) {
            return false;
        }
        self.stock -= 1;
        play_sound(door, self);

        let mut committed = false;
        defer {
            if !committed {
                self.stock += 1;
                credit_funds(MEAL_COST);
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
        sim.skill.cooking += COOKING_XP;
        committed = true;
        return true;
    }

    fn can_cook_meal(&self, sim: &mut Sim) -> bool {
        self.stock > 0 && sim.motive.hunger < MAX_ENTRY_HUNGER && can_afford(MEAL_COST)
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
    let src = r#"struct OpenDoubleBedV2 {
    occupancy_mask: i16,
}

impl Default for OpenDoubleBedV2 {
    fn default() -> Self {
        Self {
            occupancy_mask: 0,
        }
    }
}

impl Object for OpenDoubleBedV2 {
    const NAME: &str = "Open Double Bed V2";
    const GUID: u32 = 0x7F20_0012;
    const PRICE: u16 = 680;
    const DESCRIPTION: &str = "A v2 two-tile double bed.";
    const SPRITE: Sprite = Sprite::procedural("double_bed", #4C6C92, #ECE8DC, #5E3E2A);
    const MASTER_ID: u16 = 1;
    const TILES: &[Tile] = &[
        Tile {
            name: "Open Double Bed V2 (Left Lead)",
            guid: 0x7F20_0010,
            objd_id: 129,
            offset: [0, 0],
            lead: true,
            interaction_group: -1,
            dgrp_id: 101,
            shape: "double_bed_left",
        },
        Tile {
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
}

impl OpenDoubleBedV2 {
    #[interaction("Sleep Left", guard = Self::can_sleep_left)]
    fn sleep_left(&mut self, sim: &mut Sim) {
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

    fn can_sleep_left(&self, sim: &Sim) -> bool {
        !self.occupancy_mask.has_bit(1)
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
