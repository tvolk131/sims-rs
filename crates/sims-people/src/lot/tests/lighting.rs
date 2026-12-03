//! The standard light, lamps and level lighting.

use super::*;

/// The light keeps its place relative to the viewer as the view
/// turns.
#[test]
fn the_light_turns_with_the_view() {
    let at = |rotation| {
        let view = View::new(&camera(Zoom::Medium, rotation));
        let light = view.light();
        // The light's direction in the view's fine terms.
        let (a, _) = view.place(light);
        let (o, _) = view.place(Vec3::ZERO);
        ([a[0] - o[0], a[1] - o[1]], light.y)
    };
    let first = at(0);
    for rotation in 1..4 {
        let (d, y) = at(rotation);
        assert!((d[0] - first.0[0]).abs() < 1e-4 && (d[1] - first.0[1]).abs() < 1e-4);
        assert_eq!(y, first.1);
    }
    let turned = Vec3::new(-STANDARD_LIGHT.x, STANDARD_LIGHT.y, -STANDARD_LIGHT.z);
    assert_eq!(View::new(&camera(Zoom::Far, 0)).light(), turned);
}

/// At every rotation the standard light is above and behind the
/// viewer, straight back along the view: its fine x and y in the view
/// are equal and grow, towards the viewer, as the house camera's eye
/// does. The lot renderer draws a larger fine position lower on the
/// screen, nearer.
#[test]
fn the_standard_light_is_above_and_behind_the_viewer() {
    for rotation in 0..4 {
        let view = View::new(&camera(Zoom::Medium, rotation));
        let light = view.light();
        let (a, _) = view.place(light);
        let (o, _) = view.place(Vec3::ZERO);
        let [x, y] = [a[0] - o[0], a[1] - o[1]];
        assert!(
            x > 0.0 && y > 0.0 && (x - y).abs() < 0.1 * x.abs(),
            "{x} {y}"
        );
        assert!(light.y > 0.0);
        // Towards the viewer is down the screen.
        let [_, near] = view.screen(a, 0.0, 1);
        let [_, middle] = view.screen(o, 0.0, 1);
        assert!(near > middle, "{near} {middle}, rotation {rotation}");
    }
}

/// A lamp adds its warm light channel by channel on the side facing
/// it, each channel held to 1; with no lamps the shade is the grey
/// one, and a side away from the lamp takes nothing from it.
#[test]
fn a_lamps_strength_falls_off_between_15_and_20_units() {
    assert_eq!(lamp_strength(0.0), Some(1.0));
    assert_eq!(lamp_strength(224.9), Some(1.0));
    assert_eq!(lamp_strength(225.0), Some(1.0));
    assert_eq!(lamp_strength(227.0), Some(0.5));
    assert_eq!(lamp_strength(400.0), Some(1.0 / 88.5));
    assert_eq!(lamp_strength(400.01), None);
}

/// `lamps` treats each lit room lamp as a Direct3D 6
/// `D3DLIGHT_PARALLELPOINT` light (`0x4673d0` → `0x5d0d0b`): direction is
/// `(light - eye).normalize()` (depending on camera `eye`, not the
/// person's position `at`), while strength follows the squared distance
/// between `at` and `light`. When `eye == light`, direction is zero
/// rather than NaN.
#[test]
fn room_lamps_use_parallel_point_direction_from_camera_eye() {
    let mut world = World::empty();
    world.size = 64;
    let full = sims_sim::FULL_SIZE as usize;
    let mut map = vec![0i16; full * full];
    for x in 10..=20 {
        for y in 10..=20 {
            map[x * full + y] = 4;
        }
    }
    world.rooms.map = [map, Vec::new()];
    let room = sims_sim::rooms::Room {
        tiles: vec![[12, 12, 1]],
        ..Default::default()
    };
    world.rooms.rooms.insert(4, room);
    let mut data = vec![0i16; 64];
    (data[16], data[40], data[51]) = (1, 0x400, 25);
    world.objects.insert(
        71,
        sims_sim::Object {
            id: 71,
            guid: 0,
            footprint: [0; 4],
            position: [12 * 16 + 8, 12 * 16 + 8, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );

    let light_pos = Vec3::new(
        -(200.0) / FINE_PER_UNIT,
        LAMP_HEIGHT,
        -(200.0) / FINE_PER_UNIT,
    );
    let eye = Vec3::new(100.0, 100.0, 100.0);
    let expected_dir = (light_pos - eye).normalize();

    // Two people on opposite sides of the lamp receive the exact same
    // parallel-point direction, with different distance-based strengths
    // (near: d² = 43 < 225 → 1.0; far: d² = 245.5 ∈ (225, 400) → attenuated).
    let near_at = Vec3::new(-(184.0) / FINE_PER_UNIT, 0.0, -(184.0) / FINE_PER_UNIT);
    let far_at = Vec3::new(-(256.0) / FINE_PER_UNIT, 0.0, -(256.0) / FINE_PER_UNIT);
    let near_lamps = lamps(&world, 1, near_at, eye);
    let far_lamps = lamps(&world, 1, far_at, eye);
    assert_eq!(near_lamps.len(), 1);
    assert_eq!(far_lamps.len(), 1);
    assert_eq!(near_lamps[0].towards, expected_dir);
    assert_eq!(far_lamps[0].towards, expected_dir);
    assert_eq!(near_lamps[0].strength, 1.0);
    assert!(far_lamps[0].strength < 1.0 && far_lamps[0].strength > 0.0);

    // Degenerate eye == light produces zero direction, not NaN.
    let degenerate = lamps(&world, 1, near_at, light_pos);
    assert_eq!(degenerate[0].towards, Vec3::ZERO);

    // Shortening an 800×600 viewport to 800×500 (expanded live strip)
    // shifts the far-zoom eye by ≈ 6.629 units and changes the lamp
    // direction accordingly.
    let far_view = View::new(&Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [367, -130],
        walls: Walls::Cutaway,
        focus: Default::default(),
    });
    let full_dir = lamps(&world, 1, near_at, far_view.eye((800, 600)))[0].towards;
    let strip_dir = lamps(&world, 1, near_at, far_view.eye((800, 500)))[0].towards;
    assert!(
        (full_dir - strip_dir).length() > 1e-2,
        "full={full_dir:?} strip={strip_dir:?}"
    );
}

/// The level lift is the offset `place_on` adds, at every rotation:
/// a point moved by it is placed where `place_on` puts the point,
/// but for the floor height the lot renderer raises a level by.
#[test]
fn the_level_lift_is_the_offset_place_on_adds() {
    let floor = sims_render::Zoom::Near.floor_height() as f32;
    let p = Vec3::new(-20.0, 3.5, -30.0);
    for rotation in 0..4 {
        let view = View::new(&camera(Zoom::Medium, rotation));
        assert_eq!(view.level_lift(1), Vec3::new(0.0, 0.0, 0.0));
        let (fine, elevation) = view.place(p + view.level_lift(2));
        let (want, want_elevation) = view.place_on(p, 2);
        for axis in 0..2 {
            assert!(
                (fine[axis] - want[axis]).abs() < 1e-3,
                "{rotation}: {fine:?} {want:?}"
            );
        }
        assert!(
            (elevation - floor - want_elevation).abs() < 1e-3,
            "{rotation}"
        );
    }
}

#[test]
fn a_lamp_adds_its_warm_light_facing_it() {
    let half = Lighting::standard(STANDARD_LIGHT, 0.5);
    let away = -STANDARD_LIGHT.normalize();
    assert_eq!(half.shade_with(away, &[]), Shade::Grey(half.shade(away)));
    let lamp = Lamp {
        towards: away,
        strength: 0.25,
    };
    let Shade::Colour(lit) = half.shade_with(away, &[lamp]) else {
        panic!("a lamp gives a coloured shade");
    };
    let grey = 128.0 / 255.0;
    for (channel, colour) in lit.into_iter().zip(crate::raster::LAMP_COLOUR) {
        assert!((channel - (grey + 0.25 * colour)).abs() < 1e-6, "{lit:?}");
    }
    assert_eq!(
        half.shade_with(-away, &[lamp]),
        Shade::Colour([1.0; 3]),
        "the side facing the standard light is already full"
    );
    let full = Lamp {
        towards: away,
        strength: 1.0,
    };
    assert_eq!(half.shade_with(away, &[full]), Shade::Colour([1.0; 3]));
}

/// At full light a person is at full light all over; at half light
/// the side away from the light is at the ambient grey, 128/255, and
/// the side facing it at full light. A person the world does not know
/// is at full light.
#[test]
fn the_level_sets_the_ambient_grey_and_the_lights_strength() {
    assert_eq!(level(&World::empty(), 7, 0), 1.0);
    // After dark nothing is lit above 0.8.
    let mut night = World::empty();
    night.globals = vec![0; 32];
    night.globals[4] = 2;
    assert_eq!(level(&night, 7, 0), f32::from_bits(0x3f4c_cccd));
    let towards = STANDARD_LIGHT.normalize();
    let full = Lighting::standard(STANDARD_LIGHT, 1.0);
    assert_eq!(full.shade(-towards), 1.0);
    let half = Lighting::standard(STANDARD_LIGHT, 0.5);
    assert_eq!(half.shade(-towards), 128.0 / 255.0);
    assert_eq!(half.shade(towards), 1.0);
    // At an angle, the light adds its strength times the cosine: at
    // 60° from the light, half its strength.
    let side = Vec3::new(towards.z, 0.0, -towards.x).normalize();
    let tilted = (towards * 0.5 + side * (3.0f32.sqrt() / 2.0)).normalize();
    assert!((tilted.dot(towards) - 0.5).abs() < 1e-6);
    assert!((half.shade(tilted) - (128.0 / 255.0 + 0.25)).abs() < 1e-6);
}

/// `LitLamps` preserves every detail of the reference room-tile scan:
/// duplicate entries in `room.tiles`, multiple lit lamps on the same tile
/// in ascending ID order, and enforcing the `ROOM_LAMPS` (6) cap *before*
/// filtering by distance (`lamp_strength`).
#[test]
fn indexed_lit_lamps_match_reference_scan_with_duplicates_and_cap() {
    let mut world = World::empty();
    world.size = 64;
    let full = FULL_SIDE;
    let mut map = vec![0i16; full * full];
    map[12 * full + 12] = 7;
    world.rooms.map = [map, Vec::new()];
    world.rooms.rooms.insert(
        7,
        sims_sim::rooms::Room {
            tiles: vec![
                [12, 12, 1],
                [12, 12, 1],
                [50, 50, 1],
                [50, 50, 1],
                [13, 12, 1],
            ],
            ..Default::default()
        },
    );
    let mk_lamp = |id: u16, fx: i32, fy: i32| {
        let mut data = vec![0i16; 64];
        (data[16], data[40], data[51]) = (1, 0x400, 25);
        sims_sim::Object {
            id,
            guid: 0,
            footprint: [0; 4],
            position: [fx, fy, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    };
    // Two lit lamps on the same tile with distinct fine coordinates so
    // ID ordering produces distinct direction and strength bits.
    world
        .objects
        .insert(10, mk_lamp(10, 12 * 16 + 2, 12 * 16 + 3));
    world
        .objects
        .insert(20, mk_lamp(20, 12 * 16 + 14, 12 * 16 + 13));
    // Out-of-range lamp listed twice before tile (13, 12): must consume
    // slots 5 and 6 of ROOM_LAMPS before distance filtering.
    world
        .objects
        .insert(30, mk_lamp(30, 50 * 16 + 7, 50 * 16 + 9));
    // Nearby lamp on tile (13, 12) that would be #7 and must be dropped.
    world
        .objects
        .insert(40, mk_lamp(40, 13 * 16 + 6, 12 * 16 + 11));

    let at = Vec3::new(-(12.5 * 3.0), 0.0, -(12.5 * 3.0));
    let eye = Vec3::new(100.0, 100.0, 100.0);

    let reference_lamps = |world: &World, level: i32, at: Vec3, eye: Vec3| -> Vec<Lamp> {
        let fine = [-at.z, -at.x].map(|u| (u * FINE_PER_UNIT).round() as i32);
        let [x, y] = fine.map(|f| f.div_euclid(16));
        let full = sims_sim::FULL_SIZE as i32;
        let room = world.rooms.map[(level - 1) as usize][(x * full + y) as usize];
        let room = &world.rooms.rooms[&room];
        let mut selected = Vec::new();
        'tiles: for &tile in &room.tiles {
            let tile = tile.map(i32::from);
            for o in world.objects.values() {
                if sims_render::lot::gives_light(o)
                    && World::tile(o.position).map(i32::from) == tile
                {
                    selected.push(o);
                    if selected.len() == ROOM_LAMPS {
                        break 'tiles;
                    }
                }
            }
        }
        selected
            .into_iter()
            .filter_map(|lamp| {
                let [fx, fy, _] = lamp.position;
                let ground = sims_sim::head::ground_height(
                    world,
                    [F32::from_f32(fx as f32), F32::from_f32(fy as f32)],
                )
                .map_or(0.0, F32::to_f32);
                let light = Vec3::new(
                    -(fy as f32) / FINE_PER_UNIT,
                    ground + LAMP_HEIGHT,
                    -(fx as f32) / FINE_PER_UNIT,
                );
                let from = at - light;
                Some(Lamp {
                    towards: (light - eye).normalize(),
                    strength: lamp_strength(from.dot(from))?,
                })
            })
            .collect()
    };

    let bits = |ls: &[Lamp]| -> Vec<([u32; 3], u32)> {
        ls.iter()
            .map(|l| {
                (
                    [l.towards.x, l.towards.y, l.towards.z].map(f32::to_bits),
                    l.strength.to_bits(),
                )
            })
            .collect()
    };

    let got = lamps(&world, 1, at, eye);
    let want = reference_lamps(&world, 1, at, eye);
    assert_eq!(got.len(), 4);
    assert_ne!(
        bits(&got[0..1]),
        bits(&got[1..2]),
        "same-tile lamps must have distinct light vectors to pin ordering"
    );
    assert_eq!(bits(&got), bits(&want));
}

/// The light [`level`] gives a person standing at `position` seen at
/// camera `rotation`.
fn person_light(world: &mut World, position: [i32; 3], rotation: u8) -> f32 {
    world.objects.insert(
        7,
        sims_sim::Object {
            id: 7,
            guid: 0,
            footprint: [0; 4],
            position,
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data: Vec::new(),
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    level(world, 7, rotation)
}

/// A world 64 tiles a side whose ground level has rooms 1, 2 and 3 lit at
/// 0.6, 0.7 and 0.8, tile (8, 8) in room 3, and the ground wall array
/// (saved 8-byte cells) with no segments.
fn split_tile_world() -> World {
    use sims_sim::rooms::Room;
    let mut world = World::empty();
    world.size = 64;
    let full = sims_sim::FULL_SIZE as usize;
    let mut map = vec![0i16; full * full];
    map[8 * full + 8] = 3;
    world.rooms.map = [map, Vec::new()];
    let room = |light: f32| Room {
        half_tiles: 2,
        light: sims_core::F32::from_f32(light),
        ..Room::default()
    };
    world.rooms.rooms.insert(1, room(0.6));
    world.rooms.rooms.insert(2, room(0.7));
    world.rooms.rooms.insert(3, room(0.8));
    world.arrays.insert(
        sims_sim::load::WALLS[0],
        sims_formats::lot::Array {
            width: full,
            height: full,
            stride: 8,
            encoding: 0,
            data: vec![0; full * full * 8],
        },
    );
    world
}

/// Splits ground tile (`x`, `y`) by the wall `segments`, its halves in the
/// stored order `halves` (triangle, room).
fn split_tile(world: &mut World, x: u8, y: u8, segments: u8, halves: [(u8, i16); 2]) {
    use sims_sim::rooms::{Half, NO_ROOM};
    let full = sims_sim::FULL_SIZE as usize;
    let cell = usize::from(x) * full + usize::from(y);
    world.rooms.map[0][cell] = NO_ROOM;
    world
        .arrays
        .get_mut(&sims_sim::load::WALLS[0])
        .unwrap()
        .data[cell * 8] = segments;
    let half = |(triangle, room): (u8, i16)| Half { triangle, room };
    world.rooms.halves.insert([1, x, y], halves.map(half));
}

/// On a tile a diagonal wall splits, a person takes the light of the
/// triangle they stand in as the camera sees it, unrounded
/// (0x467515..0x46767f): a point on the diagonal is in the view's
/// triangle 1 or 4 (`ja` at 0x4675f1 and 0x46762c), the position turned
/// about 1023 (0x47bc1f) and each triangle with the camera (0x467586).
#[test]
fn a_person_on_a_split_tile_takes_their_triangles_light() {
    use sims_render::lot::{ASCENDING, DESCENDING};
    let mut world = split_tile_world();
    // The stored order puts the other triangle first, so a point on the
    // diagonal is not settled by falling back to the first half.
    split_tile(&mut world, 2, 2, DESCENDING, [(2, 2), (4, 1)]);
    split_tile(&mut world, 5, 5, ASCENDING, [(3, 2), (1, 1)]);
    // Descending wall: 4 holds (0, 0), 2 holds (1, 1). Away from the
    // diagonal the triangle is the same at every rotation; on it, only the
    // unturned view puts the point in 4.
    for rotation in 0..4 {
        assert_eq!(person_light(&mut world, [32 + 3, 32 + 3, 1], rotation), 0.6);
        assert_eq!(
            person_light(&mut world, [32 + 12, 32 + 12, 1], rotation),
            0.7
        );
        // Ascending wall: 1 holds (0, 1), 3 holds (1, 0).
        assert_eq!(
            person_light(&mut world, [80 + 2, 80 + 12, 1], rotation),
            0.6
        );
        assert_eq!(
            person_light(&mut world, [80 + 12, 80 + 2, 1], rotation),
            0.7
        );
        // A whole tile takes its room's light byte over 255.
        assert_eq!(
            person_light(&mut world, [128 + 8, 128 + 8, 1], rotation),
            204.0 / 255.0
        );
    }
    let on_diagonal = |world: &mut World, position| {
        (0..4)
            .map(|rotation| person_light(world, position, rotation))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        on_diagonal(&mut world, [32 + 8, 32 + 8, 1]),
        [0.6, 0.7, 0.7, 0.7]
    );
    assert_eq!(
        on_diagonal(&mut world, [80 + 6, 80 + 6, 1]),
        [0.6, 0.6, 0.7, 0.7]
    );
}

/// A split tile whose ascending wall shares the cell with another segment
/// loses its diagonal from the view record at rotations 1 to 3 (0x53bc11
/// stops its walk at 0x20, 0x53be39..0x53be4b), so 0x467482 takes the
/// ascending test there (0x4675ab). At rotations 1 and 3 the first half's
/// turned triangle is 2 or 4, which that test never gives, so every point
/// takes the second half (0x467636..0x467642); at 0 and 2 the side
/// follows the point. A descending wall beside another segment keeps its
/// diagonal, so its side follows the point at every rotation, and so does
/// an ascending wall alone. Shipped content has no such cell: the wall
/// tool refuses a diagonal with anything else (0x53beb7).
#[test]
fn a_person_on_a_lost_diagonal_tile_takes_the_second_half_at_odd_turns() {
    use sims_render::lot::{ASCENDING, DESCENDING, EAST, SOUTH, WEST, view_segments};
    let mut world = split_tile_world();
    // Rooms by triangle: 3 and 4 in room 2 (0.7), 1 and 2 in room 1 (0.6).
    split_tile(&mut world, 5, 5, ASCENDING | EAST, [(3, 2), (1, 1)]);
    split_tile(&mut world, 11, 11, DESCENDING | WEST, [(4, 2), (2, 1)]);
    split_tile(&mut world, 14, 14, ASCENDING, [(3, 2), (1, 1)]);
    assert_eq!(view_segments(ASCENDING | EAST, 0), ASCENDING | EAST);
    for rotation in 1..4 {
        assert_eq!(
            view_segments(ASCENDING | EAST, rotation) & (ASCENDING | DESCENDING),
            0
        );
    }
    assert_eq!(view_segments(ASCENDING | EAST, 1), SOUTH);
    let at_every_rotation = |world: &mut World, position| {
        (0..4)
            .map(|rotation| person_light(world, position, rotation))
            .collect::<Vec<_>>()
    };
    // Lost diagonal: triangle 3's point (1, 0) side and triangle 1's
    // (0, 1) side.
    assert_eq!(
        at_every_rotation(&mut world, [80 + 12, 80 + 2, 1]),
        [0.7, 0.6, 0.7, 0.6]
    );
    assert_eq!(
        at_every_rotation(&mut world, [80 + 2, 80 + 12, 1]),
        [0.6, 0.6, 0.6, 0.6]
    );
    // Descending wall beside a west wall: 4 at (0, 0), 2 at (1, 1).
    assert_eq!(
        at_every_rotation(&mut world, [176 + 3, 176 + 3, 1]),
        [0.7, 0.7, 0.7, 0.7]
    );
    assert_eq!(
        at_every_rotation(&mut world, [176 + 12, 176 + 12, 1]),
        [0.6, 0.6, 0.6, 0.6]
    );
    // The same ascending wall alone keeps its diagonal.
    assert_eq!(
        at_every_rotation(&mut world, [224 + 12, 224 + 2, 1]),
        [0.7, 0.7, 0.7, 0.7]
    );
    assert_eq!(
        at_every_rotation(&mut world, [224 + 2, 224 + 12, 1]),
        [0.6, 0.6, 0.6, 0.6]
    );
    // The same cell in the loaded 14-byte layout reads the same.
    let full = sims_sim::FULL_SIZE as usize;
    let saved = world.arrays.get(&sims_sim::load::WALLS[0]).unwrap().clone();
    let mut loaded = vec![0u8; full * full * 14];
    for cell in 0..full * full {
        loaded[cell * 14] = saved.data[cell * 8];
    }
    world.arrays.insert(
        sims_sim::load::WALLS[0],
        sims_formats::lot::Array {
            stride: 14,
            data: loaded,
            ..saved
        },
    );
    assert_eq!(
        at_every_rotation(&mut world, [80 + 12, 80 + 2, 1]),
        [0.7, 0.6, 0.7, 0.6]
    );
}
