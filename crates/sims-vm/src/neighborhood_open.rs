//! Opening a neighborhood before one of its lots loads. House 0's
//! reload and the `Patch` import ([`sims_sim::patch_import::open`])
//! precede the five houseless pools.
//!
//! **What is written.** The original writes into the neighborhood's own
//! folder. Each made person type becomes `Characters/User%05d.iff`
//! (0x4722b8, then the import's resource edits and the outfit refresh,
//! 0x4293ae to 0x4295f7). A housed family's `*.FAM` file, with its GUID
//! table (Gtab #1) rewritten in place (pairs appended at 0x429754, the
//! write from 0x4297f7), becomes its `HouseNN.iff`. Here those files and
//! the recorded pool characters go into `output`, the caller's copy
//! of the neighborhood.
//!
//! Each imported `*.FAM` file is then used up (0x429947 to 0x429a82): a
//! housed family's is moved onto its `HouseNN.iff` (the old house file
//! goes to `.tmp`, the family file takes its name, and the `.tmp` is
//! deleted), and a houseless family's is deleted. So the output's
//! `Patch` folder loses every file the open imported.
//!
//! **`Neighborhood.iff`.** The original saves the neighborhood (0x4252cc)
//! after each import (0x429a92), at the end of the scan (0x42c1cd) and
//! after each pool wrapper and worker that changed it. Each save replaces
//! the file, so only the last one's is left, and the open writes that one
//! into `output` ([`Opened::neighborhood_file`]). An open that imports and
//! fills nothing saves nothing. The opened neighborhood is also returned
//! in memory, for [`crate::boot::Lot::load_in`], with the save inputs the
//! file was written with ([`Opened::save_inputs`]).
//!
//! The original uses up a family file just before the save that records
//! its import (0x429a82, 0x429a92). Here the file is written first, so a
//! failure between the two cannot lose a family: the copy then has the
//! import recorded and the `*.FAM` files left over, which no later open
//! reads.
//!
//! **Not ported:** the portraits (BMP_ 2002 to 2007, 0x4e8c5d).

mod pools;

pub use pools::{LotTransition, OpenedPools, PoolInput, PoolPerson};

use crate::boot::BootError;
use sims_content::family_import::{clone_character, refresh_outfits};
use sims_content::{
    ArchivePool, AvatarRegistry, Catalog, ImportWardrobe, Index, Install, Neighborhood, People,
    skeleton_name,
};
use sims_core::CrtRng;
use sims_formats::family_file::FamilyFile;
use sims_formats::iff::{Iff, write};
use sims_formats::iff_write::{ChunkWrite, write_chunk_with_residue};
use sims_formats::strings::StringTable;
use sims_sim::load::read_type_attributes;
use sims_sim::neighborhood_save::{
    SaveInputs, opened_neighborhood_iff, saved_type_attributes, write_neighborhood_iff,
};
use sims_sim::neighborhood_store::read_family_surnames;
use sims_sim::neighbors::{registry, registry_objects};
use sims_sim::patch_import::{self, Context, Patch, open, pending};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The context the import runs in: the complete collection's
/// expansions and the game's language (1, English).
const LANGUAGE: u8 = 1;

/// The flags word the resource writer gives a resource it marks converted
/// (0x419f80; otherwise 0, 0x419f88). The original's House56, 63, 69, 76
/// and 77 after its UserData2 import all carry it on Gtab #1.
const CONVERTED: u16 = 0x10;

/// The bytes written where the original leaves its heap's, when no
/// captured file gives them. A longer run fails, naming the address.
static ZEROS: [u8; 4096] = [0; 4096];

/// The Patch imports and the pool conversions performed by this open.
#[derive(Debug)]
pub struct Opened {
    pub patch: patch_import::Opened,
    pub pools: OpenedPools,
    /// The imported `Patch` files the open could not use up, each with
    /// why. The original does not check the deletion (0x429a87), so this
    /// does not fail the open. A replaced file's backup (`*.replaced`) that
    /// could not be removed is listed too.
    pub patch_left: Vec<(PathBuf, String)>,
    /// What the save after the import (0x4252cc) writes beyond the
    /// neighborhood ([`sims_sim::neighborhood_store::StoredNeighborhood::save_neighborhood_iff`]):
    /// the inputs `Neighborhood.iff` held, with the import's changes
    /// ([`patch_import::Opened::update_save_inputs`]). Each imported
    /// family takes its file's FAMh (0x4291e6, 0x4107a8), or none if the
    /// file has none, and the renumbered family 4000 keeps its own. A
    /// family a pool moves off a reserved ID keeps its own under its new
    /// ID ([`OpenedPools::renumbered`]), so the pool family made at the
    /// reserved ID has none. Entries of families the opened neighborhood
    /// lacks are dropped.
    pub save_inputs: SaveInputs,
    /// Each family's name (+4) as the save wrote it: those
    /// `Neighborhood.iff` held, trimmed (a name read with spaces round it
    /// is written as read, from the save inputs), each imported family's
    /// own (0x4291bd) and the pools' ([`OpenedPools::family_names`]).
    pub family_names: BTreeMap<u16, String>,
    /// The `Neighborhood.iff` the open wrote into the output, when the
    /// original saves one.
    pub neighborhood_file: Option<PathBuf>,
}

/// Opens the neighborhood at `directory` of the install at `root`, as the
/// original does before its view first shows and, if `pools.transition`
/// is supplied, before entering a lot. Writes new characters and houses
/// into `output` (its `Characters` and `Houses` folders must exist),
/// saves its `Neighborhood.iff`, and removes the imported files from its
/// `Patch` folder. `output` must be another folder than `directory` and
/// outside `root`, which are only read: an open that would save is
/// refused otherwise.
/// `new_guid` supplies the Patch import's GUIDs in draw order (0x4725ff).
/// `crt` starts at the first pool boundary, after any draws made by the
/// original's startup, navigation and Patch import. The open advances
/// it through the pools. The caller supplies their recorded inputs
/// explicitly, including which files to write. An open that makes a
/// tourist family needs its name: [`open_neighborhood_naming_tourists`].
///
/// The in-place write of a house's GUID table leaves some bytes as the
/// original's heap held them ([`sims_formats::iff_write`]). `captured`
/// may give, by house number, a file the original wrote, whose bytes are
/// taken there; otherwise they are 0. The lot load reads none of them.
pub fn open_neighborhood(
    root: &Path,
    directory: &Path,
    output: &Path,
    new_guid: &mut dyn FnMut() -> u32,
    captured: &dyn Fn(u32) -> Option<Vec<u8>>,
    pools: &PoolInput,
    crt: &mut CrtRng,
) -> Result<(Neighborhood, Opened), BootError> {
    let names = BTreeMap::new();
    open_neighborhood_naming_tourists(
        root, directory, output, new_guid, captured, pools, &names, crt,
    )
}

/// [`open_neighborhood`], with the name each missing tourist family
/// takes: the string of `Live.iff` STR# 160 its pool RNG draw picked
/// (0x42b4a0 to 0x42b4d1). A string is removed once picked (0x42b4df).
/// Only `Neighborhood.iff` (FAMs) holds it, so an open that makes a
/// tourist family without one fails.
#[allow(clippy::too_many_arguments)]
pub fn open_neighborhood_naming_tourists(
    root: &Path,
    directory: &Path,
    output: &Path,
    new_guid: &mut dyn FnMut() -> u32,
    captured: &dyn Fn(u32) -> Option<Vec<u8>>,
    pools: &PoolInput,
    tourist_names: &BTreeMap<u16, String>,
    crt: &mut CrtRng,
) -> Result<(Neighborhood, Opened), BootError> {
    let install = Install::detect(root)?;
    let (mut neighborhood, file) = Neighborhood::open_with_file(directory)?;
    // From the same read of `Neighborhood.iff` as the neighborhood, as the
    // store's import keeps them.
    let mut save_inputs = SaveInputs::from_file(&file)?;
    save_inputs.retain_families(|family| neighborhood.families.contains_key(&family));
    let mut family_names = read_family_surnames(&file, &neighborhood.families);
    let mut index = Index::build(&install)?;
    let characters = neighborhood.characters()?;
    if let Some(characters) = &characters {
        index.add_characters(characters)?;
    }
    let catalog = Catalog::build(&index)?;
    let registry = registry(&index, &catalog);
    let character_mount = index
        .mounts
        .iter()
        .position(|mount| mount.path == Index::CHARACTERS);
    let context = Context {
        catalog: &catalog,
        registry: &registry,
        character_files: characters
            .as_deref()
            .map(|characters| crate::program::character_files(&index, characters))
            .unwrap_or_default(),
        character_guids: catalog
            .objects
            .iter()
            .filter(|object| Some(index.resources[object.resource].mount) == character_mount)
            .map(|object| object.guid)
            .collect(),
        house_files: neighborhood.houses()?.into_keys().collect(),
        zoning: neighborhood.zoning(u16::from(install.expansions.0))?,
        lots: neighborhood.lot_rows()?,
        expansions: install.expansions.0,
        language: LANGUAGE,
    };
    // The scan reads the files only when an import is pending (0x42c1d5).
    let mut patches = Vec::new();
    let mut patch_files = Vec::new();
    let importing = pending(&neighborhood, install.expansions.0)?;
    let scanned = if importing {
        neighborhood.patches()?
    } else {
        Vec::new()
    };
    for path in scanned {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("{}: a Patch file name that is not text", path.display()))?;
        if !name.to_ascii_lowercase().ends_with(".fam") {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        patches.push(Patch {
            name: name.to_owned(),
            file: FamilyFile::parse(&bytes)?,
        });
        // Where the output copy has the file.
        let relative = path
            .strip_prefix(directory)
            .map_err(|_| format!("{}: a Patch file outside the neighborhood", path.display()))?;
        patch_files.push(PatchFile {
            copy: output.join(relative),
            source: path.clone(),
            bytes,
        });
    }
    let patch = open(&mut neighborhood, &patches, &context, new_guid)?;
    patch.update_save_inputs(&mut save_inputs);
    let mut pool_crt = *crt;
    let (skeletons, mut texts) = if pools.people.is_empty() {
        Default::default()
    } else {
        (
            pool_skeletons(&install, &index, &catalog, &registry)?,
            family_texts(&install)?,
        )
    };
    texts.tourist_names = tourist_names.clone();
    let filled = pools::fill(
        &mut neighborhood,
        &context,
        &patch,
        pools,
        &skeletons,
        texts,
        &mut pool_crt,
    )?;
    carry_save_inputs(&mut save_inputs, &filled.report.renumbered, |family| {
        neighborhood.families.contains_key(&family)
    });
    carry_family_names(&mut family_names, &patch, &filled.report, |family| {
        neighborhood.families.contains_key(&family)
    });
    // Before anything is written, so that removing them can fail only on
    // an I/O error.
    let (used_up, canonical_output) = imported_copies(&patch, &patches, &patch_files, output)?;
    // And what the last save writes, so that it too can fail only so.
    let saved = if importing || filled.report.saved {
        check_output(root, directory, &canonical_output)?;
        let mut records = type_attribute_records(&index, &catalog)?;
        // The reload reads the file's rows into the records (0x424b31).
        // A record without a row keeps what the running game had: 0 for
        // the game's first neighborhood, as here.
        if let Some(read) = &neighborhood.type_attributes {
            read_type_attributes(&mut records, read);
        }
        let mut file = neighborhood.clone();
        file.type_attributes = Some(saved_type_attributes(&records));
        name_made_records(&mut file, &patch, &index, &catalog);
        Some(opened_neighborhood_iff(
            &file,
            &family_names,
            &save_inputs,
            friendship_threshold(&index, &catalog)?,
        )?)
    } else {
        None
    };
    let mut files = import_files(&install, &index, &catalog, &patches, &patch, captured)?;
    files.extend(filled.files.into_iter().map(|(number, iff)| OutputFile {
        folder: "Characters",
        name: format!("User{number:05}.iff"),
        bytes: iff.bytes.clone(),
        new: true,
    }));
    let (written, backups_left) = publish(&canonical_output, &files, saved.as_deref())?;
    let neighborhood_file = written.and_then(|path| path.file_name().map(|name| output.join(name)));
    // Last, once every file is written, so a failure above leaves the
    // copy's `Patch` folder as it was.
    let mut patch_left = use_up_imported(&used_up, &canonical_output);
    patch_left.extend(backups_left);
    neighborhood.directory = output.to_path_buf();
    *crt = pool_crt;
    Ok((
        neighborhood,
        Opened {
            patch_left,
            patch,
            pools: filled.report,
            save_inputs,
            family_names,
            neighborhood_file,
        },
    ))
}

/// Carries `inputs` through the pools: each family moved off a reserved
/// ID takes its entries to its new ID, in order, so the pool family made
/// at the reserved ID has none; then only the families `kept` are left.
fn carry_save_inputs(
    inputs: &mut SaveInputs,
    renumbered: &[(u16, u16)],
    kept: impl FnMut(u16) -> bool,
) {
    for &(from, to) in renumbered {
        inputs.renumber_family(from, to);
    }
    inputs.retain_families(kept);
}

/// Refuses to save into the opened neighborhood itself or anywhere in the
/// install, which are only read. `output` is canonical.
fn check_output(root: &Path, directory: &Path, output: &Path) -> Result<(), String> {
    let canonical = |path: &Path| {
        std::fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let refuse = |why: &str| Err(format!("0x4252cc: {}: {why}", output.display()));
    if canonical(directory)? == output {
        return refuse("the output is the opened neighborhood itself, not a copy");
    }
    if output.starts_with(canonical(root)?) {
        return refuse("the output is inside the install, not a copy");
    }
    Ok(())
}

/// Carries the family names through the import and the pools, in the
/// order [`SaveInputs`] is carried: a renumbered family keeps its name,
/// and an imported or made family takes its own.
fn carry_family_names(
    names: &mut BTreeMap<u16, String>,
    patch: &patch_import::Opened,
    pools: &OpenedPools,
    mut kept: impl FnMut(u16) -> bool,
) {
    let renumber = |names: &mut BTreeMap<u16, String>, from: u16, to: u16| {
        match names.remove(&from) {
            Some(name) => names.insert(to, name),
            None => names.remove(&to),
        };
    };
    names.retain(|family, _| !patch.removed_families.contains(family));
    if let Some((from, to)) = patch.renumbered {
        renumber(names, from, to);
    }
    for (_, import) in &patch.imports {
        names.insert(import.family_id, import.family_name.clone());
    }
    for &(from, to) in &pools.renumbered {
        renumber(names, from, to);
    }
    names.extend(
        pools
            .family_names
            .iter()
            .map(|(&id, name)| (id, name.clone())),
    );
    names.retain(|&family, _| kept(family));
}

/// Names the records the reload made as their constructor does (+0x28,
/// 0x423807 → 0x457e0e): the definition's file name without its
/// extension, at most 63 bytes (the buffer's 0x40, 0x4237cf). The names
/// are lowercase in every recorded file; where the original lowers them
/// is not traced.
fn name_made_records(
    neighborhood: &mut Neighborhood,
    patch: &patch_import::Opened,
    index: &Index,
    catalog: &Catalog,
) {
    let definitions = registry_objects(index, catalog);
    for (&id, &place) in patch.made_records.iter().zip(&patch.made_from) {
        let record = neighborhood
            .neighbors
            .iter_mut()
            .flatten()
            .find(|record| record.id == id && record.name.is_empty());
        let (Some(record), Some(object)) = (record, definitions.get(place)) else {
            continue;
        };
        let file = index.resources[object.resource].name();
        let stem = file
            .rsplit_once('.')
            .map_or(file.as_str(), |(stem, _)| stem);
        record.name = stem.to_ascii_lowercase().chars().take(0x3f).collect();
    }
}

/// The type attribute records the game's registered definitions make, all
/// zero ([`crate::program::Program::type_attributes`]). The people the
/// open makes add none: no person definition asks for words.
fn type_attribute_records(
    index: &Index,
    catalog: &Catalog,
) -> Result<Vec<sims_sim::TypeAttributes>, BootError> {
    let mut files = BTreeMap::new();
    let mut records = Vec::new();
    for object in &catalog.objects {
        let iff = match files.entry(object.resource) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Iff::parse(index.resources[object.resource].read()?)?)
            }
        };
        let chunk = iff
            .get(b"OBJD", object.chunk)
            .ok_or_else(|| format!("GUID {:#010x} has no definition", object.guid))?;
        let words = crate::program::definition_words(iff.data(chunk))?;
        records.extend(crate::program::type_attribute_record(object.guid, &words)?);
    }
    Ok(records)
}

/// The friendship threshold (0x6c4398) of the global file's autonomy
/// tuning, as [`crate::program::Program::autonomy_constants`] reads it.
fn friendship_threshold(index: &Index, catalog: &Catalog) -> Result<i32, BootError> {
    let iff = Iff::parse(index.resources[catalog.global].read()?)?;
    let table = iff
        .get(b"FCNS", crate::program::AUTONOMY_TUNING)
        .map(|chunk| sims_formats::tuning::Constants::parse(iff.data(chunk)))
        .transpose()?;
    let value = table
        .iter()
        .flat_map(|table| &table.entries)
        .find(|entry| entry.name.eq_ignore_ascii_case("friendship threshold"))
        .map_or(25.0, |entry| entry.value);
    Ok(sims_core::Ext::from_f32(sims_core::F32::from_f32(value)).to_i32_truncate())
}

/// The string tables the pools name their families from (0x4fff1b), in
/// English. A table that does not load is empty: the family's name is
/// then empty, except the Townies' (0x42ab12).
fn family_texts(install: &Install) -> Result<pools::FamilyTexts, BootError> {
    let tables = |file: &str, id: u16| -> Result<Option<Vec<String>>, BootError> {
        let Ok(path) = install.file(file) else {
            return Ok(None);
        };
        let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let iff = Iff::parse(bytes)?;
        let Some(chunk) = iff.get(b"STR#", id) else {
            return Ok(None);
        };
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))?;
        Ok(Some(
            table
                .entries
                .iter()
                .filter(|entry| entry.language == LANGUAGE)
                .map(|entry| entry.text.clone())
                .collect(),
        ))
    };
    // 0x4704fa: the entry numbered from 1, or none.
    let entry = |table: &Option<Vec<String>>, number: usize| {
        table
            .as_ref()
            .and_then(|table| table.get(number - 1).cloned())
            .unwrap_or_default()
    };
    const UI_TEXT: &str = "GameData/UIText.iff";
    let townies = tables(UI_TEXT, 0xd3)?;
    let studio = tables(UI_TEXT, 0x10f)?;
    let magic = tables(UI_TEXT, 0x110)?;
    Ok(pools::FamilyTexts {
        townies: match townies {
            None => "Townie".to_owned(),
            table => entry(&table, 1),
        },
        celebrities: entry(&studio, 1),
        fans: entry(&studio, 10),
        magic_town: entry(&magic, 10),
        tourists: tables("GameData/Live.iff", 0xa0)?.unwrap_or_default(),
        tourist_names: BTreeMap::new(),
    })
}

/// A file the open writes into a folder of its output.
struct OutputFile {
    folder: &'static str,
    name: String,
    bytes: Vec<u8>,
    /// Whether the output must not have the file yet (0x4722b8).
    new: bool,
}

/// Writes `files` and then `neighborhood` (as `Neighborhood.iff`) into
/// `output`, which is canonical, all or none: each file is written beside
/// its place first (`*.opening`), then put there, the file it replaces
/// kept as `*.replaced` until the end. On a failure every file goes back.
/// A file that already has either name is refused before anything is
/// written, and is left alone.
/// A file is never written through a link: a folder must be a real folder
/// of `output`, a file that is there must be a plain file, and it is
/// replaced, not written into, so another hard link of it keeps its bytes.
/// Returns the path of `Neighborhood.iff`, and the backups that could not
/// be removed.
///
/// This does not guard against another process changing `output`
/// meanwhile.
#[allow(clippy::type_complexity)]
fn publish(
    output: &Path,
    files: &[OutputFile],
    neighborhood: Option<&[u8]>,
) -> Result<(Option<PathBuf>, Vec<(PathBuf, String)>), BootError> {
    let beside = |path: &Path, suffix: &str| {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(suffix);
        path.with_file_name(name)
    };
    let absent = |path: &Path| match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(format!("{}: {error}", path.display())),
        Ok(_) => Ok(false),
    };
    // (the file's place, whether a file is replaced there)
    let mut places: Vec<(PathBuf, bool)> = Vec::new();
    for file in files {
        let folder = output.join(file.folder);
        let real = std::fs::symlink_metadata(&folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?
            .file_type()
            .is_dir();
        if !real {
            return Err(format!("{}: not a folder of the output", folder.display()).into());
        }
        let path = folder.join(&file.name);
        let replaces = !absent(&path)?;
        if replaces && file.new {
            return Err(format!("0x4722b8: {}: the file exists", path.display()).into());
        }
        if replaces
            && !std::fs::symlink_metadata(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?
                .file_type()
                .is_file()
        {
            return Err(format!("{}: not a plain file", path.display()).into());
        }
        for suffix in [".replaced", ".opening"] {
            if !absent(&beside(&path, suffix))? {
                return Err(format!(
                    "{}: a file an earlier open left is in the way",
                    beside(&path, suffix).display()
                )
                .into());
            }
        }
        if places.iter().any(|(have, _)| *have == path) {
            return Err(format!("{}: written twice", path.display()).into());
        }
        places.push((path, replaces));
    }

    let mut staged = 0;
    let mut published = 0;
    let mut backed_up = 0;
    let result = (|| -> Result<Option<PathBuf>, String> {
        for (file, (path, _)) in files.iter().zip(&places) {
            let temporary = beside(path, ".opening");
            let at = |error: std::io::Error| format!("{}: {error}", temporary.display());
            let mut out = std::fs::File::create_new(&temporary).map_err(at)?;
            staged += 1;
            out.write_all(&file.bytes)
                .and_then(|()| out.sync_all())
                .map_err(at)?;
        }
        for (path, replaces) in &places {
            let at = |error: std::io::Error| format!("{}: {error}", path.display());
            if *replaces {
                std::fs::rename(path, beside(path, ".replaced")).map_err(at)?;
            }
            backed_up += 1;
            std::fs::rename(beside(path, ".opening"), path).map_err(at)?;
            published += 1;
        }
        neighborhood
            .map(|bytes| {
                write_neighborhood_iff(output, bytes).map_err(|error| format!("0x4252cc: {error}"))
            })
            .transpose()
    })();
    match result {
        Ok(path) => {
            let mut left = Vec::new();
            for (path, _) in places.iter().filter(|(_, replaces)| *replaces) {
                let backup = beside(path, ".replaced");
                if let Err(error) = std::fs::remove_file(&backup) {
                    left.push((backup, error.to_string()));
                }
            }
            Ok((path, left))
        }
        Err(mut message) => {
            let mut undo = |what: &Path, result: std::io::Result<()>| {
                if let Err(error) = result {
                    message += &format!("; and undoing {} failed: {error}", what.display());
                }
            };
            for (place, (path, replaces)) in places.iter().enumerate().rev() {
                if place < backed_up && *replaces {
                    undo(path, std::fs::rename(beside(path, ".replaced"), path));
                } else if place < published {
                    undo(path, std::fs::remove_file(path));
                }
                if (published..staged).contains(&place) {
                    let temporary = beside(path, ".opening");
                    undo(&temporary, std::fs::remove_file(&temporary));
                }
            }
            Err(message.into())
        }
    }
}

/// The files the imports write: each made character's and each imported
/// house's.
fn import_files(
    install: &Install,
    index: &Index,
    catalog: &Catalog,
    patches: &[Patch],
    opened: &patch_import::Opened,
    captured: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Result<Vec<OutputFile>, BootError> {
    let mut files = Vec::new();
    if opened.imports.is_empty() {
        return Ok(files);
    }
    let wardrobe = ImportWardrobe::load(install)?;
    for (name, import) in &opened.imports {
        let patch = patches
            .iter()
            .find(|patch| &patch.name == name)
            .ok_or("an import names no Patch file")?;
        for (&guid, character) in &import.made {
            let definition = catalog.object(character.template).ok_or_else(|| {
                format!("template {:#010x} has no definition", character.template)
            })?;
            let template = Iff::parse(index.resources[definition.resource].read()?)?;
            let mut resources = clone_character(&template, character, guid, &patch.file)?;
            refresh_outfits(&mut resources, &wardrobe)?;
            files.push(OutputFile {
                folder: "Characters",
                name: format!("User{:05}.iff", character.file),
                bytes: write(&resources)?,
                new: false,
            });
        }
        if let Some(lot) = &import.lot {
            let table = lot
                .chunks
                .get(b"Gtab")
                .and_then(|chunks| {
                    chunks
                        .iter()
                        .find(|chunk| chunk.id == 1 && chunk.flags >> 8 == 0)
                })
                .ok_or("an imported lot has no Gtab #1")?;
            let captured = captured(lot.house);
            let bytes = write_chunk_with_residue(
                &patch.file.iff.bytes,
                ChunkWrite {
                    tag: *b"Gtab",
                    id: 1,
                    flags: CONVERTED,
                    label: table.label.as_bytes(),
                    payload: &table.data,
                },
                |range| match &captured {
                    Some(file) => file.get(range),
                    None => ZEROS.get(..range.len()),
                },
            )?;
            files.push(OutputFile {
                folder: "Houses",
                name: format!("House{:02}.iff", lot.house),
                bytes,
                new: false,
            });
        }
    }
    Ok(files)
}

/// A scanned `Patch` file: where the output copy has it, where it was
/// read, and what was read.
struct PatchFile {
    copy: PathBuf,
    source: PathBuf,
    bytes: Vec<u8>,
}

/// The imported `*.FAM` files whose output copies the open uses up once
/// it has written everything else, with the canonical `output`. Each copy
/// must be a plain file inside `output`, not the source file itself
/// (through a link), and hold the bytes that were imported
/// ([`check_copy`]); anything else is refused before the open writes a
/// file. A copy that is missing is left out: the original does not check
/// the deletion (0x429a87).
fn imported_copies<'f>(
    opened: &patch_import::Opened,
    patches: &[Patch],
    files: &'f [PatchFile],
    output: &Path,
) -> Result<(Vec<&'f PatchFile>, PathBuf), BootError> {
    let output =
        std::fs::canonicalize(output).map_err(|error| format!("{}: {error}", output.display()))?;
    let mut copies = Vec::new();
    for (name, _) in &opened.imports {
        let at = patches
            .iter()
            .position(|patch| &patch.name == name)
            .ok_or("an import names no Patch file")?;
        if check_copy(&files[at], &output)?.is_some() {
            copies.push(&files[at]);
        }
    }
    Ok((copies, output))
}

/// One file for [`imported_copies`]: its canonical path, or `None` when
/// the copy lacks it. `output` is canonical.
fn check_copy(file: &PatchFile, output: &Path) -> Result<Option<PathBuf>, String> {
    let path = &file.copy;
    let refuse = |why: &str| format!("0x429a82: {}: {why}", path.display());
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(refuse(&error.to_string())),
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(refuse("not a plain file"));
        }
        Ok(_) => {}
    }
    let canonical = std::fs::canonicalize(path).map_err(|error| refuse(&error.to_string()))?;
    let source = std::fs::canonicalize(&file.source).map_err(|error| refuse(&error.to_string()))?;
    if !canonical.starts_with(output) || canonical == source {
        return Err(refuse("not a separate copy inside the output"));
    }
    if std::fs::read(path).map_err(|error| refuse(&error.to_string()))? != file.bytes {
        return Err(refuse("differs from the imported file"));
    }
    Ok(Some(canonical))
}

/// Uses up each imported `*.FAM` file in the output copy (0x429947 to
/// 0x429a82), as [`imported_copies`] listed them. A housed family's file
/// was moved onto its house file, which the open has written in
/// its place; a houseless family's was deleted (0x429a75 → 0x5b98d5).
/// Either way the file is gone from `Patch`.
///
/// Each copy is checked again just before its deletion, so a `Patch`
/// folder swapped for a link (or a file replaced) since the first check
/// is left alone; only a swap in the moment between that check and the
/// deletion is not caught. A copy that cannot be used up is returned with
/// why, not failed: the original does not check the deletion (0x429a87).
fn use_up_imported(copies: &[&PatchFile], output: &Path) -> Vec<(PathBuf, String)> {
    let mut left = Vec::new();
    for file in copies {
        match check_copy(file, output) {
            Ok(None) => {}
            Ok(Some(path)) => {
                if let Err(error) = std::fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    left.push((path, format!("0x429a82: {error}")));
                }
            }
            Err(reason) => left.push((file.copy.clone(), reason)),
        }
    }
    left
}

/// The skeletons a pool person's temporary actors copy (0x598da3).
/// The first actor is made from the pool's template, so it takes the
/// template's skeleton (0x426e8e). A second actor, made after the age is
/// set (0x426e97, 0x40cc2a), takes the one its profile names, `adult` or
/// `child`. The templates are the resolved definitions the pools can
/// pick (kinds 0x800, 0x200, 0x1000 and 0x400). Each skeleton is looked
/// up by name (0x5a0384) in the avatar registry as the startup scan left
/// it; the pools load an `.ndx` one on first use. A template whose
/// skeleton name cannot be read is kept and reported only if a pool
/// person needs it, so an unrelated definition cannot stop the open.
fn pool_skeletons(
    install: &Install,
    index: &Index,
    catalog: &Catalog,
    registered: &[sims_sim::neighbors::Registered],
) -> Result<pools::Skeletons, BootError> {
    let mut skeletons = pools::Skeletons::default();
    for entry in registered {
        if !(matches!(entry.kind, 0x800 | 0x200 | 0x1000 | 0x400) && entry.resolves) {
            continue;
        }
        // The registry resolves a GUID to its last definition in reload
        // order, but the catalog keeps the index's; with two, which one
        // the registry gives is not followed here.
        let definitions = catalog
            .objects
            .iter()
            .filter(|object| object.guid == entry.guid)
            .count();
        let name = if definitions == 1 {
            skeleton_name(index, catalog, entry.guid).map_err(|error| error.to_string())
        } else {
            Err(format!(
                "{definitions} definitions have the GUID {:#010x}; reading the one the \
                 registry resolves to is unported",
                entry.guid
            ))
        };
        skeletons.templates.insert(entry.guid, name);
    }
    let avatars = AvatarRegistry::load(install)?;
    // The registry as the startup scan left it (0x59f844, 0x584562): which
    // skeletons are loaded, and which an `.ndx` names for loading on first
    // use (0x5a03cd).
    let startup = People::load_each_with_registry(
        index,
        catalog,
        std::iter::empty(),
        &avatars,
        &ArchivePool::new(),
    )?
    .0;
    skeletons.eager = startup
        .skeletons_by_name
        .into_iter()
        .filter_map(|(name, skeleton)| Some((name, skeleton.scales.get(skeleton.place)?.clone())))
        .collect();
    skeletons.indexed = startup.indexed_skeletons;
    skeletons.catalogs = startup.indexed_catalogs;
    Ok(skeletons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_household_moved_off_a_reserved_id_keeps_its_save_inputs() {
        // Family 2000 had a FAMh and a name as read when the Townie
        // wrapper moved it to 4002 and made the Townies at 2000.
        let mut inputs = SaveInputs::default();
        inputs.histories.insert(2000, vec![1, 2, 3]);
        inputs.family_names.insert(2000, "Strays ".to_owned());
        inputs.uninitialized.family_names.insert(2000, 7);
        inputs.histories.insert(5, vec![5]);
        inputs.histories.insert(9, vec![9]);
        let families = [5, 2000, 4002];
        carry_save_inputs(&mut inputs, &[(2000, 4002)], |family| {
            families.contains(&family)
        });
        assert_eq!(
            inputs.histories,
            BTreeMap::from([(5, vec![5]), (4002, vec![1, 2, 3])])
        );
        assert_eq!(
            inputs.family_names,
            BTreeMap::from([(4002, "Strays ".to_owned())])
        );
        assert_eq!(
            inputs.uninitialized.family_names,
            BTreeMap::from([(4002, 7)])
        );
    }

    #[test]
    fn family_names_follow_the_imports_and_the_pools() {
        let name = |text: &str| text.to_owned();
        let mut names = BTreeMap::from([
            (5, name("Five")),
            (9, name("Gone")),
            (2000, name("Moved")),
            (4000, name("Strays")),
            // Deleted, and its ID made again by a pool with no name.
            (3000, name("Deleted")),
        ]);
        let patch = patch_import::Opened {
            removed_families: vec![9, 3000],
            renumbered: Some((4000, 4001)),
            ..Default::default()
        };
        let pools = OpenedPools {
            renumbered: vec![(2000, 4002)],
            family_names: BTreeMap::from([(2000, name("Pool"))]),
            ..OpenedPools::default()
        };
        let kept = [5, 2000, 3000, 4001, 4002];
        carry_family_names(&mut names, &patch, &pools, |family| kept.contains(&family));
        assert_eq!(
            names,
            BTreeMap::from([
                (5, name("Five")),
                (2000, name("Pool")),
                (4001, name("Strays")),
                (4002, name("Moved")),
            ])
        );
    }

    #[test]
    fn the_save_goes_only_into_a_copy_outside_the_install() {
        let top = std::env::temp_dir().join(format!("sims-open-output-{}", std::process::id()));
        let (root, copy) = (top.join("install"), top.join("copy"));
        let (source, other) = (root.join("UserData2"), root.join("UserData3"));
        let outside = top.join("neighborhood");
        for directory in [&source, &other, &copy, &outside] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let check = |directory: &Path, output: &Path| {
            check_output(&root, directory, &std::fs::canonicalize(output).unwrap())
        };
        assert_eq!(check(&source, &copy), Ok(()));
        assert_eq!(check(&outside, &copy), Ok(()));
        for directory in [&source, &outside] {
            assert!(check(directory, directory).unwrap_err().contains("itself"));
        }
        assert!(check(&source, &other).unwrap_err().contains("inside"));
        assert!(check(&outside, &root).unwrap_err().contains("inside"));
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "the paths go into a sorted map")]
    fn the_files_of_an_open_go_out_together_or_not_at_all() {
        let top = std::env::temp_dir().join(format!("sims-open-publish-{}", std::process::id()));
        let (output, elsewhere) = (top.join("output"), top.join("elsewhere"));
        for directory in [
            &output.join("Houses"),
            &output.join("Characters"),
            &elsewhere,
        ] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let file = |folder: &'static str, name: &str, new: bool| OutputFile {
            folder,
            name: name.to_owned(),
            bytes: b"after".to_vec(),
            new,
        };
        let listing = || {
            let mut found = BTreeMap::new();
            for folder in ["", "Houses", "Characters"] {
                for entry in std::fs::read_dir(output.join(folder)).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_file() {
                        found.insert(path.clone(), std::fs::read(&path).unwrap());
                    }
                }
            }
            found
        };
        // House05 is another name of a file elsewhere.
        let house = output.join("Houses/House05.iff");
        std::fs::write(elsewhere.join("House05.iff"), b"before").unwrap();
        std::fs::hard_link(elsewhere.join("House05.iff"), &house).unwrap();
        std::fs::write(output.join("Neighborhood.iff"), b"before").unwrap();
        let files = [
            file("Characters", "User00001.iff", true),
            file("Houses", "House05.iff", false),
        ];

        // The neighborhood's save fails last: every file goes back.
        std::fs::create_dir(output.join("NTemp.iff")).unwrap();
        let before = listing();
        assert!(publish(&output, &files, Some(b"after")).is_err());
        assert_eq!(listing(), before);
        std::fs::remove_dir(output.join("NTemp.iff")).unwrap();

        // A new file never replaces one.
        std::fs::write(output.join("Characters/User00002.iff"), b"before").unwrap();
        let before = listing();
        let taken = [
            file("Houses", "House05.iff", false),
            file("Characters", "User00002.iff", true),
        ];
        assert!(publish(&output, &taken, Some(b"after")).is_err());
        assert_eq!(listing(), before);

        // A file that has one of the names used on the way is left alone.
        for name in [
            "Houses/House05.iff.opening",
            "Characters/User00001.iff.replaced",
        ] {
            std::fs::write(output.join(name), b"someone's").unwrap();
            let before = listing();
            assert!(publish(&output, &files, Some(b"after")).is_err());
            assert_eq!(listing(), before);
            std::fs::remove_file(output.join(name)).unwrap();
        }

        // A replaced file's other name keeps its bytes.
        let (saved, left) = publish(&output, &files, Some(b"after")).unwrap();
        assert_eq!(saved, Some(output.join("Neighborhood.iff")));
        assert!(left.is_empty());
        assert_eq!(std::fs::read(&house).unwrap(), b"after");
        assert_eq!(
            std::fs::read(elsewhere.join("House05.iff")).unwrap(),
            b"before"
        );
        assert_eq!(listing().len(), 4);

        // A folder that is a link is not written through.
        #[cfg(unix)]
        {
            let linked = top.join("linked");
            std::fs::create_dir_all(linked.join("Characters")).unwrap();
            std::os::unix::fs::symlink(&elsewhere, linked.join("Houses")).unwrap();
            assert!(publish(&linked, &files, None).is_err());
            assert_eq!(
                std::fs::read(elsewhere.join("House05.iff")).unwrap(),
                b"before"
            );
            assert!(!linked.join("Characters/User00001.iff").exists());
        }
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn only_a_separate_matching_copy_is_used_up() {
        let root = std::env::temp_dir().join(format!("sims-patch-copies-{}", std::process::id()));
        let (source, output) = (root.join("source"), root.join("output"));
        for directory in [&source, &output] {
            std::fs::create_dir_all(directory.join("Patch")).unwrap();
        }
        std::fs::write(source.join("Patch/A.FAM"), b"family").unwrap();
        let file = |copy: PathBuf| PatchFile {
            copy,
            source: source.join("Patch/A.FAM"),
            bytes: b"family".to_vec(),
        };
        let canonical = std::fs::canonicalize(&output).unwrap();
        // Missing: left alone, as 0x429a87 does not check.
        assert_eq!(
            check_copy(&file(output.join("Patch/A.FAM")), &canonical),
            Ok(None)
        );
        // A different file under the same name is refused.
        std::fs::write(output.join("Patch/A.FAM"), b"other").unwrap();
        let error = check_copy(&file(output.join("Patch/A.FAM")), &canonical).unwrap_err();
        assert!(error.ends_with("differs from the imported file"), "{error}");
        // The copy itself is.
        std::fs::write(output.join("Patch/A.FAM"), b"family").unwrap();
        let copy = check_copy(&file(output.join("Patch/A.FAM")), &canonical).unwrap();
        assert_eq!(copy, Some(canonical.join("Patch/A.FAM")));
        // The source, named as if it were in the output, is refused: by
        // containment here, and by equality when the output holds it.
        let error = check_copy(&file(source.join("Patch/A.FAM")), &canonical).unwrap_err();
        assert!(
            error.ends_with("not a separate copy inside the output"),
            "{error}"
        );
        let around = std::fs::canonicalize(&root).unwrap();
        let error = check_copy(&file(source.join("Patch/A.FAM")), &around).unwrap_err();
        assert!(
            error.ends_with("not a separate copy inside the output"),
            "{error}"
        );
        // Used up: gone, and the source kept.
        let copies = [file(output.join("Patch/A.FAM"))];
        let left = use_up_imported(&[&copies[0]], &canonical);
        assert!(left.is_empty(), "{left:?}");
        assert!(!output.join("Patch/A.FAM").exists() && source.join("Patch/A.FAM").exists());
        // A `Patch` folder swapped for a link to the source after the first
        // check: the second check refuses it, and the source is kept.
        #[cfg(unix)]
        {
            std::fs::remove_dir(output.join("Patch")).unwrap();
            std::os::unix::fs::symlink(source.join("Patch"), output.join("Patch")).unwrap();
            let left = use_up_imported(&[&copies[0]], &canonical);
            assert_eq!(left.len(), 1, "{left:?}");
            assert!(source.join("Patch/A.FAM").exists());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
