//! The Wall tool rounds its corner in the view (`0x48b717`).

use super::*;

/// The open pack in Build Mode with the Wall tool, the camera turned to
/// `rotation` and moved so that a screen point unprojects to exactly lot
/// point `fine` (level 1); that point.
fn wall_tool_at(rotation: u8, fine: [i32; 2], coop: bool) -> (Game, [i32; 2]) {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    let mesh = sims_net::MemoryMesh::new(2_008);
    if coop {
        game.coop_start_host_with_transport(
            crate::coop::CoopTransport::memory(mesh.add_node("mem://wall-snap-host")),
            sims_net::ManifestDigest([0x20; 32]),
            crate::coop::CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                ..crate::coop::CoopStartOptions::default()
            },
        )
        .expect("start host");
        assert!(game.coop.is_active());
    }
    // In co-op the mode change goes through the session, at the next tick.
    game.set_mode(Mode::Build);
    for _ in 0..10 {
        if !coop {
            break;
        }
        let _ = mesh.step_n(4);
        game.coop_pump(true, true).expect("host pump");
    }
    assert_eq!(game.mode(), Mode::Build);
    game.select_build_tool(BuildTool::Wall);
    game.view.camera.rotation = rotation;
    game.view.camera.level = 1;
    if !coop {
        game.lot.set_view_rotation(rotation);
    }
    let at =
        super::super::camera::lot_point(&game.view.camera, &game.lot_shape, [fine[0], fine[1], 1]);
    game.view.camera.origin[0] += 400 - at[0] - pick::ORIGIN_COLUMN;
    game.view.camera.origin[1] += 200 - at[1];
    let point = (-8..=8)
        .flat_map(|dy| (-8..=8).map(move |dx| [400 + dx, 200 + dy]))
        .find(|&p| game.unproject_build_fine(p) == fine)
        .unwrap_or_else(|| panic!("a screen point on lot point {fine:?}"));
    (game, point)
}

/// The point a press or a move at `point` puts the Wall drag's corners
/// at, or None without a drag.
fn corners(game: &Game) -> Option<([i32; 2], [i32; 2])> {
    match &game.build_drag {
        Some(BuildDrag::Wall {
            start_corner,
            end_corner,
            ..
        }) => Some((*start_corner, *end_corner)),
        _ => None,
    }
}

/// At rotation 1, lot point `[128, 136]` is the view point `[888, 128]`,
/// a half-tile tie on the reflected axis. 1.91 rounds the view point up,
/// to the lot corner `[8, 8]`; rounding the lot point would give
/// `[8, 9]`. A press there starts the drag at `[8, 8]`, and a drag from
/// another corner onto it ends there.
#[test]
fn the_wall_tool_rounds_a_half_tile_tie_in_the_view() {
    let fine = [128, 136];
    for coop in [false, true] {
        let (mut game, point) = wall_tool_at(1, fine, coop);
        let size = game.lot_shape.size;
        assert_eq!(
            sims_vm::snap_wall_corner(fine, size),
            [8, 9],
            "the lot rounding"
        );
        assert_eq!(game.wall_snap_rotation(), 1, "co-op {coop}");
        game.hover(point);
        game.press(point);
        assert_eq!(
            corners(&game).map(|c| c.0),
            Some([8, 8]),
            "co-op {coop}: the press"
        );
        let _ = game.cancel_buy();
        game.build_drag = None;

        // From a corner two tiles off, along the same wall line.
        let from = (-40..=40)
            .flat_map(|dy| (-40..=40).map(move |dx| [point[0] + dx, point[1] + dy]))
            .find(|&p| {
                sims_vm::snap_wall_corner_turned(game.unproject_build_fine(p), size, 1) == [8, 10]
            })
            .expect("a point on corner [8, 10]");
        game.hover(from);
        game.press(from);
        assert_eq!(corners(&game), Some(([8, 10], [8, 10])), "co-op {coop}");
        game.hover(point);
        assert_eq!(
            corners(&game),
            Some(([8, 10], [8, 8])),
            "co-op {coop}: the drag"
        );
    }

    // At rotation 0 the axis is not reflected, and the tie rounds up.
    let (mut game, point) = wall_tool_at(0, fine, false);
    game.hover(point);
    game.press(point);
    assert_eq!(corners(&game).map(|c| c.0), Some([8, 9]));
}

/// Co-op leaves the lot's view rotation alone, so leaving it syncs the
/// rotation the camera has: offline, the Wall tool rounds in that view at
/// once, before the camera moves again.
#[test]
fn leaving_coop_rounds_the_wall_corner_in_the_cameras_view() {
    let fine = [128, 136];
    let (mut game, point) = wall_tool_at(1, fine, true);
    game.lot.set_view_rotation(0);
    game.lot.set_view_centre(Some([1, 1]));
    game.leave_coop();
    assert!(!game.coop.is_active());
    assert_eq!(game.lot.view_rotation(), 1);
    assert_eq!(game.wall_snap_rotation(), 1);
    // The centre pick follows the camera too.
    let centre = game.lot.view_centre();
    assert_ne!(centre, Some([1, 1]), "the session's centre pick went");
    game.sync_view_centre();
    assert_eq!(game.lot.view_centre(), centre, "the camera's centre pick");
    if game.hud.controls.mode != Mode::Build {
        game.set_mode(Mode::Build);
    }
    game.select_build_tool(BuildTool::Wall);
    game.hover(point);
    game.press(point);
    assert_eq!(corners(&game).map(|c| c.0), Some([8, 8]));
}
