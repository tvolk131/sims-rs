use crate::pool::{ArchivePool, worker_count};
use crate::{Error, Index, Resource, Result};
use sims_formats::{
    behavior::ObjectDefinition,
    execution::global_link,
    far,
    iff::{Iff, ScanError, ScannedIff},
};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicUsize, Ordering};

mod splice;

pub use splice::SpliceBase;

/// One registered object definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub guid: u32,
    /// Index into [`Index::resources`] of the IFF file defining it.
    pub resource: usize,
    /// The OBJD chunk ID within that file.
    pub chunk: u16,
    /// The OBJD type: 2 is a person.
    pub kind: u16,
    /// Nonzero for each tile of a multi-tile object.
    pub master: u16,
}

/// Every object definition an install provides, and the files objects need.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// The resource holding the global behaviors (`Global.iff`).
    pub global: usize,
    /// Definitions in registration order: the index's order of files, then
    /// each file's OBJD resource order. A file the object cache does not
    /// open as itself registers nothing ([`Catalog::build_with_pool`]).
    pub objects: Vec<Object>,
    /// The definition each GUID resolves to. Later registrations win, as in
    /// the original's lookup, so a download can replace a built-in object.
    pub by_guid: BTreeMap<u32, usize>,
    /// For each IFF resource with a GLOB link, the semi-global resource it
    /// names, or None when the link is empty. The name is looked up in the
    /// object cache first, so it can give an object file of that name
    /// ([`Catalog::build_with_pool`]).
    pub semi_globals: BTreeMap<usize, Option<usize>>,
    /// Problems that do not stop the catalog: unreadable files, bad
    /// definitions, GUIDs registered more than once, broken links.
    pub diagnostics: Vec<String>,
}

/// Per-resource extracted registration data computed independently on worker
/// threads before deterministic sequential registration.
enum ScannedResource {
    Error(String),
    Parsed {
        location: String,
        definitions: Vec<std::result::Result<(u16, ObjectDefinition), (u16, sims_formats::Error)>>,
        glob: Option<std::result::Result<Option<String>, (u16, sims_formats::Error)>>,
    },
}

const CATALOG_TAGS: [[u8; 4]; 2] = [*b"OBJD", *b"GLOB"];

/// The longest key the object cache holds: 0x411b1b builds it into a
/// 32-byte string (capacity 0x20), and 0x46f748 truncates what does not
/// fit, keeping room for the terminator.
const CACHE_KEY_LEN: usize = 31;

/// The key 1.91's object cache files a file under (0x411b1b): the name
/// after its last `\` or `/` (0x41211a), in the Windows-1252 bytes the
/// original holds, ASCII-lowercased and truncated to [`CACHE_KEY_LEN`]
/// bytes. The original lowercases A–Z only (0x46f8f7) and compares keys
/// ignoring A–Z case (0x411d04 → 0x46f874), so two names whose lowercase
/// forms share their first 31 bytes share one entry.
pub(crate) fn cache_key(name: &str) -> Vec<u8> {
    let name = name.rsplit(['\\', '/']).next().unwrap_or(name);
    cache_key_bytes(far::encode_name(name).unwrap_or_else(|| name.as_bytes().to_vec()))
}

/// [`cache_key`] of a name already in the bytes the original holds.
fn cache_key_bytes(mut key: Vec<u8>) -> Vec<u8> {
    key.make_ascii_lowercase();
    key.truncate(CACHE_KEY_LEN);
    key
}

/// The bytes of `resource`'s file name as 1.91 holds them: a loose file's
/// as its directory listing gives them (`index::disk_name`), an archive
/// member's in Windows-1252, as the archive stores them. A name outside
/// Windows-1252 keeps its own bytes.
fn file_name_bytes(resource: &Resource) -> Vec<u8> {
    match &resource.member {
        Some(member) => {
            let name = member
                .name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&member.name);
            far::encode_name(name).unwrap_or_else(|| name.as_bytes().to_vec())
        }
        None => resource
            .path
            .file_name()
            .map(crate::index::disk_name)
            .unwrap_or_default(),
    }
}

/// Whether the object scan looks at `resource`: its name ends in `.iff`,
/// compared ignoring case.
fn is_iff(resource: &Resource) -> bool {
    let name = resource.name_cow();
    let bytes = name.as_bytes();
    bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".iff")
}

/// Whether `mount` is `GameData/Global`. The object scan (0x43c609)
/// never visits it: it scans `GameData/Objects`, the user objects, the
/// people of the user data, `Downloads` and each pack's folder, so a
/// definition in a global or semi-global file is not registered.
fn is_global_mount(index: &Index, mount: usize) -> bool {
    index
        .mounts
        .get(mount)
        .is_some_and(|m| m.path.eq_ignore_ascii_case("GameData/Global"))
}

/// What the object cache opens for an object file named `<stem>.iff`, as
/// 0x43b89c → 0x43e44b → 0x46aff9 open it. 0x412196 splits the file's path
/// at the last `.` of its name (0x41200b), so the cache is asked for
/// `<dir>\<stem>`. 0x46aff9 checks only the extension after the last `.`
/// of that name: none gains `.iff`, `.iff` (any case) is opened as it is,
/// and any other is refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Opens {
    /// The file itself: `<stem>` has no `.`.
    Itself,
    /// The sibling file named `<stem>` in the same folder: `<stem>` ends
    /// in `.iff`, as `<name>.iff.iff` does.
    Sibling,
    /// Nothing: `<stem>` is empty or has another extension.
    Nothing,
}

pub(crate) fn opens(stem: &[u8]) -> Opens {
    match stem.iter().rposition(|&b| b == b'.') {
        None if stem.is_empty() => Opens::Nothing,
        None => Opens::Itself,
        Some(dot) if stem[dot..].eq_ignore_ascii_case(b".iff") => Opens::Sibling,
        Some(_) => Opens::Nothing,
    }
}

/// 1.91's object cache (0x43e44b): every file it holds, by [`cache_key`].
/// A file is held while something uses it: `Global.iff` from startup
/// (0x43b59f, under the name `Global`), an object file once it has
/// registered a definition, and a semi-global file once a registered
/// definition links it (0x43bc68). Asked for a key it holds, the cache
/// gives the held file and opens nothing (0x411bbf), whatever directory
/// the asking path names.
///
/// The files it fails to open (`unreadable`) it never holds.
/// `global_files` are the files a semi-global link can open: the first
/// resource of each `(folder, file name)` under `GameData/Global`, both
/// lowercased.
#[derive(Default)]
struct ObjectCache {
    held: BTreeMap<Vec<u8>, usize>,
    /// The files whose definitions are registered: asked again through
    /// another name that keys alike (`x.iff` and a 31-byte `x.iff.iff`),
    /// the entry's (file, ID) test (0x43b9d6..0x43ba0b) adds nothing.
    registered: BTreeSet<usize>,
    unreadable: BTreeSet<usize>,
    global_files: BTreeMap<(String, String), usize>,
    /// The first resource of each `(folder, file name)`, both lowercased,
    /// for a `<name>.iff.iff` file's sibling ([`Opens::Sibling`]). Built
    /// only when some file asks for one.
    siblings: Option<BTreeMap<(String, Vec<u8>), usize>>,
    /// What a [`SpliceBase`] needs, recorded only when one is asked for.
    trace: Option<splice::Trace>,
    /// The files the cache opened as themselves, recorded only when asked
    /// for ([`Catalog::build_recording_opened`]).
    opened: Option<BTreeSet<usize>>,
}

fn scan_loose_iff(
    resource: &Resource,
    location: &str,
    scratch: &mut Vec<u8>,
) -> Result<ScannedIff> {
    const SINGLE_READ_THRESHOLD: u64 = 1024 * 1024;
    let io = |e| Error::io(&resource.path, e);
    let invalid = |message: String| {
        Error::io(
            &resource.path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, message),
        )
    };
    // Non-blocking, and refused unless the handle is a regular file, so a FIFO
    // in a mount (e.g. Downloads) is a diagnostic instead of a hang.
    #[cfg(unix)]
    let file = crate::index::open_regular_nonblocking(&resource.path).map_err(io)?;
    #[cfg(not(unix))]
    let mut file = crate::index::open_regular_nonblocking(&resource.path).map_err(io)?;
    let len = file.metadata().map_err(io)?.len();
    if len > far::MAX_MEMBER {
        return Err(invalid(format!(
            "{} exceeds the 128 MiB resource limit",
            resource.name()
        )));
    }
    let name = resource.name();
    if len <= SINGLE_READ_THRESHOLD {
        scratch.resize(len as usize, 0);
        #[cfg(unix)]
        let res = file.read_exact_at(scratch, 0);
        #[cfg(not(unix))]
        let res = file.read_exact(scratch);
        if let Err(err) = res {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                return Err(invalid(format!("{name} ends early")));
            }
            return Err(Error::io(&resource.path, err));
        }
        return Iff::scan_types(scratch, &CATALOG_TAGS).map_err(|e| Error::format(location, e));
    }
    let scanned = Iff::scan_types_from_reader(
        len as usize,
        |offset, buf| {
            #[cfg(unix)]
            let res = file.read_exact_at(buf, offset as u64);
            #[cfg(not(unix))]
            let res = file
                .seek(SeekFrom::Start(offset as u64))
                .and_then(|_| file.read_exact(buf));
            res.map_err(|err| {
                if err.kind() == std::io::ErrorKind::UnexpectedEof {
                    invalid(format!("{name} ends early"))
                } else {
                    Error::io(&resource.path, err)
                }
            })
        },
        &CATALOG_TAGS,
    )
    .map_err(|err| match err {
        ScanError::Io(e) => e,
        ScanError::Format(e) => Error::format(location, e),
    })?;
    if len > 0 {
        let mut tail = [0u8; 1];
        #[cfg(unix)]
        let res = file.read_exact_at(&mut tail, len - 1);
        #[cfg(not(unix))]
        let res = file
            .seek(SeekFrom::Start(len - 1))
            .and_then(|_| file.read_exact(&mut tail));
        if let Err(err) = res {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                return Err(invalid(format!("{name} ends early")));
            }
            return Err(Error::io(&resource.path, err));
        }
    }
    Ok(scanned)
}

impl Catalog {
    /// Whether the catalog passes over the object definition `definition`,
    /// an `OBJD` chunk's bytes, rather than registering it
    /// (0x43baba..0x43badb): word 16 (`+0x20`) of the definition as
    /// 0x431759 holds it is not 0, and the catalog's flag `+0x1240` is set.
    /// The constructor sets that flag (0x43a9fc), and startup sets it again
    /// (0x413f7d..0x413f86, then 0x41415f → 0x43ae81 at 0x43aee7), so it is
    /// always set. Such a definition is not registered and does not count as
    /// the file registering something. So it stands for no GUID, its file
    /// looks up no semi-global link for it (0x43badb jumps past
    /// 0x43bb61..0x43bb71), and a file holding only such definitions is let
    /// go (0x43ba46). 0x431759 fills a short definition out with zeros. Its
    /// other change, clearing the last byte of an odd-length version 136 or
    /// 137 definition, reaches word 16 only in a definition 33 bytes long,
    /// which [`ObjectDefinition::parse`] refuses anyway. Anything that
    /// registers definitions outside [`Catalog::build`], such as a splice of
    /// new files, applies it too.
    pub fn passes_over(definition: &[u8]) -> bool {
        definition
            .get(0x20..0x22)
            .or(definition.get(0x20..0x21))
            .is_some_and(|word| word.iter().any(|&b| b != 0))
    }
}

fn scan_iff_resource(
    index: &Index,
    number: usize,
    pool: &ArchivePool,
    scratch: &mut Vec<u8>,
) -> (usize, ScannedResource) {
    let resource = &index.resources[number];
    let location = resource.location(&index.root);
    let scanned_res = if let Some(bytes) = &resource.inline {
        if bytes.len() as u64 > far::MAX_MEMBER {
            Err(Error::io(
                &resource.path,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} exceeds the 128 MiB resource limit", resource.name()),
                ),
            ))
        } else {
            Iff::scan_types(bytes, &CATALOG_TAGS).map_err(|e| Error::format(&location, e))
        }
    } else if let Some(member) = &resource.member {
        pool.scan_iff_member(&resource.path, &location, member, &CATALOG_TAGS, scratch)
    } else {
        scan_loose_iff(resource, &location, scratch)
    };
    let iff = match scanned_res {
        Ok(iff) => iff,
        Err(error) => return (number, ScannedResource::Error(error.to_string())),
    };
    let chunks = match iff.resource_order(b"OBJD") {
        Ok(chunks) => chunks,
        Err(error) => {
            return (
                number,
                ScannedResource::Error(format!("{location}: {error}")),
            );
        }
    };
    let definitions = chunks
        .into_iter()
        .filter(|chunk| !Catalog::passes_over(&chunk.data))
        .map(|chunk| {
            ObjectDefinition::parse(&chunk.data)
                .map(|def| (chunk.id, def))
                .map_err(|e| (chunk.id, e))
        })
        .collect();
    let glob = iff
        .all(b"GLOB")
        .next()
        .map(|link| global_link(&link.data).map_err(|e| (link.id, e)));
    (
        number,
        ScannedResource::Parsed {
            location,
            definitions,
            glob,
        },
    )
}

impl Catalog {
    pub fn build(index: &Index) -> Result<Self> {
        Self::build_with_pool(index, &ArchivePool::new())
    }

    /// Builds the catalog using a shared [`ArchivePool`] for archive reads and
    /// parallelizing IFF reads/parses across worker threads while registering
    /// every definition and diagnostic in exact [`Index::resources`] order.
    ///
    /// Registration goes through 1.91's object cache, which keys a file by
    /// its name alone (`ObjectCache`). 0x43b89c strips a file's `.iff`
    /// (compared ignoring case) and asks the cache for the rest, lowercased
    /// (0x43e44b):
    /// - A key the cache holds gives the held file, in whatever directory
    ///   it is: the file asking registers that file's definitions not yet
    ///   registered (0x43b9d6..0x43ba0b), which are none, so it adds
    ///   nothing. So of two object files whose names differ only in case,
    ///   or share their first 31 bytes, in any two directories, the one
    ///   registered first is the only one read while it is held.
    /// - Otherwise the cache opens the file (0x465949). Only the last
    ///   `.iff` is stripped (0x412196 → 0x41200b), and 0x46aff9 checks the
    ///   extension of what is left (`Opens`). A name left with another
    ///   extension (`a.b.iff` asks for `a.b`) is refused, and so is an
    ///   empty name; such a file registers nothing. A name left ending in
    ///   `.iff` (`chair.iff.iff` asks for `chair.iff`) opens the sibling of
    ///   that name in its folder, under a cache entry of its own: the
    ///   sibling's definitions and link are registered again, and the
    ///   file's own are never read. Without a sibling nothing opens.
    /// - A file that registers no definition is let go (0x43ba46), so a
    ///   later file of its name is opened as itself.
    ///
    /// The `(file, ID)` test at 0x43b9d6..0x43ba0b never skips one of a
    /// file's own definitions: a file holds one resource per ID
    /// ([`Iff::resource_order`]), and each cache entry is a file of its
    /// own, so a sibling opened twice is two files to it.
    ///
    /// The files under `GameData/Global` are scanned only so that a link
    /// knows whether they read: the object scan (0x43c609) does not visit
    /// that folder, so their definitions are not registered.
    ///
    /// The Complete Collection holds no two object or semi-global files that
    /// share a key, no file name with a second extension and no definition
    /// under `GameData/Global`, so none of this changes what it registers.
    pub fn build_with_pool(index: &Index, pool: &ArchivePool) -> Result<Self> {
        Self::build_traced(index, pool, None, false).map(|(catalog, _, _)| catalog)
    }

    /// [`Catalog::build_with_pool`], also giving every file the object
    /// cache opened as itself (0x465949): asked for a key it did not hold,
    /// or held for that file still unregistered, under a name that opens
    /// as itself ([`Opens::Itself`]). Such a file is read, whether or not it
    /// parses. A file whose key was held and then let go (0x43ba46) is
    /// among them.
    pub(crate) fn build_recording_opened(
        index: &Index,
        pool: &ArchivePool,
    ) -> Result<(Self, BTreeSet<usize>)> {
        let (catalog, cache, _) = Self::build_traced(index, pool, None, true)?;
        Ok((catalog, cache.opened.unwrap_or_default()))
    }

    /// [`Catalog::build_with_pool`], recording in `cache.trace` what a
    /// [`SpliceBase`] needs when `trace` is given. Returns the catalog, the
    /// cache it ends with and the first `.iff` file of each name.
    fn build_traced(
        index: &Index,
        pool: &ArchivePool,
        trace: Option<splice::Trace>,
        record_opened: bool,
    ) -> Result<(Self, ObjectCache, BTreeMap<String, usize>)> {
        let global = index
            .resources
            .iter()
            .position(|r| r.mount == 0 && r.name_cow().eq_ignore_ascii_case("Global.iff"))
            .ok_or_else(|| Error::Missing {
                root: index.root.clone(),
                path: "GameData/Global/Global.iff".into(),
            })?;
        let iff_indices: Vec<usize> = index
            .resources
            .iter()
            .enumerate()
            .filter_map(|(number, resource)| is_iff(resource).then_some(number))
            .collect();
        let workers = worker_count(iff_indices.len());
        let scanned: Vec<(usize, ScannedResource)> = if workers <= 1 {
            let mut scratch = Vec::new();
            iff_indices
                .iter()
                .map(|&number| scan_iff_resource(index, number, pool, &mut scratch))
                .collect()
        } else {
            const BATCH: usize = 4;
            let next = AtomicUsize::new(0);
            let total = iff_indices.len();
            let mut out = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..workers)
                    .map(|_| {
                        let next = &next;
                        let iff_indices = &iff_indices;
                        scope.spawn(move || {
                            let mut scratch = Vec::new();
                            let mut local = Vec::new();
                            loop {
                                let start = next.fetch_add(BATCH, Ordering::Relaxed);
                                if start >= total {
                                    break;
                                }
                                let end = (start + BATCH).min(total);
                                for &number in &iff_indices[start..end] {
                                    local.push(scan_iff_resource(
                                        index,
                                        number,
                                        pool,
                                        &mut scratch,
                                    ));
                                }
                            }
                            local
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(total);
                for handle in handles {
                    out.extend(handle.join().expect("catalog worker panicked"));
                }
                out
            });
            out.sort_unstable_by_key(|(number, _)| *number);
            out
        };
        let first_by_name = index.first_iff_by_file_name();
        let mut cache = ObjectCache {
            unreadable: scanned
                .iter()
                .filter(|(_, entry)| matches!(entry, ScannedResource::Error(_)))
                .map(|&(number, _)| number)
                .collect(),
            trace,
            opened: record_opened.then(BTreeSet::new),
            ..ObjectCache::default()
        };
        for (number, resource) in index.resources.iter().enumerate() {
            if resource.mount == 0 {
                let folder = crate::assets::folder(&index.root, resource);
                let file = resource.file_name_cow().to_ascii_lowercase();
                cache.global_files.entry((folder, file)).or_insert(number);
            }
        }
        cache.held.insert(cache_key("Global"), global);
        let scanned: BTreeMap<usize, ScannedResource> = scanned.into_iter().collect();
        let mut catalog = Self {
            global,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let search = |file: &str| first_by_name.get(file).copied();
        for &number in scanned.keys() {
            splice::Trace::reach(&mut cache, &catalog, number);
            if !is_global_mount(index, index.resources[number].mount) {
                catalog.register_scanned(index, &search, &mut cache, &scanned, number);
            }
        }
        splice::Trace::reach(&mut cache, &catalog, usize::MAX);
        Ok((catalog, cache, first_by_name))
    }

    /// The object a GUID resolves to.
    #[inline]
    pub fn object(&self, guid: u32) -> Option<&Object> {
        self.by_guid.get(&guid).map(|&n| &self.objects[n])
    }

    /// The sibling a `<stem>.iff` file whose `<stem>` ends in `.iff` opens
    /// ([`Opens::Sibling`]): the file named `<stem>` in its folder, a loose
    /// file or an archive's member there, compared ignoring case as the
    /// file table compares names.
    fn sibling(
        &self,
        index: &Index,
        cache: &mut ObjectCache,
        asking: usize,
        stem: &[u8],
    ) -> Option<usize> {
        let siblings = cache.siblings.get_or_insert_with(|| {
            let mut siblings = BTreeMap::new();
            for (number, resource) in index.resources.iter().enumerate() {
                let folder = crate::assets::folder(&index.root, resource);
                let file = file_name_bytes(resource).to_ascii_lowercase();
                siblings.entry((folder, file)).or_insert(number);
            }
            siblings
        });
        let folder = crate::assets::folder(&index.root, &index.resources[asking]);
        siblings.get(&(folder, stem.to_ascii_lowercase())).copied()
    }

    /// Registers the file `asking` as the object scan reaches it.
    /// `first_by_name` gives the first `.iff` file of a name, in ASCII
    /// lowercase, for a link's search further.
    fn register_scanned(
        &mut self,
        index: &Index,
        first_by_name: &dyn Fn(&str) -> Option<usize>,
        cache: &mut ObjectCache,
        scanned: &BTreeMap<usize, ScannedResource>,
        asking: usize,
    ) {
        // The cache is asked before the file is opened (0x43e44b), so a
        // file it refuses or answers from another file is never read.
        // `iff_indices` holds only names ending in `.iff`.
        let file = file_name_bytes(&index.resources[asking]);
        let stem = &file[..file.len().saturating_sub(4)];
        let key = cache_key_bytes(stem.to_vec());
        // Looked up first (0x411bbf), then opened (0x465949).
        let opened = match opens(stem) {
            Opens::Itself => Some(asking),
            Opens::Sibling => {
                if let Some(trace) = &mut cache.trace {
                    trace.sibling();
                }
                self.sibling(index, cache, asking, stem)
            }
            Opens::Nothing => None,
        };
        if let Some(trace) = &mut cache.trace {
            trace.query(&key);
        }
        let held = match cache.held.get(&key) {
            Some(&holder) if Some(holder) != opened || cache.registered.contains(&holder) => {
                self.diagnostics.push(format!(
                    "{}: the object cache already holds {} under this name; this \
                     file adds nothing (0x43e44b)",
                    index.resources[asking].location(&index.root),
                    index.resources[holder].location(&index.root),
                ));
                return;
            }
            Some(_) => true,
            None => false,
        };
        let Some(resource) = opened else {
            self.diagnostics.push(format!(
                "{}: the object cache cannot open a file of this name (0x46aff9)",
                index.resources[asking].location(&index.root),
            ));
            return;
        };
        if resource == asking
            && let Some(opened) = &mut cache.opened
        {
            opened.insert(asking);
        }
        let Some(entry) = scanned.get(&resource) else {
            return;
        };
        let (location, definitions, glob) = match entry {
            ScannedResource::Error(message) if resource != asking => {
                self.diagnostics.push(format!(
                    "{}: the object cache opens {} for it (0x46aff9), which does not \
                     read: {message}",
                    index.resources[asking].location(&index.root),
                    index.resources[resource].location(&index.root),
                ));
                return;
            }
            ScannedResource::Error(message) => {
                self.diagnostics.push(message.clone());
                return;
            }
            ScannedResource::Parsed {
                location,
                definitions,
                glob,
            } => (location, definitions, glob),
        };
        // Held while it registers (0x43b95c), so a link to its own name
        // finds it.
        cache.held.insert(key.clone(), resource);
        let mut registered = false;
        for item in definitions {
            match item {
                &Ok((chunk_id, ref definition)) => {
                    registered = true;
                    let number = self.objects.len();
                    self.objects.push(Object {
                        guid: definition.guid,
                        resource,
                        chunk: chunk_id,
                        kind: definition.object_type,
                        master: definition.master_id,
                    });
                    if let Some(previous) = self.by_guid.insert(definition.guid, number) {
                        let previous = &self.objects[previous];
                        self.diagnostics.push(format!(
                            "GUID 0x{:08X} in {location} OBJD #{chunk_id} replaces {} OBJD #{}",
                            definition.guid,
                            index.resources[previous.resource].location(&index.root),
                            previous.chunk,
                        ));
                    }
                }
                Err((chunk_id, error)) => self
                    .diagnostics
                    .push(format!("{location} OBJD #{chunk_id}: {error}")),
            }
        }
        if registered {
            cache.registered.insert(resource);
        } else if !held {
            cache.held.remove(&key);
        }
        // The original looks the link up once each definition is registered
        // (0x43bb61..0x43bb71), so a file that registers nothing, such as
        // one whose definitions are all passed over ([`Catalog::passes_over`],
        // 0x43badb jumps past it), links nothing. An object file links at
        // most one semi-global file.
        let Some(glob) = glob.as_ref().filter(|_| registered) else {
            return;
        };
        match glob {
            Ok(None) => {
                self.semi_globals.insert(resource, None);
            }
            Ok(Some(name)) => {
                // The original asks the object cache for
                // `GameData/Global/<name>`, lowercased (0x43bbe4..0x43bc68
                // appends the name to the folder 0x415336(0x18) that
                // 0x43af03 keeps at +0x34; 0x43e44b asks the cache). A file
                // the cache holds under the name's key is the link, even an
                // object file in another directory. Otherwise the cache
                // opens the path, adding `.iff` to a name without an
                // extension and refusing one whose extension is another
                // (0x46aff9), and searches nowhere else. A name
                // `GameData/Global` lacks is looked for further here, where
                // the original finds nothing.
                let key = cache_key(name);
                let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
                let file = match base.rsplit_once('.') {
                    None if base.is_empty() => None,
                    None => Some(format!("{name}.iff")),
                    Some((_, extension)) if extension.eq_ignore_ascii_case("iff") => {
                        Some(name.clone())
                    }
                    Some(_) => None,
                };
                let opened = file.as_deref().and_then(|file| {
                    let (folder, base) = match file.rsplit_once(['\\', '/']) {
                        Some((dir, base)) => {
                            (format!("gamedata/global/{}", dir.replace('\\', "/")), base)
                        }
                        None => ("gamedata/global".to_owned(), file),
                    };
                    let place = (folder.to_ascii_lowercase(), base.to_ascii_lowercase());
                    cache.global_files.get(&place).copied()
                });
                let found = match cache.held.get(&key).copied().or(opened) {
                    Some(found) => Some(found),
                    None => file.as_deref().and_then(|file| {
                        if let Some(trace) = &mut cache.trace {
                            trace.searched(file);
                        }
                        if file.contains(['\\', '/']) {
                            index.named(file).next().map(|(target, _)| target)
                        } else {
                            first_by_name(&file.to_ascii_lowercase())
                        }
                    }),
                };
                if let Some(trace) = &mut cache.trace {
                    trace.link(&key, found);
                }
                match found {
                    Some(target) => {
                        self.semi_globals.insert(resource, Some(target));
                        // Acquired for each registered definition, and held
                        // with it, when it is the file the original opens.
                        // A file found only by the search further, or one
                        // that does not read, is not held.
                        if registered
                            && opened == Some(target)
                            && !cache.unreadable.contains(&target)
                        {
                            cache.held.entry(key).or_insert(target);
                        }
                    }
                    None => self.diagnostics.push(format!(
                        "{location}: semi-global {} not found",
                        file.unwrap_or_else(|| name.clone())
                    )),
                }
            }
            Err((link_id, error)) => self
                .diagnostics
                .push(format!("{location} GLOB #{link_id}: {error}")),
        }
    }
}
