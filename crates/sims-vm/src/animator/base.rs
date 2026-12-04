//! Dispatching the base layer: starting base clips, seats, specials, carries and postures, and the foreground.

use super::*;

impl Interpreter<'_> {
    /// The state's code (the jump table at 0x58faa2), run again each time
    /// a state hands over to another (0x58f089).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        position: [i32; 3],
        direction: i16,
        now: i32,
    ) -> Result<(), Trap> {
        for _ in 0..REDISPATCH {
            let next = match a.state {
                0 => {
                    if a.follow_rate {
                        let layer = a.foreground.as_mut().ok_or_else(|| {
                            Trap::unsupported(
                                "the animator follows its speed with no foreground clip; the \
                                 original reads through a null pointer (0x58f0b6)"
                                    .into(),
                            )
                        })?;
                        let speed = if layer.speed.ext() >= Ext::ZERO {
                            a.rate
                        } else {
                            (-a.rate.ext()).to_f32()
                        };
                        layer.set_speed(speed);
                    }
                    Next::Done
                }
                1 | 2 => self.seated(world, id, a)?,
                3 => {
                    // 0x58dd8f: `sahf; je`, so a position that is not a
                    // number counts as unset too (an unordered compare
                    // sets ZF).
                    if a.position.iter().any(|&p| {
                        !matches!(
                            p.ext().partial_cmp(&UNSET.ext()),
                            Some(Ordering::Less | Ordering::Greater)
                        )
                    }) {
                        place(a, position, direction);
                        Next::Done
                    } else {
                        self.stand(world, id, a, now)?
                    }
                }
                4 => turn(world, id, a)?,
                5 => sidestep_step(world, id, a)?,
                6 | 11 => self.stop_walk(world, id, a, now)?,
                7 => stop_backward(world, id, a)?,
                8 => {
                    // 0x58f2f8: the walk flag (and +0x290) set; the
                    // update goes to its tail (0x58f304).
                    a.walking = true;
                    Next::Done
                }
                9 | 10 => self.follow(world, id, special, a, now)?,
                12 => hold(a),
                // 0x58dd70: any other state (compared without sign) goes
                // to the tail.
                _ => Next::Done,
            };
            if let Next::Done = next {
                return Ok(());
            }
        }
        Err(Trap::unsupported(format!(
            "the animator changed state {REDISPATCH} times in one tick"
        )))
    }

    /// The base layer brought up to date (virtual function 0x58,
    /// 0x590430; the module documentation, step 4). `flags` is the
    /// definition's word 102.
    pub(crate) fn update_base(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        flags: i16,
    ) -> Result<(), Trap> {
        let words = &world
            .objects
            .get(&id)
            .and_then(|o| o.person.as_ref())
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data;
        let posture = i32::from(words.get(POSTURE).copied().unwrap_or(0));
        let kind = words.get(KIND).copied().unwrap_or(0);
        if a.posture != posture {
            // 0x592878 removes the base slot's layer at once (0x5a0a7b),
            // which marks the skin's layers changed (0x5991d4). A clip
            // Animate Sim put there goes the same way.
            clear_base(world, id, a);
        }
        // A layer in the slot stays for a person of kind at most 1,
        // whoever started it; for any other kind the posture's clip
        // replaces it, a clip Animate Sim put there included.
        if flags & 4 == 0 && !(a.base.is_filled() && kind <= 1) {
            a.posture = posture;
            if let Some(selection) = base_selection(posture) {
                read_appearance_if_stale(
                    self.catalog,
                    world,
                    self.program,
                    id,
                    &mut a.profile_stale,
                )?;
                // 0x5904af: with no name the lookup gives no clip, and
                // nothing starts.
                let Some(name) = self.posture_clip(world, id, selection)? else {
                    return Ok(());
                };
                let now = a.clock_at(world.ticks as i32);
                self.start_base(world, id, a, &name, false, now)?;
                a.base = Base::Posture;
            }
        }
        Ok(())
    }

    /// Starts clip `name` in person `id`'s base slot at clock `now`
    /// (virtual function 0x100, 0x592726, then +0x40 = 1 and 0x59867f
    /// with -10, as 0x5904b9 and Animate Sim's 0x58957e both do): the
    /// slot is emptied first (virtual function 0x104, 0x592878, at once)
    /// and the new layer made at priority 1 at the clock, forward from
    /// phase 0 or, with `reverse`, backward from phase 1 (0x597a88,
    /// 0x59281b); then it repeats (end mode 1) at priority -10. Either
    /// step marks the skin's layers changed. The caller says what the
    /// slot holds ([`Animator::base`]); the layer goes to
    /// [`World::base_layers`].
    ///
    /// Fails for what is not ported: a name no file holds, which the
    /// lookup (0x592625, 0x59dc32) or the start (0x592726 failing at
    /// 0x592748) would pass over.
    pub(crate) fn start_base(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        name: &str,
        reverse: bool,
        now: i32,
    ) -> Result<(), Trap> {
        let clip =
            self.program.animations.clip(name).map_err(|e| {
                unsupported("0x59dc32", &format!("finds no base clip {name:?}: {e}"))
            })?;
        let bound = crate::people::clip_binds(&self.program.people, world, id, clip)?;
        let mut layer = Layer::start(
            name,
            F32::from_bits(clip.duration),
            clip.frames,
            bound,
            clip.tracks.len(),
            reverse,
            now,
        );
        layer.mode = 1;
        layer.priority = BASE_PRIORITY;
        world.base_layers.insert(id, layer);
        a.skin_dirty = true;
        Ok(())
    }

    /// The definition word 102 of person `id`'s type, whose bit 2 keeps
    /// the base layer from starting.
    pub(crate) fn base_flags(&self, world: &mut World, id: u16) -> Result<i16, Trap> {
        let guid = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .guid;
        Ok(self.machine(world, id, 0, false).definition_words(guid)?[DEFINITION_FLAGS])
    }

    /// States 1 and 2, sitting and the posture after it (0x58f0eb,
    /// 0x58f12e): a foreground clip that still plays is cleared (virtual
    /// function 0xfc, 0x586b63; see [`Animator::clear_foreground`]), the base
    /// layer's posture forgotten (+0x198 = -1) and the base layer brought
    /// up to date (virtual function 0x58, [`Interpreter::update_base`]),
    /// except in state 1 while person word 78 (+0x628) is set. Either way
    /// the animator stops walking ([`Animator::walking`], 0x58f117); the
    /// route's position fields (+0x24, +0x28) and +0x290, cleared with
    /// it, are not kept.
    fn seated(&self, world: &mut World, id: u16, a: &mut Animator) -> Result<Next, Trap> {
        let held = a.state == 1 && person_word(world, id, SEATED_HOLD)? != 0;
        if a.foreground.is_some() && !held {
            a.clear_foreground();
            a.posture = -1;
            let flags = self.base_flags(world, id)?;
            self.update_base(world, id, a, flags)?;
        }
        a.walking = false;
        Ok(Next::Done)
    }
}

impl Interpreter<'_> {
    /// Plays one of the posture's clips in the foreground (virtual
    /// function 0xf8, 0x5926d7), unless the foreground already plays the
    /// clip of that number. The clip is looked up by name (0x592625,
    /// which first reads the person's appearance again if the animator
    /// says so) and started (0x592726) at the clock, forward, at speed 1:
    /// the next foreground clip's raised priority is used up (+5, which
    /// marks the skin's layers changed) and the layer joins the skin. Its
    /// end mode (layer +0x40) becomes `mode`; a clip already playing keeps
    /// its own.
    ///
    /// The layer's timed events are handled as it plays
    /// (`clip_events.rs`).
    ///
    /// A layer the foreground slot already holds, of another clip, leaves
    /// the skin first (virtual function 0x104, 0x592878, called at
    /// 0x59275c).
    ///
    /// Fails for what is not ported: a clip that is not found (the
    /// original then reads through a null pointer).
    pub(super) fn start_clip(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        selection: usize,
        now: i32,
        mode: i32,
    ) -> Result<(), Trap> {
        if a.foreground.is_some() && a.selection == selection as i32 {
            return Ok(());
        }
        read_appearance_if_stale(self.catalog, world, self.program, id, &mut a.profile_stale)?;
        let name = self.posture_clip(world, id, selection)?;
        a.selection = selection as i32;
        let name = name.ok_or_else(|| {
            unsupported("0x592726", &format!("has no name for its clip {selection}"))
        })?;
        let clip = self.clip(&name)?;
        let bound = crate::people::clip_binds(&self.program.people, world, id, clip)?;
        start_foreground(a, &name, clip, bound, false, now);
        a.foreground
            .as_mut()
            .expect("the foreground was just started")
            .mode = mode;
        Ok(())
    }

    /// The stop of a person whose word 64 is set (0x58ef8e), from the end
    /// of its path (0x58e83b), its slowing down there (0x58e936) or a stop
    /// asked for under way (0x58ef2f). The caller has set why it stops
    /// (+0x288: 1 at the end of the path, 3 when asked) and where it is to
    /// stop: the start of the stop (+0x1d0 to +0x1d8) and the destination
    /// (+0x1c4 to +0x1cc and +0x1dc to +0x1e4).
    ///
    /// With +0x290 clear the animator stands at once (state 3): the route's
    /// end follows why it stopped (1 gives -1, 2 gives 2, 3 gives 3), and
    /// the start, the destination and the noted destination all become the
    /// position.
    ///
    /// With +0x290 set the stop plays the walk's stop backward: state 7,
    /// the progress (+0x1ec) 1 and the selection 0x13; the posture's clip
    /// 0x13 is looked up (virtual function 0xf4, 0x592625, which first
    /// reads the person's appearance again if the animator says so) and,
    /// if it has a name, starts in the foreground slot backward (virtual
    /// function 0x100 with 1: speed -1 from phase 1, end mode 0;
    /// [`start_foreground`]). Without a name, or with one no animation file
    /// defines (a null clip, 0x58f036), nothing starts and the slot keeps
    /// what it holds.
    ///
    /// Either way the state's code runs again (0x58f089).
    ///
    /// +0x290 is not kept: `walking` is what it holds. The two differ only
    /// briefly: the turn on the spot of [`Interpreter::head`] clears
    /// [`Animator::walking`] alone, the stop on a timer clears +0x290 alone
    /// and the walk's step sets +0x290 alone; each is followed in the same
    /// tick, or before the walk is followed again, by code that writes both
    /// the same, except a turn on the spot made at once, which needs a turn
    /// of 0.8 or more within 0.0625 over the speed: a person of kind above
    /// 1 at a speed below about 0.078. A stop asked for under way always
    /// follows the walk's step (`walking` is then passed as true).
    ///
    /// Fails for what is not ported: a person of kind above 1 stopping at
    /// the end of its path (see above), and a clip name whose lookup is
    /// ambiguous ([`Interpreter::clip_if_defined`]).
    pub(super) fn stop_special(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        walking: bool,
        now: i32,
    ) -> Result<Next, Trap> {
        if !walking {
            a.state = 3;
            match a.motion.near_end {
                1 => a.arrival = -1,
                2 => a.arrival = 2,
                3 => a.arrival = 3,
                _ => {}
            }
            a.motion.turn_from = a.position;
            a.motion.turn_destination = a.position;
            a.destination = a.position;
            return Ok(Next::Again);
        }
        a.state = 7;
        a.motion.progress = ONE;
        a.selection = STOP_WALK as i32;
        read_appearance_if_stale(self.catalog, world, self.program, id, &mut a.profile_stale)?;
        // 0x58f036: no clip (no name, or a name no file defines) starts
        // nothing, and the foreground already playing goes on.
        if let Some(name) = self.posture_clip(world, id, STOP_WALK)?
            && let Some(clip) = self.clip_if_defined(&name)?
        {
            let bound = crate::people::clip_binds(&self.program.people, world, id, clip)?;
            start_foreground(a, &name, clip, bound, true, now);
        }
        Ok(Next::Again)
    }

    /// The stop at the end of a path of a person whose word 64 is set
    /// (0x58e93c to 0x58e98d, from 0x58e83b and 0x58e936): the start of
    /// the stop becomes the position, and the destination, noted too, the
    /// end point `end` and the direction to face there. Then
    /// [`Interpreter::stop_special`] with +0x290 as `walking` holds it.
    pub(super) fn stop_special_at_end(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        [end_x, end_y, facing]: [Ext; 3],
        now: i32,
    ) -> Result<Next, Trap> {
        if person_word(world, id, KIND)? > 1 {
            return Err(unsupported(
                "0x58ef8e",
                "stops at the end of its path for a person of kind above 1 whose word 64 is set, \
                 where +0x290 (not kept) may differ from the walk flag",
            ));
        }
        a.motion.turn_from = a.position;
        let to = [end_x, end_y, facing].map(Ext::to_f32);
        a.motion.turn_destination = to;
        a.destination = to;
        let walking = a.walking;
        self.stop_special(world, id, a, walking, now)
    }

    /// Starts the animator's own carry clip in the carry slot, the slot
    /// already empty (0x5903fc to 0x590421). The posture's clip 0x26 is
    /// looked up (virtual function 0xf4, 0x592625, which first reads the
    /// person's appearance again if the animator says so) and started in
    /// the slot (virtual function 0x100, 0x592726) at the clock, forward,
    /// at speed 1, to stop at its end (end mode 0, 0x592823): made at
    /// priority 1, it goes in before the first layer of the skin whose
    /// priority is above that (0x599128). Then it takes priority 10
    /// (0x59867f), which marks the skin's layers changed. Unlike a
    /// script's carry clip, the carry mode stays as the tick set it, so
    /// the next tick chooses again.
    ///
    /// Fails for what is not ported: a clip that is not found. The
    /// original leaves the slot empty then (0x59040a, or 0x592726 failing
    /// at 0x59274a) and still notes the carry clip chosen.
    pub(super) fn start_carry(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
    ) -> Result<(), Trap> {
        read_appearance_if_stale(self.catalog, world, self.program, id, &mut a.profile_stale)?;
        let name = self.posture_clip(world, id, CARRY)?.ok_or_else(|| {
            unsupported(
                "0x59db2f",
                &format!("has no name for its carry clip {CARRY:#x}"),
            )
        })?;
        let clip =
            self.program.animations.clip(&name).map_err(|e| {
                unsupported("0x59dc32", &format!("finds no carry clip {name:?}: {e}"))
            })?;
        let bound = crate::people::clip_binds(&self.program.people, world, id, clip)?;
        let mut layer = Layer::start(
            &name,
            F32::from_bits(clip.duration),
            clip.frames,
            bound,
            clip.tracks.len(),
            false,
            now,
        );
        a.carry_first = a.foreground.as_ref().is_some_and(|l| l.priority > 1);
        layer.priority = 10;
        a.skin_dirty = true;
        a.carry = Some(layer);
        Ok(())
    }

    /// The name of one of the posture's clips (0x59db2f), counted from 0:
    /// the type's own table first; then the global table for the person's
    /// age (word 58 at most 17) or, for an adult, sex (bit 0 of word 65);
    /// then the global table 150. An empty name counts as none.
    ///
    /// For a person whose word 64 is set (in a pool) the pool's table for
    /// its age or sex (158, 159, 160) comes first instead, and the type's
    /// own table is not used: 0x59db55 still reads it, but the lookup there
    /// replaces the own table's name whatever it finds (0x59dba7 to
    /// 0x59dbbc; a missing entry stores null at 0x59dbbc), and when it
    /// finds none or an empty one the lookup goes on to the global tables
    /// (0x59dbba, 0x59dbbe).
    /// The old prototype's `posture_name`
    /// (legacy-final:crates/sims-vm/src/animation.rs) reads the same tables.
    ///
    /// The type's own table is read as the string loader finds it
    /// ([`crate::program::LibraryData::loader_strings`]). **Kept**: the
    /// loader that copies it for the posture (0x401039) also lowercases
    /// A to Z in each entry (0x4010fa..0x401110), and the port keeps the
    /// spelling the file has, which then names the layer's clip. The global
    /// tables, which the game preloads (`[0x6f7698]`), from
    /// [`crate::program::LibraryData::strings`], whose loading is not traced.
    pub(crate) fn posture_clip(
        &self,
        world: &World,
        id: u16,
        selection: usize,
    ) -> Result<Option<String>, Trap> {
        let pool = person_word(world, id, SPECIAL)? != 0;
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| {
                Trap::invalid(format!("no definition for GUID 0x{:08X}", object.guid))
            })?;
        let lookup = |resource: usize, table: u16| {
            self.program
                .libraries
                .get(&resource)
                .and_then(|l| l.strings.get(&table))
                .and_then(|s| s.get(selection))
                .filter(|name| !name.is_empty())
                .cloned()
        };
        let child = person_word(world, id, AGE)? <= 17;
        let global = self.program.global;
        if pool {
            let table = if child {
                POOL_CHILD_NAMES
            } else {
                POOL_NAMES + (person_word(world, id, KIND)? as u16 & 1)
            };
            if let Some(name) = lookup(global, table) {
                return Ok(Some(name));
            }
        } else {
            // The type's own table goes through the string loader
            // (0x59db55 -> 0x457b84 -> 0x456840 -> 0x401039 -> 0x4702f9 ->
            // 0x46feac).
            let own = match self.program.libraries.get(&definition.resource) {
                Some(library) => library
                    .loader_strings(OWN_NAMES)
                    .map_err(|why| Trap::unsupported(format!("a posture clip's {why}")))?,
                None => None,
            };
            if let Some(name) = own
                .and_then(|s| s.get(selection))
                .filter(|name| !name.is_empty())
            {
                return Ok(Some(name.clone()));
            }
        }
        let table = if child {
            CHILD_NAMES
        } else {
            ADULT_NAMES + (person_word(world, id, KIND)? as u16 & 1)
        };
        Ok(lookup(global, table).or_else(|| lookup(global, NAMES)))
    }

    /// The distance the walk looks ahead (0x58e6cb): half of +0x200, the
    /// stride of the posture's clip 0x14 halved, or, with data word 17
    /// set, half of +0x1fc, that of clip 0x15 halved (0x588438;
    /// [`Interpreter::stride`]).
    pub(super) fn look_ahead(&self, world: &World, id: u16, pace: i16) -> Result<Ext, Trap> {
        let clip = if pace != 0 { RUN } else { WALK };
        Ok((self.stride(world, id, clip, true)? * HALF.ext()).single())
    }
}

/// Starts clip `name` in the foreground slot at clock `now` (virtual
/// function 0x100, 0x592726): a layer already in the slot leaves the
/// skin first (virtual function 0x104, 0x592878, called at 0x59275c); the
/// new layer starts forward from phase 0 at speed 1 or, with `reverse`,
/// backward from phase 1 at speed -1 (0x597a88, 0x59281b), to stop at its
/// end (layer +0x40 = 0); the next foreground clip's raised priority is
/// used up (+5); the skin's layers are marked changed, and the new layer
/// goes in before the carry layer (priority 10). `bound` is whether the
/// layer binds a motion ([`crate::people::clip_binds`]).
fn start_foreground(
    a: &mut Animator,
    name: &str,
    clip: &sims_content::Clip,
    bound: bool,
    reverse: bool,
    now: i32,
) {
    if a.foreground.take().is_some() {
        a.skin_dirty = true;
    }
    let mut layer = Layer::start(
        name,
        F32::from_bits(clip.duration),
        clip.frames,
        bound,
        clip.tracks.len(),
        reverse,
        now,
    );
    if a.promote {
        a.promote = false;
        layer.priority += 5;
    }
    layer.mode = STOP;
    a.skin_dirty = true;
    a.foreground = Some(layer);
    a.carry_first = false;
}

/// The heading of an offset `dx`, `dy` along the position's first and
/// second coordinates (0x58eb47 to 0x58ebbe, and 0x58e76c to 0x58e7c7
/// for the end of a path): the offset's angle (virtual function 0x98,
/// 0x5920c6: the arctangent, plus a whole turn when below 0) in eighths
/// of a turn, plus 2, put into 0 to 8 by whole turns. The offset is
/// passed as two stored floats.
pub(super) fn heading(dx: Ext, dy: Ext) -> Ext {
    let mut angle = Ext::atan2(dy.to_f32(), dx.to_f32());
    let turn = (PI.ext() + PI.ext()).single();
    if !at_least(angle, Ext::ZERO) {
        angle = (angle + turn).single();
    }
    let eight = Ext::from_i32(TURN);
    let mut heading = (((angle * EIGHT.ext()).single() / turn).single() + TWO.ext()).single();
    while !at_least(heading, Ext::ZERO) {
        heading = (heading + eight).single();
    }
    while at_least(heading, eight) {
        heading = (heading - eight).single();
    }
    heading
}

/// Whether the skin's update reaches the carry layer before the
/// foreground layer: the lower priority first (0x5991fd), and between
/// equal priorities the order of the skin's list
/// ([`Animator::carry_first`]).
pub(crate) fn carry_first(a: &Animator) -> bool {
    match (&a.carry, &a.foreground) {
        (Some(carry), Some(foreground)) => match carry.priority.cmp(&foreground.priority) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal => a.carry_first,
        },
        _ => a.carry_first,
    }
}

/// Empties person `id`'s base slot, if it holds a layer (virtual
/// function 0x104, 0x592878): the base slot's layer is always removed at
/// once (0x592890, 0x5a0a7b), which marks the skin's layers changed
/// (0x5991d4).
pub(crate) fn clear_base(world: &mut World, id: u16, a: &mut Animator) {
    if a.base.is_filled() {
        a.base = Base::Empty;
        a.skin_dirty = true;
    }
    world.base_layers.remove(&id);
}
