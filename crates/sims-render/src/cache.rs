//! Two-tier static lot-surface cache for `Pass::Lot` ([`crate::draw_lot_with_preview`]).
//!
//! - **Tier 2 (`Full`)** caches the completed `Pass::Lot` [`Canvas`] (`color`,
//!   `depth`, `ids`, `pen`, and `rects`) plus [`Stats`], and restores it via
//!   fast slice copies whenever every visual input to `Pass::Lot` matches
//!   bit-for-bit (for example while Sims animate, the plumb bob spins, or a pie
//!   menu opens).
//! - **Tier 1 (`Environment`)** caches the level-1 static environment right
//!   after `trims(1)` and before `objects(1)` (background, terrain/grass,
//!   Buy/Build grid, level-1 floors and floor shadows, level-1 walls with their
//!   wall-shaping cutouts, and trims/caps). When only non-environment object
//!   state changes (for example an appliance/TV animating, a lamp's glow word
//!   toggling, a door swinging open/closed without moving its aperture, or a
//!   non-shadowing Buy preview moving), [`LotCache`] restores Tier 1 via fast
//!   slice copies and repaints only the object pass (and level 2 when viewing
//!   floor 2) on top.
//! - It also caches the computed [`Grass`] tables across camera pans (since
//!   `Grass` depends on terrain/grass/level-1 walls & floors/time-of-day/house/
//!   rotation/zoom/terrain detail, not `camera.origin`).

use crate::assets::Assets;
use crate::camera::{Camera, Walls, Zoom};
use crate::canvas::Canvas;
use crate::cutaway::{Focus, Mask};
use crate::grass::{Grass, TerrainDetail};
use crate::lot::{Lot, WallCell};
use crate::scene::{
    Before, Edge, Highlights, LotTail, RenderOptions, Stats, TilePlaces, ViewDependence,
    background, hidden_people, holds_person, moving_roots_classified, paint_lot_from_env,
    paint_lot_patched, paint_lot_scrolled, paint_lot_with_env_hook, scroll_phase, shadow_of_chain,
    wall_objects_on_level, worth_scrolling,
};
use sims_sim::{Object, World};
use std::collections::{BTreeMap, BTreeSet};

/// Which tier satisfied the most recent [`LotCache::draw_lot_with_preview`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CacheHit {
    /// Tier 2 hit: restored the full `Pass::Lot` canvas directly.
    Full,
    /// Tier 1 hit: restored level-1 static environment and painted only objects
    /// (plus level 2 if active) on top.
    Environment,
    /// Scroll hit: moved the cached `Pass::Lot` surface by the camera's
    /// shift and painted only what the move exposes or cannot carry (see
    /// `scene::scroll`), bit for bit as a full repaint.
    Scroll,
    /// Patch hit: the cached `Pass::Lot` surface differed only in which
    /// objects are pointed, moving or held, or, when the camera moved too,
    /// in its objects (patched before the scroll) or its cutaway mask
    /// (after it); repainted only what the draw commands that changed reach
    /// (see `scene::patch`), bit for bit as a full repaint.
    Patch,
    /// Full cache miss: painted terrain/floors/walls/trims and objects.
    #[default]
    Miss,
}

/// Sub-rectangles dirtied on the caller's `Canvas` since the previous
/// [`LotCache`] Tier-2 draw, enabling partial Tier-2 restoration on steady
/// frames instead of copying the entire `color` + `depth` + `ids` buffers.
#[derive(Debug, Clone, Copy, Default)]
pub struct DirtyRestore<'a> {
    /// Rectangles (`[x0, y0, x1, y1]`, exclusive right/bottom) where `color`,
    /// `depth`, and/or `ids` were modified after `Pass::Lot` (e.g. people,
    /// held objects, censor boxes, overhead boxes, and objects holding people).
    pub full_rects: &'a [[i32; 4]],
    /// Rectangles where only `color` was modified after `Pass::Lot` (e.g. 2D
    /// HUD panels and action queue icons).
    pub color_only_rects: &'a [[i32; 4]],
}

/// Two-tier cache for the static `Pass::Lot` surface and per-zoom/rotation
/// grass tables.
///
/// Surface entries are bound to the [`Assets`] instance so switching installs
/// or catalogs invalidates automatically; call [`LotCache::clear`] to drop
/// cached memory immediately.
#[derive(Default)]
pub struct LotCache {
    /// Tier 2: complete `Pass::Lot` surface including non-held objects.
    entry: Option<Entry>,
    /// Earlier Tier-2 surfaces of other [`scroll_phase`]s than `entry`'s,
    /// oldest first, at most [`MAX_OTHER_PHASES`]: a scroll moves only a
    /// surface of the new frame's phase, since grass dithers by the screen
    /// row's parity (`0x49da59`) and flat trims take their depth fix-up
    /// from the origin's row.
    others: Vec<Entry>,
    /// Tier 1: level-1 static environment (before `objects(1)`).
    env: Option<EnvEntry>,
    /// A retired Tier-2 backing canvas, recycled by the next snapshot so a
    /// miss does not reallocate a multi-megabyte buffer.
    spare_entry: Option<Canvas>,
    grass: Option<GrassEntry>,
    last_hit: CacheHit,
    /// True iff the most recent `draw_lot_with_preview_options_highlights_and_dirty`
    /// call took the Tier-2 partial dirty-rectangle restore path (`restore_rects_from`).
    last_restore_was_partial: bool,
    /// True iff `self.entry` holds the exact `Pass::Lot` surface of the most
    /// recent `draw_lot_with_preview_and_options` call (false after `clear()`
    /// or when the most recent draw bypassed caching via `!can_cache`).
    entry_is_current: bool,
}

struct Entry {
    key: LotKey,
    canvas: Canvas,
    stats: Stats,
    /// What of `canvas` depends on where the view is, which a scroll hit
    /// needs; `None` when it was not recorded.
    view: Option<ViewDependence>,
    /// The draw commands of `canvas` from level 1's objects on, which a
    /// patch hit needs.
    tail: Option<LotTail>,
}

struct EnvEntry {
    key: EnvKey,
    canvas: Canvas,
    stats: Stats,
    /// [`Entry::view`] for the level-1 environment.
    view: Option<ViewDependence>,
}

struct GrassEntry {
    key: GrassKey,
    grass: Grass,
}

struct GrassKey {
    detail: TerrainDetail,
    size: usize,
    time_of_day: i16,
    house: i16,
    rotation: u8,
    zoom: Zoom,
    heights: Vec<[u8; 4]>,
    grass: Vec<i8>,
    floors0: Vec<u16>,
    walls0: Vec<WallCell>,
}

impl GrassKey {
    fn from(lot: &Lot, camera: &Camera, detail: TerrainDetail) -> Self {
        Self {
            detail,
            size: lot.size,
            time_of_day: lot.time_of_day,
            house: lot.house,
            rotation: camera.rotation & 3,
            zoom: camera.zoom,
            heights: lot.heights.clone(),
            grass: lot.grass.clone(),
            floors0: lot.levels[0].floors.clone(),
            walls0: lot.levels[0].walls.clone(),
        }
    }

    fn matches(&self, lot: &Lot, camera: &Camera, detail: TerrainDetail) -> bool {
        self.detail == detail
            && self.size == lot.size
            && self.time_of_day == lot.time_of_day
            && self.house == lot.house
            && self.rotation == (camera.rotation & 3)
            && self.zoom == camera.zoom
            && self.heights == lot.heights
            && self.grass == lot.grass
            && self.floors0 == lot.levels[0].floors
            && self.walls0 == lot.levels[0].walls
    }
}

/// What the drawing order reads of the objects together.
struct Order {
    places: TilePlaces,
    moving: BTreeSet<u16>,
}

impl Order {
    fn new(world: &World, assets: &mut Assets) -> Self {
        Self {
            places: TilePlaces::new(&world.objects),
            moving: moving_roots_classified(&world.objects, |guid| {
                assets
                    .definition_ref(guid)
                    .map_or((false, false), |d| (d.animated, d.has_graphics()))
            }),
        }
    }
}

/// Render-relevant snapshot of one object read by `Pass::Lot`.
#[derive(Clone, PartialEq, Eq)]
struct ObjectVisual {
    id: u16,
    guid: u32,
    is_person: bool,
    position: [i32; 3],
    /// Data words `[0, 1, 2, 3, 4, 8, 13, 34, 51]` (word 3 defaults to `-1`,
    /// all others default to `0`).
    words: [i16; 9],
    dynamic_sprites: Vec<i16>,
    multipart: Option<(i16, [i32; 3])>,
    /// Its place among the objects of its tile ([`TilePlaces`]) and
    /// whether it is drawn with what moves (`moving_roots`), which its
    /// own words alone do not give.
    tile_place: u16,
    moving: bool,
}

impl ObjectVisual {
    #[inline]
    fn words_of(o: &Object) -> [i16; 9] {
        let w = |i: usize| o.data.get(i).copied().unwrap_or(0);
        [
            w(0),
            w(1),
            w(2),
            o.data.get(3).copied().unwrap_or(-1),
            w(4),
            w(8),
            w(13),
            w(34),
            w(51),
        ]
    }

    #[inline]
    fn multipart_of(o: &Object) -> Option<(i16, [i32; 3])> {
        o.multipart.as_ref().map(|m| (m.parent, m.offset))
    }

    fn from_object(id: u16, o: &Object, order: &Order) -> Self {
        Self {
            id,
            guid: o.guid,
            is_person: o.person.is_some(),
            position: o.position,
            words: Self::words_of(o),
            dynamic_sprites: o.dynamic_sprites.clone(),
            multipart: Self::multipart_of(o),
            tile_place: order.places.of(id),
            moving: order.moving.contains(&id),
        }
    }

    #[inline]
    fn matches(&self, id: u16, o: &Object, order: &Order) -> bool {
        self.id == id
            && self.guid == o.guid
            && self.is_person == o.person.is_some()
            && self.position == o.position
            && self.words == Self::words_of(o)
            && self.dynamic_sprites == o.dynamic_sprites
            && self.multipart == Self::multipart_of(o)
            && self.tile_place == order.places.of(id)
            && self.moving == order.moving.contains(&id)
    }
}

/// Complete visual key covering every input read by level-1 static environment
/// (`clear` + `floors(1)` + `corners(1)` + `walls(1)` + `trims(1)`).
struct EnvKey {
    assets_id: u64,
    width: usize,
    height: usize,
    clip_bottom: i32,
    zoom: Zoom,
    rotation: u8,
    origin: [i32; 2],
    /// Effective wall-cut mode for level 1 (`camera.walls` when `top == 1`,
    /// `Walls::Up` when `top == 2` since lower floors never cut away).
    env_walls: Walls,
    /// Focus that produced `cut_mask` when `env_walls == Walls::Cutaway`.
    focus: Focus,
    cut_mask: Option<Mask>,
    options: RenderOptions,
    time_of_day: i16,
    house: i16,
    show_grid: bool,
    grid_flags: Option<Vec<u8>>,
    lot: Lot,
    /// Resolved level-1 floor shadows (`(cell, code, strength)`).
    shadows0: Vec<(u16, u8, i16)>,
    /// Resolved level-1 wall-shaping object apertures (`Edge -> (resource, shape)`).
    wall_openings0: BTreeMap<Edge, (usize, u16)>,
}

/// Complete visual key covering every input read by `paint(..., Pass::Lot)`.
struct LotKey {
    assets_id: u64,
    width: usize,
    height: usize,
    clip_bottom: i32,
    camera: Camera,
    cut_mask: Option<Mask>,
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    time_of_day: i16,
    house: i16,
    show_grid: bool,
    grid_flags: Option<Vec<u8>>,
    lot: Lot,
    held: BTreeSet<u16>,
    /// Resolved `(cell, code, strength)` shadows per active level, so walking
    /// Sims (which modify raw array `3` but cast no floor shadow) never cause
    /// spurious cache misses while any actual shadow-caster change invalidates.
    shadows: [Vec<(u16, u8, i16)>; 2],
    objects: Vec<ObjectVisual>,
    /// The people hidden, whose own state is not in `objects`: what names
    /// one as its holder is not drawn.
    hidden_people: Vec<u16>,
    /// The interface's pointed and moving objects, which change how the
    /// object pass draws and orders them.
    highlights: Highlights,
    /// [`EnvKey::wall_openings0`]: what of the objects level 1's
    /// environment draws, which a patch to moved objects takes as is.
    wall_openings0: BTreeMap<Edge, (usize, u16)>,
}

/// Whether `o` must be tracked in `LotKey::objects`.
///
/// All non-person objects are always tracked. Person objects are skipped
/// (their animation/movement is drawn in the people pass) unless they shape a
/// wall or are referenced by an active Buy Mode `preview`.
fn object_included(id: u16, o: &Object, assets: &mut Assets, preview: Option<(u16, u16)>) -> bool {
    if o.person.is_none() {
        return true;
    }
    if preview.is_some_and(|(c, h)| {
        id == c
            || id == h
            || o.multipart
                .as_ref()
                .is_some_and(|m| m.parent == c as i16 || m.parent == h as i16)
    }) {
        return true;
    }
    assets
        .definition_ref(o.guid)
        .is_some_and(|d| d.shapes_wall())
}

fn collect_level_shadows(
    world: &World,
    assets: &mut Assets,
    rotation: u8,
    lot_size: usize,
    level_index: usize,
) -> Vec<(u16, u8, i16)> {
    let mut out = Vec::new();
    let Some(grid) = world.arrays.get(&[3, 103][level_index]) else {
        return out;
    };
    let has_zero = world.objects.contains_key(&0);
    for x in 0..lot_size {
        for y in 0..lot_size {
            let cell = Lot::cell(x, y);
            let Some(word) = grid.data.get(cell * 2..cell * 2 + 2) else {
                continue;
            };
            let head = i16::from_le_bytes([word[0], word[1]]);
            if head < 0 || (head == 0 && !has_zero) {
                continue;
            }
            if let Some((code, strength)) = shadow_of_chain(world, assets, rotation, head) {
                out.push((cell as u16, code, strength));
            }
        }
    }
    out
}

fn level_shadows_match(
    cached_shadows: &[(u16, u8, i16)],
    world: &World,
    assets: &mut Assets,
    rotation: u8,
    lot_size: usize,
    level_index: usize,
) -> bool {
    let Some(grid) = world.arrays.get(&[3, 103][level_index]) else {
        return cached_shadows.is_empty();
    };
    let has_zero = world.objects.contains_key(&0);
    let mut cursor = 0usize;
    for x in 0..lot_size {
        for y in 0..lot_size {
            let cell = Lot::cell(x, y);
            let Some(word) = grid.data.get(cell * 2..cell * 2 + 2) else {
                continue;
            };
            let head = i16::from_le_bytes([word[0], word[1]]);
            if head < 0 || (head == 0 && !has_zero) {
                continue;
            }
            if let Some((code, strength)) = shadow_of_chain(world, assets, rotation, head) {
                if cached_shadows.get(cursor) != Some(&(cell as u16, code, strength)) {
                    return false;
                }
                cursor += 1;
            }
        }
    }
    cursor == cached_shadows.len()
}

fn objects_match(
    cached: &[ObjectVisual],
    world: &World,
    assets: &mut Assets,
    preview: Option<(u16, u16)>,
) -> bool {
    let order = Order::new(world, assets);
    let mut cursor = 0usize;
    for (&id, o) in &world.objects {
        if !object_included(id, o, assets, preview) {
            continue;
        }
        let Some(prev) = cached.get(cursor) else {
            return false;
        };
        if !prev.matches(id, o, &order) {
            return false;
        }
        cursor += 1;
    }
    cursor == cached.len()
}

fn collect_objects(
    world: &World,
    assets: &mut Assets,
    preview: Option<(u16, u16)>,
) -> Vec<ObjectVisual> {
    let order = Order::new(world, assets);
    let mut out = Vec::with_capacity(world.objects.len());
    for (&id, o) in &world.objects {
        if object_included(id, o, assets, preview) {
            out.push(ObjectVisual::from_object(id, o, &order));
        }
    }
    out
}

impl LotCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops all cached surface and grass data.
    pub fn clear(&mut self) {
        self.entry = None;
        self.others.clear();
        self.env = None;
        self.spare_entry = None;
        self.grass = None;
        self.last_hit = CacheHit::Miss;
        self.last_restore_was_partial = false;
        self.entry_is_current = false;
    }

    /// Which cache tier satisfied the most recent [`LotCache::draw_lot_with_preview`] call.
    pub fn last_hit(&self) -> CacheHit {
        self.last_hit
    }

    /// Whether the most recent draw took the Tier-2 partial dirty-rectangle
    /// restore path instead of a full buffer restore or repaint.
    pub fn last_restore_was_partial(&self) -> bool {
        self.last_restore_was_partial
    }

    /// Read-only view of the Tier-2 cached lot depth buffer, if populated.
    pub fn cached_depth(&self) -> Option<&[u16]> {
        self.entry.as_ref().map(|e| e.canvas.depth.as_slice())
    }

    /// Read-only view of the lot depth buffer for the most recent
    /// [`LotCache::draw_lot_with_preview`] call when it was cached in Tier 2.
    /// Returns `None` if the cache was cleared or the most recent draw
    /// bypassed caching (e.g. zero-area or undersized canvas).
    pub fn last_lot_depth(&self) -> Option<&[u16]> {
        self.entry
            .as_ref()
            .filter(|_| self.entry_is_current)
            .map(|e| e.canvas.depth.as_slice())
    }

    /// Draws `Pass::Lot` into `canvas`, returning the exact [`Stats`] of
    /// [`crate::draw_lot_with_preview`]. On a Tier-2 hit, restores the full
    /// cached surface via fast slice copies; on a Tier-1 hit (only object state
    /// changed), restores the cached level-1 environment and repaints only the
    /// objects pass (and level 2 if active) on top.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_lot_with_preview(
        &mut self,
        world: &World,
        lot: &Lot,
        assets: &mut Assets,
        camera: &Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        canvas: &mut Canvas,
    ) -> Stats {
        self.draw_lot_with_preview_and_options(
            world,
            lot,
            assets,
            camera,
            viewport,
            preview,
            RenderOptions::default(),
            canvas,
        )
    }

    /// Like [`LotCache::draw_lot_with_preview`], applying [`RenderOptions`]
    /// (`shadows` and `lighting`) and invalidating the cache when they change.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_lot_with_preview_and_options(
        &mut self,
        world: &World,
        lot: &Lot,
        assets: &mut Assets,
        camera: &Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        canvas: &mut Canvas,
    ) -> Stats {
        self.draw_lot_with_preview_options_and_highlights(
            world,
            lot,
            assets,
            camera,
            viewport,
            preview,
            options,
            &Highlights::default(),
            canvas,
        )
    }

    /// Like [`LotCache::draw_lot_with_preview_and_options`], with the
    /// interface's [`Highlights`] ([`crate::draw_lot_with_preview_and_highlights`]).
    /// They are part of the cached surface's key; the level-1 environment
    /// (Tier 1) is drawn before any object, so it never depends on them.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_lot_with_preview_options_and_highlights(
        &mut self,
        world: &World,
        lot: &Lot,
        assets: &mut Assets,
        camera: &Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        highlights: &Highlights,
        canvas: &mut Canvas,
    ) -> Stats {
        self.draw_lot_with_preview_options_highlights_and_dirty(
            world, lot, assets, camera, viewport, preview, options, highlights, None, canvas,
        )
    }

    /// Like [`LotCache::draw_lot_with_preview_options_and_highlights`],
    /// optionally restoring only `dirty` sub-rectangles on a steady Tier-2 hit
    /// when `canvas` is the same buffer populated by the previous draw of this
    /// `LotCache` and every post-lot write since then is covered by `dirty`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_lot_with_preview_options_highlights_and_dirty(
        &mut self,
        world: &World,
        lot: &Lot,
        assets: &mut Assets,
        camera: &Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        highlights: &Highlights,
        dirty: Option<DirtyRestore<'_>>,
        canvas: &mut Canvas,
    ) -> Stats {
        let held = holds_person(world);
        self.draw_lot_excluding(
            world, lot, assets, camera, viewport, preview, options, highlights, held, dirty, canvas,
        )
    }

    /// Like [`LotCache::draw_lot_with_preview_options_highlights_and_dirty`],
    /// excluding an explicit `deferred` set of non-person moving objects (such
    /// as [`crate::moving_pass_objects`]) from the static lot pass so they can
    /// be drawn after 3D people in [`crate::draw_moving_pass_for_objects`]
    /// (`0x4aacb9` -> `0x4a9458` -> `0x4aa1d7`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_static_lot_with_preview_options_highlights_and_dirty(
        &mut self,
        world: &World,
        lot: &Lot,
        assets: &mut Assets,
        camera: &Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        highlights: &Highlights,
        deferred: BTreeSet<u16>,
        dirty: Option<DirtyRestore<'_>>,
        canvas: &mut Canvas,
    ) -> Stats {
        self.draw_lot_excluding(
            world, lot, assets, camera, viewport, preview, options, highlights, deferred, dirty,
            canvas,
        )
    }

    /// Makes `entry` the cached surface to draw `camera` from: it already
    /// is when its origin is `camera`'s, or when it is of `camera`'s
    /// [`scroll_phase`] and within [`worth_scrolling`]; otherwise the first
    /// of `others` that is, if any, trades places with it.
    fn pick_scroll_source(&mut self, camera: &Camera, width: usize, height: usize) {
        let phase = scroll_phase(camera);
        let usable = |e: &Entry| {
            let from = e.key.camera.origin;
            from == camera.origin
                || (scroll_phase(&e.key.camera) == phase
                    && camera.origin[0]
                        .checked_sub(from[0])
                        .zip(camera.origin[1].checked_sub(from[1]))
                        .is_some_and(|(dx, dy)| worth_scrolling(width, height, [dx, dy])))
        };
        if self.entry.as_ref().is_some_and(usable) {
            return;
        }
        if let Some(i) = self.others.iter().position(usable) {
            let source = self.others.remove(i);
            if let Some(old) = self.entry.replace(source) {
                self.others.push(old);
            }
            self.entry_is_current = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_lot_excluding(
        &mut self,
        world: &World,
        lot: &Lot,
        assets: &mut Assets,
        camera: &Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        highlights: &Highlights,
        held: BTreeSet<u16>,
        dirty: Option<DirtyRestore<'_>>,
        canvas: &mut Canvas,
    ) -> Stats {
        let assets_id = assets.instance_id();
        self.last_restore_was_partial = false;
        let width = canvas.width;
        let height = canvas.height;
        let clip_bottom = (viewport.1 as usize).min(height) as i32;
        let time_of_day = world.globals.get(4).copied().unwrap_or(lot.time_of_day);
        let house = world.globals.get(10).copied().unwrap_or(0);
        let show_grid = matches!(world.globals.get(19).copied().unwrap_or(0), 1 | 2);
        let grid_slice = show_grid
            .then(|| world.arrays.get(&8).map(|a| a.data.as_slice()))
            .flatten();
        let top = camera.level.clamp(1, 2) as usize;
        let env_walls = if top == 1 { camera.walls } else { Walls::Up };
        // Zero-area canvases can differ in rectangle recording between empty
        // and padded `color` buffers; bypass caching for zero-area or
        // undersized backing stores.
        let can_cache = width > 0 && height > 0 && canvas.has_pixel_storage();

        // Track an already-computed cutaway mask so a miss never builds it twice.
        let mut computed_mask: Option<Mask> = None;

        // Whether `entry` matched but for the scroll's phase: the repaint
        // below then keeps it in `others` for a later scroll of its phase.
        let mut phase_seed = false;
        if can_cache {
            self.pick_scroll_source(camera, width, height);
        }

        // --- Tier 2 check: complete `Pass::Lot` surface ---
        if can_cache && let Some(entry) = &mut self.entry {
            let k = &entry.key;
            let same_origin = k.camera.origin == camera.origin;
            let shift = camera.origin[0]
                .checked_sub(k.camera.origin[0])
                .zip(camera.origin[1].checked_sub(k.camera.origin[1]))
                .map(|(dx, dy)| [dx, dy]);
            // Only the origin moved: the cached surface, moved, gives all
            // but what `scene::scroll` repaints.
            let movable = !same_origin
                && entry.view.is_some()
                && shift.is_some_and(|shift| worth_scrolling(width, height, shift));
            let shift = shift.unwrap_or_default();
            let scroll = movable && scroll_phase(&k.camera) == scroll_phase(camera);
            // Other marks (pointed, moving, held objects) are patched over
            // when the surface kept its draw commands.
            let marks_match = k.held == held && k.highlights == *highlights;
            let base_match = (same_origin || movable)
                && (marks_match || entry.tail.is_some())
                && k.assets_id == assets_id
                && k.width == width
                && k.height == height
                && k.clip_bottom == clip_bottom
                && k.camera.zoom == camera.zoom
                && k.camera.rotation == camera.rotation
                && k.camera.level == camera.level
                && k.camera.walls == camera.walls
                // The Door/Window exemption (`0x4cea33`) changes which walled
                // objects draw whatever the walls mode, and 1.91 flushes its
                // lot cache when the tool crosses into or out of it
                // (`0x4cf10a`).
                && k.camera.focus.door_or_window_tool == camera.focus.door_or_window_tool
                && k.preview == preview
                && k.options == options
                && k.time_of_day == time_of_day
                && k.house == house
                && k.show_grid == show_grid
                && (!show_grid || k.grid_flags.as_deref() == grid_slice)
                && k.lot.exact_eq(lot);

            if base_match {
                // The cutaway depends on the origin too, so a scroll always
                // checks it.
                let mask_match = if camera.walls != Walls::Cutaway
                    || (same_origin && k.camera.focus == camera.focus)
                {
                    true
                } else {
                    let mask = Mask::new(lot, camera);
                    let same = k.cut_mask.as_ref() == Some(&mask);
                    computed_mask = Some(mask);
                    same
                };

                // Only the cutaway mask changed on a scroll: the surface
                // scrolls with its own mask, then is patched to the new
                // one, comparing the whole frames' commands since the mask
                // cuts level 1's walls.
                let remask = !mask_match;
                let objects_same = k
                    .hidden_people
                    .iter()
                    .copied()
                    .eq(hidden_people(&world.objects))
                    && objects_match(&k.objects, world, assets, preview);
                // The clock moved objects since the surface was drawn: a
                // scroll first patches it to them where it stands, which
                // leaves level 1's environment as it is, so that must not
                // have changed with them.
                let mut openings = None;
                let restage = scroll && !objects_same && {
                    let now = wall_objects_on_level(world, assets, 1);
                    let same = now == k.wall_openings0;
                    openings = Some(now);
                    same
                };
                if (mask_match || scroll) && (objects_same || restage) {
                    let mut shadows_ok = true;
                    if options.shadows {
                        for level_index in 0..top {
                            if !level_shadows_match(
                                &k.shadows[level_index],
                                world,
                                assets,
                                camera.rotation,
                                lot.size,
                                level_index,
                            ) {
                                shadows_ok = false;
                                break;
                            }
                        }
                    }
                    if shadows_ok && movable && !scroll {
                        // Only reached when the mask matched: a different
                        // mask needs a scroll here.
                        phase_seed = true;
                    } else if shadows_ok && (scroll || !marks_match) {
                        let grass_matches = self
                            .grass
                            .as_ref()
                            .is_some_and(|g| g.key.matches(lot, camera, options.terrain_detail));
                        if !grass_matches {
                            self.grass = Some(GrassEntry {
                                key: GrassKey::from(lot, camera, options.terrain_detail),
                                grass: Grass::with_detail(lot, camera, options.terrain_detail),
                            });
                        }
                        let grass = &self.grass.as_ref().expect("grass populated").grass;
                        let openings =
                            openings.unwrap_or_else(|| wall_objects_on_level(world, assets, 1));
                        let Entry {
                            key,
                            canvas: cached,
                            stats: cached_stats,
                            view,
                            tail,
                        } = entry;
                        let bg = background(time_of_day, house);
                        // The scrolled surface's commands, which a new
                        // mask is patched from.
                        let mut scrolled_all = None;
                        if restage {
                            // The surface with the current objects, at its
                            // own origin and with its own marks and mask:
                            // from there it scrolls like any other.
                            let previous = tail.take().expect("a patch needs the draw commands");
                            let (stats, view_now, tail_now, _) = paint_lot_patched(
                                world,
                                lot,
                                assets,
                                &key.camera,
                                viewport,
                                preview,
                                options,
                                cached,
                                Before::Tail(&previous),
                                grass,
                                key.held.clone(),
                                key.cut_mask.as_ref(),
                                Some(&openings),
                                &key.highlights,
                            );
                            key.objects = collect_objects(world, assets, preview);
                            key.hidden_people = hidden_people(&world.objects).collect();
                            *cached_stats = stats;
                            *view = Some(view_now);
                            *tail = Some(tail_now);
                        }
                        if scroll {
                            // Scrolled with its own marks and mask, then
                            // patched to the new ones below.
                            let previous = view.take().expect("scroll needs a recorded view");
                            let (stats, scrolled, scrolled_commands) = paint_lot_scrolled(
                                world,
                                lot,
                                assets,
                                camera,
                                viewport,
                                preview,
                                options,
                                cached,
                                shift,
                                &previous,
                                grass,
                                key.held.clone(),
                                key.cut_mask.as_ref(),
                                Some(&openings),
                                &key.highlights,
                            );
                            key.camera = *camera;
                            *cached_stats = stats;
                            *view = Some(scrolled);
                            if remask {
                                *tail = None;
                                scrolled_all = Some(scrolled_commands);
                            } else {
                                *tail = Some(scrolled_commands.into_tail());
                            }
                            self.last_hit = if restage {
                                CacheHit::Patch
                            } else {
                                CacheHit::Scroll
                            };
                        }
                        // Whether `canvas` holds `cached` but for `dirty`.
                        // `last_restore_was_partial` stays false all the
                        // same: the patch stands in for a full repaint,
                        // which redraws the whole view.
                        let partial = !scroll
                            && self.entry_is_current
                            && canvas.width == cached.width
                            && canvas.height == cached.height;
                        let mut patched = Vec::new();
                        if !marks_match || remask {
                            let previous_tail;
                            let previous = match &scrolled_all {
                                Some(all) => Before::All(all),
                                None => {
                                    previous_tail =
                                        tail.take().expect("a patch needs the draw commands");
                                    Before::Tail(&previous_tail)
                                }
                            };
                            if remask {
                                key.cut_mask = computed_mask.take();
                            }
                            let (stats, view_now, tail_now, rects) = paint_lot_patched(
                                world,
                                lot,
                                assets,
                                camera,
                                viewport,
                                preview,
                                options,
                                cached,
                                previous,
                                grass,
                                held.clone(),
                                key.cut_mask.as_ref(),
                                Some(&openings),
                                highlights,
                            );
                            key.camera.focus = camera.focus;
                            key.held = held;
                            key.highlights.clone_from(highlights);
                            *cached_stats = stats;
                            *view = Some(view_now);
                            *tail = Some(tail_now);
                            patched = rects;
                            self.last_hit = CacheHit::Patch;
                        }
                        match dirty {
                            Some(dirty) if partial => {
                                patched.extend_from_slice(dirty.full_rects);
                                canvas.restore_rects_from(
                                    cached,
                                    &patched,
                                    dirty.color_only_rects,
                                    bg,
                                );
                            }
                            _ => canvas.restore_pixels_from(cached, bg),
                        }
                        self.entry_is_current = true;
                        return *cached_stats;
                    }
                    if shadows_ok && same_origin {
                        // Refresh cached focus when a focus change produced the
                        // identical cutaway mask so subsequent frames skip
                        // `Mask::new` too.
                        entry.key.camera.focus = camera.focus;
                        let bg = background(time_of_day, house);
                        if self.entry_is_current
                            && let Some(dirty) = dirty
                            && canvas.width == entry.canvas.width
                            && canvas.height == entry.canvas.height
                        {
                            canvas.restore_rects_from(
                                &entry.canvas,
                                dirty.full_rects,
                                dirty.color_only_rects,
                                bg,
                            );
                            self.last_restore_was_partial = true;
                        } else {
                            canvas.restore_pixels_from(&entry.canvas, bg);
                        }
                        self.last_hit = CacheHit::Full;
                        self.entry_is_current = true;
                        return entry.stats;
                    }
                }
            }
        }

        // Compute level-1 wall-shaping apertures once so both Tier-1 validation
        // and any Tier-1 miss repaint share it without scanning objects twice.
        let wall_openings0 = can_cache.then(|| wall_objects_on_level(world, assets, 1));

        // --- Tier 1 check: level-1 static environment (before `objects(1)`) ---
        if can_cache
            && let Some(env) = &mut self.env
            && let Some(openings) = wall_openings0.as_ref()
        {
            let k = &env.key;
            let env_base_match = k.assets_id == assets_id
                && k.width == width
                && k.height == height
                && k.clip_bottom == clip_bottom
                && k.zoom == camera.zoom
                && k.rotation == camera.rotation
                && k.origin == camera.origin
                && k.env_walls == env_walls
                && k.options == options
                && k.time_of_day == time_of_day
                && k.house == house
                && k.show_grid == show_grid
                && (!show_grid || k.grid_flags.as_deref() == grid_slice)
                && k.lot.exact_eq(lot)
                && &k.wall_openings0 == openings;

            if env_base_match {
                let env_mask_match = if env_walls != Walls::Cutaway || k.focus == camera.focus {
                    true
                } else {
                    let mask = computed_mask.get_or_insert_with(|| Mask::new(lot, camera));
                    k.cut_mask.as_ref() == Some(&*mask)
                };

                if env_mask_match
                    && (!options.shadows
                        || level_shadows_match(
                            &k.shadows0,
                            world,
                            assets,
                            camera.rotation,
                            lot.size,
                            0,
                        ))
                {
                    if env_walls == Walls::Cutaway {
                        env.key.focus = camera.focus;
                    }
                    let cut_mask = if camera.walls == Walls::Cutaway {
                        if top == 1 {
                            env.key.cut_mask.clone()
                        } else {
                            Some(computed_mask.unwrap_or_else(|| Mask::new(lot, camera)))
                        }
                    } else {
                        None
                    };
                    canvas.restore_pixels_from(&env.canvas, background(time_of_day, house));
                    let (stats, view, tail) = paint_lot_from_env(
                        world,
                        lot,
                        assets,
                        camera,
                        viewport,
                        preview,
                        options,
                        canvas,
                        held.clone(),
                        cut_mask.as_ref(),
                        env.stats,
                        env.view.as_ref(),
                        highlights,
                    );
                    let shadows = if options.shadows {
                        [
                            env.key.shadows0.clone(),
                            if top >= 2 {
                                collect_level_shadows(world, assets, camera.rotation, lot.size, 1)
                            } else {
                                Vec::new()
                            },
                        ]
                    } else {
                        [Vec::new(), Vec::new()]
                    };
                    let key = LotKey {
                        assets_id,
                        width,
                        height,
                        clip_bottom,
                        camera: *camera,
                        cut_mask,
                        preview,
                        options,
                        time_of_day,
                        house,
                        show_grid,
                        grid_flags: grid_slice.map(<[u8]>::to_vec),
                        lot: lot.clone(),
                        held,
                        shadows,
                        objects: collect_objects(world, assets, preview),
                        hidden_people: hidden_people(&world.objects).collect(),
                        highlights: highlights.clone(),
                        wall_openings0: openings.clone(),
                    };
                    retire_entry(
                        &mut self.entry,
                        &mut self.others,
                        &mut self.spare_entry,
                        phase_seed,
                    );
                    store_entry(
                        &mut self.entry,
                        &mut self.spare_entry,
                        key,
                        canvas,
                        stats,
                        view,
                        tail,
                    );
                    self.last_hit = CacheHit::Environment;
                    self.entry_is_current = true;
                    return stats;
                }
            }
        }

        // --- Full cache miss: refresh grass tables only when grass inputs changed ---
        // Every cacheable miss is snapshotted, panning or not: the next
        // frame of a pan scrolls from it (or patches it), where a skipped
        // snapshot would leave nothing to scroll and miss again.
        if can_cache {
            retire_entry(
                &mut self.entry,
                &mut self.others,
                &mut self.spare_entry,
                phase_seed,
            );
        } else {
            self.others.clear();
        }

        let grass_matches = self
            .grass
            .as_ref()
            .is_some_and(|g| g.key.matches(lot, camera, options.terrain_detail));
        if !grass_matches {
            self.grass = Some(GrassEntry {
                key: GrassKey::from(lot, camera, options.terrain_detail),
                grass: Grass::with_detail(lot, camera, options.terrain_detail),
            });
        }
        let grass = &self.grass.as_ref().expect("grass populated").grass;

        let cut_mask = if camera.walls == Walls::Cutaway {
            Some(computed_mask.unwrap_or_else(|| Mask::new(lot, camera)))
        } else {
            None
        };

        let mut env_canvas_slot = if can_cache {
            self.env.take().map(|e| e.canvas)
        } else {
            None
        };
        let mut env_stats = Stats::default();
        let mut env_view = None;
        let (stats, view, tail) = paint_lot_with_env_hook(
            world,
            lot,
            assets,
            camera,
            viewport,
            preview,
            options,
            canvas,
            grass,
            held.clone(),
            cut_mask.as_ref(),
            wall_openings0.as_ref(),
            can_cache,
            highlights,
            |env_src, stats_so_far, view_so_far| {
                if can_cache {
                    let target =
                        env_canvas_slot.get_or_insert_with(|| Canvas::new(0, 0, [0, 0, 0]));
                    target.snapshot_pixels_from(env_src);
                    env_stats = stats_so_far;
                    env_view = view_so_far.cloned();
                }
            },
        );

        self.last_hit = CacheHit::Miss;

        if !can_cache {
            self.entry_is_current = false;
            return stats;
        }

        let (shadows0, shadows1) = if options.shadows {
            (
                collect_level_shadows(world, assets, camera.rotation, lot.size, 0),
                if top >= 2 {
                    collect_level_shadows(world, assets, camera.rotation, lot.size, 1)
                } else {
                    Vec::new()
                },
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let grid_flags = grid_slice.map(<[u8]>::to_vec);

        if let Some(env_canvas) = env_canvas_slot {
            let env_key = EnvKey {
                assets_id,
                width,
                height,
                clip_bottom,
                zoom: camera.zoom,
                rotation: camera.rotation,
                origin: camera.origin,
                env_walls,
                focus: if env_walls == Walls::Cutaway {
                    camera.focus
                } else {
                    Focus::default()
                },
                cut_mask: if env_walls == Walls::Cutaway {
                    cut_mask.clone()
                } else {
                    None
                },
                options,
                time_of_day,
                house,
                show_grid,
                grid_flags: grid_flags.clone(),
                lot: lot.clone(),
                shadows0: shadows0.clone(),
                wall_openings0: wall_openings0.clone().unwrap_or_default(),
            };
            self.env = Some(EnvEntry {
                key: env_key,
                canvas: env_canvas,
                stats: env_stats,
                view: env_view,
            });
        }

        let key = LotKey {
            assets_id,
            width,
            height,
            clip_bottom,
            camera: *camera,
            cut_mask,
            preview,
            options,
            time_of_day,
            house,
            show_grid,
            grid_flags,
            lot: lot.clone(),
            held,
            shadows: [shadows0, shadows1],
            objects: collect_objects(world, assets, preview),
            hidden_people: hidden_people(&world.objects).collect(),
            highlights: highlights.clone(),
            wall_openings0: wall_openings0.unwrap_or_default(),
        };
        store_entry(
            &mut self.entry,
            &mut self.spare_entry,
            key,
            canvas,
            stats,
            view,
            tail,
        );
        self.entry_is_current = true;
        stats
    }
}

/// How many Tier-2 surfaces of other [`scroll_phase`]s [`LotCache`] keeps
/// beside `entry`: two row parities by about two flat-trim fix-ups.
const MAX_OTHER_PHASES: usize = 3;

/// Before a repaint replaces the Tier-2 `entry`: when `keep` (only the
/// scroll's phase kept it from scrolling), moves it into `others` in place
/// of any surface of its phase, dropping the oldest beyond
/// [`MAX_OTHER_PHASES`]; otherwise lets `others` go. A dropped surface's
/// canvas is recycled into `spare`.
fn retire_entry(
    entry: &mut Option<Entry>,
    others: &mut Vec<Entry>,
    spare: &mut Option<Canvas>,
    keep: bool,
) {
    let mut recycle = |old: Entry| {
        if spare.is_none() {
            *spare = Some(old.canvas);
        }
    };
    if !keep {
        others.drain(..).for_each(&mut recycle);
        return;
    }
    let Some(old) = entry.take() else {
        return;
    };
    let phase = scroll_phase(&old.key.camera);
    if let Some(i) = others
        .iter()
        .position(|e| scroll_phase(&e.key.camera) == phase)
    {
        recycle(others.remove(i));
    }
    others.push(old);
    if others.len() > MAX_OTHER_PHASES {
        recycle(others.remove(0));
    }
}

fn store_entry(
    slot: &mut Option<Entry>,
    spare: &mut Option<Canvas>,
    key: LotKey,
    canvas: &Canvas,
    stats: Stats,
    view: Option<ViewDependence>,
    tail: LotTail,
) {
    match slot {
        Some(entry) => {
            entry.key = key;
            entry.canvas.snapshot_pixels_from(canvas);
            entry.stats = stats;
            entry.view = view;
            entry.tail = Some(tail);
        }
        None => {
            let mut snapshot = spare.take().unwrap_or_else(|| Canvas::new(0, 0, [0, 0, 0]));
            snapshot.snapshot_pixels_from(canvas);
            *slot = Some(Entry {
                key,
                canvas: snapshot,
                stats,
                view,
                tail: Some(tail),
            });
        }
    }
}
