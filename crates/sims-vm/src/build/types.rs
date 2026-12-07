//! Wall styles, prices, cursors, drag modes, plans and Build Mode history entries.

use super::*;

/// Built-in wall and fence styles from `GameData/Build.iff STR# 129`
/// (`0x4cd464`..`0x4cd608`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallStyle {
    /// Standard full wall (`style = 1`, bare pattern `0`, `$70`).
    Standard,
    /// White Picket Fence (`style = 2`, pattern `0xf8`, `$10`).
    WhitePicket,
    /// Privacy Fence (`style = 12`, pattern `0xf9`, `$35`).
    PrivacyFence,
    /// Wrought Iron Balustrade (`style = 13`, pattern `0xfa`, `$45`).
    WroughtIron,
    /// Monticello Balustrade (`style = 14`, pattern `0xfb`, `$45`).
    Monticello,
}

impl WallStyle {
    /// All five built-in wall & fence styles in native `cWinArch` sort order
    /// (`0x4cd464`..`0x4cd608`, `0x501c80`).
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::WhitePicket,
        Self::PrivacyFence,
        Self::WroughtIron,
        Self::Monticello,
    ];

    /// Native wall style ID written into `ExpandedWall::styles`.
    pub const fn style_id(self) -> u16 {
        match self {
            Self::Standard => 1,
            Self::WhitePicket => 2,
            Self::PrivacyFence => 12,
            Self::WroughtIron => 13,
            Self::Monticello => 14,
        }
    }

    /// Native default wall pattern ID applied to newly built faces
    /// (`0x494390`..`0x4943c5`, `0x4ccde0`..`0x4cce2f`).
    pub const fn default_pattern(self) -> u16 {
        match self {
            Self::Standard => 0,
            Self::WhitePicket => 0xf8,
            Self::PrivacyFence => 0xf9,
            Self::WroughtIron => 0xfa,
            Self::Monticello => 0xfb,
        }
    }

    /// Default price from `GameData/Build.iff STR# 129` when no price table is
    /// supplied.
    pub const fn default_price(self) -> i32 {
        match self {
            Self::Standard => 70,
            Self::WhitePicket => 10,
            Self::PrivacyFence => 35,
            Self::WroughtIron => 45,
            Self::Monticello => 45,
        }
    }

    /// Whether `style_id` is a fence/balustrade that refuses wallpaper
    /// (`0x4937da`..`0x4937ec`).
    pub const fn is_fence_style(style_id: u16) -> bool {
        matches!(style_id, 2 | 12 | 13 | 14)
    }

    /// Maps a native style ID back to a [`WallStyle`], if built-in.
    pub const fn from_style_id(style_id: u16) -> Option<Self> {
        match style_id {
            1 | 22 | 23 => Some(Self::Standard),
            2 => Some(Self::WhitePicket),
            12 => Some(Self::PrivacyFence),
            13 => Some(Self::WroughtIron),
            14 => Some(Self::Monticello),
            _ => None,
        }
    }
}

/// Architecture pricing lookup for walls, floors, and wallpapers.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildPrices {
    pub styles: BTreeMap<u16, i32>,
    pub floors: BTreeMap<u16, i32>,
    pub walls: BTreeMap<u16, i32>,
}

impl BuildPrices {
    /// Price of building one segment of `style_id`.
    pub fn style_price(&self, style_id: u16) -> i32 {
        if let Some(&p) = self.styles.get(&style_id) {
            return p;
        }
        WallStyle::from_style_id(style_id)
            .map(WallStyle::default_price)
            .unwrap_or(70)
    }

    /// Price the wall tool refunds 80 % of when it demolishes a segment of
    /// `style_id`: the wall price table `0x6e5838` (read at `0x4961f6`).
    /// That table is zeroed `.bss` that only the five built-in styles
    /// write (`0x4cd488`, `0x4cd4dd`, `0x4cd531`, `0x4cd585`, `0x4cd5d9`),
    /// so a segment a door or window styled refunds nothing for itself.
    pub fn demolish_price(&self, style_id: u16) -> i32 {
        match style_id {
            1 | 2 | 12 | 13 | 14 => self.style_price(style_id),
            _ => 0,
        }
    }

    /// Price of laying one full tile of floor `floor_id`.
    pub fn floor_price(&self, floor_id: u16) -> i32 {
        if floor_id == 0 || floor_id == SPLIT_FLOOR_ID {
            return 0;
        }
        self.floors.get(&floor_id).copied().unwrap_or(0)
    }

    /// Price of applying one wall face of wallpaper `pattern_id`.
    pub fn wall_price(&self, pattern_id: u16) -> i32 {
        if pattern_id == 0 || (248..=255).contains(&pattern_id) {
            return 0;
        }
        self.walls.get(&pattern_id).copied().unwrap_or(0)
    }
}

/// Native 80% Build Mode refund (`ftol(0.8 * price + 0.5)` at `0x4938c9` and
/// `0x488e5d` / `0x667d70`).
pub fn build_refund(price: i32) -> i32 {
    if price <= 0 {
        return 0;
    }
    ((price as f32) * 0.8 + 0.5).floor() as i32
}

/// The wall tool's refund for one demolished segment's style
/// (`0x4961f3..0x496205`): `ftol(cost - price * 0.8f)`, truncated toward
/// zero with no `+0.5`, where `cost` is minus any portal sold off the
/// segment first. The portal's own refund is an integer added to the cost
/// separately here, which gives the same result whenever both refunds have
/// the same sign. The preview ([`build_refund`], `0x4938c9`) rounds
/// instead; the two agree on stock prices, which are multiples of 5.
pub fn wall_segment_refund(price: i32) -> i32 {
    (f64::from(price) * f64::from(0.8f32)).trunc() as i32
}

/// Active `"Wall Cursor"` (`0x00000439`) owned by the Build Mode Wall or
/// Wallpaper tool (`0x48b68b`, `0x48a66a`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallCursor {
    /// Object ID of the `"Wall Cursor"` (`0x00000439`).
    pub id: u16,
    /// `data[0]`: `0` = wall build, `1` = wall demolish, `2` = wallpaper,
    /// `3` = wall room-box (`0x48b8b3`, `0x48a8bf`).
    pub mode: i16,
    /// `data[1]`: cursor facing (`0..7`).
    pub facing: i16,
    /// Current fine coordinates `[x, y, level]` (`[-16, -16, 1]` when hidden).
    pub position: [i32; 3],
    /// Monotonic token stamped by `Lot` so retired handles cannot alias.
    pub(crate) token: u64,
}

/// Wall drag interaction mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallDragMode {
    /// Drag a single snapped 8-way wall line (`data[0] = 0`).
    Build,
    /// Ctrl-drag to demolish a snapped wall line (`data[0] = 1`).
    Demolish,
    /// Shift-drag to build a 4-walled rectangular room box (`data[0] = 3`).
    RoomBox,
    /// Shift+Ctrl-drag to demolish a 4-walled rectangular perimeter (`data[0] = 1`).
    RoomBoxDemolish,
}

impl WallDragMode {
    /// Whether this mode demolishes walls rather than building them.
    pub const fn is_demolish(self) -> bool {
        matches!(self, Self::Demolish | Self::RoomBoxDemolish)
    }

    /// Native `"Wall Cursor"` `data[0]` graphic mode (`0x48b8b3`).
    pub const fn cursor_mode(self) -> i16 {
        match self {
            Self::Build => 0,
            Self::Demolish | Self::RoomBoxDemolish => 1,
            Self::RoomBox => 3,
        }
    }
}

/// One canonical wall edge segment owned by `tile` (`WEST`, `NORTH`,
/// `DESCENDING`, or `ASCENDING`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WallSegment {
    pub tile: [u8; 2],
    pub bit: u8,
}

/// Floor placement/removal mode (`0x488c20`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorDragMode {
    /// Single tile or dragged rectangle placement (`mode = 0`).
    Lay,
    /// Ctrl click/drag rectangle removal (`mode = 1`).
    Remove,
    /// Shift click room-fill placement (`mode = 2`).
    RoomFillLay,
    /// Shift+Ctrl click room-fill removal (`mode = 3`).
    RoomFillRemove,
}

impl FloorDragMode {
    pub const fn is_remove(self) -> bool {
        matches!(self, Self::Remove | Self::RoomFillRemove)
    }

    pub const fn is_room_fill(self) -> bool {
        matches!(self, Self::RoomFillLay | Self::RoomFillRemove)
    }
}

/// Wallpaper application/stripping mode (`0x48a633`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperDragMode {
    /// Single wall face or drag (`mode = 0`).
    Apply,
    /// Ctrl single wall face or drag strip (`mode = 1`).
    Strip,
    /// Shift room-fill wallpaper (`mode = 2`).
    RoomFillApply,
    /// Shift+Ctrl room-fill strip (`mode = 3`).
    RoomFillStrip,
}

impl WallpaperDragMode {
    pub const fn is_strip(self) -> bool {
        matches!(self, Self::Strip | Self::RoomFillStrip)
    }

    pub const fn is_room_fill(self) -> bool {
        matches!(self, Self::RoomFillApply | Self::RoomFillStrip)
    }
}

/// One wall face targeted by the Wallpaper tool (`0x4936d2`, `0x493837`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WallFace {
    pub tile: [u8; 2],
    /// Segment bit on `tile`: `WEST (1)`, `NORTH (2)`, `EAST (4)`, `SOUTH (8)`,
    /// `DESCENDING (0x10)`, or `ASCENDING (0x20)`.
    pub bit: u8,
    /// For diagonal walls: `0` = first side (`patterns[4]`/`[6]`),
    /// `1` = second side (`patterns[5]`/`[7]`). Always `0` for cardinal walls.
    pub side: u8,
}

/// Computed preview / planned mutation for a wall drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallPlan {
    pub level: u8,
    pub wall_changes: Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
    pub floor_changes: Vec<(usize, u16, u16)>,
    pub net_cost: i32,
    pub valid: bool,
    pub affordable: bool,
    pub removed_objects: Vec<u16>,
    /// The view rotation the plan was made in (0 to 3). The wall tool
    /// finds the door or window it sells on the tile that owns the segment
    /// in the camera's frame (`0x496fcc`, `0x434f58`), so the commit
    /// re-derives its sales in the same rotation.
    pub view_rotation: u8,
    /// The dragged segments (tile, `WALL_WEST` or `WALL_NORTH`) the wall
    /// tool sells a door or window off, in drag order (`0x4960dc`,
    /// `0x496050`). `removed_objects` lists what each sold, in the same
    /// order; the commit finds them again on the live lot.
    pub sold_segments: Vec<([u8; 2], u8)>,
}

/// Computed preview / planned mutation for a floor click/drag/room-fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorPlan {
    pub level: u8,
    pub floor_changes: Vec<(usize, u16, u16)>,
    pub wall_changes: Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
    pub net_cost: i32,
    pub valid: bool,
    pub affordable: bool,
}

/// Computed preview / planned mutation for a wallpaper click/drag/room-fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperPlan {
    pub level: u8,
    pub wall_changes: Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
    pub changed_faces: Vec<WallFace>,
    pub net_cost: i32,
    pub valid: bool,
    pub affordable: bool,
}

/// Committed Build Mode mutation stored on the Undo/Redo stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildHistory {
    Wall {
        level: u8,
        wall_changes: Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
        floor_changes: Vec<(usize, u16, u16)>,
        net_cost: i32,
        removed_objects: Vec<BuyPurchase>,
    },
    Floor {
        level: u8,
        floor_changes: Vec<(usize, u16, u16)>,
        wall_changes: Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
        net_cost: i32,
    },
    Wallpaper {
        level: u8,
        wall_changes: Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
        net_cost: i32,
    },
    Terrain {
        height_changes: Vec<(usize, [u8; 4], [u8; 4])>,
        grass_changes: Vec<(usize, i8, i8)>,
        net_cost: i32,
    },
    Water {
        water_changes: Vec<(usize, u8, u8)>,
        created_water_array: bool,
        net_cost: i32,
    },
    Pool {
        pool_changes: Vec<(usize, u8, u8)>,
        created_pool_array: bool,
        net_cost: i32,
    },
    Roof {
        before_raw: Option<Vec<u8>>,
        after_raw: Vec<u8>,
    },
}

impl BuildHistory {
    /// Net Architecture cost of the forward operation (positive = spent,
    /// negative = refunded).
    pub fn net_cost(&self) -> i32 {
        match self {
            Self::Wall { net_cost, .. }
            | Self::Floor { net_cost, .. }
            | Self::Wallpaper { net_cost, .. }
            | Self::Terrain { net_cost, .. }
            | Self::Water { net_cost, .. }
            | Self::Pool { net_cost, .. } => *net_cost,
            Self::Roof { .. } => 0,
        }
    }

    /// Detached BuyPurchase records held by a wall demolition for Undo.
    pub fn detached_objects(&self) -> &[BuyPurchase] {
        match self {
            Self::Wall {
                removed_objects, ..
            } => removed_objects,
            Self::Floor { .. }
            | Self::Wallpaper { .. }
            | Self::Terrain { .. }
            | Self::Water { .. }
            | Self::Pool { .. }
            | Self::Roof { .. } => &[],
        }
    }
}

/// Pricing table for Build Mode Part 2 tools (`GameData/Build.iff STR# 128`
/// and `STR# 133`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolPrices {
    pub terrain_raise: i32,
    pub terrain_lower: i32,
    pub terrain_level: i32,
    pub grass: i32,
    pub pool: i32,
    pub water: i32,
}

impl Default for ToolPrices {
    fn default() -> Self {
        Self {
            terrain_raise: DEFAULT_TERRAIN_PRICE,
            terrain_lower: DEFAULT_TERRAIN_PRICE,
            terrain_level: DEFAULT_TERRAIN_PRICE,
            grass: DEFAULT_GRASS_PRICE,
            pool: DEFAULT_POOL_PRICE,
            water: DEFAULT_WATER_PRICE,
        }
    }
}

/// Terrain editing mode (`BuildTool::Terrain`, `GameData/Build.iff STR# 128`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerrainMode {
    /// Raise terrain vertex/vertices (`+$1` per modified vertex).
    Raise,
    /// Lower terrain vertex/vertices (`+$1` per modified vertex).
    Lower,
    /// Flatten rectangle to the anchor (`start`) vertex height (`+$1` per modified vertex).
    Level,
    /// Flatten rectangle to the rounded average height of its editable vertices (`+$1` per modified vertex).
    LevelAverage,
    /// Paint healthy green grass back over dirt/sloped tiles (`+$1` per tile).
    RestoreGrass,
    /// Ctrl-paint to remove grass back to bare soil (`$0`).
    RemoveGrass,
}

/// Computed preview / planned mutation for a Terrain or Grass tool edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainPlan {
    pub mode: TerrainMode,
    pub height_changes: Vec<(usize, [u8; 4], [u8; 4])>,
    pub grass_changes: Vec<(usize, i8, i8)>,
    pub net_cost: i32,
    pub valid: bool,
    pub affordable: bool,
}

/// Pond/Water editing mode (`BuildTool::Water` — Water Tool, `STR# 133[2]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaterMode {
    /// Paint pond water tiles (`+$15` per tile) on flat ground at the press
    /// tile's level.
    Paint,
    /// Ctrl-remove pond water tiles (`$0` refund in 1.91 `0x497dd5..0x497dfe` / `0x497aab`).
    Remove,
}

/// Computed preview / planned mutation for a Pond/Water edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaterPlan {
    pub mode: WaterMode,
    /// The drag's two corner tiles, as the planner was given them. The
    /// commit re-runs the tool's validator over this whole rectangle
    /// against the lot as it is then, under the committing interpreter's
    /// placement bypass and definitions, and refuses a plan the walk no
    /// longer accepts or no longer makes the same way.
    pub drag: [[i32; 2]; 2],
    /// The four corner heights a paint's press recorded (`+0x44`,
    /// `0x49751e..0x4975a1`): the press tile's (`drag[0]`) when it lies in
    /// the lot's edit bounds, zeros otherwise. A paint needs them flat and
    /// every tile of the drag, wet or dry, to have exactly these corners
    /// (`0x498310`). A drag keeps the press's reference as it grows
    /// ([`crate::boot::Lot::plan_water_drag`]), and the commit, as the
    /// port's guard against a world changed since, checks the drag against
    /// it again. Removal ignores it.
    pub reference: [u8; 4],
    /// `Arry 10` diffs, the only array Water edits.
    pub water_changes: Vec<(usize, u8, u8)>,
    pub created_water_array: bool,
    pub net_cost: i32,
    pub valid: bool,
    pub affordable: bool,
}

/// Swimming Pool editing mode (`BuildTool::Water` — Pool Tool, `STR# 133[1]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PoolMode {
    /// Drag-dig swimming pool tiles (`+$75` per tile).
    Dig,
    /// Ctrl-demolish swimming pool tiles (`-$60`, 80% refund per tile).
    Demolish,
}

/// Computed preview / planned mutation for a Swimming Pool edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolPlan {
    pub mode: PoolMode,
    /// The drag's two corner tiles, as the planner was given them. The
    /// commit re-runs the tool's validator over this whole rectangle
    /// against the lot as it is then, under the committing interpreter's
    /// placement bypass and definitions, and refuses a plan the walk no
    /// longer accepts or no longer makes the same way.
    pub drag: [[i32; 2]; 2],
    pub pool_changes: Vec<(usize, u8, u8)>,
    pub created_pool_array: bool,
    pub net_cost: i32,
    pub valid: bool,
    pub affordable: bool,
}

/// Complete Collection 1.91 roof pitch presets (`HOUS 0` float pitch &
/// `Res_CPanel.h` `3900..=3904`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoofPitch {
    /// Flat roof (`0.0f`, `kBldSbTlRoofFlat = 3904`).
    Flat,
    /// Shallow roof (`0.4f`, `kBldSbTlRoofShallow = 3900`).
    Shallow,
    /// Medium roof (`0.6f`, `kBldSbTlRoofMedium = 3901`).
    #[default]
    Medium,
    /// Steep roof (`1.0f`, `kBldSbTlRoofSteep = 3902`).
    Steep,
}

impl RoofPitch {
    /// All four native roof pitch presets in shallowest-to-steepest order.
    pub const ALL: [Self; 4] = [Self::Flat, Self::Shallow, Self::Medium, Self::Steep];

    /// Native `HOUS 0` IEEE-754 `f32` roof slope value.
    pub const fn as_f32(self) -> f32 {
        match self {
            Self::Flat => 0.0,
            Self::Shallow => 0.4,
            Self::Medium => 0.6,
            Self::Steep => 1.0,
        }
    }

    /// Maps an arbitrary `HOUS 0` `f32` pitch value to the closest preset.
    pub fn from_f32(value: f32) -> Self {
        if !value.is_finite() {
            return Self::Medium;
        }
        let mut best = Self::Medium;
        let mut best_dist = f32::INFINITY;
        for preset in Self::ALL {
            let d = (value - preset.as_f32()).abs();
            if d < best_dist {
                best_dist = d;
                best = preset;
            }
        }
        best
    }
}

/// Active lot roof texture stem and pitch preset (`HOUS 0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoofState {
    /// Texture stem inside `GameData/Roofs/` without `.bmp` (e.g. `"r1_"`).
    pub pattern: String,
    /// Roof slope preset (`Flat`, `Shallow`, `Medium`, `Steep`).
    pub pitch: RoofPitch,
}

impl Default for RoofState {
    fn default() -> Self {
        Self {
            pattern: DEFAULT_ROOF_PATTERN.to_owned(),
            pitch: RoofPitch::Medium,
        }
    }
}

impl RoofState {
    /// Decodes the native roof pitch (`f32` bits in `HouseView::unknown_word`)
    /// and texture stem (`HouseView::roof`) from a parsed `HOUS 0` chunk.
    pub fn from_house_view(view: &HouseView) -> Self {
        let pitch_f32 = f32::from_bits(view.unknown_word);
        let stem = normalize_roof_stem(&view.roof);
        Self {
            pattern: if stem.is_empty() {
                DEFAULT_ROOF_PATTERN.to_owned()
            } else {
                stem
            },
            pitch: RoofPitch::from_f32(pitch_f32),
        }
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.pattern.len());
        out.extend_from_slice(&self.pitch.as_f32().to_le_bytes());
        out.extend_from_slice(self.pattern.as_bytes());
        out
    }

    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 4 {
            return None;
        }
        let pitch_f32 = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let pattern = std::str::from_utf8(&bytes[4..]).ok()?.to_owned();
        if pattern.trim().is_empty() {
            return None;
        }
        Some(Self {
            pattern,
            pitch: RoofPitch::from_f32(pitch_f32),
        })
    }
}

/// Computed planned mutation for changing roof pattern and/or pitch (`$0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoofPlan {
    pub before_raw: Option<Vec<u8>>,
    pub before: RoofState,
    pub after: RoofState,
    pub valid: bool,
}
