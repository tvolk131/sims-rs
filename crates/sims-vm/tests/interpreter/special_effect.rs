//! Special Effect (opcode 35, 0x44aaa6): a machine on the frame's
//! primitive state. Synthetic; no game data.

use crate::support::*;
use sims_vm::{SpecialEffect, Status, UiEffectEvent};
use std::cell::RefCell;

const SPECIAL_EFFECT: u16 = 35;
/// Global 11, which the first step sets.
const EFFECT: usize = 11;

/// The lamp, known to the scheduler, about to run one Special Effect
/// with `flags` on the Sim; word 0 names the duration (a literal 30).
fn effect(flags: u8) -> Fixture {
    let mut fx = Fixture::new();
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            SPECIAL_EFFECT,
            RETURN_TRUE,
            RETURN_FALSE,
            [30, 0, 0, 0, flags, 0, 0, 0],
        )]),
    );
    fx.lamp_mut().registry_word = Some(0x0001_ffff);
    fx.lamp_mut().data[25] = 0;
    fx.thread(LAMP, 4096, &[]);
    fx.lamp_mut().stack[0].stack_object = SIM as i16;
    fx.world.globals[EFFECT] = 0;
    fx
}

fn turn(fx: &mut Fixture) -> Result<Status, sims_vm::Fault> {
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.turn(&mut fx.world, LAMP, 100)
}

/// [`turn`] with the options' live picture-in-picture box at `live_pip`,
/// collecting the UI effects into `events`.
fn turn_noting(
    fx: &mut Fixture,
    live_pip: bool,
    events: &RefCell<Vec<UiEffectEvent>>,
) -> Result<Status, sims_vm::Fault> {
    let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.live_pip = live_pip;
    interpreter.ui_effects = Some(events);
    interpreter.turn(&mut fx.world, LAMP, 100)
}

/// [`effect`] with the whole operand, and the lamp's STR# 0x131 holding
/// `captions` when there are any.
fn effect_with(operands: [u8; 8], captions: Option<Vec<&str>>) -> Fixture {
    let mut fx = effect(operands[4]);
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            SPECIAL_EFFECT,
            RETURN_TRUE,
            RETURN_FALSE,
            operands,
        )]),
    );
    if let Some(captions) = captions {
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .strings
            .insert(0x131, captions.into_iter().map(String::from).collect());
    }
    fx
}

/// Global 10: the lot's number. Lot 0 is always residential (0x40745f);
/// lot 9 has no zoning in the fixture.
const LOT: usize = 10;

#[test]
fn on_a_residential_lot_the_effect_is_shown_and_waits_a_turn_more() {
    // The options' flag is on, as in the running game (0x6f262c), and
    // lot 0 is residential: shown without flag 8. The Goth day recording
    // has objects 12 and 334 wait this extra turn at tick 2748.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 0;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(fx.world.globals[EFFECT], 1);
    assert_eq!(fx.lamp().stack[0].primitive_state, 1);
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(fx.lamp().stack[0].primitive_state, 2);
    assert_eq!(turn(&mut fx), Ok(Status::Returned(true)));
}

#[test]
fn an_effect_not_shown_yields_once_then_takes_the_true_branch() {
    // Off a residential lot, by an object that is not a person: not
    // shown.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 9;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(fx.lamp().stack[0].primitive_state, 1);
    assert_eq!(turn(&mut fx), Ok(Status::Returned(true)));
}

#[test]
fn flag_8_shows_the_effect_on_any_lot() {
    let mut fx = effect(8);
    fx.world.globals[LOT] = 9;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(fx.lamp().stack[0].primitive_state, 2);
    assert_eq!(turn(&mut fx), Ok(Status::Returned(true)));
}

#[test]
fn the_second_step_needs_a_stack_object() {
    let mut fx = effect(0);
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    fx.lamp_mut().stack[0].stack_object = 77;
    assert_eq!(turn(&mut fx).unwrap_err().trap.code(), Some(0x17));
}

#[test]
fn a_shown_effect_without_flag_0x40_resets_speed_to_normal() {
    // 0x44abda..0x44abee → 0x4f684c..0x4f6873: message 0x10c sets speed
    // to NORMAL (760) through 0x46d697, updating global 18 when non-negative.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 0;
    fx.world.globals[16] = 1000;
    fx.world.globals[18] = 924;
    // State 0 yields without changing speed.
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!((fx.world.speed(), fx.world.return_speed()), (1000, 924));
    // State 1 shows the effect and drops speed to 760.
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!((fx.world.speed(), fx.world.return_speed()), (760, 760));
    assert_eq!(turn(&mut fx), Ok(Status::Returned(true)));

    // Negative return speed stays negative when 0x46d697 runs.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 0;
    fx.world.globals[16] = 994;
    fx.world.globals[18] = -1;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!((fx.world.speed(), fx.world.return_speed()), (760, -1));
}

#[test]
fn flag_0x40_or_unshown_or_already_normal_leaves_speed_alone() {
    // Flag 0x40 suppresses message 0x10c.
    let mut fx = effect(0x40);
    fx.world.globals[LOT] = 0;
    fx.world.globals[16] = 1000;
    fx.world.globals[18] = 924;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!((fx.world.speed(), fx.world.return_speed()), (1000, 924));

    // Unshown effect does not broadcast 0x10c.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 9;
    fx.world.globals[16] = 1000;
    fx.world.globals[18] = 924;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(turn(&mut fx), Ok(Status::Returned(true)));
    assert_eq!((fx.world.speed(), fx.world.return_speed()), (1000, 924));

    // Already at NORMAL (760): 0x4f686c skips 0x46d697, so global 18 stays.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 0;
    fx.world.globals[16] = 760;
    fx.world.globals[18] = 924;
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!(turn(&mut fx), Ok(Status::Yielded));
    assert_eq!((fx.world.speed(), fx.world.return_speed()), (760, 924));
}

#[test]
fn a_shown_effect_is_noted_for_the_view_with_its_operand_and_caption() {
    // 0x44ac86 to 0x44acd3 → 0x4a6950: flag 1 shows, flag 8 centres,
    // flag 4 clear asks for an unseen target only, flag 0x10 a snapshot;
    // the duration word is seconds (×1000, 0x44acc1), byte 2 the size,
    // byte 3 the style and byte 5 the caption's entry (1-based, 0x4704fa).
    let operands = [12, 0, 2, 7, 0x1d, 2, 0, 0];
    let mut fx = effect_with(operands, Some(vec!["first", "Over here!"]));
    fx.world.globals[LOT] = 9;
    let events = RefCell::new(Vec::new());
    assert_eq!(turn_noting(&mut fx, true, &events), Ok(Status::Yielded));
    assert!(events.borrow().is_empty(), "state 0 notes nothing");
    assert_eq!(turn_noting(&mut fx, true, &events), Ok(Status::Yielded));
    assert_eq!(
        *events.borrow(),
        [UiEffectEvent::SpecialEffect(SpecialEffect {
            target: SIM,
            show: true,
            centre: true,
            only_unseen: false,
            snapshot: true,
            duration_ms: 12_000,
            size: 2,
            style: 7,
            caption: Some("Over here!".into()),
        })]
    );
    assert_eq!(
        turn_noting(&mut fx, true, &events),
        Ok(Status::Returned(true))
    );
    assert_eq!(events.borrow().len(), 1, "state 2 notes nothing");
}

#[test]
fn noting_the_effect_leaves_the_world_as_it_was() {
    // The view is presentation: the world after the steps is the same
    // whether the effects are collected or not.
    let operands = [5, 0, 1, 0, 0x01, 1, 0, 0];
    let mut quiet = effect_with(operands, Some(vec!["Made-up caption"]));
    let mut noted = effect_with(operands, Some(vec!["Made-up caption"]));
    for fx in [&mut quiet, &mut noted] {
        fx.world.globals[LOT] = 0;
        fx.world.globals[16] = 1000;
    }
    let events = RefCell::new(Vec::new());
    for _ in 0..3 {
        let a = turn(&mut quiet);
        let b = turn_noting(&mut noted, true, &events);
        assert_eq!(a, b);
    }
    assert_eq!(events.borrow().len(), 1);
    assert_eq!(quiet.world.hash(), noted.world.hash());
}

#[test]
fn the_caption_is_none_without_an_entry_or_text() {
    for (entry, captions) in [
        (0, Some(vec!["unused"])),
        (2, Some(vec!["only one"])),
        (1, Some(vec![""])),
        (1, None),
    ] {
        let mut fx = effect_with([1, 0, 0, 0, 1, entry, 0, 0], captions.clone());
        fx.world.globals[LOT] = 0;
        let events = RefCell::new(Vec::new());
        turn_noting(&mut fx, true, &events).unwrap();
        turn_noting(&mut fx, true, &events).unwrap();
        let events = events.borrow();
        let [UiEffectEvent::SpecialEffect(effect)] = events.as_slice() else {
            panic!("one effect for entry {entry} of {captions:?}: {events:?}");
        };
        assert_eq!(effect.caption, None, "entry {entry} of {captions:?}");
    }
}

#[test]
fn a_negative_duration_is_read_as_a_signed_word() {
    // 0x44acc1 sign-extends the duration before the ×1000.
    let mut fx = effect_with([0xfe, 0xff, 0, 0, 0x01, 0, 0, 0], None);
    fx.world.globals[LOT] = 0;
    let events = RefCell::new(Vec::new());
    turn_noting(&mut fx, true, &events).unwrap();
    turn_noting(&mut fx, true, &events).unwrap();
    let events = events.borrow();
    let [UiEffectEvent::SpecialEffect(effect)] = events.as_slice() else {
        panic!("one effect: {events:?}");
    };
    assert_eq!(effect.duration_ms, -2000);
}

#[test]
fn with_live_pip_off_only_a_forced_effect_is_shown() {
    // 0x44ab42 to 0x44ab52: options +4 (0x4cfe18) or flag 8. Off, a
    // residential lot's effect is not shown: no wait, no speed reset, no
    // note.
    let mut fx = effect(0);
    fx.world.globals[LOT] = 0;
    fx.world.globals[16] = 1000;
    let events = RefCell::new(Vec::new());
    assert_eq!(turn_noting(&mut fx, false, &events), Ok(Status::Yielded));
    assert_eq!(
        turn_noting(&mut fx, false, &events),
        Ok(Status::Returned(true))
    );
    assert_eq!(fx.world.speed(), 1000);
    assert!(events.borrow().is_empty());
    // Flag 8 shows it all the same.
    let mut fx = effect(8);
    fx.world.globals[LOT] = 9;
    assert_eq!(turn_noting(&mut fx, false, &events), Ok(Status::Yielded));
    assert_eq!(turn_noting(&mut fx, false, &events), Ok(Status::Yielded));
    assert_eq!(fx.lamp().stack[0].primitive_state, 2);
    assert_eq!(events.borrow().len(), 1);
}
