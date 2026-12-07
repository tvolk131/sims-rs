//! The Roof view shows the floors shown and their roofs only, and a scroll
//! stops at the lot's scroll limits.
//!
//! 1.91's Roof button (`0x53a34d` → `0x4cef10(8, 1)`) turns the view's
//! roof flag on (`0x4b1459(1, 0)`) with the walls up. Its wall pass
//! (`0x4a88dd..0x4a892b`) and draw loop (`0x4ad2a1..0x4ad369`) cover floors
//! `1..=` the floor shown, and its roof pass (`0x4ad41b..0x4ad44c`) draws
//! the roof layers of the same floors. Every origin it sets goes through
//! `0x4a81cc`, which clamps to the scroll limits (`0x4a9fa9`).

use super::*;
use sims_render::Zoom;

/// The Goths' lot in Live Mode, drawn once, or None without an install.
fn goths() -> Option<Game> {
    let install = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let mut game = Game::open(&Options {
        house: goth_house(&install),
        install,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("the Goths' lot");
    game.resize([800, 600]);
    game.render();
    Some(game)
}

fn viewport(game: &Game) -> [i32; 2] {
    let (w, h) = game.house_viewport_size();
    [w as i32, h as i32]
}

/// The camera origin in the original's coordinates (`0x6f00d0`).
fn native_origin(game: &Game) -> [i32; 2] {
    let [x, y] = game.view.camera.origin;
    [x + pick::ORIGIN_COLUMN, y]
}

fn limits(game: &Game) -> ([i32; 2], [i32; 2]) {
    scroll_limits(&game.lot_shape, &game.view.camera, viewport(game))
}

/// `value` clamped as `0x4a81cc` clamps (`max` first, then `min`).
fn clamp(value: i32, [low, high]: [i32; 2]) -> i32 {
    value.max(low).min(high)
}

/// At each zoom the lot allows and each rotation, a 50,000-pixel scroll in
/// each direction stops on the limit, another scroll that way does
/// nothing, and a 64-pixel scroll back moves at once, with no debt.
fn assert_scrolls_stop_at_the_limits(game: &mut Game) {
    let mut seen = Vec::new();
    for zoom_ins in 0..3 {
        while game.view.camera.zoom != Zoom::Far {
            assert!(game.apply(Move::ZoomOut));
        }
        for _ in 0..zoom_ins {
            assert!(game.apply(Move::ZoomIn));
        }
        let zoom = game.view.camera.zoom;
        assert_eq!(zoom, [Zoom::Far, Zoom::Medium, Zoom::Near][zoom_ins]);
        for rotation in 0..4u8 {
            assert_eq!(game.view.camera.rotation, rotation);
            seen.push((zoom, rotation));
            for (axis, sign) in [(0, 1), (0, -1), (1, 1), (1, -1)] {
                let label = format!("{zoom:?} rotation {rotation} axis {axis} sign {sign}");
                let mut far = [0, 0];
                far[axis] = 50_000 * sign;
                game.apply(Move::Scroll(far));
                let (lx, ly) = limits(game);
                let bounds = [lx, ly];
                let at = native_origin(game);
                assert_eq!(at[0], clamp(at[0], lx), "{label}: x inside");
                assert_eq!(at[1], clamp(at[1], ly), "{label}: y inside");
                let edge = if sign > 0 {
                    bounds[axis][1]
                } else {
                    bounds[axis][0]
                };
                assert_eq!(at[axis], edge, "{label}: on the limit");
                assert!(!game.apply(Move::Scroll(far)), "{label}: no further");
                assert_eq!(native_origin(game), at, "{label}");
                let mut back = [0, 0];
                back[axis] = -64 * sign;
                game.apply(Move::Scroll(back));
                let mut expected = at;
                expected[axis] = clamp(edge - 64 * sign, bounds[axis]);
                assert_eq!(native_origin(game), expected, "{label}: back at once");
            }
            assert!(game.apply(Move::Rotate(true)));
        }
    }
    assert_eq!(seen.len(), 12, "{seen:?}");
}

#[test]
fn a_scroll_stops_at_the_open_packs_scroll_limits() {
    let mut game = open_pack_drawn();
    assert!(game.lot_shape.size > 0);
    assert_scrolls_stop_at_the_limits(&mut game);
}

#[test]
fn a_scroll_inside_the_limits_moves_by_its_own_pixels() {
    let mut game = open_pack_drawn();
    // Off the far edge first, then back inside by an odd amount: no
    // alignment, no snap.
    game.apply(Move::Scroll([-50_000, -50_000]));
    let ([min_x, max_x], [min_y, max_y]) = limits(&game);
    let start = native_origin(&game);
    assert_eq!(start, [min_x, min_y]);
    let step = [(max_x - min_x).min(7), (max_y - min_y).min(5)];
    game.apply(Move::Scroll(step));
    assert_eq!(native_origin(&game), [min_x + step[0], min_y + step[1]]);
}

#[test]
fn centring_a_point_clamps_to_the_scroll_limits() {
    let mut game = open_pack_drawn();
    let viewport = viewport(&game);
    assert!(game.apply(Move::Centre([-40_000, -40_000])));
    let (lx, ly) = limits(&game);
    let at = native_origin(&game);
    assert_eq!(at, [(lx[1] + 1) & !3, ly[1]], "0x4a7777 then 0x4a81cc");
    assert!(game.apply(Move::Centre([viewport[0] + 40_000, viewport[1] + 40_000])));
    let at = native_origin(&game);
    assert_eq!(at, [(lx[0] + 1) & !3, ly[0]]);
}

/// `0x4a7777` starts from the original's origin, one column right of the
/// port's, so a centre well inside the limits rounds that value: from
/// native x 400 with the middle at x 400, centring on x 397 aims at 403,
/// which `(x + 1) & !3` takes to 404 (from the port's 399 it would be 400).
#[test]
fn centring_inside_the_limits_aligns_the_originals_origin() {
    let mut game = open_pack_drawn();
    let viewport = viewport(&game);
    let middle = [viewport[0] / 2, viewport[1] / 2];
    let (lx, ly) = limits(&game);
    assert!(lx[1] - lx[0] > 64 && ly[1] - ly[0] > 64, "{lx:?} {ly:?}");
    // A native x of 4k inside the limits, with room to spare.
    let x = (lx[0] + 16) & !3;
    let y = ly[0] + 16;
    game.view.camera.origin = [x - pick::ORIGIN_COLUMN, y];
    assert!(game.apply(Move::Centre([middle[0] - 3, middle[1] - 5])));
    assert_eq!(native_origin(&game), [x + 4, y + 5]);
    // And one that rounds down: x + 1 → x + 2 → aligned back to x.
    game.view.camera.origin = [x - pick::ORIGIN_COLUMN, y];
    game.apply(Move::Centre([middle[0] - 1, middle[1]]));
    assert_eq!(native_origin(&game), [x, y]);
}

#[test]
fn the_roof_view_keeps_the_floor_and_draws_its_roofs_only() {
    let mut game = open_pack_drawn();
    game.set_mode(Mode::Build);
    game.render();
    assert_eq!(game.view.camera.level, 1);
    game.command(Command::Camera(UiCamera::Walls(UiWalls::Down)), None);
    game.command(Command::Camera(UiCamera::Roof), None);
    // The floor stays; the walls go up; the roofs are floor 1's.
    assert!(game.roof_view());
    assert_eq!(game.view.camera.level, 1);
    assert_eq!(game.view.camera.walls, Walls::Up);
    assert_eq!(game.roof_preview_config().top_level, Some(1));
    assert_eq!(game.roof_preview_config().level, None);
    // Floor Up and Floor Down keep the Roof view (`0x4cee08` leaves the
    // roof flag) and the roofs follow the floor shown.
    if game.floor_up_enabled() {
        game.command(Command::Camera(UiCamera::FloorUp), None);
        assert_eq!(game.view.camera.level, 2);
        assert!(game.roof_view());
        assert_eq!(game.roof_preview_config().top_level, Some(2));
        game.command(Command::Camera(UiCamera::FloorDown), None);
    } else {
        assert!(game.view.apply(Move::Floor(2)));
        assert!(game.roof_view());
        assert_eq!(game.roof_preview_config().top_level, Some(2));
        assert!(game.view.apply(Move::Floor(1)));
    }
    assert_eq!(game.view.camera.level, 1);
    assert!(game.roof_view());
    assert_eq!(game.roof_preview_config().top_level, Some(1));
    // Home and End leave the Roof view as it is (`0x4d135b..0x4d13eb`).
    assert!(!game.step_walls(true));
    assert!(!game.step_walls(false));
    assert!(game.roof_view());
    // A wall button leaves it (`0x4cef10(1 | 4 | 2, 1)` → `0x4b1459(0, 0)`).
    game.command(Command::Camera(UiCamera::Walls(UiWalls::Cutaway)), None);
    assert!(!game.roof_view());
    assert_eq!(game.view.camera.walls, Walls::Cutaway);
    assert_eq!(game.view.camera.level, 1);
}

#[test]
fn a_roof_pitch_or_pattern_press_shows_the_roof() {
    let mut game = open_pack_drawn();
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Roof);
    game.render();
    assert_eq!(game.mode(), Mode::Build);
    game.command(Command::Camera(UiCamera::Walls(UiWalls::Down)), None);
    assert!(!game.roof_view());
    // `0x529d93..0x529db1`: a pitch press ends in `0x4cef10(8, 0)`.
    game.apply_build_subtool(BuildSubtoolAction::RoofPitch(RoofPitchPreset::Medium));
    assert!(game.roof_view());
    assert_eq!(game.view.camera.walls, Walls::Up);
    game.render();
    assert!(game.hud.controls.camera.roof, "the Roof radio is lit");
    // `0x529e37..0x529e7e`: so does a press on a listed pattern; one the
    // list does not hold leaves the view as it is.
    let patterns = game
        .hud
        .ensure_build_catalog(&game.assets)
        .roof_patterns()
        .len();
    game.command(Command::Camera(UiCamera::Walls(UiWalls::Cutaway)), None);
    game.apply_build_subtool(BuildSubtoolAction::RoofPattern(patterns));
    assert!(!game.roof_view());
    if patterns > 0 {
        game.apply_build_subtool(BuildSubtoolAction::RoofPattern(0));
        assert!(game.roof_view());
    }
}

/// With the game's own roof patterns listed, a pattern press shows the roof.
#[test]
fn a_roof_pattern_press_shows_the_goths_roof() {
    let Some(mut game) = goths() else {
        eprintln!("SIMS_INSTALL is unset. Skipping the Goths' roof pattern press.");
        return;
    };
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Roof);
    game.command(Command::Camera(UiCamera::Walls(UiWalls::Down)), None);
    assert!(
        !game
            .hud
            .ensure_build_catalog(&game.assets)
            .roof_patterns()
            .is_empty()
    );
    game.apply_build_subtool(BuildSubtoolAction::RoofPattern(0));
    assert!(game.roof_view());
    assert_eq!(game.view.camera.walls, Walls::Up);
}

#[test]
fn a_scroll_stops_at_the_goths_scroll_limits() {
    let Some(mut game) = goths() else {
        eprintln!("SIMS_INSTALL is unset. Skipping the Goths' scroll limits.");
        return;
    };
    // The opening view is inside the limits, so the first scroll is exact.
    let (lx, ly) = limits(&game);
    let at = native_origin(&game);
    assert_eq!(
        at,
        [clamp(at[0], lx), clamp(at[1], ly)],
        "{at:?} {lx:?} {ly:?}"
    );
    assert!(lx[0] < lx[1] && ly[0] < ly[1], "{lx:?} {ly:?}");
    assert_scrolls_stop_at_the_limits(&mut game);
}

/// The pixels where two frames of the lot differ, above the panel.
fn changed(a: &Canvas, b: &Canvas, rows: usize) -> Vec<usize> {
    (0..a.width * rows)
        .filter(|&i| a.color[i] != b.color[i])
        .collect()
}

/// The pixels the roof of `level` alone covers on a blank canvas, seen
/// with `game`'s camera.
fn roof_pixels(game: &Game, level: i32) -> Vec<bool> {
    let catalog = game.roof_catalog.as_ref().expect("the roof catalog");
    let config = RoofPreviewConfig {
        level: Some(level),
        top_level: None,
        ..game.roof_preview_config()
    };
    let mut canvas = Canvas::new(game.canvas.width, game.canvas.height, [0, 0, 0]);
    render_build::draw_roof_preview_from_catalog(
        &game.lot_shape,
        &game.view.camera,
        catalog,
        &config,
        &mut canvas,
    )
    .expect("a roof pattern");
    canvas
        .depth
        .iter()
        .map(|&d| d < sims_render::EMPTY_DEPTH)
        .collect()
}

#[test]
fn the_goths_roof_view_from_floor_1_has_no_floating_roof() {
    let Some(mut game) = goths() else {
        eprintln!("SIMS_INSTALL is unset. Skipping the Goths' Roof view.");
        return;
    };
    let shots = std::env::var_os("SIMS_ROOF_SHOTS").map(PathBuf::from);
    let [l1, l2] = render_build::detect_roof_footprints(&game.lot_shape);
    assert!(!l2.is_empty(), "the Goths' house has a second storey");
    // Rows above the panel and its buttons, whose radio lights differ.
    let rows = 400;
    let modes = [
        ("down", UiCamera::Walls(UiWalls::Down)),
        ("cutaway", UiCamera::Walls(UiWalls::Cutaway)),
        ("up", UiCamera::Walls(UiWalls::Up)),
        ("roof", UiCamera::Roof),
    ];
    let mut frames = Vec::new();
    for level in [1, 2] {
        let press = if level == 1 {
            UiCamera::FloorDown
        } else {
            UiCamera::FloorUp
        };
        game.command(Command::Camera(press), None);
        assert_eq!(game.view.camera.level, level);
        for (name, button) in modes {
            game.command(Command::Camera(button), None);
            assert_eq!(game.view.camera.level, level, "{name}");
            assert_eq!(game.roof_view(), name == "roof", "{name}");
            let frame = game.render().clone();
            if let Some(dir) = &shots {
                std::fs::create_dir_all(dir).expect("the shots folder");
                let path = dir.join(format!("goth-floor{level}-{name}.png"));
                std::fs::write(&path, sims_render::png::encode(&frame)).expect("a shot");
            }
            frames.push(((level, name), frame));
        }
    }
    let frame = |level: i32, name: &str| {
        &frames
            .iter()
            .find(|(key, _)| *key == (level, name))
            .expect("a frame")
            .1
    };
    let upper = roof_pixels(&game, 2);
    let ground = roof_pixels(&game, 1);
    // Floor 1, Roof: what changed from Walls Up is floor 1's roof only;
    // the second storey's roof, drawn alone, would have covered many
    // pixels there.
    let first = changed(frame(1, "up"), frame(1, "roof"), rows);
    assert!(
        first.iter().all(|&i| ground[i]),
        "floor 1's Roof view drew outside floor 1's roofs"
    );
    let upper_alone = (0..game.canvas.width * rows)
        .filter(|&i| upper[i] && !ground[i])
        .count();
    assert!(upper_alone > 500, "{upper_alone}");
    assert!(
        first.iter().all(|&i| !upper[i] || ground[i]),
        "the second storey's roof floats over floor 1"
    );
    if l1.is_empty() {
        assert!(first.is_empty(), "{}", first.len());
    }
    // Floor 2, Roof: the second storey's roof is drawn.
    let second = changed(frame(2, "up"), frame(2, "roof"), rows);
    let on_upper = second.iter().filter(|&&i| upper[i]).count();
    assert!(on_upper > 500, "{on_upper}");
    // The four wall modes differ on each floor, and floor 2 shows more
    // than floor 1.
    for level in [1, 2] {
        assert_ne!(frame(level, "down").color, frame(level, "up").color);
        assert_ne!(frame(level, "cutaway").color, frame(level, "down").color);
    }
    assert_ne!(frame(1, "up").color, frame(2, "up").color);
}
