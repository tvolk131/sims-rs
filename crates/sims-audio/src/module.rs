//! Sound modules: a HIT program with its HSM symbols and HOT tables.
//!
//! The three files of a module share a directory and a file stem, which
//! may differ in case (`SoundData\simssound.HIT` goes with
//! `SoundData\SimsSound.hot`). The install holds 27 modules: the base
//! game's two in `SoundData`, one per expansion pack, and one per
//! downloaded object that brings its own sounds.

use crate::files::{self, Entry, SoundFiles, Source};
use crate::hit::Program;
use crate::hot::{Hot, Value};
use crate::hsm::Symbols;
use crate::registry::{EXPANSION_DIRECTORIES, Registry};
use crate::{Error, Result};
use std::collections::BTreeMap;

/// One module, parsed.
#[derive(Debug, Clone)]
pub struct Module {
    /// The path of the HIT file, without its extension, lowercased.
    pub name: String,
    pub program: Program,
    pub symbols: Symbols,
    pub hot: Hot,
    /// The values of the `@name` symbols its `[Track]` lines use, as the
    /// original reads them when it loads this module's HOT file: from one
    /// symbol map of every HSM file loaded so far, this one last
    /// (manager +0xb4: set at 0x57d151, read at 0x57d1b2, cleared only at
    /// shutdown, 0x572e34). Alone, a module sees its own symbols; a
    /// player links its modules in load order ([`Module::link`]).
    pub linked: Symbols,
}

impl Module {
    /// Parses one module from its three files' bytes.
    pub fn parse(name: &str, hit: &[u8], hsm: &[u8], hot: &[u8]) -> Result<Self> {
        let mut module = Self {
            name: name.to_owned(),
            program: Program::parse(hit)?,
            symbols: Symbols::parse(hsm)?,
            hot: Hot::parse(hot)?,
            linked: Symbols::default(),
        };
        let own = module.symbols.clone();
        module.link_to(&own);
        Ok(module)
    }

    /// The `@name`s its `[Track]` lines use.
    fn symbol_names(&self) -> impl Iterator<Item = &str> {
        self.hot.tracks.values().flat_map(|track| {
            [
                &track.volume,
                &track.args,
                &track.duck_priority,
                &track.group,
                &track.loudness,
                &track.entry,
                &track.patch,
            ]
            .into_iter()
            .filter_map(|value| match value {
                Value::Symbol(name) => Some(name.as_str()),
                _ => None,
            })
        })
    }

    fn link_to(&mut self, symbols: &Symbols) {
        let mut linked = Symbols::default();
        for name in self.symbol_names() {
            if let Some(value) = symbols.get(name) {
                linked.insert(name, value);
            }
        }
        self.linked = linked;
    }

    /// Links each module's `@name`s as the original loads them: each
    /// module's HSM file goes into one symbol map, a name given again
    /// replacing its value, and then its HOT file is read from that map
    /// (0x572470: HSM 0x57258f, HIT 0x5725ed, then HOT). `order` is the
    /// order the modules load in (see [`crate::registry`]).
    pub fn link(modules: &mut [Module], order: &[usize]) {
        let mut map = Symbols::default();
        for &m in order {
            for (name, value) in &modules[m].symbols.lines {
                map.insert(name, *value);
            }
            modules[m].link_to(&map);
        }
    }

    /// Whether a number is one of this program's track data IDs.
    pub fn is_target(&self, id: u32) -> bool {
        self.hot.track_data.contains_key(&id)
    }

    /// The address a track data ID stands for.
    pub fn address(&self, id: u32) -> Option<u32> {
        self.hot.track_data.get(&id).copied()
    }

    /// The number a HOT value names, with this module's equates and its
    /// linked symbols ([`Module::linked`]).
    pub fn number(&self, value: &Value) -> Option<i64> {
        self.hot.number(value, &self.linked)
    }

    /// The track data ID of a track's entry point.
    pub fn entry(&self, track: u32) -> Option<u32> {
        let track = self.hot.tracks.get(&track)?;
        self.number(&track.entry)
            .and_then(|n| u32::try_from(n).ok())
    }

    /// Loads every module of an install's sound files, sorted by name
    /// ([`listing_key`]). A HIT file without its HSM or HOT file is an
    /// error.
    pub fn load_all(files: &SoundFiles) -> Result<Vec<Self>> {
        Self::load_where(files, &|_, _| true)
    }

    /// Loads the modules as the original does once it knows which
    /// directories hold downloaded objects (see
    /// [`Module::arrange_downloads`]). A download module in no listed
    /// folder is not read at all, so its missing or broken files are no
    /// error, as the original never lists its directory. Nor is one
    /// whose HIT file is not a loose file there: the listing
    /// (`FindFirstFile` on `*.hit`, 0x572470) finds no lone HSM or HOT
    /// file, nor a file inside an archive.
    pub fn load_with_downloads(files: &SoundFiles, folders: &[&str]) -> Result<Vec<Self>> {
        let folders = DownloadFolders::new(folders);
        let modules = Self::load_where(files, &|stem, [hit, _, _]| match folders.place(stem) {
            Some(None) => true,
            Some(Some(_)) => hit.is_some_and(|hit| matches!(hit.source, Source::Loose(_))),
            None => false,
        })?;
        Ok(folders.arrange(modules))
    }

    /// Loads the modules whose stem (lower case, without extension) and
    /// files (HIT, HSM, HOT) `keep` accepts, sorted by [`listing_key`].
    fn load_where(files: &SoundFiles, keep: &Parts<'_>) -> Result<Vec<Self>> {
        let mut parts: BTreeMap<String, [Option<&Entry>; 3]> = BTreeMap::new();
        for entry in files.iter() {
            let extension = entry.extension();
            let slot = match extension.as_str() {
                "hit" => 0,
                "hsm" => 1,
                "hot" => 2,
                _ => continue,
            };
            let key = files::key(&entry.path);
            let stem = &key[..key.len() - extension.len() - 1];
            parts.entry(stem.to_owned()).or_default()[slot] = Some(entry);
        }
        let mut list: Vec<(String, [Option<&Entry>; 3])> = parts
            .into_iter()
            .filter(|(stem, parts)| keep(stem, parts))
            .collect();
        list.sort_by_cached_key(|(name, _)| listing_key(name));
        let load_one = |(name, [hit, hsm, hot]): &(String, [Option<&Entry>; 3])| -> Result<Self> {
            let module_error = |message: String| Error::Module {
                name: name.clone(),
                message,
            };
            let missing = |what: &str| module_error(format!("no {what} file"));
            let hit = hit.ok_or_else(|| missing("HIT"))?.read()?;
            let hsm = hsm.ok_or_else(|| missing("HSM"))?.read()?;
            let hot = hot.ok_or_else(|| missing("HOT"))?.read()?;
            Self::parse(name, &hit, &hsm, &hot).map_err(|e| module_error(e.to_string()))
        };
        let workers = if list.len() <= 1 {
            1
        } else {
            std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1)
                .clamp(1, 8)
                .min(list.len())
        };
        let loaded: Vec<Result<Self>> = if workers <= 1 {
            list.iter().map(load_one).collect()
        } else {
            let chunk_size = list.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = list
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().map(load_one).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(list.len());
                for handle in handles {
                    out.extend(handle.join().expect("sound module worker panicked"));
                }
                out
            })
        };
        loaded.into_iter().collect()
    }

    /// The modules as the original loads them once it knows which
    /// directories hold downloaded objects (`folders`, as the content
    /// scan lists them, relative to the install's root): the base game's
    /// and the expansions' as they are, then the downloads.
    ///
    /// *(code)* The startup's download loop (0x414462..0x414485) loads
    /// the `*.hit` files (0x6cf018) of each directory in a list the
    /// content scan makes (0x43bdc5): the directory of each downloaded
    /// object's file (0x4120af, kept with its separator), in the scan's
    /// order, each once however it is spelled in case (0x46f874).
    /// `FindFirstFile`/`FindNextFile` (0x572470) list a directory alone,
    /// not the ones below it, in [`listing_key`] order. The directory's
    /// name is taken as it is: no path on the way (0x57a33d -> 0x57244c
    /// -> 0x572470) splits it at `;` as the object loader's search path
    /// does (0x5c2f41, 0x5c3136).
    ///
    /// So a module outside [`EXPANSION_DIRECTORIES`]
    /// and the base game's directory loads only when its file is
    /// directly in one of `folders`, and the downloads go in the order of
    /// their directories' first mention, then by name. [`Module::load_all`]
    /// alone, which knows no content scan, loads every one, by name; a
    /// caller with the folder list should load with
    /// [`Module::load_with_downloads`], which leaves the other download
    /// modules unread.
    pub fn arrange_downloads(modules: Vec<Self>, folders: &[&str]) -> Vec<Self> {
        DownloadFolders::new(folders).arrange(modules)
    }
}

/// What [`Module::load_where`] asks of a module: whether to load the one
/// of this stem with these HIT, HSM and HOT files.
type Parts<'a> = dyn Fn(&str, &[Option<&Entry>; 3]) -> bool + 'a;

/// The content scan's download folders, each once, in [`files::key`]
/// form with a trailing separator (0x43bdc5, 0x46f874).
struct DownloadFolders {
    order: Vec<String>,
}

impl DownloadFolders {
    fn new(folders: &[&str]) -> Self {
        let mut order: Vec<String> = Vec::new();
        for folder in folders {
            let mut folder = files::key(folder);
            if !folder.is_empty() && !folder.ends_with('\\') {
                folder.push('\\');
            }
            if !order.contains(&folder) {
                order.push(folder);
            }
        }
        Self { order }
    }

    /// Whether a module of this name loads (`Some`), and if it is a
    /// download, at which folder's place (`Some(Some(at))`). The name is
    /// compared in [`files::key`] form.
    fn place(&self, name: &str) -> Option<Option<usize>> {
        let name = files::key(name);
        // The downloads' place in the order of registration.
        if Registry::rank(&name) != EXPANSION_DIRECTORIES.len() + 1 {
            return Some(None);
        }
        let directory = directory(&name);
        let at = self.order.iter().position(|f| f == directory)?;
        Some(Some(at))
    }

    /// The modules that load, the downloads after the others, by folder
    /// and then [`listing_key`].
    fn arrange(&self, modules: Vec<Module>) -> Vec<Module> {
        let mut kept = Vec::new();
        let mut downloads = Vec::new();
        for module in modules {
            match self.place(&module.name) {
                Some(None) => kept.push(module),
                Some(Some(at)) => downloads.push((at, module)),
                None => {}
            }
        }
        downloads.sort_by_cached_key(|(at, module)| (*at, listing_key(&module.name)));
        kept.extend(downloads.into_iter().map(|(_, module)| module));
        kept
    }
}

/// A module name's directory, with its last separator (empty at the
/// root).
fn directory(name: &str) -> &str {
    name.rfind('\\').map_or("", |at| &name[..=at])
}

/// *(code)* Where a module (named by its HIT file's path without the
/// extension) comes in a listing of its directory: NTFS keeps a
/// directory's names in upper-case order, which
/// `FindFirstFile`/`FindNextFile` (0x572470) list them in, so `_` (and
/// `[`, `\`, `]`, `^`, `` ` ``) comes after the letters, not before them
/// as in lower case. The listing is of whole file names, `.hit`
/// included, so `a!.hit` comes before `a.hit` (`!` is below `.`).
/// Letters past ASCII are upper-cased too, each to its one upper-case
/// letter (`é` to `É`; `ß`, whose upper case is two letters, stays), as
/// the volume's upper-case table does. NTFS compares UTF-16 units, which
/// orders letters past U+FFFF before U+E000 to U+FFFF; here they come
/// after, a difference no file name in the install can show.
/// Modules of different directories go by directory ([`files::key`]
/// form).
pub fn listing_key(name: &str) -> (String, String) {
    let name = files::key(name);
    let directory = directory(&name);
    let mut file: String = name[directory.len()..]
        .chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect();
    file.push_str(".HIT");
    (directory.to_owned(), file)
}
