//! Procedural floor and wall surfaces: the `.flr` / `.wll` manifest, patterns and IFF compilers.

use super::*;

/// Procedural surface pattern kind for clean-room floor tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorPattern {
    Plank,
    Tile,
    Carpet,
    Checker,
}

/// Procedural surface pattern kind for clean-room wall coverings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallPattern {
    Plaster,
    Brick,
    Tile,
    Panel,
}

/// Specification for one clean-room floor tile (`.flr`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorSurfaceSpec {
    pub file_name: String,
    pub saved_id: u16,
    pub name: String,
    pub price: u16,
    pub description: String,
    pub pattern: FloorPattern,
    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
}

/// Specification for one clean-room wall covering (`.wll`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallSurfaceSpec {
    pub file_name: String,
    pub saved_id: u16,
    pub name: String,
    pub price: u16,
    pub description: String,
    pub pattern: WallPattern,
    pub primary_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
}

/// Parsed `surfaces.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfacesManifest {
    pub floors: Vec<FloorSurfaceSpec>,
    pub walls: Vec<WallSurfaceSpec>,
}

/// Compiled procedural `.flr` and `.wll` IFF files.
#[derive(Debug, Clone)]
pub struct CompiledSurfaces {
    pub floors: BTreeMap<String, Vec<u8>>,
    pub walls: BTreeMap<String, Vec<u8>>,
    pub floor_specs: Vec<FloorSurfaceSpec>,
    pub wall_specs: Vec<WallSurfaceSpec>,
}

impl SurfacesManifest {
    /// Parses `open-pack/surfaces.toml`.
    pub fn parse(source: &str) -> Result<Self> {
        let root = parse_toml(source)?;
        let mut floors = Vec::new();
        let mut walls = Vec::new();

        for (key, value) in &root {
            match (key.as_str(), value) {
                ("floor", TomlValue::Array(arr)) => {
                    for item in arr {
                        let TomlValue::Table(t) = item else {
                            return Err(Error::new("[[floor]] entries must be tables"));
                        };
                        let file_name = req_str(t, "file")?;
                        validate_surface_filename(&file_name, ".flr")?;
                        let saved_id = req_u16(t, "id")?;
                        if saved_id < 30 || saved_id == 255 || saved_id == u16::MAX {
                            return Err(Error::new(format!(
                                "[[floor]] id {saved_id} must be a valid plug-in floor key (>= 30, != 255, != 65535)"
                            )));
                        }
                        let name = req_str(t, "name")?;
                        let price = opt_u16(t, "price")?.unwrap_or(10);
                        let description = opt_str(t, "description").unwrap_or_default();
                        let pattern = match opt_str(t, "pattern").as_deref() {
                            Some("plank") | None => FloorPattern::Plank,
                            Some("tile") => FloorPattern::Tile,
                            Some("carpet") => FloorPattern::Carpet,
                            Some("checker") => FloorPattern::Checker,
                            Some(other) => {
                                return Err(Error::new(format!(
                                    "unknown [[floor]].pattern '{other}'"
                                )));
                            }
                        };
                        let primary_rgb = req_rgb(t, "primary_rgb")?;
                        let accent_rgb = req_rgb(t, "accent_rgb")?;
                        floors.push(FloorSurfaceSpec {
                            file_name,
                            saved_id,
                            name,
                            price,
                            description,
                            pattern,
                            primary_rgb,
                            accent_rgb,
                        });
                    }
                }
                ("wall", TomlValue::Array(arr)) => {
                    for item in arr {
                        let TomlValue::Table(t) = item else {
                            return Err(Error::new("[[wall]] entries must be tables"));
                        };
                        let file_name = req_str(t, "file")?;
                        validate_surface_filename(&file_name, ".wll")?;
                        let saved_id = req_u16(t, "id")?;
                        if saved_id < 31 || (248..=255).contains(&saved_id) || saved_id == u16::MAX
                        {
                            return Err(Error::new(format!(
                                "[[wall]] id {saved_id} must be a valid plug-in wall key (>= 31, not 248..=255 or 65535)"
                            )));
                        }
                        let name = req_str(t, "name")?;
                        let price = opt_u16(t, "price")?.unwrap_or(10);
                        let description = opt_str(t, "description").unwrap_or_default();
                        let pattern = match opt_str(t, "pattern").as_deref() {
                            Some("plaster") | None => WallPattern::Plaster,
                            Some("brick") => WallPattern::Brick,
                            Some("tile") => WallPattern::Tile,
                            Some("panel") => WallPattern::Panel,
                            Some(other) => {
                                return Err(Error::new(format!(
                                    "unknown [[wall]].pattern '{other}'"
                                )));
                            }
                        };
                        let primary_rgb = req_rgb(t, "primary_rgb")?;
                        let accent_rgb = req_rgb(t, "accent_rgb")?;
                        walls.push(WallSurfaceSpec {
                            file_name,
                            saved_id,
                            name,
                            price,
                            description,
                            pattern,
                            primary_rgb,
                            accent_rgb,
                        });
                    }
                }
                (other, _) => {
                    return Err(Error::new(format!(
                        "unknown section '{other}' in surfaces.toml"
                    )));
                }
            }
        }

        Ok(Self { floors, walls })
    }
}

/// Compiles all `.flr` and `.wll` surface files from a [`SurfacesManifest`].
pub fn compile_surfaces(manifest: &SurfacesManifest) -> Result<CompiledSurfaces> {
    let mut floors = BTreeMap::new();
    let mut seen_floor_lower = std::collections::BTreeSet::new();
    let mut seen_floor_ids = std::collections::BTreeSet::new();
    let mut walls = BTreeMap::new();
    let mut seen_wall_lower = std::collections::BTreeSet::new();
    let mut seen_wall_ids = std::collections::BTreeSet::new();
    for spec in &manifest.floors {
        if !seen_floor_lower.insert(spec.file_name.to_ascii_lowercase()) {
            return Err(Error::new(format!(
                "duplicate/case-colliding floor file '{}'",
                spec.file_name
            )));
        }
        if !seen_floor_ids.insert(spec.saved_id) {
            return Err(Error::new(format!(
                "duplicate floor saved id {}",
                spec.saved_id
            )));
        }
        let bytes = compile_floor_iff(spec)?;
        floors.insert(spec.file_name.clone(), bytes);
    }
    for spec in &manifest.walls {
        if !seen_wall_lower.insert(spec.file_name.to_ascii_lowercase()) {
            return Err(Error::new(format!(
                "duplicate/case-colliding wall file '{}'",
                spec.file_name
            )));
        }
        if !seen_wall_ids.insert(spec.saved_id) {
            return Err(Error::new(format!(
                "duplicate wall saved id {}",
                spec.saved_id
            )));
        }
        let bytes = compile_wall_iff(spec)?;
        walls.insert(spec.file_name.clone(), bytes);
    }
    Ok(CompiledSurfaces {
        floors,
        walls,
        floor_specs: manifest.floors.clone(),
        wall_specs: manifest.walls.clone(),
    })
}

/// Compiles a single clean-room `.flr` IFF file with `STR# 0`, `PALT 1`, and
/// 3 zoom-level `SPR2` chunks (`1` far, `257` mid, `513` near).
pub fn compile_floor_iff(spec: &FloorSurfaceSpec) -> Result<Vec<u8>> {
    let mut palette = SurfacePalette::new();
    let base = palette.intern(spec.primary_rgb);
    let light = palette.intern(shade_rgb(spec.primary_rgb, 112, 100));
    let dark = palette.intern(shade_rgb(spec.primary_rgb, 84, 100));
    let accent = palette.intern(spec.accent_rgb);

    let mut chunks = Vec::new();
    let str0 = StringTableChunk::new(
        *b"STR#",
        0,
        "Floor Info",
        StringFormat::Localized,
        vec![
            StringEntry::english(&spec.name),
            StringEntry::english(spec.price.to_string()),
            StringEntry::english(&spec.description),
        ],
    );
    chunks.push(ChunkData {
        tag: *b"STR#",
        id: 0,
        flags: IFF_CONVERTED_FLAG,
        label: str0.label.clone(),
        data: encode_string_table(&str0)?,
    });

    let palt = PaltChunk {
        id: 1,
        label: format!("{} Palette", spec.name),
        colors: palette.colors,
    };
    chunks.push(ChunkData {
        tag: *b"PALT",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: palt.label.clone(),
        data: encode_palt(&palt)?,
    });

    // Zoom 0 (far: 32x16), Zoom 1 (mid: 64x32), Zoom 2 (near: 128x64) -> SPR2 IDs 1, 257, 513.
    for (zoom_idx, (w, h)) in [(32u16, 16u16), (64, 32), (128, 64)]
        .into_iter()
        .enumerate()
    {
        let sprite_id = 1u16 + (zoom_idx as u16) * 256;
        let width = usize::from(w);
        let height = usize::from(h);
        let hw = width / 2;
        let hh = height / 2;
        let mut pixels = vec![
            Spr2Pixel {
                color: 0,
                depth: 255,
                alpha: 0,
            };
            width * height
        ];
        for y in 0..height {
            let dy = if y < hh { hh - 1 - y } else { y - hh };
            for x in 0..width {
                let dx = if x < hw { hw - 1 - x } else { x - hw };
                // Isometric diamond mask: dx / hw + dy / hh < 1.
                if dx * hh + dy * hw < hw * hh {
                    let color = match spec.pattern {
                        FloorPattern::Plank => {
                            let band = (x + y * 2) / (4 << zoom_idx).max(2);
                            if (x + y * 2) % (4 << zoom_idx).max(2) == 0 {
                                accent
                            } else if band.is_multiple_of(2) {
                                base
                            } else {
                                light
                            }
                        }
                        FloorPattern::Tile => {
                            let step = (4 << zoom_idx).max(4);
                            if x.is_multiple_of(step) || y.is_multiple_of(step / 2) {
                                accent
                            } else {
                                base
                            }
                        }
                        FloorPattern::Carpet => {
                            if (x + y).is_multiple_of(2) {
                                base
                            } else if (x * 3 + y * 5).is_multiple_of(7) {
                                accent
                            } else {
                                dark
                            }
                        }
                        FloorPattern::Checker => {
                            let cell = (4 << zoom_idx).max(4);
                            if ((x / cell) + (y / (cell / 2))).is_multiple_of(2) {
                                base
                            } else {
                                accent
                            }
                        }
                    };
                    pixels[y * width + x] = Spr2Pixel {
                        color,
                        depth: 200,
                        alpha: 31,
                    };
                }
            }
        }
        let spr2 = Spr2Chunk {
            id: sprite_id,
            label: format!("{} Z{}", spec.name, zoom_idx),
            version: 1001,
            default_palette: 1,
            frames: vec![Spr2Frame {
                width: w,
                height: h,
                flags: 0x07,
                palette_id: 1,
                transparent_index: 0,
                x: 0,
                y: 0,
                pixels,
            }],
        };
        chunks.push(ChunkData {
            tag: *b"SPR2",
            id: sprite_id,
            flags: IFF_CONVERTED_FLAG,
            label: spr2.label.clone(),
            data: encode_spr2(&spr2)?,
        });
    }

    encode_iff_with_rsmp(&chunks)
}

/// Compiles a single clean-room `.wll` IFF file with `STR# 0`, `PALT 1`, and
/// 3 zoom-level legacy `SPR#` chunks (`1` far, `257` mid, `513` near), each
/// containing 4 projection frames matching `sims-render`.
pub fn compile_wall_iff(spec: &WallSurfaceSpec) -> Result<Vec<u8>> {
    let mut palette = SurfacePalette::new();
    let base = palette.intern(spec.primary_rgb);
    let light = palette.intern(shade_rgb(spec.primary_rgb, 110, 100));
    let dark = palette.intern(shade_rgb(spec.primary_rgb, 80, 100));
    let accent = palette.intern(spec.accent_rgb);

    let mut chunks = Vec::new();
    let str0 = StringTableChunk::new(
        *b"STR#",
        0,
        "Wall Info",
        StringFormat::Localized,
        vec![
            StringEntry::english(&spec.name),
            StringEntry::english(spec.price.to_string()),
            StringEntry::english(&spec.description),
        ],
    );
    chunks.push(ChunkData {
        tag: *b"STR#",
        id: 0,
        flags: IFF_CONVERTED_FLAG,
        label: str0.label.clone(),
        data: encode_string_table(&str0)?,
    });

    let palt = PaltChunk {
        id: 1,
        label: format!("{} Palette", spec.name),
        colors: palette.colors,
    };
    chunks.push(ChunkData {
        tag: *b"PALT",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: palt.label.clone(),
        data: encode_palt(&palt)?,
    });

    // Zoom 0 (far: 16x48), Zoom 1 (mid: 32x96), Zoom 2 (near: 64x192) -> SPR# IDs 1, 257, 513.
    for (zoom_idx, (w, h)) in [(16u16, 48u16), (32, 96), (64, 192)]
        .into_iter()
        .enumerate()
    {
        let sprite_id = 1u16 + (zoom_idx as u16) * 256;
        let width = usize::from(w);
        let height = usize::from(h);
        let mut frames = Vec::with_capacity(4);
        for side in 0..4usize {
            let mut pixels = vec![None; width * height];
            let side_shade = if side % 2 == 0 { base } else { dark };
            for y in 0..height {
                for x in 0..width {
                    let c = match spec.pattern {
                        WallPattern::Plaster => {
                            if y >= height - (3 << zoom_idx).min(height) {
                                accent
                            } else if (x + y).is_multiple_of(5) {
                                light
                            } else {
                                side_shade
                            }
                        }
                        WallPattern::Brick => {
                            let row_h = (3 << zoom_idx).max(3);
                            let col_w = (6 << zoom_idx).max(6);
                            let r = y / row_h;
                            let offset = if r.is_multiple_of(2) { 0 } else { col_w / 2 };
                            if y.is_multiple_of(row_h) || (x + offset).is_multiple_of(col_w) {
                                accent
                            } else {
                                side_shade
                            }
                        }
                        WallPattern::Tile => {
                            let step = (4 << zoom_idx).max(4);
                            if x.is_multiple_of(step) || y.is_multiple_of(step) {
                                accent
                            } else if y < height / 2 {
                                light
                            } else {
                                side_shade
                            }
                        }
                        WallPattern::Panel => {
                            let step = (4 << zoom_idx).max(4);
                            if y == height / 2 || y >= height - (2 << zoom_idx) {
                                accent
                            } else if x.is_multiple_of(step) {
                                dark
                            } else {
                                side_shade
                            }
                        }
                    };
                    pixels[y * width + x] = Some(c);
                }
            }
            frames.push(LegacySprFrame {
                x: 0,
                y: 0,
                width: w,
                height: h,
                flags: 0,
                pixels,
            });
        }
        let spr = LegacySprChunk {
            id: sprite_id,
            label: format!("{} Z{}", spec.name, zoom_idx),
            version: 503,
            default_palette: 1,
            big_endian: false,
            frames,
        };
        chunks.push(ChunkData {
            tag: *b"SPR#",
            id: sprite_id,
            flags: IFF_CONVERTED_FLAG,
            label: spr.label.clone(),
            data: encode_legacy_spr(&spr)?,
        });
    }

    encode_iff_with_rsmp(&chunks)
}

struct SurfacePalette {
    colors: Vec<[u8; 3]>,
    index: BTreeMap<[u8; 3], u8>,
}

impl SurfacePalette {
    fn new() -> Self {
        let mut index = BTreeMap::new();
        index.insert([0, 0, 0], 0);
        Self {
            colors: vec![[0, 0, 0]],
            index,
        }
    }

    fn intern(&mut self, rgb: [u8; 3]) -> u8 {
        if let Some(&idx) = self.index.get(&rgb) {
            return idx;
        }
        let idx = self.colors.len().min(255) as u8;
        if self.colors.len() < 256 {
            self.colors.push(rgb);
            self.index.insert(rgb, idx);
        }
        idx
    }
}

fn shade_rgb(rgb: [u8; 3], num: u16, den: u16) -> [u8; 3] {
    [
        ((u16::from(rgb[0]) * num / den).min(255)) as u8,
        ((u16::from(rgb[1]) * num / den).min(255)) as u8,
        ((u16::from(rgb[2]) * num / den).min(255)) as u8,
    ]
}
