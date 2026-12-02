//! The four life-sim patterns through real `sims-vm` entry points.

use super::*;

#[test]
fn vm_migrated_starter_objects_run_via_pie_menu_and_sim_queue() {
    let pack = compile_pack_dir(&open_pack_dir()).unwrap();
    let mut fx = PackVmFixture::from_pack(&pack, 500);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let bench = vm.create(&mut fx.world, BENCH_GUID).unwrap();
    let cot = vm.create(&mut fx.world, COT_GUID).unwrap();
    let basin = vm.create(&mut fx.world, BASIN_GUID).unwrap();
    let sim = fx.sim_id;

    // Bench: Sit and Rest (+40 comfort) via real pie_menu + pick + Sim execution!
    assert_eq!(
        PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, bench).len(),
        1
    );
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, bench, 0, 32, |_, _| {});
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_COMFORT],
        20.0
    );

    // Cot: Take a Nap yields 6 turns (3 * idle(2)), +60 energy!
    let yields =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, cot, 0, 32, |_, _| {});
    assert_eq!(yields, 6);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_ENERGY],
        20.0
    );

    // Cot: Native player cancellation via `vm.cancel` exits early and clears occupancy!
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_ENERGY] = -40.0;
    let cot_entries = vm.pie_menu(&mut fx.world, sim, cot).unwrap();
    let cot_uid = vm
        .pick(&mut fx.world, sim, cot_entries[0].action.clone())
        .unwrap()
        .unwrap();
    let mut cot_cancelled = false;
    let mut cot_cancel_yields = 0usize;
    for _ in 0..32 {
        fx.world.objects.get_mut(&sim).unwrap().data[25] = 1;
        let status = vm.turn(&mut fx.world, sim, 4_000).unwrap();
        if fx.world.objects[&sim].stack.len() > 1 && matches!(status, Status::Yielded) {
            cot_cancel_yields += 1;
            if cot_cancel_yields == 1 {
                assert_eq!(fx.world.objects[&cot].attributes[0], 1);
                assert!(vm.cancel(&mut fx.world, sim, cot_uid).unwrap());
                cot_cancelled = true;
            }
        } else if cot_cancelled && fx.world.objects[&sim].stack.len() == 1 {
            break;
        }
    }
    assert!(cot_cancelled);
    assert_eq!(cot_cancel_yields, 2);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_ENERGY],
        -40.0
    );
    assert_eq!(fx.world.objects[&cot].attributes[0], 0);
    if let Some(person) = fx.world.objects.get_mut(&sim).unwrap().person.as_mut() {
        person.active.uid = 0;
        person.active.flags = 0;
        person.data[33] = 0;
        person.object_uses.clear();
    }

    // Basin: Use Basin sets bladder = 100 and hygiene += 25!
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, basin, 0, 32, |_, _| {});
    let p = fx.world.objects[&sim].person.as_ref().unwrap();
    assert_eq!(p.motives[MOTIVE_BLADDER], 100.0);
    assert_eq!(p.motives[MOTIVE_HYGIENE], -5.0);
    // Now bladder == 100, so pie_menu guard rejects Use Basin!
    assert!(PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, basin).is_empty());

    assert_eq!(
        played_sounds(&sounds),
        vec![
            "open_bench_creak",
            "open_cot_settle",
            "open_cot_settle",
            "open_basin_flush",
        ]
    );
}

#[test]
fn vm_pattern_a_multi_tile_double_bed_pie_menu_occupancy_and_native_vm_cancel() {
    let pack = compile_pack_dir(&open_pack_dir()).unwrap();
    let mut fx = PackVmFixture::from_pack(&pack, 500);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    // Instantiate the multi-tile group via sims-vm's real group factory!
    let lead = vm
        .create(&mut fx.world, BED_MASTER_GUID)
        .expect("multi-tile double bed factory creation failed");
    assert_eq!(fx.world.objects[&lead].guid, BED_LEAD_GUID);

    let slave = *fx
        .world
        .next_parts
        .get(&lead)
        .expect("lead tile must link to slave tile via next_parts");
    assert_eq!(fx.world.objects[&slave].guid, BED_SLAVE_GUID);
    assert_eq!(
        fx.world.objects[&slave].multipart.as_ref().unwrap().parent,
        lead as i16
    );
    assert_eq!(
        fx.world.objects[&slave].multipart.as_ref().unwrap().group,
        [1, 0, 0]
    );

    let sim = fx.sim_id;

    // Clicking the SLAVE tile redirects pie_menu to the LEAD tile and offers both sides!
    let slave_menu = vm.pie_menu(&mut fx.world, sim, slave).unwrap();
    assert_eq!(slave_menu.len(), 2);
    assert_eq!(slave_menu[0].action.target as u16, lead);
    assert_eq!(slave_menu[1].action.target as u16, lead);

    // 1. Full sleep on Left Side (table_index 0) picked from the slave tile:
    // verify shared occupancy synced to BOTH lead and slave mid-sleep, and cleared on wake!
    let mut saw_synced_occupancy = false;
    let yields = PackVmFixture::run_pie_interaction(
        &mut vm,
        &mut fx.world,
        sim,
        slave,
        0,
        64,
        |world, y| {
            if y == 1 {
                assert_eq!(world.objects[&lead].attributes[0], 1);
                assert_eq!(world.objects[&slave].attributes[0], 1);
                saw_synced_occupancy = true;
            }
        },
    );
    assert!(saw_synced_occupancy);
    assert_eq!(yields, 10, "5 cycles * idle(2) = 10 yields");
    let p = fx.world.objects[&sim].person.as_ref().unwrap();
    assert_eq!(p.motives[MOTIVE_ENERGY], 80.0);
    assert_eq!(p.motives[MOTIVE_COMFORT], 30.0);
    assert_eq!(fx.world.objects[&lead].attributes[0], 0);
    assert_eq!(fx.world.objects[&slave].attributes[0], 0);
    assert_eq!(fx.world.objects[&lead].attributes[2], 5);

    // 2. Native player cancellation via `vm.cancel(&mut world, sim, active_uid)` on Right Side!
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_ENERGY] = 0.0;

    let entries = vm.pie_menu(&mut fx.world, sim, lead).unwrap();
    let right_side = entries
        .into_iter()
        .find(|e| e.action.table_index == 1)
        .expect("Sleep (Right Side) must be offered");
    let uid = vm
        .pick(&mut fx.world, sim, right_side.action)
        .unwrap()
        .unwrap();

    let mut cancelled = false;
    let mut yields2 = 0usize;
    for _ in 0..32 {
        fx.world.objects.get_mut(&sim).unwrap().data[25] = 1;
        let status = vm.turn(&mut fx.world, sim, 4_000).unwrap();
        if fx.world.objects[&sim].stack.len() > 1 && matches!(status, Status::Yielded) {
            yields2 += 1;
            if yields2 == 1 {
                assert_eq!(fx.world.objects[&lead].attributes[0], 2);
                assert_eq!(fx.world.objects[&slave].attributes[0], 2);
                assert!(
                    vm.cancel(&mut fx.world, sim, uid).unwrap(),
                    "vm.cancel must accept the active sleep interaction uid"
                );
                cancelled = true;
            }
        } else if cancelled && fx.world.objects[&sim].stack.len() == 1 {
            break;
        }
    }
    assert!(cancelled);
    assert_eq!(
        yields2, 2,
        "finishes active idle(2) then breaks on priority == 0"
    );
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_ENERGY],
        0.0
    );
    assert_eq!(fx.world.objects[&lead].attributes[0], 0);
    assert_eq!(fx.world.objects[&slave].attributes[0], 0);

    assert_eq!(
        played_sounds(&sounds),
        vec![
            "open_double_bed_settle",
            "open_double_bed_wake",
            "open_double_bed_settle",
            "open_double_bed_wake",
        ]
    );
}

#[test]
fn vm_pattern_b_multi_object_cooking_chain_on_lot_and_skill_scaling() {
    let pack = compile_pack_dir(&open_pack_dir()).unwrap();
    let mut fx = PackVmFixture::from_pack(&pack, 100);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let fridge = vm.create(&mut fx.world, FRIDGE_GUID).unwrap();
    let counter = vm.create(&mut fx.world, COUNTER_GUID).unwrap();
    let stove = vm.create(&mut fx.world, STOVE_GUID).unwrap();
    // Place appliances on real on-lot tiles inside room 1 (stove at (6, 6) facing North=0
    // so the tile ahead (6, 5) is free for on-lot Open Meal Plate creation!).
    PackVmFixture::place_on_tile(&mut fx.world, fridge, 4, 6, 0);
    PackVmFixture::place_on_tile(&mut fx.world, counter, 5, 6, 0);
    PackVmFixture::place_on_tile(&mut fx.world, stove, 6, 6, 0);
    let sim = fx.sim_id;

    // Verify pie_menu guard rejects when funds < $15, accepts at $100.
    fx.world.budget.funds = 10;
    assert!(PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, fridge).is_empty());
    fx.world.budget.funds = 100;
    assert_eq!(
        PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, fridge).len(),
        1
    );

    // Meal 1: Novice cook (Cooking skill = 0) -> base 30 + prep 10 + 0/20 = 40 nutrition!
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[SKILL_COOKING] = 0;
    let yields1 =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, fridge, 0, 32, |_, _| {});
    assert_eq!(yields1, 2, "Stove CookOnStove yields idle(2)");
    assert_eq!(fx.world.budget.funds, 85); // 100 - 15
    assert_eq!(fx.world.objects[&fridge].attributes[0], 4);
    assert_eq!(fx.world.objects[&fridge].attributes[1], 1);
    assert_eq!(fx.world.objects[&counter].attributes[0], 1);
    assert_eq!(fx.world.objects[&stove].attributes[0], 1);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().data[SKILL_COOKING],
        20
    );

    // Verify Open Meal Plate was placed ON THE LOT directly ahead of the stove at tile (6, 5)!
    let plate1 = fx.world.objects[&fridge].attributes[2] as u16;
    assert!(plate1 > 0);
    assert_eq!(fx.world.objects[&plate1].guid, PLATE_GUID);
    assert_eq!(
        sims_sim::World::tile(fx.world.objects[&plate1].position),
        [6, 5, 1],
        "Open Meal Plate must be placed on-lot at the tile ahead of the stove"
    );
    let novice_nutrition = fx.world.objects[&plate1].attributes[0];
    assert_eq!(novice_nutrition, 40);

    // Sim eats plate1 via real pie_menu + pick: hunger -50 -> -10, plate disposed & removed!
    let plate_menu = PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, plate1);
    assert_eq!(plate_menu.len(), 1);
    assert_eq!(plate_menu[0].0, 0); // "Eat Meal" offered, "Clean Up" blocked while full
    let eat_yields =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, plate1, 0, 32, |_, _| {});
    assert_eq!(eat_yields, 2);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_HUNGER],
        -10.0
    );
    assert_eq!(fx.world.objects[&plate1].attributes[1], 0);
    assert!(
        fx.world.removals.contains(&plate1),
        "EatMeal must dispose/remove the plate via remove_object(stack_obj)"
    );
    // Clear the removed plate's grid cell as end-of-tick removal does so tile (6, 5) is free again.
    let grid = &mut fx.world.arrays.get_mut(&3).unwrap().data;
    let idx = (6 * 64 + 5) * 2;
    assert_eq!(
        &grid[idx..idx + 2],
        &[0, 0],
        "take_off_to_remove cleared tile (6, 5)"
    );

    // Meal 2: Skilled chef (Cooking skill = 600) -> base 30 + prep 10 + 600/20 = 70 nutrition!
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[SKILL_COOKING] = 600;
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, fridge, 0, 32, |_, _| {});
    let plate2 = fx.world.objects[&fridge].attributes[2] as u16;
    assert_ne!(plate2, plate1);
    assert_eq!(
        sims_sim::World::tile(fx.world.objects[&plate2].position),
        [6, 5, 1]
    );
    let chef_nutrition = fx.world.objects[&plate2].attributes[0];
    assert_eq!(chef_nutrition, 70);
    assert!(chef_nutrition > novice_nutrition);

    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, plate2, 0, 32, |_, _| {});
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_HUNGER],
        60.0
    );
    assert!(fx.world.removals.contains(&plate2));

    // Meal 3: a near-master cook (990) gains only the 10 points left to 1000, and the plate
    // carries 990/20 + 30 + 10 = 89.
    let set_cooking = |world: &mut World, skill: i16| {
        world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[SKILL_COOKING] = skill;
    };
    let cooking = |world: &World| world.objects[&sim].person.as_ref().unwrap().data[SKILL_COOKING];
    // The fridge offers Cook Meal only below 90 Hunger.
    let make_hungry = |world: &mut World| {
        world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .motives[MOTIVE_HUNGER] = 0.0;
    };
    set_cooking(&mut fx.world, 990);
    make_hungry(&mut fx.world);
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, fridge, 0, 32, |_, _| {});
    assert_eq!(cooking(&fx.world), 1000, "Cooking stops at 1000");
    let plate3 = fx.world.objects[&fridge].attributes[2] as u16;
    assert_eq!(fx.world.objects[&plate3].attributes[0], 89);
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, plate3, 0, 32, |_, _| {});
    assert!(fx.world.removals.contains(&plate3));

    // Meal 4: a skill past the cap (1200) is left alone (no overflow) and the nutrition stops at
    // the stove's 95.
    set_cooking(&mut fx.world, 1200);
    make_hungry(&mut fx.world);
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, fridge, 0, 32, |_, _| {});
    assert_eq!(
        cooking(&fx.world),
        1200,
        "a skill past the cap is not raised"
    );
    let plate4 = fx.world.objects[&fridge].attributes[2] as u16;
    assert_eq!(fx.world.objects[&plate4].attributes[0], 95);
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, plate4, 0, 32, |_, _| {});
    assert!(fx.world.removals.contains(&plate4));

    // A cook cancelled while the pan is on (the action's priority drops to 0 during the stove's
    // sleep) serves no plate, and the fridge gives back the money and the stock.
    set_cooking(&mut fx.world, 0);
    make_hungry(&mut fx.world);
    let funds_before_cancel = fx.world.budget.funds;
    let stock_before_cancel = fx.world.objects[&fridge].attributes[0];
    let meals_before_cancel = fx.world.objects[&stove].attributes[0];
    let cancel_yields =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, fridge, 0, 32, |w, _| {
            w.objects
                .get_mut(&sim)
                .unwrap()
                .person
                .as_mut()
                .unwrap()
                .data[33] = 0;
        });
    assert!(cancel_yields >= 1, "the cancel landed during the cook");
    assert_eq!(fx.world.budget.funds, funds_before_cancel);
    assert_eq!(fx.world.objects[&fridge].attributes[0], stock_before_cancel);
    assert_eq!(fx.world.objects[&stove].attributes[0], meals_before_cancel);
    assert_eq!(cooking(&fx.world), 0, "a cancelled cook teaches nothing");

    // Verify atomic refund if stove cannot place a plate (block tile (6, 5) with a bench!).
    let blocker = vm.create(&mut fx.world, BENCH_GUID).unwrap();
    PackVmFixture::place_on_tile(&mut fx.world, blocker, 6, 5, 0);
    let funds_before_fail = fx.world.budget.funds;
    let stock_before_fail = fx.world.objects[&fridge].attributes[0];
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, fridge, 0, 32, |_, _| {});
    assert_eq!(
        fx.world.budget.funds, funds_before_fail,
        "failed on-lot plate placement must refund meal cost"
    );
    assert_eq!(
        fx.world.objects[&fridge].attributes[0], stock_before_fail,
        "failed on-lot plate placement must restore fridge stock"
    );

    let played = played_sounds(&sounds);
    assert!(played.contains(&"open_fridge_door".to_owned()));
    assert!(played.contains(&"open_counter_chop".to_owned()));
    assert!(played.contains(&"open_stove_sizzle".to_owned()));
    assert!(played.contains(&"open_plate_eat".to_owned()));
    assert!(played.contains(&"open_plate_dispose".to_owned()));
}

#[test]
fn vm_pattern_c_wall_phone_dialog_branching_and_fwav_events() {
    let pack = compile_pack_dir(&open_pack_dir()).unwrap();
    let mut fx = PackVmFixture::from_pack(&pack, 200);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let phone = vm.create(&mut fx.world, PHONE_GUID).unwrap();
    let fridge = vm.create(&mut fx.world, FRIDGE_GUID).unwrap();
    let sim = fx.sim_id;

    let phone_def = fx.catalog.object(PHONE_GUID).unwrap();
    let str_301 = &fx.program.libraries[&phone_def.resource].strings[&301];
    assert_eq!(str_301[0], "Open Wall Phone");
    assert!(str_301.len() >= 8);

    // 1. QuickOrderGroceries (table_index 1, 2-button Yes/Cancel) -> Accept (FIRST)
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, phone, 1, 16, |world, y| {
        if y == 1 {
            let rec = world
                .dialogs
                .records
                .iter_mut()
                .rev()
                .find(|r| r.caller == sim)
                .expect("expected pending phone dialog owned by Sim");
            rec.status = DIALOG_FIRST;
        }
    });
    assert_eq!(fx.world.budget.funds, 160); // 200 - 40
    assert_eq!(fx.world.objects[&fridge].attributes[0], 9); // 5 + 4
    assert_eq!(fx.world.objects[&phone].attributes[1], 1);
    assert_eq!(fx.world.objects[&phone].attributes[0], 0);

    // 2. QuickOrderGroceries (table_index 1, 2-button Yes/Cancel) -> Cancel (SECOND)
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, phone, 1, 16, |world, y| {
        if y == 1 {
            let rec = world
                .dialogs
                .records
                .iter_mut()
                .rev()
                .find(|r| r.caller == sim)
                .expect("expected pending phone dialog");
            rec.status = DIALOG_SECOND;
        }
    });
    assert_eq!(fx.world.budget.funds, 160);
    assert_eq!(fx.world.objects[&fridge].attributes[0], 9);
    assert_eq!(fx.world.objects[&phone].attributes[1], 4);
    assert_eq!(fx.world.objects[&phone].attributes[0], 0);

    // 3. UsePhone (table_index 0, 3-button menu) -> Button 1: Order Groceries (FIRST)
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, phone, 0, 16, |world, y| {
        if y == 1 {
            let rec = world
                .dialogs
                .records
                .iter_mut()
                .rev()
                .find(|r| r.caller == sim)
                .expect("expected pending 3-button menu dialog");
            rec.status = DIALOG_FIRST;
        }
    });
    assert_eq!(fx.world.budget.funds, 120);
    assert_eq!(fx.world.objects[&fridge].attributes[0], 13);
    assert_eq!(fx.world.objects[&phone].attributes[1], 1);

    // 4. UsePhone (table_index 0, 3-button menu) -> Button 2: Chat with Neighbor (SECOND)
    let social_before = fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_SOCIAL];
    let fun_before = fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_FUN];
    let chat_yields = PackVmFixture::run_pie_interaction(
        &mut vm,
        &mut fx.world,
        sim,
        phone,
        0,
        24,
        |world, y| {
            if y == 1 {
                let rec = world
                    .dialogs
                    .records
                    .iter_mut()
                    .rev()
                    .find(|r| r.caller == sim)
                    .expect("expected pending 3-button menu dialog");
                rec.status = DIALOG_SECOND;
            }
        },
    );
    assert_eq!(chat_yields, 3, "1 dialog yield + idle(2) chat");
    assert_eq!(fx.world.objects[&phone].attributes[1], 2);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_SOCIAL],
        social_before + 35.0
    );
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_FUN],
        fun_before + 15.0
    );

    // 5. UsePhone (table_index 0, 3-button menu) -> Button 3: Call for Info (THIRD)
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, phone, 0, 16, |world, y| {
        if y == 1 {
            let rec = world
                .dialogs
                .records
                .iter_mut()
                .rev()
                .find(|r| r.caller == sim)
                .expect("expected pending 3-button menu dialog");
            rec.status = DIALOG_THIRD;
        }
    });
    assert_eq!(fx.world.objects[&phone].attributes[1], 3);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_FUN],
        fun_before + 25.0
    );

    let played = played_sounds(&sounds);
    assert!(played.contains(&"open_phone_ring".to_owned()));
    assert!(played.contains(&"open_phone_dial".to_owned()));
    assert!(played.contains(&"open_phone_confirm".to_owned()));
}

#[test]
fn vm_pattern_d_repairable_privacy_shower_guards_wear_repair_and_native_cancel() {
    let pack = compile_pack_dir(&open_pack_dir()).unwrap();
    let mut fx = PackVmFixture::from_pack(&pack, 500);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let shower = vm.create(&mut fx.world, SHOWER_GUID).unwrap();
    let sim = fx.sim_id;

    // Initially working: pie_menu offers ONLY Take Shower (0), NOT Repair Shower (1)!
    let init_menu = PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, shower);
    assert_eq!(init_menu.len(), 1);
    assert_eq!(init_menu[0].0, 0);

    // Run 3 showers: verify privacy lock mid-shower, hygiene refill, and break at wear == 3!
    let mut saw_privacy_lock = false;
    for use_idx in 1..=3 {
        fx.world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .motives[MOTIVE_HYGIENE] = 0.0;
        PackVmFixture::run_pie_interaction(
            &mut vm,
            &mut fx.world,
            sim,
            shower,
            0,
            32,
            |world, y| {
                if y == 1 {
                    assert_eq!(world.objects[&shower].attributes[0], 1);
                    saw_privacy_lock = true;
                }
            },
        );
        assert_eq!(fx.world.objects[&shower].attributes[0], 0);
        assert_eq!(fx.world.objects[&shower].attributes[1], use_idx);
        assert_eq!(
            fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_HYGIENE],
            100.0
        );
    }
    assert!(saw_privacy_lock);

    // After 3 uses, shower is BROKEN!
    assert_eq!(fx.world.objects[&shower].attributes[2], 1);
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[MOTIVE_HYGIENE] = -20.0;

    // Broken state pie_menu: Take Shower (0) is blocked, ONLY Repair Shower (1) is offered!
    let broken_menu = PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, shower);
    assert_eq!(broken_menu.len(), 1);
    assert_eq!(broken_menu[0].0, 1);

    // Native mid-repair cancel via `vm.cancel(&mut world, sim, uid)`:
    let entries = vm.pie_menu(&mut fx.world, sim, shower).unwrap();
    let repair_uid = vm
        .pick(&mut fx.world, sim, entries[0].action.clone())
        .unwrap()
        .unwrap();
    let mut cancelled = false;
    let mut r_yields = 0usize;
    for _ in 0..32 {
        fx.world.objects.get_mut(&sim).unwrap().data[25] = 1;
        let status = vm.turn(&mut fx.world, sim, 4_000).unwrap();
        if fx.world.objects[&sim].stack.len() > 1 && matches!(status, Status::Yielded) {
            r_yields += 1;
            if r_yields == 1 {
                assert!(vm.cancel(&mut fx.world, sim, repair_uid).unwrap());
                cancelled = true;
            }
        } else if cancelled && fx.world.objects[&sim].stack.len() == 1 {
            if let Some(person) = fx.world.objects.get_mut(&sim).unwrap().person.as_mut() {
                person.active.uid = 0;
                person.active.flags = 0;
                person.data[33] = 0;
                person.object_uses.clear();
            }
            break;
        }
    }
    assert!(cancelled);
    assert_eq!(fx.world.objects[&shower].attributes[2], 1);
    assert_eq!(fx.world.objects[&shower].attributes[0], 0);

    // Full repair with low Mechanical skill (0 -> step 20 -> 5 cycles).
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[SKILL_MECHANICAL] = 0;
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, shower, 1, 32, |_, _| {});
    let low_skill_cycles = fx.world.objects[&shower].attributes[4];
    assert_eq!(low_skill_cycles, 5);
    assert_eq!(fx.world.objects[&shower].attributes[2], 0);
    assert_eq!(fx.world.objects[&shower].attributes[1], 0);
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().data[SKILL_MECHANICAL],
        15
    );

    // Guards flip back: pie_menu offers ONLY Take Shower (0)!
    let fixed_menu = PackVmFixture::pie_menu_names(&mut vm, &mut fx.world, sim, shower);
    assert_eq!(fixed_menu.len(), 1);
    assert_eq!(fixed_menu[0].0, 0);

    // Compare repair speed with high Mechanical skill (600 -> step 50 -> 2 cycles).
    fx.world.objects.get_mut(&shower).unwrap().attributes[2] = 1;
    fx.world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[SKILL_MECHANICAL] = 600;
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, shower, 1, 32, |_, _| {});
    let high_skill_cycles = fx.world.objects[&shower].attributes[4];
    assert_eq!(high_skill_cycles, 2);
    assert!(high_skill_cycles < low_skill_cycles);

    // Shower succeeds again via pie_menu!
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, shower, 0, 32, |_, _| {});
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives[MOTIVE_HYGIENE],
        100.0
    );

    let played = played_sounds(&sounds);
    assert!(played.contains(&"open_shower_spray".to_owned()));
    assert!(played.contains(&"open_shower_wrench".to_owned()));
    assert!(played.contains(&"open_shower_fixed".to_owned()));
}
