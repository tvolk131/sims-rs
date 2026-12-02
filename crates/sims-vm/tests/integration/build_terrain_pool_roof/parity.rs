//! Build Mode parity: locked and sloped tiles, fences, walls, floors, wallpaper and pools.

use super::*;

#[test]
fn build_parity_locked_tiles_sloped_fences_upper_perimeter_and_wall_object_blocking() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    prices.walls.insert(1, 10);
    let mut world = synthetic_world(20, 5000, 0);

    // 1. FLAG_LOCKED (0x20) blocks walls (including unlocked neighbors sharing the
    //    cardinal edge, `0x496e3a`), floors, and wallpaper (`0x4887a4`).
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] |= FLAG_LOCKED;
    assert!(!sims_vm::is_buildable_tile(&world, 5, 5, 1));
    assert!(!sims_vm::is_buildable_tile(&world, 5, 5, 2));
    assert!(
        !plan_wall_drag(
            &world,
            [5, 5],
            [6, 5],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid
    );
    assert!(
        !plan_wall_drag(
            &world,
            [6, 5],
            [6, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "locked cardinal neighbor must block shared WEST wall edge"
    );
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid
    );
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] &= !FLAG_LOCKED;

    // 2. Sloped terrain on level 1: standard walls refuse (`0x494efc`),
    //    while fences (`styles 2, 12, 13, 14`) succeed (`0x49533d..0x4953fe`).
    let tool_prices = ToolPrices::default();
    let raise = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Raise, &tool_prices);
    interp
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .unwrap();
    // Tile (10, 10) is now sloped (NW corner = 1, others = 0).
    let std_on_slope = plan_wall_drag(
        &world,
        [10, 10],
        [11, 10],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !std_on_slope.valid,
        "standard wall must refuse sloped ground"
    );
    // Standard wall on flat (11, 10) adjacent to sloped (10, 10) along WEST edge
    // must also refuse because both sides must be flat at equal elevation (`0x494efc`).
    let std_adjacent_slope = plan_wall_drag(
        &world,
        [11, 10],
        [11, 11],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !std_adjacent_slope.valid,
        "standard wall adjacent to sloped tile must refuse"
    );
    let fence_on_slope = plan_wall_drag(
        &world,
        [10, 10],
        [11, 10],
        1,
        WallStyle::WhitePicket,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        fence_on_slope.valid,
        "level-1 fence must allow sloped terrain"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &fence_on_slope)
            .unwrap()
            .is_some()
    );

    // 3. Level-2 cardinal walls on East/South perimeter edges of an upper-story
    //    room must be allowed (`0x49543f..0x4954b9`).
    let room_box = plan_wall_drag(
        &world,
        [4, 4],
        [7, 7],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &room_box)
        .unwrap()
        .unwrap();
    // Room covers tiles x=4..=6, y=4..=6, so level-2 perimeter East wall lives on
    // tile (7, 4..=6) WALL_WEST and South wall lives on tile (4..=6, 7) WALL_NORTH!
    let l2_east = plan_wall_drag(
        &world,
        [7, 4],
        [7, 7],
        2,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        l2_east.valid,
        "level-2 East perimeter wall must be supported by adjacent indoor tile"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &l2_east)
            .unwrap()
            .is_some()
    );
    let l2_south = plan_wall_drag(
        &world,
        [4, 7],
        [7, 7],
        2,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        l2_south.valid,
        "level-2 South perimeter wall must be supported by adjacent indoor tile"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &l2_south)
            .unwrap()
            .is_some()
    );

    // 4. Diagonal wall blocked by ANY non-cursor furniture object (`0x495543..0x495578`).
    place_dummy_object(&mut world, 101, [14, 14], 1);
    let diag_blocked = plan_wall_drag(
        &world,
        [14, 14],
        [15, 15],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !diag_blocked.valid,
        "non-person furniture object must block diagonal wall across its tile"
    );

    // 5. Cardinal wall blocked by object `data[13]` forbid bits (`0x100..=0x800`,
    //    `0x4955bb..0x4957a7`) on both sides of the edge across rotations.
    place_dummy_object(&mut world, 102, [14, 6], 1);
    // Facing 0 (North), forbid local NORTH (`0x0100`) -> blocks WALL_NORTH on (14, 6).
    world.objects.get_mut(&102).unwrap().data[1] = 0;
    world.objects.get_mut(&102).unwrap().data[13] = 0x0100;
    let north_blocked = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !north_blocked.valid,
        "object with 0x100 forbid bit facing 0 must block North wall"
    );
    // Rotating object to facing 4 (South, +180°) rotates local NORTH to world SOUTH,
    // so world WALL_NORTH on (14, 6) is now allowed while WALL_NORTH on (14, 7)
    // (which is SOUTH of (14, 6)) is blocked!
    world.objects.get_mut(&102).unwrap().data[1] = 4;
    let north_allowed = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        north_allowed.valid,
        "rotated object must allow opposite North edge"
    );
    let south_blocked = plan_wall_drag(
        &world,
        [14, 7],
        [15, 7],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !south_blocked.valid,
        "rotated object must block its South edge (`(14, 7) WALL_NORTH`)"
    );

    // 6. In-use object (`data[62] > 0`, `0x496ea8..0x496f4b`) AND multipart
    //    sibling in-use (`0x496ee0..0x496eff`) block adjacent cardinal walls.
    world.objects.get_mut(&102).unwrap().data[13] = 0;
    world.objects.get_mut(&102).unwrap().data[62] = 1;
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "in-use object (data[62] > 0) must block adjacent cardinal wall"
    );
    world.objects.get_mut(&102).unwrap().data[62] = 0;
    // Place a multipart sibling on a THIRD tile (14, 8) and mark the sibling in use.
    place_dummy_object(&mut world, 103, [14, 8], 1);
    world.objects.get_mut(&102).unwrap().multipart =
        Some(Box::new(sims_formats::saved_objects::Multipart {
            offset: [0, 0, 0],
            group: [0, 0, 0],
            parent: 102,
        }));
    world.objects.get_mut(&103).unwrap().multipart =
        Some(Box::new(sims_formats::saved_objects::Multipart {
            offset: [0, 2, 0],
            group: [0, 0, 0],
            parent: 102,
        }));
    world.objects.get_mut(&103).unwrap().data[62] = 1;
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "in-use multipart sibling on a third tile must block cardinal wall (`0x496ee0`)"
    );
    world.objects.get_mut(&103).unwrap().data[62] = 0;
    assert!(
        plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "clearing in-use count allows adjacent cardinal wall again"
    );

    // 7. Lot-border neighbor bounds (`0x496dcb..0x496dee`): cardinal wall at
    //    `x == 1` (`WALL_WEST`) or `y == 1` (`WALL_NORTH`) has neighbor at `0`
    //    (outside editable bounds) and must refuse even if tile 0 is unlocked.
    assert!(
        !plan_wall_drag(
            &world,
            [1, 5],
            [1, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "WEST wall at x == 1 must refuse because neighbor x == 0 is out of editable bounds"
    );
    assert!(
        !plan_wall_drag(
            &world,
            [5, 1],
            [6, 1],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "NORTH wall at y == 1 must refuse because neighbor y == 0 is out of editable bounds"
    );

    // 8. Upper-level standard wall refuses sloped owner even when cardinal
    //    neighbor is flat and has upper support (`0x49533d..0x495364`).
    //    Raise corner (7, 4) -> wait: raise a separate flat room on (4..6, 14..16)
    //    and slope tile (6, 14) on the East perimeter.
    let slope_room = plan_wall_drag(
        &world,
        [4, 14],
        [6, 16],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &slope_room)
        .unwrap()
        .unwrap();
    // Slope outer NE corner of tile (6, 14) (`Arry 0` corner index 2 = NE of (6, 14),
    // shared with NW of (7, 14)) so tile (6, 14) (East perimeter) is sloped while
    // interior tile (5, 14) remains flat and supported!
    world.arrays.get_mut(&0).unwrap().data[cell(6, 14) * 4 + 2] = 1;
    world.arrays.get_mut(&0).unwrap().data[cell(7, 14) * 4 + 1] = 1;
    assert!(
        !plan_wall_drag(
            &world,
            [6, 14],
            [6, 15],
            2,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "upper-level standard wall on sloped owner must refuse (`0x49533d`)"
    );

    // 9. Cardinal wall demolition refuses when an ordinary non-portal object
    //    on either side requires that edge (`0x49512f..0x49531c`), and live
    //    `build_commit_wall` rejects stale demolition plans after a lock or
    //    wall-dependent object appears.
    let demo_wall = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &demo_wall)
        .unwrap()
        .unwrap();
    // Pre-plan a valid demolition BEFORE placing a wall-requiring object.
    let stale_demo = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
    );
    assert!(stale_demo.valid);
    // Ordinary non-portal object 102 on (14, 6) facing North (`0`) requiring North wall (`0x0001`).
    world.objects.get_mut(&102).unwrap().data[1] = 0;
    world.objects.get_mut(&102).unwrap().data[13] = 0x0001;
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Demolish,
            &prices
        )
        .valid,
        "cardinal wall demolition must refuse when ordinary furniture requires that edge"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &stale_demo)
            .unwrap()
            .is_none(),
        "live build_commit_wall must reject stale demolition after wall-requiring object appears"
    );
    assert!(
        world.objects.contains_key(&102),
        "refused demolition must NOT sell ordinary furniture"
    );
    world.objects.get_mut(&102).unwrap().data[13] = 0;
    // Locking the tile must also reject the stale demolition plan on live commit.
    world.arrays.get_mut(&8).unwrap().data[cell(14, 6)] |= FLAG_LOCKED;
    assert!(
        interp
            .build_commit_wall(&mut world, &stale_demo)
            .unwrap()
            .is_none(),
        "live build_commit_wall must reject stale demolition after tile becomes locked"
    );
    world.arrays.get_mut(&8).unwrap().data[cell(14, 6)] &= !FLAG_LOCKED;

    // 10. Portal demolition CanDelete preflight (`0x49511f..0x49512d` -> `0x435457`):
    //     An idle, undeletable portal (`data[43] & 0x08 == 0`) on the owning tile
    //     refuses demolition even if it is attached to a perpendicular edge, AND
    //     a stale demolition plan whose planned portal moved to another wall is
    //     rejected on live commit (`live_removed != planned_removed`).
    place_dummy_object(&mut world, 104, [14, 6], 1);
    world.objects.get_mut(&104).unwrap().guid = 0x1234_5679;
    world.objects.get_mut(&104).unwrap().portal = Some(Vec::new());
    world.objects.get_mut(&104).unwrap().data[13] = 0x0008; // requires WEST, not NORTH
    world.objects.get_mut(&104).unwrap().data[43] = 0; // NOT deletable!
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Demolish,
            &prices
        )
        .valid,
        "idle undeletable portal on owning tile must block cardinal wall demolition (`0x49511f`)"
    );
    // Make portal 104 deletable and require NORTH (`0x0001`), plan demolition
    // (putting 104 in `removed_objects`), then move 104 to a different tile!
    world.objects.get_mut(&104).unwrap().data[43] = 0x0008;
    world.objects.get_mut(&104).unwrap().data[13] = 0x0001;
    // A portal's put gives its wall a portal style (`0x463159`); the wall
    // tool sells only under one (`0x4960af..0x4960cc`).
    let north_style = cell(14, 6) * 14 + 4;
    world.arrays.get_mut(&2).unwrap().data[north_style..north_style + 2]
        .copy_from_slice(&3u16.to_le_bytes());
    let portal_demo = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
    );
    assert!(portal_demo.valid && portal_demo.removed_objects == vec![104]);
    remove_dummy_object(&mut world, 104);
    place_dummy_object(&mut world, 104, [16, 16], 1);
    world.objects.get_mut(&104).unwrap().guid = 0x1234_5679;
    world.objects.get_mut(&104).unwrap().portal = Some(Vec::new());
    world.objects.get_mut(&104).unwrap().data[43] = 0x0008;
    assert!(
        interp
            .build_commit_wall(&mut world, &portal_demo)
            .unwrap()
            .is_none(),
        "stale demolition plan must be rejected when a planned portal has since moved"
    );
    assert!(
        world.objects.contains_key(&104),
        "rejected stale demolition must not sell moved portal 104"
    );
}

#[test]
fn build_parity_floor_object_flags_split_removal_exterior_wallpaper_and_pool_swimmer() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    prices.walls.insert(1, 10);
    let tool_prices = ToolPrices::default();
    let mut world = synthetic_world(20, 5000, 0);

    // 1. Floor lay/remove object `data[42]` guards (`0x488d18`, `0x489007`, `0x43f379`).
    //    `cTileObjectIterator` visits BOTH root and slot-contained objects (`data[2] != 0`).
    place_dummy_object(&mut world, 201, [5, 5], 1);
    world.objects.get_mut(&201).unwrap().data[42] = 0x0002; // bare ground only, no 0x0001
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid,
        "object lacking data[42] & 0x0001 must block laying floor"
    );
    // Allow floor lay (`0x0001`), forbid floor remove (`!0x0002`).
    world.objects.get_mut(&201).unwrap().data[42] = 0x0001;
    // A slot-linked surface child with `data[42] == 0` MUST block (`Cursor::on_tile`
    // follows `parent.slots[1]`, `0x43f379`), even when its own position is on
    // another tile!
    place_slot_child_object(&mut world, 202, 201, [9, 9], 1);
    world.objects.get_mut(&202).unwrap().data[42] = 0;
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid,
        "contained slot child lacking data[42] & 0x0001 must block floor lay (`0x43f379`)"
    );
    world.objects.get_mut(&202).unwrap().data[42] = 0x0003;
    let lay_ok = plan_floor_edit(
        &world,
        [5, 5],
        [5, 5],
        1,
        1,
        FloorDragMode::Lay,
        &prices,
        None,
    );
    assert!(lay_ok.valid);
    interp
        .build_commit_floor(&mut world, &lay_ok)
        .unwrap()
        .unwrap();
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid,
        "object lacking data[42] & 0x0002 must block whole-tile floor removal on level 1"
    );
    // Native `0x488d18`: whole-tile removal ALSO requires `0x0001` (`CanLayFloor`),
    // so an object carrying ONLY `0x0002` must refuse whole-tile removal!
    world.objects.get_mut(&201).unwrap().data[42] = 0x0002;
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid,
        "object with only 0x0002 (lacking 0x0001) must refuse whole-tile floor removal (`0x488d18`)"
    );
    world.objects.get_mut(&201).unwrap().data[42] = 0x0003;

    // Build a 2x2 room so level 2 has support at (4, 4), lay L2 floor, and test `0x0200`.
    let room_box = plan_wall_drag(
        &world,
        [4, 4],
        [6, 6],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &room_box)
        .unwrap()
        .unwrap();
    let l2_lay = plan_floor_edit(
        &world,
        [4, 4],
        [4, 4],
        2,
        1,
        FloorDragMode::Lay,
        &prices,
        None,
    );
    interp
        .build_commit_floor(&mut world, &l2_lay)
        .unwrap()
        .unwrap();
    place_dummy_object(&mut world, 203, [4, 4], 2);
    world.objects.get_mut(&203).unwrap().data[42] = 0x0003; // L1 remove ok, but NO 0x0200!
    assert!(
        !plan_floor_edit(
            &world,
            [4, 4],
            [4, 4],
            2,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid,
        "level-2 object lacking data[42] & 0x0200 must block removing upper floor"
    );
    world.objects.get_mut(&203).unwrap().data[42] = 0x0203;
    assert!(
        plan_floor_edit(
            &world,
            [4, 4],
            [4, 4],
            2,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid
    );

    // 2. Split-diagonal half removal yields `$0` refund (`0x488e2f`) AND bypasses
    //    `CanRemoveFloor` (`0x0002`), requiring only `CanLayFloor` (`0x0001`).
    let diag = plan_wall_drag(
        &world,
        [10, 4],
        [11, 5],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &diag)
        .unwrap()
        .unwrap();
    let split_lay = plan_floor_edit(
        &world,
        [10, 4],
        [10, 4],
        1,
        1,
        FloorDragMode::Lay,
        &prices,
        Some(0),
    );
    assert!(split_lay.valid && split_lay.net_cost == 5);
    interp
        .build_commit_floor(&mut world, &split_lay)
        .unwrap()
        .unwrap();
    place_dummy_object(&mut world, 204, [10, 4], 1);
    world.objects.get_mut(&204).unwrap().data[42] = 0x0001; // ONLY 0x0001, no 0x0002
    let split_rem = plan_floor_edit(
        &world,
        [10, 4],
        [10, 4],
        1,
        0,
        FloorDragMode::Remove,
        &prices,
        Some(0),
    );
    assert!(
        split_rem.valid,
        "split-half removal with 0x0001-only object must succeed (`0x488d18` -> `0x488e2f`)"
    );
    assert_eq!(
        split_rem.net_cost, 0,
        "1.91 split-half floor removal (`0x488e2f`) yields $0 refund"
    );
    assert!(
        interp
            .build_commit_floor(&mut world, &split_rem)
            .unwrap()
            .is_some()
    );
    remove_dummy_object(&mut world, 204);

    // 3. Exterior `Shift` room-fill wallpaper (`0x48a933..0x48ad67`) paints ALL
    //    exterior faces of the 2x2 room (8 faces) plus both faces of the
    //    freestanding outdoor diagonal (2 faces) = 10 faces, skipping fences!
    let ext_face = sims_vm::WallFace {
        tile: [4, 3],
        bit: sims_vm::WALL_SOUTH,
        side: 0,
    };
    let ext_fill = sims_vm::plan_wallpaper_edit(
        &world,
        &[ext_face],
        1,
        1,
        sims_vm::WallpaperDragMode::RoomFillApply,
        &prices,
    );
    assert!(ext_fill.valid && ext_fill.affordable);
    assert_eq!(
        ext_fill.net_cost,
        10 * 10,
        "Shift-clicking an exterior wall must wallpaper all exterior room faces"
    );

    // 3A. Shift floor room-fill on a room containing a freestanding diagonal
    //     (both triangles in the same room -> no `rooms.halves` entry) MUST emit
    //     split-half `wall_changes` (`SPLIT_FLOOR_ID = 255`) rather than a raw
    //     whole-tile floor diff!
    let free_room = plan_wall_drag(
        &world,
        [14, 4],
        [17, 7],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &free_room)
        .unwrap()
        .unwrap();
    let free_diag = plan_wall_drag(
        &world,
        [15, 5],
        [16, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &free_diag)
        .unwrap()
        .unwrap();
    assert!(
        !world.rooms.halves.contains_key(&[1, 15, 5]),
        "freestanding diagonal inside one room has no split record in rooms.halves"
    );
    let free_shift_floor = plan_floor_edit(
        &world,
        [14, 4],
        [14, 4],
        1,
        1,
        FloorDragMode::RoomFillLay,
        &prices,
        None,
    );
    assert!(free_shift_floor.valid);
    assert!(
        !free_shift_floor.wall_changes.is_empty(),
        "Shift floor fill over freestanding diagonal must record split-half wall_changes"
    );
    assert!(
        free_shift_floor
            .floor_changes
            .iter()
            .any(|&(idx, _, after)| idx == cell(15, 5) && after == sims_vm::SPLIT_FLOOR_ID),
        "freestanding diagonal tile must receive SPLIT_FLOOR_ID (255)"
    );

    // 3B. Enclosing diagonal wall (`0x48ab9c..0x48ac42`): construct a chamfered
    //     2x2 room covering (7,7), (8,7), (7,8) with `WALL_DESCENDING` on (8,8)
    //     (`[9,8]->[8,9]`). NW triangle (`triangle == 4`, geometric `side == 0`)
    //     is INDOORS and SE triangle (`triangle == 2`, geometric `side == 1`) is
    //     OUTDOORS. Outdoor flood reaches SE (`triangle == 2`) FIRST, so
    //     `rooms.halves[0]` is geometric side 1 while `rooms.halves[1]` is side 0!
    for (a, b) in [
        ([7, 7], [9, 7]),
        ([7, 7], [7, 9]),
        ([9, 7], [9, 8]),
        ([7, 9], [8, 9]),
        ([9, 8], [8, 9]),
    ] {
        let seg = plan_wall_drag(
            &world,
            a,
            b,
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
        );
        interp.build_commit_wall(&mut world, &seg).unwrap().unwrap();
    }
    let halves = world.rooms.halves[&[1, 8, 8]];
    assert_eq!(
        halves[0].triangle, 2,
        "outdoor flood must populate halves[0] with SE triangle 2 (geometric side 1)"
    );
    assert_eq!(
        halves[1].triangle, 4,
        "indoor room must populate halves[1] with NW triangle 4 (geometric side 0)"
    );
    // Shift-clicking geometric side 0 (NW interior) must paint ONLY the 7 interior
    // faces of the chamfered room, including DESCENDING side 0 and NOT side 1!
    let inner_diag_fill = sims_vm::plan_wallpaper_edit(
        &world,
        &[sims_vm::WallFace {
            tile: [8, 8],
            bit: sims_vm::WALL_DESCENDING,
            side: 0,
        }],
        1,
        1,
        sims_vm::WallpaperDragMode::RoomFillApply,
        &prices,
    );
    assert!(inner_diag_fill.valid);
    assert_eq!(
        inner_diag_fill.changed_faces.len(),
        7,
        "Shift-clicking interior geometric side 0 must fill only the 7 interior chamfered faces"
    );
    assert!(
        inner_diag_fill.changed_faces.contains(&sims_vm::WallFace {
            tile: [8, 8],
            bit: sims_vm::WALL_DESCENDING,
            side: 0,
        }),
        "interior fill must paint geometric side 0, not side 1"
    );
    assert!(
        !inner_diag_fill.changed_faces.contains(&sims_vm::WallFace {
            tile: [8, 8],
            bit: sims_vm::WALL_DESCENDING,
            side: 1,
        }),
        "interior fill must not paint exterior geometric side 1"
    );

    // 4. Pool demolition refused when ANY registered person (`world.people`) is
    //    assigned to that pool room (`0x49000b..0x490085`), enforced on BOTH
    //    planning and live `build_commit_pool`!
    let pool = plan_pool_edit(&world, [12, 12], [13, 13], PoolMode::Dig, &tool_prices);
    interp
        .build_commit_pool(&mut world, &pool)
        .unwrap()
        .unwrap();
    let pool_room_id = world.rooms.map[0][cell(12, 12)];
    assert!(world.rooms.rooms[&pool_room_id].pool);
    // Pre-plan a valid demolition BEFORE the swimmer enters the pool room.
    let stale_demo = plan_pool_edit(&world, [13, 13], [13, 13], PoolMode::Demolish, &tool_prices);
    assert!(stale_demo.valid && stale_demo.net_cost == -60);

    place_dummy_object(&mut world, 300, [12, 12], 1);
    let swimmer = world.objects.get_mut(&300).unwrap();
    let empty_interaction = sims_formats::saved_objects::Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: 0,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    swimmer.person = Some(Box::new(sims_formats::saved_objects::Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: vec![0; 90],
        routing_frames: 0,
        active: empty_interaction.clone(),
        last: empty_interaction,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }));
    swimmer.data[29] = pool_room_id;
    world.people.push(300);
    // Try demolishing tile (13, 13) — swimmer is on (12, 12) in the SAME pool room!
    let demo_blocked = plan_pool_edit(&world, [13, 13], [13, 13], PoolMode::Demolish, &tool_prices);
    assert!(
        !demo_blocked.valid,
        "pool demolition planner must refuse while a registered Sim is in the pool room"
    );
    assert!(
        interp
            .build_commit_pool(&mut world, &stale_demo)
            .unwrap()
            .is_none(),
        "live build_commit_pool must refuse stale demolition once a swimmer enters the pool"
    );
    // Once swimmer leaves the pool room, demolition planning & commit succeed.
    world.objects.get_mut(&300).unwrap().data[29] = 0;
    let demo_ok = plan_pool_edit(&world, [13, 13], [13, 13], PoolMode::Demolish, &tool_prices);
    assert!(demo_ok.valid && demo_ok.net_cost == -60);
    assert!(
        interp
            .build_commit_pool(&mut world, &demo_ok)
            .unwrap()
            .is_some()
    );
}
