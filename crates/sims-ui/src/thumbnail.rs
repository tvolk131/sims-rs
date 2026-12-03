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
//!   with entries when its word +4 is not 0. 0x457cb0 keeps the table
//!   0x4569a3 loads (0x4755a7, 0x475a24), and +4 is its interaction
//!   count: 0x475cc0 reads the chunk's first word (0x475cd7..0x475cea)
//!   and 0x475e0b..0x475e12 stores it sign-extended, so a table whose
//!   first word is not 0 has entries.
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
//! No capture shows a queue icon.

use crate::art::Art;
use crate::{Error, Result};
use sims_content::{Catalog, Index, Install};
use sims_formats::bitmap::{self, Image};
use sims_formats::iff::Iff;
use sims_formats::sprite::{DrawGroup, DrawView, Frame, LegacySpriteSet, Palette, SpriteSet};
use sims_render::Light;
use sims_render::assets::{
    definition_shadow_code, read_global_palette, shadow_mask_in, shrink_into_cell,
};
use sims_render::canvas::{FAINT, blend565, tint_pointed};
use sims_render::depth::{sprite_byte_depths, sprite_rise};
use sims_render::shadows::{self, Mask};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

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
/// The shadow word (OBJD word 57): -1 is no shadow (0x4573e7), which
/// [`definition_shadow_code`] reads.
#[cfg(test)]
const SHADOW: usize = 0x72;
/// The graphic a preview draws (OBJD word 75, 0x457569).
const PREVIEW_GRAPHIC: usize = 0x96;
/// The byte whose bit 0 keeps a rendered thumbnail's shadow off (0x457574).
const PREVIEW_FLAGS: usize = 0x98;
/// What a rendered thumbnail's floor shadow adds to each mask byte
/// (0x438a5b pushes 0x28), and the sum it must stay below to darken a
/// pixel (0x438d9a: 0xff, where the lot's tile draw stops at 0xf8).
const SHADOW_STRENGTH: i32 = 0x28;
const SHADOW_UNSHADED: i32 = 0xff;
/// The depth word of a pixel nothing is drawn on (0x438cf8 shades only
/// these).
const EMPTY_DEPTH: u16 = 0xffff;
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
    /// The floor shadow masks rendered thumbnails draw.
    shadows: FloorShadows,
    /// The types whose kept item was rendered asking for a mask, read
    /// again when [`Thumbnails::set_floors`] changes the masks.
    shadowed: BTreeSet<u32>,
    /// The global palette the previews' `SPR#` sets draw with.
    global: GlobalPalette,
}

/// The game's global palette, `GameData/GlobalCLUT.pal`, which an `SPR#`
/// set below version 502 or with a negative palette word draws with
/// ([`preview_sprite`]). The original reads it once at start-up
/// (0x4140b2..0x4140d8, [`read_global_palette`]); here it is read from the
/// index's install the first time a type is read. Without the file those
/// sets draw nothing.
#[derive(Debug, Clone, Default)]
struct GlobalPalette(Option<Option<Arc<Palette>>>);

impl GlobalPalette {
    /// The palette, read from the install under `root` if it was not
    /// looked for.
    fn get(&mut self, root: &Path) -> Option<Arc<Palette>> {
        self.0
            .get_or_insert_with(|| {
                Install::detect(root)
                    .ok()
                    .and_then(|install| read_global_palette(&install))
            })
            .clone()
    }
}

/// The floor shadow masks a rendered thumbnail draws (0x438a1c..0x438a48):
/// the lot's ([`shadow_mask_in`]), from `GameData/floors.iff`, which is
/// read from the index's install the first time a thumbnail casts a
/// shadow. Without the file the shadow is measured but not drawn.
#[derive(Debug, Clone, Default)]
struct FloorShadows {
    /// None until looked for; then the file, if it was found and parsed.
    floors: Option<Option<Iff>>,
    /// Masks by zoom (1 far to 3 near) and code, once worked out.
    masks: BTreeMap<(u32, u8), Option<Arc<Mask>>>,
    /// How many masks were asked for, so a reader can tell whether a
    /// picture drew with them.
    asked: u64,
}

impl FloorShadows {
    /// Reads `GameData/floors.iff` under `root` if it was not looked for.
    fn load(&mut self, root: &Path) {
        if self.floors.is_none() {
            let floors = Install::detect(root)
                .and_then(|install| install.file("GameData/floors.iff"))
                .ok()
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|bytes| Iff::parse(bytes).ok());
            self.floors = Some(floors);
        }
    }

    /// The mask of `code` at `zoom` (1 far to 3 near), if the file has it
    /// and it fits the zoom's floor diamond (`16 << zoom` by `8 << zoom`),
    /// as the shipped tiles do. 0x438cf8 does not clip, so a larger one
    /// would write past the preview's surface.
    fn mask(&mut self, zoom: u32, code: u8) -> Option<Arc<Mask>> {
        self.asked = self.asked.wrapping_add(1);
        let floors = self.floors.as_ref()?.as_ref()?;
        self.masks
            .entry((zoom, code))
            .or_insert_with(|| {
                let step = usize::try_from(zoom.checked_sub(1)?).ok()?;
                let (width, height) = (16usize.checked_shl(zoom)?, 8usize.checked_shl(zoom)?);
                shadow_mask_in(floors, step, code)
                    .filter(|mask| mask.width <= width && mask.height <= height)
                    .map(Arc::new)
            })
            .clone()
    }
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
        let asked = self.shadows.asked;
        let global = self.global.get(&index.root);
        let shadows = &mut self.shadows;
        match item(
            index,
            catalog,
            guid,
            self.backgrounds,
            shadows,
            global.as_deref(),
        ) {
            Ok((item, problem)) => {
                if self.shadows.asked != asked {
                    self.shadowed.insert(guid);
                }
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
        let global = self.global.get(&index.root);
        read_pictures(
            &mut self.balloon_pictures,
            (index, catalog, global.as_deref()),
            guid,
            |_| 0,
        )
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
        let global = self.global.get(&index.root);
        read_pictures(
            &mut self.dialog_previews,
            (index, catalog, global.as_deref()),
            guid,
            preview_graphic,
        )
    }

    /// Sets the `GameData/floors.iff` rendered thumbnails take their floor
    /// shadow masks from, as tests and hosts with their own art do, in
    /// place of the index's install's. Items already rendered with masks
    /// are read again.
    pub fn set_floors(&mut self, floors: Iff) {
        self.shadows = FloorShadows {
            floors: Some(Some(floors)),
            ..FloorShadows::default()
        };
        for guid in std::mem::take(&mut self.shadowed) {
            self.items.remove(&guid);
        }
    }

    /// Sets `guid`'s item, as tests and hosts with their own art do.
    pub fn insert(&mut self, guid: u32, item: Option<Item>) {
        self.shadowed.remove(&guid);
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
    (index, catalog, global): (&Index, &Catalog, Option<&Palette>),
    guid: u32,
    graphic: fn(&[u8]) -> i32,
) -> Result<()> {
    if cache.contains_key(&guid) {
        return Ok(());
    }
    match object_pictures(index, catalog, guid, graphic, global) {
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
    shadows: &mut FloorShadows,
    global: Option<&Palette>,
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
        if casts_shadow(lead) {
            shadows.load(&index.root);
        }
        thumbnail = rendered(&iff, lead, backgrounds, shadows, global);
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
/// The cell a rendered thumbnail shrinks into (0x4cbfcf): the template's
/// cell size less 8.
const CELL: i64 = SIZE as i64 - 8;

/// The thumbnail 0x4e57a6 renders for a definition with graphics and no
/// kept `BMP_` (0x4cbf90), one cell of about 37 by 37 per background:
///
/// - 0x4cbfcf: the cell is the template's cell size less 8.
/// - 0x4e58c4, 0x4e589b: the object's preview graphic (OBJD word 75,
///   [`preview_graphic`]) with the shadow flag on unless bit 0 of the
///   definition's byte 0x98 is set ([`casts_shadow`]), which grows each
///   shadowed tile's measured rectangle by its floor diamond and draws
///   its floor shadow there ([`render_zoom`]).
/// - 0x4e5886..0x4e5896: the second cell (the loop's index 1) passes mode
///   1, which 0x438509 stores at the draw context's +0x35 (`[ebp-0x67]`
///   of the context at `ebp-0x9c`), so its sprites draw through the
///   pointer's palette (`+0x620`; 0x4c1b82, 0x4c7763, 0x4c8279), as an
///   object under the pointer does ([`tint_pointed`]). Its shadow is the
///   first cell's: the shadow tile reads the light tables, not the
///   palette.
/// - 0x4e5813..0x4e5844: each cell's surface is filled with its colour
///   and its depth with `0xffff` before the draw, so each cell's picture
///   is drawn on its own colour.
/// - 0x438660..0x438702 (each cell's 0x4384c8 is called with zoom 0):
///   the object at the nearest of zooms 3 and 2 whose picture leaves at
///   least 3 pixels each side in the 200 by 200 surface, else the far
///   zoom, centred (halves rounding toward zero). A zoom that draws
///   nothing leaves its rect empty (0x4387a1), which fits, so it is kept;
///   0x4e58c4's result is not looked at, 0x4e5aee gets the empty rect and
///   gives no picture, and 0x4e5ab1 then drops both cells, so the item
///   has no thumbnail. A zoom past this port's budget
///   ([`Rendered::Oversized`]) does not fit. The mode changes no
///   measure, so the second cell takes the first's zoom.
/// - 0x4e5a9f → 0x4e5aee (cell 37) → 0x4ba778: the shrink the speech
///   picture takes too, [`shrink_into_cell`]: the rect grown to the cell
///   where it is smaller, squared about its centre, clipped to the
///   surface, and resized by `37 / width` (never enlarged, `0x666748` =
///   1.0) with 0x4ba79c's two-pass cubic filter over the surface's 5-6-5
///   words. Each side comes out as the ceiling of its length times the
///   scale (0x4ba8a4: 0x636b98 rounds up under the control word at
///   0x6da974), so it can be 38.
/// - 0x4cc0eb: the two results side by side, the picture twice the
///   first's width and as high as it; each pixel is opaque.
fn rendered(
    iff: &Iff,
    definition: &[u8],
    backgrounds: [[u8; 4]; 2],
    shadows: &mut FloorShadows,
    global: Option<&Palette>,
) -> Option<Image> {
    let fits = |image: &Image| {
        (SURFACE - i64::from(image.width)) / 2 >= 3 && (SURFACE - i64::from(image.height)) / 2 >= 3
    };
    let graphic = preview_graphic(definition);
    let shadow = casts_shadow(definition);
    let mut render = |zoom, cell: usize| {
        let shadows = if shadow { Some(&mut *shadows) } else { None };
        let (pointed, background) = (cell == 1, backgrounds[cell]);
        render_zoom(
            iff, definition, zoom, graphic, shadows, pointed, background, global,
        )
    };
    let mut first = None;
    for zoom in [3, 2] {
        match render(zoom, 0) {
            Rendered::Empty => return None,
            Rendered::Picture(picture) if fits(&picture) => {
                first = Some((zoom, picture));
                break;
            }
            Rendered::Picture(_) | Rendered::Oversized => {}
        }
    }
    let (zoom, first) = match first {
        Some(found) => found,
        None => (1, render(1, 0).picture()?),
    };
    let second = render(zoom, 1).picture()?;
    let mut cells = Vec::with_capacity(2);
    for (background, picture) in backgrounds.into_iter().zip([first, second]) {
        let (w, h) = (i64::from(picture.width), i64::from(picture.height));
        let (x, y) = ((SURFACE - w) / 2, (SURFACE - h) / 2);
        let surface = draw_on_surface(&picture, x, y, background);
        cells.push(shrink_into_cell(&surface, [x, y, w, h], CELL)?);
    }
    let (out_w, out_h) = (cells[0].1, cells[0].2);
    let width = out_w * 2;
    let mut rgba = [0, 0, 0, 255].repeat(width * out_h);
    for (i, (words, cell_w, cell_h)) in cells.iter().enumerate() {
        for y in 0..out_h.min(*cell_h) {
            for x in 0..out_w.min(*cell_w) {
                let at = (y * width + i * out_w + x) * 4;
                rgba[at..at + 3].copy_from_slice(&crate::hud::rgb565(words[y * cell_w + x]));
            }
        }
    }
    Some(Image {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(out_h).ok()?,
        rgba,
    })
}

/// The 200 by 200 surface filled with `background`, with `image` (drawn
/// on the same background, its shadows included) over it at `(x, y)`.
fn draw_on_surface(image: &Image, x: i64, y: i64, background: [u8; 4]) -> Vec<u8> {
    let side = SURFACE as usize;
    let mut surface = background.repeat(side * side);
    let at = |px: i64, py: i64| {
        let (sx, sy) = (x + px, y + py);
        ((0..SURFACE).contains(&sx) && (0..SURFACE).contains(&sy))
            .then(|| ((sy * SURFACE + sx) * 4) as usize)
    };
    for py in 0..i64::from(image.height) {
        for px in 0..i64::from(image.width) {
            let Some(at) = at(px, py) else {
                continue;
            };
            let Some(src) = image.pixel(px as u32, py as u32) else {
                continue;
            };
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
    global: Option<&Palette>,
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
    // 0x4e5306 passes no mode to 0x4384c8, so no shadow and no pointer
    // palette.
    let graphic = graphic(definition);
    let zooms = [1, 2, 3].map(|zoom| {
        render_zoom(&iff, definition, zoom, graphic, None, false, [0; 4], global).picture()
    });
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
fn preview_sprite(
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
fn render_zoom(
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

/// What one zoom of a preview draws.
enum Rendered {
    /// Nothing: the rect stays empty (0x4387a1).
    Empty,
    /// The picture.
    Picture(Image),
    /// A picture past this port's budget, or with a z giving no 32-bit
    /// rise. The original would measure a rect far wider than the
    /// surface, so the rendered thumbnail's auto zoom steps down past it
    /// as past any picture that does not fit.
    Oversized,
}

impl Rendered {
    fn picture(self) -> Option<Image> {
        match self {
            Self::Picture(image) => Some(image),
            Self::Empty | Self::Oversized => None,
        }
    }
}

/// [`render_zoom`]'s picture without the global palette, or None when it
/// draws nothing or is past the budget.
#[cfg(test)]
fn render_object_zoom(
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
    fn a_rendered_thumbnail_shrinks_through_the_speech_pictures_filter() {
        // A 60 by 60 picture: squared, then shrunk by 37/60 as a float,
        // and 60 times that is a hair over 37, so each side is 38
        // (0x4ba8a4 rounds up), and the two cells make 76 by 38.
        let side = 60;
        let picture = image(side, side, |x, _| [x as u8 * 4, 0, 0, 255]);
        let (x, y) = ((SURFACE - 60) / 2, (SURFACE - 60) / 2);
        let surface = draw_on_surface(&picture, x, y, [0, 0, 0, 255]);
        let (_, w, h) = shrink_into_cell(&surface, [x, y, 60, 60], CELL).unwrap();
        assert_eq!((w, h), (38, 38));
        // A picture no wider than the cell is copied: the rect grows to
        // 37 and the scale is 1.
        let small = image(10, 10, |_, _| [8, 4, 8, 255]);
        let (x, y) = ((SURFACE - 10) / 2, (SURFACE - 10) / 2);
        let surface = draw_on_surface(&small, x, y, [0, 0, 0, 255]);
        let (words, w, h) = shrink_into_cell(&surface, [x, y, 10, 10], CELL).unwrap();
        assert_eq!((w, h), (37, 37));
        let centre = words[18 * w + 18];
        assert_eq!(crate::hud::rgb565(centre), crate::hud::rgb565(0x0821));
    }

    #[test]
    fn a_rendered_thumbnail_is_twice_its_cells_width_and_opaque() {
        // 60 by 60, red on the left half and green on the right: the
        // cell shrinks it to 38 (0x4e5a9f, 0x4ba79c).
        let rows = vec![[vec![1u8; 30], vec![2u8; 30]].concat(); 60];
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR2", 10, spr2_rows(&rows)),
            (b"DGRP", 100, dgrp(&[(0xff, 3, &[10])])),
        ]);
        let mut definition = drawn(100, 1, 0, 0);
        definition[PREVIEW_FLAGS] = 1;
        let backgrounds = [[0, 0, 0, 0], [0, 0, 90, 255]];
        let thumbnail = rendered(
            &file,
            &definition,
            backgrounds,
            &mut FloorShadows::default(),
            None,
        )
        .unwrap();
        assert_eq!([thumbnail.width, thumbnail.height], [76, 38]);
        // Each cell is red at its left, green at its right, and blended
        // across the middle by the filter.
        let row = |cell: u32| (0..38).map(move |x| 38 * cell + x);
        let shown = |x| rgb_at(&thumbnail, x, 19);
        assert_eq!(shown(0), as_shown(RED));
        assert_eq!(shown(37), as_shown(GREEN));
        // A blend carries both, not a dark seam.
        assert!(row(0).any(|x| {
            let [r, g, b] = shown(x);
            r > 0 && g > 0 && b == 0
        }));
        assert!(
            thumbnail
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        );
        // Each cell is the shared shrink of its own surface.
        for (cell, background) in backgrounds.into_iter().enumerate() {
            let picture =
                render_object_zoom(&file, &definition, 3, 0, None, cell == 1, background).unwrap();
            let (w, h) = (i64::from(picture.width), i64::from(picture.height));
            let (x, y) = ((SURFACE - w) / 2, (SURFACE - h) / 2);
            let surface = draw_on_surface(&picture, x, y, background);
            let (words, out_w, _) = shrink_into_cell(&surface, [x, y, w, h], CELL).unwrap();
            for (n, word) in words.iter().enumerate() {
                let (px, py) = ((n % out_w) as u32, (n / out_w) as u32);
                let shown = thumbnail
                    .pixel(out_w as u32 * cell as u32 + px, py)
                    .unwrap();
                assert_eq!(shown[..3], crate::hud::rgb565(*word), "{cell} {px} {py}");
            }
        }
    }

    #[test]
    fn a_rendered_thumbnail_keeps_a_near_zoom_that_draws_nothing_and_has_none() {
        // Zoom 3 (near) draws nothing; zoom 2 draws the sprite. 0x4384c8
        // keeps zoom 3, whose rect is empty, and 0x4e5aee gives no picture.
        let group = dgrp(&[(0xff, 3, &[]), (0xff, 2, &[10])]);
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, group),
        ]);
        let mut definition = drawn(100, 1, 0, 0);
        definition[PREVIEW_FLAGS] = 1;
        assert!(zoomed(&file, &definition, 2, 0).is_some());
        assert!(zoomed(&file, &definition, 3, 0).is_none());
        let none = rendered(
            &file,
            &definition,
            [[0, 0, 90, 255]; 2],
            &mut FloorShadows::default(),
            None,
        );
        assert!(none.is_none());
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
        let picture = zoomed(&file, &drawn(100, 1, 0, -5), 1, 0).unwrap();
        assert_eq!(first_pixel(&picture), GREEN);
        let picture = zoomed(&file, &drawn(100, 1, 0, 3), 1, 0).unwrap();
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
            zoomed(&file, &definition, 1, preview_graphic(&definition))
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

    #[test]
    fn a_previews_spr_hash_is_read_as_the_sprite_cache_reads_it() {
        let colour = |file: &Iff, id, global: Option<&Palette>| {
            preview_sprite(file, id, 0, global).map(|(frame, _, _)| {
                let p = &frame.rgba[..4];
                [p[0], p[1], p[2], p[3]]
            })
        };
        let global = Palette(vec![[0, 0, 0], GREEN]);
        let file = flagged_iff(&[
            (b"PALT", 1, 0x10, palt(&[[0, 0, 0], RED])),
            // Little-endian with flag 0x10: read as it stands.
            (b"SPR#", 10, 0x10, spr_hash(504, 1, 1, true)),
            // The same bytes without 0x10 are taken as big-endian
            // (0x41d3a7), so the version is not one the cache reads.
            (b"SPR#", 11, 0, spr_hash(504, 1, 1, true)),
            // Big-endian without 0x10, version 505: any version from 500
            // to 999 loads.
            (b"SPR#", 12, 0, spr_hash(505, 1, 1, false)),
            // A negative palette word, and version 500 with none, take the
            // global palette (0x4c158b..0x4c15d5).
            (b"SPR#", 13, 0x10, spr_hash(504, u32::MAX, 1, true)),
            (b"SPR#", 14, 0x10, spr_hash(500, 0, 1, true)),
            // Version 999 has an empty rectangle (0x4c8d71).
            (b"SPR#", 15, 0x10, spr_hash(999, 1, 1, true)),
        ]);
        assert_eq!(colour(&file, 10, None), Some([200, 0, 0, 255]));
        assert_eq!(colour(&file, 11, None), None);
        assert_eq!(colour(&file, 12, None), Some([200, 0, 0, 255]));
        assert_eq!(colour(&file, 13, Some(&global)), Some([0, 200, 0, 255]));
        assert_eq!(colour(&file, 14, Some(&global)), Some([0, 200, 0, 255]));
        // Without GlobalCLUT.pal those draw nothing.
        assert_eq!(colour(&file, 13, None), None);
        assert_eq!(colour(&file, 15, Some(&global)), None);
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
        let picture = zoomed(&file, &drawn(100, 2, 0, 0), 1, 0).unwrap();
        assert_eq!([picture.width, picture.height], [2, 2]);
        assert_eq!(first_pixel(&picture), RED);
        // An SPR# that does not decode draws nothing, not the SPR2.
        assert!(zoomed(&file, &drawn(100, 2, 1, 0), 1, 1).is_none());
        // 0x438b4c offsets the SPR# frame's own rectangle, so its stored
        // left edge of 8 moves it right of the SPR2 beside it at (0, 0).
        let mixed = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR#", 10, spr_legacy_at(1, 8)),
            (b"SPR2", 12, spr2(2)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[12, 10])])),
        ]);
        let picture = zoomed(&mixed, &drawn(100, 1, 0, 0), 1, 0).unwrap();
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
        let picture = |graphic| zoomed(&file, &drawn(100, 4, 0, 0), 1, graphic);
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
        let legacy = |direction: u8| legacy_dgrp(direction, &[(-3, 10, 0, 0.0)]);
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, legacy(0x80)),
            (b"DGRP", 101, legacy(0x7f)),
            (b"DGRP", 102, dgrp(&[(0x80, 1, &[10])])),
        ]);
        let picture = |graphic| zoomed(&file, &drawn(100, 3, 0, -5), 1, graphic);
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
        let size = |definition: &[u8], zoom, shadow: bool| {
            let mut measured = FloorShadows::default();
            let shadows = if shadow { Some(&mut measured) } else { None };
            render_object_zoom(&file, definition, zoom, 0, shadows, false, [0; 4])
                .map(|p| [p.width, p.height])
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
            (b"DGRP", 100, far_dgrp(&[10])),
            (b"SPR2", WIDE, spr2_blank(200)),
        ]);
        let red = |definition: &[u8]| {
            let backgrounds = [[0, 0, 90, 255]; 2];
            let thumbnail = rendered(
                &far,
                definition,
                backgrounds,
                &mut FloorShadows::default(),
                None,
            )
            .unwrap();
            (0..37u32)
                .flat_map(|y| (0..37u32).map(move |x| (x, y)))
                .find(|&(x, y)| {
                    thumbnail
                        .pixel(x, y)
                        .is_some_and(|p| p[..3] == as_shown(RED))
                })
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

    #[test]
    fn a_preview_loads_its_draw_groups_as_the_game_does() {
        // 0x4079d9: a 16-bit group keeps only its type -3 sprites; 0x4079c2:
        // version 20002 carries z, which 0x438ae4 raises by `2 << zoom` a
        // unit.
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR2", 10, spr2(1)),
            (b"SPR2", 11, spr2(2)),
            (
                b"DGRP",
                100,
                legacy_dgrp(0xff, &[(0, 11, 3, 0.0), (-3, 10, 0, 0.0)]),
            ),
            (
                b"DGRP",
                101,
                legacy_dgrp(0xff, &[(-3, 10, 0, 0.0), (-3, 11, 0, 1.0)]),
            ),
        ]);
        let picture = zoomed(&file, &drawn(100, 2, 0, 0), 1, 0).unwrap();
        assert_eq!([picture.width, picture.height], [1, 1]);
        assert_eq!(first_pixel(&picture), RED);
        // The z of 1.0 lifts the green sprite 4 rows above the red one.
        let picture = zoomed(&file, &drawn(100, 2, 1, 0), 1, 1).unwrap();
        assert_eq!([picture.width, picture.height], [1, 5]);
        assert_eq!(first_pixel(&picture), GREEN);
        assert_eq!(picture.pixel(0, 4).map(|p| [p[0], p[1], p[2]]), Some(RED));
    }

    #[test]
    fn a_previews_spr_hash_depth_companion_hides_and_orders_its_pixels() {
        // 503: the second half of the frames are the first half's depth
        // companions (0x4c154e, 0x4c19c8). Byte 255 draws nothing
        // (0x4ca62e); the rest test at the tile's depth plus the byte's
        // and keep the nearer pixel.
        let companion = |colour: u8, rows: &[u8]| {
            legacy_set(503, &[legacy_frame(&[colour, colour]), legacy_frame(rows)])
        };
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN, BLUE])),
            (b"SPR#", 10, companion(1, &[255, 0])),
            (b"SPR#", 11, companion(1, &[0, 254])),
            (b"SPR#", 12, companion(3, &[100, 100])),
            (b"SPR#", 13, legacy_set(502, &[legacy_frame(&[2, 2])])),
            (
                b"SPR#",
                14,
                legacy_set(501, &[legacy_frame(&[1, 1]), legacy_frame(&[0, 0])]),
            ),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
            (b"DGRP", 101, dgrp(&[(0xff, 1, &[11, 12])])),
            (b"DGRP", 102, dgrp(&[(0xff, 1, &[11, 13, 12])])),
            (b"DGRP", 103, dgrp(&[(0xff, 1, &[14])])),
        ]);
        let rgb = |picture: &Image, x, y| picture.pixel(x, y).map(|p| [p[0], p[1], p[2]]);
        let picture = zoomed(&file, &drawn(100, 4, 0, 0), 1, 0).unwrap();
        assert_eq!(picture.pixel(0, 0).map(|p| p[3]), Some(0));
        assert_eq!(picture.pixel(1, 1), Some([200, 0, 0, 255]));
        // The blue part drawn second shows only where the red one's
        // companion is deeper than its own.
        let picture = zoomed(&file, &drawn(100, 4, 1, 0), 1, 1).unwrap();
        assert_eq!(rgb(&picture, 0, 0), Some(RED));
        assert_eq!(rgb(&picture, 0, 1), Some(BLUE));
        // A colour-only SPR# (0x4c27c6) covers everything and writes no
        // depth, so the blue part after it still tests against the red
        // one's depth.
        let picture = zoomed(&file, &drawn(100, 4, 2, 0), 1, 2).unwrap();
        assert_eq!(rgb(&picture, 0, 0), Some(GREEN));
        assert_eq!(rgb(&picture, 0, 1), Some(BLUE));
        // 501 names no palette, so it draws nothing, as on the lot.
        assert!(zoomed(&file, &drawn(100, 4, 3, 0), 1, 3).is_none());
    }

    #[test]
    fn a_rendered_thumbnails_second_cell_draws_through_the_pointers_palette() {
        // 0x4e5886: the loop's index 1 passes mode 1, which 0x438509
        // stores at the context's +0x35, the pointer's palette.
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, far_dgrp(&[10])),
            (b"SPR2", WIDE, spr2_blank(200)),
        ]);
        let mut definition = drawn(100, 1, 0, 0);
        definition[PREVIEW_FLAGS] = 1;
        let pointed = render_object_zoom(&file, &definition, 1, 0, None, true, [0; 4]).unwrap();
        assert_eq!(first_pixel(&pointed), tint_pointed(RED));
        assert_ne!(tint_pointed(RED), RED);
        let thumbnail = rendered(
            &file,
            &definition,
            [[0, 0, 90, 255]; 2],
            &mut FloorShadows::default(),
            None,
        )
        .unwrap();
        let rgb = |x, y| thumbnail.pixel(x, y).map(|p| [p[0], p[1], p[2]]);
        assert_eq!(rgb(18, 18), Some(as_shown(RED)));
        assert_eq!(rgb(37 + 18, 18), Some(as_shown(tint_pointed(RED))));
    }

    #[test]
    fn a_rendered_thumbnails_shadow_tile_darkens_only_the_empty_surface() {
        // Mask bytes 0 and 214 shade (plus 0x28, below 0xff, 0x438d9a);
        // 215 and the transparent ends (255) do not. The lot's tile draw
        // would stop at 0xf8 (0x4b11f5), so 214 shows the preview's limit.
        let mut rows = vec![vec![0u8; 32]; 16];
        rows[0][..4].copy_from_slice(&[254, 214, 215, 0]);
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&rows))),
            ..FloorShadows::default()
        };
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, far_dgrp(&[10])),
            (b"SPR2", WIDE, spr2_blank(200)),
        ]);
        let definition = drawn(100, 1, 0, 0);
        let picture =
            render_object_zoom(&file, &definition, 1, 0, Some(&mut shadows), false, NAVY).unwrap();
        assert_eq!([picture.width, picture.height], [32, 16]);
        assert_eq!(rgb_at(&picture, 0, 0), navy_under(&[]));
        assert_eq!(rgb_at(&picture, 1, 0), navy_under(&[Light::from_sum(254)]));
        assert_eq!(rgb_at(&picture, 2, 0), navy_under(&[]));
        assert_eq!(rgb_at(&picture, 3, 0), navy_under(&[Light::from_sum(40)]));
        // The sprite at (0, -1) is drawn after its own tile's shadow, over
        // it.
        assert_eq!(rgb_at(&picture, 16, 7), RED);
        // On the surface, the shadow darkens the background through the
        // light tables and the sprite covers it.
        let navy = NAVY;
        let surface = draw_on_surface(&picture, 10, 20, navy);
        let rgb = |x: i64, y: i64| {
            let at = ((y * SURFACE + x) * 4) as usize;
            [surface[at], surface[at + 1], surface[at + 2]]
        };
        assert_eq!(rgb(10, 20), [0, 0, 90]);
        assert_eq!(rgb(13, 20), Light::from_sum(40).apply([0, 0, 90]));
        assert_ne!(rgb(13, 20), [0, 0, 90]);
        assert_eq!(rgb(26, 27), RED);
        // The cells show it: the first and second cell's corners agree,
        // darker than the background.
        let thumbnail = rendered(&file, &definition, [navy; 2], &mut shadows, None).unwrap();
        let darker = as_shown(Light::from_sum(40).apply([0, 0, 90]));
        assert_eq!(
            thumbnail.pixel(18, 22).map(|p| [p[0], p[1], p[2]]),
            Some(darker)
        );
        assert_eq!(
            thumbnail.pixel(37 + 18, 22).map(|p| [p[0], p[1], p[2]]),
            Some(darker)
        );
        // No file, no shadow drawn, but the diamond is still measured.
        let mut missing = FloorShadows::default();
        missing.load(Path::new("/nonexistent-install"));
        let picture =
            render_object_zoom(&file, &definition, 1, 0, Some(&mut missing), false, NAVY).unwrap();
        assert_eq!([picture.width, picture.height], [32, 16]);
        let drawn = picture.rgba.chunks(4).filter(|p| p != &NAVY).count();
        assert_eq!(drawn, 1);
    }

    #[test]
    fn a_rendered_thumbnails_shadow_turns_with_the_facing_and_compounds_between_tiles() {
        // 0x438a07..0x438a1a: the code turns by the facing halved toward
        // zero, only when that is above 0. A valid code whose turn differs.
        let code = (1..=255u8)
            .find(|&c| shadows::valid(c) && shadows::rotate(c, 1) != c && c != 16)
            .unwrap();
        let floor = floors(&vec![vec![0u8; 32]; 16]);
        // The single tile's picture is its 32 by 16 diamond, so its pixels
        // are the mask's, but for the sprite at (16, 7).
        let expected = |code| {
            let mask = shadow_mask_in(&floor, 0, code).unwrap();
            let mut pixels = Vec::new();
            for y in 0..mask.height {
                for x in 0..mask.width {
                    let s = i32::from(mask.at(x, y)) + SHADOW_STRENGTH;
                    pixels.push(if (x, y) == (16, 7) {
                        RED
                    } else if s < SHADOW_UNSHADED {
                        navy_under(&[Light::from_sum(s as u32)])
                    } else {
                        navy_under(&[])
                    });
                }
            }
            pixels
        };
        assert_ne!(expected(code), expected(shadows::rotate(code, 1)));
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, dgrp(&[(!0, 1, &[10])])),
        ]);
        let shades = |direction: i16| {
            let mut definition = drawn(100, 1, 0, direction);
            definition[SHADOW..SHADOW + 2].copy_from_slice(&i16::from(code).to_le_bytes());
            let mut shadows = FloorShadows {
                floors: Some(Some(floor.clone())),
                ..FloorShadows::default()
            };
            let picture =
                render_object_zoom(&file, &definition, 1, 0, Some(&mut shadows), false, NAVY)
                    .unwrap();
            assert_eq!([picture.width, picture.height], [32, 16]);
            picture
                .rgba
                .chunks(4)
                .map(|p| [p[0], p[1], p[2]])
                .collect::<Vec<_>>()
        };
        // Facing 2 (direction -2) turns once; facing 1 and -1 do not.
        assert_eq!(shades(-2), expected(shadows::rotate(code, 1)));
        assert_eq!(shades(-3), expected(code));
        assert_eq!(shades(-5), expected(code));

        // Two tiles of a multi-tile object at facing 0: tile (0, 0) draws
        // first, its sprite 4 rows down at (0, 3), then tile (1, 0) at
        // (16, 8), whose shadow (0, 0) to (32, 16) overlaps the first's.
        let lead = |master: i16, sub: i16| {
            let mut definition = drawn(100, 1, 0, 4);
            definition[MASTER..MASTER + 2].copy_from_slice(&master.to_le_bytes());
            definition[SUB_INDEX..SUB_INDEX + 2].copy_from_slice(&sub.to_le_bytes());
            // Word 56 set leaves each tile out of its group's neighbours
            // (0x4573fb), so each keeps code 0, the drawn mask.
            definition[0x70] = 1;
            definition
        };
        let mut low = dgrp(&[(!0, 1, &[10])]);
        // The 20003 sprite's y (after the 6-byte header, 12-byte view
        // header, and its id, frame and x) moves it down.
        low[18 + 12..18 + 16].copy_from_slice(&4i32.to_le_bytes());
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, low),
            (b"OBJD", 1, lead(1, -1)),
            (b"OBJD", 2, lead(1, 0x0000)),
            (b"OBJD", 3, lead(1, 0x0100)),
        ]);
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
            ..FloorShadows::default()
        };
        let picture =
            render_object_zoom(&file, &lead(1, -1), 1, 0, Some(&mut shadows), false, NAVY).unwrap();
        // Picture origin (-16, -8): the first sprite at (16, 11), the
        // overlap's corner at (16, 8).
        let one = Light::from_sum(40);
        assert_eq!(rgb_at(&picture, 20, 11), navy_under(&[one, one]));
        assert_eq!(rgb_at(&picture, 2, 2), navy_under(&[one]));
        // The first tile's sprite keeps its depth, so the second tile's
        // shadow does not darken it; the second tile's sprite at (32, 19)
        // is drawn over its own tile's shadow.
        assert_eq!(rgb_at(&picture, 16, 11), RED);
        assert_eq!(rgb_at(&picture, 32, 19), RED);
    }

    #[test]
    fn floor_shadows_read_the_install_once_and_balloons_and_dialogs_have_none() {
        let mut shadows = FloorShadows::default();
        shadows.load(Path::new("/nonexistent-install"));
        assert!(matches!(shadows.floors, Some(None)));
        assert!(shadows.mask(1, 0).is_none());
        let mut thumbnails = Thumbnails::default();
        thumbnails.set_floors(floors(&vec![vec![0u8; 32]; 16]));
        assert!(thumbnails.shadows.mask(1, 0).is_some());
        assert!(thumbnails.shadows.mask(0, 0).is_none());
        // A set file is kept: loading does not look again.
        thumbnails.shadows.load(Path::new("/nonexistent-install"));
        assert!(thumbnails.shadows.mask(1, 0).is_some());
    }

    #[test]
    fn a_previews_spr2_pixels_follow_the_depth_blitters_alpha_and_byte_255() {
        // 0x4bbbe4: 5-bit alpha 7 or less draws nothing and writes no depth;
        // 0x4bbc04: a translucent pixel over a drawn one blends through the
        // 5-6-5 table; 0x4bbbc9: byte 255 reads the table's entry past its
        // end, 0, so it lies at the anchor.
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR2", 10, spr2_pixel(0, 2, 7)),
            (b"SPR2", 11, spr2_pixel(200, 1, 31)),
            (b"SPR2", 12, spr2_pixel(0, 2, 16)),
            (b"SPR2", 13, spr2_pixel(255, 1, 31)),
            (b"SPR2", 14, spr2_pixel(254, 2, 31)),
            (b"SPR2", 15, spr2_pixel(0, 2, 31)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[10, 11])])),
            (b"DGRP", 101, dgrp(&[(0xff, 1, &[11, 12])])),
            (b"DGRP", 102, dgrp(&[(0xff, 1, &[13, 14])])),
            (b"DGRP", 103, dgrp(&[(0xff, 1, &[13, 15])])),
        ]);
        let pixel = |graphic: i16| {
            let definition = drawn(100, 4, graphic, 0);
            let picture = zoomed(&file, &definition, 1, i32::from(graphic)).unwrap();
            picture.pixel(0, 0).unwrap()
        };
        // The faint near pixel leaves no depth, so the far red one draws.
        assert_eq!(pixel(0), [200, 0, 0, 255]);
        let blended = blend565(GREEN, RED, (16 * 255 / 31) as u8);
        assert_eq!(pixel(1), [blended[0], blended[1], blended[2], 255]);
        // Byte 255 draws on nothing at the anchor, nearer than byte 254 and
        // farther than byte 0.
        assert_eq!(pixel(2), [200, 0, 0, 255]);
        assert_eq!(pixel(3), [0, 200, 0, 255]);
    }

    #[test]
    fn a_shadowed_tile_with_no_sprite_still_draws_its_shadow() {
        // 0x438a71 draws the shadow before 0x438a89 looks at the sprites:
        // a view whose 16-bit group keeps none (type 0, 0x4079d9).
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED])),
            (b"SPR2", 10, spr2(1)),
            (b"DGRP", 100, legacy_dgrp(0xff, &[(0, 10, 0, 0.0)])),
        ]);
        let definition = drawn(100, 1, 0, 0);
        assert!(render_object_zoom(&file, &definition, 1, 0, None, false, NAVY).is_none());
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
            ..FloorShadows::default()
        };
        let picture =
            render_object_zoom(&file, &definition, 1, 0, Some(&mut shadows), false, NAVY).unwrap();
        assert_eq!([picture.width, picture.height], [32, 16]);
        let darker = navy_under(&[Light::from_sum(40)]);
        assert!(
            picture
                .rgba
                .chunks(4)
                .all(|p| p == [darker[0], darker[1], darker[2], 255])
        );
    }

    #[test]
    fn a_floor_mask_larger_than_its_diamond_is_not_drawn() {
        // 0x438cf8 does not clip; the shipped masks fit the diamond, and a
        // larger one is refused rather than written past the picture.
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&vec![vec![0u8; 33]; 16]))),
            ..FloorShadows::default()
        };
        assert!(shadows.mask(1, 0).is_none());
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&vec![vec![0u8; 32]; 17]))),
            ..FloorShadows::default()
        };
        assert!(shadows.mask(1, 0).is_none());
        let mut shadows = FloorShadows {
            floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
            ..FloorShadows::default()
        };
        assert!(shadows.mask(1, 0).is_some());
    }

    #[test]
    fn a_preview_blends_each_translucent_pixel_with_the_cells_colour() {
        // 0x4e5813..0x4e5821 fill the surface with the cell's colour first,
        // so every translucent pixel blends through the 5-6-5 table
        // (0x4bbc04), one draw at a time; with no colour (a balloon) it
        // keeps its alpha.
        let file = iff(&[
            (b"PALT", 1, palt(&[[0, 0, 0], RED, GREEN])),
            (b"SPR2", 12, spr2_pixel(0, 2, 16)),
            (b"DGRP", 100, dgrp(&[(0xff, 1, &[12])])),
            (b"DGRP", 101, dgrp(&[(0xff, 1, &[12, 12])])),
        ]);
        let a = (16 * 255 / 31) as u8;
        let cell = [181, 0, 0, 255];
        let render = |graphic: i16, background| {
            let definition = drawn(100, 2, graphic, 0);
            render_object_zoom(
                &file,
                &definition,
                1,
                i32::from(graphic),
                None,
                false,
                background,
            )
            .unwrap()
            .pixel(0, 0)
            .unwrap()
        };
        let once = blend565(GREEN, [181, 0, 0], a);
        assert_eq!(render(0, cell), [once[0], once[1], once[2], 255]);
        let twice = blend565(GREEN, once, a);
        assert_eq!(render(1, cell), [twice[0], twice[1], twice[2], 255]);
        assert_eq!(render(0, [0; 4]), [0, 200, 0, a]);
    }

    #[test]
    fn a_previews_depth_plane_is_16_bits() {
        // 0x4e5839..0x4e5844 fill the depth with 0xffff, and 0x4bbbd9
        // compares a pixel's 32-bit depth with the zero-extended word: a
        // piece seven tiles back puts byte 255 (the anchor) past 0xffff, so
        // it draws nothing, while six tiles back it draws.
        let piece = |sub: i16| {
            let mut definition = drawn(100, 1, 0, 4);
            definition[MASTER..MASTER + 2].copy_from_slice(&1i16.to_le_bytes());
            definition[SUB_INDEX..SUB_INDEX + 2].copy_from_slice(&sub.to_le_bytes());
            definition
        };
        let alpha = |back: i16| {
            let file = iff(&[
                (b"PALT", 1, palt(&[[0, 0, 0], RED])),
                (b"SPR2", 10, spr2_pixel(255, 1, 31)),
                (b"DGRP", 100, dgrp(&[(0xff, 1, &[10])])),
                (b"OBJD", 1, piece(-1)),
                (b"OBJD", 2, piece(-back << 8)),
            ]);
            let picture = render_object_zoom(&file, &piece(-1), 1, 0, None, false, [0; 4]).unwrap();
            picture.pixel(0, 0).unwrap()[3]
        };
        assert_eq!(alpha(7), 0);
        assert_eq!(alpha(6), 255);
    }

    #[test]
    fn a_preview_with_a_wild_z_or_too_many_tiles_has_no_picture() {
        let file = |z: f32| {
            iff(&[
                (b"PALT", 1, palt(&[[0, 0, 0], RED])),
                (b"SPR2", 10, spr2(1)),
                (b"DGRP", 100, legacy_dgrp(0xff, &[(-3, 10, 0, z)])),
            ])
        };
        let definition = drawn(100, 1, 0, 0);
        assert!(zoomed(&file(1.0), &definition, 1, 0).is_some());
        assert!(zoomed(&file(1e30), &definition, 1, 0).is_none());
        assert!(zoomed(&file(f32::NAN), &definition, 1, 0).is_none());
        assert_eq!(sprite_rise(1.0, 1), Some(4));
        assert_eq!(sprite_rise(-1e30, 1), None);

        // Past MAX_LAYERS tiles, before any shadow is looked up.
        let piece = |sub: i16| {
            let mut definition = drawn(100, 1, 0, 4);
            definition[MASTER..MASTER + 2].copy_from_slice(&1i16.to_le_bytes());
            definition[SUB_INDEX..SUB_INDEX + 2].copy_from_slice(&sub.to_le_bytes());
            definition
        };
        let many = |count: usize| {
            let mut chunks: Vec<(&[u8; 4], u16, Vec<u8>)> = vec![
                (b"PALT", 1, palt(&[[0, 0, 0], RED])),
                (b"SPR2", 10, spr2(1)),
                (b"DGRP", 100, dgrp(&[(0xff, 1, &[])])),
                (b"OBJD", 0, piece(-1)),
            ];
            for i in 0..count {
                chunks.push((b"OBJD", i as u16 + 1, piece(0)));
            }
            let mut shadows = FloorShadows {
                floors: Some(Some(floors(&vec![vec![0u8; 32]; 16]))),
                ..FloorShadows::default()
            };
            render_object_zoom(
                &iff(&chunks),
                &piece(-1),
                1,
                0,
                Some(&mut shadows),
                false,
                NAVY,
            )
        };
        assert!(many(2).is_some());
        assert!(many(MAX_LAYERS + 1).is_none());
    }

    #[test]
    fn new_floors_read_shadowed_items_again() {
        let mut thumbnails = Thumbnails::default();
        thumbnails.insert(1, Some(Item { thumbnail: None }));
        thumbnails.items.insert(2, Some(Item { thumbnail: None }));
        thumbnails.shadowed.insert(2);
        let asked = thumbnails.shadows.asked;
        let _ = thumbnails.shadows.mask(1, 0);
        assert_ne!(thumbnails.shadows.asked, asked);
        thumbnails.set_floors(floors(&vec![vec![0u8; 32]; 16]));
        assert!(thumbnails.item(1).is_some());
        assert!(!thumbnails.items.contains_key(&2));
        assert!(thumbnails.shadowed.is_empty());
        // Only zooms 0 to 2 have masks; no other wraps onto one.
        let floor = floors(&vec![vec![0u8; 32]; 16]);
        assert!(shadow_mask_in(&floor, 0, 0).is_some());
        assert!(shadow_mask_in(&floor, 3, 0).is_none());
        assert!(shadow_mask_in(&floor, 256, 0).is_none());
    }
}
