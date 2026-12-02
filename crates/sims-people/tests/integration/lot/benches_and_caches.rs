//! Mortimer without his book, bench people, and cached poses and
//! skinning.

use super::*;

/// Mortimer standing without his book, at tick 2854, against the live
/// original at 8:05 AM (near zoom, rotation 2, walls down, scroll
/// (280, −2004), which is camera origin (279, −2004) here). He has put
/// the book back and stands by the stairs. The original's animator for
/// person 21 then held, read from its memory:
///
/// - the foreground layer (+0xc) at phase 0.5004169 (+0x28), clip time
///   599 ms (+0x30), duration 1199 ms (+0x20), speed 1 (+0x24) and
///   weight 1 (+0x2c): here `a2o-idle-neutral-trans-stand-Mstand`;
/// - the base layer (+0x14) at phase 0.4792362, clip time 957 ms,
///   duration 1999 ms, speed 1 and weight 1: here `a2o-standing-loop`;
/// - no carry layer (+0x13c);
/// - the head (+0x210 to +0x218) at heading 0.5969, target heading
///   5.896 (both read to four digits) and turn 0, with person data word
///   42 at 8 (not following).
///
/// The five pixels are inside his outline (the face twice, the hair, the
/// trousers, a shoe). Each is his in our frame (the canvas names person
/// 21 there). The original's colours are in 16-bit colour; each check
/// allows 12 per channel. The control frame is the same lot and held
/// objects without the people pass, which must not already match.
///
/// The same `People` follows the lot every tick: while Mortimer carries
/// his book its mesh is in his rendered body, and at 8:05 it is not.
///
/// His outline is checked at eleven edge points against the original
/// screenshot, including the trousers' edges and the lowest row of his
/// shoe that previously missed by a pixel before matching Direct3D 6's
/// integer pixel centres (0x5cf263, 0x5d3b44).
#[test]
fn mortimer_stands_without_his_book_as_the_original_draws_him() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    lot.wait_for_answers();
    let mut people = People::open(&root, &house).unwrap();
    // The parts of Mortimer's rendered body, by appearance name.
    let drawn_parts = |people: &mut People, world: &World| -> Vec<String> {
        let (posed, problems) = people.posed(world, 1);
        assert!(problems.is_empty(), "{problems:?}");
        let mortimer = posed
            .iter()
            .find(|p| p.id == 21)
            .expect("Mortimer is posed");
        mortimer
            .body
            .parts
            .iter()
            .map(|p| p.appearance.clone())
            .collect()
    };
    // The same `People` follows the lot every tick, so the body drawn at
    // the end is the one left after the book is put back.
    let mut book: Option<Vec<String>> = None;
    while lot.ticks() < 2854 {
        lot.step().unwrap();
        let world = lot.world();
        assert_eq!(people.update(world), Vec::<String>::new());
        let held: Vec<String> = world.objects[&21]
            .person
            .as_ref()
            .unwrap()
            .accessories
            .iter()
            .map(|a| a.name.clone())
            .collect();
        if book.is_none() && !held.is_empty() {
            let parts = drawn_parts(&mut people, world);
            for name in &held {
                assert!(parts.contains(name), "{name} is drawn: {parts:?}");
            }
            book = Some(held);
        }
    }
    let held = book.expect("Mortimer carries his book before 8:05");
    assert!(held.iter().any(|n| n.contains("book")), "{held:?}");
    let world = lot.world();
    let parts = drawn_parts(&mut people, world);
    for name in &held {
        assert!(!parts.contains(name), "{name} is still drawn: {parts:?}");
    }
    assert!(!parts.iter().any(|p| p.contains("book")), "{parts:?}");
    // The shared `Body` cache read by `People::posed` (used by the pie-menu
    // portrait renderer) keeps full 8-bit skin texels; 5-6-5 packing happens
    // only on the lot draw path (`Packed565`).
    {
        let (posed, problems) = people.posed(world, 1);
        assert!(problems.is_empty(), "{problems:?}");
        let mortimer_body = posed.iter().find(|p| p.id == 21).unwrap().body;
        assert!(
            mortimer_body
                .parts
                .iter()
                .filter(|p| p.texture_name.is_some())
                .flat_map(|p| p.texture.rgba.as_chunks::<4>().0)
                .any(|px| (px[0] & 0x07) != 0 || (px[1] & 0x03) != 0 || (px[2] & 0x07) != 0),
            "cached skin textures should preserve their original 8-bit low bits"
        );
    }
    let mortimer = world.objects[&21].person.as_ref().unwrap();
    let carried: Vec<&str> = mortimer
        .accessories
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(carried, Vec::<&str>::new(), "the book is put away");
    let animator = &world.animators[&21];
    let layers = [
        (
            animator.foreground.as_ref().unwrap(),
            "a2o-idle-neutral-trans-stand-Mstand",
            0.500_416_9,
            599,
            1199.0,
        ),
        (
            &world.base_layers[&21],
            "a2o-standing-loop",
            0.479_236_2,
            957,
            1999.0,
        ),
    ];
    for (layer, clip, phase, time, duration) in layers {
        assert_eq!(layer.clip, clip);
        assert!(
            (layer.phase.to_f32() - phase).abs() < 1e-6,
            "{clip}: {:?}",
            layer.phase
        );
        assert_eq!(layer.event_time, time, "{clip}");
        assert_eq!(layer.duration.to_f32(), duration, "{clip}");
        assert_eq!(layer.speed.to_f32(), 1.0, "{clip}");
        assert_eq!(layer.weight.to_f32(), 1.0, "{clip}");
    }
    assert!(animator.carry.is_none());
    assert_eq!(animator.head.turn.to_f32(), 0.0);
    assert!((animator.head.heading.to_f32() - 0.5969).abs() < 5e-5);
    assert!((animator.head.target_heading.to_f32() - 5.896).abs() < 5e-4);
    assert_eq!(mortimer.data[42], 8);

    let camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 2,
        level: 1,
        origin: [279, -2004],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw_lot(world, &shape, &mut opened.assets, &camera, &mut canvas);
    let mut lot_only = canvas.clone();
    let drawn = people.draw_on_lot(world, &camera, &mut canvas);
    assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
    for c in [&mut canvas, &mut lot_only] {
        sims_render::draw_held(world, &shape, &mut opened.assets, &camera, c);
    }
    let pixels = [
        ([446, 240], [189, 133, 106]),
        ([435, 255], [213, 153, 123]),
        ([435, 244], [8, 8, 8]),
        ([442, 360], [41, 44, 57]),
        ([446, 382], [16, 16, 16]),
    ];
    for ([x, y], original) in pixels {
        let at = |c: &sims_render::Canvas| c.rgb565()[y * 800 + x];
        let near = |c: [u8; 3]| c.iter().zip(original).all(|(&a, b)| a.abs_diff(b) <= 12);
        assert_eq!(canvas.id_at(x as i32, y as i32), Some(21), "({x}, {y})");
        assert!(near(at(&canvas)), "({x}, {y}): {:?}", at(&canvas));
        assert!(
            !near(at(&lot_only)),
            "({x}, {y}) is the lot's: {:?}",
            at(&lot_only)
        );
    }
    // His outline against the original screenshot: for each, the pixel
    // inside and its neighbour outside (top of the head twice, the shoes'
    // soles including the lowest toe pixel at (449, 386) that Direct3D 6's
    // integer pixel centres align, the left edge at the hair and trousers,
    // and the right edge at the face and trousers). A half-pixel shift back
    // left/up breaks the trousers and toe edges.
    let edges = [
        ([434, 233], [434, 232]),
        ([447, 237], [447, 236]),
        ([437, 384], [437, 385]),
        ([446, 385], [446, 386]),
        ([449, 386], [449, 387]),
        ([431, 268], [430, 268]),
        ([433, 350], [432, 350]),
        ([434, 360], [433, 360]),
        ([450, 247], [451, 247]),
        ([447, 350], [448, 350]),
        ([447, 352], [448, 352]),
    ];
    for ([x, y], [ox, oy]) in edges {
        assert_eq!(canvas.id_at(x, y), Some(21), "({x}, {y}) is his");
        assert_ne!(canvas.id_at(ox, oy), Some(21), "({ox}, {oy}) is not his");
    }
}

#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn bench_people_draw() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut sim_lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load House05");
    for _ in 0..250 {
        let _ = sim_lot.step();
    }
    let world = sim_lot.world();
    let mut people = People::open(&root, &house).expect("open People");
    assert!(people.update(world).is_empty());

    let mut opened = sims_render::open_house(&root, &house).expect("open House05 render");
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 2,
        origin: [0, 0],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    camera.center_on([22 * 16, 26 * 16], [512, 384]);
    let mut base = sims_render::Canvas::new(1024, 768, [0, 0, 0]);
    sims_render::draw_lot(world, &shape, &mut opened.assets, &camera, &mut base);

    // Warm up clips, bodies, and CPU frequency
    let mut canvas = base.clone();
    let drawn = people.draw_on_lot(world, &camera, &mut canvas);
    assert!(
        drawn.people >= 3,
        "expected >=3 placed Sims, got {}",
        drawn.people
    );
    for _ in 0..20 {
        canvas.color.copy_from_slice(&base.color);
        canvas.depth.copy_from_slice(&base.depth);
        let _ = people.update(world);
        people.draw_on_lot(world, &camera, &mut canvas);
    }

    // Measure steady-state update + draw (e.g. 60-120 FPS between 24 Hz sim ticks)
    let iters = 200usize;
    let mut steady_dur = std::time::Duration::ZERO;
    for i in 0..iters {
        canvas.color.copy_from_slice(&base.color);
        canvas.depth.copy_from_slice(&base.depth);
        let t0 = std::time::Instant::now();
        people.set_clock((i as u32) * 16);
        let _ = people.update(world);
        people.draw_on_lot(world, &camera, &mut canvas);
        steady_dur += t0.elapsed();
    }
    let ms = steady_dur.as_secs_f64() * 1000.0 / iters as f64;
    println!(
        "BENCH_PEOPLE steady (update+draw, {} Sims, 1024x768 Near): {ms:.3} ms/frame ({iters} frames)",
        drawn.people
    );

    // Measure draw with changing animator state every frame (forces re-pose + re-skin + raster)
    let mut world2 = world.clone();
    let mut dyn_dur = std::time::Duration::ZERO;
    for i in 0..iters {
        canvas.color.copy_from_slice(&base.color);
        canvas.depth.copy_from_slice(&base.depth);
        for layer in world2.base_layers.values_mut() {
            let phase = (i as f32 * 0.01) % 1.0;
            layer.phase = sims_core::F32::from_f32(phase);
        }
        let t0 = std::time::Instant::now();
        people.set_clock((i as u32) * 16);
        let _ = people.update(&world2);
        people.draw_on_lot(&world2, &camera, &mut canvas);
        dyn_dur += t0.elapsed();
    }
    let ms = dyn_dur.as_secs_f64() * 1000.0 / iters as f64;
    println!(
        "BENCH_PEOPLE dynamic (update+pose+skin+draw, {} Sims, 1024x768 Near): {ms:.3} ms/frame ({iters} frames)",
        drawn.people
    );
}

#[test]
fn cached_pose_and_skinning_match_fresh_people_bit_for_bit() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut sim_lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load House05");
    for _ in 0..250 {
        let _ = sim_lot.step();
    }
    let mut world = sim_lot.world().clone();
    let mut cached_people = People::open(&root, &house).expect("open cached People");
    assert!(cached_people.update(&world).is_empty());

    let mut opened = sims_render::open_house(&root, &house).expect("open House05 render");
    let shape = sims_render::Lot::from_world(&world).unwrap();
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 2,
        origin: [0, 0],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    camera.center_on([22 * 16, 26 * 16], [512, 384]);
    let mut base = sims_render::Canvas::new(1024, 768, [0, 0, 0]);
    sims_render::draw_lot(&world, &shape, &mut opened.assets, &camera, &mut base);

    // 1. Prime cache, then render a steady-state frame and compare against a fresh People.
    let mut c1 = base.clone();
    cached_people.draw_on_lot(&world, &camera, &mut c1);
    let mut c_steady = base.clone();
    assert!(cached_people.update(&world).is_empty());
    cached_people.draw_on_lot(&world, &camera, &mut c_steady);
    assert_eq!(c1.color, c_steady.color);
    assert_eq!(c1.depth, c_steady.depth);
    assert_eq!(c1.ids(), c_steady.ids());

    // 2. Mutate phase, head turn, and position; cached People must invalidate and match fresh People bit-for-bit.
    for layer in world.base_layers.values_mut() {
        layer.phase = sims_core::F32::from_f32((layer.phase.to_f32() + 0.37) % 1.0);
    }
    for anim in world.animators.values_mut() {
        anim.head.turn = sims_core::F32::from_f32(0.5);
        anim.position[0] = sims_core::F32::from_f32(anim.position[0].to_f32() + 2.0);
    }
    let mut c_cached_dyn = base.clone();
    assert!(cached_people.update(&world).is_empty());
    cached_people.draw_on_lot(&world, &camera, &mut c_cached_dyn);

    let mut fresh_people = People::open(&root, &house).expect("open fresh People");
    assert!(fresh_people.update(&world).is_empty());
    let mut c_fresh_dyn = base.clone();
    fresh_people.draw_on_lot(&world, &camera, &mut c_fresh_dyn);

    assert_eq!(c_cached_dyn.color, c_fresh_dyn.color);
    assert_eq!(c_cached_dyn.depth, c_fresh_dyn.depth);
    assert_eq!(c_cached_dyn.ids(), c_fresh_dyn.ids());
}
