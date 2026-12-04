//! The game's art, decoded on first use and kept.
//!
//! - Floors are in `GameData/floors.iff`: floor `id` is SPR2 `id`, `id + 256`
//!   and `id + 512` for the far, medium and near zooms.
//! - Walls are in `GameData/walls.iff`. A wall's *shape* (style) is the SPR#
//!   `style * 2 + cut` plus 0, 512 or 1024 by zoom; it has no palette and
//!   only its alpha is used, as a mask. A wall's *pattern* (wallpaper) is
//!   the SPR# `id` plus 1536, 1792 or 2048 by zoom. Each has four frames:
//!   the two edge directions, then the two diagonals.
//! - The wood trim along the top of walls is SPR# 4096 to 4098 by zoom for
//!   standing walls and 5120 to 5122 for cut ones (6144 to 6146 hold their
//!   depth), each with its own palette: 46 frames, one per way the walls
//!   meeting at a corner can run (the original's 0x53c227).
//! - Objects are drawn from their definition's draw groups (DGRP) and SPR2
//!   sprites, found through the content catalog by GUID.
//!
//! The same layout is read by the old prototype in
//! `legacy-final:crates/sims-render/src/walls.rs` and `floors.rs`.

use crate::camera::Zoom;
use crate::canvas::{Image, RowSpans};
use crate::pools::Pools;
use crate::shadows::{self, Mask};
use crate::{Error, Result};
use sims_content::{ArchivePool, Catalog, Index, Install, SurfacePlugin, Surfaces};
use sims_formats::execution::Slots;
use sims_formats::iff::Iff;
use sims_formats::sprite::{
    DrawGroup, DrawView, Frame as SpriteFrame, LegacySpriteSet, Palette, SpriteSet,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

mod decode;
mod floors_and_pools;
mod headlines;
mod objects;
mod preview;
mod setup;
#[cfg(test)]
pub(crate) mod tests;
mod walls;

use decode::{
    ANIMATED, GROUP, GROUP_PLACE, LIT_AT_BRIGHTEST, SHADOW_STRENGTH, container_slots,
    decode_spr2_with_cache, drawn_mask, four, legacy_palette, legacy_spr_frame_left,
    load_group_cached, master_word, shadow_code, tile_mask,
};
pub use decode::{definition_shadow_code, slot_height};
pub use floors_and_pools::shadow_mask_in;
pub use preview::shrink_into_cell;

/// Maximum number of raw object `Iff` byte buffers retained simultaneously in
/// [`Assets::files`]. Active lot objects typically span 30–60 IFFs, so a cap of
/// 96 avoids evictions during pan/zoom/rotate while bounding resident RAM across
/// multi-lot play or catalog browsing.
const MAX_CACHED_FILES: usize = 96;

static NEXT_ASSETS_ID: AtomicU64 = AtomicU64::new(1);

/// One decoded headline sprite frame from `GameData/Sprites.iff` (`0x4c8e0d`).
#[derive(Debug, Clone)]
pub struct HeadlineSprite {
    pub image: Image,
    /// Legacy `SPR#` frame horizontal origin (`left` from `0x4c19b1`); `0` for `SPR2`.
    pub left: i32,
}

/// One sprite of an object's draw group, ready to place.
#[derive(Debug, Clone)]
pub struct Part {
    pub image: Image,
    /// The SPR2 ID, which the object's dynamic sprite flags refer to.
    pub sprite: u16,
    /// The sprite's left edge and bottom, relative to the object's anchor.
    pub offset: [i32; 2],
    pub flip: bool,
    /// DGRP sprite flag bit 2 (`0x04`): drawn at full light (`0x4b44d7(1)` in
    /// `0x4c1b30` / `0x4c72c9` -> `0x4b4499` returns `1.0f`), bypassing room
    /// shading and the night cap unless overridden by pointer/blocked palettes.
    pub luminous: bool,
    /// True when decoded from a legacy `SPR#` fallback without a depth
    /// companion (`0x4c7213` -> `0x4c27c6`): drawn color-only without testing
    /// or modifying the canvas depth buffer.
    pub legacy_no_depth: bool,
    /// The sprite's place in the world relative to the object: x and y
    /// in sixteenths of a tile in the object's own frame (before its
    /// facing turns it), and z up in height units (2 << zoom pixels). z
    /// raises the sprite on screen; all three move its depth (see the
    /// decisions log).
    pub object: [f32; 3],
}

/// What the renderer needs from an object's definition.
#[derive(Debug, Clone)]
pub struct Definition {
    resource: usize,
    /// The first draw group (OBJD word 3, counting the version as words 0
    /// and 1) and how many there are (word 4).
    pub graphic: u16,
    pub graphics: u16,
    /// The object's type (OBJD word 9): 8 is a window, 2 a person.
    pub kind: i16,
    /// The SPR2 ID of the first dynamic sprite (OBJD byte 0x80).
    pub dynamic_base: i16,
    /// The wall style the object puts on the wall it stands in (OBJD byte
    /// 0x5c): 22 and 23 mean the object brings its own wall shape.
    pub wall_style: i16,
    /// The first SPR# of that shape (OBJD byte 0xa2): full walls at
    /// `+ 0, 1, 2` by zoom, cut walls at `+ 3, 4, 5`.
    pub wall_shape: u16,
    /// Where the object holds what it contains: its SLOT entries of kind
    /// 0, in order (an object's data word 3 picks one). x and y are in
    /// sixteenths of a tile in the object's own frame, z is the height
    /// the entry's category sets, in height units (see [`slot_height`]).
    pub slots: Vec<[f32; 3]>,
    /// The shadow it casts on the floor of its tile: its shadow code
    /// before any turning, or None for no shadow (see [`crate::shadows`]).
    pub shadow: Option<u8>,
    /// How faint that shadow is: added to every mask byte (OBJD word 79,
    /// byte 0x9e).
    pub shadow_strength: i16,
    /// Word 69 (byte 0x8a) of the definition the object stands for: its
    /// own, or for a tile of a multi-tile object, its group's master (the
    /// first definition in the file, in resource order, with the same
    /// master ID and sub-index -1; 0x45728d). 7 lights the object as a
    /// lit tile at its brightest (0x437adb; [`Definition::lit_at_brightest`]).
    /// 0 if the group has no master.
    pub master_word_69: i16,
    /// Whether the original's presenter always draws the object with what
    /// moves, over the kept picture of what stands still (OBJD word 101,
    /// byte 0xca, bit 0: 0x4aae0b, and 0x4aade2 for what a slot holds).
    pub animated: bool,
}

impl Definition {
    /// Whether the object cuts its own shape into the wall it is in.
    pub fn shapes_wall(&self) -> bool {
        matches!(self.wall_style, 22 | 23) && self.wall_shape != 0
    }

    /// Whether the object is drawn in a light of 1, held by the time of
    /// day's cap, whatever its room's light or its own glow (0x437adb to
    /// 0x437aed): its master's word 69 is 7, as for the pool's diving
    /// board and ladder.
    pub fn lit_at_brightest(&self) -> bool {
        self.master_word_69 == 7
    }

    /// Whether the object definition has any sprite graphics (`0x457588`:
    /// `OBJD` word 10 `graphics != 0` or word 4 `dynamic_base != 0`).
    pub(crate) fn has_graphics(&self) -> bool {
        self.graphics != 0 || self.dynamic_base != 0
    }
}

/// Install-level static lot art (`floors.iff`, `walls.iff`, `Sprites.iff`,
/// `lightMap.dat`) that depends only on [`Install`] and can be loaded in
/// parallel with [`Index`]/[`Catalog`] construction before assembling
/// [`Assets`].
pub struct BaseAssets {
    floors: Iff,
    walls: Iff,
    sprites: Option<Iff>,
    pools: Option<Pools>,
    global_palette: Option<Arc<Palette>>,
}

impl BaseAssets {
    pub fn load(install: &Install) -> Result<Self> {
        let read = |path: &str| -> Result<Iff> {
            let path = install.file(path)?;
            let bytes =
                std::fs::read(&path).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
            Ok(Iff::parse(bytes)?)
        };
        let sprites = install
            .file("GameData/Sprites.iff")
            .ok()
            .and_then(|path| std::fs::read(&path).ok())
            .and_then(|bytes| Iff::parse(bytes).ok());
        Ok(Self {
            floors: read("GameData/floors.iff")?,
            walls: read("GameData/walls.iff")?,
            sprites,
            pools: read_pools(install),
            global_palette: read_global_palette(install),
        })
    }
}

struct CachedImage {
    image: Image,
    spans: RowSpans,
}

impl CachedImage {
    fn from_sprite(image: Image) -> Self {
        let spans = RowSpans::for_sprite(&image);
        Self { image, spans }
    }

    fn from_water(image: Image) -> Self {
        let spans = RowSpans::for_water(&image);
        Self { image, spans }
    }
}

struct CachedQuad {
    images: [Image; 4],
    spans: [RowSpans; 4],
}

impl CachedQuad {
    fn from_images(images: [Image; 4]) -> Self {
        let spans = std::array::from_fn(|i| RowSpans::for_sprite(&images[i]));
        Self { images, spans }
    }
}

struct CachedTrimSet {
    images: Vec<Image>,
    spans: Vec<RowSpans>,
}

struct CachedGroup {
    parts: Vec<Part>,
    spans: Vec<RowSpans>,
}

struct PoolCorner {
    image: Image,
    spans: RowSpans,
    offset: [i32; 2],
}

struct CachedFile {
    iff: Iff,
    palettes: BTreeMap<u16, Option<Arc<Palette>>>,
    last_used: u64,
}

pub struct Assets {
    id: u64,
    index: Arc<Index>,
    catalog: Arc<Catalog>,
    pool: Arc<ArchivePool>,
    floors: Iff,
    walls: Iff,
    sprites: Option<Iff>,
    floor_plugins: BTreeMap<u16, SurfacePlugin>,
    wall_plugins: BTreeMap<u16, SurfacePlugin>,
    files: BTreeMap<usize, CachedFile>,
    file_use_clock: u64,
    floor_palettes: BTreeMap<u16, Option<Arc<Palette>>>,
    wall_palettes: BTreeMap<u16, Option<Arc<Palette>>>,
    sprite_palettes: BTreeMap<u16, Option<Arc<Palette>>>,
    headline_sprites: BTreeMap<(u16, usize), Option<HeadlineSprite>>,
    headline_pictures: BTreeMap<(u32, Zoom), Image>,
    /// Headline pictures looked for and not found.
    headline_misses: BTreeSet<(u32, Zoom)>,
    gray_palette: Palette,
    /// The game's global palette, for `SPR#` sets that name none
    /// ([`decode::legacy_palette`]).
    global_palette: Option<Arc<Palette>>,
    definitions: BTreeMap<u32, Option<Definition>>,
    floor_images: BTreeMap<(u16, usize), Option<CachedImage>>,
    pool_images: BTreeMap<(u8, usize), Option<CachedImage>>,
    pool_corners: BTreeMap<(u8, usize), Option<PoolCorner>>,
    water_images: BTreeMap<(u8, usize), Option<CachedImage>>,
    patterns: BTreeMap<(u16, usize), Option<CachedQuad>>,
    shapes: BTreeMap<(u16, bool, usize), Option<CachedQuad>>,
    groups: BTreeMap<(usize, u16, u32, usize), CachedGroup>,
    object_shapes: BTreeMap<(usize, u16, bool, usize), Option<CachedQuad>>,
    trims: BTreeMap<(bool, usize), CachedTrimSet>,
    pools: Option<Pools>,
    shadow_masks: BTreeMap<(usize, u8), Option<Mask>>,
}

/// Reads the game's global palette, `GameData/GlobalCLUT.pal`, as the
/// start-up code does (0x4140b2..0x4140d8 → 0x4b9100), reading no more
/// than `GLOBAL_PALETTE_READ` bytes of it (see
/// `global_palette_from_bytes`). None when it is missing or unreadable.
/// `sims-ui`'s thumbnails read it too: their `SPR#` sprites go through
/// the same sprite cache (0x4c8e0d).
pub fn read_global_palette(install: &Install) -> Option<Arc<Palette>> {
    use std::io::Read as _;
    let path = install.file("GameData/GlobalCLUT.pal").ok()?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(GLOBAL_PALETTE_READ)
        .read_to_end(&mut bytes)
        .ok()?;
    global_palette_from_bytes(&bytes).map(Arc::new)
}

/// The bitmap file and info headers 0x4b920d reads (14 and 40 bytes).
const BITMAP_HEADERS: usize = 14 + 40;
/// The most of `GlobalCLUT.pal` either form reads: the headers and 256
/// four-byte entries.
const GLOBAL_PALETTE_READ: u64 = (BITMAP_HEADERS + 256 * 4) as u64;

/// The palette a `GlobalCLUT.pal` file's bytes give (0x4b9136):
///
/// - a bitmap: "BM", both headers read whole and an info header bit count
///   (its word at byte 14) of 8 (0x4b9232..0x4b9262). Its colour count is
///   the info header's used colours (byte 32), or 256 when that is 0
///   (0x4b9264..0x4b9278), and that many entries of blue, green, red and a
///   spare byte follow the headers (0x4b916e..0x4b91b5);
/// - otherwise, from the file's start (0x4b9283), 256 entries of red,
///   green and blue (0x4b91b9..0x4b91fd).
///
/// None when the table is cut short or a bitmap's count is not positive:
/// the original leaves those entries as its stack held them. A bitmap
/// count past 256 reads 256 (the original's buffer holds 256).
fn global_palette_from_bytes(bytes: &[u8]) -> Option<Palette> {
    let header_word = |at: usize| {
        bytes
            .get(at..at + 2)
            .map(|w| u16::from_le_bytes([w[0], w[1]]))
    };
    if bytes.starts_with(b"BM") && bytes.len() >= BITMAP_HEADERS && header_word(14 + 14) == Some(8)
    {
        let used = i32::from_le_bytes(bytes[14 + 32..14 + 36].try_into().ok()?);
        let count = if used == 0 { 256 } else { used };
        if count <= 0 {
            return None;
        }
        let count = (count as usize).min(256);
        let table = bytes.get(BITMAP_HEADERS..BITMAP_HEADERS + count * 4)?;
        return Some(Palette(
            table
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[b, g, r, _]| [r, g, b])
                .collect(),
        ));
    }
    let table = bytes.get(..256 * 3)?;
    Some(Palette(table.as_chunks::<3>().0.to_vec()))
}

/// Reads `GameData/lightMap.dat` (the original opens "lightmap.dat" in
/// the game's data folder, 0x4b5700) and its pool maps, or None if it is
/// missing, unreadable or not the expected size.
fn read_pools(install: &Install) -> Option<Pools> {
    let path = install.file("GameData/lightMap.dat").ok()?;
    Pools::parse(&std::fs::read(path).ok()?)
}
