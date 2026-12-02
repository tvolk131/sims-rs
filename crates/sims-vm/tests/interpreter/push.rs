//! Push Interaction (primitive 13, 0x44cd2b): a script queues an
//! interaction of an object on the person in its stack object.
//! Synthetic; no game data.

use crate::support::*;
use sims_formats::behavior::{Interaction, InteractionTable};
use sims_vm::Status;

mod at_once;
mod entry_strings;
mod idle_for_input;
mod joining;
mod menus;
mod queue;

use idle_for_input::temp_writing_check;

/// The lamp's interaction table (definition word 7, which counts up from
/// 1000 in the synthetic definitions).
const TABLE: u16 = 1007;
/// The lamp's action tree for its entries.
const ACTION: u16 = 4200;

fn entry(menu: u32, flags: u32) -> Interaction {
    Interaction {
        action: ACTION,
        test: 0,
        string_index: menu,
        flags,
        autonomy: 50,
        attenuation_code: 0,
        attenuation: 0.25,
        joining_index: -1,
        motives: Vec::new(),
        flags2: 0,
    }
}

/// A lot whose lamp has menu 3 (flag 0x100) and menu 4 (flag 4, runs at
/// once), and whose tree 4096 is one Push Interaction with `operands`.
/// The Sim is a resident whose running action has priority 7.
fn lot(operands: [u8; 8]) -> Fixture {
    let mut fx = Fixture::new();
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(13, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .interactions
        .insert(
            TABLE,
            Some(InteractionTable {
                version: 7,
                interactions: vec![entry(3, 0x100), entry(4, 4)],
            }),
        );
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[32] = 0;
    person.data[33] = 7;
    person.queue.clear();
    fx
}

/// Runs the lamp's tree with the Sim as stack object and `args` as its
/// parameters.
fn push(fx: &mut Fixture, args: &[i16]) -> Result<bool, sims_vm::Fault> {
    fx.run_with(LAMP, 4096, SIM as i16, args, 1000)
}

/// The numbers and flags of the Sim's queued actions.
fn queued(fx: &Fixture) -> Vec<(i32, u32)> {
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    queue.iter().map(|a| (a.uid, a.flags)).collect()
}

/// The lot with an adult resident Sim, not a pet, and the lamp's table
/// set to `entries`.
fn menu_lot(entries: Vec<Interaction>) -> Fixture {
    let mut fx = lot([0; 8]);
    let person = fx.sim_mut().person.as_mut().unwrap();
    (person.data[73], person.data[58], person.data[65]) = (0, 30, 0);
    let table = fx
        .program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .interactions
        .get_mut(&TABLE)
        .unwrap()
        .as_mut()
        .unwrap();
    table.interactions = entries;
    fx
}

pub(crate) fn with_test(menu: u32, flags: u32, test: u16) -> Interaction {
    Interaction {
        test,
        ..entry(menu, flags)
    }
}

/// Add/Change Action String's operands: string `index` (from 1) of the
/// string table 300.
pub(crate) fn action_string(index: u8) -> [u8; 8] {
    let mut operands = [0; 8];
    operands[..2].copy_from_slice(&300u16.to_le_bytes());
    operands[4] = index;
    operands
}

/// A menu lot whose lamp's file has string table 300 with `strings`.
pub(crate) fn named_menu_lot(entries: Vec<Interaction>, strings: &[&str]) -> Fixture {
    let mut fx = menu_lot(entries);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .insert(300, strings.iter().map(|s| s.to_string()).collect());
    fx
}
