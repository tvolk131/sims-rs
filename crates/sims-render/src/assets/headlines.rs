//! Headline sprites and pictures, and the definition words and bitmap
//! decoding they use.

use super::*;

impl Assets {
    /// One frame of a headline sprite from the headline sprite archive
    /// (`[0x6f0c08]`, `0x4c8e0d`: `SPR#` first, then `SPR2`), decoded on first
    /// use and cached. Preserves legacy `SPR#` `left` origin and `SPR2` depth.
    pub fn headline_sprite(&mut self, id: u16, frame: usize) -> Option<&HeadlineSprite> {
        let key = (id, frame);
        if !self.headline_sprites.contains_key(&key) {
            let decoded = self.sprites.as_ref().and_then(|iff| {
                let (decoded, left) = if let Some(chunk) = iff.get(b"SPR#", id) {
                    let data = iff.data(chunk);
                    let set = LegacySpriteSet::parse(data).ok()?;
                    let left = legacy_spr_frame_left(data, &set, frame)?;
                    let palt_id = set.palette_id()?;
                    let palette = cached_iff_palette(iff, palt_id, &mut self.sprite_palettes)?;
                    let decoded = set.decode_with_palette(data, frame, &palette).ok()?;
                    (decoded, left)
                } else {
                    let chunk = iff.get(b"SPR2", id)?;
                    let decoded = decode_spr2_with_cache(
                        iff.data(chunk),
                        frame,
                        iff,
                        &mut self.sprite_palettes,
                    )?;
                    (decoded, 0)
                };
                if decoded.width == 0 || decoded.height == 0 {
                    return None;
                }
                Some(HeadlineSprite {
                    image: Image::from(decoded),
                    left,
                })
            });
            self.headline_sprites.insert(key, decoded);
        }
        self.headline_sprites.get(&key).and_then(Option::as_ref)
    }

    /// Kind-7 headline picture (`0x4381ff..0x438397`) for catalog `guid` at
    /// `zoom`: person portrait `BMP_` `2005`/`2006` (`0x4e915d`, with fallback
    /// resizing from other character portrait bitmaps) or object headline bitmap
    /// `BMP_` `(catalog_id + 2000)` / `(catalog_id + 4000)` (`0x4cc3b9`, with
    /// fallback from the catalog thumbnail `BMP_` or lead `DGRP` preserving
    /// color-key transparency). Caches resolved pictures only so transient
    /// misses can recover once assets appear.
    pub fn headline_picture(&mut self, guid: u32, zoom: Zoom) -> Option<&Image> {
        if zoom == Zoom::Far {
            return None;
        }
        let key = (guid, zoom);
        if !self.headline_pictures.contains_key(&key) {
            let decoded = self
                .catalog
                .object(guid)
                .map(|e| (e.resource, e.chunk, e.kind))
                .and_then(|(resource, chunk, kind)| {
                    if let Some(iff) = self.file(resource)
                        && let Some(img) = headline_picture_from_iff(iff, chunk, kind, zoom)
                    {
                        return Some(img);
                    }
                    // Evict the cached IFF once and re-read from disk so a newly
                    // written BMP_ chunk recovers immediately.
                    self.files.remove(&resource);
                    let iff = self.file(resource)?;
                    headline_picture_from_iff(iff, chunk, kind, zoom)
                });
            if let Some(img) = decoded {
                self.headline_pictures.insert(key, img);
            }
        }
        self.headline_pictures.get(&key)
    }
}

/// OBJD word indices used for kind-7 headline picture resolution and fallback
/// (`0x4cc3b9..0x4cc509`).
pub(super) const BASE_GRAPHIC: usize = 3;
pub(super) const GRAPHICS_COUNT: usize = 4;
pub(super) const CATALOG_STRINGS: usize = 0x52 / 2;
pub(super) const DEFAULT_DIRECTION: usize = 0x7a / 2;

/// Decodes a `BMP_` chunk and quantizes every pixel through 1.91's 16-bit
/// RGB565 surface format (`0x4ded4a` -> `0x4df072..0x4df109`).
fn decode_bmp_565(iff: &Iff, bmp_id: u16) -> Option<Image> {
    let chunk = iff.get(b"BMP_", bmp_id)?;
    let mut bmp = sims_formats::bitmap::bmp(iff.data(chunk)).ok()?;
    if bmp.width == 0 || bmp.height == 0 {
        return None;
    }
    for px in bmp.rgba.as_chunks_mut::<4>().0 {
        let q = crate::canvas::quantize565([px[0], px[1], px[2]]);
        px[0] = q[0];
        px[1] = q[1];
        px[2] = q[2];
    }
    Some(Image {
        width: bmp.width as usize,
        height: bmp.height as usize,
        rgba: bmp.rgba,
        depth: None,
    })
}

/// Nearest-neighbor resizes a square or rectangular RGBA source region
/// `(src_w, src_h)` into `target x target`, preserving alpha and RGB565 values.
fn resize_rgba_square(
    src: &[u8],
    src_stride: usize,
    src_w: usize,
    src_h: usize,
    target: usize,
) -> Image {
    let mut rgba = vec![0u8; target * target * 4];
    for y in 0..target {
        let sy = (y * src_h) / target;
        for x in 0..target {
            let sx = (x * src_w) / target;
            let s = (sy * src_stride + sx) * 4;
            let d = (y * target + x) * 4;
            let a = src[s + 3];
            if a != 0 {
                let q = crate::canvas::quantize565([src[s], src[s + 1], src[s + 2]]);
                rgba[d..d + 4].copy_from_slice(&[q[0], q[1], q[2], a]);
            }
        }
    }
    Image {
        width: target,
        height: target,
        rgba,
        depth: None,
    }
}

/// Renders an object's lead `DGRP` into a square `target x target` RGBA image
/// with transparent background (`alpha = 0`) for kind-7 headline fallback when
/// pre-baked `BMP_` chunks are absent (`0x4cc478..0x4cc509`).
pub(super) fn render_dgrp_headline_fallback(
    iff: &Iff,
    group: u16,
    default_dir: i16,
    zoom: Zoom,
    target: usize,
) -> Option<Image> {
    let chunk = iff.get(b"DGRP", group)?;
    let dgrp = DrawGroup::parse(iff.data(chunk)).ok()?;
    // Matches `scene::view_direction` at camera rotation 0: facing 0->1, 2->4, 4->16, 6->64.
    let preferred_dir = 1u32 << (default_dir.rem_euclid(8) as u32);
    let zoom_level = zoom.level();
    let view = dgrp
        .views
        .iter()
        .find(|v| v.direction & preferred_dir != 0 && v.zoom == zoom_level)
        .or_else(|| dgrp.views.iter().find(|v| v.zoom == zoom_level))
        .or_else(|| dgrp.views.first())?;
    let mut palettes = BTreeMap::new();
    let parts = view_parts(iff, view, &mut palettes);
    if parts.is_empty() {
        return None;
    }
    // Each part's rectangle, once, in i64: the bounds and the compositing
    // below use the same corners, so no corner can saturate in one and not
    // the other.
    let rects: Vec<(&Part, i64, i64)> = parts
        .iter()
        .map(|part| {
            let x0 = i64::from(part.offset[0]);
            let y0 = i64::from(part.offset[1]) - part.image.height as i64;
            (part, x0, y0)
        })
        .collect();
    let min_x = rects.iter().map(|&(_, x, _)| x).min()?;
    let min_y = rects.iter().map(|&(_, _, y)| y).min()?;
    let max_x = rects
        .iter()
        .map(|&(p, x, _)| x + p.image.width as i64)
        .max()?;
    let max_y = rects
        .iter()
        .map(|&(p, _, y)| y + p.image.height as i64)
        .max()?;
    let bw = usize::try_from(max_x - min_x).ok()?;
    let bh = usize::try_from(max_y - min_y).ok()?;
    if bw == 0 || bh == 0 || bw > 1024 || bh > 1024 {
        return None;
    }
    let side = bw.max(bh);
    let pad_x = (side - bw) / 2;
    let pad_y = (side - bh) / 2;
    let mut canvas = vec![0u8; side * side * 4];
    let mut any_opaque = false;
    for &(part, x, y) in &rects {
        // Every corner lies within the bounds, so these fit the canvas.
        let x0 = (x - min_x) as usize + pad_x;
        let y0 = (y - min_y) as usize + pad_y;
        for py in 0..part.image.height {
            for px in 0..part.image.width {
                let sx = if part.flip {
                    part.image.width - 1 - px
                } else {
                    px
                };
                let src = (py * part.image.width + sx) * 4;
                if part.image.rgba[src + 3] < crate::canvas::FAINT {
                    continue;
                }
                let dst = ((y0 + py) * side + (x0 + px)) * 4;
                let q = crate::canvas::quantize565([
                    part.image.rgba[src],
                    part.image.rgba[src + 1],
                    part.image.rgba[src + 2],
                ]);
                canvas[dst..dst + 4].copy_from_slice(&[q[0], q[1], q[2], 255]);
                any_opaque = true;
            }
        }
    }
    if !any_opaque {
        return None;
    }
    Some(resize_rgba_square(&canvas, side, side, side, target))
}

/// Decodes a kind-7 headline picture (`0x4381ff..0x438397`) from `iff`,
/// quantized to 16-bit RGB565 (`0x4ded4a`):
/// - Person (`kind == 2`, `0x4e915d`): `BMP_` `2005` (Medium) / `2006` (Near),
///   falling back to the alternate headline portrait or `BMP_` `2004`/`2002`/`2001`/`2000`
///   resized to `16×16` / `32×32`.
/// - Object (`kind != 2`, `0x4cc3b9`): lead definition's `CATALOG_STRINGS` word
///   plus `2000` (Medium) / `4000` (Near), falling back to the catalog thumbnail
///   `BMP_ catalog_id` (keying its `(0, 0)` background color transparent, `0x4e5d3b`)
///   or rendering the lead `DGRP` onto a transparent canvas.
pub(super) fn headline_picture_from_iff(
    iff: &Iff,
    chunk_id: u16,
    kind: u16,
    zoom: Zoom,
) -> Option<Image> {
    let target = match zoom {
        Zoom::Medium => 16usize,
        Zoom::Near => 32usize,
        Zoom::Far => return None,
    };
    if kind == 2 {
        let primary = if zoom == Zoom::Medium { 2005 } else { 2006 };
        if let Some(img) = decode_bmp_565(iff, primary) {
            return Some(img);
        }
        let alternate = if zoom == Zoom::Medium { 2006 } else { 2005 };
        for fallback_id in [alternate, 2004, 2002, 2001, 2000] {
            if let Some(img) = decode_bmp_565(iff, fallback_id) {
                // Multi-cell character portrait strips pack square cells side-by-side.
                let cell_w = if img.width > img.height && img.width.is_multiple_of(img.height) {
                    img.height
                } else {
                    img.width
                };
                return Some(resize_rgba_square(
                    &img.rgba, img.width, cell_w, img.height, target,
                ));
            }
        }
        return None;
    }

    let objd = iff.get(b"OBJD", chunk_id)?;
    let data = iff.data(objd);
    let word = |d: &[u8], n: usize| {
        d.get(n * 2..n * 2 + 2)
            .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
    };
    let group = word(data, GROUP);
    let lead_data = if group == 0 {
        data
    } else {
        let order = iff.resource_order(b"OBJD").ok()?;
        let lead = order.into_iter().find(|c| {
            let d = iff.data(c);
            word(d, GROUP) == group && word(d, GROUP_PLACE) == -1
        })?;
        iff.data(lead)
    };
    let catalog_id = word(lead_data, CATALOG_STRINGS);
    let offset = if zoom == Zoom::Medium { 2000 } else { 4000 };
    if let Ok(bmp_id) = u16::try_from(i32::from(catalog_id) + offset)
        && let Some(img) = decode_bmp_565(iff, bmp_id)
    {
        return Some(img);
    }
    // Fallback 1: catalog thumbnail `BMP_ catalog_id` (left half if two-cell strip),
    // keying out the `(0, 0)` corner color (`0x4e5d3b`) so the balloon backdrop shows.
    if let Ok(cat_bmp_id) = u16::try_from(catalog_id)
        && let Some(mut img) = decode_bmp_565(iff, cat_bmp_id)
    {
        let key_rgb = [img.rgba[0], img.rgba[1], img.rgba[2]];
        for px in img.rgba.as_chunks_mut::<4>().0 {
            if px[0] == key_rgb[0] && px[1] == key_rgb[1] && px[2] == key_rgb[2] {
                px[3] = 0;
            }
        }
        let cell_w = if img.width == img.height * 2 {
            img.height
        } else {
            img.width
        };
        return Some(resize_rgba_square(
            &img.rgba, img.width, cell_w, img.height, target,
        ));
    }
    // Fallback 2: render the lead definition's base DGRP onto a transparent canvas.
    let base_graphic = u16::try_from(word(lead_data, BASE_GRAPHIC)).ok()?;
    let graphics_count = word(lead_data, GRAPHICS_COUNT);
    if graphics_count > 0 {
        let default_dir = word(lead_data, DEFAULT_DIRECTION);
        return render_dgrp_headline_fallback(iff, base_graphic, default_dir, zoom, target);
    }
    None
}
