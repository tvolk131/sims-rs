//! Star pools, marks and the head slots.

use super::*;

impl Interpreter<'_> {
    /// The available pool's last star (`pool_avail.back()`, 0x447b22,
    /// 0x446ce0): [`sims_sim::IndicatorQueues::available_stars`].
    fn available_star(world: &World) -> Option<u16> {
        world.indicator_queues.available_stars.last().copied()
    }

    /// Ensures the Superstar star-marker pool (`self + 0xdc` in `Sims.exe`,
    /// 0x446356) has an available `STAR_MARKER` (`0xE933_7020`) instance.
    ///
    /// When the available pool is empty and Superstar (`0x40`) is
    /// installed with `STAR_MARKER` present in the catalog, creates 4
    /// hidden (`data[8] |= 0x4000`) instances if the in-use pool is empty
    /// too (0x4463f3..0x446421), or 2 more otherwise (0x44642a), and
    /// appends each to the available pool in the order made (0x4464c9).
    /// A star in neither pool (one lost on a border tile) counts in
    /// neither.
    fn ensure_star_pool(&self, world: &mut World) -> Result<Option<u16>, Fault> {
        if let Some(star) = Self::available_star(world) {
            return Ok(Some(star));
        }
        if self.program.expansions & EXPANSION_SUPERSTAR == 0 {
            return Ok(None);
        }
        if self.catalog.object(STAR_MARKER).is_none() {
            return Ok(None);
        }
        let count = if world.indicator_queues.stars_in_use.is_empty() {
            4
        } else {
            2
        };
        for _ in 0..count {
            let star_id = self.create(world, STAR_MARKER)?;
            if let Some(obj) = world.objects.get_mut(&star_id)
                && obj.data.len() > data::FLAGS
            {
                // Hidden: flag 0x4000 of data word 8 (0x446489..0x4464b1).
                obj.data[data::FLAGS] |= 0x4000;
            }
            world.indicator_queues.available_stars.push(star_id);
        }
        Ok(Self::available_star(world))
    }

    /// 0x4481eb (0x448338..0x4483d1): a star marker let go from a head
    /// moves from the in-use pool to the end of the available pool
    /// (0x4483bd), if it was in use. One in neither pool stays there.
    pub(crate) fn release_star(world: &mut World, star: u16) {
        let pools = &mut world.indicator_queues;
        if let Some(index) = pools.stars_in_use.iter().position(|&s| s == star) {
            pools.available_stars.push(star);
            pools.stars_in_use.remove(index);
        }
    }

    /// Places a pooled Superstar star marker (`STAR_MARKER`, `0xE933_7020`)
    /// into the head slot (slot 1, record 2) of a non-selected famous Sim
    /// (`person.data[81] >= 10`; 0x447a2d..0x447d27 and 0x446bf0..0x446ee5).
    ///
    /// Requires bit `0x40` (`EXPANSION_SUPERSTAR`) in [`crate::Program::expansions`].
    /// Skips silently if Superstar is not installed, `STAR_MARKER` is absent
    /// from the catalog, or the Sim stands on a border tile (`0x422632`).
    ///
    /// `pops_first`: whether the caller takes the star from the available
    /// pool before it checks the tile. A star refresh (0x447012) and a
    /// famous Sim's arrival (0x447b63) do, and for a Sim on a border tile
    /// stop without putting it in the in-use pool, so the star is lost (in
    /// neither [`sims_sim::IndicatorQueues::available_stars`] nor
    /// [`sims_sim::IndicatorQueues::stars_in_use`]) and the next famous Sim
    /// gets another. A deselection (0x446ce0..0x446ed9) reads the pool's
    /// last star, checks the tile, and pops the pool's last star only after
    /// it is placed, so a border tile leaves it available.
    ///
    /// After the tile, each path asks whether record 2 (slot 1 as scripts
    /// count it) has flag 2 ([`Interpreter::head_slot_flag`]): a refresh at
    /// 0x447094..0x4470a8, an arrival at 0x447c00..0x447c14, a deselection
    /// at 0x446d98..0x446dac. Without it each returns as on a border tile:
    /// the popping paths lose the star, and a deselection leaves it
    /// available. With it, the star goes into record 2 whatever that record
    /// is (with two or more container entries, the second's).
    pub(crate) fn mark_star(
        &self,
        world: &mut World,
        id: u16,
        pops_first: bool,
    ) -> Result<(), Fault> {
        if self.program.expansions & EXPANSION_SUPERSTAR == 0 {
            return Ok(());
        }
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let Some(star) = self.ensure_star_pool(world)? else {
            return Ok(());
        };
        if pops_first {
            world.indicator_queues.available_stars.pop();
        }
        let [p0, p1, level] = position(world, id).map_err(fail)?;
        // A border tile (0x422632), then record 2 without flag 2.
        if off_lot(world, [p0, p1]) || !self.head_slot_flag(world, id).map_err(fail)? {
            // Popped first, the star is now in neither pool: lost. A
            // deselection has not popped it: it stays available.
            return Ok(());
        }
        let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
        let Some(slot) = object.slots.get(2) else {
            return Ok(());
        };
        let held = slot.object;
        if let Some(held) = registered(world, held) {
            self.release_from_head(world, held)?;
        }
        self.put(
            world,
            star,
            Place {
                on_lot: on_lot([p0, p1]),
                position: [p0, p1],
                container: Some(id),
                slot: 1,
                level,
            },
            true,
        )?;
        // Into the in-use pool (0x4471b0, 0x447d22, 0x446eba); a
        // deselection then pops the available pool's last star (0x446ed9).
        world.indicator_queues.stars_in_use.push(star);
        if !pops_first {
            world.indicator_queues.available_stars.pop();
        }
        Ok(())
    }

    /// The selected Sim `id` has come onto the lot (0x4475d2 to 0x4477bb),
    /// with the lot's first indicator (the marker over the selected Sim;
    /// none, nothing happens):
    ///
    /// 1. An indicator that is not in the person (0x43265e) leaves the lot
    ///    (its virtual function 0x50 with 1, [`Interpreter::take_off`]).
    /// 2. A person on the lot's border tiles (0x422632: a tile below 1 or
    ///    at the lot's size less 1 or more) stops here.
    /// 3. to 5. As [`Interpreter::put_in_head`] steps 2 to 4: record 2
    ///    (slot 1 as scripts count it) by its fixed place in the records
    ///    (0x44766d..0x447685), its flag 2 (0x447688..0x44769c), what it
    ///    holds let go (0x4476a2..0x4476d2), and the indicator put there
    ///    (0x447716).
    ///
    /// The rest (0x447719 to 0x4477bb) is drawing: the indicator's sprite
    /// is told the person's draw group and shown.
    pub(super) fn mark_selected(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let indicator = world.indicators[0];
        if indicator == 0 || !world.objects.contains_key(&indicator) {
            return Ok(());
        }
        if capture(world, indicator).map_err(fail)?.container != Some(id) {
            self.take_off(world, indicator, true)?;
        }
        self.put_in_head(world, indicator, id)
    }

    /// Puts `indicator` into the head slot of `id`, as the interface does
    /// with each of its markers (0x44664c and 0x4475d2 for the selected Sim's,
    /// 0x446924, 0x4477c8 and 0x447376 for a date's):
    ///
    /// 1. An object on the lot's border tiles (0x422632) stops here.
    /// 2. Record 2 (slot 1 as scripts count it) is taken by its fixed
    ///    place, `records + 2 * 0x24`, whatever the records before it are
    ///    (0x446772, 0x446a4a, 0x4478d6, 0x4473f6, 0x44766d). An object with two
    ///    records or fewer has none: 1.91 reads through a null record
    ///    (0x44676c, 0x446a44, 0x4478d0, 0x4473f0, 0x447667), and the port fails
    ///    loudly.
    /// 3. Unless record 2 has flag 2 ([`Interpreter::head_slot_flag`],
    ///    0x446790, 0x446a6e, 0x4478fa, 0x447414, 0x44768b), nothing more happens:
    ///    no release, no put and no drawing (0x4467a1, 0x446a7f, 0x44790b,
    ///    0x447425, 0x44769c).
    ///    A person whose definition has one container slot of its own has
    ///    its own first record there, without the flag; one with two or
    ///    more, the second container slot, flagged as its SLOT entry says.
    /// 4. The object record 2 holds, if any, is let go
    ///    ([`Interpreter::release_from_head`], 0x4481eb).
    /// 5. The indicator is put into slot 1 (record 2) with the lot told
    ///    (virtual function 0x58: the object's position and level, slot 1,
    ///    last argument 1).
    ///
    /// The rest is drawing: the indicator's sprite is told the object's
    /// draw group and shown.
    pub(crate) fn put_in_head(
        &self,
        world: &mut World,
        indicator: u16,
        id: u16,
    ) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let [p0, p1, level] = position(world, id).map_err(fail)?;
        if off_lot(world, [p0, p1]) {
            return Ok(());
        }
        let Some(held) = self.head_slot(world, id)? else {
            return Err(fail(Trap::invalid(format!(
                "object {id} has no record 2: 1.91 reads through a null record \
                 (0x44676c, 0x446a44, 0x4478d0, 0x4473f0, 0x447667)"
            ))));
        };
        if !self.head_slot_flag(world, id).map_err(fail)? {
            return Ok(());
        }
        if let Some(held) = registered(world, held) {
            self.release_from_head(world, held)?;
        }
        self.put(
            world,
            indicator,
            Place {
                on_lot: on_lot([p0, p1]),
                position: [p0, p1],
                container: Some(id),
                slot: 1,
                level,
            },
            true,
        )
    }

    /// Whether a person's record 2 (slot 1 as scripts count it) has flag 2,
    /// which the selection asks before it puts the first indicator there
    /// (0x44678d..0x4467a1), and a famous Sim's star marker asks before it
    /// goes there ([`Interpreter::mark_star`]: 0x446d98..0x446dac,
    /// 0x447094..0x4470a8, 0x447c00..0x447c14), as does each indicator put
    /// into a head ([`Interpreter::put_in_head`]: 0x446a6e, 0x447414,
    /// 0x44768b, 0x4478fa). The flags are the
    /// constructor's: a save restores only a record's object ID (0x4344d3),
    /// and the lot does not keep them.
    ///
    /// The base constructor (0x431aaf) makes record 0, then one record for
    /// each container entry of the definition's SLOT, in order (0x46e2d1:
    /// kind 0, at 0x46e348..0x46e36c). Such a record's flags are the
    /// entry's loaded word +0x14 (0x46debb), which the SLOT reader fills
    /// from the field after the maximum size (0x46e0de, at 0x46e210):
    /// [`sims_formats::execution::Slot::unknown`]. Then the person's
    /// constructor (0x45962b) adds five records; only its second has flag
    /// 2 (0x45966d). So record 2 has the flag when the definition has no
    /// container entries, not when it has one (record 2 is then the
    /// person's first, flags 0, 0x46de93), and with two or more as the
    /// second entry's word says. A definition whose word 20 (+0x28) is 0
    /// names no SLOT, whatever the file holds (0x431afb), so it has no
    /// container entries. No installed person definition has a container
    /// entry. A SLOT older than version 5 stores no such word, so it is 0,
    /// as the entry's constructor leaves it (0x46e0d3).
    pub(crate) fn head_slot_flag(&self, world: &World, sim: u16) -> Result<bool, Trap> {
        let object = world
            .objects
            .get(&sim)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| Trap::invalid("object has no definition".into()))?;
        // 0x431afb: word 20 of 0 looks up no SLOT (`Program::slots`).
        let slots = self.program.slots(definition.resource, definition.chunk);
        let mut containers = slots.iter().filter(|entry| entry.kind == CONTAINER_SLOT);
        Ok(match (containers.next(), containers.next()) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(_), Some(second)) => second.unknown & 2 != 0,
        })
    }

    /// What record 2 of `id` (slot 1 as scripts count it) holds: an
    /// object ID or 0, or None when `id` has no such record. 1.91 takes the
    /// record by its fixed place (`records + 2 * 0x24`, 0x446a4a, 0x4478d6,
    /// 0x44766d) whether or not the definition has container slots of its
    /// own; whether it is a head slot is its flag 2
    /// ([`Interpreter::head_slot_flag`]).
    pub(crate) fn head_slot(&self, world: &World, id: u16) -> Result<Option<i16>, Fault> {
        let object = world.objects.get(&id).ok_or_else(|| Fault {
            object: id,
            at: None,
            trap: missing(),
        })?;
        Ok(object.slots.get(2).map(|slot| slot.object))
    }

    /// The date indicator (the lot's second indicator) onto `target`'s head
    /// ([`Interpreter::put_in_head`]). The callers have looked `target` up
    /// by its ID (0x40743b) from the dating person's word 77.
    pub(crate) fn mark_date(&self, world: &mut World, target: u16) -> Result<(), Fault> {
        let indicator = world.indicators[1];
        self.put_in_head(world, indicator, target)
    }

    /// 0x4481eb, for an object in a Sim's head slot: reads the argument's GUID
    /// FIRST, then for a person resolves its head slot (record 2; none, nothing
    /// happens). Matching native `0x4481eb` (`legacy-final:crates/sims-vm/src/indicator_pools.rs:229`),
    /// the GUID check tests the argument's GUID, not the resolved occupant's:
    /// an indicator or pooled star marker (`STAR_MARKER`, `0xE933_7020`) leaves
    /// the lot unannounced (virtual function 0x50 with 0), after a star marker
    /// in use goes back to the available pool (`0x448338..0x4483d1`,
    /// [`Interpreter::release_star`]); any other
    /// object (including a person passed directly) does nothing.
    pub(crate) fn release_from_head(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
        let guid = object.guid;
        let target = if self.words(world, id).map_err(fail)?[word::TYPE] == 2 {
            object
                .slots
                .get(2)
                .and_then(|s| registered(world, s.object))
        } else {
            Some(id)
        };
        let Some(target) = target else {
            return Ok(());
        };
        if guid == STAR_MARKER {
            Self::release_star(world, target);
        }
        if guid == STAR_MARKER || INDICATORS.contains(&guid) {
            self.take_off(world, target, false)?;
        }
        Ok(())
    }
}
