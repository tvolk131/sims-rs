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
//!   rendered (0x4cbf90, 0x4e57a6; see `rendered`): the object drawn on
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

mod catalog;
mod cells;
mod preview;
#[cfg(test)]
mod tests;

use catalog::word;
use cells::rendered;
pub use preview::Rendered;
#[cfg(doc)]
use preview::preview_sprite;
use preview::{casts_shadow, object_pictures, preview_graphic, render_zoom};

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
    balloon_pictures: BTreeMap<u32, Option<[Rendered; 3]>>,
    /// The same for dialog pictures (`0x4e52e4`), which draw the preview
    /// graphic where a balloon draws graphic 0.
    dialog_previews: BTreeMap<u32, Option<[Rendered; 3]>>,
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
