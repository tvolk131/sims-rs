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
                    let set = LegacySpriteSet::load(data, iff.resource_flags(chunk)).ok()?;
                    let left = legacy_spr_frame_left(data, &set, frame)?;
                    let palette = legacy_palette(
                        iff,
                        &set,
                        self.global_palette.as_ref(),
                        &mut self.sprite_palettes,
                    )?;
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
    /// `zoom`: person portrait `BMP_` `2005`/`2006` (`0x4e915d`, none without
    /// it) or object headline bitmaps `BMP_` `(catalog_id + 2000)` /
    /// `(catalog_id + 4000)` (`0x4cc3b9`, as a pair), else the lead drawn on
    /// the opaque white speech template (`0x4e5cff`; see
    /// `headline_picture_from_iff`). A first miss re-reads the file once, so a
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
        let global = self.global_palette.clone();
        let global = global.as_ref();
        if let Some(iff) = self.file(resource)
            && let Some(img) = headline_picture_from_iff(iff, chunk, kind, zoom, global)
        {
            return Some(Some(img));
        }
        self.files.remove(&resource);
        let iff = self.file(resource)?;
        Some(headline_picture_from_iff(iff, chunk, kind, zoom, global))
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

/// The sizes of the two speech-balloon templates 0x4cc4a8 and 0x4cc4cf
/// load (UI bitmaps `0x2328` and `0x2329`), for the medium and near zooms.
/// If either fails to load the original never renders (0x4e5cff is not
/// called); the install's are always there, so they are taken as present.
pub(super) const SPEECH_TEMPLATE_SIZES: [usize; 2] = [16, 32];
/// Every pixel of both templates (`0x2328`, `0x2329`) is white, so this
/// is the colour 0x4e5cff reads from the first template's first pixel and
/// fills the surface with.
pub(super) const SPEECH_TEMPLATE_COLOUR: [u8; 3] = [255, 255, 255];

/// The speech balloon's picture of the lead definition `lead` (its words
/// as bytes) when the object has no `BMP_` pair of its own, `target`
/// pixels square (0x4cc509 → 0x4e5cff), drawn as the original draws it
/// for each template:
///
/// - the 200 by 200 surface is filled with the template's colour
///   ([`SPEECH_TEMPLATE_COLOUR`], 0x4e5dd4) and its depth with `0xffff`
///   (0x4e5df8);
/// - the object is drawn with 0x4384c8(definition, preview graphic, 200,
///   200, &rect, &{0, 0}, 0): the preview graphic (OBJD word 75,
///   0x457569), auto zoom ([`preview::auto_zoom`]; the camera's zoom plays
///   no part, so both sizes come from the same picture), no shadow and no
///   pointer palette ([`preview::render_object_zoom`]), centred;
/// - 0x4e5aee(surface, &target size, 200, rect) shrinks it into the
///   target: [`preview::fit`] with the target as the cell gives the rect
///   and the scale, and 0x4ba778 resizes the rect by it
///   ([`preview::resample`]), which can come out a pixel past the
///   target; 0x4e5ed1 blits that into the template at its top left,
///   clipped.
///
/// The template is never colour-keyed (0x49b994 tests the key only when
/// bit 1 of `[bmp+0x28]` is set, which only SetColorKey sets and these
/// loaders never call), so the picture is opaque throughout and 5-6-5.
/// When nothing is drawn (no view, no sprite, past the budget) the rect
/// stays empty, 0x4e5aee returns null, and the template stays solid
/// white. `global` is the game's global palette
/// ([`decode::legacy_palette`]).
pub(super) fn speech_template_picture(
    iff: &Iff,
    lead: &[u8],
    target: usize,
    global: Option<&Arc<Palette>>,
) -> Image {
    let [r, g, b] = SPEECH_TEMPLATE_COLOUR;
    let mut rgba = [r, g, b, 255].repeat(target * target);
    let graphic = lead
        .get(PREVIEW_GRAPHIC * 2..PREVIEW_GRAPHIC * 2 + 2)
        .map_or(0, |w| i16::from_le_bytes([w[0], w[1]]));
    let shrunk = preview::auto_zoom(|zoom| {
        preview::render_zoom(iff, lead, zoom, graphic, SPEECH_TEMPLATE_COLOUR, global)
    })
    .and_then(|picture| {
        let (surface, x, y) = preview::draw_on_surface(&picture, SPEECH_TEMPLATE_COLOUR);
        let words: Vec<u16> = surface
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| preview::pack565([p[0], p[1], p[2]]))
            .collect();
        let (w, h) = (picture.width as i64, picture.height as i64);
        let (rect, scale) = preview::fit(x, y, w, h, target as i64)?;
        preview::resample(&words, preview::SURFACE, rect, scale)
    });
    if let Some((cell, out_w, out_h)) = shrunk {
        for y in 0..out_h.min(target) {
            for x in 0..out_w.min(target) {
                let word = cell[y * out_w + x];
                let dst = (y * target + x) * 4;
                rgba[dst..dst + 3].copy_from_slice(&rgb565(word));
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

/// A 5-6-5 word as this port shows it, each channel's top bits repeated
/// into its low ones ([`crate::canvas::quantize565`]).
fn rgb565(word: u16) -> [u8; 3] {
    let (r, g, b) = (word >> 11, (word >> 5) & 0x3f, word & 0x1f);
    [
        ((r << 3) | (r >> 2)) as u8,
        ((g << 2) | (g >> 4)) as u8,
        ((b << 3) | (b >> 2)) as u8,
    ]
}

/// Decodes a kind-7 headline picture (`0x4381ff..0x438397`) from `iff`,
/// quantized to 16-bit RGB565 (`0x4ded4a`):
/// - Person (`kind == 2`): `BMP_` `2005` (Medium) / `2006` (Near), the ID
///   0x4e915d maps the zoom to and the only one 0x4e9260 reads. Without
///   it the original renders a 3D portrait (0x4e9223), which `sims-game`
///   supplies, so this is None; no other portrait is tried.
/// - Object (`kind != 2`, `0x4cc3b9`): none unless the lead definition has
///   graphics (`0x457588`: a group or a graphics count). Its `BMP_`
///   `catalog_id + 2000` (Medium) and `catalog_id + 4000` (Near) are kept
///   only when both are there (`0x4cc44f..0x4cc493`); otherwise both are
///   drawn from the lead by `0x4cc509` → `0x4e5cff` → `0x4384c8`
///   ([`speech_template_picture`]): opaque, white where the object is not,
///   and solid white when nothing draws. The catalog thumbnail is never
///   read. Global 0x6f2a3c would force this path too, but its only writer
///   (0x4ef265) is behind a developer command-line switch, so it is dead
///   and not modelled.
pub(super) fn headline_picture_from_iff(
    iff: &Iff,
    chunk_id: u16,
    kind: u16,
    zoom: Zoom,
    global: Option<&Arc<Palette>>,
) -> Option<Image> {
    let target = match zoom {
        Zoom::Medium => SPEECH_TEMPLATE_SIZES[0],
        Zoom::Near => SPEECH_TEMPLATE_SIZES[1],
        Zoom::Far => return None,
    };
    if kind == 2 {
        return decode_bmp_565(iff, if zoom == Zoom::Medium { 2005 } else { 2006 });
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
    Some(speech_template_picture(iff, lead_data, target, global))
}
