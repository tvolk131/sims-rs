//! The ordered suit and texture names used by family import.
use crate::file_table::Table;
use crate::index::MountedFiles;
use crate::pool::{ArchivePool, worker_count};
use crate::search_paths;
use crate::{Error, Expansions, Install, Resource, Result};
use sims_formats::avatar::catalog::Binary;
use sims_formats::avatar::index::{IndexReader, Kind};
use sims_formats::avatar::read_cmx;
use sims_formats::far::encode_name;
use sims_formats::iff::Iff;
use sims_formats::strings::decode;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Appearance inputs at startup for the Windows CD installation. Load once
/// and reuse for all calls to [`crate::family_import::refresh_outfits`].
#[derive(Debug, Clone)]
pub struct ImportWardrobe {
    pub(crate) suits: Vec<Vec<u8>>,
    pub(crate) textures: Vec<Vec<u8>>,
}

/// A mounted directory entry carrying both its exact [`MountedFiles`] key
/// (raw bytes ending in `\`) and a human-readable label for diagnostics.
#[derive(Debug, Clone)]
pub(crate) struct MountedDir {
    pub(crate) key: Vec<u8>,
    pub(crate) label: String,
}

impl MountedDir {
    pub(crate) fn from_path(files: &MountedFiles, path: &str) -> Result<Self> {
        Ok(Self {
            key: files.mount_key(path)?,
            label: path.to_owned(),
        })
    }

    pub(crate) fn from_raw_key(key: Vec<u8>) -> Self {
        let trimmed = key.strip_suffix(b"\\").unwrap_or(&key);
        let label = String::from_utf8_lossy(trimmed).replace('\\', "/");
        Self { key, label }
    }
}

/// Mounted startup directories and the original's avatar search paths
/// (`0x43ae81`, `0x5835ed`): `appearance` holds the folders scanned eagerly
/// by `0x59f844`, `indexed` holds the folders whose `.ndx` catalogs are
/// registered by `0x584562` → `0x5a0212` → `0x59fc48`.
pub(crate) struct AvatarPaths {
    pub(crate) files: MountedFiles,
    pub(crate) appearance: Vec<MountedDir>,
    pub(crate) indexed: Vec<MountedDir>,
    pub(crate) texture_paths: Vec<MountedDir>,
    pub(crate) provider_diagnostics: BTreeMap<String, String>,
}

/// Replays the startup file mounts (`0x43ae81`), download providers
/// (`0x43bdc5`), texture paths (`0x414633`) and avatar search paths
/// (`0x5835ed`). Shared by [`ImportWardrobe::load`] and
/// [`crate::people::AvatarRegistry`]. When `strict_archives` is false,
/// unreadable FAR archives are skipped during directory scanning as at
/// `0x5ba8d6`.
pub(crate) fn mount_avatar_paths(
    install: &Install,
    strict_archives: bool,
    pool: &ArchivePool,
) -> Result<AvatarPaths> {
    let mut files = MountedFiles::new(strict_archives);
    let root = &install.root;
    for directory in ["GameData/Global", "GameData/Objects", Install::USER_OBJECTS] {
        files.register(root, directory, true, strict_archives)?;
    }
    for (bit, directory, _) in Expansions::ALL {
        if install.expansions.contains(bit) {
            files.register(root, directory, true, strict_archives)?;
        }
    }
    if install.expansions.0 > 3 {
        files.register(root, "ExpansionShared", true, strict_archives)?;
        files.register(root, "TemplateNPCs", false, strict_archives)?;
    }
    files.register(root, "Downloads", true, strict_archives)?;
    let mut provider_diagnostics = BTreeMap::new();
    let providers = download_providers(
        install,
        &files,
        pool,
        strict_archives,
        &mut provider_diagnostics,
    )?;
    let mut texture_paths = texture_paths(&mut files, install, strict_archives)?;
    texture_paths.extend(providers.iter().cloned());
    // 0x413ccc joins the texture folders with `;` and splits them again
    // (0x41505c) without mounting what the split adds.
    let texture_paths = reparse(&mut files, root, texture_paths, false, strict_archives)?;
    let (appearance, indexed) = appearance_paths(&mut files, install, providers, strict_archives)?;
    Ok(AvatarPaths {
        files,
        appearance,
        indexed,
        texture_paths,
        provider_diagnostics,
    })
}

impl ImportWardrobe {
    /// Constructs an ordered wardrobe from explicit suit and texture lists
    /// (in exact native table/cache order), for synthetic tests.
    pub fn from_ordered_names(suits: Vec<Vec<u8>>, textures: Vec<Vec<u8>>) -> Self {
        Self { suits, textures }
    }

    /// The cached suit names (`0x6e48a0`), in Windows-1252 bytes.
    pub fn suits(&self) -> &[Vec<u8>] {
        &self.suits
    }

    /// The cached texture names (`0x6e48b0`), in Windows-1252 bytes.
    pub fn textures(&self) -> &[Vec<u8>] {
        &self.textures
    }

    /// Returns a copy of this wardrobe with its suit list replaced by the
    /// shared live `0x409255` (`0x6e48a0`) scan snapshot.
    pub fn with_suits(&self, suits: Vec<Vec<u8>>) -> Self {
        Self {
            suits,
            textures: self.textures.clone(),
        }
    }

    /// Replays the startup file tables (0x43ae81), avatar catalogs (0x5835ed)
    /// and texture cache (0x414633, 0x40895a).
    pub fn load(install: &Install) -> Result<Self> {
        let pool = ArchivePool::new();
        let AvatarPaths {
            files,
            appearance,
            indexed,
            texture_paths,
            provider_diagnostics: _,
        } = mount_avatar_paths(install, true, &pool)?;

        // 0x59f844 loads all CMX before BCF. 0x584562 then adds the indexed
        // names, including entries whose catalog has yet to be opened.
        let mut registry = Table::default();
        for extension in [b".cmx", b".bcf"] {
            for (_, source) in resources(&files, &appearance, extension)? {
                let bytes = source.read_with(&pool)?;
                let register = |name: &str, registry: &mut Table| {
                    let name = encode_name(name).ok_or_else(|| {
                        Error::Unsupported(format!(
                            "0x59f844 suit name is outside Windows-1252: {name}"
                        ))
                    })?;
                    registry.insert_name(name);
                    Ok(())
                };
                if extension == b".cmx" {
                    for suit in read_cmx(&bytes)
                        .map_err(|error| catalog_error(install, "0x594d73", &source, error))?
                        .appearances
                    {
                        register(&suit.name, &mut registry)?;
                    }
                } else {
                    let mut binary = Binary::new(&bytes);
                    for kind in [Kind::Skeleton, Kind::Appearance] {
                        let fail = |error| catalog_error(install, "0x595140", &source, error);
                        let Some(count) = binary.count(kind).map_err(fail)? else {
                            break;
                        };
                        for _ in 0..count {
                            let record = binary.read(kind).map_err(fail)?;
                            if kind == Kind::Appearance {
                                register(record.name(), &mut registry)?;
                            }
                        }
                    }
                }
            }
        }
        for (_, source) in resources(&files, &indexed, b".ndx")? {
            for entry in IndexReader::new(&source.read_with(&pool)?) {
                let entry =
                    entry.map_err(|error| catalog_error(install, "0x59fc48", &source, error))?;
                if entry.kind == Kind::Appearance {
                    registry.insert_name(entry.name);
                }
            }
        }
        let suits = registry
            .iter()
            // 0x409255 checks the lowercase prefix before the bounded copy.
            .filter(|name| !name.starts_with(b"suit-"))
            .map(|name| name[..name.len().min(63)].to_vec())
            .collect();

        let mut textures = Vec::new();
        for extension in [b".bmp", b".tga"] {
            textures.extend(
                listed_names(&files, &texture_paths, extension)?
                    .into_iter()
                    .map(|mut name| {
                        name.truncate(63);
                        name
                    }),
            );
        }
        Ok(Self { suits, textures })
    }

    /// As [`ImportWardrobe::load`], but skips unreadable FAR archives
    /// (`0x5ba8d6`) and records corrupt `.cmx`/`.bcf`/`.ndx` catalogs into the
    /// returned error map instead of failing boot.
    pub fn load_lenient(install: &Install) -> Result<(Self, BTreeMap<String, String>)> {
        Self::load_lenient_with_pool(install, &ArchivePool::new())
    }

    /// Like [`ImportWardrobe::load_lenient`], reusing open FAR archive handles
    /// from `pool` and decoding `.cmx`/`.bcf` catalogs in parallel while
    /// preserving exact startup insertion order into the native hash table.
    pub fn load_lenient_with_pool(
        install: &Install,
        pool: &ArchivePool,
    ) -> Result<(Self, BTreeMap<String, String>)> {
        let AvatarPaths {
            files,
            appearance,
            indexed,
            texture_paths,
            provider_diagnostics,
        } = mount_avatar_paths(install, false, pool)?;

        let mut registry = Table::default();
        let mut errors = provider_diagnostics;
        for extension in [b".cmx", b".bcf"] {
            let sources = resources(&files, &appearance, extension)?;
            let is_cmx = extension == b".cmx";
            let decode_one =
                |(_, source): &(Vec<u8>, Resource)| -> (String, Vec<Vec<u8>>, Option<String>) {
                    let location = source.location(&install.root);
                    if !is_cmx {
                        match source.read_head_with(pool, 8) {
                            Ok(head) if head.len() == 8 && head == [0; 8] => {
                                return (location, Vec::new(), None);
                            }
                            Ok(_) => {}
                            Err(error) => return (location, Vec::new(), Some(error.to_string())),
                        }
                    }
                    let bytes = match source.read_with(pool) {
                        Ok(bytes) => bytes,
                        Err(error) => return (location, Vec::new(), Some(error.to_string())),
                    };
                    let mut names = Vec::new();
                    if is_cmx {
                        match read_cmx(&bytes) {
                            Ok(catalog) => {
                                for suit in catalog.appearances {
                                    if let Some(name) = encode_name(&suit.name) {
                                        names.push(name);
                                    }
                                }
                                (location, names, None)
                            }
                            Err(error) => (location, names, Some(error.to_string())),
                        }
                    } else {
                        let mut binary = Binary::new(&bytes);
                        let mut err = None;
                        for kind in [Kind::Skeleton, Kind::Appearance] {
                            let count = match binary.count(kind) {
                                Ok(Some(count)) => count,
                                Ok(None) => break,
                                Err(error) => {
                                    err = Some(error.to_string());
                                    break;
                                }
                            };
                            let mut failed = false;
                            for _ in 0..count {
                                match binary.read(kind) {
                                    Ok(record) => {
                                        if kind == Kind::Appearance
                                            && let Some(name) = encode_name(record.name())
                                        {
                                            names.push(name);
                                        }
                                    }
                                    Err(error) => {
                                        err = Some(error.to_string());
                                        failed = true;
                                        break;
                                    }
                                }
                            }
                            if failed {
                                break;
                            }
                        }
                        (location, names, err)
                    }
                };
            let workers = worker_count(sources.len());
            let decoded: Vec<(String, Vec<Vec<u8>>, Option<String>)> = if workers <= 1 {
                sources.iter().map(decode_one).collect()
            } else {
                let chunk_size = sources.len().div_ceil(workers);
                std::thread::scope(|scope| {
                    let handles: Vec<_> = sources
                        .chunks(chunk_size)
                        .map(|chunk| {
                            scope.spawn(move || chunk.iter().map(decode_one).collect::<Vec<_>>())
                        })
                        .collect();
                    let mut out = Vec::with_capacity(sources.len());
                    for handle in handles {
                        out.extend(handle.join().expect("import wardrobe worker panicked"));
                    }
                    out
                })
            };
            for (location, names, err) in decoded {
                for name in names {
                    registry.insert_name(name);
                }
                if let Some(error) = err {
                    errors.insert(location, error);
                }
            }
        }
        for (_, source) in resources(&files, &indexed, b".ndx")? {
            let location = source.location(&install.root);
            let bytes = match source.read_with(pool) {
                Ok(bytes) => bytes,
                Err(error) => {
                    errors.insert(location, error.to_string());
                    continue;
                }
            };
            for entry in IndexReader::new(&bytes) {
                match entry {
                    Ok(entry) if entry.kind == Kind::Appearance => {
                        registry.insert_name(entry.name);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        errors.insert(location.clone(), error.to_string());
                    }
                }
            }
        }
        let suits = registry
            .iter()
            .filter(|name| !name.starts_with(b"suit-"))
            .map(|name| name[..name.len().min(63)].to_vec())
            .collect();

        let mut textures = Vec::new();
        for extension in [b".bmp", b".tga"] {
            textures.extend(
                listed_names(&files, &texture_paths, extension)?
                    .into_iter()
                    .map(|mut name| {
                        name.truncate(63);
                        name
                    }),
            );
        }
        Ok((Self { suits, textures }, errors))
    }

    /// Number of human body (`head == false`, `0x409663`) or head
    /// (`head == true`, `0x40a364`) entries in native wardrobe order.
    pub fn count(&self, head: bool, female: bool, child: bool, skin: &str) -> usize {
        let Some(skin_bytes) = encode_name(&skin.to_ascii_lowercase()) else {
            return 0;
        };
        let (first, length) = if head { (b'c', 6usize) } else { (b'b', 9usize) };
        let sex = if female { b'f' } else { b'm' };
        let age = if child { b'c' } else { b'a' };
        let mut total = 0usize;
        for suit in &self.suits {
            if suit.len() < length
                || !suit[0].eq_ignore_ascii_case(&first)
                || !(suit[4].eq_ignore_ascii_case(&sex) || suit[4].eq_ignore_ascii_case(&b'u'))
                || !suit[5].eq_ignore_ascii_case(&age)
                || (head && suit[1].eq_ignore_ascii_case(&b't'))
            {
                continue;
            }
            let mut prefix = suit[..length].to_ascii_lowercase();
            prefix.extend_from_slice(&skin_bytes);
            total += self
                .textures
                .iter()
                .filter(|t| {
                    t.len() >= prefix.len() && t[..prefix.len()].eq_ignore_ascii_case(&prefix)
                })
                .count();
        }
        total
    }

    /// Picks the `index`-th human body (`head == false`) or head (`head == true`)
    /// entry in native `0x409255`/`0x40895a` order, returning
    /// `(suit_name_63_lower, formatted_row)`.
    pub fn pick(
        &self,
        head: bool,
        female: bool,
        child: bool,
        skin: &str,
        mut index: usize,
    ) -> Option<(String, String)> {
        let skin_bytes = encode_name(&skin.to_ascii_lowercase())?;
        let (first, length, tag) = if head {
            (b'c', 6usize, "HEAD-HEAD")
        } else {
            (b'b', 9usize, "BODY")
        };
        let sex = if female { b'f' } else { b'm' };
        let age = if child { b'c' } else { b'a' };
        for suit in &self.suits {
            if suit.len() < length
                || !suit[0].eq_ignore_ascii_case(&first)
                || !(suit[4].eq_ignore_ascii_case(&sex) || suit[4].eq_ignore_ascii_case(&b'u'))
                || !suit[5].eq_ignore_ascii_case(&age)
                || (head && suit[1].eq_ignore_ascii_case(&b't'))
            {
                continue;
            }
            let mut prefix = suit[..length].to_ascii_lowercase();
            prefix.extend_from_slice(&skin_bytes);
            for tex in &self.textures {
                if tex.len() >= prefix.len() && tex[..prefix.len()].eq_ignore_ascii_case(&prefix) {
                    if index == 0 {
                        let suit_str: String = decode(suit, 1)
                            .to_ascii_lowercase()
                            .chars()
                            .take(63)
                            .collect();
                        let tex_str = decode(tex, 1);
                        // 0x409843/0x409851/0x472f41 caps the complete
                        // `BODY=<tex>` / `HEAD-HEAD=<tex>` descriptor at 63 bytes.
                        let desc_63: String = format!("{tag}={tex_str}").chars().take(63).collect();
                        let row = format!("{suit_str},{desc_63}");
                        return Some((suit_str, row));
                    }
                    index -= 1;
                }
            }
        }
        None
    }

    /// Number of pet body entries (`0x409663`) in native wardrobe order.
    pub fn count_pet(&self, cat: bool) -> usize {
        let species = if cat { b"cat" } else { b"dog" };
        let mut total = 0usize;
        for suit in &self.suits {
            if suit.len() < 7
                || !suit[0].eq_ignore_ascii_case(&b'b')
                || !suit[4..7].eq_ignore_ascii_case(species)
            {
                continue;
            }
            let prefix = &suit[..7];
            total += self
                .textures
                .iter()
                .filter(|t| t.len() >= 7 && t[..7].eq_ignore_ascii_case(prefix))
                .count();
        }
        total
    }

    /// Picks the `index`-th pet body entry (`0x409663`) in native
    /// `0x409255`/`0x40895a` order, returning
    /// `(suit_name_63_lower, formatted_row)`.
    pub fn pick_pet(&self, cat: bool, mut index: usize) -> Option<(String, String)> {
        let species = if cat { b"cat" } else { b"dog" };
        for suit in &self.suits {
            if suit.len() < 7
                || !suit[0].eq_ignore_ascii_case(&b'b')
                || !suit[4..7].eq_ignore_ascii_case(species)
            {
                continue;
            }
            let prefix = &suit[..7];
            for tex in &self.textures {
                if tex.len() >= 7 && tex[..7].eq_ignore_ascii_case(prefix) {
                    if index == 0 {
                        let suit_str: String = decode(suit, 1)
                            .to_ascii_lowercase()
                            .chars()
                            .take(63)
                            .collect();
                        let tex_str = decode(tex, 1);
                        let desc_63: String = format!("BODY={tex_str}").chars().take(63).collect();
                        let row = format!("{suit_str},{desc_63}");
                        return Some((suit_str, row));
                    }
                    index -= 1;
                }
            }
        }
        None
    }

    /// Whether the native-ordered pet body wardrobe list (`0x409663`) for
    /// `cat` (`true` = cat, `false` = dog) contains an entry equal
    /// (case-insensitively on 63-byte suit and complete `BODY=` descriptor
    /// buffers, `0x472f92`) to `raw_row`, returning the matched 63-byte
    /// `(suit_lower, formatted_row)` when found.
    pub fn find_pet_outfit(&self, cat: bool, raw_row: &str) -> Option<(String, String)> {
        let row_255: String = raw_row.chars().take(255).collect();
        let before_semi = row_255.split(';').next().unwrap_or(&row_255);
        let (raw_suit, raw_tex) = before_semi.split_once(',')?;
        let row_suit: String = raw_suit.to_ascii_lowercase().chars().take(63).collect();
        let row_tex: String = raw_tex.to_ascii_lowercase().chars().take(63).collect();
        let species = if cat { b"cat" } else { b"dog" };
        for suit in &self.suits {
            if suit.len() < 7
                || !suit[0].eq_ignore_ascii_case(&b'b')
                || !suit[4..7].eq_ignore_ascii_case(species)
            {
                continue;
            }
            let suit_str: String = decode(suit, 1)
                .to_ascii_lowercase()
                .chars()
                .take(63)
                .collect();
            if suit_str != row_suit {
                continue;
            }
            let prefix = &suit[..7];
            for tex in &self.textures {
                if tex.len() >= 7 && tex[..7].eq_ignore_ascii_case(prefix) {
                    let tex_str = decode(tex, 1);
                    let desc_63: String = format!("BODY={tex_str}").chars().take(63).collect();
                    if desc_63.to_ascii_lowercase() == row_tex {
                        return Some((suit_str.clone(), format!("{suit_str},{desc_63}")));
                    }
                }
            }
        }
        None
    }

    /// Whether the native-ordered human wardrobe list for `(head, female,
    /// child, skin)` contains an entry equal (case-insensitively on 63-byte
    /// suit and complete texture descriptor buffers, `0x472f92`) to `raw_row`,
    /// returning the matched 63-byte `(suit_lower, formatted_row)` when found.
    pub fn find_outfit(
        &self,
        head: bool,
        female: bool,
        child: bool,
        skin: &str,
        raw_row: &str,
    ) -> Option<(String, String)> {
        let row_255: String = raw_row.chars().take(255).collect();
        let before_semi = row_255.split(';').next().unwrap_or(&row_255);
        let (raw_suit, raw_tex) = before_semi.split_once(',')?;
        let row_suit: String = raw_suit.to_ascii_lowercase().chars().take(63).collect();
        let row_tex: String = raw_tex.to_ascii_lowercase().chars().take(63).collect();
        let skin_bytes = encode_name(&skin.to_ascii_lowercase())?;
        let (first, length, tag) = if head {
            (b'c', 6usize, "HEAD-HEAD")
        } else {
            (b'b', 9usize, "BODY")
        };
        let sex = if female { b'f' } else { b'm' };
        let age = if child { b'c' } else { b'a' };
        for suit in &self.suits {
            if suit.len() < length
                || !suit[0].eq_ignore_ascii_case(&first)
                || !(suit[4].eq_ignore_ascii_case(&sex) || suit[4].eq_ignore_ascii_case(&b'u'))
                || !suit[5].eq_ignore_ascii_case(&age)
                || (head && suit[1].eq_ignore_ascii_case(&b't'))
            {
                continue;
            }
            let suit_str: String = decode(suit, 1)
                .to_ascii_lowercase()
                .chars()
                .take(63)
                .collect();
            if suit_str != row_suit {
                continue;
            }
            let mut prefix = suit[..length].to_ascii_lowercase();
            prefix.extend_from_slice(&skin_bytes);
            for tex in &self.textures {
                if tex.len() >= prefix.len() && tex[..prefix.len()].eq_ignore_ascii_case(&prefix) {
                    let tex_str = decode(tex, 1);
                    let desc_63: String = format!("{tag}={tex_str}").chars().take(63).collect();
                    if desc_63.to_ascii_lowercase() == row_tex {
                        return Some((suit_str.clone(), format!("{suit_str},{desc_63}")));
                    }
                }
            }
        }
        None
    }
}

fn catalog_error(
    install: &Install,
    address: &str,
    source: &Resource,
    error: sims_formats::Error,
) -> Error {
    Error::format(
        &format!("{address} {}", source.location(&install.root)),
        error,
    )
}

/// At 0x43bdc5, the final registered OBJD for a resource contributes its
/// directory when category & 3 is 2. Only Downloads has that category
/// (0x43c609). A resource contributes once if any OBJD survived the +0x20
/// filter at registration, so its directory first appears in file walk order.
///
/// Registration goes through the object cache (0x43b89c → 0x43e44b), which
/// keys a file by its name alone ([`crate::Catalog::build`]). A download
/// file whose key the cache holds adds nothing, a name the cache cannot
/// open adds nothing, and `<name>.iff.iff` registers its sibling's
/// definitions. When any download file's key matches another file's that
/// the scan meets before it (`GameData/Global`, `GameData/Objects`, the user
/// objects or an earlier download), or its name does not open as itself
/// ([`crate::catalog::opens`]), the catalog is replayed (`cached_providers`)
/// and only the folders of the download files that register a definition
/// there are providers. The people of the user data, which 0x43c609 scans
/// before `Downloads`, are not replayed.
///
/// A file passed over for its key is still opened when the file holding
/// that key registered nothing and was let go (0x43ba46) before the scan
/// reached it. The replay tells which: those are read and checked here as
/// any other download file is, so one that does not parse fails a strict
/// load and is a diagnostic of a lenient one.
fn download_providers(
    install: &Install,
    files: &MountedFiles,
    pool: &ArchivePool,
    strict: bool,
    diagnostics: &mut BTreeMap<String, String>,
) -> Result<Vec<MountedDir>> {
    let root = &install.root;
    let mut providers = Vec::new();
    let mut seen = BTreeSet::new();
    let downloads = files.objects_with_dir_keys("Downloads")?;
    let mut keys: BTreeSet<Vec<u8>> = BTreeSet::from([crate::catalog::cache_key("Global")]);
    for directory in ["GameData/Global", "GameData/Objects", Install::USER_OBJECTS] {
        for (_, source) in files.objects_with_dir_keys(directory)? {
            if let Some(stem) = iff_stem(&source) {
                keys.insert(crate::catalog::cache_key(&stem));
            }
        }
    }
    // The files the cache does not open as themselves: a name it opens
    // otherwise or not at all, or a key it already holds. They are not
    // read here (0x43e44b never reads them), and the cache is replayed.
    let mut passed_over = BTreeSet::new();
    let mut download_keys = BTreeSet::new();
    let mut shared_keys = BTreeSet::new();
    // Which of two download files of one key the scan meets first depends
    // on how the folders' names sort, which the replay need not match, so a
    // file sharing its key with another download is not taken as reopened.
    for (_, source) in &downloads {
        if let Some(stem) = iff_stem(source) {
            let key = crate::catalog::cache_key(&stem);
            if !download_keys.insert(key.clone()) {
                shared_keys.insert(key.clone());
            }
            if crate::catalog::opens(stem.as_bytes()) != crate::catalog::Opens::Itself
                || !keys.insert(key.clone())
            {
                passed_over.insert(source.location(root));
            }
        }
    }
    let shared: BTreeSet<String> = downloads
        .iter()
        .filter(|(_, source)| {
            iff_stem(source)
                .is_some_and(|stem| shared_keys.contains(&crate::catalog::cache_key(&stem)))
        })
        .map(|(_, source)| source.location(root))
        .collect();
    let mut replayed = None;
    let mut reopened = BTreeSet::new();
    if !passed_over.is_empty() {
        match cached_providers(install, &downloads, pool) {
            Ok((providers, opened)) => {
                replayed = Some(providers);
                reopened = opened;
            }
            Err(error) => {
                diagnostics
                    .entry("Downloads".to_owned())
                    .or_insert_with(|| format!("the object cache cannot be replayed: {error}"));
            }
        }
    }
    for (dir_key, source) in downloads.iter().cloned() {
        if !source.file_name().to_ascii_lowercase().ends_with(".iff") {
            continue;
        }
        let location = source.location(root);
        if passed_over.contains(&location)
            && (shared.contains(&location) || !reopened.contains(&source.canonical_location(root)))
        {
            continue;
        }
        let fail = |error| Error::format(&format!("0x43b89c {location}"), error);
        let bytes = match source.read_with(pool) {
            Ok(bytes) => bytes,
            Err(error) if !strict => {
                diagnostics
                    .entry(location)
                    .or_insert_with(|| error.to_string());
                continue;
            }
            Err(error) => return Err(error),
        };
        let iff = match Iff::parse(bytes) {
            Ok(iff) => iff,
            Err(error) if !strict => {
                diagnostics
                    .entry(location)
                    .or_insert_with(|| error.to_string());
                continue;
            }
            Err(error) => return Err(fail(error)),
        };
        let definitions = match iff.resource_order(b"OBJD") {
            Ok(definitions) => definitions,
            Err(error) if !strict => {
                diagnostics
                    .entry(location)
                    .or_insert_with(|| error.to_string());
                continue;
            }
            Err(error) => return Err(fail(error)),
        };
        if definitions.len() >= i16::MAX as usize {
            let reason = format!("0x43b89c OBJD ordinal overflow in {location}");
            if !strict {
                diagnostics.entry(location).or_insert(reason);
                continue;
            }
            return Err(Error::Unsupported(reason));
        }
        let mut registered = false;
        let mut bad_objd = false;
        for definition in definitions {
            let data = iff.data(definition);
            if data.len() < 4 {
                let reason = format!("0x43b89c short OBJD in {location}");
                if !strict {
                    diagnostics.entry(location.clone()).or_insert(reason);
                    bad_objd = true;
                    break;
                }
                return Err(Error::Unsupported(reason));
            }
            // The definition loader zero-fills bytes past the original end.
            registered |= data.iter().skip(0x20).take(2).all(|&byte| byte == 0);
        }
        if bad_objd || !registered {
            continue;
        }
        if seen.insert(dir_key.clone()) {
            providers.push(MountedDir::from_raw_key(dir_key));
        }
    }
    Ok(replayed.unwrap_or(providers))
}

/// The name of `source` without its last `.iff`, compared ignoring case,
/// as 0x43b89c asks the cache for it; None for a file not ending in `.iff`.
fn iff_stem(source: &Resource) -> Option<String> {
    let name = source.file_name();
    let cut = name.len().checked_sub(4)?;
    (name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(".iff"))
        .then(|| name[..cut].to_owned())
}

/// [`download_providers`] through the catalog's object cache: the folders
/// of the download files that register a definition, in the order they
/// register their first, and the canonical locations of the download
/// files the cache opened as themselves.
fn cached_providers(
    install: &Install,
    downloads: &[(Vec<u8>, Resource)],
    pool: &ArchivePool,
) -> Result<(Vec<MountedDir>, BTreeSet<String>)> {
    let index = crate::Index::build(install)?;
    let (catalog, opened) = crate::Catalog::build_recording_opened(&index, pool)?;
    let dir_keys: BTreeMap<String, &Vec<u8>> = downloads
        .iter()
        .map(|(dir_key, source)| (source.canonical_location(&install.root), dir_key))
        .collect();
    let mut providers = Vec::new();
    let mut seen = BTreeSet::new();
    for object in &catalog.objects {
        let location = index.resources[object.resource].canonical_location(&index.root);
        if let Some(&dir_key) = dir_keys.get(&location)
            && seen.insert(dir_key.clone())
        {
            providers.push(MountedDir::from_raw_key(dir_key.clone()));
        }
    }
    // A location two download files share (names that differ only in
    // bytes the location does not keep) tells neither apart: neither is
    // taken as opened.
    let mut shared = BTreeSet::new();
    let mut locations = BTreeSet::new();
    for (_, source) in downloads {
        let location = source.canonical_location(&install.root);
        if !locations.insert(location.clone()) {
            shared.insert(location);
        }
    }
    let opened = opened
        .into_iter()
        .map(|number| index.resources[number].canonical_location(&index.root))
        .filter(|location| dir_keys.contains_key(location) && !shared.contains(location))
        .collect();
    Ok((providers, opened))
}

fn texture_paths(
    files: &mut MountedFiles,
    install: &Install,
    strict_archives: bool,
) -> Result<Vec<MountedDir>> {
    let mut paths = Vec::new();
    if install.expansions.0 > 3 {
        paths.extend(
            [
                "ExpansionShared/Accessories",
                "ExpansionShared/Skins",
                "ExpansionShared/SkinsBuy",
                "TemplateNPCs",
            ]
            .map(str::to_owned),
        );
    }
    for (bit, directory, _) in Expansions::ALL.into_iter().skip(1).rev() {
        if install.expansions.contains(bit) {
            paths.extend(["Accessories", "Skins"].map(|child| format!("{directory}/{child}")));
        }
    }
    if install.expansions.contains(1) {
        paths.push("ExpansionPack/ExpansionPackAssets".into());
    }
    paths.extend(["GameData/Skins", "GameData/Textures2", "GameData/Textures"].map(str::to_owned));
    let mut mounted = Vec::with_capacity(paths.len());
    for path in &paths {
        files.register(
            &install.root,
            path,
            path == "GameData/Skins",
            strict_archives,
        )?;
        mounted.push(MountedDir::from_path(files, path)?);
    }
    Ok(mounted)
}

fn appearance_paths(
    files: &mut MountedFiles,
    install: &Install,
    providers: Vec<MountedDir>,
    strict_archives: bool,
) -> Result<(Vec<MountedDir>, Vec<MountedDir>)> {
    let root = &install.root;
    let mut static_appearance = vec!["GameData/Skins".to_owned()];
    for name in ["cmx".to_owned()]
        .into_iter()
        .chain((2..=10).map(|i| format!("cmx{i}")))
        .chain(
            [
                "cmxpreview",
                "People1",
                "People2",
                "Accessories1",
                "Accessories2",
            ]
            .map(str::to_owned),
        )
    {
        let path = format!("GameData/{name}");
        if files.exists(root, &path)? {
            static_appearance.push(path);
        }
    }
    if install.expansions.0 > 3 {
        static_appearance.extend(
            [
                "ExpansionShared/Skins",
                "ExpansionShared/SkinsBuy",
                "ExpansionShared/Animations",
                "ExpansionShared/Skeletons",
                "TemplateNPCs",
                "ExpansionShared/Accessories",
            ]
            .map(str::to_owned),
        );
    }
    for (bit, directory, _) in Expansions::ALL.into_iter().skip(1).rev() {
        if install.expansions.contains(bit) {
            static_appearance.extend(
                ["Skins", "Animations", "Accessories"].map(|child| format!("{directory}/{child}")),
            );
        }
    }
    if install.expansions.contains(1) {
        static_appearance
            .extend(["ExpansionPack", "ExpansionPack/ExpansionPackAssets"].map(str::to_owned));
    }
    let mut static_indexed = Vec::new();
    if files.exists(root, "GameData/Animation")? {
        static_indexed.push("GameData/Animation".to_owned());
    }
    for path in static_appearance.iter().chain(&static_indexed) {
        files.register(root, path, true, strict_archives)?;
    }
    let mut appearance = Vec::with_capacity(static_appearance.len() + providers.len());
    for path in &static_appearance {
        appearance.push(MountedDir::from_path(files, path)?);
    }
    let mut indexed = Vec::with_capacity(static_indexed.len() + providers.len());
    for path in &static_indexed {
        indexed.push(MountedDir::from_path(files, path)?);
    }
    let mut loose = Vec::new();
    for provider in providers {
        let trimmed = provider.key.strip_suffix(b"\\").unwrap_or(&provider.key);
        let name = trimmed.rsplit(|&b| b == b'\\').next().unwrap_or(trimmed);
        let stem = match name.iter().rposition(|&b| b == b'.') {
            Some(dot) => &name[..dot],
            None => name,
        };
        let mut ndx = Vec::with_capacity(stem.len() + 4);
        ndx.extend_from_slice(stem);
        ndx.extend_from_slice(b".ndx");
        if files.entry_exists_in_key(&provider.key, &ndx) {
            indexed.push(provider);
        } else {
            loose.push(provider);
        }
    }
    appearance.extend(loose.into_iter().rev());
    // 0x5835ed joins each list with `;`, splits it again (0x5842f1,
    // 0x5844a2) and mounts every entry not mounted yet (0x5b942d(path, 1, 1)).
    let appearance = reparse(files, root, appearance, true, strict_archives)?;
    let indexed = reparse(files, root, indexed, true, strict_archives)?;
    Ok((appearance, indexed))
}

/// The folders `dirs` as the original's path list holds them after it
/// joins them with `;` and splits the string again ([`search_paths::split`]).
/// The texture list is joined with `;` between folders (`0x413ccc`); the
/// avatar lists put a `;` after each and drop the last one (`0x5835ed`,
/// `0x5842c6`, `0x584477`), which is the same string, since every folder
/// here ends in `\`. So the list comes back unchanged unless a folder's
/// name holds a `;`: then its pieces are separate folders, each mounted
/// (recursively, with its archives) when `mount` is set and it is not
/// mounted yet.
///
/// An empty list stays empty. The original hands its empty string to the
/// constructor, which reads past the terminator (see [`search_paths::split`]).
fn reparse(
    files: &mut MountedFiles,
    root: &Path,
    dirs: Vec<MountedDir>,
    mount: bool,
    strict_archives: bool,
) -> Result<Vec<MountedDir>> {
    if dirs.is_empty() {
        return Ok(dirs);
    }
    let joined = dirs
        .iter()
        .map(|dir| dir.key.as_slice())
        .collect::<Vec<_>>()
        .join(&b';');
    let mut parsed = Vec::with_capacity(dirs.len());
    for entry in search_paths::split(&joined)? {
        // A folder already on the list comes back as it went in, and one
        // already mounted is not mounted again (0x58434e, 0x5844ff ask the
        // mount table first), whatever its parts: an archive member's
        // folder may hold a `.` part.
        if let Some(key) = entry.strip_prefix(b".\\").map(crate::file_table::key) {
            if let Some(dir) = dirs.iter().find(|dir| dir.key == key) {
                parsed.push(dir.clone());
                continue;
            }
            if files.has_directory(&key) {
                parsed.push(MountedDir::from_raw_key(key));
                continue;
            }
        }
        let key = search_paths::mount_key(&entry)?;
        let path = folder_path(files, &key)?;
        if mount {
            files.register(root, &path, true, strict_archives)?;
        }
        parsed.push(MountedDir::from_path(files, &path)?);
    }
    Ok(parsed)
}

/// The root-relative path whose [`MountedFiles::mount_key`] is `key`: the
/// key read as UTF-8 when that spells it (a lenient mount keeps a name
/// outside Windows-1252 as the bytes the file system gives), else as
/// Windows-1252.
fn folder_path(files: &MountedFiles, key: &[u8]) -> Result<String> {
    let trimmed = key.strip_suffix(b"\\").unwrap_or(key);
    let utf8 = std::str::from_utf8(trimmed).ok().map(str::to_owned);
    [utf8, Some(decode(trimmed, 1))]
        .into_iter()
        .flatten()
        .map(|text| text.replace('\\', "/"))
        .find(|path| files.mount_key(path).is_ok_and(|mounted| mounted == key))
        .ok_or_else(|| {
            Error::Unsupported(format!(
                "search path {:?}: no folder name gives this key",
                String::from_utf8_lossy(key)
            ))
        })
}

/// How a lenient [`listing`] lists a file's stem (its name without the
/// extension): a numbered entry `_<id>_name` (an ID of at most 11 bytes
/// that is a signed decimal number) as `name` and the ID, anything else as
/// itself and `0x8000_0000`; and whether it is numbered (an ID of
/// `-2147483648` is listed as `0x8000_0000` too, but still numbered).
pub(crate) fn listed_as(stem: &[u8]) -> (&[u8], u32, bool) {
    if let Some(prefix) = stem.strip_prefix(b"_")
        && let Some(end) = prefix
            .iter()
            .position(|&byte| byte == b'_')
            .filter(|&end| end <= 11)
        && is_numeric_id_prefix(&prefix[..end])
    {
        return (&prefix[end + 1..], atoi(&prefix[..end]) as u32, true);
    }
    (stem, 0x8000_0000, false)
}

/// The stems [`numbered_source`] tries, in order, for an entry listed as
/// `name` and `identity`: the plain twin, then the ID in decimal.
pub(crate) fn numbered_stems(name: &[u8], identity: u32) -> [Vec<u8>; 2] {
    let prefix = match identity {
        0x8000_0000 => String::new(),
        identity => format!("_{}_", identity as i32),
    };
    [name.to_vec(), [prefix.as_bytes(), name].concat()]
}

fn is_numeric_id_prefix(text: &[u8]) -> bool {
    let digits = match text.first() {
        Some(b'-' | b'+') => &text[1..],
        _ => text,
    };
    !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
}

/// One entry of [`listing`].
struct Listed {
    /// The search folder the entry is in.
    dir: MountedDir,
    /// The name without its extension or numbered prefix.
    name: Vec<u8>,
    /// The ID the prefix spells (0x8000_0000 for none).
    identity: u32,
    /// Whether the file name had a numbered prefix (`_<id>_`).
    numbered: bool,
    /// The file the walk found.
    source: Resource,
}

/// 0x5c1a7d walks the file map of each path in precedence order. Within
/// each type the first occurrence of the same counted name and ID wins
/// (0x5c11d6); the extension remains part of equality across types.
/// The files [`listing`] lists, each the first of its `(name, ID)`, in
/// its order, whether or not 0x5c1f62 can open them.
pub(crate) fn listed_files(
    files: &MountedFiles,
    paths: &[MountedDir],
    extension: &[u8],
) -> Result<Vec<Resource>> {
    Ok(listing(files, paths, extension)?
        .into_iter()
        .map(|listed| listed.source)
        .collect())
}

fn listing(files: &MountedFiles, paths: &[MountedDir], extension: &[u8]) -> Result<Vec<Listed>> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for dir in paths {
        for (filename, source) in files.files_by_key(&dir.key) {
            let Some(mut name) = filename.strip_suffix(extension) else {
                continue;
            };
            let mut identity = 0x8000_0000;
            let mut numbered = false;
            if let Some(prefix) = name.strip_prefix(b"_") {
                let parsed = prefix
                    .iter()
                    .position(|&byte| byte == b'_')
                    .filter(|&end| end <= 11);
                if files.is_strict() {
                    if let Some(end) = parsed {
                        identity = atoi(&prefix[..end]) as u32;
                        name = &prefix[end + 1..];
                        numbered = true;
                    } else {
                        return Err(Error::Unsupported(format!(
                            "0x5c17a3 invalid resource ID prefix: {}",
                            source.name()
                        )));
                    }
                } else if let Some(end) = parsed
                    && is_numeric_id_prefix(&prefix[..end])
                {
                    identity = atoi(&prefix[..end]) as u32;
                    name = &prefix[end + 1..];
                    numbered = true;
                }
            }
            if seen.insert((name.to_vec(), identity)) {
                result.push(Listed {
                    dir: dir.clone(),
                    name: name.to_vec(),
                    identity,
                    numbered,
                    source,
                });
            }
        }
    }
    Ok(result)
}

/// The counted names of [`listing`], for a caller that lists names and
/// opens nothing (the texture names, 0x40895a).
pub(crate) fn listed_names(
    files: &MountedFiles,
    paths: &[MountedDir],
    extension: &[u8],
) -> Result<Vec<Vec<u8>>> {
    Ok(listing(files, paths, extension)?
        .into_iter()
        .map(|listed| listed.name)
        .collect())
}

/// The entries of [`listing`] that the catalog loaders open and read
/// (`.cmx` and `.bcf` at 0x59f93d and 0x59fa25, `.ndx` at 0x5a02f0, all
/// through 0x5c1e89 → 0x5c1f62), each with the file it reads. A numbered
/// entry (`_17_name.ext`) is read from its plain twin (`name.ext`) in the
/// same folder when one exists (see [`numbered_source`]); one that 0x5c1f62
/// cannot open is left out, as the loaders skip a stream that did not open
/// (0x59e766, 0x59f0bb).
pub(crate) fn resources_with_dir(
    files: &MountedFiles,
    paths: &[MountedDir],
    extension: &[u8],
) -> Result<Vec<(MountedDir, Vec<u8>, Resource)>> {
    Ok(listing(files, paths, extension)?
        .into_iter()
        .filter_map(|listed| {
            let source = if listed.numbered {
                numbered_source(files, &listed, extension)
            } else {
                Some(listed.source)
            };
            source.map(|source| (listed.dir, listed.name, source))
        })
        .collect())
}

/// The file a numbered entry (`_<id>_name.ext`) reads, or None when
/// 0x5c1f62 cannot open one. It opens `dir\name.ext` first (0x5c1fbc);
/// only when that fails does it format the identity in decimal as
/// `dir\_<id>_name.ext` (0x5c200f..0x5c2049) and open that (0x5c2074).
/// The port tries the same two in order, skipping one that is listed but
/// cannot be read. When both fail, 0x5c1f62 asks the disk for
/// `./dir/_*_name.ext` (0x5c20a7..0x5c2126) and, if anything matches, opens
/// that pattern itself rather than the file found (0x5c2147). No file map
/// or file system holds a name with a `*`, so that open always fails, and
/// so does 0x5c1f62 (status 5). This happens only when the listed file
/// spells its ID differently from the decimal form, such as `_007_`, or
/// spells the ID 0x8000_0000 means none (`_-2147483648_`): 0x5c1f62 then
/// leaves the prefix out of its second name too (`0x5c1fff..0x5c200d`).
fn numbered_source(files: &MountedFiles, listed: &Listed, extension: &[u8]) -> Option<Resource> {
    let Listed { dir, name, .. } = listed;
    numbered_stems(name, listed.identity)
        .iter()
        .filter_map(|stem| files.lookup_by_key(&dir.key, &[stem, extension].concat()))
        .find(|candidate| *candidate == listed.source || candidate.read().is_ok())
}

fn resources(
    files: &MountedFiles,
    paths: &[MountedDir],
    extension: &[u8],
) -> Result<Vec<(Vec<u8>, Resource)>> {
    Ok(resources_with_dir(files, paths, extension)?
        .into_iter()
        .map(|(_, name, source)| (name, source))
        .collect())
}

// The original's C-locale atoi reads one signed decimal prefix.
pub(crate) fn atoi(text: &[u8]) -> i32 {
    let mut bytes = text
        .iter()
        .copied()
        .skip_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 11 | 12))
        .peekable();
    let negative = bytes.peek() == Some(&b'-');
    if matches!(bytes.peek(), Some(b'-' | b'+')) {
        bytes.next();
    }
    let mut value = 0i32;
    for digit in bytes.take_while(u8::is_ascii_digit) {
        value = value.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}
