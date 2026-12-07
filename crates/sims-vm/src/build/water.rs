//! Pond masks and planning water edits.

use super::*;

/// Recomputes the native 4-bit cardinal connectivity bitmask (`0x00..=0x0f`:
/// `N=1, W=2, S=4, E=8`) only for `edited_tiles` and their in-bounds cardinal
/// neighbors, preserving untouched distant cells (including `0x10` sentinels).
pub(super) fn recompute_water_pool_masks_around(
    buf: &mut [u8],
    active: usize,
    edited_tiles: &[(usize, usize)],
) {
    let limit = active.min(FULL_SIZE);
    let mut dirty = BTreeSet::new();
    for &(x, y) in edited_tiles {
        if x < limit && y < limit {
            dirty.insert((x, y));
            if y > 0 {
                dirty.insert((x, y - 1));
            }
            if x > 0 {
                dirty.insert((x - 1, y));
            }
            if y + 1 < limit {
                dirty.insert((x, y + 1));
            }
            if x + 1 < limit {
                dirty.insert((x + 1, y));
            }
        }
    }
    let snapshot: Vec<bool> = buf.iter().map(|&v| v < 16).collect();
    for (x, y) in dirty {
        let idx = cell_index(x, y);
        if !snapshot[idx] {
            continue;
        }
        let mut mask = 0u8;
        if y > 0 && snapshot[cell_index(x, y - 1)] {
            mask |= 0x01; // North
        }
        if x > 0 && snapshot[cell_index(x - 1, y)] {
            mask |= 0x02; // West
        }
        if y + 1 < limit && snapshot[cell_index(x, y + 1)] {
            mask |= 0x04; // South
        }
        if x + 1 < limit && snapshot[cell_index(x + 1, y)] {
            mask |= 0x08; // East
        }
        buf[idx] = mask;
    }
}

pub(super) fn tile_supports_water_paint(
    world: &World,
    x: usize,
    y: usize,
    checks: LandChecks<'_>,
) -> bool {
    land_tile_open(world, x, y, checks.bypass)
        && !is_pool_tile(world, x, y)
        && !tile_has_any_wall(world, x, y, 0)
        && !tile_has_any_wall(world, x, y, 1)
        && !tile_has_any_floor(world, x, y, 0)
        && !tile_has_non_cursor_object(world, x, y, Some(1))
}

/// Whether Water removal (`0x498127`) accepts tile `(x, y)` of its
/// rectangle; a refused tile refuses the whole drag, and 1.91 asks every
/// tile, dry ones included (`0x4981dc..0x4982f3`):
///
/// 1. [`land_tile_open`] (`0x49820e..0x498265`, message 1).
/// 2. Nothing on the tile's ground grid (`0x498297` → `0x43f331`, refused
///    at `0x4982a2..0x4982a4` when the walk has a head): any object
///    refuses, in use or not, with message `0x2d` for a pool fixture
///    (build type 7) and `0x23` for anything else (`0x4982c9..0x4982df`).
///    No `CanDelete`, no swimmer search, and the placement bypass does not
///    lift it.
pub(super) fn tile_supports_water_remove(
    world: &World,
    x: usize,
    y: usize,
    checks: LandChecks<'_>,
) -> bool {
    land_tile_open(world, x, y, checks.bypass) && tile_objects(world, x, y, 1).is_empty()
}

/// The lot's tile corner heights as Water reads them: `Some(None)` when the
/// lot has no height array (every corner reads 0), `Some(Some(data))` for a
/// full one, and `None` for one too short or of another stride, which a
/// paint refuses as the planner refuses a malformed `Arry 10`.
fn corner_heights(world: &World) -> Option<Option<&[u8]>> {
    match world.arrays.get(&HEIGHTS_ARRAY) {
        None => Some(None),
        Some(a) if a.stride == 4 && a.data.len() >= FULL_SIZE * FULL_SIZE * 4 => {
            Some(Some(&a.data))
        }
        Some(_) => None,
    }
}

/// The four corner heights of ground tile `(x, y)` (`0x490436`) in
/// `heights` ([`corner_heights`]), zeros when the lot has none.
fn tile_corners(heights: Option<&[u8]>, x: usize, y: usize) -> [u8; 4] {
    let at = cell_index(x, y) * 4;
    heights
        .and_then(|data| data.get(at..at + 4))
        .and_then(|corners| corners.try_into().ok())
        .unwrap_or([0; 4])
}

/// The reference a Water paint's press records (`+0x44`,
/// `0x49751e..0x4975a1`): the four corner heights of the press tile `press`
/// when it lies inside
/// the scene's edit bounds, and zeros otherwise. 1.91 tests the view tile
/// strictly between the scene's bounds (`[0x6e5528]+0x70..+0x7c`), the box
/// round the lot's turned corner tiles, so the press is inside exactly
/// when its lot tile lies in `1..=size - 2` both ways.
///
/// 1.91 records it on each move while no drag is held, in paint mode only
/// (`[esi+0x2c] == 0` at `0x49751e`); the Ctrl handlers (`0x497f53`,
/// `0x497f72`) change the mode only between drags. Removal plans carry one
/// too, which nothing reads.
pub(super) fn water_press_reference(world: &World, press: [i32; 2]) -> [u8; 4] {
    let size = i32::from(world.size);
    let inside = |v: i32| (1..=size - 2).contains(&v);
    if inside(press[0]) && inside(press[1]) {
        tile_corners(
            corner_heights(world).flatten(),
            press[0] as usize,
            press[1] as usize,
        )
    } else {
        [0; 4]
    }
}

/// Plans painting or Ctrl-removing pond water tiles (`Arry 10`) with native
/// Complete Collection 1.91 connectivity masks. The plan's
/// [`WaterPlan::reference`] is that of a press on `start_tile`. Water
/// edits only `Arry 10`, so terrain heights and grass are never changed.
pub fn plan_water_edit(
    world: &World,
    start_tile: [i32; 2],
    end_tile: [i32; 2],
    mode: WaterMode,
    prices: &ToolPrices,
) -> WaterPlan {
    plan_water(
        world,
        [start_tile, end_tile],
        mode,
        prices,
        LandChecks::default(),
    )
}

/// [`plan_water_edit`] with `checks`, of which Water reads only the
/// placement bypass: [`plan_water_with_reference`] with the reference a
/// press on `rect[0]` records now ([`water_press_reference`]).
pub(super) fn plan_water(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: WaterMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> WaterPlan {
    let reference = water_press_reference(world, rect[0]);
    plan_water_with_reference(world, rect, reference, mode, prices, checks)
}

/// [`plan_water`] with the press `reference` given. Every tile of the
/// rectangle passes the tile gate ([`land_tile_open`]), on paint the
/// corner test against `reference`, and on removal the object test
/// ([`tile_supports_water_remove`]), before the planner skips the ones the
/// edit leaves as they are (`0x4981dc`, `0x4983e0`).
pub(super) fn plan_water_with_reference(
    world: &World,
    rect: [[i32; 2]; 2],
    reference: [u8; 4],
    mode: WaterMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> WaterPlan {
    water_drag(world, rect, reference, mode, prices, checks).unwrap_or(WaterPlan {
        mode,
        drag: rect,
        reference,
        water_changes: Vec::new(),
        created_water_array: false,
        net_cost: 0,
        valid: false,
        affordable: true,
    })
}

/// Whether the Water validator refuses the drag `rect` outright (paint
/// `0x498310`, remove `0x498127`), as against a drag it accepts that
/// changes no tile, which [`plan_water`] also calls invalid. The press runs
/// this check on its own tile, with the reference it records there
/// ([`water_press_reference`]), and starts no drag when it refuses
/// (`0x4978d4..0x4978f3`, `0x4978f8..0x497909`). Funds are not part of
/// it: a paint's cost is the plan's `affordable`.
pub(super) fn water_drag_refused(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: WaterMode,
    checks: LandChecks<'_>,
) -> bool {
    let reference = water_press_reference(world, rect[0]);
    water_drag(world, rect, reference, mode, &ToolPrices::default(), checks).is_none()
}

/// Whether `plan`'s whole drag still plans as it did on `world` now, under
/// `checks`: the validator ([`water_drag`]) accepts every tile of
/// `plan.drag` again against the reference the plan recorded
/// ([`WaterPlan::reference`]), and the walk makes the same `Arry 10`
/// changes. 1.91's release commits the drag its last move validated
/// (`0x497e52` → `0x497c07`); this re-check is the port's guard. The
/// commit runs it so that a plan made earlier cannot commit over a tile
/// of its drag it leaves as it is whose lock now refuses it without the
/// bypass, a paint over ground whose corners have changed since, or a
/// removal over a tile that has since taken an object.
pub(super) fn water_drag_still_plans(
    world: &World,
    plan: &WaterPlan,
    checks: LandChecks<'_>,
) -> bool {
    water_drag(
        world,
        plan.drag,
        plan.reference,
        plan.mode,
        &ToolPrices::default(),
        checks,
    )
    .is_some_and(|fresh| {
        fresh.valid
            && fresh.water_changes == plan.water_changes
            && fresh.created_water_array == plan.created_water_array
    })
}

/// [`plan_water`]'s walk: `None` when the validator refuses the drag, and
/// a plan that is not `valid` when it accepts a drag that changes nothing.
///
/// Paint (`0x498310`) refuses, after the rectangle's bounds:
///
/// 1. a `reference` that is not flat, its four heights not all the same
///    (`0x49838e..0x4983a6`, message `0x11`);
/// 2. for each tile, wet or dry: the tile gate ([`land_tile_open`]), then
///    corners other than exactly `reference` (`0x49849f..0x4984cf`,
///    message `0x11`), before the pool-byte and object tests.
///
/// So a pond lies on flat ground at one level. Removal (`0x498127`) reads
/// no heights.
fn water_drag(
    world: &World,
    rect: [[i32; 2]; 2],
    reference: [u8; 4],
    mode: WaterMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> Option<WaterPlan> {
    let [start_tile, end_tile] = rect;
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = WaterPlan {
        mode,
        drag: rect,
        reference,
        water_changes: Vec::new(),
        created_water_array: false,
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
    let heights = match mode {
        WaterMode::Paint => {
            if reference.iter().any(|&h| h != reference[0]) {
                return None;
            }
            corner_heights(world)?
        }
        WaterMode::Remove => None,
    };

    let created_water_array = !world.arrays.contains_key(&WATER_ARRAY);
    let orig_water: Vec<u8> = match world.arrays.get(&WATER_ARRAY) {
        Some(a) if a.stride == 1 && a.data.len() == FULL_SIZE * FULL_SIZE => a.data.clone(),
        Some(_) => return None,
        None => vec![0xff; FULL_SIZE * FULL_SIZE],
    };
    let mut water_buf = orig_water.clone();
    let mut changed_tiles = Vec::new();

    for x in min_x..=max_x {
        for y in min_y..=max_y {
            let ux = x as usize;
            let uy = y as usize;
            let idx = cell_index(ux, uy);
            let is_wet = orig_water[idx] < 16;
            if !land_tile_open(world, ux, uy, checks.bypass) {
                return None;
            }
            match mode {
                WaterMode::Paint => {
                    if tile_corners(heights, ux, uy) != reference {
                        return None;
                    }
                    if is_wet {
                        continue;
                    }
                    if !tile_supports_water_paint(world, ux, uy, checks) {
                        return None;
                    }
                    water_buf[idx] = 0;
                    changed_tiles.push((ux, uy));
                }
                WaterMode::Remove => {
                    if !tile_supports_water_remove(world, ux, uy, checks) {
                        return None;
                    }
                    if !is_wet {
                        continue;
                    }
                    water_buf[idx] = 0xff;
                    changed_tiles.push((ux, uy));
                }
            }
        }
    }

    if changed_tiles.is_empty() {
        return Some(empty);
    }

    recompute_water_pool_masks_around(&mut water_buf, active, &changed_tiles);

    let mut water_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        if orig_water[idx] != water_buf[idx] {
            water_changes.push((idx, orig_water[idx], water_buf[idx]));
        }
    }

    let count = changed_tiles.len() as i32;
    // Native `cWaterTool` (`0x497dd5..0x497dfe`) and `cWaterUndoable::Undo`
    // (`0x497aab..0x497ac4`): painting pond water charges `$15/tile`, while
    // Ctrl-removing pond water issues no refund (`$0`).
    let net_cost = match mode {
        WaterMode::Paint => count.saturating_mul(prices.water.max(0)),
        WaterMode::Remove => 0,
    };
    let affordable = net_cost <= 0 || net_cost <= available_funds(world);
    Some(WaterPlan {
        mode,
        drag: rect,
        reference,
        water_changes,
        created_water_array,
        net_cost,
        valid: true,
        affordable,
    })
}
