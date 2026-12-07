//! Planning pool digs and demolition, and roof pattern and pitch.

use super::*;

pub(super) fn tile_flat_elevation(world: &World, x: usize, y: usize) -> Option<u8> {
    let heights = world.arrays.get(&HEIGHTS_ARRAY)?;
    if heights.stride != 4 {
        return None;
    }
    let off = cell_index(x, y) * 4;
    let c = heights.data.get(off..off + 4)?;
    (c[0] == c[1] && c[1] == c[2] && c[2] == c[3]).then_some(c[0])
}

/// What the Pool and Water validators read beyond the lot.
#[derive(Clone, Copy, Default)]
pub(super) struct LandChecks<'a> {
    /// The placement bypass (`move_objects`, `0x6e4ad4`), under which each
    /// validator's lock passes ([`land_tile_open`]).
    pub(super) bypass: bool,
    /// The catalog and program an object's catalog master comes from
    /// (`0x45728d`), when the caller has them: Pool removal refuses only a
    /// pool fixture ([`tile_has_pool_fixture`]), which needs them.
    pub(super) definitions: Option<(&'a Catalog, &'a Program)>,
}

/// The tile gate every Pool and Water validator runs first on each tile of
/// the rectangle, before it looks at what the tile holds (Pool dig
/// `0x48fb7d..0x48fbd6`, Pool remove `0x48ff72..0x48ffc9`, Water paint
/// `0x498412..0x49846b`, Water remove `0x49820e..0x498265`; message 1):
/// `1..=size - 2` both ways, and the lock bit (`Arry 8 & 0x20`) unless the
/// placement bypass is on. There is no road test.
pub(super) fn land_tile_open(world: &World, x: usize, y: usize, bypass: bool) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    active >= 4
        && x >= 1
        && y >= 1
        && x + 1 < active
        && y + 1 < active
        && !locked_for_build(world, x, y, bypass)
}

/// Whether a pool fixture stands on ground tile `(x, y)`: an object the
/// tile's grid walk reaches (`0x4900a6` → `0x43f331`, `0x4900d1` →
/// `0x43f379`) whose catalog master (`0x4900bc` → `0x45728d`) has build
/// type 7 (OBJD word 69, `+0x8a`; `0x4900c4..0x4900cc`): the ladders,
/// diving boards and slides, which Pool removal refuses with message
/// `0x2d` ("Must first delete ladder or diving board"). An object whose
/// group has no master, which 1.91 would read through a null pointer,
/// refuses too.
fn tile_has_pool_fixture(
    world: &World,
    x: usize,
    y: usize,
    (catalog, program): (&Catalog, &Program),
) -> bool {
    tile_objects(world, x, y, 1).into_iter().any(|id| {
        let Some(object) = world.objects.get(&id) else {
            return true;
        };
        crate::interpreter::object_definition(catalog, world, object.guid)
            .and_then(|definition| {
                program
                    .master_definition(definition.resource, definition.chunk)
                    .ok()
                    .flatten()
            })
            .is_none_or(|master| master[crate::buy::BUILD_MODE_TYPE] == 7)
    })
}

pub(super) fn tile_supports_pool_dig(
    world: &World,
    x: usize,
    y: usize,
    checks: LandChecks<'_>,
) -> bool {
    pool_ground_open(world, x, y, checks) && !tile_has_non_cursor_object(world, x, y, Some(1))
}

/// What the Undo of a Pool removal asks of a tile it makes pool again.
/// Removal leaves the objects that are not pool fixtures on the pool
/// ([`pool_removal_refuses`]), so its Undo puts the pool back under them;
/// 1.91's Undo (`0x48f2a7`) copies the saved array back (`0x48f2eb`)
/// with no validator at all. The port keeps the dig's ground checks
/// ([`pool_ground_open`]) and refuses a person standing on the tile (it
/// would put a Sim in the water) or a pool fixture placed there since.
/// History passes `checks` with the lock lifted
/// ([`Interpreter::history_land_checks`]).
pub(super) fn pool_restore_open(world: &World, x: usize, y: usize, checks: LandChecks<'_>) -> bool {
    pool_ground_open(world, x, y, checks)
        && !pool_removal_refuses(world, x, y, false, checks)
        && !tile_objects(world, x, y, 1)
            .into_iter()
            .any(|id| world.objects.get(&id).is_some_and(|o| o.person.is_some()))
}

/// [`tile_supports_pool_dig`] without its object test.
pub(super) fn pool_ground_open(world: &World, x: usize, y: usize, checks: LandChecks<'_>) -> bool {
    land_tile_open(world, x, y, checks.bypass)
        && is_flat_tile(world, x, y)
        && !is_water_tile(world, x, y)
        && !tile_has_any_wall(world, x, y, 0)
        && !tile_has_any_wall(world, x, y, 1)
        && !tile_has_any_floor(world, x, y, 0)
        && !tile_has_any_floor(world, x, y, 1)
}

/// Native `cPoolTool::CanDemolish` (`0x49000b..0x490085`): walks the
/// registered person vector (`world.people`, `[world + 0x14] + 0x84`) and
/// refuses demolishing any tile of a pool room while any registered person has
/// `data[29] == room_id` (error `0x2c`).
fn pool_room_has_swimmer(world: &World, x: usize, y: usize) -> bool {
    let idx = cell_index(x, y);
    let room_id = world.rooms.map[0].get(idx).copied().unwrap_or(-1);
    if room_id < 0
        || !world
            .rooms
            .rooms
            .get(&room_id)
            .is_some_and(|room| room.pool)
    {
        return false;
    }
    world.people.iter().any(|pid| {
        world
            .objects
            .get(pid)
            .is_some_and(|obj| obj.data.get(29).copied().unwrap_or(-1) == room_id)
    })
}

/// Whether Pool removal (`0x48fe8b`) refuses tile `(x, y)` of its
/// rectangle, which refuses the whole drag. 1.91 asks every tile, dry ones
/// included (`0x48ff40..0x490110`):
///
/// 1. [`land_tile_open`] (`0x48ff72..0x48ffc9`, message 1).
/// 2. On a pool tile (`Arry 9 < 0x10`, `0x490000`), no registered person
///    in the tile's pool room ([`pool_room_has_swimmer`], message `0x2c`).
/// 3. No pool fixture on the tile ([`tile_has_pool_fixture`], message
///    `0x2d`). Any other object may stay: removal neither refuses nor moves
///    it. Without the definitions the port cannot tell a fixture, so it
///    keeps its older rule there: any object on a pool tile refuses.
pub(super) fn pool_removal_refuses(
    world: &World,
    x: usize,
    y: usize,
    is_pool: bool,
    checks: LandChecks<'_>,
) -> bool {
    if !land_tile_open(world, x, y, checks.bypass) {
        return true;
    }
    if is_pool && pool_room_has_swimmer(world, x, y) {
        return true;
    }
    match checks.definitions {
        Some(definitions) => tile_has_pool_fixture(world, x, y, definitions),
        None => is_pool && tile_has_non_cursor_object(world, x, y, Some(1)),
    }
}

pub(super) fn tile_supports_pool_demolish(
    world: &World,
    x: usize,
    y: usize,
    checks: LandChecks<'_>,
) -> bool {
    !pool_removal_refuses(world, x, y, true, checks)
}

/// Plans swimming pool drag digging or Ctrl demolition (`Arry 9`, flat-ground
/// & no-wall/no-floor/no-object guards, exact `$75` pricing and 80% `$60` refund).
///
/// This planner has no object definitions, so a removal refuses any object
/// on a pool tile and does not see a pool fixture on a dry tile of the
/// drag. The commit ([`Interpreter::build_commit_pool`]) re-checks the
/// whole drag with the definitions and refuses such a plan.
/// [`Lot::plan_pool_edit`] plans as the commit checks.
pub fn plan_pool_edit(
    world: &World,
    start_tile: [i32; 2],
    end_tile: [i32; 2],
    mode: PoolMode,
    prices: &ToolPrices,
) -> PoolPlan {
    plan_pool(
        world,
        [start_tile, end_tile],
        mode,
        prices,
        LandChecks::default(),
    )
}

/// [`plan_pool_edit`] with `checks`: the placement bypass, and the
/// definitions Pool removal tells a pool fixture by
/// ([`pool_removal_refuses`]). Every tile of the rectangle passes the tile
/// gate ([`land_tile_open`]) before the planner skips the ones the edit
/// leaves as they are, as 1.91's validators do (`0x48fb4b`, `0x48ff40`).
pub(super) fn plan_pool(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: PoolMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> PoolPlan {
    pool_drag(world, rect, mode, prices, checks).unwrap_or(PoolPlan {
        mode,
        drag: rect,
        pool_changes: Vec::new(),
        created_pool_array: false,
        net_cost: 0,
        valid: false,
        affordable: true,
    })
}

/// Whether the Pool validator refuses the drag `rect` outright (dig
/// `0x48fa7b`, remove `0x48fe8b`), as against a drag it accepts that
/// changes no tile, which [`plan_pool`] also calls invalid. The press runs
/// this check on its own tile and starts no drag when it refuses
/// (`0x48f15b..0x48f17a`, `0x48f17f..0x48f190`). Funds are not part of
/// it: a dig's cost is the plan's `affordable`.
pub(super) fn pool_drag_refused(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: PoolMode,
    checks: LandChecks<'_>,
) -> bool {
    pool_drag(world, rect, mode, &ToolPrices::default(), checks).is_none()
}

/// Whether `plan`'s whole drag still plans as it did on `world` now, under
/// `checks`: the validator ([`pool_drag`]) accepts every tile of
/// `plan.drag` again (the tile gate, a dig's ground and object tests and
/// flatness, a removal's swimmer and fixture tests), and the walk makes
/// the same `Arry 9` changes. The commit runs this so that a plan made
/// earlier cannot commit over a tile of its drag it leaves as it is (a dry
/// tile of a removal, an existing pool tile of a dig) whose lock now
/// refuses it without the bypass, or a removal over a tile that has since
/// taken a pool fixture, nor over changes another edit has made stale.
///
/// `checks` are the committing interpreter's, with definitions, so a plan
/// from the free [`plan_pool_edit`], which has none and so does not see a
/// pool fixture on a dry tile of a removal, is refused here when there is
/// one.
pub(super) fn pool_drag_still_plans(
    world: &World,
    plan: &PoolPlan,
    checks: LandChecks<'_>,
) -> bool {
    pool_drag(world, plan.drag, plan.mode, &ToolPrices::default(), checks).is_some_and(|fresh| {
        fresh.valid
            && fresh.pool_changes == plan.pool_changes
            && fresh.created_pool_array == plan.created_pool_array
    })
}

/// [`plan_pool`]'s walk: `None` when the validator refuses the drag, and a
/// plan that is not `valid` when it accepts a drag that changes nothing.
fn pool_drag(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: PoolMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> Option<PoolPlan> {
    let [start_tile, end_tile] = rect;
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = PoolPlan {
        mode,
        drag: rect,
        pool_changes: Vec::new(),
        created_pool_array: false,
        net_cost: 0,
        valid: false,
        affordable: true,
    };
    if active < 4 {
        return None;
    }
    let max_valid = active as i32 - 2;
    let min_x = start_tile[0].min(end_tile[0]);
    let max_x = start_tile[0].max(end_tile[0]);
    let min_y = start_tile[1].min(end_tile[1]);
    let max_y = start_tile[1].max(end_tile[1]);
    if min_x < 1
        || min_y < 1
        || max_x > max_valid
        || max_y > max_valid
        || min_x > max_x
        || min_y > max_y
    {
        return None;
    }

    let created_pool_array = !world.arrays.contains_key(&POOL_ARRAY);
    let orig_pool: Vec<u8> = match world.arrays.get(&POOL_ARRAY) {
        Some(a) if a.stride == 1 && a.data.len() == FULL_SIZE * FULL_SIZE => a.data.clone(),
        Some(_) => return None,
        None => vec![0xff; FULL_SIZE * FULL_SIZE],
    };
    let mut pool_buf = orig_pool.clone();
    let mut changed_tiles = Vec::new();
    let mut pool_elev: Option<u8> = None;

    for x in min_x..=max_x {
        for y in min_y..=max_y {
            let ux = x as usize;
            let uy = y as usize;
            let idx = cell_index(ux, uy);
            let is_pool = orig_pool[idx] < 16;
            if !land_tile_open(world, ux, uy, checks.bypass) {
                return None;
            }
            match mode {
                PoolMode::Dig => {
                    let elev = tile_flat_elevation(world, ux, uy)?;
                    if let Some(expected) = pool_elev {
                        if elev != expected {
                            return None;
                        }
                    } else {
                        pool_elev = Some(elev);
                    }
                    if is_pool {
                        continue;
                    }
                    if !tile_supports_pool_dig(world, ux, uy, checks) {
                        return None;
                    }
                    // Adjacent existing pool tiles must share the same flat elevation.
                    for (nx, ny) in [
                        (ux.checked_sub(1), Some(uy)),
                        ((ux + 1 < active).then_some(ux + 1), Some(uy)),
                        (Some(ux), uy.checked_sub(1)),
                        (Some(ux), (uy + 1 < active).then_some(uy + 1)),
                    ] {
                        let (Some(nx), Some(ny)) = (nx, ny) else {
                            continue;
                        };
                        if orig_pool[cell_index(nx, ny)] < 16
                            && tile_flat_elevation(world, nx, ny) != Some(elev)
                        {
                            return None;
                        }
                    }
                    pool_buf[idx] = 0;
                    changed_tiles.push((ux, uy));
                }
                PoolMode::Demolish => {
                    if pool_removal_refuses(world, ux, uy, is_pool, checks) {
                        return None;
                    }
                    if !is_pool {
                        continue;
                    }
                    pool_buf[idx] = 0xff;
                    changed_tiles.push((ux, uy));
                }
            }
        }
    }

    if changed_tiles.is_empty() {
        return Some(empty);
    }

    recompute_water_pool_masks_around(&mut pool_buf, active, &changed_tiles);

    let mut pool_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        if orig_pool[idx] != pool_buf[idx] {
            pool_changes.push((idx, orig_pool[idx], pool_buf[idx]));
        }
    }

    let changed_count = changed_tiles.len() as i32;

    let net_cost = match mode {
        PoolMode::Dig => changed_count.saturating_mul(prices.pool.max(0)),
        PoolMode::Demolish => -changed_count.saturating_mul(build_refund(prices.pool)),
    };
    let affordable = net_cost <= 0 || net_cost <= available_funds(world);
    Some(PoolPlan {
        mode,
        drag: rect,
        pool_changes,
        created_pool_array,
        net_cost,
        valid: true,
        affordable,
    })
}

/// Reads the lot's active [`RoofState`] from `world`, falling back to `base`
/// (parsed from the house file's `HOUS 0` via [`RoofState::from_house_view`])
/// when no Build Mode roof edit has overridden it yet.
pub fn roof_state_with_base(world: &World, base: &RoofState) -> RoofState {
    world
        .arrays
        .get(&ROOF_META_ARRAY)
        .and_then(|arr| RoofState::decode(&arr.data))
        .unwrap_or_else(|| base.clone())
}

/// Reads the lot's active [`RoofState`] from `world`, falling back to
/// [`RoofState::default`] (`r1_`, `Medium`) when never edited.
pub fn roof_state(world: &World) -> RoofState {
    roof_state_with_base(world, &RoofState::default())
}

/// Plans changing the lot's roof texture pattern and/or pitch (`$0`), using
/// `base` (parsed from the house file's `HOUS 0`) as the untouched fallback so
/// partial edits preserve the untouched field and selecting `"r1_"` on a
/// non-default house is not treated as a no-op.
pub fn plan_roof_edit_with_base(
    world: &World,
    base: &RoofState,
    pattern: Option<&str>,
    pitch: Option<RoofPitch>,
) -> RoofPlan {
    let before_raw = world
        .arrays
        .get(&ROOF_META_ARRAY)
        .map(|arr| arr.data.clone());
    let before = roof_state_with_base(world, base);
    let next_pattern = match pattern {
        Some(raw) => {
            let norm = normalize_roof_stem(raw);
            if norm.is_empty() {
                return RoofPlan {
                    before_raw,
                    after: before.clone(),
                    before,
                    valid: false,
                };
            }
            norm
        }
        None => before.pattern.clone(),
    };
    let next_pitch = pitch.unwrap_or(before.pitch);
    let after = RoofState {
        pattern: next_pattern,
        pitch: next_pitch,
    };
    let valid = after != before;
    RoofPlan {
        before_raw,
        before,
        after,
        valid,
    }
}

/// Plans changing the lot's roof texture pattern and/or pitch (`$0`) against
/// [`RoofState::default`]. Prefer [`plan_roof_edit_with_base`] when a house's
/// `HOUS 0` roof baseline is known.
pub fn plan_roof_edit(world: &World, pattern: Option<&str>, pitch: Option<RoofPitch>) -> RoofPlan {
    plan_roof_edit_with_base(world, &RoofState::default(), pattern, pitch)
}

/// Plans switching the lot's roof pattern stem against a house `HOUS 0` baseline.
pub fn plan_roof_pattern_with_base(world: &World, base: &RoofState, pattern: &str) -> RoofPlan {
    plan_roof_edit_with_base(world, base, Some(pattern), None)
}

/// Plans switching the lot's roof pitch preset against a house `HOUS 0` baseline.
pub fn plan_roof_pitch_with_base(world: &World, base: &RoofState, pitch: RoofPitch) -> RoofPlan {
    plan_roof_edit_with_base(world, base, None, Some(pitch))
}

/// Plans switching the lot's roof pattern stem (e.g. `"r2_"` or `"r2_.bmp"`).
pub fn plan_roof_pattern(world: &World, pattern: &str) -> RoofPlan {
    plan_roof_edit(world, Some(pattern), None)
}

/// Plans switching the lot's roof pitch preset.
pub fn plan_roof_pitch(world: &World, pitch: RoofPitch) -> RoofPlan {
    plan_roof_edit(world, None, Some(pitch))
}
