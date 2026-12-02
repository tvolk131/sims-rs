//! Complete Collection 1.91 (`Sims.exe`) neighborhood map screen renderer and
//! hit-tester.
//!
//! Renders the interactive map screens for all six neighborhood types that
//! share the native `cWinLot` (`0x54dd4d`, vtable `0x670204`) widget pipeline:
//!
//! - [`NeighborhoodKind::Unleashed`]: Complete Collection / Unleashed main
//!   neighborhood (`cWinNeighborhood`, `0x556d78..0x55724a`), lots from
//!   `LotZoning.iff` (`STR# 1`) up to the first entry with `id > 80`
//!   (`0x557125..0x557128`), placed by `LotLocations.iff` (`STR# 4`).
//! - [`NeighborhoodKind::Classic`]: Original 1.0 neighborhood
//!   (`cWinNeighborhoodVC`, `0x55eb78..0x55eda3`), lots `1..=10` (`STR# 1`).
//! - [`NeighborhoodKind::Downtown`]: Hot Date Downtown (`cWinDowntown`,
//!   `0x54a7d6..0x54a8e2`), lots `21..=30` in native back-to-front Z-order
//!   `0x54aca8` (`STR# 2`).
//! - [`NeighborhoodKind::Vacation`]: Vacation Island (`cWinVacation`,
//!   `0x5691a5..0x5692bd`), lots `40..=48` in native back-to-front Z-order
//!   `0x569680` (`STR# 3`), plus port (`5442`), trees (`5443`), and post-lot
//!   water overlays (`0x56baeb..0x56bbb7`).
//! - [`NeighborhoodKind::StudioTown`]: Superstar Studio Town
//!   (`cWinStudiotown`, `0x564ce0..0x564db2`), lots `81..=89` (`STR# 5`).
//! - [`NeighborhoodKind::MagicTown`]: Makin' Magic Magic Town
//!   (`cWinMagicland`, `0x551a8a..0x551b5c`), lots `90..=98` (`STR# 7`), with
//!   post-lot water waves at `(0, 62)` (`0x542560`, `0x554ff6`).
//!
//! All lot compositing, 0.5× Hermite thumbnail downsampling (`0x4ba778` ->
//! `0x4ba79c`), YIQ brighten + horizontal edge highlight (`0x54f28f` +
//! `0x49bbfe`), `800×600` / `1024×768` viewport framing (`0x556db7..0x556ddc`),
//! and color-key silhouette hit-testing (`0x5e4071` -> `0x5dd79a`) operate on
//! CPU surfaces and write directly into [`Canvas`].

use crate::canvas::{Canvas, Rect, blend_table, encode_id, pack_rgb, quantize565, unpack_rgb};
use crate::{Error, Result};
use sims_content::Install;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_formats::bitmap::{self, Image as BitmapImage};
use sims_formats::iff::DELETED as IFF_DELETED;
use sims_formats::strings::{Format as StringTableFormat, StringTable, TextEntry};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

mod blit;
mod cache;
mod cells;
mod frame;
mod iff;
mod jpeg;
mod kind;
mod lot_data;
mod map;
mod options;
mod picking;
mod render;
mod surface;
#[cfg(test)]
mod tests;

use blit::{
    blit_color_only, blit_color_only_mode, blit_crossfade_to_canvas, blit_subrect_to_canvas,
    blit_surface_stretched_to_canvas, blit_surface_to_canvas, draw_status_pip, mark_surface_ids,
    widen_565_packed,
};
use cache::{
    CANVAS_BYTES_PER_PIXEL, CachedBaseLayer, CachedHighlight, CachedStaticLot,
    MAX_HIGHLIGHT_CACHE_ENTRIES, MAX_RENDER_CACHE_BYTES, ResolvedSurface, fingerprint_surface,
    render_cache, surface_bytes, valid_drawable_size,
};
use cells::{BuiltLotCells, build_lot_cells, highlight_lot_cell, highlight_lot_row_pixel};
pub use cells::{compose_lot_cells, highlight_surface};
use frame::{LARGE_FRAME_NATIVE_HEIGHT, LARGE_FRAME_NATIVE_WIDTH, render_outer_frame};
use iff::{
    NativeIff, NativeStream, load_native_string_table, native_us_entries, open_iff,
    read_lot_filter_mask,
};
use jpeg::decode_jpeg_to_surface565;
pub use kind::{CommunityFilter, LotStatus, LotZoning, NeighborhoodKind};
pub use lot_data::{LotZoningTable, parse_lot_locations_table, parse_lot_zoning_table};
use lot_data::{
    load_family_occupancy, load_local_map_artwork, load_lot_locations, load_lot_zoning,
    resolve_child, resolve_lot_status,
};
pub use map::{
    compute_cell_origin, filter_badge_cell, map_clip_rect, map_origin, map_origin_for_backdrop,
};
pub use options::{HoverFadeState, MapLot, RenderOptions, fade_to_alpha};
use options::{effective_roof_fade, effective_vacation_fade};
use surface::brighten_highlight_lut;
pub use surface::{
    Surface565, ThmbMetrics, brighten_565, pack_565, resample_half_565, unpack_565_top, widen_565,
};

/// Native map backdrop width in pixels (`0x320`).
pub const MAP_WIDTH: u32 = 800;
/// Native map backdrop height in pixels (`0x258`).
pub const MAP_HEIGHT: u32 = 600;

/// Maximum pixel count accepted for a single [`Surface565`] or rendered
/// viewport canvas (`4096 × 4096`), matching `sims_formats::bitmap::MAX_PIXELS`.
pub const MAX_SURFACE_PIXELS: usize = 4096 * 4096;

/// Maximum width or height for a composed lot thumbnail cell, guarding against
/// hostile `THMB` offsets causing excessive memory retention.
const MAX_LOT_CELL_DIM: usize = 1024;

/// Native 16-bit 5-6-5 color key: magenta `RGB(248, 0, 248)` / `(255, 0, 255)`.
pub const COLOR_KEY_565: u16 = 0xf81f;

/// Native lot highlight RGB (`0x54e91c`, `0x54f1f6`: `push 0x1d; push 0xff; push 0xf2`).
pub const DEFAULT_HIGHLIGHT_RGB: [u8; 3] = [0xf2, 0xff, 0x1d];

/// Native blue community-filter / Rezone highlight RGB (`0x54f520`: `push 0xff; push 0; push 0`).
pub const COMMUNITY_FILTER_HIGHLIGHT_RGB: [u8; 3] = [0x00, 0x00, 0xff];

/// Native green vacant-residential highlight RGB (`0x54f535`: `push 0; push 0xc8; push 0`,
/// used in Move-In mode for available lots).
pub const VACANT_HIGHLIGHT_RGB: [u8; 3] = [0x00, 0xc8, 0x00];

/// Native red occupied / unavailable highlight RGB (`0x54f54a`: `push 0; push 0; push 0xf2`).
pub const OCCUPIED_HIGHLIGHT_RGB: [u8; 3] = [0xf2, 0x00, 0x00];

/// Native `cWinLot` roof cross-fade duration in milliseconds (`0x54eae8`,
/// `0x54eb28`: `push 0x12c` = 300 ms `cRZLinearRamp` at `[esi + 0x21c]`).
pub const HOVER_FADE_DURATION_MS: u64 = 300;

/// Native YIQ luminance offset added to highlighted lot pixels (`[0x6703bc]`).
const HIGHLIGHT_Y_OFFSET: f32 = f32::from_bits(0x3db8_51ec); // 0.09f

/// Native color-key surviving-weight cutoff in the 0.5× resampler (`[0x668820]`).
const RESAMPLE_WEIGHT_CUTOFF: f32 = 0.46875;

/// Native Magic Town water wave vertical offset in map coordinates (`0x542560`).
const MAGICLAND_WAVE_OFFSET_Y: i32 = 62;

/// Native sentinel stored in `THMB` when a house lacks a `THMB` chunk
/// (`0x4e27da`, `0x4e2952`), instructing `0x54ea0c..0x54ea79` to center the
/// thumbnail on the lot's map anchor.
pub const THMB_CENTER_SENTINEL: i32 = 0x7fff_ffff;

/// `UIGraphics` resource IDs from `Res_Nbhd.h` and `Res_CPanel.h`.
pub mod res {
    pub const LARGE_MASK: i32 = 5001; // Downtown/LargeBack.bmp
    pub const LARGE_MASK_SS: i32 = 5002; // Studiotown/dlgframe_1024x768.bmp

    pub const NBHD_BCK_CLASSIC: i32 = 5000;
    pub const NBHD_BCK_CLASSIC_NON_US: i32 = 5308;
    pub const NBHD_WAVES_CLASSIC: [i32; 3] = [5302, 5303, 5304];
    pub const NBHD_WAVES_CLASSIC_NON_US: [i32; 3] = [5309, 5310, 5311];

    pub const NBHD_BCK_UNLEASHED: i32 = 6000;
    pub const NBHD_BCK_UNLEASHED_NON_US: i32 = 6308;
    pub const NBHD_WAVES_UNLEASHED: [i32; 6] = [6302, 6303, 6304, 6330, 6331, 6332];
    pub const NBHD_WAVES_UNLEASHED_NON_US: [i32; 6] = [6309, 6310, 6311, 6336, 6337, 6338];

    pub const DOWNTOWN_BCK: i32 = 5320;
    pub const DOWNTOWN_WAVES: [i32; 6] = [5400, 5401, 5402, 5403, 5404, 5405];

    pub const VACATION_BCK: i32 = 5440;
    pub const VACATION_WAVES: [i32; 5] = [5410, 5411, 5412, 5413, 5414];
    pub const VACATION_LOGO: i32 = 5441;
    pub const VACATION_PORT: i32 = 5442;
    pub const VACATION_TREES: i32 = 5443;
    pub const VACATION_NO_VACANCY: i32 = 5510;

    pub const STUDIOTOWN_BCK: i32 = 5321;

    pub const MAGICLAND_BCK: i32 = 5322;
    pub const MAGICLAND_WAVES: [i32; 6] = [5720, 5721, 5722, 5723, 5724, 5725];

    // Community / sub-neighborhood filter 3-frame map badges (0x555216..0x555320).
    pub const FILTER_LODGING: i32 = 4930;
    pub const FILTER_FOOD: i32 = 4931;
    pub const FILTER_GARDENING: i32 = 4932;
    pub const FILTER_SHOPPING: i32 = 4933;
    pub const FILTER_PET: i32 = 4934;
    pub const FILTER_SMALL_ANIMAL: i32 = 4935;
    pub const FILTER_PARK: i32 = 4936;
    pub const FILTER_SPA: i32 = 4937;
    pub const FILTER_MUSIC: i32 = 4938;
    pub const FILTER_MOVIE: i32 = 4939;
    pub const FILTER_MODEL: i32 = 4940;
    pub const FILTER_RIDES: i32 = 4941;
    pub const FILTER_MAGIC: i32 = 4942;
}

/// Loaded neighborhood map screen ready to render and hit-test.
#[derive(Debug, Clone)]
pub struct NeighborhoodMap {
    pub kind: NeighborhoodKind,
    pub neighborhood: u8,
    pub non_us: bool,
    pub backdrop: Surface565,
    pub large_frame: Option<Surface565>,
    /// Numbered water wave animation slots (`None` when a slot is absent, `0x56bb7a..0x56bb8d`).
    pub waves: Vec<Option<Surface565>>,
    /// True when the backdrop and companion wave/port/tree overlays were loaded
    /// from neighborhood-local JPEGs (`0x4b8285`), which leave source color-keying
    /// disabled rather than treating `0xf81f` magenta as transparent.
    pub opaque_overlays: bool,
    pub vacation_port: Option<Surface565>,
    pub vacation_trees: Option<Surface565>,
    pub vacation_logo: Option<Surface565>,
    pub vacation_no_vacancy: Option<Surface565>,
    pub filter_badges: BTreeMap<CommunityFilter, Surface565>,
    /// Lots in exact back-to-front draw order (`hit_test` scans in reverse).
    pub lots: Vec<MapLot>,
}
