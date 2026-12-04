//! The object preview (0x4384c8 → 0x43878f) and the shrink (0x4e5aee →
//! 0x4ba778) the speech balloon's object picture is made with (0x4e5cff).
//!
//! `sims-ui`'s thumbnail (`crates/sims-ui/src/thumbnail.rs`:
//! `render_object_zoom`, `rendered`) is a twin of the preview with the
//! floor shadow and the pointer's palette as well. Its shrink is this
//! one: 0x4e57a6 calls the same 0x4e5aee (at 0x4e5a9f, the cell 37), so
//! it shrinks through [`shrink_into_cell`].
//!
//! The speech picture's preview has no shadow and no pointer palette
//! (0x4e5e58 passes mode 0, shadow 0), and is drawn on an opaque surface,
//! so this port has neither, and every pixel it returns is opaque. Unlike
//! the thumbnail's twin, each opaque pixel is drawn as its 5-6-5 colour,
//! as the original's 16-bit surface holds it.

use super::headlines::{preview_facing, preview_group};
use super::*;
use crate::canvas::{FAINT, blend565, quantize565};
use crate::depth::{sprite_byte_depths, sprite_rise};

/// The side of the square surface 0x4e5cff draws an object on (`0xc8`).
pub(super) const SURFACE: i64 = 200;
/// The depth word of a pixel nothing is drawn on (0x4e5df8).
const EMPTY_DEPTH: u16 = 0xffff;
/// The widest or tallest picture drawn, against malformed sprites.
const MAX_PICTURE_SIDE: i64 = 2048;
/// The most sprite pixels one picture decodes, all its pieces together.
const MAX_DECODED_PIXELS: u64 = 4 * 1024 * 1024;
/// The most pieces, and the most sprites, one picture draws.
const MAX_LAYERS: usize = 4096;
/// The least margin each side a zoom's picture must leave in the
/// surface for 0x4384c8's auto zoom to keep it (0x4386e6..0x4386f4).
const AUTO_ZOOM_MARGIN: i64 = 3;

/// Word `n` of `definition`, if it has one.
fn word(definition: &[u8], n: usize) -> Option<i16> {
    Some(i16::from_le_bytes(
        definition.get(n * 2..n * 2 + 2)?.try_into().ok()?,
    ))
}

/// One sprite a preview draws, placed.
struct Draw {
    part: Part,
    left: i64,
    top: i64,
    anchor: i32,
}

/// The preview of the lead `definition` at `zoom` (`1..=3`) with preview
/// graphic `graphic`, drawn on `background` (0x4384c8 with a zoom,
/// 0x43878f, 0x438855), cropped to what it draws:
///
/// - a tile of a multi-tile object that is not its lead draws nothing;
/// - it faces [`preview_facing`] (0x4385b7), which can be negative;
/// - a multi-tile lead draws its pieces (0x438bbc enumerates them,
///   0x43183c reads each place as `tx = place >> 8`, `ty = place & 0xff`)
///   and not itself; `(tx, ty)` turns by the facing's low three bits (odd
///   ones put every piece at `(0, 0)`, 0x438c0b..0x438c49), and the piece
///   sits at `((rx - ry) · (8 << zoom), (rx + ry) · (4 << zoom))`, the
///   pieces drawn by `(y, x)` ascending (0x438cc3);
/// - each piece draws the first view of its group ([`preview_group`]) at
///   the zoom holding bit `1 << (facing & 31)` (0x407847, a 16-bit group's
///   direction byte sign-extended, 0x40794e), each sprite at
///   `(x + sprite.x, y + sprite.y - frame.height - rise)` (0x438ae4), the
///   rise being z times `2 << zoom` ([`sprite_rise`]);
/// - the surface starts as `background` with every depth word `0xffff`
///   (0x4e5dd4, 0x4e5df8). A pixel whose 5-bit alpha is 7 or less draws
///   nothing (0x4bbbe4). A pixel is drawn unless its depth, the piece's
///   anchor plus its byte's ([`sprite_byte_depths`]; an `SPR2`'s byte 255
///   reads the entry past the table, 0, 0x4bbbc9), is above the word there
///   in a signed compare (0x4bbbd9, 0x4ca70a), and writes the low 16 bits
///   (0x4bbbf6, 0x4ca726), so a piece far enough back draws nothing. A
///   colour-only `SPR#` (0x4c27c6) neither tests nor writes depth. A
///   translucent pixel blends with what is under it through the 5-6-5
///   table (0x4bbc04).
///
/// [`Zoomed::Empty`] when nothing is drawn, [`Zoomed::Oversized`] past
/// the budget ([`MAX_LAYERS`] pieces and sprites, [`MAX_DECODED_PIXELS`],
/// [`MAX_PICTURE_SIDE`]) or when a z gives no 32-bit rise.
///
/// Twin of `sims-ui`'s `render_object_zoom` without shadow or pointer tint.
pub(super) fn render_zoom(
    iff: &Iff,
    definition: &[u8],
    zoom: u32,
    graphic: i16,
    background: [u8; 3],
    global: Option<&Arc<Palette>>,
) -> Zoomed {
    let master = word(definition, GROUP).unwrap_or(0);
    let sub_index = word(definition, GROUP_PLACE).unwrap_or(0);
    if master != 0 && sub_index != -1 {
        return Zoomed::Empty;
    }
    let dir = preview_facing(word(definition, headlines::DEFAULT_DIRECTION).unwrap_or(0));
    let dir_bit = 1u32 << ((dir as u32) & 31);
    let tiles: Vec<(&[u8], i32, i32)> = if master == 0 {
        vec![(definition, 0, 0)]
    } else {
        let mut collected = Vec::new();
        for chunk in iff.all(b"OBJD") {
            let d = iff.data(chunk);
            if word(d, GROUP) != Some(master) {
                continue;
            }
            let place = word(d, GROUP_PLACE).unwrap_or(-1);
            if place == -1 {
                continue;
            }
            let (tx, ty) = (i32::from(place >> 8), i32::from(place & 0xff));
            let (rx, ry) = match dir & 7 {
                0 => (tx, ty),
                2 => (-ty, tx),
                4 => (-tx, -ty),
                6 => (ty, -tx),
                _ => (0, 0),
            };
            let tile_x = (rx - ry).saturating_mul(8 << zoom);
            let tile_y = (rx + ry).saturating_mul(4 << zoom);
            collected.push((d, tile_x, tile_y));
        }
        collected.sort_by_key(|&(_, x, y)| (y, x));
        collected
    };
    if tiles.is_empty() {
        return Zoomed::Empty;
    }
    if tiles.len() > MAX_LAYERS {
        return Zoomed::Oversized;
    }

    // The tile anchor's depth (the lot's row step at the preview's
    // rows) and the sprite byte table (0x4ca5af).
    let scale = f32::from_bits(0x43AD_9D3F);
    let depth_bytes = sprite_byte_depths();
    let row_step =
        3f64.sqrt() * f64::from((2f64.sqrt() * 3.0 / f64::from(8i32 << zoom)) as f32) * 0.5;
    let top_depth = f64::from(scale - 12.5);

    let mut palettes = BTreeMap::new();
    let mut draws: Vec<Draw> = Vec::new();
    let mut decoded = 0u64;
    for (tile, tile_x, tile_y) in tiles {
        let tile_word = |n: usize| word(tile, n).unwrap_or(0);
        let Some(group) = preview_group(tile_word, graphic) else {
            continue;
        };
        let Some(chunk) = iff.get(b"DGRP", group) else {
            continue;
        };
        let Ok(dgrp) = DrawGroup::load(iff.data(chunk)) else {
            continue;
        };
        let directions = |view: &DrawView| {
            if dgrp.version < 20003 {
                view.direction as u8 as i8 as i32 as u32
            } else {
                view.direction
            }
        };
        let Some(view) = dgrp
            .views
            .iter()
            .find(|v| directions(v) & dir_bit != 0 && v.zoom == zoom)
        else {
            continue;
        };
        let anchor = ((top_depth - f64::from(tile_y) * row_step) * 65535.0 / f64::from(scale))
            .trunc() as i32;
        for sprite in &view.sprites {
            if draws.len() >= MAX_LAYERS {
                return Zoomed::Oversized;
            }
            // 0x438ad6 passes over a sprite whose rectangle is empty, and
            // 0x4c8d71 gives an `SPR#` of version 999 an empty one.
            if u16::try_from(sprite.id)
                .ok()
                .and_then(|id| iff.get(b"SPR#", id))
                .and_then(|c| LegacySpriteSet::load(iff.data(c), iff.resource_flags(c)).ok())
                .is_some_and(|set| set.version == 999)
            {
                continue;
            }
            let Some(part) = decode::sprite_part(iff, sprite, &mut palettes, global) else {
                continue;
            };
            decoded += (part.image.width as u64) * (part.image.height as u64);
            if decoded > MAX_DECODED_PIXELS {
                return Zoomed::Oversized;
            }
            let Some(rise) = sprite_rise(part.object[2], zoom) else {
                return Zoomed::Oversized;
            };
            let left = i64::from(tile_x) + i64::from(part.offset[0]);
            let top = i64::from(tile_y) + i64::from(part.offset[1])
                - part.image.height as i64
                - i64::from(rise);
            draws.push(Draw {
                part,
                left,
                top,
                anchor,
            });
        }
    }
    // 0x422665: the union of every sprite's rectangle.
    let Some([min_x, min_y, max_x, max_y]) = draws
        .iter()
        .map(|d| {
            [
                d.left,
                d.top,
                d.left + d.part.image.width as i64,
                d.top + d.part.image.height as i64,
            ]
        })
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
    else {
        return Zoomed::Empty;
    };
    let (w, h) = (max_x - min_x, max_y - min_y);
    if w <= 0 || h <= 0 {
        return Zoomed::Empty;
    }
    if w > MAX_PICTURE_SIDE || h > MAX_PICTURE_SIDE {
        return Zoomed::Oversized;
    }
    let (width, height) = (w as usize, h as usize);
    let [r, g, b] = background;
    let mut rgba = [r, g, b, 255].repeat(width * height);
    let mut depth = vec![EMPTY_DEPTH; width * height];
    for Draw {
        part,
        left,
        top,
        anchor,
    } in draws
    {
        let image = &part.image;
        let (ox, oy) = ((left - min_x) as usize, (top - min_y) as usize);
        for fy in 0..image.height {
            for fx in 0..image.width {
                let sx = if part.flip { image.width - 1 - fx } else { fx };
                let src = fy * image.width + sx;
                let a = image.rgba[src * 4 + 3];
                if a < FAINT {
                    continue;
                }
                let dst = (oy + fy) * width + ox + fx;
                let pixel_depth = if part.legacy_no_depth {
                    None
                } else if let Some(bytes) = &image.depth {
                    let b = usize::from(bytes.get(src).copied().unwrap_or(255));
                    Some(anchor.wrapping_add(depth_bytes.get(b).copied().unwrap_or(0)))
                } else {
                    Some(anchor)
                };
                if pixel_depth.is_some_and(|d| d > i32::from(depth[dst])) {
                    continue;
                }
                let mut rgb = [0; 3];
                rgb.copy_from_slice(&image.rgba[src * 4..src * 4 + 3]);
                let out = if a < 255 {
                    let under = [rgba[dst * 4], rgba[dst * 4 + 1], rgba[dst * 4 + 2]];
                    blend565(rgb, under, a)
                } else {
                    quantize565(rgb)
                };
                rgba[dst * 4..dst * 4 + 3].copy_from_slice(&out);
                if let Some(d) = pixel_depth {
                    depth[dst] = d as u16;
                }
            }
        }
    }
    Zoomed::Picture(Image {
        width,
        height,
        rgba,
        depth: None,
    })
}

/// What one zoom of a preview draws.
pub(super) enum Zoomed {
    /// Nothing: the rect stays empty (0x4387a1).
    Empty,
    /// The picture.
    Picture(Image),
    /// A picture past this port's budget or with a z giving no 32-bit
    /// rise. The original would measure a rect far wider than the
    /// surface, so [`auto_zoom`] steps down past it as it does past any
    /// picture that does not fit.
    Oversized,
}

/// [`render_zoom`]'s picture, or None when it draws nothing or is past
/// the budget.
#[cfg(test)]
pub(super) fn render_object_zoom(
    iff: &Iff,
    definition: &[u8],
    zoom: u32,
    graphic: i16,
    background: [u8; 3],
    global: Option<&Arc<Palette>>,
) -> Option<Image> {
    match render_zoom(iff, definition, zoom, graphic, background, global) {
        Zoomed::Picture(image) => Some(image),
        Zoomed::Empty | Zoomed::Oversized => None,
    }
}

/// 0x4384c8's auto zoom (zoom argument 0, 0x438660..0x438702): the
/// picture at the first of zooms 3 and 2 that leaves at least 3 pixels
/// each side in the 200 by 200 surface, else at zoom 1. A zoom that draws
/// nothing leaves its rect empty (0x4387a1), which fits, so it is kept
/// and nothing is drawn. (`sims-ui`'s `rendered` passes over it instead.)
/// An [`Zoomed::Oversized`] zoom does not fit; at zoom 1 it gives None.
pub(super) fn auto_zoom(mut render: impl FnMut(u32) -> Zoomed) -> Option<Image> {
    let fits = |image: &Image| {
        (SURFACE - image.width as i64) / 2 >= AUTO_ZOOM_MARGIN
            && (SURFACE - image.height as i64) / 2 >= AUTO_ZOOM_MARGIN
    };
    for zoom in [3, 2] {
        match render(zoom) {
            Zoomed::Empty => return None,
            Zoomed::Picture(picture) if fits(&picture) => return Some(picture),
            Zoomed::Picture(_) | Zoomed::Oversized => {}
        }
    }
    match render(1) {
        Zoomed::Picture(picture) => Some(picture),
        Zoomed::Empty | Zoomed::Oversized => None,
    }
}

/// The 200 by 200 surface filled with `background`, with the opaque
/// `picture` centred on it as 0x4384c8 centres it (`(200 - w) / 2`,
/// truncating), and where it lies: `(x, y)`.
pub(super) fn draw_on_surface(picture: &Image, background: [u8; 3]) -> (Vec<u8>, i64, i64) {
    let (w, h) = (picture.width as i64, picture.height as i64);
    let (x, y) = ((SURFACE - w) / 2, (SURFACE - h) / 2);
    let [r, g, b] = background;
    let mut surface = [r, g, b, 255].repeat((SURFACE * SURFACE) as usize);
    for py in 0..h {
        let sy = y + py;
        if !(0..SURFACE).contains(&sy) {
            continue;
        }
        for px in 0..w {
            let sx = x + px;
            if !(0..SURFACE).contains(&sx) {
                continue;
            }
            let src = ((py * w + px) * 4) as usize;
            let dst = ((sy * SURFACE + sx) * 4) as usize;
            surface[dst..dst + 4].copy_from_slice(&picture.rgba[src..src + 4]);
        }
    }
    (surface, x, y)
}

/// The part of the 200 by 200 surface 0x4e5aee shrinks into a `cell`
/// wide target, for a picture drawn at `(x, y)` with size `w` by `h`, as
/// `[left, top, right, bottom]`, and the scale it shrinks by: grown to
/// the cell where it is smaller (0x4e5b05..0x4e5bb8), squared about its
/// centre (0x4e5bbb..0x4e5bf9, an odd extra pixel to the right or
/// bottom), clipped to the surface with its right and bottom at most 199
/// (0x4e5bfc..0x4e5c21); the scale is `cell / width`, never above 1, as
/// a single-precision float (0x4e5c24..0x4e5c59). None when nothing is
/// left.
pub(super) fn fit(x: i64, y: i64, w: i64, h: i64, cell: i64) -> Option<([i64; 4], f32)> {
    let [mut left, mut top, mut right, mut bottom] = [x, y, x + w, y + h];
    let grow = |low: &mut i64, high: &mut i64| {
        let size = *high - *low;
        if size < cell {
            let half = (cell - size) / 2;
            *low -= half;
            *high += cell - size - half;
        }
    };
    if h < w {
        grow(&mut left, &mut right);
    } else if h > w {
        grow(&mut top, &mut bottom);
    } else {
        grow(&mut left, &mut right);
        grow(&mut top, &mut bottom);
    }
    let excess = (right - left) - (bottom - top);
    let half = excess / 2;
    if excess > 0 {
        top -= half;
        bottom += excess - half;
    } else if excess < 0 {
        left += half;
        right -= excess - half;
    }
    left = left.max(0);
    top = top.max(0);
    right = right.min(SURFACE - 1);
    bottom = bottom.min(SURFACE - 1);
    if left >= right || top >= bottom {
        return None;
    }
    let scale = (cell as f64 / (right - left) as f64).min(1.0) as f32;
    Some(([left, top, right, bottom], scale))
}

/// 0x4e5aee's shrink of a picture `w` by `h` drawn at `(x, y)` on the
/// 200 by 200 RGBA `surface` into a `cell` wide target: each pixel taken
/// as its 5-6-5 word (`pack565`), as the original's 16-bit surface
/// holds it, the rect and scale `fit` gives, then `resample`. The
/// speech picture (0x4e5cff, cell 16 or 32) and `sims-ui`'s rendered
/// thumbnail (0x4e57a6, cell 37) both shrink this way. The words and the
/// output's width and height, which can be a pixel past `cell` (the
/// output side is a ceiling); None when nothing is left or `surface` is
/// not 200 by 200.
pub fn shrink_into_cell(
    surface: &[u8],
    [x, y, w, h]: [i64; 4],
    cell: i64,
) -> Option<(Vec<u16>, usize, usize)> {
    // Past i32 the original's own words would have wrapped; refusing
    // them keeps `fit`'s sums in range.
    if surface.len() != (SURFACE * SURFACE * 4) as usize
        || [x, y, w, h, cell]
            .iter()
            .any(|&v| i32::try_from(v).is_err())
    {
        return None;
    }
    let words: Vec<u16> = surface
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| pack565([p[0], p[1], p[2]]))
        .collect();
    let (rect, scale) = fit(x, y, w, h, cell)?;
    resample(&words, SURFACE, rect, scale)
}

/// A 5-6-5 word as the resampler reads it (0x438ef6): each channel's bits
/// at the top of its byte, the low bits 0.
fn unpack565(word: u16) -> [u8; 3] {
    [
        ((word & 0xf800) >> 8) as u8,
        ((word & 0x07e0) >> 3) as u8,
        ((word & 0x001f) << 3) as u8,
    ]
}

/// The 5-6-5 word of a colour (0x4bb479): each channel's top bits.
pub(super) fn pack565([r, g, b]: [u8; 3]) -> u16 {
    (u16::from(r & 0xf8) << 8) | (u16::from(g & 0xfc) << 3) | u16::from(b >> 3)
}

/// One output pixel's sources along one axis, each with its weight.
type Contributions = Vec<Vec<(usize, f32)>>;

/// The scale below which 0x4ba79c does nothing (0x4ba7af, `[0x668830]`).
const LEAST_SCALE: f32 = 1e-6;
/// The least total weight a pixel needs to be drawn; below it the pixel
/// takes the colour key, 0 without one (0x4baeca, `[0x668820]`).
const LEAST_WEIGHT: f32 = 0.46875;

/// Source pixel `j` of a line `size` long, mirrored back in at either end
/// without repeating the edge (0x4babeb..0x4bac00). A 1-pixel line never
/// settles in the original; it is taken as its only pixel.
fn reflect(mut j: i64, size: i64) -> usize {
    if size <= 1 {
        return 0;
    }
    loop {
        if j < 0 {
            j = -j;
        } else if j >= size {
            j = 2 * size - j - 2;
        } else {
            return j as usize;
        }
    }
}

/// The sources of each of `dst` pixels along an axis of `src` pixels at
/// `scale` (0x4baa3c..0x4bac5a, 0x4baf63..0x4bb0fb): a filtered resize
/// with the cubic `(2t - 3)t^2 + 1` on `|t| < 1`, widened by `1 / scale`
/// when shrinking. Pixel `i` centres on `i / scale`, kept as a
/// single-precision float; it takes source pixels from the ceiling of
/// `i / scale - width` to the floor of its centre plus the width, each
/// weighted by the filter at `(centre - j) * scale` times the scale, and
/// the weights are then divided by their sum (multiplied by it when the
/// sum is 1e-12 or less, 0x4bac23).
pub(super) fn contributions(dst: usize, src: usize, scale: f32) -> Contributions {
    let (width, factor) = if scale < 1.0 {
        let width = 1.0 / f64::from(scale);
        (width as f32, (1.0 / width) as f32)
    } else {
        (1.0, 1.0)
    };
    (0..dst)
        .map(|i| {
            let exact = i as f64 / f64::from(scale);
            let centre = f64::from(exact as f32);
            let first = (exact - f64::from(width)).ceil() as i64;
            let last = (centre + f64::from(width)).floor() as i64;
            let mut sum = 0.0;
            let mut list: Vec<(usize, f32)> = (first..=last)
                .map(|j| {
                    let t = ((centre - j as f64) * f64::from(factor)).abs();
                    let filter = if t < 1.0 {
                        (2.0 * t - 3.0) * t * t + 1.0
                    } else {
                        0.0
                    };
                    let weight = filter * f64::from(factor);
                    sum += weight;
                    (reflect(j, src as i64), weight as f32)
                })
                .collect();
            let k = if sum > 1e-12 { 1.0 / sum } else { sum };
            for (_, weight) in &mut list {
                *weight = (f64::from(*weight) * k) as f32;
            }
            list
        })
        .collect()
}

/// How far apart 0x4ba79c lays out each output pixel's sources in its one
/// source buffer (0x4baa6a..0x4baa7b): twice the across filter's width
/// plus 1, cut toward zero, where the width is `1 / x_scale` as a
/// single-precision float when shrinking, else 1. The down pass reuses it
/// (0x4bafa6..0x4bafc4).
pub(super) fn slot_spacing(x_scale: f32) -> usize {
    let width = if x_scale < 1.0 {
        (1.0 / f64::from(x_scale)) as f32
    } else {
        1.0
    };
    (2.0 * f64::from(width) + 1.0) as usize
}

/// `rows`, each output pixel's sources, as 0x4ba79c reads them back
/// from the one buffer where pixel `i`'s start at `i * spacing`
/// (0x4bab10). It builds and normalizes the pixels in order, so a pixel
/// with more sources than `spacing` spills into the next pixel's slots,
/// and the next pixel's sources then overwrite that tail. Pixel `i` still
/// reads as many sources as it built, and [`filtered`] divides by their
/// weights' sum, no longer 1 once overwritten. The across pass does not
/// spill on the 200×200 surface, because its spacing comes from its own
/// width. The down pass spills when its filter is wider than the across
/// one by enough to cross an integer: an odd width over an even height at
/// a scale of a half, for example.
pub(super) fn share_slots(rows: Contributions, spacing: usize) -> Contributions {
    if rows.iter().all(|row| row.len() <= spacing) {
        return rows;
    }
    let mut buffer = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let start = i * spacing;
        if buffer.len() < start + row.len() {
            buffer.resize(start + row.len(), (0, 0.0));
        }
        buffer[start..start + row.len()].copy_from_slice(row);
    }
    rows.iter()
        .enumerate()
        .map(|(i, row)| buffer[i * spacing..i * spacing + row.len()].to_vec())
        .collect()
}

/// One pixel filtered from its sources (0x4bad4c..0x4baf18,
/// 0x4bb1a6..0x4bb379): each channel and the weight summed as
/// single-precision floats; under [`LEAST_WEIGHT`] in all the pixel is 0,
/// else each channel is its sum over the weight's, plus a half, cut toward
/// zero, packed 5-6-5.
pub(super) fn filtered(sources: &[(usize, f32)], pixel: impl Fn(usize) -> u16) -> u16 {
    let mut sums = [0f32; 3];
    let mut total = 0f32;
    for &(n, weight) in sources {
        let colour = unpack565(pixel(n));
        let weight64 = f64::from(weight);
        for (sum, channel) in sums.iter_mut().zip(colour) {
            *sum = (f64::from(*sum) + f64::from(channel) * weight64) as f32;
        }
        total = (f64::from(total) + weight64) as f32;
    }
    if total < LEAST_WEIGHT {
        return 0;
    }
    let k = 1.0 / f64::from(total);
    pack565(sums.map(|sum| (k * f64::from(sum) + 0.5) as i64 as u8))
}

/// `rect` of the 5-6-5 `surface` (`stride` pixels wide) resized by `scale`
/// as 0x4ba778 → 0x4ba79c does with no colour key and no alpha plane: the
/// output is the ceiling of each side times the scale, then rows are
/// resized across into a 5-6-5 picture as wide as the output and as tall
/// as the rect, and its columns down; each axis's scale is the output
/// side over the rect's, as single-precision floats. The down pass's
/// sources are laid out at the across pass's spacing ([`share_slots`]), so
/// a rect that `fit` clipped to a non-square can alias them as the
/// original does. None when the scale
/// is under 1e-6 or the rect is empty. The words and the output's width
/// and height.
pub(super) fn resample(
    surface: &[u16],
    stride: i64,
    [left, top, right, bottom]: [i64; 4],
    scale: f32,
) -> Option<(Vec<u16>, usize, usize)> {
    if scale < LEAST_SCALE || left >= right || top >= bottom {
        return None;
    }
    let (src_w, src_h) = ((right - left) as usize, (bottom - top) as usize);
    let side = |src: usize| (src as f32 as f64 * f64::from(scale)).ceil() as usize;
    let (dst_w, dst_h) = (side(src_w), side(src_h));
    let axis_scale = |dst: usize, src: usize| (dst as f64 / f64::from(src as f32)) as f32;
    let (x_scale, y_scale) = (axis_scale(dst_w, src_w), axis_scale(dst_h, src_h));
    if x_scale == 0.0 || y_scale == 0.0 {
        return None;
    }
    let across = contributions(dst_w, src_w, x_scale);
    let mut middle = vec![0u16; dst_w * src_h];
    for y in 0..src_h {
        let row = (top as usize + y) * stride as usize + left as usize;
        for (x, sources) in across.iter().enumerate() {
            middle[y * dst_w + x] = filtered(sources, |n| surface[row + n]);
        }
    }
    let down = share_slots(contributions(dst_h, src_h, y_scale), slot_spacing(x_scale));
    let mut out = vec![0u16; dst_w * dst_h];
    for x in 0..dst_w {
        for (y, sources) in down.iter().enumerate() {
            out[y * dst_w + x] = filtered(sources, |n| middle[n * dst_w + x]);
        }
    }
    Some((out, dst_w, dst_h))
}
