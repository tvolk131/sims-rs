//! Posture clips, people above the levels shown, room light and lamps,
//! and benches in use.

use super::*;

/// A person whose base slot holds a posture's clip and whose playback the
/// simulation does not keep is posed again when the clip's name changes,
/// though the clock has not, and rests when it has none (0x5904af).
#[test]
fn a_posture_clips_name_is_part_of_the_pose() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    let cast = Cast::of_house(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 16);
    solo.base_layers.remove(&16);
    let animator = solo.animators.get_mut(&16).unwrap();
    animator.base = sims_sim::animator::Base::Posture;
    animator.foreground = None;
    animator.carry = None;
    let object = solo.objects.get_mut(&16).unwrap();
    let definition = object.guid;
    object.person.as_mut().unwrap().animations[2].clear();
    let person = object.person.clone().unwrap();
    let definition = solo.characters.definition(definition);
    let names: Vec<Option<String>> = (0..3)
        .map(|posture| cast.base_clip(definition, &person, "adult", posture))
        .collect();
    assert!(names[0].is_some() && names[0] != names[1], "{names:?}");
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
    let draw = |people: &mut People, world: &World| {
        assert_eq!(people.update(world), Vec::<String>::new());
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        assert_eq!(people.draw_on_lot(world, &camera, &mut canvas).people, 1);
        canvas.color
    };
    let mut frames = Vec::new();
    for posture in [0, 1, 0] {
        solo.animators.get_mut(&16).unwrap().posture = posture;
        let kept = draw(&mut people, &solo);
        let mut fresh = People::open(&root, &house).unwrap();
        assert!(kept == draw(&mut fresh, &solo), "posture {posture}");
        frames.push(kept);
    }
    assert!(frames[0] != frames[1] && frames[0] == frames[2]);
}

/// A person one level above the top one shown is drawn while person word
/// 40 is set (0x4ab611 to 0x4ab62b), and not otherwise.
#[test]
fn a_person_above_the_levels_shown_is_drawn_while_word_40_is_set() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1000 {
        lot.step().unwrap();
    }
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 18);
    assert_eq!(World::tile(solo.objects[&18].position)[2], 2);
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [400, -350],
        walls: Walls::Down,
        focus: Default::default(),
    };
    for (word, drawn) in [(0, 0), (1, 1)] {
        let person = solo.objects.get_mut(&18).unwrap().person.as_mut();
        person.unwrap().data[40] = word;
        assert_eq!(people.update(&solo), Vec::<String>::new());
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        let report = people.draw_on_lot(&solo, &camera, &mut canvas);
        assert_eq!(report.people, drawn, "word 40 = {word}");
        let covers = pixels(&canvas).any(|(x, y)| canvas.id_at(x, y) == Some(18));
        assert_eq!(covers, drawn == 1, "word 40 = {word}");
    }
}

/// Each Goth is lit at the light of the room they stand in, held between
/// a half and full light. A little after 7 in the morning (tick 1100)
/// Mortimer reads on the porch, outdoors in daylight; Cassandra is
/// indoors in room 4, at its light; and Bella is upstairs in a room whose
/// light is 0, which shows 0.8 because someone is in it.
#[test]
fn each_person_is_lit_at_their_rooms_light() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let world = lot.world();
    let level = |id| sims_people::lot::level(world, id, 0);
    let room = |id: u16| world.room_at(world.objects[&id].position).unwrap();
    assert_eq!((room(21), level(21)), (0, 1.0));
    let kitchen = sims_render::lot::room_light(&world.rooms.rooms[&room(16)]);
    assert_eq!((room(16), level(16)), (4, f32::from(kitchen) / 255.0));
    assert!(level(16) > 0.5 && level(16) < 1.0, "{}", level(16));
    assert_eq!((room(18), level(18)), (1025, 204.0 / 255.0));
}

/// At 8 in the morning (tick 2675) Mortimer stands at the bookcase in room
/// 4, whose two lamps are on, as they are in the original then (track 2's
/// recording of its day has data word 16 at 1 on both). The nearer, four
/// tiles away, lights him at full strength from in front of the viewer;
/// the farther, five tiles away, faintly, twice. Cassandra, outside room 4,
/// takes no lamp.
#[test]
fn the_lamps_of_a_persons_room_light_them() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 2675 {
        lot.step().unwrap();
    }
    let world = lot.world();
    let at = |id: u16| {
        let animator = &world.animators[&id];
        let mut root = placement(animator).unwrap().translation;
        let fine = [animator.position[0], animator.position[1]];
        root.y = sims_sim::head::ground_height(world, fine).unwrap().to_f32();
        root
    };
    let room = |id: u16| world.room_at(world.objects[&id].position).unwrap();
    assert_eq!(room(21), 4);
    let lit: Vec<u16> = world
        .objects
        .iter()
        .filter(|(_, o)| sims_render::lot::gives_light(o))
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(lit, [71, 194]);
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let eye = sims_people::lot::View::new(&camera).eye((800, 600));
    let lamps = sims_people::lot::lamps(world, 1, at(21), eye);
    // The farther lamp's tile is listed twice in room 4, so it lights
    // twice.
    assert_eq!(lamps.len(), 3, "{lamps:?}");
    assert_eq!(lamps[0].strength, 1.0);
    assert!(
        lamps[1].strength > 0.01 && lamps[1].strength < 0.1,
        "{lamps:?}"
    );
    assert_eq!(lamps[1], lamps[2]);
    // Direct3D 6's `D3DLIGHT_PARALLELPOINT` computes the parallel light
    // direction from the view-space origin (the house camera's eye) towards
    // the lamp's `dvPosition`, which at rotation 0 points away from the
    // viewer (+x, -y, +z in our drawing frame).
    assert!(
        lamps[0].towards.x > 0.5 && lamps[0].towards.y < 0.0 && lamps[0].towards.z > 0.5,
        "{lamps:?}"
    );
    assert_ne!(room(16), 4);
    assert!(sims_people::lot::lamps(world, 1, at(16), eye).is_empty());
    // And the drawing takes them: with both lamps off, Mortimer is drawn
    // darker, and nobody else changes.
    let mut people = People::open(&root, &house).unwrap();
    assert_eq!(people.update(world), Vec::<String>::new());
    let base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    let mut draw = |world: &World| {
        let mut canvas = base.clone();
        let drawn = people.draw_on_lot(world, &camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        canvas
    };
    let lit = draw(world);
    let mut dark = world.clone();
    for lamp in [71, 194] {
        dark.objects.get_mut(&lamp).unwrap().data[16] = 0;
    }
    assert!(sims_people::lot::lamps(&dark, 1, at(21), eye).is_empty());
    let unlit = draw(&dark);
    let changed: Vec<usize> = (0..lit.color.len())
        .filter(|&i| lit.color[i] != unlit.color[i])
        .collect();
    assert!(changed.len() > 300, "{}", changed.len());
    let sum = |canvas: &sims_render::Canvas| -> u64 {
        changed
            .iter()
            .map(|&i| {
                sims_render::unpack_rgb(canvas.color[i])
                    .iter()
                    .map(|&c| u64::from(c))
                    .sum::<u64>()
            })
            .sum()
    };
    assert!(sum(&lit) > sum(&unlit) + changed.len() as u64 * 6);
}

/// A Sim on a bench, behind its backrest: in a state where Mortimer
/// (person 21) reads on the porch bench (174), as in a screenshot of the
/// original at near zoom (7:12 AM, rotation 2, camera origin (591, −2018),
/// walls down; our frame aligns with it at offset (0, 0)), the backrest's
/// soft top edge blends over his coat, because the original draws the
/// bench after its people (0x4aacb9, 0x4aa1d7). Drawn into the lot under
/// him, the edge blends over the floor. The original shows (32, 16, 8)
/// and (65, 32, 8) at the two pixels compared, in 16-bit colour; each
/// check allows 12 per channel.
#[test]
fn a_bench_in_use_draws_after_the_sim_on_it() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    lot.wait_for_answers();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1260 {
        lot.step().unwrap();
    }
    let world = lot.world();
    // Both porch benches hold someone, and Mortimer holds the plumb bob.
    // Object 67, next to person 18 on their tile, is not held.
    assert_eq!(
        sims_render::holds_person(world),
        [173, 174, 383].into_iter().collect()
    );
    assert_eq!(people.update(world), Vec::<String>::new());
    let camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 2,
        level: 1,
        origin: [591, -2018],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut frame = |passes: bool| {
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        if passes {
            sims_render::draw_lot(world, &shape, &mut opened.assets, &camera, &mut canvas);
        } else {
            sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut canvas);
        }
        let drawn = people.draw_on_lot(world, &camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        if passes {
            sims_render::draw_held(world, &shape, &mut opened.assets, &camera, &mut canvas);
        }
        canvas
    };
    let [after, under] = [frame(true), frame(false)];
    for ([x, y], original) in [([385, 311], [32, 16, 8]), ([405, 305], [65, 32, 8])] {
        let at = |c: &sims_render::Canvas| c.rgb565()[y * 800 + x];
        let near = |c: [u8; 3]| c.iter().zip(original).all(|(&a, b)| a.abs_diff(b) <= 12);
        assert!(near(at(&after)), "({x}, {y}): {:?}", at(&after));
        assert!(!near(at(&under)), "({x}, {y}): {:?}", at(&under));
    }
}
