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
    /// color-key transparency). A first miss re-reads the file once, so a
    /// `BMP_` written before it is found; then the miss is kept until
    /// [`Assets::set_headline_picture`] supplies one. A file that cannot be
    /// read keeps no miss, so it is tried again.
    pub fn headline_picture(&mut self, guid: u32, zoom: Zoom) -> Option<&Image> {
        if zoom == Zoom::Far {
            return None;
        }
        let key = (guid, zoom);
        if !self.headline_pictures.contains_key(&key) && !self.headline_misses.contains(&key) {
            // Some(picture or none) when settled: no object, or its file
            // was read. None when the file could not be read, which is tried
            // again next time, as the lot's reads are.
            let decoded = match self
                .catalog
                .object(guid)
                .map(|e| (e.resource, e.chunk, e.kind))
            {
                None => Some(None),
                Some((resource, chunk, kind)) => self.read_headline(resource, chunk, kind, zoom),
            };
            // A miss from a file that was read is kept, so an object with no
            // picture (no exact view at this zoom, say) is not re-read every
            // frame.
            match decoded {
                Some(Some(img)) => {
                    self.headline_pictures.insert(key, img);
                }
                Some(None) => {
                    self.headline_misses.insert(key);
                }
                None => {}
            }
        }
        self.headline_pictures.get(&key)
    }

    /// The headline picture of definition `chunk` (of type `kind`) in file
    /// `resource` at `zoom`, or none, once the file is read; None when it
    /// cannot be. A miss evicts the cached file and reads it once more, so
    /// a newly written `BMP_` is found at once.
    fn read_headline(
        &mut self,
        resource: usize,
        chunk: u16,
        kind: u16,
        zoom: Zoom,
    ) -> Option<Option<Image>> {
        if let Some(iff) = self.file(resource)
            && let Some(img) = headline_picture_from_iff(iff, chunk, kind, zoom)
        {
            return Some(Some(img));
        }
        self.files.remove(&resource);
        let iff = self.file(resource)?;
        Some(headline_picture_from_iff(iff, chunk, kind, zoom))
    }
}

/// OBJD word indices used for kind-7 headline picture resolution and fallback
/// (`0x4cc3b9..0x4cc509`).
pub(super) const BASE_GRAPHIC: usize = 3;
pub(super) const GRAPHICS_COUNT: usize = 4;
pub(super) const CATALOG_STRINGS: usize = 0x52 / 2;
pub(super) const DEFAULT_DIRECTION: usize = 0x7a / 2;
/// The graphic a preview draws (OBJD word 75, byte 0x96, 0x457569).
pub(super) const PREVIEW_GRAPHIC: usize = 0x96 / 2;

/// The `DGRP` a preview of a definition whose words `word` gives draws for
/// `graphic` (0x438954..0x43896d): a graphic at or past the count (word
/// 4, signed) wraps to 0; then 0x45764f picks it from the groups word 3
/// to word 3 plus word 4 less one in signed 16 bits (none when the last
/// is below the first), and a negative or past-the-end graphic has none.
pub(super) fn preview_group(word: impl Fn(usize) -> i16, graphic: i16) -> Option<u16> {
    let count = word(GRAPHICS_COUNT);
    let graphic = if graphic >= count { 0 } else { graphic };
    let first = word(BASE_GRAPHIC);
    let last = first.wrapping_add(count).wrapping_sub(1);
    let groups = i32::from(last) - i32::from(first) + 1;
    (0..groups)
        .contains(&i32::from(graphic))
        .then(|| (i32::from(first) + i32::from(graphic)) as i16 as u16)
}

/// The facing a preview draws at (0x4385b7..0x4385c9): the default
/// direction plus 4, remainder 8 by `idiv`, so -5 gives -1.
pub(super) fn preview_facing(default_dir: i16) -> i32 {
    (i32::from(default_dir) + 4) % 8
}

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

/// Renders an object's `DGRP` `group` into a square `target x target` RGBA
/// image with transparent background (`alpha = 0`) for kind-7 headline
/// fallback when the object's own pictures are absent (`0x4cc478..0x4cc509`
/// → `0x4e5cff` → `0x4384c8`). The view is the one 0x407847 finds: the
/// first at the zoom holding bit `1 << (facing & 31)` of the preview facing
/// ([`preview_facing`]), a 16-bit group's direction byte sign-extended
/// (0x40794e); with none, nothing is drawn.
///
/// The parts draw as the preview draws one tile (0x43878f): each raised
/// by its z times `2 << zoom` (0x438ae4) and, as every part shares the
/// tile's anchor, kept where it is nearer by its depth bytes alone
/// ([`crate::depth::sprite_byte_depths`]: an `SPR#` companion's byte 255
/// is not drawn, 0x4ca62e, and an SPR2's lies at the anchor, 0x4bbbc9) or
/// at the anchor when it has none, a tie going to the later part. A
/// colour-only `SPR#` part (0x4c27c6) neither tests nor writes depth. A
/// translucent pixel blends over a drawn one through the 5-6-5 table
/// (0x4bbc04) and keeps its alpha over nothing. A z whose rise is not a
/// 32-bit whole number ([`crate::depth::sprite_rise`]) gives no picture.
///
/// Every part shares one anchor, so the depths here stay within the
/// table's range, and the 16-bit depth plane the original keeps orders
/// them as these 32-bit ones do.
pub(super) fn render_dgrp_headline_fallback(
    iff: &Iff,
    group: u16,
    default_dir: i16,
    zoom: Zoom,
    target: usize,
) -> Option<Image> {
    let chunk = iff.get(b"DGRP", group)?;
    let dgrp = DrawGroup::load(iff.data(chunk)).ok()?;
    let bit = 1u32 << (preview_facing(default_dir) as u32 & 31);
    let directions = |direction: u32| {
        if dgrp.version < 20003 {
            direction as u8 as i8 as i32 as u32
        } else {
            direction
        }
    };
    let zoom_level = zoom.level();
    let view = dgrp
        .views
        .iter()
        .find(|v| directions(v.direction) & bit != 0 && v.zoom == zoom_level)?;
    let mut palettes = BTreeMap::new();
    let parts = view_parts(iff, view, &mut palettes);
    if parts.is_empty() {
        return None;
    }
    // Each part's rectangle, once, in i64: the bounds and the compositing
    // below use the same corners, so no corner can saturate in one and not
    // the other.
    // A z whose rise is not a 32-bit whole number gives no picture.
    let rects: Vec<(&Part, i64, i64)> = parts
        .iter()
        .map(|part| {
            let rise = crate::depth::sprite_rise(part.object[2], zoom_level)?;
            let x0 = i64::from(part.offset[0]);
            let y0 = i64::from(part.offset[1]) - part.image.height as i64 - i64::from(rise);
            Some((part, x0, y0))
        })
        .collect::<Option<_>>()?;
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
    let mut depth = vec![i32::MAX; side * side];
    let bytes = crate::depth::sprite_byte_depths();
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
                let at = (y0 + py) * side + (x0 + px);
                // An SPR# companion's byte 255 is already transparent; an
                // SPR2's reads entry 255 past the table (0x4bbbc9), which is
                // 0: the anchor.
                let pixel_depth = match &part.image.depth {
                    _ if part.legacy_no_depth => None,
                    Some(bytes_of) => {
                        let b = usize::from(bytes_of.get(src / 4).copied().unwrap_or(255));
                        Some(bytes.get(b).copied().unwrap_or(0))
                    }
                    None => Some(0),
                };
                if let Some(d) = pixel_depth {
                    if d > depth[at] {
                        continue;
                    }
                    depth[at] = d;
                }
                let dst = at * 4;
                let rgb = [
                    part.image.rgba[src],
                    part.image.rgba[src + 1],
                    part.image.rgba[src + 2],
                ];
                let alpha = part.image.rgba[src + 3];
                let under = canvas[dst + 3];
                if alpha < 255 && under == 255 {
                    // Over a drawn pixel, the 5-6-5 blend table (0x4bbc04).
                    let below = [canvas[dst], canvas[dst + 1], canvas[dst + 2]];
                    let q = crate::canvas::blend565(rgb, below, alpha);
                    canvas[dst..dst + 3].copy_from_slice(&q);
                } else {
                    // Over nothing it keeps its alpha (straight), as the
                    // original's key colour under it is not modelled.
                    let (a, da) = (u32::from(alpha), u32::from(under));
                    let out = a + da * (255 - a) / 255;
                    let q = crate::canvas::quantize565(rgb);
                    for c in 0..3 {
                        canvas[dst + c] = ((u32::from(q[c]) * a
                            + u32::from(canvas[dst + c]) * da * (255 - a) / 255)
                            / out) as u8;
                    }
                    canvas[dst + 3] = out as u8;
                }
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
/// - Object (`kind != 2`, `0x4cc3b9`): none unless the lead definition has
///   graphics (`0x457588`: a group or a graphics count). Its `BMP_`
///   `catalog_id + 2000` (Medium) and `catalog_id + 4000` (Near) are kept
///   only when both are there (`0x4cc44f..0x4cc493`); otherwise both are
///   drawn from the lead's preview graphic (OBJD word 75, `0x457569`) by
///   `0x4cc509` → `0x4e5cff` → `0x4384c8` ([`render_dgrp_headline_fallback`]).
///   The catalog thumbnail is never read.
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
    // 0x4cc3da: no pictures for a definition without graphics.
    if word(lead_data, GROUP) == 0 && word(lead_data, GRAPHICS_COUNT) == 0 {
        return None;
    }
    let catalog_id = i32::from(word(lead_data, CATALOG_STRINGS));
    let own = |offset: i32| {
        u16::try_from(catalog_id + offset)
            .ok()
            .and_then(|id| decode_bmp_565(iff, id))
    };
    if let (Some(medium), Some(near)) = (own(2000), own(4000)) {
        return Some(if zoom == Zoom::Medium { medium } else { near });
    }
    let lead = |n: usize| word(lead_data, n);
    let group = preview_group(lead, word(lead_data, PREVIEW_GRAPHIC))?;
    render_dgrp_headline_fallback(iff, group, word(lead_data, DEFAULT_DIRECTION), zoom, target)
}
