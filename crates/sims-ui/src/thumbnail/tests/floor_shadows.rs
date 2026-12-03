//! Rendered thumbnails' floor shadows: measuring, darkening, turning, the install's masks and reading items again.

use super::*;

#[test]
fn a_rendered_thumbnails_shadow_flag_measures_each_shadowed_tiles_floor_diamond() {
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[10]), (0xff, 2, &[10])])),
    ]);
    let mut definition = drawn(100, 1, 0, 0);
    // 0x457574: bit 0 of byte 0x98 clear casts the shadow.
    assert!(casts_shadow(&definition));
    definition[PREVIEW_FLAGS] = 1;
    assert!(!casts_shadow(&definition));
    definition[PREVIEW_FLAGS] = 0;
    let size = |definition: &[u8], zoom, shadow: bool| {
        let mut measured = FloorShadows::default();
        let shadows = if shadow { Some(&mut measured) } else { None };
        render_object_zoom(&file, definition, zoom, 0, shadows, false, [0; 4])
            .map(|p| [p.width, p.height])
    };
    // 0x4389b3..0x4389e7: the 1 by 1 sprite at (0, -1) grows to the
    // diamond (-(8 << zoom), -(4 << zoom)) to (8 << zoom, 4 << zoom).
    assert_eq!(size(&definition, 1, false), Some([1, 1]));
    assert_eq!(size(&definition, 1, true), Some([32, 16]));
    assert_eq!(size(&definition, 2, true), Some([64, 32]));
    // A shadow word of -1 has none (0x4573e7).
    definition[SHADOW..SHADOW + 2].copy_from_slice(&(-1i16).to_le_bytes());
    assert_eq!(size(&definition, 1, true), Some([1, 1]));
    // The thumbnail measures it: with only a far view, centred in its
    // 32 by 16 diamond, the sprite's pixel sits one row higher in the
    // cell (not shrunk, 37 wide).
    let far = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, far_dgrp(&[10])),
        (b"SPR2", WIDE, spr2_blank(200)),
    ]);
    let red = |definition: &[u8]| {
        let backgrounds = [[0, 0, 90, 255]; 2];
        let thumbnail = rendered(
            &far,
            definition,
            backgrounds,
            &mut FloorShadows::default(),
            None,
        )
        .unwrap();
        (0..37u32)
            .flat_map(|y| (0..37u32).map(move |x| (x, y)))
            .find(|&(x, y)| {
                thumbnail
                    .pixel(x, y)
                    .is_some_and(|p| p[..3] == as_shown(RED))
            })
    };
    assert_eq!(red(&definition), Some((18, 18)));
    definition[SHADOW..SHADOW + 2].copy_from_slice(&0i16.to_le_bytes());
    assert_eq!(red(&definition), Some((18, 17)));
    // Bit 0 of byte 0x98 set turns it off for the same tile.
    definition[PREVIEW_FLAGS] = 1;
    assert_eq!(red(&definition), Some((18, 18)));
}

#[test]
fn a_rendered_thumbnails_shadow_tile_darkens_only_the_empty_surface() {
    // Mask bytes 0 and 214 shade (plus 0x28, below 0xff, 0x438d9a);
    // 215 and the transparent ends (255) do not. The lot's tile draw
    // would stop at 0xf8 (0x4b11f5), so 214 shows the preview's limit.
    let mut rows = vec![vec![0u8; 32]; 16];
    rows[0][..4].copy_from_slice(&[254, 214, 215, 0]);
    let mut shadows = FloorShadows {
        floors: Some(Some(floors(&rows))),
        ..FloorShadows::default()
    };
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, far_dgrp(&[10])),
        (b"SPR2", WIDE, spr2_blank(200)),
    ]);
    let definition = drawn(100, 1, 0, 0);
    let picture =
        render_object_zoom(&file, &definition, 1, 0, Some(&mut shadows), false, NAVY).unwrap();
    assert_eq!([picture.width, picture.height], [32, 16]);
    assert_eq!(rgb_at(&picture, 0, 0), navy_under(&[]));
    assert_eq!(rgb_at(&picture, 1, 0), navy_under(&[Light::from_sum(254)]));
    assert_eq!(rgb_at(&picture, 2, 0), navy_under(&[]));
    assert_eq!(rgb_at(&picture, 3, 0), navy_under(&[Light::from_sum(40)]));
    // The sprite at (0, -1) is drawn after its own tile's shadow, over
    // it.
    assert_eq!(rgb_at(&picture, 16, 7), RED);
    // On the surface, the shadow darkens the background through the
    // light tables and the sprite covers it.
    let navy = NAVY;
    let surface = draw_on_surface(&picture, 10, 20, navy);
    let rgb = |x: i64, y: i64| {
        let at = ((y * SURFACE + x) * 4) as usize;
        [surface[at], surface[at + 1], surface[at + 2]]
    };
    assert_eq!(rgb(10, 20), [0, 0, 90]);
    assert_eq!(rgb(13, 20), Light::from_sum(40).apply([0, 0, 90]));
    assert_ne!(rgb(13, 20), [0, 0, 90]);
    assert_eq!(rgb(26, 27), RED);
    // The cells show it: the first and second cell's corners agree,
    // darker than the background.
    let thumbnail = rendered(&file, &definition, [navy; 2], &mut shadows, None).unwrap();
    let darker = as_shown(Light::from_sum(40).apply([0, 0, 90]));
    assert_eq!(
        thumbnail.pixel(18, 22).map(|p| [p[0], p[1], p[2]]),
        Some(darker)
    );
    assert_eq!(
        thumbnail.pixel(37 + 18, 22).map(|p| [p[0], p[1], p[2]]),
        Some(darker)
    );
    // No file, no shadow drawn, but the diamond is still measured.
    let mut missing = FloorShadows::default();
    missing.load(Path::new("/nonexistent-install"));
    let picture =
        render_object_zoom(&file, &definition, 1, 0, Some(&mut missing), false, NAVY).unwrap();
    assert_eq!([picture.width, picture.height], [32, 16]);
    let drawn = picture.rgba.chunks(4).filter(|p| p != &NAVY).count();
    assert_eq!(drawn, 1);
}

#[test]
fn a_rendered_thumbnails_shadow_turns_with_the_facing_and_compounds_between_tiles() {
    // 0x438a07..0x438a1a: the code turns by the facing halved toward
    // zero, only when that is above 0. A valid code whose turn differs.
    let code = (1..=255u8)
        .find(|&c| shadows::valid(c) && shadows::rotate(c, 1) != c && c != 16)
        .unwrap();
    let floor = floors(&vec![vec![0u8; 32]; 16]);
    // The single tile's picture is its 32 by 16 diamond, so its pixels
    // are the mask's, but for the sprite at (16, 7).
    let expected = |code| {
        let mask = shadow_mask_in(&floor, 0, code).unwrap();
        let mut pixels = Vec::new();
        for y in 0..mask.height {
            for x in 0..mask.width {
                let s = i32::from(mask.at(x, y)) + SHADOW_STRENGTH;
                pixels.push(if (x, y) == (16, 7) {
                    RED
                } else if s < SHADOW_UNSHADED {
                    navy_under(&[Light::from_sum(s as u32)])
                } else {
                    navy_under(&[])
                });
            }
        }
        pixels
    };
    assert_ne!(expected(code), expected(shadows::rotate(code, 1)));
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, dgrp(&[(!0, 1, &[10])])),
    ]);
    let shades = |direction: i16| {
        let mut definition = drawn(100, 1, 0, direction);
        definition[SHADOW..SHADOW + 2].copy_from_slice(&i16::from(code).to_le_bytes());
        let mut shadows = FloorShadows {
            floors: Some(Some(floor.clone())),
            ..FloorShadows::default()
        };
        let picture =
            render_object_zoom(&file, &definition, 1, 0, Some(&mut shadows), false, NAVY).unwrap();
        assert_eq!([picture.width, picture.height], [32, 16]);
        picture
            .rgba
            .chunks(4)
            .map(|p| [p[0], p[1], p[2]])
            .collect::<Vec<_>>()
    };
    // Facing 2 (direction -2) turns once; facing 1 and -1 do not.
    assert_eq!(shades(-2), expected(shadows::rotate(code, 1)));
    assert_eq!(shades(-3), expected(code));
    assert_eq!(shades(-5), expected(code));

    // Two tiles of a multi-tile object at facing 0: tile (0, 0) draws
    // first, its sprite 4 rows down at (0, 3), then tile (1, 0) at
    // (16, 8), whose shadow (0, 0) to (32, 16) overlaps the first's.
    let lead = |master: i16, sub: i16| {
        let mut definition = drawn(100, 1, 0, 4);
        definition[MASTER..MASTER + 2].copy_from_slice(&master.to_le_bytes());
        definition[SUB_INDEX..SUB_INDEX + 2].copy_from_slice(&sub.to_le_bytes());
        // Word 56 set leaves each tile out of its group's neighbours
        // (0x4573fb), so each keeps code 0, the drawn mask.
        definition[0x70] = 1;
        definition
    };
    let mut low = dgrp(&[(!0, 1, &[10])]);
    // The 20003 sprite's y (after the 6-byte header, 12-byte view
    // header, and its id, frame and x) moves it down.
    low[18 + 12..18 + 16].copy_from_slice(&4i32.to_le_bytes());
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, low),
        (b"OBJD", 1, lead(1, -1)),
        (b"OBJD", 2, lead(1, 0x0000)),
        (b"OBJD", 3, lead(1, 0x0100)),
    ]);
    let mut shadows = FloorShadows {
        floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
        ..FloorShadows::default()
    };
    let picture =
        render_object_zoom(&file, &lead(1, -1), 1, 0, Some(&mut shadows), false, NAVY).unwrap();
    // Picture origin (-16, -8): the first sprite at (16, 11), the
    // overlap's corner at (16, 8).
    let one = Light::from_sum(40);
    assert_eq!(rgb_at(&picture, 20, 11), navy_under(&[one, one]));
    assert_eq!(rgb_at(&picture, 2, 2), navy_under(&[one]));
    // The first tile's sprite keeps its depth, so the second tile's
    // shadow does not darken it; the second tile's sprite at (32, 19)
    // is drawn over its own tile's shadow.
    assert_eq!(rgb_at(&picture, 16, 11), RED);
    assert_eq!(rgb_at(&picture, 32, 19), RED);
}

#[test]
fn floor_shadows_read_the_install_once_and_balloons_and_dialogs_have_none() {
    let mut shadows = FloorShadows::default();
    shadows.load(Path::new("/nonexistent-install"));
    assert!(matches!(shadows.floors, Some(None)));
    assert!(shadows.mask(1, 0).is_none());
    let mut thumbnails = Thumbnails::default();
    thumbnails.set_floors(floors(&vec![vec![0u8; 32]; 16]));
    assert!(thumbnails.shadows.mask(1, 0).is_some());
    assert!(thumbnails.shadows.mask(0, 0).is_none());
    // A set file is kept: loading does not look again.
    thumbnails.shadows.load(Path::new("/nonexistent-install"));
    assert!(thumbnails.shadows.mask(1, 0).is_some());
}

#[test]
fn a_shadowed_tile_with_no_sprite_still_draws_its_shadow() {
    // 0x438a71 draws the shadow before 0x438a89 looks at the sprites:
    // a view whose 16-bit group keeps none (type 0, 0x4079d9).
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, legacy_dgrp(0xff, &[(0, 10, 0, 0.0)])),
    ]);
    let definition = drawn(100, 1, 0, 0);
    assert!(render_object_zoom(&file, &definition, 1, 0, None, false, NAVY).is_none());
    let mut shadows = FloorShadows {
        floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
        ..FloorShadows::default()
    };
    let picture =
        render_object_zoom(&file, &definition, 1, 0, Some(&mut shadows), false, NAVY).unwrap();
    assert_eq!([picture.width, picture.height], [32, 16]);
    let darker = navy_under(&[Light::from_sum(40)]);
    assert!(
        picture
            .rgba
            .chunks(4)
            .all(|p| p == [darker[0], darker[1], darker[2], 255])
    );
}

#[test]
fn a_floor_mask_larger_than_its_diamond_is_not_drawn() {
    // 0x438cf8 does not clip; the shipped masks fit the diamond, and a
    // larger one is refused rather than written past the picture.
    let mut shadows = FloorShadows {
        floors: Some(Some(floors(&vec![vec![0u8; 33]; 16]))),
        ..FloorShadows::default()
    };
    assert!(shadows.mask(1, 0).is_none());
    let mut shadows = FloorShadows {
        floors: Some(Some(floors(&vec![vec![0u8; 32]; 17]))),
        ..FloorShadows::default()
    };
    assert!(shadows.mask(1, 0).is_none());
    let mut shadows = FloorShadows {
        floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
        ..FloorShadows::default()
    };
    assert!(shadows.mask(1, 0).is_some());
}

#[test]
fn new_floors_read_shadowed_items_again() {
    let mut thumbnails = Thumbnails::default();
    thumbnails.insert(1, Some(Item { thumbnail: None }));
    thumbnails.items.insert(2, Some(Item { thumbnail: None }));
    thumbnails.shadowed.insert(2);
    let asked = thumbnails.shadows.asked;
    let _ = thumbnails.shadows.mask(1, 0);
    assert_ne!(thumbnails.shadows.asked, asked);
    thumbnails.set_floors(floors(&vec![vec![0u8; 32]; 16]));
    assert!(thumbnails.item(1).is_some());
    assert!(!thumbnails.items.contains_key(&2));
    assert!(thumbnails.shadowed.is_empty());
    // Only zooms 0 to 2 have masks; no other wraps onto one.
    let floor = floors(&vec![vec![0u8; 32]; 16]);
    assert!(shadow_mask_in(&floor, 0, 0).is_some());
    assert!(shadow_mask_in(&floor, 3, 0).is_none());
    assert!(shadow_mask_in(&floor, 256, 0).is_none());
}
