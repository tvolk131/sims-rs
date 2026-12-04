//! Primitives: the instructions below opcode 256, built into the
//! interpreter. Each returns which branch to take. A primitive with no
//! implementation fails with [`crate::TrapKind::Unimplemented`], which names it.

pub(crate) mod action_string;
mod animate;
pub(crate) mod budget;
mod burn;
pub(crate) mod change_suit;
mod create;
mod debug;
pub(crate) mod dialog;
mod direction;
pub(crate) mod distance;
mod drop;
mod drop_onto;
mod events;
mod expression;
mod find_best_object;
mod find_location;
mod found_action;
mod generic;
mod go_to_slot;
mod grab;
mod headline;
mod idle;
mod in_way;
mod interacting;
mod inventory;
mod look_towards;
mod make_character;
mod motive_change;
mod named_tree;
mod notify;
mod object_type;
mod push;
mod random;
mod reach;
mod refresh;
mod relationship;
mod remove;
mod run_functional_tree;
mod set_to_next;
mod sleep;
mod snap;
mod sound;
mod special_effect;
pub(crate) mod ui_effect;
mod worst_motives;

pub(crate) use distance::distance;

use crate::fault::Trap;
use crate::interpreter::{Flow, Machine};
use sims_formats::behavior::Instruction;

/// Primitive names, by opcode. Names the old prototype dispatched on are
/// confirmed by its behavior (legacy-final:crates/sims-vm/src/lib.rs:1130-1350,
/// 1528); the rest follow the community's SimAntics references and only
/// label messages.
const NAMES: [&str; 52] = [
    "Sleep",
    "Generic Sims Call",
    "Expression",
    "Find Best Interaction",
    "Grab",
    "Drop",
    "Change Suit/Accessory",
    "Refresh",
    "Random Number",
    "Burn",
    "Tutorial",
    "Get Distance To",
    "Get Direction To",
    "Push Interaction",
    "Find Best Object for Function",
    "Breakpoint",
    "Find Location For",
    "Idle For Input",
    "Remove Object Instance",
    "Make New Character",
    "Run Functional Tree",
    "Show String",
    "Look Towards",
    "Play Sound Event",
    "Old Relationship",
    "Alter Budget",
    "Relationship",
    "Go To Relative Position",
    "Run Tree By Name",
    "Set Motive Change",
    "Gosub Found Action",
    "Set To Next",
    "Test Object Type",
    "Find 5 Worst Motives",
    "UI Effect",
    "Special Effect",
    "Dialog",
    "Test Sim Interacting With",
    "unknown",
    "unknown",
    "unknown",
    "Set Balloon/Headline",
    "Create New Object Instance",
    "Drop Onto",
    "Animate Sim",
    "Go To Routing Slot",
    "Snap",
    "Reach",
    "Stop All Sounds",
    "Notify Stack Object out of Idle",
    "Add/Change Action String",
    "Manage Inventory",
];

/// A primitive's name, for messages.
pub fn primitive_name(opcode: u16) -> &'static str {
    NAMES
        .get(usize::from(opcode))
        .copied()
        .unwrap_or("unnamed primitive")
}

impl Machine<'_, '_> {
    /// Runs a primitive and returns its branch, or that it yields.
    pub(crate) fn primitive(&mut self, instruction: &Instruction) -> Result<Flow, Trap> {
        let operands = &instruction.operands;
        Ok(match instruction.opcode {
            0 => self.sleep(operands)?,
            1 => self.generic_call_flow(operands)?,
            2 => self.expression(operands)?.into(),
            3 => self.find_best_interaction()?,
            4 => self.grab()?.into(),
            5 => self.drop_held()?.into(),
            6 => self.change_suit(operands)?.into(),
            7 => self.refresh(operands)?.into(),
            8 => self.random(operands)?.into(),
            9 => self.burn(operands)?.into(),
            10 => self.own_events(operands)?.into(),
            11 => self.get_distance_to(operands)?.into(),
            12 => self.get_direction_to(operands)?.into(),
            13 => self.push_interaction(operands)?.into(),
            14 => self.find_best_object(operands)?.into(),
            15 => self.breakpoint(operands)?.into(),
            16 => self.find_location(operands)?.into(),
            17 => self.idle_for_input(operands)?,
            18 => self.remove(operands)?,
            19 => self.make_new_character(operands)?.into(),
            20 => self.run_functional_tree(operands)?,
            21 => self.show_string().into(),
            22 => self.look_towards(operands)?,
            23 => self.play_sound(operands)?.into(),
            24 => self.old_relationship(operands)?.into(),
            25 => self.alter_budget(operands)?.into(),
            26 => self.relationship(operands)?.into(),
            27 => self.go_to_relative(operands)?,
            28 => self.run_named_tree(operands)?,
            29 => self.set_motive_change(operands)?.into(),
            30 => self.gosub_found_action()?,
            31 => self.set_to_next(operands)?.into(),
            41 => self.set_headline(operands)?.into(),
            42 => self.create_object(operands)?.into(),
            43 => self.drop_onto(operands)?.into(),
            44 => self.animate_sim(operands)?,
            45 => self.go_to_slot(operands)?,
            46 => self.snap(operands)?.into(),
            47 => self.reach(operands)?,
            48 => self.stop_all_sounds(operands)?.into(),
            32 => self.test_object_type(operands)?.into(),
            33 => self.find_worst_motives(operands)?.into(),
            34 => self.ui_effect(operands)?.into(),
            35 => self.special_effect(operands)?,
            36 => self.dialog(operands)?,
            37 => self.sim_interacting_with(operands)?.into(),
            49 => self.notify()?.into(),
            50 => self.action_string(operands)?.into(),
            51 => self.manage_inventory(operands)?.into(),
            opcode => return Err(Trap::unimplemented(opcode)),
        })
    }
}
