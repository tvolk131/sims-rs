//! Finds the files a person is drawn from: skeletons and appearances
//! (`.cmx.bcf`, `.cmx`), meshes (`.bmf`, `.skn`), skin textures (`.bmp`)
//! and animation samples (`.cfp`).
//!
//! Every file is known by its own name, ignoring ASCII case and any
//! directory an archive member's name holds. The directories listed are
//! [`SOURCES`]; a name several of them hold is searched in the order the
//! original searches for a file of its kind ([`Search`]), and
//! [`Assets::sources`] lists them in that order:
//!
//! - **Skeletons, appearances, animations, meshes and samples**
//!   ([`Search::Skins`]). The avatar registry's search path (built by
//!   0x5835ed, loaded by 0x59f844): the base game's person folders, then
//!   `ExpansionShared`'s and `TemplateNPCs`, then each expansion's `Skins`,
//!   `Animations` and `Accessories`, the latest expansion first
//!   ([`SKIN_FOLDERS`]), then `Downloads`. A mesh (0x59e32a) or sample file
//!   (0x5972a2) is looked up through 0x5c1c65 on the search path its suit
//!   or clip was read from, the first folder holding the name winning; the
//!   archives of `GameData/Animation` are read last, through their index
//!   ([`Search::Index`], 0x5843cb..0x584562).
//! - **Textures** ([`Search::Textures`]). The texture search path built at
//!   0x414633..0x415056 and searched by 0x5c9a3b: the expansions' texture
//!   folders, the latest first, then the base game's `Skins`, `Textures2`
//!   and `Textures`, then `Downloads` ([`TEXTURE_FOLDERS`]).
//!
//! A download folder (0x43bdc5: the folder of a downloaded object file)
//! is on the registry's path unless it holds an index named after itself
//! (`Downloads/Pets/Pets.ndx`, 0x58413b..0x5842b4); then it is on the
//! index's path, after `GameData/Animation` ([`Assets::is_indexed`]).
//! The paths are joined with `;` and split again (0x5c2f41, 0x41505c), so
//! a download folder whose name holds a `;` is on none of them; the
//! folders its name splits into are, where the download folders are, and
//! their person files are listed though no source names them
//! ([`Assets::rank`]).
//!
//! The Complete Collection has 47 names that two sources hold with
//! different bytes ([`Assets::conflicts`]): accessory and skin textures,
//! and some animation, sample and mesh files. Three things stay
//! approximate. A folder neither search path names (an expansion's
//! object folder) is searched after all those they name, where the
//! original does not search it. A file the index's path lacks is looked
//! for on the registry's path after it, where the original finds none.
//! And the `Downloads` folders share one place on each path, where the
//! original takes its object files' order (0x43bdc5), the registry's path
//! in reverse. Appearance catalogs are loaded in the registry's order too
//! (see sims-people's `load_appearance`).

use crate::import_wardrobe::{AvatarPaths, mount_avatar_paths};
use crate::pool::{ArchivePool, worker_count};
use crate::{Install, Member, Resource};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Where person files are searched, in order, relative to the install.
/// A directory is listed (with its subdirectories); every FAR archive in
/// it adds its members too.
pub const SOURCES: &[&str] = &[
    "GameData/Skins",
    "GameData/cmx",
    "GameData/cmx2",
    "GameData/cmx3",
    "GameData/cmx4",
    "GameData/cmx5",
    "GameData/cmx6",
    "GameData/cmx7",
    "GameData/cmx8",
    "GameData/cmx9",
    "GameData/cmx10",
    "GameData/cmxpreview",
    "GameData/People1",
    "GameData/People2",
    "GameData/Accessories1",
    "GameData/Accessories2",
    "GameData/Animation",
    "GameData/Textures2",
    "GameData/Textures",
    "ExpansionPack",
    "ExpansionPack2",
    "ExpansionPack3",
    "ExpansionPack4",
    "Deluxe",
    "ExpansionPack5",
    "ExpansionPack6",
    "ExpansionPack7",
    "ExpansionShared",
    "TemplateNPCs",
    "Downloads",
];

/// The folders of the avatar registry's search path ([`Search::Skins`]),
/// in order, as [`Assets::folder`] names them: 0x5835ed adds `Skins/` and
/// the base game's numbered person folders under `GameData/`, then (with
/// any expansion past the third installed) path IDs 0x45, 0x46, 0x48,
/// 0x49, 0x52 and 0x44, then each installed expansion's `Skins`,
/// `Animations` and `Accessories` (0x5d, 0x5f, 0x5c down to 0x21, 0x23,
/// 0x20), then 0x1b and 0x1d (named by 0x415336). The `Downloads` folders
/// without an index follow (0x58413b..0x5842b4).
pub const SKIN_FOLDERS: &[&str] = &[
    "gamedata/skins",
    "gamedata/cmx",
    "gamedata/cmx2",
    "gamedata/cmx3",
    "gamedata/cmx4",
    "gamedata/cmx5",
    "gamedata/cmx6",
    "gamedata/cmx7",
    "gamedata/cmx8",
    "gamedata/cmx9",
    "gamedata/cmx10",
    "gamedata/cmxpreview",
    "gamedata/people1",
    "gamedata/people2",
    "gamedata/accessories1",
    "gamedata/accessories2",
    "expansionshared/skins",
    "expansionshared/skinsbuy",
    "expansionshared/animations",
    "expansionshared/skeletons",
    "templatenpcs",
    "expansionshared/accessories",
    "expansionpack7/skins",
    "expansionpack7/animations",
    "expansionpack7/accessories",
    "expansionpack6/skins",
    "expansionpack6/animations",
    "expansionpack6/accessories",
    "expansionpack5/skins",
    "expansionpack5/animations",
    "expansionpack5/accessories",
    "deluxe/skins",
    "deluxe/animations",
    "deluxe/accessories",
    "expansionpack4/skins",
    "expansionpack4/animations",
    "expansionpack4/accessories",
    "expansionpack3/skins",
    "expansionpack3/animations",
    "expansionpack3/accessories",
    "expansionpack2/skins",
    "expansionpack2/animations",
    "expansionpack2/accessories",
    "expansionpack",
    "expansionpack/expansionpackassets",
];

/// The folders of the texture search path ([`Search::Textures`]), in
/// order, as [`Assets::folder`] names them: 0x414633..0x415056 adds path
/// IDs 0x44, 0x45, 0x46 and 0x52 (with any expansion past the third
/// installed), each installed expansion's `Accessories` and `Skins` (0x5c,
/// 0x5d down to 0x20, 0x21), 0x1d, then `GameData/` joined with 0x16, 0x15
/// and 0x14. The folders of the downloaded objects follow (0x414ff8).
pub const TEXTURE_FOLDERS: &[&str] = &[
    "expansionshared/accessories",
    "expansionshared/skins",
    "expansionshared/skinsbuy",
    "templatenpcs",
    "expansionpack7/accessories",
    "expansionpack7/skins",
    "expansionpack6/accessories",
    "expansionpack6/skins",
    "expansionpack5/accessories",
    "expansionpack5/skins",
    "deluxe/accessories",
    "deluxe/skins",
    "expansionpack4/accessories",
    "expansionpack4/skins",
    "expansionpack3/accessories",
    "expansionpack3/skins",
    "expansionpack2/accessories",
    "expansionpack2/skins",
    "expansionpack/expansionpackassets",
    "gamedata/skins",
    "gamedata/textures2",
    "gamedata/textures",
];

/// One of the original's search paths for person files. Each is searched
/// folder by folder, and the first folder holding a name gives its file
/// (0x5c1c65 stops at the first folder whose lookup, 0x5c1ec8, finds it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Search {
    /// The avatar registry's path ([`SKIN_FOLDERS`], then the `Downloads`
    /// folders without an index): skeletons, appearances and animation
    /// files, and the meshes and sample files of the suits and clips read
    /// from it.
    Skins,
    /// The animation index's path: `GameData/Animation` and the
    /// `Downloads` folders that hold an index (0x5843cb..0x584556,
    /// loaded by 0x5a0212 after the registry's path), and the sample
    /// files and meshes of the clips and suits read from it
    /// (0x59fc48 gives each entry this path, 0x5a2185, 0x5a2326,
    /// 0x5a24c7).
    Index,
    /// The texture search path ([`TEXTURE_FOLDERS`], then `Downloads`).
    Textures,
}

impl Search {
    /// The search path the original looks a file named `name` up on when
    /// nothing else decides it: the texture path for a `.bmp` or `.tga`
    /// (0x6c0f80, 0x6c0f7c), the registry's for every other kind.
    pub fn for_name(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        if name.ends_with(".bmp") || name.ends_with(".tga") {
            Self::Textures
        } else {
            Self::Skins
        }
    }

    /// Where `folder` ([`Assets::folder`], lowercase) comes on this path,
    /// taking a download folder to hold no index ([`Search::rank_indexed`]
    /// for one that may): smaller is searched first. A folder the path
    /// does not name comes after every folder it does: on the registry's
    /// path the index's folders and then the others; on the index's path
    /// the registry's folders in their order, then the others.
    pub fn rank(self, folder: &str) -> usize {
        self.rank_indexed(folder, false)
    }

    /// [`Search::rank`] for a folder that, if it is a download folder,
    /// holds an index named after itself when `indexed` is set: such a
    /// folder is on the index's path, after `GameData/Animation`, and off
    /// the registry's. The registry pass walks the download folders from
    /// last to first: one with the index is passed over (0x584267), and
    /// any other is appended to the registry's path and erased from the
    /// list (0x5842a5). 0x584431..0x584468 then adds the folders left in
    /// the list to the index's path.
    ///
    /// Every download folder ranks alike here. In 1.91 the folders come
    /// from 0x43bdc5: the distinct folders (compared ignoring case) of the
    /// `.iff` files the `Downloads` scan loaded an object from (record
    /// flags +0xb4 & 0xc == 8, set at 0x43bd07), in the order the scan
    /// first met them. The index path takes them in that order and the
    /// registry's path in reverse. A folder with no such object is on
    /// neither path.
    pub fn rank_indexed(self, folder: &str, indexed: bool) -> usize {
        let downloads = is_download(folder);
        let indexed = indexed && downloads;
        let animation = folder == "gamedata/animation";
        let place = |folders: &[&str]| folders.iter().position(|f| *f == folder);
        match self {
            Self::Skins => place(SKIN_FOLDERS).unwrap_or(if indexed {
                SKIN_FOLDERS.len() + 2
            } else if downloads {
                SKIN_FOLDERS.len()
            } else if animation {
                SKIN_FOLDERS.len() + 1
            } else {
                SKIN_FOLDERS.len() + 3
            }),
            Self::Index => {
                if animation {
                    0
                } else if indexed {
                    1
                } else {
                    2 + Self::Skins.rank(folder)
                }
            }
            Self::Textures => place(TEXTURE_FOLDERS).unwrap_or(if downloads {
                TEXTURE_FOLDERS.len()
            } else {
                TEXTURE_FOLDERS.len() + 1
            }),
        }
    }

    /// Whether a folder of rank `rank` ([`Search::rank_indexed`]) is on
    /// this path itself rather than in the fallback after it: on the
    /// registry's path its folders and the download folders without an
    /// index; on the index's path `GameData/Animation` and the download
    /// folders with one; on the texture path its folders and the download
    /// folders.
    pub fn holds(self, rank: usize) -> bool {
        rank <= match self {
            Self::Skins => SKIN_FOLDERS.len(),
            Self::Index => 1,
            Self::Textures => TEXTURE_FOLDERS.len(),
        }
    }
}

/// Whether `folder` ([`Assets::folder`], lowercase) is `Downloads` or a
/// folder under it.
pub(crate) fn is_download(folder: &str) -> bool {
    folder == "downloads" || folder.starts_with("downloads/")
}

/// Whether a file named `file` in `folder` ([`Assets::folder`]) is the
/// index that puts a download folder on the index's path: the folder's
/// own name, less any extension, with `.ndx` (0x584175..0x584255 strips
/// the folder's last separator, splits it with 0x41200b, which takes the
/// name after the last separator up to the last `.` after it, and appends
/// that name and `.ndx` to the folder; 0x5b9b92 tests the file is there).
/// So `Downloads/Pets.far/` is indexed by `Pets.ndx`.
pub(crate) fn names_index(folder: &str, file: &str) -> bool {
    let own = folder.rsplit('/').next().unwrap_or(folder);
    let own = own.rsplit_once('.').map_or(own, |(stem, _)| stem);
    let file = file.rsplit(['\\', '/']).next().unwrap_or(file);
    is_download(folder)
        && file
            .to_ascii_lowercase()
            .strip_suffix(".ndx")
            .is_some_and(|stem| stem.eq_ignore_ascii_case(own))
}

/// [`Search::rank_indexed`] of `folder` ([`Assets::folder`]) on the
/// library's paths (`path` being [`Search::Skins`] or [`Search::Index`]).
/// 0x5835ed joins the download folders into the registry's and the
/// index's path lists with `;` and splits them again (0x5842f1, 0x5844a2
/// → 0x5c2f41), so a download folder whose name holds a `;` is on neither
/// path; the folders its name splits into (`pieces`, each with whether it
/// is on the index's path, [`path_pieces`]) are, where the download
/// folder would be, so they rank as a download folder does.
pub(crate) fn library_folder_rank(
    path: Search,
    folder: &str,
    indexed: &BTreeSet<String>,
    pieces: &BTreeMap<String, bool>,
) -> usize {
    if let Some(&on_index) = pieces.get(folder) {
        path.rank_indexed("downloads", on_index)
    } else if is_split(folder) {
        path.rank_indexed("", false)
    } else {
        path.rank_indexed(folder, indexed.contains(folder))
    }
}

/// [`Search::rank`] of `folder` on the texture path. 0x413ccc joins the
/// texture folders with `;` and splits them again (0x41505c), so a
/// download folder whose name holds a `;` is not on it; the folders its
/// name splits into that are mounted (`pieces`, [`texture_pieces`]) are,
/// where the download folders are.
fn texture_folder_rank(folder: &str, pieces: &BTreeSet<String>) -> usize {
    if pieces.contains(folder) {
        Search::Textures.rank("downloads")
    } else if is_split(folder) {
        Search::Textures.rank("")
    } else {
        Search::Textures.rank(folder)
    }
}

/// Whether `folder` ([`Assets::folder`]) is a download folder whose name
/// holds a `;`, which the search paths split.
fn is_split(folder: &str) -> bool {
    is_download(folder) && folder.contains(';')
}

/// Whether a file's path or member name holds a `;`: a quick test before
/// asking whether its folder [`is_split`].
pub(crate) fn holds_semicolon(resource: &Resource) -> bool {
    resource.path.as_os_str().as_encoded_bytes().contains(&b';')
        || resource
            .member
            .as_ref()
            .is_some_and(|m| m.name.contains(';'))
}

/// The folders of the library's replayed paths (`avatar`, from
/// [`mount_avatar_paths`]) that rank as download folders
/// ([`library_folder_rank`]): each download folder or folder no
/// [`SKIN_FOLDERS`] entry or `GameData/Animation` names, with whether it
/// is on the index's path (the first list holding it, as a piece of a
/// split name or as itself), and their files in the lists' order.
pub(crate) fn path_pieces(
    root: &Path,
    avatar: &AvatarPaths,
) -> (BTreeMap<String, bool>, Vec<Resource>) {
    let mut pieces = BTreeMap::new();
    let mut found = Vec::new();
    for (list, on_index) in [(&avatar.appearance, false), (&avatar.indexed, true)] {
        for dir in list {
            for (_, resource) in avatar.files.files_by_key(&dir.key, b"") {
                let folder = folder(root, &resource);
                if !is_download(&folder)
                    && (SKIN_FOLDERS.contains(&folder.as_str()) || folder == "gamedata/animation")
                {
                    continue;
                }
                pieces.entry(folder).or_insert(on_index);
                found.push(resource);
            }
        }
    }
    (pieces, found)
}

/// [`path_pieces`] for the texture path: each download folder or folder
/// no [`TEXTURE_FOLDERS`] entry names that the replayed texture path
/// holds, and their files in its order.
fn texture_pieces(root: &Path, avatar: &AvatarPaths) -> (BTreeSet<String>, Vec<Resource>) {
    let mut pieces = BTreeSet::new();
    let mut found = Vec::new();
    for dir in &avatar.texture_paths {
        for (_, resource) in avatar.files.files_by_key(&dir.key, b"") {
            let folder = folder(root, &resource);
            if !is_download(&folder) && TEXTURE_FOLDERS.contains(&folder.as_str()) {
                continue;
            }
            pieces.insert(folder);
            found.push(resource);
        }
    }
    (pieces, found)
}

/// The extensions of the files a person is drawn from.
/// `.tga` names a texture only Make New Character's lists read
/// ([`crate::Wardrobe`]).
const KINDS: &[&str] = &[".bcf", ".cmx", ".bmf", ".skn", ".bmp", ".tga", ".cfp"];

/// Every person file of an install, by lowercase name.
#[derive(Debug, Clone, Default)]
pub struct Assets {
    /// The install the files were found under.
    root: PathBuf,
    files: BTreeMap<String, Vec<Resource>>,
    /// The download folders ([`Assets::folder`]) that hold an index named
    /// after themselves (`names_index`).
    indexed: BTreeSet<String>,
    /// The folders the library's paths split a download folder's name
    /// into ([`library_folder_rank`]), each with whether it is on the
    /// index's path; empty unless a download folder's name holds a `;`.
    pieces: BTreeMap<String, bool>,
    /// The same for the texture path ([`texture_folder_rank`]).
    texture_pieces: BTreeSet<String>,
    /// Where each appearance is loaded from, by lowercase name: the
    /// catalog's file name and source. Built on first use
    /// (sims-people's `load_appearance`).
    appearances: OnceLock<BTreeMap<String, (String, Resource)>>,
    /// Non-fatal problems recorded while scanning (such as an unreadable FAR
    /// archive or compressed/oversized member skipped during [`Assets::scan`]).
    diagnostics: Vec<String>,
}

impl Assets {
    /// Lists the person files under `root` ([`SOURCES`]). A source that is
    /// missing (or not a directory) adds nothing; an unreadable FAR archive is
    /// recorded in [`Assets::diagnostics`] and skipped so a single corrupt
    /// custom-content archive does not abort startup.
    pub fn scan(root: &Path) -> Result<Self, String> {
        type SourceBatch = Result<(Vec<Resource>, Vec<String>), String>;
        let scan_one = |(mount, source): (usize, &str)| -> SourceBatch {
            scan_source(root, mount, source, true)
        };
        let indexed: Vec<(usize, &str)> = SOURCES.iter().copied().enumerate().collect();
        let workers = worker_count(indexed.len());
        let per_source: Vec<SourceBatch> = if workers <= 1 {
            indexed.into_iter().map(scan_one).collect()
        } else {
            let chunk_size = indexed.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = indexed
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().copied().map(scan_one).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(indexed.len());
                for handle in handles {
                    out.extend(handle.join().expect("assets scan worker panicked"));
                }
                out
            })
        };
        let mut assets = Self {
            root: root.to_path_buf(),
            ..Self::default()
        };
        let mut split = false;
        for batch in per_source {
            let (resources, diagnostics) = batch?;
            assets.diagnostics.extend(diagnostics);
            for resource in resources {
                split |= holds_semicolon(&resource) && is_split(&folder(root, &resource));
                assets.add(resource);
            }
        }
        if split {
            assets.split();
        }
        assets.order_sources();
        Ok(assets)
    }

    /// Non-fatal diagnostics collected during [`Assets::scan`].
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Replays the search paths ([`mount_avatar_paths`]) for an install
    /// with a download folder whose name holds a `;`, learning the folders
    /// they split it into and adding the person files of those [`SOURCES`]
    /// does not list. A replay that fails is recorded in
    /// [`Assets::diagnostics`], and the split folder is then on no path.
    fn split(&mut self) {
        let avatar = Install::detect(&self.root)
            .and_then(|install| mount_avatar_paths(&install, false, &ArchivePool::new()));
        let avatar = match avatar {
            Ok(avatar) => avatar,
            Err(error) => {
                self.diagnostics.push(format!(
                    "the search paths split at a `;` cannot be replayed: {error}"
                ));
                return;
            }
        };
        let root = self.root.clone();
        let (pieces, mut found) = path_pieces(&root, &avatar);
        let (texture_pieces, textures) = texture_pieces(&root, &avatar);
        found.extend(textures);
        self.pieces = pieces;
        self.texture_pieces = texture_pieces;
        let mut known: BTreeSet<String> = self
            .files
            .values()
            .flatten()
            .map(|resource| resource.location(&root))
            .collect();
        for resource in found {
            if known.insert(resource.location(&root)) {
                self.add(resource);
            }
        }
    }

    /// Puts each name's sources in the order its kind's search path takes
    /// them ([`Search::for_name`]), keeping [`SOURCES`] order within a
    /// folder of the same place.
    fn order_sources(&mut self) {
        let mut files = std::mem::take(&mut self.files);
        for (name, all) in &mut files {
            if all.len() > 1 {
                let search = Search::for_name(name);
                all.sort_by_cached_key(|resource| self.rank(search, &self.folder(resource)));
            }
        }
        self.files = files;
    }

    fn add(&mut self, resource: Resource) {
        let name = key(&resource.name());
        if name.ends_with(".ndx") {
            let folder = folder(&self.root, &resource);
            if names_index(&folder, &name) {
                self.indexed.insert(folder);
            }
        } else if KINDS.iter().any(|kind| name.ends_with(kind)) {
            self.files.entry(name).or_default().push(resource);
        }
    }

    /// Whether `folder` ([`Assets::folder`]) is a download folder that
    /// holds an index named after itself (`names_index`), which puts it
    /// on the index's path instead of the registry's.
    pub fn is_indexed(&self, folder: &str) -> bool {
        self.indexed.contains(folder)
    }

    /// Where `folder` ([`Assets::folder`]) comes on the search path
    /// `search` ([`Search::rank_indexed`], knowing which download folders
    /// hold an index and how the paths split a download folder whose name
    /// holds a `;`: it is on no path, and the folders its name splits into
    /// rank as download folders do).
    pub fn rank(&self, search: Search, folder: &str) -> usize {
        match search {
            Search::Textures => texture_folder_rank(folder, &self.texture_pieces),
            _ => library_folder_rank(search, folder, &self.indexed, &self.pieces),
        }
    }

    /// The search path a catalog or animation file in `folder` is read on,
    /// and so the path its suits' meshes and its clips' sample files are
    /// looked up on: the index's for `GameData/Animation` and a download
    /// folder with an index ([`Assets::is_indexed`]), the registry's for
    /// every other folder.
    pub fn path_of(&self, folder: &str) -> Search {
        if self.rank(Search::Index, folder) <= 1 {
            Search::Index
        } else {
            Search::Skins
        }
    }

    /// How many distinct names are known.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether no file is known.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Every known name, in lowercase and sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// Whether a file of this name is known.
    pub fn contains(&self, name: &str) -> bool {
        self.files.contains_key(&key(name))
    }

    /// The file chosen for `name`: the first source on its kind's search
    /// path ([`Search::for_name`]).
    pub fn find(&self, name: &str) -> Option<&Resource> {
        self.files.get(&key(name)).and_then(|all| all.first())
    }

    /// The file chosen for `name` on the search path `search`: the source
    /// in the folder that comes first there ([`Search::rank`]).
    pub fn find_in(&self, name: &str, search: Search) -> Option<&Resource> {
        self.sources(name)
            .iter()
            .min_by_key(|resource| self.rank(search, &self.folder(resource)))
    }

    /// [`Assets::find_in`], but only a file in a folder the path itself
    /// holds ([`Search::holds`]), not one from the fallback after it.
    pub fn find_on_path(&self, name: &str, search: Search) -> Option<&Resource> {
        self.find_in(name, search)
            .filter(|resource| search.holds(self.rank(search, &self.folder(resource))))
    }

    /// Reads the file chosen for `name` on the search path `search`
    /// ([`Assets::find_in`]).
    pub fn read_in(&self, name: &str, search: Search) -> Result<Vec<u8>, String> {
        let resource = self
            .find_in(name, search)
            .ok_or_else(|| format!("no person file is named {name:?}"))?;
        resource.read().map_err(|e| e.to_string())
    }

    /// Reads the file chosen for `name`.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let resource = self
            .find(name)
            .ok_or_else(|| format!("no person file is named {name:?}"))?;
        resource.read().map_err(|e| e.to_string())
    }

    /// Every source of `name`, in its kind's search order
    /// ([`Search::for_name`]).
    pub fn sources(&self, name: &str) -> &[Resource] {
        self.files.get(&key(name)).map_or(&[], Vec::as_slice)
    }

    /// Canonical install-relative location of `resource`
    /// (`Resource::canonical_location(&self.root)`), matching
    /// `sims_content::People` catalog identities.
    pub fn location(&self, resource: &Resource) -> String {
        resource.canonical_location(&self.root)
    }

    /// The exact scanned resource whose canonical location equals `location`.
    pub fn find_location(&self, location: &str) -> Option<&Resource> {
        let want = crate::canonical_catalog_location(location);
        self.sources(location)
            .iter()
            .find(|resource| resource.canonical_location(&self.root) == want)
    }

    /// Reads the exact catalog resource identified by `location` (canonical or
    /// mixed case, loose file or `<archive.far>/<member>`), checking scanned
    /// [`SOURCES`] first and then resolving directly under the install
    /// root for VM-mounted provider directories outside `SOURCES`.
    pub fn read_location(&self, location: &str) -> Result<Vec<u8>, String> {
        if let Some(resource) = self.find_location(location) {
            return resource.read().map_err(|e| format!("{location}: {e}"));
        }
        let want = crate::canonical_catalog_location(location);
        if self.root.as_os_str().is_empty() || want.is_empty() {
            return Err(format!("catalog location {location:?} not found"));
        }
        let parts: Vec<&str> = want
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        if parts.is_empty() || parts.contains(&"..") {
            return Err(format!("invalid catalog location {location:?}"));
        }
        // Check for an archive boundary (`<dir>/<name>.far/<member...>`).
        if let Some(far_idx) = parts.iter().position(|p| p.ends_with(".far"))
            && far_idx + 1 < parts.len()
        {
            let far_rel = parts[..=far_idx].join("/");
            let member_want = parts[far_idx + 1..].join("/");
            let far_path = crate::install::resolve(&self.root, &far_rel)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("catalog archive {far_rel:?} not found for {location:?}"))?;
            let members = far_members(&far_path)?;
            let member = members
                .into_iter()
                .find(|m| crate::canonical_catalog_location(&m.name) == member_want)
                .ok_or_else(|| format!("catalog member {location:?} not found in archive"))?;
            let resource = Resource {
                mount: 0,
                path: far_path,
                member: Some(member),
                inline: None,
            };
            return resource.read().map_err(|e| format!("{location}: {e}"));
        }
        let rel = parts.join("/");
        let path = crate::install::resolve(&self.root, &rel)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("catalog location {location:?} not found"))?;
        let resource = Resource {
            mount: 0,
            path,
            member: None,
            inline: None,
        };
        resource.read().map_err(|e| format!("{location}: {e}"))
    }

    /// The folder `resource` is in as the original sees it: its directory
    /// under the install, and for an archive member the directory its name
    /// holds, added to the archive's own directory (an archive's members
    /// are mounted where the archive is). In lowercase, with `/` between
    /// the parts: `gamedata/skins` for `GameData/Skins/b.cmx`,
    /// `deluxe/skins` for `Deluxe/Deluxe.far`'s `Skins\b.cmx.bcf`.
    pub fn folder(&self, resource: &Resource) -> String {
        folder(&self.root, resource)
    }

    /// The appearance index, built by `build` the first time it is asked
    /// for (sims-people's `load_appearance` keeps it here).
    pub fn appearances(
        &self,
        build: impl FnOnce() -> BTreeMap<String, (String, Resource)>,
    ) -> &BTreeMap<String, (String, Resource)> {
        self.appearances.get_or_init(build)
    }

    /// Whether the sources of `name` disagree: two of them hold different
    /// bytes. Reads every source.
    pub fn conflicts(&self, name: &str) -> Result<bool, String> {
        let mut first: Option<Vec<u8>> = None;
        for resource in self.sources(name) {
            let bytes = resource.read().map_err(|e| e.to_string())?;
            match &first {
                Some(f) if *f != bytes => return Ok(true),
                Some(_) => {}
                None => first = Some(bytes),
            }
        }
        Ok(false)
    }
}

/// Lists the person files of one source directory, `source`, relative to
/// the install at `root` ([`SOURCES`] names them): every file under it
/// (with `recursive`) or in it, and every member of each FAR archive
/// there. A source that is missing (or not a directory) adds nothing; an
/// unreadable archive is recorded in the returned diagnostics and skipped.
pub(crate) fn scan_source(
    root: &Path,
    mount: usize,
    source: &str,
    recursive: bool,
) -> Result<(Vec<Resource>, Vec<String>), String> {
    let Some(directory) = crate::install::resolve(root, source).map_err(|e| e.to_string())? else {
        return Ok((Vec::new(), Vec::new()));
    };
    if !crate::install::is_directory(&directory).map_err(|e| e.to_string())? {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut paths = Vec::new();
    if recursive {
        list(&directory, &mut paths)?;
    } else {
        for path in crate::index::sorted_entries(&directory).map_err(|e| e.to_string())? {
            if !crate::install::is_directory(&path).map_err(|e| e.to_string())? {
                paths.push(path);
            }
        }
    }
    let mut found = Vec::new();
    let mut diagnostics = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.ends_with(".far") {
            match crate::far_members(&path) {
                Ok((members, skipped)) => {
                    diagnostics.extend(skipped);
                    for member in members {
                        found.push(Resource {
                            mount,
                            path: path.clone(),
                            member: Some(member),
                            inline: None,
                        });
                    }
                }
                Err(error) => diagnostics.push(error.to_string()),
            }
        } else {
            found.push(Resource {
                mount,
                path,
                member: None,
                inline: None,
            });
        }
    }
    Ok((found, diagnostics))
}

/// [`Assets::folder`] for an install at `root`.
pub(crate) fn folder(root: &Path, resource: &Resource) -> String {
    let directory = resource
        .path
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let inner = resource
        .member
        .as_ref()
        .and_then(|m| m.name.rsplit_once(['\\', '/']))
        .map(|(dir, _)| dir.replace('\\', "/"));
    let folder = match inner {
        Some(inner) if directory.is_empty() => inner,
        Some(inner) => format!("{directory}/{inner}"),
        None => directory,
    };
    folder.to_ascii_lowercase()
}

/// A file's key: its own name, without any directory an archive member's
/// name holds, in ASCII lowercase.
fn key(name: &str) -> String {
    name.rsplit(['\\', '/'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// Every file under `directory`, depth first, each directory's entries in
/// ASCII-uppercase name order.
fn list(directory: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let paths = crate::index::sorted_entries(directory).map_err(|e| e.to_string())?;
    for path in paths {
        if crate::install::is_directory(&path).map_err(|e| e.to_string())? {
            list(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// An archive's members, read by this crate's reader: the directory is
/// at most 64 MiB ([`sims_formats::far::MAX_DIRECTORY`]) and is bounded
/// before it is read. A member that reader leaves out (compressed, or with
/// a name too long or too deep) is not found by name here. Each member is
/// read later through [`Resource::read`], which caps it at 128 MiB.
fn far_members(path: &Path) -> Result<Vec<Member>, String> {
    let (members, _skipped) = crate::far_members(path).map_err(|e| e.to_string())?;
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_drops_the_member_directory_and_case() {
        assert_eq!(key("Skins\\B009FCChd_01.cmx.bcf"), "b009fcchd_01.cmx.bcf");
        assert_eq!(key("adult-skeleton.cmx.bcf"), "adult-skeleton.cmx.bcf");
        assert_eq!(key("a/B.BMP"), "b.bmp");
    }

    #[test]
    fn a_file_is_in_its_folder_and_a_member_in_its_archives() {
        let assets = Assets {
            root: PathBuf::from("/install"),
            ..Assets::default()
        };
        let resource = |path: &str, member: Option<&str>| Resource {
            mount: 0,
            path: PathBuf::from(path),
            member: member.map(|name| Member {
                name: name.into(),
                offset: 0,
                size: 0,
            }),
            inline: None,
        };
        let folder = |path, member| assets.folder(&resource(path, member));
        assert_eq!(
            folder("/install/GameData/Skins/B.cmx", None),
            "gamedata/skins"
        );
        assert_eq!(
            folder("/install/Deluxe/Deluxe.far", Some("Skins\\b.cmx.bcf")),
            "deluxe/skins"
        );
        assert_eq!(
            folder(
                "/install/GameData/Textures/Textures.far",
                Some("bottle.bmp")
            ),
            "gamedata/textures"
        );
        assert_eq!(folder("/install/x.far", Some("A/B\\c.bmp")), "a/b");
        // A file outside the install has no folder but its own.
        assert_eq!(folder("/elsewhere/x.far", Some("Skins\\c.bmp")), "skins");
    }

    /// An index of `name` held by each of `folders` (install-relative
    /// directories), in the order given, sorted as [`Assets::scan`] sorts.
    fn held_in(name: &str, folders: &[&str]) -> Assets {
        let mut assets = Assets {
            root: PathBuf::from("/install"),
            ..Assets::default()
        };
        for folder in folders {
            assets.add(Resource {
                mount: 0,
                path: PathBuf::from(format!("/install/{folder}/{name}")),
                member: None,
                inline: None,
            });
        }
        assets.order_sources();
        assets
    }

    fn folders(assets: &Assets, name: &str) -> Vec<String> {
        let sources = assets.sources(name).iter();
        sources.map(|r| assets.folder(r)).collect()
    }

    #[test]
    fn a_texture_is_found_on_the_texture_path_in_its_order() {
        // 0x414633..0x415056: the shared folders, the expansions newest
        // first, then the base game's Skins, Textures2 and Textures;
        // download folders last.
        let assets = held_in(
            "wall.bmp",
            &[
                "Downloads/Mine",
                "GameData/Textures",
                "GameData/Skins",
                "ExpansionPack3/Skins",
                "ExpansionPack7/Accessories",
                "ExpansionShared/SkinsBuy",
            ],
        );
        assert_eq!(
            folders(&assets, "wall.bmp"),
            [
                "expansionshared/skinsbuy",
                "expansionpack7/accessories",
                "expansionpack3/skins",
                "gamedata/skins",
                "gamedata/textures",
                "downloads/mine",
            ]
        );
        assert_eq!(
            assets.folder(assets.find("WALL.BMP").unwrap()),
            "expansionshared/skinsbuy"
        );
    }

    #[test]
    fn a_person_file_is_found_on_the_registry_path_in_its_order() {
        // 0x5835ed: the base game's skin folders, the shared folders, the
        // expansions newest first (Deluxe between 5 and 4), the first
        // expansion, then downloads; the animation index after it all.
        let assets = held_in(
            "walk.cfp",
            &[
                "GameData/Animation",
                "Downloads",
                "ExpansionPack/ExpansionPackAssets",
                "ExpansionPack4/Animations",
                "Deluxe/Animations",
                "ExpansionPack3/Skins",
                "ExpansionShared/Skins",
                "GameData/Skins",
            ],
        );
        assert_eq!(
            folders(&assets, "walk.cfp"),
            [
                "gamedata/skins",
                "expansionshared/skins",
                "deluxe/animations",
                "expansionpack4/animations",
                "expansionpack3/skins",
                "expansionpack/expansionpackassets",
                "downloads",
                "gamedata/animation",
            ]
        );
        assert_eq!(
            assets.folder(assets.find("walk.cfp").unwrap()),
            "gamedata/skins"
        );
        // A clip the index read looks on the index's path: its own folder
        // first. A download folder without an index is not on it, so the
        // registry's folders come before it.
        let index = assets.find_in("walk.cfp", Search::Index).unwrap();
        assert_eq!(assets.folder(index), "gamedata/animation");
        let without = held_in("walk.cfp", &["Downloads", "ExpansionPack3/Skins"]);
        let index = without.find_in("walk.cfp", Search::Index).unwrap();
        assert_eq!(without.folder(index), "expansionpack3/skins");
        assert_eq!(without.path_of("downloads"), Search::Skins);
    }

    #[test]
    fn a_download_folder_with_its_own_index_is_on_the_index_path() {
        // 0x584175..0x5842a5: a download folder holding `<its name>.ndx`
        // leaves the registry's path; 0x584431 adds it to the index's,
        // after GameData/Animation.
        let mut assets = held_in(
            "walk.cfp",
            &[
                "Downloads/Pets",
                "Downloads/Plain",
                "GameData/Animation",
                "ExpansionPack3/Skins",
            ],
        );
        for file in ["Downloads/Pets/PETS.NDX", "Downloads/Plain/Other.ndx"] {
            assets.add(Resource {
                mount: 0,
                path: PathBuf::from(format!("/install/{file}")),
                member: None,
                inline: None,
            });
        }
        assets.order_sources();
        assert!(assets.is_indexed("downloads/pets"));
        assert!(!assets.is_indexed("downloads/plain"));
        assert!(!assets.contains("pets.ndx"));
        assert_eq!(
            folders(&assets, "walk.cfp"),
            [
                "expansionpack3/skins",
                "downloads/plain",
                "gamedata/animation",
                "downloads/pets",
            ]
        );
        let index = assets.find_in("walk.cfp", Search::Index).unwrap();
        assert_eq!(assets.folder(index), "gamedata/animation");
        assert_eq!(assets.path_of("downloads/pets"), Search::Index);
        assert_eq!(assets.path_of("gamedata/animation"), Search::Index);
        assert_eq!(assets.path_of("downloads/plain"), Search::Skins);
        assert_eq!(
            assets.rank(Search::Index, "downloads/pets"),
            1,
            "right after GameData/Animation"
        );
        // An index in an archive there counts too (0x5b9b92 asks the file
        // manager, which holds the archives' members).
        assets.add(Resource {
            mount: 0,
            path: PathBuf::from("/install/Downloads/Toys/Toys.far"),
            member: Some(Member {
                name: "toys.ndx".into(),
                offset: 0,
                size: 0,
            }),
            inline: None,
        });
        assert!(assets.is_indexed("downloads/toys"));
        // An index is named after its own folder only, in any case.
        assert!(names_index("downloads/a/pets", "PETS.NDX"));
        assert!(!names_index("downloads/pets", "pets.ndx.bak"));
        assert!(!names_index("gamedata/animation", "animation.ndx"));
        assert!(names_index("downloads", "Downloads.ndx"));
        assert!(names_index("downloads/pets.far", "Pets.ndx"));
        assert!(!names_index("downloads/pets.far", "pets.far.ndx"));
        assert!(names_index("downloads/my.pets.v2", "my.pets.ndx"));
    }

    #[test]
    fn a_folder_off_both_paths_comes_last_in_scan_order() {
        let assets = held_in(
            "a.skn",
            &["Other", "GameData/Animation", "ExpansionPack2/Skins"],
        );
        assert_eq!(
            folders(&assets, "a.skn"),
            ["expansionpack2/skins", "gamedata/animation", "other"]
        );
        assert_eq!(Search::for_name("A.TGA"), Search::Textures);
        assert_eq!(Search::for_name("a.bcf"), Search::Skins);
    }

    /// A FAR 1a archive with the directory right after the header.
    /// Each member is `(name, stored bytes, unpacked size)`.
    fn far(members: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let payload: usize = members.iter().map(|(_, bytes, _)| bytes.len()).sum();
        let mut out = b"FAR!byAZ".to_vec();
        out.extend(1u32.to_le_bytes());
        out.extend(((16 + payload) as u32).to_le_bytes());
        let mut offset = 16u32;
        let mut directory = (members.len() as u32).to_le_bytes().to_vec();
        for (name, bytes, unpacked) in members {
            out.extend_from_slice(bytes);
            directory.extend(unpacked.to_le_bytes());
            directory.extend((bytes.len() as u32).to_le_bytes());
            directory.extend(offset.to_le_bytes());
            directory.extend((name.len() as u32).to_le_bytes());
            directory.extend(name.as_bytes());
            offset += bytes.len() as u32;
        }
        out.extend(directory);
        out
    }

    /// A file in the system's temporary directory, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            Self(
                std::env::temp_dir().join(format!("sims-people-{name}-{}.far", std::process::id())),
            )
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_far_directory_over_64_mib_is_refused_before_it_is_read() {
        let file = Scratch::new("sparse");
        std::fs::write(&file.0, far(&[])).unwrap();
        // Sparse: the directory claims the rest of a file over 64 MiB,
        // which the old reader would have read whole.
        std::fs::File::options()
            .write(true)
            .open(&file.0)
            .unwrap()
            .set_len(16 + 64 * 1024 * 1024 + 1)
            .unwrap();
        let error = far_members(&file.0).unwrap_err();
        assert!(error.contains("64 MiB"), "{error}");
    }

    #[test]
    fn a_compressed_far_member_is_left_out() {
        let file = Scratch::new("compressed");
        std::fs::write(
            &file.0,
            far(&[("a.bmp", b"plain", 5), ("Skins\\b.bmp", b"packed", 60)]),
        )
        .unwrap();
        let members = far_members(&file.0).unwrap();
        let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["a.bmp"]);
        assert_eq!((members[0].offset, members[0].size), (16, 5));
    }
}
