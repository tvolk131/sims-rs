//! Walking: the head, the stop walk, each walk step, strides and footfalls, clips and starting a route.

use super::*;

impl Interpreter<'_> {
    /// The animator heads for a point ahead (0x58eb29), `dx` and `dy` away
    /// along its position's first and second coordinates, `distance` the
    /// square of the way there. An offset of no length (within
    /// [`EPSILON`]) leaves the state as it is.
    ///
    /// The heading is the offset's angle (virtual function 0x98,
    /// 0x5920c6) in eighths of a turn, plus 2, put into 0 to 8; the turn
    /// d is the heading less the position's direction, put into -4 to 4.
    /// Both are loops of whole turns.
    ///
    /// A turn of 2 eighths or more either way (0.8 for a person of kind
    /// above 1; at a speed below 1, 2 over the speed) is made on the spot
    /// first (0x58ec51): the destination becomes the position with the
    /// heading, the walk flag is cleared and the animator stands (state
    /// 3). A smaller turn walks ([`Interpreter::walk`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn head(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        offset: [Ext; 2],
        distance: Ext,
        now: i32,
    ) -> Result<Next, Trap> {
        if distance.abs() <= EPSILON.ext() {
            return Ok(Next::Done);
        }
        let [dx, dy] = offset;
        let heading = heading(dx, dy);
        let mut d = (heading - a.position[2].ext()).single();
        while at_least(d, FOUR.ext()) {
            d = (d - EIGHT.ext()).single();
        }
        while !at_least(d, (-FOUR.ext()).single()) {
            d = (d + EIGHT.ext()).single();
        }
        let slow = !at_least(a.rate.ext(), Ext::from_f64_bits(ONE_DOUBLE));
        let small = person_word(world, id, KIND)? > 1;
        let mut limit = TWO.ext();
        if slow {
            limit = (limit / a.rate.ext()).single();
        }
        if small {
            limit = SMALL_TURN.ext();
        }
        // Beyond the limit either way, or not a number.
        let above = matches!(d.partial_cmp(&(-limit).single()), Some(Ordering::Greater));
        if at_least(d, limit) || !above {
            a.destination = [a.position[0], a.position[1], heading.to_f32()];
            a.state = 3;
            a.walking = false;
            return Ok(Next::Again);
        }
        self.walk(world, id, special, a, d, offset, distance, now)
    }

    /// State 6 (0x58e125): the person starts its walk with the posture's
    /// clip 0x13, which carries it one clip's distance straight ahead.
    ///
    /// When that clip is not the selection yet, it starts (virtual
    /// function 0xf8, [`Interpreter::start_clip`]) to stop at its end; the
    /// speed and the speed wanted both become the speed wanted (0x588fa0,
    /// [`wanted_rate`], in state 6) and the clip takes it (0x598636). The
    /// start (+0x1d0, +0x1d4) becomes the position, and the destination
    /// (+0x1c4, +0x1c8) the position plus the clip's distance times a
    /// third times 16 (0x668390, 0x666a54) along the direction: its angle
    /// is (direction + 6) times 45 times pi times 1/180, in radians. The
    /// cosine is stored as a float first, which matches the FPU for
    /// directions within about 41700 eighths; the sine is used as the FPU
    /// leaves it, 64 bits, where the port has libm's double: kept at
    /// rounding boundaries (`stop_walk_destination` gives the addresses).
    ///
    /// Then, each tick: the walk flag is cleared (and +0x290, not kept)
    /// and the clip takes the animator's speed. While the clip's phase t
    /// is below 0.95 (0x672020; not a number counts as below) the
    /// position goes from the start to the destination in step with it,
    /// (1 - t) times the start plus t times the destination. From 0.95 on
    /// the clip is cleared (virtual function 0xfc), the position becomes
    /// the destination, the destination's direction the position's, the
    /// walk flag is set and the animator follows its route again (state
    /// 9, whose code runs, 0x58e242). The original also sets global
    /// 0x6f6d68 to 10, which is not kept.
    ///
    /// State 11 (0x58e377), which a walk with data word 17 set goes to,
    /// is the same code with the posture's clip 0x16 in place of 0x13; it
    /// ends in state 10 (0x58e494), and sets the global to 12.
    pub(super) fn stop_walk(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
    ) -> Result<Next, Trap> {
        // 0x58e377: state 11 starts with clip 0x16 and goes on to state 10.
        let (clip, then) = if a.state == 11 {
            (STOP_RUN, 10)
        } else {
            (STOP_WALK, 9)
        };
        if a.selection != clip as i32 {
            self.start_clip(world, id, a, clip, now, STOP)?;
            let pace = datum(world, id, PACE)?;
            let kind = person_word(world, id, KIND)?;
            let wanted = wanted_rate(pace, a.state, kind).to_f32();
            a.rate = wanted;
            a.target = wanted;
            let layer = a.foreground.as_mut().ok_or_else(|| {
                unsupported(
                    "0x58e15a",
                    "starts its walk with no clip: it reads through a null pointer",
                )
            })?;
            layer.set_speed(wanted);
            let clip = self.clip(&layer.clip)?;
            a.motion.turn_from[0] = a.position[0];
            a.motion.turn_from[1] = a.position[1];
            let [x, y] = stop_walk_destination(a.position, F32::from_bits(clip.distance));
            a.destination[0] = x;
            a.destination[1] = y;
        }
        a.walking = false;
        let rate = a.rate;
        let layer = a.foreground.as_mut().ok_or_else(|| {
            unsupported(
                "0x58e1e4",
                "walks with no clip: it reads through a null pointer",
            )
        })?;
        layer.set_speed(rate);
        let from = [a.motion.turn_from[0], a.motion.turn_from[1]];
        let to = [a.destination[0], a.destination[1]];
        if let Some([x, y]) = stop_walk_step(from, to, layer.phase) {
            a.position[0] = x;
            a.position[1] = y;
            return Ok(Next::Done);
        }
        a.clear_foreground();
        a.position[0] = a.destination[0];
        a.position[1] = a.destination[1];
        a.destination[2] = a.position[2];
        a.state = then;
        a.walking = true;
        Ok(Next::Again)
    }

    /// The walk (0x58ec8a to 0x58f089), one tick of it, turning by `d`
    /// towards the point ahead at `offset` (squared distance `distance`).
    ///
    /// 1. The turn is held to a fifth of an eighth either way (0.057 for a
    ///    person of kind above 1; at a speed below 1, divided by the
    ///    speed) and added to the direction (virtual function 0xd0,
    ///    0x58488b), which goes to object data word 1 (0x5920e8).
    /// 2. A walk not yet going ([`Animator::walking`] clear and the
    ///    selection not a walk clip, 0x14 or 0x15) whose turn was not
    ///    held stops instead when the point is further than the stopping
    ///    distance (+0x1f8, or +0x204 with data word 17 set), and so does
    ///    any for a person whose word 64 is set: it goes to state 6, or
    ///    11 with data word 17 1 (0x58ed52), and that state's code runs
    ///    ([`Interpreter::stop_walk`]).
    /// 3. The walk flag is set. The clip (0x14 in state 9, 0x15 in state
    ///    10, where data word 17 clear makes it state 9 first, else 0)
    ///    plays in the foreground, repeating ([`Interpreter::start_clip`]
    ///    with end mode 1), at the animator's speed (0x598636), from the
    ///    phase of the clip playing before if that one moves the person
    ///    ([`sims_content::Clip::moving`]), else from 0.
    /// 4. The step: the clip's distance times 16/3 over its duration at
    ///    the layer's speed in ticks of 42 milliseconds (virtual function
    ///    0x38, 0x585502), along the offset made one long. Its end,
    ///    rounded to whole units, is moved onto the person's path where
    ///    the path is nearer ([`snap_to_path`], 0x48313e), and the person must fit
    ///    there (virtual function 0x54, [`Interpreter::fits`]). A person
    ///    who does not stays put: the route's end becomes 3 (0x58f682)
    ///    and the update goes to its tail. Otherwise the person is put
    ///    there (virtual function 0x88, 0x45e4e9: the
    ///    placement, 0x433340, telling the registry, then the room,
    ///    0x45e43d) and the animator's position becomes the step's end,
    ///    unrounded.
    ///
    /// The step is kept (+0x294, +0x298) for the end of the path
    /// ([`Interpreter::end_of_path`]). The original also sets +0x290,
    /// which is not kept ([`Interpreter::stop_special`]). With +0x28c
    /// set (the end of a path sets it) the walk goes on without asking
    /// whether to stop (0x58ed15). The original sets global 0x6f6d64 to
    /// 3, which is not kept.
    #[allow(clippy::too_many_arguments)]
    fn walk(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        d: Ext,
        offset: [Ext; 2],
        distance: Ext,
        now: i32,
    ) -> Result<Next, Trap> {
        let pace = datum(world, id, PACE)?;
        let mut limit = if person_word(world, id, KIND)? > 1 {
            SMALL_STEER
        } else {
            STEER
        }
        .ext();
        if !at_least(a.rate.ext(), Ext::from_f64_bits(ONE_DOUBLE)) {
            limit = (limit / a.rate.ext()).single();
        }
        let low = -limit;
        let (d, held) = if !at_least(d, low) {
            (low, true)
        } else if d > limit {
            (limit, true)
        } else {
            (d, false)
        };
        a.position[2] = (d + a.position[2].ext()).single().to_f32();
        set_datum(world, id, DIRECTION, direction_word(a.position[2]))?;
        let going = a.motion.finishing != 0
            || a.walking
            || a.selection == WALK as i32
            || a.selection == RUN as i32;
        if !going {
            let stop = |clip| -> Result<bool, Trap> {
                let stop = self.stride(world, id, clip, false)?;
                Ok(distance > (stop * stop).single())
            };
            if special != 0 || (!held && stop(if pace == 1 { STOP_RUN } else { STOP_WALK })?) {
                // 0x58ed52: state 6, or 11 with data word 17 1; +0x24
                // and +0x28 become 0 (not kept); that state's code runs.
                a.state = if pace == 1 { 11 } else { 6 };
                return Ok(Next::Again);
            }
        }

        a.walking = true;
        if a.state == 10 && pace == 0 {
            a.state = 9;
        }
        let selection = match a.state {
            9 => WALK,
            10 => RUN,
            _ => 0,
        };
        let phase = match &a.foreground {
            Some(layer) if self.clip(&layer.clip)?.moving => layer.phase,
            _ => F32::ZERO,
        };
        self.start_clip(world, id, a, selection, now, REPEAT)?;
        let rate = a.rate;
        let layer = a.foreground.as_mut().ok_or_else(|| {
            unsupported(
                "0x58edd8",
                "found no clip to walk with: it reads through a null pointer",
            )
        })?;
        layer.set_speed(rate);
        layer.phase = phase;
        Ok(self
            .walk_step(world, id, special, a, offset, distance, now)?
            .unwrap_or(Next::Done))
    }

    /// One step of the walk (0x58edec to 0x58f04d): the clip's distance
    /// times 16/3 over its duration at the layer's speed in ticks of 42
    /// milliseconds, along `offset` made one long (`distance` is the
    /// square of its length; one within [`EPSILON`] counts as 1). The
    /// step is kept ([`sims_sim::animator::Motion::step`]). Its end,
    /// rounded to whole units, is moved onto the person's path, the
    /// person must fit there, and is put there; the animator's position
    /// becomes the step's end, unrounded. Returns None when the walk goes
    /// on. Returns the tail ([`Next::Done`]), with the route's end set to
    /// 3, when the person does not fit there (nothing moved), or when a
    /// stop asked for under way ends the route once the person is put
    /// (0x58f682). For a person whose word 64 is set such a stop is made
    /// as the walk's stop played backward (0x58ef2f): why it stops
    /// (+0x288) becomes 3, the start of the stop, the destination and the
    /// noted destination the position, and
    /// [`Interpreter::stop_special`] runs with +0x290 set (0x58edec), which
    /// hands over to state 7. See [`Interpreter::walk`].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn walk_step(
        &self,
        world: &mut World,
        id: u16,
        special: i16,
        a: &mut Animator,
        offset: [Ext; 2],
        distance: Ext,
        now: i32,
    ) -> Result<Option<Next>, Trap> {
        let layer = a.foreground.as_ref().ok_or_else(|| {
            unsupported(
                "0x58edf6",
                "steps with no foreground clip: it reads through a null pointer",
            )
        })?;
        let clip = self.clip(&layer.clip)?;
        let duration = (F32::from_bits(clip.duration).ext() / layer.speed.ext()).single();
        let length =
            ((F32::from_bits(clip.distance).ext() * THIRD.ext()).single() * SIXTEEN.ext()).single();
        let ticks = (duration / Ext::from_i32(TICK_MILLISECONDS)).single();
        let speed = (length / ticks).single();
        let square = if distance.abs() > EPSILON.ext() || distance.is_nan() {
            distance
        } else {
            Ext::from_i32(1)
        };
        let norm = square.sqrt().single();
        let [dx, dy] = offset;
        let step_x = ((speed * dx).single() / norm).single();
        let step_y = ((speed * dy).single() / norm).single();
        a.motion.step = [step_x.to_f32(), step_y.to_f32()];
        let x = (step_x + a.position[0].ext()).single();
        let y = (step_y + a.position[1].ext()).single();
        let round = |v: Ext| (v + HALF.ext()).single().to_i32_truncate();
        let path = world
            .routing
            .routes
            .get(&id)
            .map(|r| r.path.clone())
            .unwrap_or_default();
        // Path points hold the second coordinate first.
        let [second, first] = snap_to_path(&path, [round(y), round(x)], a.motion.segment)?;
        let level = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .position[2];
        let to = [first, second];
        if !self.fits(world, id, to, level).map_err(|f| f.trap)? {
            // 0x58eecb to 0x58f682: the route ends blocked (3), and the
            // update goes to its tail.
            a.arrival = BLOCKED;
            return Ok(Some(Next::Done));
        }
        // What the placement runs may read the animator; it sees it as the
        // original's would be.
        world.animators.insert(id, a.clone());
        self.put_person(world, id, to, level)?;
        if let Some(now) = world.animators.get(&id) {
            *a = now.clone();
        }
        a.position[0] = x.to_f32();
        a.position[1] = y.to_f32();
        // 0x58eeeb: a route under way that was asked to stop
        // ([`ask_stop`]) stops here, unless its foreground clip may not be
        // interrupted (layer +0x68 0): the route ends blocked (3, 0x58f682)
        // and the update goes to its tail.
        if world.stops_asked.contains(&id)
            && a.arrival == 1
            && a.foreground
                .as_ref()
                .is_none_or(|layer| layer.interruptible != 0)
        {
            if special != 0 {
                a.motion.near_end = BLOCKED;
                a.motion.turn_from = a.position;
                a.motion.turn_destination = a.position;
                a.destination = a.position;
                return self.stop_special(world, id, a, true, now).map(Some);
            }
            a.arrival = BLOCKED;
            return Ok(Some(Next::Done));
        }
        Ok(None)
    }

    /// A walking person put on a tile (the person's virtual function
    /// 0x88, 0x45e4e9): the placement, then the room it is in noted.
    pub(crate) fn put_person(
        &self,
        world: &mut World,
        id: u16,
        to: [i32; 2],
        level: i32,
    ) -> Result<(), Trap> {
        let place = Place {
            on_lot: on_lot(to),
            position: to,
            container: None,
            slot: -1,
            level,
        };
        self.put(world, id, place, true).map_err(|f| f.trap)?;
        self.note_room(world, id)
    }

    /// How the animator's route went (0x589d47), as the route's step 3
    /// reads it: 2 while it is under way (the route's end, +0x188, is -1
    /// or 1), 0 for an end of 0 or any end but 2.
    ///
    /// For an end of 2 (the animator reached the path's end) the person
    /// is put where the animator stands, and the result is 1:
    ///
    /// 1. The direction goes to object data word 1 (0x5920e8).
    /// 2. The position, each coordinate rounded half up and truncated,
    ///    is moved onto the path ([`snap_to_path`], all its segments).
    /// 3. If the person fits there (virtual function 0x54) it is put there
    ///    (virtual function 0x88, [`Self::put_person`]). A person that does
    ///    not fit has the animator's position unset (virtual function 0x20
    ///    with 1, 0x589361; byte +0xd9, which it also sets, is not kept)
    ///    and is put back on its own tile (0x589dee), and the result is 0.
    pub(crate) fn route_result(&self, world: &mut World, id: u16) -> Result<RouteResult, Trap> {
        let a = world
            .animators
            .get(&id)
            .ok_or_else(|| Trap::invalid(format!("person {id} has no animator")))?;
        match a.arrival {
            -1 | 1 => return Ok(RouteResult::Moving),
            2 => {}
            _ => return Ok(RouteResult::Stopped),
        }
        let [x, y, direction] = a.position;
        set_datum(world, id, DIRECTION, direction_word(direction))?;
        let round = |v: F32| (v.ext() + HALF.ext()).single().to_i32_truncate();
        let path = world
            .routing
            .routes
            .get(&id)
            .map(|r| r.path.clone())
            .unwrap_or_default();
        // Path points hold the second coordinate first.
        let [second, first] = snap_to_path(&path, [round(y), round(x)], -1)?;
        let level = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .position[2];
        let to = [first, second];
        if !self.fits(world, id, to, level).map_err(|f| f.trap)? {
            // 0x589dee: the animator's position is unset (virtual function
            // 0x20 with 1, 0x589361), and the person is put back on its
            // own tile.
            if let Some(a) = world.animators.get_mut(&id) {
                a.position = [UNSET; 3];
            }
            let own = world
                .objects
                .get(&id)
                .ok_or_else(|| Trap::native(10, "missing object"))?
                .position;
            self.put_person(world, id, [own[0], own[1]], level)?;
            return Ok(RouteResult::Stopped);
        }
        self.put_person(world, id, to, level)?;
        Ok(RouteResult::Arrived)
    }

    /// A person's virtual function 0x74 (0x45e519), which the end of a
    /// route runs after it turns the person:
    ///
    /// 1. The animator's position is unset (its virtual function 0x24,
    ///    0x5893a9, which runs virtual function 0x20 with 1, 0x589361):
    ///    both coordinates and the direction become [`UNSET`], and byte
    ///    +0xd9 is set. As in the frame's draw (`frame.rs`), +0xd9 is not
    ///    kept; the animator's tick places an unset animator again.
    /// 2. Person word 64 becomes 0, then 1 if the person stands on the lot
    ///    (0x422632) on a pool tile (0x478f76).
    pub(crate) fn refresh_person(&self, world: &mut World, id: u16) -> Result<(), Trap> {
        let a = world
            .animators
            .get_mut(&id)
            .ok_or_else(|| Trap::invalid(format!("person {id} has no animator")))?;
        a.position = [UNSET; 3];
        let position = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .position;
        let [a, b, _] = World::tile(position);
        // 0x422632 against the lot's own size (+0x10), not the arrays'.
        let pool = !crate::placement::off_lot(world, [position[0], position[1]])
            && pool_tile(world, [a, b], position[2])?;
        let word = world
            .objects
            .get_mut(&id)
            .and_then(|o| o.person.as_mut())
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data
            .get_mut(SPECIAL)
            .ok_or_else(|| Trap::invalid(format!("person data has no word {SPECIAL}")))?;
        *word = i16::from(pool);
        world.forget_unknown_word(id, SPECIAL);
        Ok(())
    }

    /// One of the strides the animator's constructor (0x58831d) keeps: the
    /// distance of the posture's clip `selection` (clip +0x30, virtual
    /// function 0x120, 0x588ed7), halved when `half`, times 16/3.
    ///
    /// The value is worked out here when it is needed, not kept: it is
    /// the constructor's while the clip's name is, which holds as long as
    /// the person's words 58, 64 and 65 and its type stay as they were.
    /// The original takes 0 for a clip it does not find; here that fails.
    pub(super) fn stride(
        &self,
        world: &World,
        id: u16,
        selection: usize,
        half: bool,
    ) -> Result<Ext, Trap> {
        let name = self.posture_clip(world, id, selection)?.ok_or_else(|| {
            unsupported("0x588ed7", &format!("has no name for its clip {selection}"))
        })?;
        let mut distance = F32::from_bits(self.clip(&name)?.distance).ext();
        if half {
            distance = (distance * HALF.ext()).single();
        }
        let k = (Ext::from_i32(16) / Ext::from_i32(3)).single();
        Ok((distance * k).single())
    }

    /// The phases of the walk's footfalls, as the animator's constructor
    /// (0x58831d) keeps them: the walk clip (the posture's clip 0x14) at
    /// its events `anchor` = `1` (+0x170) and `anchor` = `2` (+0x174), each
    /// event's time over the clip's duration (0x5885b6), in that order.
    /// The events are found as virtual function 0x128 (0x588df8) finds
    /// them ([`anchor_event`]).
    ///
    /// The values are worked out here when they are needed, not kept, as
    /// [`Interpreter::stride`] is.
    pub fn footfall_phases(&self, world: &World, id: u16) -> Result<[F32; 2], Trap> {
        let name = self
            .posture_clip(world, id, WALK)?
            .ok_or_else(|| unsupported("0x58852c", &format!("has no name for its clip {WALK}")))?;
        let clip = self.clip(&name)?;
        let duration = F32::from_bits(clip.duration).ext();
        let phase = |value: &str| {
            let (_, time) = anchor_event(clip, value).ok_or_else(|| {
                unsupported(
                    "0x588df8",
                    &format!("finds no event anchor = {value} in its walk clip {name:?}"),
                )
            })?;
            Ok::<_, Trap>((Ext::from_i32(time) / duration).single().to_f32())
        };
        Ok([phase("1")?, phase("2")?])
    }

    /// The walk's footfalls ([`Footfalls`]): the phases
    /// ([`Interpreter::footfall_phases`]) and the strides
    /// ([`Interpreter::strides`]) that end at them.
    pub(super) fn footfalls(&self, world: &World, id: u16) -> Result<Footfalls, Trap> {
        let [second, first] = self.footfall_phases(world, id)?;
        let [first_stride, second_stride] = self.strides(world, id)?;
        Ok(Footfalls {
            first,
            second,
            first_stride,
            second_stride,
        })
    }

    /// The walk's strides: animator +0x17c, the one that ends at the
    /// footfall of event `anchor` = `2`, then +0x178, the one that ends at
    /// the footfall of `anchor` = `1`.
    ///
    /// The constructor (0x58852c to 0x58876a) poses the person's skeleton
    /// with the walk clip alone, at weight 1, at each footfall's phase:
    /// first `anchor` = `2`'s, then `anchor` = `1`'s (0x5885e8, 0x58869f;
    /// [`sims_sim::pose`]). Each time it takes the origins of the two
    /// anchor events' bones (0x595f32, 0x5c39a0), along their third
    /// coordinate, times 16/3 (0x588418). With `one` and `two` those
    /// products for the bones of `anchor` = `1` and `2`, +0x17c is `two`
    /// less `one` at the first pose and +0x178 is `one` less `two` at the
    /// second; `one` is stored as a float before the subtraction.
    ///
    /// The original works the strides out once, when it builds the
    /// person, and keeps them. This works them out from the same clip and
    /// skeleton each time they are needed, which is the same while the
    /// person's walk clip and skeleton stay the same.
    ///
    /// The layer's time since its previous pose is taken as 0, so the
    /// next frame is always blended in, and the clip as looping. Neither
    /// is read from the original; the strides this gives equal the ones
    /// it stored for every person in the capture (see
    /// `crates/sims-vm/tests/integration/resize.rs`).
    pub fn strides(&self, world: &World, id: u16) -> Result<[F32; 2], Trap> {
        let name = self
            .posture_clip(world, id, WALK)?
            .ok_or_else(|| unsupported("0x58852c", &format!("has no name for its clip {WALK}")))?;
        let clip_name = self.clip(&name)?.name.as_str();
        let guid = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?
            .guid;
        let skeleton = crate::people::skeleton(&self.program.people, world, guid)?;
        let bits = self.program.animations.cached_strides(
            skeleton,
            clip_name,
            |e| {
                unsupported(
                    "0x5992b3",
                    &format!("cannot read animation clip {name:?}: {e}"),
                )
            },
            |clip| {
                let samples = self.program.animations.samples(clip).map_err(|e| {
                    unsupported("0x5992b3", &format!("cannot read its samples: {e}"))
                })?;
                let floats3 = |v: &[f32; 3]| v.map(F32::from_f32);
                let floats4 = |v: &[f32; 4]| v.map(F32::from_f32);
                let translations: Vec<[F32; 3]> =
                    samples.translations.iter().map(floats3).collect();
                let rotations: Vec<[F32; 4]> = samples.rotations.iter().map(floats4).collect();
                let place = |bone: &str| skeleton.bones.iter().position(|b| b.name == bone);
                let anchor = |value: &str| {
                    let (bone, _) = anchor_event(clip, value).ok_or_else(|| {
                        unsupported(
                            "0x588df8",
                            &format!("finds no event anchor = {value} in its walk clip {name:?}"),
                        )
                    })?;
                    place(bone).ok_or_else(|| {
                        unsupported(
                            "0x5990e0",
                            &format!("finds no bone {bone:?} in the person's skeleton"),
                        )
                    })
                };
                let anchors = [anchor("1")?, anchor("2")?];
                let parents: Vec<Option<usize>> = skeleton.bones.iter().map(|b| b.parent).collect();
                let rest: Vec<pose::Bone> = skeleton
                    .bones
                    .iter()
                    .map(|b| pose::Bone {
                        translation: b.translation.map(F32::from_bits),
                        rotation: b.rotation.map(F32::from_bits),
                    })
                    .collect();
                let bad =
                    |e: pose::Error| unsupported("0x5992b3", &format!("cannot pose: {}", e.0));
                let duration = F32::from_bits(clip.duration);
                let k = (Ext::from_i32(16) / Ext::from_i32(3)).single();
                let heights = |phase: F32| -> Result<[Ext; 2], Trap> {
                    let at = pose::Selection::at(phase, clip.frames, duration, F32::ZERO, true)
                        .map_err(bad)?;
                    let mut locals = rest.clone();
                    for channel in &clip.channels {
                        let Some(bone) = place(&channel.bone) else {
                            continue;
                        };
                        let from = |start: Option<u32>, len: usize| {
                            start.map(|s| s as usize).filter(|&s| s <= len)
                        };
                        let motion = pose::Motion {
                            translations: from(channel.translation, translations.len())
                                .map(|s| &translations[s..]),
                            rotations: from(channel.rotation, rotations.len())
                                .map(|s| &rotations[s..]),
                        };
                        pose::sample(&mut locals[bone], motion, at).map_err(bad)?;
                    }
                    let placed = pose::absolute(&parents, &locals).map_err(bad)?;
                    Ok(anchors.map(|b| (placed[b].translation[2].ext() * k).single()))
                };
                let footfalls = self.footfall_phases(world, id)?;
                let [one, two] = heights(footfalls[1])?;
                let first = (two - one).single().to_f32();
                let [one, two] = heights(footfalls[0])?;
                let second = (one - two).single().to_f32();
                Ok([first.to_bits(), second.to_bits()])
            },
        )?;
        Ok(bits.map(F32::from_bits))
    }

    /// A clip by name, as the animator looks it up (0x59dc32).
    pub(super) fn clip(&self, name: &str) -> Result<&sims_content::Clip, Trap> {
        self.program
            .animations
            .clip(name)
            .map_err(|e| unsupported("0x59dc32", &format!("finds no clip {name:?}: {e}")))
    }

    /// [`Self::clip`], with `None` for a name no animation file defines,
    /// in any case: the original's lookup (0x59dc32) then gives a null
    /// clip. Any other failure (names differing only in case, differing
    /// definitions, missing samples) still fails, as which clip the
    /// original would find there is not known.
    pub(super) fn clip_if_defined(&self, name: &str) -> Result<Option<&sims_content::Clip>, Trap> {
        match self.program.animations.clip(name) {
            Ok(clip) => Ok(Some(clip)),
            Err(sims_content::Error::Unsupported(message))
                if message == format!("no animation file defines the clip {name:?}") =>
            {
                Ok(None)
            }
            Err(e) => Err(unsupported(
                "0x59dc32",
                &format!("finds no clip {name:?}: {e}"),
            )),
        }
    }

    /// The start of a route (0x589c85), from Go To Routing Slot: the
    /// position and destination become the person's tile position and
    /// direction (object +0xf8, +0xf4 and data word 1); the scale becomes
    /// 1 (virtual function 0x90, 0x59209f, which writes object data word
    /// 22 as the scale times 256, truncated); the route result 1 (+0x188),
    /// the segment and progress 0, and the animator stands (state 3).
    ///
    /// The original also sets two globals (0x6f6d64 and 0x6f6d68) to 6 and
    /// zeroes fields nothing ported reads ([`sims_sim::animator::Motion`]);
    /// the scale itself (+0x7c) is left out, as nothing ported reads it.
    pub(crate) fn start_route(&self, world: &mut World, id: u16) -> Result<(), Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let own = [
            object.position[0],
            object.position[1],
            i32::from(datum(world, id, DIRECTION)?),
        ]
        .map(|v| Ext::from_i32(v).single().to_f32());
        let mut a = world.animators.get(&id).cloned().unwrap_or(LOADED);
        a.position = own;
        a.destination = own;
        // 0x589cde, 0x589ced, 0x589cf7: starting a route zeroes +0x8c..+0x94.
        a.offset = [F32::ZERO; 3];
        let scale = (ONE.ext() * SCALE_UNIT.ext()).single().to_i32_truncate();
        set_datum(world, id, SCALE_WORD, scale as i16)?;
        a.arrival = 1;
        world.stops_asked.remove(&id);
        a.motion.progress = F32::ZERO;
        a.motion.segment = 0;
        a.motion.near_end = 0;
        a.state = 3;
        world.animators.insert(id, a);
        Ok(())
    }
}
