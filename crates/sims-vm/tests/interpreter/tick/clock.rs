//! The scheduler's pass and the clock: minutes, hours, the time of day, the
//! day turn, months and global 22.

use super::*;

#[test]
fn the_scheduler_counts_down_or_ticks_and_the_clock_advances_two_seconds() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    let first = update(&mut fx, &mut answers(&[])).unwrap();
    assert!(first.full);
    assert_eq!(first.ticked, vec![LAMP, SIM]);
    assert_eq!(fx.lamp().countdown(), Some(2));
    // A person is never handed to the scheduler's countdown: its Sleep
    // counts itself, so it is ticked every time.
    let second = update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!((second.counted, second.ticked), (vec![LAMP], vec![SIM]));
    assert_eq!(fx.lamp().countdown(), Some(1));
    assert_eq!((fx.world.ticks, fx.world.globals[6]), (3, 4));
    assert_eq!(fx.world.scheduler_cursor, 0);
}

#[test]
fn objects_without_flag_1_are_skipped_and_flag_4_is_cleared() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.lamp_mut().registry_word = Some(0x0004_ffff);
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(tick.ticked, vec![SIM]);
    assert_eq!(fx.lamp().registry_word, Some(0x0000_ffff));
}

#[test]
fn a_partial_pass_runs_only_flag_2_objects_and_leaves_the_clock() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.globals[17] = 1;
    fx.lamp_mut().registry_word = Some(0x0003_ffff);
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    assert!(!tick.full);
    assert_eq!(tick.ticked, vec![LAMP]);
    assert_eq!((fx.world.ticks, fx.world.globals[6]), (1, 0));
    // Globals 19 and 10 together make it partial too.
    fx.world.globals[17] = 0;
    fx.world.globals[19] = 1;
    fx.world.globals[10] = 1;
    assert!(!update(&mut fx, &mut answers(&[])).unwrap().full);
}

#[test]
fn the_minute_turns_at_sixty_seconds() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.globals[6] = 58;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!((fx.world.globals[5], fx.world.globals[6]), (1, 0));
}

/// A lot at `hours`:59:58 with time of day `period` and one counted room.
fn before_the_hour(hours: i16, period: i16) -> Fixture {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.world.globals[0] = hours;
    fx.world.globals[4] = period;
    fx.world.globals[5] = 59;
    fx.world.globals[6] = 58;
    fx.world
        .rooms
        .rooms
        .insert(1, sims_sim::rooms::Room::default());
    fx.world.rooms.pending = 0;
    fx
}

#[test]
fn the_hour_turns_and_a_new_time_of_day_marks_every_room() {
    // 6:59 is dawn (3); 7:00 is day (0).
    let mut fx = before_the_hour(6, 3);
    update(&mut fx, &mut answers(&[])).unwrap();
    let clock = |fx: &Fixture| {
        let g = &fx.world.globals;
        (g[0], g[5], g[6], g[4])
    };
    assert_eq!(clock(&fx), (7, 0, 0, 0));
    assert!(fx.world.rooms.rooms[&1].dirty);
    assert_eq!(fx.world.rooms.pending, 3);
    // 7:59 to 8:00 stays day: no room is marked.
    let mut fx = before_the_hour(7, 0);
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(clock(&fx), (8, 0, 0, 0));
    assert!(!fx.world.rooms.rooms[&1].dirty);
    assert_eq!(fx.world.rooms.pending, 0);
}

#[test]
fn a_new_time_of_day_grows_the_lawn_when_global_36_is_set() {
    use sims_formats::lot::Array;
    // Grass 0 and target 100 on the whole lot, but (1, 1) is grown, so
    // its diagonal neighbour (2, 2) grows by 5 × 4.
    let lawn = |fx: &mut Fixture| {
        let size = fx.world.size as usize;
        let array = |fill: u8| Array {
            width: size,
            height: size,
            stride: 1,
            encoding: 0,
            data: vec![fill; size * size],
        };
        let mut grass = array(0);
        grass.data[size + 1] = 100;
        fx.world.arrays.insert(6, grass);
        fx.world.arrays.insert(7, array(100));
    };
    let cell = |fx: &Fixture, x: usize, y: usize| {
        let grass = &fx.world.arrays[&6];
        grass.data[x * grass.height + y]
    };
    // 17:59 to 18:00 turns day to dusk.
    let mut fx = before_the_hour(17, 0);
    lawn(&mut fx);
    fx.world.globals[36] = 1;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(cell(&fx, 2, 2), 20);
    assert_eq!(cell(&fx, 3, 3), 0);
    // Without global 36 the lawn stays.
    let mut fx = before_the_hour(17, 0);
    lawn(&mut fx);
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(cell(&fx, 2, 2), 0);
    // An hour that keeps the time of day sends no signal.
    let mut fx = before_the_hour(8, 0);
    lawn(&mut fx);
    fx.world.globals[36] = 1;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(cell(&fx, 2, 2), 0);
    // A lot without the arrays fails loudly, before the time of day or
    // the rooms change.
    let mut fx = before_the_hour(17, 0);
    fx.world.globals[36] = 1;
    assert!(matches!(
        update(&mut fx, &mut answers(&[])),
        Err(TickError::Unsupported(m)) if m.contains("the lawn grows")
    ));
    assert_eq!(fx.world.globals[4], 0);
    assert!(!fx.world.rooms.rooms[&1].dirty);
}

#[test]
fn the_time_of_day_follows_the_hour() {
    for (hours, period) in [
        (1, 2),
        (5, 2),
        (6, 3),
        (7, 0),
        (17, 0),
        (18, 1),
        (19, 2),
        (23, 2),
    ] {
        // Start an hour before, at a time of day it cannot be.
        let mut fx = before_the_hour(hours - 1, 9);
        update(&mut fx, &mut answers(&[])).unwrap();
        assert_eq!(fx.world.globals[4], period, "hour {hours}");
    }
}

/// A lot at 23:59:58 on 6 March 2000, the tenth day played, with six
/// budget days, usage counts, empty level arrays on a lot 10 tiles wide,
/// and a lamp worth its price of 100 that loses 10 the first day and 3
/// after, down to 50. The lamp was made on 9 May 1999.
fn before_midnight() -> Fixture {
    use sims_formats::lot::Array;
    let mut fx = before_the_hour(23, 2);
    let g = &mut fx.world.globals;
    (g[1], g[7], g[8], g[28], g[29]) = (6, 3, 2000, 10, 30);
    fx.world.size = 10;
    fx.world.budget.days = (1..=6).map(|n| Some([n; 8])).collect();
    fx.world.usage = HouseUsage {
        history: std::array::from_fn(|n| Usage {
            total: n as i32 + 1,
            routing: n as i32 + 1,
        }),
        today: Usage {
            total: 9,
            routing: 8,
        },
    };
    let array = |stride: usize| Array {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![0; 64 * 64 * stride],
    };
    for (id, stride) in [(1, 2), (101, 2), (2, 14), (102, 14), (8, 1), (108, 1)] {
        fx.world.arrays.insert(id, array(stride));
    }
    let words = fx.words(LAMP_FILE);
    (words[18], words[35], words[36], words[37], words[38]) = (100, 10, 3, 0, 50);
    let lamp = fx.lamp_mut();
    lamp.data[41] = 100;
    (lamp.data[45], lamp.data[46], lamp.data[47]) = (1999, 5, 9);
    lamp.data[59] = 0;
    fx.sim_mut().data[59] = 0;
    fx
}

/// Puts a floor on tile (3, 3) of level 1.
fn floor(fx: &mut Fixture) {
    let at = (3 * 64 + 3) * 2;
    fx.world.arrays.get_mut(&1).unwrap().data[at] = 7;
}

#[test]
fn the_day_turns_the_date_and_ages_and_depreciates_the_objects() {
    let mut fx = before_midnight();
    floor(&mut fx);
    let sim_value = fx.sim().data[41];
    update(&mut fx, &mut answers(&[])).unwrap();
    let g = &fx.world.globals;
    // 0x46d3e9: the hours go back by 24, the day and the days played go
    // up; the month stays.
    assert_eq!((g[0], g[1], g[7], g[8], g[28]), (0, 7, 3, 2000, 11));
    // Midnight is night, as 23:00 was: no new time of day.
    assert_eq!(g[4], 2);
    // 0x4322e7: from 9 May 1999 to 7 March 2000 is no whole year and 9
    // whole months (the 7th is before the 9th).
    let lamp = fx.lamp();
    assert_eq!((lamp.data[18], lamp.data[48]), (0, 9));
    // 0x432243: still at its price, the lamp loses its first day's 10.
    assert_eq!(lamp.data[41], 90);
    // The Sim's definition word 37 is set: it keeps its value.
    assert_eq!(fx.sim().data[41], sim_value);
    // 0x46d417: the four oldest days all take yesterday's (the forward
    // copy), yesterday takes today's, and today is cleared.
    let days: Vec<_> = fx.world.budget.days.iter().map(|d| d.unwrap()[0]).collect();
    assert_eq!(days, [0, 1, 2, 2, 2, 2]);
    // Signal 0xdc, 0x416453: the same for the usage counts.
    let usage = &fx.world.usage;
    assert_eq!((usage.today.total, usage.today.routing), (0, 0));
    assert_eq!((usage.history[0].total, usage.history[0].routing), (9, 8));
    assert!(
        usage.history[1..]
            .iter()
            .all(|u| u.total == 1 && u.routing == 1)
    );
    // 0x416085: the floor counts for global 22; global 23 is the lot's
    // size, and global 37 has no feature.
    let g = &fx.world.globals;
    assert_eq!((g[22], g[23], g[37]), (1, 10, 0));
}

#[test]
fn the_lamp_loses_its_daily_value_down_to_its_limit() {
    let mut fx = before_midnight();
    floor(&mut fx);
    // Below its price it loses word 36's 3 a day.
    fx.lamp_mut().data[41] = 60;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.lamp().data[41], 57);
    // But not below word 38's 50.
    let mut fx = before_midnight();
    floor(&mut fx);
    fx.lamp_mut().data[41] = 52;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.lamp().data[41], 50);
    // At its price with no first day's loss (word 35 at 0), the daily one.
    let mut fx = before_midnight();
    floor(&mut fx);
    fx.words(LAMP_FILE)[35] = 0;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.lamp().data[41], 97);
    // Word 37 set: it keeps its value.
    let mut fx = before_midnight();
    floor(&mut fx);
    fx.words(LAMP_FILE)[37] = 1;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.lamp().data[41], 100);
}

#[test]
fn the_month_turns_after_its_thirtieth_day_and_the_year_after_twelve() {
    let mut fx = before_midnight();
    floor(&mut fx);
    (fx.world.globals[1], fx.world.globals[29]) = (30, 0);
    update(&mut fx, &mut answers(&[])).unwrap();
    let g = &fx.world.globals;
    // 0x473544: every month has 30 days; global 29 takes the new one's.
    assert_eq!((g[1], g[7], g[8], g[29]), (1, 4, 2000, 30));
    let mut fx = before_midnight();
    floor(&mut fx);
    (fx.world.globals[1], fx.world.globals[7]) = (30, 12);
    update(&mut fx, &mut answers(&[])).unwrap();
    let g = &fx.world.globals;
    assert_eq!((g[1], g[7], g[8]), (1, 1, 2001));
    // The 29th turns to the 30th and global 29 is not written.
    let mut fx = before_midnight();
    floor(&mut fx);
    (fx.world.globals[1], fx.world.globals[29]) = (29, 0);
    update(&mut fx, &mut answers(&[])).unwrap();
    let g = &fx.world.globals;
    assert_eq!((g[1], g[7], g[29]), (30, 3, 0));
}

#[test]
fn global_22_counts_floors_and_objects_off_tiles_with_flag_0x20() {
    let tile = (5 * 64 + 5) as usize;
    // No floor, no wall and no object on the lot: 0.
    let mut fx = before_midnight();
    fx.world.globals[22] = 7;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 0);
    // A floor on a tile with flag 0x20 does not count.
    let mut fx = before_midnight();
    floor(&mut fx);
    fx.world.arrays.get_mut(&8).unwrap().data[3 * 64 + 3] = 0x20;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 0);
    // The Sim on tile (5, 5) of the lot counts: its definition's words 39,
    // 40 and 69 are set and its type is not 7.
    let mut fx = before_midnight();
    fx.sim_mut().position = [5 * 16 + 8, 5 * 16 + 8, 1];
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 1);
    // Not on a tile with flag 0x20.
    let mut fx = before_midnight();
    fx.sim_mut().position = [5 * 16 + 8, 5 * 16 + 8, 1];
    fx.world.arrays.get_mut(&8).unwrap().data[tile] = 0x20;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 0);
    // The lamp is of type 7: passed over wherever it is.
    let mut fx = before_midnight();
    fx.words(LAMP_FILE)[9] = 7;
    fx.lamp_mut().position = [5 * 16 + 8, 5 * 16 + 8, 1];
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 0);
    // A pool byte up to 0x10 on the ground level counts.
    use sims_formats::lot::Array;
    let mut fx = before_midnight();
    let mut pool = vec![0xffu8; 64 * 64];
    pool[tile] = 0x10;
    fx.world.arrays.insert(
        9,
        Array {
            width: 64,
            height: 64,
            stride: 1,
            encoding: 0,
            data: pool,
        },
    );
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 1);
}

#[test]
fn the_objects_value_is_worked_out_again_after_the_days_loss() {
    // 0x444cb9, 0x416118: the objects that stand on the lot and are valued
    // (0x4354d5) sum their values (0x43219a) into simulator +0xa0, after
    // the loss of value. The architecture's value (+0xa4) is not ported
    // and keeps what it held.
    let at = |a: i32| [a * 16 + 8, 5 * 16 + 8, 1];
    let run = |change: &dyn Fn(&mut Fixture)| {
        let mut fx = before_midnight();
        floor(&mut fx);
        fx.lamp_mut().position = at(5);
        fx.sim_mut().position = [-16, -16, 1];
        // The lamp's catalog master (itself) has word 69 clear, and
        // neither has flag 0x10 nor counts half.
        fx.words(LAMP_FILE)[69] = 0;
        for id in [LAMP, SIM] {
            let object = fx.world.objects.get_mut(&id).unwrap();
            (object.data[15], object.data[43]) = (0, 0);
        }
        let budget = &mut fx.world.budget;
        (budget.objects_value, budget.architecture_value) = (1234, 5678);
        change(&mut fx);
        update(&mut fx, &mut answers(&[])).unwrap();
        let budget = &fx.world.budget;
        (budget.objects_value, budget.architecture_value)
    };
    // The lamp, at its price of 100, lost its first day's 10.
    assert_eq!(run(&|_| {}), (90, 5678));
    // The Sim on the lot adds its 82: a person (definition word 9 is 2) is
    // valued whatever its master's word 69.
    assert_eq!(run(&|fx| fx.sim_mut().position = at(6)), (172, 5678));
    // Off the lot, the lamp counts for neither.
    assert_eq!(run(&|fx| fx.lamp_mut().position = [-16, -16, 1]), (0, 5678));
    // Flag 0x10 of data word 43 keeps it out; flag 8 alone does not.
    assert_eq!(run(&|fx| fx.lamp_mut().data[43] = 0x10), (0, 5678));
    assert_eq!(run(&|fx| fx.lamp_mut().data[43] = 8), (90, 5678));
    // Its master's word 69 not 0 keeps it out (it goes to the
    // architecture's value, which is not ported).
    assert_eq!(run(&|fx| fx.words(LAMP_FILE)[69] = 4), (0, 5678));
    // Data word 15 not 0 halves the value, toward zero.
    assert_eq!(run(&|fx| fx.lamp_mut().data[15] = 1), (45, 5678));
    let negative = |fx: &mut Fixture| {
        fx.words(LAMP_FILE)[37] = 1;
        (fx.lamp_mut().data[41], fx.lamp_mut().data[15]) = (-7, -1);
    };
    assert_eq!(run(&negative), (-3, 5678));
    // A tile of a group whose definition says so (word 10; word 11 -1 makes
    // it its own catalog master) but that is no multi-tile object counts
    // 0.
    let unlinked = |fx: &mut Fixture| {
        let words = fx.words(LAMP_FILE);
        (words[10], words[11]) = (1, -1);
    };
    assert_eq!(run(&unlinked), (0, 5678));
    // A group: its lead, the lamp, counts its own value, halved because a
    // later tile of its chain has word 15 set. The tile, not a lead, is
    // passed over.
    let group = |fx: &mut Fixture| {
        use sims_formats::saved_objects::Multipart;
        let words = fx.words(LAMP_FILE);
        (words[10], words[11]) = (1, -1);
        let tile = |parent| {
            Some(Multipart {
                offset: [0; 3],
                group: [0; 3],
                parent,
            })
        };
        fx.lamp_mut().multipart = tile(0).map(Box::new);
        let other = fx.add_object(50);
        other.position = at(6);
        other.multipart = tile(LAMP as i16).map(Box::new);
        (other.data[15], other.data[41], other.data[43]) = (1, 1000, 0);
        fx.world.next_parts.insert(LAMP, 50);
    };
    assert_eq!(run(&group), (45, 5678));
}

#[test]
fn what_the_day_turn_does_not_port_fails_loudly() {
    let unsupported = |fx: &mut Fixture, what: &str| {
        let result = update(fx, &mut answers(&[]));
        assert!(
            matches!(&result, Err(TickError::Fault(f)) if matches!(f.trap.kind(), sims_vm::TrapKind::Unsupported(m) if m.contains(what))),
            "{result:?}"
        );
    };
    // Walls with no floor count the lot as built (0x4795c5, 0x47b08c).
    let mut fx = before_midnight();
    fx.world.arrays.get_mut(&2).unwrap().data[(4 * 64 + 4) * 14] = 1;
    update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.world.globals[22], 1);
    // Budget days not all kept.
    let mut fx = before_midnight();
    fx.world.budget.days.pop();
    unsupported(&mut fx, "budget days");
    let mut fx = before_midnight();
    fx.world.budget.days[1] = None;
    unsupported(&mut fx, "not saved");
    // A tile of a group with no catalog master on the lot: the original
    // reads its master through a null pointer (0x4354f9).
    let mut fx = before_midnight();
    floor(&mut fx);
    fx.words(LAMP_FILE)[10] = 1;
    fx.lamp_mut().position = [5 * 16 + 8, 5 * 16 + 8, 1];
    fx.lamp_mut().data[43] = 0;
    unsupported(&mut fx, "no catalog master");
}
