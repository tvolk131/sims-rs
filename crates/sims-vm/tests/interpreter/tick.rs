//! Ticks: the lot update, the scheduler's pass, an object's and a
//! person's tick, the registry's pass at the end of the update, and the
//! Dialog primitive the registry answers. Synthetic; no game data.

use crate::support::*;
use sims_core::F32;
use sims_sim::motives::{Curve, Rates, Tuning};
use sims_sim::{Dialog, HouseUsage, PersonTick, Usage};
use sims_vm::play::{Play, Recovery};
use sims_vm::{
    Answer, Answers, CALL_NEIGHBOR_CANCELLED, Interpreter, Player, ScriptedPlayer, Shown,
    ShownSpecialPanel, SoundEvent, SpecialPanelRequest, SpecialPanelResponse, SpecialPanels,
    TickError, UiEffectEvent, Update,
};
use std::cell::RefCell;
use std::collections::BTreeMap;

mod clock;
mod dialogs;
mod forced_removal;
mod non_modal;
mod passes;
mod play_mode;
mod removal_repairs;
mod special_dialogs;

use play_mode::play_update;
use special_dialogs::update_with_panels;

/// Dialog (opcode 36) operands of `kind`, waiting for an answer, with the
/// temp a three-button dialog writes in bits 4 to 6 of operand 7.
fn dialog(kind: u8, temp: u8) -> [u8; 8] {
    [0, 0, 0, 0, 0, kind, 0, temp << 4]
}

pub fn tuning() -> Tuning {
    let rates = || Rates::from_lookup(0, |_| None);
    let curve = |motive| Curve::parse(motive, "(-100;1)(100;1)", 8);
    Tuning {
        rates: [rates(), rates(), rates()],
        adult_mood: vec![curve(7)],
        child_mood: vec![curve(7)],
    }
}

/// A lot whose clock reads 0:00:00 and whose scheduler runs every object.
/// The lamp (flags 1, no countdown) runs `tree`. The Sim is selected and
/// sleeps; it is a visitor, so no lot service is asked of it, and its
/// motives do not decay.
fn lot(tree: sims_formats::behavior::Behavior) -> Fixture {
    let mut fx = Fixture::new();
    fx.world.globals = vec![0; 64];
    fx.world.ticks = 1;
    fx.add(LAMP_FILE, 4096, tree);
    fx.add(SIM_FILE, 4096, sleeper());
    fx.world.types.insert(8, SIM_GUID);
    fx.lamp_mut().registry_word = Some(0x0001_ffff);
    fx.lamp_mut().data[25] = 0;
    fx.thread(LAMP, 4096, &[5, 0, 0, 0]);
    let sim = fx.sim_mut();
    sim.registry_word = Some(0x0001_ffff);
    sim.selected = true;
    sim.data[25] = 0;
    sim.data[29] = -5;
    sim.data[34] = 0;
    // Its hands are empty, so its animator chooses no carry clip.
    sim.slots[1].object = 0;
    let person = sim.person.as_mut().unwrap();
    person.data[1] = 0;
    person.data[29] = 1;
    person.data[32] = 1;
    fx.thread(SIM, 4096, &[100]);
    fx
}

fn update(fx: &mut Fixture, player: &mut dyn Player) -> Result<Update, TickError> {
    let tuning = tuning();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.lot_update(&mut fx.world, &tuning, player)
}

fn answers(list: &[u8]) -> Answers {
    Answers::choices(list)
}

/// A lamp that asks a dialog of `kind` and stores 1 in data word 0 on the
/// true branch and 2 on the false one, then sleeps.
fn asking(kind: u8, temp: u8) -> sims_formats::behavior::Behavior {
    tree(vec![
        ins(36, 1, 2, dialog(kind, temp)),
        assign(scope::MY_DATA, 0, scope::LITERAL, 1, 3),
        assign(scope::MY_DATA, 0, scope::LITERAL, 2, 3),
        ins(0, 3, 3, [0, 0, 0, 0, 0, 0, 0, 0]),
    ])
}
