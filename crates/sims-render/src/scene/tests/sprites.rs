//! Luminous and legacy object parts, and person headlines.

use super::*;

#[test]
fn luminous_dgrp_part_draws_full_light_at_night_unless_pointed_or_blocked() {
    let mut lot = flat_lot(0);
    // Night time of day (`brightest = 0.8`) with zero room lighting.
    lot.time_of_day = 2;
    lot.levels[0].rooms = Some(vec![1; lot::FULL * lot::FULL]);
    lot.room_lights.insert(1, 0);
    let camera = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let screen = object_screen(&camera, &lot, pos);
    let camera = Camera {
        origin: [40 - screen[0], 40 - screen[1]],
        ..camera
    };
    let screen = object_screen(&camera, &lot, pos);

    let mut world = World::empty();
    world
        .objects
        .insert(27, object(27, 0x1234_5678, [pos[0], pos[1], 1], &[]));

    let solid_part = |offset: [i32; 2], rgb: [u8; 3], luminous: bool| crate::assets::Part {
        image: crate::canvas::Image {
            width: 2,
            height: 2,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(4),
            depth: Some(vec![0u8; 4]),
        },
        sprite: 10,
        offset,
        flip: false,
        luminous,
        legacy_no_depth: false,
        object: [0.0; 3],
    };

    let mut assets = Assets::synthetic_for_tests();
    let direction = view_direction(0, &camera);
    // Normal white part at offset (-6, 0); luminous white at (0, 0) and luminous black at (4, 0).
    assets.insert_test_object(
        0x1234_5678,
        100,
        direction,
        Zoom::Near,
        vec![
            solid_part([-6, 0], [200, 200, 200], false),
            solid_part([0, 0], [200, 200, 200], true),
            solid_part([4, 0], [0, 0, 0], true),
        ],
    );

    let px = |canvas: &Canvas, dx: i32| {
        let x = (screen[0] + dx) as usize;
        let y = (screen[1] - 1) as usize;
        crate::canvas::unpack_rgb(canvas.color[y * canvas.width + x])
    };

    let mut canvas = Canvas::new(96, 96, [12, 13, 14]);
    draw_lot_with_preview_and_highlights(
        &world,
        &lot,
        &mut assets,
        &camera,
        (96, 96),
        None,
        RenderOptions::default(),
        &Highlights::default(),
        &mut canvas,
    );
    // Normal sprite is dimmed by night room lighting, while luminous sprites
    // render at Light::FULL (un-dimmed white and pure black with no night shift).
    let normal_rgb = px(&canvas, -6);
    assert!(
        normal_rgb[0] < 140 && normal_rgb[1] < 140,
        "normal sprite should dim in dark night room, got {normal_rgb:?}"
    );
    assert_eq!(px(&canvas, 0), [200, 200, 200]);
    assert_eq!(px(&canvas, 4), [0, 0, 0]);

    // Pointed highlight overrides luminous (0x4c1b4e..0x4c1bc9).
    let mut pointed = Highlights::default();
    pointed.pointed.insert(27);
    let mut canvas_pointed = Canvas::new(96, 96, [12, 13, 14]);
    draw_lot_with_preview_and_highlights(
        &world,
        &lot,
        &mut assets,
        &camera,
        (96, 96),
        None,
        RenderOptions::default(),
        &pointed,
        &mut canvas_pointed,
    );
    assert_eq!(
        px(&canvas_pointed, 0),
        px(&canvas_pointed, -6),
        "pointed palette must override luminous"
    );
    assert_ne!(px(&canvas_pointed, 0), [200, 200, 200]);

    // Blocked preview highlight also overrides luminous: held object off-lot, cursor on-lot.
    world.objects.get_mut(&27).unwrap().position = [-1, -1, 1];
    world
        .objects
        .insert(28, object(28, 0x9999_0000, [pos[0], pos[1], 1], &[]));
    let mut canvas_blocked = Canvas::new(96, 96, [12, 13, 14]);
    draw_lot_with_preview_and_highlights(
        &world,
        &lot,
        &mut assets,
        &camera,
        (96, 96),
        Some((28, 27)),
        RenderOptions::default(),
        &Highlights::default(),
        &mut canvas_blocked,
    );
    assert_eq!(
        px(&canvas_blocked, 0),
        px(&canvas_blocked, -6),
        "blocked palette must override luminous"
    );
    assert_ne!(px(&canvas_blocked, 0), [200, 200, 200]);
}

#[test]
fn draw_person_headline_skips_far_zoom_clips_depth_tests_and_stacks_layers() {
    let mut lot = flat_lot(0);
    lot.time_of_day = 2; // Night: headlines still draw at full light.
    let mut world = World::empty();
    world
        .objects
        .insert(10, person_object(10, [10 * 16 + 8, 10 * 16 + 8, 1]));

    let attach = PersonAttach {
        head_top: Some([10.5 * 16.0, 10.5 * 16.0, 5.0]),
        ..PersonAttach::default()
    };

    let mut assets = Assets::synthetic_for_tests();
    assets.set_headline_sprites(crate::assets::tests::synthetic_sprites_iff(
        &[
            [0, 0, 0],
            [255, 20, 20], // 1: zoom 3 icon (red)
            [20, 255, 20], // 2: zoom 2 icon (green)
            [20, 20, 255], // 3: backdrop (blue)
            [250, 250, 0], // 4: overlay (yellow)
        ],
        &[(805, &[1, 2, 1]), (101, &[3, 3, 3]), (103, &[4, 4, 4])],
    ));

    let headline = HeadlineDraw {
        backdrop: 0,
        icon: Some(HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
        overlay: 0,
    };

    // Zoom::Far (`zoom == 1`) skips drawing completely (0x43811d).
    let cam_far = Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let mut canvas_far = Canvas::new(128, 128, [5, 5, 5]);
    assert_eq!(
        draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_far,
            (128, 128),
            10,
            attach,
            &headline,
            &mut canvas_far,
        ),
        None
    );

    // Unbound head_top draws nothing.
    let cam_near_base = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let head = attach.head_top.unwrap();
    let fine = [
        (head[0] + 0.5).trunc() as i32,
        (head[1] + 0.5).trunc() as i32,
    ];
    let depth_model = Depth::new(&cam_near_base);
    let (raw_screen, _) = place_moved(&depth_model, &cam_near_base, &lot, fine, 1, head[2]);
    let cam_near = Camera {
        origin: [64 - raw_screen[0], 96 - raw_screen[1]],
        ..cam_near_base
    };

    let mut canvas_unbound = Canvas::new(128, 128, [5, 5, 5]);
    assert_eq!(
        draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (128, 128),
            10,
            PersonAttach::default(),
            &headline,
            &mut canvas_unbound,
        ),
        None
    );

    // Zoom::Near draws at exact expected coordinates with depth test & depth write.
    let mut canvas = Canvas::new(128, 128, [5, 5, 5]);
    let rect = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (128, 128),
        10,
        attach,
        &headline,
        &mut canvas,
    )
    .expect("headline drawn at Zoom::Near");
    assert_eq!(rect[2] - rect[0], 2);
    assert_eq!(rect[3] - rect[1], 2);
    let idx0 = rect[1] as usize * canvas.width + rect[0] as usize;
    assert_eq!(crate::canvas::unpack_rgb(canvas.color[idx0]), [255, 20, 20]);
    assert!(canvas.depth[idx0] < crate::depth::EMPTY as u16);

    // Pre-occlude the left column (`rect[0]`) with depth 0: only the right column draws!
    let mut canvas_occ = Canvas::new(128, 128, [5, 5, 5]);
    for y in rect[1]..rect[3] {
        canvas_occ.depth[y as usize * canvas_occ.width + rect[0] as usize] = 0;
    }
    let occ_rect = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (128, 128),
        10,
        attach,
        &headline,
        &mut canvas_occ,
    )
    .expect("unoccluded column still draws");
    assert_eq!(occ_rect, [rect[0] + 1, rect[1], rect[2], rect[3]]);
    assert_eq!(
        crate::canvas::unpack_rgb(canvas_occ.color[idx0]),
        [5, 5, 5],
        "occluded pixel must not be overwritten"
    );
    assert_eq!(
        crate::canvas::unpack_rgb(canvas_occ.color[idx0 + 1]),
        [255, 20, 20]
    );

    // Multi-layer (backdrop 101 -> icon 805 -> overlay 103) stacks via `<=` depth test.
    let mut canvas_layers = Canvas::new(128, 128, [5, 5, 5]);
    let layered = HeadlineDraw {
        backdrop: 101,
        icon: Some(HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
        overlay: 103,
    };
    let layer_rect = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (128, 128),
        10,
        attach,
        &layered,
        &mut canvas_layers,
    )
    .expect("layered headline draws");
    assert_eq!(layer_rect, rect);
    assert_eq!(
        crate::canvas::unpack_rgb(canvas_layers.color[idx0]),
        [250, 250, 0],
        "overlay must draw over icon and backdrop at equal row_depth"
    );

    // Hidden person (`data[34] != 0`) draws nothing.
    world.objects.get_mut(&10).unwrap().data[34] = 1;
    let mut canvas_hidden = Canvas::new(128, 128, [5, 5, 5]);
    assert_eq!(
        draw_person_headline(
            &world,
            &lot,
            &mut assets,
            &cam_near,
            (128, 128),
            10,
            attach,
            &headline,
            &mut canvas_hidden,
        ),
        None
    );
}

#[test]
fn draw_person_headline_supports_kind7_pictures_spr2_depth_legacy_left_and_upstairs_sims() {
    let lot = flat_lot(0);
    let mut world = World::empty();
    world
        .objects
        .insert(10, person_object(10, [10 * 16 + 8, 10 * 16 + 8, 1]));
    let attach = PersonAttach {
        head_top: Some([10.5 * 16.0, 10.5 * 16.0, 5.0]),
        ..PersonAttach::default()
    };

    let mut assets = Assets::synthetic_for_tests();
    assets.set_headline_sprites(crate::assets::tests::synthetic_sprites_iff_custom(
        &[
            [0, 0, 0],
            [240, 30, 30], // 1: red
            [30, 240, 30], // 2: green
            [30, 30, 240], // 3: blue
        ],
        &[
            (
                b"SPR#",
                805,
                crate::assets::tests::synthetic_spr_legacy_with_left(1, 0, &[1, 1, 1]),
            ),
            (
                b"SPR#",
                807,
                crate::assets::tests::synthetic_spr_legacy_with_left(1, 5, &[2, 2, 2]),
            ),
            (
                b"SPR2",
                806,
                crate::assets::tests::synthetic_spr2_two_depth_row(10, 1, 180, 2),
            ),
        ],
    ));
    let pic_guid = 0x1122_3344;
    assets.set_headline_picture(
        pic_guid,
        Zoom::Near,
        crate::canvas::Image {
            width: 4,
            height: 4,
            rgba: [180, 90, 220, 255].repeat(16),
            depth: None,
        },
    );
    assets.set_headline_picture(
        pic_guid,
        Zoom::Medium,
        crate::canvas::Image {
            width: 2,
            height: 2,
            rgba: [90, 180, 220, 255].repeat(4),
            depth: None,
        },
    );

    let head = attach.head_top.unwrap();
    let fine = [
        (head[0] + 0.5).trunc() as i32,
        (head[1] + 0.5).trunc() as i32,
    ];
    let cam_near_base = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let depth_near = Depth::new(&cam_near_base);
    let (raw_near, _) = place_moved(&depth_near, &cam_near_base, &lot, fine, 1, head[2]);
    let cam_near = Camera {
        origin: [64 - raw_near[0], 112 - raw_near[1]],
        ..cam_near_base
    };

    // 1. Legacy SPR# horizontal `left = 5` shifts drawn x by +5 relative to `left = 0`.
    let mut c0 = Canvas::new(160, 160, [5, 5, 5]);
    let r0 = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (160, 160),
        10,
        attach,
        &HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
            overlay: 0,
        },
        &mut c0,
    )
    .expect("left=0 draws");
    let mut c5 = Canvas::new(160, 160, [5, 5, 5]);
    let r5 = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (160, 160),
        10,
        attach,
        &HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Sprite { id: 807, frame: 0 }),
            overlay: 0,
        },
        &mut c5,
    )
    .expect("left=5 draws");
    assert_eq!(r5, [r0[0] + 5, r0[1], r0[2] + 5, r0[3]]);

    // 2. SPR2 headline uses per-pixel sprite depth: pixel 0 (z=10) passes an occluder
    // placed between z=10 and z=180 while pixel 1 (z=180) on the same scanline is hidden.
    let depth_near = Depth::new(&cam_near);
    let (scr_near, mut anc_near) = place_moved(&depth_near, &cam_near, &lot, fine, 1, head[2]);
    anc_near.depth = anc_near.depth.saturating_add(PERSON_HEADLINE_DEPTH_BIAS);
    let d_near = depth_near.sprite(anc_near, 10).unwrap() as u16;
    let d_far = depth_near.sprite(anc_near, 180).unwrap() as u16;
    assert!(d_near < d_far, "z=10 must be nearer than z=180");
    let mid_occluder = d_near + (d_far - d_near) / 2;
    let mut c_spr2 = Canvas::new(160, 160, [5, 5, 5]);
    c_spr2.depth.fill(mid_occluder);
    let r_spr2 = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (160, 160),
        10,
        attach,
        &HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Sprite { id: 806, frame: 0 }),
            overlay: 0,
        },
        &mut c_spr2,
    )
    .expect("nearer SPR2 pixel passes occluder");
    assert_eq!(
        r_spr2[2] - r_spr2[0],
        1,
        "only the nearer pixel on the SPR2 row should pass"
    );
    let sx = scr_near[0] - (4 << 3) + OBJECT_COLUMN;
    assert_eq!(r_spr2[0], sx);
    let spr2_idx = r_spr2[1] as usize * c_spr2.width + sx as usize;
    assert_eq!(
        crate::canvas::unpack_rgb(c_spr2.color[spr2_idx]),
        [240, 30, 30]
    );
    assert_eq!(c_spr2.depth[spr2_idx], d_near);
    assert_eq!(
        crate::canvas::unpack_rgb(c_spr2.color[spr2_idx + 1]),
        [5, 5, 5],
        "farther pixel on the same SPR2 row must stay occluded"
    );

    // 3. Kind-7 picture draws at exact (32, -36) centering (Near), leaves canvas.depth
    // untouched (`0x49b994`), and respects foreground occlusion.
    let sy =
        scr_near[1] + (4 << 3) - ((1i32 << 4) as f32 * PERSON_HEADLINE_Z_OFFSET).trunc() as i32;
    let mut c_pic = Canvas::new(160, 160, [5, 5, 5]);
    let r_pic = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (160, 160),
        10,
        attach,
        &HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Picture(pic_guid)),
            overlay: 0,
        },
        &mut c_pic,
    )
    .expect("kind-7 picture draws at Near zoom");
    assert_eq!(r_pic, [sx + 32 - 2, sy - 36 - 2, sx + 32 + 2, sy - 36 + 2]);
    let pic_idx = r_pic[1] as usize * c_pic.width + r_pic[0] as usize;
    assert_eq!(
        crate::canvas::unpack_rgb(c_pic.color[pic_idx]),
        crate::canvas::quantize565([180, 90, 220])
    );
    assert_eq!(
        c_pic.depth[pic_idx],
        crate::depth::EMPTY as u16,
        "0x49b994 must write color only and leave canvas.depth unchanged"
    );
    // Occluding the top-left pixel with depth 0 hides only that pixel.
    let mut c_pic_occ = Canvas::new(160, 160, [5, 5, 5]);
    c_pic_occ.depth[pic_idx] = 0;
    let _ = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_near,
        (160, 160),
        10,
        attach,
        &HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Picture(pic_guid)),
            overlay: 0,
        },
        &mut c_pic_occ,
    )
    .expect("unoccluded picture pixels still draw");
    assert_eq!(
        crate::canvas::unpack_rgb(c_pic_occ.color[pic_idx]),
        [5, 5, 5]
    );
    assert_eq!(
        crate::canvas::unpack_rgb(c_pic_occ.color[pic_idx + 1]),
        crate::canvas::quantize565([180, 90, 220])
    );

    // 4. Upstairs visible Sim (`level = 2` while `camera.level = 1`, `0x4ab611..0x4ab62b`)
    // still draws their headline at Medium and Near zoom.
    world.objects.get_mut(&10).unwrap().position[2] = 2;
    let cam_med_base = Camera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let depth_med = Depth::new(&cam_med_base);
    let (raw_up, _) = place_moved(&depth_med, &cam_med_base, &lot, fine, 2, head[2]);
    let cam_med_up = Camera {
        origin: [80 - raw_up[0], 112 - raw_up[1]],
        ..cam_med_base
    };
    let mut c_up = Canvas::new(160, 160, [5, 5, 5]);
    let r_up = draw_person_headline(
        &world,
        &lot,
        &mut assets,
        &cam_med_up,
        (160, 160),
        10,
        attach,
        &HeadlineDraw {
            backdrop: 0,
            icon: Some(HeadlineIconDraw::Picture(pic_guid)),
            overlay: 0,
        },
        &mut c_up,
    )
    .expect("upstairs Sim on level 2 must still draw headline when camera.level == 1");
    let up_idx = r_up[1] as usize * c_up.width + r_up[0] as usize;
    assert_eq!(
        crate::canvas::unpack_rgb(c_up.color[up_idx]),
        crate::canvas::quantize565([90, 180, 220])
    );
}

#[test]
fn translucent_spr2_headline_uses_faint_cutoff_blend565_and_writes_depth() {
    let cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let depth = Depth::new(&cam);
    let anchor = Anchor {
        depth: 10_000,
        row: 30,
    };
    // Pixel 0: alpha = 57 (< FAINT = 65, 5-bit alpha 7) -> must be skipped.
    // Pixel 1: alpha = 131 (>= FAINT, 5-bit alpha 16) -> must blend via blend565 AND write depth.
    let sprite = crate::assets::HeadlineSprite {
        image: crate::canvas::Image {
            width: 2,
            height: 1,
            rgba: vec![
                240, 20, 20, 57, // faint: skipped
                240, 20, 20, 131, // translucent: blend565 + depth write
            ],
            depth: Some(vec![10, 10]),
        },
        left: 0,
    };
    let bg = [20, 80, 200];
    let mut canvas = Canvas::new(32, 32, bg);
    let mut drawn = None;
    blit_headline_sprite(
        &sprite,
        10,
        15,
        32,
        32,
        &depth,
        anchor,
        &mut canvas,
        &mut drawn,
    );
    // Only pixel 1 (x=11, y=14) drew.
    assert_eq!(drawn, Some([11, 14, 12, 15]));
    let idx_faint = 14 * canvas.width + 10;
    let idx_trans = 14 * canvas.width + 11;
    assert_eq!(
        crate::canvas::unpack_rgb(canvas.color[idx_faint]),
        bg,
        "alpha < FAINT must leave color untouched"
    );
    assert_eq!(
        canvas.depth[idx_faint],
        crate::depth::EMPTY as u16,
        "alpha < FAINT must leave depth untouched"
    );
    let expected_rgb = crate::canvas::blend565([240, 20, 20], bg, 131);
    assert_eq!(
        crate::canvas::unpack_rgb(canvas.color[idx_trans]),
        expected_rgb,
        "translucent SPR2 headline must blend via 5-6-5 blend table"
    );
    let expected_depth = depth.sprite(anchor, 10).unwrap() as u16;
    assert_eq!(
        canvas.depth[idx_trans], expected_depth,
        "passing translucent SPR2 pixel must write depth (`0x4bbc7d`)"
    );

    // A later farther SPR2 pixel (z=180) must be rejected by the translucent pixel's depth.
    let farther = crate::assets::HeadlineSprite {
        image: crate::canvas::Image {
            width: 2,
            height: 1,
            rgba: vec![0, 255, 0, 255, 0, 255, 0, 255],
            depth: Some(vec![180, 180]),
        },
        left: 0,
    };
    let mut drawn2 = None;
    blit_headline_sprite(
        &farther,
        10,
        15,
        32,
        32,
        &depth,
        anchor,
        &mut canvas,
        &mut drawn2,
    );
    assert_eq!(
        drawn2,
        Some([10, 14, 11, 15]),
        "farther pixel must draw over skipped faint slot but be blocked by translucent pixel depth"
    );
    assert_eq!(
        crate::canvas::unpack_rgb(canvas.color[idx_trans]),
        expected_rgb
    );
}

#[test]
fn legacy_spr_dgrp_part_draws_color_only_at_left_origin_without_modifying_depth() {
    let mut lot = flat_lot(0);
    lot.time_of_day = 2;
    lot.levels[0].rooms = Some(vec![1; lot::FULL * lot::FULL]);
    lot.room_lights.insert(1, 0);
    let camera = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let screen = object_screen(&camera, &lot, pos);
    let camera = Camera {
        origin: [40 - screen[0], 40 - screen[1]],
        ..camera
    };
    let screen = object_screen(&camera, &lot, pos);

    let mut world = World::empty();
    world
        .objects
        .insert(27, object(27, 0x2233_4455, [pos[0], pos[1], 1], &[]));

    let mut assets = Assets::synthetic_for_tests();
    let direction = view_direction(0, &camera);
    // Legacy SPR# part with left origin baked into offset (+5), luminous = true, legacy_no_depth = true.
    assets.insert_test_object(
        0x2233_4455,
        100,
        direction,
        Zoom::Near,
        vec![crate::assets::Part {
            image: crate::canvas::Image {
                width: 2,
                height: 2,
                rgba: [220, 160, 40, 255].repeat(4),
                depth: None,
            },
            sprite: 11,
            offset: [5, 0],
            flip: false,
            luminous: true,
            legacy_no_depth: true,
            object: [0.0; 3],
        }],
    );

    let mut canvas = Canvas::new(96, 96, [12, 13, 14]);
    // Pre-fill depth with 0 (nearest possible): a legacy color-only SPR# must still draw
    // and leave depth untouched at 0 (`0x4c27c6`).
    canvas.depth.fill(0);
    let viewport = (96, 96);
    let mut painter = Painter::new(
        &world,
        &lot,
        &mut assets,
        &camera,
        viewport,
        None,
        RenderOptions::default(),
        &mut canvas,
        Pass::All,
        None,
        BTreeSet::new(),
        Some(1),
    );
    let cut = cut(&lot, &camera, 1, 1, None);
    painter.objects(1, &cut);
    painter.flush_commands();

    let x = (screen[0] + 5) as usize;
    let y = (screen[1] - 1) as usize;
    let idx = y * canvas.width + x;
    assert_eq!(
        crate::canvas::unpack_rgb(canvas.color[idx]),
        [220, 160, 40],
        "legacy SPR# luminous part must draw full-light color even over depth 0"
    );
    assert_eq!(
        canvas.depth[idx], 0,
        "legacy SPR# color-only draw must not overwrite existing depth"
    );
    assert_eq!(canvas.id_at(x as i32, y as i32), Some(27));
}

#[test]
fn an_spr_part_with_companion_depth_tests_and_writes_depth() {
    let mut lot = flat_lot(0);
    lot.time_of_day = 2;
    let camera = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    };
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let screen = object_screen(&camera, &lot, pos);
    let camera = Camera {
        origin: [40 - screen[0], 40 - screen[1]],
        ..camera
    };
    let mut world = World::empty();
    world
        .objects
        .insert(27, object(27, 0x2233_4455, [pos[0], pos[1], 1], &[]));
    // What `decode_drawn` makes of a 2x2 frame whose companion has depth
    // in its left column only: the right column is transparent.
    let image = crate::canvas::Image {
        width: 2,
        height: 2,
        rgba: [[220, 160, 40, 255], [0, 0, 0, 0]].concat().repeat(2),
        depth: Some(vec![150, 255, 150, 255]),
    };
    let draw = |prefill: u16| {
        let mut assets = Assets::synthetic_for_tests();
        assets.insert_test_object(
            0x2233_4455,
            100,
            view_direction(0, &camera),
            Zoom::Near,
            vec![crate::assets::Part {
                image: image.clone(),
                sprite: 11,
                offset: [0, 0],
                flip: false,
                luminous: true,
                legacy_no_depth: false,
                object: [0.0; 3],
            }],
        );
        let mut canvas = Canvas::new(96, 96, [12, 13, 14]);
        canvas.depth.fill(prefill);
        let mut painter = Painter::new(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            None,
            RenderOptions::default(),
            &mut canvas,
            Pass::All,
            None,
            BTreeSet::new(),
            Some(1),
        );
        let cut = cut(&lot, &camera, 1, 1, None);
        painter.objects(1, &cut);
        painter.flush_commands();
        let drawn: Vec<usize> = (0..canvas.width * canvas.height)
            .filter(|&i| {
                canvas.id_at((i % canvas.width) as i32, (i / canvas.width) as i32) == Some(27)
            })
            .collect();
        (canvas, drawn)
    };
    // Over an empty depth buffer the left column draws and takes the
    // companion's depth; the right column, 255, draws nothing.
    let (canvas, drawn) = draw(crate::canvas::EMPTY_DEPTH);
    assert_eq!(drawn.len(), 2);
    for &i in &drawn {
        assert_eq!(crate::canvas::unpack_rgb(canvas.color[i]), [220, 160, 40]);
        assert_ne!(canvas.depth[i], crate::canvas::EMPTY_DEPTH);
    }
    assert_eq!(drawn[1] - drawn[0], canvas.width, "one column, two rows");
    // Behind what is already there (depth 0) nothing draws (0x4ca62e).
    let (_, drawn) = draw(0);
    assert!(drawn.is_empty());
}

/// An object that hides with the walls (data word 8 bit `0x400`) hides
/// with the walls down, unless Build Mode has the Door or Window Tool
/// (`0x4cea33`, read by both hide tests: `0x4aeaa8`, `0x4aa48d`).
#[test]
fn the_door_and_window_tools_keep_a_walled_object_drawn() {
    let lot = flat_lot(0);
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let camera = camera(0);
    let screen = object_screen(&camera, &lot, pos);
    let camera = Camera {
        origin: [40 - screen[0], 40 - screen[1]],
        ..camera
    };
    let mut world = World::empty();
    world
        .objects
        .insert(27, object(27, 0x1234_5678, pos, &[(8, 0x400)]));
    let mut assets = Assets::synthetic_for_tests();
    assets.insert_test_object(
        0x1234_5678,
        100,
        view_direction(0, &camera),
        Zoom::Near,
        vec![crate::assets::Part {
            image: crate::canvas::Image {
                width: 2,
                height: 2,
                rgba: [200, 200, 200, 255].repeat(4),
                depth: Some(vec![0u8; 4]),
            },
            sprite: 10,
            offset: [0, 0],
            flip: false,
            luminous: false,
            legacy_no_depth: false,
            object: [0.0; 3],
        }],
    );
    let mut drawn = |walls: Walls, tool: bool| {
        let camera = Camera {
            walls,
            focus: crate::Focus {
                door_or_window_tool: tool,
                ..camera.focus
            },
            ..camera
        };
        let mut canvas = Canvas::new(96, 96, [12, 13, 14]);
        draw_lot_with_preview_and_highlights(
            &world,
            &lot,
            &mut assets,
            &camera,
            (96, 96),
            None,
            RenderOptions::default(),
            &Highlights::default(),
            &mut canvas,
        )
        .objects
    };
    assert_eq!(drawn(Walls::Up, false), 1);
    assert_eq!(drawn(Walls::Down, false), 0);
    assert_eq!(drawn(Walls::Down, true), 1);
    assert_eq!(drawn(Walls::Up, true), 1);
}
