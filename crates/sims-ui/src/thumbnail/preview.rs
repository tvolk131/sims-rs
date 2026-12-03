//! Drawing an object's preview (0x4384c8): its graphic, facing, draw groups and sprites, and each zoom's picture.

use super::*;

/// Renders the isometric pictures for `guid` at zooms 1, 2, and 3 with the
/// graphic `graphic` picks from its definition (`0x4e5306 -> 0x4384c8 ->
/// 0x43878f`, multi-tile `0x438bbc`).
pub(super) fn object_pictures(
    index: &Index,
    catalog: &Catalog,
    guid: u32,
    graphic: fn(&[u8]) -> i32,
    global: Option<&Palette>,
) -> Result<Option<[Rendered; 3]>> {
    let Some(object) = catalog.object(guid) else {
        return Ok(None);
    };
    let Some(resource) = index.resources.get(object.resource) else {
        return Ok(None);
    };
    let bytes = resource.read().map_err(Error::Content)?;
    let iff = Iff::parse(bytes).map_err(Error::Format)?;
    let Some(definition) = iff.get(b"OBJD", object.chunk).map(|c| iff.data(c)) else {
        return Ok(None);
    };
    // 0x4e5306 passes no mode to 0x4384c8, so no shadow and no pointer
    // palette.
    let graphic = graphic(definition);
    // Every zoom's measure is kept, even when none draws: the fit then
    // takes an empty zoom and the slot stays blank (0x4386e6).
    let zooms = [1, 2, 3]
        .map(|zoom| render_zoom(&iff, definition, zoom, graphic, None, false, [0; 4], global));
    Ok(Some(zooms))
}

/// The graphic a preview draws (0x457569): OBJD word 75 (byte 0x96),
/// signed. The dialog picture (0x4e52e4), the rendered thumbnail (0x4e58c4)
/// and the headline (0x4e5e58) pass it; a balloon passes 0 (0x51068b).
pub(super) fn preview_graphic(definition: &[u8]) -> i32 {
    i32::from(word(definition, PREVIEW_GRAPHIC).unwrap_or(0))
}

/// Whether a rendered thumbnail draws `definition`'s shadow (0x457574): bit
/// 0 of the master definition's byte 0x98 clear. `definition` is a lead.
pub(super) fn casts_shadow(definition: &[u8]) -> bool {
    definition
        .get(PREVIEW_FLAGS)
        .is_none_or(|flags| flags & 1 == 0)
}

/// The facing a preview draws `definition` at (0x4385b7..0x4385c9): its
/// default direction plus 4, remainder 8 by `idiv`, so the sign follows
/// the dividend and -5 gives -1.
pub(super) fn preview_facing(definition: &[u8]) -> i32 {
    (i32::from(word(definition, DEFAULT_DIRECTION).unwrap_or(0)) + 4) % 8
}

/// The `DGRP` a tile draws for `graphic` (0x438954..0x43896d): a graphic
/// at or past the tile's count (OBJD word 4, signed) wraps to 0; then
/// 0x45764f picks it from the groups 0x45768a lists, the IDs from word 3
/// up to word 3 plus word 4 less one in signed 16 bits (none when the
/// last is below the first), and a negative or past-the-end graphic has
/// none. A first group of 0 is not refused here, unlike the lot's draw
/// (0x43790d).
pub(super) fn preview_group(definition: &[u8], graphic: i32) -> Option<u16> {
    let count = word(definition, GRAPHICS).unwrap_or(0);
    let graphic = if graphic >= i32::from(count) {
        0
    } else {
        graphic
    };
    let first = word(definition, BASE_GRAPHIC).unwrap_or(0);
    let last = first.wrapping_add(count).wrapping_sub(1);
    let groups = i32::from(last) - i32::from(first) + 1;
    (0..groups)
        .contains(&graphic)
        .then(|| (i32::from(first) + graphic) as i16 as u16)
}

/// A view's direction bits as 0x407847 tests them: a version 20000 to
/// 20002 group stores a byte, which its loader sign-extends (0x40794e), so
/// its bit 7 sets bits 8 to 31 too.
fn view_directions(group: &DrawGroup, view: &DrawView) -> u32 {
    if group.version < 20003 {
        view.direction as u8 as i8 as i32 as u32
    } else {
        view.direction
    }
}

/// The sprite a `DGRP` entry draws (0x407a73 → 0x4c8deb → 0x4c8e0d): the
/// `SPR#` of its ID first, then the `SPR2`; an `SPR#` that is there but
/// does not decode draws nothing. With it, the frame's left edge: 0x438b4c
/// offsets the frame's rectangle, whose left is an `SPR#` frame's stored
/// signed left and 0 for an `SPR2`'s.
///
/// An `SPR#` frame is drawn as the lot draws it: 0x438b63..0x438b78 calls
/// 0x4c7213 with a forced depth of 0 (`[ebp+0x24]`), so a 501, 503 or 506
/// colour frame with a depth companion (0x4c154e, 0x4c19c8) goes through
/// the depth blitter 0x4ca62e (0x4c73ce), which draws nothing where the
/// companion's byte is 255 and tests the rest at the tile's depth plus
/// the byte's ([`LegacySpriteSet::decode_drawn`]). A frame without one
/// goes through the colour-only blitter 0x4c27c6, which neither tests nor
/// writes depth; the third value says so.
///
/// The set is read as the sprite cache reads it (0x4c8e0d,
/// [`LegacySpriteSet::load`]): its byte order from its resource's flags
/// (`0x10` set is little-endian, 0x41d3a7), any version from 500 to 999.
/// Its palette is the `PALT` its word names, or the game's global
/// palette (`GameData/GlobalCLUT.pal`, `global`) for a version below 502
/// or a negative word (0x4c158b..0x4c15d5); a missing one draws nothing
/// (0x4c15c5). A version 999 set has an empty rectangle (0x4c8d71),
/// which the preview passes over (0x438ad6).
pub(super) fn preview_sprite(
    iff: &Iff,
    id: u16,
    frame: usize,
    global: Option<&Palette>,
) -> Option<(Frame, i32, bool)> {
    if let Some(c) = iff.get(b"SPR#", id) {
        let raw = iff.data(c);
        let set = LegacySpriteSet::load(raw, iff.resource_flags(c)).ok()?;
        if set.version == 999 {
            return None;
        }
        let own;
        let palette = if set.uses_global_palette() {
            global?
        } else {
            own = Palette::parse(iff.data(iff.get(b"PALT", set.palette_id()?)?)).ok()?;
            &own
        };
        let colour_only = set.depth_frame(frame).is_none();
        let frame = set.decode_drawn(raw, frame, palette).ok()?;
        let left = frame.x;
        return Some((frame, left, colour_only));
    }
    let raw = iff.data(iff.get(b"SPR2", id)?);
    let frame = SpriteSet::parse(raw)
        .and_then(|set| set.decode(raw, frame, iff))
        .ok()?;
    Some((frame, 0, false))
}

/// What a preview draws, in order.
enum Draw {
    Sprite {
        flip: bool,
        colour_only: bool,
        frame: Frame,
        left: i64,
        top: i64,
        anchor: i32,
    },
    Shadow {
        mask: Arc<Mask>,
        left: i64,
        top: i64,
    },
}

/// Renders `definition` (single-tile or multi-tile lead) at `zoom` (`1..=3`)
/// with preview graphic `graphic`, matching `0x4385a2..0x438cc2`:
/// - rejects non-lead sub-tiles (`master != 0 && sub_index != -1`);
/// - faces [`preview_facing`] (`0x4385b7`), which can be negative;
/// - enumerates multi-tile pieces (`0x438bbc`, `0x43183c`), rotates `(tx, ty)`
///   by the facing's low three bits (odd ones put every piece at `(0, 0)`),
///   projects `tile_x = (rx - ry) * (8 << zoom)`, `tile_y = (rx + ry) * (4 << zoom)`,
///   and sorts by `(tile_y, tile_x)` ascending (`0x438cc3`);
/// - looks up each tile's group ([`preview_group`]) and its view
///   (`0x407847`: bit `1 << (facing & 31)` and `zoom`, first match), takes
///   each sprite by [`preview_sprite`], places it at
///   `(tile_x + sprite.x, tile_y + sprite.y - frame.height - rise)` (`0x438ae4`),
///   and draws it into the original's isometric depth space;
/// - reads each group as the game loads it ([`DrawGroup::load`], 0x407875:
///   a 16-bit group keeps only its type -3 sprites, and 20002's carry z);
/// - with `shadow`, grows the measured rectangle of each drawn tile with a
///   floor shadow code (`0x4389a0`, 0x4573e7: [`definition_shadow_code`])
///   by its floor diamond, `8 << zoom` across and `4 << zoom` down each
///   way from the tile (`0x43898b..0x4389e7`), and before the tile's
///   sprites draws its shadow there (`0x4389ec..0x438a76`): the code turned
///   by the facing halved toward zero when that is above 0 (table
///   0x6efcbc, [`shadows::rotate`]), its mask at the zoom from the lot's
///   store (0x4a3bc3, [`FloorShadows`]), at `(tile_x - (8 << zoom),
///   tile_y - (4 << zoom))` with strength 0x28 (0x438cf8): each pixel
///   nothing is drawn on yet (depth `0xffff`) whose mask byte plus 0x28 is
///   below 0xff goes under that light ([`Light::from_sum`]), with no
///   clipping and no depth written;
/// - with `pointed`, draws the sprites through the pointer's palette
///   ([`tint_pointed`], see [`rendered`]).
///
/// The picture starts filled with `background`, as the original's
/// surface does (0x4e5813..0x4e5821 fill it with the cell's colour, and
/// 0x4e5839..0x4e5844 its depth with `0xffff`), so a shadow
/// darkens it in place and a translucent pixel blends with whatever is
/// under it. With a transparent `background` (a balloon or dialog, or no
/// template) a translucent pixel over nothing keeps its alpha instead.
/// The depth plane is 16 bits, as the original's is: it starts at
/// `0xffff`, a pixel deeper than the word there is not drawn (0x4bbbd9,
/// 0x4ca70a: a signed compare against the zero-extended word), and the
/// word written is the depth's low 16 bits (0x4bbbf6, 0x4ca726).
///
/// `SPR#` sprites take `global` as [`preview_sprite`] says.
///
/// A picture with no sprite and no shadowed tile is [`Rendered::Empty`];
/// one past the budget, [`MAX_LAYERS`] tiles and sprites together or
/// [`MAX_DECODED_PIXELS`] of sprite and mask pixels together, is
/// [`Rendered::Oversized`].
#[allow(clippy::too_many_arguments)]
pub(super) fn render_zoom(
    iff: &Iff,
    definition: &[u8],
    zoom: u32,
    graphic: i32,
    mut shadow: Option<&mut FloorShadows>,
    pointed: bool,
    background: [u8; 4],
    global: Option<&Palette>,
) -> Rendered {
    let master = word(definition, MASTER).unwrap_or(0);
    let sub_index = word(definition, SUB_INDEX).unwrap_or(0);
    if master != 0 && sub_index != -1 {
        return Rendered::Empty;
    }
    let dir = preview_facing(definition);
    let dir_bit = 1u32 << ((dir as u32) & 31);
    let mut tiles: Vec<(&[u8], i32, i32)> = if master == 0 {
        vec![(definition, 0, 0)]
    } else {
        let mut collected = Vec::new();
        for chunk in iff.all(b"OBJD") {
            let d = iff.data(chunk);
            if word(d, MASTER) != Some(master) {
                continue;
            }
            let sub = word(d, SUB_INDEX).unwrap_or(-1);
            if sub == -1 {
                continue;
            }
            // 0x43183c: tx = (sub as i16) >> 8, ty = sub & 0xff.
            let tx = i32::from(sub >> 8);
            let ty = i32::from(sub & 0xff);
            // 0x438c0b..0x438c49: rotate (tx, ty) by dir & 7.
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
        // 0x438cc3: sort back-to-front by tile_y ascending, then tile_x ascending.
        collected.sort_by_key(|&(_, tx, ty)| (ty, tx));
        collected
    };
    if tiles.is_empty() {
        return Rendered::Empty;
    }
    if tiles.len() > MAX_LAYERS {
        return Rendered::Oversized;
    }

    // The sprite depth byte table (0x4ca5af) and ground row step (0x4ca2f8).
    let scale = f32::from_bits(0x43AD_9D3F);
    let depth_bytes = sprite_byte_depths();
    let row_step =
        3f64.sqrt() * f64::from((2f64.sqrt() * 3.0 / f64::from(8i32 << zoom)) as f32) * 0.5;
    let top_depth = f64::from(scale - 12.5);

    let mut draws = Vec::new();
    let mut sprites = 0usize;
    let mut layers = 0usize;
    let mut diamonds = Vec::new();
    let mut decoded = 0u64;
    for (tile_def, tile_x, tile_y) in tiles.drain(..) {
        let Some(dgrp_id) = preview_group(tile_def, graphic) else {
            continue;
        };
        let Some(chunk) = iff.get(b"DGRP", dgrp_id) else {
            continue;
        };
        let Ok(dgrp) = DrawGroup::load(iff.data(chunk)) else {
            continue;
        };
        let Some(view) = dgrp
            .views
            .iter()
            .find(|v| (view_directions(&dgrp, v) & dir_bit) != 0 && v.zoom == zoom)
        else {
            continue;
        };
        if let Some(shadows) = shadow.as_deref_mut()
            && let Some(code) = definition_shadow_code(iff, tile_def)
        {
            let (half_w, half_h) = (8i64 << zoom, 4i64 << zoom);
            let (x, y) = (i64::from(tile_x), i64::from(tile_y));
            diamonds.push([x - half_w, y - half_h, x + half_w, y + half_h]);
            // 0x438a07..0x438a1a: cdq, sub, sar halves toward zero.
            let turns = dir / 2;
            let code = if turns > 0 {
                shadows::rotate(code, turns as u8)
            } else {
                code
            };
            if let Some(mask) = shadows.mask(zoom, code) {
                layers += 1;
                decoded += (mask.width as u64) * (mask.height as u64);
                if layers > MAX_LAYERS || decoded > MAX_DECODED_PIXELS {
                    return Rendered::Oversized;
                }
                draws.push(Draw::Shadow {
                    mask,
                    left: x - half_w,
                    top: y - half_h,
                });
            }
        }
        let anchor = ((top_depth - f64::from(tile_y) * row_step) * 65535.0 / f64::from(scale))
            .trunc() as i32;
        for sprite in &view.sprites {
            if layers >= MAX_LAYERS {
                return Rendered::Oversized;
            }
            let Ok(id) = u16::try_from(sprite.id) else {
                continue;
            };
            let Some((frame, frame_left, colour_only)) =
                preview_sprite(iff, id, sprite.frame as usize, global)
            else {
                continue;
            };
            if frame.width == 0 || frame.height == 0 {
                continue;
            }
            decoded += u64::from(frame.width) * u64::from(frame.height);
            if decoded > MAX_DECODED_PIXELS {
                return Rendered::Oversized;
            }
            let Some(rise) = sprite_rise(sprite.object[2], zoom) else {
                return Rendered::Oversized;
            };
            let left = i64::from(tile_x) + i64::from(sprite.x) + i64::from(frame_left);
            let top =
                i64::from(tile_y) + i64::from(sprite.y) - i64::from(frame.height) - i64::from(rise);
            sprites += 1;
            layers += 1;
            draws.push(Draw::Sprite {
                flip: sprite.flags & 1 != 0,
                colour_only,
                frame,
                left,
                top,
                anchor,
            });
        }
    }
    // 0x438a71 draws a tile's shadow before 0x438a89 looks at its sprites,
    // so a shadowed tile with none still draws (and measures) its shadow.
    if sprites == 0 && diamonds.is_empty() {
        return Rendered::Empty;
    }
    // 0x422665: the union of every sprite's rectangle and every diamond
    // (each shadow lies inside its diamond).
    let rects = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Sprite {
                frame, left, top, ..
            } => Some([
                *left,
                *top,
                left + i64::from(frame.width),
                top + i64::from(frame.height),
            ]),
            Draw::Shadow { .. } => None,
        })
        .chain(diamonds);
    let Some([min_x, min_y, max_x, max_y]) = rects.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }) else {
        return Rendered::Empty;
    };
    let w = max_x - min_x;
    let h = max_y - min_y;
    if w <= 0 || h <= 0 {
        return Rendered::Empty;
    }
    if w > MAX_PICTURE_SIDE || h > MAX_PICTURE_SIDE {
        return Rendered::Oversized;
    }
    let width = w as usize;
    let height = h as usize;
    let mut rgba = background.repeat(width * height);
    let mut depth = vec![EMPTY_DEPTH; width * height];
    for draw in draws {
        let (flip, colour_only, frame, left, top, anchor) = match draw {
            Draw::Shadow { mask, left, top } => {
                for my in 0..mask.height {
                    for mx in 0..mask.width {
                        let s = i32::from(mask.at(mx, my)) + SHADOW_STRENGTH;
                        if s >= SHADOW_UNSHADED {
                            continue;
                        }
                        let px = left - min_x + mx as i64;
                        let py = top - min_y + my as i64;
                        if !(0..w).contains(&px) || !(0..h).contains(&py) {
                            continue;
                        }
                        // Only where the depth word is still 0xffff: the
                        // background, or a colour-only SPR# pixel.
                        let at = py as usize * width + px as usize;
                        if depth[at] == EMPTY_DEPTH {
                            let rgb = [rgba[at * 4], rgba[at * 4 + 1], rgba[at * 4 + 2]];
                            let light = Light::from_sum(s as u32);
                            rgba[at * 4..at * 4 + 3].copy_from_slice(&light.apply(rgb));
                        }
                    }
                }
                continue;
            }
            Draw::Sprite {
                flip,
                colour_only,
                frame,
                left,
                top,
                anchor,
            } => (flip, colour_only, frame, left, top, anchor),
        };
        let ox = (left - min_x) as usize;
        let oy = (top - min_y) as usize;
        let fw = frame.width as usize;
        let fh = frame.height as usize;
        let has_depth = frame.flags & 2 != 0;
        for fy in 0..fh {
            for fx in 0..fw {
                let sx = if flip { fw - 1 - fx } else { fx };
                let src = fy * fw + sx;
                // 0x4bbbe4: a pixel whose 5-bit alpha is 7 or less draws
                // nothing and writes no depth (an SPR# pixel is 0 or 255).
                let a = u32::from(frame.rgba[src * 4 + 3]);
                if a < u32::from(FAINT) {
                    continue;
                }
                let dst = (oy + fy) * width + ox + fx;
                // 0x4c27c6 draws a colour-only SPR# frame with no depth. The
                // depth blitters keep the nearer pixel, a tie going to the
                // later one. An SPR# companion's byte 255 is already
                // transparent (0x4ca6f2); an SPR2's reads entry 255 past the
                // table (0x4bbbc9), which is 0, so it lies at the anchor.
                let px_depth = if colour_only {
                    None
                } else if has_depth {
                    let b = usize::from(frame.depth[src]);
                    Some(anchor.wrapping_add(depth_bytes.get(b).copied().unwrap_or(0)))
                } else {
                    Some(anchor)
                };
                if px_depth.is_some_and(|d| d > i32::from(depth[dst])) {
                    continue;
                }
                let mut rgb = [0; 3];
                rgb.copy_from_slice(&frame.rgba[src * 4..src * 4 + 3]);
                if pointed {
                    rgb = tint_pointed(rgb);
                }
                let da = u32::from(rgba[dst * 4 + 3]);
                if a < 255 && da == 255 {
                    // Over a drawn pixel or the cell's colour, the 5-6-5
                    // blend table (0x4bbc04).
                    let under = [rgba[dst * 4], rgba[dst * 4 + 1], rgba[dst * 4 + 2]];
                    rgba[dst * 4..dst * 4 + 3].copy_from_slice(&blend565(rgb, under, a as u8));
                } else {
                    // Over a transparent background, straight alpha.
                    let alpha = a + da * (255 - a) / 255;
                    for c in 0..3 {
                        rgba[dst * 4 + c] = ((u32::from(rgb[c]) * a
                            + u32::from(rgba[dst * 4 + c]) * da * (255 - a) / 255)
                            / alpha) as u8;
                    }
                    rgba[dst * 4 + 3] = alpha as u8;
                }
                if let Some(d) = px_depth {
                    depth[dst] = d as u16;
                }
            }
        }
    }
    Rendered::Picture(Image {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// What one zoom of a preview draws, as 0x4384c8's fit measures it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rendered {
    /// Nothing: no view of the zoom (0x407847 matches the zoom exactly)
    /// or none of its sprites draws, so the measured rect stays empty
    /// (0x4387a1: left and top `0x7fffffff`, right and bottom
    /// `0x80000000`). The fit's `left - right` then wraps to `-1`, a
    /// width of 1, so the zoom fits any slot at least 7 by 7 and is
    /// taken, drawing nothing.
    Empty,
    /// The picture.
    Picture(Image),
    /// A picture past this port's budget, or with a z giving no 32-bit
    /// rise. The original would measure a rect far wider than the
    /// surface, so an auto zoom steps down past it as past any picture
    /// that does not fit.
    Oversized,
}

impl Rendered {
    /// The picture, or None when the zoom draws nothing or is past this
    /// port's budget.
    pub fn picture(self) -> Option<Image> {
        match self {
            Self::Picture(image) => Some(image),
            Self::Empty | Self::Oversized => None,
        }
    }
}

/// [`render_zoom`]'s picture without the global palette, or None when it
/// draws nothing or is past the budget.
#[cfg(test)]
pub(super) fn render_object_zoom(
    iff: &Iff,
    definition: &[u8],
    zoom: u32,
    graphic: i32,
    shadow: Option<&mut FloorShadows>,
    pointed: bool,
    background: [u8; 4],
) -> Option<Image> {
    render_zoom(
        iff, definition, zoom, graphic, shadow, pointed, background, None,
    )
    .picture()
}
