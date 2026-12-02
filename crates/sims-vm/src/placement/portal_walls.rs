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
//! Its place test (virtual function 0x54, 0x463314), which wants a plain
//! wall there and a place at a tile's centre, is not ported: Buy Mode
//! tests a group's tiles through its own path ([`Interpreter::fits`] is
//! not asked of a held group).
//!
//! The style is the tile's own definition word 46 (+0x5c); a tile with
//! none, or that stands against no wall ([`wall_side`], 0x4358c3), is
//! skipped. Only a tile inside the lot's inner tiles counts (1 to the
//! lot's size less 2 on both axes, as signed bytes). The wall cell is
//! read and written through the lot's wall service (0x4795c5, 0x4797e2),
//! the style set for the tile's side (0x46328d): a west or north side is
//! the tile's own wall, an east or south side its neighbour's.
//!
//! Each version also redraws the cutaway at the tile (0x5408a6 →
//! 0x540d1a, 0x540cfc), which is the house view's and not kept.

use super::find::wall_side;
use super::*;
use sims_sim::load::{ExpandedWall, WALLS};

/// Definition word 46 (+0x5c): the style a tile gives its wall.
const WALL_STYLE: usize = 0x5c / 2;

/// The style a wall has back when no door or window stands against it.
const PLAIN: u16 = 1;

/// A cell of a level's wall array.
const WALL_CELL: usize = 14;

impl Interpreter<'_> {
    /// Whether `id` is a tile of a group made as a portal (0x440a91).
    pub(super) fn is_portal_group(&self, world: &World, id: u16) -> Result<bool, Trap> {
        Ok(world
            .objects
            .get(&id)
            .is_some_and(|object| object.multipart.is_some())
            && self.master_words(world, id, "the portal class test (0x440a91)")?[word::TYPE]
                == DOOR)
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
/// A plan cannot read definitions, so a tile whose definition word 46 is
/// 0, which the take-off skips, is reset too; and only tiles on `level`
/// count.
pub(crate) fn plan_portal_take_off(world: &World, cells: &mut [u8], level: u8, lead: u16) {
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
        if at != i32::from(level) {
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
