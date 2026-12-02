//! Tests for loading and caching the art.

use super::decode::SHADOW;
use super::headlines::{
    BASE_GRAPHIC, CATALOG_STRINGS, DEFAULT_DIRECTION, GRAPHICS_COUNT, PREVIEW_GRAPHIC,
    headline_picture_from_iff, preview_facing, preview_group, render_dgrp_headline_fallback,
};
use super::*;

/// An IFF holding an OBJD per word list, each set at the given words.
fn definitions(objects: &[&[(usize, i16)]]) -> Iff {
    let mut bytes = vec![0; 64];
    bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
    for (id, words) in objects.iter().enumerate() {
        let mut data = vec![0u8; 2 * (SHADOW_STRENGTH + 1)];
        for &(n, w) in *words {
            data[n * 2..n * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        bytes.extend(b"OBJD");
        bytes.extend((76 + data.len() as u32).to_be_bytes());
        bytes.extend((id as u16 + 128).to_be_bytes());
        bytes.extend(0u16.to_be_bytes());
        bytes.extend([0; 64]);
        bytes.extend(data);
    }
    Iff::parse(bytes).expect("a well-formed file")
}

#[test]
fn a_group_neighbour_wraps_in_the_places_low_byte() {
    // Two tiles of one group: one at place 0x00ff, one at 0x0000. The
    // first's neighbour one step along y is (0, 256), which the
    // original packs as 0x0000, so it is shaded there (bit 2).
    let first: &[(usize, i16)] = &[(GROUP, 1), (GROUP_PLACE, 0x00ff), (SHADOW, 0)];
    let second: &[(usize, i16)] = &[(GROUP, 1), (GROUP_PLACE, 0), (SHADOW, 0)];
    let iff = definitions(&[first, second]);
    let word = |words: &'static [(usize, i16)]| {
        move |n: usize| words.iter().find(|&&(m, _)| m == n).map_or(0, |&(_, w)| w)
    };
    assert_eq!(shadow_code(&iff, &word(first)), Some(4));
    // The second's neighbour one step back along y is (0, -1), which
    // the original refuses rather than wrapping to 0x00ff.
    assert_eq!(shadow_code(&iff, &word(second)), Some(0));
}

#[test]
fn a_group_tile_is_lit_by_its_masters_word() {
    // The diving board's master has word 69 = 7; its tiles do not.
    let master: &[(usize, i16)] = &[(GROUP, 3), (GROUP_PLACE, -1), (LIT_AT_BRIGHTEST, 7)];
    let tile: &[(usize, i16)] = &[(GROUP, 3), (GROUP_PLACE, 0x0001)];
    let other: &[(usize, i16)] = &[(GROUP, 4), (GROUP_PLACE, -1), (LIT_AT_BRIGHTEST, 2)];
    let alone: &[(usize, i16)] = &[(LIT_AT_BRIGHTEST, 7)];
    let orphan: &[(usize, i16)] = &[(GROUP, 5), (GROUP_PLACE, 0), (LIT_AT_BRIGHTEST, 7)];
    let iff = definitions(&[other, tile, master, alone, orphan]);
    let word = |words: &'static [(usize, i16)]| {
        move |n: usize| words.iter().find(|&&(m, _)| m == n).map_or(0, |&(_, w)| w)
    };
    assert_eq!(master_word(&iff, &word(tile), LIT_AT_BRIGHTEST), 7);
    assert_eq!(master_word(&iff, &word(master), LIT_AT_BRIGHTEST), 7);
    assert_eq!(master_word(&iff, &word(alone), LIT_AT_BRIGHTEST), 7);
    // A tile whose group has no master reads 0.
    assert_eq!(master_word(&iff, &word(orphan), LIT_AT_BRIGHTEST), 0);
}

fn iff_header() -> Vec<u8> {
    let mut bytes = vec![0u8; 64];
    bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
    bytes
}

fn add_iff_chunk(bytes: &mut Vec<u8>, tag: &[u8; 4], id: u16, data: &[u8]) {
    bytes.extend(tag);
    bytes.extend(((76 + data.len()) as u32).to_be_bytes());
    bytes.extend(id.to_be_bytes());
    bytes.extend(0u16.to_be_bytes());
    bytes.extend([0; 64]);
    bytes.extend(data);
}

fn synthetic_palt(colors: &[[u8; 3]]) -> Vec<u8> {
    let mut data = vec![0u8; 4];
    data.extend((colors.len() as u32).to_le_bytes());
    data.extend([0u8; 8]);
    for rgb in colors {
        data.extend(rgb);
    }
    data
}

fn synthetic_spr2_1x1(color_index: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend(1u16.to_le_bytes());
    frame.extend(1u16.to_le_bytes());
    frame.extend(7u32.to_le_bytes());
    frame.extend([0u8; 8]);
    frame.extend(6u16.to_le_bytes());
    frame.extend(0x2001u16.to_le_bytes());
    frame.extend([0u8, color_index]);
    frame.extend(0xA000u16.to_le_bytes());

    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

/// Encodes a big-endian SPR# v502 chunk with one solid 2x2 frame per palette
/// index at horizontal offset `left` (`right = left + 2`).
pub(crate) fn synthetic_spr_legacy_with_left(
    palette_id: u32,
    left: i16,
    frame_colors: &[u8],
) -> Vec<u8> {
    synthetic_spr_versioned(502, palette_id, left, frame_colors)
}

/// Encodes a big-endian SPR# chunk of `version` (502 to 506) with one solid
/// 2x2 frame per byte at horizontal offset `left`.
fn synthetic_spr_versioned(
    version: u32,
    palette_id: u32,
    left: i16,
    frame_colors: &[u8],
) -> Vec<u8> {
    let mut frames = Vec::with_capacity(frame_colors.len());
    let right = left + 2;
    for &color in frame_colors {
        let mut f = Vec::new();
        // top=0, left, bottom=2, right, pad=0
        for v in [0i16, left, 2, right, 0] {
            f.extend(v.to_be_bytes());
        }
        for _ in 0..2 {
            // row op 4, length 6 bytes; fill op 2, count 2, color index, pad 0
            f.extend([4, 6, 2, 2, color, 0]);
        }
        f.extend([5, 0]);
        frames.push(f);
    }
    let header_len = 12 + frames.len() * 4;
    let mut out = Vec::new();
    out.extend(version.to_be_bytes());
    out.extend((frames.len() as u32).to_be_bytes());
    out.extend(palette_id.to_be_bytes());
    let mut offset = header_len as u32;
    for f in &frames {
        out.extend(offset.to_be_bytes());
        offset += f.len() as u32;
    }
    for f in frames {
        out.extend(f);
    }
    out
}

/// Encodes a big-endian SPR# v502 chunk with one solid 2x2 frame per palette index.
pub(crate) fn synthetic_spr_legacy(palette_id: u32, frame_colors: &[u8]) -> Vec<u8> {
    synthetic_spr_legacy_with_left(palette_id, 0, frame_colors)
}

/// Encodes an SPR2 v1000 chunk with a single 2x1 frame where pixel 0 has
/// `(z0, c0)` and pixel 1 has `(z1, c1)` (allowing per-pixel depth testing
/// on the same scanline).
pub(crate) fn synthetic_spr2_two_depth_row(z0: u8, c0: u8, z1: u8, c1: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend(2u16.to_le_bytes()); // width = 2
    frame.extend(1u16.to_le_bytes()); // height = 1
    frame.extend(7u32.to_le_bytes()); // flags: color + z + alpha
    frame.extend([0u8; 8]); // palette/transparent/y/x
    // Row command: opcode 0 (pixel row), byte count 8 (2 header + 2 op + 4 pixel bytes)
    frame.extend(8u16.to_le_bytes());
    // Pixel run command: opcode 1 (0x2000 | count=2), 2 bytes/pixel = (z, color)
    frame.extend(0x2002u16.to_le_bytes());
    frame.extend([z0, c0, z1, c1]);
    frame.extend(0xA000u16.to_le_bytes()); // end

    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

/// Encodes an SPR2 v1000 chunk with one 1x1 frame of depth `z`, palette
/// index `color` and 5-bit alpha `alpha`.
fn synthetic_spr2_translucent(z: u8, color: u8, alpha: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend(1u16.to_le_bytes());
    frame.extend(1u16.to_le_bytes());
    frame.extend(7u32.to_le_bytes());
    frame.extend([0u8; 8]);
    // Row: 2 marker + 2 run + 3 pixel bytes + 1 pad.
    frame.extend(8u16.to_le_bytes());
    frame.extend(0x4001u16.to_le_bytes());
    frame.extend([z, color, alpha, 0]);
    frame.extend(0xA000u16.to_le_bytes());
    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

#[test]
fn a_headline_miss_is_kept_until_a_picture_is_set() {
    let mut assets = Assets::synthetic_for_tests();
    assert!(assets.headline_picture(77, Zoom::Near).is_none());
    assert!(assets.headline_misses.contains(&(77, Zoom::Near)));
    let image = Image {
        width: 1,
        height: 1,
        rgba: vec![1, 2, 3, 255],
        depth: None,
    };
    assets.set_headline_picture(77, Zoom::Near, image);
    assert!(!assets.headline_misses.contains(&(77, Zoom::Near)));
    assert!(assets.headline_picture(77, Zoom::Near).is_some());
}

/// Encodes a minimal valid uncompressed 24-bit bottom-up BMP of `w x h`
/// filled with `rgb`.
fn synthetic_bmp_24bit(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let row_bytes = (w as usize * 3 + 3) & !3;
    let pixel_bytes = row_bytes * h as usize;
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size);
    out.extend(b"BM");
    out.extend((file_size as u32).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend((pixel_bytes as u32).to_le_bytes());
    out.extend([0u8; 16]);
    for _ in 0..h {
        for _ in 0..w {
            out.extend([rgb[2], rgb[1], rgb[0]]);
        }
        out.resize(out.len() + (row_bytes - w as usize * 3), 0);
    }
    out
}

pub(crate) fn synthetic_sprites_iff(palette: &[[u8; 3]], sprites: &[(u16, &[u8])]) -> Iff {
    let mut bytes = iff_header();
    add_iff_chunk(&mut bytes, b"PALT", 1, &synthetic_palt(palette));
    for &(id, colors) in sprites {
        add_iff_chunk(&mut bytes, b"SPR#", id, &synthetic_spr_legacy(1, colors));
    }
    Iff::parse(bytes).expect("synthetic Sprites.iff")
}

pub(crate) fn synthetic_sprites_iff_custom(
    palette: &[[u8; 3]],
    chunks: &[(&[u8; 4], u16, Vec<u8>)],
) -> Iff {
    let mut bytes = iff_header();
    add_iff_chunk(&mut bytes, b"PALT", 1, &synthetic_palt(palette));
    for (tag, id, data) in chunks {
        add_iff_chunk(&mut bytes, tag, *id, data);
    }
    Iff::parse(bytes).expect("synthetic custom Sprites.iff")
}

#[test]
fn dgrp_luminous_flag_sets_part_luminous_for_both_spr2_and_legacy_spr() {
    let mut bytes = iff_header();
    add_iff_chunk(
        &mut bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [200, 100, 50]]),
    );
    add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    add_iff_chunk(
        &mut bytes,
        b"SPR#",
        11,
        &synthetic_spr_legacy_with_left(1, 5, &[1]),
    );

    // DGRP v20003: 1 view (dir=1, zoom=3) with 6 sprites: SPR2 (flags 0,4,5) + SPR# (flags 0,4,5).
    let mut dgrp = Vec::new();
    dgrp.extend(20003u16.to_le_bytes());
    dgrp.extend(1u32.to_le_bytes());
    dgrp.extend(1u32.to_le_bytes()); // direction
    dgrp.extend(3u32.to_le_bytes()); // zoom
    dgrp.extend(6u32.to_le_bytes()); // sprite count
    for sprite_id in [10u32, 11] {
        for flags in [0u32, 4, 5] {
            dgrp.extend(sprite_id.to_le_bytes());
            dgrp.extend(0u32.to_le_bytes()); // frame
            dgrp.extend(2i32.to_le_bytes()); // x
            dgrp.extend(0i32.to_le_bytes()); // y
            dgrp.extend(0.0f32.to_le_bytes()); // z
            dgrp.extend(flags.to_le_bytes());
        }
    }
    add_iff_chunk(&mut bytes, b"DGRP", 100, &dgrp);

    let iff = Iff::parse(bytes).expect("synthetic object iff");
    let mut palettes = BTreeMap::new();
    let parts = load_group_cached(&iff, 100, 1, 3, &mut palettes);
    assert_eq!(parts.len(), 6);
    for base in [0usize, 3] {
        assert!(!parts[base].flip && !parts[base].luminous);
        assert!(!parts[base + 1].flip && parts[base + 1].luminous);
        assert!(parts[base + 2].flip && parts[base + 2].luminous);
    }
    assert!(parts[0].image.depth.is_some());
    assert!(!parts[0].legacy_no_depth);
    assert_eq!(parts[0].offset[0], 2);
    assert!(parts[3].image.depth.is_none());
    assert!(parts[3].legacy_no_depth);
    assert_eq!(
        parts[3].offset[0], 7,
        "legacy SPR# DGRP part must include frame left origin (s.x + 5)"
    );
}

/// A DGRP v20003 chunk: each view is (direction mask, zoom, sprite ids),
/// every sprite at frame 0 and x = its view's index.
fn synthetic_dgrp(views: &[(u32, u32, &[u32])]) -> Vec<u8> {
    let mut dgrp = Vec::new();
    dgrp.extend(20003u16.to_le_bytes());
    dgrp.extend((views.len() as u32).to_le_bytes());
    for (n, &(direction, zoom, ids)) in views.iter().enumerate() {
        dgrp.extend(direction.to_le_bytes());
        dgrp.extend(zoom.to_le_bytes());
        dgrp.extend((ids.len() as u32).to_le_bytes());
        for &id in ids {
            dgrp.extend(id.to_le_bytes());
            dgrp.extend(0u32.to_le_bytes()); // frame
            dgrp.extend((n as i32).to_le_bytes()); // x
            dgrp.extend(0i32.to_le_bytes()); // y
            dgrp.extend(0.0f32.to_le_bytes()); // z
            dgrp.extend(0u32.to_le_bytes()); // flags
        }
    }
    dgrp
}

#[test]
fn dgrp_view_matches_the_direction_bit_and_the_first_match_wins() {
    let mut bytes = iff_header();
    add_iff_chunk(
        &mut bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [9, 9, 9]]),
    );
    add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    // 0x407847: one view for directions 1, 4, 16 and 64 at zoom 2; then a
    // view for 1 and 4 ahead of one for 4 alone at zoom 3.
    add_iff_chunk(
        &mut bytes,
        b"DGRP",
        100,
        &synthetic_dgrp(&[(0x55, 2, &[10]), (0x05, 3, &[10]), (0x04, 3, &[10])]),
    );
    let iff = Iff::parse(bytes).expect("synthetic object iff");
    let mut palettes = BTreeMap::new();
    for direction in [1, 4, 16, 64] {
        let parts = load_group_cached(&iff, 100, direction, 2, &mut palettes);
        assert_eq!(parts.len(), 1, "direction {direction} at zoom 2");
        assert_eq!(parts[0].offset[0], 0);
    }
    assert!(load_group_cached(&iff, 100, 2, 2, &mut palettes).is_empty());
    let parts = load_group_cached(&iff, 100, 4, 3, &mut palettes);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].offset[0], 1, "the first view holding the bit");
    assert!(load_group_cached(&iff, 100, 16, 3, &mut palettes).is_empty());
}

#[test]
fn headline_fallback_draws_the_view_it_selects() {
    let colors = [[0, 0, 0], [10, 20, 30], [200, 100, 50]];
    let drawn = |views: &[(u32, u32, &[u32])], dir: i16| {
        let mut bytes = iff_header();
        add_iff_chunk(&mut bytes, b"PALT", 1, &synthetic_palt(&colors));
        add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
        add_iff_chunk(&mut bytes, b"SPR2", 11, &synthetic_spr2_1x1(2));
        add_iff_chunk(&mut bytes, b"DGRP", 100, &synthetic_dgrp(views));
        let iff = Iff::parse(bytes).expect("synthetic object iff");
        render_dgrp_headline_fallback(&iff, 100, dir, Zoom::Near, 4)
            .map(|image| [image.rgba[0], image.rgba[1], image.rgba[2]])
    };
    // 0x4385b7: default direction 6 faces (6 + 4) % 8 = 2, bit 4; the 0x05
    // view holds it.
    let second = crate::canvas::quantize565(colors[2]);
    assert_eq!(
        drawn(&[(0x01, 3, &[10]), (0x05, 3, &[11])], 6),
        Some(second)
    );
    // 0x407847 finds no view without the bit or at another zoom, and then
    // nothing is drawn.
    assert_eq!(drawn(&[(0, 3, &[11])], 6), None);
    assert_eq!(drawn(&[(0x05, 2, &[11])], 6), None);
    assert_eq!(drawn(&[(0x01, 3, &[10]), (0x05, 3, &[11])], 2), None);
}

#[test]
fn headline_fallback_keeps_the_nearer_part_and_raises_parts_by_z() {
    // 0x43878f draws the headline's one tile through the depth blitters:
    // every part shares the tile's anchor, so its depth bytes alone order
    // it (0x4ca5af), byte 255 is never drawn (0x4ca62e), and 0x438ae4
    // raises a part by z times `2 << zoom`.
    let colors = [[0, 0, 0], [200, 100, 50], [10, 20, 30]];
    let group = |sprites: &[(u32, f32)]| {
        let mut dgrp = Vec::new();
        dgrp.extend(20003u16.to_le_bytes());
        dgrp.extend(1u32.to_le_bytes());
        for w in [u32::MAX, 3, sprites.len() as u32] {
            dgrp.extend(w.to_le_bytes());
        }
        for &(id, z) in sprites {
            for w in [id, 0, 0, 0] {
                dgrp.extend(w.to_le_bytes());
            }
            dgrp.extend(z.to_le_bytes());
            dgrp.extend(0u32.to_le_bytes());
        }
        dgrp
    };
    let mut bytes = iff_header();
    add_iff_chunk(&mut bytes, b"PALT", 1, &synthetic_palt(&colors));
    add_iff_chunk(
        &mut bytes,
        b"SPR2",
        10,
        &synthetic_spr2_two_depth_row(0, 1, 254, 1),
    );
    add_iff_chunk(
        &mut bytes,
        b"SPR2",
        11,
        &synthetic_spr2_two_depth_row(100, 2, 100, 2),
    );
    add_iff_chunk(
        &mut bytes,
        b"SPR2",
        12,
        &synthetic_spr2_two_depth_row(255, 1, 255, 1),
    );
    add_iff_chunk(&mut bytes, b"SPR2", 13, &synthetic_spr2_1x1(1));
    add_iff_chunk(&mut bytes, b"SPR2", 14, &synthetic_spr2_1x1(2));
    add_iff_chunk(&mut bytes, b"DGRP", 100, &group(&[(10, 0.0), (11, 0.0)]));
    add_iff_chunk(&mut bytes, b"DGRP", 101, &group(&[(11, 0.0), (12, 0.0)]));
    add_iff_chunk(&mut bytes, b"DGRP", 102, &group(&[(13, 0.0), (14, 1.0)]));
    add_iff_chunk(&mut bytes, b"DGRP", 103, &group(&[(12, 0.0)]));
    add_iff_chunk(
        &mut bytes,
        b"SPR2",
        15,
        &synthetic_spr2_translucent(0, 2, 16),
    );
    add_iff_chunk(&mut bytes, b"DGRP", 104, &group(&[(13, 0.0), (15, 0.0)]));
    add_iff_chunk(&mut bytes, b"DGRP", 105, &group(&[(13, 0.0), (14, -1e30)]));
    add_iff_chunk(&mut bytes, b"DGRP", 106, &group(&[(14, -1e30)]));
    add_iff_chunk(&mut bytes, b"DGRP", 107, &group(&[(15, 0.0)]));
    let iff = Iff::parse(bytes).expect("synthetic object iff");
    let first = crate::canvas::quantize565(colors[1]);
    let second = crate::canvas::quantize565(colors[2]);
    let rgb = |image: &Image, x: usize, y: usize| {
        let at = (y * image.width + x) * 4;
        [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
    };
    // The 2 by 1 canvas is squared to 2 by 2 (the row at the top) and
    // drawn at 2: the second part shows only where the first's byte is
    // deeper than its own.
    let image = render_dgrp_headline_fallback(&iff, 100, 6, Zoom::Near, 2).unwrap();
    assert_eq!(rgb(&image, 0, 0), first);
    assert_eq!(rgb(&image, 1, 0), second);
    // An SPR2's byte 255 reads the table's entry past its end (0x4bbbc9),
    // 0: the anchor. It draws on nothing, but not over a nearer byte.
    let image = render_dgrp_headline_fallback(&iff, 101, 6, Zoom::Near, 2).unwrap();
    assert_eq!([rgb(&image, 0, 0), rgb(&image, 1, 0)], [second, second]);
    let image = render_dgrp_headline_fallback(&iff, 103, 6, Zoom::Near, 2).unwrap();
    assert_eq!([rgb(&image, 0, 0), rgb(&image, 1, 0)], [first, first]);
    // A translucent pixel over a drawn one blends through the 5-6-5 table.
    let image = render_dgrp_headline_fallback(&iff, 104, 6, Zoom::Near, 2).unwrap();
    let blended = crate::canvas::blend565(colors[2], first, (16 * 255 / 31) as u8);
    assert_eq!(rgb(&image, 0, 0), blended);
    // Over nothing it keeps its alpha.
    let image = render_dgrp_headline_fallback(&iff, 107, 6, Zoom::Near, 1).unwrap();
    let green = crate::canvas::quantize565(colors[2]);
    assert_eq!(rgb(&image, 0, 0), green);
    assert_eq!(image.rgba[3], (16 * 255 / 31) as u8);
    // A wild z neither panics nor draws, alone or with another part.
    assert!(render_dgrp_headline_fallback(&iff, 105, 6, Zoom::Near, 2).is_none());
    assert!(render_dgrp_headline_fallback(&iff, 106, 6, Zoom::Near, 2).is_none());
    // At the near zoom, z 1.0 lifts the second 1 by 1 part 16 rows: a 1 by
    // 17 canvas, the lifted part on top and the other at the bottom.
    let image = render_dgrp_headline_fallback(&iff, 102, 6, Zoom::Near, 17).unwrap();
    assert_eq!(rgb(&image, 8, 0), second);
    assert_eq!(rgb(&image, 8, 16), first);
    assert_eq!(image.rgba[(8 * 17 + 8) * 4 + 3], 0);
}

#[test]
fn headline_preview_facing_and_group_follow_the_preview_draw() {
    // idiv keeps the dividend's sign (0x4385b7..0x4385c9).
    assert_eq!(preview_facing(3), 7);
    assert_eq!(preview_facing(4), 0);
    assert_eq!(preview_facing(-5), -1);
    let words = |base: i16, count: i16| {
        move |n: usize| match n {
            BASE_GRAPHIC => base,
            GRAPHICS_COUNT => count,
            _ => 0,
        }
    };
    // A graphic at or past the count wraps to 0 (0x438954); a negative one
    // and a group range that wraps have none (0x45764f, 0x45768a).
    assert_eq!(preview_group(words(100, 2), 1), Some(101));
    assert_eq!(preview_group(words(100, 2), 2), Some(100));
    assert_eq!(preview_group(words(100, 2), -1), None);
    assert_eq!(preview_group(words(0x7ff0, 0x20), 0), None);
    assert_eq!(preview_group(words(100, 0), 0), None);
    // Facing -1 asks for bit 31, which a 16-bit group's sign-extended
    // direction byte 0x80 holds (0x40794e).
    let mut bytes = iff_header();
    add_iff_chunk(
        &mut bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [9, 9, 9]]),
    );
    add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    let legacy = |direction: u8| {
        let mut dgrp = Vec::new();
        dgrp.extend(20001u16.to_le_bytes());
        dgrp.extend(1u16.to_le_bytes());
        dgrp.extend(1u16.to_le_bytes());
        dgrp.extend([direction, 3]);
        for word in [(-3i16) as u16, 10, 0, 0, 0, 0] {
            dgrp.extend(word.to_le_bytes());
        }
        dgrp.extend(0.0f32.to_le_bytes());
        dgrp
    };
    add_iff_chunk(&mut bytes, b"DGRP", 100, &legacy(0x80));
    add_iff_chunk(&mut bytes, b"DGRP", 101, &legacy(0x7f));
    let iff = Iff::parse(bytes).expect("synthetic object iff");
    assert!(render_dgrp_headline_fallback(&iff, 100, -5, Zoom::Near, 4).is_some());
    assert!(render_dgrp_headline_fallback(&iff, 101, -5, Zoom::Near, 4).is_none());
}

#[test]
fn headline_fallback_draws_a_sprite_at_the_edge_of_the_coordinates() {
    let mut bytes = iff_header();
    add_iff_chunk(
        &mut bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [1, 2, 3]]),
    );
    add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    let mut dgrp = synthetic_dgrp(&[(0x05, 3, &[10]), (0x04, 3, &[10])]);
    // The first view's sprite sits at y = i32::MIN (version 2 + count 4,
    // view header 12, then id, frame and x).
    dgrp[30..34].copy_from_slice(&i32::MIN.to_le_bytes());
    add_iff_chunk(&mut bytes, b"DGRP", 100, &dgrp);
    let iff = Iff::parse(bytes).expect("synthetic object iff");
    assert!(render_dgrp_headline_fallback(&iff, 100, 6, Zoom::Near, 4).is_some());
}

#[test]
fn dgrp_sprite_prefers_spr_legacy_over_spr2_of_the_same_id() {
    let mut bytes = iff_header();
    add_iff_chunk(
        &mut bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [200, 100, 50]]),
    );
    // Id 10 has both kinds; id 11 has an unreadable SPR# and a good SPR2.
    add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    add_iff_chunk(&mut bytes, b"SPR#", 10, &synthetic_spr_legacy(1, &[1]));
    add_iff_chunk(&mut bytes, b"SPR2", 11, &synthetic_spr2_1x1(1));
    add_iff_chunk(&mut bytes, b"SPR#", 11, &[0u8; 3]);
    add_iff_chunk(
        &mut bytes,
        b"DGRP",
        100,
        &synthetic_dgrp(&[(1, 3, &[10, 11])]),
    );
    let iff = Iff::parse(bytes).expect("synthetic object iff");
    let mut palettes = BTreeMap::new();
    let parts = load_group_cached(&iff, 100, 1, 3, &mut palettes);
    // 0x4c8e0d: the SPR# (2x2, no depth) wins; the unreadable SPR# draws
    // nothing rather than falling back to the SPR2.
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].sprite, 10);
    assert!(parts[0].legacy_no_depth);
    assert_eq!((parts[0].image.width, parts[0].image.height), (2, 2));
}

#[test]
fn an_spr_frame_with_a_depth_companion_draws_with_depth() {
    let mut bytes = iff_header();
    add_iff_chunk(
        &mut bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [200, 100, 50]]),
    );
    // 503: the first half of the frames are colour, the second their
    // depth companions (0x4c1702); 502 has none.
    add_iff_chunk(
        &mut bytes,
        b"SPR#",
        12,
        &synthetic_spr_versioned(503, 1, 0, &[1, 150]),
    );
    add_iff_chunk(
        &mut bytes,
        b"SPR#",
        13,
        &synthetic_spr_versioned(502, 1, 0, &[1, 150]),
    );
    // A 16-bit DGRP (20000): type word, id, frame, flags, x, y per sprite.
    // Only type -3 is kept (0x4079d9).
    let mut dgrp = Vec::new();
    for w in [20000u16, 1, 4] {
        dgrp.extend(w.to_le_bytes());
    }
    dgrp.extend([1u8, 3]);
    for (kind, id) in [(-3i16, 12u16), (-5, 12), (-3, 13), (0, 13)] {
        for w in [kind, id as i16, 0, 0, 0, 0] {
            dgrp.extend(w.to_le_bytes());
        }
    }
    add_iff_chunk(&mut bytes, b"DGRP", 100, &dgrp);
    let iff = Iff::parse(bytes).expect("synthetic object iff");
    let mut palettes = BTreeMap::new();
    let parts = load_group_cached(&iff, 100, 1, 3, &mut palettes);
    assert_eq!(parts.len(), 2);
    // 0x4c73ce: the companion's bytes are the part's depth.
    assert_eq!(parts[0].sprite, 12);
    assert!(!parts[0].legacy_no_depth);
    assert_eq!(parts[0].image.depth.as_deref(), Some(&[150u8; 4][..]));
    assert_eq!(&parts[0].image.rgba[..4], &[200, 100, 50, 255]);
    // 502 stays colour only.
    assert_eq!(parts[1].sprite, 13);
    assert!(parts[1].legacy_no_depth);
    assert!(parts[1].image.depth.is_none());
}

#[test]
fn headline_sprite_preserves_legacy_left_origin_and_spr2_depth_and_handles_missing() {
    let mut assets = Assets::synthetic_for_tests();
    assert!(assets.headline_sprite(805, 0).is_none());

    let iff = synthetic_sprites_iff_custom(
        &[[0, 0, 0], [250, 10, 20], [10, 240, 30], [20, 30, 250]],
        &[
            (
                b"SPR#",
                805,
                synthetic_spr_legacy_with_left(1, 5, &[1, 2, 3]),
            ),
            (b"SPR2", 806, synthetic_spr2_two_depth_row(10, 1, 120, 2)),
        ],
    );
    assets.set_headline_sprites(iff);

    let near = assets.headline_sprite(805, 0).expect("zoom 3 sub-frame");
    assert_eq!((near.image.width, near.image.height), (2, 2));
    assert_eq!(near.left, 5);
    assert_eq!(&near.image.rgba[0..4], &[250, 10, 20, 255]);
    assert!(near.image.depth.is_none());

    let mid = assets.headline_sprite(805, 1).expect("zoom 2 sub-frame");
    assert_eq!(&mid.image.rgba[0..4], &[10, 240, 30, 255]);

    let spr2 = assets.headline_sprite(806, 0).expect("SPR2 headline");
    assert_eq!((spr2.image.width, spr2.image.height), (2, 1));
    assert_eq!(spr2.left, 0);
    assert_eq!(spr2.image.depth.as_deref(), Some(&[10u8, 120][..]));

    assert!(assets.headline_sprite(805, 3).is_none());
    assert!(assets.headline_sprite(999, 0).is_none());
}

#[test]
fn headline_picture_from_iff_quantizes_565_and_resolves_stored_and_fallback_pictures() {
    // Off-grid 24-bit color is quantized through native RGB565 (`0x4ded4a`).
    let raw_color = [123u8, 45, 211];
    let q_color = crate::canvas::quantize565(raw_color);
    assert_ne!(raw_color, q_color);

    // Person IFF: BMP_ 2005 (Medium) and BMP_ 2006 (Near), quantized to 5-6-5.
    let mut char_bytes = iff_header();
    add_iff_chunk(
        &mut char_bytes,
        b"BMP_",
        2005,
        &synthetic_bmp_24bit(4, 4, raw_color),
    );
    add_iff_chunk(
        &mut char_bytes,
        b"BMP_",
        2006,
        &synthetic_bmp_24bit(8, 8, [40, 50, 60]),
    );
    let char_iff = Iff::parse(char_bytes).expect("char iff");
    assert!(headline_picture_from_iff(&char_iff, 128, 2, Zoom::Far).is_none());
    let p_mid = headline_picture_from_iff(&char_iff, 128, 2, Zoom::Medium).expect("2005");
    assert_eq!((p_mid.width, p_mid.height), (4, 4));
    assert_eq!(
        &p_mid.rgba[0..4],
        &[q_color[0], q_color[1], q_color[2], 255]
    );
    let p_near = headline_picture_from_iff(&char_iff, 128, 2, Zoom::Near).expect("2006");
    assert_eq!((p_near.width, p_near.height), (8, 8));
    assert_eq!(
        &p_near.rgba[0..4],
        &[
            crate::canvas::quantize565([40, 50, 60])[0],
            crate::canvas::quantize565([40, 50, 60])[1],
            crate::canvas::quantize565([40, 50, 60])[2],
            255
        ]
    );

    // Person fallback when BMP_ 2005/2006 are absent: resizes BMP_ 2004 to 16x16 / 32x32.
    let mut char_fb_bytes = iff_header();
    add_iff_chunk(
        &mut char_fb_bytes,
        b"BMP_",
        2004,
        &synthetic_bmp_24bit(8, 8, raw_color),
    );
    let char_fb = Iff::parse(char_fb_bytes).expect("char fallback iff");
    let fb_mid = headline_picture_from_iff(&char_fb, 128, 2, Zoom::Medium).expect("fb 16x16");
    assert_eq!((fb_mid.width, fb_mid.height), (16, 16));
    assert_eq!(
        &fb_mid.rgba[0..4],
        &[q_color[0], q_color[1], q_color[2], 255]
    );
    let fb_near = headline_picture_from_iff(&char_fb, 128, 2, Zoom::Near).expect("fb 32x32");
    assert_eq!((fb_near.width, fb_near.height), (32, 32));

    // Multi-tile object IFF: tile OBJD 129 points to master OBJD 128 (cat=2000),
    // resolving BMP_ 4000 (Medium) and BMP_ 6000 (Near).
    let mut obj_bytes = iff_header();
    let make_objd = |words: &[(usize, i16)]| {
        let mut data = vec![0u8; 2 * (DEFAULT_DIRECTION + 1)];
        for &(n, w) in words {
            data[n * 2..n * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        data
    };
    add_iff_chunk(
        &mut obj_bytes,
        b"OBJD",
        128,
        &make_objd(&[(GROUP, 7), (GROUP_PLACE, -1), (CATALOG_STRINGS, 2000)]),
    );
    add_iff_chunk(
        &mut obj_bytes,
        b"OBJD",
        129,
        &make_objd(&[(GROUP, 7), (GROUP_PLACE, 1), (CATALOG_STRINGS, 0)]),
    );
    add_iff_chunk(
        &mut obj_bytes,
        b"BMP_",
        4000,
        &synthetic_bmp_24bit(4, 4, raw_color),
    );
    add_iff_chunk(
        &mut obj_bytes,
        b"BMP_",
        6000,
        &synthetic_bmp_24bit(8, 8, [210, 220, 230]),
    );
    let obj_iff = Iff::parse(obj_bytes).expect("obj iff");
    let o_mid = headline_picture_from_iff(&obj_iff, 129, 4, Zoom::Medium).expect("4000");
    assert_eq!((o_mid.width, o_mid.height), (4, 4));
    assert_eq!(
        &o_mid.rgba[0..4],
        &[q_color[0], q_color[1], q_color[2], 255]
    );
    let o_near = headline_picture_from_iff(&obj_iff, 129, 4, Zoom::Near).expect("6000");
    assert_eq!((o_near.width, o_near.height), (8, 8));

    // 0x4cc3b9 keeps the object's own pictures only when both are there
    // and never reads the catalog thumbnail: with BMP_ 4000 alone, and the
    // catalog's BMP_ 2000, both zooms are drawn from the lead's preview
    // graphic (OBJD word 75): group 101 of 100..=101. Default direction 6
    // faces (6 + 4) % 8 = 2, view bit 4 (0x4385b7, 0x407847).
    let mut obj_dgrp_bytes = iff_header();
    add_iff_chunk(&mut obj_dgrp_bytes, b"OBJD", 128, &{
        let mut data = make_objd(&[
            (BASE_GRAPHIC, 100),
            (GRAPHICS_COUNT, 2),
            (DEFAULT_DIRECTION, 6),
            (CATALOG_STRINGS, 2000),
        ]);
        data.resize(2 * (PREVIEW_GRAPHIC + 1), 0);
        data[PREVIEW_GRAPHIC * 2..PREVIEW_GRAPHIC * 2 + 2].copy_from_slice(&1i16.to_le_bytes());
        data
    });
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [20, 20, 240], raw_color]),
    );
    add_iff_chunk(&mut obj_dgrp_bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    add_iff_chunk(&mut obj_dgrp_bytes, b"SPR2", 11, &synthetic_spr2_1x1(2));
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"BMP_",
        2000,
        &synthetic_bmp_24bit(4, 4, [1, 2, 3]),
    );
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"BMP_",
        4000,
        &synthetic_bmp_24bit(4, 4, [1, 2, 3]),
    );
    // Group 100 (graphic 0) draws SPR2 10 in every direction; group 101
    // draws SPR2 10 for bit 1 and SPR2 11 for bit 4.
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"DGRP",
        100,
        &synthetic_dgrp(&[(0xff, 2, &[10]), (0xff, 3, &[10])]),
    );
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"DGRP",
        101,
        &synthetic_dgrp(&[(1, 3, &[10]), (4, 3, &[11]), (4, 2, &[11])]),
    );
    let obj_dgrp_iff = Iff::parse(obj_dgrp_bytes).expect("obj dgrp fallback");
    for (zoom, side) in [(Zoom::Medium, 16), (Zoom::Near, 32)] {
        let picture = headline_picture_from_iff(&obj_dgrp_iff, 128, 4, zoom).expect("dgrp fb");
        assert_eq!((picture.width, picture.height), (side, side));
        assert_eq!(
            &picture.rgba[0..4],
            &[q_color[0], q_color[1], q_color[2], 255],
            "preview graphic 1, facing 2: group 101's bit-4 view (SPR2 11)"
        );
    }

    // 0x4cc3da (0x457588): a lead without graphics has no picture, even
    // with both of its own.
    let mut no_graphics = iff_header();
    add_iff_chunk(
        &mut no_graphics,
        b"OBJD",
        128,
        &make_objd(&[(CATALOG_STRINGS, 2000)]),
    );
    for id in [4000, 6000] {
        add_iff_chunk(
            &mut no_graphics,
            b"BMP_",
            id,
            &synthetic_bmp_24bit(4, 4, raw_color),
        );
    }
    let no_graphics = Iff::parse(no_graphics).expect("no graphics");
    assert!(headline_picture_from_iff(&no_graphics, 128, 4, Zoom::Medium).is_none());
}
