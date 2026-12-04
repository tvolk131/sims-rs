//! Ticking an object and a person, and noting rooms and recovering from errors.

use super::*;

impl Interpreter<'_> {
    /// An object's tick (0x4521f7): its thread runs (0x474e88) until it
    /// yields. If that returns true, data word 25 is counted down when it
    /// is not 0, and the object's headlines step (0x46e004): the first
    /// one's duration counts down ([`sims_sim::World::headlines`]); its
    /// animation, which only decides when the object is redrawn, is not
    /// modeled.
    ///
    /// The thread returns true when it yields. Returning from its
    /// outermost frame is error 0x3e9 in the original, which the object's
    /// error handler deals with; that fails here. No ported primitive
    /// returns the codes that make a thread return false.
    pub fn tick_object(&self, world: &mut World, id: u16) -> Result<bool, Fault> {
        let mut inline_err = None;
        self.object_tick_with_player(world, id, None, &mut inline_err)
    }

    /// An object's tick. With `catch`, a fault in the thread's run is put
    /// there and the rest of the tick runs, as the original's catch
    /// (0x474ec1) lets it ([`crate::play`]); without, it is returned.
    pub(super) fn object_tick_with_player(
        &self,
        world: &mut World,
        id: u16,
        catch: Option<&mut Option<Fault>>,
        inline_err: &mut Option<TickError>,
    ) -> Result<bool, Fault> {
        let fail = |code, message| Fault {
            object: id,
            at: None,
            trap: Trap::native(code, message),
        };
        let turn_result = self.turn(world, id, TICK_BUDGET);
        if let Some(err) = self
            .inline_special_panel
            .and_then(|inline| inline.take_unanswered())
        {
            *inline_err = Some(err);
            return Ok(true);
        }
        let error = match turn_result {
            Ok(Status::Yielded) => None,
            Ok(Status::Returned(_)) => Some(fail(
                0x3e9,
                "the thread returned from its outermost frame; the original's error handling \
                 (the object's virtual function 4) is not ported",
            )),
            Ok(Status::Running) => Some(fail(
                0x44d,
                "the thread ran past the instruction limit of one tick; the original's error \
                 handling (the object's virtual function 4) is not ported",
            )),
            Err(fault) => Some(fault),
        };
        if let Some(fault) = error {
            let Some(slot) = catch else {
                return Err(fault);
            };
            // The original's virtual function 4 (0x439a4e) sets flag 4.
            if let Some(object) = world.objects.get_mut(&id) {
                object.set_flags(CHECK_ERROR, true);
            }
            *slot = Some(fault);
        }
        // The tail of 0x4521f7, as the factory runs it after an object's
        // first turn.
        let mut machine = self.machine(world, id, 0, false);
        machine.end_turn().map_err(|trap| machine.fault(trap))?;
        Ok(true)
    }

    /// A person's tick (0x45cc8c):
    ///
    /// 1. The object's tick ([`Interpreter::tick_object`]), then, whatever
    ///    it returned, the body's scale is sampled on every tenth tick
    ///    while object data word 34 is 0 ([`World::sample_body_scale`],
    ///    0x45cca8..0x45cd0b). If the object's tick returned false, so does
    ///    this.
    /// 2. Once 60 ticks have passed since the last decay (person field
    ///    0x810, 0 when the person is made), the decay tick is noted and,
    ///    if person data word 29 and data word 34 are 0, the motives decay
    ///    ([`Tuning::decay`], 0x45d145).
    /// 3. The person's animator ticks (its virtual function 0x50, 0x58dc72;
    ///    see `crate::animator`).
    /// 4. The room the person was last seen in (person field 0xafc) is
    ///    brought up to date from data word 29 (0x45e43d,
    ///    `Interpreter::note_room`; a walking animator has already done
    ///    so when it put the person down). When it changes
    ///    a person whose kind (person word 65) is at most 1 leaves the old
    ///    room, if no other person was last seen there (0x46886c), and
    ///    enters the new one ([`World::note_occupant`], 0x468802). The
    ///    original then sends signal 0xf7 for the selected Sim (not
    ///    modeled).
    /// 5. Unless the room is still unknown (-5), motive 13 takes the
    ///    room's score (0x45cef4): the lot's outdoor score for an outdoor
    ///    room, the room's own score for an indoor one, 0 for a room that
    ///    does not exist. In room 0 on a lot that is not residential a
    ///    score below 0 counts as 0.
    /// 6. Person word 27 goes up by 1.
    /// 7. The motive changes the person's actions set run once
    ///    ([`motives::apply_changes`], 0x45cdb3).
    /// 8. Every tenth tick, for an awake member of the household who is
    ///    not hidden, the house's usage counts take a sample (0x4165e3,
    ///    [`sims_sim::HouseUsage::sample`]), which counts whether the
    ///    person has a route context (0x45c349).
    /// 9. A nonzero person word 1 goes to the interface (0x4a69aa) and is
    ///    cleared (0x45ce7e). Below -20000 the interface shows -20000 less
    ///    the value; from -20000 up to -10000 it plays the sound
    ///    "sting_char_winner" for the person (0x57a54c) and shows -10000
    ///    less the value; from -10000 up it shows the value as money.
    ///    Each is shown only while the interface's object
    ///    (\[0x6f2a58\]+0x84) is there. The showing is presentation (text
    ///    drawn over the person, 0x4d322c): the tick clears the word and
    ///    hands the value to the interface as
    ///    [`UiEffectEvent::Overhead`], after the sound for the middle kind
    ///    ([`crate::SoundEvent::Play`] with the person's ID, object +0xf0,
    ///    0x4a6a4b). The interface object's test (0x4a69ec..0x4a6a01) is the
    ///    caller's: it is there whenever the lot is played.
    pub fn tick_person(
        &self,
        world: &mut World,
        id: u16,
        tick: i32,
        tuning: &Tuning,
    ) -> Result<bool, Fault> {
        let mut inline_err = None;
        if self.taken_off.is_some() {
            return self.person_tick_with_player(world, id, tick, tuning, None, &mut inline_err);
        }
        // Outside the scheduler's pass, the tick has a pass of its own for
        // the refreshes of anyone it queues for removal (thread or
        // animator). No other person's tick follows in it for them to wait
        // for, so one left there fails: dropping it would hide it from a
        // step run both ways (`crate::both_ways`).
        let taken_off = RefCell::new(BTreeMap::new());
        let ticked = Interpreter {
            taken_off: Some(&taken_off),
            ..*self
        }
        .person_tick_with_player(world, id, tick, tuning, None, &mut inline_err)?;
        if let Some(other) = taken_off.into_inner().into_keys().next() {
            return Err(Fault {
                object: id,
                at: None,
                trap: Trap::unsupported(format!(
                    "person {other} queued for removal in person {id}'s tick outside the \
                     scheduler's pass: its animator's refresh (0x58da12) waits for its own \
                     tick, which no pass here runs"
                )),
            });
        }
        Ok(ticked)
    }

    /// A person's tick, catching a fault in its thread's run as
    /// [`Interpreter::object_tick_with_player`] does.
    pub(super) fn person_tick_with_player(
        &self,
        world: &mut World,
        id: u16,
        tick: i32,
        tuning: &Tuning,
        catch: Option<&mut Option<Fault>>,
        inline_err: &mut Option<TickError>,
    ) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        // A person queued before its tick was queued by another's removal
        // (one that removes itself queues during its tick). Its animator's
        // refresh as it left the lot, worked out then
        // (`Interpreter::refresh_before_removal`), is pending until its
        // animator's tick, as for a person that takes itself off.
        let pending = if world.removals.contains(&id) {
            let pending = self
                .taken_off
                .and_then(|taken_off| taken_off.borrow_mut().remove(&id));
            if pending.is_none() && catch.is_none() {
                return Err(fail(Trap::unsupported(format!(
                    "person {id} starts its tick while queued for removal, with no animator's \
                     refresh worked out as it left the lot: that refresh (0x58da12) depends on \
                     whether the view drew it (animator byte +0x109), which is not kept"
                ))));
            }
            pending
        } else {
            None
        };
        let refreshing = RefCell::new(Refreshing {
            person: id,
            pending,
            both_ways: false,
        });
        let ticked = Interpreter {
            refreshing: Some(&refreshing),
            ..*self
        }
        .object_tick_with_player(world, id, catch, inline_err)?;
        // The body's scale is sampled whatever the object's tick returned
        // (0x45cca8..0x45cd0b, before the test at 0x45cd14).
        world.sample_body_scale(id, tick);
        if inline_err.is_some() {
            return Ok(true);
        }
        let pending = refreshing.into_inner().pending;
        if !ticked {
            if pending.is_some() {
                return Err(fail(Trap::unsupported(
                    "a person that left the lot ends its tick before its \
                     animator's: its animator's refresh at the take-off (0x58da12) is then not \
                     redone at the same clock"
                        .into(),
                )));
            }
            return Ok(false);
        }
        let hour = world.globals.get(HOURS).copied().unwrap_or(0);
        let lot = world.globals.get(LOT).copied().unwrap_or(0);
        let residential = self.program.zoning.get(&lot) == Some(&1);
        let mut state = world
            .person_ticks
            .get(&id)
            .copied()
            .unwrap_or(PersonTick::CONSTRUCTED);
        {
            let object = world
                .objects
                .get_mut(&id)
                .ok_or_else(|| fail(Trap::native(10, "missing object")))?;
            let hidden = object.data.get(HIDDEN).copied().unwrap_or(0);
            let person = object
                .person
                .as_mut()
                .ok_or_else(|| fail(Trap::native(0x1c, "object is not a person")))?;
            if tick >= state.last_decay.wrapping_add(60) {
                state.last_decay = tick;
                if person.data.get(person::NO_DECAY).copied().unwrap_or(0) == 0 && hidden == 0 {
                    tuning.decay(person, hour);
                }
            }
        }
        // The animator's walk notes the room too (0x45e4e9), so the state
        // goes back before it ticks.
        world.person_ticks.insert(id, state);
        match pending {
            None => self.tick_animator(world, id),
            Some(pending) => self.tick_animator_after_take_off(world, id, pending),
        }
        .map_err(fail)?;
        self.note_room(world, id).map_err(fail)?;
        let state = world
            .person_ticks
            .get(&id)
            .copied()
            .unwrap_or(PersonTick::CONSTRUCTED);
        let outdoor_score = world.rooms.outdoor_score;
        // The score of a room that exists (0x45cef4).
        let score = |room: &Room| {
            if room.outdoors {
                outdoor_score
            } else {
                room.score
            }
        };
        let object = world
            .objects
            .get_mut(&id)
            .ok_or_else(|| fail(Trap::native(10, "missing object")))?;
        let word = |data: &[i16], index: usize| data.get(index).copied().unwrap_or(0);
        let hidden = word(&object.data, HIDDEN);
        let person = object
            .person
            .as_mut()
            .ok_or_else(|| fail(Trap::native(0x1c, "object is not a person")))?;
        if state.room != -5 {
            let mut value =
                world_room(&world.rooms.rooms, state.room).map_or(sims_core::F32::ZERO, score);
            // `jae` past the zeroing (0x45cd9c): a value that is not a
            // number is zeroed too.
            if state.room == 0 && !residential && below_zero(value) {
                value = sims_core::F32::ZERO;
            }
            person.motives[motives::ROOM] = value.to_f32();
        }
        if let Some(count) = person.data.get_mut(person::TICKS) {
            *count = count.wrapping_add(1);
        }
        motives::apply_changes(person);
        // `jb` past the call (0x45ce41): a value that is not a number
        // counts as asleep.
        let awake = !below_zero(sims_core::F32::from_f32(person.motives[ALERTNESS]));
        if tick % 10 == 0 && word(&person.data, person::VISITOR) == 0 && hidden == 0 && awake {
            // 0x45c349: the person's last route context, if it has any.
            // The routing primitives push and pop them (Go To Routing
            // Slot, 0x45abce, pushes); the load makes as many as the save
            // counts (0x460443).
            let routing = world
                .routing
                .routes
                .get(&id)
                .is_some_and(|r| !r.contexts.is_empty());
            world.usage.sample(routing);
        }
        // 0x45ce61: a nonzero person word 1 goes to the interface
        // (0x4a69aa) and is cleared.
        let request = word(&person.data, person::REQUEST);
        if request != 0 {
            if (STING..MONEY).contains(&request) {
                // 0x4a6a30..0x4a6a5b: the sound plays before the text.
                self.sound(SoundEvent::Play {
                    object: id as i16,
                    name: STING_SOUND.to_owned(),
                });
            }
            person.data[person::REQUEST] = 0;
            self.emit_ui_effect(UiEffectEvent::Overhead {
                person: id,
                value: request,
            });
        }
        world.person_ticks.insert(id, state);
        Ok(true)
    }

    /// The room a person was last seen in (person field 0xafc) brought up
    /// to date from its data word 29 (0x45e43d; [`Interpreter::tick_person`],
    /// step 4). The person's tick runs this, and so does the placement of
    /// a walking person (virtual function 0x88, 0x45e4e9).
    pub(crate) fn note_room(&self, world: &mut World, id: u16) -> Result<(), Trap> {
        let mut state = world
            .person_ticks
            .get(&id)
            .copied()
            .unwrap_or(PersonTick::CONSTRUCTED);
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let word = |data: &[i16], index: usize| data.get(index).copied().unwrap_or(0);
        let room = word(&object.data, ROOM);
        if room == state.room {
            return Ok(());
        }
        let kind = word(
            &object
                .person
                .as_ref()
                .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
                .data,
            person::KIND,
        );
        // 0x46886c: how many other people were last seen in the old
        // room, leaving out those with bit 0 of person word 84 or 68
        // set (0x4351ef). A person not ticked yet has the
        // constructor's -5.
        let others = world
            .objects
            .iter()
            .filter(|&(&other, _)| other != id)
            .filter_map(|(other, o)| Some((other, o.person.as_ref()?)))
            .filter(|(_, p)| {
                let bit = |index: usize| p.data.get(index).is_some_and(|w| w & 1 != 0);
                !bit(84) && !bit(68)
            })
            .filter(|(other, _)| {
                world
                    .person_ticks
                    .get(other)
                    .map_or(PersonTick::CONSTRUCTED.room, |t| t.room)
                    == state.room
            })
            .count();
        // A room word from -5 to -1 names no room and is not looked up
        // (0x45e463, an unsigned compare with 0xfffb).
        let named = |room: i16| !(-5..=-1).contains(&room);
        let old = state.room;
        state.room = room;
        world.person_ticks.insert(id, state);
        if kind <= 1 {
            if named(old) && others == 0 {
                world.note_occupant(old, false);
            }
            if named(room) {
                world.note_occupant(room, true);
            }
        }
        Ok(())
    }

    /// What play mode does with an object after its error
    /// ([`crate::play`]): the original's handling (0x439a6f), or where
    /// that fails, a restart of its thread, or where that fails too or the
    /// object faulted on its first tick after a reset, parking it.
    pub(super) fn recover(&self, world: &mut World, id: u16, play: &mut Play) -> Recovery {
        let park = |world: &mut World| {
            if let Some(object) = world.objects.get_mut(&id) {
                object.set_flags(READY, false);
            }
        };
        // An object deleted since it was reset is not the one that is
        // fresh, even if a later one has its ID.
        if let Some(deleted) = self.deleted {
            for gone in deleted.take() {
                play.fresh.remove(&gone);
            }
        }
        if !play.fresh.insert(id) {
            play.fresh.remove(&id);
            park(world);
            return Recovery::Parked(None);
        }
        let reset = self.drop_references(world, id).and_then(|()| {
            if world.objects.get(&id).is_some_and(|o| o.person.is_some()) {
                self.reset_person(world, id, &self.program.people)
            } else {
                self.reset(world, id, false)
            }
        });
        let Err(failed) = reset else {
            return Recovery::Reset;
        };
        // A person's animator is reset too where it can be, as a person's
        // own reset does; one it cannot reset is left as it is.
        let _ = world.reset_animator(id);
        let mut machine = self.machine(world, id, 0, false);
        match machine.install_main() {
            Ok(()) => Recovery::Restarted(failed),
            Err(trap) => {
                let fault = machine.fault(trap);
                play.fresh.remove(&id);
                park(world);
                Recovery::Parked(Some(fault))
            }
        }
    }
}
