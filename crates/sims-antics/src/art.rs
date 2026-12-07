//! Deterministic procedural isometric furniture rasterizer.
//!
//! Renders 3D box-composite furniture across all 4 Sims 1 DGRP cardinal
//! rotations (`1, 4, 16, 64`) and all 3 zoom levels (`1` far, `2` mid, `3`
//! near) into 5-6-5 quantized `PALT` + z-buffered/alpha `SPR2` + `DGRP` chunks.

use crate::ir::{DgrpChunk, DgrpView, PaltChunk, Spr2Chunk, Spr2Frame, Spr2Pixel};
use crate::manifest::SpriteSpec;
use sims_formats::sprite::{DrawSprite, DrawView};
use std::collections::BTreeMap;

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

fn shape_geometry(
    shape: FurnitureShape,
    primary: [u8; 3],
    accent: [u8; 3],
    trim: [u8; 3],
) -> Vec<IsoBox> {
    match shape {
        FurnitureShape::Bench => vec![
            // Four corner legs
            IsoBox {
                min: [-0.42, -0.22, 0.0],
                max: [-0.34, -0.14, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.34, -0.22, 0.0],
                max: [0.42, -0.14, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.42, 0.14, 0.0],
                max: [-0.34, 0.22, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.34, 0.14, 0.0],
                max: [0.42, 0.22, 0.28],
                base_rgb: trim,
            },
            // Bench seat plank
            IsoBox {
                min: [-0.45, -0.24, 0.28],
                max: [0.45, 0.24, 0.38],
                base_rgb: primary,
            },
            // Slatted backrest
            IsoBox {
                min: [-0.44, 0.16, 0.38],
                max: [0.44, 0.24, 0.72],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Cot => vec![
            // Frame legs
            IsoBox {
                min: [-0.44, -0.44, 0.0],
                max: [-0.36, -0.36, 0.22],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, -0.44, 0.0],
                max: [0.44, -0.36, 0.22],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.44, 0.36, 0.0],
                max: [-0.36, 0.44, 0.22],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, 0.36, 0.0],
                max: [0.44, 0.44, 0.22],
                base_rgb: trim,
            },
            // Cot canvas base
            IsoBox {
                min: [-0.44, -0.44, 0.22],
                max: [0.44, 0.44, 0.36],
                base_rgb: primary,
            },
            // Pillow & blanket fold
            IsoBox {
                min: [-0.36, 0.18, 0.36],
                max: [0.36, 0.40, 0.48],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.42, -0.42, 0.36],
                max: [0.42, 0.14, 0.42],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Basin => vec![
            // Ceramic pedestal
            IsoBox {
                min: [-0.20, -0.20, 0.0],
                max: [0.20, 0.20, 0.36],
                base_rgb: primary,
            },
            // Bowl rim
            IsoBox {
                min: [-0.32, -0.28, 0.36],
                max: [0.32, 0.28, 0.56],
                base_rgb: accent,
            },
            // Rear cistern / backsplash
            IsoBox {
                min: [-0.28, 0.14, 0.56],
                max: [0.28, 0.30, 0.92],
                base_rgb: primary,
            },
            // Metallic flush handle accent
            IsoBox {
                min: [-0.34, 0.18, 0.80],
                max: [-0.28, 0.24, 0.86],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Table => vec![
            IsoBox {
                min: [-0.40, -0.40, 0.0],
                max: [-0.32, -0.32, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.32, -0.40, 0.0],
                max: [0.40, -0.32, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.40, 0.32, 0.0],
                max: [-0.32, 0.40, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.32, 0.32, 0.0],
                max: [0.40, 0.40, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.45, -0.45, 0.55],
                max: [0.45, 0.45, 0.65],
                base_rgb: primary,
            },
        ],
        FurnitureShape::Chair => vec![
            IsoBox {
                min: [-0.26, -0.26, 0.0],
                max: [-0.18, -0.18, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.18, -0.26, 0.0],
                max: [0.26, -0.18, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.26, 0.18, 0.0],
                max: [-0.18, 0.26, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.18, 0.18, 0.0],
                max: [0.26, 0.26, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.28, -0.28, 0.30],
                max: [0.28, 0.28, 0.38],
                base_rgb: primary,
            },
            IsoBox {
                min: [-0.28, 0.20, 0.38],
                max: [0.28, 0.28, 0.78],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Box => vec![IsoBox {
            min: [-0.35, -0.35, 0.0],
            max: [0.35, 0.35, 0.60],
            base_rgb: primary,
        }],
        FurnitureShape::DoubleBed => vec![
            // Corner posts
            IsoBox {
                min: [-0.46, -0.46, 0.0],
                max: [-0.38, -0.38, 0.50],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.38, -0.46, 0.0],
                max: [0.46, -0.38, 0.50],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.46, 0.38, 0.0],
                max: [-0.38, 0.46, 0.86],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.38, 0.38, 0.0],
                max: [0.46, 0.46, 0.86],
                base_rgb: trim,
            },
            // Wooden base plinth & headboard
            IsoBox {
                min: [-0.46, -0.46, 0.14],
                max: [0.46, 0.46, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.44, 0.38, 0.28],
                max: [0.44, 0.46, 0.80],
                base_rgb: trim,
            },
            // Low footboard rail
            IsoBox {
                min: [-0.44, -0.46, 0.28],
                max: [0.44, -0.40, 0.44],
                base_rgb: trim,
            },
            // Mattress & quilted comforter
            IsoBox {
                min: [-0.42, -0.40, 0.28],
                max: [0.42, 0.38, 0.46],
                base_rgb: primary,
            },
            // Twin pillows
            IsoBox {
                min: [-0.36, 0.16, 0.46],
                max: [-0.04, 0.34, 0.56],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.04, 0.16, 0.46],
                max: [0.36, 0.34, 0.56],
                base_rgb: accent,
            },
            // Folded runner blanket
            IsoBox {
                min: [-0.41, -0.38, 0.46],
                max: [0.41, -0.10, 0.51],
                base_rgb: accent,
            },
        ],
        // Left tile half of a 2-tile double bed (flush along x = +0.50 to meet right tile).
        FurnitureShape::DoubleBedLeft => vec![
            // Left outer posts
            IsoBox {
                min: [-0.46, -0.46, 0.0],
                max: [-0.36, -0.36, 0.48],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.46, 0.36, 0.0],
                max: [-0.36, 0.46, 0.84],
                base_rgb: trim,
            },
            // Left wooden base plinth & headboard half
            IsoBox {
                min: [-0.46, -0.46, 0.14],
                max: [0.48, 0.46, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.44, 0.38, 0.28],
                max: [0.48, 0.46, 0.78],
                base_rgb: trim,
            },
            // Left footboard half
            IsoBox {
                min: [-0.44, -0.46, 0.28],
                max: [0.48, -0.40, 0.42],
                base_rgb: trim,
            },
            // Left mattress half
            IsoBox {
                min: [-0.42, -0.40, 0.28],
                max: [0.48, 0.38, 0.46],
                base_rgb: primary,
            },
            // Single left pillow
            IsoBox {
                min: [-0.34, 0.16, 0.46],
                max: [0.34, 0.34, 0.56],
                base_rgb: accent,
            },
            // Folded runner blanket (left half)
            IsoBox {
                min: [-0.41, -0.38, 0.46],
                max: [0.48, -0.10, 0.51],
                base_rgb: accent,
            },
        ],
        // Right tile half of a 2-tile double bed (flush along x = -0.50 to meet left tile).
        FurnitureShape::DoubleBedRight => vec![
            // Right outer posts
            IsoBox {
                min: [0.36, -0.46, 0.0],
                max: [0.46, -0.36, 0.48],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, 0.36, 0.0],
                max: [0.46, 0.46, 0.84],
                base_rgb: trim,
            },
            // Right wooden base plinth & headboard half
            IsoBox {
                min: [-0.48, -0.46, 0.14],
                max: [0.46, 0.46, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.48, 0.38, 0.28],
                max: [0.44, 0.46, 0.78],
                base_rgb: trim,
            },
            // Right footboard half
            IsoBox {
                min: [-0.48, -0.46, 0.28],
                max: [0.44, -0.40, 0.42],
                base_rgb: trim,
            },
            // Right mattress half
            IsoBox {
                min: [-0.48, -0.40, 0.28],
                max: [0.42, 0.38, 0.46],
                base_rgb: primary,
            },
            // Single right pillow
            IsoBox {
                min: [-0.34, 0.16, 0.46],
                max: [0.34, 0.34, 0.56],
                base_rgb: accent,
            },
            // Folded runner blanket (right half)
            IsoBox {
                min: [-0.48, -0.38, 0.46],
                max: [0.41, -0.10, 0.51],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Fridge => vec![
            // Base toe kick
            IsoBox {
                min: [-0.36, -0.34, 0.0],
                max: [0.36, 0.34, 0.08],
                base_rgb: trim,
            },
            // Main lower refrigerator compartment
            IsoBox {
                min: [-0.38, -0.36, 0.08],
                max: [0.38, 0.36, 0.78],
                base_rgb: primary,
            },
            // Recessed door divider gasket
            IsoBox {
                min: [-0.36, -0.35, 0.78],
                max: [0.36, 0.35, 0.82],
                base_rgb: trim,
            },
            // Upper freezer compartment
            IsoBox {
                min: [-0.38, -0.36, 0.82],
                max: [0.38, 0.36, 1.16],
                base_rgb: primary,
            },
            // Top trim cap
            IsoBox {
                min: [-0.36, -0.34, 1.16],
                max: [0.36, 0.34, 1.20],
                base_rgb: accent,
            },
            // Vertical handles on front (-y) face
            IsoBox {
                min: [-0.30, -0.41, 0.34],
                max: [-0.24, -0.36, 0.72],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.30, -0.41, 0.88],
                max: [-0.24, -0.36, 1.08],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Counter => vec![
            // Recessed toe kick
            IsoBox {
                min: [-0.44, -0.38, 0.0],
                max: [0.44, 0.44, 0.08],
                base_rgb: trim,
            },
            // Cabinet carcass
            IsoBox {
                min: [-0.46, -0.42, 0.08],
                max: [0.46, 0.46, 0.56],
                base_rgb: primary,
            },
            // Front drawer handle bar
            IsoBox {
                min: [-0.18, -0.46, 0.44],
                max: [0.18, -0.42, 0.48],
                base_rgb: trim,
            },
            // Overhanging countertop slab
            IsoBox {
                min: [-0.48, -0.46, 0.56],
                max: [0.48, 0.48, 0.64],
                base_rgb: accent,
            },
            // Rear backsplash lip
            IsoBox {
                min: [-0.48, 0.40, 0.64],
                max: [0.48, 0.48, 0.74],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Stove => vec![
            // Oven body
            IsoBox {
                min: [-0.44, -0.42, 0.0],
                max: [0.44, 0.44, 0.58],
                base_rgb: primary,
            },
            // Oven door glass window
            IsoBox {
                min: [-0.28, -0.45, 0.16],
                max: [0.28, -0.42, 0.42],
                base_rgb: trim,
            },
            // Oven handle bar
            IsoBox {
                min: [-0.30, -0.47, 0.46],
                max: [0.30, -0.43, 0.50],
                base_rgb: accent,
            },
            // Cooktop deck
            IsoBox {
                min: [-0.46, -0.44, 0.58],
                max: [0.46, 0.46, 0.64],
                base_rgb: accent,
            },
            // Four burner grates
            IsoBox {
                min: [-0.34, -0.30, 0.64],
                max: [-0.10, -0.06, 0.67],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.10, -0.30, 0.64],
                max: [0.34, -0.06, 0.67],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.34, 0.06, 0.64],
                max: [-0.10, 0.30, 0.67],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.10, 0.06, 0.64],
                max: [0.34, 0.30, 0.67],
                base_rgb: trim,
            },
            // Rear control console riser
            IsoBox {
                min: [-0.44, 0.34, 0.64],
                max: [0.44, 0.46, 0.84],
                base_rgb: primary,
            },
        ],
        FurnitureShape::MealPlate => vec![
            // Foot ring
            IsoBox {
                min: [-0.18, -0.18, 0.0],
                max: [0.18, 0.18, 0.04],
                base_rgb: trim,
            },
            // Ceramic plate platter
            IsoBox {
                min: [-0.28, -0.28, 0.04],
                max: [0.28, 0.28, 0.09],
                base_rgb: primary,
            },
            // Plated entree mound
            IsoBox {
                min: [-0.16, -0.14, 0.09],
                max: [0.12, 0.14, 0.17],
                base_rgb: accent,
            },
            // Side garnish
            IsoBox {
                min: [0.06, -0.16, 0.09],
                max: [0.20, 0.02, 0.15],
                base_rgb: trim,
            },
        ],
        FurnitureShape::WallPhone => vec![
            // Wall-mounted backplate
            IsoBox {
                min: [-0.16, 0.28, 0.56],
                max: [0.16, 0.44, 0.94],
                base_rgb: primary,
            },
            // Keypad faceplate
            IsoBox {
                min: [-0.10, 0.24, 0.62],
                max: [0.10, 0.28, 0.82],
                base_rgb: accent,
            },
            // Handset body on left cradle
            IsoBox {
                min: [-0.24, 0.22, 0.60],
                max: [-0.14, 0.34, 0.96],
                base_rgb: trim,
            },
            // Handset ear/mouth caps
            IsoBox {
                min: [-0.26, 0.18, 0.86],
                max: [-0.14, 0.34, 0.98],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.26, 0.18, 0.58],
                max: [-0.14, 0.34, 0.68],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Mirror => vec![
            // Wooden back frame against the wall
            IsoBox {
                min: [-0.27, 0.40, 0.50],
                max: [0.27, 0.46, 1.22],
                base_rgb: trim,
            },
            // Carved crest along the top and a narrow ledge along the bottom
            IsoBox {
                min: [-0.31, 0.38, 1.20],
                max: [0.31, 0.46, 1.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.31, 0.36, 0.46],
                max: [0.31, 0.46, 0.52],
                base_rgb: trim,
            },
            // Bevel: the glass's ground edge, a shade darker than its face
            IsoBox {
                min: [-0.23, 0.37, 0.55],
                max: [0.23, 0.40, 1.18],
                base_rgb: shade(primary, 3, 4),
            },
            // Glass face
            IsoBox {
                min: [-0.20, 0.36, 0.58],
                max: [0.20, 0.37, 1.15],
                base_rgb: primary,
            },
            // Reflections: a long streak and a short one, stepped up the glass on a slant
            IsoBox {
                min: [-0.15, 0.355, 0.88],
                max: [-0.10, 0.36, 1.10],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.09, 0.355, 0.76],
                max: [-0.04, 0.36, 1.02],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.05, 0.355, 0.64],
                max: [0.08, 0.36, 0.80],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Window => vec![
            // Frame against the wall, the glass set into it
            IsoBox {
                min: [-0.38, 0.40, 0.46],
                max: [0.38, 0.46, 1.32],
                base_rgb: trim,
            },
            // Glass
            IsoBox {
                min: [-0.32, 0.37, 0.52],
                max: [0.32, 0.40, 1.26],
                base_rgb: primary,
            },
            // Muntins: one up the middle, one across, in front of the glass
            IsoBox {
                min: [-0.02, 0.355, 0.52],
                max: [0.02, 0.37, 1.26],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.32, 0.355, 0.87],
                max: [0.32, 0.37, 0.91],
                base_rgb: trim,
            },
            // Sill along the bottom, standing out into the room
            IsoBox {
                min: [-0.42, 0.30, 0.42],
                max: [0.42, 0.46, 0.48],
                base_rgb: trim,
            },
            // A glint of sky in the upper panes
            IsoBox {
                min: [-0.26, 0.365, 1.02],
                max: [-0.20, 0.37, 1.20],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.12, 0.365, 1.08],
                max: [0.16, 0.37, 1.20],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Houseplant => vec![
            // Pot, narrowing to its foot
            IsoBox {
                min: [-0.13, -0.13, 0.0],
                max: [0.13, 0.13, 0.10],
                base_rgb: shade(primary, 3, 4),
            },
            IsoBox {
                min: [-0.17, -0.17, 0.10],
                max: [0.17, 0.17, 0.32],
                base_rgb: primary,
            },
            // Rim
            IsoBox {
                min: [-0.20, -0.20, 0.32],
                max: [0.20, 0.20, 0.38],
                base_rgb: trim,
            },
            // The fern: a crown of fronds, spreading out over the rim, and a tuft above them
            IsoBox {
                min: [-0.18, -0.18, 0.38],
                max: [0.18, 0.18, 0.64],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.34, -0.08, 0.46],
                max: [-0.18, 0.08, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [0.18, -0.08, 0.46],
                max: [0.34, 0.08, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [-0.08, -0.34, 0.46],
                max: [0.08, -0.18, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [-0.08, 0.18, 0.46],
                max: [0.08, 0.34, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [-0.09, -0.09, 0.64],
                max: [0.09, 0.09, 0.80],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Shower => vec![
            // Porcelain shower base pan
            IsoBox {
                min: [-0.46, -0.46, 0.0],
                max: [0.46, 0.46, 0.10],
                base_rgb: primary,
            },
            // Rear tiled wall
            IsoBox {
                min: [-0.46, 0.38, 0.10],
                max: [0.46, 0.46, 1.18],
                base_rgb: primary,
            },
            // Right privacy side wall
            IsoBox {
                min: [0.38, -0.44, 0.10],
                max: [0.46, 0.46, 1.18],
                base_rgb: primary,
            },
            // Frosted glass left panel
            IsoBox {
                min: [-0.46, -0.44, 0.10],
                max: [-0.40, 0.40, 1.14],
                base_rgb: accent,
            },
            // Chrome mixing valve
            IsoBox {
                min: [-0.08, 0.32, 0.56],
                max: [0.08, 0.38, 0.68],
                base_rgb: trim,
            },
            // Overhead shower riser & head
            IsoBox {
                min: [-0.04, 0.22, 1.04],
                max: [0.04, 0.38, 1.10],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.10, 0.14, 0.98],
                max: [0.10, 0.26, 1.04],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Toilet => vec![
            // Porcelain pedestal base
            IsoBox {
                min: [-0.18, -0.24, 0.0],
                max: [0.18, 0.16, 0.26],
                base_rgb: primary,
            },
            // Bowl & seat rim
            IsoBox {
                min: [-0.24, -0.32, 0.26],
                max: [0.24, 0.18, 0.42],
                base_rgb: primary,
            },
            IsoBox {
                min: [-0.22, -0.30, 0.42],
                max: [0.22, 0.14, 0.46],
                base_rgb: accent,
            },
            // Rear cistern tank & lid
            IsoBox {
                min: [-0.24, 0.14, 0.42],
                max: [0.24, 0.34, 0.82],
                base_rgb: primary,
            },
            IsoBox {
                min: [-0.26, 0.12, 0.82],
                max: [0.26, 0.36, 0.86],
                base_rgb: accent,
            },
            // Chrome flush handle
            IsoBox {
                min: [-0.30, 0.18, 0.72],
                max: [-0.24, 0.24, 0.77],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Sofa => vec![
            // Timber plinth base
            IsoBox {
                min: [-0.46, -0.34, 0.0],
                max: [0.46, 0.34, 0.14],
                base_rgb: trim,
            },
            // Plush twin seat cushions
            IsoBox {
                min: [-0.40, -0.34, 0.14],
                max: [-0.01, 0.22, 0.36],
                base_rgb: primary,
            },
            IsoBox {
                min: [0.01, -0.34, 0.14],
                max: [0.40, 0.22, 0.36],
                base_rgb: primary,
            },
            // Left and right armrests
            IsoBox {
                min: [-0.46, -0.34, 0.14],
                max: [-0.36, 0.34, 0.50],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.36, -0.34, 0.14],
                max: [0.46, 0.34, 0.50],
                base_rgb: accent,
            },
            // High cushioned backrest
            IsoBox {
                min: [-0.42, 0.20, 0.36],
                max: [0.42, 0.36, 0.76],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Television => vec![
            // Media stand legs
            IsoBox {
                min: [-0.38, -0.26, 0.0],
                max: [-0.30, -0.18, 0.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.30, -0.26, 0.0],
                max: [0.38, -0.18, 0.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.38, 0.18, 0.0],
                max: [-0.30, 0.26, 0.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.30, 0.18, 0.0],
                max: [0.38, 0.26, 0.24],
                base_rgb: trim,
            },
            // CRT cabinet housing
            IsoBox {
                min: [-0.40, -0.28, 0.24],
                max: [0.40, 0.28, 0.80],
                base_rgb: primary,
            },
            // Recessed glass screen on front (-y) face
            IsoBox {
                min: [-0.32, -0.32, 0.34],
                max: [0.16, -0.27, 0.72],
                base_rgb: accent,
            },
            // Right-side speaker grille / dial column
            IsoBox {
                min: [0.20, -0.31, 0.36],
                max: [0.34, -0.27, 0.70],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Bookshelf => vec![
            // Main upright timber frame
            IsoBox {
                min: [-0.42, 0.04, 0.0],
                max: [0.42, 0.42, 1.18],
                base_rgb: primary,
            },
            // Lower, middle, and upper book rows
            IsoBox {
                min: [-0.36, -0.02, 0.16],
                max: [0.36, 0.10, 0.40],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.36, -0.02, 0.48],
                max: [0.36, 0.10, 0.72],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.36, -0.02, 0.80],
                max: [0.36, 0.10, 1.04],
                base_rgb: accent,
            },
            // Crown molding top cap
            IsoBox {
                min: [-0.45, 0.0, 1.14],
                max: [0.45, 0.44, 1.22],
                base_rgb: trim,
            },
        ],
        FurnitureShape::FloorLamp => vec![
            // Weighted plinth base
            IsoBox {
                min: [-0.20, -0.20, 0.0],
                max: [0.20, 0.20, 0.08],
                base_rgb: trim,
            },
            // Slender upright stem
            IsoBox {
                min: [-0.04, -0.04, 0.08],
                max: [0.04, 0.04, 0.90],
                base_rgb: trim,
            },
            // Lower lampshade tier
            IsoBox {
                min: [-0.24, -0.24, 0.86],
                max: [0.24, 0.24, 1.06],
                base_rgb: primary,
            },
            // Upper tapered lampshade cap
            IsoBox {
                min: [-0.16, -0.16, 1.06],
                max: [0.16, 0.16, 1.18],
                base_rgb: accent,
            },
        ],
        FurnitureShape::TrashCan => vec![
            // Base bin cylinder-box
            IsoBox {
                min: [-0.20, -0.20, 0.0],
                max: [0.20, 0.20, 0.48],
                base_rgb: primary,
            },
            // Foot pedal
            IsoBox {
                min: [-0.08, -0.26, 0.02],
                max: [0.08, -0.20, 0.08],
                base_rgb: trim,
            },
            // Rim collar & domed lid
            IsoBox {
                min: [-0.23, -0.23, 0.48],
                max: [0.23, 0.23, 0.56],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.18, -0.18, 0.56],
                max: [0.18, 0.18, 0.62],
                base_rgb: accent,
            },
        ],
        FurnitureShape::FrontDoor => vec![
            // Outer door jamb left & right
            IsoBox {
                min: [-0.46, -0.08, 0.0],
                max: [-0.36, 0.08, 1.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, -0.08, 0.0],
                max: [0.46, 0.08, 1.24],
                base_rgb: trim,
            },
            // Top lintel
            IsoBox {
                min: [-0.46, -0.08, 1.16],
                max: [0.46, 0.08, 1.26],
                base_rgb: trim,
            },
            // Solid door leaf
            IsoBox {
                min: [-0.36, -0.05, 0.0],
                max: [0.36, 0.05, 1.16],
                base_rgb: primary,
            },
            // Upper glass fanlight inset
            IsoBox {
                min: [-0.22, -0.07, 0.72],
                max: [0.22, 0.07, 1.04],
                base_rgb: accent,
            },
            // Brass doorknob
            IsoBox {
                min: [0.22, -0.10, 0.50],
                max: [0.30, 0.10, 0.58],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Mailbox => vec![
            // Wooden post
            IsoBox {
                min: [-0.07, -0.07, 0.0],
                max: [0.07, 0.07, 0.68],
                base_rgb: trim,
            },
            // Cross support bracket
            IsoBox {
                min: [-0.14, -0.18, 0.64],
                max: [0.14, 0.18, 0.70],
                base_rgb: trim,
            },
            // Horizontal mailbox body
            IsoBox {
                min: [-0.16, -0.28, 0.70],
                max: [0.16, 0.28, 0.96],
                base_rgb: primary,
            },
            // Curved/stepped roof crown
            IsoBox {
                min: [-0.13, -0.28, 0.96],
                max: [0.13, 0.28, 1.02],
                base_rgb: primary,
            },
            // Side mail flag arm
            IsoBox {
                min: [0.16, -0.16, 0.78],
                max: [0.22, -0.08, 1.04],
                base_rgb: accent,
            },
        ],
    }
}

/// Quantizes RGB to 5-6-5 color space and deduplicates entries in a 256-entry palette.
struct PaletteBuilder {
    colors: Vec<[u8; 3]>,
    index: BTreeMap<[u8; 3], u8>,
}

impl PaletteBuilder {
    fn new() -> Self {
        // Reserve index 0 as transparent key color.
        let mut index = BTreeMap::new();
        index.insert([0, 0, 0], 0);
        Self {
            colors: vec![[0, 0, 0]],
            index,
        }
    }

    fn quantize_565(rgb: [u8; 3]) -> [u8; 3] {
        let r = (rgb[0] & 0xF8) | (rgb[0] >> 5);
        let g = (rgb[1] & 0xFC) | (rgb[1] >> 6);
        let b = (rgb[2] & 0xF8) | (rgb[2] >> 5);
        [r, g, b]
    }

    fn intern(&mut self, rgb: [u8; 3]) -> u8 {
        let q = Self::quantize_565(rgb);
        if let Some(&idx) = self.index.get(&q) {
            return idx;
        }
        if self.colors.len() < 256 {
            let idx = self.colors.len() as u8;
            self.colors.push(q);
            self.index.insert(q, idx);
            return idx;
        }
        // Fallback: nearest existing palette entry (excluding transparent index 0).
        let mut best_idx = 1u8;
        let mut best_dist = i32::MAX;
        for (i, c) in self.colors.iter().enumerate().skip(1) {
            let dr = i32::from(c[0]) - i32::from(q[0]);
            let dg = i32::from(c[1]) - i32::from(q[1]);
            let db = i32::from(c[2]) - i32::from(q[2]);
            let dist = dr * dr + dg * dg + db * db;
            if dist < best_dist {
                best_dist = dist;
                best_idx = i as u8;
            }
        }
        best_idx
    }
}

fn shade(rgb: [u8; 3], factor_num: u16, factor_den: u16) -> [u8; 3] {
    let scale = |c: u8| ((u16::from(c) * factor_num / factor_den).min(255)) as u8;
    [scale(rgb[0]), scale(rgb[1]), scale(rgb[2])]
}

fn rotate_box(b: IsoBox, dir_idx: usize) -> IsoBox {
    let corners = [
        [b.min[0], b.min[1]],
        [b.max[0], b.min[1]],
        [b.min[0], b.max[1]],
        [b.max[0], b.max[1]],
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for [x, y] in corners {
        let (rx, ry) = match dir_idx & 3 {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        if rx < min_x {
            min_x = rx;
        }
        if rx > max_x {
            max_x = rx;
        }
        if ry < min_y {
            min_y = ry;
        }
        if ry > max_y {
            max_y = ry;
        }
    }
    IsoBox {
        min: [min_x, min_y, b.min[2]],
        max: [max_x, max_y, b.max[2]],
        base_rgb: b.base_rgb,
    }
}

fn rasterize_view(
    boxes: &[IsoBox],
    dir_idx: usize,
    zoom: u32,
    palt_id: u16,
    palette: &mut PaletteBuilder,
) -> (Spr2Frame, f32) {
    // Tile pixel scales matching Sims 1 zooms: far=32x16, mid=64x32, near=128x64.
    let (base_width, base_height, half_w, half_h, z_scale) = match zoom {
        1 => (32usize, 36usize, 16.0f32, 8.0f32, 24.0f32),
        2 => (64usize, 72usize, 32.0f32, 16.0f32, 48.0f32),
        _ => (128usize, 144usize, 64.0f32, 32.0f32, 96.0f32),
    };

    // Measure projected bounds across all 4 rotations so tall or wide shapes (Fridge,
    // Shower, etc.) never clip any pixel on any rotation or zoom level.
    let mut min_rel_x = f32::INFINITY;
    let mut max_rel_x = f32::NEG_INFINITY;
    let mut min_rel_y = f32::INFINITY;
    let mut max_rel_y = f32::NEG_INFINITY;
    for r in 0..4 {
        for &orig in boxes {
            let b = rotate_box(orig, r);
            for &x in &[b.min[0], b.max[0]] {
                for &y in &[b.min[1], b.max[1]] {
                    for &z in &[b.min[2], b.max[2]] {
                        let rx = (x - y) * half_w;
                        let ry = (x + y) * half_h - z * z_scale;
                        min_rel_x = min_rel_x.min(rx);
                        max_rel_x = max_rel_x.max(rx);
                        min_rel_y = min_rel_y.min(ry);
                        max_rel_y = max_rel_y.max(ry);
                    }
                }
            }
        }
    }
    let pad = (zoom as f32) * 2.0 + 2.0;
    let needed_half_w = libm::ceilf(min_rel_x.abs().max(max_rel_x.abs()) + pad) as usize;
    let width = base_width.max(needed_half_w * 2);
    let base_origin_y = (base_height as f32) * 0.78;
    let needed_above = libm::ceilf((-min_rel_y).max(0.0) + pad);
    let needed_below = libm::ceilf(max_rel_y.max(0.0) + pad);
    let origin_y = base_origin_y.max(needed_above);
    let height = base_height.max(libm::ceilf(origin_y + needed_below) as usize);
    let origin_x = (width as f32) * 0.5;

    let mut pixels = vec![
        Spr2Pixel {
            color: 0,
            depth: 255,
            alpha: 0,
        };
        width * height
    ];

    let project = |x: f32, y: f32, z: f32| -> (f32, f32, u8) {
        let sx = origin_x + (x - y) * half_w;
        let sy = origin_y + (x + y) * half_h - z * z_scale;
        // Smaller depth = closer to camera (larger x + y + z*0.5 is closer).
        let raw_depth = 160.0 - ((x + y) * 48.0 + z * 28.0);
        let depth = raw_depth.clamp(8.0, 250.0) as u8;
        (sx, sy, depth)
    };

    for &orig in boxes {
        let b = rotate_box(orig, dir_idx);
        let top_col = palette.intern(shade(b.base_rgb, 112, 100));
        let left_col = palette.intern(shade(b.base_rgb, 86, 100));
        let right_col = palette.intern(shade(b.base_rgb, 68, 100));

        // Top face: z = max[2]
        let p_t0 = project(b.min[0], b.min[1], b.max[2]);
        let p_t1 = project(b.max[0], b.min[1], b.max[2]);
        let p_t2 = project(b.max[0], b.max[1], b.max[2]);
        let p_t3 = project(b.min[0], b.max[1], b.max[2]);
        fill_quad(
            &mut pixels,
            width,
            height,
            [p_t0, p_t1, p_t2, p_t3],
            top_col,
        );

        // Front-left face: y = max[1] (faces +y -> screen bottom-left)
        let p_l0 = project(b.min[0], b.max[1], b.max[2]);
        let p_l1 = project(b.max[0], b.max[1], b.max[2]);
        let p_l2 = project(b.max[0], b.max[1], b.min[2]);
        let p_l3 = project(b.min[0], b.max[1], b.min[2]);
        fill_quad(
            &mut pixels,
            width,
            height,
            [p_l0, p_l1, p_l2, p_l3],
            left_col,
        );

        // Front-right face: x = max[0] (faces +x -> screen bottom-right)
        let p_r0 = project(b.max[0], b.min[1], b.max[2]);
        let p_r1 = project(b.max[0], b.max[1], b.max[2]);
        let p_r2 = project(b.max[0], b.max[1], b.min[2]);
        let p_r3 = project(b.max[0], b.min[1], b.min[2]);
        fill_quad(
            &mut pixels,
            width,
            height,
            [p_r0, p_r1, p_r2, p_r3],
            right_col,
        );
    }

    // Soften silhouette perimeter pixels to 5-bit alpha 24 for clean alpha channel coverage.
    let snapshot = pixels.clone();
    for y in 1..height.saturating_sub(1) {
        for x in 1..width.saturating_sub(1) {
            let idx = y * width + x;
            if snapshot[idx].alpha == 31 {
                let neighbors_empty = snapshot[idx - 1].alpha == 0
                    || snapshot[idx + 1].alpha == 0
                    || snapshot[idx - width].alpha == 0
                    || snapshot[idx + width].alpha == 0;
                if neighbors_empty {
                    pixels[idx].alpha = 26;
                }
            }
        }
    }

    (
        Spr2Frame {
            width: width as u16,
            height: height as u16,
            flags: 0x07, // color + z-buffer + alpha
            palette_id: palt_id,
            transparent_index: 0,
            x: 0,
            y: 0,
            pixels,
        },
        origin_y,
    )
}

fn fill_quad(
    pixels: &mut [Spr2Pixel],
    width: usize,
    height: usize,
    quad: [(f32, f32, u8); 4],
    color: u8,
) {
    fill_triangle(pixels, width, height, quad[0], quad[1], quad[2], color);
    fill_triangle(pixels, width, height, quad[0], quad[2], quad[3], color);
}

fn fill_triangle(
    pixels: &mut [Spr2Pixel],
    width: usize,
    height: usize,
    v0: (f32, f32, u8),
    v1: (f32, f32, u8),
    v2: (f32, f32, u8),
    color: u8,
) {
    let min_x = libm::floorf(v0.0.min(v1.0).min(v2.0)).max(0.0) as usize;
    let max_x = (libm::ceilf(v0.0.max(v1.0).max(v2.0)) as usize).min(width.saturating_sub(1));
    let min_y = libm::floorf(v0.1.min(v1.1).min(v2.1)).max(0.0) as usize;
    let max_y = (libm::ceilf(v0.1.max(v1.1).max(v2.1)) as usize).min(height.saturating_sub(1));

    let edge = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| -> f32 {
        (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
    };
    let area = edge((v0.0, v0.1), (v1.0, v1.1), (v2.0, v2.1));
    if libm::fabsf(area) < 1e-4 {
        return;
    }
    let inv_area = 1.0 / area;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge((v1.0, v1.1), (v2.0, v2.1), p) * inv_area;
            let w1 = edge((v2.0, v2.1), (v0.0, v0.1), p) * inv_area;
            let w2 = edge((v0.0, v0.1), (v1.0, v1.1), p) * inv_area;
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                let z = (w0 * f32::from(v0.2) + w1 * f32::from(v1.2) + w2 * f32::from(v2.2))
                    .clamp(0.0, 254.0) as u8;
                let idx = y * width + x;
                if pixels[idx].alpha == 0 || z <= pixels[idx].depth {
                    pixels[idx] = Spr2Pixel {
                        color,
                        depth: z,
                        alpha: 31,
                    };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shape, in declaration order.
    const ALL_SHAPES: [FurnitureShape; 26] = [
        FurnitureShape::Bench,
        FurnitureShape::Cot,
        FurnitureShape::Basin,
        FurnitureShape::Toilet,
        FurnitureShape::Sofa,
        FurnitureShape::Television,
        FurnitureShape::Bookshelf,
        FurnitureShape::Table,
        FurnitureShape::Chair,
        FurnitureShape::FloorLamp,
        FurnitureShape::TrashCan,
        FurnitureShape::FrontDoor,
        FurnitureShape::Mailbox,
        FurnitureShape::Box,
        FurnitureShape::DoubleBed,
        FurnitureShape::DoubleBedLeft,
        FurnitureShape::DoubleBedRight,
        FurnitureShape::Fridge,
        FurnitureShape::Counter,
        FurnitureShape::Stove,
        FurnitureShape::MealPlate,
        FurnitureShape::WallPhone,
        FurnitureShape::Shower,
        FurnitureShape::Mirror,
        FurnitureShape::Window,
        FurnitureShape::Houseplant,
    ];

    /// A shape's place in [`ALL_SHAPES`]: a new shape fails to compile here until it is listed.
    fn shape_index(shape: FurnitureShape) -> usize {
        match shape {
            FurnitureShape::Bench => 0,
            FurnitureShape::Cot => 1,
            FurnitureShape::Basin => 2,
            FurnitureShape::Toilet => 3,
            FurnitureShape::Sofa => 4,
            FurnitureShape::Television => 5,
            FurnitureShape::Bookshelf => 6,
            FurnitureShape::Table => 7,
            FurnitureShape::Chair => 8,
            FurnitureShape::FloorLamp => 9,
            FurnitureShape::TrashCan => 10,
            FurnitureShape::FrontDoor => 11,
            FurnitureShape::Mailbox => 12,
            FurnitureShape::Box => 13,
            FurnitureShape::DoubleBed => 14,
            FurnitureShape::DoubleBedLeft => 15,
            FurnitureShape::DoubleBedRight => 16,
            FurnitureShape::Fridge => 17,
            FurnitureShape::Counter => 18,
            FurnitureShape::Stove => 19,
            FurnitureShape::MealPlate => 20,
            FurnitureShape::WallPhone => 21,
            FurnitureShape::Shower => 22,
            FurnitureShape::Mirror => 23,
            FurnitureShape::Window => 24,
            FurnitureShape::Houseplant => 25,
        }
    }

    #[test]
    fn every_shape_has_a_name_that_names_it() {
        for (i, &shape) in ALL_SHAPES.iter().enumerate() {
            assert_eq!(shape_index(shape), i, "{shape:?}");
            let name = shape.name();
            assert!(!name.is_empty(), "{shape:?} has a name");
            assert_eq!(FurnitureShape::from_name(name), Some(shape), "{name}");
        }
        // Every listed name names one shape, once.
        for (i, &(name, shape)) in FurnitureShape::NAMES.iter().enumerate() {
            assert_eq!(FurnitureShape::from_name(name), Some(shape), "{name}");
            assert!(
                FurnitureShape::NAMES[..i].iter().all(|&(n, _)| n != name),
                "{name} is listed once"
            );
        }
        assert_eq!(FurnitureShape::from_name("wardrobe"), None);
        assert_eq!(
            FurnitureShape::from_name("Mirror"),
            None,
            "names are lower case"
        );
        assert_eq!(FurnitureShape::Mirror.name(), "mirror");
        assert_eq!(FurnitureShape::Window.name(), "window");
        assert_eq!(FurnitureShape::Houseplant.name(), "houseplant");
    }

    #[test]
    fn the_mirror_hangs_on_the_wall_framed_around_beveled_glass() {
        let (glass, light, wood) = ([200, 216, 228], [238, 244, 248], [138, 110, 74]);
        let boxes = shape_geometry(FurnitureShape::Mirror, glass, light, wood);
        // Wall-hung: nothing reaches the floor or the front of the tile, everything is against
        // the wall behind it (+y), like the wall phone.
        for b in &boxes {
            assert!(b.min[2] >= 0.4, "off the floor: {b:?}");
            assert!(b.min[1] >= 0.35 && b.max[1] <= 0.46, "on the wall: {b:?}");
        }
        let with = |rgb: [u8; 3]| boxes.iter().filter(move |b| b.base_rgb == rgb);
        // The glass face sits inside its bevel, which sits inside the frame.
        let face = with(glass).next().expect("a glass face");
        let bevel = with(shade(glass, 3, 4)).next().expect("a bevel");
        let frame = with(wood).next().expect("a frame");
        let inside = |a: &IsoBox, b: &IsoBox| {
            (0..3)
                .step_by(2)
                .all(|i| a.min[i] > b.min[i] && a.max[i] < b.max[i])
        };
        assert!(inside(face, bevel) && inside(bevel, frame));
        // In front of the wall: the glass nearer the room than its bevel, the bevel than the
        // frame, and the reflections on the glass.
        assert!(face.min[1] < bevel.min[1] && bevel.min[1] < frame.min[1]);
        let streaks: Vec<_> = with(light).collect();
        assert!(streaks.len() >= 2, "streaks of reflected light");
        for streak in streaks {
            assert!(streak.max[1] <= face.min[1], "on the glass: {streak:?}");
            assert!(inside(streak, face), "within it: {streak:?}");
        }
    }

    #[test]
    fn the_mirror_renders_in_every_view() {
        let spec = SpriteSpec {
            shape: FurnitureShape::Mirror,
            primary_rgb: [200, 216, 228],
            accent_rgb: [238, 244, 248],
            trim_rgb: [138, 110, 74],
        };
        let sprites = generate_furniture_sprites(&spec, 100, 100, 100, "Mirror");
        assert_eq!(
            sprites.spr2.frames.len(),
            12,
            "four rotations at three zooms"
        );
        for (i, frame) in sprites.spr2.frames.iter().enumerate() {
            let opaque = frame.pixels.iter().filter(|p| p.alpha > 0).count();
            assert!(opaque > 20, "view {i} draws the mirror ({opaque} pixels)");
        }
    }

    /// Every view of `shape` draws it, in four rotations at three zooms.
    fn renders_in_every_view(shape: FurnitureShape, label: &str) {
        let spec = SpriteSpec {
            shape,
            primary_rgb: [168, 204, 228],
            accent_rgb: [78, 154, 72],
            trim_rgb: [240, 238, 232],
        };
        let sprites = generate_furniture_sprites(&spec, 100, 100, 100, label);
        assert_eq!(
            sprites.spr2.frames.len(),
            12,
            "four rotations at three zooms"
        );
        for (i, frame) in sprites.spr2.frames.iter().enumerate() {
            let opaque = frame.pixels.iter().filter(|p| p.alpha > 0).count();
            assert!(opaque > 20, "view {i} draws the {label} ({opaque} pixels)");
        }
    }

    #[test]
    fn the_window_hangs_on_the_wall_its_glass_framed_and_split_into_panes() {
        let (glass, sky, frame_rgb) = ([168, 204, 228], [244, 248, 250], [240, 238, 232]);
        let boxes = shape_geometry(FurnitureShape::Window, glass, sky, frame_rgb);
        // Wall-hung: nothing reaches the floor, everything is against the wall behind it (+y).
        for b in &boxes {
            assert!(b.min[2] >= 0.4, "off the floor: {b:?}");
            assert!(b.min[1] >= 0.30 && b.max[1] <= 0.46, "on the wall: {b:?}");
        }
        let with = |rgb: [u8; 3]| boxes.iter().filter(move |b| b.base_rgb == rgb);
        let pane = with(glass).next().expect("the glass");
        let trim: Vec<_> = with(frame_rgb).collect();
        let frame = trim
            .iter()
            .find(|b| b.max[1] == 0.46 && b.min[1] == 0.40)
            .expect("a frame");
        // The glass sits inside the frame, in front of it.
        assert!(pane.min[0] > frame.min[0] && pane.max[0] < frame.max[0]);
        assert!(pane.min[2] > frame.min[2] && pane.max[2] < frame.max[2]);
        assert!(pane.max[1] <= frame.min[1]);
        // Two muntins cross the glass in front of it: one up it, one across it.
        let muntins: Vec<_> = trim.iter().filter(|b| b.max[1] <= pane.min[1]).collect();
        assert_eq!(muntins.len(), 2, "{muntins:?}");
        assert!(
            muntins
                .iter()
                .any(|m| m.min[2] == pane.min[2] && m.max[2] == pane.max[2])
        );
        assert!(
            muntins
                .iter()
                .any(|m| m.min[0] == pane.min[0] && m.max[0] == pane.max[0])
        );
        // A sill under the frame, out into the room further than the frame.
        let sill = trim
            .iter()
            .find(|b| b.min[2] < frame.min[2])
            .expect("a sill");
        assert!(sill.min[1] < pane.min[1] && sill.max[2] > frame.min[2]);
        // A glint of sky on the glass.
        for glint in with(sky) {
            assert!(glint.max[1] <= pane.min[1], "on the glass: {glint:?}");
            assert!(glint.min[2] > pane.min[2] && glint.max[2] < pane.max[2]);
        }
    }

    #[test]
    fn the_houseplant_stands_in_its_pot_its_fronds_spreading_above_it() {
        let (clay, leaf, rim) = ([184, 100, 62], [78, 154, 72], [140, 74, 44]);
        let boxes = shape_geometry(FurnitureShape::Houseplant, clay, leaf, rim);
        // On the floor, within its tile.
        assert!(boxes.iter().any(|b| b.min[2] == 0.0), "on the floor");
        for b in &boxes {
            assert!(b.min[0] >= -0.5 && b.max[0] <= 0.5 && b.min[1] >= -0.5 && b.max[1] <= 0.5);
        }
        let pot = boxes.iter().find(|b| b.base_rgb == clay).expect("a pot");
        let rim = boxes.iter().find(|b| b.base_rgb == rim).expect("a rim");
        assert!(rim.min[2] >= pot.max[2] && rim.min[0] < pot.min[0]);
        // The leaves grow above the rim and spread wider than it.
        let leaves: Vec<_> = boxes
            .iter()
            .filter(|b| b.base_rgb == leaf || b.base_rgb == shade(leaf, 4, 5))
            .collect();
        assert!(leaves.len() >= 5, "a crown of fronds");
        for l in &leaves {
            assert!(l.min[2] >= rim.max[2], "above the rim: {l:?}");
        }
        let spread = leaves.iter().map(|l| l.max[0]).fold(f32::MIN, f32::max);
        assert!(spread > rim.max[0], "wider than the pot");
    }

    #[test]
    fn the_window_and_the_houseplant_render_in_every_view() {
        renders_in_every_view(FurnitureShape::Window, "Window");
        renders_in_every_view(FurnitureShape::Houseplant, "Houseplant");
    }
}
