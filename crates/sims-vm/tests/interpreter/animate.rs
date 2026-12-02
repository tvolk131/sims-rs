//! Animate Sim (opcode 44, 0x58950b), Look Towards (opcode 22,
//! 0x45a98e) and a person's animator tick (0x58dc72). Synthetic; no game
//! data.

use crate::support::*;
use sims_content::{Clip, Event, Profile, Track};
use sims_core::F32;
use sims_formats::saved_objects::Accessory;
use sims_sim::animator::{Base, LOADED, Layer, UNSET};
use sims_sim::motives::{Curve, Rates, Tuning};
use sims_vm::{Interpreter, Status};

mod animate_and_look;
mod animator_tick;
mod draws_and_postures;
mod fallbacks;
mod routes;
mod take_off;

use animate_and_look::{layer, sim_definition};
pub(crate) use animator_tick::{standing, tick, track, tuning};
use draws_and_postures::name_standing_clip;
use routes::flat_lot;
pub(crate) use routes::{facing_along, name_clip, routed};

/// The clip every test plays: 100 ms over 4 frames, one motion, no
/// events.
pub(crate) const CLIP: &str = "test-clip";
pub(crate) const SKILL: &str = "test-skill";
pub(crate) const HUNDRED: u32 = 0x42c8_0000;
/// The lot tick count the tests start at: the animator's clock reads
/// 50 per tick.
const TICKS: u32 = 10;

/// Animate Sim operands: the clip's number, where its name is listed,
/// the flags, the number of numbered events and the local to store in.
fn animate(id: i16, source: u8, flags: u8, count: i8, local: u8) -> [u8; 8] {
    let [a, b] = id.to_le_bytes();
    [a, b, local, 0, source, flags, count as u8, 0]
}

/// The Sim runs tree 4096 of its file: one Animate Sim, true and false
/// both returning, with one argument.
fn sim_animates(operands: [u8; 8]) -> Fixture {
    let mut fx = Fixture::new();
    fx.world.ticks = TICKS;
    fx.add(
        SIM_FILE,
        4096,
        shaped(
            0x8002,
            0,
            1,
            2,
            vec![ins(44, RETURN_TRUE, RETURN_FALSE, operands)],
        ),
    );
    // Clip number 1 of the global file's adult table (the fixture's Sim
    // is 174 by person word 58).
    fx.program
        .libraries
        .get_mut(&GLOBAL)
        .unwrap()
        .strings
        .insert(156, vec![String::new(), CLIP.into(), String::new()]);
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 1,
            tracks: Vec::new(),
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    fx.program.animations.insert_samples(SKILL);
    fx.world.types.insert(8, SIM_GUID);
    // The animator the load leaves is to read the person's appearance
    // again, which the first clip does. This profile changes only person
    // words 22 and 23.
    fx.program
        .people
        .profiles
        .insert(SIM_GUID, Profile::default());
    fx.thread(SIM, 4096, &[-7]);
    fx.sim_mut().stack[0].locals = vec![0, 0].into();
    fx
}

fn turn(fx: &mut Fixture) -> Result<Status, sims_vm::Fault> {
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.turn(&mut fx.world, SIM, 100)
}

fn unsupported(result: Result<Status, sims_vm::Fault>) -> String {
    match result {
        Err(fault) => match fault.trap.into_kind() {
            sims_vm::TrapKind::Unsupported(message) => message,
            other => panic!("{other:?}"),
        },
        Ok(status) => panic!("{status:?}"),
    }
}

/// The person plays a clip, in its foreground layer, with one timed event
/// `key` = `value` due at the first tick's clock.
fn playing_an_event(fx: &mut Fixture, key: &str, value: &str) {
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 1,
            tracks: vec![track(&[(0, &[(key, value)])])],
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    let mut foreground = Layer::start(CLIP, F32::from_bits(HUNDRED), 4, true, 1, false, 500);
    foreground.priority = 10;
    fx.world.animators.insert(
        SIM,
        sims_sim::animator::Animator {
            foreground: Some(foreground),
            ..LOADED
        },
    );
}
