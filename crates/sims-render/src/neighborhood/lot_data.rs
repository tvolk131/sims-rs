//! Lot data from an install: family occupancy, lot status, lot locations,
//! zoning and local map artwork.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FamilyRecord {
    id: i32,
    number: i32,
    house: i32,
    secondary_house: i32,
}

#[derive(Default)]
pub(super) struct FamilyOccupancy {
    /// Variant-0 `FAMI` records plus default family `0` when absent (`0x424c65..0x424cb5`),
    /// sorted descending by `(number, id)` matching `0x425209` and scanned by `0x425d95`.
    families: Vec<FamilyRecord>,
}

impl FamilyOccupancy {
    pub(super) fn record_family_houses(
        &mut self,
        family_id: i32,
        number: i32,
        house: i32,
        secondary_house: i32,
    ) {
        self.families.push(FamilyRecord {
            id: family_id,
            number,
            house,
            secondary_house,
        });
    }

    /// Synthesizes default family `0` when absent (`0x424c65..0x424cb5`, with
    /// default `number = -1` from `0x410083`) and sorts the list descending by
    /// `(number, id)` (`0x425209`).
    pub(super) fn finalize_native(&mut self) {
        if !self.families.iter().any(|f| f.id == 0) {
            self.families.push(FamilyRecord {
                id: 0,
                number: -1,
                house: 0,
                secondary_house: 0,
            });
        }
        self.families
            .sort_by(|a, b| b.number.cmp(&a.number).then_with(|| b.id.cmp(&a.id)));
    }

    /// Native `GetFamilyByLot` (`0x425d95..0x425de0`):
    /// - for lot `0`, selects the first family whose `id == 0`,
    /// - for any other lot, selects the first family whose primary or secondary
    ///   house equals `lot_id`.
    fn occupant_for_lot(&self, lot_id: u16) -> Option<&FamilyRecord> {
        let lot = i32::from(lot_id);
        if lot == 0 {
            self.families.iter().find(|f| f.id == 0)
        } else {
            self.families
                .iter()
                .find(|f| f.house == lot || f.secondary_house == lot)
        }
    }

    /// Native `0x54f20e`: true if any family has `primary_house == lot_id` and
    /// nonzero 32-bit `secondary_house`.
    pub(super) fn has_primary_vacation_stay(&self, lot_id: u16) -> bool {
        let lot = i32::from(lot_id);
        self.families
            .iter()
            .any(|f| f.house == lot && f.secondary_house != 0)
    }

    /// Native `0x54f24f`: true if any family references `lot_id` as its primary
    /// or secondary house.
    pub(super) fn has_vacation_occupancy(&self, lot_id: u16) -> bool {
        let lot = i32::from(lot_id);
        self.families
            .iter()
            .any(|f| f.house == lot || f.secondary_house == lot)
    }

    /// Parses a raw `FAMI` chunk payload matching `0x4104ce..0x41064e` (with no
    /// upper version ceiling and native `0x464f49` / `0x464ec1` byte-order handling).
    pub(super) fn record_fami_chunk(&mut self, family_id: i32, data: &[u8], flags: u16) {
        let Some((mut s, version)) = NativeStream::open(data, flags, true) else {
            return;
        };
        let house = s.i32().unwrap_or(0);
        // 0x410083 initializes family `number` to -1; version 0 leaves it at -1 (0x4104f9).
        if version < 5 && s.skip_cstr_padded().is_none() {
            self.record_family_houses(family_id, -1, house, 0);
            return;
        }
        let number = if version >= 1 {
            s.i32().unwrap_or(-1)
        } else {
            -1
        };
        if version >= 2 {
            let _ = s.i32(); // budget (+0x118)
            let _ = s.i32(); // architecture_value (+0x11c)
            let _ = s.i32(); // friends (+0x120)
        }
        if version >= 7 {
            let _ = s.i32(); // flags (+0x138)
        } else {
            if version >= 3 {
                let _ = s.u8();
            }
            if version >= 4 {
                let _ = s.u8();
            }
            if version >= 6 {
                let _ = s.u8();
            }
        }
        // 0x4105e7..0x4105ff: member list is serialized when family_id != 0.
        if family_id != 0 {
            let Some(member_count) = s.i32() else {
                self.record_family_houses(family_id, number, house, 0);
                return;
            };
            if member_count > 0 {
                let skip = (member_count as usize).saturating_mul(4);
                if skip > s.remaining() {
                    self.record_family_houses(family_id, number, house, 0);
                    return;
                }
                s.pos += skip;
            }
        }
        // 0x410602..0x410613: secondary/vacation house exists for all versions >= 8.
        let secondary_raw = if version >= 8 {
            s.i32().unwrap_or(0)
        } else {
            0
        };
        self.record_family_houses(family_id, number, house, secondary_raw);
    }
}

pub(super) fn load_family_occupancy(install: &Install, user_dir: &Path) -> FamilyOccupancy {
    let mut occ = FamilyOccupancy::default();
    if let Some(iff) =
        resolve_child(install, user_dir, "Neighborhood.iff").and_then(|p| open_iff(&p))
    {
        // 0x424b75..0x424c0b + 0x41031b + 0x41bad8: native family loading resolves
        // each non-negative signed 16-bit FAMI ID through variant 0.
        for (id, data, flags) in iff.all_variant_zero_sorted(b"FAMI") {
            occ.record_fami_chunk(i32::from(id), data, flags);
        }
    }
    // 0x424c65..0x424d38 + 0x425209: add default family 0 if absent, then sort
    // descending by (number, id).
    occ.finalize_native();
    occ
}

pub(super) fn resolve_lot_status(
    lot_id: u16,
    kind: NeighborhoodKind,
    zoning: LotZoning,
    occ: &FamilyOccupancy,
) -> LotStatus {
    let occupant = occ.occupant_for_lot(lot_id);
    if kind == NeighborhoodKind::Vacation || zoning == LotZoning::Community {
        LotStatus::Community {
            occupied_by_family: occupant.map(|f| f.id),
        }
    } else if let Some(fam) = occupant {
        LotStatus::Occupied {
            family_id: fam.id,
            vacation_lot: u16::try_from(fam.secondary_house).ok().filter(|&v| v > 0),
        }
    } else {
        LotStatus::Vacant
    }
}

/// All six `LotLocations.iff` `STR#` tables loaded by `0x4e1f5e..0x4e2098`.
///
/// Missing `LotLocations.iff` files or missing `STR#` chunks leave their table
/// empty rather than aborting map load, so lookups retain `[0, 0]` (`0x4e20a9`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct LotLocations {
    /// `STR# 1` — Classic neighborhood (`0..=11`, `50..=80` when not Unleashed; first match wins).
    pub(super) classic: BTreeMap<u16, [i32; 2]>,
    /// `STR# 2` — Downtown (`21..=30`; last match wins, 49-byte `strncpy` cap at `0x4e2104`).
    pub(super) downtown: BTreeMap<u16, [i32; 2]>,
    /// `STR# 3` — Vacation Island (`40..=48`; last match wins at `0x4e218f..0x4e2262`).
    pub(super) vacation: BTreeMap<u16, [i32; 2]>,
    /// `STR# 4` — Unleashed (`0..=11`, `50..=80` when Unleashed; first match wins).
    pub(super) unleashed: BTreeMap<u16, [i32; 2]>,
    /// `STR# 5` — Studio Town (`81..=89`; last match wins at `0x4e2273..0x4e233e`).
    pub(super) studio_town: BTreeMap<u16, [i32; 2]>,
    /// `STR# 7` — Magic Town (`90..=99`; last match wins at `0x4e234f..0x4e241a`).
    pub(super) magic_town: BTreeMap<u16, [i32; 2]>,
}

impl LotLocations {
    /// Dispatches a lot anchor lookup by lot ID, matching `0x4e20a9..0x4e2585`.
    pub(super) fn anchor_for(&self, lot_id: u16, use_unleashed_table: bool) -> [i32; 2] {
        let table = match lot_id {
            21..=30 => Some(&self.downtown),
            40..=48 => Some(&self.vacation),
            81..=89 => Some(&self.studio_town),
            90..=99 => Some(&self.magic_town),
            0..=11 | 50..=80 => Some(if use_unleashed_table {
                &self.unleashed
            } else {
                &self.classic
            }),
            _ => None,
        };
        table
            .and_then(|map| map.get(&lot_id).copied())
            .unwrap_or([0, 0])
    }
}

pub(super) fn load_lot_locations(install: &Install, user_dir: &Path) -> LotLocations {
    // 0x4e1f7c..0x4e2098: attempt to open UserDataN/LotLocations.iff first; if
    // missing or rejected by the IFF opener, fall back to GameData/LotLocations.iff.
    // Missing files or missing STR#/\0CST tables leave empty maps ([0, 0] anchors).
    let Some(iff) = resolve_child(install, user_dir, "LotLocations.iff")
        .and_then(|p| open_iff(&p))
        .or_else(|| {
            install
                .file("GameData/LotLocations.iff")
                .ok()
                .and_then(|p| open_iff(&p))
        })
    else {
        return LotLocations::default();
    };
    let read_table = |str_id: u16, last_match_wins: bool, max_bytes: Option<usize>| {
        load_native_string_table(&iff, str_id)
            .map(|table| parse_lot_locations_table_with(&table, last_match_wins, max_bytes))
            .unwrap_or_default()
    };
    LotLocations {
        classic: read_table(1, false, None),
        downtown: read_table(2, true, Some(49)),
        vacation: read_table(3, true, None),
        unleashed: read_table(4, false, None),
        studio_town: read_table(5, true, None),
        magic_town: read_table(7, true, None),
    }
}

/// Parses a main-map `LotLocations.iff` `STR#` table (`STR# 1` or `STR# 4`,
/// `"lot_id, x, y"` rows in US English), matching `0x4e2501..0x4e257c`:
/// - iterates entries in native `STR#` insertion order (`0x470002`, `0x470482`),
/// - stops each row at its first NUL byte,
/// - splits on the first two commas (rows with fewer than two commas are skipped),
/// - parses signed 32-bit `id`, `x`, and `y` via C `atoi` (`0x636029`),
/// - keeps the first matching row for each lot ID.
pub fn parse_lot_locations_table(table: &StringTable) -> BTreeMap<u16, [i32; 2]> {
    parse_lot_locations_table_with(table, false, None)
}

pub(super) fn parse_lot_locations_table_with(
    table: &StringTable,
    last_match_wins: bool,
    max_bytes: Option<usize>,
) -> BTreeMap<u16, [i32; 2]> {
    let mut map = BTreeMap::new();
    for entry in native_us_entries(table) {
        let raw = if !entry.raw_text.is_empty() {
            entry.raw_text.as_slice()
        } else {
            entry.text.as_bytes()
        };
        let nul_end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let cap_end = max_bytes.map_or(nul_end, |cap| nul_end.min(cap));
        let cstr = &raw[..cap_end];
        let Some(c1) = cstr.iter().position(|&b| b == b',') else {
            continue;
        };
        let rest1 = &cstr[c1 + 1..];
        let Some(c2) = rest1.iter().position(|&b| b == b',') else {
            continue;
        };
        let id = sims_content::atoi(&cstr[..c1]);
        let Ok(lot_id) = u16::try_from(id) else {
            continue;
        };
        let x = sims_content::atoi(&rest1[..c2]);
        let y = sims_content::atoi(&rest1[c2 + 1..]);
        if last_match_wins {
            map.insert(lot_id, [x, y]);
        } else {
            map.entry(lot_id).or_insert([x, y]);
        }
    }
    map
}

/// Parsed `LotZoning.iff` `STR# 1` table preserving every row in file order
/// with signed 32-bit lot IDs (`0x425016..0x425064`) and recording the first
/// matching zone per lot ID (`0x42b9fc`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LotZoningTable {
    pub rows: Vec<(i32, LotZoning)>,
    pub first_zone: BTreeMap<i32, LotZoning>,
}

pub(super) fn load_lot_zoning(install: &Install, user_dir: &Path) -> LotZoningTable {
    // 0x424f1c..0x424f42: native reload opens only the neighborhood's local
    // LotZoning.iff (never GameData/MasterLotZoning.iff) and tries STR# 1 then
    // \0CST 1; failure leaves the zoning table empty rather than aborting maps.
    let Some(iff) = resolve_child(install, user_dir, "LotZoning.iff").and_then(|p| open_iff(&p))
    else {
        return LotZoningTable::default();
    };
    load_native_string_table(&iff, 1)
        .map(|table| parse_lot_zoning_table(&table))
        .unwrap_or_default()
}

/// Parses a `LotZoning.iff` `STR# 1` table (`"lot_id, residential|community"`),
/// following `0x424fb9..0x425064`:
/// - iterates entries in native `STR#` insertion order (`0x470002`, `0x470482`),
/// - truncates each row at the first NUL byte and deterministically caps it at
///   99 bytes (native `strncpy(buf, s, 0x63)` at `0x424fb9..0x424fcb` copies at
///   most 99 bytes and may leave a full 99-byte copy unterminated; Rust always
///   bounds the slice at 99 bytes rather than reading past the buffer),
/// - splits at the first `,` (rows without a comma are skipped),
/// - parses the signed 32-bit decimal prefix before the comma via C `atoi`
///   (`0x636029`),
/// - searches the ASCII-lowercased bytes after the comma for `"residential"`
///   first (`0x6c25a4`), then `"community"` (`0x6c2598`), defaulting to
///   [`LotZoning::Residential`] (`0x425052..0x42505e`),
/// - preserves every row in native table order (`0x425064`) and records the
///   first matching zone per lot ID (`0x42b9fc..0x42ba09`).
pub fn parse_lot_zoning_table(table: &StringTable) -> LotZoningTable {
    const NATIVE_BUF_LIMIT: usize = 99;
    let mut rows = Vec::new();
    let mut first_zone = BTreeMap::new();
    for entry in native_us_entries(table) {
        let raw = if !entry.raw_text.is_empty() {
            entry.raw_text.as_slice()
        } else {
            entry.text.as_bytes()
        };
        // Stop at the first NUL byte and at 99 bytes (0x424fb9: push 0x63).
        let nul_end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let cstr = &raw[..nul_end.min(NATIVE_BUF_LIMIT)];
        let Some(comma) = cstr.iter().position(|&b| b == b',') else {
            continue;
        };
        let id = sims_content::atoi(&cstr[..comma]);
        let after_lower: Vec<u8> = cstr[comma + 1..]
            .iter()
            .map(u8::to_ascii_lowercase)
            .collect();
        let zoning = if after_lower.windows(11).any(|w| w == b"residential") {
            LotZoning::Residential
        } else if after_lower.windows(9).any(|w| w == b"community") {
            LotZoning::Community
        } else {
            LotZoning::Residential
        };
        rows.push((id, zoning));
        first_zone.entry(id).or_insert(zoning);
    }
    LotZoningTable { rows, first_zone }
}

pub(super) fn resolve_child(install: &Install, dir: &Path, name: &str) -> Option<PathBuf> {
    if let Ok(rel_dir) = dir.strip_prefix(&install.root) {
        let mut rel = rel_dir.to_string_lossy().replace('\\', "/");
        if !rel.is_empty() && !rel.ends_with('/') {
            rel.push('/');
        }
        rel.push_str(name);
        if let Ok(found) = install.file(&rel) {
            return Some(found);
        }
    }
    let direct = dir.join(name);
    if direct.exists() {
        return Some(direct);
    }
    let lower = dir.join(name.to_ascii_lowercase());
    if lower.exists() {
        return Some(lower);
    }
    let upper = dir.join(name.to_ascii_uppercase());
    if upper.exists() {
        return Some(upper);
    }
    None
}

pub(super) struct LocalMapArtwork {
    pub(super) backdrop: Surface565,
    pub(super) waves: Vec<Option<Surface565>>,
    pub(super) vacation_port: Option<Surface565>,
    pub(super) vacation_trees: Option<Surface565>,
}

/// Attempts to load neighborhood-local custom JPEG map artwork before falling
/// back to bundled `UIGraphics`, matching native `0x55e976` (Classic),
/// `0x556a18` (Unleashed), `0x54a2ad` (Downtown), and `0x568bfd` (Vacation).
pub(super) fn load_local_map_artwork(
    install: &Install,
    user_dir: &Path,
    kind: NeighborhoodKind,
) -> Option<LocalMapArtwork> {
    let (backdrop_name, wave_names, port_name, trees_name): (
        &str,
        &[&str],
        Option<&str>,
        Option<&str>,
    ) = match kind {
        NeighborhoodKind::Classic => (
            "neighborhood.jpg",
            &[
                "neighborhood0.jpg",
                "neighborhood1.jpg",
                "neighborhood2.jpg",
            ],
            None,
            None,
        ),
        NeighborhoodKind::Unleashed => (
            "neighborhoodul.jpg",
            &[
                "neighborhoodul0.jpg",
                "neighborhoodul1.jpg",
                "neighborhoodul2.jpg",
                "neighborhoodul3.jpg",
                "neighborhoodul4.jpg",
                "neighborhoodul5.jpg",
            ],
            None,
            None,
        ),
        NeighborhoodKind::Downtown => (
            "downtown.jpg",
            &[
                "downtown0.jpg",
                "downtown1.jpg",
                "downtown2.jpg",
                "downtown3.jpg",
                "downtown4.jpg",
                "downtown5.jpg",
            ],
            None,
            None,
        ),
        NeighborhoodKind::Vacation => (
            "island.jpg",
            &[
                "island0.jpg",
                "island1.jpg",
                "island2.jpg",
                "island3.jpg",
                "island4.jpg",
                "island5.jpg",
            ],
            Some("islandPort.jpg"),
            Some("islandTrees.jpg"),
        ),
        NeighborhoodKind::StudioTown | NeighborhoodKind::MagicTown => return None,
    };

    let load_jpg = |name: &str| -> Option<Surface565> {
        let path = resolve_child(install, user_dir, name)?;
        let bytes = fs::read(&path).ok()?;
        decode_jpeg_to_surface565(&bytes)
    };

    let backdrop = load_jpg(backdrop_name)?;
    // Preserve numbered wave slots so missing slots are skipped rather than
    // shifting subsequent frames down (0x56bb7a..0x56bb8d).
    let waves = wave_names.iter().map(|&name| load_jpg(name)).collect();
    let vacation_port = port_name.and_then(load_jpg);
    let vacation_trees = trees_name.and_then(load_jpg);
    Some(LocalMapArtwork {
        backdrop,
        waves,
        vacation_port,
        vacation_trees,
    })
}
