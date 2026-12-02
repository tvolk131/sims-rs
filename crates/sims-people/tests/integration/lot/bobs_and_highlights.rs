//! The plumb bob, hidden people, the pointed person and poses on the
//! edge tiles.

use super::*;

/// The bob's green: green well above red and blue, and bright.
fn bob_green([r, g, b]: [u8; 3]) -> bool {
    let [r, g, b] = [r, g, b].map(i32::from);
    g > r + 50 && g > b + 50 && g > 120
}

/// The plumb bob over the selected person: in a state where Mortimer
/// (person 21) reads on the porch bench, as in a screenshot of the
/// original at medium zoom (7:38 AM, camera origin (335, −560), cutaway),
/// its green pixels span the box the original's do, x 427 to 434 and
/// y 74 to 97, within a pixel in x and two pixels in y; the pixels inside
/// the box are not compared one by one. Taken out of his head slot, it is
/// not drawn.
#[test]
fn the_plumb_bob_floats_over_the_selected_persons_head() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let world = lot.world();
    assert_eq!(world.selected(), Some(21));
    assert_eq!(sims_people::bob::held_by(world, 21), Some(383));
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut base);
    assert_eq!(people.update(world), Vec::<String>::new());
    let mut green = |world: &World| {
        let mut canvas = base.clone();
        let drawn = people.draw_on_lot(world, &camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        let found: Vec<(i32, i32)> = pixels(&canvas)
            .filter(|&(x, y)| (400..470).contains(&x) && (50..130).contains(&y))
            .filter(|&(x, y)| bob_green(canvas.pixel_rgb(x as usize, y as usize)))
            .collect();
        (found, canvas)
    };
    let (found, canvas) = green(world);
    assert!(found.len() > 60, "{}", found.len());
    let xs = found.iter().map(|p| p.0);
    let ys = found.iter().map(|p| p.1);
    let [x0, x1, y0, y1] = [
        xs.clone().min().unwrap(),
        xs.max().unwrap(),
        ys.clone().min().unwrap(),
        ys.max().unwrap(),
    ];
    assert!(
        (x0 - 427).abs() <= 1 && (x1 - 434).abs() <= 1,
        "x {x0}..{x1}"
    );
    // At spin 0 under Direct3D 6's integer pixel centres, the bob's sharp
    // top and bottom tips (2.1 units ≈ 27.4 medium-zoom px) land on a pixel
    // column and reach y = 72..=99, within 2 px of the 7:38 AM screenshot's
    // 74..=97 at a different spin and pose.
    assert!((y0 - 74).abs() <= 2 && (y1 - 97).abs() <= 2, "y {y0}..{y1}");
    // Brighter on the viewer's left than on the right, as in the
    // screenshot.
    let middle = (x0 + x1) / 2;
    let mean = |side: &dyn Fn(i32) -> bool| {
        let g: Vec<u32> = found
            .iter()
            .filter(|p| side(p.0))
            .map(|&(x, y)| u32::from(canvas.pixel_rgb(x as usize, y as usize)[1]))
            .collect();
        g.iter().sum::<u32>() / g.len() as u32
    };
    assert!(mean(&|x| x < middle) > mean(&|x| x > middle));
    // Its pixels name the bob, not Mortimer.
    assert!(found.iter().all(|&(x, y)| canvas.id_at(x, y) == Some(383)));
    // Out of the slot, no bob.
    let mut without = world.clone();
    without.objects.get_mut(&21).unwrap().slots[2].object = 0;
    assert_eq!(green(&without).0, Vec::new());
}

/// A hidden person (object data word 34) is not drawn, nor what they
/// hold, but the standard bob in their head slot is (0x4aad39, 0x459dc2,
/// 0x5862b2). A date or star bob is not then, nor over a holder with bit
/// 0 of person word 74, and a hidden bob never is.
#[test]
fn a_hidden_person_shows_only_the_standard_bob() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    let cast = Cast::of_house(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 21);
    let shape = sims_render::Lot::from_world(&solo).unwrap();
    let mut base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw(&solo, &shape, &mut opened.assets, &camera, &mut base);
    // Something in view, put in Mortimer's carry slot.
    let carried = pixels(&base)
        .filter_map(|(x, y)| base.id_at(x, y))
        .find(|id| solo.objects[id].slots.iter().all(|s| s.object == 0))
        .expect("a plain object is in view");
    let position = solo.objects[&21].position;
    let object = solo.objects.get_mut(&carried).unwrap();
    object.position = position;
    object.data[2] = 21;
    object.data[3] = 0;
    solo.objects.get_mut(&21).unwrap().slots[1].object = carried as i16;
    assert!(sims_render::held_by(&solo, 21).contains(&carried));
    base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw_lot(&solo, &shape, &mut opened.assets, &camera, &mut base);
    // The pixels Mortimer, the bob and what he holds cover.
    let mut covered_at = |world: &World, camera: &LotCamera| {
        assert_eq!(people.update(world), Vec::<String>::new());
        let mut canvas = base.clone();
        let drawn = people.draw_on_lot(world, camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        let attach = people.held_attach(camera);
        sims_render::draw_held_with_attach(
            world,
            &shape,
            &mut opened.assets,
            camera,
            Default::default(),
            &attach,
            &mut canvas,
        );
        let count = |wanted: &dyn Fn(u16) -> bool| {
            pixels(&canvas)
                .filter(|&(x, y)| canvas.id_at(x, y).is_some_and(wanted))
                .count()
        };
        let in_hand = count(&|id| id == carried);
        (
            drawn.people,
            count(&|id| id == 21),
            count(&|id| id == 383),
            in_hand,
        )
    };
    let (n, body, bob, book) = covered_at(&solo, &camera);
    assert!(
        n == 1 && body > 200 && bob > 60 && book > 0,
        "{n} {body} {bob} {book}"
    );
    let mut hidden = solo.clone();
    hidden.objects.get_mut(&21).unwrap().data[34] = 1;
    assert_eq!(covered_at(&hidden, &camera), (0, 0, bob, 0));
    // Above the top level shown, word 40 shows the person alone: the bob
    // is an object of its own.
    let mut above = solo.clone();
    let person = above.objects.get_mut(&21).unwrap().person.as_mut();
    person.unwrap().data[40] = 1;
    let (n, body, bob_above, _) = covered_at(&above, &LotCamera { level: 0, ..camera });
    assert!(
        n == 1 && body > 200 && bob_above == 0,
        "{n} {body} {bob_above}"
    );
    // The bob's own tile and level decide, not its holder's (0x4ab581):
    // up a level, or on the lot's edge, it is not drawn over him.
    let person_at = solo.objects[&21].position;
    for moved in [
        [person_at[0], person_at[1], person_at[2] + 1],
        [8, person_at[1], person_at[2]],
    ] {
        let mut away = solo.clone();
        away.objects.get_mut(&383).unwrap().position = moved;
        let (n, body, bob, _) = covered_at(&away, &camera);
        assert!(
            n == 1 && body > 200 && bob == 0,
            "{moved:?} {n} {body} {bob}"
        );
    }
    let mut no_bob = solo.clone();
    no_bob.objects.get_mut(&383).unwrap().data[34] = 1;
    let (n, body, bob, _) = covered_at(&no_bob, &camera);
    assert!(n == 1 && body > 200 && bob == 0, "{n} {body} {bob}");
    let others: Vec<u32> = lot
        .catalog()
        .objects
        .iter()
        .map(|o| o.guid)
        .filter(|&guid| {
            let mode = cast
                .animated_suit(guid)
                .and_then(|suit| sims_people::bob::Mode::of_suit(&suit));
            mode.is_some_and(|mode| mode != sims_people::bob::Mode::Arrow)
        })
        .collect();
    for guid in others {
        let mut other = solo.clone();
        other.objects.get_mut(&383).unwrap().guid = guid;
        assert!(covered_at(&other, &camera).2 > 0);
        let mut flagged = other.clone();
        let person = flagged.objects.get_mut(&21).unwrap().person.as_mut();
        person.unwrap().data[74] = 1;
        let (n, body, bob, _) = covered_at(&flagged, &camera);
        assert!(n == 1 && body > 200 && bob == 0, "{n} {body} {bob}");
        other.objects.get_mut(&21).unwrap().data[34] = 1;
        assert_eq!(covered_at(&other, &camera), (0, 0, 0, 0));
    }
}

/// What a hidden person holds is not drawn by the lot renderer alone
/// either, which knows no one's attach points.
#[test]
fn what_a_hidden_person_holds_needs_no_attach_points_to_hide() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let mut world = lot.world().clone();
    let shape = sims_render::Lot::from_world(&world).unwrap();
    let mut seen = |world: &World, wanted: Option<u16>| {
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut canvas);
        pixels(&canvas)
            .filter_map(|(x, y)| canvas.id_at(x, y))
            .find(|id| match wanted {
                Some(wanted) => *id == wanted,
                None => world.objects[id].slots.iter().all(|s| s.object == 0),
            })
    };
    let carried = seen(&world, None).expect("a plain object is in view");
    let position = world.objects[&21].position;
    let object = world.objects.get_mut(&carried).unwrap();
    object.position = position;
    object.data[2] = 21;
    object.data[3] = 0;
    world.objects.get_mut(&21).unwrap().slots[1].object = carried as i16;
    assert_eq!(seen(&world, Some(carried)), Some(carried));
    world.objects.get_mut(&21).unwrap().data[34] = 1;
    assert_eq!(seen(&world, Some(carried)), None);
    // Nor with no slot to hold it at: no entry of the list names it and
    // its own slot word is -1 (0x459dbb ends the draw first).
    world.objects.get_mut(&21).unwrap().slots[1].object = 0;
    world.objects.get_mut(&carried).unwrap().data[3] = -1;
    assert_eq!(seen(&world, Some(carried)), None);
}

/// The person under the pointer goes to full light over 250 ms of the
/// clock and back again after (0x590ddb to 0x590e13), and at once while
/// the clock is 0.
#[test]
fn the_pointed_person_fades_to_full_light_and_back() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    // Cassandra, in room 4 at its light, below full.
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 16);
    assert!(sims_people::lot::level(&solo, 16, 0) < 1.0);
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let [x, y, _] = solo.objects[&16].position;
    camera.center_on([x, y], [400, 300]);
    assert_eq!(people.update(&solo), Vec::<String>::new());
    let mut drawn = |pointed: Option<u16>, clock: u32| {
        people.set_pointed(pointed);
        people.set_clock(clock);
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        let report = people.draw_on_lot(&solo, &camera, &mut canvas);
        assert_eq!(report.people, 1);
        (canvas.color, people.level_fading())
    };
    let (room, _) = drawn(None, 0);
    let (full, fading) = drawn(Some(16), 0);
    assert!(room != full && !fading);
    // Someone else under the pointer is not them.
    assert_eq!(drawn(Some(21), 0), (room.clone(), false));
    assert_eq!(drawn(None, 1000), (room.clone(), false));
    assert_eq!(drawn(Some(16), 2000), (room.clone(), true));
    let (between, fading) = drawn(Some(16), 2125);
    assert!(fading && between != room && between != full);
    assert_eq!(drawn(Some(16), 2250), (full.clone(), false));
    assert_eq!(drawn(None, 3000), (full, true));
    assert_eq!(drawn(None, 3250), (room.clone(), false));
    // A fade ends with the draws of the person: not drawn, none is under
    // way, and one who comes back has their room's level.
    assert!(drawn(Some(16), 4000).1);
    let mut gone = solo.clone();
    gone.animators.remove(&16);
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    assert_eq!(people.draw_on_lot(&gone, &camera, &mut canvas).people, 0);
    assert!(!people.level_fading());
    people.set_pointed(None);
    people.set_clock(4100);
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    people.draw_on_lot(&solo, &camera, &mut canvas);
    assert!(canvas.color == room && !people.level_fading());
}

/// Poses are given for everyone on the lot, at any top level, its
/// outermost tiles too: only a draw leaves those out.
#[test]
fn poses_are_given_on_the_lots_outermost_tiles() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 16);
    solo.objects.get_mut(&16).unwrap().position[0] = 8;
    assert_eq!(people.update(&solo), Vec::<String>::new());
    for top in [1, i32::MAX] {
        let ids: Vec<u16> = people.posed(&solo, top).0.iter().map(|p| p.id).collect();
        assert_eq!(ids, [16], "top {top}");
    }
    assert!(people.posed(&solo, 0).0.is_empty());
    let camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    assert_eq!(people.draw_on_lot(&solo, &camera, &mut canvas).people, 0);
}
