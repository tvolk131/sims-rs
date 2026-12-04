//! Threads, lockouts, queued removals, the registry, selection and a
//! person's tick.

use super::*;

#[test]
fn a_thread_that_returns_fails_with_error_0x3e9() {
    let mut fx = lot(tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]));
    fx.thread(LAMP, 4096, &[0]);
    match update(&mut fx, &mut answers(&[])) {
        Err(TickError::Fault(fault)) => {
            assert_eq!(fault.object, LAMP);
            assert!(matches!(
                fault.trap.kind(),
                sims_vm::TrapKind::Native { code: 0x3e9, .. }
            ));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_lockout_word_counts_down_after_a_tick() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.lamp_mut().data[25] = 2;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.lamp().data[25], 1);
}

#[test]
fn queued_removals_go_after_a_full_pass_only() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    // An object off the lot that holds nothing, which the removal ported
    // so far can take, and that the scheduler does not run.
    let spare = fx.add_object(3);
    spare.data[2] = 0;
    spare.slots.truncate(1);
    spare.position = [-16, -16, 1];
    fx.world.removals = vec![3, 9];
    fx.world.globals[17] = 1;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.removals, vec![3, 9]);
    fx.world.globals[17] = 0;
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    // An ID that names no object is dropped.
    assert_eq!(tick.removed, vec![3]);
    // The interface hears of it (0x441009, 0x87).
    assert_eq!(tick.ui_effects, vec![UiEffectEvent::Removed { object: 3 }]);
    assert!(fx.world.removals.is_empty());
    assert!(!fx.world.objects.contains_key(&3));
}

#[test]
fn a_queued_tile_goes_with_its_whole_group() {
    use crate::group_factory::{MASTER, counting, create, group};
    let mut fx = lot(sleeper());
    crate::rooms::build(&mut fx);
    let file = group(&mut fx);
    counting(&mut fx, file, false);
    assert_eq!(create(&mut fx, MASTER), Ok(3));
    fx.world.removals = vec![4];
    // 0x4424c1: the immediate removal, which deletes the group from its
    // lead (0x440f37).
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(tick.removed, vec![4]);
    for id in [3, 4, 5] {
        assert!(!fx.world.objects.contains_key(&id), "tile {id}");
    }
    assert!(fx.world.next_parts.is_empty());
}

#[test]
fn a_queued_tile_of_a_dynamic_group_leaves_its_group_and_goes_alone() {
    use crate::group_factory::{MASTER, counting, create, dynamic, group};
    let made = |queued: u16| {
        let mut fx = lot(sleeper());
        crate::rooms::build(&mut fx);
        let file = group(&mut fx);
        counting(&mut fx, file, false);
        dynamic(&mut fx, file);
        assert_eq!(create(&mut fx, MASTER), Ok(3));
        fx.world.removals = vec![queued];
        fx
    };
    let lead = |fx: &Fixture, id: u16| fx.world.objects[&id].multipart.as_ref().unwrap().parent;
    // 0x442450 to 0x4424b0: the tile's type (tile 4's) has the dynamic
    // group function, so it leaves its group first (0x42346a, 0x4228d6),
    // and the deletion then takes it alone. The lead keeps tile 5.
    let mut fx = made(4);
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(tick.removed, vec![4]);
    assert!(!fx.world.objects.contains_key(&4));
    assert_eq!(fx.world.next_parts, BTreeMap::from([(3, 5)]).into());
    assert_eq!((lead(&fx, 3), lead(&fx, 5)), (0, 3));
    // The lead's type has no function 8: the deletion goes from the lead
    // and takes the whole group (0x440f37).
    let mut fx = made(3);
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(tick.removed, vec![3]);
    for id in [3, 4, 5] {
        assert!(!fx.world.objects.contains_key(&id), "tile {id}");
    }
}

#[test]
fn registry_byte_0x12_is_cleared_on_a_tick_count_that_is_a_multiple_of_40() {
    // 0x4424cb: after a full pass, once the update has counted its tick.
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.neighbors.relationships_changed = true;
    fx.world.ticks = 38;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.ticks, 39);
    assert!(fx.world.neighbors.relationships_changed);
    // A partial pass leaves it.
    fx.world.globals[17] = 1;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.ticks, 39);
    assert!(fx.world.neighbors.relationships_changed);
    fx.world.globals[17] = 0;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.ticks, 40);
    assert!(!fx.world.neighbors.relationships_changed);
}

#[test]
fn no_selected_sim_auto_selects_household_member_or_stays_none() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.sim_mut().selected = false;
    // With no family members registered, 0x445501 leaves nobody selected.
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(sims_vm::selected(&fx.world), None);

    // With the Sim's GUID in the lot's family, 0x445501 selects it cleanly.
    let sim_guid = fx.sim().guid;
    fx.world.globals[9] = 5;
    fx.world.families.push(sims_sim::neighbors::Family {
        id: 5,
        house: 5,
        members: vec![sim_guid],
        friends: 0,
        stale: false,
    });
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(sims_vm::selected(&fx.world), Some(SIM));
    assert_eq!(fx.world.globals[3], SIM as i16);
}

#[test]
fn a_person_decays_every_sixty_ticks_and_takes_the_room_score() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.ticks = 60;
    fx.world.rooms.outdoor_score = F32::from_f32(7.0);
    fx.world.rooms.rooms.insert(
        0,
        sims_sim::rooms::Room {
            outdoors: true,
            ..Default::default()
        },
    );
    let sim = fx.sim_mut();
    sim.data[29] = 0;
    let person = sim.person.as_mut().unwrap();
    person.data[29] = 0;
    person.data[27] = 4;
    let before = person.motives;
    update(&mut fx, &mut answers(&[])).unwrap();
    let person = fx.sim().person.as_ref().unwrap();
    assert_ne!(person.motives[7], before[7], "hunger decayed");
    assert_eq!(person.motives[13], 7.0);
    assert_eq!(person.data[27], 5);
    assert_eq!(
        fx.world.person_ticks[&SIM],
        PersonTick {
            last_decay: 60,
            room: 0
        }
    );
    // The next decay waits 60 ticks.
    let hunger = person.motives[7];
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.sim().person.as_ref().unwrap().motives[7], hunger);
}

#[test]
fn a_person_with_no_room_yet_keeps_motive_13() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    let before = fx.sim().person.as_ref().unwrap().motives[13];
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.sim().person.as_ref().unwrap().motives[13], before);
    assert_eq!(fx.world.person_ticks[&SIM].room, -5);
}

/// The house's usage counts after one update at tick count `ticks` of a
/// person with person word 32 `visitor`, alertness `alertness`, `routes`
/// route contexts and `frames` saved routing frames, starting from today's
/// counts 7 and 3.
fn usage_after(ticks: u32, visitor: i16, alertness: f32, routes: i32, frames: i32) -> Usage {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.ticks = ticks;
    fx.world.usage.today = Usage {
        total: 7,
        routing: 3,
    };
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[32] = visitor;
    person.motives[11] = alertness;
    person.routing_frames = frames;
    let context = sims_sim::route::Context {
        candidates: Vec::new(),
        slot: sims_sim::route::RouteSlot {
            offset: [0; 3],
            number: -1,
            standing: 0,
            sitting: 0,
            ground: 0,
            flags: 0,
            snap_target: -1,
            proximity: [16; 3],
            gradient: 0x3e40_0000,
            facing: -2,
            resolution: 16,
        },
        target: 0,
        person: 0,
        chosen: -1,
        best: -1,
        word_58: 0,
        time: 0,
        saved: [0; 2],
        word_68: 0,
        start: [0; 3],
        byte_78: true,
        objects: [0; 2],
        byte_84: false,
        result: 0,
        word_8c: 0,
        byte_8e: false,
        word_94: 0,
        limit: 0x30,
        action: 0,
    };
    if routes > 0 {
        fx.world.routing.routes.entry(SIM).or_default().contexts = vec![context; routes as usize];
    }
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.usage.history, [Usage::default(); 5]);
    fx.world.usage.today
}

#[test]
fn every_tenth_tick_an_awake_member_of_the_household_is_counted() {
    // 0x45ce0d to 0x45ce5c, and 0x4165e3.
    let counted = Usage {
        total: 8,
        routing: 3,
    };
    let unchanged = Usage {
        total: 7,
        routing: 3,
    };
    assert_eq!(usage_after(10, 0, 0.0, 0, 0), counted);
    // With a route context the routing count goes up too.
    assert_eq!(
        usage_after(10, 0, 0.0, 1, 0),
        Usage {
            total: 8,
            routing: 4
        }
    );
    // The count reads the contexts the person has now (0x45ce45 calls
    // 0x45c349, which tests the vector, 0x45c349 to 0x45c363), not how
    // many the save said it had.
    assert_eq!(usage_after(10, 0, 0.0, 0, 2), counted);
    // Not on other ticks, nor for a visitor or a person who is asleep.
    assert_eq!(usage_after(11, 0, 0.0, 0, 0), unchanged);
    assert_eq!(usage_after(10, 1, 0.0, 0, 0), unchanged);
    assert_eq!(usage_after(10, 0, -1.0, 0, 0), unchanged);
}

#[test]
fn the_usage_counts_wrap() {
    let mut usage = HouseUsage {
        today: Usage {
            total: i32::MAX,
            routing: i32::MAX,
        },
        ..HouseUsage::default()
    };
    usage.sample(true);
    assert_eq!(
        usage.today,
        Usage {
            total: i32::MIN,
            routing: i32::MIN
        }
    );
}

#[test]
fn person_word_1_goes_to_the_interface_and_is_cleared() {
    // 0x4a69aa shows the value over the person, as money from -10000 up,
    // as text below -20000, and with a sound between; the tick then
    // clears it (0x45ce7e).
    for value in [5, -5, -10000, i16::MAX, -20001, i16::MIN, -20000, -10001] {
        let mut fx = lot(sleeper());
        fx.thread(LAMP, 4096, &[3]);
        fx.sim_mut().person.as_mut().unwrap().data[1] = value;
        update(&mut fx, &mut answers(&[])).unwrap();
        assert_eq!(fx.sim().person.as_ref().unwrap().data[1], 0, "{value}");
    }
}

/// Person word 1 as the tick hands it to the interface (0x45ce61 →
/// 0x4a69aa): the sound "sting_char_winner" for the person, then the
/// value, for -20000 up to -10000 only (0x4a6a2c..0x4a6a66); every other
/// kind is the value alone. The word is cleared after (0x45ce7e).
#[test]
fn person_word_1_plays_the_sting_for_its_middle_kind() {
    use sims_vm::{SoundEvent, UiEffectEvent};
    let sting = |id: u16| SoundEvent::Play {
        object: id as i16,
        name: "sting_char_winner".into(),
    };
    for (value, sounds) in [
        (-20000, true),
        (-15000, true),
        (-10001, true),
        (-20001, false),
        (-10000, false),
        (i16::MIN, false),
        (10, false),
    ] {
        let mut fx = crate::animate::standing();
        fx.sim_mut().person.as_mut().unwrap().data[1] = value;
        let played = RefCell::new(Vec::new());
        let shown = RefCell::new(Vec::new());
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.sounds = Some(&played);
        interpreter.ui_effects = Some(&shown);
        let ticks = fx.world.ticks as i32;
        interpreter
            .tick_person(&mut fx.world, SIM, ticks, &crate::animate::tuning())
            .unwrap();
        let played = played.into_inner();
        let stings = played.iter().filter(|e| **e == sting(SIM)).count();
        assert_eq!(stings, usize::from(sounds), "{value}: {played:?}");
        assert_eq!(
            shown.into_inner(),
            vec![UiEffectEvent::Overhead { person: SIM, value }],
            "{value}"
        );
        assert_eq!(fx.sim().person.as_ref().unwrap().data[1], 0, "{value}");
    }
}

/// A person in an indoor room marks it as occupied (0x468802, called
/// from the person's room step). A dark room with no lights then shows
/// a changed light, so the lot marks it to be counted again
/// (0x4688bf, 0x466b55): the room is dirty and its level, 0, waits
/// (pending bit 1).
#[test]
fn a_person_marks_an_indoor_room_as_occupied() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world
        .rooms
        .rooms
        .insert(3, sims_sim::rooms::Room::default());
    let sim = fx.sim_mut();
    sim.data[29] = 3;
    sim.person.as_mut().unwrap().data[65] = 0;
    assert!(!fx.world.rooms.rooms[&3].occupied);
    update(&mut fx, &mut answers(&[])).unwrap();
    let room = &fx.world.rooms.rooms[&3];
    assert!(room.occupied);
    assert!(room.dirty);
    assert_eq!(fx.world.rooms.pending, 1);
}

#[test]
fn a_person_queued_for_removal_after_a_partial_pass_fails_loudly() {
    // The queue waits for a full pass, and the person's animator is not
    // refreshed meanwhile (0x58da12), which depends on whether the view
    // drew it.
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.globals[17] = 1;
    fx.lamp_mut().registry_word = Some(0x0003_ffff);
    fx.world.removals.push(SIM);
    let error = update(&mut fx, &mut answers(&[])).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("stays queued for removal after a partial pass"),
        "{error}"
    );
}
