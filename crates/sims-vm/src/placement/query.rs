//! Footprints, definition words, functions, moving object trees and portal marks.

use super::*;

impl Interpreter<'_> {
    /// The footprint an object that is not a person gets off the lot,
    /// as taking it off the lot works it out (`move_tree`).
    pub(crate) fn off_lot_footprint(&self, world: &World, id: u16) -> Result<[i32; 4], Trap> {
        let words = self.words(world, id)?;
        footprint(OFF_LOT, words, datum(world, id, data::FACING)?, None)
    }

    /// An object's footprint worked out again where it stands: 0x433d16
    /// with the object's own position (+0xf4), whose result the caller
    /// stores at +0x100. `person` stands in for the person's data words,
    /// so a caller can work it out as it will be after changing them; it
    /// is None for an object that is not a person.
    pub(crate) fn standing_footprint(
        &self,
        world: &World,
        id: u16,
        person: Option<&[i16]>,
    ) -> Result<[i32; 4], Trap> {
        let words = self.words(world, id)?;
        let object = world.objects.get(&id).ok_or_else(missing)?;
        if object.person.is_some() != person.is_some() {
            return Err(Trap::invalid(
                "person data given for an object that is not a person, or none for one".into(),
            ));
        }
        if person.is_some() != (words[word::TYPE] == 2) {
            return Err(Trap::invalid(
                "an object and its definition disagree on whether it is a person".into(),
            ));
        }
        footprint(
            object.position,
            words,
            datum(world, id, data::FACING)?,
            person,
        )
    }

    /// The definition an object stands for (0x45728d): its own, or for a
    /// tile of a group the group's master ([`crate::Program::master_definition`]).
    /// A group with no master fails, naming `site`, since the original
    /// reads through a null pointer there.
    pub(crate) fn master_words(
        &self,
        world: &World,
        id: u16,
        site: &str,
    ) -> Result<&[i16; DEFINITION_WORDS], Trap> {
        let object = world.objects.get(&id).ok_or_else(missing)?;
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| Trap::invalid(format!("object {id} has no definition")))?;
        self.program
            .master_definition(definition.resource, definition.chunk)
            .map_err(Trap::invalid)?
            .ok_or_else(|| {
                Trap::unsupported(format!(
                    "object {id}'s group has no master definition in its file, and {site} \
                     reads through a null pointer (0x45728d)"
                ))
            })
    }

    /// An object's footprint were it at `position` facing `facing`
    /// (0x433d16 with a position given, as Snap's wall test calls it with
    /// its facing set for the call, 0x455263).
    pub(crate) fn footprint_at(
        &self,
        world: &World,
        id: u16,
        position: [i32; 3],
        facing: i16,
    ) -> Result<[i32; 4], Trap> {
        let words = self.words(world, id)?;
        let object = world.objects.get(&id).ok_or_else(missing)?;
        let person = object.person.as_ref().map(|p| p.data.as_slice());
        if person.is_some() != (words[word::TYPE] == 2) {
            return Err(Trap::invalid(
                "an object and its definition disagree on whether it is a person".into(),
            ));
        }
        footprint(position, words, facing, person)
    }

    pub(crate) fn words(&self, world: &World, id: u16) -> Result<&[i16; DEFINITION_WORDS], Trap> {
        let object = world.objects.get(&id).ok_or_else(missing)?;
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| Trap::invalid("object has no definition".into()))?;
        self.program
            .definition(definition.resource, definition.chunk)
            .ok_or_else(|| Trap::invalid("the program holds no definition for an object".into()))
    }

    /// Whether an object's callback table names a tree for a function.
    /// An object's type: word 9 of its definition.
    pub(crate) fn kind(&self, world: &World, id: u16) -> Result<i16, Trap> {
        Ok(self.words(world, id)?[word::TYPE])
    }

    pub(crate) fn has_function(&self, world: &World, id: u16, function: usize) -> bool {
        self.function_tree(world, id, function) != 0
    }

    /// The action tree an object's definition names for a function (the
    /// first word of its callback entry, 0x457c38, 0x455fa9), or 0 for
    /// none, a function past the table's end, or a missing object.
    pub(crate) fn function_tree(&self, world: &World, id: u16, function: usize) -> u16 {
        world
            .objects
            .get(&id)
            .and_then(|object| {
                crate::interpreter::object_definition(self.catalog, world, object.guid)
            })
            .and_then(|definition| {
                self.program
                    .libraries
                    .get(&definition.resource)
                    .and_then(|l| l.callbacks.get(&definition.chunk))
            })
            .and_then(|table| table.get(function))
            .map_or(0, |f| f.action)
    }

    /// Moves an object and everything it holds to a position (0x433e50).
    /// Each gets the position, its footprint there, and the room of the
    /// position in data word 29. When that changes the room of an object
    /// that lights its room (data word 7), the old and the new room are
    /// marked as not counted.
    ///
    /// The objects it holds are the ones its slots after slot 0 name, and
    /// theirs. An ID that names no object is skipped.
    pub(crate) fn move_tree(&self, world: &mut World, root: u16, to: [i32; 3]) -> Result<(), Trap> {
        let room = world
            .room_at(to)
            .map_err(|error| Trap::unsupported(error.to_string()))?;
        let mut pending = vec![root];
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                return Err(Trap::invalid(format!(
                    "the objects object {root} holds form a loop"
                )));
            }
            let words = self.words(world, id)?;
            let object = world.objects.get(&id).ok_or_else(missing)?;
            let person = object.person.as_ref().map(|p| p.data.as_slice());
            if person.is_some() != (words[word::TYPE] == 2) {
                return Err(Trap::invalid(
                    "an object and its definition disagree on whether it is a person".into(),
                ));
            }
            let bounds = footprint(to, words, datum(world, id, data::FACING)?, person)?;
            let old = datum(world, id, data::ROOM)?;
            let lights = datum(world, id, data::LIGHTS_ROOM)? != 0;
            pending.extend(
                object
                    .slots
                    .iter()
                    .skip(1)
                    .rev()
                    .filter_map(|entry| registered(world, entry.object)),
            );
            if old != room && lights {
                world.mark_room(old);
                world.mark_room(room);
            }
            let object = world.objects.get_mut(&id).ok_or_else(missing)?;
            object.position = to;
            object.footprint = bounds;
            object.data[data::ROOM] = room;
        }
        Ok(())
    }

    /// Tells the objects on a tile whether a seat faces them (the
    /// original's pass over a tile after something beside it moved). A
    /// seat is an object with function 26 that is the first solid object
    /// on a tile next to this one and faces this one. Every object on the
    /// tile, and everything those hold, gets flag 0x100 of data word 8 set
    /// or cleared, and one whose flag changed and that has function 25 is
    /// asked function 9.
    pub(super) fn seats_beside(&self, world: &mut World, at: [i8; 3]) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: 0,
            at: None,
            trap,
        };
        if !tile_inside_lot(world, at) {
            return Ok(());
        }
        let Some(root) = head(world, at) else {
            return Ok(());
        };
        let mut seat = false;
        for direction in [0usize, 2, 4, 6] {
            let other = forward(at, direction as i16).map_err(fail)?;
            if !tile_inside_lot(world, other) {
                continue;
            }
            let mut current = head(world, other);
            let mut seen = BTreeSet::new();
            while let Some(id) = current {
                if !seen.insert(id) {
                    return Err(fail(Trap::invalid(
                        "the objects on a tile link in a loop".into(),
                    )));
                }
                if datum(world, id, data::FLAGS).map_err(fail)? & 4 == 0 {
                    break;
                }
                current = slot(world, id, 0).map_err(fail)?;
            }
            if let Some(id) = current
                && self.has_function(world, id, SEAT)
                && datum(world, id, data::FACING).map_err(fail)? as u16
                    == ((direction as u16 + 4) & 7)
            {
                seat = true;
                break;
            }
        }
        let mut cursor = Cursor::from_root(Some(root));
        let mut seen = BTreeSet::new();
        while let Some(id) = cursor.current {
            if !seen.insert(id) {
                return Err(fail(Trap::invalid(
                    "the objects on a tile link in a loop".into(),
                )));
            }
            let old = datum(world, id, data::FLAGS).map_err(fail)? as u16;
            let flags = if seat { old | 0x100 } else { old & !0x100 };
            set_datum(world, id, data::FLAGS, flags as i16).map_err(fail)?;
            if old != flags && self.has_function(world, id, SEAT_CHANGED) {
                self.callback(world, id, function::PLACED, 0)?;
            }
            cursor.advance(world).map_err(fail)?;
        }
        Ok(())
    }

    /// Works out which sides of an object's tile have a wall (0x434fac)
    /// and writes them to the low six bits of data word 5, for an object
    /// with function 6, which is asked that function when the bits change.
    /// A side counts if it has a wall segment that is not a fence (styles
    /// 2, 12, 13 and 14). The bits are turned to the object's facing.
    pub(super) fn walls_beside(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        if !self.has_function(world, id, WALLS_CHANGED) {
            return Ok(());
        }
        let old = datum(world, id, data::WALLS).map_err(fail)?;
        let p = position(world, id).map_err(fail)?;
        let level = usize::try_from(p[2] - 1)
            .ok()
            .filter(|&l| l < 2)
            .ok_or_else(|| fail(Trap::unsupported(format!("an object on level {}", p[2]))))?;
        let [x, y, _] = tile(p);
        let mut flags = old as u16 & 0xffc0;
        if tile_inside_lot(world, [x, y, 0]) {
            // 0x435032: the facing over -2, kept to 0 to 3.
            let rotation = (i32::from(datum(world, id, data::FACING).map_err(fail)?) / -2) & 3;
            let sides = wall_sides(world, [x, y], level, rotation as u32).map_err(fail)?;
            for (side, style) in sides.into_iter().enumerate() {
                if style.is_some_and(|style| !is_fence(style)) {
                    flags |= [1, 4, 2, 8][side];
                }
            }
        }
        if flags as i16 != old {
            set_datum(world, id, data::WALLS, flags as i16).map_err(fail)?;
            self.callback(world, id, WALLS_CHANGED, 0)?;
        }
        Ok(())
    }

    /// Whether `id`'s master definition marks it as a door/portal (`word::PORTAL == 6`).
    pub(crate) fn is_portal_object(&self, world: &World, id: u16) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        Ok(self
            .master_words(world, id, "checking portal object (0x4332af)")
            .map_err(fail)?[word::PORTAL]
            == 6)
    }

    /// Sets or clears the mark a door or window keeps on its tile
    /// (0x4330d7), which does nothing outside the lot's border.
    pub(super) fn mark_portal(
        &self,
        world: &mut World,
        at: [i8; 3],
        set: bool,
    ) -> Result<(), Trap> {
        if !tile_inside_lot(world, at) {
            return Ok(());
        }
        let level = usize::try_from(i32::from(at[2]) - 1)
            .ok()
            .filter(|&l| l < 2)
            .ok_or_else(|| Trap::unsupported(format!("a door on level {}", at[2])))?;
        let cell = (i32::from(at[0]) * FULL + i32::from(at[1])) as usize;
        let flags = world
            .arrays
            .get_mut(&FLAGS[level])
            .and_then(|a| a.data.get_mut(cell))
            .ok_or_else(|| Trap::invalid("the lot has no tile flags".into()))?;
        *flags = (*flags & !PORTAL_TILE) | if set { PORTAL_TILE } else { 0 };
        Ok(())
    }

    pub(crate) fn clear_portal_if_unoccupied(
        &self,
        world: &mut World,
        id: u16,
        at: [i8; 3],
    ) -> Result<(), Fault> {
        if !tile_inside_lot(world, at) {
            return Ok(());
        }
        for (&other_id, other) in &world.objects {
            if other_id == id || other.position[0] < 0 || other.position[1] < 0 {
                continue;
            }
            if (other.position[0] >> 4) == i32::from(at[0])
                && (other.position[1] >> 4) == i32::from(at[1])
                && other.position[2] == i32::from(at[2])
                && self.is_portal_object(world, other_id)?
            {
                return Ok(());
            }
        }
        self.mark_portal(world, at, false).map_err(|trap| Fault {
            object: id,
            at: None,
            trap,
        })
    }
}
