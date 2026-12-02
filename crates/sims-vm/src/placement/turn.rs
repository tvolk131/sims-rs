//! Putting and turning objects, updating offsets, and wall sides and steps.

use super::*;

impl Interpreter<'_> {
    /// Puts an object at a place. A multi-tile object puts its whole
    /// group (0x422c2f): each tile goes where its offset from the given
    /// tile says, then every tile is asked function 9. A place off the lot
    /// takes the group off instead.
    pub(crate) fn put(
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
        let object = world.objects.get(&id).ok_or_else(|| fail(missing()))?;
        let Some(selected) = object.multipart.as_ref().map(|part| part.offset) else {
            return self.put_one(world, id, to, notify);
        };
        if object.person.is_some() {
            return Err(fail(Trap::invalid("a person with several tiles".into())));
        }
        let was_outside = !on_lot([object.position[0], object.position[1]]);
        let parts = self.parts(world, id).map_err(fail)?;
        for &part in &parts {
            let offset = world
                .objects
                .get(&part)
                .and_then(|o| o.multipart.as_ref())
                .ok_or_else(|| fail(missing()))?
                .offset;
            if on_lot(to.position) {
                let place = Place {
                    position: [
                        to.position[0]
                            .wrapping_sub(selected[0].wrapping_mul(16))
                            .wrapping_add(offset[0].wrapping_mul(16)),
                        to.position[1]
                            .wrapping_sub(selected[1].wrapping_mul(16))
                            .wrapping_add(offset[1].wrapping_mul(16)),
                    ],
                    level: to.level.wrapping_sub(selected[2]).wrapping_add(offset[2]),
                    ..to
                };
                self.put_one(world, part, place, notify)?;
            } else {
                self.take_off_one(world, part, notify)?;
            }
        }
        for &part in &parts {
            self.callback(world, part, function::PLACED, 0)?;
        }
        if was_outside && notify {
            self.placed_from_outside(world, id)?;
        }
        // A door's or window's put (0x4630d9) gives its walls its style
        // after the group's own put (0x422c2f).
        if self.is_portal_group(world, id).map_err(fail)? {
            self.portal_walls(world, id, true).map_err(fail)?;
        }
        self.door_moved(world, id)
    }

    /// Turns a group by `steps` times its turn step (a group's virtual
    /// function 0x4c, 0x422937), keeping the tile `id` where it stands:
    ///
    /// 1. The tile's position and level are noted, and the group is taken
    ///    off the lot with the lot told ([`Interpreter::take_off`],
    ///    0x422d86).
    /// 2. The turn is the tile's data word 23 times `steps`, in eighths.
    ///    A turn of 0 ends here, with the group off the lot.
    /// 3. Each tile, from the lead along the list, turns by it (data word
    ///    1, kept to 0 to 7), and the offsets are worked out again
    ///    ([`Interpreter::update_offsets`], vtable +0x88).
    /// 4. If the group does not fit where the tile was
    ///    ([`Interpreter::fits`], 0x422abb) and that place is on the lot
    ///    (0x422632), each tile turns back and the offsets are worked out
    ///    again.
    /// 5. If the group fits where the tile was, it is put there with the
    ///    lot told ([`Interpreter::put`], 0x422c2f).
    ///
    /// Not modeled, being presentation: each tile's redraw (0x434101) and
    /// the lighting around it (0x434ed6).
    pub(crate) fn turn_group(&self, world: &mut World, id: u16, steps: i32) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let [x, y, level] = position(world, id).map_err(fail)?;
        self.take_off(world, id, true)?;
        let step = (i32::from(datum(world, id, data::TURN_STEP).map_err(fail)?).wrapping_mul(steps)
            & 7) as i16;
        if step == 0 {
            return Ok(());
        }
        let parts = self.parts(world, id).map_err(fail)?;
        let turn = |world: &mut World, by: i16| -> Result<(), Fault> {
            for &part in &parts {
                let facing = datum(world, part, data::FACING).map_err(fail)?;
                let next_facing = facing.wrapping_add(by) & 7;
                set_datum(world, part, data::FACING, next_facing).map_err(fail)?;
            }
            self.update_offsets(world, id).map_err(fail)
        };
        turn(world, step)?;
        if !self.fits(world, id, [x, y], level)? && !off_lot(world, [x, y]) {
            turn(world, step.wrapping_neg())?;
        }
        if self.fits(world, id, [x, y], level)? {
            let to = Place {
                on_lot: on_lot([x, y]),
                position: [x, y],
                container: None,
                slot: -1,
                level,
            };
            self.put(world, id, to, true)?;
        }
        Ok(())
    }

    /// Turns a one-tile object by `steps` times its turn step (virtual
    /// function 0x4c of the object and person classes, vtables 0x666d34
    /// and 0x667378: 0x433f75), where it stands:
    ///
    /// 1. A `steps` of 0 or a turn step (data word 23) of 0 changes
    ///    nothing.
    /// 2. The facing (data word 1) becomes the old one plus the turn step
    ///    times `steps`, kept to 0 to 7.
    /// 3. If the object is a seat (it has function 26, 0x457c38,
    ///    0x455fa9), the tile in front of its old facing and the tile in
    ///    front of its new one are told whether a seat faces them
    ///    ([`Interpreter::seats_beside`], 0x433612), in that order. The
    ///    tiles are the object's tile one step that way (0x6c2934 and
    ///    0x6c2958 are [`forward`]'s steps) on its level. The second tile
    ///    is worked out after the first call, from the object's place and
    ///    facing as they are then, since that call can run a tree.
    /// 4. The walls beside it are worked out again
    ///    ([`Interpreter::walls_beside`], 0x434fac).
    ///
    /// Not modeled, being presentation: the redraw of the object or its
    /// outermost container (0x434101).
    pub(crate) fn turn_one(&self, world: &mut World, id: u16, steps: i32) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let step = datum(world, id, data::TURN_STEP).map_err(fail)?;
        if steps == 0 || step == 0 {
            return Ok(());
        }
        let old = datum(world, id, data::FACING).map_err(fail)?;
        let new = (i32::from(step)
            .wrapping_mul(steps)
            .wrapping_add(i32::from(old))
            & 7) as i16;
        set_datum(world, id, data::FACING, new).map_err(fail)?;
        if self.has_function(world, id, SEAT) {
            let at = tile(position(world, id).map_err(fail)?);
            self.seats_beside(world, forward(at, old).map_err(fail)?)?;
            // The first call can run a tree (0x4337d8), so the place and
            // facing are read again (0x434002 to 0x43400c).
            let at = tile(position(world, id).map_err(fail)?);
            let facing = datum(world, id, data::FACING).map_err(fail)?;
            self.seats_beside(world, forward(at, facing).map_err(fail)?)?;
        }
        self.walls_beside(world, id)
    }

    /// Works out each tile's offset from its group's lead tile again
    /// (0x4229c0): the difference of their places in the group, turned to
    /// the lead tile's facing.
    pub(crate) fn update_offsets(&self, world: &mut World, id: u16) -> Result<(), Trap> {
        let parts = self.parts(world, id)?;
        let lead = world.objects.get(&parts[0]).ok_or_else(missing)?;
        let base = lead.multipart.as_ref().ok_or_else(missing)?.group;
        let facing = datum(world, parts[0], data::FACING)?;
        for part in parts {
            let part = world
                .objects
                .get_mut(&part)
                .and_then(|o| o.multipart.as_mut())
                .ok_or_else(missing)?;
            let [x, y, z]: [i32; 3] = std::array::from_fn(|i| part.group[i].wrapping_sub(base[i]));
            let (x, y) = match facing & 7 {
                0 => (x, y),
                2 => (y.wrapping_neg(), x),
                4 => (x.wrapping_neg(), y.wrapping_neg()),
                6 => (y, x.wrapping_neg()),
                _ => (0, 0),
            };
            part.offset = [x, y, z];
        }
        Ok(())
    }
}

/// The walls on the four sides of a tile, turned `rotation` quarter turns
/// (0x4795c5, which reads the tile's wall cell, then 0x53bc11). Entry `j`
/// is the side whose edge bit is `1 << j` after the turn: the style of the
/// wall there, or None for no wall. `level` is 0 for the ground and 1 for
/// the floor above.
///
/// The cell's byte 0 says which of its sides have a segment: bits 1 and 2
/// are the tile's own (styles at bytes 2 and 4), 4 and 8 its east and
/// south neighbours' (the east tile's first style, the south tile's
/// second), which must mirror them in their own byte 0. A turn moves each
/// edge bit one place up, 8 becoming 1 (the table at 0x6f4670, filled by
/// 0x53ba5f), and the style with it. The tile must be inside the lot.
pub(crate) fn wall_sides(
    world: &World,
    [x, y]: [i8; 2],
    level: usize,
    rotation: u32,
) -> Result<[Option<u16>; 4], Trap> {
    let walls = world
        .arrays
        .get(&[2u16, 102][level])
        .filter(|a| a.stride == 14 && a.data.len() == (FULL * FULL * 14) as usize)
        .ok_or_else(|| Trap::invalid("the lot has no wall array".into()))?;
    let cell = |x: i32, y: i32| {
        let at = ((x * FULL + y) * 14) as usize;
        &walls.data[at..at + 14]
    };
    let style =
        |cell: &[u8], which: usize| u16::from_le_bytes([cell[2 + which * 2], cell[3 + which * 2]]);
    let (x, y) = (i32::from(x), i32::from(y));
    let own = cell(x, y);
    let east = Some(cell(x + 1, y)).filter(|c| c[0] & 1 != 0);
    let south = Some(cell(x, y + 1)).filter(|c| c[0] & 2 != 0);
    let styles = [
        Some(style(own, 0)),
        Some(style(own, 1)),
        east.map(|c| style(c, 0)),
        south.map(|c| style(c, 1)),
    ];
    let mut sides = [None; 4];
    for source in 0..4 {
        if own[0] & (1 << source) == 0 {
            continue;
        }
        let style = styles[source].ok_or_else(|| {
            Trap::unsupported("a wall segment its neighbouring tile does not mirror".into())
        })?;
        sides[(source + rotation as usize) % 4] = Some(style);
    }
    Ok(sides)
}

/// Whether a wall style is a fence's, which does not count as a wall
/// beside an object (styles 2, 12, 13 and 14; 0x43517c, 0x467dec).
pub(crate) fn is_fence(style: u16) -> bool {
    matches!(style, 2 | 12 | 13 | 14)
}

/// One step in each direction, in tiles: the first coordinate's
/// (0x6c2934) and the second's (0x6c2958). 0x4222bc steps the same way.
const STEPS: [(i8, i8); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

/// The step one tile in direction `facing`, masked with 7 (0x4222bc), as
/// tiles in each coordinate.
pub(crate) fn step(facing: i16) -> [i32; 2] {
    let (first, second) = STEPS[(facing & 7) as usize];
    [i32::from(first), i32::from(second)]
}

/// The tile one step from a tile in a direction: 0 is north, toward lower
/// second coordinates, and the directions go clockwise in eighths.
pub(super) fn forward(at: [i8; 3], facing: i16) -> Result<[i8; 3], Trap> {
    let (first, second) = usize::try_from(facing)
        .ok()
        .and_then(|facing| STEPS.get(facing))
        .ok_or_else(|| Trap::unsupported(format!("an object facing {facing}")))?;
    Ok([
        at[0].wrapping_add(*first),
        at[1].wrapping_add(*second),
        at[2],
    ])
}
