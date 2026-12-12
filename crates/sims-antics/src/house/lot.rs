//! The starter lot's house IFF: terrain, walls, floors, placed objects and their tiles.

use super::*;

/// Builds a complete clean-room `House01.iff` containing `HOUS` (#0, #1), `SIMI`,
/// all 14 `ARRY` chunks (64×64 wide surfaces), `FLRm`, `WALm`, `OBJT`, and `OBJM`
/// (with all placed furniture objects AND both starter Sim instances).
pub fn build_starter_house_iff(
    manifest: &StarterHouseManifest,
    surfaces: &CompiledSurfaces,
    catalog: &BTreeMap<String, PlacedObjectInfo>,
) -> Result<Vec<u8>> {
    const SIZE: usize = 64;
    const HOUSE_VERSION: u32 = 0x49;
    /// Registry word: scheduler flag READY (1) in the high half, countdown 0.
    const REGISTRY_READY: i32 = 1 << 16;

    // 1. Build 64x64 ground floor & wall arrays (column-major: (x * 64 + y) * stride).
    let mut ground_floors = vec![0u8; SIZE * SIZE * 2];
    let mut ground_walls = Vec::with_capacity(SIZE * SIZE * 14);
    for _ in 0..SIZE * SIZE {
        ground_walls.extend_from_slice(&BARE_GROUND_WALL);
    }

    let set_floor = |grid: &mut [u8], x: usize, y: usize, floor_id: u16| {
        let at = (x * SIZE + y) * 2;
        grid[at..at + 2].copy_from_slice(&floor_id.to_le_bytes());
    };
    let set_wall_west = |grid: &mut [u8], x: usize, y: usize, style: u16, pat: u16| {
        let c = (x * SIZE + y) * 14;
        grid[c] |= 1;
        grid[c + 2..c + 4].copy_from_slice(&style.to_le_bytes());
        grid[c + 6..c + 8].copy_from_slice(&pat.to_le_bytes());
        if x > 0 {
            let w = ((x - 1) * SIZE + y) * 14;
            grid[w] |= 4;
            grid[w + 12..w + 14].copy_from_slice(&pat.to_le_bytes());
        }
    };
    let set_wall_north = |grid: &mut [u8], x: usize, y: usize, style: u16, pat: u16| {
        let c = (x * SIZE + y) * 14;
        grid[c] |= 2;
        grid[c + 4..c + 6].copy_from_slice(&style.to_le_bytes());
        grid[c + 8..c + 10].copy_from_slice(&pat.to_le_bytes());
        if y > 0 {
            let n = (x * SIZE + (y - 1)) * 14;
            grid[n] |= 8;
            grid[n + 10..n + 12].copy_from_slice(&pat.to_le_bytes());
        }
    };

    let mut arch_value: i32 = 0;
    for room in &manifest.rooms {
        for x in room.x0..room.x1 {
            for y in room.y0..room.y1 {
                set_floor(&mut ground_floors, x, y, room.floor_id);
                arch_value += 10;
            }
        }
        if room.enclose_walls {
            for y in room.y0..room.y1 {
                set_wall_west(
                    &mut ground_walls,
                    room.x0,
                    y,
                    room.wall_style,
                    room.wall_pattern,
                );
                set_wall_west(
                    &mut ground_walls,
                    room.x1,
                    y,
                    room.wall_style,
                    room.wall_pattern,
                );
                arch_value += 70;
            }
            for x in room.x0..room.x1 {
                set_wall_north(
                    &mut ground_walls,
                    x,
                    room.y0,
                    room.wall_style,
                    room.wall_pattern,
                );
                set_wall_north(
                    &mut ground_walls,
                    x,
                    room.y1,
                    room.wall_style,
                    room.wall_pattern,
                );
                arch_value += 70;
            }
        }
    }

    let clear_wall_west = |grid: &mut [u8], x: usize, y: usize| {
        let c = (x * SIZE + y) * 14;
        grid[c] &= !1;
        if x > 0 {
            let w = ((x - 1) * SIZE + y) * 14;
            grid[w] &= !4;
        }
    };
    let clear_wall_north = |grid: &mut [u8], x: usize, y: usize| {
        let c = (x * SIZE + y) * 14;
        grid[c] &= !2;
        if y > 0 {
            let n = (x * SIZE + (y - 1)) * 14;
            grid[n] &= !8;
        }
    };

    // Gives an existing wall segment (the west or north edge of tile (x, y)) a style; false
    // when there is no wall there.
    let set_style = |grid: &mut [u8], x: usize, y: usize, side: DoorwaySide, style: u16| {
        let c = (x * SIZE + y) * 14;
        let (bit, at) = match side {
            DoorwaySide::West => (1, c + 2),
            DoorwaySide::North => (2, c + 4),
        };
        if grid[c] & bit == 0 {
            return false;
        }
        grid[at..at + 2].copy_from_slice(&style.to_le_bytes());
        true
    };

    // Who uses each wall segment (the west or north edge of a tile): a window may not share
    // one with a doorway or another window.
    let mut segments: BTreeMap<(usize, usize, DoorwaySide), String> = BTreeMap::new();
    let mut wall_placements = Vec::new();
    for dw in &manifest.doorways {
        segments
            .entry((dw.x, dw.y, dw.side))
            .or_insert_with(|| format!("[[doorway]] ({}, {})", dw.x, dw.y));
        match (dw.placement(), dw.side) {
            (Some(placement), side) => {
                // A doorway's object is a two-tile door: its lead tile, and
                // one more one tile on (south at facing 0), which stand on
                // either side of the wall once placed.
                let info = catalog.get(&placement.object_slug).ok_or_else(|| {
                    Error::new(format!(
                        "starter-house.toml references unknown object '{}'",
                        placement.object_slug
                    ))
                })?;
                let two_tile_door = match info.tiles.as_slice() {
                    [lead, far] | [far, lead] if lead.is_lead && !far.is_lead => {
                        let [dx, dy, dz] =
                            std::array::from_fn(|n| far.group[n].wrapping_sub(lead.group[n]));
                        [dx, dy, dz] == [0, 1, 0]
                    }
                    _ => false,
                };
                if !two_tile_door {
                    return Err(Error::new(format!(
                        "[[doorway]] ({}, {}) object '{}' is not a two-tile door (a lead tile \
                         and one more one tile on)",
                        dw.x, dw.y, placement.object_slug
                    )));
                }
                if !set_style(&mut ground_walls, dw.x, dw.y, side, DOORWAY_WALL_STYLE) {
                    return Err(Error::new(format!(
                        "[[doorway]] ({}, {}) with an object needs a wall on its {} side",
                        dw.x,
                        dw.y,
                        match side {
                            DoorwaySide::West => "west",
                            DoorwaySide::North => "north",
                        }
                    )));
                }
                wall_placements.push(placement);
            }
            (None, DoorwaySide::West) => clear_wall_west(&mut ground_walls, dw.x, dw.y),
            (None, DoorwaySide::North) => clear_wall_north(&mut ground_walls, dw.x, dw.y),
        }
    }

    // A window hangs on its tile against a wall in a window's style: a portal (object type 8)
    // that is a group of one lead tile.
    for window in &manifest.windows {
        let placement = window.placement();
        let info = catalog.get(&placement.object_slug).ok_or_else(|| {
            Error::new(format!(
                "starter-house.toml references unknown object '{}'",
                placement.object_slug
            ))
        })?;
        let one_lead_tile = matches!(info.tiles.as_slice(), [pane] if pane.is_lead);
        if !(info.is_multipart && info.object_type == PORTAL_OBJECT_TYPE && one_lead_tile) {
            return Err(Error::new(format!(
                "[[window]] ({}, {}) object '{}' is not a window (an object of type {} that is \
                 a group of one lead tile)",
                window.x, window.y, placement.object_slug, PORTAL_OBJECT_TYPE
            )));
        }
        let (x, y, side) = window.wall();
        let this = format!("[[window]] ({}, {})", window.x, window.y);
        if let Some(other) = segments.insert((x, y, side), this.clone()) {
            return Err(Error::new(format!(
                "{this} hangs on the wall {other} uses: one wall segment takes one window or \
                 doorway"
            )));
        }
        if !set_style(&mut ground_walls, x, y, side, WINDOW_WALL_STYLE) {
            return Err(Error::new(format!(
                "[[window]] ({}, {}) needs a wall on its {} side",
                window.x,
                window.y,
                window.side.name()
            )));
        }
        wall_placements.push(placement);
    }

    // 2. Build objt + ObjM + ground/upper object grids (Arry #3, #103).
    let mut ground_grid = vec![0u8; SIZE * SIZE * 2];
    let mut upper_grid = vec![0u8; SIZE * SIZE * 2];
    let mut type_entries: Vec<(u32, u16, u16, String)> = Vec::new(); // (guid, type_id, kind, name)
    let mut guid_to_type_id: BTreeMap<u32, u16> = BTreeMap::new();
    let mut next_type_id = 1u16;

    struct SavedInstancePlan {
        id: u16,
        type_id: u16,
        x: i32,
        y: i32,
        level: i32,
        direction: i16,
        attributes: usize,
        multipart: Option<([i32; 3], [i32; 3], i16)>, // (offset, group, parent)
        sim: Option<StarterSimSpec>,
    }

    let mut plans: Vec<SavedInstancePlan> = Vec::new();
    let mut next_obj_id = 1u16;
    let mut objects_value: i32 = 0;

    for pl in manifest.placements.iter().chain(&wall_placements) {
        let info = catalog.get(&pl.object_slug).ok_or_else(|| {
            Error::new(format!(
                "starter-house.toml references unknown object '{}'",
                pl.object_slug
            ))
        })?;
        if info.tiles.is_empty() {
            return Err(Error::new(format!(
                "object '{}' has no placeable tile definitions",
                pl.object_slug
            )));
        }
        objects_value += i32::from(info.price);
        let lead_group = info
            .tiles
            .iter()
            .find(|t| t.is_lead)
            .unwrap_or(&info.tiles[0])
            .group;
        let lead_id = next_obj_id;
        for tile in &info.tiles {
            let dx = tile.group[0].wrapping_sub(lead_group[0]);
            let dy = tile.group[1].wrapping_sub(lead_group[1]);
            let dz = tile.group[2].wrapping_sub(lead_group[2]);
            let (rx, ry) = match pl.direction & 7 {
                0 => (dx, dy),
                2 => (dy.wrapping_neg(), dx),
                4 => (dx.wrapping_neg(), dy.wrapping_neg()),
                6 => (dy, dx.wrapping_neg()),
                _ => (0, 0),
            };
            let tile_x = pl.x + rx;
            let tile_y = pl.y + ry;
            let tile_level = pl.level + dz;
            if !(0..64).contains(&tile_x)
                || !(0..64).contains(&tile_y)
                || !(1..=2).contains(&tile_level)
            {
                return Err(Error::new(format!(
                    "multi-tile placement '{}' tile '{}' at ({tile_x}, {tile_y}, L{tile_level}) outside lot bounds",
                    pl.object_slug, tile.name
                )));
            }
            let type_id = *guid_to_type_id.entry(tile.guid).or_insert_with(|| {
                let tid = next_type_id;
                next_type_id += 1;
                type_entries.push((tile.guid, tid, 4, tile.name.clone()));
                tid
            });
            let id = next_obj_id;
            next_obj_id += 1;
            let multipart = if info.is_multipart {
                let parent = if tile.is_lead { 0 } else { lead_id as i16 };
                Some(([rx, ry, dz], tile.group, parent))
            } else {
                None
            };
            plans.push(SavedInstancePlan {
                id,
                type_id,
                x: tile_x,
                y: tile_y,
                level: tile_level,
                direction: pl.direction,
                attributes: tile.attributes,
                multipart,
                sim: None,
            });
        }
    }

    for sim in &manifest.sims {
        let type_id = *guid_to_type_id.entry(sim.guid).or_insert_with(|| {
            let tid = next_type_id;
            next_type_id += 1;
            type_entries.push((sim.guid, tid, 2, sim.name.clone()));
            tid
        });
        let id = next_obj_id;
        next_obj_id += 1;
        plans.push(SavedInstancePlan {
            id,
            type_id,
            x: sim.x,
            y: sim.y,
            level: 1,
            direction: 0,
            attributes: 0,
            multipart: None,
            sim: Some(sim.clone()),
        });
    }

    // Link objects occupying the same (level, x, y) tile via slot[0] chaining and write
    // head IDs to Arry #3 (ground) and Arry #103 (upper).
    let mut next_on_tile: BTreeMap<u16, i16> = BTreeMap::new();
    let mut tile_head: BTreeMap<(i32, i32, i32), u16> = BTreeMap::new();
    for plan in plans.iter().rev() {
        let prev = tile_head
            .insert((plan.level, plan.x, plan.y), plan.id)
            .unwrap_or(0);
        next_on_tile.insert(plan.id, prev as i16);
    }
    for (&(level, x, y), &head_id) in &tile_head {
        let at = (x as usize * SIZE + y as usize) * 2;
        let grid = if level == 2 {
            &mut upper_grid
        } else {
            &mut ground_grid
        };
        grid[at..at + 2].copy_from_slice(&(head_id as i16).to_le_bytes());
    }

    // Encode objt #1.
    let mut objt = Vec::new();
    objt.extend_from_slice(&0u32.to_le_bytes());
    objt.extend_from_slice(&3u32.to_le_bytes());
    objt.extend_from_slice(b"tjbo");
    for (guid, type_id, kind, name) in &type_entries {
        objt.extend_from_slice(&guid.to_le_bytes());
        // Sentinel non-zero signatures (clean-room BHAVs default to revision 0 -> signature 0)
        // so initial lot load triggers `visit_objects` reset/Init and boots saved Sims onto Main.
        objt.extend_from_slice(&1u32.to_le_bytes()); // init_signature
        objt.extend_from_slice(&1u32.to_le_bytes()); // main_signature
        objt.extend_from_slice(&type_id.to_le_bytes());
        objt.extend_from_slice(&kind.to_le_bytes());
        write_padded_cstr(&mut objt, name)?;
        objt.extend_from_slice(&0u32.to_le_bytes()); // v3 extra
    }

    // Encode ObjM #1.
    let mut objm = Vec::new();
    objm.extend_from_slice(&0u32.to_le_bytes());
    objm.extend_from_slice(&HOUSE_VERSION.to_le_bytes());
    objm.extend_from_slice(b"MjbO");
    objm.push(1); // compressed field stream
    let mut reg = FieldWriter::new(objm.len());
    for plan in &plans {
        reg.u16(plan.id);
        reg.u16(plan.type_id);
    }
    reg.u16(0);
    objm.extend_from_slice(&reg.finish());

    for plan in &plans {
        let origin = objm.len() + 4;
        let mut fw = FieldWriter::new(origin);
        // footprint [min_y, min_x, max_y, max_x], position [x, y, level] in subtile units (16/tile).
        // Standing Sims have a 6-unit footprint (`sims-vm/src/placement.rs:786`); furniture uses 16.
        let px = plan.x * 16 + 8;
        let py = plan.y * 16 + 8;
        let half = if plan.sim.is_some() { 3 } else { 8 };
        fw.i32(py - half);
        fw.i32(px - half);
        fw.i32(py + half);
        fw.i32(px + half);
        fw.i32(px);
        fw.i32(py);
        fw.i32(plan.level);
        fw.i16(0); // unknown_short
        fw.i16(plan.attributes as i16);
        for _ in 0..plan.attributes {
            fw.i16(0);
        }
        for _ in 0..8 {
            fw.i16(0); // temps
        }
        for w_idx in 0..72usize {
            let val = match w_idx {
                1 => plan.direction,
                11 => plan.id as i16,
                14 => -1,
                29 => 1, // room 1
                67 => 5,
                _ => 0,
            };
            fw.i16(val);
        }
        fw.i16(0); // obsolete_word
        fw.i32(0); // stack frame count
        fw.i32(512); // stack_capacity_bytes
        fw.i32(-1); // relationship_flag
        fw.i32(0); // relationship count
        fw.i16(1); // slots count (slot 0 = tile chain)
        fw.i16(0);
        fw.i16(next_on_tile.get(&plan.id).copied().unwrap_or(0));
        fw.i16(0); // dynamic_sprites count
        if let Some((offset, group, parent)) = plan.multipart {
            for v in offset {
                fw.i32(v);
            }
            for v in group {
                fw.i32(v);
            }
            fw.i16(parent);
        }
        if let Some(sim) = &plan.sim {
            fw.i32(0); // animation_events
            fw.i32(0); // engaged
            for _ in 0..10 {
                fw.string("")?;
            }
            fw.i32(0); // accessories count
            for _ in 0..3 {
                fw.string("")?;
            }
            fw.i32(0); // routing_state
            for _ in 0..9 {
                fw.f32(0.0);
            }
            // current motives (16) and previous motives (16)
            let mut motives = [40.0f32; 16];
            motives[5] = 65.0; // energy
            motives[6] = 60.0; // comfort
            motives[7] = 55.0; // hunger
            motives[8] = 70.0; // hygiene
            motives[9] = 65.0; // bladder
            motives[13] = 50.0; // room
            motives[14] = 50.0; // social
            motives[15] = 50.0; // fun
            for m in motives {
                fw.f32(m);
            }
            for m in motives {
                fw.f32(m);
            }
            // 256 person_data words (version 0x49 >= 0x47)
            let pdata = build_person_data(sim, manifest.lot_number as i16);
            for w in pdata {
                fw.i16(w);
            }
            fw.i32(0); // routing_frames
            // active & last idle interactions
            write_idle_interaction(&mut fw);
            write_idle_interaction(&mut fw);
            fw.i32(0); // queue count
            fw.i32(0); // object_uses count
            fw.i32(0); // motive_deltas count
        }
        // The scheduler's registry word: flags in the high half, the
        // countdown in the low. Every object a saved house holds is
        // READY (flag 1; the Goth and Newbie houses save all of theirs
        // so), or the scheduler's pass (0x46d553) never runs it. The
        // countdown 0 runs it on the first tick. A word of 0 is also too
        // short a field for the reader, which then takes the registration
        // default (no flags, countdown -1).
        fw.i32(REGISTRY_READY);
        let record = fw.finish();
        let end = (objm.len() + 4 + record.len() - 12) as u32;
        objm.extend_from_slice(&end.to_le_bytes());
        objm.extend_from_slice(&record);
    }

    // 3. Build HOUS #0, HOUS #1, SIMI #1, FLRm #1, WALm #1, and all 14 ARRY chunks.
    let mut chunks = Vec::new();

    // HOUS #0 (HouseView)
    let mut hous0 = Vec::new();
    hous0.extend_from_slice(&0u32.to_le_bytes());
    hous0.extend_from_slice(&HOUSE_VERSION.to_le_bytes());
    hous0.extend_from_slice(b"SUOH");
    for _ in 0..4 {
        hous0.extend_from_slice(&0i32.to_le_bytes());
    }
    hous0.extend_from_slice(&manifest.camera_direction.to_le_bytes());
    hous0.extend_from_slice(&0i16.to_le_bytes());
    hous0.extend_from_slice(&0i16.to_le_bytes());
    hous0.extend_from_slice(&0u32.to_le_bytes());
    write_win1252_cstr(&mut hous0, &manifest.roof)?;
    chunks.push(ChunkData {
        tag: *b"HOUS",
        id: 0,
        flags: IFF_CONVERTED_FLAG,
        label: "House View".to_owned(),
        data: hous0,
    });

    // HOUS #1 (House model)
    let mut hous1 = Vec::new();
    hous1.extend_from_slice(&0u32.to_le_bytes());
    hous1.extend_from_slice(&HOUSE_VERSION.to_le_bytes());
    hous1.extend_from_slice(b"SUOH");
    write_padded_cstr(&mut hous1, &manifest.house_name)?;
    for _ in 0..12 {
        hous1.extend_from_slice(&0i32.to_le_bytes());
    }
    chunks.push(ChunkData {
        tag: *b"HOUS",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: manifest.house_name.clone(),
        data: hous1,
    });

    // SIMI #1 (Simulator)
    let mut simi = Vec::new();
    simi.extend_from_slice(&0u32.to_le_bytes());
    simi.extend_from_slice(&HOUSE_VERSION.to_le_bytes());
    simi.extend_from_slice(b"IMIS");
    let mut globals = [0i16; 64];
    globals[9] = 1; // family ID 1
    globals[10] = manifest.lot_number as i16;
    globals[13] = (manifest.funds % 10_000) as i16;
    globals[14] = (manifest.funds / 10_000) as i16;
    globals[15] = 1;
    globals[29] = 30;
    globals[30] = 1; // free will on
    for g in globals {
        simi.extend_from_slice(&g.to_le_bytes());
    }
    simi.extend_from_slice(&0u32.to_le_bytes()); // ticks
    simi.extend_from_slice(&0i16.to_le_bytes()); // scheduler_cursor
    simi.extend_from_slice(&manifest.funds.to_le_bytes());
    simi.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // lot_rng
    simi.extend_from_slice(&0x8765_4321u32.to_le_bytes()); // global_rng
    simi.extend_from_slice(&0i32.to_le_bytes()); // pending_funds
    simi.extend_from_slice(&(arch_value + objects_value).to_le_bytes()); // lot_value
    simi.extend_from_slice(&objects_value.to_le_bytes());
    simi.extend_from_slice(&arch_value.to_le_bytes());
    // Budget day 0 valid + 8 zero categories, days 1..6 empty.
    simi.extend_from_slice(&1i32.to_le_bytes());
    for _ in 0..8 {
        simi.extend_from_slice(&0i32.to_le_bytes());
    }
    for _ in 0..5 {
        simi.extend_from_slice(&0i32.to_le_bytes());
    }
    chunks.push(ChunkData {
        tag: *b"SIMI",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Simulator".to_owned(),
        data: simi,
    });

    // FLRm #1 & WALm #1
    let mut flrm = Vec::new();
    flrm.extend_from_slice(&0u32.to_le_bytes());
    flrm.extend_from_slice(&0u32.to_le_bytes());
    flrm.extend_from_slice(b"mRLF");
    flrm.extend_from_slice(&(surfaces.floor_specs.len() as u32).to_le_bytes());
    for f in &surfaces.floor_specs {
        write_padded_cstr(&mut flrm, &f.file_name.to_ascii_lowercase())?;
        flrm.extend_from_slice(&1u32.to_le_bytes());
        flrm.extend_from_slice(&f.saved_id.to_le_bytes());
        flrm.extend_from_slice(&1u16.to_le_bytes()); // local pattern 1
        let fallback = u32::from(f.primary_rgb[0])
            | (u32::from(f.primary_rgb[1]) << 8)
            | (u32::from(f.primary_rgb[2]) << 16);
        flrm.extend_from_slice(&fallback.to_le_bytes());
    }
    chunks.push(ChunkData {
        tag: *b"FLRm",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Floor Map".to_owned(),
        data: flrm,
    });

    let mut walm = Vec::new();
    walm.extend_from_slice(&0u32.to_le_bytes());
    walm.extend_from_slice(&0u32.to_le_bytes());
    walm.extend_from_slice(b"mLAW");
    walm.extend_from_slice(&(surfaces.wall_specs.len() as u32).to_le_bytes());
    for w in &surfaces.wall_specs {
        write_padded_cstr(&mut walm, &w.file_name.to_ascii_lowercase())?;
        walm.extend_from_slice(&1u32.to_le_bytes());
        walm.extend_from_slice(&w.saved_id.to_le_bytes());
        walm.extend_from_slice(&1u16.to_le_bytes()); // local pattern 1
        let fallback = u32::from(w.primary_rgb[0])
            | (u32::from(w.primary_rgb[1]) << 8)
            | (u32::from(w.primary_rgb[2]) << 16);
        walm.extend_from_slice(&fallback.to_le_bytes());
    }
    chunks.push(ChunkData {
        tag: *b"WALm",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Wall Map".to_owned(),
        data: walm,
    });

    // Arry chunks (all 14 arrays read by `sims_sim::load`, with native case-sensitive tags,
    // 4-byte height array #0, and dry 0xff pool/water arrays #9/#10).
    let dry_surface = vec![0xffu8; SIZE * SIZE];
    let arry_specs: &[(u16, usize, Option<&[u8]>)] = &[
        (0, 4, None),
        (4, 1, None),
        (11, 2, Some(&ground_floors)),
        (12, 14, Some(&ground_walls)),
        (3, 2, Some(&ground_grid)),
        (8, 1, None),
        (111, 2, None),
        (112, 14, None),
        (103, 2, Some(&upper_grid)),
        (108, 1, None),
        (6, 1, None),
        (7, 1, None),
        (9, 1, Some(&dry_surface)),
        (10, 1, Some(&dry_surface)),
    ];
    for &(id, stride, maybe_data) in arry_specs {
        let mut buf = Vec::with_capacity(20 + SIZE * SIZE * stride);
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(SIZE as u32).to_le_bytes());
        buf.extend_from_slice(&(SIZE as u32).to_le_bytes());
        buf.extend_from_slice(&(stride as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // encoding 0 (raw)
        match maybe_data {
            Some(bytes) => buf.extend_from_slice(bytes),
            None => buf.resize(20 + SIZE * SIZE * stride, 0),
        }
        chunks.push(ChunkData {
            tag: *b"Arry",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: format!("Array {id}"),
            data: buf,
        });
    }

    chunks.push(ChunkData {
        tag: *b"objt",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Object Types".to_owned(),
        data: objt,
    });
    chunks.push(ChunkData {
        tag: *b"ObjM",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Saved Objects".to_owned(),
        data: objm,
    });

    encode_iff_with_rsmp(&chunks)
}
