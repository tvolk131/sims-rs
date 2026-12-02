//! A lot on the map, the options a frame is drawn with, and hover fades.

use super::*;

/// Prepared thumbnail and metadata for one lot on a neighborhood map.
#[derive(Debug, Clone)]
pub struct MapLot {
    /// Lot number (stock maps use `1..=98`; custom Unleashed `LotZoning.iff`
    /// rows can include `0`).
    pub id: u16,
    /// Map anchor point from `LotLocations.iff` in `800×600` map coordinates.
    pub anchor: [i32; 2],
    /// `THMB` metrics used for positioning (already halved for 0.5× fallback lots).
    pub metrics: ThmbMetrics,
    /// Top-left corner of the lot's sprite cell in `800×600` map coordinates
    /// (`0x5571ab..0x5571d9`, `0x54e9ec..0x54ea79`).
    pub cell_origin: [i32; 2],
    /// Zoning from `LotZoning.iff` (or inferred for expansion sub-neighborhoods).
    pub zoning: LotZoning,
    /// Occupancy / destination status from `Neighborhood.iff` and `LotZoning.iff`.
    pub status: LotStatus,
    /// Whether any family in `Neighborhood.iff` has `primary_house == id` and
    /// any nonzero 32-bit secondary house (`0x54f20e`), tracked across all
    /// `FAMI` records independently of [`Self::zoning`] / [`Self::status`].
    pub has_primary_vacation_stay: bool,
    /// Whether any family in `Neighborhood.iff` references `id` as its primary
    /// or secondary house (`0x54f24f`), used for Vacation Island badges.
    pub has_vacation_occupancy: bool,
    /// Community amenity filter bitmask from `SIMI` `globals[37]` (`0x427f46`).
    pub filter_mask: u16,
    /// Normal idle thumbnail cell (`BMP_ 512/1024` composited under `BMP_ 513/1025`).
    pub normal: Surface565,
    /// Hovered cutaway (roofs-off) thumbnail cell (`BMP_ 512/1024` only), when
    /// `BMP_ 513/1025` was present so two distinct cells exist (`0x54e6b2`).
    pub roofs_off: Option<Surface565>,
    /// Separate roofs-on + centered badge surface (`[esi + 0x264]`,
    /// `0x54e58b..0x54e680`), built whenever `BMP_ 513/1025` and the native
    /// Vacation / No-Vacancy badge are present, centered on `BMP_ 512/1024`'s
    /// dimensions. Selected on hover when [`RenderOptions::show_vacation_badges`]
    /// is enabled and the lot has a vacation stay (`0x54ec48..0x54ec75`).
    pub vacation_badged: Option<Surface565>,
    pub(super) backdrop_size: [u32; 2],
}

impl MapLot {
    /// Width and height of the lot's sprite cell.
    pub fn size(&self) -> [u32; 2] {
        [self.normal.width as u32, self.normal.height as u32]
    }

    /// Screen-space bounding rectangle `[left, top, right, bottom]` inside a
    /// viewport of size `viewport`, using the backdrop dimensions captured when
    /// the map was loaded (`0x568fa7..0x568fe6`). If [`NeighborhoodMap::backdrop`]
    /// is replaced after loading, use [`NeighborhoodMap::lot_screen_rect`].
    pub fn screen_rect(&self, viewport: [u32; 2]) -> [i32; 4] {
        self.screen_rect_at(map_origin_for_backdrop(viewport, self.backdrop_size))
    }

    pub(super) fn screen_rect_at(&self, origin: [i32; 2]) -> [i32; 4] {
        let left = origin[0].saturating_add(self.cell_origin[0]);
        let top = origin[1].saturating_add(self.cell_origin[1]);
        let right = left.saturating_add(i32::try_from(self.normal.width).unwrap_or(i32::MAX));
        let bottom = top.saturating_add(i32::try_from(self.normal.height).unwrap_or(i32::MAX));
        [left, top, right, bottom]
    }

    /// Selects the unhighlighted cell surface for hit-testing or drawing.
    pub fn active_surface(&self, roofs_off: bool) -> &Surface565 {
        if roofs_off {
            self.roofs_off.as_ref().unwrap_or(&self.normal)
        } else {
            &self.normal
        }
    }
}

/// Options controlling a single [`NeighborhoodMap::render`] or
/// [`NeighborhoodMap::hit_test_with_options`] call.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Output canvas dimensions (`[800, 600]` or `[1024, 768]` natively).
    pub viewport: [u32; 2],
    /// Lot currently under the cursor, if any.
    pub hovered_lot: Option<u16>,
    /// When `true` and [`Self::hovered_lot`] (or an entry in
    /// [`Self::lot_roof_fades`]) has a roofs-off cell (and is not displaying
    /// its vacation-badged surface), cross-fade toward its cutaway interior
    /// cell (`0x54ebcb`, `BMP_ 512/1024`).
    pub hover_roofs_off: bool,
    /// Cross-fade factor in `0.0..=1.0` for [`Self::hovered_lot`]: `0.0` draws
    /// the roof-on `normal` cell, `1.0` draws the roofs-off cutaway (or
    /// vacation-badged) cell, and intermediate values blend in 5-6-5 via
    /// [`crate::canvas::blend565`] (`0x54ee52..0x54f120`). Defaults to `1.0` for backwards
    /// compatibility with callers that toggle hover without animating.
    pub hover_roof_fade: f32,
    /// Per-lot roof fade overrides (`lot_id -> 0.0..=1.0`). Used by
    /// [`HoverFadeState::apply_to`] so a previously hovered lot can fade its
    /// roof back in while the newly hovered lot simultaneously fades its roof
    /// out (`cWinLot + 0x21c`, 300 ms).
    pub lot_roof_fades: BTreeMap<u16, f32>,
    /// When `true`, apply the native `0x54f28f` brighten + edge outline to
    /// [`Self::hovered_lot`] as well as [`Self::highlighted_lots`].
    ///
    /// Defaults to `false` to match Complete Collection 1.91 (`0x54ebcb`):
    /// plain residential hover smoothly fades the roof out without drawing a
    /// yellow outline. Mode-specific screens (Move-In, Bulldoze, Rezone, or
    /// active community filters) explicitly populate [`Self::highlighted_lots`]
    /// or enable `highlight_hovered`.
    pub highlight_hovered: bool,
    /// Additional selected or filtered lots to render with the native
    /// `0x54f28f` brighten + horizontal edge outline.
    pub highlighted_lots: BTreeSet<u16>,
    /// Outline RGB for highlighted lots (defaults to [`DEFAULT_HIGHLIGHT_RGB`]).
    pub highlight_rgb: [u8; 3],
    /// Optional water animation playback step. `None` renders the static
    /// backdrop without a wave overlay. Native playback cycles:
    /// - [`NeighborhoodKind::Classic`]: 4-step cycle (`0` = backdrop only,
    ///   `1..=3` = wave slots `0..=2`, `0x55f8fe..0x55f92f`).
    /// - [`NeighborhoodKind::Unleashed`]: 6-step cycle (`0..6`), retaining the
    ///   previous loaded wave when a custom slot is absent (`0x557e87`).
    /// - [`NeighborhoodKind::Downtown`] & [`NeighborhoodKind::Vacation`]:
    ///   10-step ping-pong (`0,1,2,3,4,4,3,2,1,0`, `0x54caf5`, `0x56baa5`).
    /// - [`NeighborhoodKind::MagicTown`]: 6-step cycle (`0..6`, `0x542553`).
    pub water_frame: Option<usize>,
    /// Active community amenity filter (`0x55d5ac..0x55d735`). On Unleashed,
    /// community lots receive the native blue highlight (`0x54f520`) and
    /// matching lots draw the animated 3-frame filter badge.
    pub active_filter: Option<CommunityFilter>,
    /// Animation step (`0..6`) for community filter badges (`0x55d6c1..0x55d735`:
    /// `0,5 -> cell 0`, `1,4 -> cell 1`, `2,3 -> cell 2`).
    pub filter_frame: usize,
    /// Draw Vacation Island port & trees overlays (`5442`, `5443`) on
    /// [`NeighborhoodKind::Vacation`].
    pub show_vacation_overlays: bool,
    /// Use the native Vacation / No-Vacancy badged surface (`[esi + 0x264]`,
    /// `5441` / `5510`) when hovering a lot with a vacation stay
    /// (`0x54ec48..0x54ec91`).
    pub show_vacation_badges: bool,
    /// Draw compact occupied/vacant status markers on residential lots.
    pub show_occupancy_markers: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            viewport: [MAP_WIDTH, MAP_HEIGHT],
            hovered_lot: None,
            hover_roofs_off: true,
            hover_roof_fade: 1.0,
            lot_roof_fades: BTreeMap::new(),
            highlight_hovered: false,
            highlighted_lots: BTreeSet::new(),
            highlight_rgb: DEFAULT_HIGHLIGHT_RGB,
            water_frame: None,
            active_filter: None,
            filter_frame: 0,
            show_vacation_overlays: true,
            show_vacation_badges: true,
            show_occupancy_markers: false,
        }
    }
}

/// Pure-state per-lot roof cross-fade tracker matching `cWinLot`'s 300 ms
/// `cRZLinearRamp` (`0x54ea7f..0x54eb3d`, `0x4733b7`, `0x473390`).
///
/// Each lot smoothly fades from `0.0` (roof on / `normal`) to `1.0` (roof off /
/// `roofs_off` or `vacation_badged`) over [`HOVER_FADE_DURATION_MS`] (300 ms)
/// when hovered, and fades back from its current progress to `0.0` over 300 ms
/// when unhovered. Mid-fade reversals start continuously from the current
/// progress (equivalent to `Sims.exe`'s `1.0 - cur` ramp start at `0x54eaf3`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HoverFadeState {
    hovered: Option<u16>,
    ramps: BTreeMap<u16, LotFadeRamp>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LotFadeRamp {
    start_ms: u64,
    end_ms: u64,
    start_fade: f32,
    target_fade: f32,
}

impl LotFadeRamp {
    fn eval(self, now_ms: u64) -> f32 {
        if now_ms <= self.start_ms || self.end_ms <= self.start_ms {
            if now_ms >= self.end_ms {
                return self.target_fade;
            }
            return self.start_fade;
        }
        if now_ms >= self.end_ms {
            return self.target_fade;
        }
        let elapsed = (now_ms - self.start_ms) as f32;
        let duration = (self.end_ms - self.start_ms) as f32;
        let t = (elapsed / duration).clamp(0.0, 1.0);
        (self.start_fade + (self.target_fade - self.start_fade) * t).clamp(0.0, 1.0)
    }

    fn is_running(self, now_ms: u64) -> bool {
        now_ms < self.end_ms
    }
}

impl HoverFadeState {
    /// Creates an idle hover-fade tracker with no hovered lot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently hovered lot ID, if any.
    pub fn hovered(&self) -> Option<u16> {
        self.hovered
    }

    /// Updates the hovered lot at `now_ms`. Changing from lot `A` to lot `B`
    /// starts `A`'s roof fading back in (`cur -> 0.0` over 300 ms) and `B`'s
    /// roof fading out (`cur -> 1.0` over 300 ms) simultaneously.
    pub fn set_hovered(&mut self, lot: Option<u16>, now_ms: u64) {
        if lot == self.hovered {
            return;
        }
        if let Some(prev) = self.hovered {
            let cur = self.fade_for(prev, now_ms);
            self.ramps.insert(
                prev,
                LotFadeRamp {
                    start_ms: now_ms,
                    end_ms: now_ms.saturating_add(HOVER_FADE_DURATION_MS),
                    start_fade: cur,
                    target_fade: 0.0,
                },
            );
        }
        if let Some(next) = lot {
            let cur = self.fade_for(next, now_ms);
            self.ramps.insert(
                next,
                LotFadeRamp {
                    start_ms: now_ms,
                    end_ms: now_ms.saturating_add(HOVER_FADE_DURATION_MS),
                    start_fade: cur,
                    target_fade: 1.0,
                },
            );
        }
        self.hovered = lot;
    }

    /// Returns the roof cross-fade factor in `0.0..=1.0` for `lot_id` at `now_ms`.
    pub fn fade_for(&self, lot_id: u16, now_ms: u64) -> f32 {
        self.ramps
            .get(&lot_id)
            .map_or(0.0, |ramp| ramp.eval(now_ms))
    }

    /// Returns the quantized 8-bit cross-fade alpha (`0..=255`) for `lot_id`
    /// at `now_ms`, matching `0x54ee52..0x54ee76`.
    pub fn alpha_for(&self, lot_id: u16, now_ms: u64) -> u8 {
        fade_to_alpha(self.fade_for(lot_id, now_ms))
    }

    /// Returns `true` while any lot is actively fading in or out at `now_ms`.
    pub fn is_animating(&self, now_ms: u64) -> bool {
        self.ramps.values().any(|ramp| ramp.is_running(now_ms))
    }

    /// Removes completed fade-out-to-zero ramps for unhovered lots.
    pub fn prune(&mut self, now_ms: u64) {
        let hovered = self.hovered;
        self.ramps
            .retain(|&id, ramp| Some(id) == hovered || ramp.is_running(now_ms));
    }

    /// Populates `options.hovered_lot`, `options.hover_roof_fade`, and
    /// `options.lot_roof_fades` with the evaluated cross-fade weights at `now_ms`.
    pub fn apply_to(&self, options: &mut RenderOptions, now_ms: u64) {
        options.hovered_lot = self.hovered;
        options.hover_roof_fade = self.hovered.map_or(0.0, |id| self.fade_for(id, now_ms));
        options.lot_roof_fades.clear();
        for (&id, &ramp) in &self.ramps {
            let fade = ramp.eval(now_ms);
            if fade > 0.0 || Some(id) == self.hovered {
                options.lot_roof_fades.insert(id, fade);
            }
        }
    }

    /// Clears all hover and animation state immediately.
    pub fn reset(&mut self) {
        self.hovered = None;
        self.ramps.clear();
    }
}

#[inline]
fn sanitize_fade(fade: f32) -> f32 {
    if fade.is_finite() {
        fade.clamp(0.0, 1.0)
    } else if fade.is_sign_positive() && fade.is_infinite() {
        1.0
    } else {
        0.0
    }
}

/// Converts a normalized fade factor `0.0..=1.0` to the 8-bit alpha passed to
/// `Sims.exe`'s 5-6-5 blend routine (`0x54ee52..0x54ee76`).
#[inline]
pub fn fade_to_alpha(fade: f32) -> u8 {
    (sanitize_fade(fade) * 255.0).round() as u8
}

#[inline]
pub(super) fn effective_roof_fade(lot_id: u16, options: &RenderOptions) -> f32 {
    if !options.hover_roofs_off {
        return 0.0;
    }
    if let Some(&fade) = options.lot_roof_fades.get(&lot_id) {
        return sanitize_fade(fade);
    }
    if options.hovered_lot == Some(lot_id) {
        sanitize_fade(options.hover_roof_fade)
    } else {
        0.0
    }
}

#[inline]
pub(super) fn effective_vacation_fade(lot_id: u16, options: &RenderOptions) -> f32 {
    if let Some(&fade) = options.lot_roof_fades.get(&lot_id) {
        return sanitize_fade(fade);
    }
    if options.hovered_lot == Some(lot_id) {
        sanitize_fade(options.hover_roof_fade)
    } else {
        0.0
    }
}
