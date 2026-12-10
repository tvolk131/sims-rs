//! The canvas tests.

use super::band_sprites::{blit_opaque_flat_depth_unlit, blit_opaque_sprite_depth_unlit};
use super::*;

fn image(width: usize, height: usize, rgba: [u8; 4], depth: Option<u8>) -> Image {
    Image {
        width,
        height,
        rgba: rgba.repeat(width * height),
        depth: depth.map(|d| vec![d; width * height]),
    }
}

#[test]
fn a_taller_or_wider_mask_lines_up_at_the_top_left() {
    let pattern = image(2, 2, [9, 9, 9, 200], None);
    // A 3 by 4 mask whose alpha is its row times 10 plus its column,
    // times 5.
    let mut mask = image(3, 4, [0, 0, 0, 0], None);
    for y in 0..4 {
        for x in 0..3 {
            mask.rgba[(y * 3 + x) * 4 + 3] = (y * 10 + x) as u8 * 5;
        }
    }
    let masked = pattern.masked_top_left(&mask).unwrap();
    let alphas: Vec<u8> = masked.rgba.chunks(4).map(|p| p[3]).collect();
    let want = |row: usize, column: usize| ((200 * (row * 10 + column) * 5) / 255) as u8;
    assert_eq!(alphas, [want(0, 0), want(0, 1), want(1, 0), want(1, 1)]);
    assert_eq!((masked.width, masked.height), (2, 2));
    // `masked` keeps to masks of the same size.
    assert!(pattern.masked(&mask).is_none());
    let same = image(2, 2, [0, 0, 0, 51], None);
    for masked in [pattern.masked(&same), pattern.masked_top_left(&same)] {
        assert!(masked.unwrap().rgba.chunks(4).all(|p| p[3] == 40));
    }
    // A smaller mask, or one whose pixels fall short of its size,
    // gives none; an empty image stays empty.
    assert!(
        pattern
            .masked_top_left(&image(2, 1, [0, 0, 0, 255], None))
            .is_none()
    );
    assert!(
        pattern
            .masked_top_left(&image(1, 2, [0, 0, 0, 255], None))
            .is_none()
    );
    let mut short = image(2, 2, [0, 0, 0, 255], None);
    short.rgba.truncate(12);
    assert!(pattern.masked_top_left(&short).is_none());
    assert!(pattern.masked(&short).is_none());
    let empty = Image::empty();
    assert!(empty.masked_top_left(&mask).unwrap().is_empty());
    // A size whose byte count overflows gives none, on either side.
    let mut huge = image(1, 1, [0, 0, 0, 255], None);
    huge.width = usize::MAX / 4 + 1;
    huge.height = 2;
    huge.rgba.clear();
    assert!(huge.masked_top_left(&huge).is_none());
    assert!(pattern.masked_top_left(&huge).is_none());
    assert!(huge.masked(&huge).is_none());
}

#[test]
fn closer_pixels_win_and_ties_go_to_the_later_draw() {
    let mut c = Canvas::new(4, 4, [0, 0, 0]);
    c.draw(
        &image(2, 2, [255, 0, 0, 255], None),
        [0, 0],
        false,
        |_, _, _| 10,
    );
    c.draw(
        &image(2, 2, [0, 255, 0, 255], None),
        [1, 1],
        false,
        |_, _, _| 20,
    );
    assert_eq!(unpack_rgb(c.color[5]), [255, 0, 0]);
    assert_eq!(unpack_rgb(c.color[10]), [0, 255, 0]);
    c.draw(
        &image(1, 1, [0, 0, 255, 255], None),
        [1, 1],
        false,
        |_, _, _| 10,
    );
    assert_eq!(unpack_rgb(c.color[5]), [0, 0, 255]);
    assert_eq!(c.depth[5], 10);
}

#[test]
fn partial_alpha_blends_and_hides_what_is_drawn_behind_later() {
    let mut c = Canvas::new(1, 1, [0, 0, 0]);
    c.draw(
        &image(1, 1, [255, 255, 255, 128], None),
        [0, 0],
        false,
        |_, _, _| 5,
    );
    assert_eq!(
        unpack_rgb(c.color[0]),
        blend565([255, 255, 255], [0, 0, 0], 128)
    );
    assert_eq!(unpack_rgb(c.color[0]), [132, 130, 132]);
    assert_eq!(c.depth[0], 5);
    // Farther and opaque, drawn later: hidden by the soft edge.
    c.draw(
        &image(1, 1, [0, 255, 0, 255], None),
        [0, 0],
        false,
        |_, _, _| 10,
    );
    assert_eq!(unpack_rgb(c.color[0]), [132, 130, 132]);
    // Nearer: drawn over it.
    c.draw(
        &image(1, 1, [0, 255, 0, 255], None),
        [0, 0],
        false,
        |_, _, _| 1,
    );
    assert_eq!(unpack_rgb(c.color[0]), [0, 255, 0]);
}

#[test]
fn far_off_positions_draw_nothing_and_do_not_overflow() {
    let mut c = Canvas::new(2, 2, [0, 0, 0]);
    let img = image(3, 3, [1, 2, 3, 255], None);
    for at in [
        [i32::MAX, 0],
        [0, i32::MAX],
        [i32::MIN, i32::MIN],
        [i32::MAX, i32::MIN],
        [i32::MAX - 1, i32::MAX - 2],
    ] {
        c.draw(&img, at, false, |_, _, _| 0);
        c.draw(&img, at, true, |_, _, _| 0);
    }
    assert_eq!(c, Canvas::new(2, 2, [0, 0, 0]));
    // An image whose pixels are fewer than its size says draws nothing,
    // and so does one whose size overflows.
    let mut short = img.clone();
    short.rgba.truncate(4);
    c.draw(&short, [0, 0], false, |_, _, _| 0);
    let huge = Image {
        width: 1 << (usize::BITS - 2),
        height: 1,
        rgba: Vec::new(),
        depth: None,
    };
    c.draw(&huge, [0, 0], false, |_, _, _| 0);
    assert_eq!(c, Canvas::new(2, 2, [0, 0, 0]));
    // A canvas with no pixels takes any image.
    let mut empty = Canvas::new(usize::MAX, 0, [0, 0, 0]);
    empty.draw(&img, [0, 0], false, |_, _, _| 0);
    empty.draw(&huge, [0, 0], false, |_, _, _| 0);
}

#[test]
fn pixels_fainter_than_the_cutoff_are_not_drawn() {
    let mut c = Canvas::new(1, 1, [0, 0, 0]);
    c.draw(
        &image(1, 1, [255, 255, 255, FAINT - 1], None),
        [0, 0],
        false,
        |_, _, _| 5,
    );
    assert_eq!(
        (unpack_rgb(c.color[0]), c.depth[0]),
        ([0, 0, 0], EMPTY_DEPTH)
    );
    c.draw(
        &image(1, 1, [255, 255, 255, FAINT], None),
        [0, 0],
        false,
        |_, _, _| 5,
    );
    assert_ne!(unpack_rgb(c.color[0]), [0, 0, 0]);
    assert_eq!(c.depth[0], 5);
    // File alpha 8 of 31 (8 * 255 / 31 = 65) is the faintest drawn.
    assert_eq!(FAINT, (8 * 255 / 31) as u8);
}

#[test]
fn walls_win_up_to_one_unit_behind_and_sprites_only_at_ties() {
    let wall = image(1, 1, [0, 255, 0, 255], None);
    for (d, wins) in [(9, true), (10, true), (11, true), (12, false)] {
        let mut c = Canvas::new(1, 1, [0, 0, 0]);
        c.draw(
            &image(1, 1, [255, 0, 0, 255], None),
            [0, 0],
            false,
            |_, _, _| 10,
        );
        c.draw_wall(&wall, [0, 0], Light::FULL, |_, _| d);
        let expected = if wins {
            ([0, 255, 0], d as u16)
        } else {
            ([255, 0, 0], 10u16)
        };
        assert_eq!(
            (unpack_rgb(c.color[0]), c.depth[0]),
            expected,
            "wall at {d}"
        );
    }
    for (d, wins) in [(9, true), (10, true), (11, false)] {
        let mut c = Canvas::new(1, 1, [0, 0, 0]);
        c.draw(
            &image(1, 1, [255, 0, 0, 255], None),
            [0, 0],
            false,
            |_, _, _| 10,
        );
        c.draw(&wall, [0, 0], false, |_, _, _| d);
        let expected = if wins {
            ([0, 255, 0], d as u16)
        } else {
            ([255, 0, 0], 10u16)
        };
        assert_eq!(
            (unpack_rgb(c.color[0]), c.depth[0]),
            expected,
            "sprite at {d}"
        );
    }
    // A pixel whose depth function gives None is not drawn.
    let mut c = Canvas::new(1, 1, [0, 0, 0]);
    c.draw_lit(&wall, [0, 0], false, Light::FULL, |_, _, _| None);
    assert_eq!(c, Canvas::new(1, 1, [0, 0, 0]));
}

#[test]
fn blocked_preview_tint_matches_native_0x49bd78() {
    // Exact `0x49bd78` formula with intensity 0.9 packed through native
    // `0x4b9425` RGB565 palette storage:
    // gray = ((r + g + b) * (1/3) * 0.9 + 0.5).trunc(), red = min(255, gray + 0x30).
    assert_eq!(tint_blocked([0, 0, 0]), quantize565([0x30, 0, 0]));
    assert_eq!(tint_blocked([255, 255, 255]), quantize565([255, 230, 230]));
    assert_eq!(tint_blocked([90, 120, 150]), quantize565([156, 108, 108]));
    let mut c = Canvas::new(1, 1, [0, 0, 0]);
    c.draw_tinted(
        &image(1, 1, [90, 120, 150, 255], None),
        [0, 0],
        false,
        |_, _, _| Some(5),
    );
    assert_eq!(unpack_rgb(c.color[0]), quantize565([156, 108, 108]));
    assert_eq!(c.depth[0], 5);
}

#[test]
fn pointer_palette_lifts_luma_as_0x49bbfe() {
    // `0x49bbfe(rgb, 1.0, 0.09)`: a gray stays gray and gains
    // trunc(0.09 * 255 + 0.5) = 23; white clamps; the chroma is kept.
    let offset = f32::from_bits(0x3db8_51ec);
    assert_eq!(lift_luma([0, 0, 0], 1.0, offset), [23, 23, 23]);
    assert_eq!(lift_luma([255, 255, 255], 1.0, offset), [255, 255, 255]);
    assert_eq!(lift_luma([90, 120, 150], 1.0, offset), [113, 143, 173]);
    assert_eq!(lift_luma([200, 40, 10], 1.0, offset), [223, 63, 33]);
    assert_eq!(tint_pointed([90, 120, 150]), quantize565([113, 143, 173]));
    // The room's light plays no part, and the depth rule is the
    // sprite's.
    let mut c = Canvas::new(2, 1, [0, 0, 0]);
    c.draw_pointed(
        &image(2, 1, [90, 120, 150, 255], None),
        [0, 0],
        false,
        |x, _, _| (x == 0).then_some(5),
    );
    assert_eq!(unpack_rgb(c.color[0]), quantize565([113, 143, 173]));
    assert_eq!(c.depth[0], 5);
    assert_eq!(unpack_rgb(c.color[1]), [0, 0, 0]);
}

#[test]
fn put_draws_one_pixel_by_the_sprite_rule() {
    let mut c = Canvas::new(2, 2, [0, 0, 0]);
    c.plot(1, 0, 100, [10, 20, 30]);
    // Farther than what is there, too faint, or off the canvas: nothing.
    assert!(!c.put(1, 0, [255, 255, 255, 255], 101));
    assert!(!c.put(0, 0, [255, 255, 255, FAINT - 1], 5));
    for (x, y) in [(-1, 0), (0, -1), (2, 0), (0, 2), (i32::MAX, i32::MIN)] {
        assert!(!c.passes(x, y, 0));
        assert!(!c.put(x, y, [255, 255, 255, 255], 0));
    }
    assert_eq!(
        c.color_rgb(),
        vec![[0, 0, 0], [10, 20, 30], [0, 0, 0], [0, 0, 0]]
    );
    assert_eq!(c.depth, vec![EMPTY_DEPTH, 100, EMPTY_DEPTH, EMPTY_DEPTH]);
    // A tie wins; a soft pixel straight-alpha blends and writes its depth
    // without passing through the SPR2 5-5-5 lookup table.
    assert!(c.passes(1, 0, 100) && !c.passes(1, 0, 101));
    assert!(c.put(1, 0, [255, 255, 255, 255], 100));
    assert!(c.put(0, 1, [255, 255, 255, 128], -7));
    assert_eq!(unpack_rgb(c.color[1]), [255, 255, 255]);
    assert_eq!((unpack_rgb(c.color[2]), c.depth[2]), ([128, 128, 128], 0));
    // Odd 6-bit green is preserved on mesh pixels (whereas sprite blits
    // drop green's low bit through `blend565`).
    let mut g = Canvas::new(1, 1, [0, 4, 0]);
    assert!(g.put(0, 0, [0, 4, 0, 128], 10));
    assert_eq!(unpack_rgb(g.color[0]), [0, 4, 0]);
}

#[test]
fn depth_bytes_reach_the_depth_function_and_flips_mirror() {
    let mut c = Canvas::new(3, 1, [0, 0, 0]);
    let mut img = image(3, 1, [9, 9, 9, 255], Some(0));
    img.rgba[0] = 200;
    img.depth.as_mut().unwrap()[0] = 7;
    c.draw(&img, [0, 0], true, |x, _, b| x * 100 + i32::from(b));
    assert_eq!(unpack_rgb(c.color[2]), [200, 9, 9]);
    assert_eq!(c.depth, vec![0, 100, 207]);
}

#[test]
fn drawing_clips_at_the_edges() {
    let mut c = Canvas::new(2, 2, [0, 0, 0]);
    c.draw(
        &image(3, 3, [1, 2, 3, 255], None),
        [-1, -2],
        false,
        |_, _, _| 0,
    );
    assert_eq!(
        c.color_rgb(),
        vec![[1, 2, 3], [1, 2, 3], [0, 0, 0], [0, 0, 0]]
    );
}

/// Each pixel's light comes from its place in the image, also where
/// the image is clipped.
#[test]
fn shaded_pixels_take_the_light_of_their_place_in_the_image() {
    let mut c = Canvas::new(2, 1, [0, 0, 0]);
    let dark = Light::from_byte(0, 1.0);
    c.draw_shaded(
        &image(3, 1, [200, 200, 200, 255], None),
        [-1, 0],
        |x, y| if (x, y) == (2, 0) { Light::FULL } else { dark },
        |_, _, _| Some(0),
    );
    assert_eq!(unpack_rgb(c.color[0]), dark.apply([200; 3]));
    assert_eq!(unpack_rgb(c.color[1]), [200; 3]);
    assert_ne!(c.color[0], c.color[1]);
}

#[test]
fn each_pixel_names_what_drew_it_last() {
    let mut c = Canvas::new(3, 1, [0, 0, 0]);
    // Nobody's floor, then object 7 over two pixels.
    c.draw(
        &image(3, 1, [1, 1, 1, 255], None),
        [0, 0],
        false,
        |_, _, _| 50,
    );
    c.set_id(Some(7));
    c.draw(
        &image(2, 1, [2, 2, 2, 255], None),
        [0, 0],
        false,
        |_, _, _| 40,
    );
    // Person 9 behind object 7 on pixel 0, soft in front on pixel 1,
    // and too faint to count on pixel 2.
    c.set_id(Some(9));
    assert!(!c.put(0, 0, [3, 3, 3, 255], 45));
    assert!(c.put(1, 0, [3, 3, 3, 128], 30));
    assert!(!c.put(2, 0, [3, 3, 3, FAINT - 1], 0));
    assert_eq!(
        [c.id_at(0, 0), c.id_at(1, 0), c.id_at(2, 0)],
        [Some(7), Some(9), None]
    );
    // Off the canvas names nothing; a pen set to None draws nobody's
    // pixels; clearing forgets every ID and the pen.
    assert_eq!([c.id_at(-1, 0), c.id_at(3, 0), c.id_at(0, 1)], [None; 3]);
    c.set_id(None);
    c.plot(1, 0, 0, [4, 4, 4]);
    assert_eq!(c.id_at(1, 0), None);
    c.set_id(Some(7));
    c.clear([0, 0, 0]);
    c.plot(2, 0, 0, [4, 4, 4]);
    assert_eq!([c.id_at(0, 0), c.id_at(2, 0)], [None, None]);
    // The IDs taken keep what the canvas named then, not what it
    // names after a later draw.
    c.set_id(Some(7));
    c.plot(2, 0, 0, [4, 4, 4]);
    let taken = c.ids();
    c.set_id(Some(9));
    c.plot(1, 0, 0, [4, 4, 4]);
    c.plot(2, 0, 0, [4, 4, 4]);
    let then = [0, 1, 2, 3].map(|x| taken.id_at(x, 0));
    assert_eq!(then, [None, None, Some(7), None]);
    assert_eq!([c.id_at(1, 0), c.id_at(2, 0)], [Some(9), Some(9)]);
}

#[test]
fn quantizing_keeps_the_extremes() {
    assert_eq!(quantize565([255, 255, 255]), [255, 255, 255]);
    assert_eq!(quantize565([0, 0, 0]), [0, 0, 0]);
    assert_eq!(quantize565([0x84, 0x82, 0x84]), [0x84, 0x82, 0x84]);
}

#[test]
fn blend565_matches_the_originals_table_and_drops_greens_low_bit() {
    // Every 5-bit SPR2 alpha round-trips through `((k * 255) / 31) >> 3`,
    // and the `<= 7` cutoff (`0x4bbbe4`) aligns with `FAINT`.
    for k in 0..=31u16 {
        let a = ((k * 255) / 31) as u8;
        assert_eq!(u16::from(a >> 3), k, "k={k} a={a}");
        assert_eq!(a >= FAINT, k >= 8, "k={k} a={a}");
    }
    // Endpoints, midpoint, and a rounding-sensitive interior point from
    // `0x49a315..0x49a41c` (`[0; 3]` over `[104; 3]` at alpha 65 pins
    // both `+ 0.5` rounding steps in `blend_table`).
    assert_eq!(blend565([255, 255, 255], [0, 0, 0], 0), [0, 0, 0]);
    assert_eq!(blend565([255, 255, 255], [0, 0, 0], 65), [66, 65, 66]);
    assert_eq!(blend565([255, 255, 255], [0, 0, 0], 131), [132, 130, 132]);
    assert_eq!(blend565([255, 255, 255], [0, 0, 0], 255), [255, 251, 255]);
    assert_eq!(blend565([0, 0, 0], [104, 104, 104], 65), [82, 81, 82]);
    // Blended pixels always clear bit 0 of 6-bit green (`g5 << 1`) and
    // are already 5-6-5 quantized.
    for a in [65u8, 128, 197, 246] {
        for src in [[41, 77, 24], [100, 142, 60], [255, 255, 255]] {
            for dst in [[0, 4, 0], [57, 89, 32], [115, 113, 115]] {
                let out = blend565(src, dst, a);
                assert_eq!(quantize565(out), out, "src={src:?} dst={dst:?} a={a}");
                assert_eq!((out[1] >> 2) & 1, 0, "src={src:?} dst={dst:?} a={a}");
            }
        }
    }
    // An opaque draw (`a == 255`) preserves odd 6-bit green, whereas a
    // blended draw (`a == 246`, SPR2 alpha 30) drops green's low bit.
    let mut c = Canvas::new(2, 1, [0, 0, 0]);
    c.draw(
        &image(1, 1, [0, 4, 0, 255], None),
        [0, 0],
        false,
        |_, _, _| 5,
    );
    c.draw(
        &image(1, 1, [0, 4, 0, 246], None),
        [1, 0],
        false,
        |_, _, _| 5,
    );
    assert_eq!(unpack_rgb(c.color[0])[1] >> 2, 1);
    assert_eq!(unpack_rgb(c.color[1])[1] >> 2, 0);
}

#[test]
fn draw_layered_clipped_records_only_the_clipped_rect_and_skips_empty_spans() {
    let sprite = image(10, 4, [200, 100, 50, 255], Some(10));
    let mut c = Canvas::new(20, 10, [0, 0, 0]);
    c.set_id(Some(7));
    // Empty column intersection records no rectangle.
    c.draw_layered_clipped(&sprite, [2, 3], Light::FULL, Some([12, 18]), |_, _, _| {
        Some(5)
    });
    assert_eq!(c.drawn(7), None);
    // Partial intersection records only the clipped horizontal span.
    c.draw_layered_clipped(&sprite, [2, 3], Light::FULL, Some([5, 9]), |_, _, _| {
        Some(5)
    });
    assert_eq!(c.drawn(7), Some([5, 3, 9, 7]));
}

#[test]
fn undersized_canvas_storage_blits_in_bounds_pixels_without_panicking() {
    let mut c = Canvas::new(4, 1, [0, 0, 0]);
    c.color.truncate(1);
    c.depth.truncate(1);
    c.ids.truncate(1);
    c.set_id(Some(3));
    // 1x1 opaque sprite at (0, 0) fits inside the 1-pixel backing store.
    let one = image(1, 1, [200, 100, 50, 255], None);
    c.draw(&one, [0, 0], false, |_, _, _| 5);
    assert_eq!(unpack_rgb(c.color[0]), [200, 100, 50]);
    assert_eq!(c.depth[0], 5);
    assert_eq!(c.id_at(0, 0), Some(3));
    assert_eq!(c.id_at(1, 0), None);
    let full_ids = c.ids();
    assert_eq!(full_ids.id_at(0, 0), Some(3));
    assert_eq!(full_ids.id_at(1, 0), None);
    let mut rect_ids = Ids::default();
    rect_ids.take_rects(&c, &[[0, 0, 4, 1]]);
    assert_eq!(rect_ids.id_at(0, 0), Some(3));
    assert_eq!(rect_ids.id_at(1, 0), None);
    assert_eq!(rect_ids.stored_pixels(), 1);

    // Huge declared dimensions with 1 backed pixel must never allocate for unbacked space.
    let mut giant = Canvas::new(1, 1, [0, 0, 0]);
    giant.set_id(Some(9));
    giant.draw(&one, [0, 0], false, |_, _, _| 5);
    giant.width = 100_000;
    giant.height = 100_000;
    let giant_full = giant.ids();
    assert_eq!(giant_full.stored_pixels(), 1);
    assert_eq!(giant_full.id_at(0, 0), Some(9));
    assert_eq!(giant_full.id_at(1, 0), None);
    let mut giant_sparse = Ids::default();
    giant_sparse.take_rects(&giant, &[[0, 0, 100_000, 100_000]]);
    assert_eq!(giant_sparse.stored_pixels(), 1);
    assert_eq!(giant_sparse.id_at(0, 0), Some(9));
    assert_eq!(giant_sparse.id_at(1, 0), None);
    // 2x1 sprite whose second pixel is transparent must also avoid
    // touching index 1 (matching origin/main's per-pixel alpha skip).
    let two = Image {
        width: 2,
        height: 1,
        rgba: vec![10, 20, 30, 255, 99, 99, 99, 0],
        depth: None,
    };
    c.draw(&two, [0, 0], false, |_, _, _| 4);
    assert_eq!(unpack_rgb(c.color[0]), [10, 20, 30]);
    assert_eq!(c.depth[0], 4);

    // Wrapping `width = usize::MAX, height = 2` must skip transparent and
    // `depth == None` pixels at `(0, 1)` without panicking in release mode.
    let mut wide = Canvas::new(1, 1, [0, 0, 0]);
    wide.width = usize::MAX;
    wide.height = 2;
    let transparent = image(1, 1, [1, 2, 3, 0], None);
    wide.draw(&transparent, [0, 1], false, |_, _, _| 5);
    wide.draw_lit(&one, [0, 1], false, Light::FULL, |_, _, _| None);

    // Short `color` buffer checks `self.color[target]` before writing depth
    // or pick ID, leaving both untouched when indexing panics.
    let mut short_color = Canvas::new(2, 1, [0, 0, 0]);
    short_color.color.truncate(1);
    short_color.set_id(Some(11));
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        short_color.draw(&one, [1, 0], false, |_, _, _| 5);
    }))
    .is_err();
    assert!(panicked);
    assert_eq!(short_color.depth[1], EMPTY_DEPTH);
    assert_eq!(short_color.id_at(1, 0), None);

    // `width = usize::MAX, height = 2` with 2 backing pixels must draw
    // split floors at (0, 0), grass spans clipped across x = 0, and
    // single-row grass blades at (1, 0) without panicking or overflowing.
    let mut huge = Canvas::new(2, 1, [0, 0, 0]);
    huge.width = usize::MAX;
    huge.height = 2;
    huge.draw_floor_shaded(&one, [0, 0], Some([0, 0, 1, 1]), |_, _| Light::FULL, |_| 10);
    assert_eq!(unpack_rgb(huge.color[0]), [200, 100, 50]);
    assert_eq!(huge.depth[0], 10);
    huge.plot_grass_span(
        -3,
        0,
        8,
        8,
        [
            pack_rgb([1, 1, 1]),
            pack_rgb([2, 2, 2]),
            pack_rgb([3, 3, 3]),
            pack_rgb([40, 50, 60]),
        ],
    );
    assert_eq!(unpack_rgb(huge.color[0]), [40, 50, 60]);
    assert_eq!(huge.depth[0], 8);
    huge.plot_grass_blade(1, 0, 0, 7, 7, pack_rgb([70, 80, 90]));
    assert_eq!(unpack_rgb(huge.color[1]), [70, 80, 90]);
    assert_eq!(huge.depth[1], 7);
    huge.plot_grass_blade(0, -3, -1, 1, 1, pack_rgb([9, 9, 9]));
    assert_eq!(unpack_rgb(huge.color[0]), [40, 50, 60]);
}

#[test]
fn draw_floor_shaded_records_full_rect_and_clips_combined_columns_and_sub_rect() {
    let sprite = image(8, 2, [200, 100, 50, 255], None);
    let mut c = Canvas::new(10, 4, [0, 0, 0]);
    c.set_id(Some(9));
    // Split-floor sub-rect with active pen records the full sprite rect,
    // matching origin/main's alpha-masked floor half.
    c.draw_floor_shaded(
        &sprite,
        [1, 1],
        Some([2, 0, 4, 2]),
        |_, _| Light::FULL,
        |_| 5,
    );
    assert_eq!(c.drawn(9), Some([1, 1, 9, 3]));
    assert_eq!(unpack_rgb(c.color[12]), [0, 0, 0]);
    assert_eq!(unpack_rgb(c.color[13]), [200, 100, 50]);
    assert_eq!(unpack_rgb(c.color[14]), [200, 100, 50]);
    assert_eq!(unpack_rgb(c.color[15]), [0, 0, 0]);

    // Combined `columns` [3, 5) and source `sub_rect` [1, 3) at x = 0 have
    // empty intersection and must draw no pixels.
    let mut c2 = Canvas::new(10, 4, [0, 0, 0]);
    c2.blit_row_depth(
        &sprite,
        [0, 0],
        |_, _| Light::FULL,
        Some([3, 5]),
        Some([1, 0, 3, 2]),
        None,
        |_| 5,
    );
    assert!(c2.color.iter().all(|&p| p == 0));
}

#[test]
fn draw_water_overlay_blends_five_bit_alpha_and_writes_depth_unconditionally() {
    let water = Image {
        width: 3,
        height: 1,
        // Pixel 0: a=7 (7>>3 == 0, transparent -> skip).
        // Pixel 1: a=128 (128>>3 == 16, 5-bit blended over bg).
        // Pixel 2: a=254 (254>>3 == 31, opaque copy).
        rgba: vec![
            255, 0, 220, 7, // skipped chroma key
            40, 80, 160, 128, // blended shoreline
            33, 57, 82, 254, // opaque water
        ],
        depth: None,
    };
    let bg = [80, 120, 40];
    let mut c = Canvas::new(3, 1, bg);
    // Existing depth is nearer (100) than water depth (500): 0x4c6650 still
    // writes depth 500 on every drawn pixel without a Z-test.
    c.depth.fill(100);
    c.draw_water_overlay(&water, [0, 0], 1, Light::FULL, |_| 500);
    assert_eq!(unpack_rgb(c.color[0]), bg);
    assert_eq!(c.depth[0], 100);
    assert_eq!(unpack_rgb(c.color[1]), blend565([40, 80, 160], bg, 128));
    assert_eq!(c.depth[1], 500);
    assert_eq!(unpack_rgb(c.color[2]), [33, 57, 82]);
    assert_eq!(c.depth[2], 500);

    // Both draw_water_overlay (0x4c1a4a) and draw_floor_shaded_clipped (0x4c81b1)
    // must leave color, depth, and ids untouched at rows >= clip_bottom.
    let tall_water = Image {
        width: 2,
        height: 4,
        rgba: [33, 57, 82, 254].repeat(8),
        depth: None,
    };
    let mut clipped = Canvas::new(2, 4, bg);
    clipped.set_id(Some(42));
    clipped.draw_water_overlay(&tall_water, [0, 0], 2, Light::FULL, |_| 500);
    for row in 0..2 {
        for col in 0..2 {
            let idx = row * 2 + col;
            assert_eq!(unpack_rgb(clipped.color[idx]), [33, 57, 82]);
            assert_eq!(clipped.depth[idx], 500);
            assert_eq!(clipped.ids[idx], 42);
        }
    }
    for row in 2..4 {
        for col in 0..2 {
            let idx = row * 2 + col;
            assert_eq!(unpack_rgb(clipped.color[idx]), bg);
            assert_eq!(clipped.depth[idx], EMPTY_DEPTH);
            assert_eq!(clipped.ids[idx], ID_NONE);
        }
    }

    let tall_pool = Image {
        width: 2,
        height: 4,
        rgba: [90, 174, 189, 255].repeat(8),
        depth: None,
    };
    let mut clipped_pool = Canvas::new(2, 4, bg);
    clipped_pool.set_id(Some(77));
    clipped_pool.draw_floor_shaded_clipped(
        &tall_pool,
        [0, 0],
        None,
        2,
        |_, _| Light::FULL,
        |_| 400,
    );
    for row in 0..2 {
        for col in 0..2 {
            let idx = row * 2 + col;
            assert_eq!(unpack_rgb(clipped_pool.color[idx]), [90, 174, 189]);
            assert_eq!(clipped_pool.depth[idx], 400);
            assert_eq!(clipped_pool.ids[idx], 77);
        }
    }
    for row in 2..4 {
        for col in 0..2 {
            let idx = row * 2 + col;
            assert_eq!(unpack_rgb(clipped_pool.color[idx]), bg);
            assert_eq!(clipped_pool.depth[idx], EMPTY_DEPTH);
            assert_eq!(clipped_pool.ids[idx], ID_NONE);
        }
    }
}

#[test]
fn compact_canvas_helpers_depth_clamping_and_sparse_ids_parity() {
    // Pack / unpack roundtrip across extremes and arbitrary RGB values.
    for rgb in [
        [0, 0, 0],
        [255, 255, 255],
        [0x12, 0x34, 0x56],
        [255, 0, 128],
    ] {
        assert_eq!(unpack_rgb(pack_rgb(rgb)), rgb);
    }
    // Depth clamping covers negative, in-range, and >65535 identically.
    assert_eq!(clamp_depth(i32::MIN), 0);
    assert_eq!(clamp_depth(-1), 0);
    assert_eq!(clamp_depth(0), 0);
    assert_eq!(clamp_depth(12345), 12345);
    assert_eq!(clamp_depth(65535), 65535);
    assert_eq!(clamp_depth(65536), 65535);
    assert_eq!(clamp_depth(i32::MAX), 65535);

    // Object ID 0 is valid (distinct from ID_NONE = u16::MAX).
    let mut c = Canvas::new(8, 6, [0, 0, 0]);
    c.set_id(Some(0));
    c.plot(1, 1, -50, [10, 20, 30]);
    assert_eq!(c.id_at(1, 1), Some(0));
    assert_eq!(c.depth[8 + 1], 0);
    // Depth > 65535 fails standard depth test against EMPTY_DEPTH (65535).
    c.set_id(Some(5));
    c.plot(2, 1, 65536, [40, 50, 60]);
    assert_eq!(c.id_at(2, 1), None);
    assert_eq!(c.depth[8 + 2], EMPTY_DEPTH);
    // Wall with slack=1 wins at 65536 against EMPTY_DEPTH and clamps to 65535.
    let one = image(1, 1, [40, 50, 60, 255], None);
    c.draw_wall(&one, [2, 1], Light::FULL, |_, _| 65536);
    assert_eq!(c.id_at(2, 1), Some(5));
    assert_eq!(c.depth[8 + 2], EMPTY_DEPTH);

    // Passing ID_NONE (u16::MAX) to set_id panics rather than silently aliasing None.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut bad = Canvas::new(1, 1, [0, 0, 0]);
        bad.set_id(Some(ID_NONE));
    }))
    .is_err();
    assert!(panicked);

    // Sparse Ids::take_rects matches full Ids::take on every pixel inside the
    // captured rects (including overlapping rects) and returns None outside.
    c.set_id(Some(10));
    for y in 1..4 {
        for x in 2..5 {
            c.plot(x, y, 100, [1, 2, 3]);
        }
    }
    c.set_id(Some(20));
    for y in 2..5 {
        for x in 3..6 {
            c.plot(x, y, 50, [4, 5, 6]);
        }
    }
    let mut full = Ids::default();
    full.take(&c);
    let mut sparse = Ids::default();
    sparse.take_rects(&c, &[[2, 1, 5, 4], [3, 2, 6, 5]]);
    assert_eq!(sparse.stored_pixels(), 9 + 9);
    assert_eq!(full.stored_pixels(), 8 * 6);
    for y in -1..7 {
        for x in -1..9 {
            let in_rect = (2..5).contains(&x) && (1..4).contains(&y)
                || (3..6).contains(&x) && (2..5).contains(&y);
            if in_rect {
                assert_eq!(sparse.id_at(x, y), full.id_at(x, y), "({x}, {y})");
            } else {
                assert_eq!(sparse.id_at(x, y), None, "outside ({x}, {y})");
            }
        }
    }
}

#[test]
fn restore_rects_from_matches_full_restore_across_full_and_color_only_dirty_sets() {
    let mut base = Canvas::new(40, 30, [10, 20, 30]);
    for y in 0..30 {
        for x in 0..40 {
            let idx = y * 40 + x;
            base.color[idx] = pack_rgb([(x * 5) as u8, (y * 7) as u8, ((x + y) * 3) as u8]);
            base.depth[idx] = (1000 + y * 40 + x) as u16;
            base.ids[idx] = if (x + y) % 3 == 0 {
                (x as u16) + 1
            } else {
                ID_NONE
            };
        }
    }
    base.set_id(Some(7));
    base.record_rect_for(7, 2, 3, 10, 8);

    let mut partial = base.clone();
    let mut full = base.clone();
    // Simulate moving character writing color+depth+ids in [4..12, 5..15)
    // and HUD writing color-only in [0..40, 24..30).
    let full_rects = [[-2, 5, 12, 15], [30, 2, 44, 9]];
    let color_rects = [[0, 24, 40, 30]];
    for &[x0, y0, x1, y1] in &full_rects {
        for y in y0.clamp(0, 30)..y1.clamp(0, 30) {
            for x in x0.clamp(0, 40)..x1.clamp(0, 40) {
                let idx = y as usize * 40 + x as usize;
                partial.color[idx] = 0x00ff_00ff;
                partial.depth[idx] = 1;
                partial.ids[idx] = 99;
            }
        }
    }
    for &[x0, y0, x1, y1] in &color_rects {
        for y in y0.clamp(0, 30)..y1.clamp(0, 30) {
            for x in x0.clamp(0, 40)..x1.clamp(0, 40) {
                let idx = y as usize * 40 + x as usize;
                partial.color[idx] = 0x0011_2233;
            }
        }
    }
    partial.set_id(Some(99));
    partial.record_rect_for(99, 4, 5, 8, 10);

    partial.restore_rects_from(&base, &full_rects, &color_rects, [0, 0, 0]);
    full.restore_pixels_from(&base, [0, 0, 0]);
    assert_eq!(partial, full);

    // Wide dirty set (>= half canvas) falls back to full copy and stays identical.
    partial.color.fill(0x00aa_bbcc);
    partial.depth.fill(42);
    partial.ids.fill(123);
    partial.restore_rects_from(&base, &[[0, 0, 40, 20]], &[], [0, 0, 0]);
    assert_eq!(partial, full);
}

#[test]
fn simd_opaque_blitters_match_scalar_reference_across_edges_and_slack() {
    let len = 21usize; // 2x8 SIMD chunks + 5-pixel scalar tail
    let src: Vec<[u8; 4]> = (0..len)
        .map(|i| [(i * 11) as u8, (i * 17) as u8, (i * 23) as u8, 255])
        .collect();
    let init_color: Vec<u32> = (0..len).map(|i| pack_rgb([1, 2, i as u8])).collect();
    let init_depth: Vec<u16> = (0..len)
        .map(|i| match i % 5 {
            0 => 0,
            1 => 100,
            2 => 500,
            3 => 65534,
            _ => EMPTY_DEPTH,
        })
        .collect();
    let init_ids: Vec<u16> = (0..len).map(|i| i as u16).collect();
    let pen = 77u16;

    // 1. Flat-depth SIMD blitter across negative, boundary, mid, and >65535 depths.
    for slack in [0i32, 1] {
        for d in [-10i32, 0, 1, 100, 101, 500, 65535, 65536, 65537] {
            let (mut dc_s, mut dd_s, mut di_s) =
                (init_color.clone(), init_depth.clone(), init_ids.clone());
            let (mut dc_v, mut dd_v, mut di_v) =
                (init_color.clone(), init_depth.clone(), init_ids.clone());
            for i in 0..len {
                if d <= i32::from(dd_s[i]).saturating_add(slack) {
                    dd_s[i] = clamp_depth(d);
                    di_s[i] = pen;
                    dc_s[i] = pack_rgb([src[i][0], src[i][1], src[i][2]]);
                }
            }
            blit_opaque_flat_depth_unlit(&src, &mut dc_v, &mut dd_v, &mut di_v, d, slack, pen);
            assert_eq!(dc_v, dc_s, "flat color d={d} slack={slack}");
            assert_eq!(dd_v, dd_s, "flat depth d={d} slack={slack}");
            assert_eq!(di_v, di_s, "flat ids d={d} slack={slack}");
        }
    }

    // 2. Per-pixel depth-byte SIMD blitter (including an all-255 8-byte chunk).
    let sprite_bytes: [i32; 255] = std::array::from_fn(|i| (i as i32) * 3 - 200);
    let db: Vec<u8> = (0..len)
        .map(|i| {
            if (8..16).contains(&i) || i % 4 == 0 {
                255
            } else {
                ((i * 29) % 255) as u8
            }
        })
        .collect();
    for slack in [0i32, 1] {
        for anchor_depth in [-50i32, 200, 65500] {
            let (mut dc_s, mut dd_s, mut di_s) =
                (init_color.clone(), init_depth.clone(), init_ids.clone());
            let (mut dc_v, mut dd_v, mut di_v) =
                (init_color.clone(), init_depth.clone(), init_ids.clone());
            for i in 0..len {
                let b = db[i];
                if b == 255 {
                    continue;
                }
                let d = anchor_depth.saturating_add(sprite_bytes[usize::from(b)]);
                if d <= i32::from(dd_s[i]).saturating_add(slack) {
                    dd_s[i] = clamp_depth(d);
                    di_s[i] = pen;
                    dc_s[i] = pack_rgb([src[i][0], src[i][1], src[i][2]]);
                }
            }
            blit_opaque_sprite_depth_unlit(
                &src,
                &db,
                &mut dc_v,
                &mut dd_v,
                &mut di_v,
                anchor_depth,
                slack,
                pen,
                &sprite_bytes,
            );
            assert_eq!(
                dc_v, dc_s,
                "sprite color anchor={anchor_depth} slack={slack}"
            );
            assert_eq!(
                dd_v, dd_s,
                "sprite depth anchor={anchor_depth} slack={slack}"
            );
            assert_eq!(di_v, di_s, "sprite ids anchor={anchor_depth} slack={slack}");
        }
    }
}

#[test]
fn grass_span_and_blade_write_unconditionally_in_canvas_and_band() {
    // Native `0x49da21` (`0x49daa4..0x49dabe`) and `0x49d902`
    // (`0x49d99b..0x49d9b3`, `0x49da00..0x49da13`) write grass columns and
    // blades without a Z-test, overwriting closer depth when drawn later
    // in back-to-front tile order, while skipping depths past `u16::MAX`.
    let mut canvas = Canvas::new(16, 16, [0, 0, 0]);
    let closer_depth = 100u16;
    let grass_depth = 5000i32;
    let grass_clamped = clamp_depth(grass_depth);
    let floor_rgb = pack_rgb([180, 180, 180]);
    let grass_rgb = pack_rgb([40, 120, 40]);
    let blade_rgb = pack_rgb([20, 90, 20]);

    canvas.depth.fill(closer_depth);
    canvas.color.fill(floor_rgb);
    canvas.ids.fill(42);

    canvas.plot_grass_span(4, 5, grass_depth, grass_clamped, [grass_rgb; 4]);
    for x in 4..8 {
        let idx = 5 * 16 + x;
        assert_eq!(canvas.color[idx], grass_rgb);
        assert_eq!(canvas.depth[idx], grass_clamped);
        assert_eq!(canvas.ids[idx], ID_NONE);
    }

    canvas.plot_grass_blade(2, 3, 6, grass_depth, grass_clamped, blade_rgb);
    for y in 3..=6 {
        let idx = y * 16 + 2;
        assert_eq!(canvas.color[idx], blade_rgb);
        assert_eq!(canvas.depth[idx], grass_clamped);
        assert_eq!(canvas.ids[idx], ID_NONE);
    }

    // Depth past `u16::MAX` is still rejected (matches `CanvasBand` guard).
    let rejected_rgb = pack_rgb([255, 0, 0]);
    canvas.plot_grass_span(4, 5, i32::from(u16::MAX) + 1, u16::MAX, [rejected_rgb; 4]);
    canvas.plot_grass_blade(2, 3, 6, i32::from(u16::MAX) + 1, u16::MAX, rejected_rgb);
    assert_eq!(canvas.color[5 * 16 + 4], grass_rgb);
    assert_eq!(canvas.color[4 * 16 + 2], blade_rgb);

    // Band path must match `Canvas` identically.
    let mut band_canvas = Canvas::new(16, 16, [0, 0, 0]);
    band_canvas.depth.fill(closer_depth);
    band_canvas.color.fill(floor_rgb);
    band_canvas.ids.fill(42);
    {
        let mut band = CanvasBand {
            width: 16,
            height: 16,
            y0: 0,
            y1: 16,
            x_lo: 0,
            x_hi: 16,
            color: &mut band_canvas.color,
            depth: &mut band_canvas.depth,
            ids: &mut band_canvas.ids,
            censor_depth: None,
        };
        band.plot_grass_span(4, 5, grass_depth, grass_clamped, [grass_rgb; 4]);
        band.plot_grass_blade(2, 3, 6, grass_depth, grass_clamped, blade_rgb);
        band.plot_grass_span(4, 5, i32::from(u16::MAX) + 1, u16::MAX, [rejected_rgb; 4]);
        band.plot_grass_blade(2, 3, 6, i32::from(u16::MAX) + 1, u16::MAX, rejected_rgb);
    }
    assert_eq!(band_canvas.color, canvas.color);
    assert_eq!(band_canvas.depth, canvas.depth);
    assert_eq!(band_canvas.ids, canvas.ids);
}

/// A canvas whose every pixel's color, depth and ID differ.
fn numbered(width: usize, height: usize) -> Canvas {
    let mut canvas = Canvas::new(width, height, [0, 0, 0]);
    for i in 0..width * height {
        canvas.color[i] = i as u32;
        canvas.depth[i] = i as u16;
        canvas.ids[i] = (i as u16).wrapping_add(1);
    }
    canvas
}

#[test]
fn scrolling_moves_every_covered_pixel_and_leaves_the_rest() {
    let (width, height) = (13, 9);
    let before = numbered(width, height);
    for shift in [
        [3, 0],
        [-4, 0],
        [0, 2],
        [0, -5],
        [2, 3],
        [-1, 4],
        [5, -2],
        [-6, -7],
    ] {
        let mut moved = before.clone();
        moved.scroll_pixels(shift);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let at = (y as usize) * width + x as usize;
                let [sx, sy] = [x - shift[0], y - shift[1]];
                let from = if (0..width as i32).contains(&sx) && (0..height as i32).contains(&sy) {
                    (sy as usize) * width + sx as usize
                } else {
                    // Not covered: whatever was there.
                    at
                };
                assert_eq!(
                    (moved.color[at], moved.depth[at], moved.ids[at]),
                    (before.color[from], before.depth[from], before.ids[from]),
                    "{shift:?} at ({x}, {y})"
                );
            }
        }
    }
    // A move of the whole canvas or more, or none, moves nothing.
    for shift in [[0, 0], [13, 0], [0, -9], [-20, 30]] {
        let mut moved = before.clone();
        moved.scroll_pixels(shift);
        assert!(moved == before, "{shift:?}");
    }
}

#[test]
fn clearing_a_rect_clears_only_its_pixels() {
    let before = numbered(10, 8);
    let mut cleared = before.clone();
    cleared.clear_rect([-2, 3, 4, 20], [1, 2, 3]);
    for y in 0..8 {
        for x in 0..10 {
            let i = y * 10 + x;
            if x < 4 && y >= 3 {
                assert_eq!(cleared.color[i], pack_rgb([1, 2, 3]));
                assert_eq!(cleared.depth[i], EMPTY_DEPTH);
                assert_eq!(cleared.ids[i], ID_NONE);
            } else {
                assert_eq!(
                    (cleared.color[i], cleared.depth[i], cleared.ids[i]),
                    (before.color[i], before.depth[i], before.ids[i])
                );
            }
        }
    }
}

#[test]
fn bands_of_a_rect_draw_its_pixels_as_whole_canvas_bands_do() {
    let (width, height) = (24, 20);
    let draw = |bands: Vec<CanvasBand<'_>>| {
        for mut band in bands {
            for n in 0..30i32 {
                let (x, y) = ((n * 7) % 27 - 2, (n * 5) % 23 - 1);
                band.plot_color(x, y, [n as u8, 1, 2]);
                band.plot_wall_pixel(y, x, 40_000 - n * 10, [3, n as u8, 4]);
                band.plot_grass_span(x - 1, y, 30_000 + n, (30_000 + n) as u16, [n as u32; 4]);
                band.plot_grass_blade(x + 2, y - 3, y + 2, 20_000, 20_000, 7 + n as u32);
            }
        }
    };
    let mut whole = Canvas::new(width, height, [9, 9, 9]);
    draw(whole.split_bands(3));
    let untouched = Canvas::new(width, height, [9, 9, 9]);
    let rects = [
        [0, 0, 24, 20],
        [5, 3, 17, 11],
        [-4, 15, 3, 40],
        [20, -5, 30, 2],
        [8, 8, 8, 12],
    ];
    for (rect, bands) in rects.into_iter().flat_map(|rect| [(rect, 1), (rect, 4)]) {
        let mut part = untouched.clone();
        draw(part.split_bands_in(rect, bands));
        for y in 0..height {
            for x in 0..width {
                let i = y * width + x;
                let inside = (rect[0]..rect[2]).contains(&(x as i32))
                    && (rect[1]..rect[3]).contains(&(y as i32));
                let want = if inside { &whole } else { &untouched };
                assert_eq!(
                    (part.color[i], part.depth[i], part.ids[i]),
                    (want.color[i], want.depth[i], want.ids[i]),
                    "{rect:?} at ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn restoring_a_snapshot_stops_censor_depth_tracking_as_clearing_does() {
    let snapshot = numbered(10, 8);
    let base = vec![7u16; 80];
    let mut cleared = numbered(10, 8);
    cleared.begin_censor_depth_tracking(&base);
    cleared.clear([0, 0, 0]);
    assert!(cleared.take_censor_depth().is_none());

    let mut whole = Canvas::new(10, 8, [0, 0, 0]);
    whole.begin_censor_depth_tracking(&base);
    whole.restore_pixels_from(&snapshot, [0, 0, 0]);
    assert!(whole.take_censor_depth().is_none());

    // A small dirty set restores rect by rect; a wide one falls back to
    // the whole copy. Neither keeps tracking.
    for full in [[[1, 1, 3, 2]], [[0, 0, 10, 8]]] {
        let mut part = Canvas::new(10, 8, [0, 0, 0]);
        part.begin_censor_depth_tracking(&base);
        part.restore_rects_from(&snapshot, &full, &[], [0, 0, 0]);
        assert!(part.take_censor_depth().is_none(), "{full:?}");
    }
}
