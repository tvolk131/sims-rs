//! Catalog items and icons, the rendered thumbnail's cells and zoom, and balloon pictures.

use super::*;

#[test]
fn a_thumbnails_left_cell_is_centred_on_the_templates_first_cell() {
    let mut thumbnails = Thumbnails::default();
    // The left cell red, the right green.
    let thumbnail = image(74, 37, |x, _| {
        if x < 37 {
            [200, 0, 0, 255]
        } else {
            [0, 200, 0, 255]
        }
    });
    thumbnails.insert(
        7,
        Some(Item {
            thumbnail: Some(thumbnail),
        }),
    );
    let icon = thumbnails.icon(&art(), 7).unwrap();
    assert_eq!([icon.width, icon.height], [45, 45]);
    // (45 - 37) / 2 = 4 on each side.
    assert_eq!(icon.pixel(3, 20), Some([0, 0, 90, 255]));
    assert_eq!(icon.pixel(4, 4), Some([200, 0, 0, 255]));
    assert_eq!(icon.pixel(40, 40), Some([200, 0, 0, 255]));
    assert_eq!(icon.pixel(41, 20), Some([0, 0, 90, 255]));
    assert_eq!(icon.pixel(20, 41), Some([0, 0, 90, 255]));
}

#[test]
fn a_narrow_thumbnail_is_centred_whole_rounding_toward_zero() {
    let mut thumbnails = Thumbnails::default();
    thumbnails.insert(
        7,
        Some(Item {
            thumbnail: Some(image(16, 16, |_, _| [200, 0, 0, 255])),
        }),
    );
    let icon = thumbnails.icon(&art(), 7).unwrap();
    // (45 - 16) / 2 = 14.
    assert_eq!(icon.pixel(13, 14), Some([0, 0, 90, 255]));
    assert_eq!(icon.pixel(14, 14), Some([200, 0, 0, 255]));
    assert_eq!(icon.pixel(29, 29), Some([200, 0, 0, 255]));
    assert_eq!(icon.pixel(30, 29), Some([0, 0, 90, 255]));
}

#[test]
fn an_item_without_a_thumbnail_shows_the_template_and_no_item_shows_nothing() {
    let mut thumbnails = Thumbnails::default();
    thumbnails.insert(7, Some(Item { thumbnail: None }));
    thumbnails.insert(8, None);
    let icon = thumbnails.icon(&art(), 7).unwrap();
    assert!(icon.rgba.chunks(4).all(|p| p == [0, 0, 90, 255]));
    assert!(thumbnails.icon(&art(), 8).is_none());
    assert!(thumbnails.icon(&art(), 9).is_none());
}

#[test]
fn a_definition_without_graphics_needs_an_interaction_table_with_entries() {
    let own = iff(&[
        (b"TTAB", 300, table_chunk(2)),
        (b"TTAB", 301, table_chunk(0)),
    ]);
    let semi = iff(&[(b"TTAB", 4096, table_chunk(1))]);
    // Its own file's table, with entries or without.
    assert!(interactions(&own, None, &definition(300)));
    assert!(!interactions(&own, Some(&semi), &definition(301)));
    // The semi-global file's, when its own has none of that ID.
    assert!(interactions(&own, Some(&semi), &definition(4096)));
    assert!(!interactions(&own, None, &definition(4096)));
    // No table: 0, -1 on a lead, or another negative number.
    for id in [0, -1, -2] {
        assert!(!interactions(&own, Some(&semi), &definition(id)));
    }
}

#[test]
fn a_thumbnail_that_does_not_decode_is_an_error_and_keeps_none() {
    let mut definition = definition(0);
    definition[CATALOG_STRINGS..CATALOG_STRINGS + 2].copy_from_slice(&5u16.to_le_bytes());
    let file = iff(&[(b"BMP_", 5, b"XX not a bitmap".to_vec())]);
    let (kept, problem) = thumbnail(&file, &definition, true);
    assert!(kept.is_none());
    assert!(problem.is_some());
    // No BMP_ of that ID is no thumbnail and no error.
    let (kept, problem) = thumbnail(&iff(&[]), &definition, true);
    assert!(kept.is_none() && problem.is_none());
}

#[test]
fn a_rendered_thumbnail_shrinks_through_the_speech_pictures_filter() {
    // A 60 by 60 picture: squared, then shrunk by 37/60 as a float,
    // and 60 times that is a hair over 37, so each side is 38
    // (0x4ba8a4 rounds up), and the two cells make 76 by 38.
    let side = 60;
    let picture = image(side, side, |x, _| [x as u8 * 4, 0, 0, 255]);
    let (x, y) = ((SURFACE - 60) / 2, (SURFACE - 60) / 2);
    let surface = draw_on_surface(&picture, x, y, [0, 0, 0, 255]);
    let (_, w, h) = shrink_into_cell(&surface, [x, y, 60, 60], CELL).unwrap();
    assert_eq!((w, h), (38, 38));
    // A picture no wider than the cell is copied: the rect grows to
    // 37 and the scale is 1.
    let small = image(10, 10, |_, _| [8, 4, 8, 255]);
    let (x, y) = ((SURFACE - 10) / 2, (SURFACE - 10) / 2);
    let surface = draw_on_surface(&small, x, y, [0, 0, 0, 255]);
    let (words, w, h) = shrink_into_cell(&surface, [x, y, 10, 10], CELL).unwrap();
    assert_eq!((w, h), (37, 37));
    let centre = words[18 * w + 18];
    assert_eq!(crate::hud::rgb565(centre), crate::hud::rgb565(0x0821));
}

#[test]
fn a_rendered_thumbnail_is_twice_its_cells_width_and_opaque() {
    // 60 by 60, red on the left half and green on the right: the
    // cell shrinks it to 38 (0x4e5a9f, 0x4ba79c).
    let rows = vec![[vec![1u8; 30], vec![2u8; 30]].concat(); 60];
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
        (b"SPR2", 10, spr2_rows(&rows)),
        (b"DGRP", 100, dgrp(&[(0xff, 3, &[10])])),
    ]);
    let mut definition = drawn(100, 1, 0, 0);
    definition[PREVIEW_FLAGS] = 1;
    let backgrounds = [[0, 0, 0, 0], [0, 0, 90, 255]];
    let thumbnail = rendered(
        &file,
        &definition,
        backgrounds,
        &mut FloorShadows::default(),
        None,
    )
    .unwrap();
    assert_eq!([thumbnail.width, thumbnail.height], [76, 38]);
    // Each cell is red at its left, green at its right, and blended
    // across the middle by the filter.
    let row = |cell: u32| (0..38).map(move |x| 38 * cell + x);
    let shown = |x| rgb_at(&thumbnail, x, 19);
    assert_eq!(shown(0), as_shown(RED));
    assert_eq!(shown(37), as_shown(GREEN));
    // A blend carries both, not a dark seam.
    assert!(row(0).any(|x| {
        let [r, g, b] = shown(x);
        r > 0 && g > 0 && b == 0
    }));
    assert!(
        thumbnail
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 255)
    );
    // Each cell is the shared shrink of its own surface.
    for (cell, background) in backgrounds.into_iter().enumerate() {
        let picture =
            render_object_zoom(&file, &definition, 3, 0, None, cell == 1, background).unwrap();
        let (w, h) = (i64::from(picture.width), i64::from(picture.height));
        let (x, y) = ((SURFACE - w) / 2, (SURFACE - h) / 2);
        let surface = draw_on_surface(&picture, x, y, background);
        let (words, out_w, _) = shrink_into_cell(&surface, [x, y, w, h], CELL).unwrap();
        for (n, word) in words.iter().enumerate() {
            let (px, py) = ((n % out_w) as u32, (n / out_w) as u32);
            let shown = thumbnail
                .pixel(out_w as u32 * cell as u32 + px, py)
                .unwrap();
            assert_eq!(shown[..3], crate::hud::rgb565(*word), "{cell} {px} {py}");
        }
    }
}

#[test]
fn a_rendered_thumbnail_keeps_a_near_zoom_that_draws_nothing_and_has_none() {
    // Zoom 3 (near) draws nothing; zoom 2 draws the sprite. 0x4384c8
    // keeps zoom 3, whose rect is empty, and 0x4e5aee gives no picture.
    let group = dgrp(&[(0xff, 3, &[]), (0xff, 2, &[10])]);
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, group),
    ]);
    let mut definition = drawn(100, 1, 0, 0);
    definition[PREVIEW_FLAGS] = 1;
    assert!(zoomed(&file, &definition, 2, 0).is_some());
    assert!(zoomed(&file, &definition, 3, 0).is_none());
    let none = rendered(
        &file,
        &definition,
        [[0, 0, 90, 255]; 2],
        &mut FloorShadows::default(),
        None,
    );
    assert!(none.is_none());
}

#[test]
fn balloon_picture_picks_forced_zoom_or_largest_zoom_with_3px_margin() {
    let mut thumbnails = Thumbnails::default();
    let z1 = image(40, 30, |_, _| [10, 0, 0, 255]);
    let z2 = image(100, 90, |_, _| [0, 20, 0, 255]);
    let z3 = image(164, 120, |_, _| [0, 0, 30, 255]); // (168-164)/2 = 2 < 3
    thumbnails.insert_balloon(42, Some([z1, z2, z3].map(Rendered::Picture)));

    // Auto-fit in 168x127 rejects zoom 3 (margin 2 < 3) and selects zoom 2 (margin 34, 18 >= 3).
    let auto = thumbnails.balloon_picture(42, None, 168, 127).unwrap();
    assert_eq!([auto.width, auto.height], [100, 90]);
    // Forced zoom 3 or zoom 1 overrides auto-fit (0x4385cf).
    let forced3 = thumbnails.balloon_picture(42, Some(3), 168, 127).unwrap();
    assert_eq!([forced3.width, forced3.height], [164, 120]);
    let forced1 = thumbnails.balloon_picture(42, Some(1), 168, 127).unwrap();
    assert_eq!([forced1.width, forced1.height], [40, 30]);
    // If even zoom 1 does not have 3px margin, falls back to zoom 1 (0x4386fa).
    let fallback = thumbnails.balloon_picture(42, None, 30, 20).unwrap();
    assert_eq!([fallback.width, fallback.height], [40, 30]);
}

#[test]
fn a_forced_zoom_outside_one_to_three_draws_nothing() {
    // 0x4385d5: the caller's zoom goes unchecked into the camera
    // (0x4b4509), and 0x407847 finds no view of that zoom.
    let mut thumbnails = Thumbnails::default();
    let zooms = [(40, 30), (100, 90), (150, 110)].map(|(w, h)| image(w, h, |_, _| [1, 2, 3, 255]));
    thumbnails.insert_balloon(42, Some(zooms.map(Rendered::Picture)));
    for zoom in [0, 4, 5, u32::MAX] {
        assert!(
            thumbnails
                .balloon_picture(42, Some(zoom), 168, 127)
                .is_none()
        );
    }
    let forced = thumbnails.balloon_picture(42, Some(2), 168, 127).unwrap();
    assert_eq!([forced.width, forced.height], [100, 90]);
}

#[test]
fn an_empty_zoom_fits_and_leaves_the_slot_blank() {
    // 0x4387a1: a zoom with no sprites keeps the empty rect, whose
    // `left - right` wraps to -1 at 0x4386c1, so (168 - 1) / 2 >= 3 and
    // zoom 3 is taken (0x4386e6) with nothing to draw; zoom 2 is not.
    let mut thumbnails = Thumbnails::default();
    let z1 = image(40, 30, |_, _| [10, 0, 0, 255]);
    let z2 = image(100, 90, |_, _| [0, 20, 0, 255]);
    thumbnails.insert_balloon(
        42,
        Some([
            Rendered::Picture(z1.clone()),
            Rendered::Picture(z2.clone()),
            Rendered::Empty,
        ]),
    );
    assert!(thumbnails.balloon_picture(42, None, 168, 127).is_none());
    assert!(thumbnails.balloon_picture(42, Some(3), 168, 127).is_none());
    // A 7 by 7 slot still takes it: (7 - 1) / 2 = 3.
    assert!(thumbnails.balloon_picture(42, None, 7, 7).is_none());
    // A 6 wide slot does not, (6 - 1) / 2 = 2, nor do zooms 2 and 1, so
    // the far zoom is drawn (0x4386ff).
    assert_eq!(thumbnails.balloon_picture(42, None, 6, 7), Some(&z1));
    // An empty middle zoom stops the search there too.
    thumbnails.insert_balloon(
        43,
        Some([
            Rendered::Picture(z1.clone()),
            Rendered::Empty,
            Rendered::Picture(image(164, 120, |_, _| [0, 0, 30, 255])),
        ]),
    );
    assert!(thumbnails.balloon_picture(43, None, 168, 127).is_none());
    // A zoom past the port's budget never fits, so the search goes on.
    thumbnails.insert_balloon(
        44,
        Some([
            Rendered::Picture(z1.clone()),
            Rendered::Picture(z2.clone()),
            Rendered::Oversized,
        ]),
    );
    assert_eq!(thumbnails.balloon_picture(44, None, 168, 127), Some(&z2));
    // An empty far zoom that nothing nearer beats draws nothing either.
    thumbnails.insert_balloon(
        45,
        Some([Rendered::Empty, Rendered::Oversized, Rendered::Oversized]),
    );
    assert!(thumbnails.balloon_picture(45, None, 4, 4).is_none());
    // A dialog's picture whose nearest zoom is empty is the fill alone.
    thumbnails.insert(46, Some(Item { thumbnail: None }));
    thumbnails.insert_dialog_preview(
        46,
        Some([
            Rendered::Picture(z1),
            Rendered::Picture(z2),
            Rendered::Empty,
        ]),
    );
    let picture = thumbnails.dialog_picture(46).unwrap();
    assert!(picture.rgba.chunks(4).all(|p| p == [0, 0, 0x52, 255]));
}

#[test]
fn a_rendered_thumbnails_second_cell_draws_through_the_pointers_palette() {
    // 0x4e5886: the loop's index 1 passes mode 1, which 0x438509
    // stores at the context's +0x35, the pointer's palette.
    let file = iff(&[
        (b"PALT", 1, palt(&[[0, 0, 0], RED])),
        (b"SPR2", 10, spr2(1)),
        (b"DGRP", 100, far_dgrp(&[10])),
        (b"SPR2", WIDE, spr2_blank(200)),
    ]);
    let mut definition = drawn(100, 1, 0, 0);
    definition[PREVIEW_FLAGS] = 1;
    let pointed = render_object_zoom(&file, &definition, 1, 0, None, true, [0; 4]).unwrap();
    assert_eq!(first_pixel(&pointed), tint_pointed(RED));
    assert_ne!(tint_pointed(RED), RED);
    let thumbnail = rendered(
        &file,
        &definition,
        [[0, 0, 90, 255]; 2],
        &mut FloorShadows::default(),
        None,
    )
    .unwrap();
    let rgb = |x, y| thumbnail.pixel(x, y).map(|p| [p[0], p[1], p[2]]);
    assert_eq!(rgb(18, 18), Some(as_shown(RED)));
    assert_eq!(rgb(37 + 18, 18), Some(as_shown(tint_pointed(RED))));
}
