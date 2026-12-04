//! The pointer's pick reads the terrain of the frame shown: a shape
//! replaced after a draw (a terrain edit) reaches the ground point under a
//! pixel only once the next frame is drawn from it.

use super::*;

fn open_pack() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game
}

#[test]
fn the_ground_pick_reads_the_terrain_the_frame_was_drawn_from() {
    let mut game = open_pack();
    game.render();
    let drawn = game.lot_shape.clone();
    // A point on the lot whose ground point the raised terrain moves.
    let point = [400, 300];
    let flat = pick::ground(game.drawn_shape(), &game.drawn_camera, point);

    let mut raised = drawn.clone();
    raised.heights.fill([40; 4]);
    let lifted = pick::ground(&raised, &game.drawn_camera, point);
    assert_ne!(lifted, flat, "the raised terrain moves the ground point");

    // Edited after the draw: the pick keeps the frame's terrain, through
    // any number of edits, until the next draw.
    game.set_lot_shape(raised.clone());
    assert_eq!(game.lot_shape.heights, raised.heights);
    assert_eq!(game.drawn_shape().heights, drawn.heights);
    assert_eq!(
        pick::ground(game.drawn_shape(), &game.drawn_camera, point),
        flat
    );
    let mut again = raised.clone();
    again.heights[0] = [1; 4];
    game.set_lot_shape(again);
    assert_eq!(game.drawn_shape().heights, drawn.heights);
    game.set_lot_shape(raised.clone());

    // The next frame is drawn from the raised terrain, and the pick reads it.
    game.render();
    assert_eq!(game.drawn_shape().heights, raised.heights);
    assert_eq!(
        pick::ground(game.drawn_shape(), &game.drawn_camera, point),
        lifted
    );
}

/// What [`Game::under`] would pick at `point` against `shape` rather than
/// the drawn one: the same pick, over the same frame.
fn under_over(game: &Game, shape: &sims_render::Lot, point: [i32; 2]) -> Option<u16> {
    let world = game.lot.world();
    pick::at_over(
        &game.lot,
        shape,
        &game.drawn_camera,
        &game.canvas,
        game.lot_depth_slice(),
        &game.moving_depth,
        &game.people_ids,
        point,
        |id| game.people.is_bob(world, id),
    )
}

#[test]
fn the_pointer_picks_the_object_the_frame_shows_until_the_next_draw() {
    let mut game = open_pack();
    game.render();
    let points: Vec<[i32; 2]> = (0..600)
        .step_by(3)
        .flat_map(|y| (0..800).step_by(3).map(move |x| [x, y]))
        .collect();
    let shown: Vec<Option<u16>> = points.iter().map(|&p| game.under(p)).collect();
    assert!(shown.iter().any(Option::is_some), "the frame shows objects");

    // Raise the terrain: the pixels' depths unproject nearer above it (or
    // below it), and their ground points move.
    let mut raised = game.lot_shape.clone();
    raised.heights.fill([40; 4]);
    let differs = |game: &Game, shape: &sims_render::Lot| {
        points
            .iter()
            .zip(&shown)
            .filter(|&(&p, &id)| under_over(game, shape, p) != id)
            .count()
    };
    assert!(
        differs(&game, &raised) > 0,
        "the edited terrain picks differently over this frame"
    );

    // Edited after the draw, the pointer still picks what the frame shows.
    game.set_lot_shape(raised);
    assert_eq!(
        points.iter().map(|&p| game.under(p)).collect::<Vec<_>>(),
        shown
    );
}
