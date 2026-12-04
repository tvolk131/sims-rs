//! Booting and playing the house: drawing, clicks on people, the help dialog, the plumb bob, play
//! mode and the sounds.

use super::*;

#[test]
fn the_goths_play_and_are_drawn() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.stopped(), None, "the load completes");
    assert_eq!(game.run(100), 100);
    assert_eq!(game.lot().ticks(), 100);
    assert_eq!(game.stopped(), None);
    game.resize([800, 600]);
    let canvas = game.render();
    assert_eq!((canvas.width, canvas.height), (800, 600));
    // A tick every 42 ms at normal speed.
    assert_eq!(game.advance(100_000), 2);
    // Paused, the lot goes on ticking, but its clock stands.
    let clock = |game: &Game| {
        let world = game.lot().world();
        (world.ticks, world.globals[5], world.globals[6])
    };
    let before = clock(&game);
    game.toggle_pause();
    assert!(game.paused());
    assert_eq!(game.advance(420_000), 10);
    assert_eq!(clock(&game), before);
    game.toggle_pause();
    assert!(!game.paused());
    // Ultra speed is a tick every 2 ms, and the simulation's speed is 994.
    game.set_speed(sims_ui::command::Speed::Ultra);
    assert_eq!(game.lot().world().speed(), 994);
    assert_eq!(game.advance(20_000), 10);
    assert_eq!(game.lot().world().ticks, before.0.wrapping_add(10));
    // A speed button runs a paused game again.
    game.toggle_pause();
    game.set_speed(sims_ui::command::Speed::Fast);
    assert!(!game.paused());
    assert_eq!(game.lot().world().speed(), 924);
    // The button of the speed the game has does not start the time again.
    assert_eq!(game.advance(13_000), 0);
    game.set_speed(sims_ui::command::Speed::Fast);
    assert_eq!(game.advance(1_000), 1);
    assert_eq!(game.stopped(), None);
}

#[test]
fn people_stand_where_a_click_finds_them() {
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let options = options(install.clone());
    let mut lot = sims_vm::boot::Lot::load(
        &install,
        &house,
        &options.answers,
        sims_vm::boot::Frames::default(),
    )
    .expect("the Goth house boots");
    for _ in 0..100 {
        lot.step().expect("a tick runs");
    }
    let world = lot.world();
    let mut opened = open_house(&install, &house).expect("the house opens");
    let shape = sims_render::Lot::from_world(world).expect("the lot's shape");
    let view = View::new([800, 600], shape.built_center(), opened.rotation);
    let mut canvas = Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw(world, &shape, &mut opened.assets, &view.camera, &mut canvas);
    let bare = canvas.clone();
    let mut theirs = canvas.clone();
    let mut people = People::open(&install, &house).expect("the people's files");
    people.refresh(world);
    people.draw(world, &view.camera, &mut canvas);
    assert!(people.problems.is_empty(), "{:?}", people.problems);
    // The game draws them as sims-people's own call does, pixel for pixel.
    let mut reference = sims_people::People::open(&install, &house).expect("the people's files");
    assert!(reference.update(world).is_empty());
    let drawn = reference.draw_on_lot(world, &view.camera, &mut theirs);
    assert!(drawn.people > 0 && drawn.problems.is_empty(), "{drawn:?}");
    assert!(theirs.color == canvas.color && theirs.depth == canvas.depth);
    let points: Vec<[i32; 2]> = (0..600)
        .flat_map(|y| (0..800).map(move |x| [x, y]))
        .collect();
    let changed: Vec<[i32; 2]> = points
        .iter()
        .copied()
        .filter(|&[x, y]| {
            let i = y as usize * 800 + x as usize;
            bare.color[i] != canvas.color[i]
        })
        .collect();
    assert!(
        changed.len() > 200,
        "only {} pixels of people drawn",
        changed.len()
    );
    // A click on a pixel a person was drawn in finds a person; one far
    // from every person finds none. The plumb bob's pixels name the bob
    // itself, not the person holding it.
    let bob = world
        .selected()
        .and_then(|person| sims_people::bob::held_by(world, person));
    let (on_bob, of_people): (Vec<[i32; 2]>, Vec<[i32; 2]>) = changed
        .iter()
        .partition(|&&[x, y]| bob.is_some() && canvas.id_at(x, y) == bob);
    assert!(bob.is_none() || !on_bob.is_empty(), "the bob is not drawn");
    // A click on the bob's pixels finds the bob, not its holder.
    let camera = &view.camera;
    let people_ids = canvas.ids();
    assert!(
        bob.is_none()
            || on_bob
                .iter()
                .all(|&p| pick::noted(world, camera, &people_ids, p, |id| people
                    .is_bob(world, id))
                    == bob),
        "a click on the bob finds something else"
    );
    // A click on a pixel a person was drawn in finds that person, the
    // pixel itself and no reach around it.
    let mut found = std::collections::BTreeSet::new();
    for &[x, y] in &of_people {
        let Some(shown) = canvas.id_at(x, y) else {
            continue;
        };
        let id = pick::noted(world, camera, &people_ids, [x, y], |id| {
            people.is_bob(world, id)
        });
        assert_eq!(id, Some(shown), "at {:?}", [x, y]);
        assert!(world.objects[&shown].person.is_some(), "object {shown}");
        found.insert(shown);
    }
    assert!(!found.is_empty(), "no drawn person is found by a click");
    let far = |&[x, y]: &[i32; 2]| {
        changed
            .iter()
            .all(|&[cx, cy]| (cx - x).abs() > 20 || (cy - y).abs() > 20)
    };
    let far_point = *points
        .iter()
        .find(|p| far(p))
        .expect("a pixel far from every person");
    assert_eq!(
        pick::noted(world, camera, &people_ids, far_point, |id| people
            .is_bob(world, id)),
        None
    );
    // Far from everyone, a click finds an object by the sprite pick, from
    // the lot's depth alone: never a person, and mostly the object the
    // pixel shows (a rectangle nearer the viewer may hold the point too).
    let mut objects = std::collections::BTreeSet::new();
    let (mut shown_objects, mut agree) = (0, 0);
    for point in points.iter().filter(|p| far(p)) {
        let shown = bare.id_at(point[0], point[1]);
        assert_eq!(canvas.id_at(point[0], point[1]), shown, "{point:?}");
        let picked = pick::at(
            &lot,
            &shape,
            camera,
            &canvas,
            &bare.depth,
            &people_ids,
            *point,
            |id| people.is_bob(world, id),
        );
        if shown.is_some() {
            shown_objects += 1;
            agree += usize::from(picked == shown);
        }
        if let Some(id) = picked {
            assert!(world.objects[&id].person.is_none(), "object {id}");
            objects.insert(id);
        }
    }
    // At 100 ticks, 30689 of the 38365 pixels that show an object.
    assert!(
        agree * 4 > shown_objects * 3,
        "the pick finds the shown object at only {agree} of {shown_objects} pixels"
    );
    assert!(objects.len() > 20, "only {} objects found", objects.len());
    // Behind a lot nearer than everyone, nobody is drawn, and a click
    // where they stand finds nobody.
    let mut covered = Canvas::new(800, 600, [0, 0, 0]);
    covered.depth.fill(0);
    people.draw(world, camera, &mut covered);
    let covered = covered.ids();
    for &point in changed.iter().step_by(7) {
        assert_eq!(
            pick::noted(world, camera, &covered, point, |id| people
                .is_bob(world, id)),
            None,
            "{point:?}"
        );
    }
}

#[test]
fn the_player_answers_the_help_dialog_from_the_window() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        answers: Vec::new(),
        ..options(install.clone())
    })
    .expect("the Goth house opens");
    // Tick 2 shows the Help System's dialog, Yes and No, and the lot
    // waits; what was owed beyond it is dropped.
    assert_eq!(game.advance(149_999), 1);
    assert_eq!(game.stopped(), None);
    let shown = game.asking().expect("a dialog waits").shown.clone();
    assert_eq!(shown.answers, &[2, 3]);
    let waiting = game.lot().world().hash();
    // The lot does not go on while it waits.
    assert_eq!(game.run(10), 0);
    assert_eq!(game.lot().world().hash(), waiting);
    game.resize([800, 600]);
    game.render();
    let layout = game.dialog().expect("the dialog is drawn");
    assert_eq!(layout.caller, shown.object);
    assert_eq!(layout.buttons.len(), 2);
    // No, the second button: as `--answers 3` (activates on mouse-up, `0x5e4599`).
    let no = layout.buttons[1];
    let pt = [no.x + no.width / 2, no.y + no.height / 2];
    game.press(pt);
    assert!(game.asking().is_some());
    game.release(pt);
    assert!(game.asking().is_none(), "{:?}", game.stopped());
    // The answered tick ran at once, and the 49.999 ms owed when the
    // dialog came were dropped.
    assert_eq!(game.lot().ticks(), 2);
    assert_eq!(game.lot().world().globals[12], 17);
    assert_eq!(game.advance(1), 0);
    // From there time is owed as before: with that 1 µs, a tick.
    assert_eq!(game.advance(49_999), 1);
    assert_eq!(game.lot().world().globals[12], 0);
    assert_eq!(game.run(197), 197);
    assert_eq!(game.stopped(), None);
    let mut listed = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(listed.run(200), 200);
    assert_eq!(game.lot().world().hash(), listed.lot().world().hash());
    // The dialog is gone once answered.
    game.render();
    assert!(game.dialog().is_none());
}

#[test]
fn the_plumb_bob_spins_by_the_time_passed_in() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(100), 100);
    game.resize([800, 600]);
    let before = game.render().rgb565();
    assert!(!game.spin_due());
    let standing = game.lot().world().hash();
    // Short of a tick each time, so the lot stands still while half a
    // second passes: a quarter turn of the bob (half a turn a second).
    for _ in 0..12 {
        game.pace.restart();
        assert_eq!(game.advance(40_000), 0);
    }
    assert_eq!(game.lot().world().hash(), standing);
    // No tick ran, but the bob is due a new frame, so the window draws.
    assert!(game.spin_due());
    let after = game.render().rgb565();
    assert!(!game.spin_due());
    let changed: Vec<usize> = (0..before.len())
        .filter(|&i| before[i] != after[i])
        .collect();
    assert!(!changed.is_empty(), "the bob did not spin");
    let xs = changed.iter().map(|i| i % 800);
    let ys = changed.iter().map(|i| i / 800);
    let (x0, x1) = (xs.clone().min().unwrap(), xs.max().unwrap());
    let (y0, y1) = (ys.clone().min().unwrap(), ys.max().unwrap());
    // A few pixels of the bob, over Mortimer's head, and nothing else.
    assert!(x1 - x0 < 16 && y1 - y0 < 30, "x {x0}..={x1}, y {y0}..={y1}");
}

#[test]
fn play_mode_runs_the_goths_past_the_hour() {
    let Some(install) = install() else {
        return;
    };
    let options = Options {
        play: true,
        ..options(install)
    };
    let mut game = Game::open(&options).expect("the Goth house opens");
    // Past the hour turning at tick 878, through the errors play mode
    // catches.
    assert_eq!(game.run(3000), 3000);
    assert_eq!(game.stopped(), None);
    assert!(game.errors().len() as u64 <= game.caught());
}

#[test]
fn the_ambience_follows_the_outdoor_share_of_the_screen() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    let center = [400, 300];
    let camera = game.view.camera;
    let mut views = Vec::new();
    for zoom in sims_render::Zoom::ALL {
        for turns in 0..4 {
            game.view.camera = camera.zoomed(zoom, center).rotated(turns, center);
            views.push(game.ambience_view());
        }
    }
    // The walk is the original's (0x570c3e, `sims_audio::ambience::view`),
    // but these views' values have not been compared with a capture of
    // the original's, so this checks only how they order.
    // Zoomed in on the house, less of the screen is outdoors.
    assert!(views.iter().all(|v| (0..=100).contains(v)), "{views:?}");
    assert!(
        views[8..].iter().sum::<i32>() < views[..4].iter().sum::<i32>(),
        "{views:?}"
    );
    // Upstairs, where the house has fewer rooms, more of it is outdoors.
    game.view.camera = camera.zoomed(sims_render::Zoom::Near, center);
    let ground = game.ambience_view();
    game.view.camera.level = 2;
    let upstairs = game.ambience_view();
    assert!(upstairs > ground, "{ground} {upstairs}");
    // A camera far off the lot hears no outdoors, and does not panic.
    for origin in [[i32::MIN, 0], [i32::MAX, i32::MAX], [0, i32::MIN]] {
        game.view.camera.origin = origin;
        assert_eq!(game.ambience_view(), 0);
    }
}

#[test]
fn the_sound_scripts_learn_about_the_goths() {
    use sims_audio::player::Sources;
    let Some(install) = install() else {
        return;
    };
    let game = Game::open(&options(install)).expect("the Goth house opens");
    let world = game.lot().world();
    let snapshot = sims_game::sound::sources(world);
    assert_eq!(snapshot.lot(), i32::from(world.globals[10]));
    assert_eq!(snapshot.lot(), 5);
    let hour = i32::from(world.globals[0]);
    // Cassandra is a child (field 0 is 2 below age 12), Bella a woman
    // and Mortimer a man (person data word 65); field 1 is the age, and
    // 15 to 20 the personality over 10. Skills are 0 in the save.
    let people: Vec<(i32, [i32; 3], [i32; 6])> = world
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| {
            let a = snapshot.objects[&i32::from(id)];
            (a[0], [a[1], a[2], a[11]], a[15..].try_into().unwrap())
        })
        .collect();
    assert_eq!(
        people,
        [
            (2, [9, 0, 0], [40, 50, 0, 70, 20, 70]),
            (1, [27, 0, 0], [70, 50, 0, 30, 30, 70]),
            (0, [27, 0, 0], [40, 40, 0, 70, 60, 40]),
        ]
    );
    for (&id, object) in &world.objects {
        let answers = snapshot.objects[&i32::from(id)];
        // Any object hears the hour and its room's size in tiles.
        assert_eq!(answers[4], hour);
        let room = object.data.get(29).and_then(|r| world.rooms.rooms.get(r));
        assert_eq!(answers[13], room.map_or(100, |r| r.half_tiles / 2));
        match &object.person {
            // Motive 3 over 10, truncated.
            Some(person) => assert_eq!(answers[14], sims_game::sound::tenth(person.motives[3])),
            None => {
                let mut rest = answers;
                (rest[4], rest[13]) = (0, 0);
                assert_eq!(rest, [0; 21], "object {id}");
            }
        }
    }
    // An ID that names nothing is outside every room; field 21 on is
    // refused.
    assert_eq!(snapshot.field(0, 13), Some(100));
    assert_eq!(snapshot.field(-3, 4), Some(hour));
    assert_eq!(snapshot.field(70_000, 0), Some(0));
    assert_eq!(snapshot.field(16, 21), None);
    // Every object is where the lot has it, for its sounds' placement;
    // an ID that names nothing is nowhere.
    for (&id, object) in &world.objects {
        assert_eq!(snapshot.position(i32::from(id)), Some(object.position));
    }
    assert_eq!(snapshot.position(70_000), None);
}

#[test]
fn the_sound_scripts_see_the_goths_where_the_camera_shows_them() {
    use sims_audio::placement;
    use sims_audio::player::{SPL_NORMAL, Sources};
    use sims_game::view::Move;
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    game.resize([800, 600]);
    while game.view.camera.rotation != 0 {
        game.apply(Move::Rotate(true));
    }
    let snapshot = game.sound_sources();
    let camera = game.view.camera;
    let world = game.lot().world();
    let objects: Vec<(u16, &sims_sim::Object)> = world
        .objects
        .iter()
        .filter(|(id, _)| **id > 0)
        .map(|(&id, o)| (id, o))
        .collect();
    assert_eq!(snapshot.screen.len(), objects.len());
    // Unturned, the sound's projection is the original view's for the
    // object's place on the lot's terrain, which is the drawing's at
    // that terrain elevation or a pixel off it on flat tiles.
    let lot_shape = sims_render::Lot::from_world(world).expect("lot shape");
    for &(id, object) in &objects {
        let [x, y, level] = object.position.map(i32::from);
        let view = snapshot.projection(i32::from(id)).unwrap();
        assert_eq!(
            view.at,
            sims_game::sound::object_point_on_lot(&camera, &lot_shape, [x, y, level]),
            "object {id}"
        );
        let corners = sims_game::sound::tile_corners(&lot_shape, &camera, [x >> 4, y >> 4]);
        if corners.iter().all(|&h| h == corners[0]) {
            let elevation = corners[1] * 16;
            let drawn = camera.project_fine([x, y], level, elevation);
            assert!(
                (0..2).all(|i| (view.at[i] - drawn[i]).abs() <= 1),
                "object {id}: {:?} {drawn:?}",
                view.at
            );
        }
        assert_eq!(view.screen, [800, 600]);
        assert_eq!(view.zoom, camera.zoom.level() as i32);
        assert_eq!(view.shown_level, camera.level);
    }
    // The Goths are on the screen at the far zoom the house opens at,
    // where a track's sounds lose 560 of their 1024; nearer, less.
    let people: Vec<u32> = objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|&(id, _)| u32::from(id))
        .collect();
    let far = placement::combine(&people, SPL_NORMAL, &snapshot).unwrap();
    assert!(far.0 <= 1024 - 560, "{far:?}");
    assert!((0..=1024).contains(&far.1), "{far:?}");
    game.apply(Move::ZoomIn);
    let medium = placement::combine(&people, SPL_NORMAL, &game.sound_sources()).unwrap();
    assert!(medium.0 > far.0, "{medium:?} {far:?}");
}
