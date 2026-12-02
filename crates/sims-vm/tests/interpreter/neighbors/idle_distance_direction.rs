//! Idle For Input, Get Distance To and Get Direction To.

use super::*;

/// The Sim, on a residential lot, with a thread on Idle For Input whose
/// count is parameter 0. Data word 71 is 0, so nothing stops an
/// interrupt; word 32 is 0 and no motive is low.
fn idle(count: i16, ask: u8) -> Fixture {
    let mut fx = Fixture::new();
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(
            17,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, ask, 0, 0, 0, 0, 0],
        )]),
    );
    fx.world.globals[10] = 4;
    fx.program.zoning.insert(4, 1);
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[71] = 0;
    person.data[32] = 0;
    person.motives = [0.0; 16];
    fx.thread(SIM, 4096, &[count]);
    fx
}

fn turn(fx: &mut Fixture) -> Status {
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter
        .turn(&mut fx.world, SIM, BUDGET)
        .unwrap_or_else(|f| panic!("{f}"))
}

#[test]
fn idle_for_input_counts_down_and_then_clears_the_interrupted_bit() {
    let mut fx = idle(2, 0);
    fx.sim_mut().data[8] = 0x41;
    assert_eq!(turn(&mut fx), Status::Yielded);
    assert_eq!(fx.sim().stack[0].parameters[0], 1);
    assert_eq!(turn(&mut fx), Status::Yielded);
    assert_eq!(fx.sim().data[8], 0x41, "counting leaves the bit");
    assert_eq!(turn(&mut fx), Status::Returned(true));
    assert_eq!(fx.sim().data[8], 0x01);
}

#[test]
fn idle_for_input_is_interrupted_by_a_low_motive_on_a_residential_lot() {
    for (motive, word_65, interrupted) in [
        (7, 9, true),
        (9, 9, true),
        (5, 1, true),
        (5, 2, false),
        (4, 0, false),
    ] {
        let mut fx = idle(3, 0);
        let person = fx.sim_mut().person.as_mut().unwrap();
        person.data[65] = word_65;
        person.motives[motive] = -99.5;
        let status = turn(&mut fx);
        let expected = if interrupted {
            Status::Returned(true)
        } else {
            Status::Yielded
        };
        assert_eq!(status, expected, "motive {motive}");
        assert_eq!(fx.sim().data[8] & 0x40 != 0, interrupted);
    }
    // -99 itself is not below, and not a number is.
    let mut fx = idle(3, 0);
    fx.sim_mut().person.as_mut().unwrap().motives[7] = -99.0;
    assert_eq!(turn(&mut fx), Status::Yielded);
    let mut fx = idle(3, 0);
    fx.sim_mut().person.as_mut().unwrap().motives[7] = f32::NAN;
    assert_eq!(turn(&mut fx), Status::Returned(true));
    // Not on a residential lot, on word 32 of 2, or with word 71 set,
    // nothing interrupts.
    for change in [
        |fx: &mut Fixture| fx.world.globals[10] = 5,
        |fx: &mut Fixture| fx.sim_mut().person.as_mut().unwrap().data[32] = 2,
        |fx: &mut Fixture| fx.sim_mut().person.as_mut().unwrap().data[71] = 1,
    ] {
        let mut fx = idle(3, 0);
        fx.sim_mut().person.as_mut().unwrap().motives[7] = -100.0;
        change(&mut fx);
        assert_eq!(turn(&mut fx), Status::Yielded);
    }
}

#[test]
fn idle_for_input_is_interrupted_by_a_queued_action() {
    let queued = |priority: i32, flags: u32| {
        let mut fx = idle(3, 0);
        let person = fx.sim_mut().person.as_mut().unwrap();
        person.data[33] = 50;
        let mut action = person.active.clone();
        (action.priority, action.flags) = (priority, flags);
        person.queue.push(action);
        fx
    };
    assert_eq!(turn(&mut queued(51, 0)), Status::Returned(true));
    assert_eq!(turn(&mut queued(50, 0)), Status::Yielded);
    assert_eq!(turn(&mut queued(0, 2)), Status::Returned(true));
    // Starting the queued action when asked is in push.rs.
    // With nothing queued, asking does not matter.
    let mut fx = idle(3, 1);
    fx.sim_mut().person.as_mut().unwrap().motives[9] = -100.0;
    assert_eq!(turn(&mut fx), Status::Returned(true));
}

#[test]
fn idle_for_input_needs_a_person_and_a_parameter() {
    let mut fx = idle(3, 0);
    fx.thread(SIM, 4096, &[]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.turn(&mut fx.world, SIM, BUDGET).unwrap_err();
    assert_eq!(fault.trap.code(), Some(8));
    let mut fx = Fixture::new();
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(17, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    let fault = fx.run_with(LAMP, 4096, 0, &[1], BUDGET).unwrap_err();
    assert_eq!(fault.trap.code(), Some(5), "{fault}");
}

/// The lamp measures from the object its data word 11 names, or with
/// flag 1 from the one an operand names, to the Sim, into temp 3.
fn distance(fx: &mut Fixture, operands: [u8; 8]) -> Result<i16, sims_vm::Fault> {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(11, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    fx.run_with(LAMP, 4096, SIM as i16, &[], BUDGET)?;
    Ok(fx.lamp().temps[usize::from(operands[0])])
}

const TO_TEMP_3: [u8; 8] = [3, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn get_distance_to_measures_in_tiles_and_truncates() {
    let mut fx = Fixture::new();
    fx.lamp_mut().data[11] = LAMP as i16;
    // 3 and 4 tiles apart on the same level: 5.
    fx.lamp_mut().position = [48, 0, 1];
    fx.sim_mut().position = [0, 64, 1];
    assert_eq!(distance(&mut fx, TO_TEMP_3), Ok(5));
    // One tile on each axis: 1.41 truncates to 1.
    fx.sim_mut().position = [32, 16, 1];
    assert_eq!(distance(&mut fx, TO_TEMP_3), Ok(1));
    // A level counts 20: sqrt(25 + 400) truncates to 20.
    fx.sim_mut().position = [0, 64, 2];
    assert_eq!(distance(&mut fx, TO_TEMP_3), Ok(20));
    // With flag 1, from the object a literal names: the Sim to itself.
    assert_eq!(
        distance(&mut fx, [3, 0, 1, scope::LITERAL, 2, 0, 0, 0]),
        Ok(0)
    );
    // To an object of type 7, always 0.
    fx.words(SIM_FILE)[9] = 7;
    assert_eq!(distance(&mut fx, TO_TEMP_3), Ok(0));
}

#[test]
fn get_distance_to_checks_its_temp_and_objects() {
    let mut fx = Fixture::new();
    // My data word 11 names no object.
    fx.lamp_mut().data[11] = 50;
    assert_eq!(code(distance(&mut fx, TO_TEMP_3).map(|_| true)), Some(0x17));
    fx.lamp_mut().data[11] = LAMP as i16;
    assert_eq!(
        code(distance(&mut fx, [8, 0, 0, 0, 0, 0, 0, 0]).map(|_| true)),
        Some(2)
    );
    // The stack object is missing.
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(11, RETURN_TRUE, RETURN_FALSE, TO_TEMP_3)]),
    );
    assert_eq!(code(fx.run_with(LAMP, 4096, 60, &[], BUDGET)), Some(0x17));
}

/// The lamp looks from the object its data word 11 names, or with flag 1
/// from the one an operand names, towards the Sim, into a temp.
fn direction(fx: &mut Fixture, operands: [u8; 8]) -> Result<i16, sims_vm::Fault> {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(12, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    fx.run_with(LAMP, 4096, SIM as i16, &[], BUDGET)?;
    Ok(fx.lamp().temps[usize::from(operands[0])])
}

const DIRECTION_TO_TEMP_3: [u8; 8] = [3, 0, scope::TEMPS, 0, 0, 0, 0, 0];

#[test]
fn get_direction_to_turns_the_offset_into_eighths() {
    let mut fx = Fixture::new();
    fx.lamp_mut().data[11] = LAMP as i16;
    fx.lamp_mut().position = [64, 64, 1];
    // The position's second coordinate is the original's first (+0xf4),
    // as in route slots. Mostly along it, forwards and backwards.
    fx.sim_mut().position = [80, 160, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(4));
    fx.sim_mut().position = [64, 0, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(0));
    // Mostly along the second, forwards and backwards.
    fx.sim_mut().position = [160, 64, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(2));
    fx.sim_mut().position = [0, 64, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(6));
    // The diagonals.
    fx.sim_mut().position = [96, 96, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(3));
    fx.sim_mut().position = [96, 32, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(1));
    fx.sim_mut().position = [32, 96, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(5));
    fx.sim_mut().position = [32, 32, 1];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(7));
    // The level does not count.
    fx.sim_mut().position = [80, 160, 2];
    assert_eq!(direction(&mut fx, DIRECTION_TO_TEMP_3), Ok(4));
    // With flag 1, from the object a literal names: the Sim to itself,
    // two equal points, is 3.
    assert_eq!(
        direction(
            &mut fx,
            [3, 0, scope::TEMPS, 0, 1, scope::LITERAL, SIM as u8, 0]
        ),
        Ok(3)
    );
}

#[test]
fn get_direction_to_checks_its_objects_and_destination() {
    let mut fx = Fixture::new();
    // My data word 11 names no object.
    fx.lamp_mut().data[11] = 50;
    assert_eq!(
        code(direction(&mut fx, DIRECTION_TO_TEMP_3).map(|_| true)),
        Some(0x17)
    );
    fx.lamp_mut().data[11] = LAMP as i16;
    // The stack object is missing.
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            12,
            RETURN_TRUE,
            RETURN_FALSE,
            DIRECTION_TO_TEMP_3,
        )]),
    );
    assert_eq!(code(fx.run_with(LAMP, 4096, 60, &[], BUDGET)), Some(0x15));
    // A literal destination has no word behind it.
    assert!(matches!(
        trap(direction(&mut fx, [3, 0, scope::LITERAL, 0, 0, 0, 0, 0]).map(|_| true)),
        sims_vm::TrapKind::Unsupported(_)
    ));
}

#[test]
fn get_direction_to_from_global_34_writes_global_34() {
    // Global 34 resolves with a word pointer even read-only, and that
    // pointer replaces the destination, as in Random Number: the
    // direction lands in global 34, not the temp, even for a literal
    // destination.
    let mut fx = Fixture::new();
    fx.lamp_mut().position = [64, 64, 1];
    fx.sim_mut().position = [80, 160, 1];
    fx.world.globals[34] = LAMP as i16;
    assert_eq!(
        direction(&mut fx, [3, 0, scope::TEMPS, 0, 1, scope::GLOBAL, 34, 0]),
        Ok(0)
    );
    assert_eq!(fx.world.globals[34], 4);
    fx.world.globals[34] = LAMP as i16;
    assert_eq!(
        direction(&mut fx, [3, 0, scope::LITERAL, 0, 1, scope::GLOBAL, 34, 0]),
        Ok(0)
    );
    assert_eq!(fx.world.globals[34], 4);
}

#[test]
fn get_direction_to_into_a_motive_fails_loudly() {
    // A motive has no word behind it: the original writes through a null
    // pointer. The motive keeps its value.
    let mut fx = Fixture::new();
    fx.lamp_mut().data[11] = LAMP as i16;
    let before = fx.sim().person.as_ref().unwrap().motives[3];
    assert!(matches!(
        trap(direction(&mut fx, [3, 0, 15, 0, 0, 0, 0, 0]).map(|_| true)),
        sims_vm::TrapKind::Unsupported(_)
    ));
    assert_eq!(fx.sim().person.as_ref().unwrap().motives[3], before);
}
