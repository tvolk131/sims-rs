//! The draw commands a painter records and the rasterizer resolves.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SpriteRef {
    Floor(u16, usize),
    PoolTile(u8, usize),
    PoolCorner(u8, usize),
    Water(u8, usize),
    Pattern(u16, usize, u8),
    Shape(u16, bool, usize, u8),
    ObjectShape(usize, u16, bool, usize, u8),
    Trim(bool, usize, u16),
    GroupPart(usize, u16, u32, usize, usize),
}

impl SpriteRef {
    pub(super) fn resolve(self, assets: &Assets) -> Option<(&CanvasImage, &RowSpans)> {
        match self {
            SpriteRef::Floor(id, zoom) => assets.floor_cached(id, zoom),
            SpriteRef::PoolTile(mask, zoom) => assets.pool_tile_cached(mask, zoom),
            SpriteRef::PoolCorner(corner, zoom) => assets.pool_corner_cached(corner, zoom),
            SpriteRef::Water(mask, zoom) => assets.water_tile_cached(mask, zoom),
            SpriteRef::Pattern(id, zoom, frame) => assets.pattern_cached(id, zoom, frame as usize),
            SpriteRef::Shape(style, cut, zoom, frame) => {
                assets.shape_cached(style, cut, zoom, frame as usize)
            }
            SpriteRef::ObjectShape(res, ws, cut, zoom, frame) => {
                assets.object_shape_cached(res, ws, cut, zoom, frame as usize)
            }
            SpriteRef::Trim(cut, zoom, frame) => assets.trim_cached(cut, zoom, frame as usize),
            SpriteRef::GroupPart(res, group, dir, zoom, idx) => {
                assets.group_part_cached(res, group, dir, zoom, idx)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowLight {
    Flat(Light),
    FloorPools {
        base: u32,
        zoom: usize,
        origins: [Option<[i32; 2]>; 2],
        offset: [i32; 2],
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowDepthMode {
    Floor {
        base_d: i32,
        first_row: i32,
    },
    FlatTrim {
        view: [i32; 2],
        ground: i32,
        level: i32,
        flat_offset: i32,
        top_y: i32,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WallLight {
    Flat(Light),
    WallPools {
        base: u32,
        zoom: usize,
        along_y: bool,
        rise: i64,
        lamps: [Option<(i32, usize)>; 2],
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WallDepthMode {
    Straight {
        anchor: Anchor,
        first: i32,
        sprite_left: i32,
    },
    Diagonal {
        anchor: Anchor,
        edge_on: bool,
    },
}

impl WallDepthMode {
    /// The wall's depth at screen pixel (`sx`, `sy`).
    pub(super) fn at(&self, table: &Depth, sx: i32, sy: i32) -> i32 {
        match *self {
            WallDepthMode::Straight {
                anchor,
                first,
                sprite_left,
            } => table.wall(anchor, sy, first, sx.saturating_sub(sprite_left)),
            WallDepthMode::Diagonal { anchor, edge_on } => table.diagonal(anchor, sy, edge_on),
        }
    }
}

/// A plainly lit wall blit, kept for the row buffer (see `wall_rows`).
#[derive(Clone)]
pub(super) struct RowBlit {
    pub(super) pattern: SpriteRef,
    pub(super) mask: SpriteRef,
    pub(super) light: Light,
    pub(super) rows: std::ops::Range<usize>,
}

impl RowBlit {
    pub(super) fn resolve<'a>(&self, assets: &'a Assets) -> Option<wall_rows::Blit<'a>> {
        let (pattern, pattern_spans) = self.pattern.resolve(assets)?;
        let (_, mask_spans) = self.mask.resolve(assets)?;
        Some(wall_rows::Blit {
            pattern,
            pattern_spans,
            mask_spans,
            light: self.light,
            rows: self.rows.clone(),
        })
    }
}

/// What placing a wall face does with the row buffer (see `wall_rows`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowBuffer {
    /// Nothing: the face is drawn out of the original's order.
    Skip,
    /// The face is drawn and passes through the buffer.
    Draw,
    /// The face only passes through the buffer; the rest of it is drawn
    /// later.
    Only,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SpriteShading {
    Flat(Light),
    Blocked,
    /// Through the pointer's palette ([`crate::canvas::tint_pointed`]).
    Pointed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PixelDepthMode {
    Flat(i32),
    Sprite(Anchor),
    Trim { anchor: Anchor, left: i32 },
}

#[derive(PartialEq, Eq)]
pub(super) enum DrawCmdKind {
    GrassTile {
        view: [i32; 2],
        heights: [u8; 4],
        shades: [u8; 4],
        colors: [u8; 4],
        left: i32,
        bottom: i32,
        zoom: u32,
        depth: i32,
        depth_clamped: u16,
        clip_bottom: i32,
    },
    TerrainGrid {
        left: i32,
        y_left: i32,
        y_top: i32,
        y_right: i32,
        half_w: i32,
        step: i32,
        mask: u8,
        clip_bottom: i32,
    },
    RowDepthSprite {
        sprite: SpriteRef,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        light: RowLight,
        depth: RowDepthMode,
    },
    WaterOverlay {
        sprite: SpriteRef,
        at: [i32; 2],
        clip_bottom: i32,
        light: Light,
        water_base: i32,
        first_row: i32,
    },
    ShadowMask {
        zoom: usize,
        code: u8,
        at: [i32; 2],
        strength: i32,
        base_d: i32,
        first_row: i32,
    },
    MaskedWall {
        pattern: SpriteRef,
        mask: SpriteRef,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        light: WallLight,
        depth: WallDepthMode,
    },
    /// Screen pixels a wall takes from the row buffer (see `wall_rows`).
    WallLeftovers {
        pixels: Vec<([i32; 2], [u8; 3])>,
        depth: WallDepthMode,
    },
    DepthSprite {
        sprite: SpriteRef,
        at: [i32; 2],
        flip: bool,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        shading: SpriteShading,
        depth: PixelDepthMode,
    },
    /// Legacy `SPR#` DGRP part without depth companion (`0x4c7213` -> `0x4c27c6`):
    /// writes shaded color and `pen` ID without depth testing or writing depth.
    LegacyColorSprite {
        sprite: SpriteRef,
        at: [i32; 2],
        flip: bool,
        pen: Option<u16>,
        shading: SpriteShading,
    },
}

#[derive(PartialEq, Eq)]
pub(super) struct DrawCmd {
    pub(super) y0: usize,
    pub(super) y1: usize,
    pub(super) kind: DrawCmdKind,
}

pub(super) enum ResolvedCmdKind<'a> {
    GrassTile {
        view: [i32; 2],
        heights: [u8; 4],
        shades: [u8; 4],
        colors: [u8; 4],
        left: i32,
        bottom: i32,
        zoom: u32,
        depth: i32,
        depth_clamped: u16,
        clip_bottom: i32,
    },
    TerrainGrid {
        left: i32,
        y_left: i32,
        y_top: i32,
        y_right: i32,
        half_w: i32,
        step: i32,
        mask: u8,
        clip_bottom: i32,
    },
    RowDepthSprite {
        image: &'a CanvasImage,
        spans: &'a RowSpans,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        light: RowLight,
        depth: RowDepthMode,
    },
    WaterOverlay {
        image: &'a CanvasImage,
        spans: &'a RowSpans,
        at: [i32; 2],
        clip_bottom: i32,
        light: Light,
        water_base: i32,
        first_row: i32,
    },
    ShadowMask {
        mask: &'a crate::shadows::Mask,
        at: [i32; 2],
        strength: i32,
        base_d: i32,
        first_row: i32,
    },
    MaskedWall {
        pattern: &'a CanvasImage,
        pat_spans: &'a RowSpans,
        mask: &'a CanvasImage,
        mask_spans: &'a RowSpans,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        light: ResolvedWallLight<'a>,
        depth: WallDepthMode,
    },
    WallLeftovers {
        pixels: &'a [([i32; 2], [u8; 3])],
        depth: WallDepthMode,
    },
    DepthSprite {
        image: &'a CanvasImage,
        spans: &'a RowSpans,
        at: [i32; 2],
        flip: bool,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        shading: SpriteShading,
        depth: PixelDepthMode,
    },
    LegacyColorSprite {
        image: &'a CanvasImage,
        at: [i32; 2],
        flip: bool,
        pen: Option<u16>,
        shading: SpriteShading,
    },
}

pub(super) enum ResolvedWallLight<'a> {
    Flat(Light),
    WallPools {
        base: u32,
        rise: i64,
        pools: [Option<pools::WallPoolRef<'a>>; 2],
    },
}

pub(super) struct ResolvedCmd<'a> {
    pub(super) y0: usize,
    pub(super) y1: usize,
    pub(super) kind: ResolvedCmdKind<'a>,
}
