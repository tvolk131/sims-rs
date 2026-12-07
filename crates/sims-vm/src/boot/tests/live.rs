//! Cheats, signs, visible people and the event owner icon.

use super::*;

#[test]
fn synthetic_cheats_add_funds_set_hour_and_move_objects_flag() {
    let mut world = World::empty();
    world.globals[13] = 1000;
    world.globals[14] = 0;
    world.budget.funds = 1000;
    world.globals[0] = 8;
    world.globals[4] = 0;
    world.globals[5] = 42;
    world.globals[6] = 17;
    world.rooms.pending = 0;
    let mut lot = lot(world, true, Frames::default());

    // move_objects defaults to false and toggles cleanly.
    assert!(!lot.move_objects());
    lot.set_move_objects(true);
    assert!(lot.move_objects());
    lot.set_move_objects(false);
    assert!(!lot.move_objects());

    // add_funds updates budget + globals 13/14 and clamps to the exact
    // lossless script-visible range [-327_689_999, 327_679_999].
    assert_eq!(lot.add_funds(500).unwrap(), 1500);
    assert_eq!(lot.world().budget.funds, 1500);
    assert_eq!(lot.world().globals[13], 1500);
    assert_eq!(lot.world().globals[14], 0);
    assert_eq!(lot.add_funds(-2000).unwrap(), -500);
    assert_eq!(lot.world().budget.funds, -500);
    assert_eq!(lot.add_funds(i32::MAX).unwrap(), 327_679_999);
    assert_eq!(
        i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
        327_679_999
    );
    assert_eq!(lot.add_funds(i32::MIN).unwrap(), -327_689_999);
    assert_eq!(lot.world().globals[14], -32768);
    assert_eq!(lot.world().globals[13], -9999);
    assert_eq!(
        i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
        -327_689_999
    );

    // Budget mode (global 32 == 1): World::set_funds is a no-op, preserving
    // both budget.funds and globals 13/14.
    lot.world.globals[32] = 1;
    lot.world.budget.funds = 250;
    let g13_before = lot.world().globals[13];
    let g14_before = lot.world().globals[14];
    assert_eq!(lot.add_funds(750).unwrap(), 250);
    assert_eq!(lot.world().budget.funds, 250);
    assert_eq!(lot.world().globals[13], g13_before);
    assert_eq!(lot.world().globals[14], g14_before);

    // set_hour rejects >= 24 and updates globals 0/4/5/6 + marks room lighting on period change.
    // Sims.exe 0x46d525 periods: 0..=5 => 2 (night), 6 => 3 (dawn),
    // 7..=17 => 0 (day), 18 => 1 (dusk), 19..=23 => 2 (night).
    assert!(matches!(lot.set_hour(24), Err(OrderError::Refused(_))));
    assert!(matches!(lot.set_hour(255), Err(OrderError::Refused(_))));
    lot.world.rooms.pending = 0;
    lot.set_hour(18).unwrap();
    assert_eq!(lot.world().globals[0], 18);
    assert_eq!(lot.world().globals[4], 1);
    assert_eq!(lot.world().globals[5], 0);
    assert_eq!(lot.world().globals[6], 0);
    assert_eq!(
        lot.world().rooms.pending,
        3,
        "period change must mark rooms for light recount"
    );
    lot.set_hour(22).unwrap();
    assert_eq!(lot.world().globals[4], 2);
    lot.set_hour(6).unwrap();
    assert_eq!(lot.world().globals[4], 3);
    lot.set_hour(12).unwrap();
    assert_eq!(lot.world().globals[4], 0);
    lot.set_hour(3).unwrap();
    assert_eq!(lot.world().globals[4], 2);

    // Halted lot refuses add_funds and set_hour.
    lot.halted = true;
    assert!(matches!(lot.add_funds(10), Err(OrderError::Halted)));
    assert!(matches!(lot.set_hour(10), Err(OrderError::Halted)));
}

/// The bypass the Buy and Build checks see is the local flag only while no
/// co-op session is attached; the getter still reports the flag itself.
#[test]
fn the_placement_bypass_is_masked_under_coop() {
    let mut lot = lot(World::empty(), true, Frames::default());
    lot.set_move_objects(true);
    assert!(lot.placement_bypass());
    lot.coop = Some(crate::coop::CoopVmContext::new(
        sims_net::SessionState::new("Host", None, sims_net::SessionConfig::default()),
    ));
    assert!(lot.move_objects());
    assert!(!lot.placement_bypass());
    lot.coop = None;
    lot.set_move_objects(false);
    assert!(!lot.placement_bypass());
}

/// The lot's Build planners and commits take the masked bypass: a locked
/// tile opens to them offline under `move_objects` and closes again while
/// a co-op session is attached.
#[test]
fn the_lot_build_tools_take_the_masked_bypass() {
    use crate::{BuildPrices, FloorDragMode, PoolMode, ToolPrices, WallDragMode, WallStyle};
    let mut world = crate::test_support::build_world(20, 5000);
    world.arrays.get_mut(&8).unwrap().data[7 * 64 + 7] |= crate::FLAG_LOCKED;
    let mut lot = lot(world, true, Frames::default());
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    let tools = ToolPrices::default();
    let plans = |lot: &Lot| {
        [
            lot.plan_floor_edit([7, 7], [7, 7], 1, 1, FloorDragMode::Lay, &prices, None)
                .valid,
            lot.plan_wall_drag(
                [[7, 7], [8, 7]],
                1,
                WallStyle::Standard,
                WallDragMode::Build,
                &prices,
            )
            .valid,
            lot.plan_pool_edit([7, 7], [7, 7], PoolMode::Dig, &tools)
                .valid,
        ]
    };
    assert_eq!(plans(&lot), [false; 3]);
    lot.set_move_objects(true);
    assert_eq!(plans(&lot), [true; 3]);
    let floor = lot.plan_floor_edit([7, 7], [7, 7], 1, 1, FloorDragMode::Lay, &prices, None);
    let attach = |lot: &mut Lot| {
        lot.coop = Some(crate::coop::CoopVmContext::new(
            sims_net::SessionState::new("Host", None, sims_net::SessionConfig::default()),
        ));
    };
    attach(&mut lot);
    assert_eq!(plans(&lot), [false; 3]);
    assert!(
        !lot.build_commit_floor(&floor).unwrap(),
        "an offline plan does not commit under co-op"
    );
    lot.coop = None;
    assert!(lot.build_commit_floor(&floor).unwrap());
}

/// A co-op lot replays no local history: `undo`, `redo`, `buy_undo` and
/// `buy_redo` refuse while a session is attached and leave the world and
/// every history stack as they were; detached again, the same entry undoes
/// and redoes as it does offline.
#[test]
fn history_replay_is_refused_while_coop_is_attached() {
    use crate::{BuildPrices, FloorDragMode};
    let mut lot = lot(
        crate::test_support::build_world(20, 5000),
        true,
        Frames::default(),
    );
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    let floor = lot.plan_floor_edit([7, 7], [7, 7], 1, 1, FloorDragMode::Lay, &prices, None);
    assert!(lot.build_commit_floor(&floor).unwrap());
    let stacks = |lot: &Lot| {
        (
            lot.build_undo.len(),
            lot.build_redo.len(),
            lot.undo_order.clone(),
            lot.redo_order.clone(),
            lot.buy_undo.len(),
            lot.buy_redo.len(),
        )
    };
    let attach = |lot: &mut Lot| {
        lot.coop = Some(crate::coop::CoopVmContext::new(
            sims_net::SessionState::new("Host", None, sims_net::SessionConfig::default()),
        ));
    };
    let refused = |lot: &mut Lot| {
        let before = (lot.world.hash(), stacks(lot));
        for result in [lot.undo(), lot.redo(), lot.buy_undo(), lot.buy_redo()] {
            assert!(
                matches!(result, Err(OrderError::Refused(_))),
                "history replay must be refused under co-op: {result:?}"
            );
        }
        assert_eq!((lot.world.hash(), stacks(lot)), before);
    };

    let committed = lot.world.hash();
    attach(&mut lot);
    assert!(lot.can_undo(), "the stack itself is kept");
    refused(&mut lot);
    lot.coop = None;
    assert!(lot.undo().unwrap(), "offline Undo replays the same entry");
    let undone = lot.world.hash();
    assert_ne!(undone, committed);

    attach(&mut lot);
    assert!(lot.can_redo());
    refused(&mut lot);
    lot.coop = None;
    assert!(lot.redo().unwrap(), "offline Redo replays the same entry");
    assert_eq!(lot.world.hash(), committed);
}

/// The live panel's write of a person's sign (`0x51cd44`) goes into
/// person data 70 only where it is 0, and only for a person.
#[test]
fn a_sign_is_saved_only_over_none() {
    use sims_formats::saved_objects::{Person, Slot};
    use sims_sim::Object;
    let interaction = crate::test_support::blank_interaction();
    let object = |id: u16, person: Option<Person>| Object {
        id,
        guid: 1,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: Vec::new(),
        temps: [0; 8].into(),
        data: vec![0; 72],
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: vec![Slot {
            unknown: 0,
            object: 0,
        }],
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: person.map(Box::new),
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    };
    let person = |sign: i16| {
        let mut data = vec![0; 256];
        data[70] = sign;
        Person {
            data,
            active: interaction.clone(),
            last: interaction.clone(),
            ..crate::test_support::blank_person()
        }
    };
    let mut world = World::empty();
    world.objects.insert(1, object(1, Some(person(0))));
    world.objects.insert(2, object(2, Some(person(4))));
    world.objects.insert(3, object(3, None));
    let mut lot = lot(world, true, Frames::parse("none").unwrap());
    let sign = |lot: &Lot, id: u16| lot.world.objects[&id].person.as_ref().unwrap().data[70];
    assert!(lot.save_sign(1, 9));
    assert_eq!(sign(&lot, 1), 9);
    assert!(!lot.save_sign(1, 3), "a sign once saved stays");
    assert_eq!(sign(&lot, 1), 9);
    assert!(!lot.save_sign(2, 7));
    assert_eq!(sign(&lot, 2), 4);
    assert!(!lot.save_sign(3, 7), "not a person");
    assert!(!lot.save_sign(4, 7), "no such object");
    assert_eq!(lot.world.objects[&3].data[..], [0; 72][..]);
}

/// The Relationships card balloon's write (`0x528c9c` -> `0x4ea662`) updates
/// data word 70 on the first live person of `guid` (`0x4e9608`), or else
/// falls back to the first neighbor record (`0x4ea192`), and only writes
/// when `data[70] == 0`.
#[test]
fn save_sign_for_guid_writes_on_lot_person_or_off_lot_neighbor_record_when_zero() {
    use sims_formats::saved_objects::{Person, Slot};
    use sims_sim::Object;
    use sims_sim::neighbors::Neighbor;

    let interaction = crate::test_support::blank_interaction();
    let make_person_obj = |id: u16, guid: u32, sign: i16| {
        let mut data = vec![0; 88];
        data[70] = sign;
        Object {
            id,
            guid,
            data: vec![0; 72],
            relationship_flag: -1,
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            person: Some(Box::new(Person {
                data,
                active: interaction.clone(),
                last: interaction.clone(),
                ..crate::test_support::blank_person()
            })),
            ..crate::test_support::blank_object()
        }
    };
    let make_neighbor = |id: i16, guid: u32, sign: i16| {
        let mut data = vec![0; 88];
        data[70] = sign;
        Neighbor {
            id,
            guid,
            revision: 1,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }
    };

    let mut world = World::empty();
    // GUID 100: on-lot person (`data[70] == 0`) + neighbor record (`data[70] == 0`)
    world.objects.insert(1, make_person_obj(1, 100, 0));
    world.people.push(1);
    // GUID 101: on-lot person (`data[70] == 5`) + neighbor record (`data[70] == 0`)
    world.objects.insert(2, make_person_obj(2, 101, 5));
    world.people.push(2);
    // GUID 200: off-lot neighbor (`data[70] == 0`)
    // GUID 201: off-lot neighbor (`data[70] == 8`)
    // GUID 202: off-lot neighbor (`data[70] == -2`, negative stays untouched)
    world.neighbors.slots = vec![
        Some(make_neighbor(1, 100, 0)),
        Some(make_neighbor(2, 101, 0)),
        Some(make_neighbor(3, 200, 0)),
        Some(make_neighbor(4, 201, 8)),
        Some(make_neighbor(5, 202, -2)),
    ];
    let mut lot = lot(world, true, Frames::parse("none").unwrap());

    // On-lot GUID 100: writes on-lot person only, leaves neighbor record 0 (`0x4ea662`).
    assert!(lot.save_sign_for_guid(100, 3));
    assert_eq!(lot.world.objects[&1].person.as_ref().unwrap().data[70], 3);
    assert_eq!(lot.world.neighbors.first_of(100).unwrap().data[70], 0);
    assert!(!lot.save_sign_for_guid(100, 7));

    // On-lot GUID 101 with nonzero on-lot sign: does NOT fall back to neighbor record.
    assert!(!lot.save_sign_for_guid(101, 9));
    assert_eq!(lot.world.objects[&2].person.as_ref().unwrap().data[70], 5);
    assert_eq!(lot.world.neighbors.first_of(101).unwrap().data[70], 0);

    // Off-lot GUID 200: falls back to neighbor record (`0x4ea693` -> `0x4ea192`).
    assert!(lot.save_sign_for_guid(200, 11));
    assert_eq!(lot.world.neighbors.first_of(200).unwrap().data[70], 11);
    assert!(!lot.save_sign_for_guid(200, 4));
    assert_eq!(lot.world.neighbors.first_of(200).unwrap().data[70], 11);

    // Off-lot nonzero (positive or negative) stays untouched.
    assert!(!lot.save_sign_for_guid(201, 2));
    assert_eq!(lot.world.neighbors.first_of(201).unwrap().data[70], 8);
    assert!(!lot.save_sign_for_guid(202, 2));
    assert_eq!(lot.world.neighbors.first_of(202).unwrap().data[70], -2);
    assert!(!lot.save_sign_for_guid(999, 2));
}

#[test]
fn refresh_visible_people_matches_house_view_visibility_and_zero_delta() {
    use sims_content::Clip;
    use sims_core::F32;
    use sims_formats::saved_objects::{Person, Slot};
    use sims_sim::Object;
    use sims_sim::animator::{Animator, Base, Layer};

    let make_person = |id: u16, tile: [i32; 3], upper_flag: i16| {
        let mut data = vec![0; 88];
        data[40] = upper_flag;
        let interaction = crate::test_support::blank_interaction();
        Object {
            id,
            guid: u32::from(id),
            position: [tile[0] * 16 + 8, tile[1] * 16 + 8, tile[2]],
            data: vec![0; 72],
            relationship_flag: -1,
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            person: Some(Box::new(Person {
                data,
                active: interaction.clone(),
                last: interaction,
                ..crate::test_support::blank_person()
            })),
            ..crate::test_support::blank_object()
        }
    };

    let mut world = World::empty();
    world.size = 64;
    // Tick 11 has finished (`ticks == 11`, animators left at tick 10 -> clock 500).
    world.ticks = 11;

    // 1: visible on level 1 inside (1..63, 1..63)
    // 2: off-lot border tile x=0 on level 1 (must be skipped)
    // 3: off-lot border tile y=63 on level 1 (must be skipped)
    // 4: upper floor z=2 with data[40]=0 (must be skipped at level 1)
    // 5: upper floor z=2 with data[40]=1 (must be refreshed at level 1)
    // 6: higher floor z=3 with data[40]=1 (must be skipped at level 1)
    let specs = [
        (1u16, [10, 10, 1], 0i16),
        (2u16, [0, 10, 1], 0i16),
        (3u16, [10, 63, 1], 0i16),
        (4u16, [10, 10, 2], 0i16),
        (5u16, [10, 10, 2], 1i16),
        (6u16, [10, 10, 3], 1i16),
    ];
    for (id, tile, upper) in specs {
        world.objects.insert(id, make_person(id, tile, upper));
        world.order.push(id);
        world.people.push(id);
        let mut fg = Layer::start("walk_loop", F32::from_f32(1000.0), 30, true, 0, false, 6);
        fg.mode = 1;
        fg.set_speed(F32::from_f32(1.4));
        fg.update(450).unwrap();
        fg.update(500).unwrap();
        assert!(!fg.interpolate());
        let mut anim = Animator::new(500);
        anim.base = Base::Empty;
        anim.skin_clock = 500;
        anim.foreground = Some(fg);
        world.animators.insert(id, anim);
    }

    let mut lot = lot(world, true, Frames::parse("none").unwrap());
    lot.program.animations.insert(
        "synthetic.bcf",
        Clip {
            name: "walk_loop".into(),
            skill: "walk_loop".into(),
            duration: 1000.0f32.to_bits(),
            distance: 0.0f32.to_bits(),
            moving: true,
            frames: 30,
            motions: 1,
            tracks: Vec::new(),
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    lot.program.animations.insert_samples("walk_loop");

    let before_phase_1 = lot.world.animators[&1].foreground.as_ref().unwrap().phase;
    let before_phase_2 = lot.world.animators[&2].foreground.as_ref().unwrap().phase;

    // First refresh at level 1 (`0x4b1bda` on Live Mode pause): advances +50 ms to clock 550.
    let first = lot.refresh_visible_people_at_level(1).unwrap();
    assert_eq!(first.refreshed, 2);
    assert!(first.sounds.is_empty());
    for refreshed_id in [1u16, 5] {
        let a = &lot.world.animators[&refreshed_id];
        let fg = a.foreground.as_ref().unwrap();
        assert_eq!(a.clock, 550, "person {refreshed_id} should refresh to 550");
        assert_eq!(fg.current, 550);
        assert_eq!(fg.previous, 500);
        assert!(fg.phase.to_f32() > before_phase_1.to_f32());
        assert!(!fg.interpolate());
    }
    for skipped_id in [2u16, 3, 4, 6] {
        let a = &lot.world.animators[&skipped_id];
        let fg = a.foreground.as_ref().unwrap();
        assert_eq!(a.clock, 500, "person {skipped_id} should stay at 500");
        assert_eq!(fg.current, 500);
        assert_eq!(fg.previous, 450);
        assert_eq!(fg.phase, before_phase_2);
    }

    // Second refresh at the same tick (e.g. rotating while paused, `0x4a7f9b`):
    // elapsed == 0 keeps phase unchanged and sets `previous == current` so
    // `Layer::interpolate()` becomes `true`.
    let phase_after_first = lot.world.animators[&1].foreground.as_ref().unwrap().phase;
    let second = lot.refresh_visible_people_at_level(1).unwrap();
    assert_eq!(second.refreshed, 2);
    assert!(second.sounds.is_empty());
    let fg1 = lot.world.animators[&1].foreground.as_ref().unwrap();
    assert_eq!(fg1.current, 550);
    assert_eq!(fg1.previous, 550);
    assert_eq!(fg1.phase, phase_after_first);
    assert!(fg1.interpolate());

    // `rotate_view_at_level` respects the active camera floor (`[house_view + 0x18]`):
    // rotating at level 1 leaves floor-2 person 4 (and floor-3 person 6) untouched at
    // clock 500, while rotating at level 2 refreshes both to clock 550 (leaving
    // off-lot border person 3 untouched).
    assert_eq!(lot.rotate_view_at_level(1, 1), Ok(true));
    assert_eq!(lot.view_rotation(), 1);
    assert_eq!(
        lot.world.animators[&4].clock, 500,
        "level-1 rotate_view_at_level must not refresh floor-2 person 4"
    );
    assert_eq!(lot.rotate_view_at_level(2, 2), Ok(true));
    assert_eq!(lot.view_rotation(), 2);
    assert_eq!(
        lot.world.animators[&4].clock, 550,
        "level-2 rotate_view_at_level must refresh floor-2 person 4"
    );
    assert_eq!(
        lot.world.animators[&6].clock, 550,
        "level-2 rotate_view_at_level must refresh z=3 data[40]=1 person 6"
    );
    assert_eq!(
        lot.world.animators[&3].clock, 500,
        "off-lot border person 3 must stay unrefreshed at level 2"
    );

    // `level == i8::MAX` must not overflow `level + 1`.
    let max_level = lot.refresh_visible_people_at_level(i8::MAX).unwrap();
    assert_eq!(max_level.refreshed, 4);
}

#[test]
fn refresh_visible_people_and_rotate_view_refresh_visible_animators() {
    use sims_formats::saved_objects::{Person, Slot};
    use sims_sim::Object;
    use sims_sim::animator::LOADED;

    let interaction = crate::test_support::blank_interaction();
    let make_person = |id: u16, pos: [i32; 3]| Object {
        id,
        guid: 0x2222,
        footprint: [0; 4],
        position: pos,
        unknown_short: 0,
        attributes: Vec::new(),
        temps: [0; 8].into(),
        data: vec![0; 72],
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: vec![
            Slot {
                unknown: 0,
                object: 0,
            },
            Slot {
                unknown: 0,
                object: 0,
            },
        ],
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: Some(Box::new(Person {
            data: vec![0; 256],
            active: interaction.clone(),
            last: interaction.clone(),
            ..crate::test_support::blank_person()
        })),
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: id == 1,
    };
    let mut world = World::empty();
    world.size = 8;
    world.ticks = 100;
    world.objects.insert(1, make_person(1, [40, 40, 1])); // visible on level 1
    world.objects.insert(2, make_person(2, [-16, -16, 1])); // off-lot
    // Upper-floor (z == 2, level == 1) visibility tests word 40 (0x4b1c64,
    // offset 0x5dc), NOT word 30.
    let mut upper_word30 = make_person(3, [40, 40, 2]);
    upper_word30.person.as_mut().unwrap().data[30] = 1;
    let mut upper_word40 = make_person(4, [40, 40, 2]);
    upper_word40.person.as_mut().unwrap().data[40] = 1;
    world.objects.insert(3, upper_word30);
    world.objects.insert(4, upper_word40);
    world.people = vec![1, 2, 3, 4];
    for id in 1..=4 {
        world.animators.insert(id, LOADED);
    }
    let mut lot = lot(world, true, Frames::parse("none").unwrap());

    // refresh_visible_people refreshes visible person 1 and upper-floor
    // word-40 person 4, while skipping off-lot 2 and word-30-only person 3.
    assert_eq!(lot.refresh_visible_people(), Ok(()));
    assert_eq!(lot.world.animators[&1].clock, LOADED.clock_at(100));
    assert_eq!(lot.world.animators[&2].clock, 0);
    assert_eq!(lot.world.animators[&3].clock, 0);
    assert_eq!(lot.world.animators[&4].clock, LOADED.clock_at(100));

    // rotate_view with unchanged rotation is a no-op; changing rotation refreshes.
    lot.world.ticks = 300;
    assert_eq!(lot.rotate_view(0), Ok(false));
    assert_eq!(lot.world.animators[&1].clock, LOADED.clock_at(100));
    assert_eq!(lot.world.animators[&4].clock, LOADED.clock_at(100));
    assert_eq!(lot.rotate_view(1), Ok(true));
    assert_eq!(lot.view_rotation(), 1);
    assert_eq!(lot.world.animators[&1].clock, LOADED.clock_at(300));
    assert_eq!(lot.world.animators[&2].clock, 0);
    assert_eq!(lot.world.animators[&3].clock, 0);
    assert_eq!(lot.world.animators[&4].clock, LOADED.clock_at(300));
}

#[test]
fn event_owner_icon_trigger_runs_show_situation_info_and_auto_save_is_transient() {
    use sims_content::{Catalog, Object as CatalogObject};
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::saved_objects::Frame;
    use sims_sim::Object;
    use std::sync::Arc;

    const OWNER_GUID: u32 = 0x00ab_cdef;
    const FILE: usize = 0;
    const MAIN_TREE: u16 = 4096;
    const SHOW_INFO_TREE: u16 = 4097;

    let make_behavior = |args: u8, instructions: Vec<Instruction>| Behavior {
        format: 0x8002,
        kind: 0,
        args,
        locals: 0,
        revision: 0,
        instructions,
    };
    let sleep_main = make_behavior(
        1,
        vec![Instruction {
            opcode: 0, // Sleep(param[0])
            on_true: 254,
            on_false: 255,
            operands: [0, 0, 0, 0, 0, 0, 0, 0],
        }],
    );
    // `show situation info`:
    //   0: My Attribute[0] := Literal 42  (opcode 2, Expression)
    //   1: Stack Object := My Object ID   (opcode 2, Expression)
    //   2: Notify Stack Object out of Idle (opcode 49)
    let show_info = make_behavior(
        0,
        vec![
            Instruction {
                opcode: 2,
                on_true: 1,
                on_false: 255,
                operands: [0, 0, 42, 0, 0, 5, 0, 7], // My Attr[0] = Literal 42
            },
            Instruction {
                opcode: 2,
                on_true: 2,
                on_false: 255,
                operands: [0, 0, 11, 0, 0, 5, 10, 3], // Stack Obj = My Data[11]
            },
            Instruction {
                opcode: 49,
                on_true: 254,
                on_false: 255,
                operands: [0; 8],
            },
        ],
    );

    let build_program = |trees: Vec<(u16, &str, Behavior)>| {
        let mut behaviors = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (id, label, behavior) in trees {
            behaviors.insert(id, behavior);
            names.insert(id, label.to_owned());
        }
        let mut libraries = BTreeMap::new();
        libraries.insert(
            FILE,
            crate::Library::from(crate::LibraryData {
                behaviors,
                names,
                ..crate::LibraryData::default()
            }),
        );
        Program {
            global: FILE,
            libraries,
            ..crate::test_support::empty_program()
        }
    };

    let catalog = Catalog {
        global: FILE,
        objects: vec![CatalogObject {
            guid: OWNER_GUID,
            resource: FILE,
            chunk: 4096,
            kind: 4,
            master: 0,
        }],
        by_guid: BTreeMap::from([(OWNER_GUID, 0)]),
        ..crate::test_support::empty_catalog()
    };
    let mut owner_obj = Object {
        id: 1,
        guid: OWNER_GUID,
        position: [40, 40, 1],
        data: vec![0; 64],
        attributes: vec![0; 4],
        temps: vec![0; 8].into(),
        stack: vec![Frame {
            tree: MAIN_TREE,
            node: 0,
            stack_object: 0,
            primitive_state: 0,
            code_owner_type: 1,
            parameters: vec![50].into(),
            locals: Vec::new().into(),
        }],
        relationship_flag: -1,
        registry_word: Some(0),
        ..crate::test_support::blank_object()
    };
    owner_obj.data[11] = 1; // My Object ID = 1
    owner_obj.set_countdown(50);

    let mut world = World::empty();
    world.size = 8;
    world.types.insert(1, OWNER_GUID);
    world.objects.insert(1, owner_obj);
    world.event_owner = 0;

    let mut lot_inst = lot(world, true, Frames::parse("none").unwrap());
    lot_inst.program = build_program(vec![
        (MAIN_TREE, "main", sleep_main.clone()),
        (SHOW_INFO_TREE, "Show Situation Info", show_info),
    ]);
    lot_inst.catalog = Arc::new(catalog);
    lot_inst.fast = crate::program::ProgramFast::build(&lot_inst.program, &lot_inst.catalog);

    // 1. No event owner -> silent no-op.
    let before_hash = lot_inst.world.hash();
    let no_owner = lot_inst.trigger_event_owner_icon().expect("no owner ok");
    assert!(!no_owner.ran);
    assert_eq!(lot_inst.world.hash(), before_hash);

    // 2. Event owner set -> runs "Show Situation Info" synchronously, sets
    //    attribute[0] = 42, wakes sleeping Main frame (param[0] & countdown = 0),
    //    and leaves the Main frame intact underneath.
    lot_inst.world.event_owner = 1;
    let triggered = lot_inst.trigger_event_owner_icon().expect("runs ok");
    assert!(triggered.ran);
    assert_eq!(lot_inst.world.objects[&1].attributes[0], 42);
    assert_eq!(lot_inst.world.objects[&1].stack.len(), 1);
    assert_eq!(lot_inst.world.objects[&1].stack[0].parameters[0], 0);
    assert_eq!(lot_inst.world.objects[&1].countdown(), Some(0));

    // 3. Yielding tree fails with native error 0x44f without mutating world
    //    or halting the lot.
    let yielding = make_behavior(
        1,
        vec![
            Instruction {
                opcode: 2, // Param[0] := Literal 5
                on_true: 1,
                on_false: 255,
                operands: [0, 0, 5, 0, 0, 5, 9, 7],
            },
            Instruction {
                opcode: 0, // Sleep(Param[0])
                on_true: 254,
                on_false: 255,
                operands: [0; 8],
            },
        ],
    );
    lot_inst
        .world
        .objects
        .get_mut(&1)
        .unwrap()
        .set_countdown(-1);
    lot_inst.program = build_program(vec![
        (MAIN_TREE, "main", sleep_main),
        (SHOW_INFO_TREE, "show situation info", yielding),
    ]);
    lot_inst.fast = crate::program::ProgramFast::build(&lot_inst.program, &lot_inst.catalog);
    let hash_before_fault = lot_inst.world.hash();
    let err = lot_inst
        .trigger_event_owner_icon()
        .expect_err("yielding sync tree must return 0x44f");
    match err {
        OrderError::Refused(fault) => match &*fault.trap {
            crate::TrapKind::Native { code, .. } => assert_eq!(*code, 0x44f),
            other => panic!("expected native 0x44f trap, got {other:?}"),
        },
        other => panic!("expected Refused, got {other:?}"),
    }
    assert_eq!(lot_inst.world.hash(), hash_before_fault);
    assert!(!lot_inst.halted);

    // 4. Owner without "show situation info" -> silent no-op.
    lot_inst.program = build_program(vec![]);
    lot_inst.fast = crate::program::ProgramFast::build(&lot_inst.program, &lot_inst.catalog);
    let missing = lot_inst
        .trigger_event_owner_icon()
        .expect("missing tree ok");
    assert!(!missing.ran);

    // 5. Simulator auto-save request flag (`cSimulator + 0xe0`): transient,
    //    does not alter World::hash(), cleared on take and on restore.
    let hash_before_autosave = lot_inst.world.hash();
    assert!(!lot_inst.auto_save_requested());
    lot_inst.request_auto_save();
    assert!(lot_inst.auto_save_requested());
    assert_eq!(lot_inst.world.hash(), hash_before_autosave);
    assert!(lot_inst.take_auto_save_requested());
    assert!(!lot_inst.auto_save_requested());
    assert!(!lot_inst.take_auto_save_requested());

    lot_inst.request_auto_save();
    let saved = lot_inst.save().expect("save");
    lot_inst.restore(saved).expect("restore");
    assert!(
        !lot_inst.auto_save_requested(),
        "restore must clear transient cSimulator+0xe0 auto-save flag (0x46cf41)"
    );
}
