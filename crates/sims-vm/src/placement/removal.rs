//! Taking objects off, refreshing before removal and removing them.

use super::*;

impl Interpreter<'_> {
    /// The tiles of the group an object belongs to, lead tile first, or
    /// the object alone if it has one tile.
    pub(crate) fn parts(&self, world: &World, id: u16) -> Result<Vec<u16>, Trap> {
        let object = world.objects.get(&id).ok_or_else(missing)?;
        let Some(part) = &object.multipart else {
            return Ok(vec![id]);
        };
        let lead = if part.parent == 0 {
            id
        } else {
            part.parent as u16
        };
        let mut parts = vec![lead];
        let mut last = lead;
        while let Some(&next) = world.next_parts.get(&last) {
            if parts.contains(&next) {
                return Err(Trap::invalid("the tiles of a group form a loop".into()));
            }
            parts.push(next);
            last = next;
        }
        if !parts.contains(&id) || parts.iter().any(|p| !world.objects.contains_key(p)) {
            return Err(Trap::invalid(format!(
                "object {id} is not among the tiles of its group"
            )));
        }
        Ok(parts)
    }

    /// Takes an object off the lot. It stays registered, at the off-lot
    /// position, in no container and no room. A multi-tile object takes
    /// its whole group off (0x422d86): every tile is asked function 10,
    /// then every tile leaves.
    ///
    /// A person is refused here: only a person on its way to removal is
    /// ported ([`Interpreter::take_off_to_remove`]).
    pub(crate) fn take_off(&self, world: &mut World, id: u16, notify: bool) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
        if object.person.is_some() {
            return Err(fail(Trap::unsupported(
                "taking a person off the lot other than to remove it is not ported: its \
                 animator is then refreshed (0x58da12, from 0x4332ed) if the house view found \
                 it on screen at its last draw (animator byte +0x109, 0x590b8b), which is not \
                 kept"
                    .into(),
            )));
        }
        if object.multipart.is_none() {
            return self.take_off_one(world, id, notify);
        }
        // A door's or window's take-off (0x4634f2) gives its walls style 1
        // back before the group's own take-off (0x422d86) asks a tile.
        if self.is_portal_group(world, id).map_err(fail)? {
            self.portal_walls(world, id, false).map_err(fail)?;
        }
        let parts = self.parts(world, id).map_err(fail)?;
        for &part in &parts {
            if world.objects.contains_key(&part) {
                self.callback(world, part, function::LEAVING, 0)?;
            }
        }
        for &part in &parts {
            if world.objects.contains_key(&part) {
                self.take_off_one(world, part, notify)?;
            }
        }
        self.door_moved(world, id)
    }

    /// A door's group taken off or put (the portal's own versions of the
    /// group's virtual functions 0x50 and 0x58, 0x4634f2 and 0x4630d9,
    /// for an object made as a portal: a tile of a group whose master has
    /// type 8, 0x440a91, whatever the tile's own type) ends with every portal's costs forgotten
    /// ([`Interpreter::forget_portal_costs`], 0x46387c), so routes work
    /// their way through the doors out again.
    ///
    /// The walls' styles are given and given back before this
    /// ([`Interpreter::portal_walls`], 0x463159 and 0x4634f2's first
    /// loop). Not ported here: the room update at the door's tile
    /// (0x476a18), which both versions run.
    pub(super) fn door_moved(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        if self.is_portal_group(world, id).map_err(fail)? {
            self.forget_portal_costs(world).map_err(fail)?;
        }
        Ok(())
    }

    /// Person `id`'s animator refresh at a take-off on its way to removal
    /// that is not its own Remove Object Instance that yields (0x4332e0
    /// to 0x4332ed, 0x58da12). The refresh runs only if the house view
    /// drew the person (animator byte +0x109), which is not kept. It is
    /// worked out on a copy of the lot as the take-off left it
    /// (`Interpreter::refresh_at_take_off`), after the head slot and hand
    /// are checked as for [`Interpreter::take_self_off`], and must write
    /// nothing but the person's animator and base layer and play no
    /// sound. The lot goes on without it.
    ///
    /// The two branches then differ only in that person's animator until
    /// its deletion at the end of the update destroys it, and nothing may
    /// read it before: a person queued for removal fails if it starts its
    /// tick (`Interpreter::tick_person`) or runs a primitive that reads an
    /// animator ([`reads_no_animator`]), and so does a head that looks at
    /// it (`crate::head`) and a person left queued after a partial pass
    /// (`Interpreter::end_of_update`). Kept, as for every removal of a
    /// person ([`Interpreter::take_off_to_remove`]): the deletion's last
    /// reset reads none of it in its own code (0x45e791 to 0x45ecee,
    /// 0x45ecf1, 0x45e6cd), but runs trees at once that may read person
    /// words 41, 42 and 45, which the head's measurement and step write
    /// (0x59053c to 0x5905ef, 0x5907a6 to 0x59087b): the Reset tree
    /// (0x45ea80), function 4 of each queued action's target (0x45ed40)
    /// and the resets of the objects it used (0x45e86e), after every
    /// person lets go of it (0x444306). Static sweep, direct calls only.
    pub(crate) fn refresh_before_removal(&self, world: &World, id: u16) -> Result<Pending, Trap> {
        let object = world.objects.get(&id).ok_or_else(missing)?;
        if object.slots.get(1).is_some_and(|slot| slot.object != 0) {
            return Err(Trap::unsupported(format!(
                "person {id}, whose hand holds something, taken off the lot on its way to \
                 removal other than by its own Remove Object Instance that yields: its \
                 animator's refresh (0x58da12), made only if the house view drew it, is taken \
                 to read only its head slot (0x58dae5 to 0x58dc55)"
            )));
        }
        head_slot_redraw(world, id)?;
        self.refresh_at_take_off(world, id)
    }

    /// Person `id` takes itself off the lot, while its own tick runs its
    /// thread (Find Location For mode 1 on itself, 0x44b519). The take-off
    /// is the one-tile path of [`Interpreter::take_off`] (0x433125, which
    /// a person's vtable 0x667378 shares), and at its end (0x4332e0 to
    /// 0x4332ed, before the registry is told) the person's animator is
    /// refreshed (its virtual function 0x54 with 1, 0x58da12), which does
    /// nothing unless animator byte +0x109 is set (0x58da2c).
    ///
    /// That byte is what the house view's last draw found (virtual
    /// function 0x6c, 0x590b8b): byte +0xd9, or else whether the person's
    /// bounds were on screen (0x5a0a8a). It is presentation and not kept.
    /// When it is set, the refresh does in small what the animator's tick
    /// does (0x58dc72), at the same clock: it reads the clock (+0xb4),
    /// removes a blend layer with no weight (+0x10; none is made here),
    /// updates the draw state and the face (0x434101, 0x58faf6, left out
    /// as in the tick), forces the skin's update at the clock (0x5992b3
    /// with 1; its second argument only gates the pose, 0x59820a), places
    /// the animator (virtual function 0x60), and runs the head's step,
    /// measurement and restoration (0x590768, 0x5904d2, 0x590b27). Then it
    /// redraws what the person's head slot holds (0x58dae5 to 0x58dc55;
    /// [`head_slot_redraw`]).
    ///
    /// Whether the byte was set is not known, so both branches are kept
    /// apart until they meet. The refresh is worked out here, on a copy
    /// of the lot as the take-off leaves it
    /// (`Interpreter::refresh_at_take_off`), and fails unless it writes
    /// nothing but the person's animator and base layer and plays no
    /// sound. The lot goes on without it. The person's own animator tick
    /// follows in the same tick, at the same clock, after its thread
    /// yields; until then only primitives that read nothing of an
    /// animator may run ([`reads_no_animator`]), so they cannot tell the
    /// branches apart. The tick settles it
    /// (`Interpreter::tick_animator_after_take_off`). A person whose head
    /// slot holds a person or a tile of a group fails
    /// ([`head_slot_redraw`]), and so does one whose hand (slot 1) holds
    /// anything, and a take-off outside the person's own tick.
    pub(crate) fn take_self_off(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let refreshing = self
            .refreshing
            .filter(|r| r.borrow().person == id && r.borrow().pending.is_none());
        let Some(refreshing) = refreshing else {
            return self.take_off(world, id, true);
        };
        let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
        if object.multipart.is_some() {
            return Err(fail(Trap::invalid("a person with several tiles".into())));
        }
        // The refresh comes after the callbacks below, so its head slot
        // redraw reads the slot there ([`head_slot_redraw`]); it is read
        // before them too, which can only add stops. A person whose hand
        // holds something (slot 1) also fails, which can only add stops:
        // the refresh reads no other container entry.
        let holding = |world: &World| {
            let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
            if object.slots.get(1).is_some_and(|slot| slot.object != 0) {
                return Err(fail(Trap::unsupported(
                    "a person whose hand holds something taking itself off the lot: its \
                     animator's refresh, if the house view drew it, is taken to read only its \
                     head slot (0x58dae5 to 0x58dc55)"
                        .into(),
                )));
            }
            head_slot_redraw(world, id).map_err(fail)
        };
        holding(world)?;
        // 0x4332e0 to 0x4332ed: the refresh comes after the holder's
        // function 9 and the portal's tiles, before the registry is told,
        // which changes nothing for a person (`left_lot`).
        self.take_off_one(world, id, false)?;
        holding(world)?;
        let pending = self.refresh_at_take_off(world, id).map_err(fail)?;
        self.left_lot(world, id)?;
        refreshing.borrow_mut().pending = Some(pending);
        Ok(())
    }

    /// Person `id`'s second animator refresh before its animator's tick:
    /// it took itself off the lot earlier in its tick
    /// ([`Interpreter::take_self_off`]), and now leaves it again on its
    /// way to removal, removing itself and yielding (the removal queue,
    /// 0x442d70, then 0x433125 and 0x58da12 again). Whether the house view
    /// drew the person (animator byte +0x109) was decided by its last
    /// draw, and no draw comes in between, so both refreshes are made or
    /// neither is. The drawn branch's refresh is made again on top of the
    /// first, on a copy of the lot as the second take-off leaves it, and
    /// must write nothing but the animator and its base layer and play
    /// no sound ([`Interpreter::refresh_at_take_off`]). The person's
    /// animator's tick then checks that both refreshes and the tick reach
    /// what the tick alone does
    /// ([`Interpreter::tick_animator_after_take_off`]). As at the first
    /// take-off, a hand (slot 1) that holds anything fails, and so does a
    /// head slot whose redraw is not read ([`head_slot_redraw`]).
    pub(crate) fn refresh_again(
        &self,
        world: &World,
        id: u16,
        pending: &mut Pending,
    ) -> Result<(), Trap> {
        let person = world.objects.get(&id).ok_or_else(missing)?;
        if person.slots.get(1).is_some_and(|slot| slot.object != 0) {
            return Err(Trap::unsupported(
                "a person whose hand holds something leaving the lot a second time before its \
                 animator's tick: its animator's refresh, if the house view drew it, is taken \
                 to read only its head slot (0x58dae5 to 0x58dc55)"
                    .into(),
            ));
        }
        head_slot_redraw(world, id)?;
        let mut drawn = world.clone();
        pending.refreshed.restore(&mut drawn, id);
        pending.refreshed = self.refresh_at_take_off(&drawn, id)?.refreshed;
        Ok(())
    }

    /// Takes an object off the lot on its way to removal: from the removal
    /// queue (0x442d70) or the removal itself (0x44123f), both of which
    /// call its virtual function 0x50 with 1. An object that is not a
    /// person goes as [`Interpreter::take_off`] takes it.
    ///
    /// A person (one tile; vtable 0x667378 shares 0x433125 with an
    /// ordinary object) leaves as an object does ([`Interpreter::take_off`]'s
    /// one-tile path), with one step more: its virtual function 0x2c gives
    /// its animator (person +0xadc, 0x4594de), whose virtual function 0x54
    /// is called with 1 (0x4332e0 to 0x4332ed, 0x58da12). That refresh
    /// returns at once unless animator byte +0x109 is set (0x58da2c): the
    /// result of the draw bounds' test of the house view's last draw
    /// (virtual function 0x6c, 0x590b8b), which is presentation and not
    /// kept. When it is set, the refresh reads the animator's clock again
    /// (virtual function 0x34), forces the skin's update at it (0x5992b3
    /// with 1), places the animator (virtual function 0x60), runs the
    /// head's step, measurement and restoration (0x590768, 0x5904d2,
    /// 0x590b27), and redraws what the person carries in its slot 1.
    ///
    /// Here the refresh returns at once, as for a person the view did not
    /// draw. Kept: the byte is not always set for a drawn person (in a
    /// capture the salesman has 1 at update 900 and 0 at updates 950 to
    /// 1000). Its writers for a person's animator are the constructor (0,
    /// 0x5847c6), the person's tick (0x58f6c6, 0x58f6e4: the draw test,
    /// byte +0xd9 or else on screen, or 1 while house-view byte 0x6e48c0
    /// is set), each draw (0x590cf2), and dressing a type with definition
    /// flag 8 whose word 8 is above 0 (1, 0x58a20a). When
    /// set, the head's step (0x590768) advances the head's clock and
    /// counts person word 45 down, which a script could read. So the
    /// callers take only the cases where that cannot be read first: the
    /// Remove Object Instance queue takes a person as it is when it
    /// removes itself and yields (`Machine::queue_removal`), and otherwise
    /// works the refresh out on a copy and holds it until the person's
    /// animator's tick ([`Interpreter::refresh_before_removal`]). Removal at once
    /// ([`Interpreter::remove_now`], which the end of the update runs for
    /// the queued person, so the original refreshes it a second time)
    /// deletes the person right after, so only the deletion's last reset
    /// could read what the refresh wrote: the trees its last reset runs at
    /// once (0x45ea80, 0x45ed40, 0x45e86e) may read person words 41, 42
    /// and 45 (kept, as above). Other cases fail loudly. Either way it writes only the person's own
    /// animator and data words, and the drawing of what it carries, and
    /// the removal at the end of the same lot update destroys the
    /// animator and the person. Before that, the person's own tick (after
    /// its thread yields at Remove Object Instance) brings the skin up to
    /// date at the same clock as the refresh would have, and runs the
    /// head's step. What could still differ is read only by another
    /// person's head that looks at this one (`crate::head`, 0x59293d) or
    /// by a person still queued after the update ([`Interpreter::end_of_update`]);
    /// both fail loudly.
    pub(crate) fn take_off_to_remove(
        &self,
        world: &mut World,
        id: u16,
        notify: bool,
    ) -> Result<(), Fault> {
        let object = world.objects.get(&id).ok_or_else(|| Fault {
            object: id,
            at: None,
            trap: missing(),
        })?;
        if object.person.is_none() {
            return self.take_off(world, id, notify);
        }
        if object.multipart.is_some() {
            return Err(Fault {
                object: id,
                at: None,
                trap: Trap::invalid("a person with several tiles".into()),
            });
        }
        self.take_off_one(world, id, notify)
    }
}
