//! Ticks: one lot update after another.
//!
//! A tick is one call of the original's lot update (0x46d345):
//!
//! 1. The game's random stream is put aside and the lot's installed
//!    (0x46f447, 0x46f44d): scripts draw from [`World::lot_rng`]. The
//!    scheduler makes a pass over the objects (0x46d553,
//!    [`Interpreter::scheduler_pass`]). Then the lot's stream is saved and
//!    the game's restored: from here scripts draw from
//!    [`World::global_rng`].
//! 2. After a full pass, global 6 (seconds) goes up by 2 and the tick
//!    count by 1. At 60 seconds the seconds go back by 60 and global 5
//!    (minutes) goes up, and signal 0xdb is sent. At 60 minutes the
//!    minutes go back by 60 and global 0 (hours) goes up. At 24 hours the
//!    hours go back by 24 and the day turns (0x46d3e9, [`crate::daily`]:
//!    the date, the objects' daily update, the budget's days), and the
//!    signal is 0xdc instead of 0xdb.
//! 3. The registry's pass at the end of the update (0x4412d1,
//!    [`Interpreter::end_of_update`]): the dialogs, then the queued
//!    removals, then a check that a Sim is selected.
//! 4. The signal from step 2, if any, goes to the game's eight
//!    subscribers (0x40760d). Of those only the interface takes signal
//!    0xdb (0x4f65bf; a sound when the minutes are 0), so it changes
//!    nothing here. On 0xdc the lot moves the usage counts back a day and
//!    works out its statistics again ([`crate::daily`]).
//! 5. If the hour turned, the time of day for the new hour (0x46d525) is
//!    compared with global 4. If it differs, global 4 takes it, the
//!    interface is told (0x4c4648, which picks the day or night look of
//!    the panel of the current mode), and signals 0xf8 (with 5) and 0xdd
//!    are sent. Of the subscribers only the architecture takes 0xf8
//!    (0x47b22a): when global 36 is not 0 it grows the lawn
//!    ([`World::grow_grass`] by 5, 0x47b3c8), and then sends 0x86 and
//!    0x83: the interface's panels (0x4c3ea5) set a refresh flag on 0x86
//!    and the house viewer (0x4a82db) redraws on 0x83. The panels also
//!    take 0xdd (0x4c4189): the current mode's time-of-day look, then
//!    0x83 again. On 0xdd the lot
//!    marks every room as not counted and both levels as waiting
//!    ([`World::mark_all_rooms`]), after setting the brightest a lit
//!    tile may be, 1 by day and 0.8 otherwise (0x466ba3, at 0x6c741c,
//!    which only the drawing's light clamp reads, 0x4b4525). The next
//!    frame draw counts the rooms with the new time of day's daylight.
//!
//! **Not modeled**, being presentation as far as the original's code
//! shows: an object's headlines' animation (the list at object 0x148,
//! stepped after each thread run by 0x46e004, which writes only a
//! record's duration, frame and tick count, +0x10, +0x20 and +0x28; the
//! duration is counted here, and see `primitives/headline.rs` for why no
//! headline shows) and the redraw a turned frame asks for (0x434101 with
//! 0), the parts of a person's animator that only pose and draw the
//! person (see [`crate::animator`]), the body's scale every tenth tick
//! (0x5a0932, from 0x45cd0b: a matrix at +0x68 to +0xa8 of the animator's
//! render node), and signal 0xf7, which a person's tick sends when the
//! selected Sim changes room (0x45e4d9). Of the eight subscribers only
//! the house viewer takes 0xf7 (0x4a8683, 0x4ab992): it writes its
//! cutaway mask and the rooms' outdoors memo (0x46876f), which holds what
//! `Room::outdoors` works out at once. A static sweep finds no draw
//! from either random stream in these paths. Kept: the redraw's climb to
//! the outermost holder (0x4325b5) sets data word 14 to -1 when it ends
//! at an object whose word 14 is 0 and that nothing holds (0x43264c),
//! which the port does only when it captures links
//! (`crate::placement::links`), so a lot whose links are that
//! inconsistent could see it earlier in 1.91; and the readers of the
//! scale's matrix were not traced. The lot's subscriber passes each signal to the object
//! at lot 0x10 (0x416393) before its own cases, but by a direct call to
//! the subscribers' empty handler (0x41639e calls 0x407607, which returns
//! 0), so that does nothing. The house viewer has a case only for 0x83
//! (0x4a83df: a dirty rectangle, the objects' screen rectangles +0x170,
//! 0x438fe7, and its own height tables, 0x4b0615). The panels set a flag
//! on 0x86 (0x4c4209) and on 0xdd redraw the current panel (its +0x20,
//! then +0xc), whose terrain draw seeds the game's random stream and puts
//! it back (0x4a4a29 to 0x4a4aaa, 0x49c9a9 to 0x49c9f9); the rest fall to
//! their defaults (0x4a869e, 0x4c41ea). Verified by a static sweep of the
//! direct calls (not the heap allocator): nothing the simulation keeps
//! changes. The
//! registry's pass also opens the game's special panels (registry words
//! 0xe8 to 0x108) when a script asked for one; no ported primitive asks,
//! so they never open here. When the pass showed a modal dialog the lot
//! update clears two simulator words (0xb8, 0xbc) that are not modeled.
//!
//! Read from the original's code; the old prototype
//! (legacy-final:crates/sims-vm/src/lib.rs, legacy-final:crates/sims-sim/src/clock.rs,
//! legacy-final:crates/sims-sim/src/removal.rs) was the guide. What a capture of
//! the original running these ticks confirms is in `docs/decisions/`.

use crate::daily;
use crate::fault::{Fault, Trap};
use crate::interpreter::{Interpreter, Status, Stream};
use crate::placement::Refreshing;
use crate::play::{Play, Recovery, ScriptError};
use crate::primitives::dialog::{
    self, CALL_NEIGHBOR_CANCELLED, DONE, FIRST, InlineSpecialPanel, NEW, SHOWN,
    SPECIAL_PANEL_ACCEPTED, SPECIAL_PANEL_CANCELLED, SpecialPanelRequest, SpecialPanelResponse,
};
use crate::primitives::ui_effect::UiEffectEvent;
use crate::selection::{publish_waited_for, selected};
use crate::sounds::SoundEvent;
use crate::visits::function;
use sims_sim::motives::{self, Tuning};
use sims_sim::rooms::Room;
use sims_sim::{PersonTick, World};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

mod end_of_update;
mod panels;
mod player;
mod scheduler;
mod ticks;
mod update;

pub use player::{Answer, Answers, Player, ScriptedPlayer, Shown, ShownSpecialPanel};
pub use update::{SkippedFrame, TickError, Update};

/// How many instructions a thread may run in one tick. The original
/// counts each thread's instructions from 0 at every run (object field 4,
/// 0x474ea1) and raises error 0x44d once the count, raised before each
/// instruction, reaches the value at 0x6c4d70 (0x474bff to 0x474c0b), so
/// a run takes one instruction fewer than the value. Here a thread that
/// passes it fails; the original's handling of the error (the object's
/// virtual function 4) is not ported.
///
/// Kept: the value is not the same in every run. Registering an object
/// (0x4434cd) sets it again (0x443800 to 0x44382e) to 10,000 plus 15
/// times the length of the registry's ID vector plus 15 times the square
/// of the number of the neighborhood's characters whose type passes
/// 0x423f30 (0x427118). It was 458,605 in one capture and 459,550 in the
/// memory image. Following it needs the registry's ID high-water mark,
/// which is not kept, and the one-instruction difference moves where a
/// run fails; the port keeps the captured value, which other crates use
/// as the game's limit.
pub const TICK_BUDGET: usize = 458_605;

/// Globals the clock uses.
const HOURS: usize = 0;
/// Global 4: the time of day (0 day, 1 dusk, 2 night, 3 dawn).
const TIME_OF_DAY: usize = 4;
const MINUTES: usize = 5;
/// The global that lets the lawn grow when the time of day changes
/// (0x47b2e8: simulator +0x58), and the amount it grows by: signal
/// 0xf8's parameter, which the clock sends as 5.
const GROW_LAWN: usize = 36;
const LAWN_GROWTH: i32 = 5;
const SECONDS: usize = 6;
/// Globals that make the scheduler's pass partial: 17, or 19 and 10 both.
const PAUSED: usize = 17;
const MODE: usize = 19;
const LOT: usize = 10;

/// The time of day for an hour (0x46d525): night before 6, dawn at 6, day
/// from 7 to 17, dusk at 18 and night from 19.
fn time_of_day(hours: i16) -> i16 {
    match hours {
        ..=5 => 2,
        6 => 3,
        7..=17 => 0,
        18 => 1,
        _ => 2,
    }
}

/// The scheduler's cursor (`cSimulator+0x1a8`) as a position in the pass.
/// The original's is a dword, so deleting object 32767 under it (0x87,
/// 0x46d329) makes it 32768, past every ID, and the pass then ends at
/// once (0x46d5a1 `jge 0x46d678`). The port keeps the cursor as a word,
/// where that 32768 is `i16::MIN`.
fn scheduler_cursor(world: &World) -> Result<u16, TickError> {
    match world.scheduler_cursor {
        i16::MIN => Ok(0x8000),
        cursor => u16::try_from(cursor)
            .map_err(|_| TickError::Unsupported(format!("a scheduler cursor of {cursor}"))),
    }
}

/// Scheduler flags (the registry word's high half).
const READY: u16 = 1;
const IN_PARTIAL: u16 = 2;
const CHECK_ERROR: u16 = 4;

/// Object data words.
const ROOM: usize = 29;
const HIDDEN: usize = 34;

/// The bounds of person word 1's kinds (0x4a69aa): from -20000 up to
/// -10000 the interface plays a sound as it shows the value; below or
/// above, it only shows it.
const STING: i16 = -20000;
const MONEY: i16 = -10000;
/// The sound event 0x4a69aa plays for the middle kind (0x6c7234, 0x4a6a56).
const STING_SOUND: &str = "sting_char_winner";

/// Person data words.
mod person {
    /// Something for the interface to show over the person (0x4a69aa),
    /// cleared after.
    pub const REQUEST: usize = 1;
    /// Counted up every tick.
    pub const TICKS: usize = 27;
    /// Nonzero stops the motives decaying.
    pub const NO_DECAY: usize = 29;
    /// 0 for a member of the household that lives on the lot.
    pub const VISITOR: usize = 32;
    /// The kind of person: above 1 the room's enter and leave are skipped.
    pub const KIND: usize = 65;
}

/// The motive that tells whether a person is awake (0 and above).
const ALERTNESS: usize = 11;

/// Below 0 or not a number: the carry flag an x87 compare with 0 sets.
fn below_zero(value: sims_core::F32) -> bool {
    !matches!(
        value.ext().partial_cmp(&sims_core::Ext::ZERO),
        Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
    )
}

/// A room by ID (0x466fcc).
fn world_room(rooms: &BTreeMap<i16, Room>, id: i16) -> Option<&Room> {
    rooms.get(&id)
}

fn global(world: &World, index: usize) -> Result<i16, TickError> {
    world
        .globals
        .get(index)
        .copied()
        .ok_or_else(|| TickError::Unsupported(format!("the lot has no global {index}")))
}

fn set_global(world: &mut World, index: usize, value: i16) -> Result<(), TickError> {
    let slot = world
        .globals
        .get_mut(index)
        .ok_or_else(|| TickError::Unsupported(format!("the lot has no global {index}")))?;
    *slot = value;
    Ok(())
}
