//! Tests for loading and caching the art.

use super::decode::SHADOW;
use super::headlines::{
    BASE_GRAPHIC, CATALOG_STRINGS, DEFAULT_DIRECTION, GRAPHICS_COUNT, headline_picture_from_iff,
    render_dgrp_headline_fallback,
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
    // Facing 2 asks for bit 4: the 0x05 view holds it, ahead of the
    // fallback to the zoom's first view (0x01).
    let second = crate::canvas::quantize565(colors[2]);
    assert_eq!(
        drawn(&[(0x01, 3, &[10]), (0x05, 3, &[11])], 2),
        Some(second)
    );
    // A view with no direction bits is still drawn when it is the fallback.
    assert_eq!(drawn(&[(0, 3, &[11])], 2), Some(second));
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
    assert!(render_dgrp_headline_fallback(&iff, 100, 2, Zoom::Near, 4).is_some());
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

    // Object fallback 1: missing 4000/6000 falls back to catalog BMP_ 2000 with (0,0) color key.
    let mut obj_cat_bytes = iff_header();
    add_iff_chunk(
        &mut obj_cat_bytes,
        b"OBJD",
        128,
        &make_objd(&[(CATALOG_STRINGS, 2000)]),
    );
    let mut cat_bmp = synthetic_bmp_24bit(4, 4, [255, 0, 255]); // corner key = magenta
    // Set center pixel (bottom-up row 2, col 2) to a foreground color so it stays opaque.
    let row_bytes = (4 * 3 + 3) & !3;
    let center_off = 54 + 2 * row_bytes + 2 * 3;
    cat_bmp[center_off..center_off + 3].copy_from_slice(&[20, 200, 40]); // BGR
    add_iff_chunk(&mut obj_cat_bytes, b"BMP_", 2000, &cat_bmp);
    let obj_cat_iff = Iff::parse(obj_cat_bytes).expect("obj cat fallback");
    let o_cat = headline_picture_from_iff(&obj_cat_iff, 128, 4, Zoom::Medium).expect("cat fb");
    assert_eq!((o_cat.width, o_cat.height), (16, 16));
    assert_eq!(
        o_cat.rgba[3], 0,
        "corner color-key pixels must be transparent"
    );
    assert!(
        o_cat.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
        "foreground object pixels must remain opaque"
    );

    // Object fallback 2: when all BMP_ chunks are absent, renders the lead DGRP onto transparent
    // and selects the view matching `DEFAULT_DIRECTION` (`facing = 2 -> direction mask 4`,
    // not mask 2 or resource-first mask 1).
    let mut obj_dgrp_bytes = iff_header();
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"OBJD",
        128,
        &make_objd(&[
            (BASE_GRAPHIC, 100),
            (GRAPHICS_COUNT, 1),
            (DEFAULT_DIRECTION, 2),
        ]),
    );
    add_iff_chunk(
        &mut obj_dgrp_bytes,
        b"PALT",
        1,
        &synthetic_palt(&[[0, 0, 0], [20, 20, 240], raw_color]),
    );
    add_iff_chunk(&mut obj_dgrp_bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
    add_iff_chunk(&mut obj_dgrp_bytes, b"SPR2", 11, &synthetic_spr2_1x1(2));
    let mut dgrp = Vec::new();
    dgrp.extend(20003u16.to_le_bytes());
    dgrp.extend(2u32.to_le_bytes()); // 2 views: mask 1 first, mask 4 second
    for (dir_mask, spr_id) in [(1u32, 10u32), (4u32, 11u32)] {
        dgrp.extend(dir_mask.to_le_bytes()); // direction
        dgrp.extend(3u32.to_le_bytes()); // zoom
        dgrp.extend(1u32.to_le_bytes()); // sprite count
        dgrp.extend(spr_id.to_le_bytes());
        dgrp.extend(0u32.to_le_bytes());
        dgrp.extend(0i32.to_le_bytes());
        dgrp.extend(0i32.to_le_bytes());
        dgrp.extend(0.0f32.to_le_bytes());
        dgrp.extend(0u32.to_le_bytes());
    }
    add_iff_chunk(&mut obj_dgrp_bytes, b"DGRP", 100, &dgrp);
    let obj_dgrp_iff = Iff::parse(obj_dgrp_bytes).expect("obj dgrp fallback");
    let o_dgrp = headline_picture_from_iff(&obj_dgrp_iff, 128, 4, Zoom::Near).expect("dgrp fb");
    assert_eq!((o_dgrp.width, o_dgrp.height), (32, 32));
    assert_eq!(
        &o_dgrp.rgba[0..4],
        &[q_color[0], q_color[1], q_color[2], 255],
        "facing 2 must select DGRP direction mask 4 (SPR2 11), not mask 1"
    );
}
