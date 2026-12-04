//! The held object's grab offset (`[tool + 0x50]`, `[tool + 0x54]`) and the
//! three things that set it to (0, 0) through `0x487241`: a zoom (`0xf9`), a
//! view rotation (`0x84`) and a release that cannot place the object more
//! than 2 pixels from its press (`0x486882`).

use super::*;

/// Opens the open-pack lot in Buy Mode and picks up an existing object with
/// the Hand Tool, as a press over it does (`0x485f98` → `0x486960`). The
/// lot's objects move only with `moveobjects` on.
fn holding() -> (Game, [i32; 2]) {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();
    let ((_, point), _) = find_two_pickable_objects(&mut game);
    game.set_mode(Mode::Buy);
    game.lot.set_move_objects(true);
    game.render();
    let _ = game.press(point);
    assert!(
        game.buy_cursor().is_some_and(|c| c.is_existing()),
        "the press picks up the object under it"
    );
    (game, point)
}

#[test]
fn a_zoom_or_a_rotation_while_holding_drops_the_grab_offset() {
    let (mut game, _) = holding();

    game.buy_grab_offset = [5, -7];
    let zoom = game.view.camera.zoom;
    assert!(game.apply(Move::ZoomIn) || game.apply(Move::ZoomOut));
    assert_ne!(game.view.camera.zoom, zoom);
    assert_eq!(game.buy_grab_offset, [0, 0], "a zoom (0xf9)");

    game.buy_grab_offset = [5, -7];
    let rotation = game.view.camera.rotation;
    assert!(game.apply(Move::Rotate(true)));
    assert_ne!(game.view.camera.rotation, rotation);
    assert_eq!(game.buy_grab_offset, [0, 0], "a rotation (0x84)");

    // A scroll sends neither signal.
    game.buy_grab_offset = [5, -7];
    assert!(game.apply(Move::Scroll([16, 8])));
    assert_eq!(game.buy_grab_offset, [5, -7], "a scroll");
}

#[test]
fn a_zoom_with_nothing_held_leaves_the_offset_alone() {
    // `0x487241` returns at once when the tool holds nothing (`+0x3c`).
    let (mut game, _) = holding();
    let _ = game.cancel_buy();
    assert!(game.buy_cursor().is_none());
    game.buy_grab_offset = [5, -7];
    assert!(game.apply(Move::ZoomIn) || game.apply(Move::ZoomOut));
    assert!(game.apply(Move::Rotate(true)));
    assert_eq!(game.buy_grab_offset, [5, -7]);
}

#[test]
fn a_failed_release_more_than_2_pixels_from_the_press_drops_the_grab_offset() {
    let (mut game, point) = holding();
    let refuse = |game: &mut Game| {
        if let Some(cursor) = game.buy_cursor.as_mut() {
            cursor.valid = false;
        }
    };

    // dx² + dy² == 4 keeps it (`jle` at 0x486885).
    for release in [[point[0] + 2, point[1]], [point[0], point[1] - 2]] {
        game.buy_grab_offset = [5, -7];
        refuse(&mut game);
        let _ = game.commit_buy(release, point);
        assert!(
            game.buy_cursor().is_some(),
            "a refused release keeps the object held"
        );
        assert_eq!(game.buy_grab_offset, [5, -7], "{release:?}");
    }

    // dx² + dy² > 4 drops it, and the release hovers its point again
    // (`0x4868fc`): the held object moves to where the pointer is at once.
    game.buy_dragging = None;
    let position = |game: &Game| game.buy_cursor().expect("held").position;
    for release in [[point[0] + 2, point[1] + 1], [point[0] - 3, point[1]]] {
        game.buy_grab_offset = [96, 48];
        game.hover_buy(release);
        let held_off = position(&game);
        refuse(&mut game);
        let _ = game.commit_buy(release, point);
        assert!(
            game.buy_cursor().is_some(),
            "a refused release keeps the object held"
        );
        assert_eq!(game.buy_grab_offset, [0, 0], "{release:?}");
        let after = position(&game);
        assert_ne!(after, held_off, "the preview follows the pointer at once");
        game.hover_buy(release);
        assert_eq!(position(&game), after, "as a hover with no offset puts it");
    }
}
