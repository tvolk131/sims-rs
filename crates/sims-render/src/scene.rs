//! Draws a lot: terrain, floors, walls and objects, level by level.

use crate::assets::Assets;
use crate::camera::{self, Camera, Walls, Zoom};
#[cfg(test)]
use crate::canvas::Image;
use crate::canvas::{
    Canvas, CanvasBand, Image as CanvasImage, RowSpans, SpriteDepth, WallDepth, clip_span, clip_x,
};
use crate::caps::{self, Cap, Corners, Line, solid};
use crate::cutaway::{self, Mask};
use crate::depth::{Anchor, Depth};
use crate::grass::{self, Grass, TerrainDetail};
use crate::light::Light;
use crate::lot::{self, Lot, WallCell};
use crate::pools::{self, Pools};
use crate::shadows;
use crate::wall_rows;
use rayon::prelude::*;
use sims_sim::{CowMap, Object, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

mod bands;
mod commands;
mod entry;
mod floors;
mod geometry;
mod headline;
mod held;
mod highlights;
mod moving;
mod objects;
mod order;
mod painter;
mod painting;
mod patch;
mod placement;
mod scroll;
#[cfg(test)]
pub(crate) mod tests;
mod walls;

use bands::{MAX_BAND_WORKERS, band_pool, default_band_count, rasterize_band};
use commands::{
    DrawCmd, DrawCmdKind, PixelDepthMode, ResolvedCmd, ResolvedCmdKind, ResolvedWallLight, RowBlit,
    RowBuffer, RowDepthMode, RowLight, SpriteRef, SpriteShading, WallDepthMode, WallLight,
};
pub use entry::{
    draw, draw_held, draw_held_with_options, draw_lot, draw_lot_in_viewport,
    draw_lot_in_viewport_with_options, draw_lot_with_band_count, draw_lot_with_preview,
    draw_lot_with_preview_and_options,
};
use floors::PLAIN_STYLE;
pub(crate) use floors::shadow_of_chain;
use geometry::{
    Cut, Level, Segment, edge, ground_shows, seen_tile, segments, trim_frame, wall_side,
};
pub(crate) use geometry::{Edge, wall_objects_on_level};
pub use headline::{HeadlineDraw, HeadlineIconDraw, draw_person_headline};
pub use held::{
    PersonAttach, draw_held_by, draw_held_by_highlighted, draw_held_except,
    draw_held_except_highlighted, draw_held_with_attach, held_by,
};
use held::{SlotPoint, draws_slot, held_trees, listed_in, outermost_holder, person_point};
pub use highlights::{Highlights, TransientMoving, multi_tile_group};
use highlights::{NO_HIGHLIGHTS, multi_tile_group_in, tree_of};
#[cfg(test)]
pub(crate) use moving::moving_roots;
pub(crate) use moving::{TilePlaces, hidden_people, moving_roots_classified};
pub use moving::{draw_moving_pass_for_objects, draw_moving_pass_highlighted, moving_pass_objects};
pub use objects::sprite_visible;
use objects::{
    BEFORE, CONTAINER, CONTAINER_SLOT, FACING, FLAGS, HIDDEN, LINK_SLOT, LINKED_AFTER, ZERO_EXTENT,
    buy_preview_overrides, rotate_direction,
};
use order::{draw_key, id_word, in_slot, object_order, wall_order};
use painter::{rasterize_bands, resolve_commands};
use painting::{Pass, cut, draw_set, paint, paint_with_precomputed};
pub use painting::{draw_lot_with_preview_and_highlights, draw_with, holds_person};
pub(crate) use painting::{paint_lot_from_env, paint_lot_with_env_hook};
pub(crate) use patch::{Before, LotCommands, LotTail, paint_lot_patched};
pub(crate) use placement::place_moved;
use placement::{object_edge, part_fine, place, place_base, project_fine_terrain, sprite_offset};
pub use placement::{object_screen, view_direction};
pub(crate) use scroll::{ViewDependence, paint_lot_scrolled, scroll_phase, worth_scrolling};
use walls::split_half_rect;

/// Rows between a tile's left corner and the top of its first grass
/// column (matched against the original's screen).
const GRASS_ROW: i32 = 0;
const GRASS_COLUMN: i32 = 1;

/// Object sprites sit one pixel right of the point the camera projects
/// them to, measured against the walls and floors around them. The camera
/// origin is fitted to the tile art, and the original places the two
/// kinds of art one pixel apart, at every zoom. The floor pass projects a
/// tile (0x4b3c88) and draws at x less [this+0x5c] = 8 << zoom
/// (0x4af414..0x4af417, set at 0x4a6cfa and 0x4a7cb7); objects go at
/// [ebx+0x10] plus the DGRP x (0x437b1f..0x437b3c), from 0x4b97ea through
/// 0x4a9dc7 / 0x4a9c50 off origin `[0x6f00d0]`; walls and tile rects take
/// 1 off that origin (0x4ac1c5..0x4ac1d4, 0x4ac21b..0x4ac23c,
/// 0x4ac2c3..0x4ac2d1). The camera's origin is `[0x6f00d0]` less 1, so the
/// pixel does not depend on the zoom.
const OBJECT_COLUMN: i32 = 1;

/// What the window shows outside the lot by day: the original's grey
/// (`0x737373`, 5-6-5 red 14, green 28, blue 14), widened to 8 bits a
/// channel. See [`background`] for other times of day and house 99.
pub const BACKGROUND: [u8; 3] = [115, 113, 115];

/// What the window shows outside the lot (0x4aa9bd, filled by 0x4aaa26):
/// chosen from the house number (global 10) and the time of day (global 4),
/// then packed into the original's 16-bit display mode (0x49f0ae) and
/// widened back to 8 bits a channel.
///
/// House 99 (the cloud lot) takes `0x14148c` at every time of day. Any
/// other house takes `0x737373` by day (0), `0x404040` at dusk or dawn
/// (1 or 3), `0x1a1a1a` at night (2) and `0x0000ff` for any other value.
pub fn background(time_of_day: i16, house: i16) -> [u8; 3] {
    let rgb = if house == 99 {
        [0x14, 0x14, 0x8c]
    } else {
        match time_of_day {
            0 => [0x73, 0x73, 0x73],
            1 | 3 => [0x40, 0x40, 0x40],
            2 => [0x1a, 0x1a, 0x1a],
            _ => [0x00, 0x00, 0xff],
        }
    };
    crate::canvas::quantize565(rgb)
}

/// Graphics options that control how `Painter` renders the lot
/// (`cTSOptions`: object floor shadows `[0x6f0188]` at `0x4e5fb2`/`0x4ae846`,
/// dynamic lamp light pools `[0x6f018a]` at `0x4e5fd5`/`0x4c7c1a`/`0x4c835c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// Cast object floor shadows (`[0x6f0188]`).
    pub shadows: bool,
    /// Render dynamic lamp pools on floors and walls (`[0x6f018a]` at
    /// `0x4c7c1a` and `0x4c835c`); base room shading always applies.
    pub lighting: bool,
    /// The grass blades (Options → Terrain Detail, [`TerrainDetail`]).
    pub terrain_detail: TerrainDetail,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            shadows: true,
            lighting: true,
            terrain_detail: TerrainDetail::High,
        }
    }
}

/// Counts of what one frame drew, for tests and the viewer's status line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub floors: usize,
    pub walls: usize,
    pub objects: usize,
    /// Wall faces whose shape or pattern the game files lack.
    pub missing_walls: usize,
    /// Objects with no sprites for this view.
    pub missing_objects: usize,
}

type ObjectEntry<'a> = (Anchor, [i32; 2], u16, &'a Object, [f32; 3], [i32; 2], bool);

struct Painter<'a> {
    pass: Pass,
    /// The objects that hold a person, for passes other than `All`.
    held: BTreeSet<u16>,
    /// Off-lot Buy Mode held preview parts rendered at their on-lot
    /// `"Tile Cursor"` positions (`0x42242f`), mapped to `([x, y, level], lift)`.
    preview_overrides: BTreeMap<u16, ([i32; 3], f32)>,
    /// Active house viewport bottom (`word ptr [0x6f0c14]`), clamped to the
    /// canvas height.
    clip_bottom: i32,
    /// Graphics options (`shadows` `[0x6f0188]`, `lighting` `[0x6f018a]`).
    options: RenderOptions,
    world: &'a World,
    lot: &'a Lot,
    camera: &'a Camera,
    assets: &'a mut Assets,
    canvas: &'a mut Canvas,
    grass: Option<&'a Grass>,
    depth: Depth,
    stats: Stats,
    band_override: Option<usize>,
    /// Every draw command of the frame so far, in drawing order.
    commands: Vec<DrawCmd>,
    /// How many of `commands` [`Painter::flush_commands`] has rasterized.
    flushed: usize,
    /// Where in `commands` level 1's objects start (see `patch`).
    tail_from: usize,
    object_scratch: Vec<ObjectEntry<'a>>,
    /// The pointed objects and those moving for a while ([`Highlights`]).
    highlights: &'a Highlights,
    /// Where each drawn person draws what it holds ([`PersonAttach`]).
    person_attach: BTreeMap<u16, PersonAttach>,
    /// In the held pass, the person and slot whose slot list names each
    /// object ([`listed_in`]); empty in the other passes.
    listed: BTreeMap<u16, (u16, usize)>,
    /// The plainly lit wall blits of the level's runs so far, in the
    /// original's order, and what the next one does with them.
    row_blits: Vec<RowBlit>,
    row_colors: wall_rows::Colors,
    row_buffer: RowBuffer,
    /// What of the drawing depends on where the view is, not only on
    /// positions relative to the camera origin, when the caller records it
    /// ([`ViewDependence`]).
    view: Option<ViewDependence>,
}

/// The shadow code, turned into the view by `rotation`, and strength of the
/// first object on tile `[x, y]` of `level` that casts a shadow (`0x4ae844`,
/// `0x434e23`).
pub(crate) fn shadow_of_tile(
    world: &World,
    assets: &mut Assets,
    rotation: u8,
    level: i32,
    [x, y]: [i32; 2],
) -> Option<(u8, i16)> {
    let grid = world
        .arrays
        .get(&[3, 103][usize::try_from(level - 1).ok()?])?;
    let cell = Lot::cell(usize::try_from(x).ok()?, usize::try_from(y).ok()?) * 2;
    let word = grid.data.get(cell..cell + 2)?;
    let head = i16::from_le_bytes([word[0], word[1]]);
    shadow_of_chain(world, assets, rotation, head)
}
