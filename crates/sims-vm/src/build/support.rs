//! Whether a tile, wall edge or the objects on it allow building there.

use super::*;

pub(super) fn is_flat_tile(world: &World, x: usize, y: usize) -> bool {
    let Some(heights) = world.arrays.get(&HEIGHTS_ARRAY) else {
        return true;
    };
    if heights.stride != 4 {
        return true;
    }
    let at = cell_index(x, y) * 4;
    let Some(c) = heights.data.get(at..at + 4) else {
        return false;
    };
    c[0] == c[1] && c[1] == c[2] && c[2] == c[3]
}

pub(super) fn is_pool_or_water_tile(world: &World, x: usize, y: usize) -> bool {
    let idx = cell_index(x, y);
    for array_id in [POOL_ARRAY, WATER_ARRAY] {
        if let Some(arr) = world.arrays.get(&array_id)
            && arr.stride == 1
            && arr.data.get(idx).copied().is_some_and(|v| v < 16)
        {
            return true;
        }
    }
    false
}

fn is_road_tile(world: &World, x: usize, y: usize) -> bool {
    let Some(floors) = world.arrays.get(&FLOORS[0]) else {
        return false;
    };
    if floors.stride != 2 {
        return false;
    }
    // Native road/sidewalk floor IDs (9, 10, 11, 12, 13 on level 1) are off-limits
    // for residential building (`0x4887a4`).
    let f = read_floor(&floors.data, x, y);
    matches!(f, 9..=13)
}

/// Whether tile `(x, y)` on `level` (`1` or `2`) is inside the buildable area
/// (`1 <= x <= active - 2`, `1 <= y <= active - 2`, the callers' bounds),
/// unlocked (`0x4887a4`: `!(Arry 8 & 0x20)`), and off-road on level 1 (a
/// port rule: `0x4887a4` reads the lock bit only), with the placement
/// bypass off.
pub fn is_buildable_tile(world: &World, x: usize, y: usize, level: u8) -> bool {
    buildable_tile(world, x, y, level, false)
}

/// Whether a Build tool finds tile `(x, y)` locked: the lock bit
/// (`Arry 8 & 0x20`) that `0x4887a4` tests (`0x4887ca..0x4887e5`), which
/// the placement bypass (`move_objects`, `0x6e4ad4`) passes at once
/// (`0x4887bc..0x4887c8`). The Pool and Water validators inline the same
/// test behind the same flag (`0x48fbaf`, `0x48ffa3`, `0x49823f`,
/// `0x498444`).
pub(super) fn locked_for_build(world: &World, x: usize, y: usize, bypass: bool) -> bool {
    !bypass && is_locked_tile(world, x, y)
}

/// [`is_buildable_tile`] with the placement bypass `bypass`, which skips
/// only the lock ([`locked_for_build`]).
pub(super) fn buildable_tile(world: &World, x: usize, y: usize, level: u8, bypass: bool) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    if active < 4 || x < 1 || y < 1 || x + 1 >= active || y + 1 >= active {
        return false;
    }
    if locked_for_build(world, x, y, bypass) {
        return false;
    }
    if level == 1 && is_road_tile(world, x, y) {
        return false;
    }
    true
}

/// What the Wall tool's press does at the corner it snapped to
/// ([`wall_press_at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallPress {
    /// The drag starts (`0x48b146`): the tool's cursor goes to the corner
    /// and a drag that builds plays the drag tool's press (`0x48b1a4`).
    Drag,
    /// Message `0x20` and the tool's limited `UI_error` (`0x48b209` →
    /// `0x4863ba`, `0x492a72`), and no drag: an upper-floor wall with no
    /// floor below it to stand on.
    Unsupported,
    /// The press ends there with no message, no sound and no drag
    /// (`0x48b1d3..0x48b207` → `0x48b22d`).
    Ignored,
}

/// The four tiles around a wall corner: (0, 0), (0, -1), (-1, -1) and
/// (-1, 0) from the corner's tile in the view (`0x6e486c` entries 8, 0, 4
/// and 2, which `0x48b05e..0x48b073` lists), so the same four in the lot
/// at any rotation.
const AROUND_CORNER: [[i32; 2]; 4] = [[0, 0], [0, -1], [-1, -1], [-1, 0]];

/// What the Wall tool's press does at wall corner `corner` on `level`,
/// once it has snapped there (`0x48b717`, [`crate::snap_wall_corner`]),
/// with the view at `rotation` (0 to 3, the scene's `+0x84`).
/// `move_objects` is the placement bypass (`0x6e4ad4`), and `demolish`
/// whether the press's mode (`0x48b65b`, kept at `+0x6c`) is 1: Control
/// held without Shift. With Shift held the mode is 2, a room box, whether
/// or not Control is held, so a Shift+Control press is not a demolition
/// here (it is [`crate::WallDragMode::RoomBoxDemolish`], whose
/// `is_demolish` is true).
///
/// This is the part of `cNewWallTool`'s press after the snap
/// (`0x48b01c..0x48b146`, `0x48b1d3..0x48b22d`). The part before it, the
/// press tile's inner-edge and lock test (`0x48af8b..0x48afc4`, message
/// 1), is the caller's.
///
/// 1. The corner's own tile must be *open*: inside the lot's inner edge
///    and buildable (`0x496cd6` with direction 0: the scene's bounds
///    `+0x70..+0x7c`, each narrowed by one, then `0x4887a4`). The own
///    tile is the corner's tile in the view, turned back to the lot: the
///    corner's own lot tile at rotation 0, and the tile above, above-left
///    or left of it at rotations 1, 2 and 3. A tile inside the inner
///    edge is one in `1..=size - 2` both ways at any rotation, and
///    `0x4887a4` is the lot's lock (`Arry 8` bit `0x20`,
///    [`is_buildable_tile`] without the road test), which the bypass
///    skips (`0x4887bc`).
/// 2. If it is not, a wall that builds above the ground floor (`level >
///    1`, not `demolish`) whose own tile has no floor below
///    (`0x489260`'s bit 0 on `level`: `Arry 108` on level 2) is
///    [`WallPress::Unsupported`]. Any other press is
///    [`WallPress::Ignored`].
/// 3. A wall that builds above the ground floor then looks at the four
///    tiles around the corner (`0x48b055..0x48b140`). A tile is supported
///    when it is open (as in step 1) and has a floor below. If none of the
///    four is, the press is [`WallPress::Unsupported`]
///    (`0x48b128..0x48b12c`).
/// 4. Otherwise it is [`WallPress::Drag`]. A demolition, or any press on
///    the ground floor, asks only step 1.
///
/// 1.91 skips all of this, and starts the drag, when the tool has no
/// cursor object (`+0x5c` null, `0x48b027`), which happens only if
/// `"Wall Cursor"` could not be made when the tool was armed. A refusal
/// in step 1 also sets the cursor's `+0xe064` to 1 if it was 0
/// (`0x496f5c..0x496f6b`), which the port does not keep.
///
/// "Has a floor below" is the same test the wall drag asks of an upper
/// floor tile: the lot's rebuilt `Arry 108` bit 0, or, without that
/// array, an indoor room under the tile.
pub fn wall_press_at(
    world: &World,
    corner: [i32; 2],
    level: u8,
    rotation: u8,
    demolish: bool,
    move_objects: bool,
) -> WallPress {
    let [cx, cy] = corner;
    let own = match rotation & 3 {
        0 => [cx, cy],
        1 => [cx, cy - 1],
        2 => [cx - 1, cy - 1],
        _ => [cx - 1, cy],
    };
    let active = i32::from(world.size);
    let tile = |[x, y]: [i32; 2]| -> Option<[usize; 2]> {
        Some([usize::try_from(x).ok()?, usize::try_from(y).ok()?])
            .filter(|[x, y]| *x < FULL_SIZE && *y < FULL_SIZE)
    };
    let open = |at: [i32; 2]| {
        let inside = at.iter().all(|&n| n >= 1 && n <= active - 2);
        inside && tile(at).is_some_and(|[x, y]| !locked_for_build(world, x, y, move_objects))
    };
    let floor_below = |at: [i32; 2]| tile(at).is_some_and(|[x, y]| has_upper_support(world, x, y));
    let builds_upstairs = level > 1 && !demolish;
    if !open(own) {
        return if builds_upstairs && !floor_below(own) {
            WallPress::Unsupported
        } else {
            WallPress::Ignored
        };
    }
    if builds_upstairs
        && !AROUND_CORNER.iter().any(|&[dx, dy]| {
            let at = [cx + dx, cy + dy];
            open(at) && floor_below(at)
        })
    {
        return WallPress::Unsupported;
    }
    WallPress::Drag
}

/// Whether a level-2 tile `(x, y)` is buildable according to the lot's rebuilt
/// tile flags (array `108` bit `0x01`, computed by `World::rebuild_rooms` in
/// `sims-sim/src/rooms.rs:667`).
fn has_upper_support(world: &World, x: usize, y: usize) -> bool {
    let idx = cell_index(x, y);
    if let Some(flags) = world.arrays.get(&FLAGS_ARRAY[1])
        && flags.stride == 1
        && let Some(&bits) = flags.data.get(idx)
    {
        return (bits & FLAG_BUILDABLE) != 0;
    }
    let ground_room = world.rooms.map[0].get(idx).copied().unwrap_or(-1);
    ground_room >= 0
        && world
            .rooms
            .rooms
            .get(&ground_room)
            .is_some_and(|r| !r.outdoors)
}

/// Native `cNewFloorTool::CanLayFloor` tile check (`0x48913d..0x48921b`):
/// editable bounds, unlocked (`!(Arry 8 & 0x20)`), not a pool (`!is_pool_tile`,
/// `0x4891c3` -> `0x478f76`), flat 4-corner elevation (`0x4891d0..0x4891f8`),
/// and `FLAG_BUILDABLE` on the current level (`Arry 8 & 1` on level 1,
/// `Arry 108 & 1` on level 2, `0x489214..0x48921b`). The lock passes under
/// the placement bypass `bypass` (`0x48918d` gates `0x4891a1..0x4891ad`).
pub(super) fn tile_supports_build(
    world: &World,
    x: usize,
    y: usize,
    level: u8,
    bypass: bool,
) -> bool {
    if !buildable_tile(world, x, y, level, bypass) || !is_flat_tile(world, x, y) {
        return false;
    }
    if level == 1 {
        if is_pool_tile(world, x, y) {
            return false;
        }
        let idx = cell_index(x, y);
        if let Some(flags) = world.arrays.get(&FLAGS_ARRAY[0])
            && flags.stride == 1
            && let Some(&bits) = flags.data.get(idx)
        {
            return (bits & FLAG_BUILDABLE) != 0;
        }
        true
    } else {
        has_upper_support(world, x, y)
    }
}

/// Whether a new owned wall segment `seg` (`WEST`, `NORTH`, `DESCENDING`, or
/// `ASCENDING`) of `style_id` is supported on `level` (`0x494efc..0x4954d7`,
/// `0x4957ad..0x4957e6`):
///
/// - Tile `(x, y)` must be buildable (`1 <= x, y <= active - 2`, unlocked
///   `!(Arry 8 & 0x20)`, and off-road on level 1).
/// - On level 1, fences (`styles 2, 12, 13, 14`) bypass terrain flatness and
///   `FLAG_BUILDABLE` (`0x49533d..0x495355`, `0x4953dc..0x4953fe`), while
///   standard walls require `(x, y)` (and, for cardinal walls, the adjacent
///   tile across the wall) to be flat at the same elevation (`0x494efc`).
/// - Diagonal walls require dry land on level 1 and `has_upper_support(x, y)`
///   on level 2 (`0x495414..0x49543a`).
/// - Cardinal walls (`WEST` / `NORTH`) cannot sit between two pool/water tiles
///   (`0x4957ad..0x4957e6`), require at least one dry buildable side on level 1
///   (for non-fences), and on level 2 accept `has_upper_support` on either
///   `(x, y)` or the adjacent tile across the wall (`0x49543f..0x4954b9`).
///
/// Every lock here passes under the placement bypass `bypass` (`0x496e0e`,
/// `0x496e3a` and `0x495386` call `0x4887a4`).
pub(super) fn tile_supports_wall_segment(
    world: &World,
    seg: WallSegment,
    level: u8,
    style_id: u16,
    bypass: bool,
) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    let x = usize::from(seg.tile[0]);
    let y = usize::from(seg.tile[1]);
    if !buildable_tile(world, x, y, level, bypass) {
        return false;
    }
    let neighbor = match seg.bit {
        WALL_WEST => x.checked_sub(1).map(|nx| (nx, y)),
        WALL_NORTH => y.checked_sub(1).map(|ny| (x, ny)),
        WALL_DESCENDING | WALL_ASCENDING => None,
        _ => return false,
    };
    let is_diag = seg.bit == WALL_DESCENDING || seg.bit == WALL_ASCENDING;
    let is_fence = WallStyle::is_fence_style(style_id);

    // Native `0x496dcb..0x496e41`: cardinal wall segments require the adjacent
    // tile across the wall to be inside editable lot bounds (`1..active - 1`)
    // and unlocked (`!(Arry 8 & 0x20)`).
    if let Some((nx, ny)) = neighbor
        && (nx < 1
            || ny < 1
            || nx + 1 >= active
            || ny + 1 >= active
            || locked_for_build(world, nx, ny, bypass))
    {
        return false;
    }

    // Native `0x49533d..0x495364` -> `0x494efc`: non-fence standard walls on
    // EITHER level 1 or level 2 require `(x, y)` to be flat (all 4 corners
    // equal) and, for cardinal walls, the adjacent tile to be flat at the exact
    // same elevation.
    if !is_fence {
        let Some(elev) = tile_flat_elevation(world, x, y) else {
            return false;
        };
        if let Some((nx, ny)) = neighbor
            && tile_flat_elevation(world, nx, ny) != Some(elev)
        {
            return false;
        }
    }

    if level == 1 {
        if is_diag {
            // Native `0x495592` calls `IsPoolTile` (`0x478f76`).
            return !is_pool_tile(world, x, y);
        }
        let Some((nx, ny)) = neighbor else {
            return false;
        };
        // Native `0x4957b7` + `0x4957ca` call `IsPoolTile` (`0x478f76`):
        // cardinal walls refuse two adjacent pool tiles while permitting a
        // dry-land / pool boundary edge (`0x4954af`).
        let here_pool = is_pool_tile(world, x, y);
        let adj_pool = is_pool_tile(world, nx, ny);
        if here_pool && adj_pool {
            return false;
        }
        if is_fence {
            return true;
        }
        !here_pool || (buildable_tile(world, nx, ny, 1, bypass) && !adj_pool)
    } else if is_diag {
        has_upper_support(world, x, y)
    } else {
        let Some((nx, ny)) = neighbor else {
            return false;
        };
        has_upper_support(world, x, y)
            || (buildable_tile(world, nx, ny, 2, bypass) && has_upper_support(world, nx, ny))
    }
}

/// Walks every non-cursor object on tile `(x, y, level)` using the native
/// `cTileObjectIterator` grid-and-slot traversal (`Cursor::on_tile`,
/// `0x43f331` + `0x43f379`), which starts at the tile head in `Arry 3`/`103`
/// and follows occupied slots and back-links.
pub(super) fn tile_objects(world: &World, x: usize, y: usize, level: u8) -> Vec<u16> {
    let (Ok(tx), Ok(ty), Ok(lvl)) = (i8::try_from(x), i8::try_from(y), i8::try_from(level)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur = crate::placement::Cursor::on_tile(world, [tx, ty, lvl]);
    while let Some(id) = cur.current() {
        if let Some(obj) = world.objects.get(&id)
            && obj.guid != WALL_CURSOR_GUID
            && obj.guid != crate::buy::TILE_CURSOR_GUID
        {
            out.push(id);
        }
        if cur.advance(world).is_err() {
            break;
        }
    }
    out
}

/// Resolves an object's OBJD `object_type` (`+0x12`), falling back to runtime
/// object tags when no [`Catalog`] is provided.
pub(super) fn object_definition_type(
    world: &World,
    catalog: Option<&Catalog>,
    obj: &sims_sim::Object,
) -> Option<u16> {
    if let Some(cat) = catalog
        && let Some(def) = crate::interpreter::object_definition(cat, world, obj.guid)
    {
        return Some(def.kind);
    }
    if obj.guid == WALL_CURSOR_GUID || obj.guid == crate::buy::TILE_CURSOR_GUID {
        Some(9)
    } else if obj.person.is_some() {
        Some(2)
    } else if obj.portal.is_some() {
        Some(8)
    } else {
        None
    }
}

/// Returns the multipart group lead ID for `id`, or `id` for single-tile objects.
fn multipart_lead_id(obj: &sims_sim::Object, id: u16) -> u16 {
    obj.multipart
        .as_ref()
        .and_then(|m| u16::try_from(m.parent).ok())
        .filter(|&p| p != 0)
        .unwrap_or(id)
}

/// Collects every object ID belonging to `id`'s multipart group (or `[id]` for
/// single-tile objects).
fn multipart_group_ids(world: &World, id: u16) -> Vec<u16> {
    let Some(obj) = world.objects.get(&id) else {
        return Vec::new();
    };
    let Some(mp) = obj.multipart.as_ref() else {
        return vec![id];
    };
    let lead = multipart_lead_id(obj, id);
    if mp.parent == 0
        && !world.objects.values().any(|o| {
            o.multipart
                .as_ref()
                .is_some_and(|m| i32::from(m.parent) == i32::from(lead))
        })
    {
        return vec![id];
    }
    world
        .objects
        .iter()
        .filter_map(|(&oid, other)| (multipart_lead_id(other, oid) == lead).then_some(oid))
        .collect()
}

/// Native `0x496ee0..0x496eff`: whether `id` or any tile in its multipart group
/// is currently in use (`data[62] > 0`).
fn object_group_in_use(world: &World, id: u16) -> bool {
    multipart_group_ids(world, id).into_iter().any(|oid| {
        world
            .objects
            .get(&oid)
            .is_some_and(|o| o.data.get(62).copied().unwrap_or(0) > 0)
    })
}

/// Native `0x49511f..0x49512d` -> `0x423122` -> `0x435440`: whether a portal
/// (`type == 8`) or any tile in its multipart group fails `CanDelete` (in use
/// `data[62] > 0`, missing deletable buy flag `data[43] & 0x08 == 0` at
/// `0x435457`, or carrying occupied surface children). Under the placement
/// bypass `bypass` every part passes at once (`0x435440`, `0x43544c`).
fn portal_group_cannot_delete(world: &World, id: u16, bypass: bool) -> bool {
    if bypass {
        return false;
    }
    multipart_group_ids(world, id).into_iter().any(|oid| {
        let Some(obj) = world.objects.get(&oid) else {
            return true;
        };
        if obj.data.get(62).copied().unwrap_or(0) > 0 {
            return true;
        }
        if (obj.data.get(43).copied().unwrap_or(0) as u16 & 0x08) == 0 {
            return true;
        }
        obj.slots.iter().skip(1).any(|s| {
            u16::try_from(s.object)
                .ok()
                .is_some_and(|cid| cid != 0 && world.objects.contains_key(&cid))
        })
    })
}

/// Native `cNewFloorTool::CanLayFloor` object placement-flag check (`0x48921d`..
/// `0x48924c`): every object visited by `cTileObjectIterator` on `(x, y, level)`
/// must allow floor placement (`data[42] & 0x0001 != 0`).
pub(super) fn tile_objects_allow_floor_lay(world: &World, x: usize, y: usize, level: u8) -> bool {
    for id in tile_objects(world, x, y, level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        let placement = obj.data.get(42).copied().unwrap_or(0) as u16;
        if (placement & 0x0001) == 0 {
            return false;
        }
    }
    true
}

/// Native `cNewFloorTool::CanRemoveFloor` object placement-flag check
/// (`0x4892e4`..`0x489326`): every object visited by `cTileObjectIterator` on
/// `(x, y, level)` must allow bare-ground/floor removal (`data[42] & 0x0002`),
/// and on level 2 (`level > 1`) must also allow second-floor removal
/// (`data[42] & 0x0200`).
pub(super) fn tile_objects_allow_floor_remove(
    world: &World,
    x: usize,
    y: usize,
    level: u8,
) -> bool {
    for id in tile_objects(world, x, y, level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        let placement = obj.data.get(42).copied().unwrap_or(0) as u16;
        if (placement & 0x0002) == 0 {
            return false;
        }
        if level > 1 && (placement & 0x0200) == 0 {
            return false;
        }
    }
    true
}

/// Whether `obj` requires a cardinal wall on `edge_bit` (`WALL_WEST`,
/// `WALL_NORTH`, `WALL_EAST`, or `WALL_SOUTH`) via rotated `data[13]` low
/// nibble (`0x01` N, `0x02` E, `0x04` S, `0x08` W — native `0x495141..0x495194`,
/// `0x4952ab..0x4952f8`).
fn object_requires_cardinal_edge(obj: &sims_sim::Object, edge_bit: u8) -> bool {
    let side_index = match edge_bit {
        WALL_WEST => 0usize,
        WALL_NORTH => 1,
        WALL_EAST => 2,
        WALL_SOUTH => 3,
        _ => return false,
    };
    let rules = obj.data.get(13).copied().unwrap_or(0) as u16;
    if (rules & 0x000f) == 0 {
        return false;
    }
    let facing = obj.data.get(1).copied().unwrap_or(0);
    let rotation = (((-i32::from(facing)) & 7) >> 1) as usize;
    let local_side = (side_index + rotation) & 3;
    let need = match local_side {
        0 => 0x0008u16, // local WEST
        1 => 0x0001,    // local NORTH
        2 => 0x0002,    // local EAST
        3 => 0x0004,    // local SOUTH
        _ => 0,
    };
    (rules & need) != 0
}

/// The wall styles under which the wall tool looks for a door or window to
/// sell before it builds over or demolishes a segment (`0x496023..0x496040`,
/// `0x4960af..0x4960cc`). A portal's put gives its wall its own style
/// (`Interpreter::portal_walls`, `0x463159`), and stock doors and windows
/// give 3, 0xf or 0x16.
pub(crate) const PORTAL_WALL_STYLES: [u16; 6] = [3, 5, 6, 0xf, 0x17, 0x16];

/// An edge or diagonal bit turned `turn` quarter turns by the turn table
/// `0x6f4670` (filled by `0x53ba5f`): an edge bit moves one place up per
/// turn, 8 becoming 1, and an odd turn swaps the diagonals.
fn turned(bit: u8, turn: u32) -> u8 {
    match bit {
        WALL_DESCENDING | WALL_ASCENDING if turn % 2 == 1 => bit ^ 0x30,
        WALL_DESCENDING | WALL_ASCENDING => bit,
        _ => ((bit << turn) | (bit >> (4 - turn))) & 0x0f,
    }
}

/// The tile and side the wall tool reads a segment from in view rotation
/// `view_rotation`. The tool works in the camera's frame: it unturns the
/// segment's tile (`0x496fcc`, `0x434f58((-r) & 3)`) and asks for the
/// camera's west or north side, turning the object's rules by its facing
/// less the rotation (`0x497022`). A world west or north segment is owned
/// by the tile east or south of it when the camera's west or north side is
/// that tile's east or south side: the camera's west and north sides are
/// world west and north in rotation 0, south and west in 1, east and south
/// in 2, and north and east in 3. Turning world sides by the facing alone
/// then matches the native turn. `None` when the owner is off the grid.
pub(super) fn camera_face(tile: [u8; 2], bit: u8, view_rotation: u8) -> Option<([u8; 2], u8)> {
    match bit {
        WALL_WEST if matches!(view_rotation & 3, 0 | 1) => Some((tile, WALL_WEST)),
        WALL_WEST => Some(([tile[0].checked_sub(1)?, tile[1]], WALL_EAST)),
        WALL_NORTH if matches!(view_rotation & 3, 0 | 3) => Some((tile, WALL_NORTH)),
        WALL_NORTH => Some(([tile[0], tile[1].checked_sub(1)?], WALL_SOUTH)),
        _ => Some((tile, bit)),
    }
}

/// The other side of the wall on `tile`'s side `bit`: the neighbour's
/// opposite side, or None off the grid.
fn other_face(tile: [u8; 2], bit: u8) -> Option<([u8; 2], u8)> {
    let [x, y] = tile;
    match bit {
        WALL_WEST => Some(([x.checked_sub(1)?, y], WALL_EAST)),
        WALL_NORTH => Some(([x, y.checked_sub(1)?], WALL_SOUTH)),
        WALL_EAST => Some(([x.checked_add(1)?, y], WALL_WEST)),
        WALL_SOUTH => Some(([x, y.checked_add(1)?], WALL_NORTH)),
        _ => None,
    }
}

/// The door or window the wall tool sells off a segment (`0x496f84`): the
/// first object on the segment's tile (the tile [`camera_face`] names), in the tile's object order
/// (`0x43f331`, `0x43f379`), whose own type is 8 (`0x496ff1..0x496fff`) and
/// whose wall rules (data word 13) stand it against the segment's side,
/// turned into its own frame by its facing (`0x497007..0x49705a`). Returns
/// its group's lead, which the sale prices (`0x43219a`) and takes off
/// (vtable `+0x50`). The routine returns right after its first match
/// (`0x4970ee` → `0x49710c`), so a segment sells at most one.
pub(super) fn wall_tool_portal(
    world: &World,
    catalog: Option<&Catalog>,
    tile: [u8; 2],
    bit: u8,
    level: u8,
    view_rotation: u8,
) -> Option<u16> {
    let (tile, bit) = camera_face(tile, bit, view_rotation)?;
    for id in tile_objects(world, usize::from(tile[0]), usize::from(tile[1]), level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        if object_definition_type(world, catalog, obj) != Some(8) {
            continue;
        }
        let facing = i32::from(obj.data.get(1).copied().unwrap_or(0));
        let turn = (((-facing) & 7) >> 1) as u32;
        let rules = obj.data.get(13).copied().unwrap_or(0) as u8;
        let need = match turned(bit, turn) {
            WALL_WEST => 8,
            WALL_SOUTH => 4,
            WALL_NORTH => 1,
            WALL_EAST => 2,
            _ => 0,
        };
        if rules & need != 0 {
            return Some(multipart_lead_id(obj, id));
        }
    }
    None
}

/// Native `cNewWallTool` diagonal wall object check (`0x495543`..`0x495578`):
/// any object visited by `cTileObjectIterator` whose `object_type != 9`
/// (`0x495551`) blocks building a diagonal wall across that tile.
pub(super) fn tile_has_blocking_object(
    world: &World,
    catalog: Option<&Catalog>,
    tile: [u8; 2],
    level: u8,
) -> bool {
    tile_objects(world, usize::from(tile[0]), usize::from(tile[1]), level)
        .into_iter()
        .any(|id| {
            world
                .objects
                .get(&id)
                .is_some_and(|obj| object_definition_type(world, catalog, obj) != Some(9))
        })
}

/// Evaluates whether a non-person object on `(tx, ty, level)` forbids a
/// cardinal wall on its `edge_bit` (`WALL_WEST`, `WALL_NORTH`, `WALL_EAST`, or
/// `WALL_SOUTH`) via `data[13]` forbid bits (`0x100`, `0x200`, `0x400`, `0x800`)
/// rotated into object-local space (`0x4955bb`..`0x4957a7`).
fn tile_forbids_cardinal_wall(world: &World, tx: i32, ty: i32, level: u8, edge_bit: u8) -> bool {
    let (Ok(ux), Ok(uy)) = (usize::try_from(tx), usize::try_from(ty)) else {
        return false;
    };
    let side_index = match edge_bit {
        WALL_WEST => 0usize,
        WALL_NORTH => 1,
        WALL_EAST => 2,
        WALL_SOUTH => 3,
        _ => return false,
    };
    for id in tile_objects(world, ux, uy, level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        if obj.person.is_some() {
            continue;
        }
        let rules = obj.data.get(13).copied().unwrap_or(0) as u16;
        if (rules & 0x0f00) == 0 {
            continue;
        }
        let facing = obj.data.get(1).copied().unwrap_or(0);
        let rotation = (((-i32::from(facing)) & 7) >> 1) as usize;
        let local_side = (side_index + rotation) & 3;
        let forbid = match local_side {
            0 => 0x0800u16, // local WEST
            1 => 0x0100,    // local NORTH
            2 => 0x0200,    // local EAST
            3 => 0x0400,    // local SOUTH
            _ => 0,
        };
        if (rules & forbid) != 0 {
            return true;
        }
    }
    false
}

/// Native `0x496ea8..0x496f4b`: refuses building a cardinal wall adjacent to
/// any object visited by `cTileObjectIterator` with `data[34] == 0` that is a
/// person (`type == 2`, `0x496eb7`), in use (`data[62] > 0`, `0x496ebe`), or
/// belongs to a multipart group with an in-use sibling (`0x496ee0..0x496eff`).
fn tile_has_person_or_in_use_object(world: &World, tx: i32, ty: i32, level: u8) -> bool {
    let (Ok(ux), Ok(uy)) = (usize::try_from(tx), usize::try_from(ty)) else {
        return false;
    };
    for id in tile_objects(world, ux, uy, level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        if obj.data.get(34).copied().unwrap_or(0) != 0 {
            continue;
        }
        if obj.person.is_some() || object_group_in_use(world, id) {
            return true;
        }
    }
    false
}

/// The wall tool's occupied check (`0x496cd6`, `0x496ea8..0x496f4b`): a
/// person or an in-use object or group on either side of the segment. The
/// tile across a cardinal segment is its neighbour (`0x53bf2b`); a
/// diagonal (`WALL_DESCENDING`, `WALL_ASCENDING`) has none, `0x53bf2b`
/// leaving the tile as it is, so only its own tile is asked
/// (`0x496f0b..0x496f20`). Which tile owns a cardinal segment in the
/// camera's frame does not matter: both are asked. The build branch runs
/// it on every segment, new or existing, before it asks whether the
/// segment exists (`0x49532a` → `0x495330`), so it also refuses a drag
/// over an existing wall.
pub(super) fn wall_occupied(world: &World, seg: WallSegment, level: u8) -> bool {
    let tx = i32::from(seg.tile[0]);
    let ty = i32::from(seg.tile[1]);
    tile_has_person_or_in_use_object(world, tx, ty, level)
        || match seg.bit {
            WALL_WEST => tx > 0 && tile_has_person_or_in_use_object(world, tx - 1, ty, level),
            WALL_NORTH => ty > 0 && tile_has_person_or_in_use_object(world, tx, ty - 1, level),
            _ => false,
        }
}

/// The occupied check's tile test (`0x496cd6`, `0x496e0e`, `0x496e3a`):
/// the segment's tile and the tile across it ([`wall_occupied`]) must both
/// be buildable (`0x4887a4`, which passes the lock under the placement
/// bypass `bypass`), else the check refuses with code 1 (`0x496f4d`).
pub(super) fn wall_tiles_buildable(
    world: &World,
    seg: WallSegment,
    level: u8,
    bypass: bool,
) -> bool {
    let [x, y] = seg.tile.map(usize::from);
    let across = match seg.bit {
        WALL_WEST => x.checked_sub(1).map(|x| [x, y]),
        WALL_NORTH => y.checked_sub(1).map(|y| [x, y]),
        _ => Some([x, y]),
    };
    buildable_tile(world, x, y, level, bypass)
        && across.is_some_and(|[x, y]| buildable_tile(world, x, y, level, bypass))
}

/// Checks both sides of a cardinal wall segment (`WALL_WEST` or `WALL_NORTH`)
/// for persons, in-use objects/multipart groups (`0x496ea8..0x496eff`), or
/// objects forbidding that edge (`0x4955b0`..`0x4957a7`).
pub(super) fn cardinal_wall_blocked_by_objects(world: &World, seg: WallSegment, level: u8) -> bool {
    let tx = i32::from(seg.tile[0]);
    let ty = i32::from(seg.tile[1]);
    wall_occupied(world, seg, level)
        || match seg.bit {
            WALL_WEST => {
                tile_forbids_cardinal_wall(world, tx, ty, level, WALL_WEST)
                    || (tx > 0 && tile_forbids_cardinal_wall(world, tx - 1, ty, level, WALL_EAST))
            }
            WALL_NORTH => {
                tile_forbids_cardinal_wall(world, tx, ty, level, WALL_NORTH)
                    || (ty > 0 && tile_forbids_cardinal_wall(world, tx, ty - 1, level, WALL_SOUTH))
            }
            _ => false,
        }
}

/// Native `cNewWallTool` cardinal wall demolition object checks
/// (`0x4950ee..0x495322`):
/// - On `(x, y, level)`: every portal (`type == 8`) must pass `CanDelete` on
///   all multipart siblings (`0x49511f..0x49512d` -> `0x423122` -> `0x435440`,
///   error `0x23`); ordinary non-person, non-portal objects refuse if rotated
///   `data[13] & 0x0f` requires the demolished edge (`0x49512f..0x4951e0`,
///   error `0x0b`).
/// - On cardinal neighbor `(nx, ny, level)`: ordinary non-person, non-portal
///   objects refuse if rotated `data[13] & 0x0f` requires the opposite edge
///   (`0x495292..0x49531c`, error `0x0b`).
///
/// Under the placement bypass `bypass` the portals pass (`0x43544c`); the
/// edge checks still run.
pub(super) fn cardinal_wall_demolish_blocked_by_objects(
    world: &World,
    catalog: Option<&Catalog>,
    seg: WallSegment,
    level: u8,
    view_rotation: u8,
    bypass: bool,
) -> bool {
    // The tool reads the segment from the tile that owns it in the camera's
    // frame (`0x4950d9`, `0x434f58`) and its neighbour across the wall
    // (`0x49525b`), as the sale does ([`camera_face`]).
    let Some((owner, owner_bit)) = camera_face(seg.tile, seg.bit, view_rotation) else {
        return false;
    };
    for id in tile_objects(world, usize::from(owner[0]), usize::from(owner[1]), level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        let kind = object_definition_type(world, catalog, obj);
        if kind == Some(8) {
            if portal_group_cannot_delete(world, id, bypass) {
                return true;
            }
            continue;
        }
        if kind == Some(2) || obj.person.is_some() {
            continue;
        }
        if object_requires_cardinal_edge(obj, owner_bit) {
            return true;
        }
    }

    if let Some((other, other_bit)) = other_face(owner, owner_bit) {
        for id in tile_objects(world, usize::from(other[0]), usize::from(other[1]), level) {
            let Some(obj) = world.objects.get(&id) else {
                continue;
            };
            let kind = object_definition_type(world, catalog, obj);
            if kind == Some(8) || kind == Some(2) || obj.person.is_some() {
                continue;
            }
            if object_requires_cardinal_edge(obj, other_bit) {
                return true;
            }
        }
    }

    false
}
