//! The thumbnail tests and their shared fixtures.

use super::catalog::{interactions, thumbnail};
use super::cells::{CELL, SURFACE, draw_on_surface};
use super::preview::{preview_facing, preview_group, preview_sprite, render_object_zoom};
use super::*;

mod floor_shadows;
mod items;
mod preview;

fn image(width: u32, height: u32, at: impl Fn(u32, u32) -> [u8; 4]) -> Image {
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            rgba.extend(at(x, y));
        }
    }
    Image {
        width,
        height,
        rgba,
    }
}

fn art() -> Art {
    let mut art = Art::default();
    // Four cells: the first blue, the others grey.
    art.insert(
        TEMPLATE,
        image(180, 45, |x, _| {
            if x < 45 {
                [0, 0, 90, 255]
            } else {
                [50, 50, 50, 255]
            }
        }),
    );
    art
}

/// An IFF file of `chunks`, as the game's files are laid out.
fn iff(chunks: &[(&[u8; 4], u16, Vec<u8>)]) -> Iff {
    Iff::parse(iff_bytes(chunks)).unwrap()
}

fn iff_bytes(chunks: &[(&[u8; 4], u16, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = vec![0; 64];
    bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
    for (tag, id, data) in chunks {
        bytes.extend(*tag);
        bytes.extend((76 + data.len() as u32).to_be_bytes());
        bytes.extend(id.to_be_bytes());
        bytes.extend(0u16.to_be_bytes());
        bytes.extend([0; 64]);
        bytes.extend(data);
    }
    bytes
}

/// A definition naming interaction table `table`.
fn definition(table: i16) -> Vec<u8> {
    let mut bytes = vec![0; 0x60];
    bytes[TABLE..TABLE + 2].copy_from_slice(&table.to_le_bytes());
    bytes
}

/// An interaction table's first words: its count, then its version.
fn table_chunk(count: u16) -> Vec<u8> {
    [count.to_le_bytes(), 8u16.to_le_bytes()].concat()
}

/// A palette chunk of `colors`.
fn palt(colors: &[[u8; 3]]) -> Vec<u8> {
    let mut data = vec![0u8; 4];
    data.extend((colors.len() as u32).to_le_bytes());
    data.extend([0u8; 8]);
    for rgb in colors {
        data.extend(rgb);
    }
    data
}

/// An SPR2 (version 1000, palette 1) of one 1 by 1 frame in palette
/// index `color`.
fn spr2(color: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend(1u16.to_le_bytes());
    frame.extend(1u16.to_le_bytes());
    frame.extend(7u32.to_le_bytes());
    frame.extend([0u8; 8]);
    frame.extend(6u16.to_le_bytes());
    frame.extend(0x2001u16.to_le_bytes());
    frame.extend([0u8, color]);
    frame.extend(0xA000u16.to_le_bytes());
    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

/// A big-endian SPR# (version 502, palette 1) of one 2 by 2 frame in
/// palette index `color`, its left edge at 0.
fn spr_legacy(color: u8) -> Vec<u8> {
    spr_legacy_at(color, 0)
}

/// [`spr_legacy`] with the frame's left edge at `left`.
fn spr_legacy_at(color: u8, left: i16) -> Vec<u8> {
    spr_legacy_sized(color, left, 2)
}

/// [`spr_legacy_at`] with a `side` by `side` frame.
fn spr_legacy_sized(color: u8, left: i16, side: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    for v in [0i16, left, side.into(), left + i16::from(side), 0] {
        frame.extend(v.to_be_bytes());
    }
    for _ in 0..side {
        frame.extend([4, 6, 2, side, color, 0]);
    }
    frame.extend([5, 0]);
    let mut out = Vec::new();
    for v in [502u32, 1, 1, 16] {
        out.extend(v.to_be_bytes());
    }
    out.extend(frame);
    out
}

/// A DGRP (version 20003) of `views`, each `(direction bits, zoom,
/// sprite IDs)`, every sprite at frame 0 and `(0, 0)`.
fn dgrp(views: &[(u32, u32, &[u32])]) -> Vec<u8> {
    let mut dgrp = Vec::new();
    dgrp.extend(20003u16.to_le_bytes());
    dgrp.extend((views.len() as u32).to_le_bytes());
    for &(direction, zoom, ids) in views {
        dgrp.extend(direction.to_le_bytes());
        dgrp.extend(zoom.to_le_bytes());
        dgrp.extend((ids.len() as u32).to_le_bytes());
        for &id in ids {
            dgrp.extend(id.to_le_bytes());
            for _ in 0..3 {
                dgrp.extend(0u32.to_le_bytes());
            }
            dgrp.extend(0.0f32.to_le_bytes());
            dgrp.extend(0u32.to_le_bytes());
        }
    }
    dgrp
}

/// A one-tile definition drawing groups `base` to `base + count - 1`,
/// preview graphic `graphic`, default direction `direction`.
fn drawn(base: i16, count: i16, graphic: i16, direction: i16) -> Vec<u8> {
    let mut bytes = vec![0; 0x9a];
    for (at, value) in [
        (BASE_GRAPHIC, base),
        (GRAPHICS, count),
        (PREVIEW_GRAPHIC, graphic),
        (DEFAULT_DIRECTION, direction),
    ] {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// An SPR2 (version 1000, palette 1) of one 1 by 1 frame of depth
/// byte `z`, palette index `color` and 5-bit alpha `alpha`.
fn spr2_pixel(z: u8, color: u8, alpha: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend(1u16.to_le_bytes());
    frame.extend(1u16.to_le_bytes());
    frame.extend(7u32.to_le_bytes());
    frame.extend([0u8; 8]);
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

/// A rendered preview's image, drawn with no shadow and no mode.
fn zoomed(iff: &Iff, definition: &[u8], zoom: u32, graphic: i32) -> Option<Image> {
    render_object_zoom(iff, definition, zoom, graphic, None, false, [0; 4])
}

/// A version 20002 DGRP of one zoom-1 view with direction byte
/// `direction` and `sprites`, each `(type, id, y, z)` at frame 0.
fn legacy_dgrp(direction: u8, sprites: &[(i16, u16, i16, f32)]) -> Vec<u8> {
    let mut dgrp = Vec::new();
    dgrp.extend(20002u16.to_le_bytes());
    dgrp.extend(1u16.to_le_bytes());
    dgrp.extend((sprites.len() as u16).to_le_bytes());
    dgrp.extend([direction, 1]);
    for &(kind, id, y, z) in sprites {
        for word in [kind, id as i16, 0, 0, 0, y] {
            dgrp.extend(word.to_le_bytes());
        }
        dgrp.extend(z.to_le_bytes());
    }
    dgrp
}

/// A big-endian SPR# of `version` (palette 1 from 502 on) holding
/// `frames`.
fn legacy_set(version: u32, frames: &[Vec<u8>]) -> Vec<u8> {
    let mut words = vec![version, frames.len() as u32];
    if version >= 502 {
        words.push(1);
    }
    let mut at = 4 * (words.len() + frames.len());
    for frame in frames {
        words.push(at as u32);
        at += frame.len();
    }
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    for frame in frames {
        out.extend(frame);
    }
    out
}

/// A big-endian SPR# frame `rows.len()` square at left 0, each row
/// filled with its byte.
fn legacy_frame(rows: &[u8]) -> Vec<u8> {
    let side = rows.len() as i16;
    let mut frame = Vec::new();
    for v in [0i16, 0, side, side, 0] {
        frame.extend(v.to_be_bytes());
    }
    for &byte in rows {
        frame.extend([4, 6, 2, side as u8, byte, 0]);
    }
    frame.extend([5, 0]);
    frame
}

/// A floors file SPR2 (version 1000) of one colour-only frame of
/// `rows`, its transparent index `transparent`.
fn floor_sprite(rows: &[Vec<u8>], transparent: u8) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend((rows[0].len() as u16).to_le_bytes());
    frame.extend((rows.len() as u16).to_le_bytes());
    frame.extend(1u32.to_le_bytes());
    frame.extend(1u16.to_le_bytes());
    frame.extend(u16::from(transparent).to_le_bytes());
    frame.extend([0u8; 4]);
    for row in rows {
        let mut run = Vec::new();
        run.extend((0xC000u16 | row.len() as u16).to_le_bytes());
        run.extend(row);
        if row.len() % 2 == 1 {
            run.push(0);
        }
        frame.extend((run.len() as u16 + 2).to_le_bytes());
        frame.extend(run);
    }
    frame.extend(0xA000u16.to_le_bytes());
    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

/// A colour as a rendered thumbnail shows it: its 5-6-5 word, as the
/// original's surface holds it, widened again.
fn as_shown([r, g, b]: [u8; 3]) -> [u8; 3] {
    let word = (u16::from(r & 0xf8) << 8) | (u16::from(g & 0xfc) << 3) | u16::from(b >> 3);
    crate::hud::rgb565(word)
}

/// An `SPR2` (version 1000, palette 1) of one frame whose rows are
/// `rows`' palette indexes, every pixel opaque.
fn spr2_rows(rows: &[Vec<u8>]) -> Vec<u8> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u16;
    let mut frame = Vec::new();
    frame.extend(width.to_le_bytes());
    frame.extend((rows.len() as u16).to_le_bytes());
    frame.extend(7u32.to_le_bytes());
    frame.extend([0u8; 8]);
    for row in rows {
        frame.extend((4 + 2 * row.len() as u16).to_le_bytes());
        frame.extend((0x2000 | row.len() as u16).to_le_bytes());
        for &color in row {
            frame.extend([0u8, color]);
        }
    }
    frame.extend(0xA000u16.to_le_bytes());
    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

/// An `SPR2` of one transparent row `width` wide.
fn spr2_blank(width: u16) -> Vec<u8> {
    let mut frame = Vec::new();
    frame.extend(width.to_le_bytes());
    frame.extend(1u16.to_le_bytes());
    frame.extend(7u32.to_le_bytes());
    frame.extend([0u8; 8]);
    frame.extend(0x8001u16.to_le_bytes());
    frame.extend(0xA000u16.to_le_bytes());
    let mut spr2 = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        spr2.extend(v.to_le_bytes());
    }
    spr2.extend(frame);
    spr2
}

/// The `SPR2` a [`far_dgrp`] draws at zooms 3 and 2: a blank 200
/// wide, which never fits the surface, so a rendered thumbnail's auto
/// zoom comes down to the far view.
const WIDE: u16 = 11;

/// A group whose far view draws `ids` and whose near and medium views
/// draw [`WIDE`].
fn far_dgrp(ids: &[u32]) -> Vec<u8> {
    let wide = [u32::from(WIDE)];
    dgrp(&[(0xff, 3, &wide), (0xff, 2, &wide), (0xff, 1, ids)])
}

/// A floors file whose zoom-1 drawn mask for code 0 (`SPR2` 0x300) is
/// `rows`, and whose zoom-1 floor tile (`SPR2` 0) is a full 32 by 16.
fn floors(rows: &[Vec<u8>]) -> Iff {
    iff(&[
        (b"SPR2", 0, floor_sprite(&vec![vec![0; 32]; 16], 255)),
        (b"SPR2", 0x300, floor_sprite(rows, 254)),
    ])
}

/// The opaque cell colour the shadow tests draw on.
const NAVY: [u8; 4] = [0, 0, 90, 255];

/// `image`'s colour at `(x, y)`.
fn rgb_at(image: &Image, x: u32, y: u32) -> [u8; 3] {
    let p = image.pixel(x, y).unwrap();
    [p[0], p[1], p[2]]
}

/// The navy cell colour under `lights`, applied in order.
fn navy_under(lights: &[Light]) -> [u8; 3] {
    lights
        .iter()
        .fold([NAVY[0], NAVY[1], NAVY[2]], |rgb, light| light.apply(rgb))
}

const RED: [u8; 3] = [200, 0, 0];
const GREEN: [u8; 3] = [0, 200, 0];
const BLUE: [u8; 3] = [0, 0, 200];

/// The colour of a preview's top-left pixel.
fn first_pixel(image: &Image) -> [u8; 3] {
    let [r, g, b, _] = image.pixel(0, 0).unwrap();
    [r, g, b]
}

/// A one-frame `SPR#` of `version` with palette word `palette` (from
/// 502), its words little-endian when `little`, and a 1 by 1 frame
/// of palette index `colour`.
fn spr_hash(version: u32, palette: u32, colour: u8, little: bool) -> Vec<u8> {
    let word32 = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let word16 = |v: i16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut words = vec![version, 1];
    if version >= 502 {
        words.push(palette);
    }
    words.push(4 * (words.len() as u32 + 1));
    let mut out: Vec<u8> = words.into_iter().flat_map(word32).collect();
    for v in [0i16, 0, 1, 1] {
        out.extend(word16(v));
    }
    out.extend([0, 0, 4, 6, 2, 1, colour, 0, 5, 0]);
    out
}

/// `chunks` in a file, each with its resource flags.
fn flagged_iff(chunks: &[(&[u8; 4], u16, u16, Vec<u8>)]) -> Iff {
    let mut bytes = vec![0; 64];
    bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
    for (tag, id, flags, data) in chunks {
        bytes.extend(*tag);
        bytes.extend((76 + data.len() as u32).to_be_bytes());
        bytes.extend(id.to_be_bytes());
        bytes.extend(flags.to_be_bytes());
        bytes.extend([0; 64]);
        bytes.extend(data);
    }
    Iff::parse(bytes).unwrap()
}
