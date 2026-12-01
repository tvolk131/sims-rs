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
//! `legacy/crates/sims-render/src/walls.rs` and `floors.rs`.

use crate::camera::Zoom;
use crate::canvas::{Image, RowSpans};
use crate::pools::Pools;
use crate::shadows::{self, Mask};
use crate::{Error, Result};
use sims_content::{ArchivePool, Catalog, Index, Install, SurfacePlugin, Surfaces};
use sims_formats::execution::Slots;
use sims_formats::iff::Iff;
use sims_formats::sprite::{DrawGroup, Frame as SpriteFrame, LegacySpriteSet, Palette, SpriteSet};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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
    gray_palette: Palette,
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

impl Assets {
    pub fn new(install: &Install, index: Index, catalog: Catalog) -> Result<Self> {
        Self::new_shared(
            install,
            Arc::new(index),
            Arc::new(catalog),
            Arc::new(ArchivePool::new()),
        )
    }

    /// Creates [`Assets`] sharing an existing `Arc<Index>`, `Arc<Catalog>`,
    /// and `Arc<ArchivePool>` without duplicating index/catalog storage.
    pub fn new_shared(
        install: &Install,
        index: Arc<Index>,
        catalog: Arc<Catalog>,
        pool: Arc<ArchivePool>,
    ) -> Result<Self> {
        let (base_res, (floor_plugins, wall_plugins)) = std::thread::scope(|scope| {
            let plugins_handle = scope.spawn(|| Surfaces::plugins_with_pool(install, &pool));
            let base_res = BaseAssets::load(install);
            (
                base_res,
                plugins_handle
                    .join()
                    .expect("surface plugins worker panicked"),
            )
        });
        Ok(Self::from_base(
            base_res?,
            floor_plugins,
            wall_plugins,
            index,
            catalog,
            pool,
        ))
    }

    /// Assembles [`Assets`] from pre-loaded [`BaseAssets`], pre-scanned surface
    /// plug-ins, and shared `Arc<Index>`, `Arc<Catalog>`, and `Arc<ArchivePool>`.
    pub fn from_base(
        base: BaseAssets,
        floor_plugins: BTreeMap<u16, SurfacePlugin>,
        wall_plugins: BTreeMap<u16, SurfacePlugin>,
        index: Arc<Index>,
        catalog: Arc<Catalog>,
        pool: Arc<ArchivePool>,
    ) -> Self {
        Self {
            id: NEXT_ASSETS_ID.fetch_add(1, Ordering::Relaxed),
            floors: base.floors,
            walls: base.walls,
            sprites: base.sprites,
            floor_plugins,
            wall_plugins,
            index,
            catalog,
            pool,
            files: BTreeMap::new(),
            file_use_clock: 0,
            floor_palettes: BTreeMap::new(),
            wall_palettes: BTreeMap::new(),
            sprite_palettes: BTreeMap::new(),
            headline_sprites: BTreeMap::new(),
            headline_pictures: BTreeMap::new(),
            gray_palette: Palette(vec![[255, 255, 255]; 256]),
            definitions: BTreeMap::new(),
            floor_images: BTreeMap::new(),
            pool_images: BTreeMap::new(),
            pool_corners: BTreeMap::new(),
            water_images: BTreeMap::new(),
            patterns: BTreeMap::new(),
            shapes: BTreeMap::new(),
            groups: BTreeMap::new(),
            object_shapes: BTreeMap::new(),
            trims: BTreeMap::new(),
            pools: base.pools,
            shadow_masks: BTreeMap::new(),
        }
    }

    /// Unique identity of this immutable `Assets` instance (install + index +
    /// catalog), used by [`crate::LotCache`] to prevent sharing entries across
    /// distinct catalogs or installs.
    pub(crate) fn instance_id(&self) -> u64 {
        self.id
    }

    /// The lamps' pools of light, if the game's `lightMap.dat` is there
    /// and the size the original's layout gives. The original works the
    /// maps out itself when the file is missing (0x4bb5bc, 0x4a38b6);
    /// that is not ported, so without the file no pools are drawn.
    pub fn pools(&self) -> Option<&Pools> {
        self.pools.as_ref()
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Plug-in floor patterns (`.flr`) indexed by catalog key.
    pub fn floor_plugins(&self) -> &BTreeMap<u16, SurfacePlugin> {
        &self.floor_plugins
    }

    /// Plug-in wall patterns (`.wll`) indexed by catalog key.
    pub fn wall_plugins(&self) -> &BTreeMap<u16, SurfacePlugin> {
        &self.wall_plugins
    }

    /// Replaces the loaded headline sprite archive and clears decoded headline
    /// sprites, for synthetic tests.
    #[doc(hidden)]
    pub fn set_headline_sprites(&mut self, iff: Iff) {
        self.sprites = Some(iff);
        self.sprite_palettes.clear();
        self.headline_sprites.clear();
    }

    /// Inserts a synthetic kind-7 headline picture for `(guid, zoom)`, for tests.
    #[doc(hidden)]
    pub fn set_headline_picture(&mut self, guid: u32, zoom: Zoom, image: Image) {
        self.headline_pictures.insert((guid, zoom), image);
    }

    #[cfg(test)]
    pub(crate) fn synthetic_for_tests() -> Self {
        let mut empty = vec![0u8; 64];
        empty[..13].copy_from_slice(b"IFF FILE 2.5:");
        let floors = Iff::parse(empty.clone()).expect("empty iff");
        let walls = Iff::parse(empty).expect("empty iff");
        let index = Index {
            root: std::path::PathBuf::new(),
            mounts: Vec::new(),
            resources: Vec::new(),
            diagnostics: Vec::new(),
        };
        let catalog = Catalog {
            global: 0,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let base = BaseAssets {
            floors,
            walls,
            sprites: None,
            pools: None,
        };
        Self::from_base(
            base,
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(index),
            Arc::new(catalog),
            Arc::new(ArchivePool::new()),
        )
    }

    #[cfg(test)]
    pub(crate) fn insert_test_object(
        &mut self,
        guid: u32,
        group: u16,
        direction: u32,
        zoom: Zoom,
        parts: Vec<Part>,
    ) {
        let resource = self.definitions.len() + 1;
        self.definitions.insert(
            guid,
            Some(Definition {
                resource,
                graphic: group,
                graphics: 1,
                kind: 4,
                dynamic_base: 0,
                wall_style: 0,
                wall_shape: 0,
                slots: Vec::new(),
                shadow: None,
                shadow_strength: 0,
                master_word_69: 0,
                animated: false,
            }),
        );
        let spans = parts
            .iter()
            .map(|p| RowSpans::for_sprite(&p.image))
            .collect();
        self.groups.insert(
            (resource, group, direction, zoom.index()),
            CachedGroup { parts, spans },
        );
    }

    #[cfg(test)]
    pub(crate) fn set_test_object_animated(&mut self, guid: u32, animated: bool) {
        if let Some(Some(def)) = self.definitions.get_mut(&guid) {
            def.animated = animated;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_object_graphics(&mut self, guid: u32, graphics: u16, dynamic_base: i16) {
        if let Some(Some(def)) = self.definitions.get_mut(&guid) {
            def.graphics = graphics;
            def.dynamic_base = dynamic_base;
        }
    }

    #[cfg(test)]
    pub(crate) fn insert_test_floor(&mut self, id: u16, zoom: Zoom, image: Image) {
        self.floor_images
            .insert((id, zoom.index()), Some(CachedImage::from_sprite(image)));
    }

    #[cfg(test)]
    pub(crate) fn set_test_pools(&mut self, pools: Pools) {
        self.pools = Some(pools);
    }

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

    /// Built-in floor pattern IDs present in `GameData/floors.iff` (`1..=29`).
    pub fn builtin_floor_ids(&self) -> Vec<u16> {
        (1u16..=29)
            .filter(|&id| self.floors.get(b"SPR2", id).is_some())
            .collect()
    }

    /// Built-in wallpaper pattern IDs present in `GameData/walls.iff` (`1..=30`).
    pub fn builtin_wall_ids(&self) -> Vec<u16> {
        (1u16..=30)
            .filter(|&id| self.walls.get(b"SPR#", 1536 + id).is_some())
            .collect()
    }

    /// The floor's image at a zoom (0 far to 2 near), or None if the game
    /// has no such floor.
    pub fn floor(&mut self, id: u16, zoom: usize) -> Option<&Image> {
        self.floor_with_pools(id, zoom).map(|(img, _)| img)
    }

    /// Like [`Assets::floor`], also borrowing [`Assets::pools`] simultaneously
    /// so callers can shade floors without cloning the floor [`Image`].
    pub(crate) fn floor_with_pools(
        &mut self,
        id: u16,
        zoom: usize,
    ) -> Option<(&Image, Option<&Pools>)> {
        let floors = &self.floors;
        let floor_plugins = &self.floor_plugins;
        let floor_palettes = &mut self.floor_palettes;
        let pool = &self.pool;
        let pools = self.pools.as_ref();
        let entry = self
            .floor_images
            .entry((id, zoom))
            .or_insert_with(|| {
                if let Some(plugin) = floor_plugins.get(&id) {
                    let bytes = plugin.resource.read_with(pool).ok()?;
                    let iff = Iff::parse(bytes).ok()?;
                    let sprite = plugin.local.checked_add([0, 256, 512][zoom])?;
                    let chunk = iff.get(b"SPR2", sprite)?;
                    let data = iff.data(chunk);
                    let frame = SpriteSet::parse(data).ok()?.decode(data, 0, &iff).ok()?;
                    return Some(CachedImage::from_sprite(frame.into()));
                }
                let sprite = id.checked_add([0, 256, 512][zoom])?;
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, 0, floors, floor_palettes)?;
                Some(CachedImage::from_sprite(frame.into()))
            })
            .as_ref()?;
        Some((&entry.image, pools))
    }

    /// A swimming pool water/coping sprite (`Arry 9`, `0x4ae68f`–`0x4ae6cc`)
    /// for rotated connectivity mask `mask` (`0..=15`: `SPR2 0x400 + zoom * 16 + mask`,
    /// frame 0) at `zoom` (`0` far to `2` near), or `None` if absent.
    pub fn pool_tile(&mut self, mask: u8, zoom: usize) -> Option<&Image> {
        self.pool_tile_with_pools(mask, zoom).map(|(img, _)| img)
    }

    /// Like [`Assets::pool_tile`], also borrowing [`Assets::pools`] simultaneously.
    pub(crate) fn pool_tile_with_pools(
        &mut self,
        mask: u8,
        zoom: usize,
    ) -> Option<(&Image, Option<&Pools>)> {
        if mask >= 16 || zoom >= 3 {
            return None;
        }
        let floors = &self.floors;
        let floor_palettes = &mut self.floor_palettes;
        let pools = self.pools.as_ref();
        let entry = self
            .pool_images
            .entry((mask, zoom))
            .or_insert_with(|| {
                let sprite = 0x400u16 + (zoom as u16) * 16 + u16::from(mask);
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, 0, floors, floor_palettes)?;
                Some(CachedImage::from_sprite(frame.into()))
            })
            .as_ref()?;
        Some((&entry.image, pools))
    }

    /// One inner-corner swimming pool coping patch (`Arry 9`, `0x4ae736`–`0x4ae839`,
    /// `SPR2 0x430 + zoom * 4 + corner`, frame 0) and its sprite frame `[x, y]`
    /// placement offset (`0x4c817e`–`0x4c8189`), for `corner` in `0..4` and
    /// `zoom` in `0..3`.
    pub fn pool_corner(&mut self, corner: u8, zoom: usize) -> Option<(&Image, [i32; 2])> {
        self.pool_corner_with_pools(corner, zoom)
            .map(|(img, off, _)| (img, off))
    }

    /// Like [`Assets::pool_corner`], also borrowing [`Assets::pools`] simultaneously.
    pub(crate) fn pool_corner_with_pools(
        &mut self,
        corner: u8,
        zoom: usize,
    ) -> Option<(&Image, [i32; 2], Option<&Pools>)> {
        if corner >= 4 || zoom >= 3 {
            return None;
        }
        let floors = &self.floors;
        let floor_palettes = &mut self.floor_palettes;
        let pools = self.pools.as_ref();
        let corner = self
            .pool_corners
            .entry((corner, zoom))
            .or_insert_with(|| {
                let sprite = 0x430u16 + (zoom as u16) * 4 + u16::from(corner);
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, 0, floors, floor_palettes)?;
                let offset = [frame.x, frame.y];
                let image: Image = frame.into();
                let spans = RowSpans::for_sprite(&image);
                Some(PoolCorner {
                    image,
                    spans,
                    offset,
                })
            })
            .as_ref()?;
        Some((&corner.image, corner.offset, pools))
    }

    /// A pond/natural water overlay sprite (`Arry 10`, `0x4afa97`–`0x4afad8`,
    /// `GameData/floors.iff` `SPR2 0x800 + mask`, frame `2 - zoom`: `2` far,
    /// `1` medium, `0` near) for rotated connectivity mask `mask` in `0..=15`
    /// and `zoom` in `0..3`.
    ///
    /// In `Sims.exe`'s water blitter (`0x4c1eea`–`0x4c2059` → `0x4c6594`),
    /// each pixel's first byte (the SPR2 depth channel) is an 8-bit alpha
    /// mask quantized to 5 bits (`z >> 3`: `0` transparent, `1..=30` blended
    /// over terrain via `0x49a60b`, `31` opaque), rather than a sprite depth
    /// byte. We store that byte directly in `rgba[i * 4 + 3]` and clear
    /// `image.depth`.
    pub fn water_tile(&mut self, mask: u8, zoom: usize) -> Option<&Image> {
        if mask >= 16 || zoom >= 3 {
            return None;
        }
        let floors = &self.floors;
        let floor_palettes = &mut self.floor_palettes;
        self.water_images
            .entry((mask, zoom))
            .or_insert_with(|| {
                let sprite = 0x800u16 + u16::from(mask);
                let frame_index = 2 - zoom;
                let chunk = floors.get(b"SPR2", sprite)?;
                let data = floors.data(chunk);
                let frame = decode_spr2_with_cache(data, frame_index, floors, floor_palettes)?;
                let mut image: Image = frame.into();
                if let Some(alpha) = image.depth.take() {
                    for (px, a) in image.rgba.as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
                        if px[3] != 0 {
                            px[3] = a;
                        }
                    }
                }
                Some(CachedImage::from_water(image))
            })
            .as_ref()
            .map(|c| &c.image)
    }

    /// The floor shadow mask of a shadow code at a zoom (0 far to 2 near),
    /// or None if the code has none or the game lacks its sprites (see
    /// [`crate::shadows`]).
    pub fn shadow_mask(&mut self, zoom: usize, code: u8) -> Option<&Mask> {
        let floors = &self.floors;
        self.shadow_masks
            .entry((zoom, code))
            .or_insert_with(|| {
                let step = u16::try_from(zoom).ok()?;
                if let Some(drawn) = shadows::DRAWN.iter().position(|&c| c == code) {
                    let id = 0x300 + 0x10 * drawn as u16 + 0x20 * step;
                    return drawn_mask(floors, id);
                }
                let tile = tile_mask(floors, 0x100 * step)?;
                shadows::generate(&tile, code)
            })
            .as_ref()
    }

    /// The four frames of a wall pattern at a zoom, with its own palette.
    pub fn pattern(&mut self, id: u16, zoom: usize) -> Option<&[Image; 4]> {
        let walls = &self.walls;
        let wall_plugins = &self.wall_plugins;
        let wall_palettes = &mut self.wall_palettes;
        let pool = &self.pool;
        self.patterns
            .entry((id, zoom))
            .or_insert_with(|| {
                if let Some(plugin) = wall_plugins.get(&id) {
                    let bytes = plugin.resource.read_with(pool).ok()?;
                    let iff = Iff::parse(bytes).ok()?;
                    let candidates = [
                        plugin.local.checked_add([1536, 1792, 2048][zoom]),
                        plugin.local.checked_add([0, 1792, 2048][zoom]),
                        plugin.local.checked_add([0, 256, 512][zoom]),
                    ];
                    let chunk = candidates
                        .into_iter()
                        .flatten()
                        .find_map(|sprite| iff.get(b"SPR#", sprite))?;
                    let data = iff.data(chunk);
                    let set = LegacySpriteSet::parse(data).ok()?;
                    let palt_id = set.palette_id()?;
                    let palt_chunk = iff.get(b"PALT", palt_id)?;
                    let palette = Palette::parse(iff.data(palt_chunk)).ok()?;
                    let images = four(|i| {
                        set.decode_with_palette(data, i, &palette)
                            .ok()
                            .map(Image::from)
                    })?;
                    return Some(CachedQuad::from_images(images));
                }
                let sprite = id.checked_add([1536, 1792, 2048][zoom])?;
                let chunk = walls.get(b"SPR#", sprite)?;
                let data = walls.data(chunk);
                let set = LegacySpriteSet::parse(data).ok()?;
                let palt_id = set.palette_id()?;
                let palette = cached_iff_palette(walls, palt_id, wall_palettes)?;
                let images = four(|i| {
                    set.decode_with_palette(data, i, &palette)
                        .ok()
                        .map(Image::from)
                })?;
                Some(CachedQuad::from_images(images))
            })
            .as_ref()
            .map(|q| &q.images)
    }

    /// The four frames of a wall shape at a zoom. Only their alpha means
    /// anything.
    pub fn shape(&mut self, style: u16, cut: bool, zoom: usize) -> Option<&[Image; 4]> {
        let walls = &self.walls;
        let gray = &self.gray_palette;
        self.shapes
            .entry((style, cut, zoom))
            .or_insert_with(|| {
                let sprite = style
                    .checked_mul(2)?
                    .checked_add(u16::from(cut) + [0, 512, 1024][zoom])?;
                let chunk = walls.get(b"SPR#", sprite)?;
                let data = walls.data(chunk);
                let set = LegacySpriteSet::parse(data).ok()?;
                let images =
                    four(|i| set.decode_with_palette(data, i, gray).ok().map(Image::from))?;
                Some(CachedQuad::from_images(images))
            })
            .as_ref()
            .map(|q| &q.images)
    }

    /// The wall-top trim frames at a zoom, for standing or cut walls. Empty
    /// if the game lacks them, or if they hold far more pixels than the
    /// game's do. A cut trim's frame carries its depth sprite's bytes as
    /// its depth (255 where nothing is drawn), when the game has a frame
    /// of the same size for it; the original draws the two together and
    /// draws neither without both (0x4c8b1f).
    pub fn trim(&mut self, cut: bool, zoom: Zoom) -> &[Image] {
        /// The frames the corner table can name.
        const FRAMES: usize = 46;
        /// The game's trims are a few thousand pixels at the near zoom.
        const BUDGET: usize = 1 << 20;
        let walls = &self.walls;
        let wall_palettes = &mut self.wall_palettes;
        let entry = self.trims.entry((cut, zoom.index())).or_insert_with(|| {
            let empty = || CachedTrimSet {
                images: Vec::new(),
                spans: Vec::new(),
            };
            let id = if cut { 5120 } else { 4096 } + zoom.index() as u16;
            let Some(chunk) = walls.get(b"SPR#", id) else {
                return empty();
            };
            let data = walls.data(chunk);
            let Ok(set) = LegacySpriteSet::parse(data) else {
                return empty();
            };
            let Some(palt_id) = set.palette_id() else {
                return empty();
            };
            let Some(palette) = cached_iff_palette(walls, palt_id, wall_palettes) else {
                return empty();
            };
            // The depth sprite has no palette of its own: decode it with
            // one that maps each byte to itself.
            let bytes = Palette((0..=255u8).map(|v| [v; 3]).collect());
            let depth = cut
                .then(|| walls.get(b"SPR#", 6144 + zoom.index() as u16))
                .flatten()
                .map(|chunk| walls.data(chunk))
                .and_then(|data| Some((data, LegacySpriteSet::parse(data).ok()?)));
            let mut images = Vec::new();
            let mut spans = Vec::new();
            let mut pixels = 0usize;
            for i in 0..set.frames.len().min(FRAMES) {
                let Ok(frame) = set.decode_with_palette(data, i, &palette) else {
                    return empty();
                };
                pixels = pixels.saturating_add(frame.rgba.len() / 4);
                if pixels > BUDGET {
                    return empty();
                }
                let mut image = Image::from(frame);
                let found = depth
                    .as_ref()
                    .and_then(|(data, set)| set.decode_with_palette(data, i, &bytes).ok());
                if let Some(found) = found
                    && (found.width, found.height) == (image.width as u32, image.height as u32)
                {
                    let raw = found
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| if p[3] == 0 { 255 } else { p[0] })
                        .collect();
                    image.depth = Some(raw);
                }
                spans.push(RowSpans::for_sprite(&image));
                images.push(image);
            }
            CachedTrimSet { images, spans }
        });
        &entry.images
    }

    /// The parts of an object's definition the renderer uses.
    pub fn definition(&mut self, guid: u32) -> Option<Definition> {
        self.definition_ref(guid).cloned()
    }

    /// Borrowed view of an object's [`Definition`], avoiding per-call clones
    /// of its `slots` vector on the render hot path.
    pub(crate) fn definition_ref(&mut self, guid: u32) -> Option<&Definition> {
        if !self.definitions.contains_key(&guid) {
            let found = self.load_definition(guid);
            self.definitions.insert(guid, found);
        }
        self.definitions.get(&guid).and_then(Option::as_ref)
    }

    /// Borrowed `(pattern, shape, pools)` for a wall face without cloning
    /// either sprite image. `opening` is `(resource, wall_shape)` for a wall
    /// opening object when `style` is 22 or 23 and not cut.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn wall_parts(
        &mut self,
        pattern: u16,
        style: u16,
        opening: Option<(usize, u16)>,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &Image, Option<&Pools>)> {
        // Ensure both caches are populated before taking shared references.
        self.pattern(pattern, zoom)?;
        let use_plain_cut = cut && style == 22;
        let use_object = !use_plain_cut && matches!(style, 22 | 23) && opening.is_some();
        if use_object {
            let (resource, wall_shape) = opening?;
            self.ensure_object_shape(resource, wall_shape, false, zoom)?;
        } else {
            let (s_style, s_cut) = if use_plain_cut {
                (1, true)
            } else {
                (style, cut)
            };
            self.shape(s_style, s_cut, zoom)?;
        }
        let pat = &self.patterns.get(&(pattern, zoom))?.as_ref()?.images[frame];
        let shp = if use_object {
            let (resource, wall_shape) = opening?;
            &self
                .object_shapes
                .get(&(resource, wall_shape, false, zoom))?
                .as_ref()?
                .images[frame]
        } else {
            let (s_style, s_cut) = if use_plain_cut {
                (1, true)
            } else {
                (style, cut)
            };
            &self.shapes.get(&(s_style, s_cut, zoom))?.as_ref()?.images[frame]
        };
        Some((pat, shp, self.pools.as_ref()))
    }

    /// Borrowed `(pattern, shape)` for an edge-on diagonal cap strip
    /// (pattern 252, shape 9, frame 3) without cloning either sprite.
    pub(crate) fn edge_on_strip_parts(&mut self, zoom: usize) -> Option<(&Image, &Image)> {
        self.pattern(252, zoom)?;
        self.shape(9, false, zoom)?;
        let pat = &self.patterns.get(&(252, zoom))?.as_ref()?.images[3];
        let shp = &self.shapes.get(&(9, false, zoom))?.as_ref()?.images[3];
        Some((pat, shp))
    }

    fn ensure_object_shape(
        &mut self,
        resource: usize,
        wall_shape: u16,
        cut: bool,
        zoom: usize,
    ) -> Option<&[Image; 4]> {
        let key = (resource, wall_shape, cut, zoom);
        if !self.object_shapes.contains_key(&key) {
            let id = wall_shape.checked_add(u16::from(cut) * 3 + zoom as u16);
            let shape = id.and_then(|id| {
                self.ensure_file(resource)?;
                let iff = &self.files.get(&resource)?.iff;
                let chunk = iff.get(b"SPR#", id)?;
                let data = iff.data(chunk);
                let set = LegacySpriteSet::parse(data).ok()?;
                let images = four(|i| {
                    set.decode_with_palette(data, i, &self.gray_palette)
                        .ok()
                        .map(Image::from)
                })?;
                Some(CachedQuad::from_images(images))
            });
            self.object_shapes.insert(key, shape);
        }
        self.object_shapes[&key].as_ref().map(|q| &q.images)
    }

    fn load_definition(&mut self, guid: u32) -> Option<Definition> {
        let object = self.catalog.object(guid)?.clone();
        let iff = self.file(object.resource)?;
        let chunk = iff.get(b"OBJD", object.chunk)?;
        let data = iff.data(chunk);
        let word = |n: usize| {
            data.get(n * 2..n * 2 + 2)
                .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
        };
        let slots = iff
            .get(b"SLOT", word(20) as u16)
            .and_then(|c| Slots::parse(iff.data(c)).ok())
            .map(|s| {
                s.entries
                    .iter()
                    .filter(|e| e.kind == 0)
                    .map(|e| [e.offset[0], e.offset[1], slot_height(e.height, e.offset[2])])
                    .collect()
            })
            .unwrap_or_default();
        let shadow = shadow_code(iff, &word);
        let master_word_69 = master_word(iff, &word, LIT_AT_BRIGHTEST);
        Some(Definition {
            resource: object.resource,
            graphic: word(3) as u16,
            graphics: word(4) as u16,
            kind: word(9),
            dynamic_base: word(0x80 / 2),
            wall_style: word(0x5c / 2),
            wall_shape: word(0xa2 / 2) as u16,
            slots,
            shadow,
            shadow_strength: word(SHADOW_STRENGTH),
            master_word_69,
            animated: word(ANIMATED) & 1 != 0,
        })
    }

    fn ensure_file(&mut self, resource: usize) -> Option<()> {
        self.file_use_clock = self.file_use_clock.wrapping_add(1);
        let stamp = self.file_use_clock;
        if let Some(entry) = self.files.get_mut(&resource) {
            entry.last_used = stamp;
            return Some(());
        }
        let bytes = self
            .index
            .resources
            .get(resource)?
            .read_with(&self.pool)
            .ok()?;
        let iff = Iff::parse(bytes).ok()?;
        if self.files.len() >= MAX_CACHED_FILES
            && let Some((&oldest_key, _)) = self.files.iter().min_by_key(|(_, v)| v.last_used)
        {
            self.files.remove(&oldest_key);
        }
        self.files.insert(
            resource,
            CachedFile {
                iff,
                palettes: BTreeMap::new(),
                last_used: stamp,
            },
        );
        Some(())
    }

    fn file(&mut self, resource: usize) -> Option<&Iff> {
        self.ensure_file(resource)?;
        self.files.get(&resource).map(|e| &e.iff)
    }

    /// Like [`Assets::group`], keyed by `resource` directly so callers don't
    /// need to clone [`Definition`].
    pub(crate) fn group_by_resource(
        &mut self,
        resource: usize,
        group: u16,
        direction: u32,
        zoom: usize,
    ) -> &[Part] {
        let key = (resource, group, direction, zoom);
        if !self.groups.contains_key(&key) {
            let parts = if self.ensure_file(resource).is_some() {
                let entry = self.files.get_mut(&resource).expect("just inserted");
                load_group_cached(
                    &entry.iff,
                    group,
                    direction,
                    zoom as u32 + 1,
                    &mut entry.palettes,
                )
            } else {
                Vec::new()
            };
            let spans = parts
                .iter()
                .map(|p| RowSpans::for_sprite(&p.image))
                .collect();
            self.groups.insert(key, CachedGroup { parts, spans });
        }
        &self.groups[&key].parts
    }

    /// Read-only cached sprite accessors (called after main-thread warm-up so
    /// parallel horizontal-band rasterization borrows `&Image` and `&RowSpans`
    /// with zero locking or mutation).
    pub(crate) fn floor_cached(&self, id: u16, zoom: usize) -> Option<(&Image, &RowSpans)> {
        let c = self.floor_images.get(&(id, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn pool_tile_cached(&self, mask: u8, zoom: usize) -> Option<(&Image, &RowSpans)> {
        let c = self.pool_images.get(&(mask, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn pool_corner_cached(
        &self,
        corner: u8,
        zoom: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let c = self.pool_corners.get(&(corner, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn water_tile_cached(&self, mask: u8, zoom: usize) -> Option<(&Image, &RowSpans)> {
        let c = self.water_images.get(&(mask, zoom))?.as_ref()?;
        Some((&c.image, &c.spans))
    }

    pub(crate) fn pattern_cached(
        &self,
        id: u16,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let q = self.patterns.get(&(id, zoom))?.as_ref()?;
        Some((&q.images[frame], &q.spans[frame]))
    }

    pub(crate) fn shape_cached(
        &self,
        style: u16,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let q = self.shapes.get(&(style, cut, zoom))?.as_ref()?;
        Some((&q.images[frame], &q.spans[frame]))
    }

    pub(crate) fn object_shape_cached(
        &self,
        resource: usize,
        wall_shape: u16,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let q = self
            .object_shapes
            .get(&(resource, wall_shape, cut, zoom))?
            .as_ref()?;
        Some((&q.images[frame], &q.spans[frame]))
    }

    pub(crate) fn trim_cached(
        &self,
        cut: bool,
        zoom: usize,
        frame: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let t = self.trims.get(&(cut, zoom))?;
        Some((t.images.get(frame)?, t.spans.get(frame)?))
    }

    pub(crate) fn group_part_cached(
        &self,
        resource: usize,
        group: u16,
        direction: u32,
        zoom: usize,
        part_idx: usize,
    ) -> Option<(&Image, &RowSpans)> {
        let g = self.groups.get(&(resource, group, direction, zoom))?;
        Some((&g.parts.get(part_idx)?.image, g.spans.get(part_idx)?))
    }

    pub(crate) fn shadow_mask_cached(&self, zoom: usize, code: u8) -> Option<&Mask> {
        self.shadow_masks.get(&(zoom, code))?.as_ref()
    }

    /// The sprites of draw group `group` of an object's file, for a view
    /// direction (one bit of 1, 4, 16 and 64) and zoom (0 far to 2 near).
    /// Empty if the group or the view is missing.
    pub fn group(
        &mut self,
        definition: &Definition,
        group: u16,
        direction: u32,
        zoom: usize,
    ) -> &[Part] {
        self.group_by_resource(definition.resource, group, direction, zoom)
    }

    /// The resource index of a definition (for `group_by_resource` /
    /// `wall_parts`).
    pub(crate) fn resource_of(definition: &Definition) -> usize {
        definition.resource
    }
}

impl Assets {
    /// The four frames of the wall shape an object cuts into its wall
    /// (the old prototype's `load_object_wall_shapes` in
    /// `legacy/crates/sims-content/src/surfaces.rs`).
    pub fn object_shape(
        &mut self,
        definition: &Definition,
        cut: bool,
        zoom: usize,
    ) -> Option<&[Image; 4]> {
        self.ensure_object_shape(definition.resource, definition.wall_shape, cut, zoom)
    }
}

/// The height a SLOT entry holds its object at, in height units: set by
/// the entry's height category (low table 2.5, table and end table 4,
/// counter 4.05), or the entry's own z for the categories that keep it.
/// This is the original's conversion as the old prototype read it and
/// checked against the original's values
/// (`legacy/crates/sims-vm/src/routing.rs`, `containment_height`).
pub fn slot_height(category: i32, z: f32) -> f32 {
    match category {
        1 => 0.0,
        2 => 2.5,
        3 | 8 => 4.0,
        4 => f32::from_bits(0x4081_999a),
        _ => z,
    }
}

/// Reads `GameData/lightMap.dat` (the original opens "lightmap.dat" in
/// the game's data folder, 0x4b5700) and its pool maps, or None if it is
/// missing, unreadable or not the expected size.
fn read_pools(install: &Install) -> Option<Pools> {
    let path = install.file("GameData/lightMap.dat").ok()?;
    Pools::parse(&std::fs::read(path).ok()?)
}

/// Definition words of the floor shadow: the tile's place in its group
/// (high byte x, low byte y), the word that keeps a tile out of its
/// neighbours' shadow, the shadow word and the strength.
const GROUP: usize = 10;
const GROUP_PLACE: usize = 11;
const SHADOW_SKIP: usize = 56;
const SHADOW: usize = 57;
const SHADOW_STRENGTH: usize = 0x9e / 2;
/// The master's word that, at 7, lights the object at the brightest
/// (byte 0x8a, 0x437adb).
const LIT_AT_BRIGHTEST: usize = 0x8a / 2;
/// The word whose bit 0 has an object drawn with what moves (byte 0xca).
const ANIMATED: usize = 0xca / 2;

/// Word `n` of the master of the definition whose words `word` gives
/// (0x45728d): the definition itself unless it is a tile of a group (its
/// group word not 0), else the first definition in the file, in resource
/// order, of the same group and place -1 (`sims-vm` `group_master`). 0 if
/// the group has none; the original would read through a null pointer.
fn master_word(iff: &Iff, word: &impl Fn(usize) -> i16, n: usize) -> i16 {
    let group = word(GROUP);
    if group == 0 {
        return word(n);
    }
    let words = |chunk| {
        let data = iff.data(chunk);
        move |n: usize| {
            data.get(n * 2..n * 2 + 2)
                .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
        }
    };
    iff.resource_order(b"OBJD")
        .ok()
        .and_then(|order| {
            order
                .into_iter()
                .map(words)
                .find(|w| w(GROUP) == group && w(GROUP_PLACE) == -1)
        })
        .map_or(0, |w| w(n))
}

/// The shadow code of a definition whose words `word` gives, among the
/// definitions of its file (0x4573e7, see [`crate::shadows`]).
fn shadow_code(iff: &Iff, word: &impl Fn(usize) -> i16) -> Option<u8> {
    if word(SHADOW) == -1 {
        return None;
    }
    let group = word(GROUP);
    if group == 0 {
        return Some(word(SHADOW) as u8);
    }
    let places: Vec<u16> = iff
        .all(b"OBJD")
        .filter_map(|chunk| {
            let data = iff.data(chunk);
            let w = |n: usize| {
                data.get(n * 2..n * 2 + 2)
                    .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
            };
            (w(GROUP) == group && w(SHADOW_SKIP) == 0 && w(SHADOW) != -1)
                .then(|| w(GROUP_PLACE) as u16)
        })
        .collect();
    let place = word(GROUP_PLACE);
    // The original refuses a negative place, then packs the rest as a
    // word with only `y`'s low byte (0x43ac5c, 0x43185a), so a `y` of 256
    // wraps to 0.
    let shaded =
        |x: i32, y: i32| x >= 0 && y >= 0 && places.contains(&(((x << 8) | (y & 0xff)) as u16));
    Some(shadows::group_code(
        i32::from(place >> 8),
        i32::from(place & 0xff),
        shaded,
    ))
}

/// One SPR2 frame of `floors.iff` as palette indices: its width, height,
/// transparent index and, for each pixel, the index or None where the
/// frame draws nothing.
fn indices(floors: &Iff, id: u16) -> Option<(usize, usize, u8, Vec<Option<u8>>)> {
    let data = floors.data(floors.get(b"SPR2", id)?);
    let set = SpriteSet::parse(data).ok()?;
    let frame = data.get(set.frames.first()?.clone())?;
    let transparent = *frame.get(10)?;
    let identity = Palette((0..=255u8).map(|i| [i; 3]).collect());
    let decoded = sims_formats::sprite::Frame::decode(frame, &identity).ok()?;
    let pixels = decoded
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (p[3] != 0).then_some(p[0]))
        .collect();
    Some((
        decoded.width as usize,
        decoded.height as usize,
        transparent,
        pixels,
    ))
}

/// A floor tile's shape for working out shadow masks: its indices, 255
/// where it draws nothing or its transparent index (0x4a3cd3 and its
/// decoder).
fn tile_mask(floors: &Iff, id: u16) -> Option<Mask> {
    let (width, height, transparent, pixels) = indices(floors, id)?;
    let values = pixels
        .into_iter()
        .map(|p| p.filter(|&i| i != transparent).unwrap_or(255))
        .collect();
    Some(Mask {
        width,
        height,
        values,
    })
}

/// A hand-drawn shadow mask: its indices, with the transparent index
/// where it draws nothing, and the runs of the transparent index at each
/// row's two ends made 255 (0x4c90c1, 0x4c92af).
fn drawn_mask(floors: &Iff, id: u16) -> Option<Mask> {
    let (width, height, transparent, pixels) = indices(floors, id)?;
    let mut values: Vec<u8> = pixels
        .into_iter()
        .map(|p| p.unwrap_or(transparent))
        .collect();
    for row in values.chunks_mut(width.max(1)) {
        for v in row.iter_mut().take_while(|v| **v == transparent) {
            *v = 255;
        }
        for v in row.iter_mut().rev().take_while(|v| **v == transparent) {
            *v = 255;
        }
    }
    Some(Mask {
        width,
        height,
        values,
    })
}

fn four(mut frame: impl FnMut(usize) -> Option<Image>) -> Option<[Image; 4]> {
    Some([frame(0)?, frame(1)?, frame(2)?, frame(3)?])
}

fn cached_iff_palette(
    iff: &Iff,
    palt_id: u16,
    cache: &mut BTreeMap<u16, Option<Arc<Palette>>>,
) -> Option<Arc<Palette>> {
    cache
        .entry(palt_id)
        .or_insert_with(|| {
            let chunk = iff.get(b"PALT", palt_id)?;
            Palette::parse(iff.data(chunk)).ok().map(Arc::new)
        })
        .clone()
}

fn spr2_palette_id(set: &SpriteSet, frame: &[u8]) -> Option<u16> {
    let stored = u16::from_le_bytes([*frame.get(8)?, *frame.get(9)?]);
    let palette = if set.version == 1000 || stored == 0 || stored == 0xA3A3 {
        set.default_palette
    } else {
        u32::from(stored)
    };
    u16::try_from(palette).ok()
}

fn decode_spr2_with_cache(
    data: &[u8],
    index: usize,
    iff: &Iff,
    cache: &mut BTreeMap<u16, Option<Arc<Palette>>>,
) -> Option<SpriteFrame> {
    let set = SpriteSet::parse(data).ok()?;
    let range = set.frames.get(index)?;
    let frame = data.get(range.clone())?;
    let palt_id = spr2_palette_id(&set, frame)?;
    let palette = cached_iff_palette(iff, palt_id, cache)?;
    SpriteFrame::decode(frame, &palette).ok()
}

/// OBJD word indices used for kind-7 headline picture resolution and fallback
/// (`0x4cc3b9..0x4cc509`).
const BASE_GRAPHIC: usize = 3;
const GRAPHICS_COUNT: usize = 4;
const CATALOG_STRINGS: usize = 0x52 / 2;
const DEFAULT_DIRECTION: usize = 0x7a / 2;

/// Reads a legacy `SPR#` frame's signed horizontal `left` origin (`0x4c19b1`).
fn legacy_spr_frame_left(data: &[u8], set: &LegacySpriteSet, frame: usize) -> Option<i32> {
    let raw_version = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?);
    let big_endian = !matches!(raw_version, 502..=505);
    let range = set.frames.get(frame)?;
    let left_bytes: [u8; 2] = data
        .get(range.start + 2..range.start + 4)?
        .try_into()
        .ok()?;
    Some(i32::from(if big_endian {
        i16::from_be_bytes(left_bytes)
    } else {
        i16::from_le_bytes(left_bytes)
    }))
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

/// Renders an object's lead `DGRP` into a square `target x target` RGBA image
/// with transparent background (`alpha = 0`) for kind-7 headline fallback when
/// pre-baked `BMP_` chunks are absent (`0x4cc478..0x4cc509`).
fn render_dgrp_headline_fallback(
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
        .find(|v| v.direction == preferred_dir && v.zoom == zoom_level)
        .or_else(|| dgrp.views.iter().find(|v| v.zoom == zoom_level))
        .or_else(|| dgrp.views.first())?;
    let mut palettes = BTreeMap::new();
    let parts = load_group_cached(iff, group, view.direction, view.zoom, &mut palettes);
    if parts.is_empty() {
        return None;
    }
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for part in &parts {
        let (Ok(w), Ok(h)) = (
            i32::try_from(part.image.width),
            i32::try_from(part.image.height),
        ) else {
            continue;
        };
        let x0 = part.offset[0];
        let y0 = part.offset[1].saturating_sub(h);
        min_x = min_x.min(x0);
        min_y = min_y.min(y0);
        max_x = max_x.max(x0.saturating_add(w));
        max_y = max_y.max(y0.saturating_add(h));
    }
    let bw = usize::try_from(max_x.saturating_sub(min_x)).ok()?;
    let bh = usize::try_from(max_y.saturating_sub(min_y)).ok()?;
    if bw == 0 || bh == 0 || bw > 1024 || bh > 1024 {
        return None;
    }
    let side = bw.max(bh);
    let pad_x = (side - bw) / 2;
    let pad_y = (side - bh) / 2;
    let mut canvas = vec![0u8; side * side * 4];
    let mut any_opaque = false;
    for part in &parts {
        let h = i32::try_from(part.image.height).ok()?;
        let x0 = (part.offset[0] - min_x) as usize + pad_x;
        let y0 = (part.offset[1] - h - min_y) as usize + pad_y;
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
fn headline_picture_from_iff(iff: &Iff, chunk_id: u16, kind: u16, zoom: Zoom) -> Option<Image> {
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

fn load_group_cached(
    iff: &Iff,
    group: u16,
    direction: u32,
    zoom: u32,
    palettes: &mut BTreeMap<u16, Option<Arc<Palette>>>,
) -> Vec<Part> {
    let Some(chunk) = iff.get(b"DGRP", group) else {
        return Vec::new();
    };
    let Ok(dgrp) = DrawGroup::parse(iff.data(chunk)) else {
        return Vec::new();
    };
    let Some(view) = dgrp
        .views
        .iter()
        .find(|v| v.direction == direction && v.zoom == zoom)
    else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    for s in &view.sprites {
        let Ok(id) = u16::try_from(s.id) else {
            continue;
        };
        let (frame, left, legacy_no_depth) = if let Some(chunk) = iff.get(b"SPR2", id) {
            let Some(f) = decode_spr2_with_cache(iff.data(chunk), s.frame as usize, iff, palettes)
            else {
                continue;
            };
            (f, 0, false)
        } else if let Some(chunk) = iff.get(b"SPR#", id) {
            let data = iff.data(chunk);
            let Ok(set) = LegacySpriteSet::parse(data) else {
                continue;
            };
            let Some(left) = legacy_spr_frame_left(data, &set, s.frame as usize) else {
                continue;
            };
            let Some(palt_id) = set.palette_id() else {
                continue;
            };
            let Some(palette) = cached_iff_palette(iff, palt_id, palettes) else {
                continue;
            };
            let Ok(f) = set.decode_with_palette(data, s.frame as usize, &palette) else {
                continue;
            };
            (f, left, true)
        } else {
            continue;
        };
        if frame.width == 0 || frame.height == 0 {
            continue;
        }
        let image = Image::from(frame);
        parts.push(Part {
            offset: [s.x.saturating_add(left), s.y],
            flip: s.flags & 1 != 0,
            luminous: s.flags & 4 != 0,
            legacy_no_depth,
            object: s.object,
            sprite: id,
            image,
        });
    }
    parts
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An IFF holding an OBJD per word list, each set at the given words.
    fn definitions(objects: &[&[(usize, i16)]]) -> Iff {
        let mut bytes = vec![0; 64];
        bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
        for (id, words) in objects.iter().enumerate() {
            let mut data = vec![0u8; 2 * (SHADOW_STRENGTH + 1)];
            for &(n, w) in *words {
                data[n * 2..n * 2 + 2].copy_from_slice(&w.to_le_bytes());
            }
            bytes.extend(b"OBJD");
            bytes.extend((76 + data.len() as u32).to_be_bytes());
            bytes.extend((id as u16 + 128).to_be_bytes());
            bytes.extend(0u16.to_be_bytes());
            bytes.extend([0; 64]);
            bytes.extend(data);
        }
        Iff::parse(bytes).expect("a well-formed file")
    }

    #[test]
    fn a_group_neighbour_wraps_in_the_places_low_byte() {
        // Two tiles of one group: one at place 0x00ff, one at 0x0000. The
        // first's neighbour one step along y is (0, 256), which the
        // original packs as 0x0000, so it is shaded there (bit 2).
        let first: &[(usize, i16)] = &[(GROUP, 1), (GROUP_PLACE, 0x00ff), (SHADOW, 0)];
        let second: &[(usize, i16)] = &[(GROUP, 1), (GROUP_PLACE, 0), (SHADOW, 0)];
        let iff = definitions(&[first, second]);
        let word = |words: &'static [(usize, i16)]| {
            move |n: usize| words.iter().find(|&&(m, _)| m == n).map_or(0, |&(_, w)| w)
        };
        assert_eq!(shadow_code(&iff, &word(first)), Some(4));
        // The second's neighbour one step back along y is (0, -1), which
        // the original refuses rather than wrapping to 0x00ff.
        assert_eq!(shadow_code(&iff, &word(second)), Some(0));
    }

    #[test]
    fn a_group_tile_is_lit_by_its_masters_word() {
        // The diving board's master has word 69 = 7; its tiles do not.
        let master: &[(usize, i16)] = &[(GROUP, 3), (GROUP_PLACE, -1), (LIT_AT_BRIGHTEST, 7)];
        let tile: &[(usize, i16)] = &[(GROUP, 3), (GROUP_PLACE, 0x0001)];
        let other: &[(usize, i16)] = &[(GROUP, 4), (GROUP_PLACE, -1), (LIT_AT_BRIGHTEST, 2)];
        let alone: &[(usize, i16)] = &[(LIT_AT_BRIGHTEST, 7)];
        let orphan: &[(usize, i16)] = &[(GROUP, 5), (GROUP_PLACE, 0), (LIT_AT_BRIGHTEST, 7)];
        let iff = definitions(&[other, tile, master, alone, orphan]);
        let word = |words: &'static [(usize, i16)]| {
            move |n: usize| words.iter().find(|&&(m, _)| m == n).map_or(0, |&(_, w)| w)
        };
        assert_eq!(master_word(&iff, &word(tile), LIT_AT_BRIGHTEST), 7);
        assert_eq!(master_word(&iff, &word(master), LIT_AT_BRIGHTEST), 7);
        assert_eq!(master_word(&iff, &word(alone), LIT_AT_BRIGHTEST), 7);
        // A tile whose group has no master reads 0.
        assert_eq!(master_word(&iff, &word(orphan), LIT_AT_BRIGHTEST), 0);
    }

    fn iff_header() -> Vec<u8> {
        let mut bytes = vec![0u8; 64];
        bytes[..13].copy_from_slice(b"IFF FILE 2.5:");
        bytes
    }

    fn add_iff_chunk(bytes: &mut Vec<u8>, tag: &[u8; 4], id: u16, data: &[u8]) {
        bytes.extend(tag);
        bytes.extend(((76 + data.len()) as u32).to_be_bytes());
        bytes.extend(id.to_be_bytes());
        bytes.extend(0u16.to_be_bytes());
        bytes.extend([0; 64]);
        bytes.extend(data);
    }

    fn synthetic_palt(colors: &[[u8; 3]]) -> Vec<u8> {
        let mut data = vec![0u8; 4];
        data.extend((colors.len() as u32).to_le_bytes());
        data.extend([0u8; 8]);
        for rgb in colors {
            data.extend(rgb);
        }
        data
    }

    fn synthetic_spr2_1x1(color_index: u8) -> Vec<u8> {
        let mut frame = Vec::new();
        frame.extend(1u16.to_le_bytes());
        frame.extend(1u16.to_le_bytes());
        frame.extend(7u32.to_le_bytes());
        frame.extend([0u8; 8]);
        frame.extend(6u16.to_le_bytes());
        frame.extend(0x2001u16.to_le_bytes());
        frame.extend([0u8, color_index]);
        frame.extend(0xA000u16.to_le_bytes());

        let mut spr2 = Vec::new();
        for v in [1000u32, 1, 1, 16] {
            spr2.extend(v.to_le_bytes());
        }
        spr2.extend(frame);
        spr2
    }

    /// Encodes a big-endian SPR# v502 chunk with one solid 2x2 frame per palette
    /// index at horizontal offset `left` (`right = left + 2`).
    pub(crate) fn synthetic_spr_legacy_with_left(
        palette_id: u32,
        left: i16,
        frame_colors: &[u8],
    ) -> Vec<u8> {
        let mut frames = Vec::with_capacity(frame_colors.len());
        let right = left + 2;
        for &color in frame_colors {
            let mut f = Vec::new();
            // top=0, left, bottom=2, right, pad=0
            for v in [0i16, left, 2, right, 0] {
                f.extend(v.to_be_bytes());
            }
            for _ in 0..2 {
                // row op 4, length 6 bytes; fill op 2, count 2, color index, pad 0
                f.extend([4, 6, 2, 2, color, 0]);
            }
            f.extend([5, 0]);
            frames.push(f);
        }
        let header_len = 12 + frames.len() * 4;
        let mut out = Vec::new();
        out.extend(502u32.to_be_bytes());
        out.extend((frames.len() as u32).to_be_bytes());
        out.extend(palette_id.to_be_bytes());
        let mut offset = header_len as u32;
        for f in &frames {
            out.extend(offset.to_be_bytes());
            offset += f.len() as u32;
        }
        for f in frames {
            out.extend(f);
        }
        out
    }

    /// Encodes a big-endian SPR# v502 chunk with one solid 2x2 frame per palette index.
    pub(crate) fn synthetic_spr_legacy(palette_id: u32, frame_colors: &[u8]) -> Vec<u8> {
        synthetic_spr_legacy_with_left(palette_id, 0, frame_colors)
    }

    /// Encodes an SPR2 v1000 chunk with a single 2x1 frame where pixel 0 has
    /// `(z0, c0)` and pixel 1 has `(z1, c1)` (allowing per-pixel depth testing
    /// on the same scanline).
    pub(crate) fn synthetic_spr2_two_depth_row(z0: u8, c0: u8, z1: u8, c1: u8) -> Vec<u8> {
        let mut frame = Vec::new();
        frame.extend(2u16.to_le_bytes()); // width = 2
        frame.extend(1u16.to_le_bytes()); // height = 1
        frame.extend(7u32.to_le_bytes()); // flags: color + z + alpha
        frame.extend([0u8; 8]); // palette/transparent/y/x
        // Row command: opcode 0 (pixel row), byte count 8 (2 header + 2 op + 4 pixel bytes)
        frame.extend(8u16.to_le_bytes());
        // Pixel run command: opcode 1 (0x2000 | count=2), 2 bytes/pixel = (z, color)
        frame.extend(0x2002u16.to_le_bytes());
        frame.extend([z0, c0, z1, c1]);
        frame.extend(0xA000u16.to_le_bytes()); // end

        let mut spr2 = Vec::new();
        for v in [1000u32, 1, 1, 16] {
            spr2.extend(v.to_le_bytes());
        }
        spr2.extend(frame);
        spr2
    }

    /// Encodes a minimal valid uncompressed 24-bit bottom-up BMP of `w x h`
    /// filled with `rgb`.
    fn synthetic_bmp_24bit(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let row_bytes = (w as usize * 3 + 3) & !3;
        let pixel_bytes = row_bytes * h as usize;
        let file_size = 54 + pixel_bytes;
        let mut out = Vec::with_capacity(file_size);
        out.extend(b"BM");
        out.extend((file_size as u32).to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(54u32.to_le_bytes());
        out.extend(40u32.to_le_bytes());
        out.extend((w as i32).to_le_bytes());
        out.extend((h as i32).to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(24u16.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend((pixel_bytes as u32).to_le_bytes());
        out.extend([0u8; 16]);
        for _ in 0..h {
            for _ in 0..w {
                out.extend([rgb[2], rgb[1], rgb[0]]);
            }
            out.resize(out.len() + (row_bytes - w as usize * 3), 0);
        }
        out
    }

    pub(crate) fn synthetic_sprites_iff(palette: &[[u8; 3]], sprites: &[(u16, &[u8])]) -> Iff {
        let mut bytes = iff_header();
        add_iff_chunk(&mut bytes, b"PALT", 1, &synthetic_palt(palette));
        for &(id, colors) in sprites {
            add_iff_chunk(&mut bytes, b"SPR#", id, &synthetic_spr_legacy(1, colors));
        }
        Iff::parse(bytes).expect("synthetic Sprites.iff")
    }

    pub(crate) fn synthetic_sprites_iff_custom(
        palette: &[[u8; 3]],
        chunks: &[(&[u8; 4], u16, Vec<u8>)],
    ) -> Iff {
        let mut bytes = iff_header();
        add_iff_chunk(&mut bytes, b"PALT", 1, &synthetic_palt(palette));
        for (tag, id, data) in chunks {
            add_iff_chunk(&mut bytes, tag, *id, data);
        }
        Iff::parse(bytes).expect("synthetic custom Sprites.iff")
    }

    #[test]
    fn dgrp_luminous_flag_sets_part_luminous_for_both_spr2_and_legacy_spr() {
        let mut bytes = iff_header();
        add_iff_chunk(
            &mut bytes,
            b"PALT",
            1,
            &synthetic_palt(&[[0, 0, 0], [200, 100, 50]]),
        );
        add_iff_chunk(&mut bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
        add_iff_chunk(
            &mut bytes,
            b"SPR#",
            11,
            &synthetic_spr_legacy_with_left(1, 5, &[1]),
        );

        // DGRP v20003: 1 view (dir=1, zoom=3) with 6 sprites: SPR2 (flags 0,4,5) + SPR# (flags 0,4,5).
        let mut dgrp = Vec::new();
        dgrp.extend(20003u16.to_le_bytes());
        dgrp.extend(1u32.to_le_bytes());
        dgrp.extend(1u32.to_le_bytes()); // direction
        dgrp.extend(3u32.to_le_bytes()); // zoom
        dgrp.extend(6u32.to_le_bytes()); // sprite count
        for sprite_id in [10u32, 11] {
            for flags in [0u32, 4, 5] {
                dgrp.extend(sprite_id.to_le_bytes());
                dgrp.extend(0u32.to_le_bytes()); // frame
                dgrp.extend(2i32.to_le_bytes()); // x
                dgrp.extend(0i32.to_le_bytes()); // y
                dgrp.extend(0.0f32.to_le_bytes()); // z
                dgrp.extend(flags.to_le_bytes());
            }
        }
        add_iff_chunk(&mut bytes, b"DGRP", 100, &dgrp);

        let iff = Iff::parse(bytes).expect("synthetic object iff");
        let mut palettes = BTreeMap::new();
        let parts = load_group_cached(&iff, 100, 1, 3, &mut palettes);
        assert_eq!(parts.len(), 6);
        for base in [0usize, 3] {
            assert!(!parts[base].flip && !parts[base].luminous);
            assert!(!parts[base + 1].flip && parts[base + 1].luminous);
            assert!(parts[base + 2].flip && parts[base + 2].luminous);
        }
        assert!(parts[0].image.depth.is_some());
        assert!(!parts[0].legacy_no_depth);
        assert_eq!(parts[0].offset[0], 2);
        assert!(parts[3].image.depth.is_none());
        assert!(parts[3].legacy_no_depth);
        assert_eq!(
            parts[3].offset[0], 7,
            "legacy SPR# DGRP part must include frame left origin (s.x + 5)"
        );
    }

    #[test]
    fn headline_sprite_preserves_legacy_left_origin_and_spr2_depth_and_handles_missing() {
        let mut assets = Assets::synthetic_for_tests();
        assert!(assets.headline_sprite(805, 0).is_none());

        let iff = synthetic_sprites_iff_custom(
            &[[0, 0, 0], [250, 10, 20], [10, 240, 30], [20, 30, 250]],
            &[
                (
                    b"SPR#",
                    805,
                    synthetic_spr_legacy_with_left(1, 5, &[1, 2, 3]),
                ),
                (b"SPR2", 806, synthetic_spr2_two_depth_row(10, 1, 120, 2)),
            ],
        );
        assets.set_headline_sprites(iff);

        let near = assets.headline_sprite(805, 0).expect("zoom 3 sub-frame");
        assert_eq!((near.image.width, near.image.height), (2, 2));
        assert_eq!(near.left, 5);
        assert_eq!(&near.image.rgba[0..4], &[250, 10, 20, 255]);
        assert!(near.image.depth.is_none());

        let mid = assets.headline_sprite(805, 1).expect("zoom 2 sub-frame");
        assert_eq!(&mid.image.rgba[0..4], &[10, 240, 30, 255]);

        let spr2 = assets.headline_sprite(806, 0).expect("SPR2 headline");
        assert_eq!((spr2.image.width, spr2.image.height), (2, 1));
        assert_eq!(spr2.left, 0);
        assert_eq!(spr2.image.depth.as_deref(), Some(&[10u8, 120][..]));

        assert!(assets.headline_sprite(805, 3).is_none());
        assert!(assets.headline_sprite(999, 0).is_none());
    }

    #[test]
    fn headline_picture_from_iff_quantizes_565_and_resolves_stored_and_fallback_pictures() {
        // Off-grid 24-bit color is quantized through native RGB565 (`0x4ded4a`).
        let raw_color = [123u8, 45, 211];
        let q_color = crate::canvas::quantize565(raw_color);
        assert_ne!(raw_color, q_color);

        // Person IFF: BMP_ 2005 (Medium) and BMP_ 2006 (Near), quantized to 5-6-5.
        let mut char_bytes = iff_header();
        add_iff_chunk(
            &mut char_bytes,
            b"BMP_",
            2005,
            &synthetic_bmp_24bit(4, 4, raw_color),
        );
        add_iff_chunk(
            &mut char_bytes,
            b"BMP_",
            2006,
            &synthetic_bmp_24bit(8, 8, [40, 50, 60]),
        );
        let char_iff = Iff::parse(char_bytes).expect("char iff");
        assert!(headline_picture_from_iff(&char_iff, 128, 2, Zoom::Far).is_none());
        let p_mid = headline_picture_from_iff(&char_iff, 128, 2, Zoom::Medium).expect("2005");
        assert_eq!((p_mid.width, p_mid.height), (4, 4));
        assert_eq!(
            &p_mid.rgba[0..4],
            &[q_color[0], q_color[1], q_color[2], 255]
        );
        let p_near = headline_picture_from_iff(&char_iff, 128, 2, Zoom::Near).expect("2006");
        assert_eq!((p_near.width, p_near.height), (8, 8));
        assert_eq!(
            &p_near.rgba[0..4],
            &[
                crate::canvas::quantize565([40, 50, 60])[0],
                crate::canvas::quantize565([40, 50, 60])[1],
                crate::canvas::quantize565([40, 50, 60])[2],
                255
            ]
        );

        // Person fallback when BMP_ 2005/2006 are absent: resizes BMP_ 2004 to 16x16 / 32x32.
        let mut char_fb_bytes = iff_header();
        add_iff_chunk(
            &mut char_fb_bytes,
            b"BMP_",
            2004,
            &synthetic_bmp_24bit(8, 8, raw_color),
        );
        let char_fb = Iff::parse(char_fb_bytes).expect("char fallback iff");
        let fb_mid = headline_picture_from_iff(&char_fb, 128, 2, Zoom::Medium).expect("fb 16x16");
        assert_eq!((fb_mid.width, fb_mid.height), (16, 16));
        assert_eq!(
            &fb_mid.rgba[0..4],
            &[q_color[0], q_color[1], q_color[2], 255]
        );
        let fb_near = headline_picture_from_iff(&char_fb, 128, 2, Zoom::Near).expect("fb 32x32");
        assert_eq!((fb_near.width, fb_near.height), (32, 32));

        // Multi-tile object IFF: tile OBJD 129 points to master OBJD 128 (cat=2000),
        // resolving BMP_ 4000 (Medium) and BMP_ 6000 (Near).
        let mut obj_bytes = iff_header();
        let make_objd = |words: &[(usize, i16)]| {
            let mut data = vec![0u8; 2 * (DEFAULT_DIRECTION + 1)];
            for &(n, w) in words {
                data[n * 2..n * 2 + 2].copy_from_slice(&w.to_le_bytes());
            }
            data
        };
        add_iff_chunk(
            &mut obj_bytes,
            b"OBJD",
            128,
            &make_objd(&[(GROUP, 7), (GROUP_PLACE, -1), (CATALOG_STRINGS, 2000)]),
        );
        add_iff_chunk(
            &mut obj_bytes,
            b"OBJD",
            129,
            &make_objd(&[(GROUP, 7), (GROUP_PLACE, 1), (CATALOG_STRINGS, 0)]),
        );
        add_iff_chunk(
            &mut obj_bytes,
            b"BMP_",
            4000,
            &synthetic_bmp_24bit(4, 4, raw_color),
        );
        add_iff_chunk(
            &mut obj_bytes,
            b"BMP_",
            6000,
            &synthetic_bmp_24bit(8, 8, [210, 220, 230]),
        );
        let obj_iff = Iff::parse(obj_bytes).expect("obj iff");
        let o_mid = headline_picture_from_iff(&obj_iff, 129, 4, Zoom::Medium).expect("4000");
        assert_eq!((o_mid.width, o_mid.height), (4, 4));
        assert_eq!(
            &o_mid.rgba[0..4],
            &[q_color[0], q_color[1], q_color[2], 255]
        );
        let o_near = headline_picture_from_iff(&obj_iff, 129, 4, Zoom::Near).expect("6000");
        assert_eq!((o_near.width, o_near.height), (8, 8));

        // Object fallback 1: missing 4000/6000 falls back to catalog BMP_ 2000 with (0,0) color key.
        let mut obj_cat_bytes = iff_header();
        add_iff_chunk(
            &mut obj_cat_bytes,
            b"OBJD",
            128,
            &make_objd(&[(CATALOG_STRINGS, 2000)]),
        );
        let mut cat_bmp = synthetic_bmp_24bit(4, 4, [255, 0, 255]); // corner key = magenta
        // Set center pixel (bottom-up row 2, col 2) to a foreground color so it stays opaque.
        let row_bytes = (4 * 3 + 3) & !3;
        let center_off = 54 + 2 * row_bytes + 2 * 3;
        cat_bmp[center_off..center_off + 3].copy_from_slice(&[20, 200, 40]); // BGR
        add_iff_chunk(&mut obj_cat_bytes, b"BMP_", 2000, &cat_bmp);
        let obj_cat_iff = Iff::parse(obj_cat_bytes).expect("obj cat fallback");
        let o_cat = headline_picture_from_iff(&obj_cat_iff, 128, 4, Zoom::Medium).expect("cat fb");
        assert_eq!((o_cat.width, o_cat.height), (16, 16));
        assert_eq!(
            o_cat.rgba[3], 0,
            "corner color-key pixels must be transparent"
        );
        assert!(
            o_cat.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
            "foreground object pixels must remain opaque"
        );

        // Object fallback 2: when all BMP_ chunks are absent, renders the lead DGRP onto transparent
        // and selects the view matching `DEFAULT_DIRECTION` (`facing = 2 -> direction mask 4`,
        // not mask 2 or resource-first mask 1).
        let mut obj_dgrp_bytes = iff_header();
        add_iff_chunk(
            &mut obj_dgrp_bytes,
            b"OBJD",
            128,
            &make_objd(&[
                (BASE_GRAPHIC, 100),
                (GRAPHICS_COUNT, 1),
                (DEFAULT_DIRECTION, 2),
            ]),
        );
        add_iff_chunk(
            &mut obj_dgrp_bytes,
            b"PALT",
            1,
            &synthetic_palt(&[[0, 0, 0], [20, 20, 240], raw_color]),
        );
        add_iff_chunk(&mut obj_dgrp_bytes, b"SPR2", 10, &synthetic_spr2_1x1(1));
        add_iff_chunk(&mut obj_dgrp_bytes, b"SPR2", 11, &synthetic_spr2_1x1(2));
        let mut dgrp = Vec::new();
        dgrp.extend(20003u16.to_le_bytes());
        dgrp.extend(2u32.to_le_bytes()); // 2 views: mask 1 first, mask 4 second
        for (dir_mask, spr_id) in [(1u32, 10u32), (4u32, 11u32)] {
            dgrp.extend(dir_mask.to_le_bytes()); // direction
            dgrp.extend(3u32.to_le_bytes()); // zoom
            dgrp.extend(1u32.to_le_bytes()); // sprite count
            dgrp.extend(spr_id.to_le_bytes());
            dgrp.extend(0u32.to_le_bytes());
            dgrp.extend(0i32.to_le_bytes());
            dgrp.extend(0i32.to_le_bytes());
            dgrp.extend(0.0f32.to_le_bytes());
            dgrp.extend(0u32.to_le_bytes());
        }
        add_iff_chunk(&mut obj_dgrp_bytes, b"DGRP", 100, &dgrp);
        let obj_dgrp_iff = Iff::parse(obj_dgrp_bytes).expect("obj dgrp fallback");
        let o_dgrp = headline_picture_from_iff(&obj_dgrp_iff, 128, 4, Zoom::Near).expect("dgrp fb");
        assert_eq!((o_dgrp.width, o_dgrp.height), (32, 32));
        assert_eq!(
            &o_dgrp.rgba[0..4],
            &[q_color[0], q_color[1], q_color[2], 255],
            "facing 2 must select DGRP direction mask 4 (SPR2 11), not mask 1"
        );
    }
}
