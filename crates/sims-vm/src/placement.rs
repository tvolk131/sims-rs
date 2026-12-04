//! Where objects stand: taking an object off the lot and putting it on a
//! tile or into another object.
//!
//! The lot keeps three things in step:
//!
//! - **The object grid** of each level (lot arrays 3 and 103): for each
//!   tile, the ID of the first object standing on it.
//! - **Each object's slots.** Slot 0 names the next object on the same
//!   tile, or in the same slot of the same container. The others name the
//!   objects it holds.
//! - **Each object's link words.** Data word 26 is the object before it:
//!   the one whose slot names it. Data word 14 is the number of that slot,
//!   or -1 for the first object of a tile. Data words 2 and 3 are the
//!   container and its slot as scripts count them, one less than the slot
//!   number, or 0 and -1.
//!
//! [`Interpreter::take_off`] is the original's "remove from lot" (0x433125)
//! and [`Interpreter::put`] its "set object" (0x433340). A multi-tile
//! object does both for every tile of its group (0x422d86, 0x422c2f). Both
//! run the object's callbacks: function 10 before it leaves, function 9
//! once it stands, function 6 when the walls around it changed, and
//! function 9 of whatever it sits in or beside. [`move_tree`](crate::Interpreter::move_tree) is the part
//! that writes positions (0x433e50).
//!
//! Ported from the old prototype's `Operation` and `Group`
//! (legacy-final:crates/sims-sim/src/lot_placement.rs), `Links` and `Cursor`
//! (legacy-final:crates/sims-sim/src/lot_links.rs), `Adjacency`
//! (legacy-final:crates/sims-sim/src/lot_adjacency.rs), `plan_position`
//! (legacy-final:crates/sims-sim/src/lot_loading.rs), `footprint`
//! (legacy-final:crates/sims-sim/src/spatial.rs) and `placement` and
//! `update_offsets` (legacy-final:crates/sims-vm/src/multitile.rs). The
//! prototype compared each with the original's code run alone.
//! `docs/decisions/` says what a trace of the running game confirms.
//!
//! Not modeled, being presentation: the redrawing an object asks for as it
//! moves, its shadow, and the lighting around a light source.

use crate::fault::{Fault, Trap};
use crate::interpreter::Interpreter;
use crate::load::INDICATORS;

/// Search rules used by `0x4e96dd` (`0x4347d1` defaults).
pub(crate) const PORTRAIT_SEARCH_RULES: Rules = Rules {
    same_room: true,
    empty: true,
    unmarked: false,
};

/// Placement strategy for `0x4e9652` temporary portrait persons.
pub(crate) enum PortraitPutPlan {
    /// No valid tile found (`0x4e96e4` → `0x4e9706`): remove unput.
    NoTile,
    /// Tile-independent fast path already ran `placed_from_outside`.
    FastPlaced,
    /// Exact tile known (`view_centre` given or unique reachable tile): run
    /// `put_person(world, id, pos, 1)` directly.
    Exact([i32; 2]),
    /// Multiple reachable tiles with unset `view_centre` and a tile-sensitive
    /// hook: verify invariance across all candidates.
    Candidates(Vec<[i32; 2]>),
    /// Unset `view_centre` with a state-changing overlap callback during the
    /// search (`0x433a1a` / `0x433a35`): run the real search + put + render +
    /// remove sequence from every interior camera start and keep the result
    /// iff every start yields identical post-removal state; otherwise report
    /// `reason`.
    Starts {
        starts: Vec<[i32; 2]>,
        reason: String,
    },
}
use crate::program::DEFINITION_WORDS;
use crate::visits::function;
use sims_sim::World;
use sims_sim::animator::{Animator, HeldPose, Layer};
use std::collections::BTreeSet;

mod links;
mod moves;
mod portal_walls;
pub(crate) use portal_walls::{Definitions, exact_portal_take_off, plan_portal_take_off};
mod portrait;
mod query;
mod redraw;
mod removal;
mod standing;
mod stars;
#[cfg(test)]
pub(crate) mod tests;
mod turn;

pub(crate) use links::{
    LEVEL_GRIDS, adopted_star_pools, capture, container, head, off_lot, on_lot, relink_after_reset,
    unlink_for_reset, unlink_off_lot,
};
use links::{
    capture_raw, datum, missing, position, read_head, registered, relink, set_datum, slot, tile,
    tile_inside_lot,
};
// Only `portrait` and the tests call it; the re-export keeps its
// `crate::placement` path.
#[allow(unused_imports)]
pub(crate) use portrait::portrait_start;
pub(crate) use redraw::{head_slot_redraw, reads_no_animator};
use standing::footprint;
pub(crate) use standing::{Cursor, first_kept_on, first_on, on_tile, standing_on, stands_on_lot};
use turn::forward;
pub(crate) use turn::{is_fence, step, wall_sides};

mod dynamic;
pub(crate) use dynamic::unlink_tile_force;
mod find;
pub(crate) use find::Rules;
pub(crate) use find::{Refusal, closed_directions, pool_tile, tile_flags};

/// A person's own tick while its thread runs: the person, and the
/// animator refresh its taking itself off the lot left pending
/// ([`Interpreter::take_self_off`]).
#[derive(Debug, Clone)]
pub(crate) struct Refreshing {
    pub person: u16,
    pub pending: Option<Pending>,
    /// Whether a step is running both ways with the refresh taken out
    /// (`crate::both_ways`).
    pub both_ways: bool,
}

/// A person's animator refresh at its taking itself off the lot, worked
/// out then (`Interpreter::refresh_at_take_off`): the animator and base
/// layer the take-off left, and those the refresh would have left
/// instead. The refresh writes nothing else.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pending {
    pub left: Kept,
    pub refreshed: Kept,
}

/// A person's animator, base layer, the bones its skin has moved
/// ([`World::translated_bones`]) and the pose the load left in it
/// ([`World::held_poses`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    pub animator: Option<Animator>,
    pub base: Option<Layer>,
    pub translated: Option<BTreeSet<String>>,
    pub held: Option<HeldPose>,
}

impl Kept {
    pub(crate) fn of(world: &World, id: u16) -> Self {
        Self {
            animator: world.animators.get(&id).cloned(),
            base: world.base_layers.get(&id).cloned(),
            translated: world.translated_bones.get(&id).cloned(),
            held: world.held_poses.get(&id).cloned(),
        }
    }

    /// Puts them back as person `id`'s.
    pub(crate) fn restore(&self, world: &mut World, id: u16) {
        match &self.animator {
            Some(a) => world.animators.insert(id, a.clone()),
            None => world.animators.remove(&id),
        };
        match &self.base {
            Some(layer) => world.base_layers.insert(id, layer.clone()),
            None => world.base_layers.remove(&id),
        };
        match &self.translated {
            Some(bones) => world.translated_bones.insert(id, bones.clone()),
            None => world.translated_bones.remove(&id),
        };
        match &self.held {
            Some(held) => world.held_poses.insert(id, held.clone()),
            None => world.held_poses.remove(&id),
        };
    }
}

/// The side of the lot's arrays.
const FULL: i32 = 64;

/// The Superstar star marker (`StarBob.iff`) the interface keeps a pool of
/// for non-selected famous Sims (person word 81 >= 10; 0x446356, 0x447a82,
/// 0x448307).
pub(crate) const STAR_MARKER: u32 = 0xE933_7020;

/// Superstar expansion bit in `[0x6e48bc] + 0x66` (`Program::expansions`),
/// checked before creating or placing star markers (0x44639f, 0x446bf4,
/// 0x447a36).
pub(crate) const EXPANSION_SUPERSTAR: u16 = 0x40;

/// A container entry in a definition's SLOT list.
const CONTAINER_SLOT: u16 = 0;
/// The object grids of the two levels.
const GRIDS: [u16; 2] = [3, 103];
/// The tile flags of the two levels.
const FLAGS: [u16; 2] = [8, 108];
/// An object's type: a door, whose tiles the factory makes as portals
/// (0x440a91).
const DOOR: i16 = 8;

/// The tile flag a door or window sets on the tile it stands on (0x4330d7).
pub(crate) const PORTAL_TILE: u8 = 8;

/// Data words.
mod data {
    pub const FACING: usize = 1;
    pub const CONTAINER: usize = 2;
    pub const CONTAINER_SLOT: usize = 3;
    pub const WALLS: usize = 5;
    pub const LIGHTS_ROOM: usize = 7;
    pub const FLAGS: usize = 8;
    pub const SLOT: usize = 14;
    /// The eighths a group turns by at each step (object +0x78).
    pub const TURN_STEP: usize = 23;
    pub const BEFORE: usize = 26;
    pub const ROOM: usize = 29;
    pub const FLAGS_2: usize = 40;
}

/// Definition words.
mod word {
    pub const TYPE: usize = 9;
    pub const GROUP: usize = 10;
    pub const SIZE: usize = 0x86 / 2;
    pub const PORTAL: usize = 0x8a / 2;
    pub const INSETS: usize = 0x9a / 2;
}

/// Callbacks placement asks about without running them here.
pub(crate) const SEAT: usize = 26;
/// The callback the removal asks before it takes an object off (0x433148).
const BEFORE_REMOVAL: usize = 10;
const SEAT_CHANGED: usize = 25;
pub(crate) const WALLS_CHANGED: usize = 6;

/// Where an object is, or is to go (0x4325b5, 0x432844).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    /// Whether the position is on the lot's tiles.
    pub on_lot: bool,
    /// The first two coordinates of the position.
    pub position: [i32; 2],
    pub container: Option<u16>,
    /// The container's slot as scripts count it, or -1.
    pub slot: i32,
    pub level: i32,
}

const NOWHERE: Place = Place {
    on_lot: false,
    position: [0, 0],
    container: None,
    slot: -1,
    level: 1,
};

/// Off the lot.
const OFF_LOT: [i32; 3] = [-16, -16, 1];
