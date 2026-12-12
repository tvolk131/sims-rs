//! Deterministic procedural isometric furniture rasterizer.
//!
//! Renders 3D box-composite furniture across all 4 Sims 1 DGRP cardinal
//! rotations (`1, 4, 16, 64`) and all 3 zoom levels (`1` far, `2` mid, `3`
//! near) into 5-6-5 quantized `PALT` + z-buffered/alpha `SPR2` + `DGRP` chunks.

use crate::ir::{DgrpChunk, DgrpView, PaltChunk, Spr2Chunk, Spr2Frame, Spr2Pixel};
use crate::manifest::SpriteSpec;
use sims_formats::sprite::{DrawSprite, DrawView};
use std::collections::BTreeMap;

mod geometry;
mod raster;
#[cfg(test)]
mod tests;

use geometry::shape_geometry;
use raster::{PaletteBuilder, rasterize_view, shade};

/// The 4 DGRP direction bitmasks expected by `sims-render` (NE/SE/SW/NW order).
pub const DGRP_DIRECTIONS: [u32; 4] = [1, 4, 16, 64];
/// The 3 DGRP zoom levels (`1` = far, `2` = mid, `3` = near).
pub const DGRP_ZOOMS: [u32; 3] = [1, 2, 3];

/// Built-in geometric furniture silhouettes for clean-room starter objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FurnitureShape {
    Bench,
    Cot,
    Basin,
    Toilet,
    Sofa,
    Television,
    Bookshelf,
    Table,
    Chair,
    FloorLamp,
    TrashCan,
    FrontDoor,
    Mailbox,
    Box,
    DoubleBed,
    DoubleBedLeft,
    DoubleBedRight,
    Fridge,
    Counter,
    Stove,
    MealPlate,
    WallPhone,
    Shower,
    /// A wall-hung mirror: a wooden frame (trim) around beveled glass (primary) with streaks of
    /// reflected light (accent), on the wall behind its tile like [`FurnitureShape::WallPhone`].
    Mirror,
    /// A wall-hung casement window: a frame (trim) around glass (primary) split into four panes
    /// by muntins, with a sill below and a glint of sky (accent), on the wall behind its tile.
    Window,
    /// A potted houseplant: a pot (primary) with a rim (trim) and a fern's fronds (accent)
    /// spreading above it, standing on the floor.
    Houseplant,
}

impl FurnitureShape {
    /// Every name a shape goes by in `.antics` (`Sprite::procedural("name", ..)`) and in an
    /// `object.toml` (`shape = "name"`): each shape's own name, then any other names it answers to.
    pub const NAMES: &[(&str, FurnitureShape)] = &[
        ("bench", FurnitureShape::Bench),
        ("cot", FurnitureShape::Cot),
        ("bed", FurnitureShape::Cot),
        ("basin", FurnitureShape::Basin),
        ("toilet", FurnitureShape::Toilet),
        ("sofa", FurnitureShape::Sofa),
        ("couch", FurnitureShape::Sofa),
        ("television", FurnitureShape::Television),
        ("tv", FurnitureShape::Television),
        ("bookshelf", FurnitureShape::Bookshelf),
        ("bookcase", FurnitureShape::Bookshelf),
        ("table", FurnitureShape::Table),
        ("chair", FurnitureShape::Chair),
        ("floor_lamp", FurnitureShape::FloorLamp),
        ("lamp", FurnitureShape::FloorLamp),
        ("trash_can", FurnitureShape::TrashCan),
        ("trash", FurnitureShape::TrashCan),
        ("front_door", FurnitureShape::FrontDoor),
        ("door", FurnitureShape::FrontDoor),
        ("mailbox", FurnitureShape::Mailbox),
        ("box", FurnitureShape::Box),
        ("double_bed", FurnitureShape::DoubleBed),
        ("double_bed_left", FurnitureShape::DoubleBedLeft),
        ("double_bed_right", FurnitureShape::DoubleBedRight),
        ("fridge", FurnitureShape::Fridge),
        ("counter", FurnitureShape::Counter),
        ("stove", FurnitureShape::Stove),
        ("meal_plate", FurnitureShape::MealPlate),
        ("plate", FurnitureShape::MealPlate),
        ("wall_phone", FurnitureShape::WallPhone),
        ("phone", FurnitureShape::WallPhone),
        ("shower", FurnitureShape::Shower),
        ("mirror", FurnitureShape::Mirror),
        ("window", FurnitureShape::Window),
        ("houseplant", FurnitureShape::Houseplant),
        ("plant", FurnitureShape::Houseplant),
    ];

    /// The shape a name in [`FurnitureShape::NAMES`] stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<FurnitureShape> {
        Self::NAMES
            .iter()
            .find(|(candidate, _)| *candidate == name)
            .map(|&(_, shape)| shape)
    }

    /// The shape's own name: the first of its [`FurnitureShape::NAMES`].
    #[must_use]
    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, shape)| *shape == self)
            .map_or("", |&(name, _)| name)
    }

    /// Every name in [`FurnitureShape::NAMES`], comma-separated, for an error naming the choices.
    #[must_use]
    pub fn valid_names() -> String {
        join_names(Self::NAMES)
    }
}

/// The names of a name table, comma-separated.
pub(crate) fn join_names<T>(names: &[(&str, T)]) -> String {
    names
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// An axis-aligned 3D box in normalized tile space (`x, y in [-0.5, 0.5]`, `z >= 0`).
#[derive(Debug, Clone, Copy)]
pub struct IsoBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub base_rgb: [u8; 3],
}

/// Generated sprite bundle ready to encode into an IFF file.
#[derive(Debug, Clone)]
pub struct GeneratedSprites {
    pub palt: PaltChunk,
    pub spr2: Spr2Chunk,
    pub dgrp: DgrpChunk,
}

/// Generates complete 4-rotation × 3-zoom isometric `PALT` + `SPR2` + `DGRP`
/// chunks for a procedural furniture specification.
#[must_use]
pub fn generate_furniture_sprites(
    spec: &SpriteSpec,
    palt_id: u16,
    spr2_id: u16,
    dgrp_id: u16,
    label: &str,
) -> GeneratedSprites {
    let boxes = shape_geometry(spec.shape, spec.primary_rgb, spec.accent_rgb, spec.trim_rgb);
    let mut palette = PaletteBuilder::new();
    let mut frames = Vec::with_capacity(12);
    let mut views = Vec::with_capacity(12);

    for (dir_idx, &direction) in DGRP_DIRECTIONS.iter().enumerate() {
        for &zoom in &DGRP_ZOOMS {
            let frame_index = frames.len() as u32;
            let (frame, origin_y) = rasterize_view(&boxes, dir_idx, zoom, palt_id, &mut palette);
            let anchor_x = -(i32::from(frame.width) / 2);
            let anchor_y = -(origin_y as i32);
            frames.push(frame);
            views.push(DrawView {
                direction,
                zoom,
                sprites: vec![DrawSprite {
                    id: u32::from(spr2_id),
                    frame: frame_index,
                    x: anchor_x,
                    y: anchor_y,
                    flags: 0,
                    object: [0.0, 0.0, 0.0],
                }],
            });
        }
    }

    GeneratedSprites {
        palt: PaltChunk {
            id: palt_id,
            label: format!("{label} Palette"),
            colors: palette.colors,
        },
        spr2: Spr2Chunk {
            id: spr2_id,
            label: format!("{label} Sprites"),
            version: 1001,
            default_palette: u32::from(palt_id),
            frames,
        },
        dgrp: DgrpChunk {
            id: dgrp_id,
            label: format!("{label} DrawGroup"),
            version: 20004,
            views: views.into_iter().map(DgrpView::from).collect(),
        },
    }
}
