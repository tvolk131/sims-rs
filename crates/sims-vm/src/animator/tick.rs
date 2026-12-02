//! The animator's tick: the skin, translations, refreshing the animator and the people seen, and the foreground, base and carry layers.

use super::*;

impl Interpreter<'_> {
    /// Person `id`'s animator tick (0x58dc72), at the lot's tick count.
    /// See the module documentation.
    pub(crate) fn tick_animator(&self, world: &mut World, id: u16) -> Result<(), Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let person = object
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?;
        let word = |data: &[i16], index: usize| data.get(index).copied().unwrap_or(0);
        let kind = word(&person.data, KIND);
        // 0x58dcaf: word 64 is read once here; the walk's tests of it
        // (0x58e836, 0x58e910, 0x58ed35, 0x58ef25) use this copy, not a
        // value a callback may have written since.
        let special = word(&person.data, SPECIAL);
        let pace = word(&object.data, PACE);
        let position = object.position;
        let direction = word(&object.data, DIRECTION);
        let carrying = object
            .slots
            .get(1)
            .map(|slot| slot.object != 0)
            .ok_or_else(|| {
                Trap::unsupported(
                    "a person with no contained slot: the original's carry test (0x589fce) \
                     reads through a null pointer"
                        .into(),
                )
            });
        let flags = self.base_flags(world, id)?;

        let mut a = world.animators.get(&id).cloned().unwrap_or(LOADED);
        let now = a.clock_at(world.ticks as i32);
        a.clock = now;

        // 0x5903a3: the carry clip.
        if a.carry_mode != 6 {
            let mut next = -1;
            if a.pickup == 0 {
                a.carry_mode = i32::from(carrying?);
                if (1..=5).contains(&a.carry_mode) {
                    next = 0;
                }
            }
            if next != a.carry_selection {
                // A change clears the carry slot (virtual function 0x104,
                // 0x592878: at once, which marks the skin's layers
                // changed).
                if a.carry.take().is_some() {
                    a.skin_dirty = true;
                }
                if next == 0 {
                    self.start_carry(world, id, &mut a, now)?;
                }
                a.carry_selection = next;
            }
        }

        // 0x590430: the base layer.
        self.update_base(world, id, &mut a, flags)?;

        // 0x588fa0 and 0x58dd03: the speed. Reading the appearance may
        // have changed the kind.
        let kind = world
            .objects
            .get(&id)
            .and_then(|o| o.person.as_ref())
            .map_or(kind, |p| word(&p.data, KIND));
        let target = wanted_rate(pace, a.state, kind);
        a.target = target.to_f32();
        let rate = a.rate.ext();
        let step = STEP.ext();
        a.rate = if (target - step).single() > rate && target > rate {
            (step + rate).single().to_f32()
        } else {
            target.to_f32()
        };

        if on_lot([position[0], position[1]]) {
            self.dispatch(world, id, special, &mut a, position, direction, now)?;
        }

        // 0x5992b3: the skin's update.
        self.update_skin(world, id, &mut a, now, false)?;
        place(&mut a, position, direction);

        // 0x590768, 0x5904d2 and 0x590b27: the head.
        self.look(world, id, &mut a)?;
        world.animators.set(id, a);
        Ok(())
    }
}

impl Interpreter<'_> {
    /// The skin's update at clock `now` (0x5992b3): unless `force`d, only
    /// when its layers changed or it was last updated at another clock.
    pub(crate) fn update_skin(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
        force: bool,
    ) -> Result<(), Trap> {
        if !force && !a.skin_dirty && now == a.skin_clock {
            return Ok(());
        }
        // 0x5991fd: a changed skin first sorts its layers by priority,
        // lowest first, keeping the order of layers of the same priority.
        // Every change marks the skin changed, so the layers are always in
        // that order when they update: the list's own order
        // (Animator::carry_first) decides only a tie.
        let carry_first = carry_first(a);
        a.skin_dirty = false;
        // The base layer, at priority -10, is the lowest.
        self.update_base_layer(world, id, a, now)?;
        if carry_first {
            self.update_carry(world, id, a, now)?;
            self.update_foreground(world, id, a, now)?;
        } else {
            self.update_foreground(world, id, a, now)?;
            self.update_carry(world, id, a, now)?;
        }
        a.skin_clock = now;
        // The pose the load left (World::held_poses) lasts until the skin
        // samples a layer: from here the bones are what the layers playing
        // now write, and what they do not write is what the load's layers
        // left, which is no longer kept. The bones those moved count as
        // moved since the skin was made.
        if (a.base.is_filled() || a.foreground.is_some() || a.carry.is_some())
            && let Some(held) = world.held_poses.remove(&id)
        {
            self.note_translated_by(world, id, held.layers.iter())?;
        }
        // Check active layers without cloning bone names already present in
        // `world.translated_bones[&id]`.
        let mut new_bones: Vec<String> = Vec::new();
        {
            let base = world.base_layers.get(&id);
            let existing = world.translated_bones.get(&id);
            for layer in [base, a.foreground.as_ref(), a.carry.as_ref()]
                .into_iter()
                .flatten()
            {
                if !layer.bound || layer.frames == 0 || layer.weight.ext() <= Ext::ZERO {
                    continue;
                }
                let clip = self.program.animations.clip(&layer.clip).map_err(|e| {
                    Trap::unsupported(format!(
                        "person {id}'s skin samples a clip {:?} that cannot be found (0x59dc32): {e}",
                        layer.clip
                    ))
                })?;
                for c in &clip.channels {
                    if c.translation.is_some() && existing.is_none_or(|set| !set.contains(&c.bone))
                    {
                        new_bones.push(c.bone.clone());
                    }
                }
            }
        }
        Self::note_moved(world, id, new_bones);
        Ok(())
    }

    fn note_translated_by<'l>(
        &self,
        world: &mut World,
        id: u16,
        layers: impl Iterator<Item = &'l Layer>,
    ) -> Result<(), Trap> {
        let mut moved = Vec::new();
        let existing = world.translated_bones.get(&id);
        for layer in layers {
            if !layer.bound || layer.frames == 0 || layer.weight.ext() <= Ext::ZERO {
                continue;
            }
            let clip = self.program.animations.clip(&layer.clip).map_err(|e| {
                Trap::unsupported(format!(
                    "person {id}'s skin samples a clip {:?} that cannot be found (0x59dc32): {e}",
                    layer.clip
                ))
            })?;
            for c in &clip.channels {
                if c.translation.is_some() && existing.is_none_or(|set| !set.contains(&c.bone)) {
                    moved.push(c.bone.clone());
                }
            }
        }
        Self::note_moved(world, id, moved);
        Ok(())
    }

    /// The bones whose translation a layer of person `id`'s skin could
    /// write at its update, for [`World::translated_bones`]: every motion
    /// with positions of each of `layers` with something bound, frames and
    /// weight (0x597c4c, 0x598226). The original samples only when its
    /// update is asked to pose (0x59820a), and a motion's positions only
    /// up to the clip's count; neither is told apart here, so the set may
    /// hold more than the original moved.
    pub(crate) fn translated_by<'l>(
        &self,
        id: u16,
        layers: impl Iterator<Item = &'l Layer>,
    ) -> Result<Vec<String>, Trap> {
        let mut moved = Vec::new();
        for layer in layers {
            if !layer.bound || layer.frames == 0 || layer.weight.ext() <= Ext::ZERO {
                continue;
            }
            let clip = self.program.animations.clip(&layer.clip).map_err(|e| {
                Trap::unsupported(format!(
                    "person {id}'s skin samples a clip {:?} that cannot be found (0x59dc32): {e}",
                    layer.clip
                ))
            })?;
            moved.extend(
                clip.channels
                    .iter()
                    .filter(|c| c.translation.is_some())
                    .map(|c| c.bone.clone()),
            );
        }
        Ok(moved)
    }

    /// Notes `moved` in person `id`'s [`World::translated_bones`].
    pub(crate) fn note_moved(world: &mut World, id: u16, moved: Vec<String>) {
        if moved.is_empty() {
            return;
        }
        let known = world.translated_bones.entry(id).or_default();
        for bone in moved {
            known.insert(bone);
        }
    }

    /// Person `id`'s animator refresh as a take-off makes it when the
    /// house view drew the person (0x58da12 with +0x109 set; see
    /// [`Interpreter::take_self_off`]): the clock read again, the skin's
    /// update forced at it, the animator placed, and the head's step,
    /// measurement and restoration. What the original also does there and
    /// the animator's tick leaves out (the draw state, the face, the pose)
    /// is left out here too, and so is the redraw of what the head slot
    /// holds (`crate::placement::head_slot_redraw`), which is checked
    /// apart. Deselecting a Sim makes the same refresh, always
    /// (0x58da12 with 0, `Interpreter::deselect`).
    pub(crate) fn refresh_animator(&self, world: &mut World, id: u16) -> Result<(), Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let position = object.position;
        let direction = object.data.get(DIRECTION).copied().unwrap_or(0);
        let mut a = world.animators.get(&id).cloned().unwrap_or(LOADED);
        let now = a.clock_at(world.ticks as i32);
        a.clock = now;
        self.update_skin(world, id, &mut a, now, true)?;
        place(&mut a, position, direction);
        self.look(world, id, &mut a)?;
        world.animators.insert(id, a);
        Ok(())
    }

    /// Refreshes every visible person's animator at the lot's current tick
    /// (`0x4b1bda`, `HouseView::RefreshAllPeople`, called by
    /// `cSimUI::SetPaused(true)` at `0x4cee7f` in Live mode and by
    /// `HouseView::SetRotation` at `0x4a7f9b`).
    pub(crate) fn refresh_visible_people(
        &self,
        world: &mut World,
        level: i8,
    ) -> Result<usize, (u16, Trap)> {
        const UPPER_LEVEL: usize = 40;
        let size = i32::from(world.size);
        let inside = |t: i8| (1..size - 1).contains(&i32::from(t));
        let people: Vec<u16> = world
            .people
            .iter()
            .copied()
            .filter(|id| {
                let Some(object) = world.objects.get(id) else {
                    return false;
                };
                let Some(person) = object.person.as_ref() else {
                    return false;
                };
                let [x, y, z] = World::tile(object.position);
                (z <= level && inside(x) && inside(y))
                    || (i32::from(z) == i32::from(level) + 1
                        && person.data.get(UPPER_LEVEL).copied().unwrap_or(0) != 0)
            })
            .collect();
        let refreshed = people.len();
        for id in people {
            self.refresh_animator(world, id)
                .map_err(|trap| (id, trap))?;
        }
        Ok(refreshed)
    }

    /// Person `id`'s animator refresh at its taking itself off the lot
    /// ([`Interpreter::take_self_off`]), worked out on a copy of `world`
    /// as the take-off leaves it, and on copies of the interpreter's cells
    /// ([`Cells`]). It fails unless the refresh writes nothing but the
    /// person's animator and base layer, and nothing in the cells (so
    /// plays no sound), so that what runs before the person's animator tick sees
    /// the same lot whether or not the original made it. The sounds of
    /// timed events are not modeled, so a timed event with a sound key
    /// fails here ([`crate::clip_events`]).
    pub(crate) fn refresh_at_take_off(&self, world: &World, id: u16) -> Result<Pending, Trap> {
        let cells = Cells::of(self);
        let refreshed_cells = cells.copy();
        let apart = Interpreter {
            take_off_refresh: true,
            ..refreshed_cells.on(self)
        };
        let mut refreshed = world.clone();
        apart.refresh_animator(&mut refreshed, id)?;
        let pending = Pending {
            left: Kept::of(world, id),
            refreshed: Kept::of(&refreshed, id),
        };
        pending.left.restore(&mut refreshed, id);
        if !same_lot(&refreshed, world) || !refreshed_cells.same(&cells) {
            return Err(Trap::unsupported(format!(
                "person {id} left the lot, and its animator's refresh there (0x58da12), \
                 made only if the house view drew it (animator byte +0x109, which is not kept), \
                 would write more than its animator or play a sound"
            )));
        }
        Ok(pending)
    }

    /// Person `id`'s animator tick after it took itself off the lot in its
    /// thread's run, with its animator's refresh there worked out
    /// (`pending`, [`Interpreter::refresh_at_take_off`]). Whether the
    /// original made the refresh is not known, so both branches must
    /// agree:
    ///
    /// 1. The animator and its base layer are as the take-off left them,
    ///    so nothing in between wrote them (the primitives allowed in
    ///    between, [`crate::placement::reads_no_animator`], read none of
    ///    them).
    /// 2. The tick from the refreshed animator and base layer, on the lot
    ///    as it is now, gives the same result, reaches the same world, and
    ///    leaves the same in every cell the interpreter shares with the
    ///    rest of the tick ([`Cells`]), as the tick alone. Each tick runs
    ///    on its own copies of the lot and the cells.
    ///
    /// The tick alone is what is kept. Anything else fails, and leaves the
    /// lot and the cells as they were.
    pub(crate) fn tick_animator_after_take_off(
        &self,
        world: &mut World,
        id: u16,
        pending: Pending,
    ) -> Result<(), Trap> {
        let refused = |what: &str| {
            Trap::unsupported(format!(
                "person {id} left the lot and {what}, so whether the house view drew \
                 it, which decides its animator's refresh at the take-off (0x58da12, animator \
                 byte +0x109), matters; that is not kept"
            ))
        };
        if Kept::of(world, id) != pending.left {
            return Err(refused(
                "its animator or base layer changed before its animator's tick",
            ));
        }
        let cells = Cells::of(self);
        let mut left = world.clone();
        let left_cells = cells.copy();
        let ticked = left_cells.on(self).tick_animator(&mut left, id);
        let mut refreshed = world.clone();
        pending.refreshed.restore(&mut refreshed, id);
        let refreshed_cells = cells.copy();
        let refreshed_ticked = refreshed_cells.on(self).tick_animator(&mut refreshed, id);
        // The sounds may differ: the refresh plays none, but its update
        // takes the due events past (`clip_events.rs`), so the tick after
        // it does not play them either. Sounds change nothing the lot
        // does, and the tick alone's are kept.
        if ticked != refreshed_ticked
            || !same_lot(&left, &refreshed)
            || !left_cells.same_but_sounds(&refreshed_cells)
            || !left_cells.same_refresh(&cells)
        {
            return Err(refused(
                "the refresh then the tick reach another state than the tick alone",
            ));
        }
        left_cells.keep(self, world, left);
        ticked
    }

    /// Updates the foreground layer, if there is one, at clock `now`
    /// ([`Interpreter::update_layer`]).
    fn update_foreground(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
    ) -> Result<(), Trap> {
        if let Some(mut layer) = a.foreground.take() {
            let updated = self.update_layer(world, id, a, &mut layer, now);
            a.foreground = Some(layer);
            updated?;
        }
        Ok(())
    }

    /// Updates the base slot's layer, if there is one, at clock `now`
    /// ([`Interpreter::update_layer`]). A filled slot with no layer kept
    /// is a broken state.
    fn update_base_layer(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
    ) -> Result<(), Trap> {
        match (a.base.is_filled(), world.base_layers.remove(&id)) {
            (false, None) => Ok(()),
            (true, Some(mut layer)) => {
                let updated = self.update_layer(world, id, a, &mut layer, now);
                world.base_layers.insert(id, layer);
                updated
            }
            (filled, _) => Err(Trap::invalid(format!(
                "person {id}'s base slot is {} but its layer is {}",
                if filled { "filled" } else { "empty" },
                if filled { "missing" } else { "kept" },
            ))),
        }
    }

    /// Updates the carry layer, if there is one, at clock `now`
    /// ([`Interpreter::update_layer`]).
    fn update_carry(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        now: i32,
    ) -> Result<(), Trap> {
        if let Some(mut layer) = a.carry.take() {
            let updated = self.update_layer(world, id, a, &mut layer, now);
            a.carry = Some(layer);
            updated?;
        }
        Ok(())
    }
}

/// The speed the animator moves towards (0x588fa0): 1.2 plus a fifth of a
/// base, or two fifths of a base below 0. The base is 1, except for a
/// person whose object word 17 is 1: 8 in state 0, and in states 4 to 9 8
/// for a person of kind (word 65) at most 1 and 0 for any other.
pub(crate) fn wanted_rate(pace: i16, state: i32, kind: i16) -> Ext {
    let one = Ext::from_i32(1);
    let eight = Ext::from_i32(8);
    let base = if pace != 1 {
        one
    } else if state == 0 {
        eight
    } else if state <= 3 || state > 9 {
        one
    } else if kind <= 1 {
        eight
    } else {
        Ext::ZERO
    };
    let scale = if base >= Ext::ZERO {
        SCALE
    } else {
        SCALE_BELOW
    };
    ((scale.ext() * base).single() + WANTED.ext()).single()
}

/// Virtual function 0x60 (0x592132), as far as the simulation reads it:
/// each component of the position not given yet, compared within
/// [`EPSILON`], takes the person's own (object +0xf8, +0xf4 and data word
/// 1), and so does the destination's.
pub(crate) fn place(a: &mut Animator, position: [i32; 3], direction: i16) {
    let own = [position[0], position[1], i32::from(direction)];
    for (i, own) in own.into_iter().enumerate() {
        if (a.position[i].ext() - UNSET.ext()).single().abs() <= EPSILON.ext() {
            let value = Ext::from_i32(own).single().to_f32();
            a.position[i] = value;
            a.destination[i] = value;
        }
    }
}
