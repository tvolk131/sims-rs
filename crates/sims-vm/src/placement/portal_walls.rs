//! The wall a door or window stands against. A group made as a portal
//! (a tile of a group whose master has type 8, 0x440a91) gives that wall
//! its own style while it stands there and gives it back when it leaves:
//!
//! - its put (virtual function 0x58, 0x4630d9) puts the group first
//!   (0x422c2f) and then gives each tile's wall the tile's style
//!   (0x463159);
//! - its take-off (virtual function 0x50, 0x4634f2) gives the walls back
//!   plain style 1 first and only then takes the group off (0x422d86);
//!
//! - its place test (virtual function 0x54, 0x463314) is the group's
//!   (0x422abb) and then wants each tile's wall plain and the group at a
//!   tile's centre ([`Interpreter::portal_place_test`]).
//!
//! The style is the tile's own definition word 46 (+0x5c); a tile with
//! none (0x463564 in the take-off), or that stands against no wall
//! ([`wall_side`], 0x4358c3), is skipped. Only a tile inside the lot's inner tiles counts (1 to the
//! lot's size less 2 on both axes, as signed bytes). The wall cell is
//! read and written through the lot's wall service (0x4795c5, 0x4797e2),
//! the style set for the tile's side (0x46328d): a west or north side is
//! the tile's own wall, an east or south side its neighbour's.
//!
//! Each version also redraws the cutaway at the tile (0x5408a6 →
//! 0x540d1a, 0x540cfc), which is the house view's and not kept.

use super::find::wall_side;
use super::*;
use crate::Program;
use sims_content::Catalog;
use sims_sim::load::{ExpandedWall, WALLS};

/// Definition word 46 (+0x5c): the style a tile gives its wall.
const WALL_STYLE: usize = 0x5c / 2;

/// The style a wall has back when no door or window stands against it.
const PLAIN: u16 = 1;

/// A cell of a level's wall array.
const WALL_CELL: usize = 14;

impl Interpreter<'_> {
    /// Whether `id` is a tile of a group made as a portal (0x440a91).
    pub(crate) fn is_portal_group(&self, world: &World, id: u16) -> Result<bool, Trap> {
        Ok(world
            .objects
            .get(&id)
            .is_some_and(|object| object.multipart.is_some())
            && self.master_words(world, id, "the portal class test (0x440a91)")?[word::TYPE]
                == DOOR)
    }

    /// What a door's or window's place test (0x463314) asks once the
    /// group's own test (0x422abb) passed, for the tile `id` at `position`
    /// and `level` (a tile other than the lead asks the lead's test at
    /// the lead's place, 0x463326..0x46337b):
    ///
    /// 1. Each tile, from the lead along the list (0x4633b4, +0x18c), with
    ///    a definition word 46 (0x4633e9..0x4633f5) and a wall side
    ///    ([`wall_side`], 0x4633fd), on one of the lot's inner tiles
    ///    (0x46343e..0x463460), wants the wall at that side at plain style
    ///    1 (0x46346c, 0x463480: the side's lowest bit names the style),
    ///    else it refuses with code 0x16 (0x4634d0).
    /// 2. The place must be at a tile's centre, else code 3 (0x4634a9..
    ///    0x4634c1).
    ///
    /// Its walls get the plain style back when it is taken off (0x4634f2),
    /// so a portal tested where it stands refuses as the original's does.
    pub(crate) fn portal_place_test(
        &self,
        world: &World,
        id: u16,
        position: [i32; 2],
        level: i32,
    ) -> Result<Result<(), Refusal>, Trap> {
        for (tile, level, side) in self.portal_wall_sides(world, id, position, level)? {
            let Some(cell) = wall_cell(world, tile, level)? else {
                continue;
            };
            let slot = side.trailing_zeros() as usize;
            if cell.styles.get(slot).copied().flatten() != Some(PLAIN) {
                return Ok(Err(Refusal::SameWall));
            }
        }
        if position.iter().any(|&n| n & 0x0f != 8) {
            return Ok(Err(Refusal::Other));
        }
        Ok(Ok(()))
    }

    /// The tile, level and wall side of each tile of `id`'s group, from
    /// the lead along the list, that gives its wall a style (definition
    /// word 46, 0x4633e9..0x4633f5) and stands against one ([`wall_side`],
    /// 0x4633fd), with the tile `id` at `position` and `level`
    /// (0x46340d..0x463443: the lead's tile plus each tile's offset).
    fn portal_wall_sides(
        &self,
        world: &World,
        id: u16,
        position: [i32; 2],
        level: i32,
    ) -> Result<Vec<([i32; 2], i32, u16)>, Trap> {
        let offset = |part: u16| {
            world
                .objects
                .get(&part)
                .and_then(|o| o.multipart.as_ref())
                .map(|m| m.offset)
                .ok_or_else(missing)
        };
        let selected = offset(id)?;
        let lead = [
            (position[0] >> 4).wrapping_sub(selected[0]),
            (position[1] >> 4).wrapping_sub(selected[1]),
        ];
        let lead_level = level.wrapping_sub(selected[2]);
        let mut sides = Vec::new();
        for part in self.parts(world, id)? {
            if self.words(world, part)?[WALL_STYLE] == 0 {
                continue;
            }
            let side = wall_side(world, part)?;
            if side == 0 {
                continue;
            }
            let at = offset(part)?;
            sides.push((
                [lead[0].wrapping_add(at[0]), lead[1].wrapping_add(at[1])],
                lead_level.wrapping_add(at[2]),
                side,
            ));
        }
        Ok(sides)
    }

    /// 0x463159 (`put`) or 0x4634f2's first loop (not `put`): each tile of
    /// `id`'s group, from the lead along the list, gives the wall it stands
    /// against its own style, or style 1 back.
    pub(super) fn portal_walls(&self, world: &mut World, id: u16, put: bool) -> Result<(), Trap> {
        for part in self.parts(world, id)? {
            let style = self.words(world, part)?[WALL_STYLE];
            if style == 0 {
                continue;
            }
            let side = wall_side(world, part)?;
            if side == 0 {
                continue;
            }
            let [x, y, level] = world.objects.get(&part).ok_or_else(missing)?.position;
            let style = if put { style as u16 } else { PLAIN };
            set_wall_style(world, [x >> 4, y >> 4], level, side, style)?;
        }
        Ok(())
    }
}

/// The walls 0x4634f2's first loop gives style 1 back when the wall tool
/// sells the group led by `lead`, written into `cells`, a copy of level
/// `level`'s wall array: each tile of the group, from the lead along the
/// list, sets the side it stands against ([`wall_side`]) to plain style.
///
/// Only a group made as a portal runs the loop (0x440a91, the class's
/// take-off 0x4634f2 against a group's 0x422d86): a portal of one tile,
/// in no group, has an object's take-off (0x433125, vtable 0x666d34) and
/// gives no wall back. Only tiles on `level` count here; a
/// tile on another level writes that level's walls, which a plan of
/// `level` does not hold.
///
/// The take-off skips a tile whose definition word 46 is 0 (0x463564).
/// With `definitions` the plan reads that word and skips such a tile too;
/// without them it resets the tile's wall, and the commit keeps what the
/// live take-off left there instead ([`exact_portal_take_off`]).
pub(crate) fn plan_portal_take_off(
    world: &World,
    definitions: Definitions<'_>,
    cells: &mut [u8],
    level: u8,
    lead: u16,
) {
    if world
        .objects
        .get(&lead)
        .is_none_or(|object| object.multipart.is_none())
    {
        return;
    }
    let mut parts = vec![lead];
    let mut last = lead;
    while let Some(&next) = world.next_parts.get(&last) {
        if parts.contains(&next) {
            break;
        }
        parts.push(next);
        last = next;
    }
    let active = usize::try_from(world.size).unwrap_or(0);
    for part in parts {
        let Some(object) = world.objects.get(&part) else {
            continue;
        };
        let [x, y, at] = object.position;
        if at != i32::from(level) || definitions.wall_style(world, object.guid) == Some(0) {
            continue;
        }
        let side = wall_side(world, part).unwrap_or(0);
        let Some([x, y]) = inner_tile([x >> 4, y >> 4], i32::from(world.size)) else {
            continue;
        };
        if side == 0 {
            continue;
        }
        let mut cell = ExpandedWall::get(cells, active, x, y);
        for slot in 0..4 {
            if side & (1 << slot) != 0 {
                cell.styles[slot] = Some(PLAIN);
            }
        }
        let _ = cell.put(cells, active, x, y);
    }
}

/// What a wall plan knows of the objects' definitions: the catalog that
/// resolves an object's GUID, and the program holding each definition's
/// words. Either may be missing; a plan then knows less.
#[derive(Clone, Copy, Default)]
pub(crate) struct Definitions<'a> {
    pub(crate) catalog: Option<&'a Catalog>,
    pub(crate) program: Option<&'a Program>,
}

impl Definitions<'_> {
    /// Definition word 46 of the object with `guid` (the style a door's or
    /// window's tile gives its wall), or None when the plan cannot read it.
    fn wall_style(self, world: &World, guid: u32) -> Option<i16> {
        let definition = crate::interpreter::object_definition(self.catalog?, world, guid)?;
        let words = self
            .program?
            .definition(definition.resource, definition.chunk)?;
        Some(words[WALL_STYLE])
    }
}

/// The byte ranges of a wall cell holding the styles a portal's take-off
/// writes: its west and north sides (an east or south side is the
/// neighbour's west or north, 0x46328d).
const SIDE_STYLES: [std::ops::Range<usize>; 2] = [2..4, 4..6];

/// Makes a wall plan's changes keep what the live take-offs of the
/// portals it sold left on its level's walls, where the plan's own
/// take-off ([`plan_portal_take_off`]) could not know it: a tile whose
/// definition word 46 is 0 keeps its wall's style (0x463564).
///
/// `planned` is the walls as they stood before the sales with the plan's
/// take-offs written in; `live` the walls after the live sales. A side
/// style the two disagree on, and that the plan's change left as its own
/// take-off wrote it, becomes the live one. A demolished side keeps its
/// cell's style bytes as the take-off left them (the drag writes no style
/// for a side without a segment), so it is corrected the same way. A side
/// the drag builds is never corrected: a take-off writes no style there
/// either, so `planned` and `live` agree on it.
pub(crate) fn exact_portal_take_off(
    planned: &[u8],
    live: &[u8],
    changes: &mut [(usize, [u8; WALL_CELL], [u8; WALL_CELL])],
) {
    for (idx, _, after) in changes {
        let off = *idx * WALL_CELL;
        for range in SIDE_STYLES {
            let at = off + range.start..off + range.end;
            let (Some(planned), Some(live)) = (planned.get(at.clone()), live.get(at)) else {
                continue;
            };
            if planned != live && after[range.clone()] == *planned {
                after[range].copy_from_slice(live);
            }
        }
    }
}

/// `tile` as indices if it is one of the lot's inner tiles, each
/// coordinate as a signed byte from 1 to the lot's size less 2 (0x4631eb
/// to 0x463205, 0x4635aa to 0x4635c4).
fn inner_tile(tile: [i32; 2], size: i32) -> Option<[usize; 2]> {
    let inner = |c: i32| {
        let c = i32::from(c as i8);
        (c >= 1 && c < size - 1).then_some(c as usize)
    };
    Some([inner(tile[0])?, inner(tile[1])?])
}

fn wall_array(level: i32) -> Option<u16> {
    match level {
        1 => Some(WALLS[0]),
        2 => Some(WALLS[1]),
        _ => None,
    }
}

/// The wall cell at an inner tile, as the wall service hands it out
/// (0x4795c5), or None off the inner tiles.
fn wall_cell(world: &World, tile: [i32; 2], level: i32) -> Result<Option<ExpandedWall>, Trap> {
    let Some([x, y]) = inner_tile(tile, i32::from(world.size)) else {
        return Ok(None);
    };
    let cells = wall_cells(world, level)?;
    Ok(Some(ExpandedWall::get(
        cells,
        usize::try_from(world.size).unwrap_or(0),
        x,
        y,
    )))
}

fn wall_cells(world: &World, level: i32) -> Result<&[u8], Trap> {
    let array = wall_array(level)
        .and_then(|id| world.arrays.get(&id))
        .filter(|a| a.stride == WALL_CELL)
        .ok_or_else(|| {
            Trap::unsupported(format!(
                "a door or window's wall at level {level}, which has no wall array"
            ))
        })?;
    Ok(&array.data)
}

/// Sets the style of `side` of the wall cell at an inner tile and writes
/// the cell back (0x4795c5, 0x46328d, 0x4797e2). Nothing off the inner
/// tiles.
pub(crate) fn set_wall_style(
    world: &mut World,
    tile: [i32; 2],
    level: i32,
    side: u16,
    style: u16,
) -> Result<(), Trap> {
    let Some(mut cell) = wall_cell(world, tile, level)? else {
        return Ok(());
    };
    let Some([x, y]) = inner_tile(tile, i32::from(world.size)) else {
        return Ok(());
    };
    for slot in 0..4 {
        if side & (1 << slot) != 0 {
            cell.styles[slot] = Some(style);
        }
    }
    let active = usize::try_from(world.size).unwrap_or(0);
    let array = wall_array(level)
        .and_then(|id| world.arrays.get_mut(&id))
        .ok_or_else(missing)?;
    cell.put(&mut array.data, active, x, y).ok_or_else(|| {
        Trap::invalid(format!(
            "the wall cell at {x}, {y} lacks a neighbour's style it has a wall for"
        ))
    })
}
