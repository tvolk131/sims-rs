//! What the pointer finds and the camera: pie entries, sims behind benches, room masks and
//! centring.

use super::*;

/// Reaching a pie entry checks its action, which changes the lot;
/// staying on it does not check it again, but leaving the window and
/// coming back onto it does, as passing over another point of the pie
/// would (`Game::leave` forgets the entry, as it forgets the pointer).
#[test]
fn coming_back_onto_a_pie_entry_checks_it_again() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    assert_eq!(game.run(50), 50);
    game.render();
    let fridge = 118;
    let at = (0..600)
        .step_by(2)
        .flat_map(|y| (0..800).step_by(2).map(move |x| [x, y]))
        .find(|&p| !game.over_panel(p) && game.under(p) == Some(fridge))
        .expect("the fridge is on screen");
    game.hover(at);
    game.press(at);
    game.render();
    let entry = {
        let menu = game.menu().expect("the fridge's pie is open");
        let (_, r) = menu
            .labels()
            .into_iter()
            .find(|(text, _)| *text == "Have A Snack")
            .expect("Have A Snack on the pie");
        [r.x + r.width / 2, r.y + r.height / 2]
    };
    let hash = |game: &Game| game.lot().world().hash();
    let before = hash(&game);
    game.hover(entry);
    assert_ne!(hash(&game), before, "reaching the entry checked it");
    // Some ticks later the check would leave something else: his
    // motives, which it copies the advertisements against, have moved.
    assert_eq!(game.run(60), 60);
    game.render();
    let later = hash(&game);
    game.hover([entry[0] + 1, entry[1]]);
    assert_eq!(hash(&game), later, "still on the entry: not checked");
    game.leave();
    assert_eq!(hash(&game), later);
    game.hover(entry);
    assert_ne!(hash(&game), later, "coming back checked it again");
    assert!(game.menu().is_some());
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// The pointer on the in-use bench of
/// `the_frame_draws_a_bench_in_use_after_the_sim_on_it`. Where the
/// backrest, drawn after the people, covers Mortimer, the pick notes him:
/// in the original his draw changed the depth there before the bench drew
/// (0x590ebd to 0x590f84), so he is the noted graphic. Elsewhere on the
/// bench, the sprite pick finds it by the rectangle it was drawn into
/// after the people.
#[test]
fn the_pointer_notes_a_sim_behind_the_bench_they_sit_on() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        answers: vec![3, 3],
        ..options(install)
    })
    .expect("the Goth house opens");
    let left = 1260 - game.lot().ticks();
    assert_eq!(game.run(left), left);
    let bench = 174;
    let mortimer = 21;
    assert!(sims_render::holds_person(game.lot().world()).contains(&bench));
    game.resize([800, 600]);
    game.view.camera.zoom = sims_render::Zoom::Near;
    game.view.camera.rotation = 2;
    game.view.camera.origin = [591, -2018];
    game.view.camera.walls = sims_render::Walls::Down;
    game.render();
    let on_bench: Vec<[i32; 2]> = (0..600)
        .flat_map(|y| (0..800).map(move |x| [x, y]))
        .filter(|&[x, y]| game.canvas().id_at(x, y) == Some(bench))
        .collect();
    let (behind, rest): (Vec<_>, Vec<_>) = on_bench
        .iter()
        .map(|&p| (p, game.under(p)))
        .partition(|&(_, picked)| picked == Some(mortimer));
    // 1134 of the bench's 3173 pixels cover him, and the other 2039 all
    // pick the bench.
    assert!(
        behind.len() > 500,
        "the bench covers {} of him",
        behind.len()
    );
    assert!(
        rest.len() > 500,
        "only {} of the bench's pixels",
        rest.len()
    );
    let missed: Vec<_> = rest.iter().filter(|&&(_, p)| p != Some(bench)).collect();
    assert!(
        missed.is_empty(),
        "{} of {}: {missed:?}",
        missed.len(),
        rest.len()
    );
}

/// Zoomed in, the rooms keep the cutaway masks built at far zoom until
/// a room update on the floor shown builds them again at the zoom shown
/// (0x4a7c9f; 0x466c3c at 0x466ef6): the lot's steps hand the game the
/// levels their room updates ran for.
#[test]
fn a_room_update_builds_the_masks_kept_from_another_zoom() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.view.camera.focus.masks_built_at, None);
    game.apply(sims_game::view::Move::ZoomIn);
    assert_eq!(
        game.view.camera.focus.masks_built_at,
        Some(sims_render::Zoom::Far)
    );
    let mut ticks = 0;
    while game.view.camera.focus.masks_built_at.is_some() && ticks < 2000 {
        assert_eq!(game.run(1), 1);
        ticks += 1;
    }
    assert_eq!(game.view.camera.focus.masks_built_at, None, "{ticks} ticks");
}

/// Pie entries are chosen on left release, not left press (0x5eb3d1,
/// 0x5eb433): pressing an entry and dragging off the pie before releasing
/// closes it without re-checking or ordering; dragging to another entry
/// orders that one; and dragging straight out from the opening press past
/// the dead zone orders in a single gesture.
#[test]
fn pressing_a_pie_entry_and_dragging_off_orders_nothing() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install.clone())).expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let person = game.lot().world().selected().expect("a Sim is selected");
    let fridge = 118;
    let on_fridge = (0..600)
        .step_by(4)
        .flat_map(|y| (0..800).step_by(4).map(move |x| [x, y]))
        .find(|&p| !game.over_panel(p) && game.under(p) == Some(fridge))
        .expect("the fridge is on screen");
    let queue_len = |game: &Game| {
        game.lot().world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .queue
            .len()
    };
    let label_center = |game: &Game, name: &str| {
        let menu = game.menu().expect("the fridge's pie is open");
        let (_, r) = menu
            .labels()
            .into_iter()
            .find(|(text, _)| *text == name)
            .unwrap_or_else(|| panic!("{name} on the fridge's pie"));
        [r.x + r.width / 2, r.y + r.height / 2]
    };

    let hash = |game: &Game| game.lot().world().hash();

    // 1. Open and settle, hover Have A Snack, advance 60 ticks so a repeat
    // check would change the lot (as `coming_back_onto_a_pie_entry_checks_it_again`
    // pins). Pressing Have A Snack runs no check and orders nothing; leaving
    // and re-hovering proves a check at this tick changes the world hash;
    // advancing again, pressing, dragging off the pie, and releasing closes
    // with no check and no order.
    game.hover(on_fridge);
    game.press(on_fridge);
    game.release(on_fridge);
    game.render();
    let snack = label_center(&game, "Have A Snack");
    game.hover(snack);
    assert_eq!(game.run(60), 60);
    game.render();
    let later = hash(&game);
    game.press(snack);
    assert!(game.menu().is_some_and(|m| m.held()));
    assert_eq!(hash(&game), later, "pressing a hovered entry runs no check");
    assert_eq!(queue_len(&game), 0);
    // Confirm the hash check above is sensitive to a real re-check here.
    game.leave();
    assert_eq!(hash(&game), later);
    game.hover(snack);
    assert_ne!(
        hash(&game),
        later,
        "a re-check at this tick mutates the lot"
    );
    assert_eq!(game.run(60), 60);
    game.render();
    let later = hash(&game);
    game.press(snack);
    assert_eq!(hash(&game), later);
    game.hover([5, 5]);
    assert_eq!(hash(&game), later);
    game.release([5, 5]);
    assert!(game.menu().is_none());
    assert_eq!(hash(&game), later);
    assert_eq!(queue_len(&game), 0);

    // 2. Pressing an entry, dragging outside the window (`leave`), and
    // releasing outside (`release_outside`, matching winit on macOS when no
    // `CursorMoved` follows `CursorLeft`) closes with no check and no order.
    game.hover(on_fridge);
    game.press(on_fridge);
    game.release(on_fridge);
    game.render();
    let snack = label_center(&game, "Have A Snack");
    game.hover(snack);
    assert_eq!(game.run(60), 60);
    game.render();
    let later = hash(&game);
    game.press(snack);
    assert!(game.menu().is_some_and(|m| m.held()));
    assert_eq!(hash(&game), later);
    game.leave();
    assert_eq!(hash(&game), later);
    game.release_outside();
    assert!(game.menu().is_none());
    assert_eq!(hash(&game), later);
    assert_eq!(queue_len(&game), 0);

    // 2b. Dragging out of the top of the window near a top-clamped pie
    // (where winit can send `CursorMoved` with `y < 0` after `CursorLeft`
    // while the point is still within pie `REACH` of the top label) closes
    // without checking or ordering.
    {
        let mut top_game = Game::open(&options(install.clone())).expect("the Goth house opens");
        top_game.resize([800, 600]);
        assert_eq!(top_game.run(50), 50);
        top_game.apply(sims_game::view::Move::Scroll([0, -150]));
        top_game.render();
        let top_fridge = (0..600)
            .step_by(2)
            .flat_map(|y| (0..800).step_by(2).map(move |x| [x, y]))
            .find(|&p| !top_game.over_panel(p) && top_game.under(p) == Some(fridge))
            .expect("the scrolled fridge is on screen");
        top_game.hover(top_fridge);
        top_game.press(top_fridge);
        top_game.release(top_fridge);
        top_game.render();
        let snack = label_center(&top_game, "Have A Snack");
        let above = [snack[0], -1];
        // Without client bounds clamping, the pie's own hit test would
        // still highlight Have A Snack at `y = -1`.
        assert!(
            top_game.menu().unwrap().highlighted(above).is_some(),
            "expected {above:?} to lie within pie reach above the clamped top entry"
        );
        top_game.hover(snack);
        assert_eq!(top_game.run(60), 60);
        top_game.render();
        let later = hash(&top_game);
        top_game.press(snack);
        assert_eq!(hash(&top_game), later);
        top_game.hover(above);
        assert_eq!(hash(&top_game), later);
        top_game.release(above);
        assert!(top_game.menu().is_none());
        assert_eq!(hash(&top_game), later);
        assert_eq!(queue_len(&top_game), 0);
    }

    // 2c. Shrinking the canvas during the opening press so the pie shifts
    // settles on release instead of ordering whatever entry slid under the
    // pointer; shrinking past the pointer treats the release as outside.
    {
        let mut shrink_game = Game::open(&options(install)).expect("the Goth house opens");
        shrink_game.resize([800, 600]);
        assert_eq!(shrink_game.run(50), 50);
        shrink_game.render();
        let fridge_at = (0..600)
            .step_by(2)
            .flat_map(|y| (0..800).step_by(2).map(move |x| [x, y]))
            .find(|&p| !shrink_game.over_panel(p) && shrink_game.under(p) == Some(fridge))
            .expect("the fridge is on screen");
        shrink_game.hover(fridge_at);
        shrink_game.press(fridge_at);
        // Shrink wide enough that `fridge_at` stays inside, but narrow enough
        // that the pie shifts horizontally before `render()`.
        let narrow = (fridge_at[0] + 40).max(300);
        shrink_game.resize([narrow, 600]);
        shrink_game.release(fridge_at);
        assert!(
            shrink_game.menu().is_some_and(|m| !m.held()),
            "resizing during the opening press settles the pie instead of choosing"
        );
        assert_eq!(queue_len(&shrink_game), 0);
        // Now shrink narrower than `fridge_at[0]` while settled: releasing at
        // the old coordinate is outside the shrunk canvas and closes without
        // ordering.
        let snack = label_center(&shrink_game, "Have A Snack");
        shrink_game.hover(snack);
        shrink_game.press(snack);
        shrink_game.resize([snack[0], 600]);
        shrink_game.release(snack);
        assert!(shrink_game.menu().is_none());
        assert_eq!(queue_len(&shrink_game), 0);
    }

    // 3. Press on Have A Snack, drag onto Have Quick Breakfast, release:
    // orders Have Quick Breakfast (not Have A Snack).
    game.hover(on_fridge);
    game.press(on_fridge);
    game.release(on_fridge);
    game.render();
    let snack = label_center(&game, "Have A Snack");
    let quick = label_center(&game, "Have Quick Breakfast");
    let quick_menu = game
        .menu()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.label == "Have Quick Breakfast")
        .unwrap()
        .menu;
    game.hover(snack);
    game.press(snack);
    game.hover(quick);
    game.release(quick);
    assert!(game.menu().is_none());
    assert_eq!(queue_len(&game), 1);
    assert_eq!(
        game.lot().world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .queue[0]
            .table_index,
        quick_menu as i32
    );

    // 4. Single-gesture press-drag-release from an unmoved menu chooses
    // immediately on the opening press's release (0x5eb433).
    game.hover(on_fridge);
    game.press(on_fridge);
    game.render();
    let snack = label_center(&game, "Have A Snack");
    let snack_menu = game
        .menu()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.label == "Have A Snack")
        .unwrap()
        .menu;
    assert!(game.menu().unwrap().will_choose(snack));
    game.hover(snack);
    game.release(snack);
    assert!(game.menu().is_none());
    assert_eq!(queue_len(&game), 2);
    assert_eq!(
        game.lot().world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .queue[1]
            .table_index,
        snack_menu as i32
    );
}

/// Centring on any tile of a multi-tile object averages its linked parts'
/// positions (`0x4071a3`) before rotating and projecting (`0x434ced` →
/// `0x4a7996`). On the Goth lot, object 25 is a 4-tile object whose parts
/// average to `[400, 432, 1]`, yielding native origin `[432, -142]`
/// (`camera.origin` `[431, -142]` in our tile-art convention, instead of
/// `[447, -142]` from part 25 alone).
#[test]
fn centring_a_multi_tile_object_averages_its_parts() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    let lead = 25u16;
    let mut parts = vec![lead];
    while let Some(&next) = parts
        .last()
        .and_then(|id| game.lot().world().next_parts.get(id))
    {
        parts.push(next);
    }
    assert_eq!(parts.len(), 4, "object 25 is a 4-tile object");
    for part in parts {
        game.view.camera.origin = [0, 0];
        game.centre_on(part);
        assert_eq!(
            game.view.camera.origin,
            [431, -142],
            "centring part {part} of object 25"
        );
    }
}

#[test]
fn camera_moves_sync_the_lots_view_centre_pick() {
    use sims_game::view::Move;
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    let expected = |game: &Game, expanded: bool| {
        let shape = sims_render::Lot::from_world(game.lot().world()).unwrap();
        let strip = if expanded { sims_ui::hud::STRIP } else { 0 };
        let house_size = [game.view.size[0], (game.view.size[1] - strip).max(1)];
        let mut camera = game.view.camera;
        camera.origin[0] = camera.origin[0].saturating_add(1);
        sims_render::screen_centre_pick(&shape, &camera, house_size)
            .map(|[x, y]| [(x >> 4) as i8, (y >> 4) as i8])
    };
    let initial = game.lot().view_centre();
    assert!(initial.is_some(), "opening the house sets view_centre");
    assert_eq!(initial, expected(&game, true));

    game.apply(Move::Scroll([160, 80]));
    assert_eq!(game.lot().view_centre(), expected(&game, true));
    assert_ne!(game.lot().view_centre(), initial);

    game.apply(Move::Rotate(true));
    assert_eq!(game.lot().view_rotation(), game.view.camera.rotation);
    assert_eq!(game.lot().view_centre(), expected(&game, true));

    game.apply(Move::ZoomIn);
    assert_eq!(game.lot().view_centre(), expected(&game, true));

    game.apply(Move::LevelUp);
    assert_eq!(game.lot().view_centre(), expected(&game, true));

    game.resize([1024, 768]);
    assert_eq!(game.lot().view_centre(), expected(&game, true));

    let mortimer = game.lot().world().selected().expect("a Sim is selected");
    game.centre_on(mortimer);
    assert_eq!(game.lot().view_centre(), expected(&game, true));

    // Collapsing and re-expanding the control panel changes the active house
    // viewport height (0x4a7b58) and must re-sync `view_centre`; `centre_on`
    // also uses the active viewport, shifting `origin[1]` down 50 pixels when
    // re-centring the same Sim with the panel collapsed.
    game.apply(Move::ZoomIn); // Medium -> Near on 1024x768 so origin isn't clamped
    game.centre_on(mortimer);
    let expanded_origin = game.view.camera.origin;
    let expanded_centre = game.lot().view_centre();
    assert_eq!(expanded_centre, expected(&game, true));

    game.render();
    let toggle_point = |game: &Game| {
        game.panel()
            .iter()
            .find(|item| item.command == Some(sims_ui::command::Command::TogglePanel))
            .map(|item| {
                [
                    item.rect.x + item.rect.width / 2,
                    item.rect.y + item.rect.height / 2,
                ]
            })
            .expect("TogglePanel button is laid out")
    };
    let before_collapse = game.lot().view_centre();
    let p = toggle_point(&game);
    game.press(p);
    game.release(p);
    assert_eq!(game.lot().view_centre(), expected(&game, false));
    assert_ne!(game.lot().view_centre(), before_collapse);

    game.centre_on(mortimer);
    assert_eq!(game.view.camera.origin[1], expanded_origin[1] + 50);
    assert_eq!(game.lot().view_centre(), expected(&game, false));
    assert_eq!(game.lot().view_centre(), expanded_centre);

    game.render();
    let p = toggle_point(&game);
    game.press(p);
    game.release(p);
    assert_eq!(game.lot().view_centre(), expected(&game, true));
    game.centre_on(mortimer);
    assert_eq!(game.view.camera.origin, expanded_origin);
    assert_eq!(game.lot().view_centre(), expanded_centre);

    // Restoring a saved game keeps its saved view_centre; no-op and wall-mode
    // camera commands do not overwrite it until camera geometry actually moves.
    let saved_centre = game.lot().view_centre();
    let saved = game.save().unwrap();
    game.apply(Move::Scroll([320, 160]));
    assert_ne!(game.lot().view_centre(), saved_centre);
    game.restore(saved).unwrap();
    assert_eq!(game.lot().view_centre(), saved_centre);
    assert!(!game.apply(Move::Scroll([0, 0])));
    assert_eq!(game.lot().view_centre(), saved_centre);
    game.apply(Move::Walls(sims_render::Walls::Down));
    assert_eq!(game.lot().view_centre(), saved_centre);
    assert!(game.apply(Move::Scroll([160, 80])));
    assert_eq!(game.lot().view_centre(), expected(&game, true));
}

/// A ringing phone is drawn in the moving pass, after the people, and
/// writes the working buffer's depth there; the pointer picks it on every
/// pixel it draws (`0x4a97c3`), whichever way the walls are, and a press
/// opens its pie menu. The lot's depth alone has the object behind it.
#[test]
fn the_ringing_wall_phone_is_picked_on_every_pixel_it_draws() {
    use sims_game::view::Move;
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    let phone = 10;
    let _ = game.advance_while(1_000_000, 0, |_| false);
    game.render();
    let mut ticks = 0;
    while !game.moving_for_now(phone) {
        assert!(ticks < 20_000, "the phone never rang");
        assert_eq!(game.run(1), 1);
        let _ = game.advance_while(33_000, 0, |_| false);
        game.render();
        ticks += 1;
    }
    for (rotation, walls) in [
        (0, sims_render::Walls::Down),
        (0, sims_render::Walls::Cutaway),
        (1, sims_render::Walls::Up),
        (2, sims_render::Walls::Up),
    ] {
        let case = format!("rotation {rotation}, walls {walls:?}");
        while game.view.camera.rotation != rotation {
            game.apply(Move::Rotate(true));
        }
        game.apply(Move::Walls(walls));
        game.view.camera.zoom = sims_render::Zoom::Near;
        game.centre_on(phone);
        let _ = game.advance_while(10_000, 0, |_| false);
        game.render();
        // The cutaway follows the pointer's room: bring it over the
        // kitchen so the phone's wall is cut away.
        game.hover([400, 280]);
        let _ = game.advance_while(10_000, 0, |_| false);
        game.render();
        assert!(game.moving_for_now(phone), "{case}: still ringing");
        let drawn: Vec<[i32; 2]> = (0..600)
            .flat_map(|y| (0..800).map(move |x| [x, y]))
            .filter(|&[x, y]| !game.over_panel([x, y]) && game.canvas().id_at(x, y) == Some(phone))
            .collect();
        assert!(
            drawn.len() > 500,
            "{case}: the phone draws ({})",
            drawn.len()
        );
        let missed: Vec<_> = drawn
            .iter()
            .filter(|&&p| game.under(p) != Some(phone))
            .map(|&p| (p, game.under(p)))
            .collect();
        assert!(
            missed.is_empty(),
            "{case}: {} of {} phone pixels pick something else, e.g. {:?}",
            missed.len(),
            drawn.len(),
            &missed[..missed.len().min(5)]
        );

        let at = drawn[drawn.len() / 2];
        game.hover(at);
        game.press(at);
        game.render();
        let menu = game
            .menu()
            .unwrap_or_else(|| panic!("{case}: a press opens the phone's pie menu"));
        assert_eq!(menu.object, phone, "{case}");
        let labels: Vec<&str> = menu.labels().into_iter().map(|(text, _)| text).collect();
        assert!(labels.contains(&"Answer"), "{case}: {labels:?}");
        game.close_menu();
        game.leave();
        game.render();
    }
}
