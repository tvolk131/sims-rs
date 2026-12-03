use crate::index::{open_regular_nonblocking, sorted_entries};
use crate::install::{is_directory, is_regular_file, resolve};
use crate::{Catalog, Error, Result};
use sims_formats::iff::Iff;
use sims_formats::lot::{
    self, Array, GuidTable, HouseView, ObjectTypes, Simulator, SurfaceMapping,
};
use sims_formats::neighborhood::Neighborhood as Header;
use sims_formats::neighborhood::{Family, Inventory, Neighbor, Neighbors};
use sims_formats::saved_objects::Objects;
use sims_formats::strings::StringTable;
use sims_formats::tatt::Tatt;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// A neighborhood directory (`UserData`, `UserData2`, ...): its families,
/// house files and character files.
#[derive(Debug, Clone)]
pub struct Neighborhood {
    pub directory: PathBuf,
    /// Families by FAMI chunk ID, in chunk ID order.
    pub families: BTreeMap<u16, Family>,
    /// The saved type attributes (TATT #1), when the file has them.
    pub type_attributes: Option<Tatt>,
    /// The records of the neighborhood's people (NBRS), in the file's slot
    /// order, with its empty slots: the original keeps the empty slots in
    /// its record vector (0x42feb2), and a script names a record by its
    /// place. Empty when the file has no NGBH #1: the reload reads the
    /// records only after it (0x424a90).
    pub neighbors: Vec<Option<Neighbor>>,
    /// The neighbors' inventories (the NGBH chunk's, read by 0x4254f6), in
    /// the file's order, with its empty slots. Empty when the file has no
    /// NGBH chunk or an older one without inventories.
    pub inventories: Vec<Option<Inventory>>,
    /// The neighborhood's sixteen data words (the NGBH chunk's, read by
    /// 0x4254f6 into the neighborhood's +0x128): all sixteen from a chunk
    /// of version 20 or later, only the first from an older one. The rest,
    /// and all of them when the file has no NGBH chunk, are 0, as the
    /// neighborhood's constructor leaves them (0x4244bc).
    pub data: [i16; 16],
    /// The neighborhood's option bytes at +0x1a0 to +0x1aa, as the NGBH
    /// chunk's reader (0x4254f6) leaves them: those the chunk's version
    /// saves, the reader's defaults for the rest. `None` when the file has
    /// no NGBH #1 (0x424a1a), and the reader does not run. Option 10 (+0x1aa) is
    /// whether the `Patch` families are still to be imported: saved from
    /// version 69, set otherwise (0x42559e, 0x4255ae).
    pub options: Option<[bool; 11]>,
}

/// The option (+0x1aa) that says the neighborhood's `Patch` families are
/// still to be imported (0x42c1d5, 0x42c0ff).
pub const PENDING_IMPORT: usize = 10;

impl Neighborhood {
    pub fn open(directory: &Path) -> Result<Self> {
        Self::open_with_file(directory).map(|(neighborhood, _)| neighborhood)
    }

    /// [`Neighborhood::open`], also giving the `Neighborhood.iff` bytes it
    /// read, so that a caller reading more from the file reads the same
    /// file even if a save replaces it meanwhile.
    pub fn open_with_file(directory: &Path) -> Result<(Self, Vec<u8>)> {
        let path = resolve(directory, "Neighborhood.iff")?.ok_or_else(|| Error::Missing {
            root: directory.to_path_buf(),
            path: "Neighborhood.iff".into(),
        })?;
        let bytes = read_regular_file(&path)?;
        let iff =
            Iff::parse(bytes.clone()).map_err(|e| Error::format(&path.display().to_string(), e))?;
        let mut families = BTreeMap::new();
        for chunk in iff.all(b"FAMI") {
            // Family 0 has no member list (0x4105e7).
            let family = Family::parse_chunk(iff.data(chunk), chunk.id)
                .map_err(|e| Error::format(&format!("{} FAMI #{}", path.display(), chunk.id), e))?;
            families.insert(chunk.id, family);
        }
        let type_attributes = iff
            .get(b"TATT", 1)
            .map(|chunk| {
                Tatt::parse(iff.data(chunk))
                    .map_err(|e| Error::format(&format!("{} TATT #1", path.display()), e))
            })
            .transpose()?;
        // The reload reads NGBH #1 (0x424a28) and only then the records
        // (0x424a90): a file without NGBH #1 keeps no records.
        let ngbh = iff.get(b"NGBH", 1);
        let mut neighbors = Vec::new();
        if ngbh.is_some() {
            for chunk in iff.all(b"NBRS") {
                let parsed = Neighbors::parse(iff.data(chunk)).map_err(|e| {
                    Error::format(&format!("{} NBRS #{}", path.display(), chunk.id), e)
                })?;
                neighbors.extend(parsed.entries);
            }
        }
        let (inventories, data, options) = match ngbh {
            Some(chunk) => {
                let header = Header::parse(iff.data(chunk))
                    .map_err(|e| Error::format(&format!("{} NGBH #1", path.display()), e))?;
                (header.inventories, header.data, Some(header.options))
            }
            None => (Vec::new(), [0; 16], None),
        };
        let neighborhood = Self {
            directory: directory.to_path_buf(),
            families,
            type_attributes,
            neighbors,
            inventories,
            data,
            options,
        };
        Ok((neighborhood, bytes))
    }

    /// The character directory, whose files define this neighborhood's Sims.
    /// Add it to the index with [`crate::Index::add_characters`] before
    /// building the catalog.
    pub fn characters(&self) -> Result<Option<PathBuf>> {
        resolve(&self.directory, "Characters")
    }

    /// Regular files in the neighborhood's `Characters` folder (including
    /// nested subdirectories), in sorted name order. Empty when there is no
    /// such folder.
    pub fn character_files(&self) -> Result<Vec<PathBuf>> {
        Ok(self
            .character_tree()?
            .into_iter()
            .filter(|(rel, _)| !rel.ends_with('/'))
            .map(|(_, path)| path)
            .collect())
    }

    /// Regular files and directories in the neighborhood's `Characters` folder,
    /// recursively, returning `(relative_slash_path, disk_path)` pairs in
    /// `sorted_entries` traversal order. Every directory is emitted with a
    /// trailing `/` so inline mounts preserve `MountedFiles::scan` directory
    /// precedence (e.g. a directory shadowing a same-named FAR member even if
    /// all loose files inside it are later deleted). Empty when there is no
    /// such folder.
    pub fn character_tree(&self) -> Result<Vec<(String, PathBuf)>> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
            if !prefix.is_empty() {
                out.push((format!("{prefix}/"), dir.to_path_buf()));
            }
            for path in sorted_entries(dir)? {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let rel = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                if path.is_dir() {
                    walk(&path, &rel, out)?;
                } else if path.is_file() {
                    out.push((rel, path));
                }
            }
            Ok(())
        }
        let mut out = Vec::new();
        if let Some(directory) = self.characters()?
            && directory.is_dir()
        {
            walk(&directory, "", &mut out)?;
        }
        Ok(out)
    }

    /// Each lot's zoning by lot number, from the neighborhood's
    /// `LotZoning.iff`: 1 residential, 2 community. Empty when the
    /// neighborhood has no such file.
    ///
    /// The file's STR# 1 holds one `lot, zone` row per line in its first
    /// language set. A zone naming "community" and not "residential" is 2,
    /// anything else is 1, and the first row for a lot wins. When no row covers the Magic Town
    /// lots 90 to 92 and `expansions` (the installed-expansions mask, bit 7
    /// Makin' Magic) includes that pack, lots 90 to 92 are added as
    /// residential and 93 to 98 as community.
    ///
    /// As 1.91 reads it (0x424eec..0x4250d8):
    /// - The file is `LotZoning.iff` in the folder of the neighborhood's
    ///   `Neighborhood.iff` (0x4120af, 0x424ee8). The name table also has
    ///   a `MasterLotZoning` name, but no code in 1.91 asks for it, so
    ///   there is no fallback to `GameData`.
    /// - A missing file, or one without the STR#, gives no table and no
    ///   pack lots (0x424f25). Not ported: the string loader (0x4702f9)
    ///   then retries a `CST` chunk of ID 1, and it files a version -3
    ///   table's strings by language run (0x46ffcc), so a later run of
    ///   language 1 can come before an earlier one. Here the rows are read
    ///   in file order and a `CST` table is not read.
    /// - Each row is cut to 99 bytes, and at its first NUL (0x424fb9). A
    ///   row without a comma is skipped (0x424fd6).
    /// - The zone is lowercased and searched for "residential", then
    ///   "community" (0x424fec..0x424ffa).
    /// - The lookup 0x42b9e3 returns the first row for a lot. The pack's
    ///   lots are appended after the file's rows (0x4250d8).
    pub fn zoning(&self, expansions: u16) -> Result<BTreeMap<i16, i32>> {
        let mut table = BTreeMap::new();
        let mut magic = false;
        let Some(rows) = self.zoning_rows()? else {
            return Ok(table);
        };
        for (lot, zone) in rows {
            magic |= (90..=92).contains(&lot);
            if let Ok(lot) = i16::try_from(lot) {
                table.entry(lot).or_insert(zone);
            }
        }
        if !magic && expansions & 0x80 != 0 {
            for lot in 90..=98 {
                table.entry(lot).or_insert(if lot <= 92 { 1 } else { 2 });
            }
        }
        Ok(table)
    }

    /// The lots of the neighborhood's `LotZoning.iff` rows, in the file's
    /// order: the lot vector the reload builds (neighborhood +0x174,
    /// 0x424eec to 0x425064), which the view walks, comparing each lot as a
    /// signed double word (0x557125).
    pub fn lot_rows(&self) -> Result<Vec<i32>> {
        Ok(self
            .zoning_rows()?
            .unwrap_or_default()
            .into_iter()
            .map(|(lot, _)| lot)
            .collect())
    }

    /// `LotZoning.iff`'s STR# 1 rows in its first language set: each
    /// row's lot and zone (1 residential, 2 community), in order. `None`
    /// when there is no such file or table.
    fn zoning_rows(&self) -> Result<Option<Vec<(i32, i32)>>> {
        let mut rows = Vec::new();
        let Some(path) = resolve(&self.directory, "LotZoning.iff")? else {
            return Ok(None);
        };
        if !is_regular_file(&path)? {
            return Ok(None);
        }
        let iff = read_iff(&path)?;
        let Some(chunk) = iff.get(b"STR#", 1) else {
            return Ok(None);
        };
        let strings = StringTable::parse(iff.data(chunk))
            .map_err(|e| Error::format(&format!("{} STR# #1", path.display()), e))?;
        // Language set 0 (0x47030f): the rows of language code 1, and of
        // code 0, which the parse files as 1.
        for entry in strings.entries.iter().filter(|e| e.language == 1) {
            // 0x424fb9 copies at most 99 bytes of a row, up to its first
            // NUL (`strncpy`).
            let row = &entry.raw_text[..entry.raw_text.len().min(ZONING_ROW_BYTES)];
            let row = row.split(|&b| b == 0).next().unwrap_or_default();
            let text = sims_formats::strings::decode(row, entry.language);
            let Some((lot, zone)) = text.split_once(',') else {
                continue;
            };
            let zone = zone.to_ascii_lowercase();
            let zone = if !zone.contains("residential") && zone.contains("community") {
                2
            } else {
                1
            };
            rows.push((leading_number(lot), zone));
        }
        Ok(Some(rows))
    }

    /// The regular files in the neighborhood's `Patch` folder, in name order:
    /// the order the import's scan (0x42bca4) lists them in, as NTFS
    /// returns them. Non-regular entries (directories, FIFOs) are skipped so
    /// downstream patch readers never block on special files. Empty when there
    /// is no such folder.
    pub fn patches(&self) -> Result<Vec<PathBuf>> {
        match resolve(&self.directory, "Patch")? {
            Some(directory) if is_directory(&directory)? => {
                let mut files = Vec::new();
                for path in sorted_entries(&directory)? {
                    if is_regular_file(&path)? {
                        files.push(path);
                    }
                }
                Ok(files)
            }
            _ => Ok(Vec::new()),
        }
    }

    /// House file paths by house number, in number order.
    pub fn houses(&self) -> Result<BTreeMap<u32, PathBuf>> {
        let mut houses = BTreeMap::new();
        let Some(directory) = resolve(&self.directory, "Houses")? else {
            return Ok(houses);
        };
        if !is_directory(&directory)? {
            return Ok(houses);
        }
        for path in sorted_entries(&directory)? {
            if !is_regular_file(&path)? {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let lower = name.to_ascii_lowercase();
            if let Some(number) = lower
                .strip_prefix("house")
                .and_then(|n| n.strip_suffix(".iff"))
                .and_then(|n| n.parse().ok())
            {
                houses.insert(number, path);
            }
        }
        Ok(houses)
    }

    /// The family living in a house, if any. A family whose house number is
    /// 0 has no house: in the shipped neighborhoods every such family lacks
    /// the moved-in flag (bit 0) and every family with it has a nonzero house.
    pub fn family_in(&self, house: u32) -> Option<(u16, &Family)> {
        if house == 0 {
            return None;
        }
        self.families
            .iter()
            .find(|(_, f)| u32::try_from(f.house).ok() == Some(house))
            .map(|(&id, f)| (id, f))
    }

    /// Family surnames (`FAMs` chunk entry 0) for families registered in
    /// [`Self::families`] (`0x425d69`), parsed from `neighborhood_file` bytes:
    /// prefers US English (`language == 1`), falls back to the first string
    /// table entry when English is absent (non-English saves), and skips empty
    /// strings and orphaned `FAMs` chunks without a matching `FAMI` record.
    pub fn family_surnames_from_file(&self, neighborhood_file: &[u8]) -> BTreeMap<u16, String> {
        let mut out = BTreeMap::new();
        let Ok(iff) = Iff::parse(neighborhood_file.to_vec()) else {
            return out;
        };
        for chunk in iff.all(b"FAMs") {
            if !self.families.contains_key(&chunk.id) {
                continue;
            }
            if let Ok(table) = StringTable::parse(iff.data(chunk))
                && let Some(name) = table
                    .get(0, crate::ui_graphics::US_ENGLISH)
                    .or_else(|| table.entries.first().map(|e| e.text.as_str()))
                && !name.is_empty()
            {
                out.insert(chunk.id, name.to_owned());
            }
        }
        out
    }

    /// Reads [`Self::family_surnames_from_file`] from this neighborhood's
    /// `Neighborhood.iff` on disk.
    pub fn family_surnames(&self) -> BTreeMap<u16, String> {
        let Ok(Some(path)) = resolve(&self.directory, "Neighborhood.iff") else {
            return BTreeMap::new();
        };
        let Ok(bytes) = std::fs::read(&path) else {
            return BTreeMap::new();
        };
        self.family_surnames_from_file(&bytes)
    }
}

/// A saved lot, as stored in an original house file.
#[derive(Debug, Clone)]
pub struct House {
    pub path: PathBuf,
    pub simulator: Simulator,
    pub types: ObjectTypes,
    pub objects: Objects,
    /// Lot arrays (floors, walls, terrain and more) by Arry chunk ID.
    pub arrays: BTreeMap<u16, Array>,
    pub view: Option<HouseView>,
    pub model: Option<lot::House>,
    /// The file's GUID translation table (`Gtab` chunk 1, 0x43ddc2), if it
    /// has one. [`House::load`] has already passed every GUID in
    /// [`House::types`] through it, as the original's type-table read does
    /// before it looks a definition up (0x43a6fb).
    pub guid_table: Option<GuidTable>,
    /// The house's map from saved floor IDs to pattern files (FLRm), or
    /// None when the file has none. See [`House::version`] for which chunk
    /// this is.
    pub floor_map: Option<Vec<SurfaceMapping>>,
    /// The same for walls (WALm).
    pub wall_map: Option<Vec<SurfaceMapping>>,
}

impl House {
    /// The house's version: the version of its HOUS 1 chunk, which the
    /// original passes to the readers of the lot arrays and of the floor
    /// and wall maps (0x415fdf). None for a file without that chunk.
    pub fn version(&self) -> Option<u32> {
        self.model.as_ref().map(|model| model.version)
    }

    /// Reads a house file. Saved objects are matched to their definitions
    /// through `catalog`, which must already include the neighborhood's
    /// characters; an object whose GUID it lacks is an error.
    pub fn load(path: &Path, catalog: &Catalog) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|e| Error::io(path, e))?;
        Self::parse_bytes(bytes, path, catalog)
    }

    /// Parses a house file from in-memory bytes (such as bytes stored in a
    /// persistence database). Saved objects are matched to their definitions
    /// through `catalog`, which must already include the neighborhood's
    /// characters.
    pub fn parse_bytes(bytes: Vec<u8>, path: &Path, catalog: &Catalog) -> Result<Self> {
        Self::parse_bytes_with_deleted(bytes, path, catalog, &std::collections::BTreeSet::new())
    }

    /// Like [`House::parse_bytes`], treating any character GUID listed in
    /// `deleted_characters` whose loose `.iff` file was deleted on bulldoze as
    /// single-tile (`multipart = false`) during `ObjM` decoding so callers can
    /// strip or purge the deleted character cleanly instead of aborting load.
    pub fn parse_bytes_with_deleted(
        bytes: Vec<u8>,
        path: &Path,
        catalog: &Catalog,
        deleted_characters: &std::collections::BTreeSet<u32>,
    ) -> Result<Self> {
        let iff = Iff::parse(bytes).map_err(|e| Error::format(&path.display().to_string(), e))?;
        let location = |tag: &str, id: u16| format!("{} {tag} #{id}", path.display());
        let one = |tag: &'static [u8; 4]| {
            iff.chunks
                .iter()
                .find(|c| &c.tag == tag)
                .ok_or_else(|| Error::Missing {
                    root: path.to_path_buf(),
                    path: format!("{} chunk", String::from_utf8_lossy(tag)),
                })
        };
        let chunk = one(b"SIMI")?;
        let simulator = Simulator::parse(iff.data(chunk))
            .map_err(|e| Error::format(&location("SIMI", chunk.id), e))?;
        let guid_table = iff
            .get(b"Gtab", 1)
            .map(|chunk| {
                GuidTable::parse(iff.data(chunk))
                    .map_err(|e| Error::format(&location("Gtab", chunk.id), e))
            })
            .transpose()?;
        let chunk = one(b"objt")?;
        let mut types = ObjectTypes::parse(iff.data(chunk))
            .map_err(|e| Error::format(&location("objt", chunk.id), e))?;
        if let Some(table) = &guid_table {
            for entry in &mut types.entries {
                entry.guid = table.translate(entry.guid);
            }
        }
        let chunk = one(b"ObjM")?;
        let multipart = |guid| {
            catalog
                .object(guid)
                .map(|o| o.master != 0)
                .or_else(|| deleted_characters.contains(&guid).then_some(false))
        };
        let objects = Objects::parse(iff.data(chunk), &types, multipart)
            .map_err(|e| Error::format(&location("ObjM", chunk.id), e))?;
        let mut arrays = BTreeMap::new();
        for chunk in iff.all(b"Arry") {
            let array = Array::parse(iff.data(chunk))
                .map_err(|e| Error::format(&location("Arry", chunk.id), e))?;
            arrays.insert(chunk.id, array);
        }
        let (mut view, mut model) = (None, None);
        for chunk in iff.all(b"HOUS") {
            let at = location("HOUS", chunk.id);
            match chunk.id {
                0 => {
                    view =
                        Some(HouseView::parse(iff.data(chunk)).map_err(|e| Error::format(&at, e))?)
                }
                _ => {
                    model = Some(
                        lot::House::parse(iff.data(chunk)).map_err(|e| Error::format(&at, e))?,
                    )
                }
            }
        }
        // Before version 63 the maps are chunk 0 and hold byte IDs; from
        // 63 they are chunk 1 and hold words (0x4a0e3b, 0x4c5d35).
        let map_id = u16::from(model.as_ref().is_some_and(|m| m.version >= 63));
        let surface_map = |tag: &'static [u8; 4], floor| {
            iff.get(tag, map_id)
                .map(|chunk| {
                    lot::surface_map(iff.data(chunk), map_id, floor).map_err(|e| {
                        Error::format(&location(&String::from_utf8_lossy(tag), map_id), e)
                    })
                })
                .transpose()
        };
        Ok(Self {
            path: path.to_path_buf(),
            simulator,
            types,
            objects,
            arrays,
            view,
            model,
            guid_table,
            floor_map: surface_map(b"FLRm", true)?,
            wall_map: surface_map(b"WALm", false)?,
        })
    }
}

/// The most bytes of a zoning row the original reads (0x424fb9).
const ZONING_ROW_BYTES: usize = 99;

/// The number a zoning row starts with, read as C's `atoi` reads it:
/// leading white space, an optional sign, then digits up to the first
/// other character. No digits give 0. A number too large for 32 bits
/// saturates here; what the original's `atoi` gives for one is not modeled.
fn leading_number(text: &str) -> i32 {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mut value = 0i64;
    for byte in digits.bytes().take_while(u8::is_ascii_digit) {
        value = (value * 10 + i64::from(byte - b'0')).min(i64::from(i32::MAX) + 1);
    }
    let value = if negative { -value } else { value };
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn read_regular_file(path: &Path) -> Result<Vec<u8>> {
    let mut file = open_regular_nonblocking(path).map_err(|e| Error::io(path, e))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| Error::io(path, e))?;
    Ok(bytes)
}

fn read_iff(path: &Path) -> Result<Iff> {
    let bytes = read_regular_file(path)?;
    Iff::parse(bytes).map_err(|e| Error::format(&path.display().to_string(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fams_chunk(entries: &[(u8, &str)]) -> Vec<u8> {
        // Format -3 (0xFFFD) STR# / FAMs table with explicit language byte per entry.
        let mut out = Vec::new();
        out.extend_from_slice(&(-3i16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(lang, text) in entries {
            out.push(lang);
            out.extend_from_slice(text.as_bytes());
            out.push(0);
            out.push(0);
        }
        out
    }

    fn iff_with_chunks(chunks: &[(&[u8; 4], u16, &[u8])]) -> Vec<u8> {
        let mut out = vec![0u8; 64];
        out[..13].copy_from_slice(b"IFF FILE 2.5:");
        for &(tag, id, payload) in chunks {
            out.extend_from_slice(tag);
            let size = (76 + payload.len()) as u32;
            out.extend_from_slice(&size.to_be_bytes());
            out.extend_from_slice(&id.to_be_bytes());
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&[0u8; 64]);
            out.extend_from_slice(payload);
        }
        out
    }

    fn dummy_family(number: i32) -> Family {
        Family {
            version: 9,
            house: 0,
            number,
            budget: 0,
            architecture_value: 0,
            friends: 0,
            flags: 0,
            members: Vec::new(),
            tail: Vec::new(),
        }
    }

    #[test]
    fn family_surnames_falls_back_to_localized_entry_and_skips_orphans() {
        let mut families = BTreeMap::new();
        families.insert(1, dummy_family(1));
        families.insert(2, dummy_family(2));
        families.insert(3, dummy_family(3));
        let neighborhood = Neighborhood {
            directory: PathBuf::new(),
            families,
            type_attributes: None,
            neighbors: Vec::new(),
            inventories: Vec::new(),
            data: [0; 16],
            options: None,
        };
        let en_chunk = fams_chunk(&[(2, "AltOne"), (1, "Alpha")]);
        let localized_only = fams_chunk(&[(2, "Zwei")]);
        let empty_chunk = fams_chunk(&[(1, "")]);
        let orphan_chunk = fams_chunk(&[(1, "Orphan")]);
        let iff = iff_with_chunks(&[
            (b"FAMs", 1, &en_chunk),
            (b"FAMs", 2, &localized_only),
            (b"FAMs", 3, &empty_chunk),
            (b"FAMs", 99, &orphan_chunk),
        ]);
        let names = neighborhood.family_surnames_from_file(&iff);
        assert_eq!(names.get(&1).map(String::as_str), Some("Alpha"));
        assert_eq!(names.get(&2).map(String::as_str), Some("Zwei"));
        assert_eq!(names.get(&3), None, "empty surname omitted");
        assert_eq!(names.get(&99), None, "orphan FAMs without FAMI omitted");
    }
}
