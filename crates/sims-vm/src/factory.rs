//! The object factory: how the original makes a new object on a lot.
//!
//! [`Interpreter::create`] follows the original's factory (0x440b2d) for an
//! ordinary one-tile object:
//!
//! 1. Pick the lowest unused object ID.
//! 2. Construct the object's storage (0x43189d, 0x431aaf) and register it
//!    at the head of the registration list (0x4434cd). It starts off the
//!    lot.
//! 3. Stamp it with the lot's date and time.
//! 4. Reset its storage (0x431be1) and install its Main tree as the bottom
//!    frame of its thread (0x47480c).
//! 5. Run its Init tree synchronously, on top of the Main frame (0x4749b5).
//! 6. Give the object its first turn: Main runs until it yields or returns.
//! 7. Finish: count down the lockout word, refresh the scheduler flags, and
//!    set the object's value from its definition's price.
//!
//! Ported from the old prototype's `begin_object_factory`,
//! `reset_base_storage`, `install_lifecycle` and `finish_object_factory`
//! (legacy-final:crates/sims-vm/src/construction.rs, lifecycle.rs and
//! registry_flags.rs), without its threads, hosts and frame arena. People
//! (type 2) have their own path ([`Interpreter::create_person`]), and so
//! do multi-tile objects ([`Interpreter::create_group`], the group branch
//! of 0x440b2d). The cursor types (8 and 9) have their own factories,
//! which are not ported: asking for one fails.

use crate::fault::{Fault, Trap};
use crate::interpreter::{Interpreter, Machine};
use crate::memory::LOCKOUT;
use crate::objects::{PERSON_SLOTS, PERSON_WORDS};
use crate::program::{Callback, DEFINITION_WORDS};
use sims_formats::saved_objects::{Interaction, Multipart, Person, Slot};
use sims_sim::animator::{Animator, LOADED};
use sims_sim::{Object, World};

/// How many instructions a new object's Init and first turn may each run.
/// The old prototype used the same guard; the original's own limit is not
/// modeled.
pub const TURN_BUDGET: usize = 100_000;

/// How deeply creations may nest: a new object's Init or first turn may
/// make another object, whose own may make another, this many deep. The
/// next creation faults before it registers anything, so an object that
/// makes copies of itself faults at once rather than nesting until the
/// lot runs out of object IDs (32,767), which overflows the stack first.
/// The original's own behaviour for nested creation is not known, and is
/// not modeled; the bound keeps every nesting within a default 2 MiB
/// test thread's stack in a debug build.
pub const MAX_CREATION_DEPTH: u16 = 16;

/// Where a new object stands until something places it: off the lot, on
/// level 1.
const OFF_LOT: [i32; 3] = [-16, -16, 1];

/// Scheduler flags, the high half of an object's registry word.
pub(crate) mod flag {
    /// Set once the factory has finished the object.
    pub const READY: u16 = 1;
    /// Data word 60 is nonzero.
    pub const QUEUED: u16 = 2;
    /// The object's interaction table offers something Sims choose by
    /// themselves.
    pub const ADVERTISES: u16 = 8;
}

/// Definition words the factory reads.
pub(crate) mod word {
    /// The interaction table's place in the group: a positive number
    /// sends a tile's interactions to the tile with the number negated.
    pub const TARGET: usize = 8;
    pub const TYPE: usize = 9;
    pub const GROUP: usize = 10;
    /// A tile's place in its group (OBJD +0x16): the high byte, signed,
    /// is its first offset and the low byte its second. -1 marks the
    /// group's catalog master, which is never made.
    pub const SUB_INDEX: usize = 11;
    /// The GUID, low word first.
    pub const GUID: usize = 14;
    /// A tile's level in its group (OBJD +0x70).
    pub const LEVEL: usize = 0x70 / 2;
    /// Nonzero on the tile a group's factory makes first (OBJD +0x7e).
    pub const LEAD: usize = 0x7e / 2;
    pub const PRICE: usize = 18;
    /// Copied into data word 58 on every reset (OBJD byte 0x62).
    pub const DATA_58: usize = 49;
    pub const ATTRIBUTES: usize = 58;
    pub const DYNAMIC_SPRITES: usize = 65;
    /// What an arrival on a visited lot does with the object (OBJD byte
    /// 0xc4, read by 0x445dc1): 1 resets it, 2 removes it
    /// ([`crate::Interpreter::clear_for_arrival`]).
    pub const ON_ARRIVAL: usize = 98;
    /// Bit 0: the object has graphics of its own (OBJD byte 0xcc).
    pub const GRAPHICS: usize = 102;
}

impl Interpreter<'_> {
    /// Creates an object of the type `guid` names and returns its ID. The
    /// object's Init and its first turn have run when this returns.
    ///
    /// On a fault the object stays registered, as far as it got, so the
    /// fault's object and frame can be inspected.
    pub fn create(&self, world: &mut World, guid: u32) -> Result<u16, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let group = self
            .machine(world, 0, 0, false)
            .definition_words(guid)
            .map_err(|trap| fail(0, trap))?[word::GROUP];
        if group != 0 {
            let lead = self.create_group(world, guid)?;
            self.finish_created_group(world, lead)?;
            return Ok(lead);
        }
        self.create_single(world, guid)
    }

    /// Like [`Self::create`], but returns `Ok(None)` when the native factory
    /// makes nothing and returns 0 (`0x440b90` non-master group member,
    /// `0x440c9b` group master with no lead tile, or `0x4409f2` -> `0x440df3`
    /// ungrouped definition types 8 and 9).
    pub(crate) fn try_create(&self, world: &mut World, guid: u32) -> Result<Option<u16>, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let words = self
            .machine(world, 0, 0, false)
            .definition_words(guid)
            .map_err(|trap| fail(0, trap))?;
        if words[word::GROUP] != 0 {
            let Some(lead) = self.try_create_group(world, guid)? else {
                return Ok(None);
            };
            self.finish_created_group(world, lead)?;
            return Ok(Some(lead));
        }
        if matches!(words[word::TYPE], 8 | 9) {
            return Ok(None);
        }
        self.create_single(world, guid).map(Some)
    }

    fn finish_created_group(&self, world: &mut World, lead: u16) -> Result<(), Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        // The factory's signal 0xe2 names the group's lead (0x440ed7),
        // and the lot runs the visitor pass if the lead's definition
        // is a person's (0x4163f7).
        let lead_guid = world.objects.get(&lead).map(|o| o.guid);
        if let Some(lead_guid) = lead_guid {
            let kind = self
                .machine(world, 0, 0, false)
                .definition_words(lead_guid)
                .map_err(|trap| fail(lead, trap))?[word::TYPE];
            if kind == 2 {
                self.visitor_pass(world).map_err(|trap| fail(lead, trap))?;
            }
        }
        Ok(())
    }

    /// This interpreter one creation deeper, to run a new object's Init
    /// and first turn with, or a fault (object 0, before anything is
    /// registered) once creations nest [`MAX_CREATION_DEPTH`] deep.
    pub(crate) fn creating(&self, guid: u32) -> Result<Self, Fault> {
        if self.creation_depth >= MAX_CREATION_DEPTH {
            return Err(Fault {
                object: 0,
                at: None,
                trap: Trap::unsupported(format!(
                    "creating an object of type 0x{guid:08X} inside {MAX_CREATION_DEPTH} \
                     nested creations (each a new object's Init or first turn making the \
                     next); the original's limit is not modeled"
                )),
            });
        }
        Ok(Self {
            creation_depth: self.creation_depth + 1,
            ..*self
        })
    }

    fn create_single(&self, world: &mut World, guid: u32) -> Result<u16, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let inner = self.creating(guid)?;
        let id = (1..=i16::MAX as u16)
            .find(|id| !world.objects.contains_key(id))
            .ok_or_else(|| fail(0, Trap::unsupported("no unused object ID".into())))?;
        let mut machine = self.machine(world, id, 0, false);
        let words = machine
            .construct(guid, false)
            .map_err(|trap| fail(id, trap))?;
        let run_init = machine
            .reset(words)
            .and_then(|run_init| machine.install_main().map(|()| run_init))
            .map_err(|trap| fail(id, trap))?;
        if run_init {
            inner.init(world, id)?;
        }
        inner.turn(world, id, TURN_BUDGET)?;
        self.machine(world, id, 0, false)
            .finish(words)
            .map_err(|trap| fail(id, trap))?;
        Ok(id)
    }

    /// Runs an object's Init tree synchronously on top of whatever its
    /// thread holds. Init gets the object's temps as its arguments and no
    /// stack object. A definition that names no Init, or one whose tree is
    /// missing, runs nothing. Init's result is ignored.
    pub(crate) fn init(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        // The original copies Init's arguments out of the eight temps
        // ([`Interpreter::callback`], 0x422d46).
        self.callback(world, id, Callback::Init as usize, 0)?;
        Ok(())
    }
}

impl<'a> Machine<'a, '_> {
    /// Steps 1 to 3: storage, registration and the date stamp. Returns the
    /// definition's words.
    ///
    /// With `person` the definition must be a person's (type 2), and the
    /// storage is a person's (the constructor 0x459327 and the
    /// post-constructor 0x45962b, as far as they make storage): five more
    /// slots, with data word 67 the number of slots less one; 256 zero
    /// person data words; no actions (a menu index of -1); no tick yet
    /// (the last decay at 0 and the room unknown, [`sims_sim::PersonTick::CONSTRUCTED`])
    /// and a new animator ([`Animator::new`], 0x587d2c) at the current
    /// clock. A person has no graphics root of its own: its skeleton draws
    /// instead (see [`Interpreter::create_person`]).
    pub(crate) fn construct(
        &mut self,
        guid: u32,
        person: bool,
    ) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        self.build(guid, person, None)
    }

    /// Steps 1 to 3 for a tile of a multi-tile object: the group's
    /// constructor (0x4227b3) and post-constructor (0x422872).
    ///
    /// The constructor builds an ordinary object's storage and then the
    /// group's links (object +0x18c to +0x1ab, vtable 0x666c20): the lead
    /// tile (+0x190, here [`Multipart::parent`]) is `lead`, or none for the
    /// lead itself; the next tile (+0x18c) is none; and the new tile joins
    /// the end of its lead's list of tiles (0x4227df to 0x4227f2, here
    /// [`World::next_parts`]). Its place in the group and its offset from
    /// the lead (+0x194 to +0x1a8) start at 0.
    ///
    /// The post-constructor (vtable +0x3c) runs an ordinary object's
    /// (0x431aaf) and then reads the tile's place in its group from its
    /// definition (0x43183c): the high byte of word 11, signed, the low
    /// byte, unsigned, and word 56 ([`word::LEVEL`]), signed. The offset
    /// stays 0 until the group's reset works it out (0x422a3b).
    ///
    /// A tile whose own definition is a door's or window's (type 8) is a
    /// portal tile (0x44099b → 0x463050, the factory's choice at 0x440a91):
    /// the same tile, then the route costs at +0x1ac start as an empty
    /// list (0x463064..0x463071, here [`Object::portal`]) and the class's
    /// table is 0x667480, whose put (0x4630d9), take-off (0x4634f2) and
    /// place test (0x463314) the port follows by the group's type, and
    /// whose load (0x463760) and old-version fix-up (0x4640ea) read and
    /// mend that list and the walls. Its post-constructor (0x4630d4) is
    /// the tile's (0x422872), and its other two own entries (0x4640c7,
    /// 0x463f4c) only draw.
    pub(crate) fn construct_tile(
        &mut self,
        guid: u32,
        lead: Option<u16>,
    ) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        self.build(guid, false, Some(lead))
    }

    /// Constructs a `"Tile Cursor"` object (type 9, `0x4215e6` / `0x421afb`
    /// -> `0x4227b3` -> `0x43189d`) registered at `id` without stamping the
    /// lot's date (so its subsequent `0x431be1` reset computes age from year
    /// 0, month 0, matching `0x4215e6`, which skips `0x431df3`).
    pub(crate) fn construct_tile_cursor(
        &mut self,
        guid: u32,
        tile: Option<Option<u16>>,
    ) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        self.build_inner(guid, false, tile, true)
    }

    fn build(
        &mut self,
        guid: u32,
        person: bool,
        tile: Option<Option<u16>>,
    ) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        self.build_inner(guid, person, tile, false)
    }

    fn build_inner(
        &mut self,
        guid: u32,
        person: bool,
        tile: Option<Option<u16>>,
        tile_cursor: bool,
    ) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        let id = self.me;
        let definition = self.definition(guid)?;
        let words = self.definition_words(guid)?;
        if person && words[word::TYPE] != 2 {
            return Err(Trap::invalid(format!(
                "0x{guid:08X} is not a person type (type {})",
                words[word::TYPE]
            )));
        }
        if tile_cursor {
            if words[word::TYPE] != 9 {
                return Err(Trap::invalid(format!(
                    "0x{guid:08X} is not a tile cursor type (type {})",
                    words[word::TYPE]
                )));
            }
        } else if tile.is_some() {
            if words[word::GROUP] == 0 || words[word::SUB_INDEX] == -1 {
                return Err(Trap::invalid(format!(
                    "0x{guid:08X} is not a tile of a multi-tile object"
                )));
            }
        } else {
            if !person && matches!(words[word::TYPE], 2 | 8 | 9) {
                return Err(Trap::unsupported(format!(
                    "the factory for object type {} is not ported",
                    words[word::TYPE]
                )));
            }
            if words[word::GROUP] != 0 {
                return Err(Trap::unsupported(format!(
                    "0x{guid:08X} belongs to a multi-tile group, whose tiles are made only \
                     through the group's factory (0x440b63)"
                )));
            }
        }
        // The base constructor allocates the definition's attribute count,
        // read as a signed word, and never fewer than 8 (0x43189d).
        let attributes = usize::try_from(words[word::ATTRIBUTES]).unwrap_or(0).max(8);
        let sprites = usize::try_from(words[word::DYNAMIC_SPRITES]).map_err(|_| {
            Trap::invalid(format!(
                "negative dynamic sprite count {}",
                words[word::DYNAMIC_SPRITES]
            ))
        })?;
        let containers = self
            .program
            .containers(definition.resource, definition.chunk);
        let slots = containers + 1 + if person { PERSON_SLOTS } else { 0 };
        let mut data = vec![0i16; 72];
        data[11] = id as i16;
        // No slot, no room, and the number of objects it can hold
        // (0x431aaf; for a person 0x45962b counts its own slots too).
        data[14] = -1;
        data[29] = -5;
        data[67] = (slots - 1) as i16;
        if !tile_cursor {
            // The date stamp: year, month, day, then hour and minute.
            let globals = &self.world.globals;
            if globals.len() < 9 {
                return Err(Trap::invalid(format!(
                    "the lot has {} globals; the factory reads its clock from them",
                    globals.len()
                )));
            }
            (data[45], data[46], data[47]) = (globals[8], globals[7], globals[1]);
            (data[24], data[21]) = (globals[0], globals[5]);
        }
        // The post-constructor (0x431aaf) moves the new object off the lot
        // (0x433e50 at 0x431b73, position (-16, -16), level 1), which works
        // its footprint out (0x433d16) facing 0: a person is 6 wide, any
        // other object as wide as its definition says (16 for 0, width at
        // 0x43519f), less the definition's insets. Verified against the
        // disassembly, but kept: the port writes the footprint of a 16-wide
        // object with no insets for every new object. Working it out
        // (`placement::footprint`) changes the footprints of eight objects
        // the Goth house's load creates (insets 0x4444, 0x2222 and 6) and
        // so the strict day and scenario pins, and no capture holds a
        // footprint to back that change yet.
        const OFF_LOT_FOOTPRINT: [i32; 4] = [-24, -24, -8, -8];
        let object = Object {
            id,
            guid,
            footprint: OFF_LOT_FOOTPRINT,
            position: OFF_LOT,
            // The save writes this word as the constant 1 (0x43428a).
            unknown_short: 1,
            attributes: vec![0; attributes],
            temps: [0; 8].into(),
            data,
            obsolete_word: 0,
            // The frame block starts empty (0x474762) and its first growth
            // takes at least 0x200 bytes (0x4745e4), so 512 holds unless
            // the first push needs more than half of that, which the port
            // does not track; kept.
            stack_capacity_bytes: 512,
            stack: Vec::new(),
            // The relationship serializer (0x4650ee) writes -1 first, as
            // its format marker (0x4650f4, 0x465105), then the list
            // (0x465543).
            relationship_flag: -1,
            relationships: Vec::new(),
            // Saved slot 0 is the tile chain; the containers follow, and a
            // person's own slots after them.
            slots: vec![
                Slot {
                    unknown: 0,
                    object: 0,
                };
                slots
            ],
            dynamic_sprites: vec![0; sprites],
            multipart: tile.map(|lead| {
                Box::new(Multipart {
                    offset: [0; 3],
                    group: tile_place(words),
                    parent: lead.map_or(0, |lead| lead as i16),
                })
            }),
            portal: (tile.is_some() && words[word::TYPE] == 8).then(Vec::new),
            person: person.then(|| Box::new(new_person())),
            // Countdown -1 and no flags.
            registry_word: Some(0xffff),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        // Frames name the code they run by the lot's type table, which
        // the original only builds when it saves. A type the table lacks
        // takes the lowest unused ID.
        let new_type = if self.world.types.values().any(|&g| g == guid) {
            None
        } else {
            Some(
                (1..=i16::MAX as u16)
                    .find(|id| !self.world.types.contains_key(id))
                    .ok_or_else(|| Trap::unsupported("no unused type ID".into()))?,
            )
        };
        if !person && words[word::GRAPHICS] & 1 != 0 {
            // An object with graphics of its own builds their root here,
            // which gets the noise records of one bone: 32 draws from the
            // C runtime's random stream (0x595d65). The graphics are not
            // modeled, so only the draws are kept. From the old
            // prototype's notes on the indicators' graphics
            // (legacy/docs/original-households.md, "Root construction
            // consumes 32 CRT draws per instance"). A trace of the
            // original agrees: its stream starts a load 64 draws on from
            // its initial state, the two indicators' worth, and is 64
            // further on again when a load has made two more.
            for _ in 0..32 {
                self.world.crt_rng.next_u15();
            }
        }
        self.world.objects.insert(id, object);
        if let Some(Some(lead)) = tile {
            let mut last = lead;
            let mut steps = 0;
            while let Some(&next) = self.world.next_parts.get(&last) {
                last = next;
                steps += 1;
                if steps > self.world.objects.len() {
                    return Err(Trap::invalid("the tiles of a group form a loop".into()));
                }
            }
            self.world.next_parts.insert(last, id);
        }
        // New objects go to the head of the registration list, and to the
        // end of their type's instance list if it has been made.
        self.world.order.insert(0, id);
        if let Some(instances) = self.world.instances.get_mut(&guid) {
            instances.push(id);
        }
        if let Some(type_id) = new_type {
            self.world.insert_type(type_id, guid);
        }
        self.world.person_ticks.remove(&id);
        self.world.animators.remove(&id);
        // A new body node starts at the identity (0x5a0646).
        self.world.reset_body_scale(id);
        self.world.person_outfits.remove(&id);
        self.world.scratch_ptrs.clear_id(id);
        self.world.base_layers.remove(&id);
        self.world.translated_bones.remove(&id);
        self.world.held_poses.remove(&id);
        self.world.stops_asked.remove(&id);
        if person {
            let clock = LOADED.clock_at(self.world.ticks as i32);
            self.world.animators.insert(id, Animator::new(clock));
            self.world
                .person_outfits
                .insert(id, sims_sim::PersonOutfit::new());
        }
        Ok(words)
    }

    /// Step 4, the storage part (0x431be1): clears the object's data,
    /// attributes and temps, keeping the words that describe where and
    /// when it was made. Returns whether Init runs: it does not for a tile
    /// of a multi-tile object, whose group resets as a whole.
    pub(crate) fn reset(&mut self, words: &[i16; DEFINITION_WORDS]) -> Result<bool, Trap> {
        let id = self.me;
        let globals = &self.world.globals;
        let (year, month, day) = (globals[8], globals[7], globals[1]);
        let object = self.me_mut()?;
        let old = std::mem::replace(&mut object.data, vec![0; 72]);
        let data = &mut object.data;
        for keep in [21, 24, 29, 41, 45, 46, 47, 67] {
            data[keep] = old[keep];
        }
        data[1] = old[1].rem_euclid(8);
        data[11] = id as i16;
        data[58] = words[word::DATA_58];
        // No container: container ID 0, slot -1. An object in a container
        // would get that container here; the factory never makes one.
        (data[2], data[3], data[14], data[26]) = (0, -1, -1, 0);
        // Age in years, and in months, by the lot's calendar, in the
        // original's wrapping 16-bit arithmetic.
        let mut years = year.wrapping_sub(old[45]);
        let mut months = month.wrapping_sub(old[46]);
        if day.wrapping_sub(old[47]) < 0 {
            months = months.wrapping_sub(1);
        }
        if months < 0 {
            months = months.wrapping_add(12);
            years = years.wrapping_sub(1);
        }
        data[18] = years;
        data[48] = months.wrapping_add(years.wrapping_mul(12));
        object.attributes.fill(0);
        object.temps.fill(0);
        object.set_countdown(-1);
        Ok(words[word::GROUP] == 0)
    }

    /// Step 4, the thread part (0x47480c): the Main tree becomes the only
    /// frame, with four zero arguments and no stack object.
    pub(crate) fn install_main(&mut self) -> Result<(), Trap> {
        let definition = self.definition(self.me()?.guid)?;
        let main = self.program.callback(definition, Callback::Main);
        if main == 0 {
            return Err(Trap::unsupported(
                "an object whose definition names no Main tree".into(),
            ));
        }
        self.clear_frames()?;
        self.enter(main, 0, &[0; 4], 4, false)
    }

    /// Step 7 (0x4521f7, 0x4457ef, 0x440e44).
    fn finish(&mut self, words: &[i16; DEFINITION_WORDS]) -> Result<(), Trap> {
        self.end_turn()?;
        self.refresh_flags()?;
        let object = self.me_mut()?;
        object.data[41] = words[word::PRICE];
        object.set_flags(flag::READY, true);
        Ok(())
    }

    /// The tail of an object's turn (0x4521f7): the lockout word counts
    /// down, and so does the first headline's duration
    /// ([`Machine::count_headline`]).
    pub(crate) fn end_turn(&mut self) -> Result<(), Trap> {
        let lockout = self.me()?.data[LOCKOUT];
        if lockout != 0 {
            self.me_mut()?.data[LOCKOUT] = lockout.wrapping_sub(1);
        }
        self.count_headline();
        Ok(())
    }

    /// Refreshes two scheduler flags (0x4457ef): whether data word 60 is
    /// nonzero, and whether the object offers something Sims choose by
    /// themselves. The countdown and the other flags stay.
    pub(crate) fn refresh_flags(&mut self) -> Result<(), Trap> {
        let advertises = self.advertises()?;
        let object = self.me_mut()?;
        object.set_flags(flag::QUEUED, object.data[60] != 0);
        object.set_flags(flag::ADVERTISES, advertises);
        Ok(())
    }

    /// Whether the object's interaction table has an entry Sims may pick
    /// by themselves (0x4358fc): one whose autonomy threshold is below 100,
    /// compared as a signed number, and whose flag bit 7 is clear.
    ///
    /// A tile of a multi-tile object advertises only if it is the tile
    /// its group's interactions go to (0x435286): when its definition's
    /// word 8 is a positive number, that is the first tile of the group
    /// whose word 8 is the same number negated, if there is one. Ported
    /// from the old prototype's `interaction_target`
    /// (legacy-final:crates/sims-vm/src/multitile.rs).
    fn advertises(&self) -> Result<bool, Trap> {
        if self.interaction_target(self.me)? != self.me {
            return Ok(false);
        }
        let definition = self.definition(self.me()?.guid)?;
        let table = self
            .program
            .interactions(definition.resource, definition.chunk)
            .map_err(Trap::unsupported)?;
        Ok(table.is_some_and(|table| {
            table
                .interactions
                .iter()
                .any(|entry| (entry.autonomy as i32) < 100 && entry.flags & 128 == 0)
        }))
    }
}

impl Machine<'_, '_> {
    /// The object a Sim's interactions with `id` go to (0x435286): `id`
    /// itself, unless it is a tile of a multi-tile object whose
    /// definition's word 8 is a positive number. Then it is the first tile
    /// of the group whose word 8 is the same number negated, if there is
    /// one. Ported from the old prototype's `interaction_target`
    /// (legacy-final:crates/sims-vm/src/multitile.rs).
    pub(crate) fn interaction_target(&self, id: u16) -> Result<u16, Trap> {
        let object = self
            .world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?;
        let words = self.definition_words(object.guid)?;
        if words[word::GROUP] != 0 && words[word::TARGET] > 0 && object.multipart.is_some() {
            for part in self.interpreter().parts(self.world, id)? {
                let guid = self.world.objects[&part].guid;
                if self.definition_words(guid)?[word::TARGET] == -words[word::TARGET] {
                    return Ok(part);
                }
            }
        }
        Ok(id)
    }
}

/// A tile's place in its group, from its definition (0x43183c and
/// 0x422872): the high byte of word 11 as a signed number, its low byte,
/// and word 56.
fn tile_place(words: &[i16; DEFINITION_WORDS]) -> [i32; 3] {
    let sub = words[word::SUB_INDEX];
    [
        i32::from(sub >> 8),
        i32::from(sub as u16 & 0xff),
        i32::from(words[word::LEVEL]),
    ]
}

/// A new person's own storage (0x459327): no appearance or clips yet, 256
/// zero data words, and no actions. An empty action has menu index -1, as
/// the capture of a new person shows.
///
/// The motives are what their constructor (0x420f6a) leaves: all 0 but
/// energy (motive 5), 70 (the constant at 0x666a5c), and hunger (motive
/// 7), -40 (0xc2200000). Of the values the last decay left, energy is 70
/// too and the rest 0.
fn new_person() -> Person {
    let mut motives = [0.0; 16];
    let mut previous_motives = [0.0; 16];
    (motives[5], motives[7], previous_motives[5]) = (70.0, -40.0, 70.0);
    let idle = Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives,
        motives,
        data: vec![0; PERSON_WORDS],
        routing_frames: 0,
        active: idle.clone(),
        last: idle,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }
}
