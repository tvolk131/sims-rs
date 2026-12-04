//! Build Mode catalog indexing, layout, drawing, and hit-testing
//! (`cWinArch` at `0x5004f5`..`0x501a69`, `cArchCatalog` at `0x4cd149`..
//! `0x4cd9a5`, and `GameData/Build.iff` `STR# 129/130/131/134/135`).

use crate::art::Art;
use crate::command::{BuildItemId, BuildTool, Command};
use crate::frame::{Frame, Rect};
use crate::hud::STRIP;
use crate::thumbnail::{SIZE as CELL, TEMPLATE, Thumbnails};
use sims_content::ui_graphics::US_ENGLISH;
use sims_content::{Catalog, Index, Install, SurfacePlugin, atoi};
use sims_formats::bitmap::{self, Image};
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use std::collections::BTreeMap;
use std::path::PathBuf;

mod catalog;
mod drawing;
mod panel_layout;
mod state;

pub use catalog::{
    BuildCatalog, BuildCatalogItem, BuildSwatches, load_roof_patterns, tool_for_build_mode_type,
};
pub use drawing::{draw, draw_with_catalog};
pub use panel_layout::{
    BuildLayout, BuildPopup, BuildSubtoolPopup, BuildSubtoolWidget, BuildWidget, BuildWidgetKind,
    layout,
};

/// UIGraphics resource IDs for the Build Mode panel (`Res_CPanel.h`,
/// `0x5004f5`..`0x500720`).
pub mod id {
    pub const UNDO: i32 = 64;
    pub const REDO: i32 = 65;
    pub const TOOL_TERRAIN: i32 = 66;
    pub const TOOL_TREE: i32 = 67;
    pub const TOOL_WATER: i32 = 68;
    pub const TOOL_FLOOR: i32 = 69;
    pub const TOOL_WALL: i32 = 70;
    pub const TOOL_DOOR: i32 = 71;
    pub const TOOL_WINDOW: i32 = 72;
    pub const TOOL_WALLPAPER: i32 = 73;
    pub const TOOL_STAIRS: i32 = 74;
    pub const TOOL_FIREPLACE: i32 = 75;
    pub const TOOL_ROOF: i32 = 76;
    pub const TOOL_HAND: i32 = 77;
    pub const PREV_ARROW: i32 = 100;
    pub const NEXT_ARROW: i32 = 101;
    pub const SUBTOOL_TERRAIN_DOWN: i32 = 3516;
    pub const SUBTOOL_TERRAIN_LEVEL: i32 = 3517;
    pub const SUBTOOL_TERRAIN_UP: i32 = 3518;
    pub const SUBTOOL_GRASS: i32 = 3519;
    pub const SUBTOOL_WATER: i32 = 3520;
    pub const SUBTOOL_POOL: i32 = 3800;
    pub const SUBTOOL_ROOF_SHALLOW: i32 = 3900;
    pub const SUBTOOL_ROOF_MEDIUM: i32 = 3901;
    pub const SUBTOOL_ROOF_STEEP: i32 = 3902;
    pub const ROOF_PATTERN_TEMPLATE: i32 = 3903;
    pub const SUBTOOL_ROOF_FLAT: i32 = 3904;
    pub const BUILD_PATCH: i32 = 4805;
    pub const TOOTHPICK_LEFT: i32 = 4912;
    pub const TOOTHPICK_RIGHT: i32 = 4913;
}

/// Returns every UIGraphics resource ID drawn by the Build Mode panel, for
/// optional loading in `Hud::open`.
pub fn resource_ids() -> Vec<i32> {
    vec![
        id::UNDO,
        id::REDO,
        id::TOOL_TERRAIN,
        id::TOOL_TREE,
        id::TOOL_WATER,
        id::TOOL_FLOOR,
        id::TOOL_WALL,
        id::TOOL_DOOR,
        id::TOOL_WINDOW,
        id::TOOL_WALLPAPER,
        id::TOOL_STAIRS,
        id::TOOL_FIREPLACE,
        id::TOOL_ROOF,
        id::TOOL_HAND,
        id::PREV_ARROW,
        id::NEXT_ARROW,
        id::SUBTOOL_TERRAIN_DOWN,
        id::SUBTOOL_TERRAIN_LEVEL,
        id::SUBTOOL_TERRAIN_UP,
        id::SUBTOOL_GRASS,
        id::SUBTOOL_WATER,
        id::SUBTOOL_POOL,
        id::SUBTOOL_ROOF_SHALLOW,
        id::SUBTOOL_ROOF_MEDIUM,
        id::SUBTOOL_ROOF_STEEP,
        id::ROOF_PATTERN_TEMPLATE,
        id::SUBTOOL_ROOF_FLAT,
        id::BUILD_PATCH,
        id::TOOTHPICK_LEFT,
        id::TOOTHPICK_RIGHT,
        TEMPLATE,
    ]
}

/// Native `cWinArch` tool button table (`0x6f2bf0`..`0x6f2c58` and
/// `0x6cc28c`..`0x6cc2bc`): `(tool, resource_id, [x, y_offset_from_strip_top], fallback_tip)`.
pub(crate) const TOOL_BUTTONS: [(BuildTool, i32, [i32; 2], &str); 12] = [
    (
        BuildTool::Terrain,
        id::TOOL_TERRAIN,
        [278, 4],
        "Terrain Tools",
    ),
    (BuildTool::Water, id::TOOL_WATER, [325, 6], "Water Tools"),
    (
        BuildTool::Wall,
        id::TOOL_WALL,
        [364, 4],
        "Wall & Fence Tool",
    ),
    (
        BuildTool::Wallpaper,
        id::TOOL_WALLPAPER,
        [408, 3],
        "Wallpaper Tool",
    ),
    (BuildTool::Stairs, id::TOOL_STAIRS, [450, 4], "Stair Tool"),
    (
        BuildTool::Fireplace,
        id::TOOL_FIREPLACE,
        [502, 8],
        "Fireplace Tool",
    ),
    (BuildTool::Plants, id::TOOL_TREE, [279, 57], "Plant Tool"),
    (BuildTool::Floor, id::TOOL_FLOOR, [317, 64], "Floor Tool"),
    (BuildTool::Doors, id::TOOL_DOOR, [367, 55], "Door Tool"),
    (
        BuildTool::Windows,
        id::TOOL_WINDOW,
        [409, 55],
        "Window Tool",
    ),
    (BuildTool::Roof, id::TOOL_ROOF, [449, 55], "Roof Tool"),
    (BuildTool::Hand, id::TOOL_HAND, [502, 55], "Hand Tool"),
];

pub(crate) const UNDO_POS: [i32; 2] = [231, 21];
pub(crate) const REDO_POS: [i32; 2] = [231, 53];
/// Page arrows: the previous arrow at `(0x222, 0x1a)` less the parent's x
/// offset (the same screen convention as [`UNDO_POS`] at `0x6f2c58`), the next
/// arrow at `(width - 0xe, 0x1a)`: `0x500e21..0x500e4e`.
const PREV_ARROW_X: i32 = 546;
const ARROW_Y: i32 = 26;
/// Catalog grid left edge. The 1.91 oracle (`build-windows.png`) matches our
/// 45 px cells pixel-for-pixel only with the grid at `558`.
const GRID_LEFT: i32 = 558;
const GRID_TOP: i32 = 5;
const GRID_ROWS: usize = 2;
/// The catalog grid may run up to the next-page arrow: the 1.91 oracle
/// (`build-windows.png`, `1024×768`) fits ten 45 px columns from `558` to
/// `1008`, with the arrow at `1010` (five columns at `800×600`).
const GRID_RIGHT_MARGIN: i32 = 14;
const NEXT_ARROW_MARGIN: i32 = 14;
const FALLBACK_BTN: [i32; 2] = [36, 36];

/// `Build.iff` `STR#` chunk IDs (`0x4cd453`, `0x4cd696`, `0x4cd71b`).
const STR_TERRAIN: u16 = 128;
const STR_WALLS: u16 = 129;
const STR_FLOORS: u16 = 130;
const STR_WALLPAPERS: u16 = 131;
const STR_POOL: u16 = 133;
const STR_PLUGIN_FLOOR: u16 = 134;
const STR_PLUGIN_WALL: u16 = 135;

/// Narrow-viewport threshold below which Build Mode compacts the tool strip so
/// catalog slots never overlap tool buttons (`Roof` switches below 652 px when
/// its pitch column needs extra width).
const NARROW_WIDTH: i32 = 620;
const TOOL_STRIP_LEFT: i32 = 262;
const TOOL_COL_GAP: i32 = 2;
/// Minimum horizontal room required to render all 12 Build tools in a compact
/// 4×3 grid directly clickable through `BuildLayout::press` (`4 * 10 + 3 * 1 = 43 px`).
const COMPACT_TOOL_COLS: i32 = 4;
const COMPACT_TOOL_ROWS: i32 = 3;
const COMPACT_TOOL_MIN_W: i32 = 10;
const COMPACT_PITCH_MIN_W: i32 = 19;
/// Wide Roof tool geometry from the 1.91 oracle (`build-roof.png`,
/// `1024×768`), matched pixel-for-pixel: the pitch column sits 14 px left
/// of [`GRID_LEFT`] (Steep at the top, Flat at the bottom), and the pattern
/// grid starts 50 px right of it, one pixel lower than the object grid.
const ROOF_PITCH_DX: i32 = -14;
const ROOF_PATTERN_DX: i32 = 50;
const ROOF_PATTERN_DY: i32 = 1;
/// `cWinRoofPanel` (`0x52911a`) places its page arrows from `UIText.iff`
/// `STR# 147` `roofpanelstrs`, relative to the panel at
/// `(GRID_LEFT - 20, strip_y + 5)` (its pitch column is at `(10 - 4, ·)`,
/// its pattern grid at `(74 - 4, 3 - 2)`): Previous Page at `(62 - 4, 20)`;
/// Next Page at `(256 - 3, 20)` with 8 patterns a page on an 800-wide
/// screen, otherwise at `(460 - 27, 20)` with 16. The oracle's Next Page
/// sits at `(971, 693)` on 1024×768, as this gives.
const ROOF_PANEL_DX: i32 = -20;
const ROOF_PANEL_DY: i32 = 5;
const ROOF_ARROW_DY: i32 = 20;
const ROOF_PREV_DX: i32 = 62 - 4;
/// `(Next Page x, pattern columns)`: the 16-pattern layout, then the
/// 800-wide 8-pattern one.
const ROOF_PAGES: [(i32, usize); 2] = [(460 - 27, 8), (256 - 3, 4)];
/// Pitch button tops in the wide layout, top to bottom: `STR# 147`'s
/// `(10;1)`, `(10;30)`, `(10;50)`, `(10;71)` read through `0x5001cc` at
/// `0x529192..0x5291cd` and placed at `0x529360`, plus [`ROOF_PANEL_DY`].
const ROOF_PITCH_Y: [i32; 4] = [
    1 + ROOF_PANEL_DY,
    30 + ROOF_PANEL_DY,
    50 + ROOF_PANEL_DY,
    71 + ROOF_PANEL_DY,
];
/// Pitch buttons top to bottom (oracle `build-roof.png`).
const ROOF_PITCH_ORDER: [RoofPitchPreset; 4] = [
    RoofPitchPreset::Steep,
    RoofPitchPreset::Medium,
    RoofPitchPreset::Shallow,
    RoofPitchPreset::Flat,
];

/// Native 6-column × 2-row pairing of [`TOOL_BUTTONS`] indices (top, bottom)
/// used when paginating tool buttons on sub-620 px narrow viewports.
const TOOL_COLUMNS: [(usize, usize); 6] = [(0, 6), (1, 7), (2, 8), (3, 9), (4, 10), (5, 11)];

/// OBJD byte offsets shared with `buy.rs` (`0x4cd149`, `0x457a36`).
const OBJD_GRAPHICS: usize = 0x08;
const OBJD_TTAB: usize = 0x0e;
const OBJD_TYPE: usize = 0x12;
const OBJD_MASTER: usize = 0x14;
const OBJD_SUB_INDEX: usize = 0x16;
const OBJD_DISABLED: usize = 0x20;
const OBJD_PRICE: usize = 0x24;
const OBJD_CTSS: usize = 0x52;
const OBJD_BUILD_TYPE: usize = 0x8a;
const PERSON_TYPE: i16 = 2;

/// Native wall/fence catalog entries in `cWinArch` order (`0x4cd464`..
/// `0x4cd608`, `0x501c80`): `(style_id, str_entry_1based, default_pattern, default_price, fallback_name)`.
const BUILTIN_WALL_STYLES: [(u16, usize, u16, i32, &str); 5] = [
    (1, 1, 0, 70, "Wall Tool"),
    (2, 2, 0xf8, 10, "White Picket Fence"),
    (12, 4, 0xf9, 35, "Privacy Fence"),
    (13, 3, 0xfa, 45, "Wrought Iron Balustrade"),
    (14, 5, 0xfb, 45, "Monticello Balustrade"),
];

/// Terrain subtool selection (`BuildTool::Terrain`, `GameData/Build.iff STR# 128`).
///
/// The 1.91 oracle (`build-terrain`) shows the subtools left to right as
/// Grass, Level, Lower, Raise (the reverse of `STR# 128`), bare icons with
/// no catalog cell behind them, and Grass selected on a fresh Build Mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TerrainSubtool {
    Raise,
    Lower,
    Level,
    #[default]
    Grass,
}

impl TerrainSubtool {
    /// Display order, left to right.
    pub const ALL: [Self; 4] = [Self::Grass, Self::Level, Self::Lower, Self::Raise];

    pub const fn resource_id(self) -> i32 {
        match self {
            Self::Raise => id::SUBTOOL_TERRAIN_UP,
            Self::Lower => id::SUBTOOL_TERRAIN_DOWN,
            Self::Level => id::SUBTOOL_TERRAIN_LEVEL,
            Self::Grass => id::SUBTOOL_GRASS,
        }
    }

    const fn str_entry(self) -> usize {
        match self {
            Self::Raise => 1,
            Self::Lower => 2,
            Self::Level => 3,
            Self::Grass => 4,
        }
    }

    pub const fn fallback_name(self) -> &'static str {
        match self {
            Self::Raise => "Raise Terrain",
            Self::Lower => "Lower Terrain",
            Self::Level => "Level Terrain",
            Self::Grass => "Grass",
        }
    }
}

/// Water/Pool subtool selection (`BuildTool::Water`, `GameData/Build.iff STR# 133`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WaterSubtool {
    #[default]
    Pool,
    Water,
}

impl WaterSubtool {
    pub const ALL: [Self; 2] = [Self::Pool, Self::Water];

    pub const fn resource_id(self) -> i32 {
        match self {
            Self::Pool => id::SUBTOOL_POOL,
            Self::Water => id::SUBTOOL_WATER,
        }
    }

    const fn str_entry(self) -> usize {
        match self {
            Self::Pool => 1,
            Self::Water => 2,
        }
    }

    pub const fn fallback_price(self) -> i32 {
        match self {
            Self::Pool => 75,
            Self::Water => 15,
        }
    }

    pub const fn fallback_name(self) -> &'static str {
        match self {
            Self::Pool => "Pool Tool",
            Self::Water => "Water Tool",
        }
    }
}

/// Complete Collection 1.91 roof pitch preset (`Res_CPanel.h` `3900..=3904`,
/// `HOUS 0` float pitches `0.0`, `0.4`, `0.6`, `1.0`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoofPitchPreset {
    Flat,
    Shallow,
    #[default]
    Medium,
    Steep,
}

impl RoofPitchPreset {
    pub const ALL: [Self; 4] = [Self::Flat, Self::Shallow, Self::Medium, Self::Steep];

    pub const fn resource_id(self) -> i32 {
        match self {
            Self::Flat => id::SUBTOOL_ROOF_FLAT,
            Self::Shallow => id::SUBTOOL_ROOF_SHALLOW,
            Self::Medium => id::SUBTOOL_ROOF_MEDIUM,
            Self::Steep => id::SUBTOOL_ROOF_STEEP,
        }
    }

    pub const fn pitch_f32(self) -> f32 {
        match self {
            Self::Flat => 0.0,
            Self::Shallow => 0.4,
            Self::Medium => 0.6,
            Self::Steep => 1.0,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Flat => "Flat Roof",
            Self::Shallow => "Shallow Roof Pitch",
            Self::Medium => "Medium Roof Pitch",
            Self::Steep => "Steep Roof Pitch",
        }
    }
}

/// One Terrain subtool catalog entry loaded from `GameData/Build.iff STR# 128`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainSubtoolEntry {
    pub subtool: TerrainSubtool,
    pub resource_id: i32,
    pub price: i32,
    pub name: String,
    pub description: String,
}

/// One Water/Pool subtool catalog entry loaded from `GameData/Build.iff STR# 133`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaterSubtoolEntry {
    pub subtool: WaterSubtool,
    pub resource_id: i32,
    pub price: i32,
    pub name: String,
    pub description: String,
}

/// One enumerated roof pattern from `GameData/Roofs/*.bmp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoofPatternEntry {
    /// Zero-based index inside [`BuildCatalog::roof_patterns`].
    pub index: usize,
    /// Texture stem without `.bmp` extension (e.g. `"r1_"`, `"MMSuburban1Roof"`).
    pub stem: String,
    /// Human-readable display label.
    pub name: String,
    /// Source `.bmp` path inside the install's `GameData/Roofs/`.
    pub path: PathBuf,
    /// Decoded 32×32 swatch image, if readable.
    pub swatch: Option<Image>,
}

/// Click action produced by Build Mode Part 2 subtool/roof controls and
/// narrow-viewport tool-strip pagination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuildSubtoolAction {
    Terrain(TerrainSubtool),
    Water(WaterSubtool),
    RoofPitch(RoofPitchPreset),
    RoofPattern(usize),
    ToolPage(i32),
}

/// Interactive state of the Build Mode panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildState {
    /// Active Build Mode tool button, or `None` right after entering Build Mode.
    pub tool: Option<BuildTool>,
    /// Zero-based page index in the right-hand catalog strip.
    pub page: usize,
    /// Currently selected item within the active tool's catalog.
    pub selected: Option<BuildItemId>,
    /// Last selected wall/fence style (defaults to `1` Standard Wall).
    pub last_wall_style: u16,
    /// Last selected floor pattern ID, if any.
    pub last_floor: Option<u16>,
    /// Last selected wallpaper pattern ID, if any.
    pub last_wallpaper: Option<u16>,
    /// Active Terrain subtool (`Raise`, `Lower`, `Level`, or `Grass`).
    pub terrain_subtool: TerrainSubtool,
    /// Active Water/Pool subtool (`Pool` or `Water`).
    pub water_subtool: WaterSubtool,
    /// Active Roof pitch preset (`Flat`, `Shallow`, `Medium`, or `Steep`).
    pub roof_pitch: RoofPitchPreset,
    /// Active Roof pattern index into [`BuildCatalog::roof_patterns`].
    pub roof_pattern: usize,
    /// Active tool-strip page when viewport width is below 620 px.
    pub tool_page: usize,
}
