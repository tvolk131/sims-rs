//! The moving pass: people and holders, censor depth, and the objects drawn.

use super::*;

#[test]
fn draw_moving_pass_interleaves_people_and_holders_by_view_tile_and_slot_order() {
    use sims_formats::saved_objects::Slot;

    const GUID_CARRIED: u32 = 0x3344_0001;
    const GUID_BENCH: u32 = 0x3344_0002;
    const GUID_SEATED_CARRIED: u32 = 0x3344_0003;

    let lot = flat_lot(0);
    let pos_p1 = [10 * 16 + 8, 10 * 16 + 8, 1];
    let pos_bench = [11 * 16 + 8, 10 * 16 + 8, 1];

    let mut world = World::empty();
    let mut p1 = person_object(10, pos_p1);
    p1.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 11,
        },
    ];
    world.objects.insert(10, p1);
    world.objects.insert(
        11,
        object(
            11,
            GUID_CARRIED,
            pos_p1,
            &[
                (CONTAINER, 10),
                (CONTAINER_SLOT, 0),
                (LINK_SLOT, 1),
                (BEFORE, 10),
            ],
        ),
    );

    let mut bench = object(20, GUID_BENCH, pos_bench, &[]);
    bench.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 21,
        },
    ];
    world.objects.insert(20, bench);
    let mut p2 = person_object(21, pos_bench);
    p2.data[CONTAINER] = 20;
    p2.data[CONTAINER_SLOT] = 0;
    p2.data[LINK_SLOT] = 1;
    p2.data[BEFORE] = 20;
    p2.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 22,
        },
    ];
    world.objects.insert(21, p2);
    world.objects.insert(
        22,
        object(
            22,
            GUID_SEATED_CARRIED,
            pos_bench,
            &[
                (CONTAINER, 21),
                (CONTAINER_SLOT, 0),
                (LINK_SLOT, 1),
                (BEFORE, 21),
            ],
        ),
    );

    let run_rotation = |rotation: u8| {
        let base_cam = Camera {
            zoom: Zoom::Near,
            rotation,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::Focus::default(),
        };
        let bench_screen0 = object_screen(&base_cam, &lot, pos_bench);
        let camera = Camera {
            origin: [48 - bench_screen0[0], 48 - bench_screen0[1]],
            ..base_cam
        };
        let target = object_screen(&camera, &lot, pos_bench);
        // Place both carried objects' palm attach points right at `pos_bench`
        // so `11`, `20`, and `22` overlap on the exact same screen pixel (`target`).
        let attach_at_bench = PersonAttach {
            palm: Some([pos_bench[0] as f32, pos_bench[1] as f32, 0.0]),
            head_top: Some([pos_bench[0] as f32, pos_bench[1] as f32, 8.0]),
            pelvis: None,
        };
        let person_moving = vec![(10, attach_at_bench), (21, attach_at_bench)];
        let fallback = BTreeMap::from([(10, attach_at_bench), (21, attach_at_bench)]);

        let mut assets = Assets::synthetic_for_tests();
        let dir = view_direction(0, &camera);
        // Offset `22` by `+2` px horizontally so `px` tests `11` vs `20`
        // directly (proving the bench sprite actually draws and interleaves
        // with `11`), while `px + 2` tests `20` vs `22` (proving `bench`
        // draws before its seated person's carried sprite `22`).
        for (guid, sprite_id, rgb, offset_x) in [
            (GUID_CARRIED, 1, [220, 40, 40], 0),
            (GUID_BENCH, 2, [40, 220, 40], 0),
            (GUID_SEATED_CARRIED, 3, [40, 40, 220], 2),
        ] {
            assets.insert_test_object(
                guid,
                100,
                dir,
                Zoom::Near,
                vec![crate::assets::Part {
                    image: crate::canvas::Image {
                        width: 4,
                        height: 4,
                        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(16),
                        depth: None,
                    },
                    sprite: sprite_id,
                    offset: [offset_x, 0],
                    flip: false,
                    luminous: true,
                    legacy_no_depth: true,
                    object: [0.0; 3],
                }],
            );
        }

        let mut canvas = Canvas::new(96, 96, [0, 0, 0]);
        let mut headline_order = Vec::new();
        let held_drawn = draw_moving_pass_highlighted(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            RenderOptions::default(),
            &person_moving,
            &fallback,
            &NO_HIGHLIGHTS,
            &mut canvas,
            |person| {
                headline_order.push(person);
                None
            },
            |_| {},
        );
        assert_eq!(held_drawn, BTreeSet::from([11, 22]));
        let px = (target[0] + OBJECT_COLUMN) as usize;
        let py = (target[1] - 1) as usize;
        let pair_rgb = crate::canvas::unpack_rgb(canvas.color[py * canvas.width + px]);
        let pair_id = canvas.id_at(px as i32, py as i32);
        let triple_rgb = crate::canvas::unpack_rgb(canvas.color[py * canvas.width + px + 2]);
        let triple_id = canvas.id_at((px + 2) as i32, py as i32);
        (headline_order, pair_rgb, pair_id, triple_rgb, triple_id)
    };

    // Rotation 0: person 10 `(10, 10)` is farther than bench 20 `(11, 10)`,
    // so order is `10(11)` -> `20` -> `21(22)`.
    // At `px` (`11` vs `20`), bench `20` (green) wins; at `px + 2`, `22` (blue) wins.
    let (order0, pair_rgb0, pair_id0, triple_rgb0, triple_id0) = run_rotation(0);
    assert_eq!(order0, vec![10, 21]);
    assert_eq!(pair_rgb0, [40, 220, 40]);
    assert_eq!(pair_id0, Some(20));
    assert_eq!(triple_rgb0, [40, 40, 220]);
    assert_eq!(triple_id0, Some(22));

    // Rotation 2: bench 20 `(11, 10)` is farther than person 10 `(10, 10)`,
    // so order reverses to `20` -> `21(22)` -> `10(11)`.
    // At both `px` and `px + 2`, `11` (red) wins.
    let (order2, pair_rgb2, pair_id2, triple_rgb2, triple_id2) = run_rotation(2);
    assert_eq!(order2, vec![21, 10]);
    assert_eq!(pair_rgb2, [220, 40, 40]);
    assert_eq!(pair_id2, Some(11));
    assert_eq!(triple_rgb2, [220, 40, 40]);
    assert_eq!(triple_id2, Some(11));
}

#[test]
fn draw_moving_pass_respects_person_slot_order_nested_people_hidden_parent_and_stale_slots() {
    use sims_formats::saved_objects::Slot;

    const GUID_CARRIER: u32 = 0x3344_0010;
    const GUID_HIDDEN_ITEM: u32 = 0x3344_0011;
    const GUID_HOLDER: u32 = 0x3344_0012;

    let lot = flat_lot(0);
    let pos_far = [10 * 16 + 8, 10 * 16 + 8, 1];
    let pos_mid = [11 * 16 + 8, 10 * 16 + 8, 1];
    let pos_near = [12 * 16 + 8, 10 * 16 + 8, 1];

    let mut world = World::empty();

    // 1. Nested `parent(10) -> slot 0 carrier(11) -> slot 0 nested_person(12)`
    //    plus a skipped slot-1 person(13) that must not run under parent(10)'s
    //    slot walk (`0x459dc0..0x45a047` skips slot 1).
    let mut parent = person_object(10, pos_far);
    parent.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 11,
        }, // script slot 0
        Slot {
            unknown: 0,
            object: 13,
        }, // script slot 1 (skipped by 0x459dc0)
    ];
    world.objects.insert(10, parent);

    let mut carrier = object(
        11,
        GUID_CARRIER,
        pos_far,
        &[
            (CONTAINER, 10),
            (CONTAINER_SLOT, 0),
            (LINK_SLOT, 1),
            (BEFORE, 10),
        ],
    );
    carrier.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 12,
        },
    ];
    world.objects.insert(11, carrier);

    let mut nested = person_object(12, pos_far);
    nested.data[CONTAINER] = 11;
    nested.data[CONTAINER_SLOT] = 0;
    nested.data[LINK_SLOT] = 1;
    nested.data[BEFORE] = 11;
    world.objects.insert(12, nested);

    let mut slot1_item = object(
        13,
        GUID_HIDDEN_ITEM,
        pos_far,
        &[
            (CONTAINER, 10),
            (CONTAINER_SLOT, 1),
            (LINK_SLOT, 2),
            (BEFORE, 10),
        ],
    );
    slot1_item.slots = vec![Slot {
        unknown: 0,
        object: 0,
    }];
    world.objects.insert(13, slot1_item);

    // 2. Hidden person `20` holding `21` in slot 0: must return early
    //    (`0x459dbb`) without drawing `21` or calling `headline_for(20)`.
    let mut hidden_p = person_object(20, pos_mid);
    hidden_p.data[HIDDEN] = 1;
    hidden_p.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 21,
        },
    ];
    world.objects.insert(20, hidden_p);
    world.objects.insert(
        21,
        object(
            21,
            GUID_HIDDEN_ITEM,
            pos_mid,
            &[
                (CONTAINER, 20),
                (CONTAINER_SLOT, 0),
                (LINK_SLOT, 1),
                (BEFORE, 20),
            ],
        ),
    );

    // 3. Cross-root stale slot: earlier holder `30` (`pos_far`) has a real
    //    occupant `31` in slot 0 (so `30` enters `holds_person` and IS
    //    visited by the moving pass) plus a stale slot 1 for person `41`,
    //    whose link words actually name later holder `40` (`pos_near`).
    //    `30` must NOT steal `41`.
    let mut holder_a = object(30, GUID_HOLDER, pos_far, &[]);
    holder_a.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 31,
        }, // real occupant so `holder_a` is visited
        Slot {
            unknown: 0,
            object: 41,
        }, // stale slot entry
    ];
    world.objects.insert(30, holder_a);

    let mut p_holder_a = person_object(31, pos_far);
    p_holder_a.data[CONTAINER] = 30;
    p_holder_a.data[CONTAINER_SLOT] = 0;
    p_holder_a.data[LINK_SLOT] = 1;
    p_holder_a.data[BEFORE] = 30;
    world.objects.insert(31, p_holder_a);

    let mut holder_b = object(40, GUID_HOLDER, pos_near, &[]);
    holder_b.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 41,
        },
    ];
    world.objects.insert(40, holder_b);

    let mut p_claimed = person_object(41, pos_near);
    p_claimed.data[CONTAINER] = 40;
    p_claimed.data[CONTAINER_SLOT] = 0;
    p_claimed.data[LINK_SLOT] = 1;
    p_claimed.data[BEFORE] = 40;
    world.objects.insert(41, p_claimed);

    // 4. Same-root stale slot: bench `50` (`pos_near`) holds hidden person
    //    `51` in slot 0 and visible person `52` in slot 1. Hidden `51` has
    //    a stale slot 0 pointing to `52` (same root `50`, different
    //    immediate holder `50 != 51`). `51`'s skip pass must NOT suppress
    //    `52`'s real branch.
    let mut bench_same_root = object(50, GUID_HOLDER, pos_near, &[]);
    bench_same_root.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 51,
        },
        Slot {
            unknown: 0,
            object: 52,
        },
    ];
    world.objects.insert(50, bench_same_root);

    let mut hidden_sibling = person_object(51, pos_near);
    hidden_sibling.data[HIDDEN] = 1;
    hidden_sibling.data[CONTAINER] = 50;
    hidden_sibling.data[CONTAINER_SLOT] = 0;
    hidden_sibling.data[LINK_SLOT] = 1;
    hidden_sibling.data[BEFORE] = 50;
    hidden_sibling.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 52,
        }, // stale slot pointing to sibling `52`
    ];
    world.objects.insert(51, hidden_sibling);

    let mut visible_sibling = person_object(52, pos_near);
    visible_sibling.data[CONTAINER] = 50;
    visible_sibling.data[CONTAINER_SLOT] = 1;
    visible_sibling.data[LINK_SLOT] = 2;
    visible_sibling.data[BEFORE] = 50;
    world.objects.insert(52, visible_sibling);

    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let screen0 = object_screen(&base_cam, &lot, pos_far);
    let camera = Camera {
        origin: [48 - screen0[0], 48 - screen0[1]],
        ..base_cam
    };
    let attach = PersonAttach {
        palm: Some([pos_far[0] as f32, pos_far[1] as f32, 0.0]),
        head_top: Some([pos_far[0] as f32, pos_far[1] as f32, 8.0]),
        pelvis: None,
    };
    let person_moving = vec![
        (10, attach),
        (12, attach),
        (20, attach),
        (31, attach),
        (41, attach),
        (51, attach),
        (52, attach),
    ];
    let fallback = BTreeMap::from([
        (10, attach),
        (12, attach),
        (20, attach),
        (31, attach),
        (41, attach),
        (51, attach),
        (52, attach),
    ]);

    let mut assets = Assets::synthetic_for_tests();
    let dir = view_direction(0, &camera);
    for (guid, sprite_id, rgb) in [
        (GUID_CARRIER, 10, [200, 120, 40]),
        (GUID_HIDDEN_ITEM, 11, [240, 20, 240]),
        (GUID_HOLDER, 12, [40, 200, 120]),
    ] {
        assets.insert_test_object(
            guid,
            100,
            dir,
            Zoom::Near,
            vec![crate::assets::Part {
                image: crate::canvas::Image {
                    width: 4,
                    height: 4,
                    rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(16),
                    depth: None,
                },
                sprite: sprite_id,
                offset: [0, 0],
                flip: false,
                luminous: true,
                legacy_no_depth: true,
                object: [0.0; 3],
            }],
        );
    }

    let mut canvas = Canvas::new(96, 96, [0, 0, 0]);
    let mut headline_order = Vec::new();
    let held_drawn = draw_moving_pass_highlighted(
        &world,
        &lot,
        &mut assets,
        &camera,
        (96, 96),
        RenderOptions::default(),
        &person_moving,
        &fallback,
        &NO_HIGHLIGHTS,
        &mut canvas,
        |person| {
            headline_order.push(person);
            None
        },
        |_| {},
    );

    // Order check:
    // - `pos_far`: root `10` -> nested `12` BEFORE parent `10`; visited
    //   root `30` draws occupant `31` and ignores stale slot `41`.
    // - `pos_mid`: hidden `20` returns early.
    // - `pos_near`: root `40` draws `41`; root `50` skips hidden `51`
    //   without suppressing sibling `52`.
    assert_eq!(headline_order, vec![12, 10, 31, 41, 52]);
    assert!(
        canvas.drawn(30).is_some(),
        "stale holder 30 must be visited"
    );
    assert!(held_drawn.contains(&11));
    assert!(!held_drawn.contains(&13), "slot 1 must be skipped");
    assert!(canvas.drawn(13).is_none(), "slot 1 item must not draw");
    assert!(
        canvas.drawn(21).is_none(),
        "hidden person's slot 0 item must not draw"
    );
}

#[test]
fn canvas_censor_depth_tracking_tracks_moving_sprites_independent_of_3d_mesh() {
    let lot = flat_lot(0);
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let screen0 = object_screen(&base_cam, &lot, pos);
    let camera = Camera {
        origin: [48 - screen0[0], 48 - screen0[1]],
        ..base_cam
    };
    let depth = Depth::new(&camera);
    let (_, anchor) = place_moved(&depth, &camera, &lot, [pos[0], pos[1]], 1, 0.0);
    let far_lot = crate::EMPTY_DEPTH - 10;
    let lot_depth = vec![far_lot; 96 * 96];

    // 1. Color-only kind-7 headline picture (`0x49b994`) changes color but
    //    leaves `censor_depth` at static `lot_depth`.
    let pic = crate::canvas::Image {
        width: 4,
        height: 4,
        rgba: [240, 200, 40, 255].repeat(16),
        depth: None,
    };
    let mut pic_canvas = Canvas::new(96, 96, [10, 20, 30]);
    pic_canvas.begin_censor_depth_tracking(&lot_depth);
    let mut drawn_pic = None;
    blit_headline_picture(
        &pic,
        48,
        48,
        camera.zoom.level(),
        96,
        96,
        &depth,
        anchor,
        &mut pic_canvas,
        &mut drawn_pic,
    );
    assert!(drawn_pic.is_some(), "kind-7 picture must draw");
    let pic_cd = pic_canvas.take_censor_depth().expect("censor depth");
    assert!(
        pic_cd.iter().all(|&d| d == far_lot),
        "color-only kind-7 headline picture must not modify censor_depth"
    );

    // 2. Depth-writing SPR2 headline sprite updates `censor_depth` when it
    //    wins the depth test (including exact equal depth + identical color),
    //    while leaving `censor_depth` untouched when occluded behind a closer
    //    3D person mesh (so visible Sim pixels stay mosaicked).
    let spr = crate::assets::HeadlineSprite {
        image: crate::canvas::Image {
            width: 4,
            height: 4,
            rgba: [10, 20, 30, 255].repeat(16),
            depth: Some(vec![10; 16]),
        },
        left: 0,
    };
    let mut spr_canvas = Canvas::new(96, 96, [10, 20, 30]);
    spr_canvas.depth.fill(5); // closer 3D person mesh in front of sprite
    spr_canvas.begin_censor_depth_tracking(&lot_depth);
    let mut d_occluded = None;
    blit_headline_sprite(
        &spr,
        48,
        48,
        96,
        96,
        &depth,
        anchor,
        &mut spr_canvas,
        &mut d_occluded,
    );
    let occluded_spr_cd = spr_canvas.take_censor_depth().expect("censor depth");
    assert!(
        occluded_spr_cd.iter().all(|&d| d == far_lot),
        "SPR2 headline occluded behind a closer 3D mesh must not exclude that Sim pixel from censoring"
    );
    let expected_spr_d = depth
        .sprite(anchor, 10)
        .expect("sprite depth")
        .clamp(0, crate::depth::EMPTY) as u16;
    spr_canvas.depth.fill(expected_spr_d); // exact equal depth + identical color
    spr_canvas.begin_censor_depth_tracking(&lot_depth);
    let mut d2 = None;
    blit_headline_sprite(
        &spr,
        48,
        48,
        96,
        96,
        &depth,
        anchor,
        &mut spr_canvas,
        &mut d2,
    );
    assert!(d2.is_some());
    let spr_cd = spr_canvas.take_censor_depth().expect("censor depth");
    assert!(
        spr_cd.contains(&expected_spr_d),
        "winning equal-depth identical-color SPR2 headline write must update censor_depth"
    );

    // 3. Depth-writing object sprite leaves `censor_depth` untouched when
    //    occluded by a closer 3D mesh, updates `censor_depth` on a winning
    //    equal-depth identical-color write, and `legacy_no_depth` never
    //    modifies `censor_depth`.
    const GUID_DEPTH: u32 = 0x3344_0020;
    const GUID_COLOR_ONLY: u32 = 0x3344_0021;
    let mut world = World::empty();
    world.objects.insert(1, object(1, GUID_DEPTH, pos, &[]));
    world
        .objects
        .insert(2, object(2, GUID_COLOR_ONLY, pos, &[]));
    let mut assets = Assets::synthetic_for_tests();
    let dir = view_direction(0, &camera);
    assets.insert_test_object(
        GUID_DEPTH,
        100,
        dir,
        Zoom::Near,
        vec![crate::assets::Part {
            image: crate::canvas::Image {
                width: 4,
                height: 4,
                rgba: [10, 20, 30, 255].repeat(16),
                depth: Some(vec![10; 16]),
            },
            sprite: 1,
            offset: [0, 0],
            flip: false,
            luminous: true,
            legacy_no_depth: false,
            object: [0.0; 3],
        }],
    );
    assets.insert_test_object(
        GUID_COLOR_ONLY,
        100,
        dir,
        Zoom::Near,
        vec![crate::assets::Part {
            image: crate::canvas::Image {
                width: 4,
                height: 4,
                rgba: [220, 220, 40, 255].repeat(16),
                depth: None,
            },
            sprite: 2,
            offset: [0, 0],
            flip: false,
            luminous: true,
            legacy_no_depth: true,
            object: [0.0; 3],
        }],
    );

    let mesh_rgb = crate::canvas::pack_rgb([10, 20, 30]);
    let mut obj_canvas = Canvas::new(96, 96, [10, 20, 30]);
    obj_canvas.depth.fill(5); // closer 3D mesh everywhere
    obj_canvas.begin_censor_depth_tracking(&lot_depth);
    draw_set(
        &world,
        &lot,
        &mut assets,
        &camera,
        RenderOptions::default(),
        &BTreeMap::new(),
        BTreeSet::from([1]),
        &NO_HIGHLIGHTS,
        &mut obj_canvas,
    );
    let occluded_obj_cd = obj_canvas.take_censor_depth().expect("censor depth");
    assert!(
        occluded_obj_cd.iter().all(|&d| d == far_lot),
        "object sprite occluded behind a closer 3D mesh must leave censor_depth at static lot so Sim stays mosaicked"
    );
    assert!(
        obj_canvas.color.iter().all(|&c| c == mesh_rgb),
        "3D mesh color in front of sprite must remain untouched on the main canvas"
    );

    // Winning equal-depth identical-color draw updates `censor_depth`.
    obj_canvas.depth.fill(far_lot);
    draw_set(
        &world,
        &lot,
        &mut assets,
        &camera,
        RenderOptions::default(),
        &BTreeMap::new(),
        BTreeSet::from([1]),
        &NO_HIGHLIGHTS,
        &mut obj_canvas,
    );
    obj_canvas.begin_censor_depth_tracking(&lot_depth);
    draw_set(
        &world,
        &lot,
        &mut assets,
        &camera,
        RenderOptions::default(),
        &BTreeMap::new(),
        BTreeSet::from([1]),
        &NO_HIGHLIGHTS,
        &mut obj_canvas,
    );
    let obj_cd = obj_canvas.take_censor_depth().expect("censor depth");
    assert!(
        obj_cd.iter().any(|&d| d < far_lot),
        "winning equal-depth identical-color object sprite write must update censor_depth"
    );

    // Drawing color-only `2` leaves `censor_depth` untouched.
    obj_canvas.depth.fill(far_lot);
    obj_canvas.begin_censor_depth_tracking(&lot_depth);
    draw_set(
        &world,
        &lot,
        &mut assets,
        &camera,
        RenderOptions::default(),
        &BTreeMap::new(),
        BTreeSet::from([2]),
        &NO_HIGHLIGHTS,
        &mut obj_canvas,
    );
    let legacy_cd = obj_canvas.take_censor_depth().expect("censor depth");
    assert!(
        legacy_cd.iter().all(|&d| d == far_lot),
        "legacy_no_depth color-only object sprite must not modify censor_depth"
    );
}
#[test]
fn moving_pass_objects_includes_animated_and_transient_and_excludes_preview() {
    use sims_formats::saved_objects::Slot;

    const GUID_STATIC: u32 = 0x5566_0001;
    const GUID_ANIM: u32 = 0x5566_0002;
    const GUID_HOLDER: u32 = 0x5566_0003;
    const GUID_TRANSIENT: u32 = 0x5566_0004;
    const GUID_PREVIEW: u32 = 0x5566_0005;
    const GUID_NO_GFX_ANIM: u32 = 0x5566_0006;
    const GUID_NO_GFX_HOLDER: u32 = 0x5566_0007;
    const GUID_CURSOR: u32 = 0x5566_0008;

    let mut world = World::empty();
    let pos = [5 * 16 + 8, 5 * 16 + 8, 1];
    // 1: static object
    world.objects.insert(1, object(1, GUID_STATIC, pos, &[]));
    // 2: animated root with graphics
    world.objects.insert(2, object(2, GUID_ANIM, pos, &[]));
    // 3: static table holding animated child 4 in slot 0
    let mut table = object(3, GUID_HOLDER, pos, &[]);
    table.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 4,
        },
    ];
    let mut child = object(4, GUID_ANIM, pos, &[(CONTAINER, 3), (CONTAINER_SLOT, 0)]);
    child.data.resize(BEFORE.max(LINK_SLOT) + 1, 0);
    child.data[BEFORE] = 3;
    child.data[LINK_SLOT] = 1;
    world.objects.insert(3, table);
    world.objects.insert(4, child);
    // 5: transiently moving unheld root with graphics
    world.objects.insert(5, object(5, GUID_TRANSIENT, pos, &[]));
    // 6 + 16: two-part Buy Mode cursor; 7: multipart held lead; 8: off-lot
    // multipart sibling of 7 (even if animated + transiently moving, ALL
    // parts stay in Pass::Lot and draw at their cursor overrides with the
    // red blocked preview tint!).
    let mut cursor_lead = object(6, GUID_CURSOR, pos, &[]);
    cursor_lead.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
        parent: 0,
        group: [0; 3],
        offset: [0, 0, 0],
    }));
    let mut cursor_sibling = object(16, GUID_CURSOR, [pos[0] + 16, pos[1], 1], &[]);
    cursor_sibling.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
        parent: 6,
        group: [0; 3],
        offset: [1, 0, 0],
    }));
    let mut held_lead = object(7, GUID_PREVIEW, [-16, -16, 1], &[]);
    held_lead.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
        parent: 0,
        group: [0; 3],
        offset: [0, 0, 0],
    }));
    let mut held_sibling = object(8, GUID_PREVIEW, [-16, -16, 1], &[]);
    held_sibling.multipart = Some(Box::new(sims_formats::saved_objects::Multipart {
        parent: 7,
        group: [0; 3],
        offset: [1, 0, 0],
    }));
    world.objects.insert(6, cursor_lead);
    world.objects.insert(16, cursor_sibling);
    world.objects.insert(7, held_lead);
    world.objects.insert(8, held_sibling);
    // 9: zero-graphics animated root -> excluded by `0x457588`
    world
        .objects
        .insert(9, object(9, GUID_NO_GFX_ANIM, pos, &[]));
    // 10: zero-graphics transient root -> excluded by `0x457588`
    world
        .objects
        .insert(10, object(10, GUID_NO_GFX_HOLDER, pos, &[]));
    // 11: zero-graphics holder whose direct slot holds animated child 12
    // -> enters via `0x4aad90..0x4aae57` (no `0x457588` gate on holder)
    let mut bare_holder = object(11, GUID_NO_GFX_HOLDER, pos, &[]);
    bare_holder.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 12,
        },
    ];
    let mut anim_child = object(12, GUID_ANIM, pos, &[(CONTAINER, 11), (CONTAINER_SLOT, 0)]);
    anim_child.data.resize(BEFORE.max(LINK_SLOT) + 1, 0);
    anim_child.data[BEFORE] = 11;
    anim_child.data[LINK_SLOT] = 1;
    world.objects.insert(11, bare_holder);
    world.objects.insert(12, anim_child);
    // 13: static holder with non-animated in-slot child 14 marked in
    // `highlights.moving` -> in-slot transient child must NOT promote holder
    let mut static_holder = object(13, GUID_HOLDER, pos, &[]);
    static_holder.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 14,
        },
    ];
    let mut in_slot_child = object(
        14,
        GUID_TRANSIENT,
        pos,
        &[(CONTAINER, 13), (CONTAINER_SLOT, 0)],
    );
    in_slot_child.data.resize(BEFORE.max(LINK_SLOT) + 1, 0);
    in_slot_child.data[BEFORE] = 13;
    in_slot_child.data[LINK_SLOT] = 1;
    world.objects.insert(13, static_holder);
    world.objects.insert(14, in_slot_child);

    let mut assets = Assets::synthetic_for_tests();
    for guid in [
        GUID_STATIC,
        GUID_ANIM,
        GUID_HOLDER,
        GUID_TRANSIENT,
        GUID_PREVIEW,
        GUID_NO_GFX_ANIM,
        GUID_NO_GFX_HOLDER,
        GUID_CURSOR,
    ] {
        assets.insert_test_object(guid, 100, 0, Zoom::Near, Vec::new());
    }
    assets.set_test_object_animated(GUID_ANIM, true);
    assets.set_test_object_animated(GUID_PREVIEW, true);
    assets.set_test_object_animated(GUID_CURSOR, true);
    assets.set_test_object_animated(GUID_NO_GFX_ANIM, true);
    assets.set_test_object_graphics(GUID_NO_GFX_ANIM, 0, 0);
    assets.set_test_object_graphics(GUID_NO_GFX_HOLDER, 0, 0);

    let mut highlights = Highlights::default();
    highlights.moving.insert(5);
    highlights.moving.insert(8);
    highlights.moving.insert(10);
    highlights.moving.insert(14);

    let deferred = moving_pass_objects(&world, &mut assets, &highlights, Some((6, 7)));
    assert!(!deferred.contains(&1), "static object stays in Pass::Lot");
    assert!(deferred.contains(&2), "animated root defers to moving pass");
    assert!(
        deferred.contains(&3) && deferred.contains(&4),
        "holder of an animated child and its subtree defer to moving pass"
    );
    assert!(
        deferred.contains(&5),
        "transiently moving unheld root with graphics defers to moving pass"
    );
    assert!(
        !deferred.contains(&6)
            && !deferred.contains(&16)
            && !deferred.contains(&7)
            && !deferred.contains(&8),
        "Buy Mode preview cursor parts, held lead, and multipart siblings must stay in Pass::Lot"
    );
    assert!(
        !deferred.contains(&9),
        "zero-graphics animated root must not enter moving pass (0x457588)"
    );
    assert!(
        !deferred.contains(&10),
        "zero-graphics transient root must not enter moving pass (0x457588)"
    );
    assert!(
        deferred.contains(&11) && deferred.contains(&12),
        "direct holder of an animated child defers even without its own graphics"
    );
    assert!(
        !deferred.contains(&13) && !deferred.contains(&14),
        "in-slot transient ID must not promote an unrelated static holder"
    );

    // Render Pass::Lot excluding `deferred` and verify off-lot multipart
    // held sibling `8` renders at cursor sibling `16`'s on-lot position
    // with the red blocked preview tint (`0x42242f`).
    let lot = flat_lot(0);
    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let dir = view_direction(0, &base_cam);
    assets.insert_test_object(
        GUID_PREVIEW,
        100,
        dir,
        Zoom::Near,
        vec![crate::assets::Part {
            image: crate::canvas::Image {
                width: 8,
                height: 8,
                rgba: [200, 200, 200, 255].repeat(64),
                depth: Some(vec![10; 64]),
            },
            sprite: 1,
            offset: [0, 0],
            flip: false,
            luminous: true,
            legacy_no_depth: false,
            object: [0.0; 3],
        }],
    );
    assets.set_test_object_animated(GUID_PREVIEW, true);
    let p_sib = base_cam.project_fine(base_cam.rotate_fine([pos[0] + 16, pos[1]]), 1, 0);
    let camera = Camera {
        origin: [64 - p_sib[0], 64 - p_sib[1]],
        ..base_cam
    };
    let mut cache = crate::LotCache::default();
    let mut canvas = Canvas::new(128, 128, [0, 0, 0]);
    cache.draw_static_lot_with_preview_options_highlights_and_dirty(
        &world,
        &lot,
        &mut assets,
        &camera,
        (128, 128),
        Some((6, 7)),
        RenderOptions::default(),
        &highlights,
        deferred,
        None,
        &mut canvas,
    );
    let sib_rect = canvas
        .drawn(8)
        .expect("off-lot multipart preview sibling 8 must draw in Pass::Lot");
    let cx = ((sib_rect[0] + sib_rect[2]) / 2) as usize;
    let cy = ((sib_rect[1] + sib_rect[3]) / 2) as usize;
    assert_eq!(
        canvas.id_at(cx as i32, cy as i32),
        Some(8),
        "rendered preview pixel must belong to multipart sibling 8"
    );
    let [r, g, b] = crate::canvas::unpack_rgb(canvas.color[cy * 128 + cx]);
    assert!(
        r > g && r > b,
        "multipart preview sibling 8 must keep blocked red tint, got rgb=({r},{g},{b})"
    );
}

#[test]
fn draw_moving_pass_for_objects_respects_tile_places_on_equal_tile() {
    // Two equal-tile, equal-depth animated objects where the higher ID (20)
    // precedes the lower ID (10) in `TilePlaces` (`LINKED_AFTER`, word 26):
    // `draw_moving_pass_for_objects` must draw 20 first and 10 second so 10
    // wins on equal-depth overlap (matching `draw_key`).
    const GUID_A: u32 = 0x5577_0001;
    const GUID_B: u32 = 0x5577_0002;
    let lot = flat_lot(0);
    let pos = [5 * 16 + 8, 5 * 16 + 8, 1];
    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let p = base_cam.project_fine(base_cam.rotate_fine([pos[0], pos[1]]), 1, 0);
    let camera = Camera {
        origin: [48 - p[0], 48 - p[1]],
        ..base_cam
    };

    let mut world = World::empty();
    // Object 10 is linked AFTER object 20 on the same tile (`places.of(20) == 0`, `places.of(10) == 1`).
    world
        .objects
        .insert(10, object(10, GUID_A, pos, &[(LINKED_AFTER, 20)]));
    world.objects.insert(20, object(20, GUID_B, pos, &[]));

    let mut assets = Assets::synthetic_for_tests();
    let dir = view_direction(0, &camera);
    let make_part = |rgb: [u8; 3], sprite: u16| crate::assets::Part {
        image: crate::canvas::Image {
            width: 8,
            height: 8,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(64),
            depth: Some(vec![10; 64]),
        },
        sprite,
        offset: [0, 0],
        flip: false,
        luminous: true,
        legacy_no_depth: false,
        object: [0.0; 3],
    };
    assets.insert_test_object(
        GUID_A,
        100,
        dir,
        Zoom::Near,
        vec![make_part([200, 40, 40], 1)],
    );
    assets.insert_test_object(
        GUID_B,
        100,
        dir,
        Zoom::Near,
        vec![make_part([40, 40, 200], 2)],
    );
    assets.set_test_object_animated(GUID_A, true);
    assets.set_test_object_animated(GUID_B, true);

    let deferred = moving_pass_objects(&world, &mut assets, &NO_HIGHLIGHTS, None);
    assert_eq!(deferred, BTreeSet::from([10, 20]));

    let mut canvas = Canvas::new(96, 96, [0, 0, 0]);
    draw_moving_pass_for_objects(
        &world,
        &lot,
        &mut assets,
        &camera,
        (96, 96),
        RenderOptions::default(),
        &deferred,
        &[],
        &BTreeMap::new(),
        &NO_HIGHLIGHTS,
        &mut canvas,
        |_| None,
        |_| {},
    );
    // Object 10 (drawn second at equal depth) must own the overlapping pixels.
    let drawn_10 = canvas.drawn(10).expect("object 10 rect");
    let cx = (drawn_10[0] + drawn_10[2]) / 2;
    let cy = (drawn_10[1] + drawn_10[3]) / 2;
    assert_eq!(
        canvas.id_at(cx, cy),
        Some(10),
        "later tile-linked moving root (id 10) must draw after earlier one (id 20)"
    );
}
