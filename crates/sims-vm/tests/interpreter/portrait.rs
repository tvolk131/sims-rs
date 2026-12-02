//! A dialog's portrait (0x43601c, 0x436279, 0x4e92a8, 0x4e8c5d,
//! 0x4e9652): the Dialog primitive (opcode 36) has the interface build
//! the portrait of the person type its icon mode names, which makes a
//! person of that type and removes it at once when nobody of it is on the
//! lot (`Machine::dialog_portrait`). Synthetic; no game data.

use crate::create_person::visitors;
use crate::factory::WIDGET;
use crate::support::*;

mod bmp_2002;
mod builds;
mod dialog_text;
mod local_tokens;
mod view_centre;

use builds::person_data;
use dialog_text::{LAMP_NAMES, WIDGET_NAMES, name, name_widget, set_message, text_dialog};

/// Dialog (opcode 36).
const DIALOG: u16 = 36;

/// Runs, as the lamp's tree 4096 with stack object `stack_object`, a
/// one-button dialog that only informs (operand 7 bit 0) with icon mode
/// `mode` (operand 7 bits 1 to 3).
fn inform(fx: &mut Fixture, mode: u8, stack_object: i16) -> Result<bool, sims_vm::Fault> {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            DIALOG,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 1 | mode << 1],
        )]),
    );
    fx.run_with(LAMP, 4096, stack_object, &[], 1000)
}

/// The lot without its dialog records, portraits and frame storage: what
/// a dialog that builds no portrait leaves as it was.
fn rest(fx: &Fixture) -> [u8; 32] {
    let mut world = fx.world.clone();
    world.dialogs.records.clear();
    world.portraits.clear();
    world.dirty_portraits.clear();
    world.saved_portraits.clear();
    hash_without_frames(&world)
}

/// [`rest`] after the same dialog run with icon mode 1, which shows no
/// portrait, on a copy of the lot.
fn as_with_no_portrait(fx: &Fixture, stack_object: i16) -> [u8; 32] {
    let mut copy = Fixture {
        program: fx.program.clone(),
        catalog: fx.catalog.clone(),
        world: fx.world.clone(),
        stream: fx.stream,
    };
    assert_eq!(inform(&mut copy, 1, stack_object), Ok(true));
    rest(&copy)
}

/// [`inform`] with the house view's centre at `centre`.
fn inform_from(
    fx: &mut Fixture,
    mode: u8,
    stack_object: i16,
    centre: Option<[i8; 2]>,
) -> Result<bool, sims_vm::Fault> {
    inform_hearing(fx, mode, stack_object, centre, &Default::default())
}

/// [`inform_from`], with the sounds played going to `sounds`.
fn inform_hearing(
    fx: &mut Fixture,
    mode: u8,
    stack_object: i16,
    centre: Option<[i8; 2]>,
    sounds: &std::cell::RefCell<Vec<sims_vm::SoundEvent>>,
) -> Result<bool, sims_vm::Fault> {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            DIALOG,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 1 | mode << 1],
        )]),
    );
    let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.view_centre = centre;
    interpreter.sounds = Some(sounds);
    interpreter.run_tree(&mut fx.world, LAMP, 4096, stack_object, &[], 1000)
}

/// The fixture's lot, 6 tiles wide, with the tiles whose first
/// coordinate is below 3 outdoors (room 2) and the rest an indoor room
/// nobody is in (1); the last neighbor record's person is of kind 0
/// (word 65).
pub(crate) fn indoors_and_out(fx: &mut Fixture) {
    let record = fx.world.neighbors.slots.len();
    fx.world.neighbors.slots[record - 1].as_mut().unwrap().data[65] = 0;
    fx.world.rooms.rooms.clear();
    fx.world
        .rooms
        .rooms
        .insert(1, sims_sim::rooms::Room::default());
    fx.world.rooms.rooms.insert(
        2,
        sims_sim::rooms::Room {
            outdoors: true,
            ..Default::default()
        },
    );
    for a in 0..64 {
        for b in 0..64 {
            fx.world.rooms.map[0][a * 64 + b] = if a < 3 { 2 } else { 1 };
        }
    }
}
