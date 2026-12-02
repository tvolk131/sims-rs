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
/// (`0x4887a4`: `1 <= x <= active - 2`, `1 <= y <= active - 2`, unlocked
/// `!(Arry 8 & 0x20)`, and off-road on level 1).
pub fn is_buildable_tile(world: &World, x: usize, y: usize, level: u8) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    if active < 4 || x < 1 || y < 1 || x + 1 >= active || y + 1 >= active {
        return false;
    }
    if is_locked_tile(world, x, y) {
        return false;
    }
    if level == 1 && is_road_tile(world, x, y) {
        return false;
    }
    true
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
/// `Arry 108 & 1` on level 2, `0x489214..0x48921b`).
pub(super) fn tile_supports_build(world: &World, x: usize, y: usize, level: u8) -> bool {
    if !is_buildable_tile(world, x, y, level) || !is_flat_tile(world, x, y) {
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
pub(super) fn tile_supports_wall_segment(
    world: &World,
    seg: WallSegment,
    level: u8,
    style_id: u16,
) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    let x = usize::from(seg.tile[0]);
    let y = usize::from(seg.tile[1]);
    if !is_buildable_tile(world, x, y, level) {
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
            || is_locked_tile(world, nx, ny))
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
        !here_pool || (is_buildable_tile(world, nx, ny, 1) && !adj_pool)
    } else if is_diag {
        has_upper_support(world, x, y)
    } else {
        let Some((nx, ny)) = neighbor else {
            return false;
        };
        has_upper_support(world, x, y)
            || (is_buildable_tile(world, nx, ny, 2) && has_upper_support(world, nx, ny))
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
/// `0x435457`, or carrying occupied surface children).
fn portal_group_cannot_delete(world: &World, id: u16) -> bool {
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

/// Evaluates ONLY the wall-requirement bits of an object's `data[13]` rules
/// (`0x476f5a`: `0x40` diagonal required, `0x20` corner required, `0x0f`
/// directional non-fence wall required) against `walls_buf`. Forbid-only bits
/// (`0x10`, `0x100..=0x800`) never cause an object to require a wall.
fn object_missing_required_wall(obj: &sims_sim::Object, walls_buf: &[u8], active: usize) -> bool {
    let rules = obj.data.get(13).copied().unwrap_or(0) as u16;
    if (rules & 0x6f) == 0 {
        return false;
    }
    let Ok(tx) = usize::try_from(obj.position[0] >> 4) else {
        return false;
    };
    let Ok(ty) = usize::try_from(obj.position[1] >> 4) else {
        return false;
    };
    if tx >= active || ty >= active {
        return false;
    }
    let cell = ExpandedWall::get(walls_buf, active, tx, ty);
    if (rules & 0x40) != 0 && (cell.segments & (WALL_DESCENDING | WALL_ASCENDING)) == 0 {
        return true;
    }
    let unrotated: [Option<u16>; 4] = [
        ((cell.segments & WALL_WEST) != 0).then(|| cell.styles[0].unwrap_or(1)),
        ((cell.segments & WALL_NORTH) != 0).then(|| cell.styles[1].unwrap_or(1)),
        ((cell.segments & WALL_EAST) != 0).then(|| cell.styles[2].unwrap_or(1)),
        ((cell.segments & WALL_SOUTH) != 0).then(|| cell.styles[3].unwrap_or(1)),
    ];
    let facing = obj.data.get(1).copied().unwrap_or(0);
    let rotation = (((-i32::from(facing)) & 7) >> 1) as usize;
    let mut sides = [None; 4];
    for (i, style) in unrotated.into_iter().enumerate() {
        sides[(i + rotation) & 3] = style;
    }
    let has = |side: usize| sides[side].is_some();
    let corner =
        (has(0) && has(1)) || (has(0) && has(3)) || (has(1) && has(2)) || (has(3) && has(2));
    if (rules & 0x20) != 0 && !corner {
        return true;
    }
    // Native `0x47707a..0x4770db`: edge bits 2, 1, 4, 8 need non-fence walls
    // when rules bits 1, 8, 2, 4 are set respectively.
    for (side, need) in [(1, 1u16), (0, 8), (2, 2), (3, 4)] {
        if (rules & need) != 0
            && !sides[side].is_some_and(|style| !WallStyle::is_fence_style(style))
        {
            return true;
        }
    }
    false
}

/// Collects portal objects (`object_type == 8`) standing on tile `(tx, ty)` at
/// `level` that depended on a wall segment removed between `before_walls` and
/// `after_walls` (ordinary non-portal objects that require a cardinal edge
/// instead refuse demolition per `0x49512f..0x49531c`).
pub(super) fn detached_wall_objects_on_tile(
    world: &World,
    catalog: Option<&Catalog>,
    before_walls: &[u8],
    after_walls: &[u8],
    active: usize,
    tile: [u8; 2],
    level: u8,
) -> Vec<u16> {
    let mut leads = BTreeSet::new();
    for id in tile_objects(world, usize::from(tile[0]), usize::from(tile[1]), level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        if object_definition_type(world, catalog, obj) != Some(8) {
            continue;
        }
        if !object_missing_required_wall(obj, before_walls, active)
            && object_missing_required_wall(obj, after_walls, active)
        {
            leads.insert(multipart_lead_id(obj, id));
        }
    }
    leads.into_iter().collect()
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

/// Checks both sides of a cardinal wall segment (`WALL_WEST` or `WALL_NORTH`)
/// for persons, in-use objects/multipart groups (`0x496ea8..0x496eff`), or
/// objects forbidding that edge (`0x4955b0`..`0x4957a7`).
pub(super) fn cardinal_wall_blocked_by_objects(world: &World, seg: WallSegment, level: u8) -> bool {
    let tx = i32::from(seg.tile[0]);
    let ty = i32::from(seg.tile[1]);
    if tile_has_person_or_in_use_object(world, tx, ty, level) {
        return true;
    }
    match seg.bit {
        WALL_WEST => {
            tile_forbids_cardinal_wall(world, tx, ty, level, WALL_WEST)
                || (tx > 0
                    && (tile_has_person_or_in_use_object(world, tx - 1, ty, level)
                        || tile_forbids_cardinal_wall(world, tx - 1, ty, level, WALL_EAST)))
        }
        WALL_NORTH => {
            tile_forbids_cardinal_wall(world, tx, ty, level, WALL_NORTH)
                || (ty > 0
                    && (tile_has_person_or_in_use_object(world, tx, ty - 1, level)
                        || tile_forbids_cardinal_wall(world, tx, ty - 1, level, WALL_SOUTH)))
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
pub(super) fn cardinal_wall_demolish_blocked_by_objects(
    world: &World,
    catalog: Option<&Catalog>,
    seg: WallSegment,
    level: u8,
) -> bool {
    let (nx, ny, opp_bit) = match seg.bit {
        WALL_WEST => (
            usize::from(seg.tile[0]).checked_sub(1),
            Some(usize::from(seg.tile[1])),
            WALL_EAST,
        ),
        WALL_NORTH => (
            Some(usize::from(seg.tile[0])),
            usize::from(seg.tile[1]).checked_sub(1),
            WALL_SOUTH,
        ),
        _ => return false,
    };
    let ux = usize::from(seg.tile[0]);
    let uy = usize::from(seg.tile[1]);

    for id in tile_objects(world, ux, uy, level) {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        let kind = object_definition_type(world, catalog, obj);
        if kind == Some(8) {
            if portal_group_cannot_delete(world, id) {
                return true;
            }
            continue;
        }
        if kind == Some(2) || obj.person.is_some() {
            continue;
        }
        if object_requires_cardinal_edge(obj, seg.bit) {
            return true;
        }
    }

    if let (Some(nx), Some(ny)) = (nx, ny) {
        for id in tile_objects(world, nx, ny, level) {
            let Some(obj) = world.objects.get(&id) else {
                continue;
            };
            let kind = object_definition_type(world, catalog, obj);
            if kind == Some(8) || kind == Some(2) || obj.person.is_some() {
                continue;
            }
            if object_requires_cardinal_edge(obj, opp_bit) {
                return true;
            }
        }
    }

    false
}
