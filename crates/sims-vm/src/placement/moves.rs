//! Taking one object off and putting one object on.

use super::*;

impl Interpreter<'_> {
    /// One object leaves the lot (0x433125). An object that is not a tile
    /// of a group is asked function 10 first; a group asks all its tiles
    /// before any leaves. Then the object's links go to the object behind
    /// it, it and what it holds move off the lot, a seat it faced is
    /// worked out again, and whatever held it is asked function 9.
    pub(super) fn take_off_one(
        &self,
        world: &mut World,
        id: u16,
        notify: bool,
    ) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let words = self.words(world, id).map_err(fail)?;
        if words[word::GROUP] == 0 {
            self.callback(world, id, function::LEAVING, 0)?;
        }
        let old = position(world, id).map_err(fail)?;
        let old_tile = tile(old);
        let old_facing = datum(world, id, data::FACING).map_err(fail)?;
        if datum(world, id, data::FLAGS_2).map_err(fail)? as u16 & 0x400 != 0 {
            let room = datum(world, id, data::ROOM).map_err(fail)?;
            world.mark_room(room);
        }
        let parent = capture(world, id).map_err(fail)?.container;
        relink(world, id, NOWHERE).map_err(fail)?;
        set_datum(world, id, data::CONTAINER, 0).map_err(fail)?;
        set_datum(world, id, data::CONTAINER_SLOT, -1).map_err(fail)?;
        self.move_tree(world, id, OFF_LOT).map_err(fail)?;
        let flags = datum(world, id, data::FLAGS).map_err(fail)?;
        set_datum(world, id, data::FLAGS, flags & !0x100).map_err(fail)?;
        // The original reads the level again after the move, so the tile
        // it uses from here on is on level 1.
        let level = position(world, id).map_err(fail)?[2] as i8;
        let was = [old_tile[0], old_tile[1], level];
        if self.has_function(world, id, SEAT) {
            self.seats_beside(world, forward(was, old_facing).map_err(fail)?)?;
        }
        if let Some(parent) = parent
            && world.objects.contains_key(&parent)
        {
            self.callback(world, parent, function::PLACED, 0)?;
        }
        // 0x4332b7: the door test reads the definition the object stands
        // for, not its own. Use the captured `old_tile` (including its floor)
        // and only clear `PORTAL_TILE` when no other on-lot portal remains on
        // that tile (e.g. if two doors ever shared a tile).
        let door = self
            .master_words(world, id, "taking a door off (0x4332af)")
            .map_err(fail)?[word::PORTAL]
            == 6;
        if door {
            self.clear_portal_if_unoccupied(world, id, old_tile)?;
        }
        if notify {
            self.left_lot(world, id)?;
        }
        Ok(())
    }

    /// What the object registry does when it is told an object left the
    /// lot (0x447d2b, 0x4481eb): an indicator or star marker (`STAR_MARKER`)
    /// is taken off the lot once more, this time without telling the registry,
    /// and a star marker in use goes back to the available pool
    /// ([`Interpreter::release_star`]).
    /// So an indicator or star marker that leaves is asked function 10 twice.
    /// Any other object changes nothing, and neither does a person: the
    /// original looks up what the person holds in its slot 1 and then goes by
    /// the person's own type.
    ///
    /// The registry does this only while it is switched on (its byte
    /// 0x11). In a trace of a load it is switched off only while the lot
    /// is being cleared, which does not come through here.
    pub(super) fn left_lot(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
        if (!INDICATORS.contains(&object.guid) && object.guid != STAR_MARKER)
            || object.person.is_some()
        {
            return Ok(());
        }
        if object.guid == STAR_MARKER {
            Self::release_star(world, id);
        }
        self.take_off_one(world, id, false)
    }

    /// One object is put at a place (0x433340).
    pub(super) fn put_one(
        &self,
        world: &mut World,
        id: u16,
        to: Place,
        notify: bool,
    ) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let words = self.words(world, id).map_err(fail)?;
        let old = position(world, id).map_err(fail)?;
        // 0x433349..0x43336f: whether the old position is off the active
        // lot (0x422632 with the lot, 0x6e552c), so against the lot's size,
        // not the arrays' 64 tiles.
        let was_outside = off_lot(world, [old[0], old[1]]);
        let level = match to.container {
            Some(parent) => position(world, parent).map_err(fail)?[2],
            None => to.level,
        };
        let old_facing = datum(world, id, data::FACING).map_err(fail)?;
        let old_tile = tile(old);
        relink(world, id, NOWHERE).map_err(fail)?;
        let now = position(world, id).map_err(fail)?[2] as i8;
        let was = [old_tile[0], old_tile[1], now];
        if self.has_function(world, id, SEAT) {
            self.seats_beside(world, forward(was, old_facing).map_err(fail)?)?;
        }
        // 0x433427: as on taking off, the definition the object stands for.
        let portal = self
            .master_words(world, id, "placing a door (0x43341f)")
            .map_err(fail)?[word::PORTAL]
            == 6;
        if portal {
            self.clear_portal_if_unoccupied(world, id, old_tile)?;
        }
        let point = match to.container {
            Some(parent) => {
                let p = position(world, parent).map_err(fail)?;
                [p[0], p[1]]
            }
            None => to.position,
        };
        let place = Place {
            on_lot: true,
            position: point,
            level,
            slot: if to.container.is_some() { to.slot } else { -1 },
            container: to.container,
        };
        relink(world, id, place).map_err(fail)?;
        set_datum(
            world,
            id,
            data::CONTAINER,
            to.container.map_or(0, |parent| parent as i16),
        )
        .map_err(fail)?;
        set_datum(world, id, data::CONTAINER_SLOT, place.slot as i16).map_err(fail)?;
        self.move_tree(world, id, [point[0], point[1], level])
            .map_err(fail)?;
        let new_tile = tile(position(world, id).map_err(fail)?);
        self.seats_beside(world, new_tile)?;
        if self.has_function(world, id, SEAT) {
            let level = position(world, id).map_err(fail)?[2] as i8;
            let facing = datum(world, id, data::FACING).map_err(fail)?;
            let ahead = forward([new_tile[0], new_tile[1], level], facing).map_err(fail)?;
            self.seats_beside(world, ahead)?;
        }
        self.walls_beside(world, id)?;
        if words[word::GROUP] == 0 {
            self.callback(world, id, function::PLACED, 0)?;
        }
        if let Some(parent) = to.container {
            self.callback(world, parent, function::PLACED, 0)?;
        }
        let now = position(world, id).map_err(fail)?;
        // 0x4335a2..0x4335cc: the arrival (0x44752e) runs when the x word
        // moved (only +0xf4 is compared) and the old position was off the
        // lot.
        if now[0] != old[0] && was_outside && notify {
            self.placed_from_outside(world, id)?;
        }
        if portal {
            let level = position(world, id).map_err(fail)?[2] as i8;
            self.mark_portal(world, [new_tile[0], new_tile[1], level], true)
                .map_err(fail)?;
        }
        if datum(world, id, data::FLAGS_2).map_err(fail)? as u16 & 0x400 != 0 {
            let room = datum(world, id, data::ROOM).map_err(fail)?;
            world.mark_room(room);
        }
        Ok(())
    }
}
