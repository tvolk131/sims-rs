//! The four life-sim patterns through real `sims-vm` entry points.

use super::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Copies the pack's sources under `from` into `to` (every file but the specs), in name order.
fn copy_pack(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    // Copied in name order (the listing's own order depends on the filesystem).
    #[allow(clippy::disallowed_methods)]
    let mut entries: Vec<_> = std::fs::read_dir(from)
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let kind = e.file_type().unwrap();
        if kind.is_dir() && e.file_name() != "tests" {
            copy_pack(&e.path(), &to.join(e.file_name()));
        } else if kind.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// The open pack as a lot where every walk arrives at once, compiled once per test binary.
///
/// Every entry walks the Sim over first (`approach` and `approach_near` in
/// `common/helpers.antics`), and the fixture's bare world has no animator to walk anyone, so
/// on the pack itself each entry gives up where it stands. This compiles a copy (under the
/// target's scratch directory, named for this process) whose two walk helpers return `true`:
/// every entry then runs its real trees, guards, locks and chains, with only the walk left out.
pub(super) fn arrived_pack() -> &'static CompiledPack {
    static PACK: OnceLock<CompiledPack> = OnceLock::new();
    PACK.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("open-pack-arrived-{}", std::process::id()));
        copy_pack(&open_pack_dir(), &dir);
        let helpers = dir.join("common/helpers.antics");
        let src = std::fs::read_to_string(&helpers).unwrap();
        let walks = [
            "GoToRelative::in_front().facing(RelFacing::FaceTarget).run()",
            "GoToRelative::anywhere_near().facing(RelFacing::FaceTarget).run()",
        ];
        let mut arrived = src.clone();
        for walk in walks {
            assert_eq!(arrived.matches(walk).count(), 1, "the helpers' walk {walk}");
            arrived = arrived.replace(walk, "true");
        }
        std::fs::write(&helpers, arrived).unwrap();
        compile_pack_dir(&dir).unwrap()
    })
}

/// Sets `sim`'s `motive` to `value`.
fn set_motive(world: &mut World, sim: u16, motive: usize, value: f32) {
    world
        .objects
        .get_mut(&sim)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .motives[motive] = value;
}

/// `sim`'s `motive`.
fn motive(world: &World, sim: u16, motive: usize) -> f32 {
    world.objects[&sim].person.as_ref().unwrap().motives[motive]
}

/// The table indices of the entries `target` offers `sim`, in order (the fixture loads no
/// entry labels).
pub(super) fn menu(vm: &mut Interpreter<'_>, world: &mut World, sim: u16, target: u16) -> Vec<u32> {
    PackVmFixture::pie_menu_names(vm, world, sim, target)
        .into_iter()
        .map(|(index, _)| index)
        .collect()
}

/// Clears `sim`'s finished action as the end of a tick does.
fn clear_action(world: &mut World, sim: u16) {
    if let Some(person) = world.objects.get_mut(&sim).unwrap().person.as_mut() {
        person.active.uid = 0;
        person.active.flags = 0;
        person.data[33] = 0;
        person.object_uses.clear();
    }
}

/// On the pack itself (no walk arrives in the fixture's bare world), an entry gives up where
/// the Sim stands: it ends at once, with nothing used, played or changed.
#[test]
fn an_entry_whose_walk_fails_gives_up_cleanly() {
    let pack = compiled_open_pack();
    let mut fx = PackVmFixture::from_pack(pack, 500);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);
    let bench = vm.create(&mut fx.world, BENCH_GUID).unwrap();
    let sim = fx.sim_id;
    let before = fx.world.objects[&sim].person.as_ref().unwrap().motives;
    let yields =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, bench, 0, 8, |_, _| {});
    assert_eq!(yields, 0, "nothing to wait on");
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().motives,
        before
    );
    assert_eq!(
        fx.world.objects[&bench].attributes[0], 0,
        "the bench is free"
    );
    assert!(played_sounds(&sounds).is_empty());
}

#[test]
fn vm_migrated_starter_objects_run_via_pie_menu_and_sim_queue() {
    let pack = arrived_pack();
    let mut fx = PackVmFixture::from_pack(pack, 500);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let bench = vm.create(&mut fx.world, BENCH_GUID).unwrap();
    let cot = vm.create(&mut fx.world, COT_GUID).unwrap();
    let basin = vm.create(&mut fx.world, BASIN_GUID).unwrap();
    let sim = fx.sim_id;
    let w = &mut fx.world;

    // Bench: a tired-legged Sim (Comfort -20, Fun 0) is offered a rest and a daydream.
    // 0 "Sit and Rest", 1 "Daydream".
    assert_eq!(menu(&mut vm, w, sim, bench), [0, 1]);
    // Sit and Rest: 4 Comfort every 4 ticks for at most 24 stretches (-20 -> 76), holding the
    // bench while seated.
    let mut held = false;
    let yields = PackVmFixture::run_pie_interaction(&mut vm, w, sim, bench, 0, 128, |w, y| {
        if y == 1 {
            held = w.objects[&bench].attributes[0] == 1;
        }
    });
    assert!(held, "a seated Sim holds the bench");
    assert_eq!(yields, 96);
    assert_eq!(motive(w, sim, MOTIVE_COMFORT), 76.0);
    assert_eq!(w.objects[&bench].attributes[0], 0, "and frees it on rising");
    // Daydream: 3 Fun and 2 Comfort every 5 ticks for 20 stretches.
    set_motive(w, sim, MOTIVE_COMFORT, 0.0);
    let yields = PackVmFixture::run_pie_interaction(&mut vm, w, sim, bench, 1, 128, |_, _| {});
    assert_eq!(yields, 100);
    assert_eq!(motive(w, sim, MOTIVE_FUN), 60.0);
    assert_eq!(motive(w, sim, MOTIVE_COMFORT), 40.0);

    // Cot: a nap from Energy 60 gains 3 every 5 ticks and wakes at 90 (10 stretches), and
    // leaves the blanket heaped (a room impact of -2).
    // 0 "Take a Nap"; "Fold Blanket" waits for a heaped blanket.
    assert_eq!(menu(&mut vm, w, sim, cot), [0]);
    set_motive(w, sim, MOTIVE_ENERGY, 60.0);
    set_motive(w, sim, MOTIVE_COMFORT, 0.0);
    let yields = PackVmFixture::run_pie_interaction(&mut vm, w, sim, cot, 0, 64, |_, _| {});
    assert_eq!(yields, 50);
    assert_eq!(motive(w, sim, MOTIVE_ENERGY), 90.0);
    assert_eq!(motive(w, sim, MOTIVE_COMFORT), 10.0);
    assert_eq!(
        &w.objects[&cot].attributes[..3],
        &[0, 1, 1],
        "free, rumpled, one nap"
    );
    assert_eq!(w.objects[&cot].data[7], -2);

    // A nap the player cancels wakes the Sim once the stretch under way runs out, with nothing
    // gained from the cut-short stretch; the blanket is heaped all the same, and a nap with no
    // stretch slept does not count.
    set_motive(w, sim, MOTIVE_ENERGY, -40.0);
    let cot_entries = vm.pie_menu(w, sim, cot).unwrap();
    let cot_uid = vm
        .pick(w, sim, cot_entries[0].action.clone())
        .unwrap()
        .unwrap();
    let mut cot_cancelled = false;
    let mut cot_cancel_yields = 0usize;
    for _ in 0..32 {
        w.objects.get_mut(&sim).unwrap().data[25] = 1;
        let status = vm.turn(w, sim, 4_000).unwrap();
        if w.objects[&sim].stack.len() > 1 && matches!(status, Status::Yielded) {
            cot_cancel_yields += 1;
            if cot_cancel_yields == 1 {
                assert_eq!(w.objects[&cot].attributes[0], 1, "the cot is held");
                assert!(vm.cancel(w, sim, cot_uid).unwrap());
                cot_cancelled = true;
            }
        } else if cot_cancelled && w.objects[&sim].stack.len() == 1 {
            break;
        }
    }
    assert!(cot_cancelled);
    assert_eq!(cot_cancel_yields, 5, "the stretch under way runs out");
    assert_eq!(motive(w, sim, MOTIVE_ENERGY), -40.0);
    assert_eq!(&w.objects[&cot].attributes[..3], &[0, 1, 1]);
    clear_action(w, sim);

    // Fold Blanket: four stretches of three ticks put the room right again.
    assert_eq!(menu(&mut vm, w, sim, cot), [0, 1], "1 \"Fold Blanket\"");
    let yields = PackVmFixture::run_pie_interaction(&mut vm, w, sim, cot, 1, 32, |_, _| {});
    assert_eq!(yields, 12);
    assert_eq!(w.objects[&cot].attributes[1], 0, "folded");
    assert_eq!(w.objects[&cot].data[7], 0);

    // Basin: a hand wash scrubs 8 Hygiene every 3 ticks for three stretches (-30 -> -6), and
    // each one splashes the basin (room impact -2 a wash); the second splash makes it messy
    // enough to offer Wash Dishes, which leaves it tidy (+3).
    // 0 "Wash Hands"; "Wash Dishes" waits for a messy basin.
    assert_eq!(menu(&mut vm, w, sim, basin), [0]);
    let yields = PackVmFixture::run_pie_interaction(&mut vm, w, sim, basin, 0, 32, |_, _| {});
    assert_eq!(yields, 9);
    assert_eq!(motive(w, sim, MOTIVE_HYGIENE), -6.0);
    assert_eq!(w.objects[&basin].attributes[0], 1);
    assert_eq!(w.objects[&basin].data[7], -2);
    PackVmFixture::run_pie_interaction(&mut vm, w, sim, basin, 0, 32, |_, _| {});
    assert_eq!(w.objects[&basin].data[7], -4);
    assert_eq!(menu(&mut vm, w, sim, basin), [0, 1], "1 \"Wash Dishes\"");
    let yields = PackVmFixture::run_pie_interaction(&mut vm, w, sim, basin, 1, 32, |_, _| {});
    assert_eq!(yields, 20);
    assert_eq!(w.objects[&basin].data[7], 3);
    // A Sim already clean is not offered a wash.
    set_motive(w, sim, MOTIVE_HYGIENE, 95.0);
    assert!(menu(&mut vm, w, sim, basin).is_empty());

    assert_eq!(
        played_sounds(&sounds),
        vec![
            "open_bench_creak",
            "open_bench_creak",
            "open_cot_settle",
            "open_cot_settle",
            "open_cot_fold",
            "open_basin_flush",
            "open_basin_flush",
            "open_basin_flush",
        ]
    );
}

#[test]
fn vm_pattern_a_multi_tile_double_bed_pie_menu_occupancy_and_native_vm_cancel() {
    let pack = arrived_pack();
    let mut fx = PackVmFixture::from_pack(pack, 500);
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

    // Clicking the SLAVE tile redirects pie_menu to the LEAD tile and offers both sides (Make
    // Bed waits for rumpled covers).
    let slave_menu = vm.pie_menu(&mut fx.world, sim, slave).unwrap();
    assert_eq!(slave_menu.len(), 2);
    assert_eq!(slave_menu[0].action.target as u16, lead);
    assert_eq!(slave_menu[1].action.target as u16, lead);

    // 1. A full sleep on the Left Side (table_index 0) picked from the slave tile: 4 Energy and
    // 2 Comfort every 6 ticks until Energy reaches 98 (50 -> 98 is 12 stretches), the side
    // flag synced to BOTH tiles mid-sleep and cleared on waking.
    set_motive(&mut fx.world, sim, MOTIVE_ENERGY, 50.0);
    let mut saw_synced_occupancy = false;
    let yields = PackVmFixture::run_pie_interaction(
        &mut vm,
        &mut fx.world,
        sim,
        slave,
        0,
        96,
        |world, y| {
            if y == 1 {
                assert_eq!(world.objects[&lead].attributes[0], 1);
                assert_eq!(world.objects[&slave].attributes[0], 1);
                saw_synced_occupancy = true;
            }
        },
    );
    assert!(saw_synced_occupancy);
    assert_eq!(yields, 72, "12 stretches * sleep(6)");
    assert_eq!(motive(&fx.world, sim, MOTIVE_ENERGY), 98.0);
    assert_eq!(motive(&fx.world, sim, MOTIVE_COMFORT), 4.0);
    assert_eq!(fx.world.objects[&lead].attributes[0], 0);
    assert_eq!(fx.world.objects[&slave].attributes[0], 0);
    assert_eq!(fx.world.objects[&lead].attributes[2], 12, "stretches slept");
    // The covers are left rumpled: their state and room impact live on the lead tile alone,
    // so the room counts them once.
    assert_eq!(fx.world.objects[&lead].attributes[3], 1);
    assert_eq!(fx.world.objects[&lead].data[7], -3);
    assert_eq!(fx.world.objects[&slave].data[7], 0);

    // A rested Sim (Energy 85 and up) is not offered either side; Make Bed (2) is offered on the
    // rumpled covers.
    assert_eq!(menu(&mut vm, &mut fx.world, sim, slave), [2]);

    // 2. Native player cancellation via `vm.cancel(&mut world, sim, active_uid)` on Right Side!
    set_motive(&mut fx.world, sim, MOTIVE_ENERGY, 0.0);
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
        yields2, 6,
        "finishes the sleep(6) under way, then wakes on priority == 0"
    );
    assert_eq!(
        motive(&fx.world, sim, MOTIVE_ENERGY),
        0.0,
        "the cut-short stretch gains nothing"
    );
    assert_eq!(fx.world.objects[&lead].attributes[0], 0);
    assert_eq!(fx.world.objects[&slave].attributes[0], 0);
    clear_action(&mut fx.world, sim);

    // 3. Make Bed from the slave tile: six stretches of three ticks straighten the covers.
    let yields3 =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, slave, 2, 32, |_, _| {});
    assert_eq!(yields3, 18);
    assert_eq!(fx.world.objects[&lead].attributes[3], 0, "made");
    assert_eq!(fx.world.objects[&lead].data[7], 0);
    assert_eq!(menu(&mut vm, &mut fx.world, sim, slave), [0, 1]);

    assert_eq!(
        played_sounds(&sounds),
        vec![
            "open_double_bed_settle",
            "open_double_bed_wake",
            "open_double_bed_settle",
            "open_double_bed_wake",
            "open_double_bed_tidy",
        ]
    );
}

/// Runs `sim`'s entry `index` on `target` to the end; returns its yields.
pub(super) fn run_entry(
    vm: &mut Interpreter<'_>,
    world: &mut World,
    sim: u16,
    target: u16,
    index: u32,
) -> usize {
    PackVmFixture::run_pie_interaction(vm, world, sim, target, index, 256, |_, _| {})
}

/// The open pack's meal plate's attributes: its nutrition, whether it is full, and the bites
/// taken off it.
const PLATE_NUTRITION: usize = 0;
const PLATE_FULL: usize = 1;
const PLATE_BITES: usize = 3;

#[test]
fn vm_pattern_b_multi_object_cooking_chain_on_lot_and_skill_scaling() {
    let pack = arrived_pack();
    let mut fx = PackVmFixture::from_pack(pack, 100);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let fridge = vm.create(&mut fx.world, FRIDGE_GUID).unwrap();
    let counter = vm.create(&mut fx.world, COUNTER_GUID).unwrap();
    let stove = vm.create(&mut fx.world, STOVE_GUID).unwrap();
    // The fridge, counter and stove in a row on real on-lot tiles inside room 1, the counter
    // facing North (0) so the tile ahead of it, (5, 5), is free for a plate.
    PackVmFixture::place_on_tile(&mut fx.world, fridge, 4, 6, 0);
    PackVmFixture::place_on_tile(&mut fx.world, counter, 5, 6, 0);
    PackVmFixture::place_on_tile(&mut fx.world, stove, 6, 6, 0);
    let sim = fx.sim_id;
    let w = &mut fx.world;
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

    // 0 "Cook Meal" needs $15; 1 "Have Snack" (from the pantry shelf) is free.
    w.budget.funds = 10;
    assert_eq!(menu(&mut vm, w, sim, fridge), [1]);
    w.budget.funds = 100;
    assert_eq!(menu(&mut vm, w, sim, fridge), [0, 1]);

    // A snack: 8 Hunger a nibble every three ticks, never past 70 (50 -> 58 -> 66 -> 70).
    set_motive(w, sim, MOTIVE_HUNGER, 50.0);
    assert_eq!(run_entry(&mut vm, w, sim, fridge, 1), 9);
    assert_eq!(motive(w, sim, MOTIVE_HUNGER), 70.0);
    assert_eq!(w.objects[&fridge].attributes[3], 1, "one snack eaten");
    assert_eq!(w.budget.funds, 100, "snacks are free");
    assert_eq!(menu(&mut vm, w, sim, fridge), [0], "no snack at 70");

    // Meal 1, a novice cook (Cooking 0): $15 and a portion, three stretches of chopping at the
    // counter (+10 nutrition), six of simmering at the stove (0/20 + 30 + 10 = 40), and one
    // plating the meal on the counter top: 12 + 24 + 3 yields.
    set_motive(w, sim, MOTIVE_HUNGER, -50.0);
    set_cooking(w, 0);
    assert_eq!(run_entry(&mut vm, w, sim, fridge, 0), 39);
    assert_eq!(w.budget.funds, 85);
    assert_eq!(
        &w.objects[&fridge].attributes[..2],
        &[4, 1],
        "stock, meals cooked"
    );
    assert_eq!(
        &w.objects[&counter].attributes[..4],
        &[1, 0, 1, 1],
        "prepped, free, crumbs, served"
    );
    assert_eq!(
        &w.objects[&stove].attributes[..4],
        &[1, 0, 1, 0],
        "cooked, free, grime, scorched"
    );
    assert_eq!(cooking(w), 20);
    let plate1 = w.objects[&fridge].attributes[2] as u16;
    assert_eq!(w.objects[&plate1].guid, PLATE_GUID);
    assert!(
        w.objects[&counter]
            .slots
            .iter()
            .any(|s| s.object as u16 == plate1),
        "the meal is plated on the counter top"
    );
    assert_eq!(w.objects[&plate1].attributes[PLATE_NUTRITION], 40);

    // Eating it: five bites of four ticks, a fifth of the meal each (-50 -> -10), leaving a
    // dirty plate (room impact -4) that only then offers Clean Up (1).
    let eat_and_clear = |vm: &mut Interpreter<'_>, w: &mut World, plate: u16| {
        assert_eq!(menu(vm, w, sim, plate), [0], "0 \"Eat Meal\"");
        assert_eq!(run_entry(vm, w, sim, plate, 0), 20);
        assert_eq!(w.objects[&plate].attributes[PLATE_FULL], 0);
        assert_eq!(w.objects[&plate].attributes[PLATE_BITES], 5);
        assert_eq!(w.objects[&plate].data[7], -4, "a dirty plate");
        assert!(!w.removals.contains(&plate), "the empty plate stays out");
        assert_eq!(menu(vm, w, sim, plate), [1], "1 \"Clean Up\"");
        assert_eq!(run_entry(vm, w, sim, plate, 1), 8);
        assert!(w.removals.contains(&plate), "Clean Up puts the plate away");
    };
    eat_and_clear(&mut vm, w, plate1);
    assert_eq!(motive(w, sim, MOTIVE_HUNGER), -10.0);

    // Meal 2, a skilled cook (Cooking 600): two stretches of simmering saved (12 + 16 + 3) and
    // 600/20 + 30 + 10 = 70 nutrition, on the counter top again.
    set_cooking(w, 600);
    assert_eq!(run_entry(&mut vm, w, sim, fridge, 0), 31);
    let plate2 = w.objects[&fridge].attributes[2] as u16;
    assert_ne!(plate2, plate1);
    assert!(
        w.objects[&counter]
            .slots
            .iter()
            .any(|s| s.object as u16 == plate2)
    );
    assert_eq!(w.objects[&plate2].attributes[PLATE_NUTRITION], 70);
    eat_and_clear(&mut vm, w, plate2);
    assert_eq!(motive(w, sim, MOTIVE_HUNGER), 60.0);

    // Meal 3: a near-master cook (990) simmers for the fewest stretches (3), gains only the 10
    // points left to 1000, and the plate carries 990/20 + 30 + 10 = 89.
    set_cooking(w, 990);
    set_motive(w, sim, MOTIVE_HUNGER, 0.0);
    assert_eq!(run_entry(&mut vm, w, sim, fridge, 0), 27);
    assert_eq!(cooking(w), 1000, "Cooking stops at 1000");
    let plate3 = w.objects[&fridge].attributes[2] as u16;
    assert_eq!(w.objects[&plate3].attributes[PLATE_NUTRITION], 89);
    eat_and_clear(&mut vm, w, plate3);

    // Meal 4: a skill past the cap (1200) is left alone (no overflow) and the nutrition stops at
    // the stove's 95.
    set_cooking(w, 1200);
    set_motive(w, sim, MOTIVE_HUNGER, 0.0);
    run_entry(&mut vm, w, sim, fridge, 0);
    assert_eq!(cooking(w), 1200, "a skill past the cap is not raised");
    let plate4 = w.objects[&fridge].attributes[2] as u16;
    assert_eq!(w.objects[&plate4].attributes[PLATE_NUTRITION], 95);
    eat_and_clear(&mut vm, w, plate4);
    assert_eq!(&w.objects[&stove].attributes[..4], &[4, 0, 4, 0]);

    // A novice scorches every fourth meal on the stove: the stove's eighth meal comes out at
    // half the nutrition (40 / 2), with a puff of smoke and three more points of grime, which
    // makes the stove greasy (room impact -8). The plate is left full on the counter top.
    w.objects.get_mut(&stove).unwrap().attributes[0] = 7;
    set_cooking(w, 0);
    set_motive(w, sim, MOTIVE_HUNGER, 0.0);
    run_entry(&mut vm, w, sim, fridge, 0);
    let scorched = w.objects[&fridge].attributes[2] as u16;
    assert_eq!(w.objects[&scorched].attributes[PLATE_NUTRITION], 20);
    assert_eq!(&w.objects[&stove].attributes[..4], &[8, 0, 8, 1]);
    assert_eq!(w.objects[&stove].data[7], -8);
    assert!(
        w.objects[&counter]
            .slots
            .iter()
            .any(|s| s.object as u16 == scorched)
    );

    // A cook cancelled while the pan is on (the action's priority drops to 0 once the chopping
    // is done) serves no plate: the fridge gives back the money and the portion, the stove
    // counts no meal, and the cook learns nothing. The chopping still dropped its crumbs.
    assert_eq!(
        w.objects[&fridge].attributes[0], 0,
        "five meals emptied the fridge"
    );
    assert_eq!(
        menu(&mut vm, w, sim, fridge),
        [1],
        "an empty fridge offers no meal"
    );
    w.objects.get_mut(&fridge).unwrap().attributes[0] = 5;
    // Nobody cooks another meal while the scorched one waits uneaten; once it is eaten (here,
    // marked empty), the dirty plate still takes the counter top.
    assert_eq!(
        menu(&mut vm, w, sim, fridge),
        [1],
        "no meal while a served one waits"
    );
    w.objects.get_mut(&scorched).unwrap().attributes[PLATE_FULL] = 0;
    assert_eq!(menu(&mut vm, w, sim, fridge), [0, 1]);
    let funds = w.budget.funds;
    let stock = w.objects[&fridge].attributes[0];
    let crumbs = w.objects[&counter].attributes[2];
    let skill = cooking(w);
    let cancel_yields =
        PackVmFixture::run_pie_interaction(&mut vm, w, sim, fridge, 0, 64, |w, y| {
            if y > 12 {
                w.objects
                    .get_mut(&sim)
                    .unwrap()
                    .person
                    .as_mut()
                    .unwrap()
                    .data[33] = 0;
            }
        });
    assert_eq!(
        cancel_yields, 16,
        "the chopping and one stretch of simmering"
    );
    assert_eq!(w.budget.funds, funds);
    assert_eq!(w.objects[&fridge].attributes[0], stock);
    assert_eq!(
        &w.objects[&stove].attributes[..2],
        &[8, 0],
        "no meal, and the stove is free"
    );
    assert_eq!(w.objects[&counter].attributes[2], crumbs + 1);
    assert_eq!(cooking(w), skill, "a cancelled cook teaches nothing");
    clear_action(w, sim);

    // With the counter top taken (the scorched plate, now dirty), the meal goes down on a free
    // floor tile beside the cook (who stands on tile (2, 2) facing North here, the walks being
    // skipped): with those taken too (benches to the right, behind and to the left), it has
    // nowhere to go, and the money and the portion come back.
    for (tx, ty) in [(3, 2), (2, 3), (1, 2)] {
        let blocker = vm.create(w, BENCH_GUID).unwrap();
        PackVmFixture::place_on_tile(w, blocker, tx, ty, 0);
    }
    let funds = w.budget.funds;
    let stock = w.objects[&fridge].attributes[0];
    run_entry(&mut vm, w, sim, fridge, 0);
    assert_eq!(
        w.budget.funds, funds,
        "a meal with nowhere to go is refunded"
    );
    assert_eq!(
        w.objects[&fridge].attributes[0], stock,
        "and its portion goes back"
    );
    assert_eq!(
        w.objects[&fridge].attributes[2] as u16, scorched,
        "no new plate"
    );

    // Seven preps left seven crumbs: the counter is messy (room impact -5) and offers Wipe
    // Counter (0), which clears two crumbs every four ticks (7 -> 5 -> 3 -> 1 -> 0).
    assert_eq!(w.objects[&counter].attributes[2], 7);
    assert_eq!(w.objects[&counter].data[7], -5);
    assert_eq!(menu(&mut vm, w, sim, counter), [0]);
    assert_eq!(run_entry(&mut vm, w, sim, counter, 0), 16);
    assert_eq!(w.objects[&counter].attributes[2], 0);
    assert_eq!(w.objects[&counter].data[7], 0);
    assert!(menu(&mut vm, w, sim, counter).is_empty());

    // Nine points of grime: Scrub Stove (0) takes two off every five ticks, and a stove scrubbed
    // clean trains a little Mechanical.
    assert_eq!(w.objects[&stove].attributes[2], 9);
    assert_eq!(menu(&mut vm, w, sim, stove), [0]);
    assert_eq!(run_entry(&mut vm, w, sim, stove, 0), 25);
    assert_eq!(w.objects[&stove].attributes[2], 0);
    assert_eq!(w.objects[&stove].data[7], 0);
    assert_eq!(
        w.objects[&sim].person.as_ref().unwrap().data[SKILL_MECHANICAL],
        3
    );

    let played = played_sounds(&sounds);
    for sound in [
        "open_fridge_door",
        "open_counter_chop",
        "open_stove_sizzle",
        "open_counter_plate",
        "open_plate_eat",
        "open_plate_dispose",
        "open_stove_smoke",
        "open_counter_wipe",
        "open_stove_scrub",
    ] {
        assert!(played.iter().any(|p| p == sound), "{sound} in {played:?}");
    }
}

#[test]
fn vm_pattern_c_wall_phone_dialog_branching_and_fwav_events() {
    let pack = arrived_pack();
    let mut fx = PackVmFixture::from_pack(pack, 200);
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
    let pack = arrived_pack();
    let mut fx = PackVmFixture::from_pack(pack, 500);
    let sounds = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, Stream::Lot);
    vm.sounds = Some(&sounds);

    let shower = vm.create(&mut fx.world, SHOWER_GUID).unwrap();
    let sim = fx.sim_id;

    // Initially working: pie_menu offers ONLY Take Shower (0), NOT Repair Shower (1)!
    assert_eq!(menu(&mut vm, &mut fx.world, sim, shower), [0]);

    // Six showers: the privacy lock is held mid-shower, Hygiene fills 12 points every three
    // ticks (0 -> full in nine stretches), and the sixth use wears the stall out: it breaks and
    // leaks (room impact -10).
    let mut saw_privacy_lock = false;
    for use_idx in 1..=6 {
        set_motive(&mut fx.world, sim, MOTIVE_HYGIENE, 0.0);
        let yields = PackVmFixture::run_pie_interaction(
            &mut vm,
            &mut fx.world,
            sim,
            shower,
            0,
            64,
            |world, y| {
                if y == 1 {
                    assert_eq!(world.objects[&shower].attributes[0], 1);
                    saw_privacy_lock = true;
                }
            },
        );
        assert_eq!(yields, 27, "nine stretches of sleep(3)");
        assert_eq!(fx.world.objects[&shower].attributes[0], 0);
        assert_eq!(fx.world.objects[&shower].attributes[1], use_idx);
        assert_eq!(motive(&fx.world, sim, MOTIVE_HYGIENE), 100.0);
        let broken = i16::from(use_idx == 6);
        assert_eq!(fx.world.objects[&shower].attributes[2], broken);
    }
    assert!(saw_privacy_lock);
    assert_eq!(fx.world.objects[&shower].data[7], -10, "the leak");
    set_motive(&mut fx.world, sim, MOTIVE_HYGIENE, -20.0);

    // Broken state pie_menu: Take Shower (0) is blocked, ONLY Repair Shower (1) is offered!
    assert_eq!(menu(&mut vm, &mut fx.world, sim, shower), [1]);

    // Native mid-repair cancel via `vm.cancel(&mut world, sim, uid)`: the stretch under way runs
    // out and the stall stays broken.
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
            clear_action(&mut fx.world, sim);
            break;
        }
    }
    assert!(cancelled);
    assert_eq!(r_yields, 3);
    assert_eq!(fx.world.objects[&shower].attributes[2], 1);
    assert_eq!(fx.world.objects[&shower].attributes[0], 0);
    assert_eq!(fx.world.objects[&shower].data[7], -10, "still leaking");
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().data[SKILL_MECHANICAL],
        0
    );

    // Full repair with low Mechanical skill (0 -> step 20 -> 5 cycles of three ticks).
    let yields =
        PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, shower, 1, 32, |_, _| {});
    assert_eq!(yields, 15);
    let low_skill_cycles = fx.world.objects[&shower].attributes[4];
    assert_eq!(low_skill_cycles, 5);
    assert_eq!(fx.world.objects[&shower].attributes[2], 0);
    assert_eq!(fx.world.objects[&shower].attributes[1], 0);
    assert_eq!(fx.world.objects[&shower].data[7], 0, "the leak is stopped");
    assert_eq!(
        fx.world.objects[&sim].person.as_ref().unwrap().data[SKILL_MECHANICAL],
        15
    );

    // Guards flip back: pie_menu offers ONLY Take Shower (0)!
    assert_eq!(menu(&mut vm, &mut fx.world, sim, shower), [0]);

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
    PackVmFixture::run_pie_interaction(&mut vm, &mut fx.world, sim, shower, 0, 64, |_, _| {});
    assert_eq!(motive(&fx.world, sim, MOTIVE_HYGIENE), 100.0);

    let played = played_sounds(&sounds);
    assert!(played.contains(&"open_shower_spray".to_owned()));
    assert!(played.contains(&"open_shower_wrench".to_owned()));
    assert!(played.contains(&"open_shower_fixed".to_owned()));
}
