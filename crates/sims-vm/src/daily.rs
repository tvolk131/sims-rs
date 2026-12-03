//! The day's turn: what the lot update does when the hours reach 24
//! (0x46d3e9), and what signal 0xdc, which it sends, does to the lot.
//!
//! In the lot update, after the hours went up (see [`crate::tick`]):
//!
//! 1. Global 28 (days played) and global 1 (the day of the month) go up
//!    by 1 and the hours go back by 24. The signal sent at the end of the
//!    update is 0xdc instead of 0xdb.
//! 2. Every object on the lot's list, in its order, has its daily update
//!    (0x442628, 0x432243): [`age`], then [`depreciate`].
//! 3. The neighborhood's daily record of the household (0x429f14) is left
//!    out. It builds one record on its own stack: the members on the lot,
//!    counted by age (person data word 58 below 18) and bit 0 of the
//!    gender (word 65), and the adults whose word 56 is set (0x429f92 to
//!    0x429fe5), the lot's room statistics (0x416622, into a local), the
//!    funds (0x46d8c9), today's budget (0x46dad8 copies it), the
//!    neighbors' relationship counts (0x42a127 to 0x42a20d, through the
//!    lookups 0x46509c and 0x464f74, which read and make no row). Its one
//!    write outside that record is the last step: the family's history
//!    list (+0x144, made on first use from the family's `FAMh`, 0x4109a9)
//!    gets the record appended (0x410f87). That list is what the family's
//!    file writes back as its `FAMh` (0x4107c7 to 0x410811). Nothing
//!    ported keeps that list, so a neighborhood saved after a day's turn
//!    lacks the day's history record. Checked against the disassembly
//!    only; the readers of +0x144 outside the family's own code were not
//!    swept.
//! 4. The budget's days move back one ([`shift_budget`]).
//! 5. When the day of the month is past the month's length (always 30,
//!    0x473544), the month goes up and the day becomes 1; past month 12
//!    the year goes up and the month becomes 1. Global 29 takes the new
//!    month's length, 30 again.
//!
//! Then, after the registry's pass, signal 0xdc goes to the subscribers.
//! The lot's (0x41637f, 0x416453) moves the household's usage counts back
//! one day ([`shift_usage`]) and works out the lot's statistics again
//! ([`Interpreter::day_statistics`], 0x416085). Of the other seven
//! subscribers, only the interface does anything with 0xdc. The
//! simulator (0x46d2c2) and the architecture (0x47b22a) have no case
//! for it, nor 0x43c0e4 or 0x44302e. Of the presentation's three, the
//! house viewer (0x4a82db) and the panels (0x4c3ea5) have no case for it
//! either (they fall to their defaults at 0x4a869e and 0x4c41ea). The
//! interface (0x4f65bf) shares the case of 0xe4 (0x4f66fa to 0x4f66cb):
//! unless its byte +0x8c is set, it sets its redraw byte +0x8f and
//! returns (0x4f67ff to 0x4f68c2), with none of the calls 0xdb and 0xe4
//! make. The port keeps no redraw byte; the panels are refreshed after
//! every update ([`Interpreter::refresh_family_panel`]).
//!
//! Checked against the original in two ways:
//!
//! - **Disassembly:** everything above.
//! - **Live capture, in part:** the frame-watched Goth day
//!   (`goth-day-frame-20261121`) turns the day at update 31478. The port
//!   matches its lot and C runtime streams after every update through
//!   44,200, the day turn included (the Goth day test under the frames the
//!   original drew). Its full states at updates 31400 and 31600 bracket
//!   the turn: global 1 goes from 16 to 17 and global 28 from 0 to 1, 106
//!   objects lose value (data word 41), and every object's data words 18
//!   and 48 at 31600 are what [`age`] works out from its words 45 to 47.
//!   No object's value or the statistics were compared word for word with
//!   the port's.

use crate::factory::word;
use crate::fault::{Fault, Trap};
use crate::interpreter::Interpreter;
use crate::placement::{stands_on_lot, tile_flags};
use crate::play::{Recovery, ScriptError};
use sims_sim::World;

/// Globals the day's turn changes: the day of the month, the month, the
/// year, the days played and the month's length.
pub(crate) const DAY: usize = 1;
/// The clock's hour and minute (globals 0 and 5).
const HOUR: usize = 0;
const MINUTE: usize = 5;
const MONTH: usize = 7;
const YEAR: usize = 8;
pub(crate) const DAYS_PLAYED: usize = 28;
const MONTH_LENGTH: usize = 29;
/// Global 22, which the statistics set when the lot has architecture or
/// an object that needs it (0x416145).
const BUILT: usize = 22;

/// Every month has 30 days (0x473544 returns 0x1e whatever it is given).
pub(crate) const DAYS_IN_MONTH: i16 = 30;

/// Object data words the daily update reads and writes.
mod data {
    /// Age in years (+0x6e).
    pub const YEARS: usize = 18;
    /// Nonzero: the object's value counts half (+0x68, 0x43219a).
    pub const HALVED: usize = 15;
    /// The object's current value (+0x9c).
    pub const VALUE: usize = 41;
    /// The object's flags (+0xa0, 0x4354d5).
    pub const FLAGS: usize = 43;
    /// The minute and hour of the clock the object was made at (+0x74,
    /// +0x7a).
    pub const MADE_MINUTE: usize = 21;
    pub const MADE_HOUR: usize = 24;
    /// The date the object was made: year, month, day (+0xa4 to +0xa8).
    pub const MADE: usize = 45;
    /// Age in months (+0xaa).
    pub const MONTHS: usize = 48;
    /// The object's category (+0xc0).
    pub const CATEGORY: usize = 59;
}

/// Definition words the daily update and the statistics read.
mod def {
    /// The first day's loss of value (OBJD +0x46).
    pub const INITIAL_DEPRECIATION: usize = 35;
    /// Each later day's loss of value (+0x48).
    pub const DAILY_DEPRECIATION: usize = 36;
    /// Nonzero: the object keeps its value (+0x4a).
    pub const SELF_DEPRECIATING: usize = 37;
    /// The value the object does not fall below (+0x4c).
    pub const DEPRECIATION_LIMIT: usize = 38;
    /// The three words any of which makes an object count for global 22
    /// (+0x4e, +0x50, +0x8a).
    pub const BUILT: [usize; 3] = [39, 40, 69];
    /// Word 69 of the catalog master, which keeps an object out of the
    /// objects' value (0x4354d5) and, but for 0 and 4, puts it in the
    /// architecture's (0x4451ad).
    pub const BUILD_KIND: usize = 69;
}

/// The object flag (data word 43) that keeps an object out of the
/// objects' value (0x4354d8).
const NOT_VALUED: i16 = 0x10;

/// Definition word 9 of a person (0x4354e7).
const PERSON: i16 = 2;

/// Definition word 9 of an object the statistics pass over (0x44508a).
const SKIPPED_TYPE: i16 = 7;

/// The tile flag that keeps a tile out of the statistics (0x4452cc,
/// 0x47b067).
const UNCOUNTED: u8 = 0x20;

/// The rest of the clock's day turn (0x46d3e9 to 0x46d49f), once the
/// hours went up to 24 and went back by 24 (the caller's part).
pub(crate) fn turn_day(interpreter: &Interpreter<'_>, world: &mut World) -> Result<(), Fault> {
    let fail = |object, trap| Fault {
        object,
        at: None,
        trap,
    };
    let global = |world: &World, index: usize| {
        world
            .globals
            .get(index)
            .copied()
            .ok_or_else(|| fail(0, Trap::invalid(format!("the lot has no global {index}"))))
    };
    let set =
        |world: &mut World, index: usize, value: i16| {
            *world.globals.get_mut(index).ok_or_else(|| {
                fail(0, Trap::invalid(format!("the lot has no global {index}")))
            })? = value;
            Ok::<(), Fault>(())
        };
    let played = global(world, DAYS_PLAYED)?.wrapping_add(1);
    set(world, DAYS_PLAYED, played)?;
    let day = global(world, DAY)?.wrapping_add(1);
    set(world, DAY, day)?;
    for id in world.order.clone() {
        age(world, id).map_err(|trap| fail(id, trap))?;
        depreciate(interpreter, world, id).map_err(|trap| fail(id, trap))?;
    }
    shift_budget(world).map_err(|trap| fail(0, trap))?;
    if global(world, DAY)? > DAYS_IN_MONTH {
        let mut month = global(world, MONTH)?.wrapping_add(1);
        set(world, DAY, 1)?;
        if month >= 13 {
            let year = global(world, YEAR)?.wrapping_add(1);
            set(world, YEAR, year)?;
            month = 1;
        }
        set(world, MONTH, month)?;
        set(world, MONTH_LENGTH, DAYS_IN_MONTH)?;
    }
    Ok(())
}

/// Play-mode variant of [`turn_day`]: catches per-object aging/depreciation
/// faults and budget-shift faults in `errors` so the day still turns without
/// halting the lot.
pub(crate) fn turn_day_play(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    errors: &mut Vec<ScriptError>,
) {
    let record = |errors: &mut Vec<ScriptError>, tick: u32, object: u16, trap: Trap| {
        errors.push(ScriptError {
            tick,
            object,
            fault: Fault {
                object,
                at: None,
                trap,
            },
            in_thread: false,
            then: None,
            recovery: Recovery::Reset,
        });
    };
    let tick = world.ticks;
    if let Some(slot) = world.globals.get_mut(DAYS_PLAYED) {
        *slot = slot.wrapping_add(1);
    } else {
        record(
            errors,
            tick,
            0,
            Trap::invalid(format!("the lot has no global {DAYS_PLAYED}")),
        );
        return;
    }
    if let Some(slot) = world.globals.get_mut(DAY) {
        *slot = slot.wrapping_add(1);
    } else {
        record(
            errors,
            tick,
            0,
            Trap::invalid(format!("the lot has no global {DAY}")),
        );
        return;
    }
    for id in world.order.clone() {
        if let Err(trap) = age(world, id) {
            record(errors, tick, id, trap);
        }
        if let Err(trap) = depreciate(interpreter, world, id) {
            record(errors, tick, id, trap);
        }
    }
    if let Err(trap) = shift_budget(world) {
        record(errors, tick, 0, trap);
        if world.budget.days.len() == 6 {
            let today = world.budget.days[0].unwrap_or([0; 8]);
            let yesterday = world.budget.days[1].unwrap_or([0; 8]);
            for day in &mut world.budget.days[2..] {
                *day = Some(yesterday);
            }
            world.budget.days[1] = Some(today);
            world.budget.days[0] = Some([0; 8]);
        }
    }
    if world.globals.get(DAY).copied().unwrap_or(0) > DAYS_IN_MONTH {
        if let (Some(&month_cur), Some(&year_cur)) =
            (world.globals.get(MONTH), world.globals.get(YEAR))
        {
            let mut month = month_cur.wrapping_add(1);
            world.globals[DAY] = 1;
            if month >= 13 {
                world.globals[YEAR] = year_cur.wrapping_add(1);
                month = 1;
            }
            world.globals[MONTH] = month;
            if let Some(len) = world.globals.get_mut(MONTH_LENGTH) {
                *len = DAYS_IN_MONTH;
            }
        } else {
            record(
                errors,
                tick,
                0,
                Trap::invalid("the lot has no date globals".into()),
            );
        }
    }
}

/// An object's age (0x4322e7): data word 18 becomes its age in whole
/// years and data word 48 in whole months, from the date it was made
/// (data words 45 to 47) to the lot's date (globals 8, 7 and 1), in the
/// original's wrapping 16-bit arithmetic. A day of the month before the
/// one it was made on takes a month off. The factory's reset works it out
/// the same way (`Machine::reset`).
pub(crate) fn age(world: &mut World, id: u16) -> Result<(), Trap> {
    let globals = &world.globals;
    let (Some(&year), Some(&month), Some(&day)) =
        (globals.get(YEAR), globals.get(MONTH), globals.get(DAY))
    else {
        return Err(Trap::invalid("the lot has no date globals".into()));
    };
    let data = &mut world
        .objects
        .get_mut(&id)
        .ok_or_else(|| Trap::invalid(format!("object {id} on the lot's list is gone")))?
        .data;
    if data.len() <= data::MONTHS {
        return Err(Trap::invalid(format!("object {id} has too few data words")));
    }
    let made = [data[data::MADE], data[data::MADE + 1], data[data::MADE + 2]];
    let mut years = year.wrapping_sub(made[0]);
    let mut months = month.wrapping_sub(made[1]);
    if day.wrapping_sub(made[2]) < 0 {
        months = months.wrapping_sub(1);
    }
    if months < 0 {
        months = months.wrapping_add(12);
        years = years.wrapping_sub(1);
    }
    data[data::YEARS] = years;
    data[data::MONTHS] = months.wrapping_add(years.wrapping_mul(12));
    Ok(())
}

/// A date's day number (0x473574): the days since 1 January 1900, in
/// years of 12 months of 30 days.
///
/// A year before 1900 or a month outside 1 to 12 gives 0, so all such
/// dates are the same day. The day of the month is not checked: day 31
/// of a month is day 1 of the next, day 0 the last of the one before.
pub(crate) fn day_number(year: i16, month: i16, day: i16) -> i32 {
    let (year, month, day) = (i32::from(year), i32::from(month), i32::from(day));
    if year < 1900 || !(1..=12).contains(&month) {
        return 0;
    }
    let mut days = day - 1;
    if month > 1 {
        days += 30 * month - 30;
    }
    (year - 1900) * 360 + days
}

/// The minutes from the clock an object was made at (data words 45 to
/// 47, 24 and 21, which the factory stamps) to the lot's clock (globals
/// 8, 7, 1, 0 and 5), as 0x43520d works them out.
///
/// The days are the difference of the two [`day_number`]s (0x473548).
/// The minutes and the hours each borrow once (0x435266..0x435275): a
/// negative minute difference takes 60 more and an hour off, then a
/// negative hour difference takes 24 more and a day off. Then
/// `(days * 24 + hours) * 60 + minutes`, in wrapping 32 bits. A missing
/// word reads as 0.
pub(crate) fn minutes_since_made(globals: &[i16], data: &[i16]) -> i32 {
    let at = |words: &[i16], index: usize| words.get(index).copied().unwrap_or(0);
    let mut minutes = i32::from(at(globals, MINUTE)) - i32::from(at(data, data::MADE_MINUTE));
    let mut hours = i32::from(at(globals, HOUR)) - i32::from(at(data, data::MADE_HOUR));
    let mut days = day_number(at(globals, YEAR), at(globals, MONTH), at(globals, DAY))
        - day_number(
            at(data, data::MADE),
            at(data, data::MADE + 1),
            at(data, data::MADE + 2),
        );
    if minutes < 0 {
        minutes += 60;
        hours -= 1;
    }
    if hours < 0 {
        hours += 24;
        days -= 1;
    }
    days.wrapping_mul(24)
        .wrapping_add(hours)
        .wrapping_mul(60)
        .wrapping_add(minutes)
}

/// An object's loss of value for the day (0x432243, after [`age`]).
///
/// A tile of a multi-tile object (definition word 10 not 0) loses value
/// only if it is its group's lead (+0x190 is none or itself), and then by
/// the words of its group's catalog master (0x45728d), not its own; a
/// tile of a group that is not a multi-tile object (the cast to 0x6c0ef8
/// fails), or whose master is not found, loses none. An object whose
/// definition's word 37 is set keeps its value. Otherwise data word 41,
/// the value, goes down by word 35 when it still equals the price (word
/// 18) and word 35 is not 0, else by word 36, and not below word 38, all
/// in 16 bits.
pub(crate) fn depreciate(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(), Trap> {
    let object = world
        .objects
        .get(&id)
        .ok_or_else(|| Trap::invalid(format!("object {id} on the lot's list is gone")))?;
    let own = interpreter.words(world, id)?;
    let words = if own[word::GROUP] == 0 {
        own
    } else {
        let Some(part) = &object.multipart else {
            return Ok(());
        };
        if part.parent != 0 && part.parent as u16 != id {
            return Ok(());
        }
        let definition =
            crate::interpreter::object_definition(interpreter.catalog, world, object.guid)
                .ok_or_else(|| Trap::invalid("object has no definition".into()))?;
        match interpreter
            .program
            .master_definition(definition.resource, definition.chunk)
            .map_err(Trap::invalid)?
        {
            Some(master) => master,
            None => return Ok(()),
        }
    };
    if words[def::SELF_DEPRECIATING] != 0 {
        return Ok(());
    }
    let value = *object
        .data
        .get(data::VALUE)
        .ok_or_else(|| Trap::invalid(format!("object {id} has too few data words")))?;
    let initial = words[def::INITIAL_DEPRECIATION];
    let mut value = if value == words[word::PRICE] && initial != 0 {
        value.wrapping_sub(initial)
    } else {
        value.wrapping_sub(words[def::DAILY_DEPRECIATION])
    };
    let limit = words[def::DEPRECIATION_LIMIT];
    if value < limit {
        value = limit;
    }
    world
        .objects
        .get_mut(&id)
        .ok_or_else(|| Trap::invalid(format!("object {id} on the lot's list is gone")))?
        .data[data::VALUE] = value;
    Ok(())
}

/// The budget's days move back one (0x46d417 to 0x46d44d): the four
/// oldest (+0x104 to +0x164) each take what the one before held, in a
/// forward copy, so that all four end up with yesterday's (+0xe4);
/// yesterday takes today's (+0x184), and today is zeroed. The original
/// quirk of the forward copy is kept.
///
/// [`sims_sim::Budget::days`] holds today's first, then +0xe4 and on. It
/// must hold all six days, and today and yesterday must be days the save
/// held in full: a day it marked with flag 0 is not kept, so what would
/// be copied from it is not known.
pub(crate) fn shift_budget(world: &mut World) -> Result<(), Trap> {
    let days = &mut world.budget.days;
    if days.len() != 6 {
        return Err(Trap::unsupported(format!(
            "the day turns with {} budget days kept, not 6 (0x46d417)",
            days.len()
        )));
    }
    let (Some(today), Some(yesterday)) = (days[0], days[1]) else {
        return Err(Trap::unsupported(
            "the day turns with today's or yesterday's budget marked as not saved: its \
             contents are not kept (0x46d417)"
                .into(),
        ));
    };
    for day in &mut days[2..] {
        *day = Some(yesterday);
    }
    days[1] = Some(today);
    days[0] = Some([0; 8]);
    Ok(())
}

/// The household's usage counts move back one day (0x416453 to
/// 0x41647b), with the same forward copy as the budget's: the four oldest
/// days all take the most recent one's, the most recent takes today's,
/// and today's is zeroed.
pub(crate) fn shift_usage(world: &mut World) {
    let usage = &mut world.usage;
    let recent = usage.history[0];
    for day in &mut usage.history[1..] {
        *day = recent;
    }
    usage.history[0] = usage.today;
    usage.today = Default::default();
}

impl Interpreter<'_> {
    /// The lot's statistics as signal 0xdc works them out (0x416085,
    /// 0x444cb9, 0x47b006).
    ///
    /// 1. The object pass (0x444cb9), over the lot's list in its order:
    ///    an object of category 1 is asked whether it stands on the lot
    ///    (0x432595, which can change its slot word, [`stands_on_lot`]).
    ///    Then a tile of a multi-tile group that is not its lead, and an
    ///    object of type 7, are passed over. Every other object is asked
    ///    again, twice (0x445094, 0x44510f), and one that stands on the
    ///    lot with any of definition words 39, 40 and 69 set, on a tile
    ///    without flag 0x20 (0x4452cc), counts for global 22.
    /// 2. The architecture (0x47b006) counts for global 22 when a tile of
    ///    level 1 or 2 inside the lot's size, without flag 0x20, has a
    ///    wall (the segments 0x4795c5 hands out, 0x47b08c), a floor
    ///    (0x4330b7) or, on level 1, a pool byte up to 0x10
    ///    ([`crate::lifecycle::architecture_value_and_built`], which the
    ///    load runs too).
    /// 3. Global 23 becomes the lot's size, global 22 1 when either step
    ///    counted and else 0, and global 37 the lot's features, as at a
    ///    load ([`World::update_statistics`]).
    ///
    /// The object pass also sums values ([`value`], 0x43219a). An object
    /// it does not pass over that stands on the lot (its third ask,
    /// 0x445112) and is valued ([`valued`](crate::Interpreter::valued), 0x4354d5) adds to the
    /// objects' value. Any other adds to the architecture's when its
    /// catalog master's word 69 is not 0 or 4 (0x445190 to 0x445223).
    /// The objects' value becomes the budget's
    /// ([`sims_sim::Budget::objects_value`], simulator +0xa0, 0x416118),
    /// and the architecture's, plus what 0x47b006 returns (added at
    /// 0x416121), the architecture's value
    /// ([`sims_sim::Budget::architecture_value`], +0xa4, 0x416126): half
    /// the prices of the walls' styles, the wall patterns', the floors'
    /// (half for a diagonal half floor) and the pool's. The prices come
    /// from the lot's install ([`Interpreter::architecture_prices`]); an
    /// interpreter without them leaves the architecture's value as it was.
    ///
    /// Two flags of the selected family (+0x138: bit 1 when an object of
    /// category 1 stands on the lot, bit 2 when there is one of category
    /// 9) are not kept either (a script that reads them fails loudly,
    /// `memory.rs`).
    pub(crate) fn day_statistics(&self, world: &mut World) -> Result<(), Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let mut built = false;
        let mut objects_value = 0i32;
        let mut architecture_value = 0i32;
        for id in world.order.clone() {
            let object = world.objects.get(&id).ok_or_else(|| {
                fail(id, Trap::invalid("object on the lot's list is gone".into()))
            })?;
            let category = object.data.get(data::CATEGORY).copied().unwrap_or(0);
            let lead = object
                .multipart
                .as_ref()
                .is_none_or(|part| part.parent == 0 || part.parent as u16 == id);
            let words = *self.words(world, id).map_err(|trap| fail(id, trap))?;
            if category == 1 {
                stands_on_lot(world, id).map_err(|trap| fail(id, trap))?;
            }
            if (words[word::GROUP] != 0 && !lead) || words[word::TYPE] == SKIPPED_TYPE {
                continue;
            }
            let on_lot = stands_on_lot(world, id).map_err(|trap| fail(id, trap))?;
            if on_lot && def::BUILT.iter().any(|&w| words[w] != 0) {
                let position = world.objects[&id].position;
                let [a, b, level] = World::tile(position);
                let flags =
                    tile_flags(world, a, b, i32::from(level)).map_err(|trap| fail(id, trap))?;
                if flags & UNCOUNTED == 0 {
                    built = true;
                }
            }
            let on_lot = stands_on_lot(world, id).map_err(|trap| fail(id, trap))?;
            if on_lot && self.valued(world, id).map_err(|trap| fail(id, trap))? {
                let value = value(world, &words, id).map_err(|trap| fail(id, trap))?;
                objects_value = objects_value.wrapping_add(i32::from(value));
            } else if self
                .counts_as_architecture(world, id)
                .map_err(|trap| fail(id, trap))?
            {
                let value = value(world, &words, id).map_err(|trap| fail(id, trap))?;
                architecture_value = architecture_value.wrapping_add(i32::from(value));
            }
        }
        built |= self.store_values(world, objects_value, architecture_value);
        world
            .update_statistics()
            .map_err(|error| fail(0, Trap::invalid(error.to_string())))?;
        *world
            .globals
            .get_mut(BUILT)
            .ok_or_else(|| fail(0, Trap::invalid("the lot has no global 22".into())))? =
            i16::from(built);
        Ok(())
    }

    /// Play-mode variant of [`Self::day_statistics`]: catches per-object,
    /// architecture-wall, or statistics faults in `errors` and continues so
    /// the day turn never halts the lot.
    pub(crate) fn day_statistics_play(&self, world: &mut World, errors: &mut Vec<ScriptError>) {
        let tick = world.ticks;
        let record = |errors: &mut Vec<ScriptError>, object: u16, trap: Trap| {
            errors.push(ScriptError {
                tick,
                object,
                fault: Fault {
                    object,
                    at: None,
                    trap,
                },
                in_thread: false,
                then: None,
                recovery: Recovery::Reset,
            });
        };
        let mut built = false;
        let mut objects_value = 0i32;
        let mut architecture_value = 0i32;
        for id in world.order.clone() {
            let step = (|| -> Result<(), Trap> {
                let object = world
                    .objects
                    .get(&id)
                    .ok_or_else(|| Trap::invalid("object on the lot's list is gone".into()))?;
                let category = object.data.get(data::CATEGORY).copied().unwrap_or(0);
                let lead = object
                    .multipart
                    .as_ref()
                    .is_none_or(|part| part.parent == 0 || part.parent as u16 == id);
                let words = *self.words(world, id)?;
                if category == 1 {
                    stands_on_lot(world, id)?;
                }
                if (words[word::GROUP] != 0 && !lead) || words[word::TYPE] == SKIPPED_TYPE {
                    return Ok(());
                }
                let on_lot = stands_on_lot(world, id)?;
                if on_lot && def::BUILT.iter().any(|&w| words[w] != 0) {
                    let position = world.objects[&id].position;
                    let [a, b, level] = World::tile(position);
                    let flags = tile_flags(world, a, b, i32::from(level))?;
                    if flags & UNCOUNTED == 0 {
                        built = true;
                    }
                }
                let on_lot = stands_on_lot(world, id)?;
                if on_lot && self.valued(world, id)? {
                    let v = value(world, &words, id)?;
                    objects_value = objects_value.wrapping_add(i32::from(v));
                } else if self.counts_as_architecture(world, id)? {
                    let v = value(world, &words, id)?;
                    architecture_value = architecture_value.wrapping_add(i32::from(v));
                }
                Ok(())
            })();
            if let Err(trap) = step {
                record(errors, id, trap);
            }
        }
        built |= self.store_values(world, objects_value, architecture_value);
        if let Err(error) = world.update_statistics() {
            record(errors, 0, Trap::invalid(error.to_string()));
        }
        if let Some(slot) = world.globals.get_mut(BUILT) {
            *slot = i16::from(built);
        } else {
            record(errors, 0, Trap::invalid("the lot has no global 22".into()));
        }
    }
}

impl Interpreter<'_> {
    /// Stores the values the object pass summed, with the architecture's
    /// own (0x47b006), as 0x416112 to 0x416126 do, and returns whether the
    /// architecture counts for global 22.
    fn store_values(&self, world: &mut World, objects: i32, architecture: i32) -> bool {
        let default = crate::lifecycle::LotPrices::default();
        let prices = self.architecture_prices.unwrap_or(&default);
        let (surfaces, built) = crate::lifecycle::architecture_value_and_built(world, prices);
        world.budget.objects_value = objects;
        if self.architecture_prices.is_some() {
            world.budget.architecture_value = surfaces.wrapping_add(architecture);
        }
        built
    }

    /// Whether object `id`, which the object pass does not count in the
    /// objects' value, counts in the architecture's: its catalog master's
    /// word 69 (+0x8a) is not 0 or 4 (0x445190 to 0x4451c5). The master is
    /// read with no test for null (0x4451a4).
    fn counts_as_architecture(&self, world: &World, id: u16) -> Result<bool, Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::invalid(format!("object {id} on the lot's list is gone")))?;
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| Trap::invalid(format!("object {id} has no definition")))?;
        let master = self
            .program
            .master_definition(definition.resource, definition.chunk)
            .map_err(Trap::invalid)?
            .ok_or_else(|| {
                Trap::unsupported(format!(
                    "object {id} has no catalog master, which 0x4451a4 reads through a null \
                     pointer"
                ))
            })?;
        Ok(!matches!(master[def::BUILD_KIND], 0 | 4))
    }

    /// Whether object `id` counts in the objects' value (0x4354d5): not
    /// with flag 0x10 in its data word 43; a person (definition word 9 is
    /// 2) does; any other only when its catalog master's word 69 is 0
    /// (0x45728d, `+0x60`, +0x8a). The test of flag 8 after it returns
    /// true here, flag 0x10 being clear.
    pub(crate) fn valued(&self, world: &World, id: u16) -> Result<bool, Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::invalid(format!("object {id} on the lot's list is gone")))?;
        let flags = object.data.get(data::FLAGS).copied().unwrap_or(0);
        if flags & NOT_VALUED != 0 {
            return Ok(false);
        }
        if self.words(world, id)?[word::TYPE] == PERSON {
            return Ok(true);
        }
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| Trap::invalid(format!("object {id} has no definition")))?;
        let master = self
            .program
            .master_definition(definition.resource, definition.chunk)
            .map_err(Trap::invalid)?
            .ok_or_else(|| {
                Trap::unsupported(format!(
                    "object {id} has no catalog master, which 0x4354f9 reads through a null \
                     pointer"
                ))
            })?;
        Ok(master[def::BUILD_KIND] == 0)
    }
}

/// An object's value as the statistics count it (0x43219a). For an
/// object whose definition word 10 is 0, its data word 41. For a tile
/// of a group: none when it is not a multi-tile object (the cast to
/// 0x6c0ef8 fails), else its lead's word 41 (+0x190; the tile itself
/// when 0). Either way the value is halved, toward zero, when data word
/// 15 is not 0: for a group, on any tile from the lead along the chain
/// (+0x18c).
pub(crate) fn value(world: &World, words: &[i16], id: u16) -> Result<i16, Trap> {
    let object = |id: u16| {
        world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::invalid(format!("object {id} of a group is gone")))
    };
    let word_of = |id: u16, index: usize| -> Result<i16, Trap> {
        Ok(object(id)?.data.get(index).copied().unwrap_or(0))
    };
    let (value, halved) = if words[word::GROUP] == 0 {
        (word_of(id, data::VALUE)?, word_of(id, data::HALVED)? != 0)
    } else {
        let Some(part) = &object(id)?.multipart else {
            return Ok(0);
        };
        let lead = if part.parent == 0 {
            id
        } else {
            part.parent as u16
        };
        let mut halved = false;
        let mut tile = lead;
        let mut steps = 0;
        loop {
            halved |= word_of(tile, data::HALVED)? != 0;
            let next = world.next_parts.get(&tile).copied().unwrap_or(0);
            if next == 0 {
                break;
            }
            steps += 1;
            if steps > world.objects.len() {
                return Err(Trap::invalid(format!("the group of object {id} loops")));
            }
            tile = next;
        }
        (word_of(lead, data::VALUE)?, halved)
    };
    Ok(if halved { value / 2 } else { value })
}

#[cfg(test)]
mod tests {
    use super::{BUILT, data, day_number, minutes_since_made, value, word};
    use crate::boot::{Frames, Lot};
    use crate::interpreter::{Interpreter, Stream};
    use crate::placement::stands_on_lot;
    use sims_sim::load::{FLOORS, WALLS};
    use std::path::PathBuf;

    /// 0x473574: 360-day years from 1900; no day check.
    #[test]
    fn a_day_number_counts_30_day_months_from_1900() {
        assert_eq!(day_number(1900, 1, 1), 0);
        assert_eq!(day_number(1997, 6, 16), 97 * 360 + 5 * 30 + 15);
        // Dec 30 is the year's last day, Jan 1 the next one's first.
        assert_eq!(day_number(1997, 12, 30) + 1, day_number(1998, 1, 1));
        // Day 31 is the next month's 1st, day 0 the last month's 30th.
        assert_eq!(day_number(1997, 6, 31), day_number(1997, 7, 1));
        assert_eq!(day_number(1997, 7, 0), day_number(1997, 6, 30));
        assert_eq!(day_number(1998, 1, 0), day_number(1997, 12, 30));
        // Before 1900 or a month outside 1..=12: 0, whatever the day.
        for (year, month, day) in [(1899, 6, 16), (-1, 1, 1), (1997, 0, 16), (1997, 13, 1)] {
            assert_eq!(day_number(year, month, day), 0, "{year}-{month}-{day}");
        }
    }

    /// Globals 0, 1, 5, 7, 8 and data words 21, 24, 45..=47 as (year,
    /// month, day, hour, minute).
    fn clock(year: i16, month: i16, day: i16, hour: i16, minute: i16) -> Vec<i16> {
        let mut globals = vec![0; 9];
        [globals[8], globals[7], globals[1], globals[0], globals[5]] =
            [year, month, day, hour, minute];
        globals
    }
    fn made(year: i16, month: i16, day: i16, hour: i16, minute: i16) -> Vec<i16> {
        let mut words = vec![0; 48];
        [words[45], words[46], words[47], words[24], words[21]] = [year, month, day, hour, minute];
        words
    }

    /// 0x43520d, including the stamps the five-word comparison it replaced
    /// got wrong: dates 0x473574 sends to 0, an aliased day, and an
    /// unnormalized minute.
    #[test]
    fn the_minutes_since_made_borrow_once_and_alias_like_the_original() {
        let since = |now: Vec<i16>, then: Vec<i16>| minutes_since_made(&now, &then);
        let now = || clock(1997, 6, 16, 11, 0);
        assert_eq!(since(now(), made(1997, 6, 16, 11, 0)), 0);
        assert_eq!(since(now(), made(1997, 6, 16, 10, 59)), 1);
        assert_eq!(since(now(), made(1997, 6, 15, 11, 0)), 24 * 60);
        assert_eq!(since(now(), made(1997, 6, 16, 11, 1)), -1);
        assert_eq!(
            since(clock(1997, 6, 17, 0, 10), made(1997, 6, 16, 23, 30)),
            40
        );
        assert_eq!(
            since(clock(1998, 1, 1, 0, 0), made(1997, 12, 30, 23, 59)),
            1
        );
        // Both dates day 0: only the hour and minute count.
        assert_eq!(since(clock(1850, 6, 16, 11, 0), made(1899, 1, 2, 11, 0)), 0);
        assert_eq!(
            since(clock(1997, 13, 16, 11, 0), made(1997, 0, 3, 11, 0)),
            0
        );
        // Day 31 of June is July 1.
        assert_eq!(since(clock(1997, 7, 1, 11, 0), made(1997, 6, 31, 11, 0)), 0);
        // Minute 60 of 10 o'clock is 11:00; hour 24 of the 15th is the 16th.
        assert_eq!(since(now(), made(1997, 6, 16, 10, 60)), 0);
        assert_eq!(since(now(), made(1997, 6, 15, 35, 0)), 0);
        // One borrow each: minute 100 against 0 is -40, an hour off.
        assert_eq!(since(now(), made(1997, 6, 16, 11, 100)), -100);
        // Missing words read as 0.
        assert_eq!(minutes_since_made(&[], &[]), 0);
        // In wrapping 32 bits.
        let days = -(day_number(i16::MAX, 1, 1));
        assert_eq!(
            since(clock(0, 0, 0, 0, 0), made(i16::MAX, 1, 1, 0, 0)),
            days.wrapping_mul(24).wrapping_mul(60)
        );
    }

    /// 0x416453..0x41647b copies forward in place, so the most recent
    /// earlier day fills the four older ones.
    #[test]
    fn the_day_turn_shifts_the_routing_history() {
        let usage = |total, routing| sims_sim::Usage { total, routing };
        let mut world = sims_sim::World::empty();
        world.usage.history = [
            usage(1, 10),
            usage(2, 20),
            usage(3, 30),
            usage(4, 40),
            usage(5, 50),
        ];
        world.usage.today = usage(6, 60);
        super::shift_usage(&mut world);
        let recent = usage(1, 10);
        assert_eq!(
            world.routing_history().days(),
            [usage(6, 60), recent, recent, recent, recent, usage(0, 0)]
        );
    }

    /// The lot's pool array (0x47b1a8 reads it on level 1), and a byte
    /// above 0x10, which neither counts nor is priced.
    const POOL: u16 = 9;
    const NO_POOL: u8 = 0xff;

    fn goth() -> Option<Lot> {
        let root = PathBuf::from(std::env::var_os("SIMS_INSTALL")?);
        let house = root.join("UserData/Houses/House05.iff");
        Some(Lot::load(&root, &house, &[3], Frames::default()).unwrap())
    }

    fn priced(lot: &Lot) -> Interpreter<'_> {
        Interpreter {
            architecture_prices: Some(&lot.architecture_prices),
            ..Interpreter::new(&lot.program, &lot.catalog, Stream::Global)
        }
    }

    /// The day's statistics work the architecture's value out again
    /// (0x416121, 0x416126): an object that adds to it changes it by its
    /// own change, and an interpreter without prices leaves it alone.
    #[test]
    fn the_day_turn_works_the_architecture_value_out_again() {
        let Some(mut lot) = goth() else {
            return;
        };
        let mut world = lot.world.clone();
        let interpreter = priced(&lot);
        interpreter.day_statistics(&mut world).unwrap();
        let before = world.budget.architecture_value;
        assert_eq!(before, lot.world.budget.architecture_value);
        let id = world
            .order
            .clone()
            .into_iter()
            .find(|&id| {
                let words = *interpreter.words(&world, id).unwrap();
                // The lead of its group, whose word 41 is the group's.
                let lead = world.objects[&id]
                    .multipart
                    .as_ref()
                    .is_none_or(|part| part.parent == 0 || part.parent as u16 == id);
                lead && words[word::TYPE] != super::SKIPPED_TYPE
                    && !(stands_on_lot(&mut world, id).unwrap()
                        && interpreter.valued(&world, id).unwrap())
                    && interpreter.counts_as_architecture(&world, id).unwrap()
                    && value(&world, &words, id).unwrap() > 0
            })
            .expect("the Goth house has an object that adds to the architecture's value");
        let words = *interpreter.words(&world, id).unwrap();
        let old = value(&world, &words, id).unwrap();
        world.objects.get_mut(&id).unwrap().data[data::VALUE] += 100;
        let new = value(&world, &words, id).unwrap();
        assert_ne!(old, new);
        interpreter.day_statistics(&mut world).unwrap();
        assert_eq!(
            world.budget.architecture_value,
            before + i32::from(new) - i32::from(old)
        );

        lot.world.budget.architecture_value = -1;
        let unpriced = Interpreter::new(&lot.program, &lot.catalog, Stream::Global);
        let mut world = lot.world.clone();
        unpriced.day_statistics(&mut world).unwrap();
        assert_eq!(world.budget.architecture_value, -1);
    }

    /// A lot whose only architecture is walls counts for global 22
    /// (0x47b08c tests the segments 0x4795c5 hands out), and is priced at
    /// half its walls' styles.
    #[test]
    fn walls_alone_count_the_lot_as_built() {
        let Some(lot) = goth() else {
            return;
        };
        let interpreter = priced(&lot);
        let mut world = lot.world.clone();
        world.order.clear();
        for id in FLOORS {
            if let Some(array) = world.arrays.get_mut(&id) {
                array.data.fill(0);
            }
        }
        if let Some(array) = world.arrays.get_mut(&POOL) {
            array.data.fill(NO_POOL);
        }
        interpreter.day_statistics(&mut world).unwrap();
        assert_eq!(world.globals[BUILT], 1);
        assert!(world.budget.architecture_value > 0);
        assert_eq!(world.budget.objects_value, 0);

        for id in WALLS {
            if let Some(array) = world.arrays.get_mut(&id) {
                array.data.fill(0);
            }
        }
        interpreter.day_statistics(&mut world).unwrap();
        assert_eq!(world.globals[BUILT], 0);
        assert_eq!(world.budget.architecture_value, 0);
    }
}
