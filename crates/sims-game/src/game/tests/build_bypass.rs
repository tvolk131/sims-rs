//! The Build tools plan through the lot (`Lot::plan_*`), with its
//! definitions and its placement bypass (`0x4887a4` returns 1 under
//! `0x6e4ad4`, the port's `move_objects`), which co-op masks off
//! (`Lot::placement_bypass`). Pool removal refuses only a pool fixture
//! (master build type 7, `0x4900c4..0x4900cc`).

use super::ui_sounds::{build_at, heard, later, names, raisable};
use super::wall_sale::on_the_lot;
use super::*;

/// The lot's object grid (`Arry 3`), two bytes a tile.
const OBJECT_GRID: u16 = 3;
/// The OBJD word with the Build Mode type (`0x4900c4`).
const BUILD_MODE_TYPE: usize = 69;

/// The index of tile `[x, y]` in a lot array.
fn cell([x, y]: [i32; 2]) -> usize {
    usize::try_from(x).expect("x") * sims_render::lot::FULL + usize::try_from(y).expect("y")
}

/// The ground-floor floor and wall cells of tiles `v` and `v + [0, 1]`,
/// and whether `v` is pool or water: what a Build edit next to `v` changes.
fn ground(game: &Game, v: [i32; 2]) -> Vec<u8> {
    let world = game.lot.world();
    let mut cells = Vec::new();
    for at in [v, [v[0], v[1] + 1]] {
        let i = cell(at);
        for (array, width) in [
            (sims_sim::load::FLOORS[0], 2),
            (sims_sim::load::WALLS[0], 14),
        ] {
            cells.extend_from_slice(&world.arrays[&array].data[i * width..(i + 1) * width]);
        }
    }
    let [x, y] = v.map(|n| usize::try_from(n).expect("tile"));
    cells.push(u8::from(sims_vm::is_pool_tile(world, x, y)));
    cells.push(u8::from(sims_vm::is_water_tile(world, x, y)));
    cells
}

/// Locks tile `v` (`Arry 8` bit `0x20`).
#[track_caller]
fn lock(game: &mut Game, v: [i32; 2]) {
    patch_world(game, |world| {
        world.arrays.get_mut(&8).expect("Arry 8").data[cell(v)] |= sims_vm::FLAG_LOCKED;
    });
}

/// Starts `game` hosting a co-op session alone on `mesh`, in Build Mode
/// (the mode change goes through the session).
#[track_caller]
fn host_in_build_mode(game: &mut Game, mesh: &sims_net::MemoryMesh) {
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(mesh.add_node("mem://build-bypass-host")),
        sims_net::ManifestDigest([0x21; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    game.set_mode(Mode::Build);
    for _ in 0..10 {
        if game.mode() == Mode::Build {
            break;
        }
        let _ = mesh.step_n(4);
        game.coop_pump(true, true).expect("host pump");
    }
    assert_eq!(game.mode(), Mode::Build);
}

/// A screen point near where the camera draws lot point `fine` (level 1)
/// that unprojects to exactly `fine`.
#[track_caller]
fn point_on(game: &Game, fine: [i32; 2]) -> [i32; 2] {
    let at =
        super::super::camera::lot_point(&game.view.camera, &game.lot_shape, [fine[0], fine[1], 1]);
    let at = [at[0] + pick::ORIGIN_COLUMN, at[1]];
    (-12..=12)
        .flat_map(|dy| (-12..=12).map(move |dx| [at[0] + dx, at[1] + dy]))
        .find(|&p| game.unproject_build_fine(p) == fine)
        .unwrap_or_else(|| panic!("a screen point on lot point {fine:?}"))
}

/// The Build drag, as a press or a move leaves it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// No drag: the press was refused.
    Refused,
    /// A drag with no plan yet (the Wall press plans at the first move).
    Started,
    /// A drag whose plan is valid or not.
    Planned(bool),
}

fn drag_state(game: &Game) -> Drag {
    let valid = match &game.build_drag {
        None => return Drag::Refused,
        Some(BuildDrag::Wall { plan, .. }) => plan.as_ref().map(|p| p.valid),
        Some(BuildDrag::Floor { plan, .. }) => plan.as_ref().map(|p| p.valid),
        Some(BuildDrag::Pool { plan, .. }) => plan.as_ref().map(|p| p.valid),
        Some(BuildDrag::Water { plan, .. }) => plan.as_ref().map(|p| p.valid),
        Some(other) => panic!("not a wall or land drag: {other:?}"),
    };
    valid.map_or(Drag::Started, Drag::Planned)
}

/// A Build tool's drag over the locked tile.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Edit {
    Wall,
    Floor,
    Pool,
    Water,
}

impl Edit {
    /// Selects the tool with the camera on `v`, and the drag's two lot
    /// points: the other tools on tile `v` alone; a wall pressed three
    /// quarters into tile `v`, so the press's own gate reads the locked
    /// tile while its corner (`v + [1, 1]`, whose own tile is open) passes
    /// the corner check, and dragged two tiles back along x, past `v`.
    fn select(self, game: &mut Game, v: [i32; 2]) -> ([i32; 2], [i32; 2]) {
        let tool = match self {
            Edit::Wall => BuildTool::Wall,
            Edit::Floor => BuildTool::Floor,
            Edit::Pool | Edit::Water => BuildTool::Water,
        };
        let _ = build_at(game, tool, v.map(|n| n * 16 + 8));
        game.hud.build_state.water_subtool = match self {
            Edit::Water => WaterSubtool::Water,
            _ => WaterSubtool::Pool,
        };
        match self {
            Edit::Wall => (
                v.map(|n| n * 16 + 12),
                [(v[0] - 1) * 16 + 4, (v[1] + 1) * 16 + 4],
            ),
            _ => (v.map(|n| n * 16 + 8), v.map(|n| n * 16 + 8)),
        }
    }

    /// The drag over the locked tile without the bypass: the Wall, Pool
    /// and Water presses refuse it (`0x48af8b..0x48afc4`, and the
    /// validators `0x48fa7b` and `0x498310`);
    /// the Floor press starts a drag whose plan is refused (`0x488850`).
    fn refused(self) -> [Drag; 2] {
        match self {
            Edit::Floor => [Drag::Planned(false); 2],
            Edit::Wall | Edit::Pool | Edit::Water => [Drag::Refused; 2],
        }
    }

    /// The drag with the bypass: planned (the Wall at its first move).
    fn bypassed(self) -> [Drag; 2] {
        match self {
            Edit::Wall => [Drag::Started, Drag::Planned(true)],
            Edit::Floor | Edit::Pool | Edit::Water => [Drag::Planned(true); 2],
        }
    }

    /// Whether tile `v` is dug, for the Pool and Water tools.
    fn dug(self, game: &Game, v: [i32; 2]) -> Option<bool> {
        let world = game.lot.world();
        let [x, y] = v.map(|n| usize::try_from(n).expect("tile"));
        match self {
            Edit::Pool => Some(sims_vm::is_pool_tile(world, x, y)),
            Edit::Water => Some(sims_vm::is_water_tile(world, x, y)),
            Edit::Wall | Edit::Floor => None,
        }
    }
}

/// Presses at `from` and moves to `to`: the drag after the press and
/// after the move.
fn press_and_move(game: &mut Game, from: [i32; 2], to: [i32; 2]) -> [Drag; 2] {
    let press = point_on(game, from);
    let end = point_on(game, to);
    let _ = game.press_build(press);
    let pressed = drag_state(game);
    let _ = game.hover_build(end);
    [pressed, drag_state(game)]
}

/// The Wall, Floor, Pool and Water tools refuse a drag over a locked tile
/// (`0x496cd6`, `0x4886ed`, `0x48fbaf`, `0x498444`); with `move_objects`
/// on, the lot's planners plan it and the release commits it; with a co-op
/// session attached, the bypass is masked off and the drag is refused
/// again, though the flag stays on. The Wall press's own gate
/// (`0x48af8b..0x48afc4`) takes the same masked bypass.
#[test]
fn a_locked_tile_takes_the_masked_bypass_in_each_build_drag() {
    for edit in [Edit::Wall, Edit::Floor, Edit::Pool, Edit::Water] {
        let mut game = open_pack_drawn();
        let v = raisable(&game);
        lock(&mut game, v);
        let (from, to) = edit.select(&mut game, v);
        let release = point_on(&game, to);
        later(&mut game, 1_000);

        // Strict: refused, and the release commits nothing.
        let funds = game.lot.world().budget.funds;
        let before = ground(&game, v);
        assert_eq!(
            press_and_move(&mut game, from, to),
            edit.refused(),
            "{edit:?}: strict"
        );
        let _ = game.release_build(release);
        assert_eq!(game.lot.world().budget.funds, funds, "{edit:?}: strict");
        assert_eq!(ground(&game, v), before, "{edit:?}: strict");

        // The bypass: planned and committed.
        game.lot.set_move_objects(true);
        later(&mut game, 1_000);
        assert_eq!(
            press_and_move(&mut game, from, to),
            edit.bypassed(),
            "{edit:?}: bypassed"
        );
        let _ = game.release_build(release);
        assert!(
            game.lot.world().budget.funds < funds,
            "{edit:?}: the bypassed edit is bought"
        );
        assert_ne!(ground(&game, v), before, "{edit:?}: bypassed");
        assert_ne!(edit.dug(&game, v), Some(false), "{edit:?}: bypassed");

        // Co-op masks the bypass off: the same drag on a fresh lot is
        // refused at the press and as it moves.
        let mut game = open_pack_drawn();
        lock(&mut game, v);
        let mesh = sims_net::MemoryMesh::new(2_121);
        host_in_build_mode(&mut game, &mesh);
        game.lot.set_move_objects(true);
        assert!(game.lot.move_objects() && !game.lot.placement_bypass());
        let _ = edit.select(&mut game, v);
        later(&mut game, 1_000);
        assert_eq!(
            press_and_move(&mut game, from, to),
            edit.refused(),
            "{edit:?}: co-op"
        );
    }
}

/// The installed family lot (the one `sims-vm`'s wall sale tests use),
/// at 800 by 600, or None without an install.
fn installed_lot() -> Option<Game> {
    let install = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let mut game = Game::open(&Options {
        house: goth_house(&install),
        install,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("the installed family lot");
    game.resize([800, 600]);
    Some(game)
}

/// The installed family lot in Build Mode with the Wall tool, the view in rotation
/// 0, and windows 72 and 73 undeletable (their deletable flag, object
/// data 43 bit 3, cleared), or None without an install.
fn installed_lot_with_undeletable_windows(coop: Option<&sims_net::MemoryMesh>) -> Option<Game> {
    let mut game = installed_lot()?;
    patch_world(&mut game, |world| {
        for id in [72, 73] {
            world.objects.get_mut(&id).expect("window").data[43] &= !0x0008;
        }
    });
    match coop {
        Some(mesh) => host_in_build_mode(&mut game, mesh),
        None => game.set_mode(Mode::Build),
    }
    game.view.camera.rotation = 0;
    game.lot.set_view_rotation(0);
    let _ = build_at(&mut game, BuildTool::Wall, [26 * 16, 21 * 16 + 8]);
    game.render();
    Some(game)
}

/// A wall demolition across an undeletable window (`0x495128` →
/// `CanDelete`, which passes under the bypass at `0x43544c`): refused
/// strictly, demolished and the window sold with `move_objects` on, and
/// refused again with a co-op session attached.
#[test]
fn the_wall_tool_demolishes_an_undeletable_window_only_under_the_bypass() {
    let Some(mut game) = installed_lot_with_undeletable_windows(None) else {
        return;
    };
    // Corners [26, 21] and [26, 22], a quarter tile in on the open side.
    let (from, to) = ([26 * 16 + 4, 21 * 16 + 4], [26 * 16 + 4, 22 * 16 + 4]);
    let release = point_on(&game, to);
    game.set_ctrl(true);
    later(&mut game, 1_000);
    let funds = game.lot.world().budget.funds;
    // The wall between tiles [25, 21] and [26, 21]: tile [26, 21]'s west
    // segment. Selling the window alone also changes the wall's cells
    // (its style goes back to plain), so read the segment itself.
    let standing = |game: &Game| {
        let world = game.lot.world();
        let cell = sims_sim::load::ExpandedWall::get(
            &world.arrays[&sims_sim::load::WALLS[0]].data,
            usize::try_from(world.size).expect("size"),
            26,
            21,
        );
        cell.segments & sims_vm::WALL_WEST != 0
    };
    assert!(standing(&game), "a wall to demolish");
    assert_eq!(
        press_and_move(&mut game, from, to),
        [Drag::Started, Drag::Planned(false)],
        "strict"
    );
    let _ = game.release_build(release);
    assert!(on_the_lot(&game, 72), "the window stays");
    assert!(standing(&game), "the wall stays");
    assert_eq!(game.lot.world().budget.funds, funds);

    game.lot.set_move_objects(true);
    later(&mut game, 1_000);
    assert_eq!(
        press_and_move(&mut game, from, to),
        [Drag::Started, Drag::Planned(true)],
        "bypassed"
    );
    let _ = game.release_build(release);
    assert!(!on_the_lot(&game, 72), "the bypass sells window 72");
    assert!(!standing(&game), "and demolishes the wall");
    assert!(game.lot.world().budget.funds > funds, "with its refund");

    let mesh = sims_net::MemoryMesh::new(2_122);
    let mut game = installed_lot_with_undeletable_windows(Some(&mesh)).expect("the install");
    game.lot.set_move_objects(true);
    game.set_ctrl(true);
    later(&mut game, 1_000);
    assert_eq!(
        press_and_move(&mut game, from, to),
        [Drag::Started, Drag::Planned(false)],
        "co-op masks the bypass"
    );
}

/// The master build type of the object definition for `guid`.
fn master_build_type(game: &Game, guid: u32) -> Option<i16> {
    let object = game
        .lot
        .catalog()
        .object(game.lot.world().characters.definition(guid))?;
    let words = game
        .lot
        .program()
        .master_definition(object.resource, object.chunk)
        .ok()
        .flatten()?;
    Some(words[BUILD_MODE_TYPE])
}

/// The object at the head of tile `v`'s ground list.
fn head(world: &sims_sim::World, v: [i32; 2]) -> u16 {
    let at = cell(v) * 2;
    let grid = &world.arrays[&OBJECT_GRID].data;
    u16::from_le_bytes([grid[at], grid[at + 1]])
}

/// A two-tile pool at `v` and `v + [1, 0]`, dug by the lot, with an
/// ordinary object (master build type 0) moved onto tile `v` under
/// `move_objects` (the dig itself refuses any object); the object and `v`.
/// `move_objects` is left as it was.
#[track_caller]
fn pool_under_an_ordinary_object(game: &mut Game) -> (u16, [i32; 2]) {
    let prices = game.hud.tool_prices(&game.assets);
    let size = i32::from(game.lot.world().size);
    let v = (3..size - 4)
        .flat_map(|x| (3..size - 4).map(move |y| [x, y]))
        .find(|&v| {
            let plan = game
                .lot
                .plan_pool_edit(v, [v[0] + 1, v[1]], PoolMode::Dig, &prices);
            plan.valid && plan.affordable
        })
        .expect("two tiles a pool can be dug on");
    let dig = game
        .lot
        .plan_pool_edit(v, [v[0] + 1, v[1]], PoolMode::Dig, &prices);
    assert!(game.lot.build_commit_pool(&dig).expect("dig"), "the dig");
    let ordinary: Vec<u16> = game
        .lot
        .world()
        .objects
        .values()
        .filter(|o| o.person.is_none() && o.multipart.is_none() && o.position[0] >= 0)
        .filter(|o| master_build_type(game, o.guid) == Some(0))
        .map(|o| o.id)
        .collect();
    let bypass = game.lot.move_objects();
    game.lot.set_move_objects(true);
    let id = ordinary
        .into_iter()
        .find(|&id| {
            let Ok(Some(mut cursor)) = game.lot.buy_pick_up(id) else {
                return false;
            };
            let moved = game
                .lot
                .buy_move(&mut cursor, v.map(|n| n * 16 + 8), 1)
                .is_ok()
                && game.lot.buy_put_if_fits(&mut cursor, 1) == Ok(true)
                && game.lot.buy_commit(&cursor).is_ok();
            if !moved {
                game.lot.buy_cancel(&cursor).expect("cancel");
                return false;
            }
            if head(game.lot.world(), v) == id {
                return true;
            }
            // Bought somewhere else: take the move back.
            assert!(game.lot.undo().expect("undo"), "undo the move");
            false
        })
        .expect("an ordinary object moved onto the pool");
    game.lot.set_move_objects(bypass);
    (id, v)
}

/// Whether tiles `v` and `v + [1, 0]` are pool.
fn pooled(game: &Game, v: [i32; 2]) -> [bool; 2] {
    let [x, y] = v.map(|n| usize::try_from(n).expect("tile"));
    let world = game.lot.world();
    [
        sims_vm::is_pool_tile(world, x, y),
        sims_vm::is_pool_tile(world, x + 1, y),
    ]
}

/// The Pool tool removes a pool around an ordinary object (`0x4900a6`
/// walks the tile's objects, `0x4900c4` refuses only a master of build
/// type 7), which the free planner, without the definitions, refuses.
/// `move_objects` is off.
/// The object stays; Undo puts the pool back under it (`0x48f304`) and
/// Redo takes it away again.
#[test]
fn the_pool_tool_removes_a_pool_around_an_ordinary_object_and_undoes_it() {
    let mut game = open_pack_drawn();
    let (id, v) = pool_under_an_ordinary_object(&mut game);
    let next = [v[0] + 1, v[1]];
    let prices = game.hud.tool_prices(&game.assets);
    assert_eq!(pooled(&game, v), [true; 2]);
    assert!(
        !sims_vm::plan_pool_edit(game.lot.world(), v, next, PoolMode::Demolish, &prices).valid,
        "the free planner refuses any object on a pool tile"
    );

    let _ = build_at(&mut game, BuildTool::Water, v.map(|n| n * 16 + 8));
    game.hud.build_state.water_subtool = WaterSubtool::Pool;
    game.set_ctrl(true);
    later(&mut game, 1_000);
    let (from, to) = (v.map(|n| n * 16 + 8), next.map(|n| n * 16 + 8));
    let release = point_on(&game, to);
    let funds = game.lot.world().budget.funds;
    assert_eq!(
        press_and_move(&mut game, from, to),
        [Drag::Planned(true); 2]
    );
    let _ = game.release_build(release);
    assert_eq!(pooled(&game, v), [false; 2], "removed");
    assert!(game.lot.world().budget.funds > funds, "refunded");
    assert_eq!(head(game.lot.world(), v), id, "the object stays on v");

    game.set_ctrl(false);
    assert!(game.undo_buy(), "Undo");
    assert_eq!(pooled(&game, v), [true; 2], "the pool is back");
    assert_eq!(head(game.lot.world(), v), id, "under the object");
    assert_eq!(game.lot.world().budget.funds, funds);
    assert!(game.redo_buy(), "Redo");
    assert_eq!(pooled(&game, v), [false; 2], "removed again");
    assert_eq!(head(game.lot.world(), v), id);
}

/// The Pool tool refuses a removal with a pool fixture (master build
/// type 7: ladders, boards and slides) on a tile of the drag
/// (`0x4900c4..0x4900cc`, `0x2d`), under the bypass too; the same
/// object with an ordinary definition does not refuse. On the installed
/// family lot, whose catalog has the fixtures.
#[test]
fn the_pool_tool_refuses_a_removal_around_a_pool_fixture() {
    let Some(mut game) = installed_lot() else {
        return;
    };
    game.set_mode(Mode::Build);
    let (id, v) = pool_under_an_ordinary_object(&mut game);
    let next = [v[0] + 1, v[1]];
    let prices = game.hud.tool_prices(&game.assets);
    assert!(
        game.lot
            .plan_pool_edit(v, next, PoolMode::Demolish, &prices)
            .valid,
        "an ordinary object does not refuse"
    );
    let fixture = game
        .lot
        .catalog()
        .objects
        .iter()
        .map(|o| o.guid)
        .find(|&guid| master_build_type(&game, guid) == Some(7))
        .expect("a pool fixture in the catalog");
    patch_world(&mut game, |world| {
        world.objects.get_mut(&id).expect("the object").guid = fixture;
    });
    game.lot.set_move_objects(true);

    let _ = build_at(&mut game, BuildTool::Water, v.map(|n| n * 16 + 8));
    game.hud.build_state.water_subtool = WaterSubtool::Pool;
    game.set_ctrl(true);
    later(&mut game, 1_000);
    let (from, to) = (v.map(|n| n * 16 + 8), next.map(|n| n * 16 + 8));
    let release = point_on(&game, to);
    let funds = game.lot.world().budget.funds;
    // The removal's check refuses at the press, without a sound
    // (`0x48fe8b`, `0x48f17f..0x48f190`): no drag, and the release removes
    // nothing.
    assert_eq!(press_and_move(&mut game, from, to), [Drag::Refused; 2]);
    assert_eq!(heard(&mut game), Vec::<String>::new());
    let _ = game.release_build(release);
    assert_eq!(pooled(&game, v), [true; 2], "the pool stays");
    assert_eq!(game.lot.world().budget.funds, funds);
}

/// Whether tiles `v` and `v + [1, 0]` are dug by `edit` (Pool or Water).
fn dug_pair(game: &Game, edit: Edit, v: [i32; 2]) -> [bool; 2] {
    [v, [v[0] + 1, v[1]]].map(|t| edit.dug(game, t).expect("a land tool"))
}

/// Digs tiles `v` and `v + [1, 0]` with `edit` (Pool or Water) through the
/// lot, `v` being the middle of three tiles in a row that the tool could
/// dig together (so `v - [1, 0]` is open, clear land); `v`.
#[track_caller]
fn dig_two(game: &mut Game, edit: Edit) -> [i32; 2] {
    let prices = game.hud.tool_prices(&game.assets);
    let size = i32::from(game.lot.world().size);
    let row = |game: &Game, from: [i32; 2], to: [i32; 2]| match edit {
        Edit::Pool => {
            let plan = game.lot.plan_pool_edit(from, to, PoolMode::Dig, &prices);
            plan.valid && plan.affordable
        }
        Edit::Water => {
            let plan = game
                .lot
                .plan_water_edit(from, to, WaterMode::Paint, &prices);
            plan.valid && plan.affordable
        }
        Edit::Wall | Edit::Floor => unreachable!("not a land tool"),
    };
    let v = (4..size - 4)
        .flat_map(|x| (4..size - 4).map(move |y| [x, y]))
        .find(|&v| row(game, [v[0] - 1, v[1]], [v[0] + 1, v[1]]))
        .expect("three tiles in a row the tool can dig");
    let next = [v[0] + 1, v[1]];
    let dug = match edit {
        Edit::Pool => {
            let plan = game.lot.plan_pool_edit(v, next, PoolMode::Dig, &prices);
            game.lot.build_commit_pool(&plan)
        }
        _ => {
            let plan = game.lot.plan_water_edit(v, next, WaterMode::Paint, &prices);
            game.lot.build_commit_water(&plan)
        }
    };
    assert!(dug.expect("the dig"), "{edit:?}: the dig");
    assert_eq!(dug_pair(game, edit, v), [true; 2]);
    v
}

/// 1.91's Pool and Water presses run the tool's validator on the press's
/// tile and start no drag when it refuses (`0x48f15b..0x48f190`,
/// `0x4978d4..0x497909`). A removal is refused in silence (`0x48fe8b`,
/// `0x498127`); a dig or paint, over a tile already dug too, with the
/// limited `UI_error` (`0x48fa7b`, `0x498310`). A press the check accepts
/// starts the drag, whether or not its own tile changes.
///
/// - A removal pressed on clear dry land beside the dug tiles is accepted
///   and plans the removal as it moves onto them.
/// - With dug tile `v` locked, the removal and the dig pressed on `v` are
///   refused at the press, and the release changes nothing. A dig pressed
///   on the other dug tile, which is open, drags in silence.
/// - With `move_objects` on, the removal pressed on `v` drags, and its
///   release removes both tiles; Undo digs them again and Redo removes
///   them.
#[test]
fn a_pool_or_water_press_its_check_refuses_starts_no_drag() {
    use crate::hud::ERROR;
    for edit in [Edit::Pool, Edit::Water] {
        let mut game = open_pack_drawn();
        let v = dig_two(&mut game, edit);
        let (beside, next) = ([v[0] - 1, v[1]], [v[0] + 1, v[1]]);
        let _ = edit.select(&mut game, v);
        let fine = |t: [i32; 2]| t.map(|n| n * 16 + 8);
        let press = |game: &mut Game, ctrl: bool, from: [i32; 2], to: [i32; 2]| {
            later(game, 1_000);
            game.set_ctrl(ctrl);
            let drag = press_and_move(game, fine(from), fine(to));
            (drag, heard(game))
        };
        let silent = Vec::<String>::new();

        // The removal on dry land beside the pool is accepted.
        assert_eq!(
            press(&mut game, true, beside, next),
            ([Drag::Planned(false), Drag::Planned(true)], silent.clone()),
            "{edit:?}: a removal beside"
        );
        game.build_drag = None;

        // The locked dug tile refuses both presses.
        lock(&mut game, v);
        let funds = game.lot.world().budget.funds;
        let release = point_on(&game, fine(next));
        assert_eq!(
            press(&mut game, true, v, next),
            ([Drag::Refused; 2], silent.clone()),
            "{edit:?}: the removal is refused in silence"
        );
        let _ = game.release_build(release);
        assert_eq!(dug_pair(&game, edit, v), [true; 2], "{edit:?}");
        assert_eq!(game.lot.world().budget.funds, funds, "{edit:?}");
        assert_eq!(
            press(&mut game, false, v, v),
            ([Drag::Refused; 2], names(&[ERROR])),
            "{edit:?}: the dig over a locked dug tile is refused"
        );
        assert_eq!(
            press(&mut game, false, next, next),
            ([Drag::Planned(false); 2], silent.clone()),
            "{edit:?}: the dig over an open dug tile drags in silence"
        );
        game.build_drag = None;

        // The bypass: the removal drags and commits, and undoes.
        game.lot.set_move_objects(true);
        assert_eq!(
            press(&mut game, true, v, next),
            ([Drag::Planned(true); 2], silent.clone()),
            "{edit:?}: the bypassed removal"
        );
        let _ = game.release_build(release);
        assert_eq!(dug_pair(&game, edit, v), [false; 2], "{edit:?}: removed");
        if edit == Edit::Pool {
            assert!(game.lot.world().budget.funds > funds, "refunded");
        }
        game.set_ctrl(false);
        assert!(game.undo_buy(), "{edit:?}: Undo");
        assert_eq!(dug_pair(&game, edit, v), [true; 2], "{edit:?}: undone");
        assert_eq!(game.lot.world().budget.funds, funds, "{edit:?}");
        assert!(game.redo_buy(), "{edit:?}: Redo");
        assert_eq!(dug_pair(&game, edit, v), [false; 2], "{edit:?}: redone");
    }
}

/// The lot's Pool and Water commits re-check the plan's whole drag under
/// the bypass the lot has at the commit (`Lot::placement_bypass`), not
/// only the tiles it turns wet or dry. A removal planned with
/// `move_objects` over a locked dry tile beside the dug pair does not
/// commit once the bypass is off, nor once a co-op session masks it, and
/// leaves the tiles and the funds as they were. While the bypass holds,
/// the same plan commits.
#[test]
fn a_pool_or_water_commit_rechecks_the_whole_drag_under_the_lots_bypass() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum AtCommit {
        Off,
        Coop,
        Bypass,
    }
    for edit in [Edit::Pool, Edit::Water] {
        for at_commit in [AtCommit::Off, AtCommit::Coop, AtCommit::Bypass] {
            let mut game = open_pack_drawn();
            let v = dig_two(&mut game, edit);
            let dry = [v[0] - 1, v[1]];
            let next = [v[0] + 1, v[1]];
            lock(&mut game, dry);
            let prices = game.hud.tool_prices(&game.assets);
            game.lot.set_move_objects(true);
            let pool = game
                .lot
                .plan_pool_edit(dry, next, PoolMode::Demolish, &prices);
            let water = game
                .lot
                .plan_water_edit(dry, next, WaterMode::Remove, &prices);
            let planned = match edit {
                Edit::Pool => pool.valid,
                _ => water.valid,
            };
            assert!(planned, "{edit:?}: planned under the bypass");
            let mesh = sims_net::MemoryMesh::new(2_122);
            match at_commit {
                AtCommit::Off => game.lot.set_move_objects(false),
                AtCommit::Coop => host_in_build_mode(&mut game, &mesh),
                AtCommit::Bypass => {}
            }
            let bypass = at_commit == AtCommit::Bypass;
            assert_eq!(game.lot.placement_bypass(), bypass);
            let funds = game.lot.world().budget.funds;
            let committed = match edit {
                Edit::Pool => game.lot.build_commit_pool(&pool),
                _ => game.lot.build_commit_water(&water),
            };
            assert_eq!(committed.expect("ready"), bypass, "{edit:?} {at_commit:?}");
            assert_eq!(
                dug_pair(&game, edit, v),
                [!bypass; 2],
                "{edit:?} {at_commit:?}"
            );
            if !bypass {
                assert_eq!(
                    game.lot.world().budget.funds,
                    funds,
                    "{edit:?} {at_commit:?}"
                );
            }
        }
    }
}

/// 1.91's Water press records its own tile's four corner heights (`+0x44`,
/// `0x49754f..0x49758d`), and the paint validator (`0x498310`) reads that
/// copy at the press, on each move and at the release. A pond lies on flat
/// ground at the press tile's level, and the paint edits only `Arry 10`.
///
/// - A paint pressed on a sloped tile is refused at the press with the
///   limited `UI_error`, and starts no drag.
/// - A paint pressed on flat ground plans until its drag reaches the
///   slope.
/// - Once the ground under a drag moves (here the whole lot rises one
///   step, still flat), the drag keeps its press's level, so its next move
///   and its release paint nothing; a fresh press paints at the new level.
#[test]
fn a_water_paint_keeps_its_press_level_and_refuses_sloped_ground() {
    use crate::hud::ERROR;
    let mut game = open_pack_drawn();
    let prices = game.hud.tool_prices(&game.assets);
    let size = i32::from(game.lot.world().size);
    let v = (4..size - 5)
        .flat_map(|x| (4..size - 4).map(move |y| [x, y]))
        .find(|&v| {
            let plan = game.lot.plan_water_edit(
                [v[0] - 1, v[1]],
                [v[0] + 2, v[1]],
                WaterMode::Paint,
                &prices,
            );
            plan.valid && plan.affordable
        })
        .expect("four flat tiles in a row the tool can paint");
    let (beside, next, sloped) = ([v[0] - 1, v[1]], [v[0] + 1, v[1]], [v[0] + 2, v[1]]);
    let heights = |game: &Game| game.lot.world().arrays[&0].data.clone();
    // Vertex `v + [2, 0]` is a corner of tiles `next` and `sloped`.
    let raise = game
        .lot
        .plan_terrain_edit(sloped, sloped, TerrainMode::Raise, &prices);
    assert!(raise.valid && game.lot.build_commit_terrain(&raise).expect("raise"));
    let _ = Edit::Water.select(&mut game, v);
    let fine = |t: [i32; 2]| t.map(|n| n * 16 + 8);
    game.set_ctrl(false);

    later(&mut game, 1_000);
    assert_eq!(
        press_and_move(&mut game, fine(sloped), fine(sloped)),
        [Drag::Refused; 2]
    );
    assert_eq!(heard(&mut game), names(&[ERROR]), "the sloped press");
    later(&mut game, 1_000);
    assert_eq!(
        press_and_move(&mut game, fine(beside), fine(next)),
        [Drag::Planned(true), Drag::Planned(false)],
        "a flat press dragged onto the slope"
    );
    game.build_drag = None;

    let _ = heard(&mut game);
    let ground = heights(&game);
    let _ = game.press_build(point_on(&game, fine(v)));
    assert_eq!(drag_state(&game), Drag::Planned(true));
    patch_world(&mut game, |world| {
        for h in &mut world.arrays.get_mut(&0).expect("Arry 0").data {
            *h += 1;
        }
    });
    let risen = heights(&game);
    assert_ne!(risen, ground);
    let release = point_on(&game, fine(beside));
    let _ = game.hover_build(release);
    assert_eq!(drag_state(&game), Drag::Planned(false), "the press's level");
    let _ = game.release_build(release);
    assert_eq!(dug_pair(&game, Edit::Water, beside), [false; 2]);

    later(&mut game, 1_000);
    let _ = game.press_build(point_on(&game, fine(v)));
    let release = point_on(&game, fine(beside));
    let _ = game.hover_build(release);
    assert_eq!(drag_state(&game), Drag::Planned(true), "a fresh press");
    let _ = game.release_build(release);
    assert_eq!(dug_pair(&game, Edit::Water, beside), [true; 2]);
    assert_eq!(heights(&game), risen, "Water edits only Arry 10");
}

/// 1.91's Ctrl handlers (`0x497f53`, `0x497f72`) switch the Water mode
/// (`+0x2c`) only while no drag is held (`+0x30`, set at the release,
/// `0x497e52`). A paint pressed on the pond and dragged onto dry ground
/// stays a paint when Ctrl goes down before the release, and a removal
/// stays a removal when Ctrl comes up.
#[test]
fn ctrl_does_not_turn_a_water_drag_around() {
    let mut game = open_pack_drawn();
    let v = dig_two(&mut game, Edit::Water);
    let (beside, next) = ([v[0] - 1, v[1]], [v[0] + 1, v[1]]);
    let _ = Edit::Water.select(&mut game, v);
    let fine = |t: [i32; 2]| t.map(|n| n * 16 + 8);
    let mode = |game: &Game| match &game.build_drag {
        Some(BuildDrag::Water { mode, plan, .. }) => {
            assert_eq!(plan.as_ref().map(|p| p.mode), Some(*mode));
            Some(*mode)
        }
        _ => None,
    };

    // Paint pressed on pond tile `v`, dragged onto dry `beside`, Ctrl down.
    later(&mut game, 1_000);
    game.set_ctrl(false);
    let _ = game.press_build(point_on(&game, fine(v)));
    let release = point_on(&game, fine(beside));
    let _ = game.hover_build(release);
    game.set_ctrl(true);
    let _ = game.hover_build(release);
    assert_eq!(mode(&game), Some(WaterMode::Paint));
    assert_eq!(drag_state(&game), Drag::Planned(true));
    let _ = game.release_build(release);
    assert_eq!(dug_pair(&game, Edit::Water, beside), [true; 2], "painted");

    // Removal pressed with Ctrl on `next`, dragged to `beside`, Ctrl up.
    later(&mut game, 1_000);
    let _ = game.press_build(point_on(&game, fine(next)));
    assert_eq!(mode(&game), Some(WaterMode::Remove));
    let release = point_on(&game, fine(beside));
    game.set_ctrl(false);
    let _ = game.hover_build(release);
    assert_eq!(mode(&game), Some(WaterMode::Remove));
    let _ = game.release_build(release);
    for t in [beside, v, next] {
        assert_eq!(Edit::Water.dug(&game, t), Some(false), "{t:?} removed");
    }
}
