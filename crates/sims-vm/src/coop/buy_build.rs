//! Co-op Buy and Build edits, priced and checked against their committed placement.

use super::*;

impl Lot {
    /// Executes one [`BuyBuildEdit`] atomically on a staged `(World,
    /// CoopVmContext)` with co-op callbacks enabled and catalog `build_prices`,
    /// purging all detached objects before committing so live state is always
    /// cursor-free and snapshot-ready. Any refusal or cleanup error leaves
    /// `self` and `ctx` 100% untouched.
    pub(super) fn execute_coop_buy_build(
        &mut self,
        edit: &BuyBuildEdit,
        ctx: &mut CoopVmContext,
    ) -> CoopCommandStatus {
        if let Err(err) = self.ready() {
            return CoopCommandStatus::Refused(err.to_string());
        }
        match edit {
            BuyBuildEdit::BuyObject { position, .. }
            | BuyBuildEdit::MoveObject { position, .. } => {
                let limit = i32::from(self.world.size).saturating_sub(1);
                let tx = position[0] >> 4;
                let ty = position[1] >> 4;
                if !(1..=2).contains(&position[2])
                    || tx <= 0
                    || tx >= limit
                    || ty <= 0
                    || ty >= limit
                {
                    return CoopCommandStatus::Refused(format!(
                        "Buy/Move target position {position:?} is out of lot placement bounds"
                    ));
                }
            }
            BuyBuildEdit::PlaceWall { x, y, level, .. }
            | BuyBuildEdit::RemoveWall { x, y, level }
            | BuyBuildEdit::SetFloorTile { x, y, level, .. }
            | BuyBuildEdit::SetWallpaper { x, y, level, .. } => {
                if !(1..=2).contains(level)
                    || *x < 0
                    || *y < 0
                    || *x >= self.world.size
                    || *y >= self.world.size
                {
                    return CoopCommandStatus::Refused(format!(
                        "Build edit tile ({x}, {y}) level {level} is out of lot bounds"
                    ));
                }
            }
            BuyBuildEdit::SetTerrainHeight { x, y, .. } => {
                if *x < 0 || *y < 0 || *x > self.world.size || *y > self.world.size {
                    return CoopCommandStatus::Refused(format!(
                        "Terrain edit vertex ({x}, {y}) is out of lot bounds"
                    ));
                }
            }
            BuyBuildEdit::SellObject { .. } => {}
        }
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        let empty_keep = BTreeSet::new();

        let result: Result<(), String> = match edit {
            BuyBuildEdit::BuyObject {
                guid,
                position,
                facing,
                container,
            } => (|| {
                let target_facing = facing.rem_euclid(8);
                let snapped = snap_to_tile_centre([position[0], position[1]]);
                let mut cur = interpreter
                    .buy_start(&mut world, *guid, position[2], target_facing)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "cannot start Buy cursor (insufficient funds)".to_string())?;
                if let Some(target_container) = *container {
                    cur.position = [snapped[0], snapped[1], position[2]];
                    cur.container = Some(target_container);
                }
                let valid = interpreter
                    .buy_move(
                        &mut world,
                        &mut cur,
                        [position[0], position[1]],
                        position[2],
                    )
                    .map_err(|f| f.to_string())?;
                if !valid || !cur.valid {
                    return Err("Buy placement does not fit or is unaffordable".into());
                }
                let actual_facing = world
                    .objects
                    .get(&cur.held)
                    .and_then(|o| o.data.get(DATA_FACING).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if actual_facing != target_facing {
                    return Err(format!(
                        "Buy placement facing drifted from requested {target_facing} to \
                         {actual_facing}"
                    ));
                }
                if cur.container != *container {
                    return Err(format!(
                        "Buy placement container {:?} did not match requested {:?}",
                        cur.container, container
                    ));
                }
                if cur.position != [snapped[0], snapped[1], position[2]] {
                    return Err(format!(
                        "Buy placement position {:?} did not match requested [{}, {}, {}]",
                        cur.position, snapped[0], snapped[1], position[2]
                    ));
                }
                let purchase = interpreter
                    .buy_commit_record(&mut world, &cur)
                    .map_err(|f| f.to_string())?;
                verify_committed_buy_placement(
                    &mut world,
                    cur.held,
                    &purchase,
                    [snapped[0], snapped[1], position[2]],
                    target_facing,
                    *container,
                    "Buy",
                )?;
                Ok(())
            })(),
            BuyBuildEdit::MoveObject {
                object_id,
                position,
                facing,
                container,
            } => (|| {
                let target_facing = facing.rem_euclid(8);
                let snapped = snap_to_tile_centre([position[0], position[1]]);
                let mut cur = interpreter
                    .buy_pick_up(&mut world, *object_id)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| format!("object {object_id} cannot be picked up"))?;
                interpreter
                    .buy_rotate(&mut world, &mut cur, target_facing)
                    .map_err(|f| f.to_string())?;
                let rotated_facing = world
                    .objects
                    .get(&cur.held)
                    .and_then(|o| o.data.get(DATA_FACING).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if rotated_facing != target_facing {
                    return Err(format!(
                        "object {object_id} cannot rotate to requested facing {target_facing}"
                    ));
                }
                if let Some(target_container) = *container {
                    cur.position = [snapped[0], snapped[1], position[2]];
                    cur.container = Some(target_container);
                } else {
                    cur.container = None;
                }
                let valid = interpreter
                    .buy_move(
                        &mut world,
                        &mut cur,
                        [position[0], position[1]],
                        position[2],
                    )
                    .map_err(|f| f.to_string())?;
                if !valid || !cur.valid {
                    return Err("moved object does not fit at target position".into());
                }
                let actual_facing = world
                    .objects
                    .get(&cur.held)
                    .and_then(|o| o.data.get(DATA_FACING).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if actual_facing != target_facing {
                    return Err(format!(
                        "Move placement facing drifted from requested {target_facing} to \
                         {actual_facing}"
                    ));
                }
                if cur.container != *container {
                    return Err(format!(
                        "Move placement container {:?} did not match requested {:?}",
                        cur.container, container
                    ));
                }
                if cur.position != [snapped[0], snapped[1], position[2]] {
                    return Err(format!(
                        "Move placement position {:?} did not match requested [{}, {}, {}]",
                        cur.position, snapped[0], snapped[1], position[2]
                    ));
                }
                let purchase = interpreter
                    .buy_commit_record(&mut world, &cur)
                    .map_err(|f| f.to_string())?;
                verify_committed_buy_placement(
                    &mut world,
                    cur.held,
                    &purchase,
                    [snapped[0], snapped[1], position[2]],
                    target_facing,
                    *container,
                    "Move",
                )?;
                Ok(())
            })(),
            BuyBuildEdit::SellObject { object_id } => (|| {
                let cur = interpreter
                    .buy_pick_up(&mut world, *object_id)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| format!("object {object_id} cannot be picked up to sell"))?;
                let sold = interpreter
                    .buy_sell(&mut world, &cur)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| format!("object {object_id} cannot be sold"))?;
                if let Some(purchase) = sold {
                    // Purge the detached sold instance immediately inside the
                    // staged transaction so `removal.rs` cleans `activity_owners`
                    // and live state stays 100% snapshot-ready.
                    interpreter
                        .buy_purge_detached(
                            &mut world,
                            std::slice::from_ref(&purchase),
                            &empty_keep,
                        )
                        .map_err(|f| f.to_string())?;
                }
                Ok(())
            })(),
            BuyBuildEdit::PlaceWall {
                x,
                y,
                level,
                style,
                pattern,
            } => (|| {
                // Only the 5 directly buildable styles may be requested;
                // internal derived styles (e.g. 22/23) are refused rather than
                // silently rewritten to Standard style 1.
                let wall_style = match *style {
                    1 => WallStyle::Standard,
                    2 => WallStyle::WhitePicket,
                    12 => WallStyle::PrivacyFence,
                    13 => WallStyle::WroughtIron,
                    14 => WallStyle::Monticello,
                    _ => return Err(format!("unsupported wall style {style}")),
                };
                if WallStyle::is_fence_style(wall_style.style_id())
                    && *pattern != 0
                    && *pattern != wall_style.default_pattern()
                {
                    return Err(format!(
                        "fence style {style} cannot take wallpaper pattern {pattern}"
                    ));
                }
                let wants_wallpaper = *pattern != 0 && *pattern != wall_style.default_pattern();
                if wants_wallpaper {
                    require_priced_wall_pattern(&ctx.build_prices, *pattern)?;
                }
                let plan = plan_wall_drag_with_definitions(
                    &world,
                    self.catalog(),
                    self.program(),
                    [
                        [i32::from(*x), i32::from(*y)],
                        [i32::from(*x) + 1, i32::from(*y)],
                    ],
                    *level,
                    wall_style,
                    WallDragMode::Build,
                    &ctx.build_prices,
                    0,
                );
                if !plan.valid || !plan.affordable {
                    return Err("wall placement invalid or unaffordable".into());
                }
                let history = interpreter
                    .build_commit_wall(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "wall placement produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;

                // If a non-default wallpaper pattern was requested on a
                // standard wall, require BOTH faces (`(tx, ty) WALL_NORTH` and
                // `(tx, ty - 1) WALL_SOUTH`) to be buildable and painted to
                // `*pattern` inside the same atomic transaction.
                if wants_wallpaper {
                    let (Ok(tx), Ok(ty)) = (u8::try_from(*x), u8::try_from(*y)) else {
                        return Err("wall tile out of range for wallpaper pattern".into());
                    };
                    let Some(north_y) = ty.checked_sub(1) else {
                        return Err("north wall at y = 0 has no opposite face to wallpaper".into());
                    };
                    if !is_buildable_tile(&world, usize::from(tx), usize::from(ty), *level)
                        || !is_buildable_tile(&world, usize::from(tx), usize::from(north_y), *level)
                    {
                        return Err(format!(
                            "cannot wallpaper both faces of north wall at ({tx}, {ty}) level \
                             {level}: adjacent tile is not buildable"
                        ));
                    }
                    let faces = [
                        WallFace {
                            tile: [tx, ty],
                            bit: WALL_NORTH,
                            side: 0,
                        },
                        WallFace {
                            tile: [tx, north_y],
                            bit: WALL_SOUTH,
                            side: 0,
                        },
                    ];
                    let wp_plan = plan_wallpaper_edit(
                        &world,
                        &faces,
                        *level,
                        *pattern,
                        WallpaperDragMode::Apply,
                        &ctx.build_prices,
                    );
                    if !wp_plan.valid || !wp_plan.affordable {
                        return Err(format!(
                            "wall pattern {pattern} invalid or unaffordable on new wall"
                        ));
                    }
                    let wp_hist = interpreter
                        .build_commit_wallpaper(&mut world, &wp_plan)
                        .map_err(|f| f.to_string())?
                        .ok_or_else(|| "wall pattern application produced no change".to_string())?;
                    interpreter
                        .buy_purge_detached(&mut world, wp_hist.detached_objects(), &empty_keep)
                        .map_err(|f| f.to_string())?;

                    // Verify both faces now hold the exact requested pattern.
                    let level_idx = usize::from(level.saturating_sub(1));
                    let Some(walls_arr) = world.arrays.get(&WALLS[level_idx]) else {
                        return Err("wall array missing after wallpaper commit".into());
                    };
                    let active = usize::try_from(world.size).unwrap_or(64);
                    let south_cell = ExpandedWall::get(
                        &walls_arr.data,
                        active,
                        usize::from(tx),
                        usize::from(ty),
                    );
                    let north_cell = ExpandedWall::get(
                        &walls_arr.data,
                        active,
                        usize::from(tx),
                        usize::from(north_y),
                    );
                    if south_cell.patterns[1] != *pattern || north_cell.patterns[3] != *pattern {
                        return Err(format!(
                            "wall pattern {pattern} did not apply to both faces of north wall at \
                             ({tx}, {ty})"
                        ));
                    }
                }
                Ok(())
            })(),
            BuyBuildEdit::RemoveWall { x, y, level } => (|| {
                let plan = plan_wall_drag_with_definitions(
                    &world,
                    self.catalog(),
                    self.program(),
                    [
                        [i32::from(*x), i32::from(*y)],
                        [i32::from(*x) + 1, i32::from(*y)],
                    ],
                    *level,
                    WallStyle::Standard,
                    WallDragMode::Demolish,
                    &ctx.build_prices,
                    0,
                );
                if !plan.valid {
                    return Err("wall removal invalid".into());
                }
                if (1..=2).contains(level)
                    && let (Ok(tx), Ok(ty)) = (usize::try_from(*x), usize::try_from(*y))
                    && let Some(walls_arr) = world.arrays.get(&WALLS[usize::from(*level - 1)])
                {
                    let active = usize::try_from(world.size).unwrap_or(64);
                    let cell = ExpandedWall::get(&walls_arr.data, active, tx, ty);
                    require_priced_wall_pattern(&ctx.build_prices, cell.patterns[1])?;
                    if ty > 0 {
                        let north_cell = ExpandedWall::get(&walls_arr.data, active, tx, ty - 1);
                        if (north_cell.segments
                            & (crate::build::WALL_DESCENDING | crate::build::WALL_ASCENDING))
                            == 0
                        {
                            require_priced_wall_pattern(&ctx.build_prices, north_cell.patterns[3])?;
                        }
                    }
                }
                let history = interpreter
                    .build_commit_wall(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "wall removal produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;
                Ok(())
            })(),
            BuyBuildEdit::SetFloorTile {
                x,
                y,
                level,
                pattern,
            } => (|| {
                if *pattern != 0 {
                    require_priced_floor(&ctx.build_prices, *pattern)?;
                }
                if (1..=2).contains(level)
                    && let (Ok(tx), Ok(ty)) = (usize::try_from(*x), usize::try_from(*y))
                    && tx < 64
                    && ty < 64
                    && let Some(walls_arr) = world.arrays.get(&WALLS[usize::from(*level - 1)])
                {
                    let segs = walls_arr
                        .data
                        .get((tx * 64 + ty) * 14)
                        .copied()
                        .unwrap_or(0);
                    if (segs & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
                        return Err(
                            "co-op SetFloorTile does not support split diagonal tiles".into()
                        );
                    }
                }
                let mode = if *pattern == 0 {
                    FloorDragMode::Remove
                } else {
                    FloorDragMode::Lay
                };
                let tile = [i32::from(*x), i32::from(*y)];
                let plan = plan_floor_edit(
                    &world,
                    tile,
                    tile,
                    *level,
                    *pattern,
                    mode,
                    &ctx.build_prices,
                    None,
                );
                if !plan.wall_changes.is_empty() {
                    return Err("co-op SetFloorTile does not support split diagonal tiles".into());
                }
                if !plan.valid || !plan.affordable {
                    return Err("floor edit invalid or unaffordable".into());
                }
                if mode.is_remove() {
                    for &(_idx, before_floor, _after_floor) in &plan.floor_changes {
                        require_priced_floor(&ctx.build_prices, before_floor)?;
                    }
                    for &(_idx, before_wall, after_wall) in &plan.wall_changes {
                        let old_h0 = u16::from_le_bytes([before_wall[2], before_wall[3]]);
                        let new_h0 = u16::from_le_bytes([after_wall[2], after_wall[3]]);
                        if old_h0 != new_h0 {
                            require_priced_floor(&ctx.build_prices, old_h0)?;
                        }
                        let old_h1 = u16::from_le_bytes([before_wall[6], before_wall[7]]);
                        let new_h1 = u16::from_le_bytes([after_wall[6], after_wall[7]]);
                        if old_h1 != new_h1 {
                            require_priced_floor(&ctx.build_prices, old_h1)?;
                        }
                    }
                }
                let history = interpreter
                    .build_commit_floor(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "floor edit produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;
                Ok(())
            })(),
            BuyBuildEdit::SetWallpaper {
                x,
                y,
                level,
                side,
                pattern,
            } => (|| {
                let (Ok(tx), Ok(ty)) = (u8::try_from(*x), u8::try_from(*y)) else {
                    return Err("wallpaper tile out of range".into());
                };
                let (bit, pattern_idx) = match *side {
                    0 => (WALL_NORTH, 1usize),
                    1 => (WALL_EAST, 2usize),
                    2 => (WALL_SOUTH, 3usize),
                    3 => (WALL_WEST, 0usize),
                    _ => return Err(format!("invalid wallpaper side {side} (expected 0..=3)")),
                };
                if *pattern != 0 {
                    require_priced_wall_pattern(&ctx.build_prices, *pattern)?;
                }
                let face = WallFace {
                    tile: [tx, ty],
                    bit,
                    side: 0,
                };
                let mode = if *pattern == 0 {
                    WallpaperDragMode::Strip
                } else {
                    WallpaperDragMode::Apply
                };
                let plan =
                    plan_wallpaper_edit(&world, &[face], *level, *pattern, mode, &ctx.build_prices);
                if !plan.valid || !plan.affordable {
                    return Err("wallpaper edit invalid or unaffordable".into());
                }
                if mode.is_strip()
                    && (1..=2).contains(level)
                    && let Some(walls_arr) = world.arrays.get(&WALLS[usize::from(*level - 1)])
                {
                    let cell = ExpandedWall::get(
                        &walls_arr.data,
                        usize::try_from(world.size).unwrap_or(64),
                        usize::from(tx),
                        usize::from(ty),
                    );
                    require_priced_wall_pattern(&ctx.build_prices, cell.patterns[pattern_idx])?;
                }
                let history = interpreter
                    .build_commit_wallpaper(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "wallpaper edit produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;
                Ok(())
            })(),
            BuyBuildEdit::SetTerrainHeight { .. } => {
                Err("terrain height editing is not yet ported".to_string())
            }
        };

        match result {
            Ok(()) => {
                self.world = world;
                self.character_names = character_names.into_inner();
                *ctx = coop_cell.into_inner();
                CoopCommandStatus::BuyBuildApplied
            }
            Err(msg) => CoopCommandStatus::Refused(msg),
        }
    }
}

fn require_priced_floor(prices: &BuildPrices, floor_id: u16) -> Result<(), String> {
    if floor_id == 0 || floor_id == SPLIT_FLOOR_ID || prices.floors.contains_key(&floor_id) {
        return Ok(());
    }
    Err(format!(
        "floor pattern {floor_id} is not in co-op BuildPrices catalog; attach with \
         Lot::attach_coop_with_install or build_prices_from_install"
    ))
}

fn require_priced_wall_pattern(prices: &BuildPrices, pattern_id: u16) -> Result<(), String> {
    if pattern_id == 0
        || (248..=255).contains(&pattern_id)
        || prices.walls.contains_key(&pattern_id)
    {
        return Ok(());
    }
    Err(format!(
        "wallpaper pattern {pattern_id} is not in co-op BuildPrices catalog; attach with \
         Lot::attach_coop_with_install or build_prices_from_install"
    ))
}

pub(super) fn verify_committed_buy_placement(
    world: &mut World,
    held_id: u16,
    purchase: &BuyPurchase,
    expected_position: [i32; 3],
    expected_facing: i16,
    expected_container: Option<(u16, i16)>,
    label: &str,
) -> Result<(), String> {
    if !world.objects.contains_key(&purchase.object) {
        return Err(format!(
            "{label} placement object {} vanished during USER_PLACEMENT callback",
            purchase.object
        ));
    }
    let held_obj = world.objects.get(&held_id).ok_or_else(|| {
        format!("{label} placement object {held_id} vanished during USER_PLACEMENT callback")
    })?;
    let post_facing = held_obj
        .data
        .get(DATA_FACING)
        .copied()
        .unwrap_or(0)
        .rem_euclid(8);
    if post_facing != expected_facing || purchase.facing.rem_euclid(8) != expected_facing {
        return Err(format!(
            "{label} placement facing drifted after commit from requested {expected_facing} to \
             {post_facing} (record {})",
            purchase.facing
        ));
    }
    let place = crate::placement::capture(world, held_id)
        .map_err(|e| format!("{label} placement capture failed after commit: {e}"))?;
    let post_pos = [place.position[0], place.position[1], place.level];
    if !place.on_lot || post_pos != expected_position {
        return Err(format!(
            "{label} placement position {post_pos:?} (on_lot={}) did not match requested \
             {expected_position:?} after commit",
            place.on_lot
        ));
    }
    let post_container = place
        .container
        .and_then(|cid| (place.slot >= 0).then_some((cid, i16::try_from(place.slot).unwrap_or(0))));
    if post_container != expected_container {
        return Err(format!(
            "{label} placement container {post_container:?} did not match requested \
             {expected_container:?} after commit"
        ));
    }
    if held_id == purchase.object {
        if purchase.position != expected_position {
            return Err(format!(
                "{label} committed record position {:?} did not match requested \
                 {expected_position:?}",
                purchase.position
            ));
        }
        if purchase.container != expected_container {
            return Err(format!(
                "{label} committed record container {:?} did not match requested \
                 {expected_container:?}",
                purchase.container
            ));
        }
    }
    Ok(())
}
