//! The roof pitch, style and pattern catalog, and the roof preview entry
//! points.

use super::*;

// ============================================================================
// 3. Roof Style & Pitch Catalog + Isometric Roof Preview Renderer
// ============================================================================

/// Complete Collection roof pitch presets (`cWinRoofPanel` `0x529d31`–`0x529d9d`,
/// `0x52a11b`–`0x52a1f2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoofPitch {
    /// Flat roof (`0.0`, `0x529d4b` `fldz`).
    Flat,
    /// Shallow pitch (`0.4`, `0x529d93` `[0x666a44]`).
    Shallow,
    /// Medium pitch (`0.6`, `0x529d8b` `[0x666a40]`, default in `0x56dfc6`).
    #[default]
    Medium,
    /// Steep pitch (`1.0`, `0x529d87` `fld1`).
    Steep,
}

impl RoofPitch {
    pub const ALL: [RoofPitch; 4] = [Self::Flat, Self::Shallow, Self::Medium, Self::Steep];

    /// Native slope multiplier passed to `cRoofLayer::SetPitch` (`0x56f0e9`).
    pub const fn slope(self) -> f32 {
        match self {
            Self::Flat => 0.0,
            Self::Shallow => 0.4,
            Self::Medium => 0.6,
            Self::Steep => 1.0,
        }
    }

    /// Clamps any custom slope to `Sims.exe`'s native `[0.0, 2.0]` range
    /// (`0x56f0fc`–`0x56f120`).
    pub fn clamp_slope(slope: f32) -> f32 {
        if slope.is_finite() {
            slope.clamp(0.0, MAX_ROOF_SLOPE)
        } else {
            Self::Medium.slope()
        }
    }

    /// Maps a floating-point slope back to the highlighted `cWinRoofPanel`
    /// button (`0x52a121`–`0x52a1e7`).
    pub fn from_slope(slope: f32) -> Self {
        const EPS: f32 = 1e-6;
        if !slope.is_finite() {
            return Self::Medium;
        }
        if (slope - 0.4).abs() <= EPS {
            Self::Shallow
        } else if (slope - 0.6).abs() <= EPS {
            Self::Medium
        } else if slope < 0.1 {
            Self::Flat
        } else {
            Self::Steep
        }
    }
}

/// Isometric roof geometry styles supported by the Build Mode roof preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoofStyle {
    /// Native `Sims.exe` 4-way hipped roof rising symmetrically from all eaves.
    #[default]
    Hip,
    /// Peaked gable roof running along the footprint's longer axis.
    Gable,
    /// Steep outer mansard skirt with a shallow upper crown.
    Mansard,
    /// Flat parapet roof with raised perimeter trim.
    Flat,
}

impl RoofStyle {
    pub const ALL: [RoofStyle; 4] = [Self::Hip, Self::Gable, Self::Mansard, Self::Flat];
}

/// One decoded roof texture pattern from `GameData/Roofs/*.bmp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoofPattern {
    /// Stem name (e.g. `"r1_"`, `"SuperstarGoldRoof"`), matching `HOUS` roof
    /// strings and `0x6ceabc`.
    pub name: String,
    /// Original BMP filename (e.g. `"r1_.bmp"`).
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    /// Top-down straight RGBA bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

impl RoofPattern {
    /// Constructs a solid-color fallback pattern (useful in unit tests or when
    /// a custom install lacks a requested roof BMP).
    pub fn solid(name: impl Into<String>, rgb: [u8; 3]) -> Self {
        let name = name.into();
        let file_name = format!("{name}.bmp");
        let mut rgba = Vec::with_capacity(32 * 32 * 4);
        for _ in 0..(32 * 32) {
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        Self {
            name,
            file_name,
            width: 32,
            height: 32,
            rgba,
        }
    }

    /// Wraps and samples `(u, v)` texture coordinates from this roof pattern.
    #[inline]
    pub fn sample_rgb(&self, u: f32, v: f32) -> [u8; 3] {
        if self.width == 0
            || self.height == 0
            || self.rgba.len() < 4
            || !u.is_finite()
            || !v.is_finite()
        {
            return [128, 128, 128];
        }
        let u_wrap = u - u.floor();
        let v_wrap = v - v.floor();
        let tx = ((u_wrap * self.width as f32) as usize).min(self.width as usize - 1);
        let ty = ((v_wrap * self.height as f32) as usize).min(self.height as usize - 1);
        let Some(idx) = ty
            .checked_mul(self.width as usize)
            .and_then(|row| row.checked_add(tx))
            .and_then(|pixel| pixel.checked_mul(4))
        else {
            return [128, 128, 128];
        };
        if let Some(slice) = self.rgba.get(idx..idx + 3) {
            [slice[0], slice[1], slice[2]]
        } else {
            [128, 128, 128]
        }
    }
}

/// Complete Collection `GameData/Roofs/*.bmp` catalog (`0x4153c4`).
#[derive(Debug, Clone, Default)]
pub struct RoofCatalog {
    patterns: Vec<RoofPattern>,
    by_key: BTreeMap<String, usize>,
}

impl RoofCatalog {
    /// Loads every `*.bmp` roof texture from `install`'s `GameData/Roofs/`
    /// directory (`0x4153c4`).
    pub fn load(install: &Install) -> Result<Self> {
        let dir = install.file("GameData/Roofs")?;
        Self::from_dir(&dir)
    }

    /// Loads every `*.bmp` roof texture from `dir` in deterministic order
    /// (native base patterns `r1_`..`r4_` first, followed by remaining patterns
    /// sorted ASCII case-insensitively).
    pub fn from_dir(dir: &Path) -> Result<Self> {
        let paths = sorted_bmp_paths(dir)?;
        let mut patterns = Vec::with_capacity(paths.len());
        for path in paths {
            let bytes =
                std::fs::read(&path).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
            let image =
                bitmap::bmp(&bytes).map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| Error::new(format!("{}: non-UTF-8 filename", path.display())))?
                .to_owned();
            let name = strip_bmp_ext(&file_name).to_owned();
            patterns.push(RoofPattern {
                name,
                file_name,
                width: image.width,
                height: image.height,
                rgba: image.rgba,
            });
        }
        patterns.sort_by(|a, b| {
            let rank = |name: &str| match name.to_ascii_lowercase().as_str() {
                "r1_" => 0u8,
                "r2_" => 1,
                "r3_" => 2,
                "r4_" => 3,
                "gravel1" => 4,
                "tar1" => 5,
                _ => 6,
            };
            rank(&a.name)
                .cmp(&rank(&b.name))
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut by_key = BTreeMap::new();
        for (i, p) in patterns.iter().enumerate() {
            by_key.insert(p.name.to_ascii_lowercase(), i);
        }
        Ok(Self { patterns, by_key })
    }

    /// Looks up a roof pattern by stem or filename (case-insensitive, optional
    /// `.bmp` suffix).
    pub fn get(&self, name: &str) -> Option<&RoofPattern> {
        let key = strip_bmp_ext(name.trim()).to_ascii_lowercase();
        let &idx = self.by_key.get(&key)?;
        self.patterns.get(idx)
    }

    /// Returns `"r1_"` (`0x6ceabc`) if present, otherwise the first loaded
    /// pattern.
    pub fn default_pattern(&self) -> Option<&RoofPattern> {
        self.get(DEFAULT_ROOF_PATTERN)
            .or_else(|| self.patterns.first())
    }

    pub fn patterns(&self) -> &[RoofPattern] {
        &self.patterns
    }

    pub fn len(&self) -> usize {
        self.patterns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

#[allow(clippy::disallowed_methods)]
fn sorted_bmp_paths(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| Error::new(format!("{}: {e}", dir.display())))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::new(format!("{}: {e}", dir.display())))?;
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bmp"))
        {
            paths.push(path);
        }
    }
    paths.sort_by(|a, b| {
        let ka = a
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kb = b
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        ka.cmp(&kb).then_with(|| a.cmp(b))
    });
    Ok(paths)
}

pub(super) fn strip_bmp_ext(name: &str) -> &str {
    let bytes = name.as_bytes();
    if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".bmp") {
        // Trailing 4 bytes are ASCII (`.bmp`), so `len - 4` is always a UTF-8 char boundary.
        &name[..name.len() - 4]
    } else {
        name
    }
}

/// Configuration for rendering an isometric roof preview on a lot.
#[derive(Debug, Clone, PartialEq)]
pub struct RoofPreviewConfig {
    /// Roof pattern stem (e.g. `"r1_"`). Used by [`draw_roof_preview_from_catalog`].
    pub pattern_name: String,
    pub style: RoofStyle,
    pub pitch: RoofPitch,
    /// Optional custom pitch slope overriding [`RoofPreviewConfig::pitch`],
    /// clamped to `0.0..=2.0` (`0x56f0e9`).
    pub custom_slope: Option<f32>,
    /// Optional explicit storey level (`1` or `2`). When `None`, roofs are
    /// generated automatically above every enclosed storey (`1` and `2`).
    pub level: Option<i32>,
    /// The floor shown, when the roof is drawn by the house view. With
    /// `level` and `footprint` both `None`, only the roofs resting on
    /// floors `1..=top_level` are drawn: 1.91's roof pass
    /// (`0x4ad41b..0x4ad44c`) draws the house's roof layer `i + 1`
    /// (`0x478fd7(i)` → `0x56ea21`) for `i` in `0..` the view's floor
    /// (vtable `+0x38`, `0x4a6e0d`, view `+0x18`), so an upper storey's
    /// roof never hangs over the lower floor it is not drawn on. `None`
    /// draws every storey's roof.
    pub top_level: Option<i32>,
    /// Optional explicit tile footprint. When `None`, enclosed indoor rooms
    /// are detected automatically from `lot`.
    pub footprint: Option<Vec<[i32; 2]>>,
    /// Whether the roof is lit. The original's roof meshes are lit only at
    /// High Character Detail: the setter gives the roof mesh factory's
    /// meshes (`[0x6f62cc]`, `0x56f28c` → `0x570be2`) detail 2 at High
    /// and 0 at Medium and Low (`0x4e6136` to `0x4e614b`), and a mesh at 0
    /// draws its texture unlit (`0x5d3588`). Unlit, every triangle takes
    /// shade 1: the pattern's own colours.
    pub lit: bool,
}

impl Default for RoofPreviewConfig {
    fn default() -> Self {
        Self {
            pattern_name: DEFAULT_ROOF_PATTERN.to_owned(),
            style: RoofStyle::Hip,
            pitch: RoofPitch::Medium,
            custom_slope: None,
            level: None,
            top_level: None,
            footprint: None,
            lit: true,
        }
    }
}

impl RoofPreviewConfig {
    /// Effective slope multiplier (`0.0..=2.0`), respecting `RoofStyle::Flat`.
    pub fn effective_slope(&self) -> f32 {
        if self.style == RoofStyle::Flat {
            0.0
        } else {
            match self.custom_slope {
                Some(s) => RoofPitch::clamp_slope(s),
                None => self.pitch.slope(),
            }
        }
    }
}

/// Statistics returned by [`draw_roof_preview`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoofStats {
    pub footprint_tiles: usize,
    pub triangles_drawn: usize,
    pub pixels_written: usize,
}

/// Detects enclosed indoor tiles eligible for roofing on level 1 and level 2,
/// including diagonally split tiles (`Lot::halves`) that hold an indoor half.
///
/// Level-1 tiles covered by a level-2 enclosed tile (or level-2 floor) are
/// excluded from the level-1 roof footprint so multi-storey houses do not draw
/// a redundant roof through the second storey.
pub fn detect_roof_footprints(lot: &Lot) -> [Vec<[i32; 2]>; 2] {
    let mut level2_set = BTreeSet::new();
    let mut level1_set = BTreeSet::new();

    for level_idx in [1usize, 0usize] {
        let level = &lot.levels[level_idx];
        for x in 1..lot.size.saturating_sub(1) {
            for y in 1..lot.size.saturating_sub(1) {
                let cell = Lot::cell(x, y);
                let is_indoor = if let Some(rooms) = &level.rooms {
                    let room = rooms[cell];
                    if room >= 0 {
                        !lot.outdoor_rooms.contains(&room)
                    } else if room == sims_sim::rooms::NO_ROOM {
                        lot.halves
                            .get(&[level_idx as u8 + 1, x as u8, y as u8])
                            .is_some_and(|halves| {
                                halves
                                    .iter()
                                    .any(|&(_, r)| r >= 0 && !lot.outdoor_rooms.contains(&r))
                            })
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !is_indoor {
                    continue;
                }
                let tile = [x as i32, y as i32];
                if level_idx == 1 {
                    level2_set.insert(tile);
                } else if !level2_set.contains(&tile) && lot.levels[1].floors[cell] == 0 {
                    level1_set.insert(tile);
                }
            }
        }
    }

    [
        level1_set.into_iter().collect(),
        level2_set.into_iter().collect(),
    ]
}

/// Renders an isometric roof preview onto `canvas` using `pattern` and `config`,
/// matching `Sims.exe`'s roof pitch scale (`TILE_WORLD_UNITS = 3.0`, half-tile
/// sub-grid `0.5`) and house camera depth space ([`Depth::point`]).
pub fn draw_roof_preview(
    lot: &Lot,
    camera: &Camera,
    pattern: &RoofPattern,
    config: &RoofPreviewConfig,
    canvas: &mut Canvas,
) -> RoofStats {
    let depth = Depth::new(camera);
    let slope = config.effective_slope();
    let sun = roof_sun_direction(lot.time_of_day);
    let brightest = lot.brightest();
    let mut stats = RoofStats::default();

    let layers: Vec<(i32, Vec<[i32; 2]>)> = if let Some(explicit) = &config.footprint {
        let level = config.level.unwrap_or(1).clamp(1, 2);
        vec![(level, explicit.clone())]
    } else {
        let [l1, l2] = detect_roof_footprints(lot);
        match config.level {
            Some(1) => vec![(1, l1)],
            Some(2) => vec![(2, l2)],
            _ => {
                let top = config.top_level.map_or(2, |top| top.clamp(1, 2));
                [(1, l1), (2, l2)]
                    .into_iter()
                    .filter(|&(base_level, _)| base_level <= top)
                    .collect()
            }
        }
    };

    for (base_level, tiles) in layers {
        if tiles.is_empty() {
            continue;
        }
        let tile_set: BTreeSet<[i32; 2]> = tiles
            .into_iter()
            .filter(|&[x, y]| lot.contains(x, y))
            .collect();
        if tile_set.is_empty() {
            continue;
        }
        stats.footprint_tiles += tile_set.len();
        draw_roof_layer(
            lot,
            camera,
            &depth,
            pattern,
            config.style,
            slope,
            base_level,
            &tile_set,
            sun,
            config.lit.then_some(brightest),
            canvas,
            &mut stats,
        );
    }

    stats
}

/// Convenience wrapper looking up `config.pattern_name` in `catalog` (falling
/// back to [`RoofCatalog::default_pattern`]).
pub fn draw_roof_preview_from_catalog(
    lot: &Lot,
    camera: &Camera,
    catalog: &RoofCatalog,
    config: &RoofPreviewConfig,
    canvas: &mut Canvas,
) -> Result<RoofStats> {
    let pattern = catalog
        .get(&config.pattern_name)
        .or_else(|| catalog.default_pattern())
        .ok_or_else(|| Error::new("roof catalog is empty"))?;
    Ok(draw_roof_preview(lot, camera, pattern, config, canvas))
}

/// Ensures `light::brightest` remains linked/accessible for callers inspecting
/// roof daylight modulation.
pub fn roof_daylight_cap(time_of_day: i16) -> f32 {
    light::brightest(time_of_day)
}
