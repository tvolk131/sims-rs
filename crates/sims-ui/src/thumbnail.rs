//! Objects' catalog pictures (thumbnails), as the action queue shows them.
//!
//! **What the original does** (read from its code):
//!
//! - **Which objects have one** (0x4cd830 to 0x4cd8a6): when an object
//!   file is read, each definition gets a catalog item (0x4cbd44, kept at
//!   definition +0x84, 0x457edf), except a tile of a multi-tile object
//!   that is not its lead (0x4575b8) and a person (type 2, 0x4575d2). The
//!   definition needs graphics (0x457588: a master ID or a graphics
//!   count) or an interaction table with entries (0x4575a1, 0x457cb0):
//!   the `TTAB` named by the definition's word at byte 0x0e (0x45726a;
//!   -1 takes the lead's, other negative numbers none), looked up in the
//!   definition's own file and then in its semi-global file (0x4569a3),
//!   with entries when its word +4 is not 0, which is taken here as the
//!   table's count not being 0.
//! - **Whose item an object shows** (0x45728d, 0x43ae0a): its own, or for
//!   a tile of a multi-tile object, the item of the first definition in
//!   the same file with the same master ID and sub-index -1 (0x43adf7).
//!   None found, no item.
//! - **The thumbnail** (0x4cbdc3): the item's file's `BMP_` whose ID is
//!   the definition's catalog strings ID (word at byte 0x52). For a
//!   definition with graphics, it is kept only if it is 74 by 37: two 37
//!   by 37 cells, the object on the catalog's normal background and on
//!   its highlighted one. Global 0x6f2a3c (0 in our capture) would drop
//!   it. With no thumbnail kept, a definition with graphics gets one
//!   rendered (0x4cbf90, 0x4e57a6; see [`rendered`]): the object drawn on
//!   each of the template's first two cells' centre colours (0x4cbfee),
//!   cropped to a square around it and shrunk to 37 by 37, side by side.
//! - **The icon** (0x4ccaa0): a 45 by 45 picture, the first cell of
//!   `kCatalogTemplate` (`CPanel/Catalog/ThumbTemplate.bmp`, four 45 by 45
//!   cells, loaded by 0x4ccfb0), then the thumbnail over it, its left
//!   half when it is wider than 45, centred (rounding toward zero). An
//!   item with no thumbnail leaves the template alone, and the queue
//!   shows that.
//!
//! **Unverified:** that word +4 of the table 0x457cb0 finds is its
//! entries (an empty table's is taken to be 0). No capture shows a queue
//! icon.

use crate::art::Art;
use crate::{Error, Result};
use sims_content::{Catalog, Index};
use sims_formats::bitmap::{self, Image};
use sims_formats::iff::Iff;
use sims_formats::sprite::{DrawGroup, DrawView, Frame, LegacySpriteSet, SpriteSet};
use std::collections::BTreeMap;

/// `kCatalogTemplate` (`UIGraphics/Res_CPanel.h`).
pub const TEMPLATE: i32 = 4300;

/// Every resource a thumbnail's icon draws, for [`Art::load`].
pub const RESOURCES: [i32; 1] = [TEMPLATE];

/// The size the icon is made at, and the template's cell size.
pub const SIZE: u32 = 45;

/// The size of a kept thumbnail of a definition with graphics.
pub const THUMBNAIL: [u32; 2] = [74, 37];

/// The side of a dialog's picture of an object that is not a person
/// (0x436408..0x436533): the icon rectangle is 120 by 120, where a
/// person's portrait is 45 by 45 (0x4363e8).
pub const DIALOG_PICTURE: u32 = 120;

/// The colour a dialog's object picture is filled with before the object
/// is drawn (0x436500: global 0x6f2aa4, RGB 0, 0, 0x52, which is 565
/// colour 0x000a).
pub const DIALOG_PICTURE_FILL: [u8; 3] = crate::hud::rgb565(0x000a);

/// Definition words, by byte offset into an `OBJD`.
const BASE_GRAPHIC: usize = 0x06;
const GRAPHICS: usize = 0x08;
const TABLE: usize = 0x0e;
const KIND: usize = 0x12;
const MASTER: usize = 0x14;
const SUB_INDEX: usize = 0x16;
const CATALOG_STRINGS: usize = 0x52;
const DEFAULT_DIRECTION: usize = 0x7a;
/// The shadow word (OBJD word 57): -1 is no shadow (0x4573e7).
const SHADOW: usize = 0x72;
/// The graphic a preview draws (OBJD word 75, 0x457569).
const PREVIEW_GRAPHIC: usize = 0x96;
/// The byte whose bit 0 keeps a rendered thumbnail's shadow off (0x457574).
const PREVIEW_FLAGS: usize = 0x98;
/// A person's type.
const PERSON: i16 = 2;
/// Maximum isometric balloon picture side to guard against malformed sprites.
const MAX_PICTURE_SIDE: i64 = 2048;
/// The most sprite pixels one picture decodes, all its layers together, so
/// a malformed file that repeats a large frame cannot exhaust memory.
const MAX_DECODED_PIXELS: u64 = 4 * 1024 * 1024;
/// The most sprites one picture draws, all its tiles together, for the
/// same reason: each keeps its own decoded frame.
const MAX_LAYERS: usize = 4096;

/// An object type's catalog item, as far as the queue uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The thumbnail kept, if any.
    pub thumbnail: Option<Image>,
}

/// The catalog items and rendered isometric help-balloon pictures of object
/// types, read once each, by GUID.
#[derive(Debug, Clone, Default)]
pub struct Thumbnails {
    items: BTreeMap<u32, Option<Item>>,
    /// The backgrounds a rendered thumbnail is drawn on (0x4cbfee): the
    /// centre pixels of the template's first two cells. Transparent when
    /// the template is not loaded.
    backgrounds: [[u8; 4]; 2],
    /// Isometric sprites for help-balloon object slots (`0x4e5306 -> 0x4384c8`),
    /// indexed `[zoom 1 (far), zoom 2 (medium), zoom 3 (near)]`.
    balloon_pictures: BTreeMap<u32, Option<[Option<Image>; 3]>>,
    /// The same for dialog pictures (`0x4e52e4`), which draw the preview
    /// graphic where a balloon draws graphic 0.
    dialog_previews: BTreeMap<u32, Option<[Option<Image>; 3]>>,
}

impl Thumbnails {
    /// No items yet, rendering missing thumbnails on `art`'s template
    /// colours (0x4cbfee: the pixel at the middle of cells 0 and 1).
    pub fn with_template(art: &Art) -> Self {
        let centre = SIZE / 2;
        let background = |cell: u32| {
            art.cell(TEMPLATE, 4, cell)
                .and_then(|image| image.pixel(centre, centre))
                .unwrap_or([0; 4])
        };
        Self {
            backgrounds: [background(0), background(1)],
            ..Self::default()
        }
    }

    /// Reads the catalog item `guid`'s objects show, if it was not read.
    /// A type with no file, no definition or no item has none. A file
    /// that cannot be read is an error, and the type is kept with no
    /// item; a thumbnail that does not decode is an error too, but the
    /// item is kept, without its thumbnail, as when it has none. Either
    /// way the type is not read again.
    pub fn read(&mut self, index: &Index, catalog: &Catalog, guid: u32) -> Result<()> {
        if self.items.contains_key(&guid) {
            return Ok(());
        }
        match item(index, catalog, guid, self.backgrounds) {
            Ok((item, problem)) => {
                self.items.insert(guid, item);
                problem.map_or(Ok(()), Err)
            }
            Err(e) => {
                self.items.insert(guid, None);
                Err(e)
            }
        }
    }

    /// Renders and caches the isometric balloon pictures (zooms 1..=3) for
    /// `guid` (`0x51068b -> 0x4e5306 -> 0x4384c8`), if not already cached.
    /// A balloon's picture record keeps graphic 0 (`0x51035b` passes 0 to
    /// `0x51023e`, read back from `+0x34` at `0x510687`).
    pub fn read_balloon(&mut self, index: &Index, catalog: &Catalog, guid: u32) -> Result<()> {
        read_pictures(&mut self.balloon_pictures, index, catalog, guid, |_| 0)
    }

    /// Renders and caches the isometric pictures (zooms 1..=3) a dialog
    /// draws for `guid` (`0x4e52e4 -> 0x4e5306 -> 0x4384c8`), with the
    /// definition's preview graphic (`0x457569`), if not already cached.
    pub fn read_dialog_preview(
        &mut self,
        index: &Index,
        catalog: &Catalog,
        guid: u32,
    ) -> Result<()> {
        read_pictures(
            &mut self.dialog_previews,
            index,
            catalog,
            guid,
            preview_graphic,
        )
    }

    /// Sets `guid`'s item, as tests and hosts with their own art do.
    pub fn insert(&mut self, guid: u32, item: Option<Item>) {
        self.items.insert(guid, item);
    }

    /// Sets `guid`'s rendered isometric balloon pictures `[zoom 1, zoom 2, zoom 3]`,
    /// for synthetic tests.
    pub fn insert_balloon(&mut self, guid: u32, pictures: Option<[Option<Image>; 3]>) {
        self.balloon_pictures.insert(guid, pictures);
    }

    /// Sets `guid`'s rendered dialog pictures `[zoom 1, zoom 2, zoom 3]`,
    /// for synthetic tests.
    pub fn insert_dialog_preview(&mut self, guid: u32, pictures: Option<[Option<Image>; 3]>) {
        self.dialog_previews.insert(guid, pictures);
    }

    /// `guid`'s item, if it was read and there is one.
    pub fn item(&self, guid: u32) -> Option<&Item> {
        self.items.get(&guid)?.as_ref()
    }

    /// The isometric picture of `guid` chosen for a balloon slot of size
    /// `(slot_width, slot_height)` (`0x4384c8`):
    /// - when `zoom` is `Some(z)` (`1..=3`), uses zoom `z` directly
    ///   (`0x4385cf..0x438659`, e.g. Hunger right-slot override `2` from
    ///   `0x6f3994`/`0x6f3914`);
    /// - otherwise tries zooms `3`, `2`, `1` in order and takes the first
    ///   whose horizontal and vertical half-margins are each at least `3`
    ///   pixels, falling back to zoom `1` (`0x438660..0x438702`).
    pub fn balloon_picture(
        &self,
        guid: u32,
        zoom: Option<u32>,
        slot_width: i32,
        slot_height: i32,
    ) -> Option<&Image> {
        let zooms = self.balloon_pictures.get(&guid)?.as_ref()?;
        fitted(zooms, zoom, slot_width, slot_height)
    }

    /// A dialog's picture of `guid`'s objects, for one that is not a person
    /// (0x436408..0x436533), once [`Thumbnails::read`] and
    /// [`Thumbnails::read_dialog_preview`] have read the type:
    ///
    /// - None when the type has no catalog item (definition +0x84 null).
    /// - Otherwise 120 by 120 ([`DIALOG_PICTURE`]), filled with
    ///   [`DIALOG_PICTURE_FILL`] (0x4364f2..0x436506), and the object drawn
    ///   by 0x4e52e4 through 0x4384c8 with no forced zoom and no mode, so
    ///   without its shadow: the nearest zoom leaving at least 3 pixels each
    ///   side, else the far one, centred with halves rounding toward zero
    ///   (as [`Thumbnails::balloon_picture`] fits), clipped to the square. A type
    ///   with no picture leaves the fill alone.
    ///
    /// The surface itself is 125 by 127 (0x4364b6); only its 120 by 120
    /// corner is shown.
    pub fn dialog_picture(&self, guid: u32) -> Option<Image> {
        self.item(guid)?;
        let side = DIALOG_PICTURE;
        let [r, g, b] = DIALOG_PICTURE_FILL;
        let mut rgba = [r, g, b, 255].repeat((side * side) as usize);
        let side = i64::from(side);
        let picture = self
            .dialog_previews
            .get(&guid)
            .and_then(Option::as_ref)
            .and_then(|zooms| fitted(zooms, None, side as i32, side as i32));
        if let Some(picture) = picture {
            let (w, h) = (i64::from(picture.width), i64::from(picture.height));
            let (left, top) = ((side - w) / 2, (side - h) / 2);
            for py in 0..h {
                for px in 0..w {
                    let (x, y) = (left + px, top + py);
                    if !(0..side).contains(&x) || !(0..side).contains(&y) {
                        continue;
                    }
                    let Some(src) = picture.pixel(px as u32, py as u32) else {
                        continue;
                    };
                    let at = ((y * side + x) * 4) as usize;
                    let a = u32::from(src[3]);
                    for c in 0..3 {
                        rgba[at + c] =
                            ((u32::from(src[c]) * a + u32::from(rgba[at + c]) * (255 - a) + 127)
                                / 255) as u8;
                    }
                }
            }
        }
        Some(Image {
            width: DIALOG_PICTURE,
            height: DIALOG_PICTURE,
            rgba,
        })
    }

    /// The 45 by 45 picture of `guid`'s objects (0x4ccaa0), or None when
    /// they have no catalog item (or it was not read), or the template is
    /// not loaded.
    pub fn icon(&self, art: &Art, guid: u32) -> Option<Image> {
        let item = self.item(guid)?;
        let mut icon = art.cell(TEMPLATE, 4, 0)?;
        if let Some(thumbnail) = &item.thumbnail {
            paste(&mut icon, thumbnail);
        }
        Some(icon)
    }
}

/// The picture of `zooms` 0x4384c8 fits into a `width` by `height` slot:
/// - when `zoom` is `Some(z)` (`1..=3`), zoom `z` (`0x4385cf..0x438659`);
/// - otherwise the first of zooms `3`, `2`, `1` whose horizontal and
///   vertical half-margins are each at least `3` pixels, falling back to
///   zoom `1` (`0x438660..0x438702`).
fn fitted(
    zooms: &[Option<Image>; 3],
    zoom: Option<u32>,
    width: i32,
    height: i32,
) -> Option<&Image> {
    if let Some(z) = zoom {
        return (1..=3)
            .contains(&z)
            .then(|| zooms[(z - 1) as usize].as_ref())
            .flatten();
    }
    for z in [3usize, 2, 1] {
        if let Some(image) = &zooms[z - 1] {
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height).unwrap_or(0);
            if (width - w) / 2 >= 3 && (height - h) / 2 >= 3 {
                return Some(image);
            }
        }
    }
    zooms[0].as_ref()
}

/// Reads `guid`'s pictures into `cache` once, drawing the graphic
/// `graphic` picks from its definition; a file that cannot be read is an
/// error and caches none.
fn read_pictures(
    cache: &mut BTreeMap<u32, Option<[Option<Image>; 3]>>,
    index: &Index,
    catalog: &Catalog,
    guid: u32,
    graphic: fn(&[u8]) -> i32,
) -> Result<()> {
    if cache.contains_key(&guid) {
        return Ok(());
    }
    match object_pictures(index, catalog, guid, graphic) {
        Ok(pictures) => {
            cache.insert(guid, pictures);
            Ok(())
        }
        Err(e) => {
            cache.insert(guid, None);
            Err(e)
        }
    }
}

/// Puts `thumbnail` over `icon` as 0x4ccaa0 blits it: its left half when
/// it is wider than the icon, centred, offsets rounding toward zero.
fn paste(icon: &mut Image, thumbnail: &Image) {
    let size = i64::from(SIZE);
    let width = i64::from(thumbnail.width);
    let width = if width > size { width / 2 } else { width };
    let height = i64::from(thumbnail.height);
    let left = (size - width) / 2;
    let top = (size - height) / 2;
    for y in 0..height {
        for x in 0..width {
            let (tx, ty) = (left + x, top + y);
            if !(0..i64::from(icon.width)).contains(&tx)
                || !(0..i64::from(icon.height)).contains(&ty)
            {
                continue;
            }
            let (Ok(sx), Ok(sy), Ok(tx), Ok(ty)) = (
                u32::try_from(x),
                u32::try_from(y),
                usize::try_from(tx),
                usize::try_from(ty),
            ) else {
                continue;
            };
            let Some(pixel) = thumbnail.pixel(sx, sy) else {
                continue;
            };
            let at = (ty * icon.width as usize + tx) * 4;
            if let Some(target) = icon.rgba.get_mut(at..at + 4) {
                target.copy_from_slice(&pixel);
            }
        }
    }
}

/// The catalog item `guid`'s objects show (see the module's notes), and
/// the error its thumbnail gave if it did not decode.
fn item(
    index: &Index,
    catalog: &Catalog,
    guid: u32,
    backgrounds: [[u8; 4]; 2],
) -> Result<(Option<Item>, Option<Error>)> {
    let Some(object) = catalog.object(guid) else {
        return Ok((None, None));
    };
    let read = |resource: usize| -> Result<Option<Iff>> {
        let Some(resource) = index.resources.get(resource) else {
            return Ok(None);
        };
        let bytes = resource.read().map_err(Error::Content)?;
        Iff::parse(bytes).map(Some).map_err(Error::Format)
    };
    let Some(iff) = read(object.resource)? else {
        return Ok((None, None));
    };
    let Some(definition) = iff.get(b"OBJD", object.chunk).map(|c| iff.data(c)) else {
        return Ok((None, None));
    };
    let Some(lead) = lead(&iff, definition) else {
        return Ok((None, None));
    };
    if word(lead, KIND) == Some(PERSON) {
        return Ok((None, None));
    }
    let graphics = word(lead, MASTER).unwrap_or(0) != 0 || word(lead, GRAPHICS).unwrap_or(0) != 0;
    if !graphics {
        // The semi-global file is read only when the table is not in the
        // definition's own.
        let semi = match table(lead) {
            Some(id) if iff.get(b"TTAB", id).is_none() => {
                match catalog
                    .semi_globals
                    .get(&object.resource)
                    .copied()
                    .flatten()
                {
                    Some(resource) => read(resource)?,
                    None => None,
                }
            }
            _ => None,
        };
        if !interactions(&iff, semi.as_ref(), lead) {
            return Ok((None, None));
        }
    }
    let (mut thumbnail, problem) = thumbnail(&iff, lead, graphics);
    if thumbnail.is_none() && graphics {
        thumbnail = rendered(&iff, lead, backgrounds);
    }
    Ok((Some(Item { thumbnail }), problem))
}

/// The thumbnail kept for `definition`'s item (0x4cbdc3), and the error
/// its `BMP_` gave if it did not decode, which keeps none.
fn thumbnail(iff: &Iff, definition: &[u8], graphics: bool) -> (Option<Image>, Option<Error>) {
    let id = word(definition, CATALOG_STRINGS).unwrap_or(0) as u16;
    match iff.get(b"BMP_", id).map(|c| bitmap::bmp(iff.data(c))) {
        Some(Ok(image)) => {
            let kept = !graphics || [image.width, image.height] == THUMBNAIL;
            (kept.then_some(image), None)
        }
        Some(Err(e)) => (None, Some(Error::Format(e))),
        None => (None, None),
    }
}

/// The side of the square surface 0x4e57a6 draws an object on (`0xc8`).
const SURFACE: i64 = 200;

/// The thumbnail 0x4e57a6 renders for a definition with graphics and no
/// kept `BMP_` (0x4cbf90), one 37 by 37 cell per background:
///
/// - 0x4cbfcf: the cell is the template's cell size less 8.
/// - 0x4e58c4, 0x4e589b: the object's preview graphic (OBJD word 75,
///   [`preview_graphic`]) with the shadow flag on unless bit 0 of the
///   definition's byte 0x98 is set ([`casts_shadow`]), which grows each
///   shadowed tile's measured rectangle by its floor diamond.
/// - 0x438660..0x438702: the object at the nearest zoom whose picture
///   leaves at least 3 pixels each side in the 200 by 200 surface, else
///   the far zoom, centred (halves rounding toward zero).
/// - 0x4e5aee: the picture's rectangle grown to the cell's size where it
///   is smaller, then squared by growing its short side about its centre
///   (an odd extra pixel to the right or bottom), clipped to the surface
///   (its right and bottom to 199), and shrunk by `37 / width`, never
///   enlarged (`0x666748` = 1.0), through 0x4ba778.
/// - 0x4cc0eb: the two results side by side, the second at the first's
///   width.
///
/// **Unverified:** 0x4ba778's filter, taken here as an exact area
/// average ([`area_sample`]); its output size, taken as the nearest whole
/// pixel (it floors through 0x636b98 and adds 0.5); and the flag 0x4e5886 passes for the second
/// cell (0x4384c8 `[ebp-0x67]`), taken as changing nothing but the
/// background. The shadow tile 0x4389ec..0x438a76 draws into the
/// diamond (a floor mask through the lighting's tables) is not drawn: the
/// diamond stays transparent here.
fn rendered(iff: &Iff, definition: &[u8], backgrounds: [[u8; 4]; 2]) -> Option<Image> {
    let fits = |image: &Image| {
        (SURFACE - i64::from(image.width)) / 2 >= 3 && (SURFACE - i64::from(image.height)) / 2 >= 3
    };
    let graphic = preview_graphic(definition);
    let shadow = casts_shadow(definition);
    let render = |zoom| render_object_zoom(iff, definition, zoom, graphic, shadow);
    let picture = [3, 2]
        .into_iter()
        .filter_map(render)
        .find(fits)
        .or_else(|| render(1))?;
    let (w, h) = (i64::from(picture.width), i64::from(picture.height));
    let (x, y) = ((SURFACE - w) / 2, (SURFACE - h) / 2);
    let (rect, [out_w, out_h]) = fit(x, y, w, h)?;
    let width = usize::try_from(out_w * 2).ok()?;
    let cell_w = usize::try_from(out_w).ok()? * 4;
    let mut rgba = vec![0u8; width * usize::try_from(out_h).ok()? * 4];
    for (i, background) in backgrounds.into_iter().enumerate() {
        let surface = draw_on_surface(&picture, x, y, background);
        let cell = area_sample(&surface, SURFACE, rect, [out_w, out_h]);
        for (row, line) in cell.chunks_exact(cell_w).enumerate() {
            let at = (row * width) * 4 + i * cell_w;
            rgba[at..at + cell_w].copy_from_slice(line);
        }
    }
    Some(Image {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(out_h).ok()?,
        rgba,
    })
}

/// `rect` of the RGBA `surface` (`stride` pixels wide) averaged by area
/// into `out_w` by `out_h` pixels, colour weighted by alpha. Footprints
/// come from the whole sizes, not a rounded scale: counting in units of
/// one output-size part of a source pixel, output pixel `o` spans
/// `[o·src, (o+1)·src)` and source pixel `s` spans `[s·out, (s+1)·out)`,
/// so every weight is a whole number. Halves round up, as 0x636b98's
/// floor of the value plus 0.5 does.
fn area_sample(
    surface: &[u8],
    stride: i64,
    [left, top, right, bottom]: [i64; 4],
    [out_w, out_h]: [i64; 2],
) -> Vec<u8> {
    let (src_w, src_h) = (right - left, bottom - top);
    let overlap = |o: i64, s: i64, src: i64, out: i64| {
        ((o + 1) * src).min((s + 1) * out) - (o * src).max(s * out)
    };
    let round = |num: i64, den: i64| ((2 * num + den) / (2 * den)).clamp(0, 255) as u8;
    // Every operand is non-negative.
    let ceil = |num: i64, den: i64| (num + den - 1) / den;
    let mut rgba = vec![0u8; (out_w * out_h * 4) as usize];
    for oy in 0..out_h {
        let rows = oy * src_h / out_h..ceil((oy + 1) * src_h, out_h);
        for ox in 0..out_w {
            let mut sum = [0i64; 4];
            for sy in rows.clone() {
                let cover_y = overlap(oy, sy, src_h, out_h);
                for sx in ox * src_w / out_w..ceil((ox + 1) * src_w, out_w) {
                    let cover = cover_y * overlap(ox, sx, src_w, out_w);
                    let at = (((top + sy) * stride + left + sx) * 4) as usize;
                    let a = i64::from(surface[at + 3]);
                    for c in 0..3 {
                        sum[c] += i64::from(surface[at + c]) * a * cover;
                    }
                    sum[3] += a * cover;
                }
            }
            if sum[3] > 0 {
                let at = ((oy * out_w + ox) * 4) as usize;
                for c in 0..3 {
                    rgba[at + c] = round(sum[c], sum[3]);
                }
                rgba[at + 3] = round(sum[3], src_w * src_h);
            }
        }
    }
    rgba
}

/// The part of the 200 by 200 surface 0x4e5aee shrinks into a cell, for
/// a picture drawn at `(x, y)` with size `w` by `h`, as
/// `[left, top, right, bottom]`, and the size it shrinks to: each side
/// times `37 / width`, never enlarged, to the nearest pixel.
fn fit(x: i64, y: i64, w: i64, h: i64) -> Option<([i64; 4], [i64; 2])> {
    let cell = i64::from(SIZE) - 8;
    let [mut left, mut top, mut right, mut bottom] = [x, y, x + w, y + h];
    // 0x4e5b05..0x4e5bb8: grow a side shorter than the cell to the cell.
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
    // 0x4e5bbb..0x4e5bf9: square it.
    let excess = (right - left) - (bottom - top);
    let half = excess / 2;
    if excess > 0 {
        top -= half;
        bottom += excess - half;
    } else if excess < 0 {
        left += half;
        right -= excess - half;
    }
    // 0x4e5bfc..0x4e5c21.
    left = left.max(0);
    top = top.max(0);
    right = right.min(SURFACE - 1);
    bottom = bottom.min(SURFACE - 1);
    if left >= right || top >= bottom {
        return None;
    }
    let width = right - left;
    let out = |size: i64| {
        if width > cell {
            ((2 * size * cell + width) / (2 * width)).max(1)
        } else {
            size
        }
    };
    Some(([left, top, right, bottom], [out(width), out(bottom - top)]))
}

/// The 200 by 200 surface filled with `background`, `picture` drawn over
/// it at `(x, y)`.
fn draw_on_surface(picture: &Image, x: i64, y: i64, background: [u8; 4]) -> Vec<u8> {
    let side = SURFACE as usize;
    let mut surface = background.repeat(side * side);
    for py in 0..i64::from(picture.height) {
        for px in 0..i64::from(picture.width) {
            let (sx, sy) = (x + px, y + py);
            if !(0..SURFACE).contains(&sx) || !(0..SURFACE).contains(&sy) {
                continue;
            }
            let Some(src) = picture.pixel(px as u32, py as u32) else {
                continue;
            };
            let at = ((sy * SURFACE + sx) * 4) as usize;
            let a = u32::from(src[3]);
            let da = u32::from(surface[at + 3]);
            let alpha = a + da * (255 - a) / 255;
            if alpha == 0 {
                continue;
            }
            for c in 0..3 {
                surface[at + c] = ((u32::from(src[c]) * a
                    + u32::from(surface[at + c]) * da * (255 - a) / 255)
                    / alpha) as u8;
            }
            surface[at + 3] = alpha as u8;
        }
    }
    surface
}

/// The ID of the interaction table `definition` names (0x45726a): its
/// word at byte 0x0e when that is above 0. Here `definition` is a lead,
/// so -1 (the lead's own) names none either.
fn table(definition: &[u8]) -> Option<u16> {
    word(definition, TABLE)
        .filter(|&id| id > 0)
        .map(|id| id as u16)
}

/// Whether `definition`'s interaction table has entries (0x4575a1): the
/// table it names, from its own file or else the semi-global one
/// (0x457cb0, 0x4569a3), whose count (its first word) is not 0.
fn interactions(iff: &Iff, semi: Option<&Iff>, definition: &[u8]) -> bool {
    let Some(id) = table(definition) else {
        return false;
    };
    let chunk = iff
        .get(b"TTAB", id)
        .map(|c| iff.data(c))
        .or_else(|| semi.and_then(|semi| semi.get(b"TTAB", id).map(|c| semi.data(c))));
    chunk
        .and_then(|data| word(data, 0))
        .is_some_and(|count| count != 0)
}

/// The definition whose item `definition`'s objects show: itself, or for
/// a tile of a multi-tile object, its file's lead tile (0x43ae0a).
fn lead<'a>(iff: &'a Iff, definition: &'a [u8]) -> Option<&'a [u8]> {
    let master = word(definition, MASTER)?;
    if master == 0 {
        return Some(definition);
    }
    iff.all(b"OBJD")
        .map(|chunk| iff.data(chunk))
        .find(|d| word(d, MASTER) == Some(master) && word(d, SUB_INDEX) == Some(-1))
}

fn word(definition: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(
        definition.get(at..at + 2)?.try_into().ok()?,
    ))
}

/// Renders the isometric pictures for `guid` at zooms 1, 2, and 3 with the
/// graphic `graphic` picks from its definition (`0x4e5306 -> 0x4384c8 ->
/// 0x43878f`, multi-tile `0x438bbc`).
fn object_pictures(
    index: &Index,
    catalog: &Catalog,
    guid: u32,
    graphic: fn(&[u8]) -> i32,
) -> Result<Option<[Option<Image>; 3]>> {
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
    // 0x4e5306 passes no mode to 0x4384c8, so no shadow.
    let graphic = graphic(definition);
    let zooms = [1, 2, 3].map(|zoom| render_object_zoom(&iff, definition, zoom, graphic, false));
    if zooms.iter().all(Option::is_none) {
        return Ok(None);
    }
    Ok(Some(zooms))
}

/// The graphic a preview draws (0x457569): OBJD word 75 (byte 0x96),
/// signed. The dialog picture (0x4e52e4), the rendered thumbnail (0x4e58c4)
/// and the headline (0x4e5e58) pass it; a balloon passes 0 (0x51068b).
fn preview_graphic(definition: &[u8]) -> i32 {
    i32::from(word(definition, PREVIEW_GRAPHIC).unwrap_or(0))
}

/// Whether a rendered thumbnail draws `definition`'s shadow (0x457574): bit
/// 0 of the master definition's byte 0x98 clear. `definition` is a lead.
fn casts_shadow(definition: &[u8]) -> bool {
    definition
        .get(PREVIEW_FLAGS)
        .is_none_or(|flags| flags & 1 == 0)
}

/// The facing a preview draws `definition` at (0x4385b7..0x4385c9): its
/// default direction plus 4, remainder 8 by `idiv`, so the sign follows
/// the dividend and -5 gives -1.
fn preview_facing(definition: &[u8]) -> i32 {
    (i32::from(word(definition, DEFAULT_DIRECTION).unwrap_or(0)) + 4) % 8
}

/// The `DGRP` a tile draws for `graphic` (0x438954..0x43896d): a graphic
/// at or past the tile's count (OBJD word 4, signed) wraps to 0; then
/// 0x45764f picks it from the groups 0x45768a lists, the IDs from word 3
/// up to word 3 plus word 4 less one in signed 16 bits (none when the
/// last is below the first), and a negative or past-the-end graphic has
/// none. A first group of 0 is not refused here, unlike the lot's draw
/// (0x43790d).
fn preview_group(definition: &[u8], graphic: i32) -> Option<u16> {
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
fn preview_sprite(iff: &Iff, id: u16, frame: usize) -> Option<(Frame, i32)> {
    if let Some(c) = iff.get(b"SPR#", id) {
        let raw = iff.data(c);
        let frame = LegacySpriteSet::parse(raw)
            .and_then(|set| set.decode(raw, frame, iff))
            .ok()?;
        let left = frame.x;
        return Some((frame, left));
    }
    let raw = iff.data(iff.get(b"SPR2", id)?);
    let frame = SpriteSet::parse(raw)
        .and_then(|set| set.decode(raw, frame, iff))
        .ok()?;
    Some((frame, 0))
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
///   and composites with straight alpha and the original's isometric depth space;
/// - with `shadow`, grows the measured rectangle of each drawn tile whose
///   shadow word is not -1 by its floor diamond, `8 << zoom` across and
///   `4 << zoom` down each way from the tile (`0x43898b..0x4389e7`).
///
/// A picture with no sprite is none, even where the shadow alone would
/// measure something.
fn render_object_zoom(
    iff: &Iff,
    definition: &[u8],
    zoom: u32,
    graphic: i32,
    shadow: bool,
) -> Option<Image> {
    let master = word(definition, MASTER).unwrap_or(0);
    let sub_index = word(definition, SUB_INDEX).unwrap_or(0);
    if master != 0 && sub_index != -1 {
        return None;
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
        return None;
    }

    // Original's sprite depth byte table (0x4ca5af) and ground row step (0x4ca2f8).
    let scale = f32::from_bits(0x43AD_9D3F);
    let r = 1.0 / f64::from(scale);
    let a = f64::from((r * 12.0) as f32);
    let root2 = f64::from(2f64.sqrt() as f32);
    let root3 = f64::from(3f64.sqrt() as f32);
    let d = (3.0 * root2 * r * root3 + a) * 16383.75;
    let step = f64::from((d * f64::from((1.0f64 / 127.0) as f32)) as f32);
    let base = a * -16383.75 - d;
    let depth_bytes: [i32; 255] =
        std::array::from_fn(|i| (step * (i as f64) + base + 0.5).trunc() as i32);
    let row_step =
        3f64.sqrt() * f64::from((2f64.sqrt() * 3.0 / f64::from(8i32 << zoom)) as f32) * 0.5;
    let top_depth = f64::from(scale - 12.5);

    let mut layers = Vec::new();
    let mut diamonds = Vec::new();
    let mut decoded = 0u64;
    for (tile_def, tile_x, tile_y) in tiles.drain(..) {
        let Some(dgrp_id) = preview_group(tile_def, graphic) else {
            continue;
        };
        let Some(chunk) = iff.get(b"DGRP", dgrp_id) else {
            continue;
        };
        let Ok(dgrp) = DrawGroup::parse(iff.data(chunk)) else {
            continue;
        };
        let Some(view) = dgrp
            .views
            .iter()
            .find(|v| (view_directions(&dgrp, v) & dir_bit) != 0 && v.zoom == zoom)
        else {
            continue;
        };
        if shadow && word(tile_def, SHADOW).unwrap_or(0) != -1 {
            let (half_w, half_h) = (8i64 << zoom, 4i64 << zoom);
            let (x, y) = (i64::from(tile_x), i64::from(tile_y));
            diamonds.push([x - half_w, y - half_h, x + half_w, y + half_h]);
        }
        let anchor = ((top_depth - f64::from(tile_y) * row_step) * 65535.0 / f64::from(scale))
            .trunc() as i32;
        for sprite in &view.sprites {
            if layers.len() >= MAX_LAYERS {
                return None;
            }
            let Ok(id) = u16::try_from(sprite.id) else {
                continue;
            };
            let Some((frame, frame_left)) = preview_sprite(iff, id, sprite.frame as usize) else {
                continue;
            };
            if frame.width == 0 || frame.height == 0 {
                continue;
            }
            decoded += u64::from(frame.width) * u64::from(frame.height);
            if decoded > MAX_DECODED_PIXELS {
                return None;
            }
            let z = sprite.object[2];
            let rise = if z != 0.0 && z.is_finite() {
                (z * (2i32 << zoom) as f32 + 0.5).trunc() as i32
            } else {
                0
            };
            let left = i64::from(tile_x) + i64::from(sprite.x) + i64::from(frame_left);
            let top =
                i64::from(tile_y) + i64::from(sprite.y) - i64::from(frame.height) - i64::from(rise);
            layers.push((sprite.flags & 1 != 0, frame, left, top, anchor));
        }
    }
    if layers.is_empty() {
        return None;
    }
    // 0x422665: the union of every sprite's rectangle and every diamond.
    let rects = layers
        .iter()
        .map(|l| {
            [
                l.2,
                l.3,
                l.2 + i64::from(l.1.width),
                l.3 + i64::from(l.1.height),
            ]
        })
        .chain(diamonds);
    let [min_x, min_y, max_x, max_y] = rects.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    })?;
    let w = max_x - min_x;
    let h = max_y - min_y;
    if w <= 0 || h <= 0 || w > MAX_PICTURE_SIDE || h > MAX_PICTURE_SIDE {
        return None;
    }
    let width = w as usize;
    let height = h as usize;
    let mut rgba = vec![0u8; width * height * 4];
    let mut depth = vec![i32::MAX; width * height];
    for (flip, frame, left, top, anchor) in layers {
        let ox = (left - min_x) as usize;
        let oy = (top - min_y) as usize;
        let fw = frame.width as usize;
        let fh = frame.height as usize;
        let has_depth = frame.flags & 2 != 0;
        for fy in 0..fh {
            for fx in 0..fw {
                let sx = if flip { fw - 1 - fx } else { fx };
                let src = fy * fw + sx;
                let a = u32::from(frame.rgba[src * 4 + 3]);
                if a == 0 {
                    continue;
                }
                let dst = (oy + fy) * width + ox + fx;
                let px_depth = if has_depth {
                    let b = frame.depth[src];
                    if b < 255 {
                        anchor.saturating_add(depth_bytes[usize::from(b)])
                    } else {
                        i32::MAX - 1
                    }
                } else {
                    anchor
                };
                if px_depth > depth[dst] {
                    continue;
                }
                let da = u32::from(rgba[dst * 4 + 3]);
                let alpha = a + da * (255 - a) / 255;
                if alpha == 0 {
                    continue;
                }
                for c in 0..3 {
                    rgba[dst * 4 + c] = ((u32::from(frame.rgba[src * 4 + c]) * a
                        + u32::from(rgba[dst * 4 + c]) * da * (255 - a) / 255)
                        / alpha) as u8;
                }
                rgba[dst * 4 + 3] = alpha as u8;
                depth[dst] = px_depth;
            }
        }
    }
    Some(Image {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// An IFF file of `chunks`, as the game's files are laid out.
    fn iff(chunks: &[(&[u8; 4], u16, Vec<u8>)]) -> Iff {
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
        Iff::parse(bytes).unwrap()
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
    fn a_rendered_thumbnail_squares_the_picture_and_shrinks_it_into_the_cell() {
        // Tall: no grow, squared about its centre, shrunk by 37/60.
        assert_eq!(fit(90, 70, 20, 60), Some(([70, 70, 130, 130], [37, 37])));
        // Small: both sides grow to the 37-px cell, so no shrink.
        assert_eq!(fit(95, 95, 10, 10), Some(([82, 82, 119, 119], [37, 37])));
        // Wide: squared downward, then clamped to the surface's last pixel.
        assert_eq!(fit(1, 95, 198, 10), Some(([1, 1, 199, 199], [37, 37])));
        // Clamped short: the height shrinks by the width's 37/60, so
        // 49 · 37/60 = 30.2 rounds to 30.
        assert_eq!(fit(0, 150, 60, 60), Some(([0, 150, 60, 199], [37, 30])));
    }

    #[test]
    fn area_sampling_weighs_exact_footprints_and_rounds_halves_up() {
        // 40 to 37: output pixel 0 spans source [0, 40/37), all of
        // column 0 (0) and 3/37 of column 1 (20): 60/40 = 1.5 exactly,
        // which rounds up. A rounded f32 scale gave 1.4999998 and 1.
        let surface: Vec<u8> = (0..40 * 40)
            .flat_map(|i| [if i % 40 == 1 { 20 } else { 0 }, 0, 0, 255])
            .collect();
        let out = area_sample(&surface, 40, [0, 0, 40, 40], [37, 37]);
        assert_eq!(&out[..4], &[2, 0, 0, 255]);
        // Unscaled, every pixel is copied.
        let same = area_sample(&surface, 40, [0, 0, 40, 40], [40, 40]);
        assert_eq!(same, surface);
        // Half covered by alpha 0: the colour is the opaque part's, the
        // alpha the covered share.
        let half: Vec<u8> = [[0, 0, 0, 0], [100, 50, 10, 255]].concat();
        assert_eq!(
            area_sample(&half, 2, [0, 0, 2, 1], [1, 1]),
            [100, 50, 10, 128]
        );
    }

    #[test]
    fn balloon_picture_picks_forced_zoom_or_largest_zoom_with_3px_margin() {
        let mut thumbnails = Thumbnails::default();
        let z1 = image(40, 30, |_, _| [10, 0, 0, 255]);
        let z2 = image(100, 90, |_, _| [0, 20, 0, 255]);
        let z3 = image(164, 120, |_, _| [0, 0, 30, 255]); // (168-164)/2 = 2 < 3
        thumbnails.insert_balloon(
            42,
            Some([Some(z1.clone()), Some(z2.clone()), Some(z3.clone())]),
        );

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

    const RED: [u8; 3] = [200, 0, 0];
    const GREEN: [u8; 3] = [0, 200, 0];

    /// The colour of a preview's top-left pixel.
    fn first_pixel(image: &Image) -> [u8; 3] {
        let [r, g, b, _] = image.pixel(0, 0).unwrap();
        [r, g, b]
    }

    #[test]
    fn a_preview_faces_the_truncated_remainder_of_its_direction_plus_four() {
        // 0x4385b7..0x4385c9: idiv keeps the dividend's sign.
        assert_eq!(preview_facing(&drawn(0, 0, 0, 3)), 7);
        assert_eq!(preview_facing(&drawn(0, 0, 0, 4)), 0);
        assert_eq!(preview_facing(&drawn(0, 0, 0, -5)), -1);
        assert_eq!(preview_facing(&drawn(0, 0, 0, -12)), 0);
        // Facing -1 matches the view whose direction has bit 31 (0x407847,
        // `1 << (facing & 31)`), not bit 7.
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR2", 10, spr2(1)),
            (b"SPR2", 11, spr2(2)),
            (
                b"DGRP",
                100,
                dgrp(&[(1 << 7, 1, &[10]), (1 << 31, 1, &[11])]),
            ),
        ]);
        let picture = render_object_zoom(&file, &drawn(100, 1, 0, -5), 1, 0, false).unwrap();
        assert_eq!(first_pixel(&picture), GREEN);
        let picture = render_object_zoom(&file, &drawn(100, 1, 0, 3), 1, 0, false).unwrap();
        assert_eq!(first_pixel(&picture), RED);
    }

    #[test]
    fn a_preview_draws_its_preview_graphic_wrapping_one_at_or_past_the_count() {
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR2", 10, spr2(1)),
            (b"SPR2", 11, spr2(2)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
            (b"DGRP", 101, dgrp(&[(0xff, 1, &[11])])),
        ]);
        let picture = |graphic: i16| {
            let definition = drawn(100, 2, graphic, 0);
            assert_eq!(preview_graphic(&definition), i32::from(graphic));
            render_object_zoom(&file, &definition, 1, preview_graphic(&definition), false)
                .map(|image| first_pixel(&image))
        };
        // OBJD word 75 picks the group; at or past the count it wraps to 0
        // (0x438954), and a negative one has none (0x45764f).
        assert_eq!(picture(1), Some(GREEN));
        assert_eq!(picture(0), Some(RED));
        assert_eq!(picture(2), Some(RED));
        assert_eq!(picture(-1), None);
        // The signed interval of 0x45768a: no groups when the last wraps
        // below the first, and a first group of 0 is drawn.
        assert_eq!(preview_group(&drawn(100, 2, 0, 0), 1), Some(101));
        assert_eq!(preview_group(&drawn(0x7ff0, 0x20, 0, 0), 0), None);
        assert_eq!(preview_group(&drawn(100, 0, 0, 0), 0), None);
        assert_eq!(preview_group(&drawn(0, 1, 0, 0), 0), Some(0));
        assert_eq!(preview_group(&drawn(-3, 2, 0, 0), 1), Some((-2i16) as u16));
    }

    #[test]
    fn a_preview_takes_a_sprites_spr_hash_before_its_spr2() {
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR#", 10, spr_legacy(1)),
            (b"SPR2", 10, spr2(2)),
            (b"SPR#", 11, b"not a sprite".to_vec()),
            (b"SPR2", 11, spr2(2)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
            (b"DGRP", 101, dgrp(&[(0xff, 1, &[11])])),
        ]);
        // 0x4c8e0d: the 2 by 2 SPR# of ID 10, not its 1 by 1 SPR2.
        let picture = render_object_zoom(&file, &drawn(100, 2, 0, 0), 1, 0, false).unwrap();
        assert_eq!([picture.width, picture.height], [2, 2]);
        assert_eq!(first_pixel(&picture), RED);
        // An SPR# that does not decode draws nothing, not the SPR2.
        assert!(render_object_zoom(&file, &drawn(100, 2, 1, 0), 1, 1, false).is_none());
        // 0x438b4c offsets the SPR# frame's own rectangle, so its stored
        // left edge of 8 moves it right of the SPR2 beside it at (0, 0).
        let mixed = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR#", 10, spr_legacy_at(1, 8)),
            (b"SPR2", 12, spr2(2)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[12, 10])])),
        ]);
        let picture = render_object_zoom(&mixed, &drawn(100, 1, 0, 0), 1, 0, false).unwrap();
        assert_eq!([picture.width, picture.height], [10, 2]);
        assert_eq!(picture.pixel(0, 1).map(|p| [p[0], p[1], p[2]]), Some(GREEN));
        assert_eq!(picture.pixel(8, 0).map(|p| [p[0], p[1], p[2]]), Some(RED));
        assert_eq!(picture.pixel(4, 0).map(|p| p[3]), Some(0));
    }

    #[test]
    fn a_preview_decoding_too_many_sprites_or_sprite_pixels_is_none() {
        // A 255 by 255 frame referenced past the pixel budget, and a 2 by 2
        // one past the sprite count, each against a few that fit.
        let big = u32::try_from(MAX_DECODED_PIXELS / (255 * 255) + 1).unwrap();
        let big: Vec<u32> = vec![10; big as usize];
        let many = vec![11u32; MAX_LAYERS + 1];
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR#", 10, spr_legacy_sized(1, 0, 255)),
            (b"SPR#", 11, spr_legacy(1)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &big[..])])),
            (b"DGRP", 101, dgrp(&[(0xff, 1, &big[..4])])),
            (b"DGRP", 102, dgrp(&[(0xff, 1, &many[..])])),
            (b"DGRP", 103, dgrp(&[(0xff, 1, &many[..MAX_LAYERS])])),
        ]);
        let picture = |graphic| render_object_zoom(&file, &drawn(100, 4, 0, 0), 1, graphic, false);
        assert!(picture(0).is_none());
        assert!(picture(1).is_some());
        assert!(picture(2).is_none());
        assert!(picture(3).is_some());
    }

    #[test]
    fn a_legacy_draw_groups_direction_byte_is_sign_extended() {
        // 0x40794e: a version 20002 view's direction byte 0x80 reads as
        // 0xffff_ff80, which facing -1's bit 31 matches; a version 20003
        // view's 0x80 does not.
        let legacy = |direction: u8| {
            let mut dgrp = Vec::new();
            dgrp.extend(20002u16.to_le_bytes());
            dgrp.extend(1u16.to_le_bytes());
            dgrp.extend(1u16.to_le_bytes());
            dgrp.extend([direction, 1]);
            for word in [0u16, 10, 0, 0, 0, 0] {
                dgrp.extend(word.to_le_bytes());
            }
            dgrp
        };
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, legacy(0x80)),
            (b"DGRP", 101, legacy(0x7f)),
            (b"DGRP", 102, dgrp(&[(0x80, 1, &[10])])),
        ]);
        let picture = |graphic| render_object_zoom(&file, &drawn(100, 3, 0, -5), 1, graphic, false);
        assert!(picture(0).is_some());
        assert!(picture(1).is_none());
        assert!(picture(2).is_none());
    }

    #[test]
    fn a_rendered_thumbnails_shadow_flag_measures_each_shadowed_tiles_floor_diamond() {
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10]), (0xff, 2, &[10])])),
        ]);
        let mut definition = drawn(100, 1, 0, 0);
        // 0x457574: bit 0 of byte 0x98 clear casts the shadow.
        assert!(casts_shadow(&definition));
        definition[PREVIEW_FLAGS] = 1;
        assert!(!casts_shadow(&definition));
        definition[PREVIEW_FLAGS] = 0;
        let size = |definition: &[u8], zoom, shadow| {
            render_object_zoom(&file, definition, zoom, 0, shadow)
                .map(|image| [image.width, image.height])
        };
        // 0x4389b3..0x4389e7: the 1 by 1 sprite at (0, -1) grows to the
        // diamond (-(8 << zoom), -(4 << zoom)) to (8 << zoom, 4 << zoom).
        assert_eq!(size(&definition, 1, false), Some([1, 1]));
        assert_eq!(size(&definition, 1, true), Some([32, 16]));
        assert_eq!(size(&definition, 2, true), Some([64, 32]));
        // A shadow word of -1 has none (0x4573e7).
        definition[SHADOW..SHADOW + 2].copy_from_slice(&(-1i16).to_le_bytes());
        assert_eq!(size(&definition, 1, true), Some([1, 1]));
        // The thumbnail measures it: with only a far view, centred in its
        // 32 by 16 diamond, the sprite's pixel sits one row higher in the
        // cell (not shrunk, 37 wide).
        let far = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
        ]);
        let red = |definition: &[u8]| {
            let thumbnail = rendered(&far, definition, [[0, 0, 90, 255]; 2]).unwrap();
            (0..37u32)
                .flat_map(|y| (0..37u32).map(move |x| (x, y)))
                .find(|&(x, y)| thumbnail.pixel(x, y).is_some_and(|p| p[..3] == RED))
        };
        assert_eq!(red(&definition), Some((18, 18)));
        definition[SHADOW..SHADOW + 2].copy_from_slice(&0i16.to_le_bytes());
        assert_eq!(red(&definition), Some((18, 17)));
        // Bit 0 of byte 0x98 set turns it off for the same tile.
        definition[PREVIEW_FLAGS] = 1;
        assert_eq!(red(&definition), Some((18, 18)));
    }

    #[test]
    fn a_dialogs_object_picture_is_120_square_on_navy_where_the_icon_is_45() {
        let mut thumbnails = Thumbnails::default();
        let red = [200, 0, 0, 255];
        let z1 = image(20, 10, |_, _| red);
        let z2 = image(100, 80, |_, _| red);
        // 0x438660: zoom 3 leaves (120 - 118) / 2 = 1 < 3, so zoom 2 fits.
        let z3 = image(118, 60, |_, _| [0, 200, 0, 255]);
        thumbnails.insert(7, Some(Item { thumbnail: None }));
        thumbnails.insert_dialog_preview(7, Some([Some(z1), Some(z2), Some(z3)]));
        // A balloon's pictures (graphic 0, 0x51068b) are not the dialog's.
        thumbnails.insert_balloon(
            7,
            Some([None, Some(image(4, 4, |_, _| [9, 9, 9, 255])), None]),
        );
        let picture = thumbnails.dialog_picture(7).unwrap();
        assert_eq!([picture.width, picture.height], [120, 120]);
        let navy = [0, 0, 0x52, 255];
        assert_eq!(picture.pixel(0, 0), Some(navy));
        // (120 - 100) / 2 = 10 across, (120 - 80) / 2 = 20 down.
        assert_eq!(picture.pixel(9, 20), Some(navy));
        assert_eq!(picture.pixel(10, 20), Some(red));
        assert_eq!(picture.pixel(109, 99), Some(red));
        assert_eq!(picture.pixel(110, 99), Some(navy));
        assert_eq!(picture.pixel(10, 100), Some(navy));
        // The 45 by 45 icon of the same item (0x4ccaa0) stays the catalog's.
        let icon = thumbnails.icon(&art(), 7).unwrap();
        assert_eq!([icon.width, icon.height], [45, 45]);
        // An item with no picture is the fill alone; no item, no picture.
        thumbnails.insert(8, Some(Item { thumbnail: None }));
        let fill = thumbnails.dialog_picture(8).unwrap();
        assert!(fill.rgba.chunks(4).all(|p| p == navy));
        thumbnails.insert(9, None);
        thumbnails.insert_dialog_preview(9, Some([None, Some(image(4, 4, |_, _| red)), None]));
        assert!(thumbnails.dialog_picture(9).is_none());
    }
}
