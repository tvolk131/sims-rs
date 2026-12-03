//! A person's animator tick (virtual function 0x50, 0x58dc72), as far as
//! the simulation reads it.
//!
//! The person's tick (0x45cc8c) calls this after the decay and before the
//! room. In order:
//!
//! 1. The clock (0x585483, [`Animator::clock_at`]) is read and kept
//!    (+0xb4). It comes from the lot's tick count (virtual function 0x38
//!    of the lot), not from the tick the person's tick is given: the
//!    person's first tick, which a new person gets with tick 0 while it
//!    is made, reads the current tick count.
//! 2. A blend layer (+0x10) with no weight is removed. Nothing ported
//!    fills that slot, so it is always empty here.
//! 3. The carry clip is chosen (0x5903a3). Unless a script's carry clip
//!    plays (+0x1a8 is 6), or a clip that picks something up plays
//!    (+0x1a4), the person carries something when its first contained
//!    slot holds an object (0x589fce); then the carry clip is 0, else -1.
//!    A change clears the carry slot at once, and a change to clip 0
//!    starts the posture's clip 0x26 there, forward, to stop at its end,
//!    at priority 10 ([`Interpreter::start_carry`]). The layer is updated
//!    with the skin's others in the tail.
//! 4. The base layer is brought up to date (virtual function 0x58,
//!    0x590430): a posture other than the one it was started for clears
//!    it; then, unless the definition's word 102 has bit 2 set, or the
//!    layer is there and the person's kind (word 65) is at most 1, the
//!    posture is noted and, for postures 0 to 2, the posture's clip
//!    started: the posture's clip 3, 1 or 2 by the count of
//!    [`Interpreter::posture_clip`]. Starting it first looks the clip up
//!    (virtual function 0xf4, 0x592625), which reads the person's
//!    appearance again if the animator says so
//!    ([`Animator::profile_stale`]); then the clip goes into the base slot
//!    (0x592726) to repeat at priority -10, which marks the skin's layers
//!    changed; its playback is kept in [`World::base_layers`] and updated
//!    with the skin's others in the tail, timed events included. A
//!    posture whose clip has no name (0x59db2f gives none) starts nothing
//!    and leaves the slot as it was (0x5904af), to be tried again on the
//!    next tick. A name no file holds fails ([`Interpreter::start_base`]).
//! 5. The speed moves towards the speed wanted (0x588fa0) by at most 0.2
//!    up; down it moves at once.
//! 6. An animator whose person stands off the lot (0x422632) does nothing
//!    more before the tail.
//! 7. By state (the jump table at 0x58faa2): in state 0, a clip that
//!    follows the animator's speed takes it (0x598636), keeping its
//!    direction. In state 3, an animator not placed yet places itself on
//!    its person's tile (virtual function 0x60, 0x592132); one placed
//!    puts both directions into 0 to 8 and, arrived and facing the way it
//!    should, notes the route's end (0x188: 0 stays 0; -1, 2 and 3 become
//!    2); otherwise it turns, steps sideways or is put at its destination
//!    ([`Interpreter::stand`]). In states 1 and 2 a clip still playing is
//!    cleared and the base layer started again, unless person word 78
//!    holds it in state 1 (0x58f0eb, 0x58f12e; [`Interpreter::seated`]).
//!    State 4 turns ([`turn`]), 5 steps sideways ([`sidestep_step`]), 6
//!    and 11 start a walk ([`Interpreter::stop_walk`]), 7 plays the stop of
//!    a person whose word 64 is set ([`stop_backward`]), 8 only sets the
//!    walk flag, 9 and 10 follow the route ([`Interpreter::follow`]) and 12
//!    waits for a clip that may not be interrupted ([`hold`]). Any other
//!    state goes to the tail (0x58dd73).
//! 8. The tail: the skin's layers are updated once at the clock, in the
//!    skin's order: by priority, which a changed skin sorts its layers by
//!    first (0x5991fd), then [`Animator::carry_first`] (0x5992b3, from
//!    0x5a0ef5 or
//!    from 0x58f8bf: the second call finds the skin updated at the same
//!    clock and does nothing), the animator places
//!    itself if it has not, and the head takes its step, measures where
//!    it and its target are and takes its turn off again (0x590768,
//!    0x5904d2, 0x590b27; see `crate::head`).
//!
//! Left out as presentation, as far as the original's code shows: the
//! draw state (0x434101 with 0, at 0x58f873), the face (0x58faf6), the
//! pose as kept (0x5994c3, 0x5a15bc; it is worked out when the head needs
//! it), what the head slot's object follows (the tail of 0x58dc72,
//! 0x58f8f1 to 0x58fa91), and the anchor fields (+0x18 to +0x28). A
//! static sweep of the direct calls finds that the face writes only
//! +0x250, +0x254 and the skin's face list, which the draw reads (a
//! change asks only that the skin's update pose, 0x58f898); that the
//! anchor fields are read only behind byte 0x6f6d70 (0x58dc9b, 0x58f756
//! to 0x58f7ee), which nothing writes; and that the draw state writes
//! only draw fields (+0x154, +0x158, +0x15c) and draws from no random
//! stream. Kept: the draw state's climb (0x4325b5) also sets data word
//! 14 to -1 on an outermost object whose word 14 is 0 (0x43264c), which
//! is done here only when links are captured (`crate::placement::links`);
//! a person in the head slot would have its own animator ticked again
//! (its graphic is its animator, 0x58fa7f), and an object with no
//! graphic of its own (+0x120 of 0) is read through null when the entry
//! names a bone (0x58fa3d). The port does neither.
//!
//! A person that takes itself off the lot during its own tick (Find
//! Location, [`Interpreter::take_self_off`]) has its animator refreshed
//! there if the house view drew it (0x58da12, animator byte +0x109): a
//! small tick of the clock, the skin forced, the place and the head.
//! Whether the view drew it is not kept, so the take-off checks that the
//! refresh would write nothing but the animator and its base layer
//! ([`Interpreter::refresh_at_take_off`]), and the animator's tick that
//! the refresh then the tick reach what the tick alone does
//! ([`Interpreter::tick_animator_after_take_off`]); anything else fails.
//!
//! The person's tick passes the animator a flag (byte 0x6e48c0 is 0)
//! that picks which skin routine runs first (0x5a0ffd or 0x5a0ef5); either
//! way the layers are updated once, and which routine ran changes only the
//! pose.

use crate::both_ways::{Cells, same_lot};
use crate::fault::Trap;
use crate::interpreter::Interpreter;
use crate::people::read_appearance_if_stale;
use crate::placement::{Kept, Pending, Place, on_lot, pool_tile};
use sims_core::{Ext, F32};
use sims_sim::World;
use sims_sim::animator::{Animator, Base, EPSILON, LOADED, Layer, UNSET};
use sims_sim::pose;
use std::cmp::Ordering;

mod base;
mod data;
mod follow;
#[cfg(test)]
mod tests;
mod tick;
mod turns;
mod walk;

use base::heading;
pub(crate) use base::{carry_first, clear_base};
pub(crate) use data::Footfalls;
pub use data::snap_to_path;
use data::{anchor_event, at_least, datum, direction_word, person_word, set_datum, wrap};
pub(crate) use follow::ask_stop;
use follow::{hold, stop_backward};
pub(crate) use tick::{place, wanted_rate};
use turns::{sidestep_step, stand_at_turn_end, turn};

// Only `follow` and the tests call these now; the re-export keeps their `crate::animator`
// paths.
#[allow(unused_imports)]
pub(crate) use follow::{slow_down, stop_route};

/// Person data words.
const POSTURE: usize = 0;
const KIND: usize = 65;
/// Object data words.
const DIRECTION: usize = 1;
/// The word 0x588fa0 tests for 1 (object +0x6c).
const PACE: usize = 17;
/// The priority of the base slot's layer (0x5904c1, 0x58957e).
const BASE_PRIORITY: i32 = -10;
/// The definition word whose bit 2 keeps the base layer from starting
/// (definition +0xcc).
const DEFINITION_FLAGS: usize = 102;

/// How far the speed moves up per tick (0x6d07e8).
const STEP: F32 = F32::from_bits(0x3e4c_cccd);
/// The speed wanted, before its base (0x6d079c).
const WANTED: F32 = F32::from_bits(0x3f99_999a);
/// What the base is scaled by when it is at least 0 (0x6d07a0), or below
/// (0x6d07a4).
const SCALE: F32 = F32::from_bits(0x3e4c_cccd);
const SCALE_BELOW: F32 = F32::from_bits(0x3ecc_cccd);
/// Eight eighths of a turn (0x66f3c0, a double; 8 in either width).
const TURN: i32 = 8;

/// Outcome of [`Interpreter::route_result`] (`0x589d47`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteResult {
    /// `0`: stopped short of the path's end (or did not fit on arrival).
    Stopped,
    /// `1`: arrived at the path's end and was placed there.
    Arrived,
    /// `2`: still walking (`arrival` is `-1` or `1`).
    Moving,
}

/// What a state's code does next: the tail, or the code of the state it
/// set (0x58f089).
enum Next {
    Done,
    Again,
}

/// How many times one tick may go from state to state before it fails.
/// The original has no limit; the Goth house's first route goes from
/// state 3 to 9, to 3 and to 4.
const REDISPATCH: usize = 16;

/// The global tables of clip names (0x6f7698, filled by 0x59d860), by
/// their index there: 0 is string table 150, 1 the child's (151), 2 and 3
/// the adult's by sex (152, 153).
const NAMES: u16 = 150;
const CHILD_NAMES: u16 = 151;
const ADULT_NAMES: u16 = 152;
/// The tables for a person whose word 64 is set (in a pool, 0x58da12),
/// at indices 10 to 12 (0x59d974): the adult's by sex (158, 159), then
/// the child's (160).
const POOL_NAMES: u16 = 158;
const POOL_CHILD_NAMES: u16 = 160;
/// The type's own table of clip names, read first (0x457b84: STR# 0x96
/// of the definition's file).
const OWN_NAMES: u16 = 150;
/// Person words the name lookup reads (0x59db2f).
const AGE: usize = 58;
const SPECIAL: usize = 64;
/// Person word 78 (+0x628): while set, a sitting animator (state 1) keeps
/// its foreground clip (0x58f0f6).
const SEATED_HOLD: usize = 78;
/// The posture clip whose distance gives the walk's look-ahead (0x58831d,
/// virtual function 0x120 with 0x14).
const WALK: usize = 0x14;
/// The posture clip the animator carries with (0x5903fe).
const CARRY: usize = 0x26;
/// The largest turn made walking, for a person of kind above 1
/// (0x667454); otherwise it is 2 (0x6d07b4).
const SMALL_TURN: F32 = F32::from_bits(0x3f4c_cccd);
/// How far a walk turns per tick (0x6d07b8), and for a person of kind
/// above 1 (0x58ec99).
const STEER: F32 = F32::from_bits(0x3e4c_cccd);
const SMALL_STEER: F32 = F32::from_bits(0x3d69_78d5);
/// What a walk's step is worked out with (0x668390, 0x666a54): a third,
/// 16, and the animator's milliseconds per tick (virtual function 0x38,
/// 0x585502).
const THIRD: F32 = F32::from_bits(0x3eaa_aaab);
const SIXTEEN: F32 = F32::from_bits(0x4180_0000);
const TICK_MILLISECONDS: i32 = 42;
/// The route's end (+0x188) when the walk's next step is blocked
/// (0x58edeb, 0x58f682).
const BLOCKED: i32 = 3;
/// Bounds of the turn clips (0x6d07c4, 0x6d07c8; 3 is 0x6d07cc).
const TURN_HALF: F32 = F32::from_bits(0x3f00_0000);
const TURN_ONE_AND_HALF: F32 = F32::from_bits(0x3fc0_0000);
/// Layer end modes (layer +0x40): stop at the end, or repeat.
const STOP: i32 = 0;
const REPEAT: i32 = 1;
/// The posture's clips whose distances set how far a walk goes before it
/// stops (0x58831d: +0x1f8 from clip 0x13, +0x204 from clip 0x16, with
/// data word 17 set).
const STOP_WALK: usize = 0x13;
const STOP_RUN: usize = 0x16;
/// The stopping distance at the end of a path (0x6d07d8, or 0x6d07dc
/// with data word 17 set), and what it is scaled by (0x668654).
const STOP_DISTANCE: F32 = F32::from_bits(0x4000_0000);
const STOP_RUN_DISTANCE: F32 = F32::from_bits(0x4040_0000);
const STOP_SCALE: F32 = F32::from_bits(0x3fc0_0000);
/// Object data word 9: set, the end of a path stops at the stopping
/// distance (0x58e7c9).
const STOPS: usize = 9;
/// 0x666a28: the least share of the stride a stop fades the walk to.
const MIN_SHARE: F32 = F32::from_bits(0x3e4c_cccd);
/// 0x6d07d4: the least time, in milliseconds, a stop takes.
const MIN_STOP_TIME: i32 = 100;
/// The walk clip with data word 17 set (state 10).
const RUN: usize = 0x15;
/// Object data word 22, which the animator's scale writes (0x59209f).
const SCALE_WORD: usize = 22;

/// What state 6 works its direction's angle out with (0x666cbc,
/// 0x667430, 0x66742c): 6, 45 and 1/180.
const SIX: F32 = F32::from_bits(0x40c0_0000);
const FORTY_FIVE: F32 = F32::from_bits(0x4234_0000);
const DEGREE: F32 = F32::from_bits(0x3bb6_0b61);
/// The phase of clip 0x13 at which state 6 ends (0x672020).
const STOP_WALK_END: F32 = F32::from_bits(0x3f73_3333);

/// The bounds of state 3 (0x58df3d): the distance below which the
/// animator is put at its destination (0x6d07e4), and the distance from
/// which it turns with a clip rather than stepping sideways (0x6d07b0),
/// scaled for a person of kind above 1 by 0.2 (0x66d72c) and 1/12
/// (0x6693ec).
const SNAP: F32 = F32::from_bits(0x3f00_0000);
const SHORT: F32 = F32::from_bits(0x4046_6666);
const SMALL_SNAP: F32 = F32::from_bits(0x3e4c_cccd);
const SMALL_SHORT: F32 = F32::from_bits(0x3daa_aaab);
/// The posture's clips that step sideways, by sector of the angle to the
/// destination (the jump table at 0x58fad6).
const SIDESTEPS: [usize; 8] = [15, 13, 11, 12, 14, 16, 18, 17];
/// The least weight of a sidestep's clip (0x6d07e0), and the distance
/// below which it is used (0x668348, a double).
const SIDESTEP_LEAST_WEIGHT: F32 = F32::from_bits(0x3f00_0000);
const TENTH_DOUBLE: u64 = 0x3fb9_9999_9999_999a;
/// The bone whose motion gives a clip's root displacement (0x6c45b4,
/// compared exactly by 0x597832).
const ROOT_BONE: &str = "ROOT";

/// Constants of the animator's code.
const ONE: F32 = F32::from_bits(0x3f80_0000);
const HALF: F32 = F32::from_bits(0x3f00_0000);
const QUARTER: F32 = F32::from_bits(0x3e80_0000);
/// What a person of kind above 1 (a pet) turns at once within, in place
/// of [`QUARTER`] (0x667278, 0x58df7a).
const SIXTEENTH: F32 = F32::from_bits(0x3d80_0000);
const TWO: F32 = F32::from_bits(0x4000_0000);
const THREE: F32 = F32::from_bits(0x4040_0000);
const FOUR: F32 = F32::from_bits(0x4080_0000);
const EIGHT: F32 = F32::from_bits(0x4100_0000);
const PI: F32 = F32::from_bits(0x4049_0fdb);
const SCALE_UNIT: F32 = F32::from_bits(0x4380_0000);
/// 0.5 and 1.0 as doubles (0x667270, 0x667280).
const HALF_DOUBLE: u64 = 0x3fe0_0000_0000_0000;
const ONE_DOUBLE: u64 = 0x3ff0_0000_0000_0000;

/// Where state 6 carries a person (0x58e125): from `position` (the
/// direction third, in eighths of a turn) one clip's distance times a
/// third times 16 straight ahead, at the angle (direction + 6) times 45
/// times pi times 1/180.
///
/// The cosine is stored as a float first (`FCOS`, 0x58e1a0..0x58e1a2).
/// Rounded to a float, libm's value is the FPU's at every angle within
/// 32768 but one ([`Ext::cos`]), so for directions within about 41700
/// eighths. The sine stays in the register (`FSIN`, 0x58e1a5, 64 bits)
/// and is multiplied at single precision (0x58e1c2); here it is libm's
/// double (53 bits). The two products round alike unless the exact one
/// lies within about 2^-53 of its size of a float rounding midpoint.
/// Kept: the direction is a stored float the game does not bound (a
/// heading from an arc tangent, say), so no finite check covers it.
fn stop_walk_destination(position: [F32; 3], clip_distance: F32) -> [F32; 2] {
    let distance = ((clip_distance.ext() * THIRD.ext()).single() * SIXTEEN.ext()).single();
    let angle = ((((position[2].ext() + SIX.ext()).single() * FORTY_FIVE.ext()).single()
        * PI.ext())
    .single()
        * DEGREE.ext())
    .single()
    .to_f32();
    let cosine = Ext::cos(angle).single();
    let sine = Ext::sin(angle);
    [
        ((cosine * distance).single() + position[0].ext())
            .single()
            .to_f32(),
        ((sine * distance).single() + position[1].ext())
            .single()
            .to_f32(),
    ]
}

/// One tick of state 6 (0x58e1e4): while the clip's phase `t` is below
/// 0.95 (not a number counts as below), the point (1 - t) times `from`
/// plus t times `to`; None from 0.95 on, when the walk ends.
fn stop_walk_step(from: [F32; 2], to: [F32; 2], t: F32) -> Option<[F32; 2]> {
    let t = t.ext();
    if at_least(t, STOP_WALK_END.ext()) {
        return None;
    }
    let u = (ONE.ext() - t).single();
    let mix = |from: F32, to: F32| {
        ((u * from.ext()).single() + (t * to.ext()).single())
            .single()
            .to_f32()
    };
    Some([mix(from[0], to[0]), mix(from[1], to[1])])
}

/// The clip of each posture's base layer, as [`Interpreter::posture_clip`]
/// counts them, for postures 0 to 2 (0x59048c).
const BASE_CLIPS: [usize; 3] = [3, 1, 2];

/// The clip of `posture`'s base layer among the posture's clips
/// (0x59048c to 0x5904a1), or None for a posture with no base layer.
pub(crate) fn base_selection(posture: i32) -> Option<usize> {
    usize::try_from(posture)
        .ok()
        .and_then(|p| BASE_CLIPS.get(p))
        .copied()
}

fn unsupported(at: &str, what: &str) -> Trap {
    Trap::unsupported(format!("the animator {what} ({at}), which is not ported"))
}
