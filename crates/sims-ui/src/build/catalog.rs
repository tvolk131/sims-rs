//! The Build Mode catalog: loading items, subtools, roof patterns, tables
//! and tool tips.

use super::*;

/// One entry in the Build Mode catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildCatalogItem {
    pub id: BuildItemId,
    pub tool: BuildTool,
    pub price: i32,
    pub name: String,
    pub description: String,
    /// Native sort order override for built-in Wall/Fence tools (`0x501c80`).
    sort_rank: i32,
    raw_name: Vec<u8>,
}

/// Complete Build Mode catalog: walls/fences, floors, wallpapers, doors,
/// windows, stairs, fireplaces, plants, terrain subtools, water/pool subtools,
/// roof patterns/pitches, and tool tooltips.
#[derive(Debug, Clone, Default)]
pub struct BuildCatalog {
    items: Vec<BuildCatalogItem>,
    tool_tips: Vec<String>,
    pub(super) terrain_subtools: Vec<TerrainSubtoolEntry>,
    pub(super) water_subtools: Vec<WaterSubtoolEntry>,
    pub(super) roof_patterns: Vec<RoofPatternEntry>,
    /// Price lookup tables for `sims_vm::BuildPrices`.
    pub style_prices: BTreeMap<u16, i32>,
    pub floor_prices: BTreeMap<u16, i32>,
    pub wall_prices: BTreeMap<u16, i32>,
}

impl BuildCatalog {
    /// Builds the full Build Mode catalog from `install`, `index`, `catalog`,
    /// built-in floor/wall IDs, and plug-in `.flr`/`.wll` maps.
    pub fn load(
        install: &Install,
        index: &Index,
        catalog: &Catalog,
        builtin_floors: &[u16],
        builtin_walls: &[u16],
        floor_plugins: &BTreeMap<u16, SurfacePlugin>,
        wall_plugins: &BTreeMap<u16, SurfacePlugin>,
    ) -> Self {
        let build_tables = load_build_tables(install);
        let tool_tips = load_tool_tips(install);
        let mut items = Vec::new();
        let mut style_prices = BTreeMap::new();
        let mut floor_prices = BTreeMap::new();
        let mut wall_prices = BTreeMap::new();

        let str_triplet =
            |table_id: u16, entry_1based: usize| -> Option<(i32, String, Vec<u8>, String)> {
                let table = build_tables.get(&table_id)?;
                let base = entry_1based.checked_sub(1)? * 3;
                let p_entry = table.entry(base, US_ENGLISH)?;
                let price = atoi(&p_entry.raw_text);
                let name_entry = table.entry(base + 1, US_ENGLISH);
                let name = name_entry.map(|e| e.text.clone()).unwrap_or_default();
                let raw_name = name_entry.map(|e| e.raw_text.clone()).unwrap_or_default();
                let desc = table
                    .entry(base + 2, US_ENGLISH)
                    .map(|e| e.text.clone())
                    .unwrap_or_default();
                Some((price, name, raw_name, desc))
            };

        // 1. Built-in Wall & Fence styles (`STR# 129`, `0x4cd464`..`0x4cd608`).
        for (rank, &(style_id, entry_idx, _pat, fallback_price, fallback_name)) in
            BUILTIN_WALL_STYLES.iter().enumerate()
        {
            let (price, name, raw_name, description) = str_triplet(STR_WALLS, entry_idx)
                .unwrap_or_else(|| {
                    (
                        fallback_price,
                        fallback_name.to_owned(),
                        fallback_name.as_bytes().to_vec(),
                        String::new(),
                    )
                });
            style_prices.insert(style_id, price);
            items.push(BuildCatalogItem {
                id: BuildItemId::WallStyle(style_id),
                tool: BuildTool::Wall,
                price,
                name,
                description,
                sort_rank: rank as i32 - 1024,
                raw_name,
            });
        }
        // Wall style 22/23 (doors/windows cut-outs) inherit standard wall price.
        let std_price = style_prices.get(&1).copied().unwrap_or(70);
        style_prices.insert(22, std_price);
        style_prices.insert(23, std_price);

        // 2. Built-in & Plug-in Floors (`STR# 130` & `STR# 134`).
        let (def_floor_price, def_floor_name, def_floor_raw, def_floor_desc) =
            str_triplet(STR_PLUGIN_FLOOR, 1).unwrap_or_else(|| {
                (
                    20,
                    "User Created Floor".to_owned(),
                    b"User Created Floor".to_vec(),
                    String::new(),
                )
            });
        let mut floor_items = Vec::new();
        for &key in builtin_floors {
            // Native road/sidewalk built-in tiles (`9..=13`) are excluded from
            // the player Build catalog (`0x4a140b`).
            if (9..=13).contains(&key) {
                continue;
            }
            if let Some((price, name, raw_name, description)) =
                str_triplet(STR_FLOORS, usize::from(key))
            {
                if name.is_empty() {
                    continue;
                }
                floor_prices.insert(key, price);
                floor_items.push(BuildCatalogItem {
                    id: BuildItemId::Floor(key),
                    tool: BuildTool::Floor,
                    price,
                    name,
                    description,
                    sort_rank: 0,
                    raw_name,
                });
            }
        }
        for (&key, plugin) in floor_plugins {
            let price = plugin.price.unwrap_or(def_floor_price);
            let name = plugin
                .name
                .clone()
                .unwrap_or_else(|| def_floor_name.clone());
            let raw_name = plugin
                .raw_name
                .clone()
                .unwrap_or_else(|| def_floor_raw.clone());
            let description = plugin
                .description
                .clone()
                .unwrap_or_else(|| def_floor_desc.clone());
            floor_prices.insert(key, price);
            floor_items.push(BuildCatalogItem {
                id: BuildItemId::Floor(key),
                tool: BuildTool::Floor,
                price,
                name,
                description,
                sort_rank: 0,
                raw_name,
            });
        }
        floor_items.sort_by(|a, b| {
            a.price
                .cmp(&b.price)
                .then_with(|| a.raw_name.cmp(&b.raw_name))
                .then_with(|| a.id.cmp(&b.id))
        });
        items.extend(floor_items);

        // 3. Built-in & Plug-in Wallpapers (`STR# 131` & `STR# 135`).
        let (def_wall_price, def_wall_name, def_wall_raw, def_wall_desc) =
            str_triplet(STR_PLUGIN_WALL, 1).unwrap_or_else(|| {
                (
                    5,
                    "User Created Wallpaper".to_owned(),
                    b"User Created Wallpaper".to_vec(),
                    String::new(),
                )
            });
        let mut wall_items = Vec::new();
        for &key in builtin_walls {
            if let Some((price, name, raw_name, description)) =
                str_triplet(STR_WALLPAPERS, usize::from(key))
            {
                if name.is_empty() {
                    continue;
                }
                wall_prices.insert(key, price);
                wall_items.push(BuildCatalogItem {
                    id: BuildItemId::Wallpaper(key),
                    tool: BuildTool::Wallpaper,
                    price,
                    name,
                    description,
                    sort_rank: 0,
                    raw_name,
                });
            }
        }
        for (&key, plugin) in wall_plugins {
            // Skip fence pattern range `248..=255` (`0x4c5be8`).
            if (248..=255).contains(&key) {
                continue;
            }
            let price = plugin.price.unwrap_or(def_wall_price);
            let name = plugin.name.clone().unwrap_or_else(|| def_wall_name.clone());
            let raw_name = plugin
                .raw_name
                .clone()
                .unwrap_or_else(|| def_wall_raw.clone());
            let description = plugin
                .description
                .clone()
                .unwrap_or_else(|| def_wall_desc.clone());
            wall_prices.insert(key, price);
            wall_items.push(BuildCatalogItem {
                id: BuildItemId::Wallpaper(key),
                tool: BuildTool::Wallpaper,
                price,
                name,
                description,
                sort_rank: 0,
                raw_name,
            });
        }
        wall_items.sort_by(|a, b| {
            a.price
                .cmp(&b.price)
                .then_with(|| a.raw_name.cmp(&b.raw_name))
                .then_with(|| a.id.cmp(&b.id))
        });
        items.extend(wall_items);

        // 4. Build Mode Catalog Objects (Doors, Windows, Columns, Stairs,
        // Fireplaces, Plants, Pool objects — `0x4cbb08`..`0x4cbb58`).
        let mut by_resource: BTreeMap<usize, Vec<(u32, u16)>> = BTreeMap::new();
        for object in &catalog.objects {
            by_resource
                .entry(object.resource)
                .or_default()
                .push((object.guid, object.chunk));
        }
        let mut obj_items = Vec::new();
        for (resource_idx, entries) in by_resource {
            let Some(resource) = index.resources.get(resource_idx) else {
                continue;
            };
            let Ok(bytes) = resource.read() else {
                continue;
            };
            let Ok(iff) = Iff::parse(bytes) else {
                continue;
            };
            for (guid, chunk_id) in entries {
                let Some(chunk) = iff.get(b"OBJD", chunk_id) else {
                    continue;
                };
                let data = iff.data(chunk);
                let master = read_i16(data, OBJD_MASTER);
                let sub_index = read_i16(data, OBJD_SUB_INDEX);
                if master != 0 && sub_index != -1 {
                    continue;
                }
                if read_i16(data, OBJD_TYPE) == PERSON_TYPE {
                    continue;
                }
                // OBJD `+0x20` (word 16, after the GUID) is the "disabled"
                // flag. `Shutters.iff` ($1, no thumbnail) sets it and the
                // 1.91 Windows catalog omits it (oracle `build-windows.png`).
                if read_i16(data, OBJD_DISABLED) != 0 {
                    continue;
                }
                let build_type = read_i16(data, OBJD_BUILD_TYPE);
                let Some(tool) = tool_for_build_mode_type(build_type) else {
                    continue;
                };
                let graphics = read_i16(data, OBJD_GRAPHICS);
                let ttab = read_i16(data, OBJD_TTAB);
                if master == 0 && graphics == 0 && ttab <= 0 {
                    continue;
                }
                let ctss_id = read_i16(data, OBJD_CTSS);
                let (mut name, description, mut raw_name) = read_ctss(&iff, ctss_id);
                if name.is_empty() && !chunk.label.is_empty() {
                    name = chunk.label.clone();
                    raw_name = chunk.label.as_bytes().to_vec();
                }
                let price = i32::from(read_i16(data, OBJD_PRICE));
                obj_items.push(BuildCatalogItem {
                    id: BuildItemId::Object(guid),
                    tool,
                    price,
                    name,
                    description,
                    sort_rank: 0,
                    raw_name,
                });
            }
        }
        obj_items.sort_by(|a, b| {
            a.price
                .cmp(&b.price)
                .then_with(|| a.raw_name.cmp(&b.raw_name))
                .then_with(|| a.id.cmp(&b.id))
        });
        items.extend(obj_items);

        // 5. Terrain subtools (`STR# 128`: Raise, Lower, Level, Grass).
        let terrain_subtools: Vec<TerrainSubtoolEntry> = TerrainSubtool::ALL
            .into_iter()
            .map(|subtool| {
                let (price, name, _raw, description) =
                    str_triplet(STR_TERRAIN, subtool.str_entry()).unwrap_or_else(|| {
                        (
                            1,
                            subtool.fallback_name().to_owned(),
                            subtool.fallback_name().as_bytes().to_vec(),
                            String::new(),
                        )
                    });
                TerrainSubtoolEntry {
                    subtool,
                    resource_id: subtool.resource_id(),
                    price,
                    name,
                    description,
                }
            })
            .collect();

        // 6. Water & Swimming Pool subtools (`STR# 133`: Pool Tool, Water Tool).
        let water_subtools: Vec<WaterSubtoolEntry> = WaterSubtool::ALL
            .into_iter()
            .map(|subtool| {
                let (price, name, _raw, description) = str_triplet(STR_POOL, subtool.str_entry())
                    .unwrap_or_else(|| {
                        (
                            subtool.fallback_price(),
                            subtool.fallback_name().to_owned(),
                            subtool.fallback_name().as_bytes().to_vec(),
                            String::new(),
                        )
                    });
                WaterSubtoolEntry {
                    subtool,
                    resource_id: subtool.resource_id(),
                    price,
                    name,
                    description,
                }
            })
            .collect();

        // 7. Roof patterns (`GameData/Roofs/*.bmp`).
        let roof_patterns = load_roof_patterns(install);

        Self {
            items,
            tool_tips,
            terrain_subtools,
            water_subtools,
            roof_patterns,
            style_prices,
            floor_prices,
            wall_prices,
        }
    }

    /// Terrain subtool entries (`Raise`, `Lower`, `Level`, `Grass`) loaded from
    /// `GameData/Build.iff STR# 128`.
    pub fn terrain_subtools(&self) -> &[TerrainSubtoolEntry] {
        &self.terrain_subtools
    }

    /// Water & Swimming Pool subtool entries (`Pool Tool`, `Water Tool`) loaded
    /// from `GameData/Build.iff STR# 133`.
    pub fn water_subtools(&self) -> &[WaterSubtoolEntry] {
        &self.water_subtools
    }

    /// Enumerated roof patterns from `GameData/Roofs/*.bmp`.
    pub fn roof_patterns(&self) -> &[RoofPatternEntry] {
        &self.roof_patterns
    }

    /// Looks up a roof pattern entry by zero-based index.
    pub fn roof_pattern(&self, index: usize) -> Option<&RoofPatternEntry> {
        self.roof_patterns.get(index)
    }

    /// Finds a roof pattern index by texture stem (case-insensitive, optional `.bmp`).
    pub fn roof_pattern_index(&self, stem: &str) -> Option<usize> {
        let trimmed = stem.trim();
        let bytes = trimmed.as_bytes();
        let needle = if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".bmp") {
            &trimmed[..trimmed.len() - 4]
        } else {
            trimmed
        };
        self.roof_patterns
            .iter()
            .position(|r| r.stem.eq_ignore_ascii_case(needle))
    }

    /// Price of a Terrain subtool (`GameData/Build.iff STR# 128`, default `$1`).
    pub fn terrain_price(&self, subtool: TerrainSubtool) -> i32 {
        self.terrain_subtools
            .iter()
            .find(|e| e.subtool == subtool)
            .map(|e| e.price)
            .unwrap_or(1)
    }

    /// Price per tile of the Swimming Pool tool (`STR# 133[1]`, default `$75`).
    pub fn pool_price(&self) -> i32 {
        self.water_subtools
            .iter()
            .find(|e| e.subtool == WaterSubtool::Pool)
            .map(|e| e.price)
            .unwrap_or(75)
    }

    /// Price per tile of the Pond/Water tool (`STR# 133[2]`, default `$15`).
    pub fn water_price(&self) -> i32 {
        self.water_subtools
            .iter()
            .find(|e| e.subtool == WaterSubtool::Water)
            .map(|e| e.price)
            .unwrap_or(15)
    }

    /// Creates a synthetic catalog populated with roof patterns (and default
    /// Terrain/Water subtools) for unit tests without a full game install.
    pub fn with_roof_patterns(mut self, stems: &[&str]) -> Self {
        self.roof_patterns = stems
            .iter()
            .enumerate()
            .map(|(index, &stem)| RoofPatternEntry {
                index,
                stem: stem.to_owned(),
                name: format_roof_name(stem),
                path: PathBuf::from(format!("GameData/Roofs/{stem}.bmp")),
                swatch: None,
            })
            .collect();
        self.ensure_default_subtools();
        self
    }

    fn ensure_default_subtools(&mut self) {
        if self.terrain_subtools.is_empty() {
            self.terrain_subtools = TerrainSubtool::ALL
                .into_iter()
                .map(|subtool| TerrainSubtoolEntry {
                    subtool,
                    resource_id: subtool.resource_id(),
                    price: 1,
                    name: subtool.fallback_name().to_owned(),
                    description: String::new(),
                })
                .collect();
        }
        if self.water_subtools.is_empty() {
            self.water_subtools = WaterSubtool::ALL
                .into_iter()
                .map(|subtool| WaterSubtoolEntry {
                    subtool,
                    resource_id: subtool.resource_id(),
                    price: subtool.fallback_price(),
                    name: subtool.fallback_name().to_owned(),
                    description: String::new(),
                })
                .collect();
        }
    }

    /// Items belonging to `tool` in native `cWinArch` display order.
    pub fn items_for(&self, tool: BuildTool) -> Vec<&BuildCatalogItem> {
        let mut list: Vec<&BuildCatalogItem> =
            self.items.iter().filter(|i| i.tool == tool).collect();
        if tool == BuildTool::Wall {
            list.sort_by(|a, b| {
                a.sort_rank
                    .cmp(&b.sort_rank)
                    .then_with(|| a.price.cmp(&b.price))
                    .then_with(|| a.raw_name.cmp(&b.raw_name))
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
        if tool == BuildTool::Floor {
            // `cWinArch` re-sorts the floors by price alone (`0x5013ea`,
            // key 0 → `+0x1c`) with its unstable `std::sort` (`0x501a69`),
            // so equal-price floors take that routine's permutation of the
            // price-and-name order (oracle `build-floor.png`). Wallpapers
            // (tool 3) skip the re-sort and stay in name order.
            crate::native_sort::sort_by(&mut list, |a, b| a.price < b.price);
        }
        list
    }

    /// Looks up a single Build catalog entry by its [`BuildItemId`].
    pub fn get(&self, id: BuildItemId) -> Option<&BuildCatalogItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Default Floor ID (slot 0 of the Floor catalog).
    pub fn default_floor(&self) -> Option<u16> {
        self.items_for(BuildTool::Floor)
            .first()
            .and_then(|item| match item.id {
                BuildItemId::Floor(k) => Some(k),
                _ => None,
            })
    }

    /// Default Wallpaper ID (slot 0 of the Wallpaper catalog).
    pub fn default_wallpaper(&self) -> Option<u16> {
        self.items_for(BuildTool::Wallpaper)
            .first()
            .and_then(|item| match item.id {
                BuildItemId::Wallpaper(k) => Some(k),
                _ => None,
            })
    }

    /// Localized tooltip string for `tool` (`GameData/UIText.iff STR# 139`).
    pub fn tool_tip(&self, tool: BuildTool) -> &str {
        let idx = TOOL_BUTTONS
            .iter()
            .position(|(t, _, _, _)| *t == tool)
            .unwrap_or(0);
        self.tool_tips
            .get(idx)
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .unwrap_or(TOOL_BUTTONS[idx].3)
    }
}

/// Maps OBJD word 69 (`build_mode_type`, byte offset `0x8a`) to its Build Mode
/// tool.
///
/// Verified against both Complete Collection 1.91 `Objects.far` /
/// `ExpansionPack*` `OBJD` chunks and `Sims.exe` `0x4cbb08..0x4cbb58` (where
/// non-wall/floor catalog objects match word 69 `1..=7` directly at `0x4cbb35`,
/// while wall/floor entries `[ecx + 0x24] == 1` pass shifted `3..=9` table IDs
/// to `0x487c28`):
/// - `1` => Doors
/// - `2` => Windows
/// - `3` => Stairs
/// - `4` => Plants
/// - `5` => Fireplace
/// - `6` => Wall / Columns / Object Fences
/// - `7` => Water / Pool objects (Ladder, Diving Board, Pool Slide)
pub fn tool_for_build_mode_type(build_type: i16) -> Option<BuildTool> {
    match build_type {
        1 => Some(BuildTool::Doors),
        2 => Some(BuildTool::Windows),
        3 => Some(BuildTool::Stairs),
        4 => Some(BuildTool::Plants),
        5 => Some(BuildTool::Fireplace),
        6 => Some(BuildTool::Wall),
        7 => Some(BuildTool::Water),
        _ => None,
    }
}

/// Cached 45×45 swatch thumbnails for floors, wallpapers, and wall/fence styles.
#[derive(Debug, Default)]
pub struct BuildSwatches {
    swatches: BTreeMap<BuildItemId, Image>,
}

impl BuildSwatches {
    pub fn get(&self, id: BuildItemId) -> Option<&Image> {
        self.swatches.get(&id)
    }

    pub fn insert(&mut self, id: BuildItemId, image: Image) {
        self.swatches.insert(id, image);
    }

    pub fn contains(&self, id: BuildItemId) -> bool {
        self.swatches.contains_key(&id)
    }
}

/// Enumerates `GameData/Roofs/*.bmp` from `install` in deterministic order
/// (base-game `r1_..r4_` first, then remaining patterns sorted
/// case-insensitively by stem) and decodes each 32×32 swatch BMP.
#[allow(clippy::disallowed_methods)]
pub fn load_roof_patterns(install: &Install) -> Vec<RoofPatternEntry> {
    let Ok(dir) = install.file("GameData/Roofs") else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("bmp") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.is_empty() {
            continue;
        }
        found.push((stem.to_owned(), path));
    }
    // The 1.91 oracle (`build-roof.png`) lists the patterns in plain
    // case-insensitive name order (`gravel1`, `MM*`, `r1_`..`r4_`,
    // `Superstar*`, `tar1`).
    found.sort_by(|a, b| {
        a.0.to_ascii_lowercase()
            .cmp(&b.0.to_ascii_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    found
        .into_iter()
        .enumerate()
        .map(|(index, (stem, path))| {
            let swatch = std::fs::read(&path)
                .ok()
                .and_then(|bytes| bitmap::bmp(&bytes).ok());
            RoofPatternEntry {
                index,
                name: format_roof_name(&stem),
                stem,
                path,
                swatch,
            }
        })
        .collect()
}

fn format_roof_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "r1_" => "Classic Shingle (Light)".to_owned(),
        "r2_" => "Classic Shingle (Slate)".to_owned(),
        "r3_" => "Classic Shingle (Dark)".to_owned(),
        "r4_" => "Terracotta Tile".to_owned(),
        "gravel1" => "Gravel Roof".to_owned(),
        "tar1" => "Tar Roof".to_owned(),
        _ => stem.trim_end_matches('_').to_owned(),
    }
}

fn load_build_tables(install: &Install) -> BTreeMap<u16, StringTable> {
    install
        .file("GameData/Build.iff")
        .ok()
        .and_then(|path| Iff::parse(std::fs::read(path).ok()?).ok())
        .map(|iff| {
            [
                STR_TERRAIN,
                STR_WALLS,
                STR_FLOORS,
                STR_WALLPAPERS,
                STR_POOL,
                STR_PLUGIN_FLOOR,
                STR_PLUGIN_WALL,
            ]
            .into_iter()
            .filter_map(|id| {
                let chunk = iff.get(b"STR#", id)?;
                Some((
                    id,
                    StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk)).ok()?,
                ))
            })
            .collect()
        })
        .unwrap_or_default()
}

fn load_tool_tips(install: &Install) -> Vec<String> {
    let Ok(path) = install.file("GameData/UIText.iff") else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return Vec::new();
    };
    let Some(chunk) = iff.get(b"STR#", 139) else {
        return Vec::new();
    };
    let Ok(table) = StringTable::parse(iff.data(chunk)) else {
        return Vec::new();
    };
    table
        .entries
        .iter()
        .filter(|e| e.language == US_ENGLISH)
        .map(|e| e.text.clone())
        .collect()
}

fn read_i16(data: &[u8], offset: usize) -> i16 {
    if offset + 2 > data.len() {
        return 0;
    }
    i16::from_le_bytes([data[offset], data[offset + 1]])
}

fn read_ctss(iff: &Iff, ctss_id: i16) -> (String, String, Vec<u8>) {
    let Ok(id) = u16::try_from(ctss_id) else {
        return (String::new(), String::new(), Vec::new());
    };
    if let Some(chunk) = iff.get(b"CATS", id) {
        let data = iff.data(chunk);
        let name_end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        let raw_name = data[..name_end].to_vec();
        let name = sims_formats::strings::decode(&raw_name, US_ENGLISH);
        let description = if name_end + 1 < data.len() {
            let rest = &data[name_end + 1..];
            let desc_end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
            sims_formats::strings::decode(&rest[..desc_end], US_ENGLISH)
        } else {
            String::new()
        };
        return (name, description, raw_name);
    }
    let Some(chunk) = iff.get(b"CTSS", id) else {
        return (String::new(), String::new(), Vec::new());
    };
    let Ok(table) = StringTable::parse(iff.data(chunk)) else {
        return (String::new(), String::new(), Vec::new());
    };
    let pick = |index: usize| {
        table
            .entries
            .iter()
            .filter(|e| e.language == US_ENGLISH)
            .nth(index)
            .or_else(|| table.entries.get(index))
    };
    let (name, raw_name) = pick(0)
        .map(|e| (e.text.clone(), e.raw_text.clone()))
        .unwrap_or_default();
    let description = pick(1).map(|e| e.text.clone()).unwrap_or_default();
    (name, description, raw_name)
}
