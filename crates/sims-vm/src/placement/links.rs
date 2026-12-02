//! Object grids, slots and link words: capturing, unlinking and relinking objects.

use super::*;

pub(super) fn missing() -> Trap {
    Trap::native(10, "missing object")
}

/// The object an ID names, if it is registered.
pub(super) fn registered(world: &World, id: i16) -> Option<u16> {
    u16::try_from(id)
        .ok()
        .filter(|id| *id > 0 && world.objects.contains_key(id))
}

pub(super) fn datum(world: &World, id: u16, index: usize) -> Result<i16, Trap> {
    world
        .objects
        .get(&id)
        .and_then(|o| o.data.get(index))
        .copied()
        .ok_or_else(missing)
}

pub(super) fn set_datum(world: &mut World, id: u16, index: usize, value: i16) -> Result<(), Trap> {
    *world
        .objects
        .get_mut(&id)
        .and_then(|o| o.data.get_mut(index))
        .ok_or_else(missing)? = value;
    Ok(())
}

pub(super) fn position(world: &World, id: u16) -> Result<[i32; 3], Trap> {
    world
        .objects
        .get(&id)
        .map(|o| o.position)
        .ok_or_else(missing)
}

/// A position's tile and level, as the original narrows them to bytes.
pub(super) fn tile(position: [i32; 3]) -> [i8; 3] {
    World::tile(position)
}

/// Whether a position is on a tile inside the border of the lot's arrays
/// (64 tiles). The original's place capture (0x4325b5) sets its flag from
/// 0x422632 with the lot (0x6e552c), which tests against the lot's size
/// (+0x10), as [`off_lot`] does; [`capture`] still uses the arrays' 64
/// tiles here, which differs only for a position between the lot's
/// border and the arrays' (none in the Goth day). Not yet changed.
pub(crate) fn on_lot(position: [i32; 2]) -> bool {
    let inside = |n: i32| {
        let n = i32::from((n >> 4) as i8);
        n > 0 && n < FULL - 1
    };
    inside(position[0]) && inside(position[1])
}

/// The star pools of a world saved before they were kept (`Saved`
/// format 10 and older): where the port then took them from. A star
/// marker held by an object is in use; one off the lot and held by none
/// is available, the first in the registration order last, as that one
/// was handed out next.
pub(crate) fn adopted_star_pools(world: &World) -> sims_sim::IndicatorQueues {
    let mut pools = sims_sim::IndicatorQueues::default();
    for &id in world.order.iter().rev() {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        if obj.guid != STAR_MARKER {
            continue;
        }
        if obj.data.get(data::CONTAINER).copied().unwrap_or(0) != 0 {
            pools.stars_in_use.push(id);
        } else if !on_lot([obj.position[0], obj.position[1]]) {
            pools.available_stars.push(id);
        }
    }
    pools
}

/// Whether a point is off the lot's inner tiles (0x422632): either
/// coordinate's tile, as a signed byte, below 1 or not below the lot's
/// size less 1.
pub(crate) fn off_lot(world: &World, point: [i32; 2]) -> bool {
    let size = i32::from(world.size);
    let ok = |c: i32| {
        let n = i32::from((c >> 4) as i8);
        n >= 1 && n < size - 1
    };
    !ok(point[0]) || !ok(point[1])
}

/// Whether a tile is inside the lot's own border: each coordinate at
/// least 1 and below the lot's size less 1 (the lot's +0x10, as the
/// passes over the seats and walls beside an object and the door mark
/// test it: 0x43363f to 0x433668, 0x4336c8 to 0x4336eb, 0x435000 to
/// 0x435028, 0x4330da to 0x433100).
pub(super) fn tile_inside_lot(world: &World, tile: [i8; 3]) -> bool {
    find::inside(world, tile[0], tile[1])
}

/// The grid array and the byte offset of a tile's cell.
fn grid_cell(position: [i32; 2], level: i32) -> Option<(u16, usize)> {
    let column = i32::from((position[0] >> 4) as i8);
    let row = i32::from((position[1] >> 4) as i8);
    let level = usize::try_from(level - 1).ok().filter(|&l| l < 2)?;
    ((0..FULL).contains(&column) && (0..FULL).contains(&row))
        .then(|| (GRIDS[level], ((column * FULL + row) * 2) as usize))
}

pub(super) fn read_head(world: &World, position: [i32; 2], level: i32) -> Option<u16> {
    let (array, cell) = grid_cell(position, level)?;
    let bytes = world.arrays.get(&array)?.data.get(cell..cell + 2)?;
    registered(world, i16::from_le_bytes([bytes[0], bytes[1]]))
}

fn write_head(world: &mut World, position: [i32; 2], level: i32, id: u16) -> Result<(), Trap> {
    let Some((array, cell)) = grid_cell(position, level) else {
        return Ok(());
    };
    let bytes = world
        .arrays
        .get_mut(&array)
        .and_then(|a| a.data.get_mut(cell..cell + 2))
        .ok_or_else(|| Trap::invalid(format!("the lot has no object grid (array {array})")))?;
    bytes.copy_from_slice(&id.to_le_bytes());
    Ok(())
}

/// The first object on a tile.
pub(crate) fn head(world: &World, tile: [i8; 3]) -> Option<u16> {
    read_head(
        world,
        [i32::from(tile[0]) * 16, i32::from(tile[1]) * 16],
        i32::from(tile[2]),
    )
}

/// The object a slot names. Slot 0 is the next object on the tile.
pub(super) fn slot(world: &World, parent: u16, slot: i32) -> Result<Option<u16>, Trap> {
    let object = world.objects.get(&parent).ok_or_else(missing)?;
    let entry = usize::try_from(slot)
        .ok()
        .and_then(|i| object.slots.get(i))
        .ok_or_else(|| Trap::invalid(format!("object {parent} has no slot {slot}")))?;
    Ok(registered(world, entry.object))
}

fn write_slot(world: &mut World, parent: u16, slot: i32, id: u16) -> Result<(), Trap> {
    let object = world.objects.get_mut(&parent).ok_or_else(missing)?;
    let entry = usize::try_from(slot)
        .ok()
        .and_then(|i| object.slots.get_mut(i))
        .ok_or_else(|| Trap::invalid(format!("object {parent} has no slot {slot}")))?;
    entry.object = id as i16;
    Ok(())
}

/// Where an object is by its link words, slot numbers as stored (0x432844).
pub(super) fn capture_raw(world: &World, id: u16) -> Result<Place, Trap> {
    let p = position(world, id)?;
    Ok(Place {
        on_lot: on_lot([p[0], p[1]]),
        position: [p[0], p[1]],
        container: registered(world, datum(world, id, data::BEFORE)?),
        slot: i32::from(datum(world, id, data::SLOT)?),
        level: p[2],
    })
}

/// Where an object is, as [`Interpreter::put`] takes it (0x4325b5). An
/// object that follows another on its tile is where the first of them is:
/// in that one's container, or on the tile.
pub(crate) fn capture(world: &mut World, id: u16) -> Result<Place, Trap> {
    let p = position(world, id)?;
    let on_lot = on_lot([p[0], p[1]]);
    let mut root = id;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(root) {
            return Err(Trap::invalid(format!(
                "the objects before object {id} on its tile form a loop"
            )));
        }
        if datum(world, root, data::SLOT)? != 0 {
            break;
        }
        let Some(before) = registered(world, datum(world, root, data::BEFORE)?) else {
            break;
        };
        root = before;
    }
    let physical = datum(world, root, data::SLOT)?;
    let container = registered(world, datum(world, root, data::BEFORE)?);
    if physical == 0 {
        // A slot 0 with nothing before it is put right.
        set_datum(world, root, data::SLOT, -1)?;
    }
    Ok(Place {
        on_lot,
        position: if on_lot { [p[0], p[1]] } else { [-16, -16] },
        container,
        slot: if physical == -1 {
            -1
        } else {
            i32::from(physical) - 1
        },
        level: p[2],
    })
}

/// The container [`capture`] finds for an object (0x4325b5), read
/// without its one write: an object linked as a tile's first with nothing
/// before it keeps its slot word.
pub(crate) fn container(world: &World, id: u16) -> Result<Option<u16>, Trap> {
    let mut root = id;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(root) {
            return Err(Trap::invalid(format!(
                "the objects before object {id} on its tile form a loop"
            )));
        }
        if datum(world, root, data::SLOT)? != 0 {
            break;
        }
        let Some(before) = registered(world, datum(world, root, data::BEFORE)?) else {
            break;
        };
        root = before;
    }
    Ok(registered(world, datum(world, root, data::BEFORE)?))
}

/// Takes an object out of the slot or grid cell that names it.
fn unlink(world: &mut World, id: u16) -> Result<(), Trap> {
    let old = capture_raw(world, id)?;
    if let Some(parent) = old.container {
        write_slot(world, parent, old.slot, 0)?;
    } else if old.on_lot {
        write_head(world, old.position, old.level, 0)?;
    }
    set_datum(world, id, data::SLOT, -1)?;
    set_datum(world, id, data::BEFORE, 0)
}

/// The reset's raw take-off (0x431be1: `0x432844`, then `0x4328d5`): the
/// object leaves the slot or grid cell that names it and stays where it
/// is, with no callback. Returns the place as stored, for
/// [`relink_after_reset`].
pub(crate) fn unlink_for_reset(world: &mut World, id: u16) -> Result<Place, Trap> {
    let saved = capture_raw(world, id)?;
    unlink(world, id)?;
    Ok(saved)
}

/// The reset's raw put-back (0x431be1: `0x43272a`, then `0x4325b5`): the
/// object goes back into the slot or grid cell it left, with no callback,
/// and its container words are read again from its links.
pub(crate) fn relink_after_reset(world: &mut World, id: u16, saved: Place) -> Result<(), Trap> {
    attach(world, id, saved)?;
    let place = capture(world, id)?;
    set_datum(
        world,
        id,
        data::CONTAINER,
        place.container.map_or(0, |parent| parent as i16),
    )?;
    set_datum(world, id, data::CONTAINER_SLOT, place.slot as i16)
}

/// Writes an object into a slot or a grid cell. `place.slot` is a slot
/// number as stored.
fn attach(world: &mut World, id: u16, place: Place) -> Result<(), Trap> {
    if !place.on_lot {
        unlink(world, id)?;
    }
    if let Some(parent) = place.container {
        write_slot(world, parent, place.slot, id)?;
        set_datum(world, id, data::SLOT, place.slot as i16)?;
        set_datum(world, id, data::BEFORE, parent as i16)?;
    } else {
        if !place.on_lot {
            return Ok(());
        }
        write_head(world, place.position, place.level, id)?;
        set_datum(world, id, data::SLOT, -1)?;
        set_datum(world, id, data::BEFORE, 0)?;
    }
    world.objects.get_mut(&id).ok_or_else(missing)?.position[2] = place.level;
    Ok(())
}

/// Moves an object's links to a place, or off the lot (0x4329c1). Taken
/// off, the object that followed it takes its place. Put on, it goes in
/// front of whatever was there. Positions and data words 2 and 3 are the
/// caller's.
pub(super) fn relink(world: &mut World, id: u16, place: Place) -> Result<(), Trap> {
    if !place.on_lot {
        let old = capture_raw(world, id)?;
        unlink(world, id)?;
        if let Some(next) = slot(world, id, 0)? {
            unlink(world, next)?;
            attach(world, next, old)?;
        }
        return Ok(());
    }
    let raw = Place {
        slot: if place.slot == -1 { -1 } else { place.slot + 1 },
        ..place
    };
    let existing = match raw.container {
        Some(parent) => slot(world, parent, raw.slot)?,
        None => read_head(world, raw.position, raw.level),
    };
    if existing == Some(id) {
        return Ok(());
    }
    if let Some(existing) = existing {
        unlink(world, existing)?;
    }
    attach(world, id, raw)?;
    if let Some(existing) = existing {
        let level = position(world, id)?[2];
        attach(
            world,
            existing,
            Place {
                on_lot: true,
                position: raw.position,
                container: Some(id),
                slot: 0,
                level,
            },
        )?;
    }
    Ok(())
}

/// Object grid array IDs for ground (level 1) and upper (level 2) floors.
pub(crate) const LEVEL_GRIDS: [u16; 2] = [3, 103];

/// Unlinks `id` from its tile (ground or upper floor) or container — promoting
/// any next object in `slot 0` to take its place — and moves it off-lot without
/// invoking object callbacks.
///
/// Unlike [`relink`], verifies that each incoming link (container slot or grid
/// head) still names `id` before modifying it so a partial failure in
/// [`Interpreter::take_off_one`] (where `relink` already promoted `slot 0`
/// before `move_tree` faulted) can never overwrite a surviving object's grid
/// cell or parent slot.
pub(crate) fn unlink_off_lot(world: &mut World, id: u16) -> Result<(), Trap> {
    let old = capture_raw(world, id)?;
    let next = slot(world, id, 0).ok().flatten().filter(|&n| n != id);
    let linked_here = if let Some(parent) = old.container {
        slot(world, parent, old.slot).ok().flatten() == Some(id)
    } else if old.on_lot {
        read_head(world, old.position, old.level) == Some(id)
    } else {
        false
    };
    if linked_here {
        if let Some(parent) = old.container {
            write_slot(world, parent, old.slot, 0)?;
        } else if old.on_lot {
            write_head(world, old.position, old.level, 0)?;
        }
        set_datum(world, id, data::SLOT, -1)?;
        set_datum(world, id, data::BEFORE, 0)?;
        if let Some(next) = next {
            let _ = write_slot(world, id, 0, 0);
            if let Some(parent) = old.container {
                write_slot(world, parent, old.slot, next)?;
                set_datum(world, next, data::SLOT, old.slot as i16)?;
                set_datum(world, next, data::BEFORE, parent as i16)?;
            } else {
                write_head(world, old.position, old.level, next)?;
                set_datum(world, next, data::SLOT, -1)?;
                set_datum(world, next, data::BEFORE, 0)?;
            }
            if let Some(next_obj) = world.objects.get_mut(&next) {
                next_obj.position[2] = old.level;
            }
        }
    } else {
        // `id` is not at `old` (e.g. `take_off_one` already promoted `slot 0`
        // before `move_tree` faulted). Never touch whatever occupies `old`;
        // only clear `id`'s own link words and splice any lingering grid cell
        // or slot elsewhere that still names `id`.
        set_datum(world, id, data::SLOT, -1)?;
        set_datum(world, id, data::BEFORE, 0)?;
        let replacement = next.unwrap_or(0);
        let mut promoted = false;
        let needle = id.to_le_bytes();
        for array_id in LEVEL_GRIDS {
            if let Some(array) = world.arrays.get_mut(&array_id) {
                for cell in array.data.as_chunks_mut::<2>().0 {
                    if *cell == needle {
                        *cell = if !promoted {
                            promoted = true;
                            replacement.to_le_bytes()
                        } else {
                            [0, 0]
                        };
                    }
                }
            }
        }
        if promoted && let Some(next) = next {
            let _ = write_slot(world, id, 0, 0);
            let _ = set_datum(world, next, data::SLOT, -1);
            let _ = set_datum(world, next, data::BEFORE, 0);
        } else if let Some(next) = next {
            // Look for any surviving object whose slot still names `id`.
            let id_i16 = id as i16;
            let holder = world.objects.iter().find_map(|(&oid, obj)| {
                if oid == id {
                    return None;
                }
                obj.slots
                    .iter()
                    .enumerate()
                    .find_map(|(idx, s)| (s.object == id_i16).then_some((oid, idx)))
            });
            if let Some((parent, idx)) = holder {
                let _ = write_slot(world, id, 0, 0);
                let _ = write_slot(world, parent, idx as i32, next);
                let _ = set_datum(world, next, data::SLOT, idx as i16);
                let _ = set_datum(world, next, data::BEFORE, parent as i16);
            }
        }
    }
    if let Some(obj) = world.objects.get_mut(&id) {
        obj.position = [-16, -16, 1];
    }
    set_datum(world, id, data::CONTAINER, 0)?;
    set_datum(world, id, data::CONTAINER_SLOT, -1)?;
    Ok(())
}
