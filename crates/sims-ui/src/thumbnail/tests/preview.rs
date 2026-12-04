//! Drawing a preview: facing, graphic, `SPR#` and `SPR2` sprites, draw groups, depth, blending, budgets and the dialog picture.

use super::*;

#[test]
fn a_preview_faces_the_truncated_remainder_of_its_direction_plus_four() {
    // 0x4385b7..0x4385c9: idiv keeps the dividend's sign.
    assert_eq!(preview_facing(&drawn(0, 0, 0, 3)), 7);
    assert_eq!(preview_facing(&drawn(0, 0, 0, 4)), 0);
    assert_eq!(preview_facing(&drawn(0, 0, 0, -5)), -1);
    assert_eq!(preview_facing(&drawn(0, 0, 0, -12)), 0);
    // Facing -1 matches the view whose direction has bit 31 (0x407847,
    // `1 << (facing & 31)`), not bit 7.
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR2", 10, spr2(1)),
        (b"SPR2", 11, spr2(2)),
        (
            b"DGRP",
            100,
            dgrp(&[(1 << 7, 1, &[10]), (1 << 31, 1, &[11])]),
        ),
    ]);
    let picture = zoomed(&file, &drawn(100, 1, 0, -5), 1, 0).unwrap();
    assert_eq!(first_pixel(&picture), GREEN);
    let picture = zoomed(&file, &drawn(100, 1, 0, 3), 1, 0).unwrap();
    assert_eq!(first_pixel(&picture), RED);
}

#[test]
fn a_preview_draws_its_preview_graphic_wrapping_one_at_or_past_the_count() {
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR2", 10, spr2(1)),
        (b"SPR2", 11, spr2(2)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
        (b"DGRP", 101, dgrp(&[(0xff, 1, &[11])])),
    ]);
    let picture = |graphic: i16| {
        let definition = drawn(100, 2, graphic, 0);
        assert_eq!(preview_graphic(&definition), i32::from(graphic));
        zoomed(&file, &definition, 1, preview_graphic(&definition)).map(|image| first_pixel(&image))
    };
    // OBJD word 75 picks the group; at or past the count it wraps to 0
    // (0x438954), and a negative one has none (0x45764f).
    assert_eq!(picture(1), Some(GREEN));
    assert_eq!(picture(0), Some(RED));
    assert_eq!(picture(2), Some(RED));
    assert_eq!(picture(-1), None);
    // The signed interval of 0x45768a: no groups when the last wraps
    // below the first, and a first group of 0 is drawn.
    assert_eq!(preview_group(&drawn(100, 2, 0, 0), 1), Some(101));
    assert_eq!(preview_group(&drawn(0x7ff0, 0x20, 0, 0), 0), None);
    assert_eq!(preview_group(&drawn(100, 0, 0, 0), 0), None);
    assert_eq!(preview_group(&drawn(0, 1, 0, 0), 0), Some(0));
    assert_eq!(preview_group(&drawn(-3, 2, 0, 0), 1), Some((-2i16) as u16));
}

#[test]
fn a_previews_spr_hash_is_read_as_the_sprite_cache_reads_it() {
    let colour = |file: &Iff, id, global: Option<&Palette>| {
        preview_sprite(file, id, 0, global).map(|(frame, _, _)| {
            let p = &frame.rgba[..4];
            [p[0], p[1], p[2], p[3]]
        })
    };
    let global = Palette(vec![[0, 0, 0], GREEN]);
    let file = flagged_iff(&[
        (b"PALT", 1, 0x10, palt(&[[0, 0, 0], RED])),
        // Little-endian with flag 0x10: read as it stands.
        (b"SPR#", 10, 0x10, spr_hash(504, 1, 1, true)),
        // The same bytes without 0x10 are taken as big-endian
        // (0x41d3a7), so the version is not one the cache reads.
        (b"SPR#", 11, 0, spr_hash(504, 1, 1, true)),
        // Big-endian without 0x10, version 505: any version from 500
        // to 999 loads.
        (b"SPR#", 12, 0, spr_hash(505, 1, 1, false)),
        // A negative palette word, and version 500 with none, take the
        // global palette (0x4c158b..0x4c15d5).
        (b"SPR#", 13, 0x10, spr_hash(504, u32::MAX, 1, true)),
        (b"SPR#", 14, 0x10, spr_hash(500, 0, 1, true)),
        // Version 999 has an empty rectangle (0x4c8d71).
        (b"SPR#", 15, 0x10, spr_hash(999, 1, 1, true)),
    ]);
    assert_eq!(colour(&file, 10, None), Some([200, 0, 0, 255]));
    assert_eq!(colour(&file, 11, None), None);
    assert_eq!(colour(&file, 12, None), Some([200, 0, 0, 255]));
    assert_eq!(colour(&file, 13, Some(&global)), Some([0, 200, 0, 255]));
    assert_eq!(colour(&file, 14, Some(&global)), Some([0, 200, 0, 255]));
    // Without GlobalCLUT.pal those draw nothing.
    assert_eq!(colour(&file, 13, None), None);
    assert_eq!(colour(&file, 15, Some(&global)), None);
}

#[test]
fn a_preview_takes_a_sprites_spr_hash_before_its_spr2() {
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR#", 10, spr_legacy(1)),
        (b"SPR2", 10, spr2(2)),
        (b"SPR#", 11, b"not a sprite".to_vec()),
        (b"SPR2", 11, spr2(2)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
        (b"DGRP", 101, dgrp(&[(0xff, 1, &[11])])),
    ]);
    // 0x4c8e0d: the 2 by 2 SPR# of ID 10, not its 1 by 1 SPR2.
    let picture = zoomed(&file, &drawn(100, 2, 0, 0), 1, 0).unwrap();
    assert_eq!([picture.width, picture.height], [2, 2]);
    assert_eq!(first_pixel(&picture), RED);
    // An SPR# that does not decode draws nothing, not the SPR2.
    assert!(zoomed(&file, &drawn(100, 2, 1, 0), 1, 1).is_none());
    // 0x438b4c offsets the SPR# frame's own rectangle, so its stored
    // left edge of 8 moves it right of the SPR2 beside it at (0, 0).
    let mixed = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR#", 10, spr_legacy_at(1, 8)),
        (b"SPR2", 12, spr2(2)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[12, 10])])),
    ]);
    let picture = zoomed(&mixed, &drawn(100, 1, 0, 0), 1, 0).unwrap();
    assert_eq!([picture.width, picture.height], [10, 2]);
    assert_eq!(picture.pixel(0, 1).map(|p| [p[0], p[1], p[2]]), Some(GREEN));
    assert_eq!(picture.pixel(8, 0).map(|p| [p[0], p[1], p[2]]), Some(RED));
    assert_eq!(picture.pixel(4, 0).map(|p| p[3]), Some(0));
}

#[test]
fn a_preview_decoding_too_many_sprites_or_sprite_pixels_is_none() {
    // A 255 by 255 frame referenced past the pixel budget, and a 2 by 2
    // one past the sprite count, each against a few that fit.
    let big = u32::try_from(MAX_DECODED_PIXELS / (255 * 255) + 1).unwrap();
    let big: Vec<u32> = vec![10; big as usize];
    let many = vec![11u32; MAX_LAYERS + 1];
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR#", 10, spr_legacy_sized(1, 0, 255)),
        (b"SPR#", 11, spr_legacy(1)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &big[..])])),
        (b"DGRP", 101, dgrp(&[(0xff, 1, &big[..4])])),
        (b"DGRP", 102, dgrp(&[(0xff, 1, &many[..])])),
        (b"DGRP", 103, dgrp(&[(0xff, 1, &many[..MAX_LAYERS])])),
    ]);
    let picture = |graphic| zoomed(&file, &drawn(100, 4, 0, 0), 1, graphic);
    assert!(picture(0).is_none());
    assert!(picture(1).is_some());
    assert!(picture(2).is_none());
    assert!(picture(3).is_some());
}

#[test]
fn a_legacy_draw_groups_direction_byte_is_sign_extended() {
    // 0x40794e: a version 20002 view's direction byte 0x80 reads as
    // 0xffff_ff80, which facing -1's bit 31 matches; a version 20003
    // view's 0x80 does not.
    let legacy = |direction: u8| legacy_dgrp(direction, &[(-3, 10, 0, 0.0)]);
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, legacy(0x80)),
        (b"DGRP", 101, legacy(0x7f)),
        (b"DGRP", 102, dgrp(&[(0x80, 1, &[10])])),
    ]);
    let picture = |graphic| zoomed(&file, &drawn(100, 3, 0, -5), 1, graphic);
    assert!(picture(0).is_some());
    assert!(picture(1).is_none());
    assert!(picture(2).is_none());
}

#[test]
fn a_zoom_with_no_view_or_no_sprites_draws_nothing() {
    // 0x407847 takes the view of exactly the asked zoom; a zoom whose
    // view lists no sprites, or with no view at all, leaves 0x43878f's
    // rect empty (0x4387a1), which the fit takes.
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (
            b"DGRP",
            100,
            dgrp(&[(1, 1, &[10]), (1, 2, &[10]), (1, 3, &[])]),
        ),
    ]);
    let definition = drawn(100, 1, 0, 4);
    let render = |zoom| render_zoom(&file, &definition, zoom, 0, None, false, [0; 4], None);
    assert!(matches!(render(1), Rendered::Picture(_)));
    assert!(matches!(render(2), Rendered::Picture(_)));
    assert_eq!(render(3), Rendered::Empty);
    assert_eq!(render(0), Rendered::Empty);
    assert_eq!(render(4), Rendered::Empty);
}

#[test]
fn a_read_preview_keeps_an_empty_near_zoom_so_the_slot_stays_blank() {
    // The readers keep each zoom's measure, so an empty zoom 3 is taken
    // (0x4386e6) where the drawn zoom 2 would also fit.
    const GUID: u32 = 0x3300_0001;
    let mut definition = drawn(100, 1, 0, 4);
    definition[0x1e..0x22].copy_from_slice(&GUID.to_le_bytes());
    let bytes = iff_bytes(&[
        (b"OBJD", 128, definition),
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (
            b"DGRP",
            100,
            dgrp(&[(1, 1, &[10]), (1, 2, &[10]), (1, 3, &[])]),
        ),
    ]);
    let mut index = Index {
        root: std::path::PathBuf::new(),
        mounts: Vec::new(),
        resources: Vec::new(),
        diagnostics: Vec::new(),
    };
    index
        .add_character_files(&BTreeMap::from([("thing.iff".to_owned(), bytes)]))
        .unwrap();
    let catalog = Catalog {
        global: 0,
        objects: vec![sims_content::Object {
            guid: GUID,
            resource: 0,
            chunk: 128,
            kind: 4,
            master: 0,
        }],
        by_guid: BTreeMap::from([(GUID, 0)]),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let mut thumbnails = Thumbnails::default();
    thumbnails.read_balloon(&index, &catalog, GUID).unwrap();
    assert!(thumbnails.has_balloon_pictures(GUID));
    assert!(thumbnails.balloon_picture(GUID, None, 168, 127).is_none());
    assert!(
        thumbnails
            .balloon_picture(GUID, Some(2), 168, 127)
            .is_some()
    );
    thumbnails.insert(GUID, Some(Item { thumbnail: None }));
    thumbnails
        .read_dialog_preview(&index, &catalog, GUID)
        .unwrap();
    let picture = thumbnails.dialog_picture(GUID).unwrap();
    assert!(picture.rgba.chunks(4).all(|p| p == [0, 0, 0x52, 255]));
}

#[test]
fn a_dialogs_object_picture_is_120_square_on_navy_where_the_icon_is_45() {
    let mut thumbnails = Thumbnails::default();
    let red = [200, 0, 0, 255];
    let z1 = image(20, 10, |_, _| red);
    let z2 = image(100, 80, |_, _| red);
    // 0x438660: zoom 3 leaves (120 - 118) / 2 = 1 < 3, so zoom 2 fits.
    let z3 = image(118, 60, |_, _| [0, 200, 0, 255]);
    thumbnails.insert(7, Some(Item { thumbnail: None }));
    thumbnails.insert_dialog_preview(7, Some([z1, z2, z3].map(Rendered::Picture)));
    // A balloon's pictures (graphic 0, 0x51068b) are not the dialog's.
    thumbnails.insert_balloon(
        7,
        Some([
            Rendered::Empty,
            Rendered::Picture(image(4, 4, |_, _| [9, 9, 9, 255])),
            Rendered::Empty,
        ]),
    );
    let picture = thumbnails.dialog_picture(7).unwrap();
    assert_eq!([picture.width, picture.height], [120, 120]);
    let navy = [0, 0, 0x52, 255];
    assert_eq!(picture.pixel(0, 0), Some(navy));
    // (120 - 100) / 2 = 10 across, (120 - 80) / 2 = 20 down.
    assert_eq!(picture.pixel(9, 20), Some(navy));
    assert_eq!(picture.pixel(10, 20), Some(red));
    assert_eq!(picture.pixel(109, 99), Some(red));
    assert_eq!(picture.pixel(110, 99), Some(navy));
    assert_eq!(picture.pixel(10, 100), Some(navy));
    // The 45 by 45 icon of the same item (0x4ccaa0) stays the catalog's.
    let icon = thumbnails.icon(&art(), 7).unwrap();
    assert_eq!([icon.width, icon.height], [45, 45]);
    // An item with no picture is the fill alone; no item, no picture.
    thumbnails.insert(8, Some(Item { thumbnail: None }));
    let fill = thumbnails.dialog_picture(8).unwrap();
    assert!(fill.rgba.chunks(4).all(|p| p == navy));
    thumbnails.insert(9, None);
    thumbnails.insert_dialog_preview(
        9,
        Some([
            Rendered::Oversized,
            Rendered::Picture(image(4, 4, |_, _| red)),
            Rendered::Oversized,
        ]),
    );
    assert!(thumbnails.dialog_picture(9).is_none());
}

#[test]
fn a_preview_loads_its_draw_groups_as_the_game_does() {
    // 0x4079d9: a 16-bit group keeps only its type -3 sprites; 0x4079c2:
    // version 20002 carries z, which 0x438ae4 raises by `2 << zoom` a
    // unit.
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR2", 10, spr2(1)),
        (b"SPR2", 11, spr2(2)),
        (
            b"DGRP",
            100,
            legacy_dgrp(0xff, &[(0, 11, 3, 0.0), (-3, 10, 0, 0.0)]),
        ),
        (
            b"DGRP",
            101,
            legacy_dgrp(0xff, &[(-3, 10, 0, 0.0), (-3, 11, 0, 1.0)]),
        ),
    ]);
    let picture = zoomed(&file, &drawn(100, 2, 0, 0), 1, 0).unwrap();
    assert_eq!([picture.width, picture.height], [1, 1]);
    assert_eq!(first_pixel(&picture), RED);
    // The z of 1.0 lifts the green sprite 4 rows above the red one.
    let picture = zoomed(&file, &drawn(100, 2, 1, 0), 1, 1).unwrap();
    assert_eq!([picture.width, picture.height], [1, 5]);
    assert_eq!(first_pixel(&picture), GREEN);
    assert_eq!(picture.pixel(0, 4).map(|p| [p[0], p[1], p[2]]), Some(RED));
}

#[test]
fn a_previews_spr_hash_depth_companion_hides_and_orders_its_pixels() {
    // 503: the second half of the frames are the first half's depth
    // companions (0x4c154e, 0x4c19c8). Byte 255 draws nothing
    // (0x4ca62e); the rest test at the tile's depth plus the byte's
    // and keep the nearer pixel.
    let companion = |colour: u8, rows: &[u8]| {
        legacy_set(503, &[legacy_frame(&[colour, colour]), legacy_frame(rows)])
    };
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN, BLUE])),
        (b"SPR#", 10, companion(1, &[255, 0])),
        (b"SPR#", 11, companion(1, &[0, 254])),
        (b"SPR#", 12, companion(3, &[100, 100])),
        (b"SPR#", 13, legacy_set(502, &[legacy_frame(&[2, 2])])),
        (
            b"SPR#",
            14,
            legacy_set(501, &[legacy_frame(&[1, 1]), legacy_frame(&[0, 0])]),
        ),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
        (b"DGRP", 101, dgrp(&[(0xff, 1, &[11, 12])])),
        (b"DGRP", 102, dgrp(&[(0xff, 1, &[11, 13, 12])])),
        (b"DGRP", 103, dgrp(&[(0xff, 1, &[14])])),
    ]);
    let rgb = |picture: &Image, x, y| picture.pixel(x, y).map(|p| [p[0], p[1], p[2]]);
    let picture = zoomed(&file, &drawn(100, 4, 0, 0), 1, 0).unwrap();
    assert_eq!(picture.pixel(0, 0).map(|p| p[3]), Some(0));
    assert_eq!(picture.pixel(1, 1), Some([200, 0, 0, 255]));
    // The blue part drawn second shows only where the red one's
    // companion is deeper than its own.
    let picture = zoomed(&file, &drawn(100, 4, 1, 0), 1, 1).unwrap();
    assert_eq!(rgb(&picture, 0, 0), Some(RED));
    assert_eq!(rgb(&picture, 0, 1), Some(BLUE));
    // A colour-only SPR# (0x4c27c6) covers everything and writes no
    // depth, so the blue part after it still tests against the red
    // one's depth.
    let picture = zoomed(&file, &drawn(100, 4, 2, 0), 1, 2).unwrap();
    assert_eq!(rgb(&picture, 0, 0), Some(GREEN));
    assert_eq!(rgb(&picture, 0, 1), Some(BLUE));
    // 501 names no palette, so it draws nothing, as on the lot.
    assert!(zoomed(&file, &drawn(100, 4, 3, 0), 1, 3).is_none());
}

#[test]
fn a_previews_spr2_pixels_follow_the_depth_blitters_alpha_and_byte_255() {
    // 0x4bbbe4: 5-bit alpha 7 or less draws nothing and writes no depth;
    // 0x4bbc04: a translucent pixel over a drawn one blends through the
    // 5-6-5 table; 0x4bbbc9: byte 255 reads the table's entry past its
    // end, 0, so it lies at the anchor.
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR2", 10, spr2_pixel(0, 2, 7)),
        (b"SPR2", 11, spr2_pixel(200, 1, 31)),
        (b"SPR2", 12, spr2_pixel(0, 2, 16)),
        (b"SPR2", 13, spr2_pixel(255, 1, 31)),
        (b"SPR2", 14, spr2_pixel(254, 2, 31)),
        (b"SPR2", 15, spr2_pixel(0, 2, 31)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[10, 11])])),
        (b"DGRP", 101, dgrp(&[(0xff, 1, &[11, 12])])),
        (b"DGRP", 102, dgrp(&[(0xff, 1, &[13, 14])])),
        (b"DGRP", 103, dgrp(&[(0xff, 1, &[13, 15])])),
    ]);
    let pixel = |graphic: i16| {
        let definition = drawn(100, 4, graphic, 0);
        let picture = zoomed(&file, &definition, 1, i32::from(graphic)).unwrap();
        picture.pixel(0, 0).unwrap()
    };
    // The faint near pixel leaves no depth, so the far red one draws.
    assert_eq!(pixel(0), [200, 0, 0, 255]);
    let blended = blend565(GREEN, RED, (16 * 255 / 31) as u8);
    assert_eq!(pixel(1), [blended[0], blended[1], blended[2], 255]);
    // Byte 255 draws on nothing at the anchor, nearer than byte 254 and
    // farther than byte 0.
    assert_eq!(pixel(2), [200, 0, 0, 255]);
    assert_eq!(pixel(3), [0, 200, 0, 255]);
}

#[test]
fn a_preview_blends_each_translucent_pixel_with_the_cells_colour() {
    // 0x4e5813..0x4e5821 fill the surface with the cell's colour first,
    // so every translucent pixel blends through the 5-6-5 table
    // (0x4bbc04), one draw at a time; with no colour (a balloon) it
    // keeps its alpha.
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR2", 12, spr2_pixel(0, 2, 16)),
        (b"DGRP", 100, dgrp(&[(0xff, 1, &[12])])),
        (b"DGRP", 101, dgrp(&[(0xff, 1, &[12, 12])])),
    ]);
    let a = (16 * 255 / 31) as u8;
    let cell = [181, 0, 0, 255];
    let render = |graphic: i16, background| {
        let definition = drawn(100, 2, graphic, 0);
        render_object_zoom(
            &file,
            &definition,
            1,
            i32::from(graphic),
            None,
            false,
            background,
        )
        .unwrap()
        .pixel(0, 0)
        .unwrap()
    };
    let once = blend565(GREEN, [181, 0, 0], a);
    assert_eq!(render(0, cell), [once[0], once[1], once[2], 255]);
    let twice = blend565(GREEN, once, a);
    assert_eq!(render(1, cell), [twice[0], twice[1], twice[2], 255]);
    assert_eq!(render(0, [0; 4]), [0, 200, 0, a]);
}

#[test]
fn a_previews_depth_plane_is_16_bits() {
    // 0x4e5839..0x4e5844 fill the depth with 0xffff, and 0x4bbbd9
    // compares a pixel's 32-bit depth with the zero-extended word: a
    // piece seven tiles back puts byte 255 (the anchor) past 0xffff, so
    // it draws nothing, while six tiles back it draws.
    let piece = |sub: i16| {
        let mut definition = drawn(100, 1, 0, 4);
        definition[MASTER..MASTER + 2].copy_from_slice(&1i16.to_le_bytes());
        definition[SUB_INDEX..SUB_INDEX + 2].copy_from_slice(&sub.to_le_bytes());
        definition
    };
    let alpha = |back: i16| {
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2_pixel(255, 1, 31)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
            (b"OBJD", 1, piece(-1)),
            (b"OBJD", 2, piece(-back << 8)),
        ]);
        let picture = render_object_zoom(&file, &piece(-1), 1, 0, None, false, [0; 4]).unwrap();
        picture.pixel(0, 0).unwrap()[3]
    };
    assert_eq!(alpha(7), 0);
    assert_eq!(alpha(6), 255);
}

#[test]
fn a_preview_with_a_wild_z_or_too_many_tiles_has_no_picture() {
    let file = |z: f32| {
        iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, legacy_dgrp(0xff, &[(-3, 10, 0, z)])),
        ])
    };
    let definition = drawn(100, 1, 0, 0);
    assert!(zoomed(&file(1.0), &definition, 1, 0).is_some());
    assert!(zoomed(&file(1e30), &definition, 1, 0).is_none());
    assert!(zoomed(&file(f32::NAN), &definition, 1, 0).is_none());
    assert_eq!(sprite_rise(1.0, 1), Some(4));
    assert_eq!(sprite_rise(-1e30, 1), None);

    // Past MAX_LAYERS tiles, before any shadow is looked up.
    let piece = |sub: i16| {
        let mut definition = drawn(100, 1, 0, 4);
        definition[MASTER..MASTER + 2].copy_from_slice(&1i16.to_le_bytes());
        definition[SUB_INDEX..SUB_INDEX + 2].copy_from_slice(&sub.to_le_bytes());
        definition
    };
    let many = |count: usize| {
        let mut chunks: Vec<(&[u8; 4], u16, Vec<u8>)> = vec![
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[])])),
            (b"OBJD", 0, piece(-1)),
        ];
        for i in 0..count {
            chunks.push((b"OBJD", i as u16 + 1, piece(0)));
        }
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
            ..FloorShadows::default()
        };
        render_object_zoom(
            &iff(&chunks),
            &piece(-1),
            1,
            0,
            Some(&mut shadows),
            false,
            NAVY,
        )
    };
    assert!(many(2).is_some());
    assert!(many(MAX_LAYERS + 1).is_none());
}
